//! The document tree. Nodes live in an arena and are named by `NodeId`, so script, style and layout can all
//! keep references to them without sharing memory.
//!
//! Nodes that leave the tree stay in the arena, because somebody may still hold them. `Document::collect` frees those
//! nobody holds. A place in the arena is used again, but never under the same `NodeId`: an id kept by mistake names a
//! dead node (`is_alive`), which reads as an empty fragment out of the tree and ignores changes. It never names another.
mod collect;
mod edit;
mod ids;

pub use edit::{Position, utf16_to_byte};
use ids::Ids;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct NodeId {
    place: NonZeroU32,
    generation: u32,
}

impl NodeId {
    /// Its place in the arena, for tables beside the tree. After a `collect` another node may take the place of a dead
    /// one: a table that outlives it has to keep the whole `NodeId` and compare.
    pub fn index(self) -> usize {
        self.place.get() as usize - 1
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
    /// `<?target data?>`: marks a place in the document and is never shown.
    ProcessingInstruction {
        target: String,
        data: String,
    },
}

#[derive(Clone, Debug)]
pub struct Node {
    pub data: NodeData,
    // Places, not whole ids: a link always leads to a living node, which knows its generation. It is a fifth less
    // memory for each node.
    parent: Option<NonZeroU32>,
    first: Option<NonZeroU32>,
    last: Option<NonZeroU32>,
    previous: Option<NonZeroU32>,
    next: Option<NonZeroU32>,
    /// Even while the node lives, odd while its place is free.
    generation: u32,
}

impl Node {
    fn new(data: NodeData, generation: u32) -> Self {
        Self {
            data,
            parent: None,
            first: None,
            last: None,
            previous: None,
            next: None,
            generation,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShadowMode {
    Open,
    Closed,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ShadowRoot {
    /// A `Fragment` with the contents, which are not children of the host.
    pub root: NodeId,
    pub mode: ShadowMode,
    pub delegates_focus: bool,
    pub clonable: bool,
    pub serializable: bool,
    /// Whether script says which slot takes each child (`slotAssignment: "manual"`).
    pub manual_slots: bool,
}

#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    /// Free places in `nodes`.
    free: Vec<u32>,
    /// What a dead id reads.
    dead: Node,
    /// Where writes to a dead id end up.
    trash: NodeData,
    ids: Ids,
    shadows: HashMap<NodeId, ShadowRoot>,
    /// From the root of a template's contents or of a shadow tree to the element it belongs to.
    hosts: HashMap<NodeId, NodeId>,
    /// Form controls the parser gave to a form that is not their ancestor.
    forms: HashMap<NodeId, NodeId>,
    /// The `<script>` elements that must not run (again).
    started: HashSet<NodeId>,
    /// Nodes made or taken out since the last `collect`.
    loose: usize,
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
            free: vec![],
            dead: Node::new(NodeData::Fragment, 1),
            trash: NodeData::Fragment,
            ids: Ids::default(),
            shadows: HashMap::new(),
            hosts: HashMap::new(),
            forms: HashMap::new(),
            started: HashSet::new(),
            loose: 0,
            quirks: QuirksMode::default(),
            version: 0,
        };
        d.create(NodeData::Document);
        d
    }

    pub fn root(&self) -> NodeId {
        NodeId {
            place: NonZeroU32::MIN,
            generation: 0,
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// A new node, outside the tree until it is inserted.
    pub fn create(&mut self, data: NodeData) -> NodeId {
        let has_id = matches!(&data, NodeData::Element(e) if e.attribute("id").is_some());
        self.loose += 1;
        let id = if let Some(place) = self.free.pop() {
            let slot = &mut self.nodes[place as usize - 1];
            *slot = Node::new(data, slot.generation.wrapping_add(1));
            NodeId {
                place: NonZeroU32::new(place).expect("places start at one"),
                generation: slot.generation,
            }
        } else {
            self.nodes.push(Node::new(data, 0));
            let n = u32::try_from(self.nodes.len())
                .ok()
                .and_then(NonZeroU32::new);
            NodeId {
                place: n.expect("fewer than four thousand million nodes"),
                generation: 0,
            }
        };
        if has_id {
            self.ids.touch(id, self.nodes.len());
        }
        id
    }

    /// Whether the id still names a node. Only `collect` and `release` end one.
    pub fn is_alive(&self, id: NodeId) -> bool {
        self.nodes
            .get(id.index())
            .is_some_and(|n| n.generation == id.generation)
    }

    /// How many nodes there are, in the tree or out of it.
    pub fn len(&self) -> usize {
        self.nodes.len() - self.free.len()
    }
    /// Never: the document itself is a node.
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn node(&self, id: NodeId) -> &Node {
        match self.nodes.get(id.index()) {
            Some(n) if n.generation == id.generation => n,
            _ => &self.dead,
        }
    }

    fn follow(&self, link: Option<NonZeroU32>) -> Option<NodeId> {
        link.map(|place| NodeId {
            place,
            generation: self.nodes[place.get() as usize - 1].generation,
        })
    }

    /// Only for ids already known to be alive, such as the links of a living node.
    fn slot(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.index()]
    }

    /// To change its data. It counts as a change even if nothing is written.
    pub fn data_mut(&mut self, id: NodeId) -> &mut NodeData {
        self.version += 1;
        if !self.is_alive(id) {
            self.trash = NodeData::Fragment;
            return &mut self.trash;
        }
        if !matches!(self.node(id).data, NodeData::Text(_)) {
            self.ids.touch(id, self.nodes.len());
        }
        &mut self.nodes[id.index()].data
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.node(id).data {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.follow(self.node(id).parent)
    }
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.follow(self.node(id).first)
    }
    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.follow(self.node(id).last)
    }
    pub fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.follow(self.node(id).previous)
    }
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.follow(self.node(id).next)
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
        if child == parent
            || child == self.root()
            || !self.is_alive(parent)
            || !self.is_alive(child)
            || self.would_loop(parent, child)
        {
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
        let (up, at) = (Some(parent.place), Some(child.place));
        let n = self.slot(child);
        (n.parent, n.previous, n.next) = (up, previous.map(|p| p.place), before.map(|b| b.place));
        match previous {
            Some(p) => self.slot(p).next = at,
            None => self.slot(parent).first = at,
        }
        match before {
            Some(b) => self.slot(b).previous = at,
            None => self.slot(parent).last = at,
        }
        self.version += 1;
        true
    }

    /// Takes it out of the tree, with what hangs from it. It can be inserted again.
    pub fn detach(&mut self, id: NodeId) {
        let (Some(parent), previous, next) = (
            self.parent(id),
            self.previous_sibling(id),
            self.next_sibling(id),
        ) else {
            return;
        };
        let n = self.slot(id);
        (n.parent, n.previous, n.next) = (None, None, None);
        let (before, after) = (previous.map(|p| p.place), next.map(|n| n.place));
        match previous {
            Some(p) => self.slot(p).next = after,
            None => self.slot(parent).first = after,
        }
        match next {
            Some(x) => self.slot(x).previous = before,
            None => self.slot(parent).last = before,
        }
        self.loose += 1;
        self.version += 1;
    }

    /// Whether `child`, or something it holds, holds `parent`. What holds nothing is not looked at: a parser that adds
    /// new nodes to a deep tree does not climb it every time.
    fn would_loop(&self, parent: NodeId, child: NodeId) -> bool {
        let n = self.node(child);
        let holds = n.first.is_some()
            || matches!(&n.data, NodeData::Element(e) if e.template.is_some())
            || self.shadows.contains_key(&child);
        holds
            && std::iter::successors(Some(parent), |n| {
                self.parent(*n).or_else(|| self.hosts.get(n).copied())
            })
            .any(|a| a == child)
    }

    /// The top of the tree it is in: the document, a loose node, or the root of a template or of a shadow tree.
    pub fn tree_root(&self, id: NodeId) -> NodeId {
        self.ancestors(id).last().unwrap_or(id)
    }

    /// Makes the contents of a `<template>`, if it has none, and returns their root.
    pub fn template_contents(&mut self, template: NodeId) -> Option<NodeId> {
        if let Some(t) = self.element(template)?.template {
            return Some(t);
        }
        let contents = self.create(NodeData::Fragment);
        self.hosts.insert(contents, template);
        if let NodeData::Element(e) = &mut self.slot(template).data {
            e.template = Some(contents);
        }
        Some(contents)
    }

    /// Gives `host` a shadow tree. `None` if it has one already or is not of those that can: custom elements and some
    /// of HTML.
    pub fn attach_shadow(&mut self, host: NodeId, mode: ShadowMode) -> Option<&mut ShadowRoot> {
        let e = self.element(host)?;
        let can = matches!(
            e.name.as_str(),
            "article"
                | "aside"
                | "blockquote"
                | "body"
                | "div"
                | "footer"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "header"
                | "main"
                | "nav"
                | "p"
                | "section"
                | "span"
        ) || e.name.contains('-') && e.name.starts_with(|c: char| c.is_ascii_lowercase());
        if e.namespace != Namespace::Html || !can {
            return None;
        }
        if self.shadows.contains_key(&host) {
            return None;
        }
        let root = self.create(NodeData::Fragment);
        self.hosts.insert(root, host);
        self.version += 1;
        Some(self.shadows.entry(host).or_insert(ShadowRoot {
            root,
            mode,
            delegates_focus: false,
            clonable: false,
            serializable: false,
            manual_slots: false,
        }))
    }

    pub fn shadow(&self, host: NodeId) -> Option<&ShadowRoot> {
        self.shadows.get(&host)
    }

    /// The element a shadow tree or a template's contents belong to.
    pub fn host(&self, root: NodeId) -> Option<NodeId> {
        self.hosts.get(&root).copied()
    }

    /// The *already started* mark of a `<script>`: it must not run (again).
    pub fn script_started(&self, id: NodeId) -> bool {
        self.started.contains(&id)
    }
    pub fn set_script_started(&mut self, id: NodeId, started: bool) {
        if !started {
            self.started.remove(&id);
        } else if self.is_alive(id) {
            self.started.insert(id);
        }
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
        for _ in 0..1_000_000 {
            let n = d.create(NodeData::Fragment);
            assert!(d.append(at, n));
            at = n;
        }
        assert_eq!(d.subtree(d.root()).count(), 1_000_001);
    }
}
