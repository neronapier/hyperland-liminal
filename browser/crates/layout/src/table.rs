//! Tables: which cell goes where, how wide each column is and how high each row.
use crate::{
    Size,
    block::relative,
    flow::{
        BOTTOM, Edges, Finished, Flow, Frame, LEFT, MinMax, Out, RIGHT, Space, Strut, TOP, across,
        border_widths, down, is_rtl, moved,
    },
    fragment::{Body, FragId, Fragment},
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::style::{
    self, BorderCollapse, BorderStyle, CaptionSide, Display, TableLayout, VerticalAlign,
};
use lb_gfx::{Point, Rect};
use std::rc::Rc;

/// More than this many squares are not looked at one by one.
const MOST_SQUARES: usize = 2_000_000;
const MOST_COLUMNS: usize = 10_000;

#[derive(Clone, Copy, Debug)]
struct Cell {
    id: BoxId,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
}

struct Row {
    id: BoxId,
    /// In `groups`.
    group: Option<usize>,
}

struct Group {
    id: BoxId,
    rows: std::ops::Range<usize>,
}

/// One of the lines of `border-collapse`, and who decides it.
#[derive(Clone, Copy)]
struct Edge {
    width: f32,
    style: BorderStyle,
    owner: BoxId,
    side: usize,
}

pub struct Grid {
    captions: Vec<BoxId>,
    cells: Vec<Cell>,
    rows: Vec<Row>,
    groups: Vec<Group>,
    /// The `<col>` or, if there is none, its group.
    columns: Vec<Option<BoxId>>,
    /// Boxes of columns and groups with the ones they take.
    column_boxes: Vec<(BoxId, std::ops::Range<usize>)>,
    collapse: bool,
    /// By rows: above each cell, and to its left.
    flat: Vec<Option<Edge>>,
    tall: Vec<Option<Edge>>,
    /// Half of the outer lines.
    border: Edges,
}

pub fn number(e: &Flow, id: BoxId, name: &str) -> Option<usize> {
    let n = e.get(id).node?;
    e.document.element(n)?.attribute(name)?.trim().parse().ok()
}

/// With `border-collapse`, half of the lines are of the cells and of the table.
pub fn share_lines(e: &Flow, id: BoxId) {
    if e.style(id).text.border_collapse == BorderCollapse::Collapse {
        grid_of(e, id);
    }
}

fn grid_of(e: &Flow, id: BoxId) -> Rc<Grid> {
    if let Some(g) = e.tables.borrow().get(&id) {
        return g.clone();
    }
    let g = Rc::new(build(e, id));
    if g.collapse {
        e.memo(id, |m| m.collapsed = Some(g.border));
        for c in &g.cells {
            e.memo(c.id, |m| m.collapsed = Some(g.around(c)));
        }
    }
    e.tables.borrow_mut().insert(id, g.clone());
    g
}

fn build(e: &Flow, id: BoxId) -> Grid {
    let s = e.style(id);
    let mut g = Grid {
        captions: vec![],
        cells: vec![],
        rows: vec![],
        groups: vec![],
        columns: vec![],
        column_boxes: vec![],
        collapse: s.text.border_collapse == BorderCollapse::Collapse,
        flat: vec![],
        tall: vec![],
        border: [0.0; 4],
    };
    let mut sections: Vec<(u8, BoxId)> = vec![];
    let (mut head, mut foot) = (false, false);
    for k in &e.get(id).children {
        let b = e.get(*k);
        match b.kind {
            Kind::Caption => g.captions.push(*k),
            Kind::Column | Kind::ColumnGroup => {
                let from = g.columns.len();
                let room = MOST_COLUMNS - from;
                if b.children.is_empty() {
                    let n = number(e, *k, "span").unwrap_or(1).clamp(1, 1000).min(room);
                    g.columns.extend((0..n).map(|_| Some(*k)));
                } else {
                    for c in &b.children {
                        let at = g.columns.len();
                        let n = number(e, *c, "span").unwrap_or(1).clamp(1, 1000);
                        let n = n.min(MOST_COLUMNS - at);
                        g.columns.extend((0..n).map(|_| Some(*c)));
                        g.column_boxes.push((*c, at..at + n));
                    }
                }
                g.column_boxes.push((*k, from..g.columns.len()));
            }
            // Only the first header goes at the top, and only the first footer at the bottom.
            Kind::RowGroup => sections.push(match b.style.layout.display {
                Display::TableHeaderGroup if !std::mem::replace(&mut head, true) => (0, *k),
                Display::TableFooterGroup if !std::mem::replace(&mut foot, true) => (2, *k),
                _ => (1, *k),
            }),
            Kind::Row => sections.push((1, *k)),
            _ => {}
        }
    }
    sections.sort_by_key(|s| s.0);
    let mut at = 0;
    while at < sections.len() {
        let k = sections[at].1;
        let start = g.rows.len();
        let grouped = e.get(k).kind == Kind::RowGroup;
        if grouped {
            for r in e
                .get(k)
                .children
                .iter()
                .filter(|r| e.get(**r).kind == Kind::Row)
            {
                g.rows.push(Row {
                    id: *r,
                    group: Some(g.groups.len()),
                });
            }
            g.groups.push(Group {
                id: k,
                rows: start..g.rows.len(),
            });
            at += 1;
        } else {
            // Rows without a group go together with those beside them.
            while at < sections.len() && e.get(sections[at].1).kind == Kind::Row {
                g.rows.push(Row {
                    id: sections[at].1,
                    group: None,
                });
                at += 1;
            }
        }
        let end = g.rows.len();
        // For each column, up to which row it is taken by a cell from above.
        let mut taken: Vec<usize> = vec![];
        for r in start..end {
            let mut col = 0;
            for c in &e.get(g.rows[r].id).children {
                if e.get(*c).kind != Kind::Cell {
                    continue;
                }
                while taken.get(col).is_some_and(|t| *t > r) {
                    col += 1;
                }
                if col >= MOST_COLUMNS {
                    break;
                }
                let cols = number(e, *c, "colspan").unwrap_or(1);
                let cols = if cols == 0 { 1 } else { cols.min(1000) }.min(MOST_COLUMNS - col);
                let rows = match number(e, *c, "rowspan") {
                    Some(0) => end - r,
                    n => n.unwrap_or(1).min(end - r),
                };
                if taken.len() < col + cols {
                    taken.resize(col + cols, 0);
                }
                taken[col..col + cols].fill(r + rows);
                g.cells.push(Cell {
                    id: *c,
                    row: r,
                    col,
                    rows,
                    cols,
                });
                col += cols;
            }
        }
    }
    let most = g.cells.iter().map(|c| c.col + c.cols).max().unwrap_or(0);
    if g.columns.len() < most {
        g.columns.resize(most, None);
    }
    if g.collapse {
        if (g.rows.len() + 1) * (g.columns.len() + 1) > MOST_SQUARES {
            g.collapse = false;
        } else {
            g.collapse_borders(e, id);
        }
    }
    g
}

/// The one that is seen of two that meet, by CSS 2 §17.6.2.1. The first one has preference if they are equal.
fn stronger(a: Option<Edge>, b: Option<Edge>) -> Option<Edge> {
    let (Some(x), Some(y)) = (a, b) else {
        return a.or(b);
    };
    let rank = |s: BorderStyle| match s {
        BorderStyle::None => 0,
        BorderStyle::Inset => 1,
        BorderStyle::Groove => 2,
        BorderStyle::Outset => 3,
        BorderStyle::Ridge => 4,
        BorderStyle::Dotted => 5,
        BorderStyle::Dashed => 6,
        BorderStyle::Solid => 7,
        BorderStyle::Double => 8,
        BorderStyle::Hidden => 9,
    };
    if x.style == BorderStyle::Hidden {
        return a;
    }
    if y.style == BorderStyle::Hidden {
        return b;
    }
    let (kx, ky) = ((x.width, rank(x.style)), (y.width, rank(y.style)));
    if ky.partial_cmp(&kx) == Some(std::cmp::Ordering::Greater) {
        b
    } else {
        a
    }
}

impl Grid {
    fn collapse_borders(&mut self, e: &Flow, table: BoxId) {
        let (rows, cols) = (self.rows.len(), self.columns.len());
        let edge = |id: BoxId, side: usize| {
            let s = e.style(id);
            let style = *s.border.style.array()[side];
            (style != BorderStyle::None).then(|| Edge {
                width: border_widths(s)[side],
                style,
                owner: id,
                side,
            })
        };
        self.flat = vec![None; (rows + 1) * cols];
        self.tall = vec![None; rows * (cols + 1)];
        let (flat, tall) = (&mut self.flat, &mut self.tall);
        let put = |v: &mut Option<Edge>, new: Option<Edge>| *v = stronger(*v, new);
        // From the one with the most preference to the one with the least: between two cells, the one above or to the
        // left. The inside of a cell with several squares
        // has no lines.
        for c in &self.cells {
            for x in c.col..c.col + c.cols {
                put(&mut flat[(c.row + c.rows) * cols + x], edge(c.id, BOTTOM));
            }
            for y in c.row..c.row + c.rows {
                put(
                    &mut tall[y * (cols + 1) + c.col + c.cols],
                    edge(c.id, RIGHT),
                );
            }
        }
        for c in &self.cells {
            for x in c.col..c.col + c.cols {
                put(&mut flat[c.row * cols + x], edge(c.id, TOP));
            }
            for y in c.row..c.row + c.rows {
                put(&mut tall[y * (cols + 1) + c.col], edge(c.id, LEFT));
            }
        }
        let mut inner_flat = vec![false; flat.len()];
        let mut inner_tall = vec![false; tall.len()];
        for c in &self.cells {
            for y in c.row + 1..c.row + c.rows {
                inner_flat[y * cols + c.col..y * cols + c.col + c.cols].fill(true);
            }
            for y in c.row..c.row + c.rows {
                let from = y * (cols + 1) + c.col;
                inner_tall[from + 1..from + c.cols].fill(true);
            }
        }
        let mut area = |id: BoxId, r: std::ops::Range<usize>, c: std::ops::Range<usize>| {
            if r.is_empty() || c.is_empty() {
                return;
            }
            for x in c.clone() {
                for (y, side) in [(r.start, TOP), (r.end, BOTTOM)] {
                    if !inner_flat[y * cols + x] {
                        put(&mut flat[y * cols + x], edge(id, side));
                    }
                }
            }
            for y in r {
                for (x, side) in [(c.start, LEFT), (c.end, RIGHT)] {
                    if !inner_tall[y * (cols + 1) + x] {
                        put(&mut tall[y * (cols + 1) + x], edge(id, side));
                    }
                }
            }
        };
        for (n, r) in self.rows.iter().enumerate() {
            area(r.id, n..n + 1, 0..cols);
        }
        for g in &self.groups {
            area(g.id, g.rows.clone(), 0..cols);
        }
        for (id, r) in &self.column_boxes {
            area(*id, 0..rows, r.clone());
        }
        area(table, 0..rows, 0..cols);
        let most = |l: &mut dyn Iterator<Item = &Option<Edge>>| {
            l.flatten().map(|e| e.width).fold(0.0, f32::max) / 2.0
        };
        self.border = if rows == 0 || cols == 0 {
            border_widths(e.style(table))
        } else {
            [
                most(&mut flat[..cols].iter()),
                most(&mut tall.iter().skip(cols).step_by(cols + 1)),
                most(&mut flat[rows * cols..].iter()),
                most(&mut tall.iter().step_by(cols + 1)),
            ]
        };
    }

    /// Half of the lines around a cell.
    fn around(&self, c: &Cell) -> Edges {
        let cols = self.columns.len();
        let flat = |y: usize| {
            self.flat[y * cols + c.col..y * cols + c.col + c.cols]
                .iter()
                .flatten()
                .map(|e| e.width)
                .fold(0.0, f32::max)
                / 2.0
        };
        let tall = |x: usize| {
            (c.row..c.row + c.rows)
                .filter_map(|y| self.tall[y * (cols + 1) + x])
                .map(|e| e.width)
                .fold(0.0, f32::max)
                / 2.0
        };
        [
            flat(c.row),
            tall(c.col + c.cols),
            flat(c.row + c.rows),
            tall(c.col),
        ]
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct Column {
    min: f32,
    max: f32,
    fixed: Option<f32>,
    /// From 0 to 1.
    percent: Option<f32>,
}

fn spacing(e: &Flow, id: BoxId, g: &Grid) -> (f32, f32) {
    if g.collapse {
        return (0.0, 0.0);
    }
    let s = &e.style(id).text.border_spacing;
    (s.0.resolve(0.0).max(0.0), s.1.resolve(0.0).max(0.0))
}

/// What a width asks for: with border, or a percentage.
fn asked(e: &Flow, id: BoxId, inner: f32) -> (Option<f32>, Option<f32>) {
    let l = &e.style(id).layout;
    match &l.width {
        style::Size::Length(v) if v.has_percent() => (None, Some((v.resolve(1.0)).clamp(0.0, 1.0))),
        style::Size::Length(v) => {
            let v = v.resolve(0.0);
            let v = if l.box_sizing == style::BoxSizing::ContentBox {
                v + inner
            } else {
                v.max(inner)
            };
            (Some(v), None)
        }
        _ => (None, None),
    }
}

async fn columns<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, g: Rc<Grid>) -> Vec<Column> {
    let mut out = vec![Column::default(); g.columns.len()];
    let gap = spacing(e, id, &g).0;
    for (n, k) in g.columns.iter().enumerate() {
        if let Some(k) = k {
            let (fixed, percent) = asked(e, *k, 0.0);
            out[n].fixed = fixed;
            out[n].percent = percent;
        }
    }
    let mut wide: Vec<(Cell, MinMax, Option<f32>)> = vec![];
    for k in &g.cells {
        let size = c
            .call(crate::sizes::outer(e, c.clone(), k.id, 0.0, None))
            .await;
        let inner = across(&e.frame(k.id, 0.0).inner());
        let content = c
            .call(crate::sizes::content(e, c.clone(), k.id, None))
            .await
            .plus(inner);
        let (fixed, percent) = asked(e, k.id, inner);
        // Never narrower than its content, whatever it says.
        let min = content
            .min
            .max(if fixed.is_some() { 0.0 } else { size.min });
        let max = fixed.map_or(size.max, |f| f.max(min)).max(min);
        if k.cols == 1 {
            let o = &mut out[k.col];
            o.min = o.min.max(min);
            o.max = o.max.max(max);
            if let Some(f) = fixed {
                o.fixed = Some(o.fixed.unwrap_or(0.0).max(f.max(min)));
            }
            if let Some(p) = percent {
                o.percent = Some(o.percent.unwrap_or(0.0).max(p));
            }
        } else {
            wide.push((*k, MinMax { min, max }, percent));
        }
    }
    for o in &mut out {
        if let Some(f) = o.fixed {
            o.max = f.max(o.min);
        }
        // They are placed in whole pixels, and a word must not lose half of one.
        (o.min, o.max) = (o.min.ceil(), o.max.max(o.min).ceil());
    }
    wide.sort_by_key(|w| w.0.cols);
    for (k, size, percent) in wide {
        let range = k.col..k.col + k.cols;
        let gaps = gap * (k.cols - 1) as f32;
        if let Some(p) = percent {
            let have: f32 = out[range.clone()].iter().filter_map(|c| c.percent).sum();
            let without: Vec<usize> = range
                .clone()
                .filter(|n| out[*n].percent.is_none())
                .collect();
            let total: f32 = without.iter().map(|n| out[*n].max).sum();
            for n in &without {
                let share = if total > 0.0 {
                    out[*n].max / total
                } else {
                    1.0 / without.len() as f32
                };
                out[*n].percent = Some((p - have).max(0.0) * share);
            }
        }
        // The columns without a width of their own give way first.
        let free = |out: &[Column]| {
            let v: Vec<usize> = range
                .clone()
                .filter(|n| out[*n].fixed.is_none() && out[*n].percent.is_none())
                .collect();
            if v.is_empty() {
                range.clone().collect()
            } else {
                v
            }
        };
        for least in [true, false] {
            let of = |c: &Column| if least { c.min } else { c.max };
            let have: f32 = out[range.clone()].iter().map(of).sum();
            let extra = if least { size.min } else { size.max } - gaps - have;
            if extra <= 0.0 {
                continue;
            }
            let who = free(&out);
            let total: f32 = who.iter().map(|n| out[*n].max).sum();
            for n in &who {
                let share = if total > 0.0 {
                    out[*n].max / total
                } else {
                    1.0 / who.len() as f32
                };
                if least {
                    out[*n].min += extra * share;
                } else {
                    out[*n].max += extra * share;
                }
            }
        }
        for o in &mut out[range] {
            o.max = o.max.max(o.min);
        }
    }
    out
}

fn total(columns: &[Column], gaps: f32) -> MinMax {
    let min: f32 = columns.iter().map(|c| c.min).sum();
    let mut max: f32 = columns.iter().map(|c| c.max).sum();
    // As wide as needed for each percentage to be true.
    let mut left = 1.0f32;
    let mut others = 0.0;
    for c in columns {
        match c.percent {
            Some(p) => {
                let p = p.min(left);
                left -= p;
                if p > 0.0 {
                    max = max.max((c.max / p).min(1e6));
                }
            }
            None => others += c.max,
        }
    }
    if left < 1.0 && others > 0.0 {
        max = max.max((others / left.max(0.001)).min(1e6));
    }
    MinMax {
        min: min + gaps,
        max: max.max(min) + gaps,
    }
}

/// Of the content of the table, without its border.
pub async fn sizes<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId) -> MinMax {
    let g = grid_of(e, id);
    let list = c.call(columns(e, c.clone(), id, g.clone())).await;
    let gaps = spacing(e, id, &g).0 * (list.len() + usize::from(!list.is_empty())) as f32;
    let mut out = total(&list, gaps);
    for k in &g.captions {
        let w = c
            .call(crate::sizes::outer(e, c.clone(), *k, 0.0, None))
            .await;
        let inner = across(&e.frame(id, 0.0).inner());
        out.min = out.min.max(w.min - inner);
        out.max = out.max.max(out.min);
    }
    out
}

/// How wide each one is when there is `room` in all.
fn share(list: &[Column], room: f32) -> Vec<f32> {
    let n = list.len();
    if n == 0 {
        return vec![];
    }
    let mut left = 1.0f32;
    let percent: Vec<Option<f32>> = list
        .iter()
        .map(|c| {
            c.percent.map(|p| {
                let p = p.min(left);
                left -= p;
                (p * room).max(c.min)
            })
        })
        .collect();
    let guess = |level: u8| -> Vec<f32> {
        list.iter()
            .zip(&percent)
            .map(|(c, p)| match (p, c.fixed) {
                (Some(p), _) if level >= 1 => *p,
                (None, Some(_)) if level >= 2 => c.max,
                (None, None) if level >= 3 => c.max,
                _ => c.min,
            })
            .collect()
    };
    let sum = |v: &[f32]| v.iter().sum::<f32>();
    let mut low = guess(0);
    if room <= sum(&low) {
        return low;
    }
    for level in 1..4 {
        let high = guess(level);
        let (a, b) = (sum(&low), sum(&high));
        if b >= room {
            let t = if b > a { (room - a) / (b - a) } else { 0.0 };
            return low
                .iter()
                .zip(&high)
                .map(|(l, h)| l + (h - l) * t)
                .collect();
        }
        low = high;
    }
    // There is more than they want.
    let extra = room - sum(&low);
    let kind = |c: &Column| match (c.percent, c.fixed) {
        (Some(_), _) => 2,
        (_, Some(_)) => 1,
        _ => 0,
    };
    let who = (0..3)
        .find(|k| list.iter().any(|c| kind(c) == *k))
        .unwrap_or(0);
    let weight = |c: &Column| match who {
        _ if kind(c) != who => 0.0,
        2 => c.percent.unwrap_or(0.0),
        _ => c.max,
    };
    let all: f32 = list.iter().map(weight).sum();
    let count = list.iter().filter(|c| kind(c) == who).count() as f32;
    for (w, c) in low.iter_mut().zip(list) {
        *w += if all > 0.0 {
            extra * weight(c) / all
        } else if kind(c) == who {
            extra / count
        } else {
            0.0
        };
    }
    low
}

/// `table-layout: fixed`: only the columns and the first row count.
fn share_fixed(e: &Flow, g: &Grid, room: f32, gap: f32) -> Vec<f32> {
    let mut out: Vec<Option<f32>> = vec![None; g.columns.len()];
    for (n, k) in g.columns.iter().enumerate() {
        if let Some(k) = k {
            let (fixed, percent) = asked(e, *k, 0.0);
            out[n] = fixed.or(percent.map(|p| p * room));
        }
    }
    for c in g.cells.iter().take_while(|c| c.row == 0) {
        let inner = across(&e.frame(c.id, 0.0).inner());
        let (fixed, percent) = asked(e, c.id, inner);
        let own = e.style(c.id).layout.box_sizing == style::BoxSizing::ContentBox;
        let more = if own { inner } else { 0.0 };
        let Some(w) = fixed.or(percent.map(|p| p * room + more)) else {
            continue;
        };
        let each = (w - gap * (c.cols - 1) as f32).max(0.0) / c.cols as f32;
        for o in &mut out[c.col..c.col + c.cols] {
            o.get_or_insert(each);
        }
    }
    let used: f32 = out.iter().flatten().sum();
    let empty = out.iter().filter(|o| o.is_none()).count();
    let left = (room - used).max(0.0);
    if empty > 0 {
        return out
            .iter()
            .map(|o| o.unwrap_or(left / empty as f32))
            .collect();
    }
    let k = if used > 0.0 {
        (room / used).max(1.0)
    } else {
        1.0
    };
    out.iter().map(|o| o.unwrap_or(0.0) * k).collect()
}

fn vertical(v: &VerticalAlign) -> VerticalAlign {
    match v {
        VerticalAlign::Top | VerticalAlign::Middle | VerticalAlign::Bottom => v.clone(),
        _ => VerticalAlign::Baseline,
    }
}

/// If something in a cell has a height that is a part of that of the cell.
fn asks_height(e: &Flow, cell: BoxId) -> bool {
    let mut left = vec![cell];
    while let Some(b) = left.pop() {
        for c in &e.get(b).children {
            let k = e.get(*c);
            if matches!(&k.style.layout.height, style::Size::Length(l) if l.has_percent()) {
                return true;
            }
            // These are not there for whoever asks.
            if k.node.is_none() || k.kind == Kind::Inline {
                left.push(*c);
            }
        }
    }
    false
}

/// The row group being filled: which one, its rows and what waits to be placed.
type OpenGroup = (usize, Vec<(FragId, Point)>, Vec<crate::flow::Pending>);

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space) -> Out {
    let g = grid_of(e, id);
    let s = e.style(id);
    let f = e.frame(id, space.base);
    let i = f.inner();
    let (gx, gy) = spacing(e, id, &g);
    let n = g.columns.len();
    let gaps = gx * (n + usize::from(n > 0)) as f32;
    let width = {
        let w = c.call(e.width(c.clone(), id, space, f)).await;
        let least = c.call(sizes(e, c.clone(), id)).await.min + across(&i);
        let fixed =
            s.layout.table_layout == TableLayout::Fixed && s.layout.width != style::Size::Auto;
        if fixed {
            // The columns with a width of their own do not give way.
            let own = share_fixed(e, &g, 0.0, gx).iter().sum::<f32>();
            w.max(own + gaps + across(&i))
        } else {
            w.max(least)
        }
    };
    let inner = (width - across(&i)).max(0.0);
    let widths =
        if s.layout.table_layout == TableLayout::Fixed && s.layout.width != style::Size::Auto {
            share_fixed(e, &g, (inner - gaps).max(0.0), gx)
        } else {
            let list = c.call(columns(e, c.clone(), id, g.clone())).await;
            share(&list, (inner - gaps).max(0.0))
        };
    // To whole pixels, so that borders and backgrounds are sharp.
    let mut xs = vec![i[LEFT] + gx];
    let mut x = i[LEFT] + gx;
    for w in &widths {
        x += w + gx;
        xs.push(x);
    }
    let left_of = |k: usize| xs[k].round();
    let right_of = |k: usize| (xs[k + 1] - gx).round();
    let rtl = is_rtl(s);
    let cell_width = |k: &Cell| (right_of(k.col + k.cols - 1) - left_of(k.col)).max(0.0);

    // Heights: first what each cell needs.
    let rows = g.rows.len();
    let mut heights = vec![0.0f32; rows];
    let mut baselines = vec![0.0f32; rows];
    let mut fixed = vec![false; rows];
    let mut percents: Vec<Option<f32>> = vec![None; rows];
    for (n, r) in g.rows.iter().enumerate() {
        match &e.style(r.id).layout.height {
            style::Size::Length(l) if l.has_percent() => percents[n] = Some(l.resolve(1.0)),
            style::Size::Length(l) => {
                heights[n] = l.resolve(0.0).max(0.0);
                fixed[n] = heights[n] > 0.0;
            }
            _ => {}
        }
    }
    let mut outs: Vec<Out> = Vec::with_capacity(g.cells.len());
    for k in &g.cells {
        let w = cell_width(k);
        let sp = Space::new(w, None).with_width(w);
        outs.push(c.call(e.layout(c.clone(), k.id, sp)).await);
        if k.rows == 1
            && let style::Size::Length(l) = &e.style(k.id).layout.height
        {
            if l.has_percent() {
                let p = l.resolve(1.0);
                percents[k.row] = Some(percents[k.row].unwrap_or(0.0).max(p));
            } else {
                fixed[k.row] = true;
            }
        }
    }
    let baseline_of = |k: &Cell, o: &Out| {
        let i = e.frame(k.id, 0.0).inner();
        o.first_baseline.unwrap_or(o.size.height - i[BOTTOM])
    };
    let on_line =
        |k: &Cell| vertical(&e.style(k.id).layout.vertical_align) == VerticalAlign::Baseline;
    for (k, o) in g.cells.iter().zip(&outs) {
        if on_line(k) {
            baselines[k.row] = baselines[k.row].max(baseline_of(k, o));
        }
    }
    let needs = |k: &Cell, o: &Out| {
        if on_line(k) {
            baselines[k.row] - baseline_of(k, o) + o.size.height
        } else {
            o.size.height
        }
    };
    for (k, o) in g.cells.iter().zip(&outs) {
        if k.rows == 1 {
            heights[k.row] = heights[k.row].max(needs(k, o));
        }
    }
    let mut tall: Vec<(&Cell, f32)> = g
        .cells
        .iter()
        .zip(&outs)
        .filter(|(k, _)| k.rows > 1)
        .map(|(k, o)| (k, needs(k, o)))
        .collect();
    tall.sort_by_key(|t| t.0.rows);
    for (k, h) in tall {
        let range = k.row..k.row + k.rows;
        let have: f32 = heights[range.clone()].iter().sum::<f32>() + gy * (k.rows - 1) as f32;
        let extra = h - have;
        if extra <= 0.0 {
            continue;
        }
        let who: Vec<usize> = range.clone().filter(|n| !fixed[*n]).collect();
        let who = if who.is_empty() { range.collect() } else { who };
        let all: f32 = who.iter().map(|n| heights[*n]).sum();
        for n in &who {
            heights[*n] += if all > 0.0 {
                extra * heights[*n] / all
            } else {
                extra / who.len() as f32
            };
        }
    }
    // Those that are taken away leave no trace.
    let gone: Vec<bool> = g
        .rows
        .iter()
        .map(|r| {
            let gone = |b: BoxId| e.style(b).text.visibility == style::Visibility::Collapse;
            gone(r.id) || r.group.is_some_and(|k| gone(g.groups[k].id))
        })
        .collect();
    let shown = gone.iter().filter(|g| !**g).count();
    for (h, _) in heights.iter_mut().zip(&gone).filter(|(_, g)| **g) {
        *h = 0.0;
    }
    let row_gaps = gy * (shown + usize::from(shown > 0)) as f32;
    let content: f32 = heights.iter().sum::<f32>() + row_gaps;
    let natural = content + down(&i);
    let height = e
        .height(id, space, f, Some(natural))
        .unwrap_or(natural)
        .max(natural);
    // What the percentages of what is in a cell refer to, unless the cell says it.
    let known = e.height(id, space, f, None).is_some();
    let mut extra = height - natural;
    if extra > 0.0 && rows > 0 {
        let room = height - down(&i) - row_gaps;
        for (h, p) in heights.iter_mut().zip(&percents) {
            if let Some(p) = p {
                let more = (p * room - *h).clamp(0.0, extra);
                *h += more;
                extra -= more;
            }
        }
        let who: Vec<usize> = (0..rows)
            .filter(|n| !fixed[*n] && percents[*n].is_none() && !gone[*n])
            .collect();
        let who = if who.is_empty() {
            (0..rows).filter(|n| !gone[*n]).collect()
        } else {
            who
        };
        let all: f32 = who.iter().map(|n| heights[*n]).sum();
        for n in &who {
            heights[*n] += if all > 0.0 {
                extra * heights[*n] / all
            } else {
                extra / who.len() as f32
            };
        }
    }
    let mut ys = vec![i[TOP] + gy];
    let mut y = i[TOP] + gy;
    for (h, gone) in heights.iter().zip(&gone) {
        y += h + if *gone { 0.0 } else { gy };
        ys.push(y);
    }

    // Fragments: columns behind, then groups with rows with cells.
    let mut children: Vec<(FragId, Point)> = vec![];
    let mut pending = vec![];
    let grid_top = i[TOP] + gy;
    let grid_height = (y - gy - grid_top).max(0.0);
    let flip = |x: f32, w: f32| if rtl { width - x - w } else { x };
    for (k, r) in g.column_boxes.iter().rev() {
        if r.is_empty() {
            continue;
        }
        let (a, b) = (left_of(r.start), right_of(r.end - 1));
        let w = (b - a).max(0.0);
        let size = Size {
            width: w,
            height: grid_height,
        };
        let frag = e.add(Fragment::new(*k, Body::Box, size));
        children.push((
            frag,
            Point {
                x: flip(a, w),
                y: grid_top,
            },
        ));
    }
    let row_x = i[LEFT] + gx;
    let row_width = (inner - gx * 2.0).max(0.0);
    let mut in_row: Vec<Vec<usize>> = vec![vec![]; rows];
    for (n, k) in g.cells.iter().enumerate() {
        in_row[k.row].push(n);
    }
    let mut group: Option<OpenGroup> = None;
    for (n, r) in g.rows.iter().enumerate() {
        let mut cells = vec![];
        let mut waiting = vec![];
        for m in &in_row[n] {
            let k = &g.cells[*m];
            let o = &outs[*m];
            let last = k.row + k.rows - 1;
            let h = ys[last] + heights[last] - ys[n];
            let w = cell_width(k);
            let cs = e.style(k.id);
            let by = match vertical(&cs.layout.vertical_align) {
                VerticalAlign::Top => 0.0,
                VerticalAlign::Middle => ((h - o.size.height) / 2.0).round(),
                VerticalAlign::Bottom => h - o.size.height,
                _ => baselines[k.row] - baseline_of(k, o),
            }
            .max(0.0);
            let by = if cs.flex.align_content.at == style::Align::Normal {
                by
            } else {
                crate::flex::content_shift(cs.flex.align_content, h - o.size.height, true)
            };
            // What is as high as its cell only knows it now.
            let known = known || cs.layout.height != style::Size::Auto;
            let whole = known && asks_height(e, k.id);
            let (frag, more) = if whole {
                let mut sp = Space::new(w, None).with_width(w);
                sp.height = Some(h);
                let o = c.call(e.layout(c.clone(), k.id, sp)).await;
                (o.frag, o.pending)
            } else {
                let new = {
                    let old = e.frag(o.frag);
                    let mut new = Fragment::new(
                        k.id,
                        Body::Box,
                        Size {
                            width: w,
                            height: h,
                        },
                    );
                    (new.border, new.padding) = (old.border, old.padding);
                    new.children = old
                        .children
                        .iter()
                        .map(|(g, p)| {
                            (
                                *g,
                                Point {
                                    x: p.x,
                                    y: p.y + by,
                                },
                            )
                        })
                        .collect();
                    new
                };
                let up = Point { x: 0.0, y: by };
                let more = o.pending.iter().map(|p| moved(*p, up)).collect();
                (e.add(new), more)
            };
            let rel = relative(e, k.id, w, None);
            let p = Point {
                x: flip(left_of(k.col), w) - row_x + rel.x,
                y: rel.y,
            };
            cells.push((frag, p));
            waiting.extend(more.into_iter().map(|q| moved(q, p)));
        }
        let size = Size {
            width: row_width,
            height: heights[n],
        };
        let (frag, more) = c
            .call(e.finish(
                c.clone(),
                Finished {
                    id: r.id,
                    size,
                    frame: Frame::default(),
                    children: cells,
                    pending: waiting,
                },
            ))
            .await;
        let rel = relative(e, r.id, inner, None);
        let at = Point {
            x: row_x + rel.x,
            y: ys[n] + rel.y,
        };
        let Some(k) = r.group else {
            children.push((frag, at));
            pending.extend(more.into_iter().map(|q| moved(q, at)));
            continue;
        };
        let top = ys[g.groups[k].rows.start];
        let (_, list, wait) = group.get_or_insert_with(|| (k, vec![], vec![]));
        let p = Point {
            x: at.x - row_x,
            y: at.y - top,
        };
        list.push((frag, p));
        wait.extend(more.into_iter().map(|q| moved(q, p)));
        if n + 1 == g.groups[k].rows.end
            && let Some((_, list, wait)) = group.take()
        {
            let size = Size {
                width: row_width,
                height: ys[n] + heights[n] - top,
            };
            let gid = g.groups[k].id;
            let (frag, more) = c
                .call(e.finish(
                    c.clone(),
                    Finished {
                        id: gid,
                        size,
                        frame: Frame::default(),
                        children: list,
                        pending: wait,
                    },
                ))
                .await;
            let rel = relative(e, gid, inner, None);
            let p = Point {
                x: row_x + rel.x,
                y: top + rel.y,
            };
            children.push((frag, p));
            pending.extend(more.into_iter().map(|q| moved(q, p)));
        }
    }
    if g.collapse && rows > 0 && n > 0 {
        let lines = collapsed(&g, &|k| flip_line(xs[k].round(), width, rtl), &ys, rtl);
        if !lines.is_empty() {
            let size = Size { width, height };
            let frag = e.add(Fragment::new(id, Body::Collapsed(lines.into()), size));
            children.push((frag, Point::default()));
        }
    }
    let size = Size { width, height };
    let (frag, mut pending) = c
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
    // Without any text, only what goes in a line itself needs one.
    let has_text = g
        .cells
        .iter()
        .zip(&outs)
        .any(|(k, o)| k.row == 0 && o.first_baseline.is_some());
    let baseline =
        (rows > 0 && (has_text || s.layout.display.is_inline())).then(|| ys[0] + baselines[0]);
    if g.captions.is_empty() {
        return Out {
            frag,
            size,
            first_baseline: baseline,
            last_baseline: baseline,
            end: Strut::default(),
            pending,
        };
    }
    // The titles go outside of its border, above or below.
    let mut all: Vec<(FragId, Point)> = vec![];
    let (mut top, mut bottom) = (vec![], vec![]);
    for k in &g.captions {
        let m = e.frame(*k, width).margin;
        let w = (width - across(&m)).max(0.0);
        let own = e.style(*k).layout.width != style::Size::Auto;
        let mut sp = Space::new(width, None);
        if !own {
            sp = sp.with_width(w);
        }
        let o = c.call(e.layout(c.clone(), *k, sp)).await;
        let r = crate::block::relative(e, *k, width, None);
        if e.style(*k).text.caption_side == CaptionSide::Top {
            top.push((o, m, r));
        } else {
            bottom.push((o, m, r));
        }
    }
    let mut y = 0.0;
    let mut put = |list: Vec<(Out, Edges, Point)>, y: &mut f32, pending: &mut Vec<_>| {
        for (o, m, r) in list {
            let p = Point {
                x: m[LEFT] + r.x,
                y: *y + m[TOP] + r.y,
            };
            all.push((o.frag, p));
            pending.extend(o.pending.iter().map(|q| moved(*q, p)));
            *y += o.size.height + down(&m);
        }
    };
    let mut late = vec![];
    put(top, &mut y, &mut late);
    let at = Point { x: 0.0, y };
    pending = pending.into_iter().map(|q| moved(q, at)).collect();
    y += height;
    put(bottom, &mut y, &mut late);
    pending.extend(late);
    all.push((frag, at));
    let size = Size { width, height: y };
    // Not a box of its own: nothing is painted for it.
    let mut outer = Fragment::new(id, Body::Line, size);
    outer.children = all;
    let baseline = baseline.map(|b| b + at.y);
    Out {
        frag: e.add(outer),
        size,
        first_baseline: baseline,
        last_baseline: baseline,
        end: Strut::default(),
        pending,
    }
}

fn flip_line(x: f32, width: f32, rtl: bool) -> f32 {
    if rtl { width - x } else { x }
}

/// The lines between cells, joined when they go on.
fn collapsed(
    g: &Grid,
    x: &dyn Fn(usize) -> f32,
    ys: &[f32],
    rtl: bool,
) -> Vec<(Rect, usize, BoxId)> {
    let (rows, cols) = (g.rows.len(), g.columns.len());
    let mut out: Vec<(Rect, usize, BoxId)> = vec![];
    let seen = |e: &Option<Edge>| e.filter(|e| e.width > 0.0 && e.style != BorderStyle::Hidden);
    let wide = |e: Option<Edge>| e.map_or(0.0, |e| e.width);
    // Half of the thickest of the lines that cross at a corner, so that corners are full.
    let corner = |r: usize, c: usize, tall: bool| {
        if tall {
            let a = (r > 0)
                .then(|| seen(&g.tall[(r - 1) * (cols + 1) + c]))
                .flatten();
            let b = (r < rows)
                .then(|| seen(&g.tall[r * (cols + 1) + c]))
                .flatten();
            wide(a).max(wide(b)) / 2.0
        } else {
            let a = (c > 0).then(|| seen(&g.flat[r * cols + c - 1])).flatten();
            let b = (c < cols).then(|| seen(&g.flat[r * cols + c])).flatten();
            wide(a).max(wide(b)) / 2.0
        }
    };
    for c in 0..=cols {
        for r in 0..rows {
            let Some(e) = seen(&g.tall[r * (cols + 1) + c]) else {
                continue;
            };
            let at = (x(c) - e.width / 2.0).round();
            let (a, b) = (ys[r], ys[r + 1]);
            let rect = Rect::new(at, a, e.width, b - a);
            if let Some((l, side, o)) = out.last_mut()
                && *side == e.side
                && *o == e.owner
                && l.x == rect.x
                && l.width == rect.width
                && (l.bottom() - rect.y).abs() < 0.01
            {
                l.height += rect.height;
                continue;
            }
            out.push((rect, e.side, e.owner));
        }
    }
    for r in 0..=rows {
        for c in 0..cols {
            let Some(e) = seen(&g.flat[r * cols + c]) else {
                continue;
            };
            let at = (ys[r] - e.width / 2.0).round();
            let (mut a, mut b) = (x(c), x(c + 1));
            let (mut before, mut after) = (corner(r, c, true), corner(r, c + 1, true));
            if rtl {
                (a, b) = (b, a);
                (before, after) = (after, before);
            }
            let rect = Rect::new((a - before).round(), at, 0.0, e.width);
            let right = (b + after).round();
            if let Some((l, side, o)) = out.last_mut()
                && *side == e.side
                && *o == e.owner
                && l.y == rect.y
                && l.height == rect.height
                && l.right() >= rect.x
                && !rtl
            {
                l.width = right - l.x;
                continue;
            }
            out.push((
                Rect {
                    width: right - rect.x,
                    ..rect
                },
                e.side,
                e.owner,
            ));
        }
    }
    out
}
