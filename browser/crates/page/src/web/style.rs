//! `style`, `getComputedStyle` and the sheets as script sees them.
use super::{
    change,
    core::{Call, Data, Js, Obj, Table, class, make, members},
};
use crate::state::{State, attribute, tag};
use lb_css::{Declarations, Origin, Pseudo, Stylesheet, style::BoxSizing};
use lb_dom::NodeId;
use lb_js::{Cx, Exotic, JsResult, Object, PropDesc, PropKey, Value};
use std::sync::Arc;

pub enum Style {
    /// The `style` attribute of an element.
    Inline(NodeId),
    Computed(NodeId, Option<Pseudo>),
    /// Of a rule: it can only be read.
    Fixed(Box<Declarations>),
    /// The sheet of a `<style>` or a `<link>`.
    Sheet(NodeId),
    /// The one of `new CSSStyleSheet()`.
    Made(u64),
}

impl Style {
    pub fn node(&self) -> Option<NodeId> {
        match self {
            Self::Inline(n) | Self::Computed(n, _) | Self::Sheet(n) => Some(*n),
            Self::Fixed(_) | Self::Made(_) => None,
        }
    }
}

/// `backgroundColor` is `background-color`; `webkitTransform` is `-webkit-transform`.
fn dashed(name: &str) -> String {
    if name == "cssFloat" {
        return "float".into();
    }
    let mut out = String::new();
    if name.starts_with("webkit") || name.starts_with("moz") {
        out.push('-');
    }
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn is_property(name: &str) -> bool {
    // Any property takes this value.
    name.starts_with("--") || lb_css::supports_property(name, "inherit")
}

fn read(s: &mut State, style: &Style, name: &str) -> String {
    match style {
        Style::Inline(n) => declared(s, *n).get(name),
        Style::Fixed(d) => d.get(name),
        Style::Computed(n, p) => computed(s, *n, *p, name),
        Style::Sheet(_) | Style::Made(_) => String::new(),
    }
}

fn declared(s: &State, n: NodeId) -> Declarations {
    Declarations::parse(attribute(&s.doc, n, "style").unwrap_or_default())
}

/// The value it is used with: sizes and margins, from the layout.
pub fn computed(s: &mut State, n: NodeId, pseudo: Option<Pseudo>, name: &str) -> String {
    s.restyle();
    if !super::change::is_connected_in(s, n) {
        return String::new();
    }
    let layout = matches!(
        name,
        "width"
            | "height"
            | "top"
            | "right"
            | "bottom"
            | "left"
            | "transform"
            | "inline-size"
            | "block-size"
    ) || name.starts_with("margin")
        || name.starts_with("padding");
    if layout {
        s.relayout();
    }
    let styles = s.engine.styles();
    let own = styles.get(n);
    let found = match pseudo {
        Some(p) => styles
            .pseudo_style(n, p)
            .cloned()
            .or_else(|| Some(Arc::new(own?.inherited()))),
        None => own.cloned(),
    };
    if name == "content"
        && matches!(pseudo, Some(Pseudo::Before | Pseudo::After))
        && let Some(st) = &found
        && !matches!(st.content.content, lb_css::style::Content::Items(..))
    {
        return "none".into();
    }
    let Some(st) = found else {
        // What is inside of something that is not shown has no style of its own: the initial ones, and not shown.
        return if name == "display" {
            "none".into()
        } else {
            lb_css::ComputedStyle::default()
                .property(name)
                .unwrap_or_default()
        };
    };
    let metrics = s.layout.metrics(n).filter(|_| pseudo.is_none());
    let size = metrics.map_or((0.0, 0.0), |m| (m.border.width, m.border.height));
    let text = st.property_with_size(name, size).unwrap_or_default();
    let Some(m) = metrics.filter(|_| layout) else {
        return text;
    };
    let around = s
        .doc
        .parent(n)
        .and_then(|p| s.layout.metrics(p))
        .map_or(s.viewport().width, |m| m.client.width);
    let pad = |i: usize| {
        let p = &st.layout.padding;
        [&p.top, &p.right, &p.bottom, &p.left][i].resolve(around)
    };
    let px = |v: f32| {
        let t = format!("{:.3}", v);
        format!("{}px", t.trim_end_matches('0').trim_end_matches('.'))
    };
    let inner = st.layout.box_sizing == BoxSizing::ContentBox;
    match name {
        "width" | "inline-size" if st.property("display").as_deref() != Some("inline") => {
            let less = if inner {
                m.border_widths[1] + m.border_widths[3] + pad(1) + pad(3)
            } else {
                0.0
            };
            px((m.border.width - less).max(0.0))
        }
        "height" | "block-size" if st.property("display").as_deref() != Some("inline") => {
            let less = if inner {
                m.border_widths[0] + m.border_widths[2] + pad(0) + pad(2)
            } else {
                0.0
            };
            px((m.border.height - less).max(0.0))
        }
        _ => match text.strip_suffix('%').and_then(|t| t.parse::<f32>().ok()) {
            Some(v) if name.starts_with("margin") || name.starts_with("padding") => {
                px(v / 100.0 * around)
            }
            _ if name.starts_with("margin") && text == "auto" => {
                let parent = s
                    .doc
                    .parent(n)
                    .and_then(|p| s.layout.metrics(p))
                    .unwrap_or_default();
                px(match name {
                    "margin-left" => m.border.x - parent.border.x - parent.border_widths[3],
                    "margin-right" => {
                        parent.border.x + parent.border.width
                            - parent.border_widths[1]
                            - m.border.x
                            - m.border.width
                    }
                    _ => 0.0,
                }
                .max(0.0))
            }
            _ => text,
        },
    }
}

/// Each property as a member, with its two names.
struct Properties;

fn name_of(cx: &mut Cx, k: PropKey) -> Option<String> {
    let PropKey::Str(s) = k else { return None };
    Some(cx.text(s).to_string())
}

impl Exotic for Properties {
    fn get_own(&self, cx: &mut Cx, o: Object, k: PropKey) -> JsResult<Option<PropDesc>> {
        let Some(obj) = cx.host::<Obj>(o) else {
            return Ok(None);
        };
        let w = obj.w.clone();
        if let PropKey::Index(i) = k {
            let t = match &obj.data {
                Data::Style(Style::Inline(n)) => declared(&w.state.borrow(), *n)
                    .names()
                    .nth(i as usize)
                    .map(str::to_string),
                Data::Style(Style::Computed(..)) => lb_css::ComputedStyle::property_names()
                    .nth(i as usize)
                    .map(str::to_string),
                _ => None,
            };
            return Ok(t.map(|t| PropDesc::data(cx.string(&t).into(), false, true, true)));
        }
        let Some(name) = name_of(cx, k)
            .map(|n| dashed(&n))
            .filter(|n| !n.starts_with("--") && is_property(n))
        else {
            return Ok(None);
        };
        let Some(Data::Style(st)) = cx.host::<Obj>(o).map(|o| &o.data) else {
            return Ok(None);
        };
        let t = read(&mut w.state.borrow_mut(), st, &name);
        Ok(Some(PropDesc::data(cx.string(&t).into(), true, true, true)))
    }

    fn set(
        &self,
        cx: &mut Cx,
        o: Object,
        k: PropKey,
        v: Value,
        _: Value,
    ) -> JsResult<Option<bool>> {
        let Some(name) = name_of(cx, k)
            .map(|n| dashed(&n))
            .filter(|n| !n.starts_with("--") && is_property(n))
        else {
            return Ok(None);
        };
        let v = if v.is_null() {
            String::new()
        } else {
            cx.to_rust_string(v)?
        };
        write(cx, o, &name, &v, false)?;
        Ok(Some(true))
    }
}

fn write(cx: &mut Cx, o: Object, name: &str, value: &str, important: bool) -> JsResult<()> {
    let (w, n) = match cx.host::<Obj>(o).map(|o| (&o.w, &o.data)) {
        Some((w, Data::Style(Style::Inline(n)))) => (w.clone(), *n),
        _ => return Ok(()),
    };
    let mut d = declared(&w.state.borrow(), n);
    // An important one is asked for apart: here it is not a valid value.
    if value.trim().is_empty() && d.get(name).is_empty() && !d.remove(name) {
        return Ok(());
    }
    if d.set(name, value, important) || value.trim().is_empty() {
        change::set_attribute(cx, &w, n, "style", Some(&d.text()))?;
    }
    Ok(())
}

impl Call<'_> {
    fn style(&mut self) -> JsResult<&Style> {
        match &self.obj()?.data {
            Data::Style(s) => Ok(s),
            _ => Err(lb_js::Error::Throw(Value::UNDEFINED)),
        }
    }

    fn property(&mut self) -> JsResult<String> {
        let name = self.str(0)?;
        Ok(if name.starts_with("--") {
            name
        } else {
            name.to_ascii_lowercase()
        })
    }

    fn may_read_sheet(&mut self) -> JsResult<()> {
        let foreign = match self.style()? {
            Style::Sheet(n) => {
                let n = *n;
                let mut s = self.w.state.borrow_mut();
                s.sync();
                s.is_foreign_sheet(n)
            }
            _ => false,
        };
        if foreign {
            return self.fail("SecurityError", "Cannot access rules of another origin.");
        }
        Ok(())
    }

    /// Does something with the sheet, and with what gives, everything is styled again.
    fn sheet<R>(&mut self, f: impl FnOnce(&mut Stylesheet) -> R) -> JsResult<Option<R>> {
        let w = self.w.clone();
        self.may_read_sheet()?;
        let mut s = w.state.borrow_mut();
        s.sync();
        Ok(match self.style()? {
            Style::Sheet(n) => s.edit_sheet(*n, f),
            Style::Made(id) => s.edit_made(*id, f),
            _ => None,
        })
    }

    fn rules(&mut self) -> JsResult<Object> {
        let texts = self
            .sheet_read(|s| {
                (0..s.len())
                    .filter_map(|i| s.rule_text(i).map(str::to_string))
                    .collect::<Vec<_>>()
            })?
            .unwrap_or_default();
        let mut all = vec![];
        for t in texts {
            all.push(rule(self, &t)?.into());
        }
        Ok(self.cx.new_array(all))
    }

    fn sheet_read<R>(&mut self, f: impl FnOnce(&Stylesheet) -> R) -> JsResult<Option<R>> {
        let w = self.w.clone();
        self.may_read_sheet()?;
        let mut s = w.state.borrow_mut();
        s.sync();
        Ok(match self.style()? {
            Style::Sheet(n) => s.sheet_of(*n).map(|s| f(&s)),
            Style::Made(id) => s.made_sheet(*id).map(|s| f(&s)),
            _ => None,
        })
    }
}

fn rule(c: &mut Call, text: &str) -> JsResult<Object> {
    let (head, body) = text.split_once('{').unwrap_or((text, ""));
    let head = head.trim();
    let class = match head
        .strip_prefix('@')
        .and_then(|h| h.split([' ', '(']).next())
    {
        None => "CSSStyleRule",
        Some("media") => "CSSMediaRule",
        Some("font-face") => "CSSFontFaceRule",
        Some("import") => "CSSImportRule",
        Some("supports") => "CSSSupportsRule",
        Some(k) if k.ends_with("keyframes") => "CSSKeyframesRule",
        Some(_) => "CSSRule",
    };
    let kind = match class {
        "CSSStyleRule" => 1,
        "CSSImportRule" => 3,
        "CSSMediaRule" => 4,
        "CSSFontFaceRule" => 5,
        "CSSKeyframesRule" => 7,
        "CSSSupportsRule" => 12,
        _ => 0,
    };
    let o = c.make(class, Data::Plain)?;
    let w = c.w.clone();
    let mut fields = vec![("cssText", text.js(c.cx, &w)?), ("type", Value::int(kind))];
    if class == "CSSStyleRule" {
        let d = Declarations::parse(body.trim().strip_suffix('}').unwrap_or(body));
        let st = make(
            c.cx,
            &w,
            "CSSStyleDeclaration",
            Data::Style(Style::Fixed(Box::new(d))),
        )?;
        fields.extend([("selectorText", head.js(c.cx, &w)?), ("style", st.into())]);
    }
    let condition = head.split_once([' ', '(']).map_or("", |h| h.1).trim();
    fields.push(("conditionText", condition.js(c.cx, &w)?));
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields = fields;
    }
    Ok(o)
}

/// `document.styleSheets`, or those of a shadow tree.
pub fn sheets(c: &mut Call) -> JsResult<Object> {
    let n = c.node()?;
    let nodes: Vec<NodeId> = {
        let mut s = c.s();
        s.sync();
        let host = (n != s.doc.root()).then(|| s.doc.host(n)).flatten();
        s.sheets
            .iter()
            .filter(|x| x.host == host)
            .map(|x| x.node)
            .collect()
    };
    let mut all = vec![];
    for n in nodes {
        all.extend(sheet_object(c, n)?.map(Value::from));
    }
    Ok(c.cx.new_array(all))
}

/// `sheet` of a `<style>` or a `<link>`: null until it has one.
pub fn sheet_object(c: &mut Call, n: NodeId) -> JsResult<Option<Object>> {
    let has = {
        let mut s = c.s();
        s.sync();
        s.sheet_of(n).is_some()
    };
    if !has {
        return Ok(None);
    }
    let w = c.w.clone();
    let on = super::node::wrap(c.cx, &w, n)?;
    if let Some(v) =
        c.cx.host::<Obj>(on)
            .and_then(|o| o.field("sheet"))
            .and_then(Value::as_object)
    {
        return Ok(Some(v));
    }
    let o = c.make("CSSStyleSheet", Data::Style(Style::Sheet(n)))?;
    if let Some(d) = c.cx.host_mut::<Obj>(on) {
        d.set_field("sheet", o.into());
    }
    Ok(Some(o))
}

pub fn computed_style(c: &mut Call) -> JsResult<Object> {
    let n = c.node_arg(0)?;
    let pseudo = match c.null_str(1)?.unwrap_or_default().trim_start_matches(':') {
        "before" => Some(Pseudo::Before),
        "after" => Some(Pseudo::After),
        "marker" => Some(Pseudo::Marker),
        "placeholder" => Some(Pseudo::Placeholder),
        _ => None,
    };
    c.make(
        "CSSStyleDeclaration",
        Data::Style(Style::Computed(n, pseudo)),
    )
}

/// The `CSS` object.
pub fn namespace(cx: &mut Cx) {
    let css = cx.new_object();
    cx.define_function(css, "supports", 1, |cx, a| {
        let first = cx.to_rust_string(a.get(0))?;
        if a.len() < 2 {
            return Ok(lb_css::supports_condition(&first).into());
        }
        let value = cx.to_rust_string(a.get(1))?;
        Ok(lb_css::supports_property(&first, &value).into())
    });
    cx.define_function(css, "escape", 1, |cx, a| {
        let t = escape(&cx.to_rust_string(a.get(0))?);
        Ok(cx.string(&t).into())
    });
    let global = cx.global();
    cx.define_value(global, "CSS", css);
}

/// So that any text can be a name in a selector.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let dash = text.starts_with('-');
    for (i, c) in text.chars().enumerate() {
        match c {
            '\0' => out.push('\u{fffd}'),
            '\u{1}'..='\u{1f}' | '\u{7f}' => out.push_str(&format!("\\{:x} ", c as u32)),
            '0'..='9' if i == 0 || (i == 1 && dash) => out.push_str(&format!("\\{:x} ", c as u32)),
            '-' if text.len() == 1 => out.push_str("\\-"),
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' | '\u{80}'.. => out.push(c),
            _ => out.extend(['\\', c]),
        }
    }
    out
}

pub fn classes(t: &mut Table) {
    class!(t, "CSSStyleDeclaration", "", |c| {
        exotic (Properties)
        rw "cssText" {
            let w = c.w.clone();
            match c.style()? {
                Style::Inline(n) => declared(&w.state.borrow(), *n).text(),
                Style::Fixed(d) => d.text(),
                _ => String::new(),
            }
        } {
            let t = Declarations::parse(&c.str(0)?).text();
            if let Style::Inline(n) = c.style()? { let n = *n; change::set_attribute(c.cx, &c.w, n, "style", Some(&t))?; }
        }
        get "length" {
            let w = c.w.clone();
            match c.style()? {
                Style::Inline(n) => declared(&w.state.borrow(), *n).names().count(),
                Style::Fixed(d) => d.names().count(),
                Style::Computed(..) => lb_css::ComputedStyle::property_names().count(),
                _ => 0,
            }
        }
        get "parentRule" { None::<bool> }
        fun "item" 1 { let i = c.index(0)?; let v = c.cx.get(c.me, PropKey::Index(i as u32))?; if v.is_undefined() { c.cx.string("").into() } else { v } }
        fun "getPropertyValue" 1 { let p = c.property()?; let w = c.w.clone(); read(&mut w.state.borrow_mut(), c.style()?, &p) }
        fun "getPropertyPriority" 1 {
            let p = c.property()?;
            let w = c.w.clone();
            let yes = match c.style()? {
                Style::Inline(n) => declared(&w.state.borrow(), *n).is_important(&p),
                Style::Fixed(d) => d.is_important(&p),
                _ => false,
            };
            if yes { "important" } else { "" }
        }
        fun "setProperty" 2 {
            let (p, v) = (c.property()?, c.null_str(1)?.unwrap_or_default());
            let i = c.null_str(2)?.is_some_and(|i| i.eq_ignore_ascii_case("important"));
            write(c.cx, c.me, &p, &v, i)?;
        }
        fun "removeProperty" 1 {
            let p = c.property()?;
            let w = c.w.clone();
            let old = read(&mut w.state.borrow_mut(), c.style()?, &p);
            write(c.cx, c.me, &p, "", false)?;
            old
        }
    });
    class!(t, "StyleSheet", "", |c| {
        get "type" { "text/css" }
        get "ownerNode" {  c.style()?.node() }
        get "href" {
            let n = c.style()?.node();
            let s = c.s();
            n.filter(|n| tag(&s.doc, *n) == "link").and_then(|n| s.resolve(attribute(&s.doc, n, "href")?)).map(|u| u.to_string())
        }
        get "title" { None::<String> }
        get "parentStyleSheet" { None::<bool> }
        rw "disabled" { false } { let _ = c; }
    });
    class!(t, "CSSStyleSheet", "StyleSheet", |c| {
        new 0 { let id = c.s().make_sheet(); c.build("CSSStyleSheet", Data::Style(Style::Made(id)))? }
        get "cssRules" { c.rules()? }
        get "rules" { c.rules()? }
        get "ownerRule" { None::<bool> }
        fun "insertRule" 1 {
            let (t, i) = (c.str(0)?, c.index(1)?);
            match c.sheet(|s| s.insert_rule(&t, i))? {
                Some(true) => i,
                _ => return c.fail("SyntaxError", &format!("Failed to parse the rule '{t}'.")),
            }
        }
        fun "addRule" 2 {
            let t = format!("{} {{ {} }}", c.str(0)?, c.str(1)?);
            c.sheet(|s| { let n = s.len(); s.insert_rule(&t, n) })?;
            -1
        }
        fun "deleteRule" 1 {
            let i = c.index(0)?;
            if c.sheet(|s| s.delete_rule(i))? != Some(true) { return c.fail("IndexSizeError", "There is no such rule"); }
        }
        fun "removeRule" 0 { let i = c.index(0)?; c.sheet(|s| s.delete_rule(i))?; }
        fun "replaceSync" 1 { let t = c.str(0)?; c.sheet(|s| *s = Stylesheet::parse(&t, Origin::Author))?; }
        fun "replace" 1 {
            let t = c.str(0)?;
            c.sheet(|s| *s = Stylesheet::parse(&t, Origin::Author))?;
            let p = c.cx.new_promise();
            c.cx.resolve_promise(p, c.me.into());
            p
        }
    });
    class!(t, "CSSRule", "", |c| { field "cssText", "type"; get "parentStyleSheet" { None::<bool> } get "parentRule" { None::<bool> } });
    class!(t, "CSSStyleRule", "CSSRule", |c| { field "selectorText", "style"; });
    class!(t, "CSSMediaRule", "CSSRule", |c| { field "conditionText"; get "cssRules" { Vec::<bool>::new() } });
    class!(t, "CSSSupportsRule", "CSSRule", |c| { field "conditionText"; get "cssRules" { Vec::<bool>::new() } });
    class!(t, "CSSFontFaceRule", "CSSRule", |c| {});
    class!(t, "CSSImportRule", "CSSRule", |c| {});
    class!(t, "CSSKeyframesRule", "CSSRule", |c| {});
}

impl State {
    /// It is of another origin that has not allowed it to be read: only its effects are seen.
    fn is_foreign_sheet(&self, n: NodeId) -> bool {
        let sheet = self.sheets.iter().find(|s| s.node == n);
        sheet
            .and_then(|s| s.key.as_ref())
            .is_some_and(|k| self.shown.foreign.contains(k))
    }

    pub fn sheet_of(&self, n: NodeId) -> Option<Arc<Stylesheet>> {
        let s = self.sheets.iter().find(|s| s.node == n)?;
        match (&s.own, &s.key) {
            (Some(o), _) => Some(o.clone()),
            (None, Some(k)) => self.sheet_files.get(k)?.ready().cloned(),
            _ => None,
        }
    }

    fn edit_sheet<R>(&mut self, n: NodeId, f: impl FnOnce(&mut Stylesheet) -> R) -> Option<R> {
        let i = self.sheets.iter().position(|s| s.node == n)?;
        let mut sheet = self.sheet_of(n)?;
        let r = f(Arc::make_mut(&mut sheet));
        // From now on it is only of this element: others may use the same file.
        self.sheets[i].own = Some(sheet);
        self.restyle_all();
        Some(r)
    }

    fn restyle_all(&mut self) {
        self.sheets_changed = true;
        self.stale_style = true;
    }

    fn make_sheet(&mut self) -> u64 {
        let id = self.made_sheets.len() as u64;
        self.made_sheets
            .push(Arc::new(Stylesheet::parse("", Origin::Author)));
        id
    }

    fn made_sheet(&self, id: u64) -> Option<Arc<Stylesheet>> {
        self.made_sheets.get(id as usize).cloned()
    }

    fn edit_made<R>(&mut self, id: u64, f: impl FnOnce(&mut Stylesheet) -> R) -> Option<R> {
        let r = f(Arc::make_mut(self.made_sheets.get_mut(id as usize)?));
        self.restyle_all();
        Some(r)
    }

    /// `root`: of a shadow tree. Without it, for the whole document.
    pub fn adopt_sheets(&mut self, root: Option<NodeId>, sheets: Vec<u64>) {
        let host = root.and_then(|r| self.doc.host(r));
        self.adopted.retain(|a| a.0 != host);
        self.adopted.push((host, sheets));
        self.restyle_all();
    }
}
