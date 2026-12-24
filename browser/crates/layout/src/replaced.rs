//! Things whose content is not laid out by CSS: images, drawings and form fields.
use crate::{
    Picture, Size, background,
    flow::{Finished, Flow, Frame, LEFT, Out, Space, Strut, TOP, across, down, is_rtl},
    task::Calls,
    tree::{BoxId, Kind, Replaced},
};
use lb_css::{
    Length,
    style::{self, BoxSizing, Image, MaxSize},
};
use lb_dom::NodeId;
use lb_gfx::{Point, Rect};

/// Width, height and proportion of its own, if it has them.
type Natural = (Option<f32>, Option<f32>, Option<f32>);

/// If it is the bullet of a list.
fn marks(e: &Flow, id: BoxId) -> bool {
    (e.get(id).parent)
        .and_then(|p| e.get(p).pseudo)
        .is_some_and(crate::tree::is_marker)
}

/// `content: url()` in an element takes the place of all that it has, once the image is here.
pub fn instead(r: &dyn crate::Resources, i: &Image, s: &lb_css::ComputedStyle) -> Option<Image> {
    let find = |i: &Image| match i {
        Image::Url(u) => r.picture_at(u),
        _ => None,
    };
    background::drawn(i, s, &find, (300.0, 150.0)).map(|_| i.clone())
}

/// `size`: only that matters, and not how it looks.
pub fn picture(e: &Flow, id: BoxId, size: bool) -> Option<Picture> {
    let b = e.get(id);
    let oriented = |p: Picture| match b.style.text.image_orientation {
        style::ImageOrientation::FromImage => p,
        style::ImageOrientation::None if size => p.size_as_stored(),
        style::ImageOrientation::None => p.unturned(),
    };
    match (b.kind, b.node) {
        (Kind::Replaced(Replaced::Image), Some(n)) => {
            let p = e.resources.picture(n)?;
            Some(oriented(p))
        }
        (Kind::Replaced(Replaced::Generated), _) => match &b.image {
            Some(i) => {
                let find = |i: &Image| match i {
                    Image::Url(u) => e.resources.picture_at(u).map(oriented),
                    _ => None,
                };
                let room = if marks(e, id) {
                    (b.style.font.size, b.style.font.size)
                } else {
                    (300.0, 150.0)
                };
                background::drawn(i, &b.style, &find, room)
            }
            None => None,
        },
        _ => None,
    }
}

fn number(e: &Flow, n: NodeId, name: &str) -> Option<f32> {
    e.document
        .element(n)?
        .attribute(name)?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|v| *v > 0 && *v < 10_000)
        .map(|v| v as f32)
}

pub fn natural(e: &Flow, id: BoxId) -> Natural {
    let b = e.get(id);
    let Kind::Replaced(kind) = b.kind else {
        return (None, None, None);
    };
    let s = &*b.style;
    let em = s.font.size;
    let line = || {
        let (a, b) = e.line_box(s);
        a + b
    };
    let zero = || e.font(s).metrics().zero;
    let fixed = |w: f32, h: f32| (Some(w), Some(h), None);
    match kind {
        Replaced::Image | Replaced::Generated => match picture(e, id, true) {
            Some(p) if (p.width, p.height, p.ratio) == (None, None, None) && marks(e, id) => {
                fixed(em, em)
            }
            Some(p) => (p.width, p.height, p.ratio),
            None => match b.tag.as_deref() {
                Some(t @ ("canvas" | "video")) => {
                    let side = |name, usual| {
                        let v = b.node.filter(|_| t == "canvas");
                        v.and_then(|n| number(e, n, name)).unwrap_or(usual)
                    };
                    let (w, h) = (side("width", 300.0), side("height", 150.0));
                    (Some(w), Some(h), Some(w / h))
                }
                _ => fixed(0.0, 0.0),
            },
        },
        Replaced::Svg => {
            let p = b.node.and_then(|n| crate::svg::natural_size(e.document, n));
            p.unwrap_or((None, None, None))
        }
        Replaced::Frame => (Some(300.0), Some(150.0), None),
        Replaced::Field => {
            let Some(n) = b.node else {
                return fixed(0.0, 0.0);
            };
            if let Some(label) = crate::forms::button_label(e.document, n) {
                return fixed(e.font(s).width(&label), line());
            }
            if crate::forms::kind(e.document, n) == "file" {
                let font = e.font(s);
                let all = font.width(crate::forms::file_button(e.document, n))
                    + font.width(crate::forms::no_file());
                return fixed((all + 2.0 * em).ceil(), line() + 6.0);
            }
            let kind = crate::forms::kind(e.document, n);
            if crate::dates::is_date(&kind) {
                let text = e.font(s).width(&crate::dates::blank(&kind));
                return fixed((text * 1.08).ceil() + 2.0 * crate::forms::ARROW, line());
            }
            let size = number(e, n, "size").unwrap_or(20.0);
            fixed((size * zero()).ceil(), line())
        }
        Replaced::TextArea => {
            let n = b.node;
            let cols = n.and_then(|n| number(e, n, "cols")).unwrap_or(20.0);
            let rows = n.and_then(|n| number(e, n, "rows")).unwrap_or(2.0);
            fixed((cols * zero()).ceil(), rows * line())
        }
        Replaced::Select => {
            let Some(n) = b.node else {
                return fixed(0.0, 0.0);
            };
            let widest = crate::forms::options(e.document, n)
                .map(|o| e.font(s).width(&crate::forms::label(e.document, o)))
                .fold(0.0, f32::max);
            let arrow = if s.layout.appearance == style::Appearance::None {
                0.0
            } else {
                crate::forms::ARROW
            };
            fixed(widest.ceil() + arrow, line())
        }
        Replaced::Check => fixed(13.0, 13.0),
        Replaced::Range => fixed(129.0, 16.0),
        Replaced::Progress => fixed(10.0 * em, em),
        Replaced::Meter => fixed(5.0 * em, em),
        Replaced::ColorField => fixed(44.0, 23.0),
    }
}

/// How the size of something replaced is asked for.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Size,
    /// Nothing is known of what contains it.
    Measuring,
    /// As if its style said nothing of its width, or of its height.
    FreeWidth,
    FreeHeight,
}

/// With border and padding.
pub fn size(e: &Flow, id: BoxId, space: Space, f: Frame, ask: Ask) -> Size {
    let measuring = ask == Ask::Measuring;
    let s = e.style(id);
    let l = &s.layout;
    let i = f.inner();
    let (iw, ih) = (across(&i), down(&i));
    let (nw, nh, nr) = natural(e, id);
    let (ratio, own) = match l.aspect_ratio.ratio {
        Some((w, h)) if w > 0.0 && h > 0.0 && !(l.aspect_ratio.auto && nr.is_some()) => {
            (Some(w / h), true)
        }
        _ => (nr, false),
    };
    // The one of the style is of the box that `box-sizing` says.
    let border = own && !l.aspect_ratio.auto && l.box_sizing == BoxSizing::BorderBox;
    let (bw, bh) = if border { (iw, ih) } else { (0.0, 0.0) };
    let to_h = |w: f32, r: f32| ((w + bw) / r - bh).max(0.0);
    let to_w = |h: f32, r: f32| ((h + bh) * r - bw).max(0.0);
    let base = (!measuring).then_some(space.base);
    let content = |v: &Length, base: Option<f32>, inner: f32| -> Option<f32> {
        if v.has_percent() && base.is_none() {
            return None;
        }
        let v = v.resolve(base.unwrap_or(0.0));
        Some(if l.box_sizing == BoxSizing::BorderBox {
            (v - inner).max(0.0)
        } else {
            v.max(0.0)
        })
    };
    let of = |v: &style::Size, base: Option<f32>, inner: f32, own: Option<f32>, fill: f32| match v {
        style::Size::Length(v) => content(v, base, inner),
        // The same as nothing, but as a limit.
        style::Size::MinContent | style::Size::MaxContent | style::Size::FitContent(_) => own,
        style::Size::Stretch => base.map(|_| (fill - inner).max(0.0)),
        _ => None,
    };
    let most = |v: &MaxSize, base: Option<f32>, inner: f32, own: Option<f32>, fill: f32| {
        let v = match v {
            MaxSize::Length(v) => content(v, base, inner),
            MaxSize::None => None,
            MaxSize::Stretch => base.map(|_| (fill - inner).max(0.0)),
            _ => own,
        };
        v.unwrap_or(f32::INFINITY)
    };
    let fill_w = space.available - across(&f.margin);
    let fill_h = space.base_height.unwrap_or(0.0) - down(&f.margin);
    let w = space
        .width
        .map(|w| (w - iw).max(0.0))
        .or_else(|| of(&l.width, base, iw, None, fill_w).filter(|_| ask != Ask::FreeWidth));
    let h = space.height.map(|h| (h - ih).max(0.0)).or_else(|| {
        let h = of(&l.height, space.base_height, ih, None, fill_h);
        h.filter(|_| ask != Ask::FreeHeight)
    });
    // How large it would be by itself, when the other side is known.
    let nw = h.zip(ratio).map(|(h, r)| to_w(h, r)).or(nw);
    let nh = w.zip(ratio).map(|(w, r)| to_h(w, r)).or(nh);
    let (mut min_w, mut max_w) = (
        of(&l.min_width, base, iw, nw, fill_w).unwrap_or(0.0),
        most(&l.max_width, base, iw, nw, fill_w),
    );
    let (mut min_h, mut max_h) = (
        of(&l.min_height, space.base_height, ih, nh, fill_h).unwrap_or(0.0),
        most(&l.max_height, space.base_height, ih, nh, fill_h),
    );
    if space.width.is_some() || ask == Ask::FreeWidth {
        (min_w, max_w) = (0.0, f32::INFINITY);
    }
    if space.height.is_some() || ask == Ask::FreeHeight {
        (min_h, max_h) = (0.0, f32::INFINITY);
    }
    let cw = |v: f32| v.min(max_w).max(min_w);
    let ch = |v: f32| v.min(max_h).max(min_h);
    let (w, h) = match (w, h) {
        (Some(w), Some(h)) => (cw(w), ch(h)),
        (Some(w), None) => {
            let w = cw(w);
            (w, ch(ratio.map_or(nh.unwrap_or(150.0), |r| to_h(w, r))))
        }
        (None, Some(h)) => {
            let h = ch(h);
            (cw(ratio.map_or(nw.unwrap_or(300.0), |r| to_w(h, r))), h)
        }
        (None, None) => {
            let w = match (nw, nh, ratio) {
                (Some(w), ..) => w,
                (None, Some(h), Some(r)) => to_w(h, r),
                (None, None, Some(_)) if !measuring => (fill_w - iw).max(0.0),
                _ => 300.0,
            };
            let h = match (nh, ratio) {
                (Some(h), _) if (nw.is_some() && !own) || ratio.is_none() => h,
                (_, Some(r)) => to_h(w, r),
                _ => 150.0,
            };
            constrain(
                w,
                h,
                ratio,
                (min_w, max_w.max(min_w)),
                (min_h, max_h.max(min_h)),
            )
        }
    };
    Size {
        width: w + iw,
        height: h + ih,
    }
}

/// The table of CSS 2 §10.4: within its limits and keeping the proportion while it is possible.
fn constrain(w: f32, h: f32, ratio: Option<f32>, wl: (f32, f32), hl: (f32, f32)) -> (f32, f32) {
    let (fw, fh) = (w.clamp(wl.0, wl.1), h.clamp(hl.0, hl.1));
    if ratio.is_none() || w <= 0.0 || h <= 0.0 {
        return (fw, fh);
    }
    let (over_w, over_h) = (w > wl.1, h > hl.1);
    let (under_w, under_h) = (w < wl.0, h < hl.0);
    match (over_w, over_h, under_w, under_h) {
        (true, true, ..) if wl.1 / w <= hl.1 / h => (wl.1, (wl.1 * h / w).max(hl.0)),
        (true, true, ..) => ((hl.1 * w / h).max(wl.0), hl.1),
        (_, _, true, true) if wl.0 / w <= hl.0 / h => ((hl.0 * w / h).min(wl.1), hl.0),
        (_, _, true, true) => (wl.0, (wl.0 * h / w).min(hl.1)),
        (true, _, _, true) => (wl.1, hl.0),
        (_, true, true, _) => (wl.0, hl.1),
        (true, ..) => (wl.1, (wl.1 * h / w).max(hl.0)),
        (_, true, ..) => ((hl.1 * w / h).max(wl.0), hl.1),
        (_, _, true, _) => (wl.0, (wl.0 * h / w).min(hl.1)),
        (.., true) => ((hl.0 * w / h).min(wl.1), hl.0),
        _ => (w, h),
    }
}

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space) -> Out {
    let f = e.frame(id, space.base);
    let size = size(e, id, space, f, Ask::Size);
    let b = e.get(id);
    // Marks stand on the line, whatever their margins are.
    let mut baseline = (b.kind == Kind::Replaced(Replaced::Check)).then_some(size.height);
    let mut children = vec![];
    if let (Kind::Replaced(kind), Some(inner)) = (b.kind, b.children.first()) {
        // The text of a field.
        let i = f.inner();
        let mut room = Rect::new(
            i[LEFT],
            i[TOP],
            (size.width - across(&i)).max(0.0),
            (size.height - down(&i)).max(0.0),
        );
        let opens = kind == Replaced::Select
            || kind == Replaced::Field
                && b.node
                    .is_some_and(|n| crate::dates::is_date(&crate::forms::kind(e.document, n)));
        if opens && b.style.layout.appearance != style::Appearance::None {
            let arrow = crate::forms::ARROW.min(room.width);
            room.width -= arrow;
            if is_rtl(&b.style) {
                room.x += arrow;
            }
        }
        let mut space = Space::new(room.width, None).with_width(room.width);
        if kind == Replaced::TextArea {
            space.height = Some(room.height);
        }
        let o = c.call(e.layout(c.clone(), *inner, space)).await;
        // In the middle, also if it is taller than the field.
        let y = room.y + ((room.height - o.size.height) / 2.0).round();
        baseline = o.first_baseline.map(|b| b + y);
        children.push((o.frag, Point { x: room.x, y }));
    }
    let (frag, pending) = c
        .call(e.finish(
            c.clone(),
            Finished {
                id,
                size,
                frame: f,
                children,
                pending: vec![],
            },
        ))
        .await;
    Out {
        frag,
        size,
        first_baseline: baseline,
        last_baseline: baseline.filter(|_| b.kind != Kind::Replaced(Replaced::TextArea)),
        end: Strut::default(),
        pending,
    }
}
