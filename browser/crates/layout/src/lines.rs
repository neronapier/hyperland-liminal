//! Lines: how much fits in each one, how high its things go and in which order.
use crate::{
    Size,
    block::{relative, wants_left},
    floats::SharedFloats,
    flow::{BOTTOM, Flow, LEFT, MinMax, Out, Pending, RIGHT, Space, TOP, across, down, moved},
    fragment::{Body, FragId, Fragment, TextPiece, spaces},
    inline::{Inline, Item, TextItem, Unit, Units, cuts_words, wraps},
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::{
    ComputedStyle,
    style::{
        Clear, Overflow, TabSize, TextAlign, TextAlignLast, TextOverflow, VerticalAlign,
        WhiteSpaceCollapse,
    },
};
use lb_gfx::Point;
use lb_text::Shaped;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

pub struct Lines {
    pub id: BoxId,
    pub width: f32,
    pub height: Option<f32>,
    pub floats: SharedFloats,
    /// The corner of the content in the coordinates of the floats.
    pub at: Point,
}

pub struct LinesOut {
    pub children: Vec<(FragId, Point)>,
    pub height: f32,
    pub baselines: (Option<f32>, Option<f32>),
    pub pending: Vec<Pending>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Cursor {
    unit: usize,
    byte: usize,
}

enum PieceKind {
    Text { range: Range<usize>, hyphen: bool },
    Tab,
    Item,
}

struct Piece {
    unit: usize,
    kind: PieceKind,
    width: f32,
}

struct Line {
    pieces: Vec<Piece>,
    end: Cursor,
    /// Without the spaces that hang at the end.
    width: f32,
    forced: bool,
    clear: Clear,
}

/// The size with margins of each thing that is not text.
type Sizes = HashMap<BoxId, (Out, [f32; 4])>;

struct Breaker<'a> {
    e: &'a Flow<'a>,
    inline: &'a Inline,
    units: &'a Units,
    sizes: &'a dyn Fn(BoxId) -> f32,
    base: f32,
    /// Only to know how narrow it can be.
    narrowest: bool,
}

/// They are not drawn at the end of a line, and do not take up room.
fn hangs(style: &ComputedStyle) -> bool {
    style.text.white_space != WhiteSpaceCollapse::BreakSpaces && (wraps(style) || collapses(style))
}
fn collapses(style: &ComputedStyle) -> bool {
    matches!(
        style.text.white_space,
        WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks
    )
}

fn trimmed(text: &str) -> usize {
    text.trim_end_matches([' ', '\t', '\n', '\u{3000}']).len()
}

impl<'a> Breaker<'a> {
    fn item(&self, unit: &Unit) -> &'a Item {
        match unit {
            Unit::Text { item, .. } | Unit::Item(item, _) => &self.inline.items[*item],
        }
    }

    /// Margin, border and padding of the end of an inline that is on this side.
    fn edge(&self, id: BoxId, open: bool) -> f32 {
        let f = self.e.frame(id, self.base);
        let left = open != crate::flow::is_rtl(self.e.style(id));
        let s = if left { LEFT } else { RIGHT };
        f.margin[s] + f.border[s] + f.padding[s]
    }

    fn break_at(&self, at: usize) -> bool {
        self.units
            .breaks
            .binary_search_by_key(&at, |b| b.at)
            .is_ok()
    }

    /// As much as fits in `room` from `start`. `float` is asked for each new float, with what is already in the line,
    /// and answers how much room is left.
    fn next(
        &self,
        start: Cursor,
        mut room: f32,
        indent: f32,
        float: &mut dyn FnMut(BoxId, f32) -> f32,
    ) -> Line {
        let list = &self.units.list;
        let mut line = Line {
            pieces: vec![],
            end: start,
            width: 0.0,
            forced: false,
            clear: Clear::None,
        };
        let mut used = indent;
        // Without the spaces at the end.
        let mut solid = indent;
        // The last place where it could have been cut: how many pieces, where, and how wide.
        let mut last: Option<(usize, Cursor, f32)> = None;
        // Its byte: what opens there goes to the next line with what is inside.
        let mut last_at = usize::MAX;
        let mut empty = true;
        let mut u = start.unit;
        let mut byte = start.byte;
        while u < list.len() {
            let unit = &list[u];
            match unit {
                Unit::Item(n, _) => {
                    let here = Cursor { unit: u, byte: 0 };
                    match &self.inline.items[*n] {
                        Item::Open { id, edge, at } => {
                            if !empty && last_at != *at && self.break_at(*at) {
                                last = Some((line.pieces.len(), here, solid));
                                last_at = *at;
                            }
                            let w = if *edge { self.edge(*id, true) } else { 0.0 };
                            used += w;
                            if w != 0.0 {
                                solid = used;
                            }
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Item,
                                width: w,
                            });
                        }
                        Item::Close { id, edge, .. } => {
                            let w = if *edge { self.edge(*id, false) } else { 0.0 };
                            used += w;
                            if w != 0.0 {
                                // The spaces before it are also at the end if nothing comes after.
                                solid += w;
                                if solid > room + 0.01
                                    && let Some(l) = last
                                {
                                    return self.cut(line, l, indent);
                                }
                            }
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Item,
                                width: w,
                            });
                        }
                        Item::Atomic { id, at } => {
                            let w = (self.sizes)(*id);
                            if !empty && last_at != *at && self.break_at(*at) {
                                last = Some((line.pieces.len(), here, solid));
                                last_at = *at;
                            }
                            if used + w > room + 0.01
                                && let Some(l) = last
                            {
                                return self.cut(line, l, indent);
                            }
                            used += w;
                            solid = used;
                            empty = false;
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Item,
                                width: w,
                            });
                        }
                        Item::Moved { id, float: f, .. } => {
                            if *f {
                                room = float(*id, solid);
                            }
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Item,
                                width: 0.0,
                            });
                        }
                        Item::Break { clear, .. } => {
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Item,
                                width: 0.0,
                            });
                            line.end = Cursor {
                                unit: u + 1,
                                byte: 0,
                            };
                            line.width = solid - indent;
                            line.forced = true;
                            line.clear = *clear;
                            return line;
                        }
                        Item::Text(_) => {}
                    }
                }
                Unit::Text {
                    range, shaped, tab, ..
                } => {
                    let Item::Text(t) = self.item(unit) else {
                        u += 1;
                        continue;
                    };
                    let from = range.start.max(byte);
                    byte = 0;
                    let here = Cursor {
                        unit: u,
                        byte: from,
                    };
                    if !empty && from == range.start && last_at != from && self.break_at(from) {
                        last = Some((line.pieces.len(), here, solid));
                        last_at = from;
                    }
                    if *tab {
                        let w = self.tab(&t.style, used);
                        if used + w > room + 0.01
                            && !hangs(&t.style)
                            && let Some(l) = last
                        {
                            return self.cut(line, l, indent);
                        }
                        used += w;
                        empty = false;
                        line.pieces.push(Piece {
                            unit: u,
                            kind: PieceKind::Tab,
                            width: w,
                        });
                        u += 1;
                        continue;
                    }
                    let mut from = from;
                    // Those at the beginning of a line are not there.
                    if empty && collapses(&t.style) {
                        let text = &self.inline.text[from..range.end];
                        from += text.len() - text.trim_start_matches(' ').len();
                        if from == range.end {
                            u += 1;
                            continue;
                        }
                    }
                    match self.fill(t, range, shaped, from, room - used, last.is_some(), empty) {
                        Fill::All { forced } => {
                            let end = range.end;
                            let w = shaped.advance_to(end - range.start)
                                - shaped.advance_to(from - range.start);
                            let bare = self.bare(t, range, shaped, from, end);
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Text {
                                    range: from..end,
                                    hyphen: false,
                                },
                                width: w,
                            });
                            if !forced && let Some(b) = self.last_break(t, from, range.end) {
                                let to = Cursor { unit: u, byte: b };
                                let bare = self.bare(t, range, shaped, from, b);
                                let bare = bare + self.hyphen(t, b);
                                last = Some((line.pieces.len(), to, used + bare));
                                last_at = b;
                            }
                            if bare > 0.0 {
                                solid = used + bare;
                            }
                            used += w;
                            empty = false;
                            if forced {
                                line.end = Cursor {
                                    unit: u + 1,
                                    byte: 0,
                                };
                                line.width = solid - indent;
                                line.forced = true;
                                return line;
                            }
                        }
                        Fill::Until { end, forced } => {
                            let bare = self.bare(t, range, shaped, from, end);
                            let hyphen = self.hyphen(t, end);
                            let w = shaped.advance_to(end - range.start)
                                - shaped.advance_to(from - range.start)
                                + hyphen;
                            let hyphen = hyphen > 0.0;
                            line.pieces.push(Piece {
                                unit: u,
                                kind: PieceKind::Text {
                                    range: from..end,
                                    hyphen,
                                },
                                width: w,
                            });
                            line.end = if end == range.end {
                                Cursor {
                                    unit: u + 1,
                                    byte: 0,
                                }
                            } else {
                                Cursor { unit: u, byte: end }
                            };
                            line.width = if bare > 0.0 { used + bare } else { solid } - indent;
                            line.forced = forced;
                            return line;
                        }
                        Fill::Nothing => {
                            line.end = here;
                            line.width = solid - indent;
                            return line;
                        }
                        Fill::Before => {
                            if let Some(l) = last {
                                return self.cut(line, l, indent);
                            }
                        }
                    }
                }
            }
            u += 1;
        }
        line.end = Cursor {
            unit: list.len(),
            byte: 0,
        };
        line.width = solid - indent;
        line
    }

    fn cut(&self, mut line: Line, (pieces, end, width): (usize, Cursor, f32), indent: f32) -> Line {
        line.pieces.truncate(pieces);
        // It can be in the middle of the last one.
        if let Some(p) = line.pieces.last_mut()
            && p.unit == end.unit
            && let PieceKind::Text { range, hyphen } = &mut p.kind
            && let Unit::Text {
                range: unit,
                shaped,
                ..
            } = &self.units.list[end.unit]
            && let Item::Text(t) = self.item(&self.units.list[end.unit])
            && end.byte > range.start
        {
            let extra = self.hyphen(t, end.byte);
            range.end = end.byte;
            *hyphen = extra > 0.0;
            p.width = shaped.advance_to(range.end - unit.start)
                - shaped.advance_to(range.start - unit.start)
                + extra;
        }
        line.end = end;
        line.width = width - indent;
        line
    }

    /// What the hyphen takes, if the break that ends there shows it.
    fn hyphen(&self, t: &TextItem, end: usize) -> f32 {
        if self.inline.text[..end].ends_with('\u{ad}') {
            self.e.font(&t.style).width("‐")
        } else {
            0.0
        }
    }

    /// The last place inside of a text where the line can end.
    fn last_break(&self, t: &TextItem, from: usize, end: usize) -> Option<usize> {
        if self.narrowest || !wraps(&t.style) {
            return None;
        }
        let all = &self.units.breaks;
        let b = all[..all.partition_point(|b| b.at < end)].last()?;
        (b.at > from).then_some(b.at)
    }

    fn tab(&self, s: &ComputedStyle, used: f32) -> f32 {
        let f = self.e.font(s);
        let space = f.metrics().space + f.query().letter_spacing + f.query().word_spacing;
        let size = match &s.text.tab_size {
            TabSize::Number(n) => n * space,
            TabSize::Length(l) => l.resolve(0.0),
        };
        if size <= 0.0 {
            return 0.0;
        }
        let next = (used / size).floor() * size + size;
        // Half a space at least, or it would not be seen.
        if next - used < space / 2.0 {
            next + size - used
        } else {
            next - used
        }
    }

    /// The width of a piece without the spaces at its end.
    fn bare(&self, t: &TextItem, unit: &Range<usize>, s: &Shaped, from: usize, to: usize) -> f32 {
        let end = if hangs(&t.style) {
            from + trimmed(&self.inline.text[from..to])
        } else {
            to
        };
        s.advance_to(end - unit.start) - s.advance_to(from - unit.start)
    }

    #[allow(clippy::too_many_arguments)]
    fn fill(
        &self,
        t: &TextItem,
        unit: &Range<usize>,
        s: &Shaped,
        from: usize,
        room: f32,
        can_go_back: bool,
        empty: bool,
    ) -> Fill {
        let breaks = &self.units.breaks;
        let first = breaks.partition_point(|b| b.at <= from);
        let inside = &breaks[first..];
        let inside = &inside[..inside.partition_point(|b| b.at <= unit.end)];
        // Beyond a forced one there is nothing to look at.
        let stop = inside.iter().position(|b| b.forced);
        let end = stop.map_or(unit.end, |i| inside[i].at);
        if self.bare(t, unit, s, from, end) <= room + 0.01 {
            return match stop {
                Some(_) if end < unit.end => Fill::Until { end, forced: true },
                forced => Fill::All {
                    forced: forced.is_some(),
                },
            };
        }
        let inside = &inside[..stop.unwrap_or(inside.len())];
        let fit = inside.partition_point(|b| self.bare(t, unit, s, from, b.at) <= room + 0.01);
        if fit > 0 {
            return Fill::Until {
                end: inside[fit - 1].at,
                forced: false,
            };
        }
        if can_go_back {
            return Fill::Before;
        }
        let (cuts, counts) = cuts_words(&t.style);
        if wraps(&t.style) && if self.narrowest { counts } else { cuts } {
            use lb_text::unicode_segmentation::UnicodeSegmentation;
            let mut best = None;
            for (i, _) in self.inline.text[from..unit.end]
                .grapheme_indices(true)
                .skip(1)
            {
                let at = from + i;
                let w = s.advance_to(at - unit.start) - s.advance_to(from - unit.start);
                if w > room + 0.01 {
                    // At least one letter, or it would never end.
                    if best.is_none() && empty {
                        best = Some(at);
                    }
                    break;
                }
                best = Some(at);
            }
            return match best {
                Some(end) => Fill::Until { end, forced: false },
                None if !empty => Fill::Nothing,
                None => Fill::All { forced: false },
            };
        }
        match inside.first() {
            Some(b) if b.at < unit.end => Fill::Until {
                end: b.at,
                forced: false,
            },
            _ if stop.is_some() && end < unit.end => Fill::Until { end, forced: true },
            _ => Fill::All {
                forced: stop.is_some(),
            },
        }
    }
}

enum Fill {
    All {
        forced: bool,
    },
    Until {
        end: usize,
        forced: bool,
    },
    /// Nothing of it: the line ends at the last place where it could.
    Before,
    /// Nothing of it, and the line ends right there.
    Nothing,
}

/// The width of all its content in the narrowest and in the widest way.
pub async fn sizes<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId) -> MinMax {
    let Some(inline) = e.get(id).inline.as_deref() else {
        return MinMax::default();
    };
    let mut each: HashMap<BoxId, MinMax> = HashMap::new();
    for i in &inline.items {
        if let Item::Atomic { id: b, .. }
        | Item::Moved {
            id: b, float: true, ..
        } = i
        {
            let s = c.call(crate::sizes::outer(e, c.clone(), *b, 0.0)).await;
            each.insert(*b, s);
        }
    }
    let units = inline.units(e);
    let mut out = MinMax::default();
    let indent = &e.style(id).text.indent.length;
    let indent = if indent.has_percent() {
        0.0
    } else {
        indent.resolve(0.0)
    };
    for narrowest in [true, false] {
        let of = |b: BoxId| {
            each.get(&b)
                .map_or(0.0, |s| if narrowest { s.min } else { s.max })
        };
        let b = Breaker {
            e,
            inline,
            units,
            sizes: &of,
            base: 0.0,
            narrowest,
        };
        let room = if narrowest { 0.0 } else { f32::INFINITY };
        let mut at = Cursor { unit: 0, byte: 0 };
        let mut first = true;
        while at.unit < units.list.len() {
            let mut floats = 0.0f32;
            let l = b.next(at, room, 0.0, &mut |f, _| {
                floats = if narrowest {
                    floats.max(of(f))
                } else {
                    floats + of(f)
                };
                room
            });
            let w = l.width + if first { indent } else { 0.0 };
            first = false;
            if narrowest {
                out.min = out.min.max(w).max(floats);
            } else {
                out.max = out.max.max(w + floats);
            }
            if l.end <= at {
                break;
            }
            at = l.end;
        }
    }
    out.max = out.max.max(out.min);
    out
}

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, l: Lines) -> LinesOut {
    let mut out = LinesOut {
        children: vec![],
        height: 0.0,
        baselines: (None, None),
        pending: vec![],
    };
    let Some(inline) = e.get(l.id).inline.as_deref() else {
        return out;
    };
    // What is not text is measured first: its size does not depend on the line where it falls.
    let mut sizes: Sizes = HashMap::new();
    let space = Space::new(l.width, l.height).shrink();
    for i in &inline.items {
        if let Item::Atomic { id, .. }
        | Item::Moved {
            id, float: true, ..
        } = i
        {
            let o = c.call(e.layout(c.clone(), *id, space)).await;
            sizes.insert(*id, (o, e.frame(*id, l.width).margin));
        }
    }
    let units = inline.units(e);
    let style = e.style(l.id);
    let of = |b: BoxId| sizes.get(&b).map_or(0.0, |(o, m)| o.size.width + across(m));
    let breaker = Breaker {
        e,
        inline,
        units,
        sizes: &of,
        base: l.width,
        narrowest: false,
    };
    let (up, below) = e.line_box(style);
    let usual = up + below;
    let (left, right) = (l.at.x, l.at.x + l.width);
    let indent = style.text.indent.length.resolve(l.width);
    let mut at = Cursor { unit: 0, byte: 0 };
    let mut y = 0.0f32;
    let mut placed: HashSet<BoxId> = HashSet::new();
    let mut new_line = true;
    let mut count = 0;
    let clamp = e.style(l.id).layout.line_clamp;
    while at.unit < units.list.len() {
        // A last break has nothing below.
        let indent = if (new_line && (at.unit == 0 && at.byte == 0 || style.text.indent.each_line))
            != style.text.indent.hanging
        {
            indent
        } else {
            0.0
        };
        let mut height = usual;
        let mut tries = 0;
        let (line, bounds) = loop {
            let bounds = l.floats.borrow().free(l.at.y + y, height, left, right);
            let mut later: Vec<BoxId> = vec![];
            let mut now = bounds;
            let line = breaker.next(at, bounds.1 - bounds.0, indent, &mut |id, used| {
                if placed.contains(&id) || later.contains(&id) {
                    return now.1 - now.0;
                }
                let k = e.get(id);
                let Some((o, m)) = sizes.get(&id) else {
                    return now.1 - now.0;
                };
                let size = (o.size.width + across(m), o.size.height + down(m));
                let clear = l
                    .floats
                    .borrow()
                    .clear(k.style.layout.clear, inline.rtl, l.at.y + y);
                let blocked = clear.is_some();
                if !later.is_empty()
                    || blocked
                    || (used > indent && used + size.0 > now.1 - now.0 + 0.01)
                {
                    later.push(id);
                    return now.1 - now.0;
                }
                placed.insert(id);
                let to_left = wants_left(e, id, l.id);
                let p = l
                    .floats
                    .borrow_mut()
                    .place(size, l.at.y + y, left, right, to_left);
                add_float(e, &l, id, o, m, p, &mut out);
                now = l.floats.borrow().free(l.at.y + y, height, left, right);
                now.1 - now.0
            });
            let bounds = if now == bounds { bounds } else { now };
            // Not even a word fits beside the floats: further down there will be more room.
            let room = bounds.1 - bounds.0;
            if line.width + indent > room + 0.01
                && room < l.width - 0.01
                && let Some(n) = l.floats.borrow().next(l.at.y + y)
                && tries < 1000
            {
                y = n - l.at.y;
                tries += 1;
                continue;
            }
            let tall = tallest(&sizes, inline, units, &line).max(usual);
            if tall > height + 0.01 && !l.floats.borrow().is_empty() && tries < 1000 {
                // Taller than what was thought: perhaps it touches another float.
                height = tall;
                tries += 1000;
                let again = l.floats.borrow().free(l.at.y + y, height, left, right);
                if again != bounds {
                    continue;
                }
            }
            // Those that did not fit go below this line.
            for id in later {
                if let Some((o, m)) = sizes.get(&id)
                    && placed.insert(id)
                {
                    let size = (o.size.width + across(m), o.size.height + down(m));
                    let k = e.get(id);
                    let mut top = l.at.y + y + tallest(&sizes, inline, units, &line).max(usual);
                    if let Some(v) = l
                        .floats
                        .borrow()
                        .clear(k.style.layout.clear, inline.rtl, top)
                    {
                        top = top.max(v);
                    }
                    let to_left = wants_left(e, id, l.id);
                    let p = l.floats.borrow_mut().place(size, top, left, right, to_left);
                    add_float(e, &l, id, o, m, p, &mut out);
                }
            }
            break (line, bounds);
        };
        if line.end <= at {
            break;
        }
        let last = line.forced || line.end.unit >= units.list.len();
        let end = line.end;
        let clear = line.clear;
        let start = bounds.0 - left;
        let room = (bounds.1 - bounds.0).max(0.0);
        count += 1;
        let cut = clamp.is_some_and(|n| count >= n) && end.unit < units.list.len();
        let made = Maker {
            e,
            id: l.id,
            inline,
            units,
            sizes: &sizes,
            base: l.width,
            base_height: l.height,
        }
        .line(line, room, indent, last, cut);
        if let Some((frag, h, baseline, pending)) = made {
            let p = Point { x: start, y };
            out.children.push((frag, p));
            out.pending.extend(pending.into_iter().map(|q| moved(q, p)));
            if clamp.is_none_or(|n| count <= n) {
                out.baselines.0.get_or_insert(y + baseline);
                out.baselines.1 = Some(y + baseline);
                y += h;
                out.height = y;
            } else {
                out.children.pop();
            }
        }
        if let Some(v) = l.floats.borrow().clear(clear, inline.rtl, l.at.y + y) {
            y = y.max(v - l.at.y);
            out.height = out.height.max(y);
        }
        new_line = last;
        at = end;
        if cut {
            break;
        }
    }
    out
}

fn add_float(e: &Flow, l: &Lines, id: BoxId, o: &Out, m: &[f32; 4], p: Point, out: &mut LinesOut) {
    let r = relative(e, id, l.width, l.height);
    let p = Point {
        x: p.x - l.at.x + m[LEFT] + r.x,
        y: p.y - l.at.y + m[TOP] + r.y,
    };
    out.children.push((o.frag, p));
    out.pending.extend(o.pending.iter().map(|q| moved(*q, p)));
}

fn tallest(sizes: &Sizes, inline: &Inline, units: &Units, line: &Line) -> f32 {
    line.pieces
        .iter()
        .filter_map(|p| match &units.list[p.unit] {
            Unit::Item(n, _) => match &inline.items[*n] {
                Item::Atomic { id, .. } => sizes.get(id).map(|(o, m)| o.size.height + down(m)),
                _ => None,
            },
            Unit::Text { .. } => None,
        })
        .fold(0.0, f32::max)
}

struct Maker<'a, 'b> {
    e: &'a Flow<'a>,
    id: BoxId,
    inline: &'a Inline,
    units: &'a Units,
    sizes: &'b Sizes,
    base: f32,
    base_height: Option<f32>,
}

/// An open inline while the line is made.
struct Level {
    id: Option<BoxId>,
    /// Its baseline from that of its group, downwards.
    shift: f32,
    group: usize,
    /// Its place in the list of boxes to draw.
    index: usize,
}

/// What is aligned together: the line, or something with `vertical-align: top` or `bottom` and what is inside.
struct Group {
    top: f32,
    bottom: f32,
    at: Place,
}

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Root,
    Top,
    Bottom,
}

struct Drawn {
    piece: usize,
    shift: f32,
    group: usize,
    /// The inline in which it is, in `inlines`.
    parent: Option<usize>,
}

struct InlineBox {
    id: BoxId,
    /// Of the pieces, both included.
    from: usize,
    to: usize,
    first: bool,
    last: bool,
    shift: f32,
    group: usize,
    parent: Option<usize>,
}

impl Maker<'_, '_> {
    /// The fragment of a line, its height, its baseline and what is out of flow in it. `None` if there is nothing.
    fn line(
        &self,
        line: Line,
        room: f32,
        indent: f32,
        last: bool,
        cut: bool,
    ) -> Option<(FragId, f32, f32, Vec<Pending>)> {
        let e = self.e;
        let style = e.style(self.id);
        let mut line = line;
        let mut pending: Vec<(BoxId, usize)> = vec![];
        let solid = self.trim_end(&mut line);
        // Only things out of flow, or empty inlines: there is no line, but there is a place.
        let real = |p: &Piece| match (&p.kind, &self.units.list[p.unit]) {
            (PieceKind::Item, Unit::Item(n, _)) => match &self.inline.items[*n] {
                Item::Open { .. } | Item::Close { .. } => p.width != 0.0,
                Item::Moved { .. } => false,
                _ => true,
            },
            _ => true,
        };
        let has_line = line.pieces.iter().any(real);
        let has_text = line
            .pieces
            .iter()
            .any(|p| !matches!(p.kind, PieceKind::Item));

        // Heights: each thing with respect to the baseline of its group.
        let (up, below) = e.line_box(style);
        let mut groups = vec![Group {
            top: -up,
            bottom: below,
            at: Place::Root,
        }];
        // In quirks mode, an empty strut does not make the line higher. A break is as high as its text.
        let has_break = line.pieces.iter().any(|p| match &self.units.list[p.unit] {
            Unit::Item(n, _) => matches!(self.inline.items[*n], Item::Break { .. }),
            Unit::Text { .. } => false,
        });
        let has_picture = line.pieces.iter().any(|p| match &self.units.list[p.unit] {
            Unit::Item(n, _) => matches!(self.inline.items[*n], Item::Atomic { .. }),
            Unit::Text { .. } => false,
        });
        if e.tree.quirks && !has_text && (has_picture || !has_break) {
            (groups[0].top, groups[0].bottom) = (f32::MAX, f32::MIN);
        }
        let mut levels = vec![Level {
            id: None,
            shift: 0.0,
            group: 0,
            index: usize::MAX,
        }];
        let mut inlines: Vec<InlineBox> = vec![];
        // Those that come open from the line above.
        for id in self.open_before(line.pieces.first().map_or(0, |p| p.unit)) {
            self.open(id, false, 0, &mut levels, &mut groups, &mut inlines);
        }
        let mut drawn: Vec<Drawn> = vec![];
        let count = line.pieces.len();
        for (i, p) in line.pieces.iter().enumerate() {
            let top = levels.last()?;
            let here = Drawn {
                piece: i,
                shift: top.shift,
                group: top.group,
                parent: (top.index != usize::MAX).then_some(top.index),
            };
            match &self.units.list[p.unit] {
                Unit::Text { item, shaped, .. } => {
                    // A letter from another font can be taller than those of its own.
                    if let Some(t) = self.inline.text_item(*item)
                        && crate::flow::line_height(&t.style).is_none()
                    {
                        let font = e.font(&t.style);
                        for r in &shaped.runs {
                            if font.primary().is_some_and(|f| f.gfx_id() == r.font().id) {
                                continue;
                            }
                            let m = r.metrics();
                            let g = &mut groups[here.group];
                            g.top = g.top.min(here.shift - m.ascent);
                            g.bottom = g.bottom.max(here.shift + m.descent);
                        }
                    }
                    drawn.push(here);
                }
                Unit::Item(n, _) => match &self.inline.items[*n] {
                    Item::Open { id, edge, .. } => {
                        self.open(*id, *edge, i, &mut levels, &mut groups, &mut inlines);
                    }
                    Item::Close { edge, .. } => {
                        if levels.len() > 1
                            && let Some(l) = levels.pop()
                        {
                            inlines[l.index].to = i;
                            inlines[l.index].last = *edge;
                        }
                    }
                    Item::Atomic { id, .. } => {
                        let Some((o, m)) = self.sizes.get(id) else {
                            continue;
                        };
                        let (above, under) = atomic_extent(e, *id, o, m);
                        let parent = top.id.map_or(style, |b| e.style(b));
                        let (shift, group) = self.align(
                            &e.style(*id).layout.vertical_align,
                            parent,
                            e.style(*id),
                            (top.shift, top.group),
                            (above, under),
                            &mut groups,
                        );
                        drawn.push(Drawn {
                            shift,
                            group,
                            ..here
                        });
                    }
                    Item::Moved { id, float, .. } => {
                        if !float {
                            pending.push((*id, i));
                        }
                    }
                    Item::Break { .. } | Item::Text(_) => {}
                },
            }
        }
        for l in levels.iter().skip(1) {
            inlines[l.index].to = count.saturating_sub(1);
        }
        let height_of = |g: &Group| (g.bottom - g.top).max(0.0);
        let most = |at: Place| {
            groups
                .iter()
                .filter(|g| g.at == at)
                .map(height_of)
                .fold(0.0, f32::max)
        };
        let (root, tops, bottoms) = (height_of(&groups[0]), most(Place::Top), most(Place::Bottom));
        let height = if has_line {
            root.max(tops).max(bottoms)
        } else {
            0.0
        };
        let extra = if bottoms > root.max(tops) {
            height - root
        } else {
            0.0
        };
        let root_top = if groups[0].top == f32::MAX {
            0.0
        } else {
            groups[0].top
        };
        let baseline = if has_line { extra - root_top } else { 0.0 };
        let base_of = |g: usize| match groups[g].at {
            Place::Root => baseline,
            Place::Top => -groups[g].top,
            Place::Bottom => height - groups[g].bottom,
        };

        // Widths: alignment and justification.
        let rtl = self.units.rtl;
        let free = room - solid - indent;
        let align = self.alignment(style, last, rtl);
        let mut stretch = 0.0;
        if align == Side::Justify && free > 0.0 {
            let gaps: usize = line.pieces.iter().map(|p| self.gaps(p)).sum();
            if gaps > 0 {
                stretch = free / gaps as f32;
            }
        }
        for p in &mut line.pieces {
            p.width += stretch * self.gaps(p) as f32;
        }
        let mut x = match align {
            Side::Left => 0.0,
            Side::Right => free,
            Side::Center => free.max(0.0) / 2.0,
            Side::Justify if rtl && stretch == 0.0 => free,
            Side::Justify => 0.0,
        };
        // What does not fit sticks out by the end.
        if !rtl {
            x += indent;
            if align == Side::Right && free < 0.0 {
                x = indent;
            }
        }
        let order = self.order(&line);
        let mut xs = vec![0.0; count];
        for i in order {
            xs[i] = x;
            x += line.pieces[i].width;
        }

        // Fragments: those of the inlines first, in the order of the document, and each one inside the closest one that
        // is painted apart.
        let mut children: Vec<(FragId, Point)> = vec![];
        let mut frags: Vec<Option<(FragId, Point)>> = vec![];
        let mut inside: Vec<Vec<(FragId, Point)>> = vec![];
        let holder =
            |mut p: Option<usize>, inlines: &[InlineBox], frags: &[Option<(FragId, Point)>]| {
                while let Some(i) = p {
                    if frags[i].is_some() && is_layer(e, inlines[i].id) {
                        return Some(i);
                    }
                    p = inlines[i].parent;
                }
                None
            };
        let mut sequence: Vec<(usize, bool, usize)> = inlines
            .iter()
            .enumerate()
            .map(|(n, b)| (b.from, false, n))
            .chain(drawn.iter().enumerate().map(|(n, d)| (d.piece, true, n)))
            .collect();
        sequence.sort_by_key(|s| (s.0, s.1, s.2));
        // Where each inline goes from its natural place, with all that it carries.
        let mut offsets: Vec<Point> = vec![];
        for (_, is_piece, n) in sequence {
            if !is_piece {
                let b = &inlines[n];
                let s = e.style(b.id);
                let f = e.frame(b.id, self.base);
                let m = *e.font(s).metrics();
                let base = base_of(b.group) + b.shift;
                let (mut l, mut r) = (f32::MAX, f32::MIN);
                for i in b.from..=b.to {
                    l = l.min(xs[i]);
                    r = r.max(xs[i] + line.pieces[i].width);
                }
                if count == 0 {
                    (l, r) = (x, x);
                }
                let own_rtl = crate::flow::is_rtl(s);
                let (has_l, has_r) = if own_rtl {
                    (b.last, b.first)
                } else {
                    (b.first, b.last)
                };
                let mut border = f.border;
                let mut padding = f.padding;
                if has_l {
                    l += f.margin[LEFT];
                } else {
                    (border[LEFT], padding[LEFT]) = (0.0, 0.0);
                }
                if has_r {
                    r -= f.margin[RIGHT];
                } else {
                    (border[RIGHT], padding[RIGHT]) = (0.0, 0.0);
                }
                let above = m.ascent + border[TOP] + padding[TOP];
                let under = m.descent + border[BOTTOM] + padding[BOTTOM];
                let mut frag = Fragment::new(
                    b.id,
                    Body::Inline {
                        first: b.first,
                        last: b.last,
                    },
                    Size {
                        width: (r - l).max(0.0),
                        height: above + under,
                    },
                );
                (frag.border, frag.padding) = (border, padding);
                let mut own = relative(e, b.id, self.base, self.base_height);
                if let Some(p) = b.parent {
                    own.x += offsets[p].x;
                    own.y += offsets[p].y;
                }
                while offsets.len() <= n {
                    offsets.push(Point::default());
                    frags.push(None);
                    inside.push(vec![]);
                }
                offsets[n] = own;
                let p = Point {
                    x: l + own.x,
                    y: base - above + own.y,
                };
                let id = e.add(frag);
                match holder(b.parent, &inlines, &frags) {
                    Some(h) => {
                        let q = frags[h].map_or(Point::default(), |f| f.1);
                        inside[h].push((
                            id,
                            Point {
                                x: p.x - q.x,
                                y: p.y - q.y,
                            },
                        ));
                    }
                    None => children.push((id, p)),
                }
                frags[n] = Some((id, p));
                continue;
            }
            let d = &drawn[n];
            let piece = &line.pieces[d.piece];
            let base = base_of(d.group) + d.shift;
            let offset = d.parent.map_or(Point::default(), |p| offsets[p]);
            let x = xs[d.piece] + offset.x;
            let made = match (&self.units.list[piece.unit], &piece.kind) {
                (
                    Unit::Text {
                        item,
                        range,
                        shaped,
                        level,
                        ..
                    },
                    PieceKind::Text { range: r, hyphen },
                ) => {
                    let Some(t) = self.inline.text_item(*item) else {
                        continue;
                    };
                    let font = e.font(&t.style);
                    let m = font.metrics();
                    let text = TextPiece {
                        owner: self.id,
                        item: *item,
                        shaped: shaped.clone(),
                        base: range.start,
                        range: r.clone(),
                        rtl: level % 2 == 1,
                        stretch,
                        tail: hyphen.then(|| font.shape("‐", false)),
                        baseline: m.ascent,
                    };
                    let size = Size {
                        width: piece.width,
                        height: m.ascent + m.descent,
                    };
                    let id = t.parent.unwrap_or(self.id);
                    let f = Fragment::new(id, Body::Text(Arc::new(text)), size);
                    let y = base - m.ascent + offset.y;
                    (e.add(f), Point { x, y })
                }
                (Unit::Item(n, _), _) => {
                    let Item::Atomic { id, .. } = &self.inline.items[*n] else {
                        continue;
                    };
                    let Some((o, m)) = self.sizes.get(id) else {
                        continue;
                    };
                    let (above, _) = atomic_extent(e, *id, o, m);
                    let r = relative(e, *id, self.base, self.base_height);
                    let p = Point {
                        x: x + m[LEFT] + r.x,
                        y: base - above + m[TOP] + offset.y + r.y,
                    };
                    (o.frag, p)
                }
                _ => continue,
            };
            match holder(d.parent, &inlines, &frags) {
                Some(h) => {
                    let q = frags[h].map_or(Point::default(), |f| f.1);
                    let p = Point {
                        x: made.1.x - q.x,
                        y: made.1.y - q.y,
                    };
                    inside[h].push((made.0, p));
                }
                None => children.push(made),
            }
        }
        for (f, list) in frags.iter().zip(inside) {
            if let Some((id, _)) = f
                && !list.is_empty()
            {
                e.change(*id, |f| f.children.extend(list));
            }
        }
        // An atomic is laid out once, but what waited in it hangs from the line.
        let mut waiting = vec![];
        for d in &drawn {
            if let Unit::Item(n, _) = &self.units.list[line.pieces[d.piece].unit]
                && let Item::Atomic { id, .. } = &self.inline.items[*n]
                && let Some((o, m)) = self.sizes.get(id)
            {
                let (above, _) = atomic_extent(e, *id, o, m);
                let r = relative(e, *id, self.base, self.base_height);
                let by = Point {
                    x: xs[d.piece] + m[LEFT] + r.x,
                    y: base_of(d.group) + d.shift - above + m[TOP] + r.y,
                };
                waiting.extend(o.pending.iter().map(|p| moved(*p, by)));
            }
        }
        for (id, i) in pending {
            // What was a block goes below the line if there is already something in it.
            let b = e.get(id);
            let after = line.pieces[..i].iter().any(real);
            let at = if b.style.layout.inline_before {
                Point { x: xs[i], y: 0.0 }
            } else {
                Point {
                    x: if rtl { room } else { 0.0 },
                    y: if after { height } else { 0.0 },
                }
            };
            waiting.push(Pending {
                id,
                at,
                anchor: (f32::from(u8::from(rtl)), 0.0),
            });
        }
        if !has_line && children.is_empty() && waiting.is_empty() {
            return None;
        }
        let ellipsis = cut
            || (style.layout.text_overflow != TextOverflow::Clip
                && !matches!(style.layout.overflow_x, Overflow::Visible)
                && solid + indent > room + 0.5);
        if ellipsis {
            self.shorten(&mut children, room, style, baseline);
        }
        let size = Size {
            width: room,
            height,
        };
        let mut frag = Fragment::new(self.id, Body::Line, size);
        frag.children = children;
        Some((e.add(frag), height, baseline, waiting))
    }

    /// Takes away the spaces at the end, and says how wide what is left is.
    fn trim_end(&self, line: &mut Line) -> f32 {
        for p in line.pieces.iter_mut().rev() {
            match (&mut p.kind, &self.units.list[p.unit]) {
                (PieceKind::Item, Unit::Item(n, _)) => {
                    if matches!(self.inline.items[*n], Item::Atomic { .. }) {
                        break;
                    }
                }
                (
                    PieceKind::Text { range, .. },
                    Unit::Text {
                        item,
                        shaped,
                        range: unit,
                        ..
                    },
                ) => {
                    let Some(t) = self.inline.text_item(*item) else {
                        break;
                    };
                    let mut end = range.start + trimmed(&self.inline.text[range.clone()]);
                    if !hangs(&t.style) {
                        end = range.end;
                    }
                    let all = range.len();
                    if end < range.end {
                        let cut = shaped.advance_to(range.end - unit.start)
                            - shaped.advance_to(end - unit.start);
                        p.width -= cut;
                        if collapses(&t.style) {
                            range.end = end;
                        }
                    }
                    if end > range.start || all == 0 {
                        break;
                    }
                }
                _ => break,
            }
        }
        line.pieces.iter().map(|p| p.width).sum()
    }

    /// The inlines that are open before a unit.
    fn open_before(&self, unit: usize) -> Vec<BoxId> {
        let mut open = vec![];
        for u in &self.units.list[..unit] {
            if let Unit::Item(n, _) = u {
                match &self.inline.items[*n] {
                    Item::Open { id, .. } => open.push(*id),
                    Item::Close { .. } => {
                        open.pop();
                    }
                    _ => {}
                }
            }
        }
        open
    }

    fn open(
        &self,
        id: BoxId,
        first: bool,
        from: usize,
        levels: &mut Vec<Level>,
        groups: &mut Vec<Group>,
        inlines: &mut Vec<InlineBox>,
    ) {
        let Some(top) = levels.last() else { return };
        let e = self.e;
        let s = e.style(id);
        let parent = top.id.map_or(e.style(self.id), |b| e.style(b));
        let (up, below) = e.line_box(s);
        let (shift, group) = self.align(
            &s.layout.vertical_align,
            parent,
            s,
            (top.shift, top.group),
            (up, below),
            groups,
        );
        inlines.push(InlineBox {
            id,
            from,
            to: from,
            first,
            last: false,
            shift,
            group,
            parent: (top.index != usize::MAX).then_some(top.index),
        });
        levels.push(Level {
            id: Some(id),
            shift,
            group,
            index: inlines.len() - 1,
        });
    }

    /// Where the baseline of something goes, and makes room for it in its group.
    fn align(
        &self,
        how: &VerticalAlign,
        parent: &ComputedStyle,
        own: &ComputedStyle,
        (shift, group): (f32, usize),
        (above, under): (f32, f32),
        groups: &mut Vec<Group>,
    ) -> (f32, usize) {
        let font = self.e.font(parent);
        let m = font.metrics();
        let size = parent.font.size;
        let at = match how {
            VerticalAlign::Baseline => 0.0,
            VerticalAlign::Sub => (size / 5.0 + 1.0).floor(),
            VerticalAlign::Super => -(size / 3.0 + 1.0).floor(),
            VerticalAlign::TextTop => above - m.ascent,
            VerticalAlign::TextBottom => m.descent - under,
            VerticalAlign::Middle => (above - under) / 2.0 - m.x_height / 2.0,
            VerticalAlign::Length(l) => {
                let base = crate::flow::line_height(own)
                    .unwrap_or_else(|| self.e.font(own).metrics().line_height());
                -l.resolve(base)
            }
            VerticalAlign::Top | VerticalAlign::Bottom => {
                groups.push(Group {
                    top: -above,
                    bottom: under,
                    at: if *how == VerticalAlign::Top {
                        Place::Top
                    } else {
                        Place::Bottom
                    },
                });
                return (0.0, groups.len() - 1);
            }
        };
        let shift = shift + at;
        let g = &mut groups[group];
        g.top = g.top.min(shift - above);
        g.bottom = g.bottom.max(shift + under);
        (shift, group)
    }

    /// Spaces that `justify` can make wider.
    fn gaps(&self, p: &Piece) -> usize {
        match &p.kind {
            PieceKind::Text { range, .. } => spaces(&self.inline.text[range.clone()]),
            _ => 0,
        }
    }

    fn alignment(&self, style: &ComputedStyle, last: bool, rtl: bool) -> Side {
        let (start, end) = if rtl {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
        let normal = match style.text.align {
            TextAlign::Start | TextAlign::MatchParent => start,
            TextAlign::End => end,
            TextAlign::Left | TextAlign::LegacyLeft => Side::Left,
            TextAlign::Right | TextAlign::LegacyRight => Side::Right,
            TextAlign::Center | TextAlign::LegacyCenter => Side::Center,
            TextAlign::Justify => Side::Justify,
        };
        if !last {
            return normal;
        }
        match style.text.align_last {
            TextAlignLast::Auto if normal == Side::Justify => start,
            TextAlignLast::Auto | TextAlignLast::MatchParent => normal,
            TextAlignLast::Start => start,
            TextAlignLast::End => end,
            TextAlignLast::Left => Side::Left,
            TextAlignLast::Right => Side::Right,
            TextAlignLast::Center => Side::Center,
            TextAlignLast::Justify => Side::Justify,
        }
    }

    /// The pieces from left to right.
    fn order(&self, line: &Line) -> Vec<usize> {
        let level = |p: &Piece| match &self.units.list[p.unit] {
            Unit::Text { level, .. } => *level,
            Unit::Item(_, l) => *l,
        };
        let levels: Vec<u8> = line.pieces.iter().map(level).collect();
        if levels.iter().all(|l| *l == 0) {
            return (0..levels.len()).collect();
        }
        lb_text::reorder(&levels)
    }

    /// `text-overflow`: takes out what does not fit with the points, and puts them.
    fn shorten(
        &self,
        children: &mut Vec<(FragId, Point)>,
        room: f32,
        style: &ComputedStyle,
        baseline: f32,
    ) {
        let e = self.e;
        let mark = match &style.layout.text_overflow {
            TextOverflow::Text(t) => t.clone(),
            _ => "…".into(),
        };
        let font = e.font(style);
        let shaped = font.shape(&mark, false);
        let limit = (room - shaped.width).max(0.0);
        let mut end = 0.0f32;
        let mut keep = vec![];
        for (id, p) in children.iter() {
            let (is_text, width) = {
                let f = e.frag(*id);
                (matches!(f.body, Body::Text(_)), f.size.width)
            };
            if p.x + width <= limit + 0.01 {
                end = end.max(p.x + width);
                keep.push((*id, *p));
            } else if is_text && p.x < limit {
                let mut right = p.x;
                e.change(*id, |f| {
                    let w = f.size.width;
                    if let Body::Text(t) = &mut f.body
                        && !t.rtl
                    {
                        let t = Arc::make_mut(t);
                        use lb_text::unicode_segmentation::UnicodeSegmentation;
                        let text = &self.inline.text;
                        let r = t.range.clone();
                        let mut to = r.start;
                        for (i, g) in text[r.clone()].grapheme_indices(true) {
                            let b = r.start + i + g.len();
                            if p.x + t.x_of(b, text, w) > limit {
                                break;
                            }
                            to = b;
                        }
                        let x = t.x_of(to, text, w);
                        t.range.end = to;
                        t.tail = None;
                        f.size.width = x;
                        right = p.x + x;
                    }
                });
                end = end.max(right);
                keep.push((*id, *p));
            } else if !is_text && matches!(e.frag(*id).body, Body::Inline { .. }) {
                e.change(*id, |f| {
                    f.size.width = f.size.width.min((limit - p.x).max(0.0))
                });
                keep.push((*id, *p));
            }
        }
        let m = font.metrics();
        let text = TextPiece {
            owner: self.id,
            item: usize::MAX,
            shaped: font.shape("", false),
            base: 0,
            range: 0..0,
            rtl: false,
            stretch: 0.0,
            baseline: m.ascent,
            tail: Some(shaped.clone()),
        };
        let size = Size {
            width: shaped.width,
            height: m.ascent + m.descent,
        };
        let f = Fragment::new(self.id, Body::Text(Arc::new(text)), size);
        let at = Point {
            x: end,
            y: baseline - m.ascent,
        };
        keep.push((e.add(f), at));
        *children = keep;
    }
}

/// It is painted as one piece, so what is inside hangs from it.
pub fn is_layer(e: &Flow, id: BoxId) -> bool {
    let s = e.style(id);
    s.is_positioned() || s.is_stacking_context(false)
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Center,
    Justify,
}

/// Above and below the baseline, with margins.
fn atomic_extent(e: &Flow, id: BoxId, o: &Out, m: &[f32; 4]) -> (f32, f32) {
    let b = e.get(id);
    let all = o.size.height + down(m);
    let baseline = match b.kind {
        Kind::Replaced(_) => o.last_baseline,
        // One that is cut has its baseline at its bottom edge.
        Kind::Block if crate::flow::scrolls(b) => None,
        Kind::Block => o.last_baseline,
        _ => o.first_baseline,
    };
    let above = baseline.map_or(all, |b| m[TOP] + b);
    (above, all - above)
}
