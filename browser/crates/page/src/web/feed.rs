//! Answers that arrive in pieces. The main process sends some more only when these have been read.
use super::{Done, event};
use crate::{
    protocol::{Fetch, ToShell},
    state::Purpose,
    world::{Run, World},
};
use lb_js::{Cx, Global, Value};
use lb_net::{Error, Head};
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::{Rc, Weak},
    sync::Arc,
};

pub type Bytes = Arc<Vec<u8>>;
type Wake = Box<dyn FnOnce(&mut Cx, &Rc<World>)>;

/// Read bytes are told in groups: a message for each piece would cost more than the piece.
const GROUP: u64 = 256 << 10;
/// What a page can have waiting without reading it. A copy that is left behind grows with what the other one reads.
const MAX_KEPT: usize = 256 << 20;

/// Why there is no more.
#[derive(Clone)]
pub enum Broken {
    Network,
    /// What the script itself gave when stopping it.
    Reason(Global),
}

impl Broken {
    pub fn value(&self, cx: &mut Cx) -> Value {
        match self {
            Self::Reason(g) => g.get(),
            Self::Network => match cx.type_error("network error") {
                lb_js::Error::Throw(v) => v,
                lb_js::Error::Fatal(_) => Value::UNDEFINED,
            },
        }
    }
}

/// One of those who read an answer. `clone()` makes another, that starts at the same place.
#[derive(Default)]
pub struct Tap {
    id: u64,
    queue: VecDeque<Bytes>,
    read: u64,
    end: Option<Result<(), Broken>>,
    wake: Option<Wake>,
}

pub type SharedTap = Rc<RefCell<Tap>>;

/// An answer that has not finished arriving.
pub struct Feed {
    pub ticket: u64,
    taps: Vec<Weak<RefCell<Tap>>>,
    /// What the main process already knows that has been read.
    told: u64,
}

/// What the answer to a request brings.
pub enum Came {
    Whole(Bytes),
    Flow(SharedTap),
}

impl Came {
    pub fn tap(self) -> SharedTap {
        match self {
            Self::Flow(t) => t,
            Self::Whole(b) => Rc::new(RefCell::new(Tap {
                queue: [b].into(),
                end: Some(Ok(())),
                ..Tap::default()
            })),
        }
    }
}

pub enum Next {
    Data(Bytes),
    End(Result<(), Broken>),
    /// Nothing yet.
    Wait,
}

pub fn next(w: &World, tap: &SharedTap) -> Next {
    let mut t = tap.borrow_mut();
    let Some(data) = t.queue.pop_front() else {
        return t.end.clone().map_or(Next::Wait, Next::End);
    };
    t.read += data.len() as u64;
    if let Some(f) = w.web.feeds.borrow_mut().get_mut(&t.id)
        && t.read >= f.told + GROUP
    {
        let bytes = u32::try_from(t.read - f.told).unwrap_or(u32::MAX);
        f.told = t.read;
        w.state
            .borrow()
            .host
            .send(ToShell::Taken { id: t.id, bytes });
    }
    Next::Data(data)
}

/// Calls once, when there is something new. Whoever waited before is forgotten.
pub fn wait(tap: &SharedTap, f: impl FnOnce(&mut Cx, &Rc<World>) + 'static) {
    tap.borrow_mut().wake = Some(Box::new(f));
}

/// The whole rest of it.
pub fn collect(
    cx: &mut Cx,
    w: &Rc<World>,
    tap: SharedTap,
    mut so_far: Vec<u8>,
    done: impl FnOnce(&mut Cx, &Rc<World>, Result<Bytes, Broken>) + 'static,
) {
    loop {
        match next(w, &tap) {
            Next::Data(d) if so_far.len() + d.len() > lb_net::types::MAX_BODY => {
                stop(w, &tap);
                return done(cx, w, Err(Broken::Network));
            }
            Next::Data(d) => so_far.extend_from_slice(&d),
            Next::End(r) => return done(cx, w, r.map(|()| so_far.into())),
            Next::Wait => {
                let again = tap.clone();
                return wait(&tap, move |cx, w| collect(cx, w, again, so_far, done));
            }
        }
    }
}

/// Another one that reads the same from here on.
pub fn copy(w: &World, tap: &SharedTap) -> SharedTap {
    let t = tap.borrow();
    let new = Rc::new(RefCell::new(Tap {
        id: t.id,
        queue: t.queue.clone(),
        read: t.read,
        end: t.end.clone(),
        wake: None,
    }));
    if let Some(f) = w.web.feeds.borrow_mut().get_mut(&t.id) {
        f.taps.push(Rc::downgrade(&new));
    }
    new
}

/// This one does not want more. If nobody does, it is no longer asked for.
pub fn stop(w: &World, tap: &SharedTap) {
    let id = {
        let mut t = tap.borrow_mut();
        t.queue.clear();
        t.end.get_or_insert(Ok(()));
        t.id
    };
    let mut all = w.web.feeds.borrow_mut();
    if let Some(f) = all.get_mut(&id) {
        f.taps
            .retain(|t| t.upgrade().is_some_and(|t| !Rc::ptr_eq(&t, tap)));
        if f.taps.is_empty() {
            all.remove(&id);
            w.state.borrow().host.send(ToShell::Cancel { id });
        }
    }
}

/// Asks for something that is wanted as it arrives.
pub fn send(
    w: &World,
    f: Fetch,
    done: impl FnOnce(&mut Cx, &Rc<World>, Result<(Head, Came), Error>) + 'static,
) -> Option<u64> {
    let ticket = w.web.next_ticket();
    let id = (w.state.borrow_mut()).fetch_flow(f, Purpose::Script2 { ticket })?;
    let done: Done = Box::new(done);
    w.web.tickets.borrow_mut().insert(ticket, (id, done));
    Some(ticket)
}

/// The script no longer wants it, and says why. `false`: it had already finished.
pub fn abort(cx: &mut Cx, w: &Rc<World>, ticket: u64, why: Value) -> bool {
    let found = {
        let mut all = w.web.feeds.borrow_mut();
        let id = all.iter().find(|f| f.1.ticket == ticket).map(|f| *f.0);
        id.and_then(|id| Some((id, all.remove(&id)?)))
    };
    let Some((id, f)) = found else { return false };
    w.state.borrow().host.send(ToShell::Cancel { id });
    let why = Broken::Reason(cx.global_handle(why));
    finish(cx, w, f, Err(why), true);
    true
}

fn finish(cx: &mut Cx, w: &Rc<World>, f: Feed, end: Result<(), Broken>, now: bool) {
    for t in f.taps.iter().filter_map(Weak::upgrade) {
        let wake = {
            let mut t = t.borrow_mut();
            if now {
                t.queue.clear();
            }
            t.end.get_or_insert_with(|| end.clone());
            t.wake.take()
        };
        if let Some(wake) = wake {
            wake(cx, w);
        }
    }
}

/// Answers that no script keeps any more are not waited for: their server would be there with nobody to read it.
pub fn sweep(w: &World) {
    let mut all = w.web.feeds.borrow_mut();
    all.retain(|id, f| {
        f.taps.retain(|t| t.strong_count() > 0);
        if f.taps.is_empty() {
            w.state.borrow().host.send(ToShell::Cancel { id: *id });
        }
        !f.taps.is_empty()
    });
}

/// The document is going away: what waits keeps values of the engine alive.
pub fn forget(w: &super::Web) {
    let all = std::mem::take(&mut *w.feeds.borrow_mut());
    for t in all.values().flat_map(|f| &f.taps) {
        let wake = t.upgrade().and_then(|t| t.borrow_mut().wake.take());
        drop(wake);
    }
}

impl Run<'_> {
    pub fn head_arrived(&mut self, id: u64, head: Head) {
        let purpose = self.w.state.borrow_mut().pending.remove(&id);
        let Some(Purpose::Script2 { ticket }) = purpose else {
            return;
        };
        let Some(cx) = &mut self.cx else { return };
        let Some((_, f)) = self.w.web.tickets.borrow_mut().remove(&ticket) else {
            return;
        };
        let tap = Rc::new(RefCell::new(Tap {
            id,
            ..Tap::default()
        }));
        let feed = Feed {
            ticket,
            taps: vec![Rc::downgrade(&tap)],
            told: 0,
        };
        self.w.web.feeds.borrow_mut().insert(id, feed);
        f(cx, &self.w, Ok((head, Came::Flow(tap))));
        event::settle(cx, &self.w);
    }

    pub fn piece_arrived(&mut self, id: u64, data: Bytes) {
        let Some(cx) = &mut self.cx else { return };
        let kept: usize = (self.w.web.feeds.borrow().values())
            .flat_map(|f| f.taps.iter().filter_map(Weak::upgrade))
            .map(|t| t.borrow().queue.iter().map(|b| b.len()).sum::<usize>())
            .sum();
        if kept > MAX_KEPT {
            self.w.state.borrow().host.send(ToShell::Cancel { id });
            return self.end_arrived(id, Some(Error::TooBig));
        }
        let taps: Vec<_> = match self.w.web.feeds.borrow().get(&id) {
            Some(f) => f.taps.iter().filter_map(Weak::upgrade).collect(),
            None => return,
        };
        for t in taps {
            let wake = {
                let mut t = t.borrow_mut();
                t.queue.push_back(data.clone());
                t.wake.take()
            };
            if let Some(wake) = wake {
                wake(cx, &self.w);
            }
        }
        event::settle(cx, &self.w);
    }

    pub fn end_arrived(&mut self, id: u64, error: Option<Error>) {
        let Some(f) = self.w.web.feeds.borrow_mut().remove(&id) else {
            return;
        };
        let Some(cx) = &mut self.cx else { return };
        if let Some(e) = &error {
            (self.w.state.borrow()).console(3, &format!("Una respuesta se cortó: {e:?}"));
        }
        let end = error.map_or(Ok(()), |_| Err(Broken::Network));
        finish(cx, &self.w, f, end, false);
        event::settle(cx, &self.w);
    }
}
