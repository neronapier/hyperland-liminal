//! Backgrounds, gradients, borders and shadows of a box.
use crate::{Content, Picture, flow::Edges, place::shrunk};
use lb_css::{
    ComputedStyle, Length, Rgba,
    style::{
        self, Attachment, BackgroundBox, BackgroundSize, BorderStyle, Gradient, GradientKind,
        Image, ImageRendering, Layer, NumberOrLength, RadialSize, Repeat,
    },
};
use lb_gfx::{Color, Corners, Item, Line, Paint, Path, Point, Rect, Sampling, Stop, Transform};
use std::sync::Arc;

pub fn col(c: Rgba) -> Color {
    Color {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

pub fn line(s: BorderStyle) -> Line {
    match s {
        BorderStyle::None | BorderStyle::Hidden => Line::None,
        BorderStyle::Solid => Line::Solid,
        BorderStyle::Dashed => Line::Dashed,
        BorderStyle::Dotted => Line::Dotted,
        BorderStyle::Double => Line::Double,
        BorderStyle::Groove => Line::Groove,
        BorderStyle::Ridge => Line::Ridge,
        BorderStyle::Inset => Line::Inset,
        BorderStyle::Outset => Line::Outset,
    }
}

/// A box with its edges, to choose which one something refers to.
#[derive(Clone, Copy)]
pub struct Edged {
    pub rect: Rect,
    pub corners: Corners,
    pub border: Edges,
    pub padding: Edges,
    /// The rectangle, border and padding of all its pieces as if they were in one line: images are placed there.
    pub whole: Option<(Rect, Edges, Edges)>,
    /// The nearest view, for what is drawn inside of an SVG.
    pub view: Option<Rect>,
}

impl Edged {
    fn origin(&self, b: BackgroundBox) -> Rect {
        let all = self.whole.map_or(*self, |(rect, border, padding)| Self {
            rect,
            border,
            padding,
            ..*self
        });
        all.area(b).0
    }

    pub fn area(&self, b: BackgroundBox) -> (Rect, Corners) {
        let inner = [0, 1, 2, 3].map(|i| self.border[i] + self.padding[i]);
        match b {
            BackgroundBox::PaddingBox => (
                shrunk(self.rect, &self.border),
                self.corners.inset(self.border),
            ),
            BackgroundBox::ContentBox | BackgroundBox::FillBox => {
                (shrunk(self.rect, &inner), self.corners.inset(inner))
            }
            BackgroundBox::ViewBox => match self.view {
                Some(v) => (v, Corners::default()),
                None => (self.rect, self.corners),
            },
            _ => (self.rect, self.corners),
        }
    }
}

pub fn sampling(s: &ComputedStyle) -> Sampling {
    match s.text.image_rendering {
        ImageRendering::Pixelated | ImageRendering::CrispEdges => Sampling::Nearest,
        _ => Sampling::Smooth,
    }
}

pub fn shadows(out: &mut Vec<Item>, s: &ComputedStyle, b: &Edged, inset: bool) {
    for sh in s
        .effects
        .box_shadow
        .iter()
        .rev()
        .filter(|s| s.inset == inset)
    {
        let color = col(s.color(&sh.color));
        if color.a <= 0.0 {
            continue;
        }
        let (rect, corners) = if inset {
            b.area(BackgroundBox::PaddingBox)
        } else {
            (b.rect, b.corners)
        };
        out.push(Item::Shadow {
            rect,
            corners,
            blur: sh.blur.resolve(0.0),
            spread: sh.spread.resolve(0.0),
            offset: Point {
                x: sh.x.resolve(0.0),
                y: sh.y.resolve(0.0),
            },
            color,
            inset,
        });
    }
}

fn plain_gradient(i: &Image) -> Option<&Gradient> {
    match i {
        Image::Gradient(g) => Some(g),
        Image::Set(all) => all.first().and_then(|i| plain_gradient(&i.0)),
        _ => None,
    }
}

/// The same, and gradients too, as large as `room`.
pub fn drawn(
    i: &Image,
    s: &ComputedStyle,
    find: &dyn Fn(&Image) -> Option<Picture>,
    room: (f32, f32),
) -> Option<Picture> {
    let g = plain_gradient(i);
    // A mix with only one is that one.
    let alone = g.map(|_| Image::Fade([(i.clone(), Some(1.0))].into()));
    picture(alone.as_ref().unwrap_or(i), s, find, room)
}

/// What there is to draw of an image that is not a gradient. `room` is the size of one that has none of its own.
pub fn picture(
    i: &Image,
    s: &ComputedStyle,
    find: &dyn Fn(&Image) -> Option<Picture>,
    room: (f32, f32),
) -> Option<Picture> {
    let all = match i {
        Image::Url(_) => return find(i),
        Image::Set(all) => {
            let (i, x) = all.first()?;
            let mut p = picture(i, s, find, room)?;
            if matches!(p.content, Content::Pixels(_)) {
                p.width = p.width.map(|w| w / x);
                p.height = p.height.map(|h| h / x);
            }
            return Some(p);
        }
        Image::Fade(all) => all,
        _ => return None,
    };
    let parts: Vec<_> = (all.iter())
        .map(|(i, much)| (i, much.unwrap_or(0.0), picture(i, s, find, room)))
        .collect();
    // The average of the sizes, as much as there is of each one.
    let (mut w, mut h, mut sum) = (0.0, 0.0, 0.0);
    for (_, much, p) in &parts {
        if let Some((Some(a), Some(b))) = p.as_ref().map(|p| (p.width, p.height)) {
            w += a * much;
            h += b * much;
            sum += much;
        }
    }
    let own = sum > 0.0 && w > 0.0 && h > 0.0;
    let (w, h) = if own { (w / sum, h / sum) } else { room };
    let r = Rect::new(0.0, 0.0, w, h);
    let mut items = vec![];
    for (i, much, p) in &parts {
        items.push(Item::PushLayer {
            opacity: *much,
            transform: Transform::default(),
            blend: lb_gfx::Blend::Add,
            filters: vec![],
        });
        match (p, i) {
            (Some(p), _) => draw_picture(&mut items, p, r, sampling(s)),
            (None, i) => {
                if let Some(g) = plain_gradient(i) {
                    items.push(Item::Fill {
                        rect: r,
                        corners: Corners::default(),
                        paint: gradient(g, r, s),
                    });
                }
            }
        }
        items.push(Item::Pop);
    }
    // They add up among them, and not with what is behind.
    items.insert(
        0,
        Item::PushLayer {
            opacity: 1.0,
            transform: Transform::default(),
            blend: lb_gfx::Blend::Normal,
            filters: vec![],
        },
    );
    items.push(Item::Pop);
    let size = crate::Size {
        width: w,
        height: h,
    };
    Some(Picture {
        content: Content::Drawing(Arc::new(lb_gfx::DisplayList { items }), size),
        width: own.then_some(w),
        height: own.then_some(h),
        ratio: own.then_some(w / h),
        turn: 1,
        stored: Arc::default(),
    })
}

/// `find` gives the images that have arrived. `window` is the area of those that do not move with the page.
pub fn background(
    out: &mut Vec<Item>,
    s: &ComputedStyle,
    b: &Edged,
    find: &dyn Fn(&Image) -> Option<Picture>,
    window: Rect,
    with_color: bool,
) {
    let color = col(s.background_color());
    if with_color && color.a > 0.0 {
        let (rect, corners) = b.area(s.background.color_clip());
        if !rect.is_empty() {
            out.push(Item::Fill {
                rect,
                corners,
                paint: Paint::Solid(color),
            });
        }
    }
    for l in s.background.layers().rev() {
        image_layer(out, s, b, &l, find, window);
    }
}

pub fn image_layer(
    out: &mut Vec<Item>,
    s: &ComputedStyle,
    b: &Edged,
    l: &Layer,
    find: &dyn Fn(&Image) -> Option<Picture>,
    window: Rect,
) {
    // `no-clip` is only for masks: then `window` is all that is drawn.
    let (clip, corners) = if l.clip == BackgroundBox::NoClip {
        (window, Corners::default())
    } else {
        b.area(l.clip)
    };
    let origin = if l.attachment == Attachment::Fixed {
        window
    } else {
        b.origin(l.origin)
    };
    if clip.is_empty() || origin.is_empty() {
        return;
    }
    let picture = picture(l.image, s, find, (origin.width, origin.height));
    let natural = match (&picture, l.image) {
        (Some(p), _) => (p.width, p.height, p.ratio),
        (None, i) if plain_gradient(i).is_some() => (None, None, None),
        _ => return,
    };
    let (w, h) = tile_size(l.size, origin, natural);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let (rx, ry) = l.repeat;
    // `round` adjusts the size so that a whole number of them fits.
    let round = |v: f32, room: f32, r: Repeat| {
        if r == Repeat::Round {
            room / (room / v).round().max(1.0)
        } else {
            v
        }
    };
    let (mut rw, mut rh) = (round(w, origin.width, rx), round(h, origin.height, ry));
    if let BackgroundSize::Size(a, z) = l.size {
        if rx == Repeat::Round && ry != Repeat::Round && z.is_auto() {
            rh = h * rw / w;
        }
        if ry == Repeat::Round && rx != Repeat::Round && a.is_auto() {
            rw = w * rh / h;
        }
    }
    let (w, h) = (rw, rh);
    let axis = |r: Repeat, room: f32, size: f32, at: &Length| -> (f32, f32, bool) {
        let place = at.resolve(room - size);
        match r {
            Repeat::Space => {
                let n = (room / size + 0.001).floor();
                if n >= 2.0 {
                    (0.0, (room - n * size) / (n - 1.0), true)
                } else {
                    (place, 0.0, false)
                }
            }
            Repeat::NoRepeat => (place, 0.0, false),
            _ => (place, 0.0, true),
        }
    };
    let (x, gx, tx) = axis(rx, origin.width, w, l.x);
    let (y, gy, ty) = axis(ry, origin.height, h, l.y);
    let mut tile = Rect::new(origin.x + x, origin.y + y, w, h);
    if picture.is_some() {
        // To whole pixels, or they would look blurred.
        let snap = |v: f32| v.round();
        if !tx && !ty && (tile.width - tile.width.round()).abs() < 0.5 {
            (tile.x, tile.y) = (snap(tile.x), snap(tile.y));
        }
    }
    let mut area = clip;
    if !tx {
        area = area.intersect(&Rect::new(tile.x, clip.y, tile.width, clip.height));
    }
    if !ty {
        area = area.intersect(&Rect::new(clip.x, tile.y, clip.width, tile.height));
    }
    if area.is_empty() {
        return;
    }
    let cell = Rect::new(tile.x, tile.y, w + gx, h + gy);
    let repeats = area.x < tile.x - 0.01
        || area.y < tile.y - 0.01
        || area.right() > tile.right() + 0.01
        || area.bottom() > tile.bottom() + 0.01;
    let blend = blend(l.blend);
    if blend != lb_gfx::Blend::Normal {
        out.push(Item::PushLayer {
            opacity: 1.0,
            transform: Transform::default(),
            blend,
            filters: vec![],
        });
    }
    let whole = area == clip;
    let rounded = !whole && !corners.is_square();
    if rounded {
        out.push(Item::PushClip {
            rect: clip,
            corners,
        });
    }
    let paint = match (&picture, l.image) {
        (Some(p), _) => match &p.content {
            Content::Pixels(image) => Some(Paint::Image {
                rect: tile,
                image: image.clone(),
                sampling: sampling(s),
            }),
            Content::Drawing(..) => {
                let corners = if whole { corners } else { Corners::default() };
                drawing_tiles(out, p, tile, cell, area, corners);
                None
            }
        },
        (None, i) => plain_gradient(i).map(|g| gradient(g, tile, s)),
    };
    if let Some(paint) = paint {
        let paint = if repeats {
            Paint::Tiled {
                tile: cell,
                paint: Box::new(paint),
            }
        } else {
            paint
        };
        out.push(Item::Fill {
            rect: area,
            corners: if whole { corners } else { Corners::default() },
            paint,
        });
    }
    if rounded {
        out.push(Item::Pop);
    }
    if blend != lb_gfx::Blend::Normal {
        out.push(Item::Pop);
    }
}

/// The rest are ignored.
pub const MOST_MASKS: usize = 12;

/// What is left of what was drawn just before, in the same layer. `own` are the masks that are elements of the page,
/// and `ink` covers all that was drawn.
pub fn masks(
    out: &mut Vec<Item>,
    s: &ComputedStyle,
    b: &Edged,
    ink: Rect,
    own: &dyn Fn(usize) -> Option<Vec<Item>>,
    find: &dyn Fn(&Image) -> Option<Picture>,
) {
    use style::{MaskComposite, MaskMode};
    let m = &s.effects.mask;
    let layers: Vec<_> = (m.images.iter().enumerate())
        .filter(|(_, i)| **i != Image::None)
        .map(|(n, _)| n)
        .zip(m.layers())
        .take(MOST_MASKS)
        .collect();
    let open = |blend, filters| Item::PushLayer {
        opacity: 1.0,
        transform: Transform::default(),
        blend,
        filters,
    };
    let light = |on: bool| {
        let f = lb_gfx::Filter::Matrix(crate::svg::LIGHT);
        if on { vec![f] } else { vec![] }
    };
    let mut border = vec![];
    if m.border.source != Image::None {
        border.push(open(
            lb_gfx::Blend::Normal,
            light(m.border_mode == style::MaskBorderMode::Luminance),
        ));
        border_image(&mut border, &m.border, s, b, find);
        border.push(Item::Pop);
    }
    if layers.is_empty() && border.len() <= 2 {
        return;
    }
    let paint = |out: &mut Vec<Item>, k: usize| {
        let (n, (l, mode, _)) = &layers[k];
        if let Some(mut items) = own(*n) {
            // It is already a mask: here it is only something else to draw.
            if let Some(Item::PushLayer {
                blend,
                transform,
                filters,
                ..
            }) = items.first_mut()
            {
                if *mode != MaskMode::MatchSource {
                    *filters = light(*mode == MaskMode::Luminance);
                }
                *blend = lb_gfx::Blend::Normal;
                *transform = Transform::translate(b.rect.x, b.rect.y);
            }
            out.append(&mut items);
            return;
        }
        let by_light = *mode == MaskMode::Luminance;
        if by_light {
            out.push(open(lb_gfx::Blend::Normal, light(true)));
        }
        image_layer(out, s, b, l, find, ink);
        if by_light {
            out.push(Item::Pop);
        }
    };
    // Each one with the result of all those below it.
    let mut below: Vec<Item> = vec![];
    for k in (0..layers.len()).rev() {
        let mut now = vec![];
        let op = layers[k].1.2;
        let last = k + 1 == layers.len();
        let only = |out: &mut Vec<Item>, what: &[Item], by: &[Item], without: bool| {
            let mut f = vec![];
            if without {
                f.push(lb_gfx::Filter::Matrix(OPPOSITE));
            }
            out.push(open(lb_gfx::Blend::Add, vec![]));
            out.extend_from_slice(what);
            out.push(open(lb_gfx::Blend::Mask, f));
            out.extend_from_slice(by);
            out.extend([Item::Pop, Item::Pop]);
        };
        let mut mine = vec![];
        paint(&mut mine, k);
        match op {
            _ if last => now = mine,
            // Each of these doubles what there is below.
            MaskComposite::Exclude if below.len() + mine.len() > 20_000 => now = mine,
            MaskComposite::Add => {
                now = below;
                now.append(&mut mine);
            }
            MaskComposite::Intersect => only(&mut now, &mine, &below, false),
            MaskComposite::Subtract => only(&mut now, &mine, &below, true),
            MaskComposite::Exclude => {
                only(&mut now, &mine, &below, true);
                only(&mut now, &below, &mine, true);
            }
        }
        below = now;
    }
    out.push(open(lb_gfx::Blend::Mask, vec![]));
    out.append(&mut below);
    out.append(&mut border);
    out.push(Item::Pop);
}

/// Opaque where there was nothing.
#[rustfmt::skip]
const OPPOSITE: [f32; 20] = [
    0.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 0.0, -1.0, 1.0,
];

fn drawing_tiles(
    out: &mut Vec<Item>,
    p: &Picture,
    tile: Rect,
    cell: Rect,
    area: Rect,
    corners: Corners,
) {
    out.push(Item::PushClip {
        rect: area,
        corners,
    });
    let from = |a: f32, t: f32, c: f32| ((a - t) / c).floor() as i32;
    let (x0, x1) = (
        from(area.x, tile.x, cell.width),
        from(area.right() - 0.01, tile.x, cell.width),
    );
    let (y0, y1) = (
        from(area.y, tile.y, cell.height),
        from(area.bottom() - 0.01, tile.y, cell.height),
    );
    // A page cannot ask for millions of copies.
    let mut left = 4000;
    'all: for y in y0..=y1 {
        for x in x0..=x1 {
            if left == 0 {
                break 'all;
            }
            left -= 1;
            let at = tile.moved(x as f32 * cell.width, y as f32 * cell.height);
            draw_picture(out, p, at, Sampling::Smooth);
        }
    }
    out.push(Item::Pop);
}

/// Stretched to that rectangle.
pub fn draw_picture(out: &mut Vec<Item>, p: &Picture, r: Rect, sampling: Sampling) {
    match &p.content {
        Content::Pixels(image) => out.push(Item::Image {
            rect: r,
            source: Rect::new(0.0, 0.0, image.width as f32, image.height as f32),
            image: image.clone(),
            sampling,
        }),
        Content::Drawing(list, size) => {
            if size.width <= 0.0 || size.height <= 0.0 || list.items.is_empty() {
                return;
            }
            let t = Transform::translate(r.x, r.y).over(&Transform::scale(
                r.width / size.width,
                r.height / size.height,
            ));
            out.push(Item::PushLayer {
                opacity: 1.0,
                transform: t,
                blend: lb_gfx::Blend::Normal,
                filters: vec![],
            });
            out.push(Item::PushClip {
                rect: Rect::new(0.0, 0.0, size.width, size.height),
                corners: Corners::default(),
            });
            out.extend(list.items.iter().cloned());
            out.push(Item::Pop);
            out.push(Item::Pop);
        }
    }
}

type Natural = (Option<f32>, Option<f32>, Option<f32>);

fn tile_size(size: &BackgroundSize, area: Rect, (w, h, r): Natural) -> (f32, f32) {
    let (aw, ah) = (area.width, area.height);
    let fit = |inside: bool| match r {
        Some(r) => {
            if (aw / r <= ah) == inside {
                (aw, aw / r)
            } else {
                (ah * r, ah)
            }
        }
        None => (aw, ah),
    };
    match size {
        BackgroundSize::Contain => fit(true),
        BackgroundSize::Cover => fit(false),
        BackgroundSize::Size(a, b) => match (a.resolve(aw), b.resolve(ah)) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, r.map_or(h.unwrap_or(ah), |r| a / r)),
            (None, Some(b)) => (r.map_or(w.unwrap_or(aw), |r| b * r), b),
            (None, None) => match (w, h, r) {
                (Some(w), Some(h), _) => (w, h),
                (Some(w), None, Some(r)) => (w, w / r),
                (None, Some(h), Some(r)) => (h * r, h),
                (Some(w), ..) => (w, ah),
                (_, Some(h), _) => (aw, h),
                _ => fit(true),
            },
        },
    }
}

pub fn blend(b: style::BlendMode) -> lb_gfx::Blend {
    use lb_gfx::Blend as G;
    use style::BlendMode as B;
    match b {
        B::Normal => G::Normal,
        B::Multiply => G::Multiply,
        B::Screen => G::Screen,
        B::Overlay => G::Overlay,
        B::Darken => G::Darken,
        B::Lighten => G::Lighten,
        B::ColorDodge => G::ColorDodge,
        B::ColorBurn => G::ColorBurn,
        B::HardLight => G::HardLight,
        B::SoftLight => G::SoftLight,
        B::Difference => G::Difference,
        B::Exclusion => G::Exclusion,
        B::Hue => G::Hue,
        B::Saturation => G::Saturation,
        B::Color => G::Color,
        B::Luminosity => G::Luminosity,
        B::PlusLighter | B::PlusDarker => G::Add,
    }
}

/// With all their places, from 0 to 1 of a line this long; what goes beyond moves the ends, that are also returned.
fn stops(g: &Gradient, s: &ComputedStyle, length: f32) -> (Vec<Stop>, f32, f32) {
    let n = g.stops.len();
    let mut at: Vec<Option<f32>> = g
        .stops
        .iter()
        .map(|p| {
            p.at.as_ref().map(|l| {
                if length > 0.0 {
                    l.resolve(length) / length
                } else {
                    0.0
                }
            })
        })
        .collect();
    if n == 0 {
        return (vec![], 0.0, 1.0);
    }
    at[0].get_or_insert(0.0);
    at[n - 1].get_or_insert(1.0);
    let mut most = f32::MIN;
    for v in at.iter_mut().flatten() {
        *v = v.max(most);
        most = *v;
    }
    let mut i = 0;
    while i < n {
        if at[i].is_some() {
            i += 1;
            continue;
        }
        let from = i - 1;
        let to = (i..n).find(|k| at[*k].is_some()).unwrap_or(n - 1);
        let (a, b) = (at[from].unwrap_or(0.0), at[to].unwrap_or(1.0));
        for (k, v) in at.iter_mut().enumerate().take(to).skip(i) {
            *v = Some(a + (b - a) * (k - from) as f32 / (to - from) as f32);
        }
        i = to;
    }
    let mut out: Vec<Stop> = vec![];
    let current = s.text_color();
    let plain = g.space.space == lb_css::Space::Srgb && g.space.implicit;
    let parts = match (plain, g.space.hue) {
        (true, _) => 16,
        (_, lb_css::Hue::Shorter) => 24,
        _ => 64,
    };
    let mut before: Option<&lb_css::Color> = None;
    let mut hint: Option<f32> = None;
    for (p, at) in g.stops.iter().zip(&at) {
        let at = at.unwrap_or(0.0);
        let Some(own) = &p.color else {
            hint = Some(at);
            continue;
        };
        let color = col(s.color(own));
        if let Some((last, from)) = out.last().cloned().zip(before)
            && (hint.is_some() || !plain)
            && at > last.at
        {
            let h = hint.map_or(0.5, |h| {
                ((h - last.at) / (at - last.at)).clamp(0.001, 0.999)
            });
            // The ends too: what a color does not say, it takes from the one at each side.
            let ends = if plain { 1..parts } else { 0..parts + 1 };
            for k in ends {
                let t = k as f32 / parts as f32;
                let c = t.powf(0.5f32.ln() / h.ln());
                out.push(Stop {
                    at: last.at + (at - last.at) * t,
                    color: col(g.space.mix(current, from, own, c)),
                });
            }
        }
        hint = None;
        before = Some(own);
        out.push(Stop { at, color });
    }
    let (a, b) = (
        out.first().map_or(0.0, |s| s.at),
        out.last().map_or(1.0, |s| s.at),
    );
    if a < 0.0 || b > 1.0 || (g.repeating && (a > 0.0 || b < 1.0)) {
        let (lo, hi) = if g.repeating {
            (a, b)
        } else {
            (a.min(0.0), b.max(1.0))
        };
        let d = (hi - lo).max(1e-6);
        out.iter_mut().for_each(|s| s.at = (s.at - lo) / d);
        return (out, lo, hi);
    }
    (out, 0.0, 1.0)
}

pub fn gradient(g: &Gradient, r: Rect, s: &ComputedStyle) -> Paint {
    let center = |p: &lb_css::Position2| Point {
        x: r.x + p.x.resolve(r.width),
        y: r.y + p.y.resolve(r.height),
    };
    let solid = |stops: &[Stop]| Paint::Solid(stops.last().map_or(Color::TRANSPARENT, |s| s.color));
    match &g.kind {
        GradientKind::Linear(_) | GradientKind::LinearTo(..) => {
            let angle = match g.kind {
                GradientKind::LinearTo(x, y) if x != 0 && y != 0 => {
                    // The line through the middle goes across the other two corners.
                    let (x, y) = (f32::from(x), f32::from(y));
                    (x * r.height).atan2(-y * r.width)
                }
                GradientKind::LinearTo(x, y) => f32::from(x).atan2(-f32::from(y)),
                GradientKind::Linear(d) => d.to_radians(),
                _ => 0.0,
            };
            let (sin, cos) = angle.sin_cos();
            let len = (r.width * sin).abs() + (r.height * cos).abs();
            let (stops, lo, hi) = stops(g, s, len);
            if stops.len() < 2 || (g.repeating && (hi - lo) * len < 0.01) {
                return solid(&stops);
            }
            let (cx, cy) = (r.x + r.width / 2.0, r.y + r.height / 2.0);
            let at = |t: f32| Point {
                x: cx + sin * len * (t - 0.5),
                y: cy - cos * len * (t - 0.5),
            };
            Paint::Linear {
                from: at(lo),
                to: at(hi),
                stops,
                repeat: g.repeating,
            }
        }
        GradientKind::Radial {
            circle,
            size,
            center: c,
        } => {
            let c = center(c);
            let (l, t) = ((c.x - r.x).abs(), (c.y - r.y).abs());
            let (rr, b) = ((r.right() - c.x).abs(), (r.bottom() - c.y).abs());
            let near = (l.min(rr), t.min(b));
            let far = (l.max(rr), t.max(b));
            let corner = |x: f32, y: f32, side: (f32, f32)| {
                if *circle {
                    let v = x.hypot(y);
                    (v, v)
                } else if side.0 > 0.0 && side.1 > 0.0 {
                    let k = ((x / side.0).powi(2) + (y / side.1).powi(2)).sqrt();
                    (side.0 * k, side.1 * k)
                } else {
                    side
                }
            };
            let radius = match size {
                RadialSize::ClosestSide if *circle => {
                    let v = near.0.min(near.1);
                    (v, v)
                }
                RadialSize::ClosestSide => near,
                RadialSize::FarthestSide if *circle => {
                    let v = far.0.max(far.1);
                    (v, v)
                }
                RadialSize::FarthestSide => far,
                RadialSize::ClosestCorner => corner(near.0, near.1, near),
                RadialSize::FarthestCorner => corner(far.0, far.1, far),
                RadialSize::Radii(x, y) => (x.resolve(r.width), y.resolve(r.height)),
            };
            let (mut stops, mut lo, hi) = stops(g, s, radius.0);
            if stops.len() < 2 || radius.0 <= 0.0 || radius.1 <= 0.0 {
                return solid(&stops);
            }
            if lo != 0.0 {
                // It starts at the center: what goes before is moved whole periods or cut.
                let d = hi - lo;
                stops
                    .iter_mut()
                    .for_each(|s| s.at = (lo + s.at * d) / hi.max(1e-6));
                lo = 0.0;
            }
            let k = hi - lo;
            Paint::Radial {
                center: c,
                radius: (radius.0 * k, radius.1 * k),
                from: None,
                stops,
                repeat: g.repeating,
            }
        }
        GradientKind::Conic { from, center: c } => {
            let (stops, lo, hi) = stops(g, s, 1.0);
            if stops.len() < 2 {
                return solid(&stops);
            }
            // The engine counts from 0 to 1 of the turn.
            let stops: Vec<Stop> = if g.repeating && (hi - lo) < 1.0 && hi > lo {
                let d = hi - lo;
                let n = ((1.0 / d).ceil() as usize + 1).min(720);
                (0..n)
                    .flat_map(|k| {
                        stops.iter().map(move |s| Stop {
                            at: lo + (k as f32 + s.at) * d,
                            color: s.color,
                        })
                    })
                    .filter(|s| s.at <= 1.0)
                    .collect()
            } else {
                stops
                    .into_iter()
                    .map(|s| Stop {
                        at: lo + s.at * (hi - lo),
                        ..s
                    })
                    .collect()
            };
            Paint::Conic {
                center: center(c),
                angle: from.to_radians(),
                stops,
                repeat: false,
            }
        }
    }
}

pub fn border(
    out: &mut Vec<Item>,
    s: &ComputedStyle,
    b: &Edged,
    find: &dyn Fn(&Image) -> Option<Picture>,
) {
    if s.border.image.source != Image::None && border_image(out, &s.border.image, s, b, find) {
        return;
    }
    if b.border.iter().all(|w| *w <= 0.0) {
        return;
    }
    let colors = s.border_colors();
    let colors = colors.array().map(|c| col(*c));
    let styles = s.border.style.array().map(|l| line(*l));
    if colors.iter().all(|c| c.a <= 0.0) || styles.iter().all(|l| *l == Line::None) {
        return;
    }
    out.push(Item::Border {
        rect: b.rect,
        corners: b.corners,
        widths: b.border,
        colors,
        styles,
    });
}

/// `false` if there is no image yet: then the normal border goes.
fn border_image(
    out: &mut Vec<Item>,
    i: &style::BorderImage,
    s: &ComputedStyle,
    b: &Edged,
    find: &dyn Fn(&Image) -> Option<Picture>,
) -> bool {
    let of = |v: &NumberOrLength, unit: f32, base: f32| match v {
        NumberOrLength::Number(n) => n * unit,
        NumberOrLength::Length(l) => l.resolve(base),
    };
    let outset = i.outset.array();
    let outset = [0, 1, 2, 3].map(|n| of(outset[n], b.border[n], 0.0));
    let area = b.rect.grown(outset);
    let picture = picture(&i.source, s, find, (area.width, area.height));
    let (nw, nh) = match (&picture, &i.source) {
        (Some(p), _) => (
            p.width.unwrap_or(area.width),
            p.height.unwrap_or(area.height),
        ),
        (None, i) if plain_gradient(i).is_some() => (area.width, area.height),
        _ => return false,
    };
    if nw <= 0.0 || nh <= 0.0 || area.is_empty() {
        return false;
    }
    let slice = i.slice.array();
    let sides = [nh, nw, nh, nw];
    let slice = [0, 1, 2, 3].map(|n| of(slice[n], 1.0, sides[n]).clamp(0.0, sides[n]));
    let widths = i.width.array();
    let mut widths = [area.height, area.width, area.height, area.width]
        .iter()
        .enumerate()
        .map(|(n, base)| {
            widths[n]
                .as_ref()
                .map_or(slice[n], |w| of(w, b.border[n], *base))
                .max(0.0)
        })
        .collect::<Vec<f32>>();
    let k = (area.width / (widths[1] + widths[3]).max(0.001))
        .min(area.height / (widths[0] + widths[2]).max(0.001));
    if k < 1.0 {
        widths.iter_mut().for_each(|w| *w *= k);
    }
    let sx = [0.0, slice[3], nw - slice[1], nw];
    let sy = [0.0, slice[0], nh - slice[2], nh];
    let dx = [
        area.x,
        area.x + widths[3],
        area.right() - widths[1],
        area.right(),
    ];
    let dy = [
        area.y,
        area.y + widths[0],
        area.bottom() - widths[2],
        area.bottom(),
    ];
    for row in 0..3 {
        for c in 0..3 {
            if row == 1 && c == 1 && !i.fill {
                continue;
            }
            let from = Rect::new(sx[c], sy[row], sx[c + 1] - sx[c], sy[row + 1] - sy[row]);
            let to = Rect::new(dx[c], dy[row], dx[c + 1] - dx[c], dy[row + 1] - dy[row]);
            if from.width <= 0.0 || from.height <= 0.0 || to.width <= 0.0 || to.height <= 0.0 {
                continue;
            }
            // The size of each copy: the edges keep the proportion of their side.
            let mut w = if c == 1 {
                match row {
                    0 => from.width * to.height / from.height,
                    2 => from.width * to.height / from.height,
                    _ if slice[0] > 0.0 => from.width * widths[0] / slice[0],
                    _ => from.width,
                }
            } else {
                to.width
            };
            let mut h = if row == 1 {
                match c {
                    0 | 2 => from.height * to.width / from.width,
                    _ if slice[3] > 0.0 => from.height * widths[3] / slice[3],
                    _ => from.height,
                }
            } else {
                to.height
            };
            let fit = |r: Repeat, size: &mut f32, room: f32| match r {
                Repeat::Stretch | Repeat::NoRepeat => *size = room,
                Repeat::Round => *size = room / (room / *size).round().max(1.0),
                _ => {}
            };
            if c == 1 {
                fit(i.repeat.0, &mut w, to.width);
            }
            if row == 1 {
                fit(i.repeat.1, &mut h, to.height);
            }
            if w <= 0.1 || h <= 0.1 {
                continue;
            }
            // The whole image, so that this part of it falls on the copy.
            let (kx, ky) = (w / from.width, h / from.height);
            let (x, y) = (
                to.x + ((to.width - w) / 2.0) % w,
                to.y + ((to.height - h) / 2.0) % h,
            );
            let cell = Rect::new(x, y, w, h);
            let whole = Rect::new(x - from.x * kx, y - from.y * ky, nw * kx, nh * ky);
            let paint = match (&picture, &i.source) {
                (Some(p), _) => match &p.content {
                    Content::Pixels(image) => Paint::Image {
                        rect: whole,
                        image: image.clone(),
                        sampling: sampling(s),
                    },
                    Content::Drawing(..) => {
                        out.push(Item::PushClip {
                            rect: to,
                            corners: Corners::default(),
                        });
                        draw_picture(out, p, whole, Sampling::Smooth);
                        out.push(Item::Pop);
                        continue;
                    }
                },
                (None, i) => match plain_gradient(i) {
                    Some(g) => gradient(g, whole, s),
                    None => continue,
                },
            };
            out.push(Item::Fill {
                rect: to,
                corners: Corners::default(),
                paint: Paint::Tiled {
                    tile: cell,
                    paint: Box::new(paint),
                },
            });
        }
    }
    true
}

/// The shape of `clip-path`; `None` if it does not cut.
pub fn clip_shape(s: &ComputedStyle, b: &Edged) -> Option<(Path, bool)> {
    use lb_css::style::{BasicShape, ClipPath, FillRule, ShapeRadius};
    let (shape, area) = match &s.effects.clip_path {
        ClipPath::None | ClipPath::Url(_) => return None,
        ClipPath::Box(a) => {
            let (r, c) = b.area(*a);
            return Some((Path::rounded(r, c), false));
        }
        ClipPath::Shape(s, a) => (s, b.area(*a).0),
    };
    let at = |p: &Option<lb_css::Position2>| {
        let (x, y) = p
            .as_ref()
            .map_or((0.5 * area.width, 0.5 * area.height), |p| {
                (p.x.resolve(area.width), p.y.resolve(area.height))
            });
        Point {
            x: area.x + x,
            y: area.y + y,
        }
    };
    let radius = |r: &ShapeRadius, a: f32, z: f32, base: f32| match r {
        ShapeRadius::ClosestSide => a.abs().min(z.abs()),
        ShapeRadius::FarthestSide => a.abs().max(z.abs()),
        ShapeRadius::Length(l) => l.resolve(base).max(0.0),
    };
    Some(match &**shape {
        BasicShape::Inset(sides, corners) => {
            let r = shrunk(
                area,
                &[
                    sides.top.resolve(area.height),
                    sides.right.resolve(area.width),
                    sides.bottom.resolve(area.height),
                    sides.left.resolve(area.width),
                ],
            );
            let one = |(x, y): &(Length, Length)| (x.resolve(area.width), y.resolve(area.height));
            let c = Corners([
                one(&corners.top_left),
                one(&corners.top_right),
                one(&corners.bottom_right),
                one(&corners.bottom_left),
            ]);
            (Path::rounded(r, c.fit(r)), false)
        }
        BasicShape::Circle(r, p) => {
            let c = at(p);
            let (x, y) = (
                radius(r, c.x - area.x, area.right() - c.x, 0.0),
                radius(r, c.y - area.y, area.bottom() - c.y, 0.0),
            );
            let v = match r {
                ShapeRadius::ClosestSide => x.min(y),
                ShapeRadius::FarthestSide => x.max(y),
                ShapeRadius::Length(l) => {
                    l.resolve(area.width.hypot(area.height) / std::f32::consts::SQRT_2)
                }
            };
            (Path::ellipse(c, v, v), false)
        }
        BasicShape::Ellipse(rx, ry, p) => {
            let c = at(p);
            let x = radius(rx, c.x - area.x, area.right() - c.x, area.width);
            let y = radius(ry, c.y - area.y, area.bottom() - c.y, area.height);
            (Path::ellipse(c, x, y), false)
        }
        BasicShape::Polygon(rule, points) => {
            let points: Vec<Point> = points
                .iter()
                .map(|(x, y)| Point {
                    x: area.x + x.resolve(area.width),
                    y: area.y + y.resolve(area.height),
                })
                .collect();
            (Path::polygon(&points), *rule == FillRule::EvenOdd)
        }
        BasicShape::Path(rule, d) => {
            let p = crate::svg::path_data(d);
            (
                p.transformed(&Transform::translate(area.x, area.y)),
                *rule == FillRule::EvenOdd,
            )
        }
    })
}

/// Changes nothing.
#[rustfmt::skip]
pub const SAME: [f32; 20] = [
    1.0, 0.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 0.0, 1.0, 0.0,
];

fn rows(r: [[f32; 3]; 3]) -> [f32; 20] {
    let mut m = [0.0; 20];
    for (i, r) in r.iter().enumerate() {
        m[i * 5..i * 5 + 3].copy_from_slice(r);
    }
    m[18] = 1.0;
    m
}

pub fn saturate(s: f32) -> [f32; 20] {
    rows([
        [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
        [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
    ])
}

pub fn hue_rotate(degrees: f32) -> [f32; 20] {
    let (s, c) = degrees.to_radians().sin_cos();
    rows([
        [
            0.213 + c * 0.787 - s * 0.213,
            0.715 - c * 0.715 - s * 0.715,
            0.072 - c * 0.072 + s * 0.928,
        ],
        [
            0.213 - c * 0.213 + s * 0.143,
            0.715 + c * 0.285 + s * 0.140,
            0.072 - c * 0.072 - s * 0.283,
        ],
        [
            0.213 - c * 0.213 - s * 0.787,
            0.715 - c * 0.715 + s * 0.715,
            0.072 + c * 0.928 + s * 0.072,
        ],
    ])
}

pub fn blend_named(name: &str) -> Option<lb_gfx::Blend> {
    use lb_gfx::Blend as G;
    Some(match name {
        "normal" => G::Normal,
        "multiply" => G::Multiply,
        "screen" => G::Screen,
        "overlay" => G::Overlay,
        "darken" => G::Darken,
        "lighten" => G::Lighten,
        "color-dodge" => G::ColorDodge,
        "color-burn" => G::ColorBurn,
        "hard-light" => G::HardLight,
        "soft-light" => G::SoftLight,
        "difference" => G::Difference,
        "exclusion" => G::Exclusion,
        "hue" => G::Hue,
        "saturation" => G::Saturation,
        "color" => G::Color,
        "luminosity" => G::Luminosity,
        _ => return None,
    })
}

/// `graph` gives those that are an element, by their place in the list.
pub fn filters(
    list: &[style::Filter],
    s: &ComputedStyle,
    graph: &dyn Fn(usize, &lb_css::Url) -> Option<lb_gfx::Graph>,
) -> Vec<lb_gfx::Filter> {
    use lb_gfx::Filter as G;
    use style::Filter as F;
    let diagonal = |k: f32, add: f32| {
        let mut m = [0.0; 20];
        for i in 0..3 {
            m[i * 6] = k;
            m[i * 5 + 4] = add;
        }
        m[18] = 1.0;
        m
    };
    let gray = |k: f32| {
        let i = 1.0 - k.clamp(0.0, 1.0);
        rows([
            [
                0.2126 + 0.7874 * i,
                0.7152 - 0.7152 * i,
                0.0722 - 0.0722 * i,
            ],
            [
                0.2126 - 0.2126 * i,
                0.7152 + 0.2848 * i,
                0.0722 - 0.0722 * i,
            ],
            [
                0.2126 - 0.2126 * i,
                0.7152 - 0.7152 * i,
                0.0722 + 0.9278 * i,
            ],
        ])
    };
    list.iter()
        .enumerate()
        .filter_map(|(i, f)| {
            Some(match f {
                F::Blur(l) => G::Blur(l.resolve(0.0)),
                F::Brightness(k) => G::Matrix(diagonal(*k, 0.0)),
                F::Contrast(k) => G::Matrix(diagonal(*k, 0.5 - k / 2.0)),
                F::Invert(k) => G::Matrix(diagonal(1.0 - 2.0 * k.min(1.0), k.min(1.0))),
                F::Opacity(k) => {
                    let mut m = diagonal(1.0, 0.0);
                    m[18] = k.min(1.0);
                    G::Matrix(m)
                }
                F::Grayscale(k) => G::Matrix(gray(*k)),
                F::Saturate(k) => G::Matrix(saturate(*k)),
                F::Sepia(k) => {
                    let i = 1.0 - k.clamp(0.0, 1.0);
                    G::Matrix(rows([
                        [0.393 + 0.607 * i, 0.769 - 0.769 * i, 0.189 - 0.189 * i],
                        [0.349 - 0.349 * i, 0.686 + 0.314 * i, 0.168 - 0.168 * i],
                        [0.272 - 0.272 * i, 0.534 - 0.534 * i, 0.131 + 0.869 * i],
                    ]))
                }
                F::HueRotate(d) => G::Matrix(hue_rotate(*d)),
                F::DropShadow(d) => G::DropShadow {
                    offset: Point {
                        x: d.x.resolve(0.0),
                        y: d.y.resolve(0.0),
                    },
                    blur: d.blur.resolve(0.0),
                    color: col(s.color(&d.color)),
                },
                F::Url(u) => G::Graph(Arc::new(graph(i, u)?)),
            })
        })
        .collect()
}

pub fn object_rect(s: &ComputedStyle, area: Rect, p: &Picture) -> Rect {
    use style::ObjectFit as O;
    let l = &s.layout;
    let (w, h) = match (p.width, p.height, p.ratio) {
        _ if l.object_fit == O::Fill => (area.width, area.height),
        (Some(w), Some(h), _) => (w, h),
        (Some(w), _, r) => (w, r.map_or(area.height, |r| w / r)),
        (_, Some(h), r) => (r.map_or(area.width, |r| h * r), h),
        (_, _, Some(r)) if area.width / r <= area.height => (area.width, area.width / r),
        (_, _, Some(r)) => (area.height * r, area.height),
        _ => (area.width, area.height),
    };
    if w <= 0.0 || h <= 0.0 {
        return area;
    }
    let (small, large) = (
        (area.width / w).min(area.height / h),
        (area.width / w).max(area.height / h),
    );
    let k = match l.object_fit {
        O::Fill => 1.0,
        O::Contain => small,
        O::Cover => large,
        O::None => 1.0,
        O::ScaleDown => small.min(1.0),
    };
    let (w, h) = (w * k, h * k);
    Rect::new(
        area.x + l.object_position.x.resolve(area.width - w),
        area.y + l.object_position.y.resolve(area.height - h),
        w,
        h,
    )
}

pub fn path_item(path: Path, color: Color) -> Item {
    Item::Path {
        path: Arc::new(path),
        paint: Paint::Solid(color),
        even_odd: false,
    }
}
