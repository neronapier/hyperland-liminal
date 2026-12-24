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
use std::{collections::HashMap, sync::Arc};

mod svg;
pub use svg::svg_picture;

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

/// The boxes of a page. It keeps nothing of `Input`, and can be sent to another thread.
#[derive(Default)]
pub struct Layout {}

impl Layout {
    pub fn new(input: &Input) -> Self {
        let _ = input;
        Self::default()
    }

    /// What the window shows, in *view* coordinates. It does not paint what is outside of it.
    pub fn display_list(&self, scroll: &Scroll) -> DisplayList {
        let _ = scroll;
        DisplayList::default()
    }

    /// The same, with the selection behind its text and the caret.
    pub fn display_list_with(&self, scroll: &Scroll, marks: &Marks) -> DisplayList {
        let _ = marks;
        self.display_list(scroll)
    }

    /// At a *view* point (`elementFromPoint`).
    pub fn hit(&self, scroll: &Scroll, at: Point) -> Option<Hit> {
        let _ = (scroll, at);
        None
    }

    /// `getClientRects`, in *view* coordinates: one for each line in what is inline.
    pub fn rects(&self, scroll: &Scroll, node: NodeId) -> Vec<Rect> {
        let _ = (scroll, node);
        vec![]
    }

    /// `getBoundingClientRect`. `None` if it has no box.
    pub fn bounding_rect(&self, scroll: &Scroll, node: NodeId) -> Option<Rect> {
        let _ = (scroll, node);
        None
    }

    /// Of the whole page: never less than the window.
    pub fn page_size(&self) -> Size {
        Size::default()
    }

    /// Sizes for `offsetWidth`, `clientWidth`, `scrollWidth`… without transformations.
    pub fn metrics(&self, node: NodeId) -> Option<Metrics> {
        let _ = node;
        None
    }

    /// The closest one to a *view* point that can be scrolled in that direction, from the inside out. `None`: the page.
    pub fn scrollable_at(&self, scroll: &Scroll, at: Point, dx: f32, dy: f32) -> Option<NodeId> {
        let _ = (scroll, at, dx, dy);
        None
    }

    /// Where the caret goes when pressing at a *view* point: the closest place with text.
    pub fn position_at(&self, scroll: &Scroll, at: Point) -> Option<TextPosition> {
        let _ = (scroll, at);
        None
    }

    /// The caret, in *view* coordinates, with a width of 1.
    pub fn caret(&self, scroll: &Scroll, at: TextPosition) -> Option<Rect> {
        let _ = (scroll, at);
        None
    }

    /// What to highlight between two positions, in any order, in *view* coordinates.
    pub fn selection(&self, scroll: &Scroll, a: TextPosition, b: TextPosition) -> Vec<Rect> {
        let _ = (scroll, a, b);
        vec![]
    }

    /// The text between two positions as it is copied: with its line breaks and without collapsed spaces.
    pub fn selected_text(&self, a: TextPosition, b: TextPosition) -> String {
        let _ = (a, b);
        String::new()
    }

    /// Where the caret goes with the arrows and with Home and End. Left and right do not depend on lines.
    pub fn move_caret(&self, from: TextPosition, to: Move) -> Option<TextPosition> {
        let _ = (from, to);
        None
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
