//! Flexible boxes, by the steps of css-flexbox §9.
use crate::{
    Size,
    block::relative,
    flow::{
        BOTTOM, Finished, Flow, Frame, LEFT, MinMax, Out, Pending, RIGHT, Space, Strut, TOP,
        across, down, is_rtl, moved, scrolls,
    },
    fragment::FragId,
    task::Calls,
    tree::BoxId,
};
use lb_css::{
    ComputedStyle, Length,
    style::{self, Align, AlignOverflow, Alignment, FlexDirection, FlexWrap, MaxSize},
};
use lb_gfx::Point;

pub fn is_row(s: &ComputedStyle) -> bool {
    matches!(
        s.flex.direction,
        FlexDirection::Row | FlexDirection::RowReverse
    )
}

struct Item {
    id: BoxId,
    frame: Frame,
    /// With border and padding, before stretching and once held within its limits.
    base: f32,
    hypothetical: f32,
    limits: (f32, f32),
    /// Border, padding and margins in the main axis.
    around: f32,
    margins: f32,
    main: f32,
    align: Align,
    safe: bool,
    out: Option<Out>,
}

/// How much goes before the first one, and between each two.
pub fn distribute(a: Alignment, free: f32, n: usize) -> (f32, f32) {
    let k = n as f32;
    let tight = free < 0.0;
    match a.at {
        Align::SpaceBetween if !tight && n > 1 => (0.0, free / (k - 1.0)),
        Align::SpaceAround if !tight => (free / k / 2.0, free / k),
        Align::SpaceEvenly if !tight => (free / (k + 1.0), free / (k + 1.0)),
        _ if tight && a.overflow == AlignOverflow::Safe => (0.0, 0.0),
        Align::Center => (free / 2.0, 0.0),
        Align::End | Align::FlexEnd | Align::Right | Align::SelfEnd | Align::LastBaseline => {
            (free, 0.0)
        }
        _ => (0.0, 0.0),
    }
}

/// `start`, `end`, `left` and `right` do not follow the direction of the container: here they are turned into those
/// that do.
fn physical(mut a: Alignment, reversed: bool, rtl: bool) -> Alignment {
    a.at = match a.at {
        Align::Left if rtl => Align::End,
        Align::Right if rtl => Align::Start,
        Align::Left => Align::Start,
        Align::Right => Align::End,
        o => o,
    };
    if reversed {
        a.at = match a.at {
            Align::Start | Align::SelfStart => Align::FlexEnd,
            Align::End | Align::SelfEnd => Align::FlexStart,
            o => o,
        };
    }
    a
}

/// The alignment of a child: its own or the one that the container gives.
pub fn align_of(own: Alignment, all: Alignment) -> Alignment {
    if own.at == Align::Auto { all } else { own }
}

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space) -> Out {
    let b = e.get(id);
    let s = &*b.style;
    let f = e.frame(id, space.base);
    let i = f.inner();
    let width = c.call(e.width(c.clone(), id, space, f)).await;
    let inner_w = (width - across(&i)).max(0.0);
    let mut known = e.height(id, space, f, None);
    if known.is_none()
        && let Some(r) = e.ratio(id)
    {
        known = e.height(id, space, f, Some(e.height_from(id, width, r, f)));
    }
    let known = known.map(|h| (h - down(&i)).max(0.0));
    let definite = known.filter(|_| space.height.is_none() || space.height_is_definite);
    let row = is_row(s);
    let rtl = is_rtl(s);
    let wrap = s.flex.wrap != FlexWrap::NoWrap;
    let gap = |g: &Option<Length>, base: f32| g.as_ref().map_or(0.0, |g| g.resolve(base)).max(0.0);
    let (col_gap, row_gap) = (
        gap(&s.flex.column_gap, inner_w),
        gap(&s.flex.row_gap, definite.unwrap_or(0.0)),
    );
    let (main_gap, cross_gap) = if row {
        (col_gap, row_gap)
    } else {
        (row_gap, col_gap)
    };
    let reversed = matches!(
        s.flex.direction,
        FlexDirection::RowReverse | FlexDirection::ColumnReverse
    );
    // From which side each axis goes, on the screen.
    let main_flipped = if row { reversed != rtl } else { reversed };
    let wrap_reversed = s.flex.wrap == FlexWrap::WrapReverse;
    let cross_flipped = if row {
        wrap_reversed
    } else {
        wrap_reversed != rtl
    };
    let item_space = Space::new(inner_w, definite);

    let mut order: Vec<BoxId> = b
        .children
        .iter()
        .copied()
        .filter(|k| !e.get(*k).is_out_of_flow())
        .collect();
    order.sort_by_key(|k| e.style(*k).flex.order);

    // §9.2: the size from which each one starts.
    let mut items: Vec<Item> = Vec::with_capacity(order.len());
    for k in order {
        items.push(
            c.call(measure(e, c.clone(), id, k, item_space, row, wrap))
                .await,
        );
    }

    let main_known = if row { Some(inner_w) } else { known };
    // §9.3: which ones go in each line.
    let mut lines: Vec<std::ops::Range<usize>> = vec![];
    let limit = match (main_known, wrap) {
        (_, false) => f32::INFINITY,
        (Some(m), _) => m,
        (None, _) => match &s.layout.max_height {
            MaxSize::Length(l) if !l.has_percent() || space.base_height.is_some() => {
                let v = l.resolve(space.base_height.unwrap_or(0.0));
                if s.layout.box_sizing == style::BoxSizing::BorderBox {
                    v - down(&i)
                } else {
                    v
                }
            }
            _ => f32::INFINITY,
        },
    };
    let mut from = 0;
    let mut used = 0.0;
    for n in 0..items.len() {
        let w = items[n].hypothetical + items[n].margins;
        let g = if n > from { main_gap } else { 0.0 };
        if n > from && used + g + w > limit + 0.01 {
            lines.push(from..n);
            from = n;
            used = w;
        } else {
            used += g + w;
        }
    }
    if from < items.len() {
        lines.push(from..items.len());
    }
    let main = match main_known {
        Some(m) => m,
        None => {
            let longest = lines
                .iter()
                .map(|l| {
                    let gaps = main_gap * (l.len() - 1) as f32;
                    let sum: f32 = items[l.clone()]
                        .iter()
                        .map(|k| k.hypothetical + k.margins)
                        .sum();
                    sum + gaps
                })
                .fold(0.0, f32::max);
            let h = longest + down(&i);
            e.height(id, space, f, Some(h)).unwrap_or(h) - down(&i)
        }
    };
    let main_definite = row || definite.is_some();

    // §9.7 and §9.4: how much each one grows or shrinks, and how thick it is then.
    let mut crosses: Vec<(f32, f32)> = vec![];
    let cross_known = if row { known } else { Some(inner_w) };
    for l in &lines {
        flexible(
            e,
            &mut items[l.clone()],
            main - main_gap * (l.len() - 1) as f32,
        );
        let (mut above, mut below, mut thick) = (0.0f32, 0.0f32, 0.0f32);
        for k in &mut items[l.clone()] {
            let single = (!wrap).then_some(cross_known).flatten();
            let thickness = if row {
                single
            } else {
                single.or((!wrap).then_some(inner_w))
            };
            let sp = space_of(e, k, item_space, row, main_definite, thickness);
            let out = c.call(e.layout(c.clone(), k.id, sp)).await;
            let m = &k.frame.margin;
            let size = if row {
                out.size.height + down(m)
            } else {
                out.size.width + across(m)
            };
            if row && k.align == Align::Baseline {
                let up = m[TOP] + out.first_baseline.unwrap_or(out.size.height);
                above = above.max(up);
                below = below.max(size - up);
            } else {
                thick = thick.max(size);
            }
            k.out = Some(out);
        }
        crosses.push((thick.max(above + below), above));
    }
    if !wrap && let (Some(c), Some(first)) = (cross_known, crosses.first_mut()) {
        first.0 = c;
    }
    let cross_gaps = cross_gap * lines.len().saturating_sub(1) as f32;
    let sum: f32 = crosses.iter().map(|c| c.0).sum::<f32>() + cross_gaps;
    let cross = match cross_known {
        Some(c) => c,
        None => {
            let h = sum + down(&i);
            let h = e.height(id, space, f, Some(h)).unwrap_or(h) - down(&i);
            if !wrap && let Some(first) = crosses.first_mut() {
                first.0 = h;
            }
            h
        }
    };
    // §9.6: the lines in the container.
    let free = if wrap { cross - sum } else { 0.0 };
    let content = physical(s.flex.align_content, wrap_reversed, false);
    let stretches = matches!(content.at, Align::Normal | Align::Stretch | Align::Auto);
    if stretches && free > 0.0 && wrap {
        let each = free / crosses.len().max(1) as f32;
        crosses.iter_mut().for_each(|c| c.0 += each);
    }
    let (mut at_cross, between) = if stretches || !wrap {
        (0.0, 0.0)
    } else {
        distribute(content, free, lines.len())
    };

    let mut children: Vec<(BoxId, FragId, Point)> = vec![];
    let mut pending: Vec<Pending> = vec![];
    let mut baselines = (None, None);
    let justify = physical(s.flex.justify_content, reversed, row && rtl);
    for (l, (thick, above)) in lines.iter().zip(&crosses) {
        let list = &mut items[l.clone()];
        // Those that stretch are laid out again with their final thickness.
        for k in list.iter_mut() {
            if stretched(e, k, row) && (wrap || cross_known.is_none()) {
                let sp = space_of(e, k, item_space, row, main_definite, Some(*thick));
                let out = c.call(e.layout(c.clone(), k.id, sp)).await;
                k.out = Some(out);
            }
        }
        let gaps = main_gap * (list.len() - 1) as f32;
        let taken: f32 = list.iter().map(|k| k.main + k.margins).sum::<f32>() + gaps;
        let mut free = main - taken;
        let autos: usize = list.iter().map(|k| autos(e, k.id, row).0).sum();
        let each = if autos > 0 && free > 0.0 {
            let v = free / autos as f32;
            free = 0.0;
            v
        } else {
            0.0
        };
        let (mut x, between_items) = distribute(justify, free, list.len());
        let mut line_baseline = None;
        for k in list.iter() {
            let Some(out) = &k.out else { continue };
            let l = &e.style(k.id).layout;
            let m = &k.frame.margin;
            let (ms, me, cs, ce) = if row {
                (m[LEFT], m[RIGHT], m[TOP], m[BOTTOM])
            } else {
                (m[TOP], m[BOTTOM], m[LEFT], m[RIGHT])
            };
            let (am, zm) = if row {
                (l.margin.left.is_auto(), l.margin.right.is_auto())
            } else {
                (l.margin.top.is_auto(), l.margin.bottom.is_auto())
            };
            let ms = if am { each } else { ms };
            let me = if zm { each } else { me };
            let size = if row { out.size.width } else { out.size.height };
            let cross_size = if row { out.size.height } else { out.size.width };
            let main_at = if main_flipped {
                main - x - me - size
            } else {
                x + ms
            };
            x += ms + size + me + main_gap + between_items;
            // Physical ends of the line in the other axis.
            let line_at = if cross_flipped {
                cross - at_cross - thick
            } else {
                at_cross
            };
            let room = thick - cross_size - cs - ce;
            let (ca, cz) = if row {
                (l.margin.top.is_auto(), l.margin.bottom.is_auto())
            } else {
                (l.margin.left.is_auto(), l.margin.right.is_auto())
            };
            let start_is_low = !cross_flipped;
            // `start` goes by the writing direction, and `flex-start` by that of the lines.
            let low = |a: Align| match a {
                Align::FlexEnd => !start_is_low,
                Align::Start | Align::SelfStart => row || !rtl,
                Align::End | Align::SelfEnd => !(row || !rtl),
                Align::LastBaseline => !start_is_low,
                _ => start_is_low,
            };
            let cross_at = match (ca, cz) {
                (true, true) if room > 0.0 => room / 2.0,
                (true, false) if room > 0.0 => room,
                (true, _) | (_, true) => cs,
                _ => match k.align {
                    Align::Center | Align::AnchorCenter if room >= 0.0 || !k.safe => {
                        cs + room / 2.0
                    }
                    Align::Baseline if row => above - out.first_baseline.unwrap_or(out.size.height),
                    a if k.safe && room < 0.0 => {
                        let _ = a;
                        cs
                    }
                    a if low(a) => cs,
                    _ => cs + room,
                },
            };
            let r = relative(e, k.id, inner_w, definite);
            let (px, py) = if row {
                (main_at, line_at + cross_at)
            } else {
                (line_at + cross_at, main_at)
            };
            let p = Point {
                x: i[LEFT] + px + r.x,
                y: i[TOP] + py + r.y,
            };
            if row && k.align == Align::Baseline && line_baseline.is_none() {
                line_baseline = out.first_baseline.map(|b| b + p.y - r.y);
            }
            children.push((k.id, out.frag, p));
            pending.extend(out.pending.iter().map(|q| moved(*q, p)));
        }
        let own = line_baseline.or_else(|| {
            let k = list.first()?;
            let out = k.out.as_ref()?;
            let p = children.iter().find(|c| c.0 == k.id)?.2;
            Some(p.y + out.first_baseline.unwrap_or(out.size.height))
        });
        if baselines.0.is_none() {
            baselines.0 = own;
        }
        baselines.1 = own.or(baselines.1);
        at_cross += thick + cross_gap + between;
    }

    // Those out of flow: as if each one was the only item.
    for k in &b.children {
        if !e.get(*k).is_out_of_flow() {
            continue;
        }
        let ks = e.style(*k);
        let place = |a: Align, flipped: bool| {
            let v = match a {
                Align::Center | Align::SpaceAround | Align::SpaceEvenly | Align::AnchorCenter => {
                    0.5
                }
                Align::End | Align::FlexEnd | Align::SelfEnd | Align::LastBaseline => 1.0,
                _ => 0.0,
            };
            if flipped { 1.0 - v } else { v }
        };
        let m = place(justify.at, main_flipped);
        let a = physical(
            align_of(ks.flex.align_self, s.flex.align_items),
            wrap_reversed,
            false,
        );
        let x = place(a.at, cross_flipped);
        let (ax, ay) = if row { (m, x) } else { (x, m) };
        let inner_h = if row { cross } else { main };
        pending.push(Pending {
            id: *k,
            at: Point {
                x: i[LEFT] + ax * inner_w,
                y: i[TOP] + ay * inner_h,
            },
            anchor: (ax, ay),
        });
    }
    let size = Size {
        width,
        height: if row { cross } else { main } + down(&i),
    };
    let size = Size {
        height: space.height.unwrap_or(size.height),
        ..size
    };
    let (frag, pending) = c
        .call(e.finish(
            c.clone(),
            Finished {
                id,
                size,
                frame: f,
                children: children.into_iter().map(|c| (c.1, c.2)).collect(),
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

/// Automatic margins in the main axis and in the other one.
fn autos(e: &Flow, id: BoxId, row: bool) -> (usize, usize) {
    let m = &e.style(id).layout.margin;
    let h = usize::from(m.left.is_auto()) + usize::from(m.right.is_auto());
    let v = usize::from(m.top.is_auto()) + usize::from(m.bottom.is_auto());
    if row { (h, v) } else { (v, h) }
}

fn stretched(e: &Flow, k: &Item, row: bool) -> bool {
    let l = &e.style(k.id).layout;
    let cross = if row { &l.height } else { &l.width };
    matches!(k.align, Align::Normal | Align::Stretch)
        && *cross == style::Size::Auto
        && autos(e, k.id, row).1 == 0
}

async fn measure<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    parent: BoxId,
    id: BoxId,
    space: Space,
    row: bool,
    wrap: bool,
) -> Item {
    let ps = e.style(parent);
    let b = e.get(id);
    let l = &b.style.layout;
    let frame = e.frame(id, space.base);
    let i = frame.inner();
    let (inner, margins) = if row {
        (across(&i), across(&frame.margin))
    } else {
        (down(&i), down(&frame.margin))
    };
    let base_main = if row {
        Some(space.base)
    } else {
        space.base_height
    };
    let border = |v: &Length| -> Option<f32> {
        if v.has_percent() && base_main.is_none() {
            return None;
        }
        let v = v.resolve(base_main.unwrap_or(0.0));
        Some(if l.box_sizing == style::BoxSizing::ContentBox {
            v.max(0.0) + inner
        } else {
            v.max(inner)
        })
    };
    let a = align_of(b.style.flex.align_self, ps.flex.align_items);
    let mut item = Item {
        id,
        frame,
        base: 0.0,
        hypothetical: 0.0,
        limits: (0.0, f32::INFINITY),
        around: inner + margins,
        margins,
        main: 0.0,
        align: a.at,
        safe: a.overflow == AlignOverflow::Safe,
        out: None,
    };
    let (size, min, max) = if row {
        (&l.width, &l.min_width, &l.max_width)
    } else {
        (&l.height, &l.min_height, &l.max_height)
    };
    let size = match &b.style.flex.basis {
        style::Size::Auto => size,
        other => other,
    };
    // The thickness, if it is already known: with a proportion, the length comes from it.
    let cross_stretch = !wrap && stretched(e, &item, row);
    let by_ratio = || -> Option<f32> {
        let r = if b.is_replaced() { None } else { e.ratio(id) }?;
        if row {
            let mut h = e.height(id, space, frame, None);
            if h.is_none() && cross_stretch {
                h = space.base_height.map(|h| h - down(&frame.margin));
            }
            Some(e.width_from(id, h?, r, frame))
        } else {
            let w = match &l.width {
                style::Size::Length(v) => {
                    let v = v.resolve(space.base);
                    if l.box_sizing == style::BoxSizing::ContentBox {
                        v + across(&i)
                    } else {
                        v
                    }
                }
                _ if cross_stretch => space.base - across(&frame.margin),
                _ => return None,
            };
            Some(e.height_from(id, w, r, frame))
        }
    };
    let scroll = scrolls(b);
    let fixed = match size {
        style::Size::Length(v) => border(v),
        style::Size::Stretch => base_main.map(|m| m - margins),
        _ => None,
    };
    let fixed_own = match if row { &l.width } else { &l.height } {
        style::Size::Length(v) => border(v),
        _ => None,
    };
    let needs_min = *min == style::Size::Auto && !scroll;
    let content = if row {
        let from_ratio = by_ratio();
        let s = c
            .call(crate::sizes::content(e, c.clone(), id))
            .await
            .plus(inner);
        match from_ratio {
            Some(v) => MinMax {
                min: s.min.min(v),
                max: v,
            },
            None if b.is_replaced() => {
                let mut sp = space;
                if cross_stretch && let Some(h) = space.base_height {
                    sp.height = Some(h - down(&frame.margin));
                }
                sp.shrink = true;
                let w = crate::replaced::size(e, id, sp, frame, false).width;
                let w = if l.width == style::Size::Auto {
                    w
                } else {
                    s.max
                };
                MinMax { min: w, max: w }
            }
            None => s,
        }
    } else if fixed.is_none() || needs_min {
        let mut sp = space.shrink();
        if cross_stretch {
            sp.width = Some(clamp_width(
                e,
                id,
                space.base,
                &frame,
                space.base - across(&frame.margin),
            ));
        }
        // Its content, as if it said nothing of its height.
        let v = match by_ratio() {
            Some(v) => v,
            None => c.call(content_height(e, c.clone(), id, sp)).await,
        };
        MinMax::both(v)
    } else {
        MinMax::default()
    };
    item.base = match (size, fixed) {
        (_, Some(v)) => v,
        (style::Size::MinContent, _) => content.min,
        (style::Size::FitContent(_), _) if row => content.fit(space.base - margins),
        _ => content.max,
    };
    let of = |s: &style::Size| match s {
        style::Size::Length(v) => border(v),
        style::Size::MinContent => Some(content.min),
        style::Size::MaxContent => Some(content.max),
        style::Size::FitContent(_) => {
            Some(content.fit(base_main.unwrap_or(f32::INFINITY) - margins))
        }
        style::Size::Stretch => base_main.map(|m| m - margins),
        _ => None,
    };
    let most = match max {
        MaxSize::Length(v) => border(v).unwrap_or(f32::INFINITY),
        MaxSize::MinContent => content.min,
        MaxSize::MaxContent => content.max,
        MaxSize::FitContent(_) => content.fit(base_main.unwrap_or(f32::INFINITY) - margins),
        MaxSize::Stretch => base_main.map_or(f32::INFINITY, |m| m - margins),
        MaxSize::None => f32::INFINITY,
    };
    // §4.5: by default, not smaller than its content.
    let least = if needs_min {
        let v = content.min.min(most);
        fixed_own.map_or(v, |f| f.min(v))
    } else {
        of(min).unwrap_or(0.0)
    };
    let least = least.max(inner);
    item.limits = (least, most.max(least));
    item.hypothetical = item.base.min(item.limits.1).max(item.limits.0);
    item.main = item.hypothetical;
    item
}

/// The height with border and padding of the content alone.
async fn content_height<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, mut space: Space) -> f32 {
    let l = &e.style(id).layout;
    if l.height == style::Size::Auto
        && matches!(l.min_height, style::Size::Auto)
        && l.max_height == MaxSize::None
    {
        return c.call(e.layout(c.clone(), id, space)).await.size.height;
    }
    // With limits or with a height of its own, what is inside has to be asked for.
    if e.get(id).is_replaced() {
        return c.call(e.layout(c.clone(), id, space)).await.size.height;
    }
    space.base_height = None;
    space.height = None;
    let frame = e.frame(id, space.base);
    let out = c.call(e.layout(c.clone(), id, space)).await;
    let f = e.frag(out.frag);
    let bottom = f
        .children
        .iter()
        .map(|(g, p)| {
            let k = e.frag(*g);
            let m = if matches!(k.body, crate::fragment::Body::Box) && e.get(k.id).is_in_flow() {
                e.frame(k.id, space.base).margin[BOTTOM]
            } else {
                0.0
            };
            p.y + k.size.height + m
        })
        .fold(frame.border[TOP] + frame.padding[TOP], f32::max);
    bottom + frame.border[BOTTOM] + frame.padding[BOTTOM]
}

/// A width within `min-width` and `max-width`.
pub fn clamp_width(e: &Flow, id: BoxId, base: f32, f: &Frame, w: f32) -> f32 {
    let l = &e.style(id).layout;
    let inner = across(&f.inner());
    let border = |v: &Length| {
        let v = v.resolve(base);
        if l.box_sizing == style::BoxSizing::ContentBox {
            v + inner
        } else {
            v
        }
    };
    let mut w = w;
    if let MaxSize::Length(m) = &l.max_width {
        w = w.min(border(m));
    }
    if let style::Size::Length(m) = &l.min_width {
        w = w.max(border(m));
    }
    w.max(inner)
}

/// §9.7.
fn flexible(e: &Flow, items: &mut [Item], room: f32) {
    let sum: f32 = items.iter().map(|k| k.hypothetical + k.margins).sum();
    let grow = sum < room;
    let factor = |k: &Item| {
        let f = &e.style(k.id).flex;
        if grow { f.grow } else { f.shrink }
    };
    let mut frozen: Vec<bool> = items
        .iter()
        .map(|k| {
            factor(k) == 0.0
                || (grow && k.base > k.hypothetical)
                || (!grow && k.base < k.hypothetical)
        })
        .collect();
    let free = |items: &[Item], frozen: &[bool]| {
        room - items
            .iter()
            .zip(frozen)
            .map(|(k, z)| k.margins + if *z { k.main } else { k.base })
            .sum::<f32>()
    };
    for k in items.iter_mut() {
        k.main = k.hypothetical;
    }
    let initial = free(items, &frozen);
    while frozen.contains(&false) {
        let mut left = free(items, &frozen);
        let factors: f32 = items
            .iter()
            .zip(&frozen)
            .filter(|(_, z)| !**z)
            .map(|(k, _)| factor(k))
            .sum();
        if factors < 1.0 && (initial * factors).abs() < left.abs() {
            left = initial * factors;
        }
        let scaled: f32 = items
            .iter()
            .zip(&frozen)
            .filter(|(_, z)| !**z)
            .map(|(k, _)| factor(k) * (k.base - (k.around - k.margins)).max(0.0))
            .sum();
        let mut violation = 0.0;
        let mut wrong: Vec<f32> = vec![0.0; items.len()];
        for (n, k) in items.iter_mut().enumerate() {
            if frozen[n] {
                continue;
            }
            let v = if left == 0.0 {
                k.base
            } else if grow {
                k.base + left * factor(k) / factors
            } else if scaled > 0.0 {
                let inner = (k.base - (k.around - k.margins)).max(0.0);
                k.base + left * factor(k) * inner / scaled
            } else {
                k.base
            };
            let held = v.min(k.limits.1).max(k.limits.0);
            wrong[n] = held - v;
            violation += held - v;
            k.main = held;
        }
        for (n, z) in frozen.iter_mut().enumerate() {
            *z |= violation.abs() < 0.001
                || (violation > 0.0 && wrong[n] > 0.0)
                || (violation < 0.0 && wrong[n] < 0.0);
        }
    }
}

/// With its final length, and stretched to `thick` if it has to be.
fn space_of(
    e: &Flow,
    k: &Item,
    space: Space,
    row: bool,
    main_definite: bool,
    thick: Option<f32>,
) -> Space {
    let mut s = space.shrink();
    let stretch = stretched(e, k, row);
    let m = &k.frame.margin;
    if row {
        s.width = Some(k.main);
        if stretch && let Some(t) = thick {
            let h = (t - down(m)).max(0.0);
            let limits = Space {
                height: None,
                ..space
            };
            s.height = Some(e.height(k.id, limits, k.frame, Some(h)).unwrap_or(h));
        }
    } else {
        s.height = Some(k.main);
        s.height_is_definite = main_definite;
        if stretch && let Some(t) = thick {
            s.width = Some(clamp_width(e, k.id, space.base, &k.frame, t - across(m)));
        } else {
            s.available = space.base;
        }
    }
    s
}
