//! What each kind of element adds: links, forms, images, tables…
use super::{
    change,
    core::{Call, Table, class, members},
    lists::Kind,
    node::{get_int, get_link, get_text, set_text},
};
use crate::{
    events::{Event, Target},
    forms::{input_type, is_text_field},
    state::{Slot, attribute, has_attribute, tag},
};
use lb_dom::{NodeId, utf16_to_byte};
use lb_js::{JsResult, PropKey, Value};
use lb_layout::dates;
use lb_net::Url;

impl Call<'_> {
    /// The address of a link, to read or change its parts.
    fn link(&mut self) -> JsResult<Option<Url>> {
        let n = self.node()?;
        let s = self.s();
        Ok(attribute(&s.doc, n, "href").and_then(|h| s.resolve(h)))
    }

    fn change_link(&mut self, f: fn(&mut Url, &str)) -> JsResult<()> {
        let (n, v) = (self.node()?, self.str(0)?);
        if let Some(mut u) = self.link()? {
            f(&mut u, &v);
            change::set_attribute(self.cx, &self.w, n, "href", Some(&u.to_string()))?;
        }
        Ok(())
    }

    /// Where the selection of a field starts and ends, in UTF-16.
    fn field_range(&mut self) -> JsResult<Option<(usize, usize)>> {
        let n = self.node()?;
        let mut s = self.s();
        if !is_text_field(&s.doc, n) {
            return Ok(None);
        }
        let f = s.field(n);
        let units = |b: usize| f.value.get(..b).map_or(0, |t| t.encode_utf16().count());
        let (a, b) = (units(f.selection.0), units(f.selection.1));
        Ok(Some((a.min(b), a.max(b))))
    }

    fn set_field_range(&mut self, a: usize, b: usize) -> JsResult<()> {
        let n = self.node()?;
        let mut s = self.s();
        if is_text_field(&s.doc, n) {
            let f = s.field(n);
            let (a, b) = (
                utf16_to_byte(&f.value, a),
                utf16_to_byte(&f.value, b.max(a)),
            );
            f.selection = (a, b);
            if s.style_state.focus == Some(n) {
                s.place_caret(n);
            }
            s.stale_paint = true;
        }
        Ok(())
    }

    fn picture(&mut self) -> JsResult<Option<(f32, f32)>> {
        let n = self.node()?;
        let s = self.s();
        let Some((key, density)) = s.shown.of_node.get(&n) else {
            return Ok(None);
        };
        Ok(s.shown.images.get(key).and_then(Slot::ready).map(|p| {
            (
                p.width.unwrap_or_default() / density,
                p.height.unwrap_or_default() / density,
            )
        }))
    }

    /// `width` and `height`: what it takes up, or what its attribute says.
    fn side(&mut self, wide: bool) -> JsResult<f32> {
        let n = self.node()?;
        let shown = {
            let mut s = self.s();
            s.relayout();
            s.layout.metrics(n).map(|m| {
                if wide {
                    m.client.width
                } else {
                    m.client.height
                }
            })
        };
        if let Some(v) = shown {
            return Ok(v.round());
        }
        let own = get_int(self, if wide { "width" } else { "height" }, -1)?;
        if own >= 0 {
            return Ok(own as f32);
        }
        Ok(self
            .picture()?
            .map_or(0.0, |p| if wide { p.0 } else { p.1 }))
    }

    /// The closest one around with that tag.
    fn around(&mut self, name: &str) -> JsResult<Option<NodeId>> {
        let n = self.node()?;
        let s = self.s();
        Ok(s.doc.ancestors(n).find(|a| tag(&s.doc, *a) == name))
    }

    fn new_child(&mut self, name: &str, at: i32, kind: Kind) -> JsResult<NodeId> {
        let n = self.node()?;
        let list = self.list("HTMLCollection", kind)?;
        let before = match u32::try_from(at) {
            Ok(i) => {
                let v = self.cx.get(list, PropKey::Index(i))?;
                super::core::node_of(self.cx, v)
            }
            Err(_) => None,
        };
        let (new, into) = {
            let mut s = self.s();
            let new = s.doc.create_element(name);
            let body = s
                .doc
                .children(n)
                .filter(|c| tag(&s.doc, *c) == "tbody")
                .last();
            let into = match before.and_then(|b| s.doc.parent(b)) {
                Some(p) => p,
                None if name == "tr" && tag(&s.doc, n) == "table" => match body {
                    Some(b) => b,
                    None => {
                        let b = s.doc.create_element("tbody");
                        s.doc.append(n, b);
                        b
                    }
                },
                None => n,
            };
            (new, into)
        };
        change::insert(self.cx, &self.w, into, new, before)?;
        Ok(new)
    }

    fn open_dialog(&mut self, modal: bool) -> JsResult<()> {
        let n = self.node()?;
        if modal {
            self.w.web.modals.borrow_mut().push(n);
        }
        change::set_attribute(self.cx, &self.w, n, "open", Some(""))
    }
}

/// `value`, `form` and what all controls have.
macro_rules! control {
    ($s:ident $c:ident) => {
        members!($s $c
            text "name" = "name";
            flag "disabled" = "disabled", "required" = "required";
            get "form" { let n = $c.node()?; $c.s().doc.form_owner(n) }
            get "willValidate" { let n = $c.node()?; $c.s().is_validated(n) }
            get "validationMessage" { let n = $c.node()?; $c.s().complaint(n) }
            get "validity" { $c.node()?; let me = $c.me; $c.of_element("validity", "ValidityState", me)? }
            fun "setCustomValidity" 1 {
                let (n, v) = ($c.node()?, $c.str(0)?);
                let mut s = $c.s();
                s.said.entry(n).or_default().message = v;
                s.stale_style = true;
            }
            fun "checkValidity" 0 { let n = $c.node()?; $c.page().check(n, false) }
            fun "reportValidity" 0 { let n = $c.node()?; $c.page().check(n, true) }
            get "labels" { let n = $c.node()?; $c.labels(n)? }
        );
    };
}
macro_rules! writable {
    ($s:ident $c:ident) => {
        members!($s $c
            text "placeholder" = "placeholder", "autocomplete" = "autocomplete";
            flag "readOnly" = "readonly";
            int "maxLength" = "maxlength" or -1, "minLength" = "minlength" or -1;
            rw "selectionStart" { $c.field_range()?.map(|r| r.0) } { let a = $c.index(0)?; let b = $c.field_range()?.map_or(a, |r| r.1); $c.set_field_range(a, b.max(a))?; }
            rw "selectionEnd" { $c.field_range()?.map(|r| r.1) } { let b = $c.index(0)?; let a = $c.field_range()?.map_or(b, |r| r.0); $c.set_field_range(a.min(b), b)?; }
            rw "selectionDirection" { "none" } { let _ = $c; }
            fun "setSelectionRange" 2 { let (a, b) = ($c.index(0)?, $c.index(1)?); $c.set_field_range(a, b)?; }
            fun "select" 0 { $c.set_field_range(0, usize::MAX)?; let n = $c.node()?; $c.page().focus(Some(n), false); }
            fun "setRangeText" 1 {
                let (t, r) = ($c.str(0)?, $c.field_range()?.unwrap_or_default());
                let (a, b) = if $c.a.len() > 2 { ($c.index(1)?, $c.index(2)?) } else { r };
                let n = $c.node()?;
                let mut v = $c.s().value_of(n);
                let (x, y) = (utf16_to_byte(&v, a), utf16_to_byte(&v, b.max(a)));
                v.replace_range(x..y, &t);
                $c.s().set_value(n, &v);
            }
        );
    };
}
/// An address that is made of parts: `<a>` and `<area>`.
macro_rules! address {
    ($s:ident $c:ident) => {
        members!($s $c
            link "href" = "href";
            text "target" = "target", "download" = "download", "rel" = "rel", "hreflang" = "hreflang", "type" = "type",
                "referrerPolicy" = "referrerpolicy", "ping" = "ping";
            get "relList" { super::node::tokens($c, "rel")? }
            fun "toString" 0 { get_link($c, "href")? }
            get "origin" { $c.link()?.map_or(String::new(), |u| u.origin().to_string()) }
            rw "protocol" { $c.link()?.map_or(":".into(), |u| format!("{}:", u.scheme())) } { $c.change_link(|u, v| u.set_protocol(v))?; }
            rw "username" { $c.link()?.map_or(String::new(), |u| u.username().into()) } { $c.change_link(|u, v| u.set_username(v))?; }
            rw "password" { $c.link()?.map_or(String::new(), |u| u.password().into()) } { $c.change_link(|u, v| u.set_password(v))?; }
            rw "host" { $c.link()?.map_or(String::new(), |u| u.host_and_port()) } { $c.change_link(|u, v| u.set_host(v))?; }
            rw "hostname" { $c.link()?.map_or(String::new(), |u| u.hostname()) } { $c.change_link(|u, v| u.set_hostname(v))?; }
            rw "port" { $c.link()?.and_then(|u| u.port()).map_or(String::new(), |p| p.to_string()) } { $c.change_link(|u, v| u.set_port(v))?; }
            rw "pathname" { $c.link()?.map_or(String::new(), |u| u.path()) } { $c.change_link(|u, v| u.set_path(v))?; }
            rw "search" { $c.link()?.map_or(String::new(), |u| super::net::with_mark('?', u.query())) } { $c.change_link(|u, v| u.set_query(v))?; }
            rw "hash" { $c.link()?.map_or(String::new(), |u| super::net::with_mark('#', u.fragment())) } { $c.change_link(|u, v| u.set_fragment(v))?; }
        );
    };
}
/// Of sound and video: there is none yet, and it says so instead of leaving whoever asks waiting.
macro_rules! media {
    ($s:ident $c:ident) => {
        members!($s $c
            link "src" = "src";
            text "preload" = "preload", "crossOrigin" = "crossorigin";
            flag "autoplay" = "autoplay", "loop" = "loop", "controls" = "controls", "defaultMuted" = "muted";
            rw "muted" { let v = $c.field("muted")?; $c.cx.truthy(v) } { let v = $c.yes(0); $c.set_field("muted", v)?; }
            rw "volume" { let v = $c.field("volume")?; if v.is_undefined() { Value::int(1) } else { v } } { let v = $c.arg(0); $c.set_field("volume", v)?; }
            rw "currentTime" { 0 } { let _ = $c; }
            rw "playbackRate" { 1 } { let _ = $c; }
            get "duration" { f64::NAN }
            get "paused" { true }
            get "ended" { false }
            get "seeking" { false }
            get "readyState" { 0 }
            get "networkState" { 3 }
            get "currentSrc" { get_link($c, "src")? }
            get "error" { None::<bool> }
            fun "load" 0 { }
            fun "pause" 0 { }
            fun "canPlayType" 1 { "" }
            fun "play" 0 { super::window::refused($c, "NotSupportedError", "The element has no supported sources.")? }
        );
    };
}

fn kind_of(c: &mut Call) -> JsResult<String> {
    let n = c.node()?;
    Ok(input_type(&c.s().doc, n))
}

pub fn classes(t: &mut Table) {
    class!(t, "HTMLAnchorElement", "HTMLElement", |c| {
        text "name" = "name";
        rw "text" { let n = c.node()?; c.s().doc.text(n) } { let (n, v) = (c.node()?, c.str(0)?); let x = c.s().doc.create_text(&v); change::replace_children(c.cx, &c.w, n, Some(x))?; }
    } + address);
    class!(t, "HTMLAreaElement", "HTMLElement", |c| { text "alt" = "alt", "coords" = "coords", "shape" = "shape"; } + address);
    class!(t, "HTMLImageElement", "HTMLElement", |c| {
        link "src" = "src";
        text "alt" = "alt", "srcset" = "srcset", "sizes" = "sizes", "useMap" = "usemap", "loading" = "loading",
            "decoding" = "decoding", "referrerPolicy" = "referrerpolicy", "name" = "name", "fetchPriority" = "fetchpriority";
        flag "isMap" = "ismap";
        rw "crossOrigin" { let n = c.node()?; attribute(&c.s().doc, n, "crossorigin").map(str::to_string) } { set_text(c, "crossorigin")?; }
        rw "width" { c.side(true)? } { set_text(c, "width")?; }
        rw "height" { c.side(false)? } { set_text(c, "height")?; }
        get "naturalWidth" { c.picture()?.map_or(0.0, |p| p.0.round()) }
        get "naturalHeight" { c.picture()?.map_or(0.0, |p| p.1.round()) }
        get "complete" {
            let n = c.node()?;
            let s = c.s();
            s.shown.of_node.get(&n).is_none_or(|(k, _)| !s.shown.images.get(k).is_some_and(Slot::is_loading))
        }
        get "currentSrc" { let n = c.node()?; c.s().shown.of_node.get(&n).map(|k| k.0.clone()).unwrap_or_default() }
        fun "decode" 0 { super::window::decoded(c)? }
    });
    class!(t, "Image", "HTMLImageElement", |c| {
        new 0 {
            let n = c.s().doc.create_element("img");
            for (i, k) in ["width", "height"].iter().enumerate() {
                if let Some(v) = c.opt_str(i)? { c.s().doc.set_attribute(n, k, &v); }
            }
            n
        }
    });
    class!(t, "HTMLInputElement", "HTMLElement", |c| {
        text "defaultValue" = "value", "accept" = "accept", "alt" = "alt", "max" = "max", "min" = "min",
            "pattern" = "pattern", "step" = "step", "formAction" = "formaction", "formMethod" = "formmethod",
            "formTarget" = "formtarget", "capture" = "capture";
        link "src" = "src";
        flag "defaultChecked" = "checked", "multiple" = "multiple", "formNoValidate" = "formnovalidate";
        int "size" = "size" or 20;
        rw "type" { kind_of(c)? } { set_text(c, "type")?; }
        rw "value" { let n = c.node()?; c.s().value_of(n) } {
            let (n, v) = (c.node()?, c.null_str(0)?.unwrap_or_default());
            if matches!(kind_of(c)?.as_str(), "checkbox" | "radio" | "hidden" | "submit" | "button" | "reset" | "image") {
                change::set_attribute(c.cx, &c.w, n, "value", Some(&v))?;
            } else if kind_of(c)? == "file" && !v.is_empty() {
                return c.fail("InvalidStateError", "A script can only empty the files of a field");
            } else {
                c.s().set_value(n, &v);
            }
        }
        rw "checked" { let n = c.node()?; c.s().is_checked(n) } { let (n, v) = (c.node()?, c.yes(0)); c.s().set_checked(n, v); }
        rw "indeterminate" { let n = c.node()?; c.s().style_state.indeterminate.contains(&n) } {
            let (n, v) = (c.node()?, c.yes(0));
            let mut s = c.s();
            if v { s.style_state.indeterminate.insert(n); } else { s.style_state.indeterminate.remove(&n); }
            s.stale_style = true;
        }
        rw "valueAsNumber" { let n = c.node()?; c.s().number_of(n).unwrap_or(f64::NAN) } {
            let (n, kind) = (c.node()?, kind_of(c)?);
            let v = c.cx.to_number(c.arg(0))?;
            if dates::steps(&kind).is_none() { return c.fail("InvalidStateError", "This field is not of numbers"); }
            c.s().set_value(n, &dates::text(&kind, v));
        }
        rw "valueAsDate" {
            let (n, kind) = (c.node()?, kind_of(c)?);
            let v = c.s().number_of(n).filter(|_| matches!(kind.as_str(), "date" | "month" | "week" | "time"));
            match v {
                None => Value::NULL,
                Some(v) => {
                    let v = if kind == "month" { dates::days_of(1970 + (v as i64).div_euclid(12), (v as i64).rem_euclid(12) + 1, 1) as f64 * dates::DAY } else { v };
                    let g = c.cx.global();
                    let date = c.cx.get_str(g, "Date")?;
                    c.cx.construct(date, &[Value::number(v)])?
                }
            }
        } {
            let (n, kind, v) = (c.node()?, kind_of(c)?, c.arg(0));
            if !matches!(kind.as_str(), "date" | "month" | "week" | "time") { return c.fail("InvalidStateError", "This field is not of dates"); }
            let v = if v.is_nullish() { f64::NAN } else { c.cx.to_number(v)? };
            let v = if kind == "month" && v.is_finite() { let (y, m, _) = dates::date_of((v / dates::DAY).floor() as i64); ((y - 1970) * 12 + m - 1) as f64 } else { v };
            c.s().set_value(n, &dates::text(&kind, v));
        }
        rw "files" { let n = c.node()?; if kind_of(c)? == "file" { Some(c.files_of(n)?) } else { None } } { if kind_of(c)? == "file" { c.set_files()?; } }
        get "list" {
            let n = c.node()?;
            let s = c.s();
            attribute(&s.doc, n, "list").and_then(|i| s.doc.by_id(i))
        }
        fun "stepUp" 0 { step(c, 1.0)?; }
        fun "stepDown" 0 { step(c, -1.0)?; }
        fun "showPicker" 0 { show_picker(c)?; }
    } + control + writable);
    super::transfer::classes(t);
    class!(t, "HTMLTextAreaElement", "HTMLElement", |c| {
        text "wrap" = "wrap";
        int "rows" = "rows" or 2, "cols" = "cols" or 20;
        get "type" { "textarea" }
        get "textLength" { let n = c.node()?;  c.s().value_of(n).encode_utf16().count() }
        rw "value" { let n = c.node()?; c.s().value_of(n) } { let (n, v) = (c.node()?, c.null_str(0)?.unwrap_or_default()); c.s().set_value(n, &v); }
        rw "defaultValue" { let n = c.node()?; c.s().doc.text(n) } {
            let (n, v) = (c.node()?, c.str(0)?);
            let x = c.s().doc.create_text(&v);
            change::replace_children(c.cx, &c.w, n, Some(x))?;
        }
    } + control + writable);
    class!(t, "HTMLSelectElement", "HTMLElement", |c| {
        flag "multiple" = "multiple";
        int "size" = "size" or 0;
        text "autocomplete" = "autocomplete";
        get "type" { let n = c.node()?; if has_attribute(&c.s().doc, n, "multiple") { "select-multiple" } else { "select-one" } }
        get "options" { let n = c.node()?; c.same_list("options", "HTMLOptionsCollection", Kind::Options(n))? }
        get "selectedOptions" { let n = c.node()?; c.same_list("selectedOptions", "HTMLCollection", Kind::Selected(n))? }
        rw "length" { let n = c.node()?; crate::forms::options(&c.s().doc, n).len() } {
            let (n, k) = (c.node()?, c.index(0)?);
            let all = crate::forms::options(&c.s().doc, n);
            for o in all.into_iter().skip(k) { change::remove(c.cx, &c.w, o)?; }
        }
        rw "selectedIndex" {
            let n = c.node()?;
            let s = c.s();
            let first = s.selected(n).first().copied();
            crate::forms::options(&s.doc, n).iter().position(|o| Some(*o) == first).map_or(-1, |i| i as i32)
        } {
            let (n, i) = (c.node()?, c.int(0)?);
            let mut s = c.s();
            let o = usize::try_from(i).ok().and_then(|i| crate::forms::options(&s.doc, n).get(i).copied());
            s.select_option(n, o);
        }
        rw "value" { let n = c.node()?; c.s().value_of(n) } {
            let (n, v) = (c.node()?, c.str(0)?);
            let mut s = c.s();
            let o = crate::forms::options(&s.doc, n).into_iter().find(|o| s.option_value(*o) == v);
            s.select_option(n, o);
        }
        fun "showPicker" 0 { show_picker(c)?; }
        fun "add" 1 { let (n, o, b) = (c.node()?, c.node_arg(0)?, super::core::node_of(c.cx, c.arg(1))); change::insert(c.cx, &c.w, n, o, b)?; }
        fun "item" 1 { let (n, i) = (c.node()?, c.index(0)?); crate::forms::options(&c.s().doc, n).get(i).copied() }
        fun "remove" 0 {
            let n = c.node()?;
            let gone = if c.a.is_empty() { Some(n) } else { let i = c.index(0)?; crate::forms::options(&c.s().doc, n).get(i).copied() };
            if let Some(g) = gone { change::remove(c.cx, &c.w, g)?; }
        }
    } + control);
    class!(t, "HTMLOptionElement", "HTMLElement", |c| {
        flag "disabled" = "disabled", "defaultSelected" = "selected";
        rw "value" { let n = c.node()?; c.s().option_value(n) } { set_text(c, "value")?; }
        rw "text" { let n = c.node()?; let t = c.s().doc.text(n); t.split_ascii_whitespace().collect::<Vec<_>>().join(" ") } {
            let (n, v) = (c.node()?, c.str(0)?);
            let x = c.s().doc.create_text(&v);
            change::replace_children(c.cx, &c.w, n, Some(x))?;
        }
        rw "label" { let l = get_text(c, "label")?; if l.is_empty() { let n = c.node()?; c.s().doc.text(n).trim().to_string() } else { l } } { set_text(c, "label")?; }
        rw "selected" {
            let n = c.node()?;
            let s = c.s();
            let select = s.doc.ancestors(n).find(|a| tag(&s.doc, *a) == "select");
            match select { Some(x) => s.selected(x).contains(&n), None => has_attribute(&s.doc, n, "selected") }
        } {
            let (n, v) = (c.node()?, c.yes(0));
            let mut s = c.s();
            let select = s.doc.ancestors(n).find(|a| tag(&s.doc, *a) == "select");
            match select {
                Some(x) if !has_attribute(&s.doc, x, "multiple") => s.select_option(x, v.then_some(n)),
                _ => { s.shown.checked.insert(n, v); s.stale_style = true; s.stale_layout = true; }
            }
        }
        get "index" { let n = c.node()?; let s = c.s(); let x = s.doc.ancestors(n).find(|a| tag(&s.doc, *a) == "select"); x.and_then(|x| crate::forms::options(&s.doc, x).iter().position(|o| *o == n)).unwrap_or(0) }
        get "form" { let n = c.node()?; c.s().doc.form_owner(n) }
    });
    class!(t, "Option", "HTMLOptionElement", |c| {
        new 0 {
            let (text, value) = (c.opt_str(0)?, c.opt_str(1)?);
            let (d, on) = (c.yes(2), c.yes(3));
            let mut s = c.s();
            let n = s.doc.create_element("option");
            if let Some(t) = text { let x = s.doc.create_text(&t); s.doc.append(n, x); }
            if let Some(v) = value { s.doc.set_attribute(n, "value", &v); }
            if d { s.doc.set_attribute(n, "selected", ""); }
            if on { s.shown.checked.insert(n, true); }
            n
        }
    });
    class!(t, "HTMLOptGroupElement", "HTMLElement", |c| { text "label" = "label"; flag "disabled" = "disabled"; });
    class!(t, "HTMLButtonElement", "HTMLElement", |c| {
        text "value" = "value", "formAction" = "formaction", "formMethod" = "formmethod";
        flag "formNoValidate" = "formnovalidate";
        rw "type" { kind_of(c)? } { set_text(c, "type")?; }
    } + control);
    class!(t, "HTMLFieldSetElement", "HTMLElement", |c| {
        get "type" { "fieldset" }
        get "elements" { let n = c.node()?; c.same_list("elements", "HTMLCollection", Kind::Of(n, &["input", "button", "select", "textarea"], ""))? }
    } + control);
    class!(t, "HTMLOutputElement", "HTMLElement", |c| {
        rw "value" { let n = c.node()?; c.s().doc.text(n) } { let (n, v) = (c.node()?, c.str(0)?); let x = c.s().doc.create_text(&v); change::replace_children(c.cx, &c.w, n, Some(x))?; }
    });
    class!(t, "HTMLLabelElement", "HTMLElement", |c| {
        text "htmlFor" = "for";
        get "control" { let n = c.node()?; c.s().labelled(n) }
        get "form" { let n = c.node()?; let s = c.s(); s.labelled(n).and_then(|l| s.doc.form_owner(l)) }
    });
    class!(t, "HTMLFormElement", "HTMLElement", |c| {
        exotic (FormFields)
        text "name" = "name", "target" = "target", "acceptCharset" = "accept-charset", "autocomplete" = "autocomplete", "rel" = "rel";
        flag "noValidate" = "novalidate";
        rw "action" { let n = c.node()?; let s = c.s(); attribute(&s.doc, n, "action").and_then(|a| s.resolve(a)).map_or_else(|| s.url.to_string(), |u| u.to_string()) } { set_text(c, "action")?; }
        rw "method" { let m = get_text(c, "method")?.to_ascii_lowercase(); if m == "post" || m == "dialog" { m } else { "get".into() } } { set_text(c, "method")?; }
        rw "enctype" { let m = get_text(c, "enctype")?; if m.is_empty() { "application/x-www-form-urlencoded".into() } else { m } } { set_text(c, "enctype")?; }
        get "elements" { let n = c.node()?; c.same_list("elements", "HTMLFormControlsCollection", Kind::Controls(n))? }
        get "length" { let n = c.node()?; c.s().controls(n).len() }
        fun "submit" 0 { let n = c.node()?; c.page().send_form(n, None); }
        fun "requestSubmit" 0 { let (n, b) = (c.node()?, c.opt_node_arg(0)?); c.page().submit(n, b); }
        fun "reset" 0 { let n = c.node()?; c.page().reset(n); }
        fun "checkValidity" 0 { let n = c.node()?; c.page().validate(n, false) }
        fun "reportValidity" 0 { let n = c.node()?; c.page().validate(n, true) }
    });
    class!(t, "HTMLScriptElement", "HTMLElement", |c| {
        link "src" = "src";
        text "type" = "type", "charset" = "charset", "integrity" = "integrity", "referrerPolicy" = "referrerpolicy";
        flag "defer" = "defer", "noModule" = "nomodule";
        rw "crossOrigin" { let n = c.node()?; attribute(&c.s().doc, n, "crossorigin").map(str::to_string) } { set_text(c, "crossorigin")?; }
        // Those that a script makes do not wait for each other, unless it says so.
        rw "async" { let n = c.node()?; let s = c.s(); has_attribute(&s.doc, n, "async") || !c.w.web.in_order.borrow().contains(&n) && !s.doc.script_started(n) } {
            let (n, v) = (c.node()?, c.yes(0));
            if v { c.w.web.in_order.borrow_mut().remove(&n); } else { c.w.web.in_order.borrow_mut().insert(n); }
            change::set_attribute(c.cx, &c.w, n, "async", v.then_some(""))?;
        }
        rw "text" { let n = c.node()?; c.s().doc.text(n) } { let (n, v) = (c.node()?, c.str(0)?); let x = c.s().doc.create_text(&v); change::replace_children(c.cx, &c.w, n, Some(x))?; }
        stat "supports" 1 { matches!(c.str(0)?.as_str(), "classic" | "module") }
    });
    class!(t, "HTMLStyleElement", "HTMLElement", |c| {
        text "media" = "media", "type" = "type";
        flag "disabled" = "disabled";
        get "sheet" { let n = c.node()?; super::style::sheet_object(c, n)? }
    });
    class!(t, "HTMLLinkElement", "HTMLElement", |c| {
        link "href" = "href";
        text "rel" = "rel", "media" = "media", "type" = "type", "as" = "as", "hreflang" = "hreflang", "sizes" = "sizes",
            "integrity" = "integrity", "referrerPolicy" = "referrerpolicy";
        flag "disabled" = "disabled";
        rw "crossOrigin" { let n = c.node()?; attribute(&c.s().doc, n, "crossorigin").map(str::to_string) } { set_text(c, "crossorigin")?; }
        get "relList" { super::node::tokens(c, "rel")? }
        get "sheet" { let n = c.node()?; super::style::sheet_object(c, n)? }
    });
    class!(t, "HTMLMetaElement", "HTMLElement", |c| { text "name" = "name", "content" = "content", "httpEquiv" = "http-equiv", "media" = "media"; });
    class!(t, "HTMLBaseElement", "HTMLElement", |c| { link "href" = "href"; text "target" = "target"; });
    class!(t, "HTMLTitleElement", "HTMLElement", |c| {
        rw "text" { let n = c.node()?; c.s().doc.text(n) } { let (n, v) = (c.node()?, c.str(0)?); let x = c.s().doc.create_text(&v); change::replace_children(c.cx, &c.w, n, Some(x))?; }
    });
    class!(t, "HTMLTemplateElement", "HTMLElement", |c| {
        text "shadowRootMode" = "shadowrootmode";
        get "content" { let n = c.node()?; c.s().doc.template_contents(n) }
    });
    class!(t, "HTMLSlotElement", "HTMLElement", |c| {
        text "name" = "name";
        fun "assignedNodes" 0 { let n = c.node()?; lb_css::assigned_nodes(&c.s().doc, n) }
        fun "assignedElements" 0 { let n = c.node()?; let s = c.s(); lb_css::assigned_nodes(&s.doc, n).into_iter().filter(|x| s.doc.element(*x).is_some()).collect::<Vec<_>>() }
    });
    class!(t, "HTMLDialogElement", "HTMLElement", |c| {
        flag "open" = "open";
        rw "returnValue" { let v = c.field("returnValue")?; if v.is_undefined() { c.cx.string("").into() } else { v } } { let v = c.arg(0); c.set_field("returnValue", v)?; }
        fun "show" 0 { c.open_dialog(false)?; }
        fun "showModal" 0 { c.open_dialog(true)?; }
        fun "close" 0 {
            let n = c.node()?;
            let v = c.arg(0);
            if !v.is_undefined() { c.set_field("returnValue", v)?; }
            c.w.web.modals.borrow_mut().retain(|m| *m != n);
            if has_attribute(&c.s().doc, n, "open") {
                change::set_attribute(c.cx, &c.w, n, "open", None)?;
                c.page().fire(Target::Node(n), Event::plain("close"));
            }
        }
    });
    class!(t, "HTMLDetailsElement", "HTMLElement", |c| { flag "open" = "open"; text "name" = "name"; });
    class!(t, "HTMLIFrameElement", "HTMLElement", |c| {
        link "src" = "src";
        text "srcdoc" = "srcdoc", "name" = "name", "allow" = "allow", "width" = "width", "height" = "height",
            "loading" = "loading", "referrerPolicy" = "referrerpolicy", "sandbox" = "sandbox";
        flag "allowFullscreen" = "allowfullscreen";
        // Its document cannot be touched from this one, not even if it is of the same origin.
        get "contentWindow" { let n = c.node()?; super::window::window_of(c, n)? }
        get "contentDocument" { None::<bool> }
    });
    class!(t, "HTMLMediaElement", "HTMLElement", |c| {
        num "HAVE_NOTHING" = 0, "HAVE_METADATA" = 1, "HAVE_CURRENT_DATA" = 2, "HAVE_FUTURE_DATA" = 3, "HAVE_ENOUGH_DATA" = 4;
    } + media);
    class!(t, "HTMLVideoElement", "HTMLMediaElement", |c| {
        link "poster" = "poster";
        int "width" = "width" or 0, "height" = "height" or 0;
        flag "playsInline" = "playsinline";
        get "videoWidth" { 0 }
        get "videoHeight" { 0 }
    });
    class!(t, "HTMLAudioElement", "HTMLMediaElement", |c| {});
    class!(t, "Audio", "HTMLAudioElement", |c| {
        new 0 { let src = c.opt_str(0)?; let mut s = c.s(); let n = s.doc.create_element("audio"); if let Some(v) = src { s.doc.set_attribute(n, "src", &v); } n }
    });
    class!(t, "HTMLSourceElement", "HTMLElement", |c| { link "src" = "src"; text "srcset" = "srcset", "sizes" = "sizes", "media" = "media", "type" = "type"; });
    class!(t, "HTMLProgressElement", "HTMLElement", |c| {
        rw "value" { get_text(c, "value")?.parse::<f64>().unwrap_or(0.0) } { set_text(c, "value")?; }
        rw "max" { get_text(c, "max")?.parse::<f64>().unwrap_or(1.0) } { set_text(c, "max")?; }
    });
    class!(t, "HTMLLIElement", "HTMLElement", |c| { int "value" = "value" or 0; });
    class!(t, "HTMLOListElement", "HTMLElement", |c| { int "start" = "start" or 1; flag "reversed" = "reversed"; text "type" = "type"; });
    class!(t, "HTMLTimeElement", "HTMLElement", |c| { text "dateTime" = "datetime"; });
    class!(t, "HTMLDataElement", "HTMLElement", |c| { text "value" = "value"; });
    class!(t, "HTMLTableElement", "HTMLElement", |c| {
        get "rows" { let n = c.node()?; c.same_list("rows", "HTMLCollection", Kind::Rows(n))? }
        get "tBodies" { let n = c.node()?; c.same_list("tBodies", "HTMLCollection", Kind::Of(n, &["tbody"], ""))? }
        get "tHead" { let n = c.node()?; let s = c.s(); s.doc.children(n).find(|x| tag(&s.doc, *x) == "thead") }
        get "tFoot" { let n = c.node()?; let s = c.s(); s.doc.children(n).find(|x| tag(&s.doc, *x) == "tfoot") }
        get "caption" { let n = c.node()?; let s = c.s(); s.doc.children(n).find(|x| tag(&s.doc, *x) == "caption") }
        fun "insertRow" 0 { let n = c.node()?; let i = if c.a.is_empty() { -1 } else { c.int(0)? }; c.new_child("tr", i, Kind::Rows(n))? }
        fun "deleteRow" 1 { let n = c.node()?; let i = c.int(0)?; nth_gone(c, Kind::Rows(n), i)?; }
        fun "createTBody" 0 { let n = c.node()?; let b = c.s().doc.create_element("tbody"); change::insert(c.cx, &c.w, n, b, None)?; b }
    });
    class!(t, "HTMLTableSectionElement", "HTMLElement", |c| {
        get "rows" { let n = c.node()?; c.same_list("rows", "HTMLCollection", Kind::Rows(n))? }
        fun "insertRow" 0 { let n = c.node()?; let i = if c.a.is_empty() { -1 } else { c.int(0)? }; c.new_child("tr", i, Kind::Rows(n))? }
        fun "deleteRow" 1 { let n = c.node()?; let i = c.int(0)?; nth_gone(c, Kind::Rows(n), i)?; }
    });
    class!(t, "HTMLTableRowElement", "HTMLElement", |c| {
        get "cells" { let n = c.node()?; c.same_list("cells", "HTMLCollection", Kind::Of(n, &["td", "th"], ""))? }
        get "rowIndex" {
            let (n, table) = (c.node()?, c.around("table")?);
            let s = c.s();
            table.and_then(|t| s.doc.subtree(t).filter(|x| tag(&s.doc, *x) == "tr").position(|r| r == n)).map_or(-1, |i| i as i32)
        }
        get "sectionRowIndex" { let n = c.node()?; let s = c.s(); s.doc.parent(n).and_then(|p| s.doc.children(p).filter(|x| tag(&s.doc, *x) == "tr").position(|r| r == n)).map_or(-1, |i| i as i32) }
        fun "insertCell" 0 { let n = c.node()?; let i = if c.a.is_empty() { -1 } else { c.int(0)? }; c.new_child("td", i, Kind::Of(n, &["td", "th"], ""))? }
        fun "deleteCell" 1 { let n = c.node()?; let i = c.int(0)?; nth_gone(c, Kind::Of(n, &["td", "th"], ""), i)?; }
    });
    class!(t, "HTMLTableCellElement", "HTMLElement", |c| {
        int "colSpan" = "colspan" or 1, "rowSpan" = "rowspan" or 1;
        text "headers" = "headers", "scope" = "scope", "abbr" = "abbr";
        get "cellIndex" { let n = c.node()?; let s = c.s(); s.doc.parent(n).and_then(|p| s.doc.children(p).filter(|x| s.doc.element(*x).is_some()).position(|r| r == n)).map_or(-1, |i| i as i32) }
    });
    super::canvas::classes(t);
}

fn nth_gone(c: &mut Call, kind: Kind, i: i32) -> JsResult<()> {
    let l = c.list("HTMLCollection", kind)?;
    let len = c.cx.get_str(l, "length")?.as_number().unwrap_or(0.0) as i32;
    let i = if i < 0 { len - 1 } else { i };
    let v = c.cx.get(l, PropKey::Index(i.max(0) as u32))?;
    match super::core::node_of(c.cx, v) {
        Some(n) => change::remove(c.cx, &c.w, n),
        None => c.fail("IndexSizeError", "There is no such row or cell"),
    }
}

fn step(c: &mut Call, sign: f64) -> JsResult<()> {
    let n = c.node()?;
    let k = if c.a.is_empty() { 1.0 } else { c.real(0)? };
    let kind = kind_of(c)?;
    let limits = c.s().limits(n).filter(|l| l.step.is_some());
    let Some(l) = limits else {
        return c.fail("InvalidStateError", "This field does not have steps");
    };
    let mut s = c.s();
    if let Some(v) = l.stepped(s.number_of(n), sign * k) {
        s.set_value(n, &dates::text(&kind, v));
    }
    Ok(())
}

fn show_picker(c: &mut Call) -> JsResult<()> {
    let n = c.node()?;
    if c.s().is_off(n) {
        return c.fail("InvalidStateError", "The control is disabled");
    }
    if !c.w.user_active() {
        return c.fail(
            "NotAllowedError",
            "It can only be opened when the person does something",
        );
    }
    let kind = kind_of(c)?;
    c.page().focus(Some(n), false);
    if kind == "file" {
        c.page().ask_files(n);
    } else {
        c.page().open_popup(n);
    }
    Ok(())
}

/// `form.email` and `form[0]` are its controls.
struct FormFields;
impl lb_js::Exotic for FormFields {
    fn get_own(
        &self,
        cx: &mut lb_js::Cx,
        o: lb_js::Object,
        k: PropKey,
    ) -> JsResult<Option<lb_js::PropDesc>> {
        if matches!(k, PropKey::Sym(_)) || cx.has_ordinary(o, k, true) {
            return Ok(None);
        }
        let v = cx.key_value(k);
        let name = cx.to_rust_string(v)?;
        let Some(obj) = cx.host::<super::core::Obj>(o) else {
            return Ok(None);
        };
        let super::core::Data::Node(n) = obj.data else {
            return Ok(None);
        };
        let w = obj.w.clone();
        let found = {
            let s = w.state.borrow();
            let all = s.controls(n);
            match k {
                PropKey::Index(i) => all.get(i as usize).copied(),
                _ => all.into_iter().find(|x| {
                    ["id", "name"]
                        .iter()
                        .any(|a| attribute(&s.doc, *x, a) == Some(&name))
                }),
            }
        };
        match found {
            Some(x) => Ok(Some(lb_js::PropDesc::data(
                super::node::wrap(cx, &w, x)?.into(),
                false,
                false,
                true,
            ))),
            None => Ok(None),
        }
    }
}
