//! See `browser/README.md` for what this crate does and what it offers to the others.

/// The fonts of the system and those of the page (`@font-face`). It is cheap to clone: all clones share the same.
#[derive(Clone, Default)]
pub struct Fonts {}

/// What `@font-face` says of a font.
#[derive(Clone, PartialEq, Debug)]
pub struct FaceInfo {
    pub family: String,
    /// Range: the same twice for a font with one weight.
    pub weight: (f32, f32),
    pub italic: bool,
    /// Percentage, 100 is normal.
    pub stretch: (f32, f32),
    /// `unicode-range`; empty is everything.
    pub ranges: Vec<(u32, u32)>,
}

impl Fonts {
    /// With those installed in the system.
    pub fn system() -> Self {
        Self::default()
    }

    /// For a page: the same system fonts, and its own `@font-face` that nobody else sees.
    pub fn for_page(&self) -> Self {
        self.clone()
    }

    /// Adds a font of the page, already without its WOFF wrapping if it had one (see `unwrap_font`). `false` if it is not a font.
    pub fn add(&self, info: FaceInfo, data: Vec<u8>) -> bool {
        let _ = (info, data);
        false
    }
}
