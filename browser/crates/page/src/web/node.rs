//! The tree: nodes, elements and documents.
use super::{
    change::{self, is_connected, shadow_host},
    core::{Call, Data, Obj, Table, class, class_id, members, node_of},
    lists::{Kind, List},
    style::Style,
};
use crate::{
    events::Mouse,
    state::{attribute, has_attribute, tag},
    world::World,
};
use lb_css::Selector;
use lb_dom::{
    Attribute, Document, Element, Namespace, NodeData, NodeId, ShadowMode, utf16_to_byte,
};
use lb_html::{Options, inner_html, outer_html, parse_fragment};
use lb_js::{Cx, JsResult, Object, Tracer};
use std::rc::Rc;

const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MATH_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// The class of each element of HTML. Those that are not here are `HTMLElement`, or unknown.
const CLASSES: &[(&str, &str)] = &[
    ("HTMLAnchorElement", "a"),
    ("HTMLAreaElement", "area"),
    ("HTMLAudioElement", "audio"),
    ("HTMLBRElement", "br"),
    ("HTMLBaseElement", "base"),
    ("HTMLBodyElement", "body"),
    ("HTMLButtonElement", "button"),
    ("HTMLCanvasElement", "canvas"),
    ("HTMLDListElement", "dl"),
    ("HTMLDataElement", "data"),
    ("HTMLDataListElement", "datalist"),
    ("HTMLDetailsElement", "details"),
    ("HTMLDialogElement", "dialog"),
    ("HTMLDivElement", "div"),
    ("HTMLEmbedElement", "embed"),
    ("HTMLFieldSetElement", "fieldset"),
    ("HTMLFormElement", "form"),
    ("HTMLHRElement", "hr"),
    ("HTMLHeadElement", "head"),
    ("HTMLHeadingElement", "h1 h2 h3 h4 h5 h6"),
    ("HTMLHtmlElement", "html"),
    ("HTMLIFrameElement", "iframe"),
    ("HTMLImageElement", "img"),
    ("HTMLInputElement", "input"),
    ("HTMLLIElement", "li"),
    ("HTMLLabelElement", "label"),
    ("HTMLLegendElement", "legend"),
    ("HTMLLinkElement", "link"),
    ("HTMLMapElement", "map"),
    ("HTMLMetaElement", "meta"),
    ("HTMLMeterElement", "meter"),
    ("HTMLModElement", "ins del"),
    ("HTMLOListElement", "ol"),
    ("HTMLObjectElement", "object"),
    ("HTMLOptGroupElement", "optgroup"),
    ("HTMLOptionElement", "option"),
    ("HTMLOutputElement", "output"),
    ("HTMLParagraphElement", "p"),
    ("HTMLPictureElement", "picture"),
    ("HTMLPreElement", "pre listing xmp"),
    ("HTMLProgressElement", "progress"),
    ("HTMLQuoteElement", "q blockquote"),
    ("HTMLScriptElement", "script"),
    ("HTMLSelectElement", "select"),
    ("HTMLSlotElement", "slot"),
    ("HTMLSourceElement", "source"),
    ("HTMLSpanElement", "span"),
    ("HTMLStyleElement", "style"),
    ("HTMLTableCaptionElement", "caption"),
    ("HTMLTableCellElement", "td th"),
    ("HTMLTableColElement", "col colgroup"),
    ("HTMLTableElement", "table"),
    ("HTMLTableRowElement", "tr"),
    ("HTMLTableSectionElement", "tbody thead tfoot"),
    ("HTMLTemplateElement", "template"),
    ("HTMLTextAreaElement", "textarea"),
    ("HTMLTimeElement", "time"),
    ("HTMLTitleElement", "title"),
    ("HTMLTrackElement", "track"),
    ("HTMLUListElement", "ul"),
    ("HTMLVideoElement", "video"),
];
const PLAIN: &str = " abbr address article aside b bdi bdo center cite code dd dfn dt em figcaption figure footer header hgroup \
     i kbd main mark menu nav noscript rp rt ruby s samp search section small strike strong sub summary sup tt u var wbr ";

fn class_of(w: &World, n: NodeId) -> &'static str {
    let s = w.state.borrow();
    match &s.doc.node(n).data {
        NodeData::Document => "HTMLDocument",
        NodeData::Fragment if shadow_host(&s.doc, n).is_some() => "ShadowRoot",
        NodeData::Fragment => "DocumentFragment",
        NodeData::Doctype { .. } => "DocumentType",
        NodeData::Text(_) => "Text",
        NodeData::Comment(_) => "Comment",
        NodeData::ProcessingInstruction { .. } => "ProcessingInstruction",
        NodeData::Element(e) => match e.namespace {
            Namespace::Svg if e.name == "svg" => "SVGSVGElement",
            Namespace::Svg => "SVGElement",
            Namespace::Html => {
                let t = e.name.as_str();
                match CLASSES
                    .iter()
                    .find(|(_, tags)| tags.split(' ').any(|x| x == t))
                {
                    Some((c, _)) => c,
                    None if t.contains('-') || PLAIN.contains(&format!(" {t} ")) => "HTMLElement",
                    None => "HTMLUnknownElement",
                }
            }
            _ => "Element",
        },
    }
}

/// The only object of a node.
pub fn wrap(cx: &mut Cx, w: &Rc<World>, n: NodeId) -> JsResult<Object> {
    if let Some(o) = w.web.wrapper(n) {
        cx.root(o);
        return Ok(o);
    }
    let id = class_id(cx, w, class_of(w, n))?;
    let o = cx.new_host(id, Obj::new(w, Data::Node(n)));
    keep(cx, w, n, o);
    Ok(o)
}

fn keep(cx: &mut Cx, w: &Rc<World>, n: NodeId, o: Object) {
    let weak = cx.weak_handle(o);
    w.web.wrappers.borrow_mut().insert(n, weak);
}

/// The objects of a whole tree live as long as anyone can reach one of them: from it the others are found, and what a
/// script has put in them has to go on being there.
pub fn trace_tree(w: &World, n: NodeId, t: &mut Tracer) {
    let Ok(s) = w.state.try_borrow() else { return };
    if !s.doc.is_alive(n) {
        return;
    }
    let wrappers = w.web.wrappers.borrow();
    let mut todo = vec![n];
    while let Some(n) = todo.pop() {
        let top = s.doc.tree_root(n);
        w.web.reached.borrow_mut().insert(top);
        if !t.once(top.index() as u64) {
            continue;
        }
        todo.extend(s.doc.host(top));
        for x in s.doc.subtree(top) {
            if let Some(o) = wrappers.get(&x).and_then(lb_js::Weak::get) {
                t.object(o);
            }
            todo.extend(s.doc.element(x).and_then(|e| e.template));
            todo.extend(s.doc.shadow(x).map(|h| h.root));
        }
    }
}

/// What the window keeps: the document, and what is out of it but still has something to tell.
pub fn trace_waiting(w: &World, t: &mut Tracer) {
    let Ok(s) = w.state.try_borrow() else { return };
    let mut all = vec![s.doc.root()];
    all.extend(s.held());
    all.extend(
        s.shown
            .of_node
            .iter()
            .filter(|(_, (k, _))| {
                s.shown
                    .images
                    .get(k)
                    .is_some_and(crate::state::Slot::is_loading)
            })
            .map(|(n, _)| *n),
    );
    drop(s);
    if let Ok(l) = w.loader.try_borrow() {
        all.extend(l.held());
    }
    all.into_iter().for_each(|n| trace_tree(w, n, t));
}

// --- Attributes with another name.

pub fn get_text(c: &mut Call, name: &str) -> JsResult<String> {
    let n = c.node()?;
    Ok(attribute(&c.s().doc, n, name)
        .unwrap_or_default()
        .to_string())
}
pub fn set_text(c: &mut Call, name: &str) -> JsResult<()> {
    let (n, v) = (c.node()?, c.str(0)?);
    change::set_attribute(c.cx, &c.w, n, name, Some(&v))
}
pub fn get_flag(c: &mut Call, name: &str) -> JsResult<bool> {
    let n = c.node()?;
    Ok(has_attribute(&c.s().doc, n, name))
}
pub fn set_flag(c: &mut Call, name: &str) -> JsResult<()> {
    let n = c.node()?;
    let v = c.yes(0).then_some("");
    change::set_attribute(c.cx, &c.w, n, name, v)
}
pub fn get_int(c: &mut Call, name: &str, default: i32) -> JsResult<i32> {
    let t = get_text(c, name)?;
    let t = t.trim_start();
    let end = t
        .char_indices()
        .find(|(i, x)| !(x.is_ascii_digit() || *i == 0 && *x == '-'))
        .map_or(t.len(), |x| x.0);
    Ok(t[..end].parse().unwrap_or(default))
}
pub fn get_link(c: &mut Call, name: &str) -> JsResult<String> {
    let n = c.node()?;
    let s = c.s();
    Ok(match attribute(&s.doc, n, name) {
        Some(v) => s
            .resolve(v)
            .map_or_else(|| v.to_string(), |u| u.to_string()),
        None => String::new(),
    })
}

// --- What several classes share.

impl Call<'_> {
    pub fn list(&mut self, class: &str, kind: Kind) -> JsResult<Object> {
        self.make(class, Data::List(List::new(kind)))
    }

    /// The same list every time it is asked for: `el.childNodes === el.childNodes`.
    pub fn same_list(&mut self, field: &'static str, class: &str, kind: Kind) -> JsResult {
        let old = self.field(field)?;
        if !old.is_undefined() {
            return Ok(old);
        }
        let l = self.list(class, kind)?;
        self.set_field(field, l)?;
        Ok(l.into())
    }

    pub fn selector(&mut self) -> JsResult<Rc<Selector>> {
        let text = self.str(0)?;
        if text.contains("valid") {
            // It is only kept up to date for the sheets if they ask for it.
            self.s().sync_validity();
        }
        if let Some(s) = self.w.web.selectors.borrow().get(&text) {
            return Ok(s.clone());
        }
        let Some(s) = Selector::parse(&text) else {
            return self.fail("SyntaxError", &format!("'{text}' is not a valid selector."));
        };
        let s = Rc::new(s);
        let mut all = self.w.web.selectors.borrow_mut();
        if all.len() > 500 {
            all.clear();
        }
        all.insert(text, s.clone());
        Ok(s)
    }

    /// A node from what `append` and the like take: a text becomes a node.
    pub fn nodes_from(&mut self, from: usize) -> JsResult<Option<NodeId>> {
        let mut all = vec![];
        for v in self.a.rest(from).to_vec() {
            all.push(match node_of(self.cx, v) {
                Some(n) => n,
                None => {
                    let t = self.cx.to_rust_string(v)?;
                    self.s().doc.create_text(&t)
                }
            });
        }
        if all.len() < 2 {
            return Ok(all.pop());
        }
        let f = self.s().doc.create(NodeData::Fragment);
        for n in all {
            change::insert(self.cx, &self.w, f, n, None)?;
        }
        Ok(Some(f))
    }

    pub fn insert(
        &mut self,
        parent: NodeId,
        node: Option<NodeId>,
        before: Option<NodeId>,
    ) -> JsResult<()> {
        match node {
            Some(n) => change::insert(self.cx, &self.w, parent, n, before),
            None => Ok(()),
        }
    }

    /// The first sibling of the node that is not among what is being put.
    fn next_free(&mut self, n: NodeId) -> Option<NodeId> {
        let given: Vec<NodeId> = self
            .a
            .slice()
            .iter()
            .filter_map(|v| node_of(self.cx, *v))
            .collect();
        let s = self.s();
        let mut at = s.doc.next_sibling(n);
        while let Some(x) = at.filter(|x| given.contains(x)) {
            at = s.doc.next_sibling(x);
        }
        at
    }

    /// Markup as nodes, as if it were inside `context`.
    fn parse(&mut self, context: NodeId, html: &str) -> NodeId {
        let mut s = self.s();
        let o = Options {
            scripting: s.scripting,
            ..Options::default()
        };
        let f = parse_fragment(&mut s.doc, context, html, &o);
        // The parser only takes care of those of HTML, and one in an SVG would run too.
        let all = s.doc.subtree(f).filter(|n| tag(&s.doc, *n) == "script");
        let scripts: Vec<NodeId> = all.collect();
        scripts
            .into_iter()
            .for_each(|n| s.doc.set_script_started(n, true));
        f
    }

    fn set_html(&mut self, n: NodeId) -> JsResult<()> {
        let html = self.null_str(0)?.unwrap_or_default();
        // Of a shadow tree, its host; of a `<template>`, its contents.
        let (context, into) = {
            let mut s = self.s();
            let context = shadow_host(&s.doc, n).unwrap_or(n);
            let into = if tag(&s.doc, n) == "template" {
                s.doc.template_contents(n).unwrap_or(n)
            } else {
                n
            };
            (context, into)
        };
        let f = self.parse(context, &html);
        change::replace_children(self.cx, &self.w, into, Some(f))
    }

    fn sibling(&mut self, back: bool, element: bool) -> JsResult<Option<NodeId>> {
        let n = self.node()?;
        let s = self.s();
        let step = |n| {
            if back {
                s.doc.previous_sibling(n)
            } else {
                s.doc.next_sibling(n)
            }
        };
        let mut at = step(n);
        while let Some(x) = at.filter(|x| element && s.doc.element(*x).is_none()) {
            at = step(x);
        }
        Ok(at)
    }

    fn data_text(&mut self) -> JsResult<String> {
        let n = self.node()?;
        Ok(match &self.s().doc.node(n).data {
            NodeData::Text(t)
            | NodeData::Comment(t)
            | NodeData::ProcessingInstruction { data: t, .. } => t.clone(),
            _ => String::new(),
        })
    }

    /// Changes `count` units from `at` for another text.
    fn splice(&mut self, at: usize, count: usize, with: &str) -> JsResult<()> {
        let (n, mut t) = (self.node()?, self.data_text()?);
        if at > t.encode_utf16().count() {
            return self.fail(
                "IndexSizeError",
                "The offset is larger than the length of the node",
            );
        }
        let (a, b) = (
            utf16_to_byte(&t, at),
            utf16_to_byte(&t, at.saturating_add(count)),
        );
        let swap = crate::ranges::Swap {
            at,
            count: t[a..b].encode_utf16().count(),
            added: with.encode_utf16().count(),
        };
        t.replace_range(a..b, with);
        change::swap_data(self.cx, &self.w, n, &t, swap);
        Ok(())
    }

    /// A name for an attribute: in HTML, in lower case.
    fn attribute_name(&mut self, n: NodeId, i: usize) -> JsResult<String> {
        let name = self.str(i)?;
        let html = self
            .s()
            .doc
            .element(n)
            .is_some_and(|e| e.namespace == Namespace::Html);
        Ok(if html {
            name.to_ascii_lowercase()
        } else {
            name
        })
    }

    pub fn create_element(&mut self, name: &str, namespace: Namespace) -> JsResult<NodeId> {
        let ok = name.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == ':')
            && !name.contains(|c: char| c.is_whitespace() || "<>/=\"'\0".contains(c));
        if !ok {
            return self.fail(
                "InvalidCharacterError",
                &format!("'{name}' is not a valid name for an element"),
            );
        }
        Ok(self.s().doc.create(NodeData::Element(Element {
            name: name.into(),
            namespace,
            attributes: Vec::<Attribute>::new(),
            template: None,
        })))
    }
}

/// Finds and queries: in documents, fragments and elements.
macro_rules! parent_node {
    ($s:ident $c:ident) => {
        members!($s $c
            fun "querySelector" 1 { let (n, q) = ($c.node()?, $c.selector()?); let s = $c.s(); q.query(&s.doc, &s.style_state, n) }
            fun "querySelectorAll" 1 {
                let (n, q) = ($c.node()?, $c.selector()?);
                let all = { let s = $c.s(); q.query_all(&s.doc, &s.style_state, n) };
                $c.list("NodeList", Kind::Fixed(all.into()))?
            }
            get "children" { let n = $c.node()?; $c.same_list("children", "HTMLCollection", Kind::Elements(n))? }
            get "firstElementChild" { let n = $c.node()?; let s = $c.s(); s.doc.children(n).find(|x| s.doc.element(*x).is_some()) }
            get "lastElementChild" { let n = $c.node()?; let s = $c.s(); s.doc.children(n).filter(|x| s.doc.element(*x).is_some()).last() }
            get "childElementCount" { let n = $c.node()?; let s = $c.s(); s.doc.children(n).filter(|x| s.doc.element(*x).is_some()).count() }
            fun "append" 0 { let (n, x) = ($c.node()?, $c.nodes_from(0)?); $c.insert(n, x, None)?; }
            fun "prepend" 0 {
                let (n, x) = ($c.node()?, $c.nodes_from(0)?);
                let first = $c.s().doc.first_child(n);
                $c.insert(n, x, first)?;
            }
            fun "replaceChildren" 0 { let (n, x) = ($c.node()?, $c.nodes_from(0)?); change::replace_children($c.cx, &$c.w, n, x)?; }
        );
    };
}
macro_rules! by_name {
    ($s:ident $c:ident) => {
        members!($s $c
            fun "getElementsByTagName" 1 { let (n, t) = ($c.node()?, $c.str(0)?); $c.list("HTMLCollection", Kind::Tag(n, t))? }
            fun "getElementsByTagNameNS" 2 { let (n, t) = ($c.node()?, $c.str(1)?); $c.list("HTMLCollection", Kind::Tag(n, t))? }
            fun "getElementsByClassName" 1 {
                let (n, t) = ($c.node()?, $c.str(0)?);
                let names = t.split_ascii_whitespace().map(str::to_string).collect();
                $c.list("HTMLCollection", Kind::Class(n, names))?
            }
        );
    };
}
macro_rules! child_node {
    ($s:ident $c:ident) => {
        members!($s $c
            fun "remove" 0 { let n = $c.node()?; change::remove($c.cx, &$c.w, n)?; }
            fun "before" 0 {
                let (n, x) = ($c.node()?, $c.nodes_from(0)?);
                let p = $c.s().doc.parent(n);
                if let Some(p) = p { $c.insert(p, x, Some(n))?; }
            }
            fun "after" 0 {
                let n = $c.node()?;
                let next = $c.next_free(n);
                let x = $c.nodes_from(0)?;
                let p = $c.s().doc.parent(n);
                if let Some(p) = p { $c.insert(p, x, next)?; }
            }
            fun "replaceWith" 0 {
                let n = $c.node()?;
                let next = $c.next_free(n);
                let p = $c.s().doc.parent(n);
                let x = $c.nodes_from(0)?;
                if let Some(p) = p {
                    if $c.s().doc.parent(n) == Some(p) { change::remove($c.cx, &$c.w, n)?; }
                    $c.insert(p, x, next)?;
                }
            }
            get "nextElementSibling" { $c.sibling(false, true)? }
            get "previousElementSibling" { $c.sibling(true, true)? }
        );
    };
}
macro_rules! handlers {
    ($s:ident $c:ident) => {
        members!($s $c on "abort", "animationcancel", "animationend", "animationiteration", "animationstart", "auxclick",
            "beforeinput", "beforetoggle", "blur", "cancel", "canplay", "canplaythrough", "change", "click", "close",
            "contextmenu", "copy", "cut", "dblclick", "drag", "dragend", "dragenter", "dragleave", "dragover",
            "dragstart", "drop", "durationchange", "ended", "error", "focus", "formdata", "gotpointercapture",
            "input", "invalid", "keydown", "keypress", "keyup", "load", "loadeddata", "loadedmetadata", "loadstart",
            "lostpointercapture", "mousedown", "mouseenter", "mouseleave", "mousemove", "mouseout", "mouseover",
            "mouseup", "paste", "pause", "play", "playing", "pointercancel", "pointerdown", "pointerenter",
            "pointerleave", "pointermove", "pointerout", "pointerover", "pointerup", "progress", "ratechange",
            "reset", "resize", "scroll", "scrollend", "seeked", "seeking", "select", "selectionchange",
            "selectstart", "slotchange", "stalled", "submit", "suspend", "timeupdate", "toggle", "transitioncancel",
            "transitionend", "transitionrun", "transitionstart", "volumechange", "waiting", "wheel";);
    };
}
pub(crate) use {by_name, handlers, parent_node};

pub fn classes(t: &mut Table) {
    class!(t, "Node", "EventTarget", |c| {
        num "ELEMENT_NODE" = 1, "ATTRIBUTE_NODE" = 2, "TEXT_NODE" = 3, "CDATA_SECTION_NODE" = 4,
            "PROCESSING_INSTRUCTION_NODE" = 7, "COMMENT_NODE" = 8, "DOCUMENT_NODE" = 9, "DOCUMENT_TYPE_NODE" = 10,
            "DOCUMENT_FRAGMENT_NODE" = 11, "DOCUMENT_POSITION_DISCONNECTED" = 1, "DOCUMENT_POSITION_PRECEDING" = 2,
            "DOCUMENT_POSITION_FOLLOWING" = 4, "DOCUMENT_POSITION_CONTAINS" = 8,
            "DOCUMENT_POSITION_CONTAINED_BY" = 16, "DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC" = 32;
        get "nodeType" {
            let n = c.node()?;
            match &c.s().doc.node(n).data {
                NodeData::Element(_) => 1,
                NodeData::Text(_) => 3,
                NodeData::ProcessingInstruction { .. } => 7,
                NodeData::Comment(_) => 8,
                NodeData::Document => 9,
                NodeData::Doctype { .. } => 10,
                NodeData::Fragment => 11,
            }
        }
        get "nodeName" { let n = c.node()?; node_name(&c.s().doc, n) }
        rw "nodeValue" {
            let n = c.node()?;
            let has = matches!(c.s().doc.node(n).data,
                NodeData::Text(_) | NodeData::Comment(_) | NodeData::ProcessingInstruction { .. });
            has.then(|| c.data_text()).transpose()?
        } { let (n, t) = (c.node()?, c.null_str(0)?.unwrap_or_default()); change::set_data(c.cx, &c.w, n, &t); }
        rw "textContent" {
            let n = c.node()?;
            let s = c.s();
            match &s.doc.node(n).data {
                NodeData::Document | NodeData::Doctype { .. } => None,
                NodeData::Text(t) | NodeData::Comment(t) | NodeData::ProcessingInstruction { data: t, .. } => Some(t.clone()),
                _ => Some(s.doc.text(n)),
            }
        } {
            let (n, t) = (c.node()?, c.null_str(0)?.unwrap_or_default());
            let holds = matches!(c.s().doc.node(n).data, NodeData::Element(_) | NodeData::Fragment);
            if holds {
                let new = (!t.is_empty()).then(|| c.s().doc.create_text(&t));
                change::replace_children(c.cx, &c.w, n, new)?;
            } else {
                change::set_data(c.cx, &c.w, n, &t);
            }
        }
        get "parentNode" { let n = c.node()?; c.s().doc.parent(n) }
        get "parentElement" { let n = c.node()?; let s = c.s(); s.doc.parent(n).filter(|p| s.doc.element(*p).is_some()) }
        get "firstChild" { let n = c.node()?; c.s().doc.first_child(n) }
        get "lastChild" { let n = c.node()?; c.s().doc.last_child(n) }
        get "previousSibling" { c.sibling(true, false)? }
        get "nextSibling" { c.sibling(false, false)? }
        get "childNodes" { let n = c.node()?; c.same_list("childNodes", "NodeList", Kind::Children(n))? }
        get "isConnected" { let n = c.node()?; is_connected(&c.w, n) }
        get "baseURI" { c.s().base.to_string() }
        get "ownerDocument" {
            let n = c.node()?;
            let s = c.s();
            let top = s.doc.tree_root(n);
            if n == s.doc.root() { None }
            else if top != n && matches!(s.doc.node(top).data, NodeData::Document) { Some(top) }
            else { Some(s.doc.root()) }
        }
        fun "getRootNode" 0 {
            let n = c.node()?;
            let v = c.option(0, "composed")?;
            let all = c.cx.truthy(v);
            let s = c.s();
            let mut top = s.doc.tree_root(n);
            while let Some(h) = shadow_host(&s.doc, top).filter(|_| all) { top = s.doc.tree_root(h); }
            top
        }
        fun "hasChildNodes" 0 { let n = c.node()?; c.s().doc.first_child(n).is_some() }
        fun "contains" 1 {
            let (n, x) = (c.node()?, c.opt_node_arg(0)?);
            let s = c.s();
            x.is_some_and(|x| x == n || s.doc.ancestors(x).any(|a| a == n))
        }
        fun "isSameNode" 1 { let (n, x) = (c.node()?, c.opt_node_arg(0)?); x == Some(n) }
        fun "isEqualNode" 1 {
            let (n, x) = (c.node()?, c.opt_node_arg(0)?);
            let s = c.s();
            x.is_some_and(|x| {
                std::mem::discriminant(&s.doc.node(n).data) == std::mem::discriminant(&s.doc.node(x).data)
                    && outer_html(&s.doc, n) == outer_html(&s.doc, x)
            })
        }
        fun "compareDocumentPosition" 1 {
            let (n, x) = (c.node()?, c.node_arg(0)?);
            let s = c.s();
            if n == x { 0 }
            else if s.doc.ancestors(n).any(|a| a == x) { 10 }
            else if s.doc.ancestors(x).any(|a| a == n) { 20 }
            else {
                match s.doc.compare(n, x) {
                    Some(std::cmp::Ordering::Less) => 4,
                    Some(_) => 2,
                    // In different trees any order will do, as long as it is always the same.
                    None => if n.index() < x.index() { 37 } else { 35 },
                }
            }
        }
        fun "appendChild" 1 { let (n, x) = (c.node()?, c.node_arg(0)?); c.insert(n, Some(x), None)?; c.arg(0) }
        fun "insertBefore" 2 {
            let (n, x, b) = (c.node()?, c.node_arg(0)?, c.opt_node_arg(1)?);
            c.insert(n, Some(x), b)?;
            c.arg(0)
        }
        fun "removeChild" 1 {
            let (n, x) = (c.node()?, c.node_arg(0)?);
            if c.s().doc.parent(x) != Some(n) {
                return c.fail("NotFoundError", "The node to be removed is not a child of this node.");
            }
            change::remove(c.cx, &c.w, x)?;
            c.arg(0)
        }
        fun "replaceChild" 2 {
            let (n, x, old) = (c.node()?, c.node_arg(0)?, c.node_arg(1)?);
            if c.s().doc.parent(old) != Some(n) {
                return c.fail("NotFoundError", "The node to be replaced is not a child of this node.");
            }
            if x != old {
                c.insert(n, Some(x), Some(old))?;
                change::remove(c.cx, &c.w, old)?;
            }
            c.arg(1)
        }
        fun "cloneNode" 0 { let (n, deep) = (c.node()?, c.yes(0)); clone(c, n, deep)? }
        fun "normalize" 0 { let n = c.node()?; c.s().normalize(n); }
        fun "lookupNamespaceURI" 1 { None::<String> }
    });
    class!(t, "CharacterData", "Node", |c| {
        rw "data" { c.data_text()? } { let (n, t) = (c.node()?, c.null_str(0)?.unwrap_or_default()); change::set_data(c.cx, &c.w, n, &t); }
        get "length" { let n = c.node()?; c.s().doc.length(n) }
        fun "substringData" 2 {
            let (t, a, k) = (c.data_text()?, c.index(0)?, c.index(1)?);
            let (a, b) = (utf16_to_byte(&t, a), utf16_to_byte(&t, a.saturating_add(k)));
            t[a..b].to_string()
        }
        fun "appendData" 1 { let (at, t) = (c.data_text()?.encode_utf16().count(), c.str(0)?); c.splice(at, 0, &t)?; }
        fun "insertData" 2 { let (a, t) = (c.index(0)?, c.str(1)?); c.splice(a, 0, &t)?; }
        fun "deleteData" 2 { let (a, k) = (c.index(0)?, c.index(1)?); c.splice(a, k, "")?; }
        fun "replaceData" 3 { let (a, k, t) = (c.index(0)?, c.index(1)?, c.str(2)?); c.splice(a, k, &t)?; }
    } + child_node);
    class!(t, "Text", "CharacterData", |c| {
        new 0 { let t = c.opt_str(0)?.unwrap_or_default(); let n = c.s().doc.create_text(&t); constructed(c, "Text", n)? }
        fun "splitText" 1 { let (n, a) = (c.node()?, c.index(0)?); c.s().split_text(n, a) }
        get "wholeText" { c.data_text()? }
        get "assignedSlot" { let n = c.node()?; open_slot(&c.s().doc, n) }
    });
    class!(t, "CDATASection", "Text", |c| {});
    class!(t, "Comment", "CharacterData", |c| {
        new 0 { let t = c.opt_str(0)?.unwrap_or_default(); let n = c.s().doc.create(NodeData::Comment(t)); constructed(c, "Comment", n)? }
    });
    class!(t, "ProcessingInstruction", "CharacterData", |c| {});
    class!(t, "DocumentType", "Node", |c| {
        get "name" { let n = c.node()?; node_name(&c.s().doc, n) }
        get "publicId" { let n = c.node()?; match &c.s().doc.node(n).data { NodeData::Doctype { public_id, .. } => public_id.clone(), _ => String::new() } }
        get "systemId" { let n = c.node()?; match &c.s().doc.node(n).data { NodeData::Doctype { system_id, .. } => system_id.clone(), _ => String::new() } }
        fun "remove" 0 { let n = c.node()?; change::remove(c.cx, &c.w, n)?; }
    });
    class!(t, "DocumentFragment", "Node", |c| {
        new 0 { let n = c.s().doc.create(NodeData::Fragment); constructed(c, "DocumentFragment", n)? }
        fun "getElementById" 1 {
            let (n, id) = (c.node()?, c.str(0)?);
            let s = c.s();
            s.doc.subtree(n).find(|x| attribute(&s.doc, *x, "id") == Some(&id))
        }
    } + parent_node);
    class!(t, "ShadowRoot", "DocumentFragment", |c| {
        get "host" { let n = c.node()?; c.s().doc.host(n) }
        get "mode" {
            let n = c.node()?;
            let s = c.s();
            let open = s.doc.host(n).and_then(|h| s.doc.shadow(h)).is_none_or(|x| x.mode == ShadowMode::Open);
            if open { "open" } else { "closed" }
        }
        rw "innerHTML" { let n = c.node()?; inner_html(&c.s().doc, n) } { let n = c.node()?; c.set_html(n)?; }
        get "activeElement" { active_inside(c)? }
        rw "adoptedStyleSheets" { adopted(c)? } { adopt(c)?; }
        get "styleSheets" { super::style::sheets(c)? }
        fun "elementFromPoint" 2 { super::measure::from_point(c)?.first().copied() }
    });
    class!(t, "Element", "Node", |c| {
        text "id" = "id", "className" = "class", "slot" = "slot";
        get "tagName" { let n = c.node()?; node_name(&c.s().doc, n) }
        get "localName" { let n = c.node()?; tag(&c.s().doc, n).to_string() }
        get "prefix" { None::<String> }
        get "namespaceURI" {
            let n = c.node()?;
            c.s().doc.element(n).map(|e| match e.namespace { Namespace::Svg => SVG_NS, Namespace::MathMl => MATH_NS, _ => HTML_NS })
        }
        rw "classList" { tokens(c, "class")? } { set_text(c, "class")?; }
        get "part" { tokens(c, "part")? }
        get "attributes" { let n = c.node()?; c.same_list("attributes", "NamedNodeMap", Kind::Attributes(n))? }
        fun "getAttribute" 1 { let n = c.node()?; let k = c.attribute_name(n, 0)?;  attribute(&c.s().doc, n, &k).map(str::to_string) }
        fun "getAttributeNS" 2 { let (n, k) = (c.node()?, c.str(1)?); let v = find_ns(&c.s().doc, n, &k); v.map(|a| a.1) }
        fun "setAttribute" 2 {
            let n = c.node()?;
            let (k, v) = (c.attribute_name(n, 0)?, c.str(1)?);
            if k.is_empty() || k.contains(|x: char| x.is_whitespace() || "<>/=\"'\0".contains(x)) {
                return c.fail("InvalidCharacterError", &format!("'{k}' is not a valid attribute name."));
            }
            change::set_attribute(c.cx, &c.w, n, &k, Some(&v))?;
        }
        fun "setAttributeNS" 3 { let (n, k, v) = (c.node()?, c.str(1)?, c.str(2)?); change::set_attribute(c.cx, &c.w, n, &k, Some(&v))?; }
        fun "hasAttribute" 1 { let n = c.node()?; let k = c.attribute_name(n, 0)?; has_attribute(&c.s().doc, n, &k) }
        fun "hasAttributeNS" 2 { let (n, k) = (c.node()?, c.str(1)?); find_ns(&c.s().doc, n, &k).is_some() }
        fun "hasAttributes" 0 { let n = c.node()?; c.s().doc.element(n).is_some_and(|e| !e.attributes.is_empty()) }
        fun "removeAttribute" 1 { let n = c.node()?; let k = c.attribute_name(n, 0)?; change::set_attribute(c.cx, &c.w, n, &k, None)?; }
        fun "removeAttributeNS" 2 {
            let (n, k) = (c.node()?, c.str(1)?);
            let k = find_ns(&c.s().doc, n, &k).map(|a| a.0);
            if let Some(k) = k { change::set_attribute(c.cx, &c.w, n, &k, None)?; }
        }
        fun "toggleAttribute" 1 {
            let n = c.node()?;
            let k = c.attribute_name(n, 0)?;
            let on = if c.a.len() > 1 { c.yes(1) } else { !has_attribute(&c.s().doc, n, &k) };
            if on != has_attribute(&c.s().doc, n, &k) { change::set_attribute(c.cx, &c.w, n, &k, on.then_some(""))?; }
            on
        }
        fun "getAttributeNames" 0 {
            let n = c.node()?;
            let v: Vec<String> = c.s().doc.element(n).map(|e| e.attributes.iter().map(|a| a.name.clone()).collect()).unwrap_or_default();
            v
        }
        fun "getAttributeNode" 1 {
            let n = c.node()?;
            let k = c.attribute_name(n, 0)?;
            let v = attribute(&c.s().doc, n, &k).map(str::to_string);
            match v { Some(v) => Some(super::lists::attribute_object(c.cx, &c.w, n, &k, &v)?), None => None }
        }
        fun "matches" 1 { let (n, q) = (c.node()?, c.selector()?); let s = c.s(); q.matches(&s.doc, &s.style_state, n) }
        fun "webkitMatchesSelector" 1 { let (n, q) = (c.node()?, c.selector()?); let s = c.s(); q.matches(&s.doc, &s.style_state, n) }
        fun "closest" 1 { let (n, q) = (c.node()?, c.selector()?); let s = c.s(); q.closest(&s.doc, &s.style_state, n) }
        rw "innerHTML" {
            let n = c.node()?;
            let mut s = c.s();
            let from = if tag(&s.doc, n) == "template" { s.doc.template_contents(n).unwrap_or(n) } else { n };
            inner_html(&s.doc, from)
        } { let n = c.node()?; c.set_html(n)?; }
        rw "outerHTML" { let n = c.node()?; outer_html(&c.s().doc, n) } {
            let (n, html) = (c.node()?, c.null_str(0)?.unwrap_or_default());
            let p = c.s().doc.parent(n);
            if let Some(p) = p {
                let f = c.parse(p, &html);
                c.insert(p, Some(f), Some(n))?;
                change::remove(c.cx, &c.w, n)?;
            }
        }
        fun "insertAdjacentHTML" 2 {
            let (n, html) = (c.node()?, c.str(1)?);
            let (p, before) = c.adjacent(n)?;
            let Some(p) = p else { return c.fail("NoModificationAllowedError", "The element has no parent") };
            let f = c.parse(p, &html);
            c.insert(p, Some(f), before)?;
        }
        fun "insertAdjacentElement" 2 {
            let (n, x) = (c.node()?, c.node_arg(1)?);
            let (p, before) = c.adjacent(n)?;
            match p { Some(p) => { c.insert(p, Some(x), before)?; Some(x) } None => None }
        }
        fun "insertAdjacentText" 2 {
            let (n, t) = (c.node()?, c.str(1)?);
            let (p, before) = c.adjacent(n)?;
            let x = c.s().doc.create_text(&t);
            if let Some(p) = p { c.insert(p, Some(x), before)?; }
        }
        fun "attachShadow" 1 {
            let n = c.node()?;
            let name = tag(&c.s().doc, n).to_string();
            if c.w.web.custom.borrow().get(&name).is_some_and(|d| !d.shadow) {
                return c.fail("NotSupportedError", "This element does not want a shadow tree");
            }
            let mode = if c.option_str(0, "mode")?.as_deref() == Some("closed") { ShadowMode::Closed } else { ShadowMode::Open };
            let root = {
                let mut s = c.s();
                // One that came with the markup is taken over by its element.
                match s.doc.shadow(n).map(|x| x.root).filter(|_| tag(&s.doc, n).contains('-')) {
                    Some(r) if !c.w.web.shadows_taken.borrow().contains(&n) => { s.doc.remove_children(r); Some(r) }
                    _ => s.doc.attach_shadow(n, mode).map(|x| x.root),
                }
            };
            c.w.web.shadows_taken.borrow_mut().insert(n);
            match root {
                Some(r) => r,
                None => return c.fail("NotSupportedError", "This element cannot have a shadow tree"),
            }
        }
        get "shadowRoot" { let n = c.node()?;  c.s().doc.shadow(n).filter(|x| x.mode == ShadowMode::Open).map(|x| x.root) }
        get "assignedSlot" { let n = c.node()?; open_slot(&c.s().doc, n) }
        fun "getBoundingClientRect" 0 { super::measure::bounding(c)? }
        fun "getClientRects" 0 { super::measure::rects(c)? }
        get "clientWidth" { super::measure::metric(c, "clientWidth")? }
        get "clientHeight" { super::measure::metric(c, "clientHeight")? }
        get "clientLeft" { super::measure::metric(c, "clientLeft")? }
        get "clientTop" { super::measure::metric(c, "clientTop")? }
        get "scrollWidth" { super::measure::metric(c, "scrollWidth")? }
        get "scrollHeight" { super::measure::metric(c, "scrollHeight")? }
        rw "scrollTop" { super::measure::scroll_of(c, false)? } { let v = c.real(0)?; super::measure::set_scroll(c, None, Some(v), false)?; }
        rw "scrollLeft" { super::measure::scroll_of(c, true)? } { let v = c.real(0)?; super::measure::set_scroll(c, Some(v), None, false)?; }
        fun "scrollIntoView" 0 { super::measure::into_view(c)?; }
        fun "scrollIntoViewIfNeeded" 0 { let n = c.node()?; let mut s = c.s(); s.relayout(); s.show(n); }
        fun "scrollTo" 0 { super::measure::scroll_call(c, false)?; }
        fun "scroll" 0 { super::measure::scroll_call(c, false)?; }
        fun "scrollBy" 0 { super::measure::scroll_call(c, true)?; }
        fun "checkVisibility" 0 { let n = c.node()?; let mut s = c.s(); s.relayout(); s.layout.metrics(n).is_some() }
        fun "setPointerCapture" 1 {
            let n = pointer(c)?;
            if !is_connected(&c.w, n) { return c.fail("InvalidStateError", "The element is not in the document"); }
            let mut p = c.w.web.pointer.borrow_mut();
            if p.buttons != 0 { p.wanted = Some(n); }
        }
        fun "releasePointerCapture" 1 {
            let n = pointer(c)?;
            let mut p = c.w.web.pointer.borrow_mut();
            if p.wanted == Some(n) { p.wanted = None; }
        }
        fun "hasPointerCapture" 1 { let (n, i) = (c.node()?, c.int(0)?); i == 1 && c.w.web.pointer.borrow().wanted == Some(n) }
        fun "requestFullscreen" 0 { super::window::refused(c, "NotAllowedError", "Fullscreen is not available")? }
        fun "animate" 1 { super::animation::animate(c)? }
        fun "getAnimations" 0 {
            let (n, deep) = (c.node()?, c.option(0, "subtree")?);
            let deep = c.cx.truthy(deep);
            super::animation::all_of(c, Some(n), deep)?
        }
        text "role" = "role", "ariaLabel" = "aria-label", "ariaHidden" = "aria-hidden", "ariaExpanded" = "aria-expanded",
            "ariaDisabled" = "aria-disabled", "ariaSelected" = "aria-selected", "ariaChecked" = "aria-checked",
            "ariaCurrent" = "aria-current", "ariaLive" = "aria-live", "ariaPressed" = "aria-pressed";
    } + parent_node + by_name + child_node);
    class!(t, "HTMLElement", "Element", |c| {
        new 0 { custom_element(c)? }
        text "title" = "title", "lang" = "lang", "accessKey" = "accesskey", "nonce" = "nonce",
            "enterKeyHint" = "enterkeyhint", "inputMode" = "inputmode", "popover" = "popover";
        flag "autofocus" = "autofocus", "inert" = "inert";
        rw "hidden" { get_flag(c, "hidden")? } { set_flag(c, "hidden")?; }
        rw "dir" { get_text(c, "dir")?.to_ascii_lowercase() } { set_text(c, "dir")?; }
        rw "draggable" { get_text(c, "draggable")? == "true" } { let (n, v) = (c.node()?, c.yes(0)); change::set_attribute(c.cx, &c.w, n, "draggable", Some(if v { "true" } else { "false" }))?; }
        rw "spellcheck" { get_text(c, "spellcheck")? != "false" } { set_text(c, "spellcheck")?; }
        rw "translate" { get_text(c, "translate")? != "no" } { }
        rw "contentEditable" { let t = get_text(c, "contenteditable")?; if t.is_empty() { "inherit".into() } else { t } } { set_text(c, "contenteditable")?; }
        get "isContentEditable" { let n = c.node()?; c.s().host_of(n).is_some() }
        rw "tabIndex" { let n = c.node()?; let d = if c.s().is_focusable(n) { 0 } else { -1 }; get_int(c, "tabindex", d)? } { set_text(c, "tabindex")?; }
        rw "innerText" { inner_text(c)? } { set_inner_text(c)?; }
        rw "outerText" { inner_text(c)? } { set_inner_text(c)?; }
        get "dataset" { let n = c.node()?; c.same_list("dataset", "DOMStringMap", Kind::Dataset(n))? }
        rw "style" {
            let n = c.node()?;
            let old = c.field("style")?;
            if old.is_undefined() {
                let s = c.make("CSSStyleDeclaration", Data::Style(Style::Inline(n)))?;
                c.set_field("style", s)?;
                s.into()
            } else { old }
        } { set_text(c, "style")?; }
        get "offsetWidth" { super::measure::metric(c, "offsetWidth")? }
        get "offsetHeight" { super::measure::metric(c, "offsetHeight")? }
        get "offsetTop" { super::measure::metric(c, "offsetTop")? }
        get "offsetLeft" { super::measure::metric(c, "offsetLeft")? }
        get "offsetParent" { let n = c.node()?; let mut s = c.s(); s.relayout(); s.layout.metrics(n).and_then(|m| m.offset_parent) }
        fun "click" 0 { let n = c.node()?; c.page().click(n, Mouse::default()); }
        fun "focus" 0 {
            let n = c.node()?;
            let v = c.option(0, "preventScroll")?;
            let stay = c.cx.truthy(v);
            c.s().restyle();
            c.page().focus(Some(n), false);
            let mut s = c.s();
            if !stay && s.style_state.focus == Some(n) { s.relayout(); s.show(n); }
        }
        fun "blur" 0 { let n = c.node()?; let on = c.s().style_state.focus == Some(n); if on { c.page().focus(None, false); } }
        fun "attachInternals" 0 { c.attach_internals()? }
        fun "showPopover" 0 { popover(c, true)?; }
        fun "hidePopover" 0 { popover(c, false)?; }
        fun "togglePopover" 0 { let n = c.node()?; let on = c.w.web.popovers.borrow().contains(&n); popover(c, !on)?; !on }
    } + handlers);
    super::internals::classes(t);
    class!(t, "SVGElement", "Element", |c| {
        get "className" {  tokens(c, "class")? }
        get "ownerSVGElement" { let n = c.node()?; let s = c.s(); s.doc.ancestors(n).find(|a| tag(&s.doc, *a) == "svg") }
        get "dataset" { let n = c.node()?; c.same_list("dataset", "DOMStringMap", Kind::Dataset(n))? }
        rw "style" {
            let n = c.node()?;
            let old = c.field("style")?;
            if old.is_undefined() {
                let s = c.make("CSSStyleDeclaration", Data::Style(Style::Inline(n)))?;
                c.set_field("style", s)?;
                s.into()
            } else { old }
        } { set_text(c, "style")?; }
        int "tabIndex" = "tabindex" or -1;
        fun "focus" 0 { let n = c.node()?; c.page().focus(Some(n), false); }
        fun "blur" 0 { c.page().focus(None, false); }
        fun "getBBox" 0 { super::measure::bounding(c)? }
    } + handlers);
    class!(t, "SVGSVGElement", "SVGElement", |c| {});
    class!(t, "HTMLUnknownElement", "HTMLElement", |c| {});
    super::elements::classes(t);
    for (name, _) in CLASSES {
        if !t.w.web.classes.borrow().contains_key(name) {
            t.define(name, "HTMLElement", lb_js::ClassSpec::new(name));
        }
    }
    super::document::classes(t);
}

impl Call<'_> {
    /// Where `insertAdjacent…` puts things: the parent, and before whom.
    fn adjacent(&mut self, n: NodeId) -> JsResult<(Option<NodeId>, Option<NodeId>)> {
        let place = self.str(0)?.to_ascii_lowercase();
        let s = self.s();
        Ok(match place.as_str() {
            "beforebegin" => (s.doc.parent(n), Some(n)),
            "afterbegin" => (Some(n), s.doc.first_child(n)),
            "beforeend" => (Some(n), None),
            "afterend" => (s.doc.parent(n), s.doc.next_sibling(n)),
            _ => {
                drop(s);
                return self.fail("SyntaxError", &format!("'{place}' is not a valid position"));
            }
        })
    }
}

/// The one that a script can know: that of a closed tree is not told.
fn open_slot(doc: &Document, n: NodeId) -> Option<NodeId> {
    let open = doc.shadow(doc.parent(n)?)?.mode == ShadowMode::Open;
    lb_css::assigned_slot(doc, n).filter(|_| open)
}

fn node_name(doc: &Document, n: NodeId) -> String {
    match &doc.node(n).data {
        NodeData::Element(e) if e.namespace == Namespace::Html => e.name.to_ascii_uppercase(),
        NodeData::Element(e) => e.name.clone(),
        NodeData::Text(_) => "#text".into(),
        NodeData::Comment(_) => "#comment".into(),
        NodeData::Document => "#document".into(),
        NodeData::Fragment => "#document-fragment".into(),
        NodeData::Doctype { name, .. } => name.clone(),
        NodeData::ProcessingInstruction { target, .. } => target.clone(),
    }
}

/// By its local name: `href` finds `xlink:href`. Its whole name and its value.
fn find_ns(doc: &Document, n: NodeId, local: &str) -> Option<(String, String)> {
    let e = doc.element(n)?;
    let is =
        |a: &&Attribute| a.name == local || a.name.split_once(':').is_some_and(|(_, l)| l == local);
    e.attributes
        .iter()
        .find(is)
        .map(|a| (a.name.clone(), a.value.clone()))
}

pub fn tokens(c: &mut Call, name: &'static str) -> JsResult {
    let n = c.node()?;
    let field = if name == "class" { "classList" } else { name };
    c.same_list(field, "DOMTokenList", Kind::Tokens(n, name))
}

pub fn constructed(c: &mut Call, class: &str, n: NodeId) -> JsResult<Object> {
    let o = c.build(class, Data::Node(n))?;
    let w = c.w.clone();
    keep(c.cx, &w, n, o);
    Ok(o)
}

pub fn clone(c: &mut Call, n: NodeId, deep: bool) -> JsResult<NodeId> {
    let new = {
        let mut s = c.s();
        let new = s.doc.clone_node(n, deep);
        // What was written in the fields goes too.
        let pairs: Vec<(NodeId, NodeId)> = s.doc.subtree(n).zip(s.doc.subtree(new)).collect();
        for (a, b) in pairs {
            if let Some(f) = s.shown.fields.get(&a).cloned() {
                s.shown.fields.insert(b, f);
            }
            if let Some(v) = s.shown.checked.get(&a).copied() {
                s.shown.checked.insert(b, v);
            }
        }
        new
    };
    if !c.w.web.custom.borrow().is_empty() {
        let list: Vec<NodeId> = {
            let s = c.s();
            s.doc
                .subtree(new)
                .filter(|x| c.w.web.name_of_custom(&s.doc, *x).is_some())
                .collect()
        };
        for x in list {
            change::upgrade(c.cx, &c.w, x);
        }
    }
    Ok(new)
}

/// `new` or `super()` of the class of a custom element.
/// The element that a pointer is asked for, that has to be the only one there is.
fn pointer(c: &mut Call) -> JsResult<NodeId> {
    let (n, i) = (c.node()?, c.int(0)?);
    if i == 1 {
        return Ok(n);
    }
    c.fail(
        "NotFoundError",
        "No active pointer with the given id is found.",
    )
}

pub fn custom_element(c: &mut Call) -> JsResult<Object> {
    let class = c.a.new_target;
    let found =
        c.w.web
            .custom
            .borrow()
            .iter()
            .find(|(_, d)| d.class.get() == class)
            .map(|(n, d)| (n.clone(), d.extends.clone(), d.control));
    let Some((name, extends, control)) = found else {
        return Err(c.cx.type_error("Illegal constructor"));
    };
    let id = class_id(c.cx, &c.w.clone(), "HTMLElement")?;
    let proto = c.cx.prototype_for(c.a, id)?;
    let being =
        c.w.web
            .building
            .borrow_mut()
            .last_mut()
            .and_then(Option::take);
    let n = match being {
        Some(n) => n,
        None => {
            let mut s = c.s();
            let n = s.doc.create_element(extends.as_deref().unwrap_or(&name));
            if extends.is_some() {
                s.doc.set_attribute(n, "is", &name);
            }
            drop(s);
            c.w.web.upgraded.borrow_mut().insert(n);
            n
        }
    };
    if control && extends.is_none() {
        c.s().style_state.associated.insert(n);
    }
    let w = c.w.clone();
    let o = wrap(c.cx, &w, n)?;
    c.cx.set_prototype_of(o, Some(proto))?;
    Ok(o)
}

fn inner_text(c: &mut Call) -> JsResult<String> {
    let n = c.node()?;
    let mut s = c.s();
    s.restyle();
    if s.engine.styles().get(n).is_none() {
        return Ok(s.doc.text(n));
    }
    let mut out = String::new();
    // Ends of blocks, that are waited for on the way out.
    let mut open: Vec<(NodeId, bool)> = vec![];
    let line = |out: &mut String| {
        while out.ends_with(' ') {
            out.pop();
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
    };
    let all: Vec<NodeId> = s.doc.subtree(n).collect();
    for x in all {
        while let Some((top, block)) = open.last().copied() {
            if s.doc.ancestors(x).any(|a| a == top) {
                break;
            }
            if block {
                line(&mut out);
            }
            open.pop();
        }
        match &s.doc.node(x).data {
            NodeData::Text(t) => {
                let Some(p) = s.doc.parent(x) else { continue };
                let Some(st) = s.engine.styles().get(p) else {
                    continue;
                };
                if st.property("visibility").as_deref() == Some("hidden") {
                    continue;
                }
                if st
                    .property("white-space")
                    .is_some_and(|w| w.starts_with("pre"))
                {
                    out += t;
                    continue;
                }
                for ch in t.chars() {
                    if ch.is_ascii_whitespace() {
                        if !out.is_empty() && !out.ends_with([' ', '\n', '\t']) {
                            out.push(' ');
                        }
                    } else {
                        out.push(ch);
                    }
                }
            }
            NodeData::Element(e) => {
                if e.name == "br" {
                    out.push('\n');
                    continue;
                }
                let Some(st) = s.engine.styles().get(x) else {
                    continue;
                };
                let d = st.property("display").unwrap_or_default();
                if d == "table-cell" && !out.is_empty() && !out.ends_with(['\n', '\t']) {
                    out.push('\t');
                }
                let block = x != n
                    && !d.starts_with("inline")
                    && !matches!(d.as_str(), "contents" | "table-cell");
                if block {
                    line(&mut out);
                    if e.name == "p" && !out.is_empty() && !out.ends_with("\n\n") {
                        out.push('\n');
                    }
                }
                open.push((x, block));
            }
            _ => {}
        }
    }
    Ok(out.trim_end_matches([' ', '\n']).to_string())
}

fn set_inner_text(c: &mut Call) -> JsResult<()> {
    let (n, t) = (c.node()?, c.null_str(0)?.unwrap_or_default());
    let f = {
        let mut s = c.s();
        let f = s.doc.create(NodeData::Fragment);
        for (i, l) in t.replace("\r\n", "\n").split('\n').enumerate() {
            if i > 0 {
                let br = s.doc.create_element("br");
                s.doc.append(f, br);
            }
            if !l.is_empty() {
                let x = s.doc.create_text(l);
                s.doc.append(f, x);
            }
        }
        f
    };
    change::replace_children(c.cx, &c.w, n, Some(f))
}

fn active_inside(c: &mut Call) -> JsResult<Option<NodeId>> {
    let n = c.node()?;
    let s = c.s();
    Ok(s.style_state.focus.filter(|f| s.doc.tree_root(*f) == n))
}

/// Without a top layer, it is shown where it is; what matters is that menus and notices can be opened.
fn popover(c: &mut Call, on: bool) -> JsResult<()> {
    let n = c.node()?;
    let changed = if on {
        c.w.web.popovers.borrow_mut().insert(n)
    } else {
        c.w.web.popovers.borrow_mut().remove(&n)
    };
    if changed {
        change::set_attribute(c.cx, &c.w, n, "data-lb-popover", on.then_some("open"))?;
        c.page().fire(
            crate::events::Target::Node(n),
            crate::events::Event::plain("toggle"),
        );
    }
    Ok(())
}

/// `adoptedStyleSheets`: sheets made by script that belong to a document or a shadow tree.
pub fn adopted(c: &mut Call) -> JsResult {
    let v = c.field("adopted")?;
    if !v.is_undefined() {
        return Ok(v);
    }
    let a = c.cx.new_array(vec![]);
    c.set_field("adopted", a)?;
    Ok(a.into())
}
pub fn adopt(c: &mut Call) -> JsResult<()> {
    let list = c.cx.list_from(c.arg(0))?;
    let n = c.node()?;
    let numbers: Vec<u64> = list
        .iter()
        .filter_map(|v| match c.cx.host::<Obj>(*v).map(|o| &o.data) {
            Some(Data::Style(Style::Made(id))) => Some(*id),
            _ => None,
        })
        .collect();
    let a = c.cx.new_array(list);
    c.set_field("adopted", a)?;
    let mut s = c.s();
    let root = s.doc.root();
    s.adopt_sheets((n != root).then_some(n), numbers);
    Ok(())
}
