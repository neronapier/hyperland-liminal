//! Every change that a script makes to the document goes through here, so that whoever has to find out does:
//! observers, custom elements, scripts that are put in and images that change.
use super::{
    core::{Js, dom_error},
    event, internals,
    node::wrap,
    observer::{self, Record},
};
use crate::{
    ranges::Swap,
    state::{State, attribute, has_attribute, tag},
    world::{Run, World},
};
use lb_dom::{Namespace, NodeData, NodeId};
use lb_js::{Cx, Global, JsResult, Object, Value};
use std::rc::Rc;

/// What `customElements.define` was given.
pub struct Definition {
    pub class: Global,
    pub observed: Vec<String>,
    /// Those of `CALLS`.
    pub calls: [Global; 7],
    /// `static formAssociated`: it is one more control of a form.
    pub control: bool,
    /// Not in `static disabledFeatures`.
    pub internals: bool,
    pub shadow: bool,
    /// For `<button is="…">`: the element it extends.
    pub extends: Option<String>,
}

pub const CALLS: [&str; 7] = [
    "connectedCallback",
    "disconnectedCallback",
    "attributeChangedCallback",
    "adoptedCallback",
    "formAssociatedCallback",
    "formDisabledCallback",
    "formResetCallback",
];
pub const FORM: usize = 4;
pub const DISABLED: usize = 5;
pub const RESET: usize = 6;

/// One that calls itself while it is being inserted would never end.
const MAX_NESTED: u32 = 200;

/// Whose shadow tree starts at `root`. The contents of a `<template>` do not count.
pub fn shadow_host(doc: &lb_dom::Document, root: NodeId) -> Option<NodeId> {
    doc.host(root)
        .filter(|h| doc.shadow(*h).is_some_and(|s| s.root == root))
}

pub fn is_connected(w: &World, n: NodeId) -> bool {
    is_connected_in(&w.state.borrow(), n)
}

pub fn is_connected_in(s: &State, n: NodeId) -> bool {
    let mut top = s.doc.tree_root(n);
    while let Some(h) = shadow_host(&s.doc, top) {
        top = s.doc.tree_root(h);
    }
    top == s.doc.root()
}

pub fn insert(
    cx: &mut Cx,
    w: &Rc<World>,
    parent: NodeId,
    node: NodeId,
    before: Option<NodeId>,
) -> JsResult<()> {
    let mut before = before;
    let nodes: Vec<NodeId> = {
        let s = w.state.borrow();
        let d = &s.doc;
        let kind = &d.node(node).data;
        let holds = matches!(
            d.node(parent).data,
            NodeData::Document | NodeData::Fragment | NodeData::Element(_)
        );
        let loops = parent == node || d.ancestors(parent).any(|a| a == node);
        let text =
            matches!(d.node(parent).data, NodeData::Document) && matches!(kind, NodeData::Text(_));
        if !holds || loops || text || matches!(kind, NodeData::Document) {
            drop(s);
            return Err(dom_error(
                cx,
                w,
                "HierarchyRequestError",
                "The new child cannot go inside this parent",
            ));
        }
        if before.is_some_and(|b| d.parent(b) != Some(parent)) {
            drop(s);
            return Err(dom_error(
                cx,
                w,
                "NotFoundError",
                "The reference node is not a child of this node",
            ));
        }
        if before == Some(node) {
            before = d.next_sibling(node);
        }
        if matches!(kind, NodeData::Fragment) {
            d.children(node).collect()
        } else {
            vec![node]
        }
    };
    if nodes.is_empty() {
        return Ok(());
    }
    if w.state.borrow().doc.parent(node).is_some() {
        remove(cx, w, node)?;
    }
    let (done, previous) = {
        let mut s = w.state.borrow_mut();
        let previous = match before {
            Some(b) => s.doc.previous_sibling(b),
            None => s.doc.last_child(parent),
        };
        let done = s.doc.insert(parent, node, before);
        s.selection_makes_room(nodes[0], nodes.len());
        (done, previous)
    };
    if !done {
        return Err(dom_error(
            cx,
            w,
            "HierarchyRequestError",
            "The new child cannot go inside this parent",
        ));
    }
    observer::record(cx, w, || {
        Record::children(parent, nodes.clone(), vec![], previous, before)
    });
    entered(cx, w, &nodes)
}

/// Nodes that have just got into a tree.
pub fn entered(cx: &mut Cx, w: &Rc<World>, nodes: &[NodeId]) -> JsResult<()> {
    let Some(first) = nodes.first() else {
        return Ok(());
    };
    if !is_connected(w, *first) {
        return Ok(());
    }
    let (scripts, custom) = {
        let s = w.state.borrow();
        let (mut scripts, mut custom) = (vec![], vec![]);
        let any = !w.web.custom.borrow().is_empty();
        let mut todo: Vec<NodeId> = nodes.iter().rev().copied().collect();
        while let Some(top) = todo.pop() {
            for n in s.doc.subtree(top) {
                if tag(&s.doc, n) == "script" && !s.doc.script_started(n) {
                    scripts.push(n);
                } else if any && w.web.name_of_custom(&s.doc, n).is_some() {
                    custom.push(n);
                }
                todo.extend(s.doc.shadow(n).map(|x| x.root));
            }
        }
        (scripts, custom)
    };
    if custom.is_empty() && scripts.is_empty() {
        return Ok(());
    }
    if w.web.nested.get() > MAX_NESTED {
        return Err(cx.range_error("Elements are inserted inside each other without end"));
    }
    w.web.nested.set(w.web.nested.get() + 1);
    for n in custom {
        if !w.web.upgraded.borrow().contains(&n) {
            upgrade(cx, w, n);
        } else if is_connected(w, n) {
            react(cx, w, n, 0, &[]);
            internals::look_around(cx, w, n);
        }
    }
    for n in scripts {
        if is_connected(w, n) {
            Run {
                w: w.clone(),
                cx: Some(cx),
            }
            .prepare(n, false);
        }
    }
    w.web.nested.set(w.web.nested.get() - 1);
    Ok(())
}

pub fn remove(cx: &mut Cx, w: &Rc<World>, node: NodeId) -> JsResult<()> {
    let connected = is_connected(w, node);
    let (parent, previous, next) = {
        let mut s = w.state.borrow_mut();
        let Some(p) = s.doc.parent(node) else {
            return Ok(());
        };
        let around = (s.doc.previous_sibling(node), s.doc.next_sibling(node));
        // What had the focus, or the mouse over it, no longer has.
        let gone = |n: Option<NodeId>| {
            n.is_some_and(|n| n == node || s.doc.ancestors(n).any(|a| a == node))
        };
        let (focus, hover, active) = (
            gone(s.style_state.focus),
            gone(s.style_state.hover),
            gone(s.style_state.active),
        );
        if focus {
            s.style_state.focus = None;
        }
        if hover {
            s.style_state.hover = None;
        }
        if active {
            s.style_state.active = None;
        }
        s.selection_leaves(node);
        s.doc.detach(node);
        (p, around.0, around.1)
    };
    observer::record(cx, w, || {
        Record::children(parent, vec![], vec![node], previous, next)
    });
    if connected && !w.web.custom.borrow().is_empty() {
        let list: Vec<NodeId> = {
            let s = w.state.borrow();
            let up = w.web.upgraded.borrow();
            s.doc.subtree(node).filter(|n| up.contains(n)).collect()
        };
        for n in list {
            if !is_connected(w, n) {
                react(cx, w, n, 1, &[]);
                internals::look_around(cx, w, n);
            }
        }
    }
    Ok(())
}

/// All the children of `parent` go away and `node`, if there is one, goes in.
pub fn replace_children(
    cx: &mut Cx,
    w: &Rc<World>,
    parent: NodeId,
    node: Option<NodeId>,
) -> JsResult<()> {
    let old: Vec<NodeId> = w.state.borrow().doc.children(parent).collect();
    for n in old {
        if w.state.borrow().doc.parent(n) == Some(parent) {
            remove(cx, w, n)?;
        }
    }
    match node {
        Some(n) => insert(cx, w, parent, n, None),
        None => Ok(()),
    }
}

/// `None` takes the attribute away.
pub fn set_attribute(
    cx: &mut Cx,
    w: &Rc<World>,
    n: NodeId,
    name: &str,
    value: Option<&str>,
) -> JsResult<()> {
    let old = {
        let mut s = w.state.borrow_mut();
        let old = attribute(&s.doc, n, name).map(str::to_string);
        match value {
            // Writing the same again changes nothing that can be seen.
            Some(v) if old.as_deref() == Some(v) => {}
            Some(v) => s.doc.set_attribute(n, name, v),
            None if old.is_none() => return Ok(()),
            None => {
                s.doc.remove_attribute(n, name);
            }
        }
        if matches!(name, "width" | "height") && tag(&s.doc, n) == "canvas" {
            // It starts again, even with the same size.
            super::canvas::restart(w, &mut s, n);
        }
        if matches!(name, "src" | "srcset") && tag(&s.doc, n) == "img" && old.as_deref() != value {
            s.sync_image(n);
        }
        old
    };
    observer::record(cx, w, || Record::attribute(n, name, old.clone()));
    if name == "src" && tag(&w.state.borrow().doc, n) == "script" && is_connected(w, n) {
        Run {
            w: w.clone(),
            cx: Some(cx),
        }
        .prepare(n, false);
    }
    if w.web.upgraded.borrow().contains(&n) {
        attribute_changed(cx, w, n, name, old, value.map(str::to_string))?;
    }
    internals::attribute_set(cx, w, n, name);
    Ok(())
}

fn attribute_changed(
    cx: &mut Cx,
    w: &Rc<World>,
    n: NodeId,
    name: &str,
    old: Option<String>,
    new: Option<String>,
) -> JsResult<()> {
    let watched = {
        let s = w.state.borrow();
        let all = w.web.custom.borrow();
        w.web
            .name_of_custom(&s.doc, n)
            .and_then(|c| all.get(&c))
            .is_some_and(|d| d.observed.iter().any(|o| o == name))
    };
    if watched {
        let args = [name.js(cx, w)?, old.js(cx, w)?, new.js(cx, w)?, Value::NULL];
        react(cx, w, n, 2, &args);
    }
    Ok(())
}

/// The text of a text or a comment.
pub fn set_data(cx: &mut Cx, w: &Rc<World>, n: NodeId, text: &str) {
    let swap = {
        let s = w.state.borrow();
        match &s.doc.node(n).data {
            NodeData::Text(t)
            | NodeData::Comment(t)
            | NodeData::ProcessingInstruction { data: t, .. } => Swap::whole(t, text),
            _ => return,
        }
    };
    swap_data(cx, w, n, text, swap);
}

/// The same, when only a part of it changes.
pub fn swap_data(cx: &mut Cx, w: &Rc<World>, n: NodeId, text: &str, swap: Swap) {
    let old = {
        let mut s = w.state.borrow_mut();
        let old = match s.doc.data_mut(n) {
            NodeData::Text(t)
            | NodeData::Comment(t)
            | NodeData::ProcessingInstruction { data: t, .. } => std::mem::replace(t, text.into()),
            _ => return,
        };
        s.selection_follows_text(n, &old);
        s.ranges_follow_text(n, swap);
        old
    };
    observer::record(cx, w, || Record::text(n, old.clone()));
}

// --- Custom elements.

pub fn react(cx: &mut Cx, w: &Rc<World>, n: NodeId, which: usize, args: &[Value]) {
    let f = {
        let s = w.state.borrow();
        let all = w.web.custom.borrow();
        let d = w.web.name_of_custom(&s.doc, n).and_then(|c| all.get(&c));
        d.map(|d| d.calls[which].get())
    };
    if let (Some(f), Ok(o)) = (f.filter(|f| cx.is_callable(*f)), wrap(cx, w, n)) {
        event::call(cx, w, f, o.into(), args);
    }
}

/// An element that was there before its class was known.
pub fn upgrade(cx: &mut Cx, w: &Rc<World>, n: NodeId) {
    let class = {
        let s = w.state.borrow();
        let all = w.web.custom.borrow();
        match w.web.name_of_custom(&s.doc, n).and_then(|c| all.get(&c)) {
            Some(d) => d.class.get(),
            None => return,
        }
    };
    if !w.web.upgraded.borrow_mut().insert(n) {
        return;
    }
    let made = (|| -> JsResult<Object> {
        let o = wrap(cx, w, n)?;
        w.web.building.borrow_mut().push(Some(n));
        let depth = w.web.depth.get();
        w.web.depth.set(depth + 1);
        let r = cx.construct(class, &[]);
        w.web.depth.set(depth);
        w.web.building.borrow_mut().pop();
        r?;
        Ok(o)
    })();
    if let Err(e) = made {
        w.web.upgraded.borrow_mut().remove(&n);
        event::report(cx, w, e);
        return;
    }
    let attributes: Vec<(String, String)> = {
        let s = w.state.borrow();
        s.doc
            .element(n)
            .map(|e| {
                e.attributes
                    .iter()
                    .map(|a| (a.name.clone(), a.value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    for (k, v) in attributes {
        if let Err(e) = attribute_changed(cx, w, n, &k, None, Some(v)) {
            event::report(cx, w, e);
        }
    }
    if is_connected(w, n) {
        react(cx, w, n, 0, &[]);
    }
    internals::look_around(cx, w, n);
}

/// Those that the parser has made since the last time.
pub fn upgrade_all(cx: &mut Cx, w: &Rc<World>) {
    if w.web.custom.borrow().is_empty() {
        return;
    }
    let root = {
        let s = w.state.borrow();
        if w.web.looked.replace(s.doc.version()) == s.doc.version() {
            return;
        }
        s.doc.root()
    };
    let list: Vec<NodeId> = {
        let s = w.state.borrow();
        let up = w.web.upgraded.borrow();
        let mut out = vec![];
        let mut todo = vec![root];
        while let Some(top) = todo.pop() {
            for n in s.doc.subtree(top) {
                if !up.contains(&n) && w.web.name_of_custom(&s.doc, n).is_some() {
                    out.push(n);
                }
                todo.extend(s.doc.shadow(n).map(|x| x.root));
            }
        }
        out
    };
    for n in list {
        if w.state.borrow().doc.is_alive(n) {
            upgrade(cx, w, n);
        }
    }
}

impl super::Web {
    /// Under which name it is defined, if it is.
    pub fn name_of_custom(&self, doc: &lb_dom::Document, n: NodeId) -> Option<String> {
        let e = doc.element(n).filter(|e| e.namespace == Namespace::Html)?;
        let all = self.custom.borrow();
        if e.name.contains('-') {
            return all.contains_key(&e.name).then(|| e.name.clone());
        }
        let is = has_attribute(doc, n, "is").then(|| attribute(doc, n, "is"))??;
        all.get(is)
            .is_some_and(|d| d.extends.as_deref() == Some(&*e.name))
            .then(|| is.to_string())
    }
}
