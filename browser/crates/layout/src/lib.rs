//! From a document and its styles to boxes, and from boxes to a `DisplayList`.
//!
//! ```text
//! let layout = Layout::new(&Input { document, styles, fonts, resources, viewport });
//! let list = layout.display_list(&scroll);          // Only what the window shows.
//! renderer.draw(&list, &mut pixmap, scale, None);
//! ```
//! All points and rectangles are CSS pixels. Those that say *page* count from the top left of the document; those that
//! say *view*, from that of the window, with the scroll already applied.
use lb_css::{Styles, Url};
use lb_dom::{Document, NodeId};
use lb_gfx::{Color, DisplayList, Image, Point, Rect};
use lb_text::Fonts;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};

mod background;
mod block;
mod columns;
pub mod dates;
mod filters;
mod flex;
mod floats;
mod flow;
mod font;
mod forms;
mod fragment;
mod grid;
mod inline;
mod lines;
mod paint;
mod parts;
mod place;
mod position;
mod query;
mod replaced;
mod reuse;
mod sizes;
mod svg;
mod table;
mod task;
mod tree;
pub use font::RealMetrics;
pub use svg::{path_data, svg_picture};

use paint::{Decoration, Painter};
use place::Scene;
use tree::{BoxId, Kind, Tree, TreeBuilder};
pub use tree::{editing_host, says_editable};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug)]
pub enum Content {
    Pixels(Arc<Image>),
    /// It is drawn from (0, 0) to this size, and stretched from there to wherever it goes, always sharp.
    Drawing(Arc<DisplayList>, Size),
}

/// An image that has arrived, with its natural size in CSS pixels. An SVG may not have one, or only its proportion.
#[derive(Clone, Debug)]
pub struct Picture {
    pub content: Content,
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// Width divided by height.
    pub ratio: Option<f32>,
    /// How the file said that it had to be turned, as Exif counts it. It is already turned: 1 is as it was.
    pub turn: u8,
    /// As it was in the file, once somebody has wanted it. Always the same one, so that nobody thinks it has changed.
    pub stored: Arc<OnceLock<Arc<Image>>>,
}

impl Picture {
    /// `density` is the one of `srcset`, 1 if it says nothing. For an SVG, `svg_picture`.
    pub fn pixels(image: Arc<Image>, density: f32) -> Self {
        let d = if density > 0.0 { density } else { 1.0 };
        let (w, h) = (image.width as f32 / d, image.height as f32 / d);
        Self {
            content: Content::Pixels(image),
            width: Some(w),
            height: Some(h),
            ratio: (w > 0.0 && h > 0.0).then_some(w / h),
            turn: 1,
            stored: Arc::default(),
        }
    }

    /// The `Orientation` of its Exif, from 1 to 8, that has already been applied to its pixels.
    pub fn turned(mut self, exif: u8) -> Self {
        self.turn = exif;
        self
    }

    /// For `image-orientation: none`: as it was in the file.
    pub(crate) fn unturned(self) -> Self {
        let Content::Pixels(image) = &self.content else {
            return self;
        };
        if !(2..=8).contains(&self.turn) {
            return self;
        }
        let (image, turn) = (image.clone(), self.turn);
        let (w, h) = (image.width as usize, image.height as usize);
        let (a, b) = if turn >= 5 { (h, w) } else { (w, h) };
        let pixels = move || {
            let from = image.pixels();
            let mut out = Vec::with_capacity(a * b * 4);
            for v in 0..b {
                for u in 0..a {
                    let (x, y) = match turn {
                        2 => (w - 1 - u, v),
                        3 => (w - 1 - u, h - 1 - v),
                        4 => (u, h - 1 - v),
                        5 => (v, u),
                        6 => (w - 1 - v, u),
                        7 => (w - 1 - v, h - 1 - u),
                        _ => (v, h - 1 - u),
                    };
                    let at = (y * w + x) * 4;
                    out.extend_from_slice(from.get(at..at + 4)?);
                }
            }
            Some(out)
        };
        let made = || Arc::new(Image::later(a as u32, b as u32, pixels));
        let image = self.stored.get_or_init(made).clone();
        self.with_size_of_stored(Content::Pixels(image))
    }

    /// Only its size, that is what layout wants.
    pub(crate) fn size_as_stored(self) -> Self {
        let content = self.content.clone();
        self.with_size_of_stored(content)
    }

    fn with_size_of_stored(self, content: Content) -> Self {
        if self.turn < 5 {
            return Self { content, ..self };
        }
        Self {
            content,
            width: self.height,
            height: self.width,
            ratio: self.ratio.map(|r| 1.0 / r),
            turn: self.turn,
            stored: self.stored,
        }
    }
}

/// What the page knows and the document does not say. All of it is optional: what is missing is drawn as not loaded.
pub trait Resources {
    /// That of an `<img>`, `<input type=image>`, `<video poster>` or `<canvas>`.
    fn picture(&self, node: NodeId) -> Option<Picture> {
        let _ = node;
        None
    }
    /// That of a `url()` in a style, as it is in the computed style: with the address of its sheet if it is relative.
    fn picture_at(&self, url: &Url) -> Option<Picture> {
        let _ = url;
        None
    }
    /// What is written now in an `<input>` or a `<textarea>`, if it is not that of its attribute or content.
    fn value(&self, node: NodeId) -> Option<String> {
        let _ = node;
        None
    }
    /// If it is being written in: then nothing of what it has is changed for an ellipsis. Say that it is not to have
    /// it.
    fn editing(&self, _node: NodeId) -> bool {
        true
    }
    /// Whether a box or a radio button is marked now, or an `<option>` chosen, if it is not what its attribute says.
    fn checked(&self, node: NodeId) -> Option<bool> {
        let _ = node;
        None
    }
}

/// No images and no changes in the forms.
impl Resources for () {}

pub struct Input<'a> {
    pub document: &'a Document,
    /// Up to date with the document.
    pub styles: &'a Styles,
    pub fonts: &'a Fonts,
    pub resources: &'a dyn Resources,
    pub viewport: Size,
}

/// How far each thing is scrolled. Layout does not depend on it: scrolling only asks for another `display_list`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Scroll {
    pub page: Point,
    pub nodes: HashMap<NodeId, Point>,
}

/// What is drawn over the page and does not change where anything is.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Marks {
    pub selection: Option<(TextPosition, TextPosition)>,
    /// Behind the selected text. `None` is the usual blue.
    pub selection_color: Option<Color>,
    /// Only while it has to be seen: whoever makes it blink takes it away and puts it back.
    pub caret: Option<TextPosition>,
}

/// Between two letters: `offset` counts bytes in the text of `node`, that is a text node or a form field (then, in its
/// value).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TextPosition {
    pub node: NodeId,
    pub offset: usize,
}

/// What is under a point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hit {
    /// The deepest element.
    pub element: NodeId,
    /// The text, if the point is over letters.
    pub text: Option<NodeId>,
}

pub enum Move {
    Up,
    Down,
    LineStart,
    LineEnd,
}

/// The usual blue behind selected text.
pub(crate) const SELECTION: Color = Color {
    r: 0.6,
    g: 0.78,
    b: 1.0,
    a: 1.0,
};

/// In one element.
const MOST_GRAPHS: usize = 8;
/// From this one on they are those of `backdrop-filter`.
pub(crate) const BEHIND: usize = 1000;

/// The boxes of a page. It keeps nothing of `Input`, and can be sent to another thread.
#[derive(Default)]
pub struct Layout {
    pub(crate) tree: Tree,
    pub(crate) scene: Scene,
    pub(crate) viewport: Size,
    pub(crate) pictures: HashMap<BoxId, Picture>,
    urls: HashMap<Url, Picture>,
    /// Those that some style wants without being turned.
    stored: HashMap<Url, Picture>,
    /// `clip-path` and `mask` that are an element of the page, from the corner of their box.
    pub(crate) cuts: HashMap<BoxId, (Arc<lb_gfx::Path>, bool)>,
    pub(crate) masks: HashMap<(BoxId, usize), Vec<lb_gfx::Item>>,
    /// The same with `filter`.
    pub(crate) graphs: HashMap<(BoxId, usize), lb_gfx::Graph>,
    /// Something has a `backdrop-filter`.
    pub(crate) see_through: bool,
    pub(crate) fields: HashMap<BoxId, forms::Field>,
    /// The lines that each box puts to its text: its own and those of the boxes around it.
    pub(crate) decorations: HashMap<BoxId, Vec<Arc<Decoration>>>,
    /// It is only a piece of a drawing: there is nothing behind.
    pub(crate) is_part: bool,
    /// The pieces of page inside of each drawing.
    parts: HashMap<BoxId, Vec<parts::Part>>,
    /// The box that gives its background to the whole page.
    pub(crate) canvas: Option<BoxId>,
    /// Lines between columns, from the corner of their box.
    pub(crate) rules: HashMap<BoxId, Vec<Rect>>,
    /// What is seen in each `<iframe>`.
    frames: HashMap<NodeId, Arc<DisplayList>>,
    /// For the next one.
    kept: reuse::Kept,
}

impl Layout {
    pub fn new(input: &Input) -> Self {
        Self::default().after(input)
    }

    /// The layout of the page as it is now, doing again only what is not as it was in this one. It finds out by
    /// itself what has changed, and always gives the same as `new`.
    pub fn after(self, input: &Input) -> Self {
        self.lay(input, None)
    }

    /// What there is in a `<foreignObject>`, that is `depth` deep: its size is that of the window of `input`.
    pub(crate) fn inside(input: &Input, node: NodeId, depth: u8) -> Self {
        Self::default().lay(input, Some((node, depth)))
    }

    fn lay(self, input: &Input, inside: Option<(NodeId, u8)>) -> Self {
        let Self {
            tree: mut old,
            kept,
            mut frames,
            viewport,
            scene,
            ..
        } = self;
        // It shares the letters with the fragments that are going to be changed.
        drop(scene);
        let node = inside.map(|i| i.0);
        let tree = TreeBuilder::build(input.document, input.styles, input.resources, node);
        frames.retain(|n, _| tree.of(*n).is_some());
        let mut out = Self {
            viewport: input.viewport,
            frames,
            is_part: inside.is_some(),
            ..Self::default()
        };
        {
            let flow = flow::Flow::new(input, &tree, inside.map_or(0, |i| i.1));
            kept.give(&flow, &mut old, viewport == input.viewport);
            let space = flow::Space::new(input.viewport.width, Some(input.viewport.height));
            let root = task::run(|c| {
                let flow = &flow;
                async move { flow.layout(c, BoxId::ROOT, space).await }
            });
            if let Some(root) = root {
                out.scene = Scene::new(&flow, root.frag);
            }
            out.collect(&flow);
            for (n, m) in flow.memos.borrow().iter().enumerate() {
                if !m.rules.is_empty() {
                    out.rules.insert(BoxId(n as u32), m.rules.clone());
                }
            }
            out.kept = reuse::Kept::of(flow);
        }
        out.tree = tree;
        out
    }

    /// What painting needs and is not in the boxes.
    fn collect(&mut self, e: &flow::Flow) {
        for (n, b) in e.tree.boxes.iter().enumerate() {
            let id = BoxId(n as u32);
            if let Kind::Replaced(kind) = b.kind {
                if let Some(p) = replaced::picture(e, id, false) {
                    self.pictures.insert(id, p);
                }
                if let (tree::Replaced::Svg, Some(node)) = (kind, b.node)
                    && let Some(n) = self.scene.of_box.get(&id).and_then(|l| l.first())
                {
                    let r = self.scene.content(&self.scene.items[*n as usize]);
                    let size = Size {
                        width: r.width,
                        height: r.height,
                    };
                    if size.width > 0.0 && size.height > 0.0 {
                        let (p, parts) = svg::inline_picture(e, node, size);
                        if !parts.is_empty() {
                            self.parts.insert(id, parts);
                        }
                        self.pictures.insert(id, p);
                    }
                }
                if let Some(f) = forms::field(e, id, kind) {
                    self.fields.insert(id, f);
                }
            }
            if let Some(f) = forms::option(e, id) {
                self.fields.insert(id, f);
            }
            self.references(e, id);
            let images = b.style.background.images.iter();
            let images = images.chain(&b.style.effects.mask.images);
            let edges = [
                &b.style.border.image.source,
                &b.style.effects.mask.border.source,
            ];
            for i in images.chain(edges) {
                i.urls(&mut |u| {
                    if !self.urls.contains_key(u)
                        && let Some(p) = e.resources.picture_at(u)
                    {
                        self.urls.insert(u.clone(), p);
                    }
                    if b.style.text.image_orientation == lb_css::style::ImageOrientation::None
                        && !self.stored.contains_key(u)
                        && let Some(p) = self.urls.get(u).filter(|p| p.turn > 1)
                    {
                        self.stored.insert(u.clone(), p.clone().unturned());
                    }
                });
            }
            let line = b.style.content.decoration.line;
            // Not into what is placed apart, nor into something that is a single piece.
            let goes_in = b.is_in_flow()
                && !(b.style.layout.display.is_inline() && b.kind != Kind::Inline)
                && !b.pseudo.is_some_and(tree::is_marker);
            let mut all = b
                .parent
                .filter(|_| goes_in)
                .and_then(|p| self.decorations.get(&p).cloned())
                .unwrap_or_default();
            if (b.node.is_some() || b.pseudo.is_some())
                && (line.underline || line.overline || line.line_through)
            {
                let font = e.font(&b.style);
                all.push(Arc::new(Decoration::new(id, &b.style, font.metrics())));
            }
            if !all.is_empty() {
                self.decorations.insert(id, all);
            }
        }
        if e.depth > 0 {
            return;
        }
        // The background of `<html>`, or that of `<body>` if it has none.
        let has = |b: &BoxId| {
            let s = &e.get(*b).style;
            s.background_color().a > 0.0 || s.background.layers().next().is_some()
        };
        let html = e.get(BoxId::ROOT).children.first().copied();
        self.canvas = html.filter(has).or_else(|| {
            let body = e.get(html?).children.iter().find(|b| {
                e.get(**b)
                    .node
                    .and_then(|n| e.document.element(n))
                    .is_some_and(|e| e.name == "body")
            });
            body.copied().filter(has)
        });
    }

    fn references(&mut self, e: &flow::Flow, id: BoxId) {
        let effects = &e.style(id).effects;
        self.see_through |= !effects.backdrop_filter.is_empty();
        let name = |u: &Url| u.text.trim().strip_prefix('#').map(str::to_owned);
        let cut = match &effects.clip_path {
            lb_css::style::ClipPath::Url(u) => name(u),
            _ => None,
        };
        let masks = &effects.mask.images;
        let has_mask = masks
            .iter()
            .any(|i| matches!(i, lb_css::style::Image::Url(_)));
        let has_graph = (effects.filter.iter().chain(&effects.backdrop_filter))
            .any(|f| matches!(f, lb_css::style::Filter::Url(_)));
        if cut.is_none() && !has_mask && !has_graph {
            return;
        }
        let Some(n) = self.scene.of_box.get(&id).and_then(|l| l.first()) else {
            return;
        };
        let r = self.scene.items[*n as usize].rect;
        if let Some((p, rule)) = cut.and_then(|c| svg::clip_of_box(e, &c, r.moved(-r.x, -r.y))) {
            self.cuts.insert(id, (Arc::new(p), rule));
        }
        let behind = (effects.backdrop_filter.iter().enumerate()).map(|(n, f)| (n + BEHIND, f));
        let own = effects.filter.iter().enumerate().take(MOST_GRAPHS);
        for (n, f) in own.chain(behind.take(MOST_GRAPHS)) {
            if let lb_css::style::Filter::Url(u) = f
                && let Some(g) =
                    name(u).and_then(|f| svg::filter_of_box(e, &f, r.moved(-r.x, -r.y)))
            {
                self.graphs.insert((id, n), g);
            }
        }
        for (n, i) in masks.iter().enumerate().take(background::MOST_MASKS) {
            if let lb_css::style::Image::Url(u) = i
                && let Some(items) =
                    name(u).and_then(|m| svg::mask_of_box(e, &m, r.moved(-r.x, -r.y)))
            {
                self.masks.insert((id, n), items);
            }
        }
    }

    pub(crate) fn find(
        &self,
        s: &lb_css::ComputedStyle,
        i: &lb_css::style::Image,
    ) -> Option<Picture> {
        let stored = s.text.image_orientation == lb_css::style::ImageOrientation::None;
        match i {
            lb_css::style::Image::Url(u) => (self.stored.get(u).filter(|_| stored))
                .or_else(|| self.urls.get(u))
                .cloned(),
            _ => None,
        }
    }

    /// What the window shows, in *view* coordinates. It does not paint what is outside of it.
    pub fn display_list(&self, scroll: &Scroll) -> DisplayList {
        let mut p = Painter::new(self, scroll, None);
        p.run();
        DisplayList { items: p.out }
    }

    /// The same, with the selection behind its text and the caret.
    pub fn display_list_with(&self, scroll: &Scroll, marks: &Marks) -> DisplayList {
        let mut p = Painter::new(self, scroll, Some(marks));
        p.run();
        if let Some(at) = marks.caret {
            p.caret(at);
        }
        DisplayList { items: p.out }
    }

    /// The `<iframe>` with something to be seen, and the size of the window that their pages have.
    pub fn frames(&self) -> Vec<(NodeId, Size)> {
        let boxes = self.tree.boxes.iter().enumerate();
        let frames = boxes.filter(|(_, b)| b.kind == Kind::Replaced(tree::Replaced::Frame));
        let sizes = frames.filter_map(|(n, b)| {
            let l = self.scene.of_box.get(&BoxId(n as u32))?;
            let r = self.scene.content(&self.scene.items[*l.first()? as usize]);
            let (width, height) = (r.width, r.height);
            (width > 0.0 && height > 0.0).then_some((b.node?, Size { width, height }))
        });
        sizes.collect()
    }

    /// What is seen from now on in an `<iframe>`: the `display_list` of the layout of its page. Nothing is laid out
    /// again, and `after` keeps it. Its points are those of the page less the corner of the content of the `<iframe>`.
    pub fn set_frame(&mut self, node: NodeId, content: Option<Arc<DisplayList>>) {
        match content {
            Some(c) => self.frames.insert(node, c),
            None => self.frames.remove(&node),
        };
    }

    /// Of the whole page: never less than the window.
    pub fn page_size(&self) -> Size {
        self.scene.page
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Metrics {
    /// Border box, in *page* coordinates and without any scroll applied.
    pub border: Rect,
    /// Top, right, bottom and left.
    pub border_widths: [f32; 4],
    /// Inside the borders and without scrollbars.
    pub client: Size,
    /// What there is to scroll, never less than `client`.
    pub scroll: Size,
    /// `offsetParent`.
    pub offset_parent: Option<NodeId>,
}
