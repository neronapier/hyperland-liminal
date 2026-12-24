//! `<iframe>`: a page inside another, with its own document and its own scripts, that is drawn in the hole its element
//! leaves. The two never touch each other: they only send texts (`postMessage`).
//!
//! Those of the same site share the process. That of another one is in its own: here there is only its picture, and what
//! is done in it is sent there through the main process, that is who decides (see `SEGURIDAD.md`).
use crate::{
    draw::contains,
    events::{Event, Target},
    load::Phase,
    protocol::{
        Answer, Edit, Fetch, FromFrame, Hole, Host, Input, PARENT, Question, TOP, ToFrame, ToPage,
        ToShell, View, Zone,
    },
    state::{Purpose, State, attribute, next_number, tag},
    wire::Blob,
    world::{Run, World},
};
use lb_dom::NodeId;
use lb_gfx::{Point, Rect};
use lb_net::{Destination, Head, Headers, Url};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
    sync::Arc,
};

/// One inside another.
const MAX_DEPTH: usize = 4;
/// In one document.
const MAX_FRAMES: usize = 40;
/// How far from what is seen those with `loading=lazy` start to load.
const NEAR: f32 = 1200.0;

#[derive(Default)]
pub struct Frames {
    all: RefCell<HashMap<NodeId, Frame>>,
    /// The version of the document in which they were looked for.
    seen: Cell<Option<u64>>,
    /// Lazy ones that nobody has come close to yet.
    lazy: Cell<bool>,
    /// Those that want to go somewhere else.
    wanted: RefCell<Vec<(NodeId, Fetch)>>,
    /// The one in which a button was pressed: until it is released, everything is for it.
    held: Cell<Option<NodeId>>,
    over: Cell<Option<NodeId>>,
}

#[derive(Default)]
struct Frame {
    /// What its attributes say, to know when they change.
    key: String,
    child: Option<Rc<World>>,
    /// Its page is in another process.
    away: Option<Away>,
    told: bool,
}

/// What is known of a page of another process.
#[derive(Default)]
struct Away {
    number: u64,
    hole: Hole,
    loaded: bool,
    /// What it has drawn.
    picture: Option<Arc<lb_gfx::Image>>,
    /// It has not been put in its place yet.
    fresh: bool,
}

/// What an element has inside.
#[derive(Clone)]
enum Inner {
    Here(Rc<World>),
    Away(u64),
}

impl World {
    fn order(&self, frame: u64, order: ToFrame) {
        let host = self.state.borrow().host.clone();
        host.send(ToShell::Order { frame, order });
    }

    /// It is not there any more.
    fn end_frame(&self, f: Frame) {
        if let Some(c) = f.child {
            c.leave();
        }
        if let Some(a) = f.away {
            self.web.windows.drop(a.number);
            self.order(a.number, ToFrame::Leave);
        }
    }

    fn inner(&self, n: NodeId) -> Option<Inner> {
        let all = self.frames.all.borrow();
        let f = all.get(&n)?;
        match (&f.child, &f.away) {
            (Some(c), _) => Some(Inner::Here(c.clone())),
            (None, a) => a.as_ref().map(|a| Inner::Away(a.number)),
        }
    }

    /// The number of the frame of another process that is in an element.
    pub fn away(&self, n: NodeId) -> Option<u64> {
        self.frames
            .all
            .borrow()
            .get(&n)?
            .away
            .as_ref()
            .map(|a| a.number)
    }

    fn find_away(&self, frame: u64) -> Option<NodeId> {
        let all = self.frames.all.borrow();
        let is = |f: &Frame| f.away.as_ref().is_some_and(|a| a.number == frame);
        all.iter().find(|(_, f)| is(f)).map(|(n, _)| *n)
    }

    fn give(&self, to: &Inner, input: Input) {
        match to {
            Inner::Here(c) => c.run(|r| r.input(input)),
            Inner::Away(n) => self.order(*n, ToFrame::Input { input }),
        }
    }

    /// A wheel there would move something of this page.
    fn takes_wheel(&self, input: &Input) -> bool {
        let Input::Wheel { x, y, dx, dy, .. } = input else {
            return true;
        };
        let mut s = self.state.borrow_mut();
        s.relayout();
        let zoom = s.view.zoom;
        let at = Point {
            x: x / zoom,
            y: y / zoom,
        };
        let (now, max) = (s.scroll_of(None), s.max_scroll_of(None));
        let page = !s.page_is_locked()
            && (*dy > 0.0 && now.y < max.y
                || *dy < 0.0 && now.y > 0.0
                || *dx > 0.0 && now.x < max.x
                || *dx < 0.0 && now.x > 0.0);
        page || s.layout.scrollable_at(&s.scroll, at, *dx, *dy).is_some()
            || !s.layout.frames().is_empty()
    }

    /// What was asked for a frame is in another process: this says how it is there.
    pub fn frame_elsewhere(&self, id: u64, frame: u64) {
        let purpose = self.state.borrow_mut().pending.remove(&id);
        let place = match purpose {
            Some(Purpose::Frame { node, key }) => {
                let known = |f: &Frame| f.key == key;
                (self.frames.all.borrow().get(&node).is_some_and(known)).then_some(node)
            }
            _ => None,
        };
        let Some(n) = place else {
            return self.order(frame, ToFrame::Leave);
        };
        let hole = {
            let s = self.state.borrow();
            let sandbox = attribute(&s.doc, n, "sandbox").map(str::to_ascii_lowercase);
            let hole = hole_of(&s, n, place_size(&s, n).unwrap_or((300.0, 150.0)));
            s.host.send(ToShell::Settle {
                frame,
                document: s.id,
                scripts: s.scripting,
                sandbox: match (self.boxed.get(), sandbox) {
                    // What this one cannot do, neither can those inside.
                    (true, None) => Some(EVERYTHING_BUT_TOP.into()),
                    (true, Some(b)) => Some(b.replace("allow-top-navigation", "")),
                    (false, b) => b,
                },
                hole,
            });
            hole
        };
        let new = Away {
            number: frame,
            hole,
            ..Away::default()
        };
        let old = {
            let mut all = self.frames.all.borrow_mut();
            let Some(f) = all.get_mut(&n) else { return };
            f.told = false;
            Frame {
                child: f.child.take(),
                away: f.away.replace(new),
                ..Frame::default()
            }
        };
        self.end_frame(old);
        self.state.borrow_mut().layout.set_frame(n, None);
    }

    /// What it has drawn since the last time.
    fn picture_arrived(&self, n: NodeId, size: (u32, u32), damage: &[Zone], from: &[u8]) {
        let mut all = self.frames.all.borrow_mut();
        let Some(a) = all.get_mut(&n).and_then(|f| f.away.as_mut()) else {
            return;
        };
        let (w, h) = (size.0 as usize, size.1 as usize);
        let Some(need) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
            return;
        };
        let same = |i: &Arc<lb_gfx::Image>| (i.width, i.height) == size;
        let picture = match &mut a.picture {
            Some(i) if same(i) => i,
            other => other.insert(Arc::new(lb_gfx::Image {
                width: size.0,
                height: size.1,
                pixels: vec![0; need],
            })),
        };
        let pixels = &mut Arc::make_mut(picture).pixels;
        let mut rest = from;
        for &(x, (y, (dw, dh))) in damage {
            let [x, y, dw, dh] = [x, y, dw, dh].map(|v| usize::try_from(v).unwrap_or(usize::MAX));
            if x.saturating_add(dw) > w || y.saturating_add(dh) > h {
                return;
            }
            for row in y..y + dh {
                let Some((line, more)) = rest.split_at_checked(dw * 4) else {
                    return;
                };
                rest = more;
                let at = (row * w + x) * 4;
                pixels[at..at + dw * 4].copy_from_slice(line);
            }
        }
        a.fresh = true;
        self.state.borrow_mut().stale_paint = true;
    }

    /// Puts what a page of another process shows in its place, and tells it if the place has changed.
    fn draw_away(&self, n: NodeId, size: (f32, f32)) {
        let hole = hole_of(&self.state.borrow(), n, size);
        let mut all = self.frames.all.borrow_mut();
        let Some(a) = all.get_mut(&n).and_then(|f| f.away.as_mut()) else {
            return;
        };
        let number = a.number;
        let changed = a.hole != hole;
        a.hole = hole;
        let fresh = std::mem::take(&mut a.fresh);
        if fresh && let Some(image) = a.picture.clone() {
            let (width, height) = (image.width as f32, image.height as f32);
            let mut s = self.state.borrow_mut();
            let dots = s.view.scale * s.view.zoom;
            let whole = |k: f32| Rect::new(0.0, 0.0, width / k, height / k);
            let item = lb_gfx::Item::Image {
                rect: whole(dots),
                source: whole(1.0),
                image,
                sampling: lb_gfx::Sampling::Smooth,
            };
            let list = lb_gfx::DisplayList { items: vec![item] };
            s.layout.set_frame(n, Some(Arc::new(list)));
            s.stale_paint = true;
        }
        drop(all);
        if changed {
            self.order(number, ToFrame::Hole { hole });
        }
        if fresh {
            self.order(number, ToFrame::Shown);
        }
    }
}

/// Of `sandbox`, for one that is inside another that has it.
const EVERYTHING_BUT_TOP: &str = "allow-scripts allow-same-origin allow-forms allow-popups allow-modals allow-downloads allow-pointer-lock allow-presentation allow-popups-to-escape-sandbox";

fn place_size(s: &State, n: NodeId) -> Option<(f32, f32)> {
    let all = s.layout.frames();
    all.iter()
        .find(|f| f.0 == n)
        .map(|f| (f.1.width, f.1.height))
}

fn hole_of(s: &State, n: NodeId, size: (f32, f32)) -> Hole {
    let v = child_view(s, size, s.style_state.focus == Some(n));
    Hole {
        width: v.width,
        height: v.height,
        visible: v.visible,
        focused: v.focused,
    }
}

/// What a page inside another may say outside.
struct Inside {
    up: Rc<dyn Host>,
    parent: Weak<World>,
    node: NodeId,
}

impl Host for Inside {
    fn send(&self, message: ToShell) {
        match message {
            ToShell::Fetch { .. }
            | ToShell::Flow { .. }
            | ToShell::Taken { .. }
            | ToShell::Socket { .. }
            | ToShell::Say { .. }
            | ToShell::Hang { .. }
            | ToShell::Data { .. }
            | ToShell::Post { .. }
            | ToShell::Steer { .. }
            | ToShell::Raise { .. }
            | ToShell::Shut { .. }
            | ToShell::Cancel { .. }
            | ToShell::PickFiles { .. }
            | ToShell::Policy { .. }
            | ToShell::Referrer { .. }
            | ToShell::SetCookie { .. }
            | ToShell::Store { .. }
            | ToShell::Apart { .. }
            | ToShell::Settle { .. }
            | ToShell::Order { .. }
            | ToShell::Send { .. }
            | ToShell::Gone { .. }
            | ToShell::Console { .. }
            | ToShell::Clipboard { .. }
            | ToShell::Paste
            | ToShell::Cursor { .. }
            | ToShell::Hover { .. }
            | ToShell::Navigate {
                new_tab: true,
                user: true,
                ..
            } => self.up.send(message),
            ToShell::Navigate {
                document,
                url,
                method,
                body,
                kind,
                new_tab: false,
                ..
            } => {
                let Some(p) = self.parent.upgrade() else {
                    return;
                };
                let mut headers = Headers::default();
                if !kind.is_empty() {
                    headers.set("content-type", kind);
                }
                let f = Fetch {
                    method,
                    body,
                    headers,
                    by: Some(document),
                    ..p.state.borrow().request(url, Destination::Frame, None)
                };
                p.frames.wanted.borrow_mut().push((self.node, f));
            }
            // Neither the title nor the history nor the menu of the window are its business.
            _ => {}
        }
    }

    fn ask(&self, question: Question) -> Answer {
        match question {
            Question::Cookies { .. }
            | Question::Storage { .. }
            | Question::Fetch { .. }
            | Question::OpenWindow { .. }
            | Question::Where { .. } => self.up.ask(question),
            Question::Confirm { .. } => Answer::Yes { yes: false },
            _ => Answer::Text { text: None },
        }
    }
}

/// What stands between the main process and a worker.
pub fn inside(parent: &Rc<World>, s: &State) -> Rc<dyn Host> {
    Rc::new(Inside {
        up: s.host.clone(),
        parent: Rc::downgrade(parent),
        node: s.doc.root(),
    })
}

impl World {
    /// This one and all of those inside, the innermost ones first.
    pub fn family(self: &Rc<Self>) -> Vec<Rc<World>> {
        let mut out: Vec<Rc<World>> = vec![];
        let mut todo = vec![self.clone()];
        while let Some(w) = todo.pop() {
            todo.extend(
                w.frames
                    .all
                    .borrow()
                    .values()
                    .filter_map(|f| f.child.clone()),
            );
            todo.extend(w.workers.worlds());
            out.push(w);
        }
        out.reverse();
        out
    }

    pub fn frame(&self, n: NodeId) -> Option<Rc<World>> {
        self.frames.all.borrow().get(&n)?.child.clone()
    }

    pub fn frame_count(&self) -> usize {
        self.frames.all.borrow().len()
    }

    /// Whether some of them is still loading.
    pub fn frames_loading(&self) -> bool {
        let all = self.frames.all.borrow();
        all.values().any(|f| {
            let here = f.child.as_ref();
            here.is_some_and(|c| c.loader.borrow().phase != Phase::Complete)
                || f.away.as_ref().is_some_and(|a| !a.loaded)
        })
    }

    fn depth(&self) -> usize {
        let away = |w: &Self| {
            w.within
                .borrow()
                .as_ref()
                .map_or(0, |w| usize::from(w.depth))
        };
        let mut n = away(self);
        let mut up = self.outer();
        while let Some(w) = up {
            n += 1 + away(&w);
            up = w.outer();
        }
        n
    }

    /// The outermost of this process.
    pub fn outermost(self: &Rc<Self>) -> Rc<Self> {
        let mut top = self.clone();
        while let Some(x) = top.outer() {
            top = x;
        }
        top
    }

    /// The one this is inside of.
    pub fn outer(&self) -> Option<Rc<World>> {
        self.up.as_ref()?.0.upgrade()
    }

    /// Sends what a link or a form opens to another part of the window, if `target` names one. `true`: it is done.
    pub fn send_to(&self, target: &str, url: &Url, method: &str, body: &Blob, kind: &str) -> bool {
        let t = target.trim().to_ascii_lowercase();
        if t.is_empty() || t == "_self" || t == "_blank" {
            return false;
        }
        let go = |w: &World| {
            w.state.borrow().host.send(ToShell::Navigate {
                document: self.state.borrow().id,
                url: url.clone(),
                method: method.into(),
                body: body.clone(),
                kind: kind.into(),
                replace: false,
                new_tab: false,
                user: self.user_active(),
            });
        };
        let send = |peer: u64| {
            let s = self.state.borrow();
            s.host.send(ToShell::Send {
                document: s.id,
                peer,
                url: url.clone(),
                method: method.into(),
                body: body.clone(),
                kind: kind.into(),
            });
        };
        if t == "_top" || t == "_parent" {
            let root = {
                let mut up = self.outer();
                let mut within = self.within.borrow().is_some();
                while let Some(w) = up.filter(|_| t == "_top") {
                    within = w.within.borrow().is_some();
                    up = w.outer();
                }
                within
            };
            if root {
                if self.user_active() && !self.boxed.get() {
                    send(if t == "_top" { TOP } else { PARENT });
                }
                return true;
            }
            let Some(mut to) = self.outer() else {
                return false;
            };
            while t == "_top"
                && let Some(w) = to.outer()
            {
                to = w;
            }
            // Nobody is taken out of a page by something that is inside of it, unless it is what they wanted.
            if self.user_active() && !self.boxed.get() {
                go(&to);
            }
            return true;
        }
        let inside: Vec<_> = {
            let all = self.frames.all.borrow();
            all.keys()
                .filter_map(|n| Some((*n, self.inner(*n)?)))
                .collect()
        };
        let s = self.state.borrow();
        let found = inside.into_iter().find(|(n, _)| {
            attribute(&s.doc, *n, "name").is_some_and(|x| x.trim().eq_ignore_ascii_case(&t))
        });
        match found {
            Some((_, Inner::Here(c))) => go(&c),
            Some((_, Inner::Away(n))) => send(n),
            None => return false,
        }
        true
    }

    /// The page goes away, with those inside.
    pub fn close(&self) {
        let all = std::mem::take(&mut *self.frames.all.borrow_mut());
        for f in all.into_values() {
            self.end_frame(f);
        }
        self.stop_scripts();
    }

    pub fn leave(&self) {
        {
            let s = self.state.borrow();
            let (feeds, sockets) = (self.web.feeds.borrow(), self.web.sockets.borrow());
            for id in s.pending.keys().chain(feeds.keys()).chain(sockets.keys()) {
                s.host.send(ToShell::Cancel { id: *id });
            }
            if self.outer().is_none_or(|p| p.state.borrow().id != s.id) {
                s.host.send(ToShell::Gone { document: s.id });
            }
        }
        self.close();
    }

    /// Looks for the `<iframe>` of the document: new ones are asked for, and those that are gone, closed.
    pub fn sync_frames(self: &Rc<Self>) {
        let version = self.state.borrow().doc.version();
        let look = self.frames.seen.replace(Some(version)) != Some(version);
        if look || self.frames.lazy.get() {
            self.look_for_frames();
        }
        let wanted = std::mem::take(&mut *self.frames.wanted.borrow_mut());
        for (n, f) in wanted {
            let known = self.frames.all.borrow().get(&n).map(|f| f.key.clone());
            if let Some(key) = known {
                self.state
                    .borrow_mut()
                    .fetch(f, Purpose::Frame { node: n, key });
            }
        }
    }

    fn look_for_frames(self: &Rc<Self>) {
        let mut found: Vec<(NodeId, String)> = vec![];
        {
            let s = self.state.borrow();
            let mut trees = vec![s.doc.root()];
            while let Some(top) = trees.pop() {
                for n in s.doc.subtree(top) {
                    trees.extend(s.doc.shadow(n).map(|x| x.root));
                    if tag(&s.doc, n) == "iframe" && found.len() < MAX_FRAMES {
                        let get = |a| attribute(&s.doc, n, a).unwrap_or_default();
                        let key = match attribute(&s.doc, n, "srcdoc") {
                            Some(t) => format!("doc {t}"),
                            None => format!("src {}", get("src").trim()),
                        };
                        found.push((n, key));
                    }
                }
            }
        }
        let here: HashSet<NodeId> = found.iter().map(|f| f.0).collect();
        let gone: Vec<Frame> = {
            let mut all = self.frames.all.borrow_mut();
            let dead: Vec<NodeId> = all.keys().filter(|n| !here.contains(n)).copied().collect();
            dead.iter().filter_map(|n| all.remove(n)).collect()
        };
        gone.into_iter().for_each(|f| self.end_frame(f));
        self.frames.lazy.set(false);
        for (n, key) in found {
            if self
                .frames
                .all
                .borrow()
                .get(&n)
                .is_some_and(|f| f.key == key)
            {
                continue;
            }
            if self.is_far(n) {
                self.frames.lazy.set(true);
                continue;
            }
            let old = self.frames.all.borrow_mut().insert(
                n,
                Frame {
                    key: key.clone(),
                    ..Frame::default()
                },
            );
            if let Some(f) = old {
                self.end_frame(f);
            }
            self.start_frame(n, key);
        }
    }

    fn is_far(&self, n: NodeId) -> bool {
        let mut s = self.state.borrow_mut();
        if !attribute(&s.doc, n, "loading").is_some_and(|l| l.eq_ignore_ascii_case("lazy")) {
            return false;
        }
        s.relayout();
        let height = s.viewport().height;
        s.layout
            .bounding_rect(&s.scroll, n)
            .is_none_or(|r| r.y > height + NEAR || r.bottom() < -NEAR)
    }

    fn start_frame(self: &Rc<Self>, n: NodeId, key: String) {
        if self.depth() + 1 >= MAX_DEPTH {
            return;
        }
        if let Some(html) = key.strip_prefix("doc ") {
            let (id, url, head) = {
                let s = self.state.borrow();
                (s.id, s.base.clone(), own_head(&s))
            };
            // It is part of the one that wrote it: the same origin and the same rules.
            self.put_frame(
                n,
                id,
                head,
                Blob(Arc::new(html.as_bytes().to_vec())),
                Some(url),
            );
            return;
        }
        let mut s = self.state.borrow_mut();
        let src = key.strip_prefix("src ").unwrap_or_default();
        let url = s.resolve(src).filter(|u| {
            !src.is_empty() && matches!(u.scheme(), "http" | "https" | "data" | "file")
        });
        let mut up = self.outer();
        let mut inside_itself = url
            .as_ref()
            .is_some_and(|u| u.equals_without_fragment(&s.url));
        while let (Some(w), Some(u)) = (&up, &url) {
            inside_itself |= w.state.borrow().url.equals_without_fragment(u);
            up = w.outer();
        }
        if let Some(u) = url.filter(|_| !inside_itself) {
            let f = s.request(u, Destination::Frame, Some(n));
            s.fetch(f, Purpose::Frame { node: n, key });
        }
    }

    /// The answer to what was asked for a frame.
    pub fn frame_arrived(
        self: &Rc<Self>,
        id: u64,
        n: NodeId,
        key: &str,
        result: Result<(Head, Blob), lb_net::Error>,
    ) {
        if self
            .frames
            .all
            .borrow()
            .get(&n)
            .is_none_or(|f| f.key != key)
        {
            return;
        }
        match result {
            Ok((head, body)) => self.put_frame(n, id, head, body, None),
            Err(e) => self.frame_failed(n, id, &e),
        }
    }

    /// Says in its place that it cannot be seen.
    fn frame_failed(self: &Rc<Self>, n: NodeId, id: u64, e: &lb_net::Error) {
        let es = crate::web::window::language() == "es";
        let text = if es {
            "No se puede mostrar esta parte de la página"
        } else {
            "This part of the page cannot be shown"
        };
        self.state.borrow().console(2, &format!("Marco: {e}"));
        let html = format!(
            "<!doctype html><meta name=color-scheme content=\"light dark\"><body style=\"margin:0;display:grid;\
                     place-items:center;height:100vh;font:14px system-ui;color:GrayText;text-align:center\">{text}"
        );
        let head = own_head(&self.state.borrow());
        self.put_frame(n, id, head, Blob(Arc::new(html.into_bytes())), None);
    }

    fn put_frame(self: &Rc<Self>, n: NodeId, id: u64, head: Head, body: Blob, base: Option<Url>) {
        let (state, scripts, tied) = {
            let s = self.state.borrow();
            let host = Inside {
                up: s.host.clone(),
                parent: Rc::downgrade(self),
                node: n,
            };
            let boxed = attribute(&s.doc, n, "sandbox").map(str::to_ascii_lowercase);
            let may = |what: &str| {
                boxed
                    .as_ref()
                    .is_none_or(|b| b.split_ascii_whitespace().any(|w| w == what))
            };
            let scripts = s.scripting && may("allow-scripts");
            let (apart, tied) = (!may("allow-same-origin"), !may("allow-top-navigation"));
            // Its own number, because it does not have the rights of the one that wrote it.
            let id = if apart && id == s.id {
                next_number()
            } else {
                id
            };
            if apart {
                let of = if base.is_some() { s.id } else { id };
                s.host.send(ToShell::Apart { document: id, of });
            }
            let size = s
                .layout
                .frames()
                .into_iter()
                .find(|f| f.0 == n)
                .map(|f| f.1);
            let view = child_view(
                &s,
                size.map_or((300.0, 150.0), |z| (z.width, z.height)),
                false,
            );
            let mut c = State::new(Rc::new(host), id, head.clone(), &s.fonts, view, scripts);
            let base_is_ours = base.is_some();
            if let Some(b) = base {
                c.policies = s.policies.clone();
                c.writer = Some(s.rights().clone());
                c.outer_base = Some(b.clone());
                c.shown.base = Some(b.clone());
                c.base = b;
            }
            c.apart |= apart || s.apart && base_is_ours;
            let scripts = c.scripting;
            let tied = tied || !c.policies.sandbox_allows("allow-top-navigation");
            (c, scripts, tied)
        };
        let w = World::inside(state, Rc::downgrade(self), n);
        w.boxed.set(tied || self.boxed.get());
        *w.web.referrer.borrow_mut() = self.state.borrow().url.origin().to_string();
        let old = match self.frames.all.borrow_mut().get_mut(&n) {
            Some(f) => {
                f.told = false;
                Frame {
                    child: f.child.replace(w.clone()),
                    away: f.away.take(),
                    ..Frame::default()
                }
            }
            None => return,
        };
        self.end_frame(old);
        if scripts {
            w.start_scripts(None);
        }
        w.run(|r| {
            r.load(&head, body);
            r.advance();
        });
    }

    /// Those that have just finished, whose element has to find out.
    pub fn frames_done(&self) -> Vec<NodeId> {
        let mut all = self.frames.all.borrow_mut();
        let done = all.iter_mut().filter(|(_, f)| {
            !f.told
                && (f.away.as_ref().is_some_and(|a| a.loaded)
                    || f.child
                        .as_ref()
                        .is_some_and(|c| c.loader.borrow().phase == Phase::Complete))
        });
        done.map(|(n, f)| {
            f.told = true;
            *n
        })
        .collect()
    }

    /// Puts what each one shows in its place. The innermost ones first.
    pub fn draw_frames(&self) {
        let empty = |f: &Frame| f.child.is_none() && f.away.is_none();
        if self.frames.all.borrow().values().all(empty) {
            return;
        }
        let places = {
            let mut s = self.state.borrow_mut();
            s.relayout();
            s.layout.frames()
        };
        for (n, size) in places {
            let c = match self.inner(n) {
                Some(Inner::Here(c)) => c,
                Some(Inner::Away(_)) => {
                    self.draw_away(n, (size.width, size.height));
                    continue;
                }
                None => continue,
            };
            let view = {
                let s = self.state.borrow();
                child_view(
                    &s,
                    (size.width, size.height),
                    s.style_state.focus == Some(n),
                )
            };
            let resized = {
                let mut cs = c.state.borrow_mut();
                let old = cs.view;
                cs.set_view(view);
                (old.width, old.height) != (view.width, view.height)
            };
            if resized {
                c.run(|r| r.fire(Target::Window, Event::plain("resize")));
            }
            crate::web::canvas::show(&c);
            c.draw_frames();
            let mut cs = c.state.borrow_mut();
            if cs.body().is_none() || !cs.can_paint() {
                continue;
            }
            if let Some(f) = cs.aim.take() {
                cs.go_to_fragment(&f);
            }
            if let Some(list) = cs.list_for_frame() {
                let mut s = self.state.borrow_mut();
                s.layout.set_frame(n, Some(Arc::new(list)));
                s.stale_paint = true;
            }
        }
    }

    /// Where the inside of a frame starts.
    fn corner(&self, n: NodeId) -> Option<Rect> {
        let s = self.state.borrow();
        let (r, m) = (s.layout.bounding_rect(&s.scroll, n)?, s.layout.metrics(n)?);
        let pad = s.engine.styles().get(n).map_or((0.0, 0.0), |st| {
            let p = &st.layout.padding;
            (
                p.left.resolve(m.client.width),
                p.top.resolve(m.client.width),
            )
        });
        Some(Rect::new(
            r.x + m.border_widths[3] + pad.0,
            r.y + m.border_widths[0] + pad.1,
            (m.client.width - 2.0 * pad.0).max(0.0),
            (m.client.height - 2.0 * pad.1).max(0.0),
        ))
    }
}

fn child_view(s: &State, size: (f32, f32), focused: bool) -> View {
    View {
        width: size.0 * s.view.zoom,
        height: size.1 * s.view.zoom,
        focused: focused && s.view.focused,
        ..s.view
    }
}

fn own_head(s: &State) -> Head {
    let mut headers = Headers::default();
    headers.set("content-type", "text/html; charset=utf-8");
    Head {
        url: "about:srcdoc".parse().unwrap_or_else(|_| s.url.clone()),
        status: 200,
        status_text: "OK".into(),
        headers,
        tainting: lb_net::Tainting::Basic,
        redirected: false,
        from_cache: false,
        security: None,
    }
}

impl Run<'_> {
    /// If it is for a page inside, it is given to it and there is nothing else to do.
    pub fn input_to_frame(&mut self, input: &Input) -> bool {
        // Another process has the page around, that can still use it.
        if self.w.within.borrow().is_some() && !self.w.takes_wheel(input) {
            let host = self.w.state.borrow().host.clone();
            host.send(ToShell::Unused {
                input: input.clone(),
            });
            return true;
        }
        if self.w.frames.all.borrow().is_empty() {
            return false;
        }
        let (x, y) = match input {
            Input::Move { x, y, .. }
            | Input::Down { x, y, .. }
            | Input::Up { x, y, .. }
            | Input::Wheel { x, y, .. } => (*x, *y),
            Input::Leave => {
                if let Some(c) = self.w.frames.over.take().and_then(|n| self.w.inner(n)) {
                    self.w.give(&c, Input::Leave);
                }
                return false;
            }
            Input::Key { .. } | Input::Text { .. } | Input::Compose { .. } => {
                let focus = self.w.state.borrow().style_state.focus;
                let Some(c) = focus.and_then(|n| self.w.inner(n)) else {
                    return false;
                };
                self.w.give(&c, input.clone());
                return true;
            }
        };
        let zoom = self.w.state.borrow().view.zoom;
        let at = Point {
            x: x / zoom,
            y: y / zoom,
        };
        let busy = self.w.web.pointer.borrow().buttons != 0 || self.w.web.popup.borrow().is_some();
        let under = || {
            let hit = self.w.state.borrow_mut().hit(at)?;
            self.w.inner(hit.element)?;
            self.w.corner(hit.element).filter(|r| contains(*r, at))?;
            Some(hit.element)
        };
        let held = self
            .w
            .frames
            .held
            .get()
            .filter(|n| self.w.inner(*n).is_some());
        let to = held.or_else(|| if busy { None } else { under() });
        let old = self.w.frames.over.replace(to);
        if old != to {
            if let Some(c) = old.and_then(|n| self.w.inner(n)) {
                self.w.give(&c, Input::Leave);
            }
            // The one outside sees the mouse get to the edge.
            if to.is_some()
                && let Input::Move { mods, .. } = input
            {
                self.input_here(Input::Move { x, y, mods: *mods });
            }
        }
        let Some((n, c)) = to.and_then(|n| Some((n, self.w.inner(n)?))) else {
            return false;
        };
        let Some(r) = self.w.corner(n) else {
            return false;
        };
        let (x, y) = (x - r.x * zoom, y - r.y * zoom);
        let input = match input.clone() {
            Input::Move { mods, .. } => Input::Move { x, y, mods },
            Input::Down {
                button,
                clicks,
                mods,
                ..
            } => {
                self.w.frames.held.set(Some(n));
                self.w.activated.set(Some(std::time::Instant::now()));
                self.focus(Some(n), false);
                self.w.state.borrow_mut().selection = None;
                Input::Down {
                    x,
                    y,
                    button,
                    clicks,
                    mods,
                }
            }
            Input::Up { button, mods, .. } => {
                self.w.frames.held.set(None);
                Input::Up { x, y, button, mods }
            }
            Input::Wheel {
                dx,
                dy,
                smooth,
                mods,
                ..
            } => {
                let input = Input::Wheel {
                    x,
                    y,
                    dx,
                    dy,
                    smooth,
                    mods,
                };
                // One that has nothing left to scroll does not stop the page. One of another process says it later.
                if let Inner::Here(c) = &c
                    && !c.takes_wheel(&input)
                {
                    return false;
                }
                input
            }
            i => i,
        };
        self.w.give(&c, input);
        true
    }

    pub fn edit_in_frame(&mut self, edit: Edit) -> bool {
        let focus = self.w.state.borrow().style_state.focus;
        match focus.and_then(|n| self.w.inner(n)) {
            Some(Inner::Here(c)) => c.run(|r| r.edit(edit)),
            Some(Inner::Away(n)) => self.w.order(n, ToFrame::Edit { edit }),
            None => return false,
        }
        true
    }

    /// Something of a frame that is in another process.
    pub fn frame_news(&mut self, frame: u64, news: FromFrame) {
        let Some(n) = self.w.find_away(frame) else {
            return;
        };
        let loaded = |is: bool| {
            let mut all = self.w.frames.all.borrow_mut();
            if let Some(f) = all.get_mut(&n) {
                f.told &= is;
                f.away.iter_mut().for_each(|a| a.loaded = is);
            }
        };
        match news {
            FromFrame::Loading => loaded(false),
            FromFrame::Loaded => loaded(true),
            FromFrame::Picture {
                width,
                height,
                damage,
                pixels,
            } => (self.w).picture_arrived(n, (width, height), &damage, &pixels.0),
            FromFrame::Unused { input } => {
                let Some(r) = self.w.corner(n) else { return };
                let zoom = self.w.state.borrow().view.zoom;
                if let Input::Wheel {
                    x,
                    y,
                    dx,
                    dy,
                    smooth,
                    mods,
                } = input
                {
                    let input = Input::Wheel {
                        x: x + r.x * zoom,
                        y: y + r.y * zoom,
                        dx,
                        dy,
                        smooth,
                        mods,
                    };
                    if self.w.within.borrow().is_some() && !self.w.takes_wheel(&input) {
                        let host = self.w.state.borrow().host.clone();
                        host.send(ToShell::Unused { input });
                    } else {
                        self.input_here(input);
                    }
                }
            }
            FromFrame::Here {
                document,
                head,
                body,
            } => self.w.put_frame(n, document, head, body, None),
            FromFrame::Failed { error } => {
                self.w.frame_failed(n, crate::state::next_number(), &error);
            }
        }
    }
}

/// Who asked for this.
pub fn owner(w: &Rc<World>, message: &ToPage) -> Rc<World> {
    let for_one = matches!(
        message,
        ToPage::Reply { .. }
            | ToPage::Head { .. }
            | ToPage::Piece { .. }
            | ToPage::End { .. }
            | ToPage::Connected { .. }
            | ToPage::Message { .. }
            | ToPage::Sent { .. }
            | ToPage::Closed { .. }
            | ToPage::Data { .. }
            | ToPage::Posted { .. }
            | ToPage::WindowGone { .. }
            | ToPage::Files { .. }
            | ToPage::Elsewhere { .. }
            | ToPage::Frame { .. }
    );
    if !for_one {
        return w.clone();
    }
    let waits = |x: &Rc<World>| match message {
        ToPage::Frame { frame, .. } => x.find_away(*frame).is_some(),
        ToPage::Reply { id, .. } | ToPage::Head { id, .. } | ToPage::Elsewhere { id, .. } => {
            x.state.borrow().pending.contains_key(id)
        }
        ToPage::Piece { id, .. } | ToPage::End { id, .. } => x.web.feeds.borrow().contains_key(id),
        ToPage::Connected { id, .. }
        | ToPage::Message { id, .. }
        | ToPage::Sent { id, .. }
        | ToPage::Closed { id, .. } => x.web.sockets.borrow().contains_key(id),
        ToPage::Data { conn, .. } => x.web.bases.has(*conn),
        ToPage::Posted { document, .. } | ToPage::WindowGone { document, .. } => {
            // A worker says that it is the document it is of.
            x.state.borrow().id == *document && x.web.worker.number.get().is_none()
        }
        ToPage::Files { id, .. } => x.web.files.waits_for(*id),
        _ => false,
    };
    let all = w.family();
    all.into_iter().find(waits).unwrap_or_else(|| w.clone())
}
