//! Blocks one below the other, with margins that collapse and floats.
use crate::{
    Size,
    flex::{align_of, content_shift, own_side},
    floats::SharedFloats,
    flow::{
        BOTTOM, Finished, Flow, Frame, LEFT, Out, Pending, RIGHT, Space, Strut, TOP, across,
        clamp_of, down, is_rtl, moved,
    },
    fragment::FragId,
    lines,
    reuse::BlockMemo,
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::style::{self, Clear, Float, Position, TextAlign, TextOverflow};
use lb_gfx::{Point, Rect};
use std::{cell::Cell, rc::Rc};

/// A box that starts a formatting context of its own.
pub async fn layout_root<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space) -> Out {
    let f = e.frame(id, space.base);
    let width = c.call(e.width(c.clone(), id, space, f)).await;
    let l = &e.style(id).layout;
    if l.columns.count.is_some() || l.columns.width.is_some() {
        return c
            .call(crate::columns::layout(e, c.clone(), id, space, width))
            .await;
    }
    let whole = |clamp| Block {
        id,
        space,
        width,
        floats: SharedFloats::default(),
        at: Point::default(),
        root: true,
        part: None,
        clamp,
    };
    let Some((most, mark)) = clamp_of(e.style(id)) else {
        return c.call(layout(e, c.clone(), whole(None))).await;
    };
    // How many there are has to be known before, or the last one could not say that there are more.
    let all = Rc::new(Clamp::new(usize::MAX, mark));
    let out = c.call(layout(e, c.clone(), whole(Some(all.clone())))).await;
    if all.lines.get() <= most {
        return out;
    }
    let some = Rc::new(Clamp::new(most, mark));
    c.call(layout(e, c.clone(), whole(Some(some)))).await
}

/// The lines of a box with `line-clamp`, also those of the blocks inside.
pub struct Clamp {
    pub most: usize,
    pub mark: TextOverflow,
    pub lines: Cell<usize>,
}

impl Clamp {
    fn new(most: usize, mark: &TextOverflow) -> Self {
        Self {
            most,
            mark: mark.clone(),
            lines: Cell::new(0),
        }
    }
    /// Nothing else is seen.
    pub fn is_over(&self) -> bool {
        self.lines.get() >= self.most
    }
}

pub struct Block {
    pub id: BoxId,
    pub space: Space,
    /// Already known, with border and padding.
    pub width: f32,
    pub floats: SharedFloats,
    /// Its corner in the coordinates of the floats.
    pub at: Point,
    pub root: bool,
    /// Only these children, as the content of a column: without its edges, and with what is out of flow still waiting.
    pub part: Option<std::ops::Range<usize>>,
    pub clamp: Option<Rc<Clamp>>,
}

/// The moved position of something with `position: relative`.
pub fn relative(e: &Flow, id: BoxId, base: f32, base_height: Option<f32>) -> Point {
    let s = e.style(id);
    let l = &s.layout;
    if l.position != Position::Relative {
        return Point::default();
    }
    let x = match (l.inset.left.resolve(base), l.inset.right.resolve(base)) {
        (Some(_), Some(r)) if is_rtl(s) => -r,
        (Some(l), _) => l,
        (None, Some(r)) => -r,
        _ => 0.0,
    };
    let v = |i: &style::LengthOrAuto| match i {
        style::LengthOrAuto::Length(l) if l.has_percent() && base_height.is_none() => None,
        i => i.resolve(base_height.unwrap_or(0.0)),
    };
    let y = match (v(&l.inset.top), v(&l.inset.bottom)) {
        (Some(t), _) => t,
        (None, Some(b)) => -b,
        _ => 0.0,
    };
    Point { x, y }
}

/// The same for a block, that also moves with the inlines that it cuts in two.
fn relative_block(e: &Flow, id: BoxId, base: f32, base_height: Option<f32>) -> Point {
    let mut all = relative(e, id, base, base_height);
    for b in cut_inlines(e, id) {
        let r = relative(e, b, base, base_height);
        all.x += r.x;
        all.y += r.y;
    }
    all
}

/// The inlines that a block has around it in its container.
pub fn cut_inlines<'a>(e: &'a Flow, id: BoxId) -> impl Iterator<Item = BoxId> + 'a {
    let up = move |b: BoxId| {
        let p = e.get(b).parent?;
        (e.get(p).kind == Kind::Inline).then_some(p)
    };
    std::iter::successors(up(id), move |b| up(*b))
}

/// The margin above a box together with those of its first children, and if all of it, also below, is the same margin.
pub async fn leading<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, base: f32) -> (Strut, bool) {
    if let Some((b, s, t)) = e.memo(id, |m| m.strut)
        && b == base.to_bits()
    {
        return (s, t);
    }
    let f = e.frame(id, base);
    let mut strut = Strut::of(f.margin[TOP]);
    let mut through = false;
    if !e.is_independent(id) {
        let b = e.get(id);
        let l = &b.style.layout;
        let i = f.inner();
        let zero = |s: &style::Size| match s {
            style::Size::Auto => true,
            style::Size::Length(l) => l.is_zero() || l.has_percent(),
            _ => false,
        };
        through = i[TOP] == 0.0
            && i[BOTTOM] == 0.0
            && zero(&l.height)
            && zero(&l.min_height)
            && b.inline.as_ref().is_none_or(|i| !i.has_content)
            && b.marker.is_none()
            && l.aspect_ratio.ratio.is_none();
        if i[TOP] == 0.0 && b.inline.as_ref().is_none_or(|i| !i.has_content) {
            let inner = content_width(e, id, base, f);
            let mut floats = false;
            for child in &b.children {
                let k = e.get(*child);
                if !k.is_in_flow() {
                    floats |= k.is_float() && !k.is_out_of_flow();
                    continue;
                }
                // It goes below them, and its margin does not move what is before.
                if floats && k.style.layout.clear != Clear::None {
                    through = false;
                    break;
                }
                let (s, t) = c.call(leading(e, c.clone(), *child, inner)).await;
                strut = strut.and(s);
                if !t {
                    through = false;
                    break;
                }
            }
        }
        if through {
            strut = strut.and(Strut::of(f.margin[BOTTOM]));
        }
    }
    e.memo(id, |m| m.strut = Some((base.to_bits(), strut, through)));
    (strut, through)
}

/// Enough to resolve the margins in percentages of the children before laying them out.
fn content_width(e: &Flow, id: BoxId, base: f32, f: Frame) -> f32 {
    let l = &e.style(id).layout;
    let inner = across(&f.inner());
    let w = match &l.width {
        style::Size::Length(w) => {
            let w = w.resolve(base);
            if l.box_sizing == style::BoxSizing::BorderBox {
                w - inner
            } else {
                w
            }
        }
        _ => base - across(&f.margin) - inner,
    };
    match &l.max_width {
        style::MaxSize::Length(m) => w.min(m.resolve(base)),
        _ => w,
    }
}

fn is_float(e: &Flow, f: FragId) -> bool {
    e.get(e.frag(f).id).is_float()
}

pub fn wants_left(e: &Flow, id: BoxId, container: BoxId) -> bool {
    match e.style(id).layout.float {
        Float::Right => false,
        Float::InlineStart => !is_rtl(e.style(container)),
        Float::InlineEnd => is_rtl(e.style(container)),
        _ => true,
    }
}

/// A block among the floats of others. If it was already laid out with the same ones around, it is not again.
async fn shared<'a>(e: &'a Flow<'a>, c: Calls<'a>, b: Block) -> Out {
    let (id, at, width, floats) = (b.id, b.at, b.width, b.floats.clone());
    if e.is_split(id) || b.clamp.is_some() {
        return c.call(layout(e, c.clone(), b)).await;
    }
    let key = e.key(id, b.space);
    let known = e.memo(id, |m| {
        let mut all = m.blocks.iter();
        let found = all.find(|k| {
            k.key == key && k.width == width && floats.borrow_mut().repeat(&k.floats, at)
        });
        found.map(|k| k.out.clone())
    });
    if let Some(o) = known {
        return o;
    }
    let watch = floats.borrow().watch();
    let out = c.call(layout(e, c.clone(), b)).await;
    let seen = floats.borrow().watched(&watch, at);
    if let Some(floats) = seen {
        e.memo(id, |m| {
            if m.blocks.len() >= 3 {
                m.blocks.remove(0);
            }
            m.blocks.push(BlockMemo {
                key,
                width,
                floats,
                out: out.clone(),
            });
        });
    }
    out
}

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, b: Block) -> Out {
    let Block {
        id,
        space,
        width,
        floats,
        at,
        root,
        part,
        clamp,
    } = b;
    let it = e.get(id);
    let style = &*it.style;
    let f = if part.is_some() {
        Frame::default()
    } else {
        e.frame(id, space.base)
    };
    let i = f.inner();
    let inner = (width - across(&i)).max(0.0);
    let auto = e.height_is_auto(id, space);
    // For the percentages of the children, only if it does not depend on them.
    let mut known = e.height(id, space, f, None);
    if known.is_none()
        && let Some(r) = e.ratio(id)
    {
        known = e.height(id, space, f, Some(e.height_from(id, width, r, f)));
    }
    let mut inner_height = known.map(|h| (h - down(&i)).max(0.0));
    if space.height.is_some() && !space.height_is_definite {
        inner_height = None;
    }
    if id == BoxId::ROOT || part.is_some() {
        inner_height = space.base_height;
    }
    // The percentages go through the boxes that nobody wrote, and in quirks mode through all with automatic height.
    let through = e.tree.quirks || (it.node.is_none() && it.pseudo.is_none());
    if inner_height.is_none() && through && it.is_in_flow() && it.kind == Kind::Block {
        inner_height = space.base_height;
    }
    let mut children: Vec<(FragId, Point)> = vec![];
    let mut pending: Vec<Pending> = vec![];
    let mut y = i[TOP];
    let mut strut = Strut::default();
    let mut baselines = (None, None);
    let mut first = !root && i[TOP] == 0.0;
    let x = i[LEFT];
    let (left, right) = (at.x + x, at.x + x + inner);
    if it.inline.is_some() && part.as_ref().is_none_or(|p| p.start == 0) {
        let out = c
            .call(lines::layout(
                e,
                c.clone(),
                lines::Lines {
                    id,
                    width: inner,
                    height: inner_height,
                    floats: floats.clone(),
                    at: Point {
                        x: at.x + x,
                        y: at.y + y,
                    },
                    clamp: clamp.clone(),
                },
            ))
            .await;
        let by = Point { x, y };
        for (g, p) in out.children {
            children.push((
                g,
                Point {
                    x: p.x + by.x,
                    y: p.y + by.y,
                },
            ));
        }
        pending.extend(out.pending.into_iter().map(|p| moved(p, by)));
        baselines = (
            out.baselines.0.map(|b| b + y),
            out.baselines.1.map(|b| b + y),
        );
        y += out.height;
        first = false;
    }
    let list = match &part {
        Some(p) => &it.children[p.clone()],
        None => &it.children,
    };
    for &child in list {
        if clamp.as_ref().is_some_and(|c| c.is_over()) {
            break;
        }
        let k = e.get(child);
        let s = &*k.style;
        let l = &s.layout;
        if k.is_out_of_flow() {
            let rtl = is_rtl(style);
            let start = f32::from(u8::from(rtl));
            let top = y + strut.sum();
            let justify = align_of(s.flex.justify_self, style.flex.justify_items).at;
            let side = own_side(justify, rtl, is_rtl(s));
            let (at_x, anchor) = if let (None, true) = (side, l.inline_before) {
                // Where a line would have it, between the floats.
                let (a, b) = floats.borrow().free(at.y + top, 0.0, left, right);
                let side = match style.text.align {
                    TextAlign::Center | TextAlign::LegacyCenter => 0.5,
                    TextAlign::Left | TextAlign::LegacyLeft => 0.0,
                    TextAlign::Right | TextAlign::LegacyRight => 1.0,
                    TextAlign::End => 1.0 - start,
                    _ => start,
                };
                (a - at.x + (b - a) * side, start)
            } else {
                let side = side.unwrap_or(start);
                (x + inner * side, side)
            };
            let align = align_of(s.flex.align_self, style.flex.align_items).at;
            pending.push(Pending {
                id: child,
                at: Point { x: at_x, y: top },
                anchor: (anchor, own_side(align, false, false).unwrap_or(0.0)),
            });
            continue;
        }
        let cf = e.frame(child, inner);
        let mut cspace = Space::new(inner, inner_height);
        cspace.shrink = own_side(s.flex.justify_self.at, false, false).is_some();
        if k.is_float() {
            let out = c.call(e.layout(c.clone(), child, cspace.shrink())).await;
            let size = (
                out.size.width + across(&cf.margin),
                out.size.height + down(&cf.margin),
            );
            let mut top = at.y + y + strut.sum();
            if let Some(v) = floats.borrow().clear(l.clear, is_rtl(style), top) {
                top = top.max(v);
            }
            let to_left = wants_left(e, child, id);
            let p = floats.borrow_mut().place(size, top, left, right, to_left);
            let r = relative_block(e, child, inner, inner_height);
            let p = Point {
                x: p.x - at.x + cf.margin[LEFT] + r.x,
                y: p.y - at.y + cf.margin[TOP] + r.y,
            };
            children.push((out.frag, p));
            pending.extend(out.pending.into_iter().map(|q| moved(q, p)));
            continue;
        }
        first &= l.clear == Clear::None || !children.iter().any(|c| is_float(e, c.0));
        let alone = e.is_independent(child);
        let (lead, through) = c.call(leading(e, c.clone(), child, inner)).await;
        let mut top = if first { y } else { y + strut.and(lead).sum() };
        if l.clear != Clear::None
            && let Some(v) = floats.borrow().clear(l.clear, is_rtl(style), at.y + top)
        {
            top = v - at.y;
            if through && !alone {
                // What comes after no longer joins its margin with what there was above.
                (y, strut, first) = (top - lead.sum(), Strut::default(), false);
            }
        }
        let (out, dx) = if alone {
            // It cannot be under a float: beside it if it fits, and below if not.
            let narrow = matches!(l.width, style::Size::Auto) && !k.is_replaced();
            let clear = |top: f32| floats.borrow().passed(at.y + top);
            let least = if clear(top) {
                0.0
            } else if narrow {
                let all = c
                    .call(crate::sizes::outer(
                        e,
                        c.clone(),
                        child,
                        inner,
                        cspace.base_height,
                    ))
                    .await;
                all.min - across(&cf.margin)
            } else {
                c.call(e.width(c.clone(), child, cspace, cf)).await
            };
            // How tall it is is not known until its width is.
            let mut tall = 1.0;
            let mut tries = 0;
            let (out, room) = loop {
                let mut room;
                loop {
                    room = (left, right);
                    if clear(top) {
                        break;
                    }
                    let fl = floats.borrow();
                    let (l, r) = fl.free(at.y + top, tall, f32::MIN, f32::MAX);
                    // Its margins can be under the floats, but not its border.
                    let start = l.max(left + cf.margin[LEFT]);
                    let end = r.min(right - cf.margin[RIGHT]);
                    room = (start - cf.margin[LEFT], end + cf.margin[RIGHT]);
                    if end - start >= least - 0.01 || (l <= left && r >= right) {
                        break;
                    }
                    match fl.next(at.y + top) {
                        Some(n) => (top, tall) = (n - at.y, 1.0),
                        None => break,
                    }
                }
                let cspace = Space {
                    available: room.1 - room.0,
                    ..cspace
                };
                let w = c.call(e.width(c.clone(), child, cspace, cf)).await;
                let out = c
                    .call(e.layout(
                        c.clone(),
                        child,
                        Space {
                            width: (k.kind != Kind::Table).then_some(w),
                            ..cspace
                        },
                    ))
                    .await;
                tries += 1;
                let more = out.size.height > tall && !clear(top) && tries < 20;
                if more {
                    let (l, r) =
                        floats
                            .borrow()
                            .free(at.y + top, out.size.height, f32::MIN, f32::MAX);
                    let x = room.0 + align(e, id, child, room.1 - room.0, out.size.width, cf);
                    if (l > left && l > x + 0.01) || (r < right && r < x + out.size.width - 0.01) {
                        tall = out.size.height;
                        continue;
                    }
                }
                break (out, room);
            };
            let dx = align(e, id, child, room.1 - room.0, out.size.width, cf);
            (out, x + dx + room.0 - left)
        } else {
            let w = c.call(e.width(c.clone(), child, cspace, cf)).await;
            let dx = x + align(e, id, child, inner, w, cf);
            let block = Block {
                id: child,
                space: cspace,
                width: w,
                floats: floats.clone(),
                at: Point {
                    x: at.x + dx,
                    y: at.y + top,
                },
                root: false,
                part: None,
                clamp: clamp.clone(),
            };
            (c.call(shared(e, c.clone(), block)).await, dx)
        };
        let r = relative_block(e, child, inner, inner_height);
        let p = Point {
            x: dx + r.x,
            y: top + r.y,
        };
        children.push((out.frag, p));
        pending.extend(out.pending.into_iter().map(|q| moved(q, p)));
        if through && !alone {
            if !first {
                strut = strut.and(lead);
            }
            continue;
        }
        if baselines.0.is_none() {
            baselines.0 = out.first_baseline.map(|b| b + top);
        }
        if let Some(b) = out.last_baseline {
            baselines.1 = Some(b + top);
        }
        y = top + out.size.height;
        strut = if alone {
            Strut::of(cf.margin[BOTTOM])
        } else {
            out.end
        };
        first = false;
    }
    let mut end = Strut::of(f.margin[BOTTOM]);
    let min = matches!(style.layout.min_height, style::Size::Auto)
        || matches!(&style.layout.min_height, style::Size::Length(l) if l.is_zero());
    if !root && i[BOTTOM] == 0.0 && auto && known.is_none() {
        if min {
            end = end.and(strut);
        } else {
            // It only counts if the minimum height does not leave it inside.
            y += strut.sum().max(0.0);
        }
    } else if root || i[BOTTOM] != 0.0 || e.ratio(id).is_none() {
        y += strut.sum();
    }
    let mut content = y.max(i[TOP]);
    if root && !floats.borrow().is_empty() {
        content = content.max(floats.borrow().bottom() - at.y);
    }
    if part.is_some() {
        let size = Size {
            width,
            height: content,
        };
        let mut all = crate::fragment::Fragment::new(id, crate::fragment::Body::Box, size);
        all.children = children;
        return Out {
            frag: e.add(all),
            size,
            first_baseline: baselines.0,
            last_baseline: baselines.1,
            end: Strut::default(),
            pending,
        };
    }
    if let Some(m) = it.marker {
        let marker = c
            .call(e.layout(c.clone(), m, Space::new(inner, None).shrink()))
            .await;
        // With its text on the line of the first one of the item.
        let own = marker.first_baseline.unwrap_or(marker.size.height);
        let line = baselines.0.unwrap_or(i[TOP] + own);
        if baselines.0.is_none() {
            content = content.max(i[TOP] + marker.size.height);
        }
        let mut mf = e.frame(m, inner);
        // The dots go a little further away than the numbers.
        if matches!(&style.text.list_type, style::ListStyleType::Name(n)
            if matches!(&**n, "disc" | "circle" | "square"))
        {
            mf.margin[RIGHT] += style.font.size * 0.2;
        }
        let p = Point {
            x: if is_rtl(style) {
                width + mf.margin[RIGHT]
            } else {
                -marker.size.width - mf.margin[RIGHT]
            },
            y: line - own,
        };
        children.push((marker.frag, p));
    }
    // An open list is as tall as the rows it says.
    if it.tag.as_deref() == Some("select")
        && let Some(rows) = it.node.and_then(|n| crate::forms::rows(e.document, n))
    {
        let is_option = |id: BoxId| e.get(id).tag.as_deref() == Some("option");
        let row = children.iter().find_map(|c| {
            let f = e.frag(c.0);
            let inside = f.children.iter().find(|g| is_option(e.frag(g.0).id));
            match inside {
                _ if is_option(f.id) => Some(f.size.height),
                Some(g) => Some(e.frag(g.0).size.height),
                None => None,
            }
        });
        let row = row.unwrap_or(style.font.size * 1.2 + 1.0);
        content = i[TOP] + row * rows as f32;
    }
    let mut height = content + i[BOTTOM];
    if style.layout.contain.size {
        height = down(&i);
    }
    if auto && let Some(r) = e.ratio(id) {
        let by = e.height_from(id, width, r, f);
        // The content can make it grow, unless it is cut.
        height =
            if matches!(style.layout.min_height, style::Size::Auto) && !crate::flow::scrolls(it) {
                by.max(height)
            } else {
                by
            };
    }
    let mut height = e.height(id, space, f, Some(height)).unwrap_or(height);
    if e.tree.quirks && auto && it.is_in_flow() {
        height = height.max(quirk_height(e, id, space, f));
    }
    if it.kind == Kind::Block
        && it.node.is_some_and(|n| {
            e.document
                .element(n)
                .is_some_and(|e| e.name == "button" && e.namespace == lb_dom::Namespace::Html)
        })
    {
        let by = (height - i[BOTTOM] - content) / 2.0;
        shift(&mut children, &mut pending, &mut baselines, by.max(0.0));
    }
    if style.flex.align_content.at != style::Align::Normal
        && (it.kind != Kind::Cell || space.height.is_some())
        && part.is_none()
    {
        let free = height - i[BOTTOM] - content;
        let by = content_shift(style.flex.align_content, free, crate::flow::scrolls(it));
        shift(&mut children, &mut pending, &mut baselines, by);
    }
    if it.kind == Kind::Cell && space.height.is_none() {
        // What it says is only the least.
        height = height.max(content + i[BOTTOM]);
    }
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
        end,
        pending,
    }
}

/// Takes all the content down.
fn shift(
    children: &mut [(FragId, Point)],
    pending: &mut [Pending],
    baselines: &mut (Option<f32>, Option<f32>),
    by: f32,
) {
    children.iter_mut().for_each(|c| c.1.y += by);
    pending.iter_mut().for_each(|p| p.at.y += by);
    for b in [&mut baselines.0, &mut baselines.1].into_iter().flatten() {
        *b += by;
    }
}

/// In old pages, `<html>` and `<body>` fill the window.
fn quirk_height(e: &Flow, id: BoxId, space: Space, f: Frame) -> f32 {
    let name = e.get(id).node.and_then(|n| e.document.element(n));
    let level = match name.map(|e| e.name.as_str()) {
        Some("html") => 0,
        Some("body") => 1,
        _ => return 0.0,
    };
    let h = if level == 0 {
        e.viewport.height
    } else {
        space.base_height.unwrap_or(e.viewport.height)
    };
    h - down(&f.margin)
}

/// The distance to the left of the space for a block of this width, with its automatic margins.
fn align(e: &Flow, container: BoxId, id: BoxId, space: f32, width: f32, f: Frame) -> f32 {
    let l = &e.style(id).layout;
    let s = e.style(container);
    let free = space - width - across(&f.margin);
    let (la, ra) = (l.margin.left.is_auto(), l.margin.right.is_auto());
    let start = f.margin[LEFT];
    if free > 0.0 {
        if la && ra {
            return free / 2.0;
        }
        if la {
            return start + free;
        }
        if ra {
            return start;
        }
    }
    let justify = e.style(id).flex.justify_self;
    if let Some(side) = own_side(justify.at, is_rtl(s), is_rtl(e.style(id)))
        && !la
        && !ra
        && (free > 0.0 || justify.overflow == style::AlignOverflow::Unsafe)
    {
        return start + free * side;
    }
    if free > 0.0 {
        match s.text.align {
            TextAlign::LegacyCenter => return start + free / 2.0,
            TextAlign::LegacyRight => return start + free,
            TextAlign::LegacyLeft => return start,
            _ => {}
        }
    }
    if is_rtl(s) { start + free } else { start }
}

/// The union of the fragments of an inline, to place what is `absolute` in it.
pub fn inline_rect(e: &Flow, target: BoxId, children: &[(FragId, Point)]) -> Option<Rect> {
    let mut found: Option<Rect> = None;
    let mut stack: Vec<(FragId, Point)> = children.to_vec();
    while let Some((g, p)) = stack.pop() {
        let f = e.frag(g);
        if f.id == target {
            let b = f.border;
            let r = Rect::new(p.x, p.y, f.size.width, f.size.height).grown(b.map(|v| -v));
            found = Some(found.map_or(r, |o| o.union(&r)));
            continue;
        }
        if matches!(
            f.body,
            crate::fragment::Body::Line | crate::fragment::Body::Inline { .. }
        ) {
            stack.extend(f.children.iter().map(|(g, q)| {
                let at = Point {
                    x: p.x + q.x,
                    y: p.y + q.y,
                };
                (*g, at)
            }));
        }
    }
    found
}
