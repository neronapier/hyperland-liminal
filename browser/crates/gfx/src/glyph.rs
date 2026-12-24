//! From the outline of a letter to its pixels.
use crate::{
    Blend, Color, Corners, DisplayList, FontFace, Item, Paint, Path, PixelRect, Pixmap, Point,
    Rect, Segment, Stop, Transform,
    image::{self, Scaled},
    raster::Renderer,
    shape::{Cover, Scratch, Shape},
};
use skrifa::{
    FontRef, GlyphId, MetadataProvider, Tag,
    bitmap::{BitmapData, Origin},
    color::{Brush, ColorPainter, CompositeMode, Extend},
    instance::{Location, Size},
    outline::{
        DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target,
    },
    raw::TableProvider,
};
use std::sync::Arc;

/// Larger than this, letters are drawn as any other shape and hinting is not noticed.
pub const LARGEST: f32 = 160.0;

pub struct Mask {
    /// Of its first pixel, from the origin of the letter.
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub pixels: Pixels,
}

pub enum Pixels {
    Cover(Vec<u8>),
    Color(Scaled),
}

impl Mask {
    fn empty() -> Self {
        Self {
            left: 0,
            top: 0,
            width: 0,
            height: 0,
            pixels: Pixels::Cover(vec![]),
        }
    }
    pub fn bytes(&self) -> usize {
        64 + (self.width * self.height) as usize
            * if matches!(self.pixels, Pixels::Color(_)) {
                4
            } else {
                1
            }
    }
}

/// A face at a size: what is worth keeping between letters.
pub struct Scaler {
    location: Location,
    hint: Option<HintingInstance>,
    size: f32,
    colored: bool,
}

struct Pen(Path);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0
            .segments
            .push(Segment::Quad(Point { x: a, y: -b }, Point { x, y: -y }));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(
            Point { x: a, y: -b },
            Point { x: c, y: -d },
            Point { x, y: -y },
        );
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn font(face: &FontFace) -> Option<FontRef<'_>> {
    FontRef::from_index(&face.data, face.index).ok()
}

impl Scaler {
    pub fn new(face: &FontFace, size: f32) -> Option<Self> {
        let f = font(face)?;
        let axes = face.variations.iter().map(|(t, v)| (Tag::new(t), *v));
        let location = f.axes().location(axes);
        // Only vertically, as FreeType does with "slight": sharp lines without touching the spacing.
        let options = HintingOptions {
            engine: Engine::Auto(None),
            target: Target::Smooth {
                mode: SmoothMode::Light,
                symmetric_rendering: true,
                preserve_linear_metrics: true,
            },
        };
        let outlines = f.outline_glyphs();
        let hint = (size <= LARGEST && face.slant == 0.0)
            .then(|| HintingInstance::new(&outlines, Size::new(size), &location, options).ok())
            .flatten();
        let colored = f.colr().is_ok() || !f.bitmap_strikes().is_empty();
        Some(Self {
            location,
            hint,
            size,
            colored,
        })
    }

    /// In pixels, with its origin at 0 and y growing downwards.
    pub fn outline(&self, face: &FontFace, id: u16) -> Option<Path> {
        let f = font(face)?;
        let glyph = f.outline_glyphs().get(GlyphId::from(id))?;
        let mut pen = Pen(Path::default());
        let plain = || DrawSettings::unhinted(Size::new(self.size), &self.location);
        let drawn = match &self.hint {
            Some(h) => glyph.draw(DrawSettings::hinted(h, false), &mut pen),
            None => glyph.draw(plain(), &mut pen),
        };
        if drawn.is_err() {
            pen.0.segments.clear();
            glyph.draw(plain(), &mut pen).ok()?;
        }
        let mut path = pen.0;
        if face.embolden > 0.0 {
            path = embolden(&path, face.embolden * self.size);
        }
        if face.slant != 0.0 {
            path = path.transformed(&Transform([1.0, 0.0, -face.slant, 1.0, 0.0, 0.0]));
        }
        Some(path)
    }

    /// `shift` is how far it is from the pixel on its left, from 0 to 1.
    pub fn mask(&self, face: &FontFace, id: u16, shift: f32) -> Mask {
        if self.colored
            && let Some(m) = self.colored(face, id)
        {
            return m;
        }
        let Some(path) = self.outline(face, id) else {
            return Mask::empty();
        };
        let shape = Shape::lines(&path, &Transform::translate(shift, 0.0), false);
        let b = shape.bounds();
        if b.is_empty() || b.width > 4096 || b.height > 4096 {
            return Mask::empty();
        }
        let mut s = Scratch::default();
        shape.prepare(b, &mut s);
        let mut cover = vec![0; (b.width * b.height) as usize];
        for (y, row) in (b.y..).zip(cover.chunks_mut(b.width as usize)) {
            if shape.row(b, y, row, &mut s) == Cover::Full {
                row.fill(255);
            }
        }
        Mask {
            left: b.x,
            top: b.y,
            width: b.width,
            height: b.height,
            pixels: Pixels::Cover(cover),
        }
    }

    fn colored(&self, face: &FontFace, id: u16) -> Option<Mask> {
        let f = font(face)?;
        let gid = GlyphId::from(id);
        if let Some(g) = f.color_glyphs().get(gid) {
            let upem = f.head().ok()?.units_per_em() as f32;
            let k = self.size / upem;
            let mut p = Colr {
                font: &f,
                scaler: self,
                colors: palette(&f),
                list: DisplayList::default(),
                transforms: vec![Transform::scale(k, -k)],
                ok: true,
            };
            g.paint(&self.location, &mut p).ok()?;
            if !p.ok {
                return None;
            }
            let b = PixelRect::new(
                (-self.size).floor() as i32,
                (-self.size * 1.5).floor() as i32,
                (self.size * 3.5).ceil() as i32,
                (self.size * 2.2).ceil() as i32,
            );
            let mut map = Pixmap::new(b.width as u32, b.height as u32);
            let items = std::mem::take(&mut p.list.items);
            p.list.items.push(Item::PushLayer {
                opacity: 1.0,
                transform: Transform::translate(-b.x as f32, -b.y as f32),
                blend: Blend::Normal,
                filters: vec![],
            });
            p.list.items.extend(items);
            p.list.items.push(Item::Pop);
            Renderer::new().draw(&p.list, &mut map, 1.0, None);
            return Some(trimmed(b, map));
        }
        let g = f
            .bitmap_strikes()
            .glyph_for_size(Size::new(self.size), gid)?;
        let k = self.size / g.ppem_y;
        let picture = match g.data {
            BitmapData::Png(data) => decode(data)?,
            BitmapData::Bgra(data) => crate::Image {
                width: g.width,
                height: g.height,
                pixels: data
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| {
                        let a = p[3] as u32;
                        let un = |c: u8| (c as u32 * 255).checked_div(a).unwrap_or(0).min(255);
                        [un(p[2]) as u8, un(p[1]) as u8, un(p[0]) as u8, p[3]]
                    })
                    .collect(),
            },
            BitmapData::Mask(_) => return None,
        };
        let (w, h) = (picture.width as f32, picture.height as f32);
        // One of them goes in units of the font and the other in pixels of the bitmap.
        let unit = g.ppem_y / f.head().ok()?.units_per_em().max(1) as f32;
        let (left, up) = (
            g.bearing_x * unit + g.inner_bearing_x,
            g.bearing_y * unit + g.inner_bearing_y,
        );
        let top = match g.placement_origin {
            Origin::TopLeft => -up,
            Origin::BottomLeft => -up - h,
        };
        let size = |v: f32| (v * k + 0.5).clamp(1.0, 2048.0) as u32;
        let s = image::scale(
            &picture,
            Rect::new(0.0, 0.0, w, h),
            size(w),
            size(h),
            crate::Sampling::Smooth,
        )?;
        Some(Mask {
            left: (left * k).round() as i32,
            top: (top * k).round() as i32,
            width: s.width as i32,
            height: s.height as i32,
            pixels: Pixels::Color(s),
        })
    }
}

/// Only the part where there is something.
fn trimmed(b: PixelRect, map: Pixmap) -> Mask {
    let w = map.width as usize;
    let (mut x0, mut x1, mut y0, mut y1) = (w, 0, map.height as usize, 0);
    for (y, row) in map.pixels.chunks_exact(w).enumerate() {
        if let Some(a) = row.iter().position(|p| *p != 0) {
            let z = row.iter().rposition(|p| *p != 0).unwrap_or(a);
            (x0, x1, y0, y1) = (x0.min(a), x1.max(z + 1), y0.min(y), y + 1);
        }
    }
    if x0 >= x1 {
        return Mask::empty();
    }
    let pixels = (y0..y1).flat_map(|y| map.pixels[y * w + x0..y * w + x1].iter().copied());
    Mask {
        left: b.x + x0 as i32,
        top: b.y + y0 as i32,
        width: (x1 - x0) as i32,
        height: (y1 - y0) as i32,
        pixels: Pixels::Color(Scaled {
            width: (x1 - x0) as u32,
            height: (y1 - y0) as u32,
            pixels: pixels.collect(),
        }),
    }
}

fn decode(data: &[u8]) -> Option<crate::Image> {
    let mut d =
        png::Decoder::new_with_limits(std::io::Cursor::new(data), png::Limits { bytes: 64 << 20 });
    d.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut r = d.read_info().ok()?;
    let mut buffer = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut buffer).ok()?;
    let pixels = match i.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::GrayscaleAlpha => buffer
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        _ => return None,
    };
    Some(crate::Image {
        width: i.width,
        height: i.height,
        pixels,
    })
}

fn palette(f: &FontRef) -> Vec<Color> {
    let c = |v: u8| v as f32 / 255.0;
    f.color_palettes()
        .get(0)
        .map(|p| {
            p.colors()
                .iter()
                .map(|k| Color {
                    r: c(k.red),
                    g: c(k.green),
                    b: c(k.blue),
                    a: c(k.alpha),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Turns a color glyph into a list to be drawn as any other.
struct Colr<'a> {
    font: &'a FontRef<'a>,
    scaler: &'a Scaler,
    colors: Vec<Color>,
    list: DisplayList,
    transforms: Vec<Transform>,
    ok: bool,
}

impl Colr<'_> {
    fn now(&self) -> Transform {
        self.transforms.last().copied().unwrap_or_default()
    }
    fn glyph(&self, id: GlyphId) -> Path {
        let mut pen = Pen(Path::default());
        if let Some(g) = self.font.outline_glyphs().get(id) {
            let s = DrawSettings::unhinted(Size::unscaled(), &self.scaler.location);
            let _ = g.draw(s, &mut pen);
        }
        // The pen turns y over, and here coordinates are those of the font.
        pen.0
            .transformed(&self.now().over(&Transform::scale(1.0, -1.0)))
    }
    fn color(&self, index: u16, alpha: f32) -> Color {
        // 0xFFFF is the color of the text, that color fonts for emoji do not use.
        let c = self.colors.get(index as usize).copied();
        let c = c.unwrap_or(Color::BLACK);
        Color {
            a: c.a * alpha,
            ..c
        }
    }
    fn stops(&self, list: &[skrifa::color::ColorStop], f: impl Fn(f32) -> f32) -> Vec<Stop> {
        list.iter()
            .map(|s| Stop {
                at: f(s.offset),
                color: self.color(s.palette_index, s.alpha),
            })
            .collect()
    }
}

impl ColorPainter for Colr<'_> {
    fn push_transform(&mut self, t: skrifa::color::Transform) {
        let t = Transform([t.xx, t.yx, t.xy, t.yy, t.dx, t.dy]);
        self.transforms.push(self.now().over(&t));
    }
    fn pop_transform(&mut self) {
        self.transforms.pop();
    }
    fn push_clip_glyph(&mut self, id: GlyphId) {
        self.list.items.push(Item::PushClipPath {
            path: Arc::new(self.glyph(id)),
            even_odd: false,
        });
    }
    fn push_clip_box(&mut self, b: skrifa::metrics::BoundingBox) {
        let r = Rect::new(b.x_min, b.y_min, b.x_max - b.x_min, b.y_max - b.y_min);
        self.list.items.push(Item::PushClip {
            rect: self.now().apply_rect(r),
            corners: Corners::default(),
        });
    }
    fn pop_clip(&mut self) {
        self.list.items.push(Item::Pop);
    }
    fn fill(&mut self, brush: Brush<'_>) {
        let t = self.now();
        let q = |p: skrifa::raw::types::Point<f32>| Point { x: p.x, y: p.y };
        let paint = match brush {
            Brush::Solid {
                palette_index,
                alpha,
            } => Paint::Solid(self.color(palette_index, alpha)),
            Brush::LinearGradient {
                p0,
                p1,
                color_stops,
                extend,
            } => Paint::Linear {
                from: q(p0),
                to: q(p1),
                stops: self.stops(color_stops, |v| v),
                repeat: extend != Extend::Pad,
            },
            Brush::RadialGradient {
                c0,
                r0,
                c1,
                r1,
                color_stops,
                extend,
                ..
            } => Paint::Radial {
                center: q(c1),
                radius: (r1, r1),
                from: Some((q(c0), r0)),
                stops: self.stops(color_stops, |v| v),
                repeat: extend != Extend::Pad,
            },
            Brush::SweepGradient {
                c0,
                start_angle,
                end_angle,
                color_stops,
                ..
            } => Paint::Conic {
                center: q(c0),
                angle: std::f32::consts::FRAC_PI_2,
                stops: self.stops(color_stops, |v| {
                    (start_angle + (end_angle - start_angle) * v) / 360.0
                }),
                repeat: false,
            },
        };
        // All that the clip leaves: the whole glyph and what surrounds it, in the coordinates of the paint.
        let e = self.scaler.size * 4.0;
        let Some(back) = t.invert() else { return };
        self.list.items.push(Item::PushLayer {
            opacity: 1.0,
            transform: t,
            blend: Blend::Normal,
            filters: vec![],
        });
        self.list.items.push(Item::Fill {
            rect: back.apply_rect(Rect::new(-e, -e, e * 2.0, e * 2.0)),
            corners: Corners::default(),
            paint,
        });
        self.list.items.push(Item::Pop);
    }
    fn push_layer(&mut self, mode: CompositeMode) {
        let blend = match mode {
            CompositeMode::Multiply => Blend::Multiply,
            CompositeMode::Screen => Blend::Screen,
            CompositeMode::Overlay => Blend::Overlay,
            CompositeMode::Darken => Blend::Darken,
            CompositeMode::Lighten => Blend::Lighten,
            CompositeMode::ColorDodge => Blend::ColorDodge,
            CompositeMode::ColorBurn => Blend::ColorBurn,
            CompositeMode::HardLight => Blend::HardLight,
            CompositeMode::SoftLight => Blend::SoftLight,
            CompositeMode::Difference => Blend::Difference,
            CompositeMode::Exclusion => Blend::Exclusion,
            CompositeMode::HslHue => Blend::Hue,
            CompositeMode::HslSaturation => Blend::Saturation,
            CompositeMode::HslColor => Blend::Color,
            CompositeMode::HslLuminosity => Blend::Luminosity,
            CompositeMode::Plus => Blend::Add,
            _ => Blend::Normal,
        };
        self.list.items.push(Item::PushLayer {
            opacity: 1.0,
            transform: Transform::default(),
            blend,
            filters: vec![],
        });
    }
    fn pop_layer(&mut self) {
        self.list.items.push(Item::Pop);
    }
}

/// Moves each point outwards, half of `by` to each side.
fn embolden(path: &Path, by: f32) -> Path {
    let mut contours = path.contours(&Transform::default());
    let area = |c: &[Point]| -> f32 {
        (0..c.len())
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % c.len()]);
                a.x * b.y - b.x * a.y
            })
            .sum()
    };
    // The outer contours give the direction, whatever the format of the font is.
    let sign = contours.iter().map(|(c, _)| area(c)).sum::<f32>().signum();
    let r = by / 2.0 * sign;
    let mut out = Path::default();
    for (c, _) in &mut contours {
        c.dedup();
        if c.len() > 1 && c.first() == c.last() {
            c.pop();
        }
        let n = c.len();
        if n < 3 {
            continue;
        }
        let normal = |a: Point, b: Point| {
            let l = (b.x - a.x).hypot(b.y - a.y).max(1e-9);
            ((b.y - a.y) / l, -(b.x - a.x) / l)
        };
        let moved: Vec<_> = (0..n)
            .map(|i| {
                let (u, v) = (
                    normal(c[(i + n - 1) % n], c[i]),
                    normal(c[i], c[(i + 1) % n]),
                );
                let k = r / (1.0 + u.0 * v.0 + u.1 * v.1).max(0.5);
                Point {
                    x: c[i].x + (u.0 + v.0) * k + by / 2.0,
                    y: c[i].y + (u.1 + v.1) * k,
                }
            })
            .collect();
        out.segments.extend(Path::polygon(&moved).segments);
    }
    out
}
