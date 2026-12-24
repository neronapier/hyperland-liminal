//! Things whose content is not laid out by CSS: images, drawings and form fields.
use crate::{
    Picture, Size,
    flow::{Finished, Flow, Frame, Out, Space, Strut, TOP, across, down},
    task::Calls,
    tree::{BoxId, Kind, Replaced},
};
use lb_css::{
    Length,
    style::{self, BoxSizing, Image, MaxSize},
};
use lb_dom::NodeId;

/// Width, height and proportion of its own, if it has them.
type Natural = (Option<f32>, Option<f32>, Option<f32>);

pub fn picture(e: &Flow, id: BoxId) -> Option<Picture> {
    let b = e.get(id);
    match (b.kind, b.node) {
        (Kind::Replaced(Replaced::Image), Some(n)) => e.resources.picture(n),
        (Kind::Replaced(Replaced::Svg), Some(n)) => {
            crate::svg::inline_picture(e.document, e.styles, e.fonts, n)
        }
        (Kind::Replaced(Replaced::Generated), _) => match &b.image {
            Some(Image::Url(u)) => e.resources.picture_at(u),
            _ => None,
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

fn natural(e: &Flow, id: BoxId) -> Natural {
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
        Replaced::Image | Replaced::Generated => match picture(e, id) {
            Some(p) => (p.width, p.height, p.ratio),
            None => fixed(0.0, 0.0),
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
            if let Some(label) = crate::forms::button_label(e, n) {
                return fixed(e.font(s).width(&label), line());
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
            let options = crate::forms::options(e, n);
            let widest = options
                .iter()
                .map(|o| e.font(s).width(&o.text))
                .fold(0.0, f32::max);
            let rows = crate::forms::visible_rows(e, n);
            if rows > 1 {
                fixed(widest.ceil() + 8.0, rows as f32 * line())
            } else {
                fixed(widest.ceil() + crate::forms::ARROW, line())
            }
        }
        Replaced::Check => fixed(13.0, 13.0),
        Replaced::Range => fixed(129.0, 16.0),
        Replaced::Progress => fixed(10.0 * em, em),
        Replaced::Meter => fixed(5.0 * em, em),
        Replaced::ColorField => fixed(44.0, 23.0),
    }
}

/// With border and padding. `measuring`: nothing is known of what contains it.
pub fn size(e: &Flow, id: BoxId, space: Space, f: Frame, measuring: bool) -> Size {
    let s = e.style(id);
    let l = &s.layout;
    let i = f.inner();
    let (iw, ih) = (across(&i), down(&i));
    let (nw, nh, nr) = natural(e, id);
    let ratio = match l.aspect_ratio.ratio {
        Some((w, h)) if !(l.aspect_ratio.auto && nr.is_some()) => Some(w / h),
        _ => nr,
    };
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
        style::Size::MinContent | style::Size::MaxContent | style::Size::FitContent(_) => own,
        style::Size::Stretch => base.map(|_| (fill - inner).max(0.0)),
        _ => None,
    };
    let most = |v: &MaxSize, base: Option<f32>, inner: f32| match v {
        MaxSize::Length(v) => content(v, base, inner).unwrap_or(f32::INFINITY),
        _ => f32::INFINITY,
    };
    let fill_w = space.available - across(&f.margin);
    let fill_h = space.base_height.unwrap_or(0.0) - down(&f.margin);
    let w = space
        .width
        .map(|w| (w - iw).max(0.0))
        .or_else(|| of(&l.width, base, iw, nw, fill_w));
    let h = space
        .height
        .map(|h| (h - ih).max(0.0))
        .or_else(|| of(&l.height, space.base_height, ih, nh, fill_h));
    let (mut min_w, mut max_w) = (
        of(&l.min_width, base, iw, nw, fill_w).unwrap_or(0.0),
        most(&l.max_width, base, iw),
    );
    let (mut min_h, mut max_h) = (
        of(&l.min_height, space.base_height, ih, nh, fill_h).unwrap_or(0.0),
        most(&l.max_height, space.base_height, ih),
    );
    if space.width.is_some() {
        (min_w, max_w) = (0.0, f32::INFINITY);
    }
    if space.height.is_some() {
        (min_h, max_h) = (0.0, f32::INFINITY);
    }
    let cw = |v: f32| v.min(max_w).max(min_w);
    let ch = |v: f32| v.min(max_h).max(min_h);
    let (w, h) = match (w, h) {
        (Some(w), Some(h)) => (cw(w), ch(h)),
        (Some(w), None) => {
            let w = cw(w);
            (w, ch(ratio.map_or(nh.unwrap_or(150.0), |r| w / r)))
        }
        (None, Some(h)) => {
            let h = ch(h);
            (cw(ratio.map_or(nw.unwrap_or(300.0), |r| h * r)), h)
        }
        (None, None) => {
            let w = match (nw, nh, ratio) {
                (Some(w), ..) => w,
                (None, Some(h), Some(r)) => h * r,
                (None, None, Some(_)) if !measuring => (fill_w - iw).max(0.0),
                _ => 300.0,
            };
            let h = match (nh, ratio) {
                (Some(h), _) if nw.is_some() || ratio.is_none() => h,
                (_, Some(r)) => w / r,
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
    let size = size(e, id, space, f, false);
    let b = e.get(id);
    let baseline = match b.kind {
        Kind::Replaced(Replaced::Field | Replaced::Select) => {
            let (up, below) = e.line_box(&b.style);
            let i = f.inner();
            let room = size.height - down(&i);
            Some(i[TOP] + (room - up - below) / 2.0 + up)
        }
        _ => None,
    };
    let (frag, pending) = c
        .call(e.finish(
            c.clone(),
            Finished {
                id,
                size,
                frame: f,
                children: vec![],
                pending: vec![],
            },
        ))
        .await;
    Out {
        frag,
        size,
        first_baseline: baseline,
        last_baseline: baseline,
        end: Strut::default(),
        pending,
    }
}
