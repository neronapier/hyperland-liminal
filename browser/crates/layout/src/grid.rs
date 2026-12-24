//! Grids (css-grid): lines with names, placement and the size of the tracks.
use crate::{
    Size,
    block::relative,
    flex::{align_of, clamp_width, distribute},
    flow::{
        BOTTOM, Finished, Flow, LEFT, MinMax, Out, Pending, RIGHT, Space, Strut, TOP, across, down,
        is_rtl, moved, scrolls,
    },
    fragment::FragId,
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::{
    ComputedStyle, Length,
    style::{
        self, Align, AlignOverflow, Alignment, GridLine, GridTemplate, Track as Written,
        TrackBreadth, TrackSize,
    },
};
use lb_gfx::{Point, Rect};
use std::{
    collections::{BTreeMap, HashMap},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

type Atom = Arc<str>;

/// Nothing goes further than this line, in any direction.
const MOST: i32 = 10_000;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Breadth {
    Fixed(f32),
    Fr(f32),
    Auto,
    Min,
    Max,
    Fit(f32),
}

#[derive(Clone, Copy, Debug)]
struct Track {
    min: Breadth,
    max: Breadth,
    base: f32,
    limit: f32,
    /// Of `auto-fit` and without anything: neither it nor its gap take up room.
    folded: bool,
}

impl Track {
    fn new(s: &TrackSize, room: Option<f32>) -> Self {
        let of = |b: &TrackBreadth| match b {
            TrackBreadth::Length(l) if l.has_percent() && room.is_none() => Breadth::Auto,
            TrackBreadth::Length(l) => Breadth::Fixed(l.resolve(room.unwrap_or(0.0)).max(0.0)),
            TrackBreadth::Fr(f) => Breadth::Fr(*f),
            TrackBreadth::Auto => Breadth::Auto,
            TrackBreadth::MinContent => Breadth::Min,
            TrackBreadth::MaxContent => Breadth::Max,
        };
        let (min, max) = match s {
            TrackSize::Breadth(b) => (of(b), of(b)),
            TrackSize::MinMax(a, b) => (of(a), of(b)),
            TrackSize::FitContent(l) if l.has_percent() && room.is_none() => {
                (Breadth::Auto, Breadth::Max)
            }
            TrackSize::FitContent(l) => {
                (Breadth::Auto, Breadth::Fit(l.resolve(room.unwrap_or(0.0))))
            }
        };
        Self {
            // A flexible minimum is an automatic one.
            min: if matches!(min, Breadth::Fr(_)) {
                Breadth::Auto
            } else {
                min
            },
            max,
            base: 0.0,
            limit: 0.0,
            folded: false,
        }
    }
    fn flex(&self) -> Option<f32> {
        match self.max {
            Breadth::Fr(f) => Some(f),
            _ => None,
        }
    }
}

/// The tracks that the style writes, with the names of their lines.
struct Explicit {
    tracks: Vec<TrackSize>,
    names: BTreeMap<Atom, Vec<i32>>,
    /// The ones that are written, without those that the areas give.
    written: BTreeMap<Atom, Vec<i32>>,
    areas: Vec<(Atom, i32, i32)>,
    /// Its tracks are those of the grid that contains it, and there are no more.
    lent: bool,
    /// Those of `auto-fit`.
    fit: std::ops::Range<usize>,
}

/// What a grid lends to a subgrid in one axis.
#[derive(Hash, Default)]
struct Axis {
    count: i32,
    written: BTreeMap<Atom, Vec<i32>>,
    areas: Vec<(Atom, i32, i32)>,
    /// In bits, as all of this is part of a key.
    gap: u32,
    /// Start, from its content, and size of each one. Nothing while they are not known.
    tracks: Vec<(u32, u32)>,
    /// How far the baseline that is shared in each row is from its start, for those that have one.
    above: Vec<Option<u32>>,
}

impl Axis {
    fn gap(&self) -> f32 {
        f32::from_bits(self.gap)
    }
    fn starts(&self) -> Vec<f32> {
        let mut out: Vec<f32> = (self.tracks.iter()).map(|t| f32::from_bits(t.0)).collect();
        let last = self.tracks.last();
        out.push(last.map_or(0.0, |t| f32::from_bits(t.0) + f32::from_bits(t.1)));
        out
    }
    fn size(&self, tracks: &mut [Track]) {
        for (t, l) in tracks.iter_mut().zip(&self.tracks) {
            t.base = f32::from_bits(l.1);
        }
    }
}

#[derive(Hash, Default)]
pub struct Lent {
    columns: Option<Axis>,
    rows: Option<Axis>,
}

impl Lent {
    fn key(&self) -> u64 {
        if self.columns.is_none() && self.rows.is_none() {
            return 0;
        }
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish() | 1
    }
}

/// In which axes an item of a grid takes the tracks of that grid.
fn subgrid(e: &Flow, id: BoxId) -> (bool, bool) {
    let b = e.get(id);
    let s = &b.style;
    let c = &s.layout.contain;
    if b.kind != Kind::Grid || c.layout || c.paint || c.size {
        return (false, false);
    }
    let is = |t: &GridTemplate| matches!(t, GridTemplate::Subgrid(_));
    (is(&s.grid.columns), is(&s.grid.rows))
}

/// How many tracks something takes that does not say it: a subgrid, those between the lines it names.
fn usual_span(e: &Flow, id: BoxId, column: bool) -> i32 {
    let is = subgrid(e, id);
    let g = &e.style(id).grid;
    let (is, t) = if column {
        (is.0, &g.columns)
    } else {
        (is.1, &g.rows)
    };
    let GridTemplate::Subgrid(names) = t else {
        return 1;
    };
    let lines: usize = (names.iter())
        .map(|t| match t {
            Written::AutoRepeat { tracks, .. } => tracks.len(),
            _ => 1,
        })
        .sum();
    if is {
        (lines as i32 - 1).clamp(1, MOST)
    } else {
        1
    }
}

/// Where the tracks of a grid are, once it is known.
#[derive(Clone, Copy)]
struct Placed<'t> {
    at: &'t [f32],
    tracks: &'t [Track],
}

/// Margin, border and padding of a subgrid before and after its content, and how much wider than those outside its
/// gaps are. `room` is what its area measures.
fn around(
    e: &Flow,
    parent: &ComputedStyle,
    i: &Item,
    column: bool,
    width: f32,
    room: Option<f32>,
    gap: f32,
) -> (f32, f32, f32) {
    let f = e.frame(i.id, width);
    let inner = f.inner();
    let side = |n: usize| f.margin[n] + inner[n];
    let (a, b) = match (column, is_rtl(parent)) {
        (true, false) => (side(LEFT), side(RIGHT)),
        (true, true) => (side(RIGHT), side(LEFT)),
        _ => (side(TOP), side(BOTTOM)),
    };
    let s = e.style(i.id);
    let own = if column {
        &s.flex.column_gap
    } else {
        &s.flex.row_gap
    };
    let own = own.as_ref().map_or(gap, |g| {
        g.resolve(room.map_or(0.0, |r| (r - a - b).max(0.0)))
            .max(0.0)
    });
    (a, b, own - gap)
}

/// What the grid with that plan lends to one of its items in one axis.
#[allow(clippy::too_many_arguments)]
fn lend(
    e: &Flow,
    parent: &ComputedStyle,
    p: &Plan,
    i: &Item,
    column: bool,
    width: f32,
    gap: f32,
    placed: Option<Placed>,
) -> Axis {
    let (x, from, n, before) = if column {
        (&p.explicit_columns, i.col, i.cols, p.before.0)
    } else {
        (&p.explicit_rows, i.row, i.rows, p.before.1)
    };
    let turned = column && is_rtl(parent) != is_rtl(e.style(i.id));
    let line = |v: i32| {
        let v = v + before - from;
        if turned { n - v } else { v }
    };
    let mut out = Axis {
        count: n,
        ..Axis::default()
    };
    for (name, at) in &x.written {
        let mut at: Vec<i32> = at
            .iter()
            .map(|v| line(*v))
            .filter(|v| (0..=n).contains(v))
            .collect();
        if !at.is_empty() {
            at.sort_unstable();
            out.written.insert(name.clone(), at);
        }
    }
    for (name, a, b) in &x.areas {
        let (a, b) = (line(*a), line(*b));
        let (a, b) = (a.min(b).max(0), a.max(b).min(n));
        if a < b {
            out.areas.push((name.clone(), a, b));
        }
    }
    let room = placed.map(|t| {
        let last = (from + n - 1) as usize;
        t.at[last] + t.tracks[last].base - t.at[from as usize]
    });
    let (start, end, more) = around(e, parent, i, column, width, room, gap);
    out.gap = (gap + more).to_bits();
    if let (Some(t), Some(room)) = (placed, room) {
        let content = (room - start - end).max(0.0);
        for k in 0..n {
            let j = (from + k) as usize;
            let a = t.at[j] - t.at[from as usize];
            let b = a + t.tracks[j].base;
            let a = if k == 0 { 0.0 } else { a - start + more / 2.0 };
            let b = if k == n - 1 {
                content
            } else {
                b - start - more / 2.0
            };
            let size = (b - a).max(0.0);
            let a = if turned { content - a - size } else { a };
            out.tracks.push((a.to_bits(), size.to_bits()));
        }
        if turned {
            out.tracks.reverse();
        }
    }
    out
}

/// An item that aligns by its baseline, in a subgrid too: how far it is from the start of its row.
struct Base {
    row: i32,
    up: f32,
    /// What it asks for, in the list. It grows with how far down its row makes it go.
    wish: usize,
    least: bool,
}

/// The highest above the baseline of each row, once what goes down with it is asked for.
fn share(asks: &mut [Wish], bases: &[Base]) -> HashMap<i32, f32> {
    let mut above: HashMap<i32, f32> = HashMap::new();
    for b in bases {
        let v = above.entry(b.row).or_default();
        *v = v.max(b.up);
    }
    for b in bases {
        let more = above[&b.row] - b.up;
        let w = &mut asks[b.wish];
        w.min += more;
        w.max += more;
        if b.least {
            w.least += more;
        }
    }
    above
}

/// What the items of a subgrid ask of the tracks of the grid outside.
fn lift(
    inner: Vec<Wish>,
    from: i32,
    n: i32,
    (start, end, more): (f32, f32, f32),
    turned: bool,
    out: &mut Vec<Wish>,
) {
    let (from, n) = (from as usize, n as usize);
    // Without anything at its edges, its own border still needs its place.
    let edge = |at: usize, v: f32| Wish {
        from: at,
        to: at + 1,
        least: v,
        min: v,
        max: v,
    };
    if n == 1 {
        out.push(edge(from, start + end));
    } else {
        out.push(edge(from, start));
        out.push(edge(from + n - 1, end));
    }
    for mut w in inner {
        if turned {
            (w.from, w.to) = (n - w.to, n - w.from);
        }
        let plus =
            if w.from == 0 { start } else { more / 2.0 } + if w.to == n { end } else { more / 2.0 };
        out.push(Wish {
            from: w.from + from,
            to: w.to + from,
            least: w.least + plus,
            min: w.min + plus,
            max: w.max + plus,
        });
    }
}

fn explicit(
    t: &GridTemplate,
    areas: Option<&style::GridAreas>,
    column: bool,
    room: Option<f32>,
    gap: f32,
    lent: Option<&Axis>,
) -> Explicit {
    let mut out = Explicit {
        tracks: vec![],
        names: BTreeMap::new(),
        written: BTreeMap::new(),
        areas: vec![],
        lent: lent.is_some(),
        fit: 0..0,
    };
    if let (Some(l), GridTemplate::Subgrid(names)) = (lent, t) {
        out.tracks = vec![TrackSize::Breadth(TrackBreadth::Auto); l.count as usize];
        out.written = l.written.clone();
        out.areas = l.areas.clone();
        let fixed = names
            .iter()
            .filter(|t| matches!(t, Written::Names(_)))
            .count();
        let mut at = 0;
        let mut name = |t: &Written| {
            if let (Written::Names(n), true) = (t, at <= l.count) {
                for n in n {
                    out.written.entry(n.clone()).or_default().push(at);
                }
            }
            at = at.saturating_add(1);
        };
        for t in names.iter() {
            match t {
                Written::AutoRepeat { tracks, .. } => {
                    let left = (l.count as usize + 1).saturating_sub(fixed);
                    for _ in 0..left / tracks.len().max(1) {
                        tracks.iter().for_each(&mut name);
                    }
                }
                t => name(t),
            }
        }
        for v in out.written.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
    }
    let list: &[Written] = match t {
        GridTemplate::Tracks(l) => l,
        _ => &[],
    };
    let width = |s: &TrackSize| {
        let t = Track::new(s, room);
        match (t.max, t.min) {
            (Breadth::Fixed(v), Breadth::Fixed(m)) => v.max(m),
            (Breadth::Fixed(v), _) | (_, Breadth::Fixed(v)) => v,
            _ => 0.0,
        }
    };
    let fixed: f32 = list
        .iter()
        .map(|t| {
            if let Written::Size(s) = t {
                width(s) + gap
            } else {
                0.0
            }
        })
        .sum();
    let add = |out: &mut Explicit, t: &Written| match t {
        Written::Names(n) => {
            for n in n {
                let at = out.tracks.len() as i32;
                let v = out.written.entry(n.clone()).or_default();
                if v.last() != Some(&at) {
                    v.push(at);
                }
            }
        }
        Written::Size(s) if out.tracks.len() < MOST as usize => out.tracks.push(s.clone()),
        _ => {}
    };
    for t in list {
        let Written::AutoRepeat { fit, tracks } = t else {
            add(&mut out, t);
            continue;
        };
        let one: f32 = tracks
            .iter()
            .map(|t| {
                if let Written::Size(s) = t {
                    width(s) + gap
                } else {
                    0.0
                }
            })
            .sum();
        let times = match room {
            Some(r) if one > 0.0 => {
                (((r + gap - fixed) / one + 0.001).floor() as i32).clamp(1, MOST)
            }
            _ => 1,
        };
        let from = out.tracks.len();
        for _ in 0..times {
            tracks.iter().for_each(|t| add(&mut out, t));
        }
        if *fit {
            out.fit = from..out.tracks.len();
        }
    }
    if let Some(a) = areas {
        let n = if column {
            a.columns as usize
        } else {
            a.cells.len() / (a.columns.max(1) as usize)
        };
        for a in &a.areas {
            let (s, e) = if column { a.columns } else { a.rows };
            let end = if out.lent { out.end() } else { MOST };
            if (s as i32) < end {
                out.areas
                    .push((a.name.clone(), s as i32, (e as i32).min(end)));
            }
        }
        while out.tracks.len() < n && !out.lent {
            // Those of the areas that have no size are implicit ones, but count from the start.
            out.tracks.push(TrackSize::Breadth(TrackBreadth::Auto));
        }
    }
    out.names = out.written.clone();
    for (name, a, b) in &out.areas {
        for (end, at) in [("start", *a), ("end", *b)] {
            let v = (out.names)
                .entry(format!("{name}-{end}").as_str().into())
                .or_default();
            v.push(at);
            v.sort_unstable();
            v.dedup();
        }
    }
    out
}

/// A side of an item before knowing where it goes.
#[derive(Clone, Copy, Debug)]
struct Place {
    at: Option<i32>,
    span: i32,
}

impl Explicit {
    fn end(&self) -> i32 {
        self.tracks.len() as i32
    }

    fn line(&self, n: i32, name: Option<&Atom>) -> i32 {
        let v = match name {
            None if n > 0 => n - 1,
            None => self.end() + 1 + n,
            Some(name) => {
                let empty = vec![];
                let all = self.names.get(name).unwrap_or(&empty);
                let k = n.unsigned_abs() as usize;
                if n > 0 {
                    // The implicit lines count as if all had the name.
                    all.get(k - 1)
                        .copied()
                        .unwrap_or_else(|| self.end() + (k - all.len()) as i32)
                } else if k <= all.len() {
                    all[all.len() - k]
                } else {
                    -((k - all.len()) as i32)
                }
            }
        };
        v.clamp(-MOST, MOST)
    }

    fn named(&self, name: &Atom, start: bool) -> i32 {
        let side = if start { "start" } else { "end" };
        let area = format!("{name}-{side}");
        if let Some(v) = self.names.get(area.as_str()).and_then(|v| v.first()) {
            return *v;
        }
        self.line(1, Some(name))
    }

    /// The lines of something out of flow. Where there is none, it goes up to the edge of the container.
    fn edges(&self, start: &GridLine, end: &GridLine) -> (Option<i32>, Option<i32>) {
        let of = |l: &GridLine, is_start: bool| match l {
            GridLine::Line(n, name) => Some(self.line(*n, name.as_ref())),
            GridLine::Name(n) => Some(self.named(n, is_start)),
            _ => None,
        };
        match (of(start, true), of(end, false)) {
            (Some(a), Some(b)) if a == b => (Some(a), None),
            (Some(a), Some(b)) => (Some(a.min(b)), Some(a.max(b))),
            (Some(a), None) => match end {
                GridLine::Span(n, None) => (Some(a), Some(a + (*n).min(MOST as u32) as i32)),
                _ => (Some(a), None),
            },
            (None, Some(b)) => match start {
                GridLine::Span(n, None) => (Some(b - (*n).min(MOST as u32) as i32), Some(b)),
                _ => (None, Some(b)),
            },
            _ => (None, None),
        }
    }

    /// In a subgrid nothing goes out of its lines.
    fn held(&self, p: Place) -> Place {
        if !self.lent {
            return p;
        }
        let n = self.end().max(1);
        match p.at {
            Some(at) => {
                let from = at.clamp(0, n - 1);
                Place {
                    at: Some(from),
                    span: at.saturating_add(p.span).clamp(from + 1, n) - from,
                }
            }
            None => Place {
                at: None,
                span: p.span.min(n),
            },
        }
    }

    /// `usual`: how many it takes when nothing is said.
    fn place(&self, start: &GridLine, end: &GridLine, usual: i32) -> Place {
        let of = |l: &GridLine, is_start: bool| match l {
            GridLine::Line(n, name) => Some(self.line(*n, name.as_ref())),
            GridLine::Name(n) => Some(self.named(n, is_start)),
            _ => None,
        };
        let span = |l: &GridLine| match l {
            GridLine::Span(n, None) => Some((*n).clamp(1, MOST as u32) as i32),
            GridLine::Span(..) => Some(1),
            _ => None,
        };
        // `span name`: up to the nth line with that name, on that side.
        let towards = |l: &GridLine, from: i32, forward: bool| -> Option<i32> {
            let GridLine::Span(n, Some(name)) = l else {
                return None;
            };
            let empty = vec![];
            let all = self.names.get(name).unwrap_or(&empty);
            let n = *n as usize;
            Some(if forward {
                let mut after = all.iter().filter(|v| **v > from);
                let count = after.clone().count();
                after
                    .nth(n - 1)
                    .copied()
                    .unwrap_or_else(|| self.end().max(from) + (n - count).min(MOST as usize) as i32)
            } else {
                let mut before = all.iter().rev().filter(|v| **v < from);
                let count = before.clone().count();
                before
                    .nth(n - 1)
                    .copied()
                    .unwrap_or_else(|| 0.min(from) - (n - count).min(MOST as usize) as i32)
            })
        };
        let (a, b) = (of(start, true), of(end, false));
        let (from, to) = match (a, b) {
            (Some(a), Some(b)) if a == b => (a, a + 1),
            (Some(a), Some(b)) => (a.min(b), a.max(b)),
            (Some(a), None) => (
                a,
                towards(end, a, true).unwrap_or(a + span(end).unwrap_or(usual)),
            ),
            (None, Some(b)) => (
                towards(start, b, false).unwrap_or(b - span(start).unwrap_or(usual)),
                b,
            ),
            (None, None) => {
                return Place {
                    at: None,
                    span: span(start).or(span(end)).unwrap_or(usual),
                };
            }
        };
        Place {
            at: Some(from),
            span: (to - from).clamp(1, MOST),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Item {
    id: BoxId,
    /// First column and row, and how many.
    col: i32,
    row: i32,
    cols: i32,
    rows: i32,
}

/// Which squares are taken, by rows.
#[derive(Default)]
struct Taken(HashMap<i32, Vec<(i32, i32)>>);

impl Taken {
    /// The end of what is in the way, if there is something.
    fn blocks(&self, row: i32, rows: i32, col: i32, cols: i32) -> Option<i32> {
        (row..row + rows)
            .filter_map(|r| self.0.get(&r))
            .flatten()
            .filter(|(a, b)| *a < col + cols && *b > col)
            .map(|(_, b)| *b)
            .max()
    }
    fn take(&mut self, row: i32, rows: i32, col: i32, cols: i32) {
        for r in row..row + rows {
            self.0.entry(r).or_default().push((col, col + cols));
        }
    }
}

struct Plan {
    items: Vec<Item>,
    columns: Vec<Track>,
    /// How many there are before the explicit ones.
    before: (i32, i32),
    rows: i32,
    explicit_columns: Explicit,
    explicit_rows: Explicit,
}

fn plan(
    e: &Flow,
    id: BoxId,
    room: Option<f32>,
    room_height: Option<f32>,
    gaps: (f32, f32),
    lent: &Lent,
) -> Plan {
    let s = e.style(id);
    let g = &s.grid;
    let areas = g.areas.as_deref();
    let cols = explicit(&g.columns, areas, true, room, gaps.0, lent.columns.as_ref());
    let rows = explicit(
        &g.rows,
        areas,
        false,
        room_height,
        gaps.1,
        lent.rows.as_ref(),
    );
    let mut kids: Vec<BoxId> = e
        .get(id)
        .children
        .iter()
        .copied()
        .filter(|k| !e.get(*k).is_out_of_flow())
        .collect();
    kids.sort_by_key(|k| e.style(*k).flex.order);
    let flow = g.auto_flow;
    // The placement always goes by rows: by columns it is the same with the axes changed.
    let places: Vec<(BoxId, Place, Place)> = kids
        .iter()
        .map(|k| {
            let i = &e.style(*k).grid;
            let c = cols.held(cols.place(&i.column_start, &i.column_end, usual_span(e, *k, true)));
            let r = rows.held(rows.place(&i.row_start, &i.row_end, usual_span(e, *k, false)));
            if flow.column { (*k, c, r) } else { (*k, r, c) }
        })
        .collect();
    let across_end = if flow.column { rows.end() } else { cols.end() };
    let (mut low, mut high) = (0, across_end.max(1));
    for (_, _, c) in &places {
        match c.at {
            Some(a) => {
                low = low.min(a);
                high = high.max(a + c.span);
            }
            None => high = high.max(low + c.span),
        }
    }
    let mut taken = Taken::default();
    let mut done: Vec<Option<(i32, i32)>> = vec![None; places.len()];
    let mut top = 0;
    for (n, (_, r, c)) in places.iter().enumerate() {
        if let Some(r) = r.at {
            top = top.min(r);
        }
        if let (Some(a), Some(b)) = (r.at, c.at) {
            taken.take(a, r.span, b, c.span);
            done[n] = Some((a, b));
        }
    }
    let mut ends: HashMap<i32, i32> = HashMap::new();
    for (n, (_, r, c)) in places.iter().enumerate() {
        if let (Some(a), None) = (r.at, c.at) {
            let mut at = if flow.dense {
                low
            } else {
                ends.get(&a).copied().unwrap_or(low)
            };
            while let Some(b) = taken.blocks(a, r.span, at, c.span) {
                at = b;
            }
            taken.take(a, r.span, at, c.span);
            ends.insert(a, at + c.span);
            high = high.max(at + c.span);
            done[n] = Some((a, at));
        }
    }
    let (mut row, mut col) = (top, low);
    for (n, (_, r, c)) in places.iter().enumerate() {
        if r.at.is_some() {
            continue;
        }
        if flow.dense {
            (row, col) = (top, low);
        }
        if let Some(b) = c.at {
            if b < col {
                row += 1;
            }
            col = b;
            while taken.blocks(row, r.span, b, c.span).is_some() {
                row += 1;
            }
        } else {
            loop {
                if col + c.span > high {
                    row += 1;
                    col = low;
                }
                match taken.blocks(row, r.span, col, c.span) {
                    Some(b) => col = b,
                    None => break,
                }
            }
        }
        taken.take(row, r.span, col, c.span);
        done[n] = Some((row, col));
    }
    let mut items: Vec<Item> = places
        .iter()
        .zip(&done)
        .map(|((id, r, c), at)| {
            let (row, col) = at.unwrap_or((0, 0));
            let mut i = Item {
                id: *id,
                col,
                row,
                cols: c.span,
                rows: r.span,
            };
            if flow.column {
                (i.col, i.row, i.cols, i.rows) = (i.row, i.col, i.rows, i.cols);
            }
            // Without more room in a subgrid, what is left goes on top of the last one.
            if cols.lent {
                i.col = i.col.min(cols.end() - i.cols).max(0);
            }
            if rows.lent {
                i.row = i.row.min(rows.end() - i.rows).max(0);
            }
            i
        })
        .collect();
    let first = |f: &dyn Fn(&Item) -> i32| items.iter().map(f).min().unwrap_or(0).min(0);
    let before = (-first(&|i| i.col), -first(&|i| i.row));
    for i in &mut items {
        i.col += before.0;
        i.row += before.1;
    }
    let last = |f: &dyn Fn(&Item) -> i32| items.iter().map(f).max().unwrap_or(0);
    let n = last(&|i| i.col + i.cols).max(before.0 + cols.end());
    let rows_n = last(&|i| i.row + i.rows).max(before.1 + rows.end());
    let columns = tracks(&cols, &g.auto_columns, before.0, n, room, &|t| {
        items.iter().any(|i| i.col <= t && i.col + i.cols > t)
    });
    Plan {
        columns,
        items,
        before,
        rows: rows_n,
        explicit_columns: cols,
        explicit_rows: rows,
    }
}

fn tracks(
    x: &Explicit,
    auto: &[TrackSize],
    before: i32,
    count: i32,
    room: Option<f32>,
    used: &dyn Fn(i32) -> bool,
) -> Vec<Track> {
    let plain = TrackSize::Breadth(TrackBreadth::Auto);
    let implicit = |n: i32| {
        if auto.is_empty() {
            &plain
        } else {
            &auto[n.rem_euclid(auto.len() as i32) as usize]
        }
    };
    (0..count)
        .map(|n| {
            let k = n - before;
            let s = if k >= 0 && k < x.end() {
                &x.tracks[k as usize]
            } else if k < 0 {
                implicit(k)
            } else {
                implicit(k - x.end())
            };
            let mut t = Track::new(s, room);
            if k >= 0 && x.fit.contains(&(k as usize)) && !used(n) {
                t.folded = true;
                (t.min, t.max) = (Breadth::Fixed(0.0), Breadth::Fixed(0.0));
            }
            t
        })
        .collect()
}

/// What an item asks of the tracks it is in.
#[derive(Clone, Copy, Debug)]
struct Wish {
    from: usize,
    to: usize,
    /// The one that `auto` respects.
    least: f32,
    min: f32,
    max: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Room {
    Is(f32),
    /// As little, or as much, as its content wants.
    Least,
    Most,
}

fn gap_after(tracks: &[Track], n: usize, gap: f32) -> f32 {
    // Between two that are seen there is only one gap, whatever is folded in the middle.
    if tracks[n].folded || !tracks[n + 1..].iter().any(|t| !t.folded) {
        0.0
    } else {
        gap
    }
}

fn gaps_in(tracks: &[Track], from: usize, to: usize, gap: f32) -> f32 {
    let seen = tracks[from..to].iter().filter(|t| !t.folded).count();
    gap * seen.saturating_sub(1) as f32
}

/// Shares `extra` out equally among some of them, without going over their limits.
fn spread(tracks: &mut [Track], who: &[usize], mut extra: f32, base: bool, beyond: &[usize]) {
    let mut open: Vec<usize> = who.to_vec();
    let most = |t: &Track| {
        if base {
            let fit = if let Breadth::Fit(f) = t.max {
                f
            } else {
                f32::INFINITY
            };
            t.limit.min(fit)
        } else if let Breadth::Fit(f) = t.max {
            f
        } else {
            f32::INFINITY
        }
    };
    while extra > 0.001 && !open.is_empty() {
        let each = extra / open.len() as f32;
        let mut left = vec![];
        for n in open {
            let t = &mut tracks[n];
            let now = if base { t.base } else { t.limit };
            let more = each.min((most(t) - now).max(0.0));
            if base {
                t.base += more;
            } else {
                t.limit += more;
            }
            extra -= more;
            if more >= each - 0.0001 {
                left.push(n);
            }
        }
        if left.len() == who.len() && extra <= 0.001 {
            break;
        }
        open = left;
    }
    if extra > 0.001 && !beyond.is_empty() {
        let each = extra / beyond.len() as f32;
        for n in beyond {
            if base {
                tracks[*n].base += each;
            }
        }
    }
}

/// css-grid §12.
fn size(tracks: &mut [Track], wishes: &mut [Wish], room: Room, gap: f32, stretch: bool) {
    for t in tracks.iter_mut() {
        t.base = if let Breadth::Fixed(v) = t.min {
            v
        } else {
            0.0
        };
        t.limit = match t.max {
            Breadth::Fixed(v) => v.max(t.base),
            _ => f32::INFINITY,
        };
    }
    wishes.sort_by_key(|w| w.to - w.from);
    let crosses =
        |tracks: &[Track], w: &Wish| tracks[w.from..w.to].iter().any(|t| t.flex().is_some());
    let mut groups: Vec<Vec<Wish>> = vec![];
    for w in wishes.iter().filter(|w| !crosses(tracks, w)) {
        match groups.last_mut() {
            Some(g) if g[0].to - g[0].from == w.to - w.from => g.push(*w),
            _ => groups.push(vec![*w]),
        }
    }
    let simple = groups.len();
    let flexible: Vec<Wish> = wishes
        .iter()
        .copied()
        .filter(|w| crosses(tracks, w))
        .collect();
    if !flexible.is_empty() {
        groups.push(flexible);
    }
    for (n, group) in groups.iter().enumerate() {
        let flex = n >= simple;
        // Each step: which tracks take part, and what is asked of them.
        for step in 0..5 {
            let base = step < 3;
            let takes = |t: &Track| {
                if flex && t.flex().is_none() {
                    return false;
                }
                match step {
                    0 => !matches!(t.min, Breadth::Fixed(_)),
                    1 => {
                        matches!(t.min, Breadth::Min | Breadth::Max)
                            || (room == Room::Least && t.min == Breadth::Auto && flex)
                    }
                    2 => {
                        t.min == Breadth::Max
                            || (room == Room::Most && t.min == Breadth::Auto && !flex)
                    }
                    3 => !matches!(t.max, Breadth::Fixed(_) | Breadth::Fr(_)),
                    _ => matches!(t.max, Breadth::Auto | Breadth::Max | Breadth::Fit(_)),
                }
            };
            // The largest increase that anyone asks for, and not the sum of all.
            let before: Vec<(f32, f32)> = tracks.iter().map(|t| (t.base, t.limit)).collect();
            let mut planned: Vec<f32> = before
                .iter()
                .map(|b| if base { b.0 } else { b.1 })
                .collect();
            for w in group {
                let who: Vec<usize> = (w.from..w.to).filter(|n| takes(&tracks[*n])).collect();
                if who.is_empty() {
                    continue;
                }
                let asked = match step {
                    0 if room == Room::Is(0.0) => w.least,
                    0 if room == Room::Least => w.min.max(w.least),
                    0 => w.least,
                    1 | 3 => w.min,
                    _ => w.max,
                };
                let sum: f32 = tracks[w.from..w.to]
                    .iter()
                    .map(|t| {
                        if base || t.limit.is_infinite() {
                            t.base
                        } else {
                            t.limit
                        }
                    })
                    .sum();
                let extra = asked - sum - gaps_in(tracks, w.from, w.to, gap);
                if extra <= 0.0 {
                    if !base {
                        for n in who {
                            if planned[n].is_infinite() {
                                continue;
                            }
                            planned[n] = planned[n].max(tracks[n].limit);
                        }
                    }
                    continue;
                }
                let mut copy: Vec<Track> = tracks.to_vec();
                if !base {
                    for t in &mut copy[w.from..w.to] {
                        if t.limit.is_infinite() {
                            t.limit = t.base;
                        }
                    }
                }
                if flex && base {
                    let all: f32 = who.iter().filter_map(|n| tracks[*n].flex()).sum();
                    for n in &who {
                        let k = tracks[*n].flex().unwrap_or(0.0);
                        let part = if all > 0.0 {
                            k / all
                        } else {
                            1.0 / who.len() as f32
                        };
                        copy[*n].base += extra * part;
                    }
                } else {
                    let soft: Vec<usize> = who
                        .iter()
                        .copied()
                        .filter(|n| !matches!(tracks[*n].max, Breadth::Fixed(_)))
                        .collect();
                    let beyond = if soft.is_empty() { &who } else { &soft };
                    spread(&mut copy, &who, extra, base, beyond);
                }
                for n in who {
                    let v = if base { copy[n].base } else { copy[n].limit };
                    planned[n] = if planned[n].is_infinite() {
                        v
                    } else {
                        planned[n].max(v)
                    };
                }
            }
            for (t, p) in tracks.iter_mut().zip(planned) {
                if base {
                    t.base = p;
                } else {
                    t.limit = p;
                }
                t.limit = t.limit.max(t.base);
            }
        }
    }
    for t in tracks.iter_mut() {
        if t.limit.is_infinite() {
            t.limit = t.base;
        }
    }
    let n = tracks.len();
    let gaps = gaps_in(tracks, 0, n, gap);
    let sum = |t: &[Track]| t.iter().map(|t| t.base).sum::<f32>() + gaps;
    match room {
        Room::Is(r) => {
            let extra = r - sum(tracks);
            let who: Vec<usize> = (0..n).collect();
            spread(tracks, &who, extra, true, &[]);
        }
        Room::Most => tracks.iter_mut().for_each(|t| t.base = t.limit),
        Room::Least => {}
    }
    if tracks.iter().any(|t| t.flex().is_some()) {
        let fr = match room {
            Room::Is(r) => one_fr(tracks, (0, n), r - gaps),
            Room::Least => 0.0,
            Room::Most => {
                let mut fr = 0.0f32;
                for t in tracks.iter() {
                    if let Some(f) = t.flex() {
                        fr = fr.max(t.base / f.max(1.0));
                    }
                }
                for w in wishes.iter().filter(|w| crosses(tracks, w)) {
                    let g = gaps_in(tracks, w.from, w.to, gap);
                    fr = fr.max(one_fr(tracks, (w.from, w.to), w.max - g));
                }
                fr
            }
        };
        for t in tracks.iter_mut() {
            if let Some(f) = t.flex() {
                t.base = t.base.max(f * fr);
            }
        }
    }
    if let (Room::Is(r), true) = (room, stretch) {
        let extra = r - sum(tracks);
        let who: Vec<usize> = (0..n)
            .filter(|n| tracks[*n].max == Breadth::Auto && !tracks[*n].folded)
            .collect();
        if extra > 0.0 && !who.is_empty() {
            let each = extra / who.len() as f32;
            who.iter().for_each(|n| tracks[*n].base += each);
        }
    }
}

fn one_fr(tracks: &[Track], (from, to): (usize, usize), room: f32) -> f32 {
    let list = &tracks[from..to];
    let mut hard: Vec<bool> = list.iter().map(|t| t.flex().is_none()).collect();
    loop {
        let used: f32 = list
            .iter()
            .zip(&hard)
            .filter(|(_, h)| **h)
            .map(|(t, _)| t.base)
            .sum();
        let all: f32 = list
            .iter()
            .zip(&hard)
            .filter(|(_, h)| !**h)
            .filter_map(|(t, _)| t.flex())
            .sum();
        let fr = (room - used).max(0.0) / all.max(1.0);
        let mut again = false;
        for (t, h) in list.iter().zip(&mut hard) {
            if !*h && t.flex().is_some_and(|f| f * fr < t.base - 0.001) {
                *h = true;
                again = true;
            }
        }
        if !again {
            return fr;
        }
    }
}

fn gap(g: &Option<Length>, base: f32) -> f32 {
    g.as_ref().map_or(0.0, |g| g.resolve(base)).max(0.0)
}

async fn column_wishes<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    id: BoxId,
    plan: Rc<Plan>,
    gx: f32,
) -> Vec<Wish> {
    let mut out = vec![];
    let parent = e.style(id);
    for i in &plan.items {
        let is = subgrid(e, i.id);
        if is.0 {
            let lent = Lent {
                columns: Some(lend(e, parent, &plan, i, true, 0.0, gx, None)),
                rows: is
                    .1
                    .then(|| lend(e, parent, &plan, i, false, 0.0, 0.0, None)),
            };
            let own = lent.columns.as_ref().map_or(0.0, Axis::gap);
            let p = Rc::new(self::plan(e, i.id, None, None, (own, 0.0), &lent));
            let all = c.call(column_wishes(e, c.clone(), i.id, p, own)).await;
            let turned = is_rtl(parent) != is_rtl(e.style(i.id));
            lift(
                all,
                i.col,
                i.cols,
                around(e, parent, i, true, 0.0, None, gx),
                turned,
                &mut out,
            );
            continue;
        }
        let s = c
            .call(crate::sizes::outer(e, c.clone(), i.id, 0.0, None))
            .await;
        let b = e.get(i.id);
        let l = &b.style.layout;
        let (from, to) = (i.col as usize, (i.col + i.cols) as usize);
        let span = &plan.columns[from..to];
        let f = e.frame(i.id, 0.0);
        let least = if l.width != style::Size::Auto || l.min_width != style::Size::Auto {
            match &l.min_width {
                style::Size::Auto => s.min,
                style::Size::Length(v) if l.width == style::Size::Auto => {
                    v.resolve(0.0).max(0.0) + across(&f.inner()) + across(&f.margin)
                }
                _ => s.min,
            }
        } else if scrolls(b) || (i.cols > 1 && span.iter().any(|t| t.flex().is_some())) {
            across(&f.inner()) + across(&f.margin)
        } else {
            // Not more than what a fixed maximum allows.
            let most: f32 = span
                .iter()
                .map(|t| {
                    if let Breadth::Fixed(v) = t.max {
                        v
                    } else {
                        f32::INFINITY
                    }
                })
                .sum();
            s.min.min(most)
        };
        out.push(Wish {
            from,
            to,
            least,
            min: s.min,
            max: s.max,
        });
    }
    out
}

pub async fn sizes<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId) -> MinMax {
    let g = gap(&e.style(id).flex.column_gap, 0.0);
    let p = Rc::new(plan(e, id, None, None, (g, 0.0), &Lent::default()));
    let mut wishes = c.call(column_wishes(e, c.clone(), id, p.clone(), g)).await;
    let mut one = |room: Room| {
        let mut t = p.columns.clone();
        size(&mut t, &mut wishes, room, g, false);
        t.iter().map(|t| t.base).sum::<f32>() + gaps_in(&t, 0, t.len(), g)
    };
    let min = one(Room::Least);
    MinMax {
        min,
        max: one(Room::Most).max(min),
    }
}

fn is_stretch(a: Align) -> bool {
    matches!(a, Align::Normal | Align::Stretch | Align::Auto)
}

/// The start of each track, with the content of the grid aligned in its box.
fn starts(tracks: &[Track], a: Alignment, room: f32, gap: f32) -> Vec<f32> {
    let n = tracks.len();
    let used = tracks.iter().map(|t| t.base).sum::<f32>() + gaps_in(tracks, 0, n, gap);
    let seen = tracks.iter().filter(|t| !t.folded).count();
    let (first, between) = if is_stretch(a.at) || seen == 0 {
        (0.0, 0.0)
    } else {
        distribute(a, room - used, seen)
    };
    let mut at = first;
    let mut out = Vec::with_capacity(n + 1);
    for (k, t) in tracks.iter().enumerate() {
        out.push(at);
        let g = gap_after(tracks, k, gap);
        at += t.base
            + if g > 0.0 || (!t.folded && k + 1 < n) {
                g + between
            } else {
                0.0
            };
    }
    out.push(at);
    out
}

/// Which side something goes to: 0, 0.5 or 1.
fn side(a: Align, reversed: bool) -> f32 {
    let v = match a {
        Align::Center | Align::AnchorCenter => return 0.5,
        Align::Left => return 0.0,
        Align::Right => return 1.0,
        Align::End | Align::FlexEnd | Align::SelfEnd | Align::LastBaseline => 1.0,
        _ => 0.0,
    };
    if reversed { 1.0 - v } else { v }
}

struct Laid {
    space: Space,
    align: Alignment,
    justify: Alignment,
}

/// How an item is laid out in its area. `height` is not known while the rows are measured.
fn in_area(e: &Flow, parent: &ComputedStyle, id: BoxId, width: f32, height: Option<f32>) -> Laid {
    let b = e.get(id);
    let s = &*b.style;
    let l = &s.layout;
    let f = e.frame(id, width);
    let justify = align_of(s.flex.justify_self, parent.flex.justify_items);
    let align = align_of(s.flex.align_self, parent.flex.align_items);
    let ratio = e.ratio(id).is_some();
    let own = b.is_replaced() || ratio;
    let usual = |a: Align| matches!(a, Align::Normal | Align::Auto);
    let stretches = |a: Align| a == Align::Stretch || (usual(a) && !own);
    let mut sp = Space::new(width, height);
    // With a proportion, as wide as a block would be.
    sp.shrink = !(ratio && !b.is_replaced() && usual(justify.at));
    if l.width == style::Size::Auto
        && stretches(justify.at)
        && !l.margin.left.is_auto()
        && !l.margin.right.is_auto()
    {
        sp.width = Some(clamp_width(
            e,
            id,
            width,
            &f,
            (width - across(&f.margin)).max(0.0),
        ));
    }
    if let Some(h) = height
        && l.height == style::Size::Auto
        && stretches(align.at)
        && !l.margin.top.is_auto()
        && !l.margin.bottom.is_auto()
        && !(ratio && sp.width.is_none() && usual(align.at))
    {
        let h = (h - down(&f.margin)).max(0.0);
        let limits = Space { height: None, ..sp };
        sp.height = Some(e.height(id, limits, f, Some(h)).unwrap_or(h));
    }
    // A subgrid is as large as its tracks, whatever it says.
    let is = subgrid(e, id);
    if is.0 {
        sp.width = Some((width - across(&f.margin)).max(0.0));
    }
    if let (true, Some(h)) = (is.1, height) {
        sp.height = Some((h - down(&f.margin)).max(0.0));
    }
    Laid {
        space: sp,
        align,
        justify,
    }
}

/// A grid with its columns in their place.
struct Ready {
    plan: Rc<Plan>,
    columns: Vec<Track>,
    xs: Vec<f32>,
    gx: f32,
    gy: f32,
}

impl Ready {
    /// The start and the width of the area of an item, from the side where its text starts.
    fn across(&self, i: &Item) -> (f32, f32) {
        span_of(&self.xs, &self.columns, i.col, i.cols)
    }
}

fn span_of(at: &[f32], t: &[Track], from: i32, n: i32) -> (f32, f32) {
    let last = (from + n - 1) as usize;
    let start = at[from as usize];
    (start, (at[last] + t[last].base - start).max(0.0))
}

async fn ready<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    id: BoxId,
    inner: f32,
    known: Option<f32>,
    lent: Rc<Lent>,
) -> Rc<Ready> {
    let s = e.style(id);
    let of = |a: &Option<Axis>, g: &Option<Length>, base: f32| {
        a.as_ref().map_or_else(|| gap(g, base), Axis::gap)
    };
    let gx = of(&lent.columns, &s.flex.column_gap, inner);
    let gy = of(&lent.rows, &s.flex.row_gap, known.unwrap_or(0.0));
    let p = Rc::new(plan(e, id, Some(inner), known, (gx, gy), &lent));
    let mut columns = p.columns.clone();
    let xs = match &lent.columns {
        Some(l) => {
            l.size(&mut columns);
            l.starts()
        }
        None => {
            let mut wishes = c.call(column_wishes(e, c.clone(), id, p.clone(), gx)).await;
            let stretch = is_stretch(s.flex.justify_content.at);
            size(&mut columns, &mut wishes, Room::Is(inner), gx, stretch);
            starts(&columns, s.flex.justify_content, inner, gx)
        }
    };
    Rc::new(Ready {
        plan: p,
        columns,
        xs,
        gx,
        gy,
    })
}

/// What the items ask of the rows, and those that align with the baseline of their row.
/// `deep`: also those of the subgrids.
async fn row_wishes<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    id: BoxId,
    g: Rc<Ready>,
    rows: Rc<Vec<Track>>,
    deep: bool,
) -> (Vec<Wish>, Vec<Base>) {
    let s = e.style(id);
    let p = &g.plan;
    let mut asks = vec![];
    let mut bases = vec![];
    for k in &p.items {
        let w = g.across(k).1;
        let span = &rows[k.row as usize..(k.row + k.rows) as usize];
        let is = subgrid(e, k.id);
        let columns = is.0.then(|| {
            let placed = Placed {
                at: &g.xs,
                tracks: &g.columns,
            };
            lend(e, s, p, k, true, w, g.gx, Some(placed))
        });
        if is.1 {
            if !deep {
                continue;
            }
            let f = e.frame(k.id, w);
            let space = in_area(e, s, k.id, w, None).space;
            let width = c.call(e.width(c.clone(), k.id, space, f)).await;
            let inner = (width - across(&f.inner())).max(0.0);
            let lent = Rc::new(Lent {
                columns,
                rows: Some(lend(e, s, p, k, false, w, g.gy, None)),
            });
            let inside = c.call(ready(e, c.clone(), k.id, inner, None, lent)).await;
            let rows = Rc::new(span.to_vec());
            let all = c
                .call(row_wishes(e, c.clone(), k.id, inside, rows, true))
                .await;
            let sides = around(e, s, k, false, w, None, g.gy);
            // Two more go before, for its edges, or only one.
            let first = asks.len() + if k.rows == 1 { 1 } else { 2 };
            lift(all.0, k.row, k.rows, sides, false, &mut asks);
            bases.extend(all.1.into_iter().map(|b| Base {
                row: b.row + k.row,
                up: b.up + if b.row == 0 { sides.0 } else { sides.2 / 2.0 },
                wish: b.wish + first,
                least: b.least,
            }));
            continue;
        }
        // With fixed rows, its percentages are already known.
        let fixed: Option<f32> = span
            .iter()
            .map(|t| match (t.min, t.max) {
                (Breadth::Fixed(a), Breadth::Fixed(b)) => Some(a.max(b)),
                _ => None,
            })
            .sum();
        let mut l = in_area(e, s, k.id, w, None);
        l.space.base_height = fixed.map(|h| h + g.gy * (k.rows - 1) as f32);
        l.space.lent = e.lend(
            k.id,
            Lent {
                columns,
                rows: None,
            },
        );
        let o = c.call(e.layout(c.clone(), k.id, l.space)).await;
        let m = e.frame(k.id, w).margin;
        let h = o.size.height + down(&m);
        let bx = e.get(k.id);
        let small = scrolls(bx) && bx.style.layout.height == style::Size::Auto;
        if l.align.at == Align::Baseline {
            bases.push(Base {
                row: k.row,
                up: m[TOP] + o.first_baseline.unwrap_or(o.size.height),
                wish: asks.len(),
                least: !small,
            });
        }
        let least = if small {
            down(&m) + down(&e.frame(k.id, w).inner())
        } else {
            h
        };
        asks.push(Wish {
            from: k.row as usize,
            to: (k.row + k.rows) as usize,
            least,
            min: h,
            max: h,
        });
    }
    (asks, bases)
}

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space) -> Out {
    let b = e.get(id);
    let s = &*b.style;
    let f = e.frame(id, space.base);
    let i = f.inner();
    let width = c.call(e.width(c.clone(), id, space, f)).await;
    let inner = (width - across(&i)).max(0.0);
    let mut known = e.height(id, space, f, None);
    let mut grows = false;
    if known.is_none()
        && let Some(r) = e.ratio(id)
    {
        grows = s.layout.min_height == style::Size::Auto && !scrolls(b);
        known = e.height(id, space, f, Some(e.height_from(id, width, r, f)));
    }
    let mut known = known.map(|h| (h - down(&i)).max(0.0));
    let rtl = is_rtl(s);
    let lent = e.lent_to(id, space.lent);
    let g = c
        .call(ready(e, c.clone(), id, inner, known, lent.clone()))
        .await;
    let mut gy = g.gy;
    let (p, columns, xs) = (&g.plan, &g.columns, &g.xs);
    let mut rows = tracks(
        &p.explicit_rows,
        &s.grid.auto_rows,
        p.before.1,
        p.rows,
        known,
        &|t| p.items.iter().any(|i| i.row <= t && i.row + i.rows > t),
    );
    let (mut asks, bases) = c
        .call(row_wishes(
            e,
            c.clone(),
            id,
            g.clone(),
            Rc::new(rows.clone()),
            lent.rows.is_none(),
        ))
        .await;
    let mut above = share(&mut asks, &bases);
    if let Some(l) = &lent.rows {
        let known = (0..).zip(&l.above);
        above = known
            .filter_map(|(n, v)| Some((n, f32::from_bits((*v)?))))
            .collect();
    }
    let stretch = is_stretch(s.flex.align_content.at);
    let mut again = asks.clone();
    let whole = |t: &[Track], gy: f32| {
        let h = t.iter().map(|t| t.base).sum::<f32>() + gaps_in(t, 0, t.len(), gy);
        let held = e.height(id, space, f, Some(h + down(&i)));
        (h, held.map_or(h, |v| v - down(&i)))
    };
    if grows {
        // The proportion does not leave the content outside.
        let mut t = rows.clone();
        size(&mut t, &mut asks.clone(), Room::Most, gy, false);
        known = known.map(|k| k.max(whole(&t, gy).1));
    }
    let mut inner_h = known;
    if let Some(l) = &lent.rows {
        l.size(&mut rows);
    } else if inner_h.is_none() {
        size(&mut rows, &mut asks, Room::Most, gy, false);
        let (h, held) = whole(&rows, gy);
        if held > h + 0.01 {
            // A minimum height gives room to share out.
            inner_h = Some(held);
        } else {
            inner_h = Some(held);
            asks.clear();
        }
        if !asks.is_empty() {
            size(&mut rows, &mut asks, Room::Is(held), gy, stretch);
        }
    } else if let Some(h) = known {
        size(&mut rows, &mut asks, Room::Is(h), gy, stretch);
    }
    let inner_h = inner_h.unwrap_or(0.0);
    // The percentages of a height that depended on them, now that it is known.
    let percent = |b: &TrackBreadth| matches!(b, TrackBreadth::Length(l) if l.has_percent());
    let in_rows = (p.explicit_rows.tracks.iter())
        .chain(&s.grid.auto_rows)
        .any(|t| match t {
            TrackSize::Breadth(b) => percent(b),
            TrackSize::MinMax(a, b) => percent(a) || percent(b),
            TrackSize::FitContent(l) => l.has_percent(),
        });
    if known.is_none()
        && lent.rows.is_none()
        && (in_rows || s.flex.row_gap.as_ref().is_some_and(Length::has_percent))
    {
        gy = gap(&s.flex.row_gap, inner_h);
        rows = tracks(
            &p.explicit_rows,
            &s.grid.auto_rows,
            p.before.1,
            p.rows,
            Some(inner_h),
            &|t| p.items.iter().any(|i| i.row <= t && i.row + i.rows > t),
        );
        size(&mut rows, &mut again, Room::Is(inner_h), gy, stretch);
    }
    let ys = match &lent.rows {
        Some(l) => l.starts(),
        None => starts(&rows, s.flex.align_content, inner_h, gy),
    };

    let mut children: Vec<(FragId, Point)> = vec![];
    let mut pending: Vec<Pending> = vec![];
    let mut baseline: Option<(i32, i32, f32)> = None;
    for k in &p.items {
        let (ax, w) = g.across(k);
        let (ay, h) = span_of(&ys, &rows, k.row, k.rows);
        let ax = if rtl { inner - ax - w } else { ax };
        let mut l = in_area(e, s, k.id, w, Some(h));
        let is = subgrid(e, k.id);
        let lend = |column: bool, gap: f32, at: &[f32], tracks: &[Track]| {
            lend(e, s, p, k, column, w, gap, Some(Placed { at, tracks }))
        };
        let rows_of = || {
            let mut l = lend(false, gy, &ys, &rows);
            let (start, _, more) = around(e, s, k, false, w, Some(h), gy);
            let shift = |n: i32| if n == 0 { start } else { more / 2.0 };
            l.above = (0..k.rows)
                .map(|n| above.get(&(k.row + n)).map(|v| (v - shift(n)).to_bits()))
                .collect();
            l
        };
        l.space.lent = e.lend(
            k.id,
            Lent {
                columns: is.0.then(|| lend(true, g.gx, xs, columns)),
                rows: is.1.then(rows_of),
            },
        );
        let o = c.call(e.layout(c.clone(), k.id, l.space)).await;
        let m = e.frame(k.id, w).margin;
        let ks = &e.style(k.id).layout;
        let axis = |room: f32,
                    size: f32,
                    a: f32,
                    z: f32,
                    autos: (bool, bool),
                    at: Alignment,
                    turned: bool| {
            let free = room - size - a - z;
            match autos {
                (true, true) if free > 0.0 => free / 2.0,
                (true, false) if free > 0.0 => free,
                (true, _) | (_, true) => a,
                _ if free < 0.0 && at.overflow == AlignOverflow::Safe => a,
                _ => a + free * side(at.at, turned),
            }
        };
        let mut justify = l.justify;
        if justify.at == Align::Normal || justify.at == Align::Auto || justify.at == Align::Stretch
        {
            justify.at = Align::Start;
        }
        let x = axis(
            w,
            o.size.width,
            m[LEFT],
            m[RIGHT],
            (ks.margin.left.is_auto(), ks.margin.right.is_auto()),
            justify,
            rtl,
        );
        let mut y = axis(
            h,
            o.size.height,
            m[TOP],
            m[BOTTOM],
            (ks.margin.top.is_auto(), ks.margin.bottom.is_auto()),
            l.align,
            false,
        );
        if l.align.at == Align::Baseline
            && let Some(up) = above.get(&k.row)
        {
            y = up - o.first_baseline.unwrap_or(o.size.height);
        }
        let r = relative(e, k.id, w, Some(h));
        let at = Point {
            x: i[LEFT] + ax + x + r.x,
            y: i[TOP] + ay + y + r.y,
        };
        let line = at.y - r.y + o.first_baseline.unwrap_or(o.size.height);
        if baseline.is_none_or(|b| (k.row, k.col) < (b.0, b.1)) {
            baseline = Some((k.row, k.col, line));
        }
        children.push((o.frag, at));
        pending.extend(o.pending.iter().map(|q| moved(*q, at)));
    }
    for k in &b.children {
        if !e.get(*k).is_out_of_flow() {
            continue;
        }
        let ks = e.style(*k);
        let jx = side(align_of(ks.flex.justify_self, s.flex.justify_items).at, rtl);
        let jy = side(align_of(ks.flex.align_self, s.flex.align_items).at, false);
        let mut from = Rect::new(i[LEFT], i[TOP], inner, inner_h);
        if e.get(*k).absolute_in == id {
            let kg = &ks.grid;
            let edges = |x: &Explicit, a, b, before: i32, count: usize| {
                let (a, b) = x.edges(a, b);
                let there = |v: Option<i32>| {
                    v.map(|v| v + before)
                        .filter(|v| *v >= 0 && *v <= count as i32)
                        .map(|v| v as usize)
                };
                (there(a), there(b))
            };
            let cs = edges(
                &p.explicit_columns,
                &kg.column_start,
                &kg.column_end,
                p.before.0,
                columns.len(),
            );
            let rs = edges(
                &p.explicit_rows,
                &kg.row_start,
                &kg.row_end,
                p.before.1,
                rows.len(),
            );
            // A line is the end of a track or the start of the next one.
            let start = |at: &[f32], t: &[Track], n: usize| {
                if n < t.len() || n == 0 {
                    at[n]
                } else {
                    at[n - 1] + t[n - 1].base
                }
            };
            let end = |at: &[f32], t: &[Track], n: usize| {
                if n > 0 {
                    at[n - 1] + t[n - 1].base
                } else {
                    at[0]
                }
            };
            let (pl, pr) = (f.padding[LEFT], f.padding[RIGHT]);
            let (before, after) = if rtl { (pr, pl) } else { (pl, pr) };
            let x0 = cs.0.map_or(-before, |n| start(xs, columns, n));
            let x1 = cs.1.map_or(inner + after, |n| end(xs, columns, n));
            let y0 = rs.0.map_or(-f.padding[TOP], |n| start(&ys, &rows, n));
            let y1 =
                rs.1.map_or(inner_h + f.padding[BOTTOM], |n| end(&ys, &rows, n));
            let w = (x1 - x0).max(0.0);
            let x = if rtl { inner - x0 - w } else { x0 };
            let r = Rect::new(i[LEFT] + x, i[TOP] + y0, w, (y1 - y0).max(0.0));
            e.areas.borrow_mut().insert(*k, r);
            // Without any line, where it would have been is still the content.
            if cs != (None, None) {
                (from.x, from.width) = (r.x, r.width);
            }
            if rs != (None, None) {
                (from.y, from.height) = (r.y, r.height);
            }
        }
        pending.push(Pending {
            id: *k,
            at: Point {
                x: from.x + jx * from.width,
                y: from.y + jy * from.height,
            },
            anchor: (jx, jy),
        });
    }
    let size = Size {
        width,
        height: space.height.unwrap_or(inner_h + down(&i)),
    };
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
    let baseline = baseline.map(|b| b.2);
    Out {
        frag,
        size,
        first_baseline: baseline,
        last_baseline: baseline,
        end: Strut::default(),
        pending,
    }
}

impl Flow<'_> {
    /// Leaves there what a subgrid will take, and gives what tells it apart from any other.
    fn lend(&self, id: BoxId, lent: Lent) -> u64 {
        let key = lent.key();
        if key != 0 {
            self.lent.borrow_mut().insert(id, Rc::new(lent));
        }
        key
    }
    fn lent_to(&self, id: BoxId, key: u64) -> Rc<Lent> {
        let found = (key != 0).then(|| self.lent.borrow().get(&id).cloned());
        found.flatten().unwrap_or_default()
    }
}
