//! Finding elements by `id` without walking the tree.
//!
//! The index only suggests: each candidate is checked when asked for, so moving nodes about costs nothing here. Whoever
//! changes attributes does it through `data_mut`, which notes the element; it is read again at the next search.
use crate::{Document, NodeId};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Default, Debug)]
pub(crate) struct Ids(Mutex<Table>);

#[derive(Clone, Default, Debug)]
struct Table {
    known: HashMap<String, Candidates>,
    touched: Vec<NodeId>,
    /// Too much was touched to keep a list: read everything again.
    all: bool,
}

#[derive(Clone, Default, Debug)]
struct Candidates {
    nodes: HashSet<NodeId>,
    /// The last answer, and the version of the document it holds for.
    answer: Option<(u64, Option<NodeId>)>,
}

impl Clone for Ids {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.lock().clone()))
    }
}

impl Ids {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn touch(&mut self, id: NodeId, nodes: usize) {
        let t = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        if t.all || t.touched.last() == Some(&id) {
            return;
        }
        if t.touched.len() > nodes {
            t.touched = vec![];
            t.all = true;
        } else {
            t.touched.push(id);
        }
    }

    /// After freeing nodes, so that the table does not remember them.
    pub(crate) fn forget(&mut self) {
        let t = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        *t = Table {
            all: true,
            ..Table::default()
        };
    }
}

impl Document {
    /// The first element of the document with that `id` (`getElementById`).
    pub fn by_id(&self, id: &str) -> Option<NodeId> {
        if id.is_empty() {
            return None;
        }
        let mut table = self.ids.lock();
        let t = &mut *table;
        if std::mem::take(&mut t.all) {
            t.known.clear();
            t.touched = self.living().collect();
        }
        for n in t.touched.drain(..) {
            if let Some(value) = self.element(n).and_then(|e| e.attribute("id")) {
                let c = match t.known.get_mut(value) {
                    Some(c) => c,
                    None => t.known.entry(value.to_owned()).or_default(),
                };
                if c.nodes.insert(n) {
                    c.answer = None;
                }
            }
        }
        let c = t.known.get_mut(id)?;
        if let Some((version, answer)) = c.answer
            && version == self.version()
        {
            return answer;
        }
        c.nodes
            .retain(|n| self.element(*n).and_then(|e| e.attribute("id")) == Some(id));
        let mut in_document = c
            .nodes
            .iter()
            .copied()
            .filter(|n| self.tree_root(*n) == self.root());
        let answer = match (in_document.next(), in_document.next()) {
            // Many with the same id: one walk is cheaper than comparing them in pairs.
            (Some(_), Some(_)) if c.nodes.len() > 16 => self
                .subtree(self.root())
                .find(|n| self.element(*n).and_then(|e| e.attribute("id")) == Some(id)),
            (Some(a), Some(b)) => [a, b]
                .into_iter()
                .chain(in_document)
                .min_by(|a, b| self.compare(*a, *b).unwrap_or(Ordering::Equal)),
            (one, _) => one,
        };
        c.answer = Some((self.version(), answer));
        answer
    }
}
