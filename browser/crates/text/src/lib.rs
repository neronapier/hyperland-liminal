//! Fonts: finding the one a style asks for, turning text into placed letters, and knowing where a line can end.
//!
//! ```text
//! let fonts = Fonts::system();                 // Once for the whole program.
//! let page = fonts.for_page();                 // One for each page, with its own `@font-face`.
//! let font = page.select(&Query { size: 16.0, ..Default::default() });
//! let shaped = font.shape("Hola", false);      // Glyphs with their advances.
//! ```
mod breaks;
mod face;
mod hyphens;
mod letters;
mod shape;
mod system;
mod woff;

pub use breaks::{
    Break, BreakRules, Breaking, Strictness, breaks, can_break_between, joins_first_letter, levels,
    reorder, words,
};
pub use face::{Face, Metrics};
pub use hyphens::{Language, hyphens};
pub use letters::Speech;
pub use shape::{Run, Shaped, ShapedGlyph};
pub use unicode_segmentation;
pub use woff::unwrap_font;

use lb_gfx::FontFace;
use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};
use system::{Source, System};

/// What is kept behind these is still good if whoever had it failed.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Generic {
    Serif,
    SansSerif,
    Monospace,
    Cursive,
    Fantasy,
    SystemUi,
    Emoji,
    Math,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Family {
    Name(Arc<str>),
    Generic(Generic),
}

/// The font that a style asks for.
#[derive(Clone, PartialEq, Debug)]
pub struct Query {
    pub families: Vec<Family>,
    /// In pixels.
    pub size: f32,
    /// From 1 to 1000.
    pub weight: f32,
    /// Degrees; `None` if it is not slanted. `italic` prefers real italics over a slant.
    pub oblique: Option<f32>,
    pub italic: bool,
    /// 1 is normal.
    pub stretch: f32,
    pub features: Vec<([u8; 4], u32)>,
    pub variations: Vec<([u8; 4], f32)>,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    /// If a bold or a slant can be faked.
    pub fake_bold: bool,
    pub fake_slant: bool,
    pub optical_size: bool,
    /// Lower case as small capitals, faked if the font has none.
    pub small_caps: bool,
    /// As in the `lang` attribute; empty if it is not known.
    pub language: Arc<str>,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            families: vec![],
            size: 16.0,
            weight: 400.0,
            oblique: None,
            italic: false,
            stretch: 1.0,
            features: vec![],
            variations: vec![],
            letter_spacing: 0.0,
            word_spacing: 0.0,
            fake_bold: true,
            fake_slant: true,
            optical_size: true,
            small_caps: false,
            language: "".into(),
        }
    }
}

impl Eq for Query {}
impl Hash for Query {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.families.hash(h);
        for v in [
            self.size,
            self.weight,
            self.stretch,
            self.letter_spacing,
            self.word_spacing,
        ] {
            v.to_bits().hash(h);
        }
        (self.italic, self.small_caps, self.features.len()).hash(h);
    }
}

/// What `@font-face` says of a font.
#[derive(Clone, PartialEq, Debug)]
pub struct FaceInfo {
    pub family: String,
    /// Range: the same twice for a font with one weight.
    pub weight: (f32, f32),
    pub italic: bool,
    /// 1 is normal.
    pub stretch: (f32, f32),
    /// `unicode-range`; empty is everything.
    pub ranges: Vec<(u32, u32)>,
}

impl FaceInfo {
    pub fn new(family: &str) -> Self {
        Self {
            family: family.into(),
            weight: (400.0, 400.0),
            italic: false,
            stretch: (1.0, 1.0),
            ranges: vec![],
        }
    }
}

/// The fonts of the system and those of the page (`@font-face`). It is cheap to clone: all clones share the same.
#[derive(Clone)]
pub struct Fonts(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    pub system: Arc<System>,
    pub page: Mutex<Vec<Arc<Source>>>,
    selections: Mutex<HashMap<Query, Arc<Selection>>>,
    version: AtomicU64,
}

/// Never the same twice, not even in another page.
fn next_version() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl Default for Fonts {
    fn default() -> Self {
        Self::system()
    }
}

impl Fonts {
    fn over(system: Arc<System>) -> Self {
        Self(Arc::new(Inner {
            system,
            page: Mutex::default(),
            selections: Mutex::default(),
            version: AtomicU64::new(next_version()),
        }))
    }

    /// With those installed in the system. It looks for them the first time, once for the whole program.
    pub fn system() -> Self {
        static ONCE: std::sync::OnceLock<Arc<System>> = std::sync::OnceLock::new();
        Self::over(ONCE.get_or_init(|| Arc::new(System::installed())).clone())
    }

    /// Only with those of these folders, for tests that give the same everywhere. The generic families are, in order,
    /// those given.
    pub fn only(folders: &[PathBuf], generics: &[(Generic, &str)]) -> Self {
        Self::over(Arc::new(System::from_folders(folders, generics)))
    }

    /// For a page: the same system fonts, and its own `@font-face` that nobody else sees.
    pub fn for_page(&self) -> Self {
        Self::over(self.0.system.clone())
    }

    /// Adds a font of the page, already without its WOFF wrapping if it had one (see `unwrap_font`). `false` if it is
    /// not a font. What was selected before does not see it: lay out again.
    pub fn add(&self, info: FaceInfo, data: Vec<u8>) -> bool {
        let Some(s) = Source::from_bytes(info, data) else {
            return false;
        };
        lock(&self.0.page).push(Arc::new(s));
        self.changed();
        true
    }

    /// `src: local(…)`: one of the system, by its full or PostScript name. `false` if it is not installed.
    pub fn add_local(&self, info: FaceInfo, name: &str) -> bool {
        let name = name.trim().to_lowercase();
        let found = self
            .0
            .system
            .sources
            .iter()
            .find(|s| s.full_names.contains(&name));
        let Some(s) = found.and_then(|s| s.renamed(info)) else {
            return false;
        };
        lock(&self.0.page).push(Arc::new(s));
        self.changed();
        true
    }

    /// Forgets those of the page.
    pub fn clear_page(&self) {
        lock(&self.0.page).clear();
        self.changed();
    }

    fn changed(&self) {
        lock(&self.0.selections).clear();
        self.0.version.store(next_version(), Ordering::Relaxed);
    }

    /// Another one each time that the fonts of the page change.
    pub fn version(&self) -> u64 {
        self.0.version.load(Ordering::Relaxed)
    }

    /// If there is a family with that name, in the system or in the page.
    pub fn has_family(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        lock(&self.0.page)
            .iter()
            .any(|s| s.families.contains(&name))
            || self.0.system.families.contains_key(&name)
    }

    pub fn select(&self, query: &Query) -> Arc<Selection> {
        if let Some(s) = lock(&self.0.selections).get(query) {
            return s.clone();
        }
        let s = Arc::new(Selection::new(self, query.clone()));
        let mut all = lock(&self.0.selections);
        // A page that animates the size makes many.
        if all.len() > 2000 {
            all.clear();
        }
        all.insert(query.clone(), s.clone());
        s
    }
}

/// The fonts for a style: the one it asks for and, letter by letter, those that replace it.
pub struct Selection {
    pub(crate) query: Query,
    pub(crate) fonts: Fonts,
    /// By families, in order. Those of one family have different letters (`unicode-range`).
    pub(crate) list: Vec<Vec<Arc<Source>>>,
    pub(crate) primary: Option<Arc<Face>>,
    pub(crate) metrics: Metrics,
    pub(crate) shaped: Mutex<shape::ShapeCache>,
    pub(crate) replaced: Mutex<HashMap<char, Option<Arc<Face>>>>,
}

impl Selection {
    fn new(fonts: &Fonts, query: Query) -> Self {
        let mut list = fonts.candidates(&query);
        // The last resort, to have some metrics.
        if list.is_empty() {
            list = fonts.family(&Family::Generic(Generic::SansSerif), &query);
        }
        let first = list
            .iter()
            .flatten()
            .find(|s| s.covers(' ') && s.face(&query).is_some())
            .cloned()
            .or_else(|| fonts.0.system.sources.first().cloned());
        let primary = first.and_then(|s| s.face(&query));
        let metrics = primary
            .as_ref()
            .map_or_else(|| Metrics::guess(query.size), |f| f.metrics(query.size));
        Self {
            fonts: fonts.clone(),
            list,
            primary,
            metrics,
            shaped: Mutex::default(),
            replaced: Mutex::default(),
            query,
        }
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    /// Of the first font that is available, at the size of the style.
    pub fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    pub fn primary(&self) -> Option<&Arc<Face>> {
        self.primary.as_ref()
    }

    /// Of a text by itself, without caring about lines.
    pub fn width(&self, text: &str) -> f32 {
        self.shape(text, false).width
    }
}

/// The face to draw with, for whoever builds a `DisplayList`.
impl Run {
    pub fn font(&self) -> Arc<FontFace> {
        self.face.gfx.clone()
    }
    pub fn metrics(&self) -> Metrics {
        self.face.metrics(self.size)
    }
}
