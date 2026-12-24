//! What a page draws, as a list, and how it becomes pixels. Nothing here knows about HTML or CSS.
//! Coordinates are CSS pixels, with y growing downwards; the scale of the screen is applied when drawing.
use std::sync::Arc;

mod path;
mod raster;
pub use path::{Path, Segment};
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
#[derive(PartialEq, Debug)]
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
        color: Color,
        glyphs: Vec<Glyph>,
    },
    /// Until its `Pop`, only what is inside is drawn. They nest.
    PushClip {
        rect: Rect,
        corners: Corners,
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
}

#[derive(Clone, Copy, PartialEq, Debug)]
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
}

/// In painting order: the last one is on top.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
}
