//! The color of each pixel of a paint.
use crate::{
    Color, Paint, PixelRect, Point, Sampling, Stop, Transform, blend::pack, image::Scaled,
    raster::Cache,
};
use std::sync::Arc;

pub enum Shader {
    Solid(u32),
    Gradient(Gradient),
    /// Pixel by pixel, with the origin of the image at that point.
    Exact(Arc<Scaled>, i32, i32),
    Image {
        image: Arc<Scaled>,
        /// From the screen to pixels of the image.
        inverse: Transform,
        /// Repeats; if not, the pixel at the edge goes on or there is nothing.
        wrap: bool,
        clamp: bool,
        smooth: bool,
    },
}

pub struct Gradient {
    kind: Kind,
    inverse: Transform,
    /// Premultiplied, from 0 to 255.
    stops: Vec<(f32, [f32; 4])>,
    repeat: bool,
    /// Of what repeats, in the space of the paint.
    tile: Option<crate::Rect>,
}

enum Kind {
    Linear(Point, Point),
    Radial(Point, (f32, f32)),
    Cone(Point, f32, Point, f32),
    Conic(Point, f32),
}

/// Larger than this, a tile or an image is not prepared whole at its size.
const MOST_PIXELS: f32 = 24e6;

fn stops(list: &[Stop]) -> Vec<(f32, [f32; 4])> {
    let mut last = f32::MIN;
    list.iter()
        .map(|s| {
            if s.at.is_finite() {
                last = last.max(s.at);
            }
            let a = s.color.a.clamp(0.0, 1.0) * 255.0;
            let c = |v: f32| v.clamp(0.0, 1.0) * a;
            (
                last.max(-1e6),
                [c(s.color.r), c(s.color.g), c(s.color.b), a],
            )
        })
        .collect()
}

impl Shader {
    /// `t` goes from the coordinates of the paint to the screen. `None` if there is nothing to paint.
    pub fn new(paint: &Paint, t: &Transform, cache: &mut Cache) -> Option<Self> {
        Self::with_tile(paint, t, None, cache)
    }

    fn with_tile(
        paint: &Paint,
        t: &Transform,
        tile: Option<crate::Rect>,
        cache: &mut Cache,
    ) -> Option<Self> {
        let gradient = |kind, list: &[Stop], repeat| -> Option<Self> {
            let stops = stops(list);
            match stops.len() {
                0 => None,
                1 => Some(Self::Solid(pack(list[0].color))),
                _ => Some(Self::Gradient(Gradient {
                    kind,
                    inverse: t.invert()?,
                    stops,
                    repeat,
                    tile,
                })),
            }
        };
        match paint {
            Paint::Solid(c) => (c.a > 0.0).then(|| Self::Solid(pack(*c))),
            Paint::Linear {
                from,
                to,
                stops,
                repeat,
            } => {
                if from == to {
                    return stops.last().map(|s| Self::Solid(pack(s.color)));
                }
                gradient(Kind::Linear(*from, *to), stops, *repeat)
            }
            Paint::Radial {
                center,
                radius,
                from,
                stops,
                repeat,
            } => {
                if !(radius.0 > 0.0 && radius.1 > 0.0) {
                    return stops.last().map(|s| Self::Solid(pack(s.color)));
                }
                let kind = match *from {
                    Some((a, r)) => Kind::Cone(a, r, *center, radius.0),
                    None => Kind::Radial(*center, *radius),
                };
                gradient(kind, stops, *repeat)
            }
            Paint::Conic {
                center,
                angle,
                stops,
                repeat,
            } => gradient(Kind::Conic(*center, *angle), stops, *repeat),
            Paint::Image {
                rect,
                image,
                sampling,
            } => {
                if rect.is_empty() {
                    return None;
                }
                let to = t.apply_rect(*rect);
                if t.is_simple() && to.width * to.height <= MOST_PIXELS && tile.is_none() {
                    let to = PixelRect::snapped(to);
                    let to = PixelRect {
                        width: to.width.max(1),
                        height: to.height.max(1),
                        ..to
                    };
                    let i =
                        cache.image(image, None, to.width as u32, to.height as u32, *sampling)?;
                    return Some(Self::Exact(i, to.x, to.y));
                }
                let (w, h) = size_on_screen(t, rect.width, rect.height);
                let i = cache.image(image, None, w, h, *sampling)?;
                let back = Transform::scale(w as f32 / rect.width, h as f32 / rect.height)
                    .over(&Transform::translate(-rect.x, -rect.y))
                    .over(&t.invert()?);
                Some(Self::Image {
                    image: i,
                    inverse: back,
                    wrap: false,
                    clamp: false,
                    smooth: *sampling == Sampling::Smooth,
                })
            }
            Paint::Tiled { tile, paint } => {
                if tile.is_empty() || t.invert().is_none() {
                    return None;
                }
                match &**paint {
                    Paint::Image {
                        rect,
                        image,
                        sampling,
                    } if rect == tile => {
                        let (w, h) = size_on_screen(t, tile.width, tile.height);
                        let i = cache.image(image, None, w, h, *sampling)?;
                        let back = Transform::scale(w as f32 / tile.width, h as f32 / tile.height)
                            .over(&Transform::translate(-tile.x, -tile.y))
                            .over(&t.invert()?);
                        Some(Self::Image {
                            image: i,
                            inverse: back,
                            wrap: true,
                            clamp: true,
                            smooth: !t.is_simple() && *sampling == Sampling::Smooth,
                        })
                    }
                    Paint::Tiled { .. } | Paint::Image { .. } => None,
                    p => Self::with_tile(p, t, Some(*tile), cache),
                }
            }
        }
    }

    /// The part `source` of an image over `rect`.
    pub fn picture(
        rect: crate::Rect,
        source: crate::Rect,
        image: &Arc<crate::Image>,
        sampling: Sampling,
        t: &Transform,
        cache: &mut Cache,
    ) -> Option<(Self, Option<PixelRect>)> {
        let to = t.apply_rect(rect);
        if t.is_simple() && to.width * to.height <= MOST_PIXELS {
            let to = PixelRect::snapped(to);
            if to.is_empty() {
                return None;
            }
            let i = cache.image(
                image,
                Some(source),
                to.width as u32,
                to.height as u32,
                sampling,
            )?;
            return Some((Self::Exact(i, to.x, to.y), Some(to)));
        }
        let (w, h) = size_on_screen(t, rect.width, rect.height);
        let i = cache.image(image, Some(source), w, h, sampling)?;
        let back = Transform::scale(w as f32 / rect.width, h as f32 / rect.height)
            .over(&Transform::translate(-rect.x, -rect.y))
            .over(&t.invert()?);
        let s = Self::Image {
            image: i,
            inverse: back,
            wrap: false,
            clamp: true,
            smooth: sampling == Sampling::Smooth,
        };
        Some((s, None))
    }

    pub fn row(&self, x: i32, y: i32, out: &mut [u32]) {
        match self {
            Self::Solid(c) => out.fill(*c),
            Self::Gradient(g) => g.row(x, y, out),
            Self::Exact(i, ox, oy) => {
                let v = y - oy;
                if v < 0 || v >= i.height as i32 {
                    return out.fill(0);
                }
                let row = &i.pixels[v as usize * i.width as usize..][..i.width as usize];
                let from = x - ox;
                if from >= 0 && from as usize + out.len() <= row.len() {
                    return out.copy_from_slice(&row[from as usize..from as usize + out.len()]);
                }
                for (n, o) in out.iter_mut().enumerate() {
                    let u = from as i64 + n as i64;
                    *o = if u >= 0 { row.get(u as usize) } else { None }
                        .copied()
                        .unwrap_or(0);
                }
            }
            Self::Image {
                image,
                inverse,
                wrap,
                clamp,
                smooth,
            } => {
                let (w, h) = (image.width as f32, image.height as f32);
                let start = inverse.apply(Point {
                    x: x as f32 + 0.5,
                    y: y as f32 + 0.5,
                });
                let (dx, dy) = (inverse.0[0], inverse.0[1]);
                for (n, o) in out.iter_mut().enumerate() {
                    let (mut u, mut v) = (start.x + dx * n as f32, start.y + dy * n as f32);
                    if *wrap {
                        (u, v) = (u.rem_euclid(w), v.rem_euclid(h));
                    } else if !clamp && (u < 0.0 || v < 0.0 || u >= w || v >= h) {
                        *o = 0;
                        continue;
                    }
                    *o = if *smooth {
                        image.smooth(u, v)
                    } else {
                        image.get(u as i32, v as i32)
                    };
                }
            }
        }
    }
}

/// How many pixels of the screen each side takes, within reason.
fn size_on_screen(t: &Transform, w: f32, h: f32) -> (u32, u32) {
    let [a, b, c, d, ..] = t.0;
    let (mut w, mut h) = (a.hypot(b) * w, c.hypot(d) * h);
    if w * h > MOST_PIXELS {
        let k = (MOST_PIXELS / (w * h)).sqrt();
        (w, h) = (w * k, h * k);
    }
    let f = |v: f32| (v + 0.5).clamp(1.0, 32_000.0) as u32;
    (f(w), f(h))
}

impl Gradient {
    fn row(&self, x: i32, y: i32, out: &mut [u32]) {
        let start = self.inverse.apply(Point {
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
        });
        let (dx, dy) = (self.inverse.0[0], self.inverse.0[1]);
        let mut at = 0;
        // Without this, a vertical gradient would do for each pixel the same as for the one before.
        if let (Kind::Linear(a, b), None) = (&self.kind, self.tile)
            && dx * (b.x - a.x) + dy * (b.y - a.y) == 0.0
        {
            return out.fill(self.color(self.t(start), &mut at));
        }
        for (n, o) in out.iter_mut().enumerate() {
            let mut p = Point {
                x: start.x + dx * n as f32,
                y: start.y + dy * n as f32,
            };
            if let Some(t) = self.tile {
                p.x = t.x + (p.x - t.x).rem_euclid(t.width);
                p.y = t.y + (p.y - t.y).rem_euclid(t.height);
            }
            *o = self.color(self.t(p), &mut at);
        }
    }

    fn t(&self, p: Point) -> f32 {
        match &self.kind {
            Kind::Linear(a, b) => {
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy)
            }
            Kind::Radial(c, r) => ((p.x - c.x) / r.0).hypot((p.y - c.y) / r.1),
            // The largest of the circles between both that goes through the point.
            Kind::Cone(f, r0, c, r1) => {
                let (dx, dy, ex, ey) = (p.x - f.x, p.y - f.y, c.x - f.x, c.y - f.y);
                let dr = r1 - r0;
                let a = ex * ex + ey * ey - dr * dr;
                let b = dx * ex + dy * ey + r0 * dr;
                let k = dx * dx + dy * dy - r0 * r0;
                if a.abs() < 1e-6 {
                    return if b.abs() < 1e-6 { 0.0 } else { k / (2.0 * b) };
                }
                let root = (b * b - a * k).max(0.0).sqrt();
                let (x, y) = ((b + root) / a, (b - root) / a);
                let fits = |t: f32| r0 + t * dr >= 0.0;
                match (fits(x), fits(y)) {
                    (true, true) => x.max(y),
                    (true, false) => x,
                    _ => y,
                }
            }
            Kind::Conic(c, angle) => {
                let a = (p.x - c.x).atan2(c.y - p.y) - angle;
                (a / std::f32::consts::TAU).rem_euclid(1.0)
            }
        }
    }

    /// `at` is where it was found last time: the next pixel is almost always there too.
    #[inline(always)]
    fn color(&self, mut t: f32, at: &mut usize) -> u32 {
        let s = &self.stops;
        let (first, last) = (s[0], s[s.len() - 1]);
        if self.repeat {
            let len = last.0 - first.0;
            if len <= 0.0 {
                t = last.0;
            } else {
                t = first.0 + (t - first.0).rem_euclid(len);
            }
        }
        let f = |c: [f32; 4]| {
            ((c[3] + 0.5) as u32) << 24
                | ((c[0] + 0.5) as u32) << 16
                | ((c[1] + 0.5) as u32) << 8
                | (c[2] + 0.5) as u32
        };
        if t.is_nan() || t < first.0 {
            return f(first.1);
        }
        if t >= last.0 {
            return f(last.1);
        }
        if !(s[*at].0 <= t && t < s[*at + 1].0) {
            *at = s.partition_point(|x| x.0 <= t) - 1;
        }
        let (a, b) = (s[*at], s[*at + 1]);
        let k = (t - a.0) / (b.0 - a.0);
        f([0, 1, 2, 3].map(|i| a.1[i] + (b.1[i] - a.1[i]) * k))
    }
}

/// Darkened as browsers do for `inset`, `groove` and the like.
/// How much is left of a color on the side with no light.
const DARK: f32 = 0.67;

pub fn darker(c: Color) -> Color {
    Color {
        r: c.r * DARK,
        g: c.g * DARK,
        b: c.b * DARK,
        a: c.a,
    }
}
