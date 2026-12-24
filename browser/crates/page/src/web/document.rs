//! `document`, and the other documents that a script can make.
use super::{
    change,
    core::{Call, Data, Table, class, members},
    event::EventData,
    lists::Kind,
    node::{by_name, clone, handlers, parent_node, wrap},
};
use crate::{
    load::Phase,
    protocol::ToShell,
    state::{attribute, tag},
};
use lb_dom::{Namespace, NodeData, NodeId, QuirksMode};
use lb_html::{Options, Step};
use lb_js::{Exotic, JsResult, Object, PropDesc, PropKey, Value};

impl Call<'_> {
    fn root(&mut self) -> JsResult<NodeId> {
        let n = self.node()?;
        match self.s().doc.node(n).data {
            NodeData::Document => Ok(n),
            _ => Ok(self.s().doc.root()),
        }
    }

    /// `<html>`, or `<head>` and `<body>` inside of it.
    fn part(&mut self, name: Option<&str>) -> JsResult<Option<NodeId>> {
        let n = self.root()?;
        let s = self.s();
        let html = s.doc.children(n).find(|c| s.doc.element(*c).is_some());
        Ok(match name {
            None => html,
            Some(name) => html.and_then(|h| s.doc.children(h).find(|c| tag(&s.doc, *c) == name)),
        })
    }

    fn new_document(&mut self, html: Option<&str>) -> JsResult<NodeId> {
        let mut s = self.s();
        let top = s.doc.create(NodeData::Document);
        if let Some(html) = html {
            let other = lb_html::parse_str(html, &Options::default());
            let copy = s.doc.import(&other, other.root(), true);
            let all: Vec<NodeId> = s.doc.children(copy).collect();
            for n in all {
                s.doc.append(top, n);
                let scripts: Vec<NodeId> = s
                    .doc
                    .subtree(n)
                    .filter(|x| tag(&s.doc, *x) == "script")
                    .collect();
                scripts
                    .into_iter()
                    .for_each(|x| s.doc.set_script_started(x, true));
            }
        }
        Ok(top)
    }

    /// `document.write`: into the parser that is reading the page. After that there is nowhere to write.
    fn write(&mut self, end: &str) -> JsResult<()> {
        let mut text = String::new();
        for i in 0..self.a.len() {
            text += &self.str(i)?;
        }
        text += end;
        let mut next: &str = &text;
        loop {
            let step = {
                let mut l = self.w.loader.borrow_mut();
                let parsing = l.phase == Phase::Parsing;
                match &mut l.parser {
                    Some(p) if parsing && p.can_write() => {
                        p.write(&mut self.w.state.borrow_mut().doc, next)
                    }
                    _ => {
                        drop(l);
                        self.s().console(
                            2,
                            "document.write() no se admite cuando la página ya se leyó.",
                        );
                        return Ok(());
                    }
                }
            };
            next = "";
            let Step::Script(n) = step else { return Ok(()) };
            let waits = self.page().prepare(n, true);
            let mut l = self.w.loader.borrow_mut();
            if waits {
                l.block(n);
                return Ok(());
            }
            if let Some(p) = &mut l.parser {
                p.script_done();
            }
        }
    }

    fn walker(&mut self, class: &str) -> JsResult<Object> {
        let root = self.arg(0);
        self.node_arg(0)?;
        let show = if self.arg(1).is_undefined() {
            Value::number(4_294_967_295.0)
        } else {
            Value::number(self.num(1)?)
        };
        let filter = self.arg(2);
        let o = self.make(class, Data::Plain)?;
        if let Some(d) = self.cx.host_mut::<super::core::Obj>(o) {
            d.fields = vec![
                ("root", root),
                ("currentNode", root),
                ("whatToShow", show),
                ("filter", filter),
                ("before", Value::TRUE),
            ];
        }
        Ok(o)
    }

    fn current(&mut self) -> JsResult<NodeId> {
        let v = self.field("currentNode")?;
        super::core::node_of(self.cx, v).ok_or(lb_js::Error::Throw(Value::NULL))
    }

    /// 1 it is wanted, 2 neither it nor what is inside, 3 not it.
    fn accepts(&mut self, n: NodeId) -> JsResult<u32> {
        let v = self.field("whatToShow")?;
        let show = self.cx.to_uint32(v)?;
        let bit = match self.s().doc.node(n).data {
            NodeData::Element(_) => 1,
            NodeData::Text(_) => 4,
            NodeData::ProcessingInstruction { .. } => 0x40,
            NodeData::Comment(_) => 0x80,
            NodeData::Document => 0x100,
            NodeData::Doctype { .. } => 0x200,
            NodeData::Fragment => 0x400,
        };
        if show & bit == 0 {
            return Ok(3);
        }
        let f = self.field("filter")?;
        let Some(o) = f.as_object() else { return Ok(1) };
        let f = if self.cx.is_callable(f) {
            f
        } else {
            self.cx.get_str(o, "acceptNode")?
        };
        let w = self.w.clone();
        let node = wrap(self.cx, &w, n)?;
        let r = self.cx.call(f, o.into(), &[node.into()])?;
        self.cx.to_uint32(r)
    }

    /// The next one, or the one before, in the order of the document. `into`: entering what is refused with 2.
    fn walk(&mut self, back: bool, into: bool) -> JsResult<Option<NodeId>> {
        let v = self.field("root")?;
        let root = super::core::node_of(self.cx, v);
        let start = self.current()?;
        let mut at = start;
        let mut skip = false;
        loop {
            let next = {
                let s = self.s();
                let d = &s.doc;
                if back {
                    if Some(at) == root {
                        None
                    } else if let Some(p) = d.previous_sibling(at) {
                        let mut x = p;
                        while let Some(l) = d.last_child(x) {
                            x = l;
                        }
                        Some(x)
                    } else {
                        d.parent(at)
                    }
                } else if let Some(f) = d.first_child(at).filter(|_| !skip) {
                    Some(f)
                } else {
                    let mut x = Some(at);
                    loop {
                        match x {
                            Some(y) if Some(y) == root => break None,
                            Some(y) => match d.next_sibling(y) {
                                Some(n) => break Some(n),
                                None => x = d.parent(y),
                            },
                            None => break None,
                        }
                    }
                }
            };
            let Some(n) = next else { return Ok(None) };
            self.cx.poll()?;
            let verdict = self.accepts(n)?;
            if verdict == 1 {
                let w = self.w.clone();
                let o = wrap(self.cx, &w, n)?;
                self.set_field("currentNode", o)?;
                return Ok(Some(n));
            }
            skip = verdict == 2 && !into;
            at = n;
        }
    }

    /// To a relative: the first that is wanted.
    fn step(
        &mut self,
        how: fn(&lb_dom::Document, NodeId) -> Option<NodeId>,
        again: fn(&lb_dom::Document, NodeId) -> Option<NodeId>,
    ) -> JsResult<Option<NodeId>> {
        let v = self.field("root")?;
        let root = super::core::node_of(self.cx, v);
        let at = self.current()?;
        // It does not go out of its root.
        let inside = |s: &crate::state::State, n: NodeId| {
            Some(n) == root || s.doc.ancestors(n).any(|a| Some(a) == root)
        };
        let mut next = {
            let s = self.s();
            how(&s.doc, at).filter(|n| inside(&s, *n))
        };
        while let Some(n) = next {
            if self.accepts(n)? == 1 {
                let w = self.w.clone();
                let o = wrap(self.cx, &w, n)?;
                self.set_field("currentNode", o)?;
                return Ok(Some(n));
            }
            next = again(&self.s().doc, n);
        }
        Ok(None)
    }
}

/// `document.formName`: the forms, images and the like that have that name.
struct Named;
impl Exotic for Named {
    fn get_own(&self, cx: &mut lb_js::Cx, o: Object, k: PropKey) -> JsResult<Option<PropDesc>> {
        let PropKey::Str(t) = k else { return Ok(None) };
        if cx.has_ordinary(o, k, true) {
            return Ok(None);
        }
        let name = cx.text(t).to_string();
        let Some(w) = cx.host::<super::core::Obj>(o).map(|o| o.w.clone()) else {
            return Ok(None);
        };
        let found = {
            let s = w.state.borrow();
            let Some(first) = s
                .doc
                .by_id(&name)
                .into_iter()
                .chain(w.web.named(&s.doc, &name))
                .next()
            else {
                return Ok(None);
            };
            (matches!(
                tag(&s.doc, first),
                "form" | "img" | "iframe" | "embed" | "object"
            ) && (attribute(&s.doc, first, "name") == Some(&name)
                || tag(&s.doc, first) == "object"))
                .then_some(first)
        };
        match found {
            Some(n) => Ok(Some(PropDesc::data(
                wrap(cx, &w, n)?.into(),
                true,
                false,
                true,
            ))),
            None => Ok(None),
        }
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "Document", "Node", |c| {
        exotic (Named)
        new 0 { c.new_document(None)? }
        get "documentElement" { c.part(None)? }
        get "head" { c.part(Some("head"))? }
        rw "body" { c.part(Some("body"))? } {
            let (html, old, new) = (c.part(None)?, c.part(Some("body"))?, c.node_arg(0)?);
            if let Some(h) = html {
                if let Some(o) = old { change::remove(c.cx, &c.w, o)?; }
                change::insert(c.cx, &c.w, h, new, None)?;
            }
        }
        fun "getAnimations" 0 { super::animation::all_of(c, None, true)? }
        get "timeline" {
            let old = c.field("timeline")?;
            if old.is_undefined() {
                let o = c.make("DocumentTimeline", Data::Plain)?;
                c.set_field("timeline", o)?;
                o.into()
            } else { old }
        }
        get "doctype" { let n = c.root()?; let s = c.s(); s.doc.children(n).find(|x| matches!(s.doc.node(*x).data, NodeData::Doctype { .. })) }
        rw "title" {
            let n = c.root()?;
            let s = c.s();
            let t = s.doc.subtree(n).find(|x| tag(&s.doc, *x) == "title").map(|t| s.doc.text(t)).unwrap_or_default();
            t.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        } {
            let (n, v) = (c.root()?, c.str(0)?);
            let old = { let s = c.s(); s.doc.subtree(n).find(|x| tag(&s.doc, *x) == "title") };
            let on = match (old, c.part(Some("head"))?) {
                (Some(t), _) => Some(t),
                (None, Some(h)) => { let t = c.s().doc.create_element("title"); change::insert(c.cx, &c.w, h, t, None)?; Some(t) }
                _ => None,
            };
            let x = c.s().doc.create_text(&v);
            if let Some(o) = on { change::replace_children(c.cx, &c.w, o, Some(x))?; }
        }
        get "URL" { c.s().url.to_string() }
        get "documentURI" { c.s().url.to_string() }
        get "compatMode" { if c.s().doc.quirks == QuirksMode::Quirks { "BackCompat" } else { "CSS1Compat" } }
        get "characterSet" { c.s().encoding }
        get "charset" { c.s().encoding }
        get "inputEncoding" { c.s().encoding }
        get "contentType" { "text/html" }
        get "readyState" { let p = c.w.loader.borrow().phase; if c.node()? == c.s().doc.root() { p.name() } else { "complete" } }
        get "referrer" { c.w.web.referrer.borrow().clone() }
        rw "domain" { c.s().url.hostname() } { let _ = c; }
        get "lastModified" { c.s().head.headers.get("last-modified").unwrap_or("01/01/1970 00:00:00").to_string() }
        get "defaultView" { if c.node()? == c.s().doc.root() { c.cx.global().into() } else { Value::NULL } }
        get "currentScript" { c.w.loader.borrow().current }
        get "scrollingElement" { let quirks = c.s().doc.quirks == QuirksMode::Quirks; c.part(quirks.then_some("body"))? }
        get "hidden" { !c.s().view.visible }
        get "visibilityState" { if c.s().view.visible { "visible" } else { "hidden" } }
        get "activeElement" { let f = c.s().style_state.focus; match f { Some(f) => Some(f), None => c.part(Some("body"))? } }
        get "location" { let g = c.cx.global(); c.cx.get_str(g, "location")? }
        get "implementation" { c.make("DOMImplementation", Data::Plain)? }
        get "fonts" { c.w.web.single(c.cx, "FontFaceSet")? }
        get "fullscreenElement" { None::<NodeId> }
        get "fullscreenEnabled" { false }
        get "pointerLockElement" { None::<NodeId> }
        get "pictureInPictureElement" { None::<NodeId> }
        get "designMode" { "off" }
        rw "cookie" { if c.s().rights().scheme().starts_with("http") { c.s().cookies() } else { String::new() } } {
            let t = c.str(0)?;
            let s = c.s();
            s.host.send(ToShell::SetCookie { document: s.id, text: t });
        }
        get "styleSheets" { super::style::sheets(c)? }
        rw "adoptedStyleSheets" { super::node::adopted(c)? } { super::node::adopt(c)?; }
        get "forms" { let n = c.root()?; c.same_list("forms", "HTMLCollection", Kind::Of(n, &["form"], ""))? }
        get "images" { let n = c.root()?; c.same_list("images", "HTMLCollection", Kind::Of(n, &["img"], ""))? }
        get "links" { let n = c.root()?; c.same_list("links", "HTMLCollection", Kind::Of(n, &["a", "area"], "href"))? }
        get "scripts" { let n = c.root()?; c.same_list("scripts", "HTMLCollection", Kind::Of(n, &["script"], ""))? }
        get "anchors" { let n = c.root()?; c.same_list("anchors", "HTMLCollection", Kind::Of(n, &["a"], "name"))? }
        get "embeds" { let n = c.root()?; c.same_list("embeds", "HTMLCollection", Kind::Of(n, &["embed"], ""))? }
        get "all" { let n = c.root()?; c.make("HTMLAllCollection", Data::List(super::lists::List::new(Kind::Tag(n, "*".into()))))? }
        fun "getElementById" 1 {
            let (n, id) = (c.root()?, c.str(0)?);
            let s = c.s();
            if n == s.doc.root() { s.doc.by_id(&id) } else { s.doc.subtree(n).find(|x| attribute(&s.doc, *x, "id") == Some(&id)) }
        }
        fun "getElementsByName" 1 { let (n, t) = (c.root()?, c.str(0)?); c.list("NodeList", Kind::Name(n, t))? }
        fun "createElement" 1 {
            let mut name = c.str(0)?;
            name.make_ascii_lowercase();
            let is = c.option_str(1, "is")?;
            let class = c.w.web.custom.borrow().get(is.as_deref().unwrap_or(&name)).map(|d| (d.class.get(), d.extends.is_some()));
            match class {
                Some((f, false)) if is.is_none() => c.cx.construct(f, &[])?,
                _ => {
                    let n = c.create_element(&name, Namespace::Html)?;
                    if let Some(i) = is { c.s().doc.set_attribute(n, "is", &i); change::upgrade(c.cx, &c.w, n); }
                    let w = c.w.clone();
                    wrap(c.cx, &w, n)?.into()
                }
            }
        }
        fun "createElementNS" 2 {
            let (ns, name) = (c.null_str(0)?.unwrap_or_default(), c.str(1)?);
            let kind = match ns.as_str() {
                "http://www.w3.org/2000/svg" => Namespace::Svg,
                "http://www.w3.org/1998/Math/MathML" => Namespace::MathMl,
                _ => Namespace::Html,
            };
            let local = name.rsplit(':').next().unwrap_or(&name).to_string();
            c.create_element(&local, kind)?
        }
        fun "createTextNode" 1 { let t = c.str(0)?; c.s().doc.create_text(&t) }
        fun "createComment" 1 { let t = c.str(0)?; c.s().doc.create(NodeData::Comment(t)) }
        fun "createDocumentFragment" 0 { c.s().doc.create(NodeData::Fragment) }
        fun "createAttribute" 1 {
            let k = c.str(0)?.to_ascii_lowercase();
            let r = c.root()?;
            super::lists::attribute_object(c.cx, &c.w, r, &k, "")?
        }
        fun "createEvent" 1 {
            let class = match c.str(0)?.to_ascii_lowercase().as_str() {
                "customevent" => "CustomEvent",
                "mouseevent" | "mouseevents" => "MouseEvent",
                "uievent" | "uievents" => "UIEvent",
                "keyboardevent" => "KeyboardEvent",
                _ => "Event",
            };
            c.make(class, Data::Event(Box::<EventData>::default()))?
        }
        fun "createRange" 0 { super::range::new(c, false)? }
        fun "createTreeWalker" 1 { c.walker("TreeWalker")? }
        fun "createNodeIterator" 1 { c.walker("NodeIterator")? }
        fun "importNode" 1 { let (n, deep) = (c.node_arg(0)?, c.yes(1)); clone(c, n, deep)? }
        fun "adoptNode" 1 { let n = c.node_arg(0)?; change::remove(c.cx, &c.w, n)?; n }
        fun "write" 0 { c.write("")?; }
        fun "writeln" 0 { c.write("\n")?; }
        fun "open" 0 { c.me }
        fun "close" 0 { }
        fun "hasFocus" 0 { c.s().view.focused }
        fun "getSelection" 0 { super::range::selection(c)? }
        fun "elementFromPoint" 2 { super::measure::from_point(c)?.first().copied() }
        fun "elementsFromPoint" 2 { super::measure::from_point(c)? }
        fun "execCommand" 1 {
            let name = c.str(0)?.to_ascii_lowercase();
            match name.as_str() {
                "copy" => c.w.user_active() && super::window::copy_selection(c),
                "cut" => c.w.user_active() && super::window::copy_selection(c) && c.page().order("delete", ""),
                "stylewithcss" | "defaultparagraphseparator" => true,
                _ => {
                    let v = if c.arg(2).is_nullish() { String::new() } else { c.str(2)? };
                    c.page().order(&name, &v)
                }
            }
        }
        fun "queryCommandSupported" 1 { let n = c.str(0)?.to_ascii_lowercase(); crate::edit::ORDERS.contains(&n.as_str()) }
        fun "queryCommandEnabled" 1 {
            let n = c.str(0)?.to_ascii_lowercase();
            let s = c.s();
            let there = match n.as_str() {
                "copy" => s.selection.is_some_and(|(a, b)| a != b),
                _ => s.selection.is_some_and(|(a, _)| s.host_of(a.node).is_some()),
            };
            there && crate::edit::ORDERS.contains(&n.as_str())
        }
        fun "queryCommandState" 1 { let n = c.str(0)?.to_ascii_lowercase(); let mut s = c.s(); s.restyle(); s.command_state(&n) }
        fun "queryCommandIndeterm" 1 { false }
        fun "queryCommandValue" 1 { let n = c.str(0)?.to_ascii_lowercase(); let mut s = c.s(); s.restyle(); s.command_value(&n) }
        fun "exitFullscreen" 0 { super::window::refused(c, "TypeError", "The document is not in fullscreen")? }
        fun "startViewTransition" 0 {
            // Without the transition, the change is made all the same.
            let f = c.arg(0);
            let r = if c.cx.is_callable(f) { c.cx.call(f, Value::UNDEFINED, &[])? } else { Value::UNDEFINED };
            let o = c.cx.new_object();
            for k in ["finished", "ready", "updateCallbackDone"] {
                let p = c.cx.new_promise();
                c.cx.resolve_promise(p, r);
                c.cx.set_str(o, k, p)?;
            }
            o
        }
        on "visibilitychange", "readystatechange", "fullscreenchange";
    } + parent_node + by_name + handlers);
    class!(t, "HTMLDocument", "Document", |c| { exotic(Named) });
    class!(t, "XMLDocument", "Document", |c| {});
    class!(t, "HTMLAllCollection", "HTMLCollection", |c| {
        exotic(super::lists::Items)
    });
    class!(t, "DOMImplementation", "", |c| {
        fun "hasFeature" 0 { true }
        fun "createHTMLDocument" 0 {
            let title = c.opt_str(0)?.map(|t| format!("<title>{}</title>", lb_net::escape_html(&t))).unwrap_or_default();
            c.new_document(Some(&format!("<!doctype html><html><head>{title}</head><body></body></html>")))?
        }
        fun "createDocument" 2 {
            let name = c.null_str(1)?.unwrap_or_default();
            let d = c.new_document(None)?;
            if !name.is_empty() {
                let e = c.create_element(&name, Namespace::Html)?;
                c.s().doc.append(d, e);
            }
            d
        }
        fun "createDocumentType" 3 {
            let (name, public_id, system_id) = (c.str(0)?, c.str(1)?, c.str(2)?);
            c.s().doc.create(NodeData::Doctype { name, public_id, system_id })
        }
    });
    class!(t, "DOMParser", "", |c| {
        new 0 { c.build("DOMParser", Data::Plain)? }
        fun "parseFromString" 2 {
            let (t, kind) = (c.str(0)?, c.str(1)?);
            if kind == "text/html" { c.new_document(Some(&t))? } else {
                // There is no parser of XML: that of HTML understands SVG and simple documents.
                let d = c.new_document(Some(&t))?;
                let first = { let s = c.s(); s.doc.subtree(d).find(|n| tag(&s.doc, *n) == "body").and_then(|b| s.doc.first_child(b)) };
                let mut s = c.s();
                if let Some(f) = first {
                    let old: Vec<NodeId> = s.doc.children(d).collect();
                    s.doc.append(d, f);
                    old.into_iter().for_each(|n| s.doc.detach(n));
                }
                d
            }
        }
    });
    class!(t, "XMLSerializer", "", |c| {
        new 0 { c.build("XMLSerializer", Data::Plain)? }
        fun "serializeToString" 1 { let n = c.node_arg(0)?; lb_html::outer_html(&c.s().doc, n) }
    });
    class!(t, "NodeFilter", "", |c| {
        num "FILTER_ACCEPT" = 1, "FILTER_REJECT" = 2, "FILTER_SKIP" = 3, "SHOW_ALL" = 4_294_967_295_u32, "SHOW_ELEMENT" = 1,
            "SHOW_TEXT" = 4, "SHOW_COMMENT" = 128, "SHOW_DOCUMENT" = 256;
    });
    class!(t, "TreeWalker", "", |c| {
        field "root", "whatToShow", "filter";
        rw "currentNode" { c.field("currentNode")? } { let v = c.arg(0); c.set_field("currentNode", v)?; }
        fun "nextNode" 0 { c.walk(false, false)? }
        fun "previousNode" 0 { c.walk(true, false)? }
        fun "parentNode" 0 { c.step(|d, n| d.parent(n), |d, n| d.parent(n))? }
        fun "firstChild" 0 { c.step(|d, n| d.first_child(n), |d, n| d.next_sibling(n))? }
        fun "lastChild" 0 { c.step(|d, n| d.last_child(n), |d, n| d.previous_sibling(n))? }
        fun "nextSibling" 0 { c.step(|d, n| d.next_sibling(n), |d, n| d.next_sibling(n))? }
        fun "previousSibling" 0 { c.step(|d, n| d.previous_sibling(n), |d, n| d.previous_sibling(n))? }
    });
    class!(t, "NodeIterator", "", |c| {
        field "root", "whatToShow", "filter";
        fun "nextNode" 0 {
            // The root is the first one it gives.
            let first = c.field("before")?;
            let n = c.current()?;
            c.set_field("before", false)?;
            if c.cx.truthy(first) && c.accepts(n)? == 1 { Some(n) } else { c.walk(false, true)? }
        }
        fun "previousNode" 0 { c.walk(true, true)? }
        fun "detach" 0 { }
    });
    class!(t, "FontFaceSet", "EventTarget", |c| {
        get "status" { "loaded" }
        get "size" { 0 }
        get "ready" { let p = c.cx.new_promise(); c.cx.resolve_promise(p, c.me.into()); p }
        fun "load" 1 { let p = c.cx.new_promise(); let a = c.cx.new_array(vec![]); c.cx.resolve_promise(p, a.into()); p }
        fun "check" 1 { true }
        fun "add" 1 { c.me }
        fun "delete" 1 { false }
        fun "clear" 0 { }
        fun "forEach" 1 { }
    });
}
