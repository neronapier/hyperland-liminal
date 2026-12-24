//! Content in columns (css-multicol). It is laid out as a single column, and then cut where nothing is split in two.
use crate::{
    Size,
    block::{Block, layout as block},
    flow::{
        BOTTOM, Finished, Flow, LEFT, Out, Pending, RIGHT, Space, Strut, TOP, across, down, is_rtl,
        moved, scrolls,
    },
    fragment::{Body, FragId, Fragment},
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::style::{self, Break, BreakInside, ColumnFill, ColumnSpan};
use lb_gfx::{Point, Rect};
use std::collections::HashMap;

/// A page cannot ask for more pieces than these.
const MOST: usize = 2000;

pub fn gap(e: &Flow, id: BoxId, base: f32) -> f32 {
    let s = e.style(id);
    s.flex
        .column_gap
        .as_ref()
        .map_or(s.font.size, |g| g.resolve(base))
}

/// How many, and how wide each one is.
fn how_many(e: &Flow, id: BoxId, inner: f32, gap: f32) -> (usize, f32) {
    let c = &e.style(id).layout.columns;
    let most = c.count.map(|n| (n.max(1) as usize).min(MOST));
    let n = match &c.width {
        Some(w) => {
            let w = w.resolve(0.0).max(1.0);
            let fit = (((inner + gap) / (w + gap)) as usize).clamp(1, MOST);
            most.map_or(fit, |m| m.min(fit))
        }
        None => most.unwrap_or(1),
    };
    let width = (inner - gap * (n - 1) as f32) / n as f32;
    (n, width.max(0.0))
}

/// A fragment of the long column, in its coordinates.
struct Node {
    frag: FragId,
    parent: usize,
    x: f32,
    top: f32,
    bottom: f32,
    /// Goes whole to a column.
    whole: bool,
    /// Where what starts with it starts, and where what ends with it ends.
    lead: f32,
    tail: f32,
    /// Which pieces it is in.
    pieces: (usize, usize),
}

/// From the first point of the long column that is in a piece to its end.
type Piece = (f32, f32);

fn breaks(b: Break) -> bool {
    matches!(b, Break::Column | Break::Always | Break::All)
}

struct Long {
    nodes: Vec<Node>,
    /// The whole ones by their top: top, bottom, lead and tail; and the lowest bottom up to each one.
    solid: Vec<(f32, f32, f32, f32)>,
    lowest: Vec<f32>,
    /// Tops of everything, in order: where a piece can start after a margin.
    tops: Vec<(f32, f32)>,
    forced: Vec<f32>,
    end: f32,
}

impl Long {
    fn new(e: &Flow, root: FragId, content: f32) -> Self {
        let mut nodes: Vec<Node> = vec![];
        let mut forced = vec![];
        // The parent of the first ones is itself, so that nobody has to ask.
        let mut stack: Vec<(FragId, usize, Point, bool, bool)> = vec![];
        let add = |f: &Fragment,
                   parent: usize,
                   at: Point,
                   stack: &mut Vec<(FragId, usize, Point, bool, bool)>| {
            let n = f.children.len();
            for (i, (g, p)) in f.children.iter().enumerate().rev() {
                let p = Point {
                    x: at.x + p.x,
                    y: at.y + p.y,
                };
                stack.push((*g, parent, p, i == 0, i + 1 == n));
            }
        };
        add(&e.frag(root), usize::MAX, Point::default(), &mut stack);
        let mut after = false;
        while let Some((id, parent, at, first, last)) = stack.pop() {
            let f = e.frag(id);
            let b = e.get(f.id);
            let l = &b.style.layout;
            let splits = matches!(f.body, Body::Box)
                && b.kind == Kind::Block
                && b.is_in_flow()
                && !scrolls(b)
                && !l.contain.size
                && l.columns.count.is_none()
                && l.columns.width.is_none()
                && !matches!(
                    l.break_inside,
                    BreakInside::Avoid | BreakInside::AvoidColumn
                );
            let (top, bottom) = (at.y, at.y + f.size.height);
            let up = nodes.get(parent);
            let lead = up.filter(|_| first).map_or(top, |p| p.lead.min(top));
            let tail = up.filter(|_| last).map_or(bottom, |p| p.tail.max(bottom));
            if matches!(f.body, Body::Box) && b.is_in_flow() {
                if after || breaks(l.break_before) {
                    forced.push(lead);
                }
                after = breaks(l.break_after);
            }
            nodes.push(Node {
                frag: id,
                parent,
                x: at.x,
                top,
                bottom,
                whole: !splits,
                lead,
                tail,
                pieces: (0, 0),
            });
            if splits {
                add(&f, nodes.len() - 1, at, &mut stack);
            }
        }
        let mut solid: Vec<_> = nodes
            .iter()
            .filter(|n| n.whole)
            .map(|n| (n.top, n.bottom, n.lead, n.tail))
            .collect();
        solid.extend(orphans(e, &nodes));
        solid.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut low = f32::MIN;
        let lowest = solid
            .iter()
            .map(|s| {
                low = low.max(s.1);
                low
            })
            .collect();
        // Only what is seen by itself: a box with others inside starts with its first one.
        let mut parents = vec![false; nodes.len()];
        for n in &nodes {
            if let Some(p) = parents.get_mut(n.parent) {
                *p = true;
            }
        }
        let mut tops: Vec<(f32, f32)> = nodes
            .iter()
            .zip(&parents)
            .filter(|(n, has)| !**has && (n.bottom > n.top || n.whole))
            .map(|(n, _)| (n.lead, n.bottom))
            .collect();
        tops.sort_by(|a, b| a.0.total_cmp(&b.0));
        forced.sort_by(f32::total_cmp);
        let end = nodes.iter().map(|n| n.bottom).fold(content, f32::max);
        Self {
            nodes,
            solid,
            lowest,
            tops,
            forced,
            end,
        }
    }

    /// The highest place up to `y` where nothing whole is cut.
    fn above(&self, mut y: f32) -> f32 {
        loop {
            let mut n = self.solid.partition_point(|s| s.0 < y - 0.01);
            let mut to = y;
            while n > 0 && self.lowest[n - 1] > y + 0.01 {
                n -= 1;
                let s = self.solid[n];
                if s.1 > y + 0.01 {
                    to = to.min(s.2).min(s.0);
                }
            }
            if to >= y - 0.01 {
                return y;
            }
            y = to;
        }
    }

    /// Cut in pieces of that height. `None` if there are more than `most`.
    fn pieces(&self, height: f32, most: usize) -> Option<Vec<Piece>> {
        let height = height.max(1.0);
        let mut out: Vec<Piece> = vec![];
        let mut start = 0.0;
        loop {
            if out.len() >= most {
                return None;
            }
            let forced = self
                .forced
                .get(self.forced.partition_point(|f| *f <= start + 0.01))
                .copied();
            let mut limit = start + height;
            let mut by_force = false;
            if let Some(f) = forced
                && f <= limit + 0.01
            {
                (limit, by_force) = (f, true);
            }
            if !by_force && self.end <= limit + 0.01 {
                out.push((start, self.end.max(start)));
                return Some(out);
            }
            let mut y = if by_force { limit } else { self.above(limit) };
            if y <= start + 0.01 {
                // Something taller than the column: it sticks out, and the rest goes to the next one.
                let n = self.solid.partition_point(|s| s.0 <= start + 0.01);
                let tall = self.solid[..n]
                    .iter()
                    .map(|s| s.1)
                    .filter(|b| *b > start + 0.01)
                    .fold(limit, f32::max);
                y = tall.min(self.end);
                if y >= self.end - 0.01 {
                    out.push((start, self.end));
                    return Some(out);
                }
            }
            out.push((start, y));
            // The margins after a cut are not there, but if it was asked for.
            start = y;
            if !by_force {
                let n = self.tops.partition_point(|t| t.0 < y - 0.01);
                let covered = self.tops[..n].iter().rev().take(64).any(|t| t.1 > y + 0.01);
                if let Some(t) = self.tops.get(n)
                    && !covered
                {
                    start = t.0.max(y);
                }
            }
        }
    }

    /// The least height with which it fits in that many columns.
    fn balanced(&self, n: usize) -> f32 {
        let tallest = self
            .solid
            .iter()
            .map(|s| s.1 - s.0)
            .fold(1.0, f32::max)
            .min(self.end.max(1.0));
        let (mut low, mut high) = (
            (self.end / n as f32).max(tallest).floor(),
            self.end.ceil().max(1.0),
        );
        let n = n.max(self.forced.len() + 1).min(MOST);
        while high - low > 0.5 {
            let mid = ((low + high) / 2.0).floor().max(low);
            if self.pieces(mid, n).is_some() {
                high = mid;
            } else {
                low = mid + 1.0;
            }
        }
        // As tall as what ends up in them.
        match self.pieces(high, n) {
            Some(p) => p.iter().map(|p| self.used(*p)).fold(0.0, f32::max),
            None => high,
        }
    }

    /// Without the margins that remain at the end of a piece.
    fn used(&self, p: Piece) -> f32 {
        if p.1 >= self.end {
            return p.1 - p.0;
        }
        let n = self.tops.partition_point(|t| t.0 < p.1 - 0.01);
        let from = self.tops.partition_point(|t| t.0 < p.0 - 0.01);
        let low = self.tops[from.min(n)..n]
            .iter()
            .map(|t| t.1.min(p.1))
            .fold(p.0, f32::max);
        let crossing = self.tops[..from]
            .iter()
            .map(|t| t.1.min(p.1))
            .fold(p.0, f32::max);
        low.max(crossing) - p.0
    }
}

/// The lines that cannot be left alone at one side of a cut, as one single thing.
fn orphans(e: &Flow, nodes: &[Node]) -> Vec<(f32, f32, f32, f32)> {
    let mut lines: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        if matches!(e.frag(n.frag).body, Body::Line) {
            lines.entry(n.parent).or_default().push(i);
        }
    }
    let mut out = vec![];
    for (p, list) in lines {
        let id = match nodes.get(p) {
            Some(p) => e.frag(p.frag).id,
            None => e.frag(nodes[list[0]].frag).id,
        };
        let t = &e.style(id).text;
        let n = list.len();
        let mut join = |a: usize, b: usize| {
            if b > a + 1 {
                let (a, b) = (&nodes[list[a]], &nodes[list[b - 1]]);
                out.push((a.top, b.bottom, a.lead, b.tail));
            }
        };
        let (first, last) = (t.orphans.max(1) as usize, t.widows.max(1) as usize);
        join(0, first.min(n));
        join(n - last.min(n), n);
    }
    out
}

struct Cut {
    children: Vec<(FragId, Point)>,
    pending: Vec<Pending>,
    /// How many columns have something.
    used: usize,
    height: f32,
}

/// `x` gives the left side of each column.
fn cut(
    e: &Flow,
    mut long: Long,
    pieces: &[Piece],
    height: f32,
    x: &dyn Fn(usize) -> f32,
    pending: Vec<Pending>,
) -> Cut {
    let which = |y: f32| {
        pieces
            .partition_point(|p| p.0 <= y + 0.01)
            .saturating_sub(1)
    };
    for n in &mut long.nodes {
        let from = which(n.top);
        n.pieces = if n.whole {
            (from, from)
        } else {
            (from, which((n.bottom - 0.02).max(n.top)))
        };
    }
    // What is inside of something is also in it.
    for i in (0..long.nodes.len()).rev() {
        let (p, (a, b)) = (long.nodes[i].parent, long.nodes[i].pieces);
        if let Some(p) = long.nodes.get_mut(p) {
            p.pieces = (p.pieces.0.min(a), p.pieces.1.max(b));
        }
    }
    let top_in = |n: &Node, k: usize| {
        if n.whole {
            n.top
        } else {
            n.top.max(pieces[k].0)
        }
    };
    let mut out = Cut {
        children: vec![],
        pending: vec![],
        used: pieces.len(),
        height: 0.0,
    };
    let mut made: Vec<Vec<FragId>> = Vec::with_capacity(long.nodes.len());
    for n in &long.nodes {
        let (a, b) = n.pieces;
        let mut mine = vec![];
        for k in a..=b {
            let id = if a == b {
                if !n.whole {
                    // Its children are placed again.
                    e.change(n.frag, |f| f.children.clear());
                }
                n.frag
            } else {
                let mut f = {
                    let f = e.frag(n.frag);
                    let y = top_in(n, k);
                    let size = Size {
                        width: f.size.width,
                        // What goes on in the next one reaches the end of this one.
                        height: if k < b {
                            pieces[k].1.max(pieces[k].0 + height) - y
                        } else {
                            n.bottom.min(pieces[k].1) - y
                        }
                        .max(0.0),
                    };
                    let mut new = Fragment::new(f.id, Body::Box, size);
                    (new.border, new.padding) = (f.border, f.padding);
                    new
                };
                if k > a {
                    (f.border[TOP], f.padding[TOP]) = (0.0, 0.0);
                }
                if k < b {
                    (f.border[BOTTOM], f.padding[BOTTOM]) = (0.0, 0.0);
                }
                e.add(f)
            };
            mine.push(id);
            let y = top_in(n, k);
            match long.nodes.get(n.parent) {
                Some(p) => {
                    let at = Point {
                        x: n.x - p.x,
                        y: y - top_in(p, k),
                    };
                    let up = made[n.parent][k - p.pieces.0];
                    e.change(up, |f| f.children.push((id, at)));
                }
                None => {
                    let at = Point {
                        x: x(k) + n.x,
                        y: y - pieces[k].0,
                    };
                    out.children.push((id, at));
                }
            }
        }
        made.push(mine);
    }
    for p in pieces {
        out.height = out.height.max(long.used(*p));
    }
    for p in pending {
        let k = which(p.at.y);
        out.pending.push(Pending {
            at: Point {
                x: p.at.x + x(k),
                y: p.at.y - pieces[k].0,
            },
            ..p
        });
    }
    out
}

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space, width: f32) -> Out {
    let b = e.get(id);
    let s = &*b.style;
    let f = e.frame(id, space.base);
    let i = f.inner();
    let inner = (width - across(&i)).max(0.0);
    let gap = gap(e, id, inner);
    let (n, w) = how_many(e, id, inner, gap);
    let rtl = is_rtl(s);
    let known = e
        .height(id, space, f, None)
        .map(|h| (h - down(&i)).max(0.0));
    // The most that it can have, also when it depends on the content.
    let most = known.or_else(|| {
        let h = e.height(id, space, f, Some(1e7))?;
        (h < 1e7).then(|| (h - down(&i)).max(0.0))
    });
    let spans = |k: &BoxId| {
        let b = e.get(*k);
        b.is_in_flow() && b.style.layout.columns.span == ColumnSpan::All
    };
    let mut children: Vec<(FragId, Point)> = vec![];
    let mut pending: Vec<Pending> = vec![];
    let mut rules: Vec<Rect> = vec![];
    let mut baselines = (None, None);
    let mut y = 0.0f32;
    let mut strut = Strut::default();
    let mut at = 0;
    let total = b.children.len();
    let mut first = true;
    while at < total || first {
        first = false;
        let end = b.children[at..]
            .iter()
            .position(spans)
            .map_or(total, |n| at + n);
        if end > at || (at == 0 && b.inline.is_some()) {
            y += strut.sum();
            strut = Strut::default();
            let part = Block {
                id,
                space: Space::new(w, known),
                width: w,
                floats: Default::default(),
                clamp: None,
                at: Point::default(),
                root: true,
                part: Some(at..end),
            };
            let out = c.call(block(e, c.clone(), part)).await;
            let long = Long::new(e, out.frag, out.size.height);
            let left = most.map(|m| (m - y).max(1.0));
            let fills = s.layout.columns.fill == ColumnFill::Auto && end == total;
            let height = match left {
                Some(l) if fills => l,
                Some(l) => long.balanced(n).min(l),
                None => long.balanced(n),
            };
            let pieces = long
                .pieces(height, MOST)
                .unwrap_or_else(|| vec![(0.0, long.end)]);
            let x = |k: usize| {
                let x = k as f32 * (w + gap);
                i[LEFT] + if rtl { inner - w - x } else { x }
            };
            let first_end = pieces[0].1;
            let done = cut(e, long, &pieces, height, &x, out.pending);
            let by = Point {
                x: 0.0,
                y: i[TOP] + y,
            };
            let place = |p: Point| Point {
                x: p.x,
                y: p.y + by.y,
            };
            children.extend(done.children.into_iter().map(|(f, p)| (f, place(p))));
            pending.extend(done.pending.into_iter().map(|p| moved(p, by)));
            if let Some(b) = out.first_baseline.filter(|b| *b <= first_end + 0.01) {
                baselines.0.get_or_insert(b + by.y);
                baselines.1 = Some(b + by.y);
            }
            let tall = if fills {
                left.filter(|_| known.is_some()).unwrap_or(done.height)
            } else {
                done.height
            };
            let line = &s.layout.columns;
            let thick = line.rule_width.0.resolve(0.0);
            if thick > 0.0
                && !matches!(
                    line.rule_style,
                    style::BorderStyle::None | style::BorderStyle::Hidden
                )
            {
                for k in 1..done.used {
                    let side = if rtl { x(k) + w } else { x(k) - gap };
                    rules.push(Rect::new(side + (gap - thick) / 2.0, by.y, thick, tall));
                }
            }
            y += tall;
        }
        if let Some(k) = b.children.get(end) {
            let m = e.frame(*k, inner).margin;
            strut = strut.and(Strut::of(m[TOP]));
            y += strut.sum();
            let sp = Space::new(inner, known);
            let cf = e.frame(*k, inner);
            let own = c.call(e.width(c.clone(), *k, sp, cf)).await;
            let free = inner - own - m[LEFT] - m[RIGHT];
            let l = &e.style(*k).layout.margin;
            let dx = match (l.left.is_auto(), l.right.is_auto()) {
                (true, true) => free.max(0.0) / 2.0,
                (true, false) => free.max(0.0),
                _ if rtl => free,
                _ => 0.0,
            };
            let o = c.call(e.layout(c.clone(), *k, sp.with_width(own))).await;
            let p = Point {
                x: i[LEFT] + m[LEFT] + dx,
                y: i[TOP] + y,
            };
            children.push((o.frag, p));
            pending.extend(o.pending.into_iter().map(|q| moved(q, p)));
            if let Some(b) = o.first_baseline {
                baselines.0.get_or_insert(b + p.y);
            }
            if let Some(b) = o.last_baseline {
                baselines.1 = Some(b + p.y);
            }
            y += o.size.height;
            strut = Strut::of(m[BOTTOM]);
        }
        at = end + 1;
    }
    y += strut.sum();
    let natural = y.max(0.0) + down(&i);
    let height = e.height(id, space, f, Some(natural)).unwrap_or(natural);
    e.memo(id, |m| m.rules = rules);
    let size = Size { width, height };
    let (frag, pending) = c
        .call(e.finish(
            c.clone(),
            Finished {
                id,
                size,
                frame: f,
                children,
                pending,
            },
        ))
        .await;
    Out {
        frag,
        size,
        first_baseline: baselines.0,
        last_baseline: baselines.1,
        end: Strut::default(),
        pending,
    }
}
