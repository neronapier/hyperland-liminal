//! What is out of flow: `absolute` and `fixed`.
use crate::{
    block::inline_rect,
    flex::own_side,
    flow::{BOTTOM, Flow, LEFT, Pending, RIGHT, Space, TOP, down, is_rtl, moved},
    fragment::FragId,
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::style::{self, Position};
use lb_gfx::{Point, Rect};

/// Places what waited for this box, and returns what waits for another one.
pub async fn place<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    id: BoxId,
    frag: FragId,
    pending: Vec<Pending>,
) -> Vec<Pending> {
    let mut left = vec![];
    let mut queue = pending;
    let mut at = 0;
    while at < queue.len() {
        let p = queue[at];
        at += 1;
        let b = e.get(p.id);
        let target = if b.style.layout.position == Position::Fixed {
            b.fixed_in
        } else {
            b.absolute_in
        };
        // An inline has no layout of its own: its container does it.
        let mut holder = target;
        while e.get(holder).kind == Kind::Inline {
            holder = e.get(holder).parent.unwrap_or(BoxId::ROOT);
        }
        if holder != id {
            left.push(p);
            continue;
        }
        let mut area = {
            let f = e.frag(frag);
            Rect::new(0.0, 0.0, f.size.width, f.size.height).grown(f.border.map(|v| -v))
        };
        if holder != target {
            let children = e.frag(frag).children.clone();
            if let Some(r) = inline_rect(e, target, &children) {
                area = r;
            }
        } else if let Some(r) = e.areas.borrow().get(&p.id).filter(|_| b.parent == Some(id)) {
            area = *r;
        } else if id == BoxId::ROOT {
            // Not the whole page: the first window.
            area = Rect::new(0.0, 0.0, e.viewport.width, e.viewport.height);
        }
        let (child, point, more) = c.call(one(e, c.clone(), p, area)).await;
        e.change(frag, |f| f.children.push((child, point)));
        queue.extend(more.into_iter().map(|q| moved(q, point)));
    }
    left
}

async fn one<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    p: Pending,
    area: Rect,
) -> (FragId, Point, Vec<Pending>) {
    let id = p.id;
    let b = e.get(id);
    let s = &*b.style;
    let l = &s.layout;
    let f = e.frame(id, area.width);
    let (left, right) = (
        l.inset.left.resolve(area.width),
        l.inset.right.resolve(area.width),
    );
    let (top, bottom) = (
        l.inset.top.resolve(area.height),
        l.inset.bottom.resolve(area.height),
    );
    let rtl = b.parent.is_some_and(|p| is_rtl(e.style(p)));
    let (ml, mr) = (l.margin.left.is_auto(), l.margin.right.is_auto());
    let (mt, mb) = (l.margin.top.is_auto(), l.margin.bottom.is_auto());
    let static_x = p.at.x - area.x;
    let static_y = p.at.y - area.y;
    // Between both ends if there are, and if not from where it would have been.
    let room = match (left, right) {
        (Some(a), Some(b)) => area.width - a - b,
        (Some(a), None) => area.width - a,
        (None, Some(b)) => area.width - b,
        (None, None) if p.anchor.0 == 0.0 => area.width - static_x,
        (None, None) if p.anchor.0 == 1.0 => static_x,
        _ => 2.0 * static_x.min(area.width - static_x),
    };
    // With both ends, how it is aligned between them.
    let side = |a: style::Alignment, both: bool, rtl: bool| {
        let v = own_side(a.at, rtl, is_rtl(s)).filter(|_| both)?;
        Some((v, a.overflow == style::AlignOverflow::Unsafe))
    };
    let holder_rtl = is_rtl(e.style(b.absolute_in));
    let justify = side(
        s.flex.justify_self,
        left.is_some() && right.is_some(),
        holder_rtl,
    );
    let align = side(s.flex.align_self, top.is_some() && bottom.is_some(), false);
    let own_size = b.is_replaced() || b.kind == Kind::Table;
    let mut space = Space::new(area.width, Some(area.height));
    // A table is never wider than what contains it, also if an end is out of it.
    let most = if b.kind == Kind::Table {
        area.width
    } else {
        f32::INFINITY
    };
    space.available = room.clamp(0.0, most.max(0.0));
    space.shrink = !(left.is_some() && right.is_some()) || own_size || justify.is_some();
    let ratio = e.ratio(id).is_some();
    if let (Some(a), Some(z), style::Size::Auto, false) = (top, bottom, &l.height, own_size)
        && !(ratio && (left.is_none() || right.is_none()))
        && !(ratio && !matches!(l.width, style::Size::Auto))
        && !ratio
        && align.is_none()
    {
        let h = area.height - a - z - down(&f.margin);
        // Minimum and maximum count as if this was what it asked for.
        let h = e.height(id, space, f, Some(h.max(0.0))).unwrap_or(h);
        space.height = Some(h);
    }
    let out = c.call(e.layout(c.clone(), id, space)).await;
    let size = out.size;
    let axis = |start: Option<f32>,
                end: Option<f32>,
                autos: (bool, bool),
                margins: (f32, f32),
                size: f32,
                area: f32,
                at: f32,
                anchor: f32,
                reverse: bool,
                side: Option<(f32, bool)>| {
        match (start, end) {
            (Some(a), Some(z)) => {
                let free = area - a - z - size - margins.0 - margins.1;
                if let (Some((side, any)), (false, false)) = (side, autos)
                    && (free > 0.0 || any)
                {
                    return a + margins.0 + free * side;
                }
                match autos {
                    (true, true) if free >= 0.0 || !reverse && anchor == 2.0 => a + free / 2.0,
                    (true, true) if reverse => a + free,
                    (true, true) => a,
                    (true, false) => a + free,
                    (false, true) => a + margins.0,
                    _ if reverse => a + margins.0 + free,
                    _ => a + margins.0,
                }
            }
            (Some(a), None) => a + margins.0,
            (None, Some(z)) => area - z - margins.1 - size,
            (None, None) => at + margins.0 - anchor * (size + margins.0 + margins.1),
        }
    };
    let x = axis(
        left,
        right,
        (ml, mr),
        (f.margin[LEFT], f.margin[RIGHT]),
        size.width,
        area.width,
        static_x,
        p.anchor.0,
        rtl,
        justify,
    );
    let y = axis(
        top,
        bottom,
        (mt, mb),
        (f.margin[TOP], f.margin[BOTTOM]),
        size.height,
        area.height,
        static_y,
        p.anchor.1,
        false,
        align,
    );
    let at = Point {
        x: area.x + x,
        y: area.y + y,
    };
    (out.frag, at, out.pending)
}
