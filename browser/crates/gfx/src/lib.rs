//! What a page draws, as a list, and how it becomes pixels. Nothing here knows about HTML or CSS.
//! Coordinates are CSS pixels, with y growing downwards; the scale of the screen is applied when drawing.
use std::sync::Arc;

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
}

/// RGBA of 8 bits, without the alpha multiplied in, by rows and without gaps.
#[derive(PartialEq, Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A face, as it is in its file. `lb-text` finds and shapes; here it is only drawn.
#[derive(PartialEq, Eq, Hash, Debug)]
pub struct FontFace {
    pub data: Vec<u8>,
    /// Which one, in files with several.
    pub index: u32,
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
}

/// In painting order: the last one is on top.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct DisplayList {
    pub items: Vec<Item>,
}
