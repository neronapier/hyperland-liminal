//! How narrow and how wide the content of a box wants to be, before knowing where it goes.
use crate::{
    flow::{Flow, MinMax, Space, across},
    task::Calls,
    tree::{BoxId, Kind},
};
use lb_css::style::{self, BoxSizing, MaxSize};

/// Of the content alone. `tall` is the height that the percentages of what is inside refer to; for something replaced,
/// that of its container.
pub async fn content<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, tall: Option<f32>) -> MinMax {
    let tall = tall.filter(|_| e.is_tall(id));
    let key = tall.map(f32::to_bits);
    let find = |m: &mut crate::reuse::Memo| m.sizes.iter().find(|s| s.0 == key).map(|s| s.1);
    if let Some(s) = e.memo(id, find) {
        return s;
    }
    let keep = |v: MinMax| {
        e.memo(id, |m| {
            if m.sizes.len() >= 4 {
                m.sizes.remove(0);
            }
            m.sizes.push((key, v));
        });
    };
    let b = e.get(id);
    let s = &b.style;
    let mut out = MinMax::default();
    if s.layout.contain.size {
        keep(out);
        return out;
    }
    match b.kind {
        Kind::Replaced(_) => {
            let f = e.frame(id, 0.0);
            let size = crate::replaced::size(
                e,
                id,
                Space::new(0.0, tall),
                f,
                crate::replaced::Ask::Measuring,
            );
            out = MinMax::both((size.width - across(&f.inner())).max(0.0));
        }
        Kind::Table => out = c.call(crate::table::sizes(e, c.clone(), id)).await,
        Kind::Grid => out = c.call(crate::grid::sizes(e, c.clone(), id)).await,
        Kind::Flex => {
            out = c.call(crate::flex::sizes(e, c.clone(), id, tall)).await;
        }
        _ => {
            if b.inline.is_some() {
                out = c.call(crate::lines::sizes(e, c.clone(), id, tall)).await;
            }
            // Those that float go one beside the other.
            let mut floats = 0.0f32;
            for k in &b.children {
                let k_box = e.get(*k);
                if k_box.is_out_of_flow() {
                    continue;
                }
                let w = c.call(outer(e, c.clone(), *k, 0.0, tall)).await;
                out.min = out.min.max(w.min);
                if k_box.style.layout.clear != style::Clear::None {
                    floats = 0.0;
                }
                if k_box.is_float() {
                    floats += w.max;
                    out.max = out.max.max(floats);
                } else if e.is_independent(*k) {
                    out.max = out.max.max(floats + w.max);
                    floats = 0.0;
                } else {
                    out.max = out.max.max(w.max);
                    if e.get(*k).inline.is_some() {
                        out.max = out.max.max(floats + w.max);
                    }
                    floats = 0.0;
                }
            }
            let l = &s.layout;
            if l.columns.count.is_some() || l.columns.width.is_some() {
                let n = l.columns.count.unwrap_or(1).max(1) as f32;
                let gap = crate::columns::gap(e, id, 0.0);
                let one = l.columns.width.as_ref().map(|w| w.resolve(0.0));
                let wide = one.unwrap_or(0.0).max(out.max);
                let narrow = one.map_or(out.min, |w| w.min(out.min.max(w)));
                out.max = wide * n + gap * (n - 1.0);
                out.min = if one.is_some() {
                    narrow
                } else {
                    out.min * n + gap * (n - 1.0)
                };
            }
        }
    }
    out.max = out.max.max(out.min);
    keep(out);
    out
}

/// What a box adds to its container: with its margins, and with the sizes that its style says. The percentages of
/// `base`, that is 0 when it is not known, and of `tall`.
pub async fn outer<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    id: BoxId,
    base: f32,
    tall: Option<f32>,
) -> MinMax {
    let f = e.frame(id, base);
    c.call(border_box(e, c.clone(), id, base, tall))
        .await
        .plus(across(&f.margin))
}

pub async fn border_box<'a>(
    e: &'a Flow<'a>,
    c: Calls<'a>,
    id: BoxId,
    base: f32,
    tall: Option<f32>,
) -> MinMax {
    let b = e.get(id);
    let l = &b.style.layout;
    let f = e.frame(id, base);
    let inner = across(&f.inner());
    let known = base > 0.0;
    let length = |v: &lb_css::Length| -> Option<f32> {
        if v.has_percent() && !known {
            return None;
        }
        let v = v.resolve(base);
        Some(if l.box_sizing == BoxSizing::ContentBox {
            v.max(0.0) + inner
        } else {
            v.max(inner)
        })
    };
    let of = |s: &style::Size, all: MinMax| match s {
        style::Size::Length(v) => length(v).map(MinMax::both),
        style::Size::MinContent => Some(MinMax::both(all.min)),
        style::Size::MaxContent => Some(MinMax::both(all.max)),
        style::Size::FitContent(Some(v)) if !v.has_percent() || known => Some(MinMax {
            min: all.min,
            max: all.fit(v.resolve(base) - across(&f.margin)),
        }),
        _ => None,
    };
    let fixed = match &l.width {
        style::Size::Length(v) if b.kind != Kind::Table => length(v),
        _ => None,
    };
    let all = match fixed {
        Some(_)
            if matches!(l.min_width, style::Size::Auto | style::Size::Length(_))
                && matches!(l.max_width, MaxSize::None | MaxSize::Length(_)) =>
        {
            MinMax::default()
        }
        _ => {
            let inside = if b.is_replaced() {
                tall
            } else {
                e.inner_height(id, Space::new(base, tall), f)
            };
            c.call(content(e, c.clone(), id, inside)).await.plus(inner)
        }
    };
    let space = Space::new(base, tall);
    let by_ratio = e
        .ratio(id)
        .filter(|_| !b.is_replaced())
        .and_then(|r| Some(e.width_from(id, e.height(id, space, f, None)?, r, f)));
    let own = all;
    let all = match by_ratio {
        Some(w) => MinMax::both(w),
        None if b.is_replaced() => all,
        None => {
            let (least, most) = e.through_ratio(id, space, f);
            MinMax {
                min: all.min.min(most).max(least),
                max: all.max.min(most).max(least),
            }
        }
    };
    let mut out = match fixed {
        Some(w) => MinMax::both(w),
        None => match by_ratio {
            Some(mut w) => {
                if l.min_width == style::Size::Auto && !crate::flow::scrolls(b) {
                    w = w.max(own.min);
                }
                MinMax::both(w)
            }
            None => of(&l.width, all).unwrap_or(all),
        },
    };
    // A fixed table with a percentage wants all that there is.
    if b.kind == Kind::Table
        && !known
        && matches!(&l.width, style::Size::Length(v) if v.has_percent())
        && b.style.layout.table_layout == style::TableLayout::Fixed
    {
        out.max = out.max.max(1e6);
    }
    // A table is never narrower than what is in it.
    if b.kind == Kind::Table
        && let style::Size::Length(v) = &l.width
        && let Some(w) = length(v)
    {
        out = MinMax::both(w.max(all.min));
    }
    // Something with its own size that is asked for in percentages can shrink to nothing.
    if b.is_replaced() {
        let percent = matches!(&l.width, style::Size::Length(v) if v.has_percent())
            || matches!(&l.max_width, MaxSize::Length(v) if v.has_percent());
        if percent && !known {
            out.min = inner;
        }
    }
    let most = match &l.max_width {
        MaxSize::Length(v) => length(v).unwrap_or(f32::INFINITY),
        MaxSize::MinContent => all.min,
        MaxSize::MaxContent => all.max,
        _ => f32::INFINITY,
    };
    out.min = out.min.min(most);
    out.max = out.max.min(most);
    if let Some(m) = of(&l.min_width, all) {
        out.min = out.min.max(m.min);
        out.max = out.max.max(m.max);
    }
    out
}
