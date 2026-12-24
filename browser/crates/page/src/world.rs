//! What holds a page together: its state, its scripts, and the way to run something that needs both.
use crate::{
    events::{Event, Target},
    state::State,
    web,
};
use lb_dom::NodeId;
use lb_js::{Cx, Engine, RealmId};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

/// After pressing something, how long a page can do what it could not do by itself, such as opening a tab.
const ACTIVE: Duration = Duration::from_secs(5);

pub struct World {
    pub state: RefCell<State>,
    pub js: RefCell<Option<(Engine, RealmId)>>,
    pub web: web::Web,
    pub loader: RefCell<crate::load::Loader>,
    pub activated: Cell<Option<Instant>>,
    pub frames: crate::frames::Frames,
    pub workers: web::worker::Workers,
    /// It is in a sandbox that does not let it take the whole window somewhere else.
    pub boxed: Cell<bool>,
    /// If it is inside another: which one, and the element it is in.
    pub up: Option<(Weak<World>, NodeId)>,
    /// The same, if the one around is in another process.
    pub within: RefCell<Option<crate::protocol::Within>>,
}

/// Something that is being done to a page. `cx` is there if it has scripts, that will find out.
pub struct Run<'a> {
    pub w: Rc<World>,
    pub cx: Option<&'a mut Cx>,
}

impl World {
    pub fn new(state: State) -> Rc<Self> {
        Self::with(state, None)
    }
    pub fn inside(state: State, up: Weak<World>, node: NodeId) -> Rc<Self> {
        Self::with(state, Some((up, node)))
    }
    fn with(state: State, up: Option<(Weak<World>, NodeId)>) -> Rc<Self> {
        Rc::new(Self {
            up,
            within: RefCell::default(),
            frames: Default::default(),
            workers: Default::default(),
            boxed: Cell::default(),
            state: RefCell::new(state),
            js: RefCell::new(None),
            web: web::Web::default(),
            loader: RefCell::default(),
            activated: Cell::new(None),
        })
    }

    pub fn user_active(&self) -> bool {
        self.activated.get().is_some_and(|t| t.elapsed() < ACTIVE)
    }

    pub fn run<R>(self: &Rc<Self>, f: impl FnOnce(&mut Run) -> R) -> R {
        let mut js = self.js.borrow_mut();
        let w = self.clone();
        let r = match &mut *js {
            Some((engine, realm)) => {
                engine.set_time_limit(Some(web::TIME_LIMIT));
                engine.enter(*realm, |cx| {
                    let r = f(&mut Run {
                        w: w.clone(),
                        cx: Some(cx),
                    });
                    web::event::settle(cx, &w);
                    web::tell_rejected(cx, &w);
                    r
                })
            }
            None => f(&mut Run { w, cx: None }),
        };
        drop(js);
        if self.web.spent.replace(false) {
            self.stop_scripts();
        }
        r
    }
}

impl Run<'_> {
    /// `false` if some listener has cancelled it.
    pub fn fire(&mut self, target: Target, event: Event) -> bool {
        match &mut self.cx {
            Some(cx) => web::event::fire(&self.w, cx, target, &event),
            None => true,
        }
    }
}
