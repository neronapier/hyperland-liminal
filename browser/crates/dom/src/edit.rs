//! What script, forms and editing need on top of the links: making, copying, joining and cutting nodes.
use crate::{Attribute, Document, Element, Namespace, NodeData, NodeId, ShadowRoot};
use std::cmp::Ordering;

/// A place in the tree, as in a `Range`: between two children, or inside a text. In texts and comments `offset` counts
/// UTF-16 units, like script does; in the rest, children.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Position {
    pub node: NodeId,
    pub offset: usize,
}

/// The byte where the UTF-16 unit `offset` starts. Inside a pair, or past the end, the next possible place.
pub fn utf16_to_byte(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (at, c) in text.char_indices() {
        if units >= offset {
            return at;
        }
        units += c.len_utf16();
    }
    text.len()
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

impl Document {
    pub fn create_element(&mut self, name: &str) -> NodeId {
        self.create(NodeData::Element(Element {
            name: name.into(),
            ..Element::default()
        }))
    }

    pub fn create_text(&mut self, text: &str) -> NodeId {
        self.create(NodeData::Text(text.into()))
    }

    /// `None` for whatever is not an element.
    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        self.element(id)?;
        match self.data_mut(id) {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: &str) {
        let Some(e) = self.element_mut(id) else {
            return;
        };
        match e.attributes.iter_mut().find(|a| a.name == name) {
            Some(a) => a.value = value.into(),
            None => e.attributes.push(Attribute {
                name: name.into(),
                value: value.into(),
            }),
        }
    }

    /// Returns the value it had.
    pub fn remove_attribute(&mut self, id: NodeId, name: &str) -> Option<String> {
        self.element(id)?.attribute(name)?;
        let e = self.element_mut(id)?;
        let at = e.attributes.iter().position(|a| a.name == name)?;
        Some(e.attributes.remove(at).value)
    }

    /// Inserts as script does: of a fragment, its children go in and it is left empty.
    pub fn insert(&mut self, parent: NodeId, node: NodeId, before: Option<NodeId>) -> bool {
        if !matches!(self.node(node).data, NodeData::Fragment) || !self.is_alive(node) {
            return self.insert_before(parent, node, before);
        }
        if parent == node
            || !self.is_alive(parent)
            || before.is_some_and(|b| self.parent(b) != Some(parent))
            || self.would_loop(parent, node)
        {
            return false;
        }
        while let Some(c) = self.first_child(node) {
            // A child that cannot go in would come back for ever.
            if !self.insert_before(parent, c, before) {
                return false;
            }
        }
        true
    }

    pub fn remove_children(&mut self, id: NodeId) {
        while let Some(c) = self.first_child(id) {
            self.detach(c);
        }
    }

    /// Adds text before `before` or at the end, joining it to the text that is already there.
    pub fn insert_text(&mut self, parent: NodeId, before: Option<NodeId>, text: &str) {
        let previous = match before {
            Some(b) => self.previous_sibling(b),
            None => self.last_child(parent),
        };
        if let Some(p) = previous
            && let NodeData::Text(t) = &mut self.slot(p).data
        {
            t.push_str(text);
            self.version += 1;
            return;
        }
        let n = self.create_text(text);
        self.insert_before(parent, n, before);
    }

    /// Joins neighbouring texts and drops empty ones, in all that hangs from `id`.
    pub fn normalize(&mut self, id: NodeId) {
        let mut next = self.first_in(id, id);
        while let Some(n) = next {
            next = self.first_in(n, id);
            let NodeData::Text(t) = &self.node(n).data else {
                continue;
            };
            if t.is_empty() {
                self.detach(n);
                continue;
            }
            let mut more = String::new();
            while let Some(s) = self.next_sibling(n)
                && let NodeData::Text(t) = &self.node(s).data
            {
                more.push_str(t);
                next = self.first_in(s, id);
                self.detach(s);
            }
            if !more.is_empty()
                && let NodeData::Text(t) = self.data_mut(n)
            {
                t.push_str(&more);
            }
        }
    }

    /// The node after `at` in document order, without leaving `top`.
    fn first_in(&self, at: NodeId, top: NodeId) -> Option<NodeId> {
        self.first_child(at).or_else(|| self.after(at, top))
    }

    /// The node after all that hangs from `at`, without leaving `top`.
    fn after(&self, mut at: NodeId, top: NodeId) -> Option<NodeId> {
        while at != top {
            if let Some(s) = self.next_sibling(at) {
                return Some(s);
            }
            at = self.parent(at)?;
        }
        None
    }

    /// A loose copy; with `deep`, of all that hangs from it too, contents of templates included.
    pub fn clone_node(&mut self, id: NodeId, deep: bool) -> NodeId {
        self.copy(None, id, deep)
    }

    /// A loose copy of a node of another document. The original stays where it was.
    pub fn import(&mut self, from: &Document, id: NodeId, deep: bool) -> NodeId {
        self.copy(Some(from), id, deep)
    }

    /// Brings a node from another document: it leaves that one, and here it has a new id.
    pub fn adopt(&mut self, from: &mut Document, id: NodeId) -> NodeId {
        from.detach(id);
        let new = self.copy(Some(from), id, true);
        from.release(id);
        new
    }

    fn copy(&mut self, from: Option<&Document>, id: NodeId, deep: bool) -> NodeId {
        let new = self.copy_one(from, id);
        if !deep {
            self.copy_shadow(from, id, new, &mut vec![]);
            return new;
        }
        // Pairs of trees still to copy: a root and the copy its children go to.
        let mut pending = vec![(id, new)];
        while let Some((top, copy)) = pending.pop() {
            let (mut at, mut into) = (top, copy);
            loop {
                let source = from.unwrap_or(self);
                let contents = source.element(at).and_then(|e| e.template);
                if let Some(contents) = contents
                    && let Some(c) = self.template_contents(into)
                {
                    pending.push((contents, c));
                }
                self.copy_shadow(from, at, into, &mut pending);
                let source = from.unwrap_or(self);
                if let Some(c) = source.first_child(at) {
                    let n = self.copy_one(from, c);
                    self.insert_before(into, n, None);
                    (at, into) = (c, n);
                    continue;
                }
                let next = loop {
                    let source = from.unwrap_or(self);
                    if at == top {
                        break None;
                    }
                    let Some(up) = self.parent(into) else {
                        break None;
                    };
                    if let Some(s) = source.next_sibling(at) {
                        break Some((s, up));
                    }
                    let Some(parent) = source.parent(at) else {
                        break None;
                    };
                    (at, into) = (parent, up);
                };
                let Some((sibling, parent)) = next else { break };
                let n = self.copy_one(from, sibling);
                self.insert_before(parent, n, None);
                (at, into) = (sibling, n);
            }
        }
        new
    }

    fn copy_one(&mut self, from: Option<&Document>, id: NodeId) -> NodeId {
        let source = from.unwrap_or(self);
        let started = source.script_started(id);
        let mut data = match &source.node(id).data {
            // A document has only one root: its copy is a fragment.
            NodeData::Document => NodeData::Fragment,
            other => other.clone(),
        };
        let mut template = false;
        if let NodeData::Element(e) = &mut data {
            template = e.template.take().is_some();
        }
        let new = self.create(data);
        self.set_script_started(new, started);
        if template {
            self.template_contents(new);
        }
        new
    }

    fn copy_shadow(
        &mut self,
        from: Option<&Document>,
        id: NodeId,
        new: NodeId,
        pending: &mut Vec<(NodeId, NodeId)>,
    ) {
        let Some(old) = from.unwrap_or(self).shadow(id).cloned() else {
            return;
        };
        if old.clonable
            && let Some(s) = self.attach_shadow(new, old.mode)
        {
            *s = ShadowRoot {
                root: s.root,
                ..old
            };
            pending.push((old.root, s.root));
        }
    }

    /// Which one comes first in the document. `None` if they are in different trees.
    pub fn compare(&self, a: NodeId, b: NodeId) -> Option<Ordering> {
        if a == b {
            return Some(Ordering::Equal);
        }
        let path = |n| {
            let mut p: Vec<_> = std::iter::once(n).chain(self.ancestors(n)).collect();
            p.reverse();
            p
        };
        let (pa, pb) = (path(a), path(b));
        if pa[0] != pb[0] {
            return None;
        }
        let same = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
        let (Some(&x), Some(&y)) = (pa.get(same), pb.get(same)) else {
            return Some(pa.len().cmp(&pb.len()));
        };
        // Both ways at once: the cost is their distance, not the number of siblings.
        let (mut forth, mut back) = (Some(x), Some(x));
        while forth.is_some() || back.is_some() {
            forth = forth.and_then(|n| self.next_sibling(n));
            back = back.and_then(|n| self.previous_sibling(n));
            if forth == Some(y) {
                return Some(Ordering::Less);
            }
            if back == Some(y) {
                return Some(Ordering::Greater);
            }
        }
        None
    }

    /// The form a control belongs to: the one its `form` attribute names, the one the parser gave it, or the nearest
    /// one around it.
    pub fn form_owner(&self, id: NodeId) -> Option<NodeId> {
        let is_form = |n: &NodeId| {
            self.element(*n)
                .is_some_and(|e| e.namespace == Namespace::Html && e.name == "form")
        };
        let root = self.tree_root(id);
        if root == self.root()
            && let Some(name) = self.element(id)?.attribute("form")
        {
            return self.by_id(name).filter(is_form);
        }
        if let Some(form) = self.forms.get(&id)
            && self.is_alive(*form)
            && self.tree_root(*form) == root
        {
            return Some(*form);
        }
        self.ancestors(id).find(is_form)
    }

    /// For the parser: a control inside markup so broken that its form is not its ancestor.
    pub fn set_form_owner(&mut self, control: NodeId, form: NodeId) {
        if self.is_alive(control) && self.is_alive(form) {
            self.forms.insert(control, form);
        }
    }

    /// Forgets what the parser said of `control`, which moved to another place.
    pub fn reset_form_owner(&mut self, control: NodeId) {
        self.forms.remove(&control);
    }

    /// Cuts a text in two and returns the second half, already in its place (`splitText`).
    pub fn split_text(&mut self, id: NodeId, offset: usize) -> Option<NodeId> {
        let NodeData::Text(t) = &self.node(id).data else {
            return None;
        };
        let at = utf16_to_byte(t, offset);
        let NodeData::Text(t) = self.data_mut(id) else {
            return None;
        };
        let rest = t.split_off(at);
        let new = self.create(NodeData::Text(rest));
        if let Some(parent) = self.parent(id) {
            self.insert_before(parent, new, self.next_sibling(id));
        }
        Some(new)
    }

    /// The largest `offset` of a `Position` in this node.
    pub fn length(&self, id: NodeId) -> usize {
        match &self.node(id).data {
            NodeData::Text(t) | NodeData::Comment(t) => utf16_len(t),
            NodeData::ProcessingInstruction { data, .. } => utf16_len(data),
            _ => self.children(id).count(),
        }
    }

    /// The text between two places in document order, such as the start and end of a selection.
    pub fn text_between(&self, start: Position, end: Position) -> String {
        let mut out = String::new();
        let slice = |n: NodeId, from: usize, to: Option<usize>| match &self.node(n).data {
            NodeData::Text(t) => {
                let (a, b) = (
                    utf16_to_byte(t, from),
                    to.map_or(t.len(), |to| utf16_to_byte(t, to)),
                );
                t.get(a..b).unwrap_or_default()
            }
            _ => "",
        };
        if start.node == end.node && self.first_child(start.node).is_none() {
            return slice(start.node, start.offset, Some(end.offset)).into();
        }
        let top = self.tree_root(start.node);
        // The first node past the place, in document order.
        let past = |p: Position| match self.first_child(p.node) {
            Some(_) => self
                .children(p.node)
                .nth(p.offset)
                .or_else(|| self.after(p.node, top)),
            None => self.after(p.node, top),
        };
        out.push_str(slice(start.node, start.offset, None));
        let last = match self.first_child(end.node) {
            Some(_) => past(end),
            None => Some(end.node),
        };
        let mut at = past(start);
        while let Some(n) = at
            && at != last
        {
            out.push_str(slice(n, 0, None));
            at = self.first_in(n, top);
        }
        if at == Some(end.node) && self.first_child(end.node).is_none() {
            out.push_str(slice(end.node, 0, Some(end.offset)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_whole_and_apart() {
        let mut d = Document::new();
        let div = d.create_element("div");
        d.set_attribute(div, "id", "uno");
        let t = d.create_element("template");
        let inside = d.template_contents(t).unwrap();
        d.insert_text(inside, None, "guardado");
        d.append(div, t);
        for text in ["a", "b"] {
            let p = d.create_element("p");
            d.insert_text(p, None, text);
            d.append(div, p);
        }
        let copy = d.clone_node(div, true);
        d.set_attribute(copy, "id", "dos");
        assert_eq!((d.text(copy), d.parent(copy)), ("ab".into(), None));
        assert_eq!(d.element(div).unwrap().attribute("id"), Some("uno"));
        let t2 = d.first_child(copy).unwrap();
        let inside2 = d.element(t2).unwrap().template.unwrap();
        assert!(inside2 != inside && d.text(inside2) == "guardado");
        assert_eq!(d.host(inside2), Some(t2));
        let shallow = d.clone_node(div, false);
        assert_eq!(d.first_child(shallow), None);

        let mut other = Document::new();
        let here = other.adopt(&mut d, div);
        assert_eq!(other.text(here), "ab");
        assert!(!d.is_alive(div) && !d.is_alive(inside));
    }

    #[test]
    fn a_template_never_goes_inside_itself() {
        let mut d = Document::new();
        let t = d.create_element("template");
        let contents = d.template_contents(t).unwrap();
        let p = d.create_element("p");
        assert!(d.append(contents, p) && !d.append(p, t));
        let f = d.create(NodeData::Fragment);
        d.append(f, t);
        assert!(!d.insert(p, f, None));
        assert_eq!(d.parent(t), Some(f));
    }

    #[test]
    fn fragments_pour_their_children() {
        let mut d = Document::new();
        let (f, p, last) = (
            d.create(NodeData::Fragment),
            d.create_element("p"),
            d.create_text("!"),
        );
        d.append(p, last);
        for t in ["a", "b"] {
            let n = d.create_text(t);
            d.append(f, n);
        }
        assert!(d.insert(p, f, Some(last)));
        assert_eq!((d.text(p), d.first_child(f)), ("ab!".into(), None));
    }

    #[test]
    fn normalizes() {
        let mut d = Document::new();
        let (p, b) = (d.create_element("p"), d.create_element("b"));
        for t in ["", "a", "", "b"] {
            let n = d.create_text(t);
            d.append(p, n);
        }
        d.append(p, b);
        for (into, t) in [(b, ""), (p, "c"), (p, "")] {
            let n = d.create_text(t);
            d.append(into, n);
        }
        d.normalize(p);
        assert_eq!(d.children(p).count(), 3);
        assert_eq!((d.text(p), d.first_child(b)), ("abc".into(), None));
    }

    #[test]
    fn by_id_follows_every_change() {
        let mut d = Document::new();
        let (a, b) = (d.create_element("a"), d.create_element("b"));
        d.set_attribute(a, "id", "x");
        d.set_attribute(b, "id", "x");
        assert_eq!(d.by_id("x"), None);
        d.append(d.root(), a);
        assert_eq!(d.by_id("x"), Some(a));
        d.insert_before(d.root(), b, Some(a));
        assert_eq!(d.by_id("x"), Some(b));
        d.set_attribute(b, "id", "y");
        assert_eq!((d.by_id("x"), d.by_id("y")), (Some(a), Some(b)));
        d.detach(a);
        assert_eq!(d.by_id("x"), None);
        d.collect([]);
        d.remove_attribute(b, "id");
        assert_eq!(
            (d.by_id("x"), d.by_id("y"), d.by_id("")),
            (None, None, None)
        );
    }

    #[test]
    fn order_in_the_document() {
        let mut d = Document::new();
        let (p, b, i) = (
            d.create_element("p"),
            d.create_element("b"),
            d.create_element("i"),
        );
        d.append(p, b);
        d.append(p, i);
        assert_eq!(d.compare(p, i), Some(Ordering::Less));
        assert_eq!(d.compare(i, b), Some(Ordering::Greater));
        assert_eq!(d.compare(d.root(), b), None);
    }

    #[test]
    fn cuts_text_by_utf16() {
        let mut d = Document::new();
        let (p, b) = (d.create_element("p"), d.create_element("b"));
        let t = d.create_text("a\u{1f600}ñz");
        d.append(p, t);
        d.append(p, b);
        d.insert_text(b, None, "fin");
        let end = d.first_child(b).unwrap();
        let at = |node, offset| Position { node, offset };
        assert_eq!(d.text_between(at(t, 3), at(t, 4)), "ñ");
        assert_eq!(d.text_between(at(t, 4), at(end, 2)), "zfi");
        assert_eq!(d.text_between(at(p, 0), at(p, 1)), "a\u{1f600}ñz");
        assert_eq!(d.text_between(at(p, 1), at(p, 2)), "fin");
        assert_eq!(d.text_between(at(p, 0), at(p, 2)), "a\u{1f600}ñzfin");
        let rest = d.split_text(t, 3).unwrap();
        assert_eq!(
            (d.text(t), d.text(rest)),
            ("a\u{1f600}".into(), "ñz".into())
        );
        assert_eq!((d.length(rest), d.next_sibling(rest)), (2, Some(b)));
    }

    #[test]
    fn copies_deep_trees() {
        let mut d = Document::new();
        let top = d.create_element("a");
        let mut at = top;
        for _ in 0..300_000 {
            let n = d.create_element("a");
            d.append(at, n);
            at = n;
        }
        let copy = d.clone_node(top, true);
        assert_eq!(d.subtree(copy).count(), 300_001);
        assert_eq!(d.release(copy), 300_001);
    }
}
