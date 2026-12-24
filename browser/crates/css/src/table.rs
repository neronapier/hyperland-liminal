//! Something for some nodes of a document. A node costs four bytes, and only those that have it cost the rest.
use lb_dom::NodeId;

pub(crate) trait OfNode {
    fn node(&self) -> NodeId;
}

/// Places in the document are used again, so each thing says of which node it is.
pub(crate) struct Table<T> {
    /// By place in the document: where it is in `items`, from one on.
    slots: Vec<u32>,
    items: Vec<Option<T>>,
    free: Vec<u32>,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            slots: vec![],
            items: vec![],
            free: vec![],
        }
    }
}

/// Doubling the space of a large page would leave too much empty.
fn make_room<T>(v: &mut Vec<T>) {
    if v.len() == v.capacity() {
        v.reserve_exact(v.len() / 8 + 64);
    }
}

impl<T: OfNode> Table<T> {
    /// Beyond the last place that has something.
    pub fn places(&self) -> usize {
        self.slots.len()
    }
    pub fn len(&self) -> usize {
        self.items.len() - self.free.len()
    }
    pub fn reserve(&mut self, places: usize) {
        self.slots
            .reserve_exact(places.saturating_sub(self.slots.len()));
    }

    fn slot(&self, place: usize) -> Option<usize> {
        (*self.slots.get(place)? as usize).checked_sub(1)
    }
    pub fn get(&self, id: NodeId) -> Option<&T> {
        let item = self.items[self.slot(id.index())?].as_ref();
        item.filter(|i| i.node() == id)
    }
    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut T> {
        let slot = self.slot(id.index())?;
        self.items[slot].as_mut().filter(|i| i.node() == id)
    }
    /// What there is in the place of `id`, even if it is of a node that was there before. `put` or `remove` have to
    /// come after it.
    pub fn take(&mut self, id: NodeId) -> Option<T> {
        let slot = self.slot(id.index())?;
        self.items[slot].take()
    }
    pub fn put(&mut self, item: T) {
        let place = item.node().index();
        if let Some(slot) = self.slot(place) {
            self.items[slot] = Some(item);
            return;
        }
        while self.slots.len() <= place {
            make_room(&mut self.slots);
            let more = (place + 1 - self.slots.len()).min(self.slots.capacity() - self.slots.len());
            self.slots.resize(self.slots.len() + more, 0);
        }
        if let Some(slot) = self.free.pop() {
            self.items[slot as usize] = Some(item);
            self.slots[place] = slot + 1;
        } else {
            make_room(&mut self.items);
            self.items.push(Some(item));
            self.slots[place] = self.items.len() as u32;
        }
    }
    pub fn remove(&mut self, id: NodeId) {
        if let Some(slot) = self.slot(id.index())
            && self.items[slot].as_ref().is_none_or(|i| i.node() == id)
        {
            self.items[slot] = None;
            self.slots[id.index()] = 0;
            self.free.push(slot as u32);
        }
    }
    /// What it is of cannot be changed.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.items.iter_mut().flatten()
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter().flatten()
    }
}

/// Lists of numbers, one after another.
#[derive(Default)]
pub(crate) struct Words {
    all: Vec<u32>,
    lost: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Piece {
    at: u32,
    len: u32,
}

impl Words {
    pub fn get(&self, p: Piece) -> &[u32] {
        &self.all[p.at as usize..][..p.len as usize]
    }
    pub fn add(&mut self, words: &[u32]) -> Piece {
        let free = self.all.capacity() - self.all.len();
        if free < words.len() {
            self.all
                .reserve_exact(self.all.len() / 8 + 1000 + words.len());
        }
        let at = self.all.len() as u32;
        self.all.extend_from_slice(words);
        Piece {
            at,
            len: words.len() as u32,
        }
    }
    pub fn forget(&mut self, p: Piece) {
        self.lost += p.len as usize;
    }
    /// Closes the holes when they are half of it all. `pieces` are all those that are still of use.
    pub fn tidy<'a>(&mut self, pieces: impl Iterator<Item = &'a mut Piece>) {
        if self.lost < 10_000 || self.lost < self.all.len() / 2 {
            return;
        }
        let old = std::mem::take(self);
        self.all
            .reserve_exact(old.all.len() - old.lost.min(old.all.len()));
        for p in pieces {
            *p = self.add(old.get(*p));
        }
    }
}
