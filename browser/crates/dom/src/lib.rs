//! The document tree. Nodes live in an arena and are named by `NodeId`, so script, style and layout can all
//! keep references to them without sharing memory.
use std::num::NonZeroU32;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct NodeId(NonZeroU32);

impl NodeId {
    pub fn index(self) -> usize {
        self.0.get() as usize - 1
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Namespace {
    #[default]
    Html,
    Svg,
    MathMl,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum QuirksMode {
    #[default]
    NoQuirks,
    LimitedQuirks,
    Quirks,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attribute {
    /// As the parser leaves it: in lower case for HTML.
    pub name: String,
    pub value: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Element {
    pub namespace: Namespace,
    pub name: String,
    pub attributes: Vec<Attribute>,
    /// Only for `<template>`: the root of its contents, which are not its children.
    pub template: Option<NodeId>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attribute("class")
            .unwrap_or_default()
            .split_ascii_whitespace()
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NodeData {
    Document,
    Fragment,
    Doctype {
        name: String,
        public_id: String,
        system_id: String,
    },
    Element(Element),
    Text(String),
    Comment(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub data: NodeData,
    parent: Option<NodeId>,
    first: Option<NodeId>,
    last: Option<NodeId>,
    previous: Option<NodeId>,
    next: Option<NodeId>,
}

#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    pub quirks: QuirksMode,
    /// Grows with every change, so that style and layout know when what they keep is old.
    version: u64,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        let mut d = Self {
            nodes: vec![],
            quirks: QuirksMode::default(),
            version: 0,
        };
        d.create(NodeData::Document);
        d
    }

    pub fn root(&self) -> NodeId {
        NodeId(NonZeroU32::MIN)
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// A new node, outside the tree until it is inserted.
    pub fn create(&mut self, data: NodeData) -> NodeId {
        self.nodes.push(Node {
            data,
            parent: None,
            first: None,
            last: None,
            previous: None,
            next: None,
        });
        let n = u32::try_from(self.nodes.len())
            .ok()
            .and_then(NonZeroU32::new);
        NodeId(n.expect("fewer than four thousand million nodes"))
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    /// To change its data. It counts as a change even if nothing is written.
    pub fn data_mut(&mut self, id: NodeId) -> &mut NodeData {
        self.version += 1;
        &mut self.nodes[id.index()].data
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.node(id).data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).first
    }
    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).last
    }
    pub fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).previous
    }
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).next
    }

    pub fn children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.first_child(id), |n| self.next_sibling(*n))
    }

    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.parent(id), |n| self.parent(*n))
    }

    /// `id` and all that hangs from it, in document order. Without recursion: a page can nest as deep as it wants.
    pub fn subtree(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), move |&n| {
            if let Some(c) = self.first_child(n) {
                return Some(c);
            }
            let mut at = n;
            while at != id {
                if let Some(s) = self.next_sibling(at) {
                    return Some(s);
                }
                at = self.parent(at)?;
            }
            None
        })
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) -> bool {
        self.insert_before(parent, child, None)
    }

    /// Moves `child` under `parent`, before `before` or at the end. `false`, and nothing changes, if the result would
    /// not be a tree. A fragment is inserted as any other node: whoever calls moves its children one by one.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) -> bool {
        if child == parent || child == self.root() || self.ancestors(parent).any(|a| a == child) {
            return false;
        }
        if before.is_some_and(|b| self.parent(b) != Some(parent)) {
            return false;
        }
        if before == Some(child) {
            return true;
        }
        self.detach(child);
        let previous = match before {
            Some(b) => self.previous_sibling(b),
            None => self.last_child(parent),
        };
        let n = &mut self.nodes[child.index()];
        (n.parent, n.previous, n.next) = (Some(parent), previous, before);
        match previous {
            Some(p) => self.nodes[p.index()].next = Some(child),
            None => self.nodes[parent.index()].first = Some(child),
        }
        match before {
            Some(b) => self.nodes[b.index()].previous = Some(child),
            None => self.nodes[parent.index()].last = Some(child),
        }
        self.version += 1;
        true
    }

    /// Takes it out of the tree, with what hangs from it. It can be inserted again.
    pub fn detach(&mut self, id: NodeId) {
        let n = &mut self.nodes[id.index()];
        let (parent, previous, next) = (n.parent.take(), n.previous.take(), n.next.take());
        let Some(parent) = parent else { return };
        match previous {
            Some(p) => self.nodes[p.index()].next = next,
            None => self.nodes[parent.index()].first = next,
        }
        match next {
            Some(x) => self.nodes[x.index()].previous = previous,
            None => self.nodes[parent.index()].last = previous,
        }
        self.version += 1;
    }

    /// The text of the node and of all that hangs from it (`textContent`).
    pub fn text(&self, id: NodeId) -> String {
        self.subtree(id)
            .filter_map(|n| match &self.node(n).data {
                NodeData::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(d: &mut Document, t: &str) -> NodeId {
        d.create(NodeData::Text(t.into()))
    }

    #[test]
    fn moves_and_order() {
        let mut d = Document::new();
        let (a, b, c) = (text(&mut d, "a"), text(&mut d, "b"), text(&mut d, "c"));
        let r = d.root();
        assert!(d.append(r, a) && d.append(r, c) && d.insert_before(r, b, Some(c)));
        assert_eq!(d.text(r), "abc");
        assert!(d.insert_before(r, c, Some(a)));
        assert_eq!((d.text(r), d.last_child(r)), ("cab".into(), Some(b)));
        d.detach(a);
        assert_eq!(
            (d.text(r), d.parent(a), d.previous_sibling(b)),
            ("cb".into(), None, Some(c))
        );
    }

    #[test]
    fn never_a_cycle() {
        let mut d = Document::new();
        let (a, b) = (d.create(NodeData::Fragment), d.create(NodeData::Fragment));
        assert!(d.append(a, b));
        assert!(!d.append(b, a) && !d.append(a, a));
        let r = d.root();
        assert!(!d.append(a, r));
        assert_eq!(d.subtree(a).collect::<Vec<_>>(), [a, b]);
    }

    #[test]
    fn deep_trees_do_not_overflow() {
        let mut d = Document::new();
        let mut at = d.root();
        for _ in 0..200_000 {
            let n = d.create(NodeData::Fragment);
            // Straight to the links: `append` looks at every ancestor.
            d.nodes[n.index()].parent = Some(at);
            d.nodes[at.index()].first = Some(n);
            d.nodes[at.index()].last = Some(n);
            at = n;
        }
        assert_eq!(d.subtree(d.root()).count(), 200_001);
    }
}
