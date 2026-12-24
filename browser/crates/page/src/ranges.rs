//! The ranges that a page has, that move with what they point at when the document changes.
use crate::{edit, state::State};
use lb_dom::{Document, NodeData, NodeId, Position, utf16_to_byte};
use lb_layout::TextPosition;
use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

/// Where it starts and where it ends.
pub type Ends = Rc<Cell<(Position, Position)>>;

/// All those of a document. The page has them, and here they are only looked at.
#[derive(Default, Debug)]
pub struct Ranges {
    all: Vec<Weak<Cell<(Position, Position)>>>,
    /// How many there can be before looking for those that nobody has any more.
    most: usize,
    /// The one that the selection was made with: when it changes, so does what is selected.
    pub chosen: Weak<Cell<(Position, Position)>>,
}

/// A part of a text that is changed for another, in UTF-16 units.
#[derive(Clone, Copy, Debug)]
pub struct Swap {
    pub at: usize,
    pub count: usize,
    pub added: usize,
}

impl Swap {
    /// All of a text.
    pub fn whole(old: &str, new: &str) -> Self {
        Self {
            at: 0,
            count: old.encode_utf16().count(),
            added: new.encode_utf16().count(),
        }
    }

    /// What is not the same in both.
    pub fn between(old: &str, new: &str) -> Self {
        let same = |a: &mut dyn Iterator<Item = (char, char)>| {
            a.take_while(|(x, y)| x == y)
                .map(|c| c.0.len_utf16())
                .sum::<usize>()
        };
        let all = Self::whole(old, new);
        let at = same(&mut old.chars().zip(new.chars()));
        let most = all.count.min(all.added) - at;
        let end = same(&mut old.chars().rev().zip(new.chars().rev())).min(most);
        Self {
            at,
            count: all.count - at - end,
            added: all.added - at - end,
        }
    }
}

impl Ranges {
    pub fn add(&mut self, ends: (Position, Position)) -> Ends {
        if self.all.len() >= self.most {
            self.all.retain(|r| r.strong_count() > 0);
            self.most = (self.all.len() * 2).max(16);
        }
        let new = Rc::new(Cell::new(ends));
        self.all.push(Rc::downgrade(&new));
        new
    }

    fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn each(&self, f: impl Fn(&mut Position)) {
        for r in self.all.iter().filter_map(Weak::upgrade) {
            let (mut a, mut b) = r.get();
            f(&mut a);
            f(&mut b);
            r.set((a, b));
        }
    }
}

fn place(d: &Document, n: NodeId) -> Option<Position> {
    let node = d.parent(n)?;
    Some(Position {
        node,
        offset: d.children(node).position(|x| x == n)?,
    })
}

impl State {
    /// Before a node goes away.
    pub fn ranges_leave(&self, node: NodeId) {
        let r = &self.editing.ranges;
        if r.is_empty() {
            return;
        }
        let Some(at) = place(&self.doc, node) else {
            return;
        };
        r.each(|p| {
            if edit::holds(&self.doc, node, p.node) {
                *p = at;
            } else if p.node == at.node && p.offset > at.offset {
                p.offset -= 1;
            }
        });
    }

    /// After some get in, from one on.
    pub fn ranges_make_room(&self, first: NodeId, many: usize) {
        let r = &self.editing.ranges;
        if r.is_empty() {
            return;
        }
        if let Some(at) = place(&self.doc, first) {
            r.each(|p| {
                if p.node == at.node && p.offset > at.offset {
                    p.offset += many;
                }
            });
        }
    }

    pub fn ranges_follow_text(&self, n: NodeId, s: Swap) {
        self.editing.ranges.each(|p| {
            if p.node != n || p.offset <= s.at {
            } else if p.offset <= s.at + s.count {
                p.offset = s.at;
            } else {
                p.offset = p.offset - s.count + s.added;
            }
        });
    }

    /// Cuts a text in two, and what was in its second half goes with it.
    pub fn split_text(&mut self, n: NodeId, at: usize) -> Option<NodeId> {
        let NodeData::Text(t) = &self.doc.node(n).data else {
            return None;
        };
        let bytes = utf16_to_byte(t, at);
        let new = self.doc.split_text(n, at)?;
        let near = place(&self.doc, new);
        self.editing.ranges.each(|p| {
            if p.node == n && p.offset > at {
                (p.node, p.offset) = (new, p.offset - at);
            } else if near.is_some_and(|x| x.node == p.node && p.offset >= x.offset) {
                p.offset += 1;
            }
        });
        self.selection_moves(|_, p| {
            if p.node == n && p.offset > bytes {
                *p = TextPosition {
                    node: new,
                    offset: p.offset - bytes,
                };
            } else if near.is_some_and(|x| x.node == p.node && p.offset >= x.offset) {
                p.offset += 1;
            }
        });
        Some(new)
    }

    /// Joins the texts that follow each other below a node.
    pub fn normalize(&mut self, n: NodeId) {
        let d = &self.doc;
        self.editing.ranges.each(|p| {
            if !edit::holds(d, n, p.node) || p.node == n && d.first_child(n).is_none() {
                return;
            }
            let text = |n: NodeId| match &d.node(n).data {
                NodeData::Text(t) => Some(t.encode_utf16().count()),
                _ => None,
            };
            // Between two texts that are going to be one, it is inside of it.
            if text(p.node).is_none() {
                let mut all = d.children(p.node).skip(p.offset.saturating_sub(1));
                let (before, after) = (all.next(), all.next());
                let both = before.and_then(text).zip(after.and_then(text));
                match (p.offset, before, both) {
                    (1.., Some(b), Some((long, _))) => (p.node, p.offset) = (b, long),
                    _ => {
                        // How many are left before it.
                        let mut left = 0;
                        let mut was = false;
                        for c in d.children(p.node).take(p.offset) {
                            let long = text(c);
                            left += usize::from(long != Some(0) && !(was && long.is_some()));
                            was = long.is_some_and(|l| l > 0 || was);
                        }
                        p.offset = left;
                        return;
                    }
                }
            }
            while let Some(b) = d.previous_sibling(p.node)
                && let Some(long) = text(b)
            {
                (p.node, p.offset) = (b, p.offset + long);
            }
            // The first ones that have nothing are not the one that stays.
            while text(p.node) == Some(0)
                && let Some(b) = d.next_sibling(p.node)
                && text(b).is_some()
            {
                p.node = b;
            }
        });
        self.doc.normalize(n);
    }
}
