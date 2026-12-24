//! From a document and its sheets to the style of each element.
use crate::sheet::Stylesheet;
use crate::style::{Atom, ComputedStyle, Font, Image};
use crate::values::Url;
use lb_dom::{Document, NodeId};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What the styles depend on that is not in the page.
#[derive(Clone)]
pub struct Environment {
    /// Of the window, in CSS pixels, with the scrollbars.
    pub width: f32,
    pub height: f32,
    /// Pixels of the screen in one of CSS.
    pub scale: f32,
    pub dark: bool,
    pub reduced_motion: bool,
    pub more_contrast: bool,
    /// There is a mouse; if not, a finger.
    pub mouse: bool,
    pub print: bool,
    /// The one the user has chosen for `medium`, and for `monospace` alone.
    pub font_size: f32,
    pub monospace_size: f32,
    pub metrics: Arc<dyn FontMetrics>,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
            scale: 1.0,
            dark: false,
            reduced_motion: false,
            more_contrast: false,
            mouse: true,
            print: false,
            font_size: 16.0,
            monospace_size: 13.0,
            metrics: Arc::new(GuessedMetrics),
        }
    }
}

/// Of the first available font, for `ex`, `ch`, `cap`, `ic` and `lh`. In pixels, at the size of `font`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Measures {
    pub x_height: f32,
    pub cap_height: f32,
    /// Width of `0`.
    pub zero: f32,
    /// Width of `水`.
    pub ideograph: f32,
    /// `line-height: normal`.
    pub line_height: f32,
}

/// Whoever has the fonts implements it.
pub trait FontMetrics: Send + Sync {
    fn measure(&self, font: &Font) -> Measures;
}

/// The values the specification gives for when nothing is known.
pub struct GuessedMetrics;

impl FontMetrics for GuessedMetrics {
    fn measure(&self, font: &Font) -> Measures {
        Measures {
            x_height: font.size * 0.5,
            cap_height: font.size * 0.7,
            zero: font.size * 0.5,
            ideograph: font.size,
            line_height: font.size * 1.2,
        }
    }
}

/// What happens to the elements that is not in their attributes.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct State {
    /// The innermost one: its ancestors have it too.
    pub hover: Option<NodeId>,
    pub active: Option<NodeId>,
    pub focus: Option<NodeId>,
    /// The focus has to be seen: it came from the keyboard, or it is a text field.
    pub focus_visible: bool,
    /// The one the fragment of the address points to.
    pub target: Option<NodeId>,
    /// Links that have been visited. They only change colors, and only when painting.
    pub visited: HashSet<NodeId>,
    /// If a box or a radio is checked, or an option selected, when it is no longer what its attribute says.
    pub checked: HashMap<NodeId, bool>,
    pub indeterminate: HashSet<NodeId>,
    /// Fields whose content is not what its attribute (or its text) says: `true` if they are empty.
    pub empty_field: HashMap<NodeId, bool>,
    pub invalid: HashSet<NodeId>,
    /// Those the user has already touched, for `:user-invalid`.
    pub user_touched: HashSet<NodeId>,
    pub fullscreen: HashSet<NodeId>,
    /// Dialogs opened with `showModal()`.
    pub modal: HashSet<NodeId>,
    pub popover_open: HashSet<NodeId>,
    /// Custom elements without their class yet.
    pub undefined: HashSet<NodeId>,
}

crate::keywords::keywords! {
    Pseudo {
        Before = "before", After = "after", Marker = "marker", FirstLine = "first-line", FirstLetter = "first-letter",
        Selection = "selection", Placeholder = "placeholder", Backdrop = "backdrop",
        FileSelectorButton = "file-selector-button", DetailsContent = "details-content",
        // As Chromium calls the pieces of its controls: many pages style them.
        ScrollBar = "-webkit-scrollbar", ScrollBarThumb = "-webkit-scrollbar-thumb",
        ScrollBarTrack = "-webkit-scrollbar-track", SearchCancel = "-webkit-search-cancel-button",
        SliderThumb = "-webkit-slider-thumb" | "-moz-range-thumb",
        SliderTrack = "-webkit-slider-runnable-track" | "-moz-range-track",
        InnerSpin = "-webkit-inner-spin-button", OuterSpin = "-webkit-outer-spin-button",
        ProgressBar = "-webkit-progress-bar", ProgressValue = "-webkit-progress-value" | "-moz-progress-bar",
    }
}

/// How much has to be done again because of a change of style.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Damage {
    /// Colors and the like: the boxes stay where they are.
    Paint,
    /// The same boxes, in another place or with another size.
    Layout,
    /// Other boxes: `display`, `content`…
    Boxes,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Changes {
    /// Elements whose style, or the one of some pseudo-element of theirs, is another. In document order.
    pub elements: Vec<(NodeId, Damage)>,
    /// Elements whose style was computed again, changed or not.
    pub computed: usize,
}

/// What a `::before`, `::after` or `::marker` draws, with the counters and quotes already as text.
#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    Text(Atom),
    Image(Image),
}

/// The styles of a document. Elements out of the document, or that hang from something with `display: none`, may not
/// have one.
#[derive(Default)]
pub struct Styles {
    /// By place in the document; places are used again, so each one with its whole id.
    pub(crate) elements: Vec<Option<(NodeId, Arc<ComputedStyle>)>>,
    pub(crate) pseudos: HashMap<(NodeId, Pseudo), Arc<ComputedStyle>>,
    pub(crate) generated: HashMap<(NodeId, Pseudo), Vec<Piece>>,
}

impl Styles {
    pub fn get(&self, element: NodeId) -> Option<&Arc<ComputedStyle>> {
        self.elements.get(element.index())?.as_ref().filter(|e| e.0 == element).map(|e| &e.1)
    }
    /// `None` if it generates nothing: there is no rule for it, or its `content` or `display` is `none`. A list item
    /// always has a `Marker`.
    pub fn pseudo(&self, element: NodeId, pseudo: Pseudo) -> Option<&Arc<ComputedStyle>> {
        self.pseudos.get(&(element, pseudo))
    }
    /// Of `Before`, `After` and `Marker`.
    pub fn generated(&self, element: NodeId, pseudo: Pseudo) -> &[Piece] {
        self.generated
            .get(&(element, pseudo))
            .map_or(&[], Vec::as_slice)
    }
}

impl Styles {
    /// The addresses of the images that the styles ask for, with who asks. The same one can come many times.
    pub fn images(&self) -> Vec<(NodeId, Option<Pseudo>, Url)> {
        let mut out = vec![];
        // Elements that share a style ask for the same.
        let mut add = |id: NodeId, pseudo: Option<Pseudo>, s: &ComputedStyle| {
            s.visit_images(&mut |u| out.push((id, pseudo, u.clone())));
        };
        for (id, s) in self.all() {
            add(id, None, s);
        }
        for ((id, p), s) in &self.pseudos {
            add(*id, Some(*p), s);
        }
        out
    }

    /// The elements that have a style.
    pub fn all(&self) -> impl Iterator<Item = (NodeId, &Arc<ComputedStyle>)> {
        self.elements.iter().flatten().map(|(id, s)| (*id, s))
    }
}

/// Computes the styles of a document and keeps them up to date.
pub struct Engine {
    pub(crate) environment: Environment,
    pub(crate) sheets: Vec<Arc<Stylesheet>>,
    pub(crate) styles: Styles,
}

impl Engine {
    pub fn new(environment: Environment) -> Self {
        Self {
            environment,
            sheets: vec![],
            styles: Styles::default(),
        }
    }

    pub fn environment(&self) -> &Environment {
        &self.environment
    }
    pub fn set_environment(&mut self, environment: Environment) {
        self.environment = environment;
    }

    /// Those of the page, in order. The one of the browser is already there.
    pub fn set_sheets(&mut self, sheets: Vec<Arc<Stylesheet>>) {
        self.sheets = sheets;
    }

    /// Brings the styles up to date with the document, the sheets and the state. It finds out by itself what has
    /// changed since the last time, and computes only what that can affect.
    pub fn update(&mut self, document: &Document, _state: &State) -> Changes {
        // Provisional: enough to try the layout.
        let mut changes = Changes::default();
        self.styles.elements.clear();
        for id in document.subtree(document.root()) {
            let Some(e) = document.element(id) else {
                continue;
            };
            let parent = document
                .parent(id)
                .and_then(|p| self.styles.get(p).cloned());
            let style = Arc::new(provisional(&e.name, parent.as_deref()));
            if self.styles.elements.len() <= id.index() {
                self.styles.elements.resize(id.index() + 1, None);
            }
            self.styles.elements[id.index()] = Some((id, style));
            changes.elements.push((id, Damage::Boxes));
        }
        changes.computed = changes.elements.len();
        changes
    }

    pub fn styles(&self) -> &Styles {
        &self.styles
    }
}

fn provisional(tag: &str, parent: Option<&ComputedStyle>) -> ComputedStyle {
    use crate::style::{Display, LengthOrAuto};
    use crate::values::Length;
    let display = match tag {
        "head" | "script" | "style" | "title" | "meta" | "link" | "template" => Display::None,
        "span" | "a" | "b" | "i" | "em" | "strong" | "code" | "img" | "br" | "small" | "label" => {
            Display::Inline
        }
        _ => Display::Block,
    };
    let mut s = parent
        .unwrap_or(ComputedStyle::initial())
        .anonymous(display);
    if matches!(tag, "b" | "strong" | "h1" | "h2" | "h3") {
        Arc::make_mut(&mut s.font).weight = 700.0;
    }
    if matches!(tag, "h1" | "p" | "body") {
        if tag == "h1" {
            Arc::make_mut(&mut s.font).size *= 2.0;
        }
        let space = if tag == "body" { 8.0 } else { s.font.size };
        let l = Arc::make_mut(&mut s.layout);
        l.margin.top = LengthOrAuto::Length(Length::px(space));
        l.margin.bottom = l.margin.top.clone();
    }
    s
}
