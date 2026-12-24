//! Events as the engine makes them. How they travel through the listeners of the page is in `web::event`.
use crate::protocol::Mods;
use lb_dom::NodeId;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Window,
    Document,
    Node(NodeId),
}

#[derive(Clone, Debug, Default)]
pub struct Mouse {
    pub x: f32,
    pub y: f32,
    pub button: i16,
    pub buttons: u16,
    pub clicks: u32,
    pub mods: Mods,
    pub related: Option<NodeId>,
    /// How much it has moved since the last time.
    pub moved: (f32, f32),
}

/// An object of the page.
#[derive(Clone)]
pub struct Held(pub lb_js::Global);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Held")
    }
}

/// What a `DataTransfer` has: each kind of data with its text.
pub type Clip = Rc<RefCell<Vec<(String, String)>>>;

#[derive(Clone, Debug, Default)]
pub enum Detail {
    #[default]
    None,
    Ui,
    Mouse(Mouse),
    /// The same, with what a pointer adds.
    Pointer(Mouse),
    Wheel {
        mouse: Mouse,
        dx: f32,
        dy: f32,
    },
    Key {
        key: String,
        code: String,
        repeat: bool,
        mods: Mods,
    },
    Input {
        data: Option<String>,
        kind: &'static str,
        composing: bool,
        /// What is pasted.
        clip: Option<Clip>,
        /// What it is going to change.
        ranges: Vec<crate::edit::Span>,
    },
    Composition(String),
    Focus {
        related: Option<NodeId>,
    },
    FormData(Held),
    Submit {
        submitter: Option<NodeId>,
    },
    Progress {
        loaded: f64,
        total: f64,
    },
    PopState {
        state: Option<String>,
    },
    HashChange {
        old: String,
        new: String,
    },
    Storage {
        key: Option<String>,
        old: Option<String>,
        new: Option<String>,
        url: String,
    },
    /// Copying, cutting and pasting: what a program reads of it, or puts in it.
    Clipboard(Clip),
    /// Of an animation or a transition.
    Motion {
        name: String,
        seconds: f32,
        pseudo: Option<lb_css::Pseudo>,
    },
    Error {
        message: String,
        file: String,
        line: u32,
        column: u32,
    },
}

#[derive(Clone, Debug)]
pub struct Event {
    pub name: &'static str,
    pub bubbles: bool,
    pub cancelable: bool,
    pub detail: Detail,
}

impl Detail {
    pub fn input(data: Option<String>, kind: &'static str, composing: bool) -> Self {
        Self::Input {
            data,
            kind,
            composing,
            clip: None,
            ranges: vec![],
        }
    }
}

impl Event {
    /// Neither goes up nor can be cancelled: `load`, `error`…
    pub fn plain(name: &'static str) -> Self {
        Self {
            name,
            bubbles: false,
            cancelable: false,
            detail: Detail::None,
        }
    }
    pub fn bubbling(name: &'static str) -> Self {
        Self {
            bubbles: true,
            ..Self::plain(name)
        }
    }
    pub fn cancelable(name: &'static str) -> Self {
        Self {
            cancelable: true,
            ..Self::bubbling(name)
        }
    }
    pub fn with(self, detail: Detail) -> Self {
        Self { detail, ..self }
    }
}
