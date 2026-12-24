//! What a page draws, as a list, and how it becomes pixels. Nothing here knows about HTML or CSS.
//! Coordinates are CSS pixels, with y growing downwards; the scale of the screen is applied when drawing.
use std::sync::Arc;

mod blend;
mod damage;
mod glyph;
mod graph;
mod image;
mod path;
mod raster;
mod shade;
mod shape;
/// The shape of a glyph, with its origin at 0: for what is not painting it, such as going around its edge.
pub fn glyph_outline(face: &FontFace, size: f32, id: u16) -> Option<Path> {
    glyph::Scaler::new(face, size)?.outline(face, id)
}

pub use graph::{Composite, Graph, Input, MOST_STEPS, Noise, Op, Primitive};
pub use path::{Cap, Join, Path, Segment, Stroke};
pub use raster::{PixelRect, Pixmap, Renderer};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// sRGB, without the alpha multiplied in.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
    pub const BLACK: Self = Self {
        a: 1.0,
        ..Self::TRANSPARENT
    };
    pub const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
}

/// Radii of the corners, clockwise from the top left, as (horizontal, vertical).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Corners(pub [(f32, f32); 4]);

/// `[a, b, c, d, e, f]`, as in `matrix()` of CSS.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Transform(pub [f32; 6]);

impl Default for Transform {
    fn default() -> Self {
        Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
    }
}

impl Transform {
    pub fn translate(x: f32, y: f32) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }
    pub fn scale(x: f32, y: f32) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }
    /// The one that does first `inner` and then `self`.
    pub fn over(&self, inner: &Self) -> Self {
        let ([a, b, c, d, e, f], i) = (self.0, inner.0);
        Self([
            a * i[0] + c * i[1],
            b * i[0] + d * i[1],
            a * i[2] + c * i[3],
            b * i[2] + d * i[3],
            a * i[4] + c * i[5] + e,
            b * i[4] + d * i[5] + f,
        ])
    }
    pub fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point {
            x: a * p.x + c * p.y + e,
            y: b * p.x + d * p.y + f,
        }
    }
    /// The smallest rectangle with the result.
    pub fn apply_rect(&self, r: Rect) -> Rect {
        let p = [
            (r.x, r.y),
            (r.x + r.width, r.y),
            (r.x, r.y + r.height),
            (r.x + r.width, r.y + r.height),
        ]
        .map(|(x, y)| self.apply(Point { x, y }));
        let fold = |f: fn(f32, f32) -> f32, g: fn(&Point) -> f32| {
            p.iter().map(g).reduce(f).unwrap_or_default()
        };
        let (x, y) = (fold(f32::min, |p| p.x), fold(f32::min, |p| p.y));
        Rect {
            x,
            y,
            width: fold(f32::max, |p| p.x) - x,
            height: fold(f32::max, |p| p.y) - y,
        }
    }
    /// `None` if it flattens everything to a line or a point.
    pub fn invert(&self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let r = [
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * f - d * e) / det,
            (b * e - a * f) / det,
        ];
        r.iter().all(|v| v.is_finite()).then_some(Self(r))
    }
    /// It only moves and stretches: rectangles stay rectangles, and nothing is turned over.
    pub fn is_simple(&self) -> bool {
        let [a, b, c, d, ..] = self.0;
        b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0
    }
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn right(&self) -> f32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }
    pub fn intersect(&self, o: &Self) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Self {
            x,
            y,
            width: (self.right().min(o.right()) - x).max(0.0),
            height: (self.bottom().min(o.bottom()) - y).max(0.0),
        }
    }
    pub fn union(&self, o: &Self) -> Self {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Self {
            x,
            y,
            width: self.right().max(o.right()) - x,
            height: self.bottom().max(o.bottom()) - y,
        }
    }
    pub fn moved(&self, x: f32, y: f32) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..*self
        }
    }
    /// Grows by each side: top, right, bottom and left.
    pub fn grown(&self, by: [f32; 4]) -> Self {
        Self {
            x: self.x - by[3],
            y: self.y - by[0],
            width: (self.width + by[1] + by[3]).max(0.0),
            height: (self.height + by[0] + by[2]).max(0.0),
        }
    }
    pub fn is_empty(&self) -> bool {
        // Also if something is not a number.
        !(self.width > 0.0 && self.height > 0.0)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Stop {
    /// From 0 to 1.
    pub at: f32,
    pub color: Color,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Paint {
    Solid(Color),
    Linear {
        from: Point,
        to: Point,
        stops: Vec<Stop>,
        repeat: bool,
    },
    Radial {
        center: Point,
        radius: (f32, f32),
        /// The circle where it starts, if it is not the point in the centre.
        from: Option<(Point, f32)>,
        stops: Vec<Stop>,
        repeat: bool,
    },
    /// Around `center`, clockwise from `angle` (in radians, 0 is up).
    Conic {
        center: Point,
        angle: f32,
        stops: Vec<Stop>,
        repeat: bool,
    },
    /// The image stretched to `rect`. Outside of it there is nothing.
    Image {
        rect: Rect,
        image: Arc<Image>,
        sampling: Sampling,
    },
    /// What `paint` has inside `tile`, repeated in both directions.
    Tiled {
        tile: Rect,
        paint: Box<Paint>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Sampling {
    #[default]
    Smooth,
    /// Hard pixels (`image-rendering: pixelated`).
    Nearest,
}

/// RGBA of 8 bits, without the alpha multiplied in, by rows and without gaps.
#[derive(Clone, PartialEq, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A face, as it is in its file, with its settings. `lb-text` finds and shapes; here it is only drawn. Two are equal
/// if they have the same `id`: whoever makes them does not repeat it.
#[derive(Clone, Debug)]
pub struct FontFace {
    pub id: u64,
    pub data: Arc<Vec<u8>>,
    /// Which one, in files with several.
    pub index: u32,
    /// Axes of a variable font, by tag.
    pub variations: Vec<([u8; 4], f32)>,
    /// To make up a bold that the family does not have: how much the stroke grows, in ems.
    pub embolden: f32,
    /// To make up an italic: the tangent of the slant.
    pub slant: f32,
}

impl PartialEq for FontFace {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for FontFace {}
impl std::hash::Hash for FontFace {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Glyph {
    pub id: u16,
    /// Of its origin, on the baseline.
    pub at: Point,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    Fill {
        rect: Rect,
        corners: Corners,
        paint: Paint,
    },
    /// The four sides of a box: widths and colors, from the top and clockwise.
    Border {
        rect: Rect,
        corners: Corners,
        widths: [f32; 4],
        colors: [Color; 4],
        styles: [Line; 4],
    },
    Shadow {
        rect: Rect,
        corners: Corners,
        blur: f32,
        spread: f32,
        offset: Point,
        color: Color,
        inset: bool,
    },
    Image {
        rect: Rect,
        source: Rect,
        image: Arc<Image>,
        sampling: Sampling,
    },
    /// A shape made of lines and curves.
    Path {
        path: Arc<Path>,
        paint: Paint,
        even_odd: bool,
    },
    Glyphs {
        face: Arc<FontFace>,
        size: f32,
        paint: Paint,
        glyphs: Vec<Glyph>,
    },
    /// What there is below in the same layer, seen through the filters. `rect` and `corners` are before `transform`.
    Backdrop {
        rect: Rect,
        corners: Corners,
        transform: Transform,
        opacity: f32,
        filters: Vec<Filter>,
    },
    /// Until its `Pop`, only what is inside is drawn. They nest.
    PushClip {
        rect: Rect,
        corners: Corners,
    },
    PushClipPath {
        path: Arc<Path>,
        even_odd: bool,
    },
    /// Until its `Pop`, all of it is drawn apart and then put together.
    PushLayer {
        opacity: f32,
        transform: Transform,
        blend: Blend,
        filters: Vec<Filter>,
    },
    Pop,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Line {
    #[default]
    None,
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Blend {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    /// They add up, as in `plus-lighter`.
    Add,
    /// It is not drawn: what is below, in the same group, stays only where this is opaque.
    Mask,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Filter {
    /// Standard deviation.
    Blur(f32),
    /// Rows of a 4×5 matrix over red, green, blue and alpha, without the alpha multiplied in.
    Matrix([f32; 20]),
    DropShadow {
        offset: Point,
        blur: f32,
        color: Color,
    },
    /// Several steps, as those of SVG.
    Graph(Arc<Graph>),
}

/// In painting order: the last one is on top.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
}
