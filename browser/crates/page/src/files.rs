//! `<input type="file">`: what the person chooses for it. The dialog and the disk are of the main process.
use crate::{
    events::{Event, Target},
    protocol::{PickedFile, ToShell},
    state::{State, attribute, has_attribute, next_number},
    world::Run,
};
use lb_dom::NodeId;
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub struct Files {
    /// The dialog that is open, and for which element.
    asked: RefCell<Option<(u64, NodeId)>>,
}

impl Files {
    pub fn waits_for(&self, id: u64) -> bool {
        self.asked.borrow().is_some_and(|a| a.0 == id)
    }
}

/// The files of a field, and which choice they are: another number each time.
pub type Chosen = (u64, Rc<Vec<PickedFile>>);

impl State {
    pub fn files_of(&self, n: NodeId) -> Chosen {
        self.shown.files.get(&n).cloned().unwrap_or_default()
    }

    /// Empty: none, as when the form is reset or a script writes `value = ""`.
    pub fn set_files(&mut self, n: NodeId, files: Vec<PickedFile>) {
        if files.is_empty() {
            self.shown.files.remove(&n);
        } else {
            self.shown.files.insert(n, (next_number(), files.into()));
        }
        self.stale_style = true;
        self.stale_layout = true;
    }
}

impl Run<'_> {
    /// Opens the dialog for an element. The main process checks again that the person has touched the page.
    pub fn ask_files(&mut self, n: NodeId) {
        if !self.w.user_active() || self.w.web.files.asked.borrow().is_some() {
            return;
        }
        let id = next_number();
        *self.w.web.files.asked.borrow_mut() = Some((id, n));
        let s = self.w.state.borrow();
        s.host.send(ToShell::PickFiles {
            id,
            document: s.id,
            accept: attribute(&s.doc, n, "accept").unwrap_or_default().into(),
            several: has_attribute(&s.doc, n, "multiple"),
        });
    }

    pub(crate) fn files_arrived(&mut self, id: u64, files: Vec<PickedFile>) {
        let Some((_, n)) = self.w.web.files.asked.borrow_mut().take_if(|a| a.0 == id) else {
            return;
        };
        if files.is_empty() {
            self.fire(Target::Node(n), Event::bubbling("cancel"));
            return;
        }
        self.w.state.borrow_mut().set_files(n, files);
        self.fire(Target::Node(n), Event::bubbling("input"));
        self.fire(Target::Node(n), Event::bubbling("change"));
    }
}
