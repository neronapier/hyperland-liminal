//! What a page's scripts see: the classes of the web, over the objects of `lb-js`.
use crate::{
    input::Pointer,
    popup::Popup,
    wire::Blob,
    world::{Run, World},
};
use lb_dom::NodeId;
use lb_net::{Error, Head};
use std::{
    cell::RefCell,
    collections::HashSet,
    hash::{BuildHasher, RandomState},
    rc::Rc,
    time::{Duration, Instant},
};

pub mod event;

/// A script that does not end is stopped: the page would never answer again.
pub const TIME_LIMIT: Duration = Duration::from_secs(10);

/// What the page keeps apart from its document.
#[derive(Default)]
pub struct Web {
    pub pointer: RefCell<Pointer>,
    pub popup: RefCell<Option<Popup>>,
    /// Scripts made by script with `async = false`.
    pub in_order: RefCell<HashSet<NodeId>>,
}

/// Not for secrets. The keys of the standard library come from the system.
pub fn random() -> u64 {
    RandomState::new().hash_one(0)
}

impl Web {
    pub fn next_timer(&self) -> Option<Instant> {
        None
    }
    pub fn wants_frame(&self) -> bool {
        false
    }
    pub fn image_waits(&self, _key: &str, _ok: bool) {}
}

impl World {
    pub fn start_scripts(self: &Rc<Self>, _state: Option<String>) {}
    pub fn stop_scripts(&self) {
        *self.js.borrow_mut() = None;
    }

    /// Frees the nodes that nobody can reach any more.
    pub fn collect(&self) {
        let mut s = self.state.borrow_mut();
        if !s.doc.wants_collect() {
            return;
        }
        let l = self.loader.borrow();
        let mut held = l.held();
        held.extend(s.held());
        held.extend(self.web.in_order.borrow().iter());
        s.doc.collect(held);
        s.forget_dead();
    }
}

impl Run<'_> {
    pub fn run_url_script(&mut self, _code: &str) {}
    pub fn run_script(&mut self, _code: &str, _name: &str) {}
    pub fn run_module(&mut self, _node: NodeId, _code: &str, _name: &str) {}
    pub fn ticket_arrived(&mut self, _ticket: u64, _result: Result<(Head, Blob), Error>) {}
    pub fn timers(&mut self, _now: Instant) {}
    pub fn frame_callbacks(&mut self) {}
    pub fn media_changed(&mut self) {}
    pub fn set_history_state(&mut self, _state: Option<String>) {}
    pub fn storage_changed(&mut self, _key: &Option<String>, _new: &Option<String>) {}
    /// Something the window tells to one of its own pages.
    pub fn internal(&mut self, _text: &str) {}
}
