//! Writing in the page itself, where it says `contenteditable`: what each key and each order change in the tree.
use crate::{
    events::{Clip, Detail, Event, Target},
    forms::{is_text_field, step},
    protocol::Mods,
    ranges::Swap,
    state::{State, tag},
    web::change,
    world::Run,
};
use lb_css::style::{Display, WhiteSpaceCollapse};
use lb_dom::{Document, NodeData, NodeId};
use lb_layout::{Move, TextPosition, editing_host, says_editable};
use std::time::{Duration, Instant};

pub type Span = (TextPosition, TextPosition);

/// One change of the tree, that can be undone.
#[derive(Debug, Clone)]
enum Step {
    Put {
        parent: NodeId,
        node: NodeId,
        next: Option<NodeId>,
    },
    Take {
        parent: NodeId,
        node: NodeId,
        next: Option<NodeId>,
    },
    Text {
        node: NodeId,
        old: String,
        new: String,
    },
    Attribute {
        node: NodeId,
        name: String,
        old: Option<String>,
        new: Option<String>,
    },
}

#[derive(Debug)]
struct Entry {
    steps: Vec<Step>,
    kind: String,
    before: Option<Span>,
    after: Option<Span>,
    at: Instant,
}

#[derive(Default, Debug)]
pub struct Editing {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// What is being changed now.
    steps: Vec<Step>,
    /// Bold and the like, asked for with nothing selected: for what is written next, there.
    turned: Vec<(String, bool, String)>,
    turned_at: Option<TextPosition>,
    /// What an input method has not finished: where it starts and how long it is.
    pub composing: Option<(TextPosition, usize)>,
    /// The one that the page knows of.
    pub told: Option<Span>,
    /// Those that the page has made.
    pub ranges: crate::ranges::Ranges,
}

const MAX_UNDO: usize = 200;
/// Written without stopping longer than this, it is undone at once.
const PAUSE: Duration = Duration::from_millis(1500);
/// Nobody has a document so deep, and it could be made on purpose.
const DEEP: usize = 400;

impl Editing {
    pub fn held(&self) -> impl Iterator<Item = NodeId> + '_ {
        let entries = self.undo.iter().chain(&self.redo);
        let steps = entries.flat_map(|e| &e.steps).chain(&self.steps);
        let of_step = |s: &Step| match s {
            Step::Put { parent, node, next } | Step::Take { parent, node, next } => {
                [Some(*parent), Some(*node), *next]
            }
            Step::Text { node, .. } | Step::Attribute { node, .. } => [Some(*node), None, None],
        };
        let told = self.told.iter().flat_map(|t| [t.0.node, t.1.node]);
        let here = self.composing.iter().map(|c| c.0.node);
        let turned = self.turned_at.iter().map(|t| t.node);
        steps
            .flat_map(of_step)
            .flatten()
            .chain(told)
            .chain(here)
            .chain(turned)
    }
}

/// Something in which the caret can stop.
struct Leaf {
    node: NodeId,
    kind: Kind,
    block: NodeId,
}

#[derive(Clone, PartialEq, Debug)]
enum Kind {
    /// The letters that are seen.
    Text(std::ops::Range<usize>),
    Break,
    /// All or nothing: a picture, a control, something that cannot be written in.
    Atom,
}

const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "center",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];
const ATOMS: &[&str] = &[
    "audio", "button", "canvas", "embed", "hr", "iframe", "img", "input", "math", "meter",
    "object", "progress", "select", "svg", "textarea", "video",
];

fn pos(node: NodeId, offset: usize) -> TextPosition {
    TextPosition { node, offset }
}

fn index(d: &Document, n: NodeId) -> Option<TextPosition> {
    let p = d.parent(n)?;
    Some(pos(p, d.children(p).position(|x| x == n)?))
}

fn is_text(d: &Document, n: NodeId) -> bool {
    matches!(d.node(n).data, NodeData::Text(_))
}

pub fn holds(d: &Document, up: NodeId, n: NodeId) -> bool {
    up == n || d.ancestors(n).any(|a| a == up)
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

/// If one place is not after another.
pub fn is_before(d: &Document, a: TextPosition, b: TextPosition) -> bool {
    if a.node == b.node {
        return a.offset <= b.offset;
    }
    let child = |top: NodeId, n: NodeId| {
        std::iter::once(n)
            .chain(d.ancestors(n))
            .find(|x| d.parent(*x) == Some(top))
    };
    let at = |top, x| d.children(top).position(|y| y == x);
    if let Some(x) = child(a.node, b.node) {
        return at(a.node, x).is_some_and(|i| a.offset <= i);
    }
    if let Some(x) = child(b.node, a.node) {
        return at(b.node, x).is_some_and(|i| i < b.offset);
    }
    d.compare(a.node, b.node) == Some(std::cmp::Ordering::Less)
}

/// The next node in document order, without going into this one.
fn past(d: &Document, n: NodeId) -> Option<NodeId> {
    let mut n = n;
    loop {
        if let Some(s) = d.next_sibling(n) {
            return Some(s);
        }
        n = d.parent(n)?;
    }
}

/// The first node that starts at a place or after it.
fn first_from(d: &Document, p: TextPosition) -> Option<NodeId> {
    if is_text(d, p.node) {
        return past(d, p.node);
    }
    d.children(p.node).nth(p.offset).or_else(|| past(d, p.node))
}

fn length(d: &Document, n: NodeId) -> usize {
    match &d.node(n).data {
        NodeData::Text(t) => t.len(),
        _ => d.children(n).count(),
    }
}

/// What the tags of each order are, and how it is said with styles when it has to be taken away.
fn tags_of(command: &str) -> &'static [&'static str] {
    match command {
        "bold" => &["b", "strong"],
        "italic" => &["i", "em"],
        "underline" => &["u", "ins"],
        "strikethrough" => &["s", "strike", "del"],
        "subscript" => &["sub"],
        "superscript" => &["sup"],
        "createlink" => &["a"],
        _ => &[],
    }
}

fn property_of(command: &str) -> Option<&'static str> {
    Some(match command {
        "forecolor" => "color",
        "backcolor" | "hilitecolor" => "background-color",
        "fontname" => "font-family",
        "fontsize" => "font-size",
        _ => return None,
    })
}

impl State {
    pub fn host_of(&self, n: NodeId) -> Option<NodeId> {
        self.doc.is_alive(n).then(|| editing_host(&self.doc, n))?
    }

    fn is_plain(&self, host: NodeId) -> bool {
        crate::state::attribute(&self.doc, host, "contenteditable")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("plaintext-only"))
    }

    /// The host with the focus.
    pub fn rich(&self) -> Option<NodeId> {
        let f = self.style_state.focus?;
        self.host_of(f).filter(|h| *h == f)
    }

    pub fn is_block(&self, n: NodeId) -> bool {
        match self.engine.styles().get(n) {
            Some(s) => {
                !matches!(s.layout.display, Display::Contents) && !s.layout.display.is_inline()
            }
            None => BLOCKS.contains(&tag(&self.doc, n)),
        }
    }

    fn block_of(&self, n: NodeId, host: NodeId) -> NodeId {
        std::iter::once(n)
            .chain(self.doc.ancestors(n))
            .find(|a| *a == host || self.doc.element(*a).is_some() && self.is_block(*a))
            .unwrap_or(host)
    }

    fn collapses(&self, n: NodeId) -> bool {
        let style = self.doc.parent(n).and_then(|p| self.engine.styles().get(p));
        style.is_none_or(|s| {
            matches!(
                s.text.white_space,
                WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks
            )
        })
    }

    /// Where the caret can be in a host, in order.
    fn leaves(&self, host: NodeId) -> Vec<Leaf> {
        let d = &self.doc;
        let mut out: Vec<Leaf> = vec![];
        let mut n = d.first_child(host);
        while let Some(x) = n.filter(|x| holds(d, host, *x)) {
            let mut inside = false;
            match &d.node(x).data {
                NodeData::Text(t) => {
                    let block = self.block_of(x, host);
                    let mut r = 0..t.len();
                    if self.collapses(x) {
                        let same = |l: &&Leaf| l.block == block && l.kind != Kind::Break;
                        // After another space, or where a line starts, they are not seen.
                        let start = match out.last().filter(same) {
                            None => true,
                            Some(l) => match &l.kind {
                                Kind::Text(r) => (d.text(l.node).get(..r.end))
                                    .is_some_and(|t| t.ends_with(is_blank)),
                                _ => false,
                            },
                        };
                        if start {
                            r.start = t.len() - t.trim_start_matches(is_blank).len();
                        }
                    }
                    if !r.is_empty() {
                        out.push(Leaf {
                            node: x,
                            kind: Kind::Text(r),
                            block,
                        });
                    }
                }
                NodeData::Element(e) => {
                    let hidden = (self.engine.styles().get(x))
                        .is_some_and(|s| s.layout.display == Display::None);
                    let atom =
                        ATOMS.contains(&e.name.as_str()) || says_editable(d, x) == Some(false);
                    if e.name == "br" || atom {
                        if !hidden {
                            out.push(Leaf {
                                node: x,
                                kind: if atom { Kind::Atom } else { Kind::Break },
                                block: self.block_of(x, host),
                            });
                        }
                    } else {
                        inside = !hidden;
                    }
                }
                _ => {}
            }
            n = if inside { d.first_child(x) } else { None }.or_else(|| past(d, x));
        }
        // And those before the end of a line.
        for i in (0..out.len()).rev() {
            let ends =
                (out.get(i + 1)).is_none_or(|l| l.block != out[i].block || l.kind == Kind::Break);
            if ends
                && self.collapses(out[i].node)
                && let Kind::Text(r) = &out[i].kind
            {
                let r = r.clone();
                let end = (d.text(out[i].node).get(..r.end))
                    .map_or(r.end, |t| t.trim_end_matches(is_blank).len());
                if end <= r.start {
                    out.remove(i);
                } else {
                    out[i].kind = Kind::Text(r.start..end);
                }
            }
        }
        out
    }

    fn start_of(&self, l: &Leaf) -> Option<TextPosition> {
        match &l.kind {
            Kind::Text(r) => Some(pos(l.node, r.start)),
            _ => index(&self.doc, l.node),
        }
    }

    fn end_of(&self, l: &Leaf) -> Option<TextPosition> {
        match &l.kind {
            Kind::Text(r) => Some(pos(l.node, r.end)),
            Kind::Break => index(&self.doc, l.node),
            Kind::Atom => index(&self.doc, l.node).map(|p| pos(p.node, p.offset + 1)),
        }
    }

    /// Which leaf a place is in, and whether it is at its end.
    fn leaf_at(&self, leaves: &[Leaf], p: TextPosition) -> Option<(usize, bool)> {
        let d = &self.doc;
        if let Some(i) = leaves.iter().position(|l| l.node == p.node) {
            let end = matches!(&leaves[i].kind, Kind::Text(r) if p.offset >= r.end);
            return Some((i, end));
        }
        let block = |i: usize| leaves[i].block;
        let next = leaves
            .iter()
            .position(|l| index(d, l.node).is_some_and(|q| is_before(d, p, q)));
        let here = |i: usize| holds(d, self.block_of(p.node, d.root()), leaves[i].node);
        match next {
            None => leaves.len().checked_sub(1).map(|i| (i, true)),
            // At the end of a line, it is in that line and not in the next one.
            Some(i) if i > 0 && !here(i) && here(i - 1) => Some((i - 1, true)),
            Some(i)
                if i > 0
                    && block(i) != block(i - 1)
                    && !holds(d, p.node, leaves[i].node)
                    && here(i - 1) =>
            {
                Some((i - 1, true))
            }
            Some(i) => Some((i, false)),
        }
    }

    /// The place at one letter or one word from another, also in the line beside.
    fn neighbor(
        &self,
        host: NodeId,
        p: TextPosition,
        forward: bool,
        word: bool,
    ) -> Option<TextPosition> {
        let leaves = self.leaves(host);
        let (mut i, end) = self.leaf_at(&leaves, p)?;
        let block = leaves[i].block;
        let within = |i: usize, from: Option<usize>| {
            let l = &leaves[i];
            let Kind::Text(r) = &l.kind else { return None };
            let t = self.doc.text(l.node);
            let mut at = from.unwrap_or(if forward { r.start } else { r.end });
            if forward && at >= r.end || !forward && at <= r.start {
                return None;
            }
            let blank = |a: usize, b: usize| {
                self.collapses(l.node)
                    && t.get(a.min(b)..a.max(b))
                        .is_some_and(|t| t.chars().all(is_blank))
            };
            let from = at;
            at = step(&t, at, forward, word);
            // Several spaces that are seen as one.
            while blank(from, at) {
                let next = step(&t, at, forward, false);
                if next == at || !blank(at, next) {
                    break;
                }
                at = next;
            }
            Some(pos(l.node, at.clamp(r.start, r.end)))
        };
        // First, what is left of the text where it is.
        if leaves[i].node == p.node
            && let Some(to) = within(i, Some(p.offset))
        {
            return Some(to);
        }
        if forward {
            if leaves[i].node != p.node && !end {
                match leaves[i].kind {
                    Kind::Atom => return self.end_of(&leaves[i]),
                    Kind::Text(_) => return within(i, None),
                    Kind::Break => {}
                }
            }
            loop {
                i += 1;
                let l = leaves.get(i)?;
                if l.block != block || leaves[i - 1].kind == Kind::Break {
                    return self.start_of(l);
                }
                match l.kind {
                    Kind::Atom => return self.end_of(l),
                    Kind::Text(_) => return within(i, None),
                    // The one that ends a line with something is not a line of its own.
                    Kind::Break => {}
                }
            }
        }
        if end && leaves[i].node != p.node {
            match leaves[i].kind {
                Kind::Atom => return self.start_of(&leaves[i]),
                Kind::Text(_) => return within(i, None),
                Kind::Break => {}
            }
        }
        i = i.checked_sub(1)?;
        let l = &leaves[i];
        if l.block != block || l.kind == Kind::Break {
            return self.end_of(l);
        }
        match l.kind {
            Kind::Atom => self.start_of(l),
            _ => within(i, None),
        }
    }

    // --- Between the places of the tree and those of the letters.

    /// The place in the letters, for the page to be drawn.
    pub fn shown_place(&self, p: TextPosition, only_text: bool) -> TextPosition {
        let d = &self.doc;
        if !d.is_alive(p.node)
            || is_text(d, p.node)
            || is_text_field(d, p.node)
            || self.shown.parts.contains_key(&p.node)
        {
            return p;
        }
        let good = |n: &NodeId| {
            if is_text(d, *n) || tag(d, *n) == "br" {
                self.layout.has_text(*n)
            } else {
                !only_text && ATOMS.contains(&tag(d, *n)) && self.layout.metrics(*n).is_some()
            }
        };
        let from = d.children(p.node).skip(p.offset);
        if let Some(n) = from.flat_map(|c| d.subtree(c)).find(good) {
            return pos(n, 0);
        }
        let before: Vec<NodeId> = d.children(p.node).take(p.offset).collect();
        let last = before
            .iter()
            .rev()
            .find_map(|c| d.subtree(*c).filter(good).last());
        match last {
            Some(n) if is_text(d, n) => pos(n, d.text(n).len()),
            Some(n) if tag(d, n) == "br" => pos(n, 0),
            Some(n) => pos(n, 1),
            None => pos(p.node, 0),
        }
    }

    /// The other way round: a `<br>` is a place in its parent.
    pub fn tree_place(&self, p: TextPosition) -> TextPosition {
        if tag(&self.doc, p.node) == "br" {
            return index(&self.doc, p.node).unwrap_or(p);
        }
        p
    }

    /// What is selected, as places in the letters.
    pub fn shown_selection(&self) -> Option<Span> {
        let (a, b) = self.selection?;
        Some((self.shown_place(a, true), self.shown_place(b, true)))
    }

    /// First the one that is before.
    pub fn sorted_selection(&self) -> Option<Span> {
        let (a, b) = self.selection?;
        Some(if is_before(&self.doc, a, b) {
            (a, b)
        } else {
            (b, a)
        })
    }

    /// The place of a host that is closest to a point.
    pub fn place_in(&mut self, host: NodeId, at: lb_gfx::Point) -> Option<TextPosition> {
        let d = &self.doc;
        let inside = |n: NodeId| holds(d, host, n);
        let p = self.layout.position_among(&self.scroll, at, &inside)?;
        Some(self.tree_place(p))
    }

    /// The selection goes on in the same letters when the tree changes around it.
    pub fn selection_moves(&mut self, f: impl Fn(&Document, &mut TextPosition)) {
        if let Some((a, b)) = &mut self.selection {
            f(&self.doc, a);
            f(&self.doc, b);
        }
    }

    /// Before a node goes away.
    pub fn selection_leaves(&mut self, node: NodeId) {
        self.ranges_leave(node);
        if self.selection.is_none() {
            return;
        }
        let place = index(&self.doc, node);
        self.selection_moves(|d, p| {
            let Some(at) = place else { return };
            if holds(d, node, p.node) {
                *p = at;
            } else if p.node == at.node && p.offset > at.offset && !is_text_field(d, p.node) {
                p.offset -= 1;
            }
        });
    }

    /// After some get in, from one on.
    pub fn selection_makes_room(&mut self, first: NodeId, many: usize) {
        self.ranges_make_room(first, many);
        if self.selection.is_none() {
            return;
        }
        let place = index(&self.doc, first);
        self.selection_moves(|d, p| {
            if let Some(at) = place
                && p.node == at.node
                && p.offset > at.offset
                && !is_text_field(d, p.node)
            {
                p.offset += many;
            }
        });
    }

    /// After a text has changed.
    pub fn selection_follows_text(&mut self, n: NodeId, old: &str) {
        let touches = |s: &Span| s.0.node == n || s.1.node == n;
        if !self.selection.as_ref().is_some_and(touches) {
            return;
        }
        let new = self.doc.text(n);
        let same = |a: &mut dyn Iterator<Item = (char, char)>| {
            a.take_while(|(x, y)| x == y)
                .map(|c| c.0.len_utf8())
                .sum::<usize>()
        };
        let head = same(&mut old.chars().zip(new.chars()));
        let most = old.len().min(new.len()) - head;
        let tail = same(&mut old.chars().rev().zip(new.chars().rev())).min(most);
        self.selection_moves(|_, p| {
            if p.node != n || p.offset <= head {
            } else if p.offset >= old.len() - tail {
                // Adding first: what is left of the text from there on is in both.
                p.offset = p.offset + new.len() - old.len();
            } else {
                p.offset = head;
            }
            p.offset = crate::forms::snap(&new, p.offset);
        });
    }
}

impl Run<'_> {
    // --- The changes, one by one.

    fn put(&mut self, parent: NodeId, node: NodeId, next: Option<NodeId>) {
        if self.w.state.borrow().doc.parent(node).is_some() {
            self.take(node);
        }
        let done = match &mut self.cx {
            Some(cx) => change::insert(cx, &self.w, parent, node, next).is_ok(),
            None => {
                let mut s = self.w.state.borrow_mut();
                let done = s.doc.insert(parent, node, next);
                s.selection_makes_room(node, 1);
                done
            }
        };
        if done {
            let mut s = self.w.state.borrow_mut();
            s.editing.steps.push(Step::Put { parent, node, next });
        }
    }

    fn take(&mut self, node: NodeId) {
        let (parent, next) = {
            let s = self.w.state.borrow();
            let Some(p) = s.doc.parent(node) else { return };
            (p, s.doc.next_sibling(node))
        };
        match &mut self.cx {
            Some(cx) => {
                let _ = change::remove(cx, &self.w, node);
            }
            None => {
                let mut s = self.w.state.borrow_mut();
                s.selection_leaves(node);
                s.doc.detach(node);
            }
        }
        let mut s = self.w.state.borrow_mut();
        s.editing.steps.push(Step::Take { parent, node, next });
    }

    fn set_text(&mut self, node: NodeId, new: String) {
        let old = self.w.state.borrow().doc.text(node);
        if old == new {
            return;
        }
        self.set_data(node, &new);
        let mut s = self.w.state.borrow_mut();
        s.editing.steps.push(Step::Text { node, old, new });
    }

    fn set_data(&mut self, node: NodeId, new: &str) {
        match &mut self.cx {
            Some(cx) => {
                let swap = Swap::between(&self.w.state.borrow().doc.text(node), new);
                change::swap_data(cx, &self.w, node, new, swap);
            }
            None => {
                let mut s = self.w.state.borrow_mut();
                let old = s.doc.text(node);
                if let NodeData::Text(t) = s.doc.data_mut(node) {
                    *t = new.into();
                }
                s.selection_follows_text(node, &old);
                s.ranges_follow_text(node, Swap::between(&old, new));
            }
        }
    }

    fn set_name(&mut self, node: NodeId, name: &str, new: Option<&str>) {
        let old = {
            let s = self.w.state.borrow();
            crate::state::attribute(&s.doc, node, name).map(str::to_string)
        };
        if old.as_deref() == new {
            return;
        }
        self.write_name(node, name, new);
        let mut s = self.w.state.borrow_mut();
        s.editing.steps.push(Step::Attribute {
            node,
            name: name.into(),
            old,
            new: new.map(str::to_string),
        });
    }

    fn write_name(&mut self, node: NodeId, name: &str, new: Option<&str>) {
        match (&mut self.cx, new) {
            (Some(cx), _) => {
                let _ = change::set_attribute(cx, &self.w, node, name, new);
            }
            (None, Some(v)) => self.w.state.borrow_mut().doc.set_attribute(node, name, v),
            (None, None) => {
                self.w.state.borrow_mut().doc.remove_attribute(node, name);
            }
        }
    }

    fn make(&mut self, name: &str) -> NodeId {
        self.w.state.borrow_mut().doc.create_element(name)
    }

    fn select(&mut self, a: TextPosition, b: TextPosition) {
        let mut s = self.w.state.borrow_mut();
        s.selection = Some((a, b));
        s.caret_on = true;
        s.stale_paint = true;
    }

    // --- Pieces of the orders.

    /// Cuts the tree at a place up to a node inside `top`: what is after goes to a copy. The first of what is after.
    fn cut(&mut self, p: TextPosition, top: NodeId) -> Option<NodeId> {
        let (mut parent, mut next) = {
            let s = self.w.state.borrow();
            if is_text(&s.doc, p.node) {
                let t = s.doc.text(p.node);
                let parent = s.doc.parent(p.node)?;
                let after = s.doc.next_sibling(p.node);
                drop(s);
                if p.offset == 0 {
                    (parent, Some(p.node))
                } else if p.offset >= t.len() {
                    (parent, after)
                } else {
                    let rest = self.w.state.borrow_mut().doc.create_text(&t[p.offset..]);
                    self.set_text(p.node, t[..p.offset].into());
                    self.put(parent, rest, after);
                    (parent, Some(rest))
                }
            } else {
                (p.node, s.doc.children(p.node).nth(p.offset))
            }
        };
        for _ in 0..DEEP {
            if parent == top {
                return next;
            }
            let (copy, rest, up, after) = {
                let mut s = self.w.state.borrow_mut();
                let up = s.doc.parent(parent)?;
                let mut rest = vec![];
                let mut n = next;
                while let Some(x) = n {
                    rest.push(x);
                    n = s.doc.next_sibling(x);
                }
                let after = s.doc.next_sibling(parent);
                let copy = s.doc.clone_node(parent, false);
                s.doc.remove_attribute(copy, "id");
                (copy, rest, up, after)
            };
            self.put(up, copy, after);
            for n in rest {
                self.put(copy, n, None);
            }
            (parent, next) = (up, Some(copy));
        }
        next
    }

    /// Its children take its place.
    fn unwrap(&mut self, n: NodeId) {
        let (parent, children) = {
            let s = self.w.state.borrow();
            let Some(p) = s.doc.parent(n) else { return };
            (p, s.doc.children(n).collect::<Vec<_>>())
        };
        for c in children {
            self.put(parent, c, Some(n));
        }
        self.take(n);
    }

    fn rename(&mut self, n: NodeId, name: &str) -> NodeId {
        let (parent, children) = {
            let s = self.w.state.borrow();
            if tag(&s.doc, n) == name {
                return n;
            }
            let Some(p) = s.doc.parent(n) else { return n };
            (p, s.doc.children(n).collect::<Vec<_>>())
        };
        let new = self.make(name);
        self.put(parent, new, Some(n));
        for c in children {
            self.put(new, c, None);
        }
        self.take(n);
        new
    }

    /// A line without anything needs something to be a line.
    fn fill(&mut self, block: NodeId) {
        let empty = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let empty = s.leaves(block).is_empty();
            // The deepest one, so that what is written goes on being bold.
            let mut at = block;
            while let Some(c) = s
                .doc
                .first_child(at)
                .filter(|c| s.doc.element(*c).is_some() && s.doc.next_sibling(*c).is_none())
            {
                at = c;
            }
            empty.then_some(at)
        };
        if let Some(at) = empty {
            let old: Vec<NodeId> = self.w.state.borrow().doc.children(at).collect();
            for n in old {
                self.take(n);
            }
            let br = self.make("br");
            self.put(at, br, None);
        }
    }

    fn first_place(&self, block: NodeId) -> TextPosition {
        let s = self.w.state.borrow();
        let l = s.leaves(block);
        l.first()
            .and_then(|l| s.start_of(l))
            .unwrap_or(pos(block, 0))
    }

    /// Everything between two places goes away, and the lines where they are become one. Where the caret stays.
    fn erase(&mut self, host: NodeId, a: TextPosition, b: TextPosition) -> TextPosition {
        let (whole, blocks, texts) = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let d = &s.doc;
            let last = first_from(d, b);
            let mut n = first_from(d, a);
            let mut whole = vec![];
            let stop = is_text(d, b.node).then_some(b.node);
            while let Some(x) =
                n.filter(|x| Some(*x) != last && holds(d, host, *x) && Some(*x) != stop)
            {
                if holds(d, x, b.node) || last.is_some_and(|l| holds(d, x, l) && x != l) {
                    n = d.first_child(x).or_else(|| past(d, x));
                } else {
                    whole.push(x);
                    n = past(d, x);
                }
            }
            let cell = |n: NodeId| {
                std::iter::once(n)
                    .chain(d.ancestors(n))
                    .take_while(|x| *x != host)
                    .find(|x| matches!(tag(d, *x), "td" | "th"))
            };
            let mut blocks = (s.block_of(a.node, host), s.block_of(b.node, host));
            if cell(a.node) != cell(b.node) {
                blocks.1 = blocks.0;
            }
            (whole, blocks, (is_text(d, a.node), is_text(d, b.node)))
        };
        let of = |r: &Self, n| r.w.state.borrow().doc.text(n);
        if a.node == b.node && texts.0 {
            let mut t = of(self, a.node);
            t.replace_range(a.offset..b.offset, "");
            self.set_text(a.node, t);
        } else {
            if texts.0 {
                let mut t = of(self, a.node);
                t.truncate(a.offset);
                self.set_text(a.node, t);
            }
            if texts.1 {
                let t = of(self, b.node);
                self.set_text(b.node, t[b.offset..].into());
            }
        }
        let mut caret = a;
        for n in whole {
            self.take(n);
        }
        if blocks.0 != blocks.1 {
            self.join(host, a, b, blocks);
        }
        // What has been left without letters, and what was around it.
        let empty = |r: &Self, n: NodeId| {
            let s = r.w.state.borrow();
            s.doc.parent(n).is_some() && length(&s.doc, n) == 0
        };
        for (n, text) in [(b.node, texts.1), (a.node, texts.0)] {
            let mut n = n;
            while (text || n != a.node) && n != host && n != blocks.0 && empty(self, n) {
                let place = {
                    let s = self.w.state.borrow();
                    if s.is_block(n) && s.doc.element(n).is_some() {
                        break;
                    }
                    index(&s.doc, n)
                };
                let Some(place) = place else { break };
                if holds(&self.w.state.borrow().doc, n, caret.node) {
                    caret = place;
                }
                self.take(n);
                n = place.node;
            }
        }
        self.settle(host, blocks.0, caret)
    }

    /// After erasing: a line that has lost everything goes on being one.
    fn settle(&mut self, host: NodeId, block: NodeId, caret: TextPosition) -> TextPosition {
        let (none, hanging) = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let caret_end = length(&s.doc, caret.node);
            let l = s.leaves(host);
            let mut mine = l.iter().filter(|l| holds(&s.doc, block, l.node));
            // Right after a break, with nothing after it, the line would not be seen.
            let last = l.iter().rfind(|l| l.block == block);
            let after_break = last.is_some_and(|l| {
                l.kind == Kind::Break
                    && s.doc.parent(l.node) == Some(caret.node)
                    && caret.offset == caret_end
                    && s.doc.previous_sibling(l.node).is_some()
            });
            (mine.next().is_none(), after_break)
        };
        if none {
            self.fill(block);
            return self.first_place(block);
        }
        if hanging {
            let br = self.make("br");
            self.put(caret.node, br, None);
        }
        self.tidy_spaces(caret)
    }

    /// The line of `b` goes on in that of `a`.
    fn join(&mut self, host: NodeId, a: TextPosition, b: TextPosition, blocks: (NodeId, NodeId)) {
        let (to, from) = blocks;
        let (mut run, before) = {
            let s = self.w.state.borrow();
            let d = &s.doc;
            let child = |top: NodeId, p: TextPosition| {
                if p.node == top {
                    return d.children(top).nth(p.offset);
                }
                std::iter::once(p.node)
                    .chain(d.ancestors(p.node))
                    .find(|x| d.parent(*x) == Some(top))
            };
            let mut run = vec![];
            let mut n = child(from, b);
            let all = tag(d, from) == "li";
            while let Some(x) = n.filter(|x| all || d.element(*x).is_none() || !s.is_block(*x)) {
                run.push(x);
                n = d.next_sibling(x);
            }
            let before = if a.node == to {
                d.children(to).nth(a.offset)
            } else {
                child(to, a).and_then(|x| d.next_sibling(x))
            };
            let before = before.filter(|n| !run.contains(n));
            (run, before)
        };
        // The one that only kept the line open is not needed.
        let lone = {
            let s = self.w.state.borrow();
            match run[..] {
                [n] => {
                    s.leaves(from).len() == 1 && s.doc.subtree(n).any(|x| tag(&s.doc, x) == "br")
                }
                _ => false,
            }
        };
        if lone {
            run.drain(..).for_each(|n| self.take(n));
        }
        // And the one that kept that of `a`.
        let kept = {
            let s = self.w.state.borrow();
            let l = s.leaves(to);
            (l.last().filter(|l| l.kind == Kind::Break && l.block == to))
                .filter(|l| !run.is_empty() && !run.contains(&l.node))
                .filter(|l| index(&s.doc, l.node).is_some_and(|p| is_before(&s.doc, a, p)))
                .map(|l| l.node)
        };
        if let Some(n) = kept {
            self.take(n);
        }
        let before = before.filter(|n| Some(*n) != kept);
        for n in run {
            self.put(to, n, before);
        }
        // The empty ones that are left behind.
        let mut n = from;
        while n != host && n != to {
            let (parent, empty) = {
                let s = self.w.state.borrow();
                let empty = s
                    .doc
                    .children(n)
                    .all(|c| is_text(&s.doc, c) && s.doc.text(c).trim_matches(is_blank).is_empty());
                (s.doc.parent(n), empty && !holds(&s.doc, n, to))
            };
            let Some(p) = parent.filter(|_| empty) else {
                break;
            };
            self.take(n);
            n = p;
        }
    }

    /// Spaces that would not be seen become others that are, and the other way round. Where the caret stays.
    fn tidy_spaces(&mut self, p: TextPosition) -> TextPosition {
        let change = {
            let s = self.w.state.borrow();
            let d = &s.doc;
            if !is_text(d, p.node) || !s.collapses(p.node) {
                return p;
            }
            let t = d.text(p.node);
            let space = |c: char| c == ' ' || c == '\u{a0}';
            let Some((head, tail)) = t.split_at_checked(p.offset) else {
                return p;
            };
            let from = head.trim_end_matches(space).len();
            let to = t.len() - tail.trim_start_matches(space).len();
            let many = t[from..to].chars().count();
            if many == 0 {
                return p;
            }
            // Next to a text in the same line it is not at an edge.
            let beside = |n: Option<NodeId>| n.is_some_and(|n| !is_block_or_break(&s, n));
            let free = |back: bool| {
                let mut n = p.node;
                loop {
                    let x = if back {
                        d.previous_sibling(n)
                    } else {
                        d.next_sibling(n)
                    };
                    if x.is_some() {
                        return beside(x);
                    }
                    match d.parent(n) {
                        Some(up) if !s.is_block(up) => n = up,
                        _ => return false,
                    }
                }
            };
            let first = from > 0 || free(true);
            let last = to < t.len() || free(false);
            // From the end: the last one lets the line be cut there.
            let mut hard = !last;
            let mut out: Vec<char> = vec![];
            for _ in 0..many {
                out.push(if hard { '\u{a0}' } else { ' ' });
                hard = !hard;
            }
            if !first && let Some(c) = out.last_mut() {
                *c = '\u{a0}';
            }
            let new: String = out.iter().rev().collect();
            let before = t[from..p.offset].chars().count();
            let at = from + new.chars().take(before).map(char::len_utf8).sum::<usize>();
            (format!("{}{new}{}", &t[..from], &t[to..]), at)
        };
        self.set_text(p.node, change.0);
        pos(p.node, change.1)
    }

    /// Text at a place where nothing is selected: from where to where it is.
    fn write_at(&mut self, host: NodeId, p: TextPosition, text: &str) -> Span {
        let (node, at, new) = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let d = &s.doc;
            if is_text(d, p.node) {
                (p.node, p.offset, None)
            } else {
                let next = d.children(p.node).nth(p.offset);
                let prev = (p.offset.checked_sub(1)).and_then(|i| d.children(p.node).nth(i));
                match (
                    prev.filter(|n| is_text(d, *n)),
                    next.filter(|n| is_text(d, *n)),
                ) {
                    (Some(n), _) => (n, d.text(n).len(), None),
                    (_, Some(n)) => (n, 0, None),
                    _ => (s.doc.create_text(""), 0, Some((p.node, next))),
                }
            }
        };
        let mut t = self.w.state.borrow().doc.text(node);
        t.insert_str(at, text);
        if let Some((parent, next)) = new {
            // With its letters already there, so that whoever looks sees only one change.
            if let NodeData::Text(x) = self.w.state.borrow_mut().doc.data_mut(node) {
                *x = t;
            }
            self.put(parent, node, next);
        } else {
            self.set_text(node, t);
        }
        // What kept the line open has nothing to do any more.
        let spare = {
            let s = self.w.state.borrow();
            let l = s.leaves(host);
            l.iter().position(|l| l.node == node).and_then(|i| {
                let next = l.get(i + 1).filter(|n| n.kind == Kind::Break)?;
                let last = l.get(i + 2).is_none_or(|n| n.block != next.block);
                (last && next.block == l[i].block && s.doc.next_sibling(node) == Some(next.node))
                    .then_some(next.node)
            })
        };
        if let Some(br) = spare {
            self.take(br);
        }
        // Around what is written, spaces can now be others, that take more or less.
        let head = self.w.state.borrow().doc.text(node);
        let many = head.get(..at).unwrap_or_default().chars().count() + text.chars().count();
        self.tidy_spaces(pos(node, at));
        let now = self.w.state.borrow().doc.text(node);
        let end = now.chars().take(many).map(char::len_utf8).sum();
        let end = self.tidy_spaces(pos(node, end));
        let start = {
            let s = self.w.state.borrow();
            let t = s.doc.text(node);
            let letters = text.chars().count();
            let head = &t[..end.offset];
            let back: usize = head.chars().rev().take(letters).map(char::len_utf8).sum();
            pos(node, end.offset - back)
        };
        (start, end)
    }

    /// Enter: another paragraph, from the caret on.
    fn new_paragraph(&mut self, host: NodeId, p: TextPosition) -> TextPosition {
        let block = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            s.block_of(p.node, host)
        };
        let (name, fixed, empty) = {
            let s = self.w.state.borrow();
            let name = tag(&s.doc, block).to_string();
            let fixed = block == host
                || matches!(
                    name.as_str(),
                    "td" | "th" | "caption" | "dt" | "dd" | "figcaption" | "summary"
                );
            let l = s.leaves(block);
            (
                name,
                fixed,
                l.iter().all(|l| l.kind == Kind::Break) && l.len() < 2,
            )
        };
        if fixed {
            // Straight in the host: what is after goes to a line of its own.
            let first = self.cut(p, block);
            let line = self.make("div");
            self.put(block, line, first);
            let mut n = first;
            while let Some(x) = n {
                n = {
                    let s = self.w.state.borrow();
                    if s.doc.element(x).is_some() && s.is_block(x) {
                        break;
                    }
                    s.doc.next_sibling(x)
                };
                self.put(line, x, None);
            }
            let above = {
                let mut s = self.w.state.borrow_mut();
                s.restyle();
                let l = s.leaves(host);
                let i = l.iter().position(|l| holds(&s.doc, line, l.node));
                let before = i.map_or(l.last(), |i| i.checked_sub(1).map(|i| &l[i]));
                before.is_some_and(|l| l.block == block)
            };
            if !above {
                let up = self.make("div");
                self.put(block, up, Some(line));
                self.fill(up);
            }
            self.fill(line);
            return self.first_place(line);
        }
        if name == "li" && empty {
            return self.leave_list(host, block);
        }
        let top = self.w.state.borrow().doc.parent(block);
        let Some(new) = top.and_then(|t| self.cut(p, t)) else {
            return p;
        };
        self.fill(block);
        self.fill(new);
        let nothing = {
            let s = self.w.state.borrow();
            s.leaves(new).iter().all(|l| l.kind == Kind::Break)
        };
        // After a heading comes a normal line.
        let heading = matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
        let new = if heading && nothing {
            let new = self.rename(new, "div");
            self.fill(new);
            new
        } else {
            new
        };
        self.first_place(new)
    }

    /// The item of a list becomes a normal line, or goes to the list outside.
    fn leave_list(&mut self, host: NodeId, li: NodeId) -> TextPosition {
        let (list, outer) = {
            let s = self.w.state.borrow();
            let Some(list) = s.doc.parent(li).filter(|l| *l != host) else {
                return pos(li, 0);
            };
            let outer = (s.doc.parent(list)).filter(|p| tag(&s.doc, *p) == "li" && *p != host);
            (list, outer)
        };
        let Some(up) = self.w.state.borrow().doc.parent(list) else {
            return pos(li, 0);
        };
        let place = {
            let s = self.w.state.borrow();
            index(&s.doc, li).map(|p| pos(p.node, p.offset + 1))
        };
        let rest = place.and_then(|p| self.cut(p, up));
        let line = match outer {
            Some(o) => {
                let (top, next) = {
                    let s = self.w.state.borrow();
                    (s.doc.parent(o), s.doc.next_sibling(o))
                };
                let Some(top) = top else { return pos(li, 0) };
                self.put(top, li, next);
                // The items after it stay under it.
                if let Some(r) = rest {
                    self.put(li, r, None);
                }
                li
            }
            None => {
                let (kids, solid) = {
                    let s = self.w.state.borrow();
                    let k: Vec<NodeId> = s.doc.children(li).collect();
                    let solid = k
                        .iter()
                        .any(|c| s.doc.element(*c).is_some() && s.is_block(*c));
                    (k, solid)
                };
                let mut first = None;
                if solid {
                    for c in kids {
                        self.put(up, c, rest);
                        first = first.or(Some(c));
                    }
                }
                let line = match first {
                    Some(f) if self.w.state.borrow().doc.element(f).is_some() => f,
                    _ => {
                        let line = self.make("div");
                        self.put(up, line, rest);
                        let kids: Vec<NodeId> = self.w.state.borrow().doc.children(li).collect();
                        for c in kids {
                            self.put(line, c, None);
                        }
                        line
                    }
                };
                self.take(li);
                line
            }
        };
        for l in [Some(list), rest].into_iter().flatten() {
            let empty = {
                let s = self.w.state.borrow();
                s.doc.parent(l).is_some() && s.doc.children(l).all(|c| s.doc.element(c).is_none())
            };
            if empty {
                self.take(l);
            }
        }
        self.fill(line);
        self.first_place(line)
    }

    /// Shift and Enter.
    fn new_line(&mut self, host: NodeId, p: TextPosition) -> TextPosition {
        let parent = {
            let s = self.w.state.borrow();
            if is_text(&s.doc, p.node) {
                s.doc.parent(p.node)
            } else {
                Some(p.node)
            }
        };
        let Some(parent) = parent else { return p };
        let next = self.cut(p, parent);
        let br = self.make("br");
        self.put(parent, br, next);
        let last = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let l = s.leaves(host);
            let i = l.iter().position(|l| l.node == br);
            i.is_some_and(|i| l.get(i + 1).is_none_or(|n| n.block != l[i].block))
        };
        if last {
            let more = self.make("br");
            self.put(parent, more, next);
        }
        let s = self.w.state.borrow();
        index(&s.doc, br).map_or(p, |p| pos(p.node, p.offset + 1))
    }

    // --- Bold, links, colors.

    /// The texts that are whole between two places, that are cut for it.
    fn texts_between(&mut self, host: NodeId, a: TextPosition, b: TextPosition) -> Vec<NodeId> {
        let parent = |r: &Self, p: TextPosition| {
            let s = r.w.state.borrow();
            is_text(&s.doc, p.node).then(|| s.doc.parent(p.node))?
        };
        // What is selected follows the letters while they are cut.
        self.select(a, b);
        if let Some(top) = parent(self, b) {
            self.cut(b, top);
        }
        let first = match parent(self, a) {
            Some(top) => self.cut(a, top),
            None => None,
        };
        let mut s = self.w.state.borrow_mut();
        s.restyle();
        let text = is_text(&s.doc, a.node);
        if text && a.node == b.node {
            return first.into_iter().collect();
        }
        let from = match index(&s.doc, a.node) {
            Some(p) if text => pos(p.node, p.offset + usize::from(a.offset > 0)),
            _ => s.selection.map_or(a, |x| x.0),
        };
        let to = s.selection.map_or(b, |x| x.1);
        s.leaves(host)
            .into_iter()
            .filter(|l| matches!(l.kind, Kind::Text(_)))
            .map(|l| l.node)
            .filter(|n| {
                is_before(&s.doc, from, pos(*n, 0))
                    && is_before(&s.doc, pos(*n, length(&s.doc, *n)), to)
            })
            .collect()
    }

    /// Cuts without leaving empty halves.
    fn cut_off(&mut self, p: TextPosition, top: NodeId) {
        let Some(n) = self.cut(p, top) else { return };
        let halves = [self.w.state.borrow().doc.previous_sibling(n), Some(n)];
        for h in halves.into_iter().flatten() {
            let empty = {
                let s = self.w.state.borrow();
                s.doc.element(h).is_some()
                    && s.doc.text(h).is_empty()
                    && s.doc
                        .subtree(h)
                        .all(|x| !ATOMS.contains(&tag(&s.doc, x)) && tag(&s.doc, x) != "br")
            };
            if empty {
                self.take(h);
            }
        }
    }

    fn format(
        &mut self,
        host: NodeId,
        a: TextPosition,
        b: TextPosition,
        how: &str,
        on: bool,
        value: &str,
    ) -> Span {
        let texts = self.texts_between(host, a, b);
        let tags = tags_of(how);
        for t in &texts {
            // Out of those that already say it.
            loop {
                let around = {
                    let s = self.w.state.borrow();
                    s.doc.ancestors(*t).take_while(|x| *x != host).find(|x| {
                        tags.contains(&tag(&s.doc, *x))
                            || how == "removeformat" && FORMATS.contains(&tag(&s.doc, *x))
                    })
                };
                if on && how != "createlink" {
                    break;
                }
                let Some(x) = around else { break };
                let Some(up) = self.w.state.borrow().doc.parent(x) else {
                    break;
                };
                let place = |r: &Self, more: usize| {
                    let s = r.w.state.borrow();
                    index(&s.doc, *t).map(|p| pos(p.node, p.offset + more))
                };
                let Some(p) = place(self, 0) else { break };
                self.cut_off(p, up);
                if let Some(p) = place(self, 1) {
                    self.cut_off(p, up);
                }
                let mine = {
                    let s = self.w.state.borrow();
                    s.doc.ancestors(*t).find(|x| s.doc.parent(*x) == Some(up))
                };
                let Some(mine) = mine else { break };
                self.unwrap(mine);
            }
        }
        self.w.state.borrow_mut().restyle();
        for t in &texts {
            let (is, parent, next) = {
                let s = self.w.state.borrow();
                let Some(p) = s.doc.parent(*t) else { continue };
                (s.has_format(*t, how), p, s.doc.next_sibling(*t))
            };
            let style = match (property_of(how), on) {
                (Some(p), _) => Some(format!("{p}: {}", value.replace(';', ""))),
                (None, false) if is => match how {
                    "bold" => Some("font-weight: normal".into()),
                    "italic" => Some("font-style: normal".into()),
                    _ => None,
                },
                _ => None,
            };
            if style.is_none() && (is || !on || tags.is_empty()) {
                continue;
            }
            let around = self.make(if style.is_some() { "span" } else { tags[0] });
            if let Some(v) = &style {
                self.w
                    .state
                    .borrow_mut()
                    .doc
                    .set_attribute(around, "style", v);
            }
            if how == "createlink" {
                self.w
                    .state
                    .borrow_mut()
                    .doc
                    .set_attribute(around, "href", value);
            }
            self.put(parent, around, next);
            self.put(around, *t, None);
            self.melt(around);
        }
        let s = self.w.state.borrow();
        match (texts.first(), texts.last()) {
            (Some(x), Some(y)) => (pos(*x, 0), pos(*y, length(&s.doc, *y))),
            _ => (a, b),
        }
    }

    /// Two that say the same, one after the other, become one.
    fn melt(&mut self, n: NodeId) {
        let (before, kids) = {
            let s = self.w.state.borrow();
            let d = &s.doc;
            let same = |x: &NodeId| match (d.element(*x), d.element(n)) {
                (Some(a), Some(b)) => {
                    a.name == b.name
                        && a.attributes.len() == b.attributes.len()
                        && a.attributes
                            .iter()
                            .all(|k| b.attribute(&k.name) == Some(&*k.value))
                }
                _ => false,
            };
            let before = d.previous_sibling(n).filter(same);
            (before, d.children(n).collect::<Vec<_>>())
        };
        if let Some(b) = before {
            for k in kids {
                self.put(b, k, None);
            }
            self.take(n);
        }
    }

    // --- Lines as a whole.

    /// The lines of what is selected. Those that are straight in the host are given a box.
    fn lines(&mut self, host: NodeId, a: TextPosition, b: TextPosition) -> Vec<NodeId> {
        let loose = |r: &Self| {
            let mut s = r.w.state.borrow_mut();
            s.restyle();
            let l = s.leaves(host);
            let from = s.leaf_at(&l, a).map_or(0, |x| x.0);
            let to = s.leaf_at(&l, b).map_or(0, |x| x.0).max(from);
            let blocks: Vec<NodeId> = l.iter().map(|l| l.block).collect();
            let of: Vec<(NodeId, NodeId)> = l.iter().map(|l| (l.node, l.block)).collect();
            (blocks, of, from, to)
        };
        let (_, of, from, to) = loose(self);
        if of.is_empty() {
            let line = self.make("div");
            self.put(host, line, None);
            self.fill(line);
            return vec![line];
        }
        for (n, block) in of.get(from..=to).unwrap_or_default().to_vec() {
            let is_cell = matches!(tag(&self.w.state.borrow().doc, block), "td" | "th");
            if block != host && !is_cell || holds(&self.w.state.borrow().doc, n, block) {
                continue;
            }
            // Its neighbors of the same line, on both sides.
            let run = {
                let s = self.w.state.borrow();
                let d = &s.doc;
                let still = s.block_of(n, host) == block && d.parent(n).is_some();
                let top = std::iter::once(n)
                    .chain(d.ancestors(n))
                    .find(|x| d.parent(*x) == Some(block))
                    .filter(|_| still);
                let Some(top) = top else { continue };
                let other =
                    |x: &NodeId| d.element(*x).is_none() || !s.is_block(*x) && tag(d, *x) != "br";
                let mut first = top;
                while let Some(x) = d.previous_sibling(first).filter(other) {
                    first = x;
                }
                let mut run = vec![first];
                let mut n = first;
                while tag(d, n) != "br"
                    && let Some(x) = d
                        .next_sibling(n)
                        .filter(|x| d.element(*x).is_none() || !s.is_block(*x))
                {
                    run.push(x);
                    n = x;
                }
                run
            };
            let line = self.make("div");
            self.put(block, line, Some(run[0]));
            for x in run {
                self.put(line, x, None);
            }
        }
        let (blocks, _, from, to) = loose(self);
        let mut out: Vec<NodeId> = vec![];
        for b in blocks.get(from..=to).unwrap_or_default() {
            if !out.contains(b) {
                out.push(*b);
            }
        }
        out
    }

    fn list(&mut self, host: NodeId, a: TextPosition, b: TextPosition, name: &str) {
        let lines = self.lines(host, a, b);
        let kind = |r: &Self, n: NodeId| {
            let s = r.w.state.borrow();
            let li = std::iter::once(n)
                .chain(s.doc.ancestors(n))
                .take_while(|x| *x != host)
                .find(|x| tag(&s.doc, *x) == "li")?;
            let list = s.doc.parent(li)?;
            Some((li, list, tag(&s.doc, list).to_string()))
        };
        let all = lines
            .iter()
            .all(|n| kind(self, *n).is_some_and(|k| k.2 == name));
        for n in lines {
            match kind(self, n) {
                Some((li, ..)) if all => {
                    self.leave_list(host, li);
                }
                Some((_, list, k)) if k != name => {
                    if list != host {
                        self.rename(list, name);
                    }
                }
                Some(_) => {}
                None => {
                    let li = self.make("li");
                    let (parent, kids, before) = {
                        let s = self.w.state.borrow();
                        let Some(p) = s.doc.parent(n) else { continue };
                        let mut before = s.doc.previous_sibling(n);
                        while let Some(b) = before
                            .filter(|b| is_text(&s.doc, *b) && s.doc.text(*b).trim().is_empty())
                        {
                            before = s.doc.previous_sibling(b);
                        }
                        (
                            p,
                            s.doc.children(n).collect::<Vec<_>>(),
                            before.filter(|b| tag(&s.doc, *b) == name),
                        )
                    };
                    let list = match before {
                        Some(l) => l,
                        None => {
                            let l = self.make(name);
                            self.put(parent, l, Some(n));
                            l
                        }
                    };
                    self.put(list, li, None);
                    for k in kids {
                        self.put(li, k, None);
                    }
                    self.take(n);
                }
            }
        }
    }

    fn indent(&mut self, host: NodeId, a: TextPosition, b: TextPosition, more: bool) {
        for n in self.lines(host, a, b) {
            let (li, prev, quote, parent, next) = {
                let s = self.w.state.borrow();
                let up = |name: &str| {
                    std::iter::once(n)
                        .chain(s.doc.ancestors(n))
                        .take_while(|x| *x != host)
                        .find(|x| tag(&s.doc, *x) == name)
                };
                let li = up("li");
                let mut prev = li.and_then(|l| s.doc.previous_sibling(l));
                while let Some(p) = prev.filter(|p| s.doc.element(*p).is_none()) {
                    prev = s.doc.previous_sibling(p);
                }
                let Some(p) = s.doc.parent(n) else { continue };
                (li, prev, up("blockquote"), p, s.doc.next_sibling(n))
            };
            match (li, more) {
                (Some(li), true) => {
                    let Some(prev) = prev else { continue };
                    let (last, name) = {
                        let s = self.w.state.borrow();
                        let list = s
                            .doc
                            .parent(li)
                            .map_or("ul", |p| tag(&s.doc, p))
                            .to_string();
                        let last = s.doc.last_child(prev);
                        (last.filter(|l| tag(&s.doc, *l) == list), list)
                    };
                    let inner = match last {
                        Some(l) => l,
                        None => {
                            let l = self.make(&name);
                            self.put(prev, l, None);
                            l
                        }
                    };
                    self.put(inner, li, None);
                }
                (Some(li), false) => {
                    self.leave_list(host, li);
                }
                (None, true) => {
                    let q = self.make("blockquote");
                    self.put(parent, q, next);
                    self.put(q, n, None);
                }
                (None, false) => {
                    if let Some(q) = quote {
                        self.unwrap(q);
                    }
                }
            }
        }
    }

    /// Someone else's nodes at a place. Where the caret stays.
    fn put_all(&mut self, host: NodeId, p: TextPosition, nodes: Vec<NodeId>) -> TextPosition {
        let Some(last) = nodes.last().copied() else {
            return p;
        };
        let (solid, block, empty) = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let solid = nodes.iter().any(|n| BLOCKS.contains(&tag(&s.doc, *n)));
            let block = s.block_of(p.node, host);
            let l = s.leaves(block);
            (
                solid,
                block,
                l.iter().all(|l| l.kind == Kind::Break) && l.len() < 2,
            )
        };
        let (parent, next) = if solid && block != host {
            let Some(up) = self.w.state.borrow().doc.parent(block) else {
                return p;
            };
            let next = self.cut(p, up);
            (up, next)
        } else {
            let s = self.w.state.borrow();
            let parent = if is_text(&s.doc, p.node) {
                s.doc.parent(p.node).unwrap_or(host)
            } else {
                p.node
            };
            drop(s);
            let next = self.cut(p, parent);
            (parent, next)
        };
        for n in nodes {
            self.put(parent, n, next);
        }
        let mut s = self.w.state.borrow_mut();
        s.restyle();
        let spare: Vec<NodeId> = if solid && block != host {
            [Some(block), next]
                .into_iter()
                .flatten()
                .filter(|b| s.leaves(*b).iter().all(|l| l.kind == Kind::Break))
                .collect()
        } else if empty {
            let l = s.leaves(block);
            let br = l
                .last()
                .filter(|l| l.kind == Kind::Break && l.node != last && l.block == block);
            br.map(|l| l.node).into_iter().collect()
        } else {
            vec![]
        };
        drop(s);
        for n in spare {
            self.take(n);
        }
        let s = self.w.state.borrow();
        let l = s.leaves(host);
        let end = l.iter().rfind(|l| holds(&s.doc, last, l.node));
        end.and_then(|l| s.end_of(l))
            .or_else(|| index(&s.doc, last).map(|p| pos(p.node, p.offset + 1)))
            .unwrap_or(p)
    }

    // --- The orders.

    /// Asks the page, does it and tells it. `None` in `event`: it is a script who asks, that already knows.
    fn change(
        &mut self,
        host: NodeId,
        kind: &'static str,
        data: Option<&str>,
        ask: bool,
        span: Span,
        f: impl FnOnce(&mut Self, Span) -> Span,
    ) -> bool {
        let composing = self.w.state.borrow().editing.composing.is_some();
        let clip = matches!(kind, "insertFromPaste" | "insertFromDrop").then(|| {
            Clip::new(vec![("text/plain".into(), data.unwrap_or_default().into())].into())
        });
        let detail = Detail::Input {
            data: data.filter(|_| clip.is_none()).map(str::to_string),
            kind,
            composing,
            clip,
            ranges: vec![span],
        };
        let whole = Event::cancelable("beforeinput").with(detail.clone());
        let e = Event {
            cancelable: kind != "insertCompositionText",
            ..whole
        };
        let before = self.w.state.borrow().selection;
        if ask && !self.fire(Target::Node(host), e) {
            return false;
        }
        {
            let mut s = self.w.state.borrow_mut();
            // The page can have changed anything while it was asked.
            let there = |p: TextPosition| {
                s.doc.is_alive(p.node)
                    && s.host_of(p.node) == Some(host)
                    && p.offset <= length(&s.doc, p.node)
            };
            if !there(span.0) || !there(span.1) {
                return false;
            }
            s.editing.steps.clear();
        }
        let (a, b) = f(self, span);
        self.select(a, b);
        {
            let mut s = self.w.state.borrow_mut();
            let steps = std::mem::take(&mut s.editing.steps);
            let after = s.selection;
            let e = &mut s.editing;
            if steps.is_empty() {
                return true;
            }
            e.redo.clear();
            let typed = |k: &str| {
                matches!(
                    k,
                    "insertText"
                        | "insertCompositionText"
                        | "deleteContentBackward"
                        | "deleteContentForward"
                )
            };
            match e.undo.last_mut().filter(|l| {
                l.kind == kind && typed(kind) && l.after == before && l.at.elapsed() < PAUSE
            }) {
                Some(l) => {
                    l.steps.extend(steps);
                    (l.after, l.at) = (after, Instant::now());
                }
                None => e.undo.push(Entry {
                    steps,
                    kind: kind.into(),
                    before,
                    after,
                    at: Instant::now(),
                }),
            }
            if e.undo.len() > MAX_UNDO {
                e.undo.remove(0);
            }
            s.style_state.user_touched.insert(host);
            s.follow_caret = true;
        }
        self.fire(Target::Node(host), Event::bubbling("input").with(detail));
        true
    }

    /// Where to write: the host, and what is selected in it.
    fn rich_place(&self) -> Option<(NodeId, Span)> {
        let s = self.w.state.borrow();
        let (a, b) = s.sorted_selection()?;
        let h = s.host_of(a.node)?;
        (s.host_of(b.node) == Some(h) && !is_text_field(&s.doc, a.node)).then_some((h, (a, b)))
    }

    fn emptied(&mut self, host: NodeId, (a, b): Span) -> TextPosition {
        if a == b { a } else { self.erase(host, a, b) }
    }

    pub fn rich_text(&mut self, text: &str, kind: &'static str, ask: bool) -> bool {
        let Some((host, span)) = self.rich_place() else {
            return false;
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return false;
        }
        let turned = {
            let mut s = self.w.state.borrow_mut();
            let here = s.editing.turned_at == Some(span.0) && span.0 == span.1;
            let turned = std::mem::take(&mut s.editing.turned);
            if here { turned } else { vec![] }
        };
        self.change(host, kind, Some(&text), ask, span, |r, span| {
            let mut p = r.emptied(host, span);
            let plain = {
                let mut s = r.w.state.borrow_mut();
                s.restyle();
                s.is_plain(host)
            };
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    p = if plain {
                        r.new_line(host, p)
                    } else {
                        r.new_paragraph(host, p)
                    };
                }
                if !line.is_empty() {
                    let (a, b) = r.write_at(host, p, line);
                    p = b;
                    let mut whole = (a, b);
                    for (how, on, value) in &turned {
                        whole = r.format(host, whole.0, whole.1, how, *on, value);
                        p = whole.1;
                    }
                }
            }
            (p, p)
        })
    }

    pub fn rich_delete(
        &mut self,
        forward: bool,
        word: bool,
        kind: Option<&'static str>,
        ask: bool,
    ) -> bool {
        let Some((host, (a, b))) = self.rich_place() else {
            return false;
        };
        let kind = kind.unwrap_or(match (forward, word && a == b) {
            (true, false) => "deleteContentForward",
            (false, false) => "deleteContentBackward",
            (true, true) => "deleteWordForward",
            (false, true) => "deleteWordBackward",
        });
        let mut alone = None;
        let mut out = None;
        let span = if a == b {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let to = s.neighbor(host, a, forward, word);
            // At the start of a list, first out of it.
            let l = s.leaves(host);
            let i = s.leaf_at(&l, a);
            if !forward
                && let Some((i, _)) = i
                && let Some(li) = std::iter::once(l[i].block)
                    .chain(s.doc.ancestors(l[i].block))
                    .take_while(|x| *x != host)
                    .find(|x| tag(&s.doc, *x) == "li")
                && to.is_none_or(|t| !holds(&s.doc, li, t.node))
                && s.doc.parent(li).is_some_and(|p| {
                    s.doc.children(p).find(|x| s.doc.element(*x).is_some()) == Some(li)
                })
            {
                out = Some(li);
            }
            // A picture in a line of its own goes away without the lines beside it.
            if let Some((i, _)) = i {
                let next = if forward {
                    i.checked_add(1)
                } else {
                    i.checked_sub(1)
                };
                alone = next
                    .and_then(|n| l.get(n))
                    .filter(|x| x.kind == Kind::Atom && x.block != l[i].block)
                    .filter(|x| {
                        let edge =
                            to.is_some_and(|t| Some(t) == s.start_of(x) || Some(t) == s.end_of(x));
                        edge && l[i].node != x.node
                    })
                    .map(|x| x.node);
            }
            match to {
                Some(t) if forward => (a, t),
                Some(t) => (t, a),
                None if out.is_some() => (a, a),
                None => return false,
            }
        } else {
            (a, b)
        };
        self.change(host, kind, None, ask, span, |r, (x, y)| {
            if let Some(li) = out {
                let p = r.leave_list(host, li);
                return (p, p);
            }
            let p = match alone {
                Some(n) => {
                    r.select(a, a);
                    r.take(n);
                    r.w.state.borrow().selection.map_or(a, |s| s.0)
                }
                None => r.erase(host, x, y),
            };
            (p, p)
        })
    }

    pub fn rich_break(&mut self, paragraph: bool, ask: bool) -> bool {
        let Some((host, span)) = self.rich_place() else {
            return false;
        };
        let paragraph = paragraph && !self.w.state.borrow().is_plain(host);
        let kind = if paragraph {
            "insertParagraph"
        } else {
            "insertLineBreak"
        };
        self.change(host, kind, None, ask, span, |r, span| {
            let p = r.emptied(host, span);
            let p = if paragraph {
                r.new_paragraph(host, p)
            } else {
                r.new_line(host, p)
            };
            (p, p)
        })
    }

    pub fn rich_history(&mut self, undo: bool, ask: bool) -> bool {
        let Some((host, span)) = self.rich_place() else {
            return false;
        };
        let kind = if undo { "historyUndo" } else { "historyRedo" };
        let detail = Detail::Input {
            data: None,
            kind,
            composing: false,
            clip: None,
            ranges: vec![span],
        };
        let e = Event::cancelable("beforeinput").with(detail.clone());
        if ask && !self.fire(Target::Node(host), e) {
            return false;
        }
        let entry = {
            let mut s = self.w.state.borrow_mut();
            let e = &mut s.editing;
            if undo { e.undo.pop() } else { e.redo.pop() }
        };
        let Some(entry) = entry else { return false };
        let mut order: Vec<&Step> = entry.steps.iter().collect();
        if undo {
            order.reverse();
        }
        for step in order {
            if !self.replay(step, undo) {
                // The page has changed that by itself: there is nothing to go back to.
                let mut s = self.w.state.borrow_mut();
                s.editing.undo.clear();
                s.editing.redo.clear();
                return false;
            }
        }
        let place = if undo { entry.before } else { entry.after };
        {
            let mut s = self.w.state.borrow_mut();
            s.editing.steps.clear();
            s.selection = place;
            s.caret_on = true;
            s.stale_paint = true;
            s.follow_caret = true;
            let e = &mut s.editing;
            if undo {
                e.redo.push(entry)
            } else {
                e.undo.push(entry)
            }
        }
        self.fire(Target::Node(host), Event::bubbling("input").with(detail));
        true
    }

    fn replay(&mut self, step: &Step, undo: bool) -> bool {
        let s = self.w.state.borrow();
        let alive = |n: NodeId| s.doc.is_alive(n);
        match step {
            Step::Put { parent, node, next } | Step::Take { parent, node, next } => {
                let puts = matches!(step, Step::Put { .. }) != undo;
                let there = alive(*node) && s.doc.parent(*node) == Some(*parent);
                let room = alive(*parent)
                    && alive(*node)
                    && s.doc.parent(*node).is_none()
                    && next.is_none_or(|n| alive(n) && s.doc.parent(n) == Some(*parent));
                drop(s);
                if puts && room {
                    self.put(*parent, *node, *next);
                } else if !puts && there {
                    self.take(*node);
                } else {
                    return false;
                }
            }
            Step::Text { node, old, new } => {
                let (from, to) = if undo { (new, old) } else { (old, new) };
                let same = alive(*node) && s.doc.text(*node) == *from;
                drop(s);
                if !same {
                    return false;
                }
                self.set_data(*node, to);
            }
            Step::Attribute {
                node,
                name,
                old,
                new,
            } => {
                let to = if undo { old } else { new };
                let ok = alive(*node);
                drop(s);
                if !ok {
                    return false;
                }
                self.write_name(*node, name, to.as_deref());
            }
        }
        true
    }

    /// Bold and the like, for what is selected or for what comes next.
    fn rich_format(&mut self, how: &str, value: &str, ask: bool) -> bool {
        let Some((host, span)) = self.rich_place() else {
            return false;
        };
        let (on, plain) = {
            let mut s = self.w.state.borrow_mut();
            s.restyle();
            let toggles = property_of(how).is_none()
                && !matches!(how, "createlink" | "unlink" | "removeformat");
            let is = s.command_state(how);
            (
                if toggles {
                    !is
                } else {
                    how != "unlink" && how != "removeformat"
                },
                s.is_plain(host),
            )
        };
        if plain {
            return false;
        }
        let how = if how == "unlink" { "createlink" } else { how };
        if span.0 == span.1 {
            if how == "createlink" {
                let link = {
                    let s = self.w.state.borrow();
                    let mut up = s.doc.ancestors(span.0.node).take_while(|x| *x != host);
                    up.find(|x| tag(&s.doc, *x) == "a")
                };
                let kind = "insertLink";
                return match link {
                    Some(l) if !on => self.change(host, kind, None, ask, span, |r, span| {
                        r.unwrap(l);
                        span
                    }),
                    _ if on => self.change(host, kind, Some(value), ask, span, |r, span| {
                        let (a, b) = r.write_at(host, span.0, value);
                        let (_, b) = r.format(host, a, b, how, true, value);
                        (b, b)
                    }),
                    _ => false,
                };
            }
            let mut s = self.w.state.borrow_mut();
            let e = &mut s.editing;
            if e.turned_at != Some(span.0) {
                e.turned.clear();
            }
            e.turned.retain(|t| t.0 != how);
            e.turned.push((how.into(), on, value.into()));
            e.turned_at = Some(span.0);
            return true;
        }
        let kind = match how {
            "bold" => "formatBold",
            "italic" => "formatItalic",
            "underline" => "formatUnderline",
            "strikethrough" => "formatStrikeThrough",
            "subscript" => "formatSubscript",
            "superscript" => "formatSuperscript",
            "createlink" => "insertLink",
            "forecolor" => "formatFontColor",
            "backcolor" | "hilitecolor" => "formatBackColor",
            "fontname" => "formatFontName",
            "fontsize" => "",
            _ => "formatRemove",
        };
        self.change(
            host,
            kind,
            (!value.is_empty()).then_some(value),
            ask,
            span,
            |r, (a, b)| r.format(host, a, b, how, on, value),
        )
    }

    /// `document.execCommand`.
    pub fn order(&mut self, name: &str, value: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let field = {
            let s = self.w.state.borrow();
            s.style_state
                .focus
                .filter(|n| crate::forms::is_editable(&s.doc, *n))
        };
        if field.is_some() && self.rich_place().is_none() {
            match name.as_str() {
                "inserttext" => self.insert_text(value, "insertText"),
                "delete" => self.delete(false, false),
                "forwarddelete" => self.delete(true, false),
                "undo" => self.edit(crate::protocol::Edit::Undo),
                "redo" => self.edit(crate::protocol::Edit::Redo),
                "selectall" => self.edit(crate::protocol::Edit::SelectAll),
                _ => return false,
            }
            return true;
        }
        if name == "selectall" {
            self.w.state.borrow_mut().select_all();
            return true;
        }
        let Some((host, span)) = self.rich_place() else {
            return false;
        };
        // What stays selected after changing its lines: the same letters.
        let keep = |r: &Self, old: Span| {
            let s = r.w.state.borrow();
            let good = |p: TextPosition| {
                s.doc.is_alive(p.node)
                    && holds(&s.doc, host, p.node)
                    && p.offset <= length(&s.doc, p.node)
            };
            let now = s.selection.filter(|n| good(n.0) && good(n.1));
            now.unwrap_or(if good(old.0) && good(old.1) {
                old
            } else {
                (pos(host, 0), pos(host, 0))
            })
        };
        match name.as_str() {
            "bold" | "italic" | "underline" | "strikethrough" | "subscript" | "superscript"
            | "removeformat" | "unlink" => self.rich_format(&name, "", false),
            "createlink" | "forecolor" | "backcolor" | "hilitecolor" | "fontname"
                if !value.trim().is_empty() =>
            {
                self.rich_format(&name, value, false)
            }
            "fontsize" => {
                let sizes = [
                    "x-small",
                    "small",
                    "medium",
                    "large",
                    "x-large",
                    "xx-large",
                    "xxx-large",
                ];
                let i = value.trim().parse::<usize>().unwrap_or(3).clamp(1, 7);
                self.rich_format(&name, sizes[i - 1], false)
            }
            "inserttext" => self.rich_text(value, "insertText", false),
            "insertparagraph" => self.rich_break(true, false),
            "insertlinebreak" => self.rich_break(false, false),
            "delete" => self.rich_delete(false, false, None, false),
            "forwarddelete" => self.rich_delete(true, false, None, false),
            "undo" => self.rich_history(true, false),
            "redo" => self.rich_history(false, false),
            "insertunorderedlist" | "insertorderedlist" => {
                let (kind, tag) = if name == "insertorderedlist" {
                    ("insertOrderedList", "ol")
                } else {
                    ("insertUnorderedList", "ul")
                };
                self.change(host, kind, None, false, span, |r, s| {
                    let marked = r.mark(s);
                    r.list(host, s.0, s.1, tag);
                    let k = keep(r, s);
                    r.marked(marked, k)
                })
            }
            "indent" | "outdent" => {
                let more = name == "indent";
                let kind = if more {
                    "formatIndent"
                } else {
                    "formatOutdent"
                };
                self.change(host, kind, None, false, span, |r, s| {
                    let marked = r.mark(s);
                    r.indent(host, s.0, s.1, more);
                    let k = keep(r, s);
                    r.marked(marked, k)
                })
            }
            "formatblock" => {
                let to = value.trim().trim_matches(['<', '>']).to_ascii_lowercase();
                let good = [
                    "address",
                    "article",
                    "aside",
                    "blockquote",
                    "div",
                    "footer",
                    "h1",
                    "h2",
                    "h3",
                    "h4",
                    "h5",
                    "h6",
                    "header",
                    "main",
                    "nav",
                    "p",
                    "pre",
                    "section",
                ];
                good.contains(&to.as_str())
                    && self.change(host, "formatBlock", None, false, span, |r, s| {
                        let marked = r.mark(s);
                        for n in r.lines(host, s.0, s.1) {
                            let cell =
                                matches!(tag(&r.w.state.borrow().doc, n), "li" | "td" | "th");
                            if cell {
                                let new = r.make(&to);
                                let kids: Vec<NodeId> =
                                    r.w.state.borrow().doc.children(n).collect();
                                r.put(n, new, None);
                                for k in kids {
                                    r.put(new, k, None);
                                }
                            } else {
                                r.rename(n, &to);
                            }
                        }
                        let k = keep(r, s);
                        r.marked(marked, k)
                    })
            }
            "justifyleft" | "justifycenter" | "justifyright" | "justifyfull" => {
                let (kind, to) = match name.as_str() {
                    "justifyleft" => ("formatJustifyLeft", "left"),
                    "justifycenter" => ("formatJustifyCenter", "center"),
                    "justifyright" => ("formatJustifyRight", "right"),
                    _ => ("formatJustifyFull", "justify"),
                };
                self.change(host, kind, None, false, span, |r, s| {
                    let marked = r.mark(s);
                    for n in r.lines(host, s.0, s.1) {
                        let old = {
                            let s = r.w.state.borrow();
                            crate::state::attribute(&s.doc, n, "style")
                                .unwrap_or_default()
                                .to_string()
                        };
                        let mut all: Vec<&str> = old
                            .split(';')
                            .map(str::trim)
                            .filter(|p| !p.is_empty() && !p.starts_with("text-align"))
                            .collect();
                        let mine = format!("text-align: {to}");
                        all.push(&mine);
                        let new = format!("{};", all.join("; "));
                        r.set_name(n, "style", Some(&new));
                    }
                    let k = keep(r, s);
                    r.marked(marked, k)
                })
            }
            "inserthorizontalrule" | "insertimage" | "inserthtml" => {
                let nodes = {
                    let mut s = self.w.state.borrow_mut();
                    match name.as_str() {
                        "inserthorizontalrule" => vec![s.doc.create_element("hr")],
                        "insertimage" => {
                            let i = s.doc.create_element("img");
                            s.doc.set_attribute(i, "src", value);
                            vec![i]
                        }
                        _ => {
                            let o = lb_html::Options {
                                scripting: s.scripting,
                                ..Default::default()
                            };
                            let f = lb_html::parse_fragment(&mut s.doc, host, value, &o);
                            s.doc.children(f).collect()
                        }
                    }
                };
                let kind = if name == "inserthtml" {
                    "insertHTML"
                } else {
                    ""
                };
                self.change(host, kind, None, false, span, |r, span| {
                    let p = r.emptied(host, span);
                    let p = r.put_all(host, p, nodes);
                    (p, p)
                })
            }
            _ => false,
        }
    }

    /// Letters that go on being the same wherever they are taken: for the selection after changing lines.
    fn mark(&self, (a, b): Span) -> (Option<TextPosition>, Option<TextPosition>) {
        let s = self.w.state.borrow();
        let of = |p: TextPosition| {
            if is_text(&s.doc, p.node) {
                return Some(p);
            }
            s.doc
                .children(p.node)
                .nth(p.offset)
                .map(|n| pos(n, usize::MAX))
        };
        (of(a), of(b))
    }

    fn marked(&self, (a, b): (Option<TextPosition>, Option<TextPosition>), other: Span) -> Span {
        let s = self.w.state.borrow();
        let of = |p: Option<TextPosition>, or: TextPosition| match p {
            Some(p) if s.doc.parent(p.node).is_none() => or,
            Some(p) if p.offset == usize::MAX => index(&s.doc, p.node).unwrap_or(or),
            Some(p) => p,
            None => or,
        };
        (of(a, other.0), of(b, other.1))
    }

    // --- Keys.

    /// `true` if it was for what is being written.
    pub fn rich_key(&mut self, key: &str, mods: Mods) -> bool {
        let Some(host) = self.w.state.borrow().rich() else {
            return false;
        };
        if mods.alt || mods.logo {
            return false;
        }
        if mods.ctrl {
            let how = match key.to_ascii_lowercase().as_str() {
                "b" => "bold",
                "i" => "italic",
                "u" => "underline",
                _ => "",
            };
            if !how.is_empty() {
                self.rich_format(how, "", true);
                return true;
            }
        }
        match key {
            "Backspace" => self.rich_delete(false, mods.ctrl, None, true),
            "Delete" => self.rich_delete(true, mods.ctrl, None, true),
            "Enter" => self.rich_break(!mods.shift, true),
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" | "Home" | "End" => {
                let mut s = self.w.state.borrow_mut();
                s.relayout();
                let Some((a, at)) = s.selection else {
                    return false;
                };
                let line = |s: &State, m: Move| {
                    let from = s.shown_place(at, false);
                    let p = s.layout.move_caret(from, m)?;
                    let p = s.tree_place(p);
                    holds(&s.doc, host, p.node).then_some(p)
                };
                let leaves = s.leaves(host);
                let first = leaves.first().and_then(|l| s.start_of(l));
                let last = leaves.last().and_then(|l| s.end_of(l));
                let to = match key {
                    // With something selected and without shift, to its edge.
                    "ArrowLeft" | "ArrowRight" if a != at && !mods.shift => {
                        let (x, y) = s.sorted_selection().unwrap_or((a, at));
                        Some(if key == "ArrowLeft" { x } else { y })
                    }
                    "ArrowLeft" => s.neighbor(host, at, false, mods.ctrl),
                    "ArrowRight" => s.neighbor(host, at, true, mods.ctrl),
                    "Home" if mods.ctrl => first,
                    "End" if mods.ctrl => last,
                    "Home" => line(&s, Move::LineStart),
                    "End" => line(&s, Move::LineEnd),
                    "ArrowUp" => line(&s, Move::Up).or(first),
                    _ => line(&s, Move::Down).or(last),
                };
                let to = to.unwrap_or(at);
                s.selection = Some((if mods.shift { a } else { to }, to));
                s.caret_on = true;
                s.stale_paint = true;
                s.follow_caret = true;
                true
            }
            _ => return false,
        };
        true
    }

    /// What an input method is writing and has not finished, or its end.
    pub fn compose(&mut self, text: &str, done: bool) {
        let target = {
            let s = self.w.state.borrow();
            let f = s.style_state.focus;
            f.filter(|n| crate::forms::is_editable(&s.doc, *n) || s.host_of(*n) == Some(*n))
        };
        let Some(n) = target else { return };
        let open = self.w.state.borrow().editing.composing;
        if open.is_none() {
            if text.is_empty() {
                return;
            }
            // Written at once: it is as if it had come from the keyboard.
            if done {
                if self.w.state.borrow().rich().is_some() {
                    self.rich_text(text, "insertText", true);
                } else {
                    self.insert_text(text, "insertText");
                }
                return;
            }
        }
        let tell = |r: &mut Self, name: &'static str, data: &str| {
            r.fire(
                Target::Node(n),
                Event::bubbling(name).with(Detail::Composition(data.into())),
            );
        };
        if open.is_none() {
            tell(self, "compositionstart", "");
            let place = self.w.state.borrow().sorted_selection();
            let Some((a, _)) = place else { return };
            self.w.state.borrow_mut().editing.composing = Some((a, 0));
        }
        // What there was of it is changed for the new one.
        if let Some((at, long)) = open {
            let mut s = self.w.state.borrow_mut();
            let end = pos(at.node, at.offset + long);
            let good = s.doc.is_alive(at.node);
            if is_text_field(&s.doc, at.node) {
                s.field(at.node).selection = (at.offset, end.offset);
            }
            if good {
                s.selection = Some((at, end));
            }
        }
        tell(self, "compositionupdate", text);
        let rich = self.w.state.borrow().rich().is_some();
        match (rich, text.is_empty()) {
            (true, false) => {
                self.rich_text(text, "insertCompositionText", true);
            }
            (true, true) if open.is_some_and(|o| o.1 > 0) => {
                self.rich_delete(false, false, Some("insertCompositionText"), true);
            }
            (false, _) => self.insert_text(text, "insertCompositionText"),
            _ => {}
        }
        let ended = done || text.is_empty();
        {
            let mut s = self.w.state.borrow_mut();
            let at = s.selection.map(|x| x.1).filter(|_| !ended);
            s.editing.composing = at.map(|p| {
                let all = if is_text_field(&s.doc, p.node) {
                    s.value_of(p.node)
                } else {
                    s.doc.text(p.node)
                };
                // Its spaces can take more than they did.
                let head = all.get(..p.offset).unwrap_or_default();
                let mine = head.chars().rev().take(text.chars().count());
                let long = mine.map(char::len_utf8).sum::<usize>();
                (pos(p.node, p.offset - long), long)
            });
        }
        if ended {
            tell(self, "compositionend", text);
        }
    }
}

/// What `document.execCommand` knows.
pub const ORDERS: &[&str] = &[
    "backcolor",
    "bold",
    "copy",
    "createlink",
    "cut",
    "delete",
    "fontname",
    "fontsize",
    "forecolor",
    "formatblock",
    "forwarddelete",
    "hilitecolor",
    "indent",
    "inserthorizontalrule",
    "inserthtml",
    "insertimage",
    "insertlinebreak",
    "insertorderedlist",
    "insertparagraph",
    "inserttext",
    "insertunorderedlist",
    "italic",
    "justifycenter",
    "justifyfull",
    "justifyleft",
    "justifyright",
    "outdent",
    "redo",
    "removeformat",
    "selectall",
    "strikethrough",
    "subscript",
    "superscript",
    "underline",
    "undo",
    "unlink",
];

const FORMATS: &[&str] = &[
    "b", "strong", "i", "em", "u", "ins", "s", "strike", "del", "sub", "sup", "font", "span",
    "small", "big", "mark", "code", "kbd", "tt",
];

fn is_block_or_break(s: &State, n: NodeId) -> bool {
    match &s.doc.node(n).data {
        NodeData::Text(t) => t.trim_matches(is_blank).is_empty(),
        NodeData::Element(e) => e.name == "br" || s.is_block(n),
        _ => true,
    }
}

impl Run<'_> {
    /// What was half written stays as it is.
    pub fn finish_composing(&mut self) {
        let (open, focus) = {
            let mut s = self.w.state.borrow_mut();
            (s.editing.composing.take(), s.style_state.focus)
        };
        if let Some((at, long)) = open
            && let Some(n) = focus
        {
            let text = {
                let mut s = self.w.state.borrow_mut();
                s.stale_paint = true;
                let all = if is_text_field(&s.doc, at.node) {
                    s.value_of(at.node)
                } else {
                    s.doc.text(at.node)
                };
                all.get(at.offset..at.offset + long)
                    .unwrap_or_default()
                    .to_string()
            };
            self.fire(
                Target::Node(n),
                Event::bubbling("compositionend").with(Detail::Composition(text)),
            );
        }
    }

    /// `selectionchange`, once for all that has happened to it.
    pub fn tell_selection(&mut self) {
        let changed = {
            let mut s = self.w.state.borrow_mut();
            let now = s.selection;
            std::mem::replace(&mut s.editing.told, now) != now
        };
        if changed {
            self.fire(Target::Document, Event::plain("selectionchange"));
        }
    }
}

impl State {
    /// The first place of a host where the caret can be.
    pub fn start_in(&mut self, host: NodeId) -> TextPosition {
        self.restyle();
        let l = self.leaves(host);
        l.first()
            .and_then(|l| self.start_of(l))
            .unwrap_or(pos(host, 0))
    }

    /// `selection.modify`.
    pub fn modify_selection(&mut self, extend: bool, forward: bool, by: &str) {
        self.relayout();
        let Some((a, at)) = self.selection else {
            return;
        };
        let host = self.host_of(at.node).or_else(|| self.body());
        let Some(host) = host else { return };
        let line = |s: &Self, m: Move| {
            let from = s.shown_place(at, false);
            s.layout.move_caret(from, m).map(|p| s.tree_place(p))
        };
        let to = match by {
            "character" | "word" => self.neighbor(host, at, forward, by == "word"),
            "line" => line(self, if forward { Move::Down } else { Move::Up }),
            "lineboundary" => line(
                self,
                if forward {
                    Move::LineEnd
                } else {
                    Move::LineStart
                },
            ),
            "documentboundary" => {
                let l = self.leaves(host);
                if forward {
                    l.last().and_then(|l| self.end_of(l))
                } else {
                    l.first().and_then(|l| self.start_of(l))
                }
            }
            _ => None,
        };
        if let Some(to) = to {
            self.selection = Some((if extend { a } else { to }, to));
            self.stale_paint = true;
        }
    }

    fn has_format(&self, n: NodeId, how: &str) -> bool {
        let d = &self.doc;
        let of = if d.element(n).is_some() {
            Some(n)
        } else {
            d.parent(n)
        };
        let Some(style) = of.and_then(|p| self.engine.styles().get(p)) else {
            return false;
        };
        let up = || {
            of.into_iter()
                .chain(of.into_iter().flat_map(|p| d.ancestors(p)))
        };
        let lined = |f: fn(&lb_css::style::DecorationLine) -> bool| {
            up().take_while(|a| Some(*a) != self.host_of(n).and_then(|h| d.parent(h)))
                .filter_map(|a| self.engine.styles().get(a))
                .any(|s| f(&s.content.decoration.line))
        };
        match how {
            "bold" => style.font.weight >= 600.0,
            "italic" => style.font.style != lb_css::style::FontStyle::Normal,
            "underline" => lined(|l| l.underline),
            "strikethrough" => lined(|l| l.line_through),
            _ => up().any(|a| tags_of(how).contains(&tag(d, a))),
        }
    }

    /// `queryCommandState`.
    pub fn command_state(&self, how: &str) -> bool {
        let Some((a, b)) = self.sorted_selection() else {
            return false;
        };
        if a == b
            && self.editing.turned_at == Some(a)
            && let Some(t) = self.editing.turned.iter().find(|t| t.0 == how)
        {
            return t.1;
        }
        let list = |name: &str| {
            let mut up = std::iter::once(a.node).chain(self.doc.ancestors(a.node));
            up.find(|x| matches!(tag(&self.doc, *x), "ul" | "ol"))
                .is_some_and(|l| tag(&self.doc, l) == name)
        };
        let align = |v: lb_css::style::TextAlign| {
            let style = self
                .host_of(a.node)
                .and_then(|h| self.engine.styles().get(self.block_of(a.node, h)));
            style.is_some_and(|s| s.text.align == v)
        };
        match how {
            "insertunorderedlist" => return list("ul"),
            "insertorderedlist" => return list("ol"),
            "justifycenter" => return align(lb_css::style::TextAlign::Center),
            "justifyright" => return align(lb_css::style::TextAlign::Right),
            "justifyfull" => return align(lb_css::style::TextAlign::Justify),
            _ if tags_of(how).is_empty() => return false,
            _ => {}
        }
        let Some(h) = self.host_of(a.node).filter(|_| a != b) else {
            // The caret has the look of what is before it.
            return self.has_format(a.node, how);
        };
        let mut texts = self
            .leaves(h)
            .into_iter()
            .filter(|l| matches!(l.kind, Kind::Text(_)))
            .map(|l| l.node)
            .filter(|n| {
                let start = pos(*n, if *n == a.node { a.offset } else { 0 });
                let end = pos(
                    *n,
                    if *n == b.node {
                        b.offset
                    } else {
                        length(&self.doc, *n)
                    },
                );
                start != end && is_before(&self.doc, a, start) && is_before(&self.doc, end, b)
            })
            .peekable();
        texts.peek().is_some() && texts.all(|n| self.has_format(n, how))
    }

    /// `queryCommandValue`.
    pub fn command_value(&self, how: &str) -> String {
        let Some((a, _)) = self.sorted_selection() else {
            return String::new();
        };
        let Some(h) = self.host_of(a.node) else {
            return String::new();
        };
        match how {
            "formatblock" => {
                let mut up = std::iter::once(a.node).chain(self.doc.ancestors(a.node));
                let good = [
                    "address",
                    "blockquote",
                    "div",
                    "h1",
                    "h2",
                    "h3",
                    "h4",
                    "h5",
                    "h6",
                    "p",
                    "pre",
                ];
                up.by_ref()
                    .take_while(|x| *x != h)
                    .map(|x| tag(&self.doc, x))
                    .find(|t| good.contains(t))
                    .unwrap_or_default()
                    .into()
            }
            _ => self.command_state(how).to_string(),
        }
    }
}
