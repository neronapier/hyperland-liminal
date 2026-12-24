//! The frames of other sites, each site in a process of its own inside the tab. Here it is decided where each one goes
//! and what passes between a page and what it has inside: neither believes what the other says of itself. The whole
//! design is in `SEGURIDAD.md`.
use crate::{
    app::{App, Event, Tab},
    process::{FromPage, Process},
    service::{Desk, Inner, Landed},
};
use lb_net::{Error, Request, Response, Url, site, types::Client};
use lb_page::{
    protocol::{
        Answer, FRAMES, Fetch, FromFrame, Hole, Input, PARENT, Question, TOP, ToFrame, ToPage,
        ToShell, View, Within, Zone,
    },
    wire::Blob,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Which page of which process. The first of each one, zero, is that of a tab.
pub(crate) type Place = (u64, u32);

/// Processes for the frames of one tab. Sites that do not fit share the last one.
const ROOMS: usize = 12;
/// Of all the tabs. From here on, one for each tab.
const ALL_ROOMS: usize = 64;
/// Frames of other sites in one tab, at any depth.
const MAX_GUESTS: usize = 200;
const MAX_DEPTH: usize = 8;
/// Windows of others that a page of a tab knows only because they have written to it.
const MAX_NAMES: usize = 1000;
/// Documents of these. Those that a process counts by itself never get here.
const DOCUMENTS: u64 = 1 << 41;
/// The largest that is drawn. What is left of a longer one is not seen.
const MAX_PIXELS: f32 = 24e6;
const MAX_SIDE: f32 = 16_384.0;
const MAX_ZONES: usize = 1024;
/// What a page can have without reading before what others tell it is lost.
const MAX_PENDING: usize = 64 << 20;
/// Between the person touching the tab and the page giving it to one of its frames.
const FRESH: Duration = Duration::from_secs(1);

struct Room {
    number: u64,
    site: String,
    process: Process,
    next: u32,
}

struct Guest {
    /// How it is called by the page that has it.
    frame: u64,
    host: Place,
    host_document: u64,
    /// `None`: it has not been opened yet.
    place: Option<Place>,
    document: u64,
    waiting: Option<(Inner, Response)>,
    /// What its element says.
    settled: bool,
    scripts: bool,
    sandbox: Option<String>,
    boxed: bool,
    hole: Hole,
    view: Option<View>,
    /// The page around has already drawn the last picture.
    free: bool,
    loaded: bool,
    /// Those that it has been given and could say that it does not want.
    wheels: u32,
    touched: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Guests {
    rooms: Vec<Room>,
    /// Each one after the one it is in.
    all: Vec<Guest>,
    /// For the page of a place, how the document of another one is called.
    names: Vec<(Place, u64, (Place, u64))>,
}

impl Guests {
    pub(crate) fn processes(&self) -> impl Iterator<Item = &Process> {
        self.rooms.iter().map(|r| &r.process)
    }
    pub(crate) fn places(&self) -> impl Iterator<Item = Place> {
        self.all.iter().filter_map(|g| g.place)
    }
    fn at(&mut self, place: Place) -> Option<&mut Guest> {
        self.all.iter_mut().find(|g| g.place == Some(place))
    }
    fn called(&mut self, frame: u64) -> Option<&mut Guest> {
        self.all.iter_mut().find(|g| g.frame == frame)
    }
    fn room(&self, number: u64) -> Option<&Room> {
        self.rooms.iter().find(|r| r.number == number)
    }
    pub(crate) fn has(&self, number: u64) -> bool {
        self.room(number).is_some()
    }

    /// Takes a page out of its process, with all that was inside of it.
    fn empty(&mut self, place: Place) {
        let inside: Vec<u64> = (self.all.iter().filter(|g| g.host == place))
            .map(|g| g.frame)
            .collect();
        for f in inside {
            self.remove(f);
        }
        self.names.retain(|n| n.0 != place && n.2.0 != place);
        if let Some(r) = self.rooms.iter_mut().find(|r| r.number == place.0) {
            r.process.send_to(place.1, &ToPage::Close);
            r.process.guests.remove(&place.1);
        }
        self.rooms.retain(|r| !r.process.guests.is_empty());
    }

    fn remove(&mut self, frame: u64) {
        if let Some(i) = self.all.iter().position(|g| g.frame == frame) {
            let g = self.all.remove(i);
            if let Some(p) = g.place {
                self.empty(p);
            }
        }
    }
}

impl Tab {
    fn first(&self) -> Place {
        (self.process_number(), 0)
    }
    fn process_at(&self, place: Place) -> Option<&Process> {
        if place == self.first() {
            return self.process();
        }
        self.guests.room(place.0).map(|r| &r.process)
    }
    pub(crate) fn desk_at(&self, place: Place) -> Option<&Desk> {
        self.process_at(place)?.desk_of(place.1)
    }
    pub(crate) fn send_at(&mut self, place: Place, m: ToPage) {
        if place == self.first() {
            self.send(m);
        } else if let Some(p) = self.process_at(place) {
            p.send_to(place.1, &m);
        }
    }
    /// Whether a page has room for something more that another one tells it.
    fn fits(&self, place: Place, size: usize) -> bool {
        let p = self.process_at(place);
        p.is_some_and(|p| p.pending() + size <= MAX_PENDING)
    }
    fn tell(&mut self, place: Place, frame: u64, news: FromFrame) {
        self.send_at(place, ToPage::Frame { frame, news });
    }
    /// Whether the person has just done something in that page. What is known of a frame is that the page around says so,
    /// and that it was true of the tab.
    pub(crate) fn acted(&mut self, place: Place) -> bool {
        let active = self.process().is_some_and(Process::is_active);
        if place == self.first() {
            return active;
        }
        let since = self.guests.at(place).and_then(|g| g.touched);
        active && since.is_some_and(|t| t.elapsed() < crate::process::ACTIVE)
    }

    /// Tells each one how it is seen now.
    pub(crate) fn guest_views(&mut self, tab: View) {
        let mut out = vec![];
        for n in 0..self.guests.all.len() {
            let host = self.guests.all[n].host;
            let around = match self.guests.at(host) {
                Some(h) => h.view.unwrap_or(View {
                    visible: false,
                    ..tab
                }),
                None => tab,
            };
            let g = &mut self.guests.all[n];
            let Some(place) = g.place else { continue };
            let view = seen(g.hole, around);
            if g.view.replace(view) != Some(view) {
                out.push((place, view));
            }
        }
        for (place, view) in out {
            self.send_at(place, ToPage::View { view });
        }
    }
}

/// The measures come from a page: they can be anything.
fn seen(hole: Hole, around: View) -> View {
    let side = |v: f32| if v.is_finite() { v.max(1.0) } else { 1.0 };
    let width = side(hole.width).min(MAX_SIDE / around.scale);
    let most = MAX_PIXELS / (width * around.scale) / around.scale;
    View {
        width,
        height: side(hole.height).min(most.min(MAX_SIDE / around.scale)),
        visible: around.visible && hole.visible,
        focused: around.focused && hole.focused,
        ..around
    }
}

/// Whether a picture is what it says.
fn is_whole(size: (u32, u32), damage: &[Zone], bytes: usize) -> bool {
    let (w, h) = (i64::from(size.0), i64::from(size.1));
    let fits = size.0 <= MAX_SIDE as u32 && size.1 <= MAX_SIDE as u32;
    let mut all = 0;
    let inside = damage.iter().all(|&(x, (y, (dw, dh)))| {
        let [x, y, dw, dh] = [x, y, dw, dh].map(i64::from);
        all += dw * dh * 4;
        x >= 0 && y >= 0 && dw > 0 && dh > 0 && x + dw <= w && y + dh <= h
    });
    // A little more than what it is given, because of how it is rounded.
    fits && w * h <= MAX_PIXELS as i64 + 2 * MAX_SIDE as i64
        && damage.len() <= MAX_ZONES
        && inside
        && usize::try_from(all).is_ok_and(|a| a == bytes)
}

impl App {
    /// Who opens the frames that a page asks for and that are of another site.
    pub(crate) fn hook(&self, tab: u64, place: Place) -> Option<Arc<dyn Fn(Landed) + Send + Sync>> {
        let post = self.post.clone();
        self.apart.then(|| {
            Arc::new(move |landed| {
                post(Event::Landed {
                    tab,
                    place,
                    landed: Box::new(landed),
                });
            }) as _
        })
    }

    /// What a frame will show has arrived.
    pub(crate) fn landed(&mut self, tab: u64, host: Place, l: Landed) {
        let Some(i) = self.find(tab) else { return };
        let there = self.tabs[i].desk_at(host);
        if there.is_none_or(|d| d.who(l.document).is_none()) {
            return;
        }
        let url = |u: &Url| u.to_string().split('#').next().map(str::to_string);
        let result = l.result.and_then(|(who, r)| {
            let own = url(&r.head.url);
            let again = who.parents.iter().any(|p| url(p) == own);
            match !l.stays && (again || who.parents.len() > MAX_DEPTH) {
                true => Err(Error::Blocked(lb_net::Blocked::Framing)),
                false => Ok((who, r)),
            }
        });
        let Some(frame) = l.frame else {
            let full = self.tabs[i].guests.all.len() >= MAX_GUESTS;
            let result = result.and_then(|r| if full { Err(Error::TooBig) } else { Ok(r) });
            let answer = match result {
                Err(e) => ToPage::Reply {
                    id: l.id,
                    result: Err(e),
                },
                Ok(waiting) => {
                    let frame = FRAMES + self.number();
                    self.tabs[i].guests.all.push(Guest {
                        frame,
                        host,
                        host_document: l.document,
                        place: None,
                        document: 0,
                        waiting: Some(waiting),
                        settled: false,
                        scripts: false,
                        sandbox: None,
                        boxed: false,
                        hole: Hole::default(),
                        view: None,
                        free: true,
                        loaded: false,
                        wheels: 0,
                        touched: None,
                    });
                    ToPage::Elsewhere { id: l.id, frame }
                }
            };
            return self.tabs[i].send_at(host, answer);
        };
        let Some(g) = (self.tabs[i].guests.called(frame)).filter(|g| g.host == host) else {
            return;
        };
        match result {
            Ok((_, r)) if l.stays => {
                self.drop_guest(i, frame);
                let news = FromFrame::Here {
                    document: l.id,
                    head: r.head,
                    body: Blob(r.body),
                };
                self.tabs[i].tell(host, frame, news);
            }
            Ok(waiting) => {
                g.waiting = Some(waiting);
                self.open_guest(i, frame);
            }
            Err(error) => {
                self.drop_guest(i, frame);
                self.tabs[i].tell(host, frame, FromFrame::Failed { error });
            }
        }
    }

    fn drop_guest(&mut self, i: usize, frame: u64) {
        self.tabs[i].guests.remove(frame);
        self.untie_lost(i);
    }

    /// The windows that a frame opened are left without it when it goes.
    fn untie_lost(&mut self, i: usize) {
        let t = &self.tabs[i];
        let (id, first) = (t.id, t.first());
        let left: Vec<Place> = t.guests.places().collect();
        self.untie(|b| b.opener == id && b.place != first && !left.contains(&b.place));
    }

    /// The page around has another document, or there is none.
    pub(crate) fn drop_guests(&mut self, i: usize) {
        if !self.tabs[i].guests.all.is_empty() {
            self.tabs[i].guests = Guests::default();
            self.untie_lost(i);
        }
    }

    fn open_guest(&mut self, i: usize, frame: u64) {
        let (id, number) = (self.tabs[i].id, self.number());
        let document = DOCUMENTS + self.number();
        let all: usize = self.tabs.iter().map(|t| t.guests.rooms.len()).sum();
        let Some(g) = self.tabs[i].guests.called(frame) else {
            return;
        };
        let (host, of, old) = (g.host, g.host_document, g.place);
        let (sandbox, scripts, boxed) = (g.sandbox.clone(), g.scripts, g.boxed);
        let Some((mut who, mut response)) = g.waiting.take() else {
            return;
        };
        let around = self.tabs[i].desk_at(host).and_then(|d| d.client_of(of));
        let Some(around) = around else { return };
        if let Some(s) = sandbox {
            // It is one more policy of the document: everything that already looks at them obeys it.
            let headers = &mut response.head.headers.0;
            headers.push(("content-security-policy".into(), format!("sandbox {s}")));
            let c = self
                .service
                .fetcher
                .client_of(&response.head, Some(&around));
            who.client = c;
        }
        who.stranger = true;
        let its = site::of(&response.head.url);
        let rooms = &self.tabs[i].guests.rooms;
        let most = if all >= ALL_ROOMS { 1 } else { ROOMS };
        let known = rooms.iter().position(|r| r.site == its);
        let room = match known.or((rooms.len() >= most).then(|| rooms.len() - 1)) {
            Some(r) => r,
            None => {
                let post = self.post.clone();
                let made = Process::start(&self.program, self.service.clone(), move |what| {
                    post(Event::Page {
                        tab: id,
                        process: number,
                        what,
                    });
                });
                let Ok(process) = made else {
                    self.drop_guest(i, frame);
                    let error = Error::Cancelled;
                    return self.tabs[i].tell(host, frame, FromFrame::Failed { error });
                };
                self.tabs[i].guests.rooms.push(Room {
                    number,
                    site: its,
                    process,
                    next: 1,
                });
                self.tabs[i].guests.rooms.len() - 1
            }
        };
        let r = &mut self.tabs[i].guests.rooms[room];
        let place = (r.number, r.next);
        r.next += 1;
        let hook = self.hook(id, place);
        let tab = &mut self.tabs[i];
        tab.guests.rooms[room].process.add_guest(place.1).elsewhere = hook;
        if let Some(g) = tab.guests.called(frame) {
            (g.place, g.document, g.view) = (Some(place), document, None);
            (g.free, g.loaded, g.wheels) = (true, false, 0);
            g.touched = None;
        }
        if let Some(old) = old {
            tab.guests.empty(old);
            tab.tell(host, frame, FromFrame::Loading);
        }
        self.untie_lost(i);
        self.send_guest_views(i);
        let quiet = matches!(
            around.referrer,
            lb_net::ReferrerPolicy::NoReferrer | lb_net::ReferrerPolicy::SameOrigin
        );
        let within = Within {
            origin: match quiet {
                true => String::new(),
                false => around.origin.to_string(),
            },
            depth: who.parents.len().min(255) as u8,
            boxed,
        };
        let tab = &mut self.tabs[i];
        tab.send_at(place, ToPage::Within { within });
        let room = tab.guests.rooms.iter_mut().find(|r| r.number == place.0);
        if let Some(d) = room.and_then(|r| r.process.desk_of_mut(place.1)) {
            d.open_as(document, who, response, None, (0.0, 0.0), scripts);
        }
    }

    pub(crate) fn send_guest_views(&mut self, i: usize) {
        if !self.tabs[i].guests.all.is_empty() {
            let view = self.view_of(i);
            self.tabs[i].guest_views(view);
        }
    }

    /// The process of some frames has ended.
    pub(crate) fn room_gone(&mut self, i: usize, number: u64) {
        let guests = &mut self.tabs[i].guests;
        if let Some(r) = guests.rooms.iter_mut().find(|r| r.number == number) {
            eprintln!(
                "liminal-browser: se cerró el proceso de unos marcos ({})",
                r.process.ending()
            );
        }
        let lost: Vec<(Place, u64)> = (guests.all.iter())
            .filter(|g| g.place.is_some_and(|p| p.0 == number))
            .map(|g| (g.host, g.frame))
            .collect();
        for (host, frame) in lost {
            self.drop_guest(i, frame);
            let error = Error::Cancelled;
            self.tabs[i].tell(host, frame, FromFrame::Failed { error });
        }
        self.tabs[i].guests.rooms.retain(|r| r.number != number);
    }

    /// Something that a page inside another says. Only what it may say gets anywhere.
    pub(crate) fn guest_message(&mut self, i: usize, place: Place, m: ToShell) {
        let rooms = &mut self.tabs[i].guests.rooms;
        let room = rooms.iter_mut().find(|r| r.number == place.0);
        // One that has just gone can still be talking.
        let Some(desk) = room.and_then(|r| r.process.guests.get_mut(&place.1)) else {
            return;
        };
        let Err(m) = desk.handle(m) else { return };
        let Err(m) = self.between_frames(i, place, m) else {
            return;
        };
        let shown = i == self.active;
        let tab = &mut self.tabs[i];
        let Some(g) = tab.guests.at(place) else {
            return;
        };
        let (host, frame) = (g.host, g.frame);
        match m {
            ToShell::Picture {
                width,
                height,
                damage,
                pixels,
            } => {
                if !is_whole((width, height), &damage, pixels.0.len()) {
                    return self.room_gone(i, place.0);
                }
                // One at a time, or it would fill the page around.
                if std::mem::take(&mut g.free) {
                    let news = FromFrame::Picture {
                        width,
                        height,
                        damage,
                        pixels,
                    };
                    tab.tell(host, frame, news);
                }
            }
            ToShell::Progress { value } => {
                if value >= 1.0 && !std::mem::replace(&mut g.loaded, true) {
                    tab.tell(host, frame, FromFrame::Loaded);
                }
            }
            ToShell::Unused { input } => {
                if g.wheels > 0 && matches!(input, Input::Wheel { .. }) {
                    g.wheels -= 1;
                    tab.tell(host, frame, FromFrame::Unused { input });
                }
            }
            ToShell::Navigate {
                document,
                url,
                method,
                body,
                kind,
                new_tab: false,
                ..
            } => {
                if document == g.document {
                    self.lead(i, place, document, frame, (url, method, body, kind));
                }
            }
            ToShell::Ask {
                question: q @ (Question::OpenWindow { .. } | Question::Where { .. }),
            } => drop(self.between_windows(i, place, ToShell::Ask { question: q })),
            ToShell::Ask { question } => {
                let answer = match question {
                    Question::Confirm { .. } => Answer::Yes { yes: false },
                    _ => Answer::Text { text: None },
                };
                tab.send_at(place, ToPage::Answer { answer });
            }
            m @ (ToShell::Post { .. }
            | ToShell::Steer { .. }
            | ToShell::Raise { .. }
            | ToShell::Shut { .. }) => drop(self.between_windows(i, place, m)),
            m @ (ToShell::Navigate { new_tab: true, .. }
            | ToShell::PickFiles { .. }
            | ToShell::Clipboard { .. }
            | ToShell::Paste
            | ToShell::Console { .. }) => self.asked(i, place, m),
            m @ (ToShell::Cursor { .. } | ToShell::Hover { .. }) if shown => {
                self.asked(i, place, m)
            }
            // Neither the title nor the history nor the menu of the window are its business.
            _ => {}
        }
    }

    /// What pages and frames of different processes say to each other. The rest comes back.
    #[allow(clippy::result_large_err)]
    pub(crate) fn between_frames(
        &mut self,
        i: usize,
        from: Place,
        m: ToShell,
    ) -> Result<(), ToShell> {
        match m {
            ToShell::Settle {
                frame,
                document,
                scripts,
                sandbox,
                hole,
            } => {
                let g = self.tabs[i].guests.called(frame);
                let its = |g: &&mut Guest| (g.host, g.host_document) == (from, document);
                let Some(g) = g.filter(its).filter(|g| !g.settled) else {
                    return Ok(());
                };
                let may = |w: &str| match &sandbox {
                    Some(s) => s.split_ascii_whitespace().any(|x| x == w),
                    None => true,
                };
                (g.settled, g.scripts, g.hole) = (true, scripts, hole);
                g.boxed = !may("allow-top-navigation");
                g.sandbox = sandbox.map(|s| {
                    let word = |w: &&str| w.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
                    let all: Vec<&str> = s.split_ascii_whitespace().filter(word).take(30).collect();
                    all.join(" ")
                });
                self.open_guest(i, frame);
            }
            ToShell::Order { frame, order } => self.order(i, from, frame, order),
            ToShell::Send {
                document,
                peer,
                url,
                method,
                body,
                kind,
            } => self.send_frame(i, from, document, peer, (url, method, body, kind)),
            ToShell::Steer {
                document,
                peer,
                url,
            } if peer >= FRAMES => {
                if let Some(url) = url {
                    let get = (url, "GET".into(), Blob::default(), String::new());
                    self.send_frame(i, from, document, peer, get);
                }
            }
            ToShell::Post {
                document,
                peer,
                target,
                data,
            } if peer >= FRAMES => self.post_to_frame(i, (from, document), peer, &target, data),
            m => return Err(m),
        }
        Ok(())
    }

    fn order(&mut self, i: usize, from: Place, frame: u64, order: ToFrame) {
        let tab = &mut self.tabs[i];
        let real = |p: &Process| p.touched().is_some_and(|t| t.elapsed() < FRESH);
        let real = tab.process().is_some_and(real) && tab.acted(from);
        let Some(g) = tab.guests.called(frame).filter(|g| g.host == from) else {
            return;
        };
        let message = match order {
            ToFrame::Leave => return self.drop_guest(i, frame),
            ToFrame::Hole { hole } => {
                g.hole = hole;
                return self.send_guest_views(i);
            }
            ToFrame::Input { input } => {
                match input {
                    Input::Down { .. } | Input::Key { down: true, .. } if real => {
                        g.touched = Some(Instant::now());
                    }
                    Input::Wheel { .. } => g.wheels = (g.wheels + 1).min(100),
                    _ => {}
                }
                ToPage::Input { input }
            }
            ToFrame::Edit { edit } => ToPage::Edit { edit },
            ToFrame::Shown => {
                if std::mem::replace(&mut g.free, true) {
                    return;
                }
                ToPage::Shown
            }
        };
        if let Some(p) = g.place {
            tab.send_at(p, message);
        }
    }

    /// Asks for what a frame will show now, in the name of a document of `from`.
    fn lead(
        &mut self,
        i: usize,
        from: Place,
        document: u64,
        frame: u64,
        (url, method, body, kind): (Url, String, Blob, String),
    ) {
        let id = DOCUMENTS + self.number();
        let tab = &mut self.tabs[i];
        let by = tab.desk_at(from).and_then(|d| d.who(document));
        let (Some(by), Some(g)) = (by, tab.guests.called(frame)) else {
            return;
        };
        let (host, of) = (g.host, g.host_document);
        let r = Request::navigate(url);
        let mut headers = r.headers;
        let post = method.eq_ignore_ascii_case("POST");
        if post && !kind.is_empty() {
            headers.set("content-type", kind);
        }
        let f = Fetch {
            url: r.url,
            method: if post { "POST".into() } else { r.method },
            headers,
            body: if post { body } else { Blob::default() },
            destination: lb_net::Destination::Frame,
            mode: r.mode,
            credentials: r.credentials,
            redirect: r.redirect,
            cache: r.cache,
            referrer: None,
            nonce: String::new(),
            by: None,
        };
        if let Some(d) = tab.desk_at(host) {
            d.lead(id, of, frame, by, f);
        }
    }

    /// `target`, or `location` of another one.
    fn send_frame(
        &mut self,
        i: usize,
        from: Place,
        document: u64,
        peer: u64,
        what: (Url, String, Blob, String),
    ) {
        if !matches!(what.0.scheme(), "http" | "https") {
            return;
        }
        let tab = &mut self.tabs[i];
        if peer != PARENT && peer != TOP {
            if (tab.guests.called(peer)).is_some_and(|g| g.host == from && g.settled) {
                self.lead(i, from, document, peer, what);
            }
            return;
        }
        // What is around only moves if the person has just touched the frame.
        let acted = tab.acted(from);
        let Some(g) = tab.guests.at(from).filter(|g| acted && !g.boxed) else {
            return;
        };
        let host = g.host;
        match tab.guests.at(host).map(|h| h.frame) {
            Some(around) if peer == PARENT => self.lead(i, from, document, around, what),
            _ => {
                let (url, method, body, kind) = what;
                let form = (method, body.0, kind);
                self.page_navigates(i, from, document, url, form, false, false);
            }
        }
    }

    /// The document that one calls so.
    fn named(&mut self, i: usize, from: (Place, u64), peer: u64) -> Option<(Place, u64)> {
        let tab = &mut self.tabs[i];
        let first = tab.first();
        let top = tab.desk_at(first)?.document()?;
        match peer {
            TOP => tab.guests.at(from.0).map(|_| (first, top)),
            PARENT => tab.guests.at(from.0).map(|g| (g.host, g.host_document)),
            n => {
                let g = tab.guests.called(n).filter(|g| g.host == from.0);
                if let Some(g) = g {
                    return Some((g.place?, g.document));
                }
                let known = |x: &&(Place, u64, (Place, u64))| (x.0, x.1) == (from.0, n);
                tab.guests.names.iter().find(known).map(|x| x.2)
            }
        }
    }

    /// How the page of `to` calls a document of another process.
    fn name(&mut self, i: usize, to: Place, who: (Place, u64)) -> Option<u64> {
        let fresh = FRAMES + self.number();
        let tab = &mut self.tabs[i];
        let first = tab.first();
        let top = tab.desk_at(first).and_then(Desk::document);
        if let Some(g) = tab.guests.at(to) {
            if (g.host, g.host_document) == who {
                return Some(PARENT);
            }
            if who.0 == first && Some(who.1) == top {
                return Some(TOP);
            }
        }
        if let Some(g) = tab.guests.at(who.0)
            && (g.host, g.document) == (to, who.1)
        {
            return Some(g.frame);
        }
        let names = &mut tab.guests.names;
        if let Some(n) = names.iter().find(|n| n.0 == to && n.2 == who) {
            return Some(n.1);
        }
        if names.len() >= MAX_NAMES {
            return None;
        }
        names.push((to, fresh, who));
        Some(fresh)
    }

    fn post_to_frame(&mut self, i: usize, from: (Place, u64), peer: u64, target: &str, data: Blob) {
        let client =
            |t: &Tab, w: (Place, u64)| -> Option<Client> { t.desk_at(w.0)?.client_of(w.1) };
        let Some(sender) = client(&self.tabs[i], from) else {
            return;
        };
        let Some(to) = self.named(i, from, peer) else {
            return;
        };
        let Some(there) = client(&self.tabs[i], to) else {
            return;
        };
        let its = &there.origin;
        if target != "*" && (its.is_opaque() || its.to_string() != target) {
            return;
        }
        if !self.tabs[i].fits(to.0, data.0.len()) {
            return;
        }
        let Some(name) = self.name(i, to.0, from) else {
            return;
        };
        let m = ToPage::Posted {
            document: to.1,
            peer: name,
            origin: sender.origin.to_string(),
            data,
        };
        self.tabs[i].send_at(to.0, m);
    }

    /// Whether `what` came from a process of frames of this tab.
    pub(crate) fn said_by_room(&mut self, i: usize, number: u64, what: FromPage) {
        match what {
            FromPage::Guest(slot, m) => self.guest_message(i, (number, slot), m),
            // It has no page of its own: whoever speaks is not ours.
            FromPage::Message(_) | FromPage::Gone => self.room_gone(i, number),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_what_it_says() {
        let z = |x, y, w, h| (x, (y, (w, h)));
        assert!(is_whole((10, 10), &[z(0, 0, 10, 10)], 400));
        assert!(is_whole((10, 10), &[z(0, 0, 2, 2), z(8, 8, 2, 2)], 32));
        for (size, zone, bytes) in [
            ((10, 10), z(0, 0, 10, 10), 399),
            ((10, 10), z(1, 0, 10, 10), 400),
            ((10, 10), z(-1, 0, 10, 10), 400),
            ((10, 10), z(5, 5, -5, -5), 100),
            ((u32::MAX, 1), z(0, 0, 1, 1), 4),
            ((16_000, 16_000), z(0, 0, 1, 1), 4),
        ] {
            assert!(!is_whole(size, &[zone], bytes), "{size:?} {zone:?}");
        }
        assert!(!is_whole((9000, 9), &[z(0, 0, 1, 1); 2000], 8000));
    }

    #[test]
    fn a_page_does_not_choose_how_big_a_frame_is_drawn() {
        let around = View {
            width: 800.0,
            height: 600.0,
            scale: 2.0,
            zoom: 1.0,
            dark: true,
            reduced_motion: false,
            visible: true,
            focused: false,
        };
        for (width, height) in [
            (f32::NAN, f32::INFINITY),
            (1e30, 1e30),
            (-5.0, 0.0),
            (300.0, 1e9),
        ] {
            let hole = Hole {
                width,
                height,
                visible: true,
                focused: true,
            };
            let v = seen(hole, around);
            assert!(v.width >= 1.0 && v.height >= 1.0, "{v:?}");
            assert!(v.width * v.height * 4.0 <= MAX_PIXELS * 1.01, "{v:?}");
            assert!(v.dark && v.visible && !v.focused);
        }
    }
}
