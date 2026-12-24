//! `<iframe>`: a page inside another, with its own document and its own scripts, that is drawn in the hole its element
//! leaves. The two never touch each other: they only send texts (`postMessage`).
//!
//! They share the process. What is of another site is asked for without cookies and has no storage (the main process
//! sees to it), so there is nothing here of that site but what anybody would get.
use crate::{
    draw::contains,
    events::{Event, Target},
    load::Phase,
    protocol::{Answer, Edit, Fetch, Host, Input, Question, ToPage, ToShell, View},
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

struct Frame {
    /// What its attributes say, to know when they change.
    key: String,
    child: Option<Rc<World>>,
    told: bool,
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
        all.values()
            .filter_map(|f| f.child.as_ref())
            .any(|c| c.loader.borrow().phase != Phase::Complete)
    }

    fn depth(&self) -> usize {
        let mut n = 0;
        let mut up = self.outer();
        while let Some(w) = up {
            n += 1;
            up = w.outer();
        }
        n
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
        if t == "_top" || t == "_parent" {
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
            all.iter().map(|(n, f)| (*n, f.child.clone())).collect()
        };
        let s = self.state.borrow();
        let found = inside.into_iter().find(|(n, _)| {
            attribute(&s.doc, *n, "name").is_some_and(|x| x.trim().eq_ignore_ascii_case(&t))
        });
        let Some((_, Some(c))) = found else {
            return false;
        };
        go(&c);
        true
    }

    /// The page goes away, with those inside.
    pub fn close(&self) {
        let all = std::mem::take(&mut *self.frames.all.borrow_mut());
        for f in all.into_values().filter_map(|f| f.child) {
            f.leave();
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
        gone.into_iter()
            .filter_map(|f| f.child)
            .for_each(|c| c.leave());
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
                    child: None,
                    told: false,
                },
            );
            if let Some(c) = old.and_then(|f| f.child) {
                c.leave();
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
            Err(e) => {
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
        }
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
                f.child.replace(w.clone())
            }
            None => return,
        };
        if let Some(o) = old {
            o.leave();
        }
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
                && f.child
                    .as_ref()
                    .is_some_and(|c| c.loader.borrow().phase == Phase::Complete)
        });
        done.map(|(n, f)| {
            f.told = true;
            *n
        })
        .collect()
    }

    /// Puts what each one shows in its place. The innermost ones first.
    pub fn draw_frames(&self) {
        if self.frames.all.borrow().values().all(|f| f.child.is_none()) {
            return;
        }
        let places = {
            let mut s = self.state.borrow_mut();
            s.relayout();
            s.layout.frames()
        };
        for (n, size) in places {
            let Some(c) = self.frame(n) else { continue };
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
        if self.w.frames.all.borrow().is_empty() {
            return false;
        }
        let (x, y) = match input {
            Input::Move { x, y, .. }
            | Input::Down { x, y, .. }
            | Input::Up { x, y, .. }
            | Input::Wheel { x, y, .. } => (*x, *y),
            Input::Leave => {
                if let Some(c) = self.w.frames.over.take().and_then(|n| self.w.frame(n)) {
                    c.run(|r| r.input(Input::Leave));
                }
                return false;
            }
            Input::Key { .. } | Input::Text { .. } | Input::Compose { .. } => {
                let focus = self.w.state.borrow().style_state.focus;
                let Some(c) = focus.and_then(|n| self.w.frame(n)) else {
                    return false;
                };
                c.run(|r| r.input(input.clone()));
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
            self.w.frame(hit.element)?;
            self.w.corner(hit.element).filter(|r| contains(*r, at))?;
            Some(hit.element)
        };
        let held = self
            .w
            .frames
            .held
            .get()
            .filter(|n| self.w.frame(*n).is_some());
        let to = held.or_else(|| if busy { None } else { under() });
        let old = self.w.frames.over.replace(to);
        if old != to {
            if let Some(c) = old.and_then(|n| self.w.frame(n)) {
                c.run(|r| r.input(Input::Leave));
            }
            // The one outside sees the mouse get to the edge.
            if to.is_some()
                && let Input::Move { mods, .. } = input
            {
                self.input_here(Input::Move { x, y, mods: *mods });
            }
        }
        let Some((n, c)) = to.and_then(|n| Some((n, self.w.frame(n)?))) else {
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
                // One that has nothing left to scroll does not stop the page.
                let mut s = c.state.borrow_mut();
                s.relayout();
                let at = Point {
                    x: x / zoom,
                    y: y / zoom,
                };
                let (now, max) = (s.scroll_of(None), s.max_scroll_of(None));
                let page = !s.page_is_locked()
                    && (dy > 0.0 && now.y < max.y
                        || dy < 0.0 && now.y > 0.0
                        || dx > 0.0 && now.x < max.x
                        || dx < 0.0 && now.x > 0.0);
                if !page
                    && s.layout.scrollable_at(&s.scroll, at, dx, dy).is_none()
                    && s.layout.frames().is_empty()
                {
                    return false;
                }
                Input::Wheel {
                    x,
                    y,
                    dx,
                    dy,
                    smooth,
                    mods,
                }
            }
            i => i,
        };
        c.run(|r| r.input(input));
        true
    }

    pub fn edit_in_frame(&mut self, edit: Edit) -> bool {
        let focus = self.w.state.borrow().style_state.focus;
        let Some(c) = focus.and_then(|n| self.w.frame(n)) else {
            return false;
        };
        c.run(|r| r.edit(edit));
        true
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
    );
    if !for_one {
        return w.clone();
    }
    let waits = |x: &Rc<World>| match message {
        ToPage::Reply { id, .. } | ToPage::Head { id, .. } => {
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
