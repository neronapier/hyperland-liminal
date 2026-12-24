//! Freeing the nodes nobody can reach.
use crate::{Document, Node, NodeData, NodeId};
use std::num::NonZeroU32;

impl Document {
    pub(crate) fn living(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes.iter().zip(1u32..).filter_map(|(n, place)| {
            n.alive.then_some(NodeId {
                place: NonZeroU32::new(place)?,
                generation: n.generation,
            })
        })
    }

    /// Whether enough was made or taken out since the last `collect` for another to be worth its time.
    pub fn wants_collect(&self) -> bool {
        self.loose > 10_000.max(self.len() / 2)
    }

    /// Frees every node that cannot be reached from the document or from `held`: the nodes that script, the parser
    /// (`Parser::held`) or whoever else still has. Holding one node keeps its whole tree, since the others can be
    /// reached from it. Returns how many were freed. Linear in the size of the arena; meant for idle moments.
    pub fn collect(&mut self, held: impl IntoIterator<Item = NodeId>) -> usize {
        let mut seen = vec![false; self.nodes.len()];
        let mut pending = vec![self.root()];
        pending.extend(held);
        while let Some(id) = pending.pop() {
            if !self.is_alive(id) || seen[id.index()] {
                continue;
            }
            let top = self.tree_root(id);
            pending.extend(self.host(top));
            for n in self.subtree(top) {
                seen[n.index()] = true;
                pending.extend(self.element(n).and_then(|e| e.template));
                pending.extend(self.shadow(n).map(|s| s.root));
                pending.extend(self.forms.get(&n));
            }
        }
        let mut freed = 0;
        for (place, _) in (1u32..).zip(&seen).filter(|(_, seen)| !**seen) {
            freed += usize::from(self.free_place(place));
        }
        self.after_free(freed);
        freed
    }

    /// Frees a loose node and all that hangs from it right away, for whoever knows that nobody else has it. Ids kept by
    /// others become dead, never wrong. Does nothing to what is still in a tree.
    pub fn release(&mut self, id: NodeId) -> usize {
        if id == self.root() || !self.is_alive(id) || self.parent(id).is_some() {
            return 0;
        }
        let (mut freed, mut pending) = (0, vec![id]);
        while let Some(top) = pending.pop() {
            let nodes: Vec<_> = self.subtree(top).filter(|n| self.is_alive(*n)).collect();
            for n in nodes {
                pending.extend(self.element(n).and_then(|e| e.template));
                pending.extend(self.shadow(n).map(|s| s.root));
                freed += usize::from(self.free_place(n.place.get()));
            }
        }
        // The index of ids drops the dead by itself when they turn up.
        self.hosts.retain(|n, _| self.nodes[n.index()].alive);
        self.shadows.retain(|n, _| self.nodes[n.index()].alive);
        self.forms.retain(|n, _| self.nodes[n.index()].alive);
        freed
    }

    fn free_place(&mut self, place: u32) -> bool {
        let slot = &mut self.nodes[place as usize - 1];
        if !slot.alive {
            return false;
        }
        let generation = slot.generation.wrapping_add(1);
        *slot = Node {
            alive: false,
            ..Node::new(NodeData::Fragment, generation)
        };
        // After four thousand million lives a place is retired, so that no id is ever repeated.
        if generation != 0 {
            self.free.push(place);
        }
        true
    }

    fn after_free(&mut self, freed: usize) {
        self.loose = 0;
        if freed == 0 {
            return;
        }
        self.ids.forget();
        let nodes = &self.nodes;
        let alive = |n: &NodeId| {
            let slot = &nodes[n.index()];
            slot.alive && slot.generation == n.generation
        };
        self.hosts.retain(|n, _| alive(n));
        self.shadows.retain(|n, _| alive(n));
        self.forms.retain(|n, _| alive(n));
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    #[test]
    fn frees_only_what_nobody_holds() {
        let mut d = Document::new();
        let page = d.create_element("p");
        d.append(d.root(), page);
        let kept = d.create_element("div");
        let inside = d.create_text("dentro");
        d.append(kept, inside);
        let lost = d.create_element("template");
        let contents = d.template_contents(lost).unwrap();
        assert_eq!(d.len(), 6);
        assert_eq!(d.collect([inside]), 2);
        assert!(d.is_alive(page) && d.is_alive(kept) && d.is_alive(inside));
        assert!(!d.is_alive(lost) && !d.is_alive(contents));

        let new = d.create_text("otro");
        assert!(new != lost && new != contents);
        assert!([lost.index(), contents.index()].contains(&new.index()));
        assert_eq!(d.node(lost).data, NodeData::Fragment);
        *d.data_mut(lost) = NodeData::Text("perdido".into());
        assert_eq!(d.node(lost).data, NodeData::Fragment);
        assert!(!d.append(page, lost) && !d.append(lost, new));
        d.detach(lost);
        assert_eq!(d.text(new), "otro");
    }

    #[test]
    fn holding_shadow_contents_keeps_the_host() {
        let mut d = Document::new();
        let host = d.create_element("div");
        let root = d.attach_shadow(host, ShadowMode::Open).unwrap().root;
        let inner = d.create_element("b");
        d.append(root, inner);
        assert_eq!(d.collect([inner]), 0);
        assert_eq!(d.host(root), Some(host));
        assert_eq!(d.collect([]), 3);
        assert_eq!(d.host(root), None);
    }

    #[test]
    fn release_is_immediate_and_leaves_the_tree_alone() {
        let mut d = Document::new();
        let (a, b) = (d.create_element("a"), d.create_element("b"));
        d.append(d.root(), a);
        d.append(a, b);
        assert_eq!((d.release(a), d.release(b), d.release(d.root())), (0, 0, 0));
        d.detach(a);
        assert_eq!(d.release(a), 2);
        assert_eq!((d.is_alive(b), d.len()), (false, 1));
    }

    #[test]
    fn long_pages_do_not_grow() {
        let mut d = Document::new();
        for _ in 0..200_000 {
            let n = d.create_text("x");
            d.append(d.root(), n);
            d.detach(n);
            if d.wants_collect() {
                d.collect([]);
            }
        }
        assert!(d.nodes.len() < 20_000, "{}", d.nodes.len());
    }
}
