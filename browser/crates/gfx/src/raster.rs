use crate::DisplayList;

/// In pixels of the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// `0xAARRGGBB` with the alpha multiplied in, by rows and without gaps: `ARGB8888` of Wayland as it is.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Pixmap {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width as usize * height as usize],
        }
    }

    /// Moves what it has. What is uncovered keeps the old pixels, and is returned to be drawn.
    pub fn scroll(&mut self, dx: i32, dy: i32) -> Vec<PixelRect> {
        let _ = (dx, dy);
        vec![]
    }
}

/// Keeps glyphs and scaled images from one frame to the next: one for each window.
#[derive(Default)]
pub struct Renderer {}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws over what `target` has. `scale` is pixels of the screen for each CSS pixel. Only the pixels of `zone`
    /// change; with `None`, all of them.
    pub fn draw(
        &mut self,
        list: &DisplayList,
        target: &mut Pixmap,
        scale: f32,
        zone: Option<PixelRect>,
    ) {
        let _ = (list, target, scale, zone);
    }
}

impl DisplayList {
    /// Where the pixels can be different between this list and `new`.
    pub fn damage(&self, new: &Self, scale: f32) -> Vec<PixelRect> {
        let _ = (new, scale);
        vec![]
    }
}
