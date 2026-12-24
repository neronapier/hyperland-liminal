//! A page from outside: messages go in, messages and frames come out.
use crate::{
    events::{Detail, Event, Target},
    load::Phase,
    protocol::{Host, ToPage, View},
    state::State,
    web::socket::News,
    world::{Run, World},
};
use lb_gfx::{PixelRect, Pixmap, Point};
use lb_text::Fonts;
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

pub(crate) const FRAME: Duration = Duration::from_millis(16);
const BLINK: Duration = Duration::from_millis(530);
/// If nobody writes, the caret stops blinking: a window that is only open must not spend anything.
const BLINKS: Duration = Duration::from_secs(10);
/// The styles that keep a page blank are not waited for any longer.
const PATIENCE: Duration = Duration::from_secs(3);

/// Each one may uncover more broken photos. What is left is for the next frame.
const MOST_PASSES: usize = 4;

pub struct Page {
    host: Rc<dyn Host>,
    fonts: Fonts,
    view: View,
    world: Option<Rc<World>>,
    blink: Instant,
    caret_on: bool,
    touched: Instant,
    /// Another window opened this one, and the document has not come yet.
    opened: bool,
    within: Option<crate::protocol::Within>,
}

impl Page {
    pub fn new(host: Rc<dyn Host>, fonts: Fonts, view: View) -> Self {
        let now = Instant::now();
        Self {
            host,
            fonts,
            view,
            world: None,
            blink: now,
            caret_on: true,
            touched: now,
            opened: false,
            within: None,
        }
    }

    pub fn world(&self) -> Option<&Rc<World>> {
        self.world.as_ref()
    }

    /// Everything that was asked for has arrived and every script that was waiting has run.
    pub fn is_complete(&self) -> bool {
        self.world
            .as_ref()
            .is_some_and(|w| w.loader.borrow().phase == Phase::Complete)
    }

    pub fn receive(&mut self, message: ToPage) {
        let message = match message {
            ToPage::Within { within } => {
                self.within = Some(within);
                return;
            }
            ToPage::Close => return self.close(),
            m => m,
        };
        self.opened |= message == ToPage::Opened;
        if let ToPage::Open {
            document,
            head,
            body,
            state,
            scroll,
            scripts,
        } = message
        {
            self.close();
            let mut s = State::new(
                self.host.clone(),
                document,
                head.clone(),
                &self.fonts,
                self.view,
                scripts,
            );
            s.scroll.page = Point {
                x: scroll.0,
                y: scroll.1,
            };
            s.restore = Some(s.scroll.page).filter(|p| *p != Point::default());
            let within = self.within.take();
            let w = World::new(s);
            if let Some(x) = within {
                w.boxed.set(x.boxed);
                w.web.referrer.borrow_mut().clone_from(&x.origin);
                *w.within.borrow_mut() = Some(x);
            }
            (w.web.windows.opened).set(std::mem::take(&mut self.opened));
            if scripts {
                w.start_scripts(state);
            }
            self.world = Some(w.clone());
            w.run(|r| {
                r.load(&head, body);
                r.advance();
            });
            return;
        }
        if let ToPage::View { view } = message {
            self.view = view;
        }
        let Some(w) = self.world.clone() else { return };
        if message == ToPage::Memory {
            w.family().iter().for_each(|f| f.tell_memory());
            return;
        }
        if matches!(message, ToPage::Input { .. } | ToPage::Edit { .. }) {
            self.touched = Instant::now();
            self.blink = self.touched + BLINK;
            self.caret_on = true;
        }
        let to = crate::frames::owner(&w, &message);
        to.run(|r| {
            r.receive(message);
            // Two keys can come together: the second one has to find the page already told of the first one.
            r.tell_selection();
        });
    }

    fn close(&mut self) {
        if let Some(w) = self.world.take() {
            w.run(|r| {
                r.fire(Target::Window, Event::plain("pagehide"));
                r.fire(Target::Window, Event::plain("unload"));
            });
            w.close();
        }
    }

    /// Does what is due and says when to come back, if nothing else happens first. `can_draw`: the last frame has
    /// already been seen, so it makes sense to prepare another one.
    pub fn turn(&mut self, can_draw: bool) -> Option<Instant> {
        let w = self.world.clone()?;
        let now = Instant::now();
        let mut blinks = false;
        let mut next: Option<Instant> = None;
        let mut at = |t: Instant| next = Some(next.map_or(t, |n: Instant| n.min(t)));
        for f in w.family() {
            Self::step(&f, now, can_draw);
            let s = f.state.borrow();
            if let Some((t, _)) = &s.refresh {
                at(*t);
            }
            if can_draw
                && s.view.visible
                && let Some(t) = s.motions.next
            {
                at(t);
            }
            if can_draw && s.view.visible && (s.glide.is_some() || f.web.wants_frame()) {
                at(now + FRAME);
            }
            if !s.ready.is_empty() {
                at(now);
            }
            if s.has_caret() {
                blinks = true;
            }
        }
        // Once all have run: one can have left something for another.
        for t in w
            .family()
            .iter()
            .filter_map(|f| f.web.next_timer(self.view.visible))
        {
            at(t);
        }
        if blinks {
            let shown = if self.touched.elapsed() > BLINKS {
                true
            } else {
                if self.blink <= now {
                    self.caret_on = !self.caret_on;
                    self.blink = now + BLINK;
                }
                at(self.blink);
                self.caret_on
            };
            for f in w.family() {
                let mut s = f.state.borrow_mut();
                if s.has_caret() && s.caret_on != shown {
                    s.caret_on = shown;
                    s.stale_paint = true;
                }
            }
        }
        let s = w.state.borrow();
        if !s.links_ready.is_empty() {
            at(now);
        }
        if s.sheets_loading() && s.born.elapsed() < PATIENCE {
            at(s.born + PATIENCE);
        }
        next
    }

    /// What a document has to do now. Those inside go before the one they are in.
    fn step(w: &Rc<World>, now: Instant, can_draw: bool) {
        w.run(|r| {
            let ready = std::mem::take(&mut r.w.state.borrow_mut().ready);
            for (id, result) in ready {
                r.arrived_reply(id, result);
            }
            r.tell_links();
            r.advance();
            r.timers(now);
            r.tell_selection();
            if let Some(u) = r.refresh_due() {
                r.navigate(u, false, true);
            }
            if can_draw && r.w.state.borrow().view.visible {
                let moved = r.w.state.borrow_mut().glide_step();
                if let Some(node) = moved {
                    r.scrolled(node);
                }
                r.motions(now);
                r.frame_callbacks();
                r.layout_changed();
            }
            r.w.sync_frames();
            for n in r.w.frames_done() {
                r.fire(Target::Node(n), Event::plain("load"));
            }
        });
        // After its last messages.
        w.workers.take(false).iter().for_each(|c| c.leave());
        w.collect();
    }

    /// Draws what has changed, if it can be seen already.
    pub fn paint(&mut self) -> Option<Vec<PixelRect>> {
        let mut damage = None;
        // That a photo is broken is not known until it is drawn: it is drawn again without it, before anybody sees it.
        for _ in 0..MOST_PASSES {
            for w in self.world.as_ref()?.family() {
                w.state.borrow_mut().drop_broken();
            }
            let before = lb_gfx::broken_images();
            if let Some(d) = self.paint_once() {
                damage.get_or_insert_with(Vec::new).extend(d);
            }
            if lb_gfx::broken_images() == before {
                break;
            }
        }
        damage
    }

    fn paint_once(&mut self) -> Option<Vec<PixelRect>> {
        let w = self.world.as_ref()?;
        let blank = w.loader.borrow().phase == Phase::Empty;
        if !blank && w.state.borrow().view.visible {
            crate::web::canvas::show(w);
            w.draw_frames();
        }
        let mut s = w.state.borrow_mut();
        if blank || !s.view.visible || !s.can_paint() || s.body().is_none() {
            return None;
        }
        s.relayout();
        if let Some(p) = s.restore {
            // Where it was when it was left, as soon as there is enough page.
            s.scroll_to(None, p);
            if s.scroll.page == p || w.loader.borrow().phase == Phase::Complete {
                s.restore = None;
            }
        }
        if let Some(f) = s.aim.take() {
            s.go_to_fragment(&f);
            if w.loader.borrow().phase != Phase::Complete {
                s.aim = Some(f);
            }
        }
        s.show_caret();
        let d = s.paint();
        s.tell_caret();
        d
    }

    pub fn with_pixels<R>(&self, f: impl FnOnce(&Pixmap) -> R) -> Option<R> {
        Some(f(&self.world.as_ref()?.state.borrow().pixmap))
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some(w) = self.world.take() {
            w.close();
        }
    }
}

impl Run<'_> {
    /// Animations and transitions, and what is told about them.
    fn motions(&mut self, now: Instant) {
        let told = {
            let mut s = self.w.state.borrow_mut();
            s.motion_step(now);
            std::mem::take(&mut s.motions.told)
        };
        for t in told {
            let detail = Detail::Motion {
                name: t.name,
                seconds: t.seconds,
                pseudo: t.pseudo,
            };
            self.fire(Target::Node(t.node), Event::bubbling(t.event).with(detail));
        }
        self.tell_animations();
    }

    fn receive(&mut self, message: ToPage) {
        match message {
            ToPage::Open { .. }
            | ToPage::Opened
            | ToPage::Within { .. }
            | ToPage::Close
            | ToPage::Shown
            | ToPage::Memory
            | ToPage::Answer { .. } => {}
            ToPage::Data { conn, news } => self.base_news(conn, news),
            ToPage::Posted {
                document,
                peer,
                origin,
                data,
            } => {
                if self.w.state.borrow().id == document {
                    self.posted(peer, &origin, &data.0);
                }
            }
            ToPage::WindowGone { document, peer } => {
                if self.w.state.borrow().id == document {
                    self.window_gone(peer);
                }
            }
            ToPage::Reply { id, result } => {
                self.arrived_reply(id, result);
                self.advance();
            }
            ToPage::Elsewhere { id, frame } => {
                self.w.frame_elsewhere(id, frame);
                self.advance();
            }
            ToPage::Frame { frame, news } => {
                self.frame_news(frame, news);
                self.advance();
            }
            ToPage::Head { id, head } => self.head_arrived(id, head),
            ToPage::Piece { id, data } => self.piece_arrived(id, data.0),
            ToPage::End { id, error } => self.end_arrived(id, error),
            ToPage::Connected { id, protocol } => self.socket_news(id, News::Connected(protocol)),
            ToPage::Message { id, text, data } => self.socket_news(id, News::Message(text, data)),
            ToPage::Sent { id, bytes } => self.socket_news(id, News::Sent(bytes as usize)),
            ToPage::Closed {
                id,
                code,
                reason,
                clean,
                error,
            } => {
                let news = News::Closed {
                    code,
                    reason,
                    clean,
                    error,
                };
                self.socket_news(id, news);
            }
            ToPage::View { view } => {
                let old = self.w.state.borrow().view;
                self.w.state.borrow_mut().set_view(view);
                if (old.width, old.height, old.zoom) != (view.width, view.height, view.zoom) {
                    self.fire(Target::Window, Event::plain("resize"));
                }
                if old.visible != view.visible {
                    self.fire(Target::Document, Event::bubbling("visibilitychange"));
                }
                if old.focused != view.focused {
                    self.fire(
                        Target::Window,
                        Event::plain(if view.focused { "focus" } else { "blur" }),
                    );
                }
                self.media_changed();
            }
            ToPage::Redraw => self.w.state.borrow_mut().redraw(),
            ToPage::Input { input } => self.input(input),
            ToPage::Edit { edit } => {
                if !self.edit_in_frame(edit) {
                    self.edit(edit);
                }
            }
            ToPage::Traverse { url, state, scroll } => {
                let old = {
                    let mut s = self.w.state.borrow_mut();
                    let old = std::mem::replace(&mut s.url, url.clone());
                    s.relayout();
                    s.glide = None;
                    s.scroll_to(
                        None,
                        Point {
                            x: scroll.0,
                            y: scroll.1,
                        },
                    );
                    old
                };
                self.set_history_state(state.clone());
                self.fire(
                    Target::Window,
                    Event::plain("popstate").with(Detail::PopState { state }),
                );
                if old.fragment() != url.fragment() {
                    let d = Detail::HashChange {
                        old: old.to_string(),
                        new: url.to_string(),
                    };
                    self.fire(Target::Window, Event::plain("hashchange").with(d));
                }
            }
            ToPage::Find {
                text,
                forward,
                again,
            } => self.w.state.borrow_mut().find(&text, forward, again),
            ToPage::Stop => {
                let s = self.w.state.borrow();
                let ids: Vec<u64> = (s.pending.keys().copied())
                    .chain(self.w.web.feeds.borrow().keys().copied())
                    .collect();
                for id in ids {
                    s.host.send(crate::protocol::ToShell::Cancel { id });
                }
            }
            ToPage::StorageChanged { key, old, new, url } => {
                self.storage_changed(&key, &new);
                self.fire(
                    Target::Window,
                    Event::plain("storage").with(Detail::Storage { key, old, new, url }),
                );
            }
            ToPage::Files { id, files } => self.files_arrived(id, files),
            ToPage::Internal { text } => self.internal(&text),
        }
    }
}
