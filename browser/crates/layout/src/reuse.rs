//! What a layout leaves for the next one. When a script changes an element, the boxes that are the same as before keep
//! their fragments, their sizes and their letters: only what is around the change is laid out again.
use crate::{
    flow::{Edges, Flow, MinMax, Out, Pending, SpaceKey, Strut},
    fragment::{Body, FragId, Fragment},
    inline::{Inline, Item},
    tree::{BoxId, Kind, LayoutBox, Replaced, Tree, holds_absolute, holds_fixed},
};
use lb_css::{
    Damage,
    style::{LengthOrAuto, MaxSize, Position, Size},
};
use lb_gfx::{Point, Rect};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

const NONE: u32 = u32::MAX;

/// What has been found out of a box, that only depends on it and on what is inside.
#[derive(Default)]
pub struct Memo {
    pub sizes: Option<MinMax>,
    /// The margins above it, for one width of its container.
    pub strut: Option<(u32, Strut, bool)>,
    pub done: Vec<(SpaceKey, Out)>,
    pub blocks: Vec<BlockMemo>,
    /// Half of the lines around it, in a table with `border-collapse`.
    pub collapsed: Option<Edges>,
    /// Lines between columns.
    pub rules: Vec<Rect>,
    /// What it takes from the document or from the page, and is not in its style.
    mark: u64,
}

/// A block that shares its floats with what surrounds it.
pub struct BlockMemo {
    pub key: SpaceKey,
    pub width: f32,
    pub floats: FloatsMemo,
    pub out: Out,
}

/// The floats that a block saw and those it put, from its corner.
pub struct FloatsMemo {
    /// Nothing above this mattered.
    pub asked: f32,
    pub seen: Vec<(Rect, bool)>,
    pub seen_top: Option<f32>,
    pub added: Vec<(Rect, bool)>,
    pub top: f32,
}

#[derive(Default)]
pub struct Kept {
    pub frags: Vec<Fragment>,
    pub memos: Vec<Memo>,
    fonts: u64,
    /// How many fragments there were the last time that they were sorted out.
    base: usize,
}

/// How a box depends on what is outside.
pub const TALL: u8 = 1;
/// It is cut in columns: its fragments are not whole.
pub const SPLIT: u8 = 2;

/// If the height of its container matters to it.
fn needs_height(b: &LayoutBox) -> bool {
    let l = &b.style.layout;
    let size = |s: &Size| match s {
        Size::Length(v) => v.has_percent(),
        Size::Stretch => true,
        _ => false,
    };
    let edge = |s: &LengthOrAuto| matches!(s, LengthOrAuto::Length(v) if v.has_percent());
    size(&l.height)
        || size(&l.min_height)
        || size(&b.style.flex.basis)
        || match &l.max_height {
            MaxSize::Length(v) => v.has_percent(),
            MaxSize::Stretch => true,
            _ => false,
        }
        || l.aspect_ratio.ratio.is_some()
        || (l.position == Position::Relative && (edge(&l.inset.top) || edge(&l.inset.bottom)))
}

/// `TALL` and `SPLIT` of each box.
pub fn traits(tree: &Tree) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(tree.boxes.len());
    for b in &tree.boxes {
        let mut f = u8::from(tree.quirks || needs_height(b));
        if let Some(p) = b.parent {
            let c = &tree.get(p).style.layout.columns;
            if c.count.is_some() || c.width.is_some() {
                f |= SPLIT;
            }
            f |= out[p.index()] & SPLIT;
        }
        out.push(f);
    }
    for (n, b) in tree.boxes.iter().enumerate().rev() {
        if let Some(p) = b.parent {
            out[p.index()] |= out[n] & TALL;
        }
    }
    out
}

/// The children of each box, also the inlines, one after another.
struct Family {
    from: Vec<u32>,
    all: Vec<u32>,
}

impl Family {
    fn new(tree: &Tree) -> Self {
        let n = tree.boxes.len();
        let mut from = vec![0u32; n + 1];
        for p in tree.boxes.iter().filter_map(|b| b.parent) {
            from[p.index() + 1] += 1;
        }
        for i in 0..n {
            from[i + 1] += from[i];
        }
        let mut next = from.clone();
        let mut all = vec![0; from[n] as usize];
        for (i, b) in tree.boxes.iter().enumerate() {
            if let Some(p) = b.parent {
                all[next[p.index()] as usize] = i as u32;
                next[p.index()] += 1;
            }
        }
        Self { from, all }
    }
    fn of(&self, n: u32) -> &[u32] {
        &self.all[self.from[n as usize] as usize..self.from[n as usize + 1] as usize]
    }
}

/// Which box of before each one is, by their elements and by their places. `NONE` if it is new.
fn pair(new: &Tree, old: &Tree) -> Vec<u32> {
    let mut out = vec![NONE; new.boxes.len()];
    if new.boxes.is_empty() || old.boxes.is_empty() {
        return out;
    }
    let (young, elder) = (Family::new(new), Family::new(old));
    let mut taken = vec![false; old.boxes.len()];
    let alike = |a: u32, b: u32| {
        let (a, b) = (&new.boxes[a as usize], &old.boxes[b as usize]);
        a.node == b.node && a.pseudo == b.pseudo && a.kind == b.kind
    };
    out[0] = 0;
    taken[0] = true;
    // The parents are always before.
    for n in 0..new.boxes.len() as u32 {
        let was = out[n as usize];
        let mine = young.of(n);
        let theirs = if was == NONE { &[][..] } else { elder.of(was) };
        let start = mine
            .iter()
            .zip(theirs)
            .take_while(|(a, b)| alike(**a, **b) && !taken[**b as usize])
            .count();
        let end = mine[start..]
            .iter()
            .rev()
            .zip(theirs[start..].iter().rev())
            .take_while(|(a, b)| alike(**a, **b) && !taken[**b as usize])
            .count();
        let mut join = |a: u32, b: u32, taken: &mut [bool]| {
            out[a as usize] = b;
            taken[b as usize] = true;
        };
        for i in 0..start {
            join(mine[i], theirs[i], &mut taken);
        }
        for i in 1..=end {
            join(mine[mine.len() - i], theirs[theirs.len() - i], &mut taken);
        }
        for a in &mine[start..mine.len() - end] {
            let b = &new.boxes[*a as usize];
            if let Some(o) = b.node.and_then(|n| old.of(n))
                && !taken[o.index()]
                && alike(*a, o.0)
            {
                join(*a, o.0, &mut taken);
            }
        }
    }
    out
}

fn same_style(a: &Arc<lb_css::ComputedStyle>, b: &Arc<lb_css::ComputedStyle>) -> bool {
    Arc::ptr_eq(a, b)
        || (a.damage(b) == Damage::Paint
            && holds_absolute(a) == holds_absolute(b)
            && holds_fixed(a) == holds_fixed(b))
}

/// The same letters in the same way, and the same things between them.
fn same_lines(a: &Inline, b: &Inline, was: &dyn Fn(BoxId) -> u32) -> bool {
    a.text == b.text
        && a.has_content == b.has_content
        && a.same_direction(b)
        && a.items.len() == b.items.len()
        && a.items.iter().zip(&b.items).all(|(a, b)| match (a, b) {
            (Item::Text(a), Item::Text(b)) => {
                a.range == b.range
                    && a.parent.map(was) == b.parent.map(|p| p.0)
                    && same_style(&a.style, &b.style)
            }
            (
                Item::Open { id, edge, at },
                Item::Open {
                    id: i,
                    edge: e,
                    at: t,
                },
            )
            | (
                Item::Close { id, edge, at },
                Item::Close {
                    id: i,
                    edge: e,
                    at: t,
                },
            ) => was(*id) == i.0 && edge == e && at == t,
            (Item::Atomic { id, at }, Item::Atomic { id: i, at: t }) => was(*id) == i.0 && at == t,
            (
                Item::Moved { id, float, at },
                Item::Moved {
                    id: i,
                    float: f,
                    at: t,
                },
            ) => was(*id) == i.0 && float == f && at == t,
            (Item::Break { clear, at }, Item::Break { clear: c, at: t }) => clear == c && at == t,
            _ => false,
        })
}

fn mark(e: &Flow, id: BoxId) -> u64 {
    let b = e.get(id);
    let mut h = DefaultHasher::new();
    match b.kind {
        Kind::Replaced(k) => {
            let (w, r, p) = crate::replaced::natural(e, id);
            [w, r, p].map(|v| v.map(f32::to_bits)).hash(&mut h);
            // The image of an element that changes for another one of the same size is not a change here.
            matches!(k, Replaced::Select).hash(&mut h);
        }
        Kind::Cell | Kind::Column | Kind::ColumnGroup => {
            ["colspan", "rowspan", "span"]
                .map(|n| crate::table::number(e, id, n))
                .hash(&mut h);
        }
        _ if b.tag.as_deref() == Some("select") => b
            .node
            .and_then(|n| crate::forms::rows(e.document, n))
            .hash(&mut h),
        _ => return 0,
    }
    h.finish()
}

impl Kept {
    /// Fills `e` with what is still true of `old`, that was laid out with these leftovers.
    pub fn give(mut self, e: &Flow, old: &mut Tree, same_window: bool) {
        let new = e.tree;
        let n = new.boxes.len();
        let mut memos: Vec<Memo> = Vec::with_capacity(n);
        memos.extend((0..n).map(|n| Memo {
            mark: mark(e, BoxId(n as u32)),
            ..Memo::default()
        }));
        if self.fonts != e.fonts.version() || old.quirks != new.quirks {
            *e.memos.borrow_mut() = memos;
            return;
        }
        let from = pair(new, old);
        let was = |id: BoxId| from[id.index()];
        let mut same = vec![false; n];
        for (i, b) in new.boxes.iter().enumerate() {
            let Some(o) = old.boxes.get_mut(from[i] as usize) else {
                continue;
            };
            let lines = match (&b.inline, &mut o.inline) {
                (None, None) => true,
                (Some(a), Some(b)) if same_lines(a, b, &was) => {
                    a.take_units(b);
                    true
                }
                _ => false,
            };
            same[i] = lines
                && b.kind == o.kind
                && b.tag == o.tag
                && b.image == o.image
                && b.node.is_some() == o.node.is_some()
                && self.memos.get(from[i] as usize).map(|m| m.mark) == Some(memos[i].mark)
                && b.marker.map(was) == o.marker.map(|m| m.0)
                && b.children.len() == o.children.len()
                && b.children
                    .iter()
                    .zip(&o.children)
                    .all(|(a, b)| was(*a) == b.0)
                && same_style(&b.style, &o.style);
        }
        let mut count = vec![0u32; n];
        let mut before = vec![0u32; old.boxes.len()];
        for p in old.boxes.iter().filter_map(|b| b.parent) {
            before[p.index()] += 1;
        }
        // From the inside out: a box is only the same if all that it has inside is.
        for i in (0..n).rev() {
            let o = from[i] as usize;
            same[i] &= from[i] != NONE && count[i] == before[o];
            if let Some(p) = new.boxes[i].parent {
                count[p.index()] += 1;
                same[p.index()] &= same[i] && old.boxes[o].parent.map(|p| p.0) == Some(was(p));
            }
        }
        if !same_window {
            // The letters are worth keeping, but anything could depend on the size of the window.
            *e.memos.borrow_mut() = memos;
            return;
        }
        let mut now = vec![NONE; old.boxes.len()];
        for i in (0..n).filter(|i| same[*i]) {
            now[from[i] as usize] = i as u32;
        }
        self.sort_out(&now);
        for (i, m) in memos.iter_mut().enumerate() {
            if same[i] {
                let mark = m.mark;
                *m = std::mem::take(&mut self.memos[from[i] as usize]);
                m.mark = mark;
                if e.traits[i] & SPLIT != 0 {
                    // What is in columns has been cut after it was made.
                    (m.done, m.blocks) = (vec![], vec![]);
                }
                let outs = m.done.iter_mut().map(|d| &mut d.1);
                for o in outs.chain(m.blocks.iter_mut().map(|b| &mut b.out)) {
                    o.pending
                        .iter_mut()
                        .for_each(|p: &mut Pending| p.id = BoxId(now[p.id.index()]));
                }
            }
        }
        *e.memos.borrow_mut() = memos;
        *e.frags.borrow_mut() = self.frags;
        e.base.set(self.base);
    }

    /// Gives the fragments the names that their boxes have now, and throws away those that nobody can ask for when
    /// they are too many.
    fn sort_out(&mut self, now: &[u32]) {
        let to = |id: BoxId| now.get(id.index()).map_or(BoxId(NONE), |n| BoxId(*n));
        for f in &mut self.frags {
            f.id = to(f.id);
            match &mut f.body {
                Body::Text(t) => Arc::make_mut(t).owner = to(t.owner),
                Body::Collapsed(l) => Arc::make_mut(l).iter_mut().for_each(|c| c.2 = to(c.2)),
                _ => {}
            }
        }
        if self.frags.len() <= self.base * 2 + 1000 {
            return;
        }
        let mut place = vec![NONE; self.frags.len()];
        let mut old: Vec<Option<Fragment>> = std::mem::take(&mut self.frags)
            .into_iter()
            .map(Some)
            .collect();
        let mut kept: Vec<Fragment> = vec![];
        for (_, m) in self
            .memos
            .iter_mut()
            .enumerate()
            .filter(|(n, _)| now[*n] != NONE)
        {
            let outs = m.done.iter_mut().map(|d| &mut d.1);
            for o in outs.chain(m.blocks.iter_mut().map(|b| &mut b.out)) {
                let mut next = kept.len();
                let mut take = |f: &mut FragId, kept: &mut Vec<Fragment>| {
                    if let Some(g) = old[f.index()].take() {
                        place[f.index()] = kept.len() as u32;
                        kept.push(g);
                    }
                    *f = FragId(place[f.index()]);
                };
                take(&mut o.frag, &mut kept);
                while next < kept.len() {
                    let mut children = std::mem::take(&mut kept[next].children);
                    children.iter_mut().for_each(|c| take(&mut c.0, &mut kept));
                    kept[next].children = children;
                    next += 1;
                }
            }
        }
        self.base = kept.len();
        self.frags = kept;
    }

    pub fn of(e: Flow) -> Self {
        let frags = e.frags.into_inner();
        Self {
            fonts: e.fonts.version(),
            base: match e.base.get() {
                0 => frags.len(),
                n => n,
            },
            frags,
            memos: e.memos.into_inner(),
        }
    }
}

/// From the corner of the block that asked.
pub fn at_corner(f: &(Rect, bool), at: Point) -> (Rect, bool) {
    (f.0.moved(-at.x, -at.y), f.1)
}
