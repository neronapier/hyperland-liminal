//! The browser: tabs, where each one goes and what the pages ask for. It knows nothing of Wayland, so the tests use it
//! as a person would.
use crate::{
    address::{self, Wanted},
    downloads::{self, Download, Progress, Status},
    guests::{Guests, Place},
    line::Line,
    pages, picker,
    process::{FromPage, Process, zones},
    profile::Profile,
    service::{Landed, Service, own_page},
    session::Session,
    texts::{T, t, with},
    theme::{Theme, Watcher},
    ui::Ui,
    windows::{Alone, Bond},
};
use lb_gfx::{Image, PixelRect, Pixmap};
use lb_net::{
    CacheMode, Cancel, Error, Request, Response, Security, Url, fetch::Opened, site,
    url::form_parse,
};
use lb_page::protocol::{Answer, Cursor, PickedFile, Question, ToPage, ToShell, View, Zone};
use lb_text::Fonts;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

const ZOOMS: [f32; 15] = [
    0.3, 0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.2, 1.33, 1.5, 1.7, 2.0, 2.4, 3.0, 5.0,
];
const MAX_ENTRIES: usize = 100;
/// Bytes of what a page keeps in one of them.
const MAX_STATE: usize = 2 << 20;
/// Changes are written to the disk after this long without more.
const SAVE: Duration = Duration::from_secs(3);

#[allow(clippy::large_enum_variant)]
pub enum Event {
    Page {
        tab: u64,
        process: u64,
        what: FromPage,
    },
    /// What a frame will show, if it is for another process.
    Landed {
        tab: u64,
        place: Place,
        landed: Box<Landed>,
    },
    Loaded {
        tab: u64,
        load: u64,
        result: Box<Result<Response, Error>>,
    },
    /// It was not a page, but a file to save.
    File {
        tab: Option<u64>,
        load: u64,
        opened: Box<Opened>,
        name: String,
    },
    Download {
        id: u64,
        progress: Progress,
    },
    /// To `Effect::Pick`, with its number.
    Picked(u64, std::io::Result<Vec<PathBuf>>),
    /// What was inside of them.
    PickedRead(u64, std::io::Result<Vec<PickedFile>>),
    /// What was in the clipboard.
    Pasted(String),
    /// It was launched again, perhaps with something to open.
    Open(String),
}

/// What has to be done outside: the window does it.
#[derive(Clone, PartialEq, Debug)]
pub enum Effect {
    Clipboard(String),
    /// The same, also as HTML.
    Formatted(String, String),
    /// What is in the clipboard has to come back in `App::paste`.
    Paste,
    Cursor(Cursor),
    Title(String),
    Fullscreen(bool),
    /// The window follows the mouse.
    Move,
    OpenFolder(PathBuf),
    /// The dialog to choose files. What is chosen comes back in `Event::Picked`.
    Pick(u64, picker::Wanted),
    Quit,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub url: Url,
    pub title: String,
    pub(crate) state: Option<String>,
    pub(crate) scroll: (f32, f32),
    /// Entries with the same one are the same document.
    pub(crate) document: u64,
}

/// How a navigation changes the history of the tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum How {
    New,
    Replace,
    /// To an entry that already exists.
    Entry(usize),
}

struct Load {
    id: u64,
    cancel: Cancel,
    how: How,
    url: Url,
    /// `https` was a supposition.
    guessed: bool,
}

pub struct Dialog {
    pub title: String,
    pub text: String,
    /// `prompt()`.
    pub field: Option<Line>,
    pub can_cancel: bool,
    pub accept: &'static str,
    pub what: DialogFor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DialogFor {
    Alert,
    Confirm,
    Prompt,
    ClearData,
    /// Of the browser, and with nobody waiting.
    Notice,
}

/// Who has asked for files. If it is not there any more when they have been chosen, nobody gets them.
struct Picking {
    number: u64,
    tab: u64,
    place: Place,
    document: u64,
    id: u64,
}

pub struct Tab {
    pub id: u64,
    process: Option<Process>,
    /// To tell the messages of the process from those of the one before.
    process_id: u64,
    pub(crate) guests: Guests,
    pub(crate) site: String,
    pub entries: Vec<Entry>,
    pub at: usize,
    load: Option<Load>,
    pub title: String,
    pub icon: Option<Arc<Image>>,
    pub progress: f32,
    pub security: Option<Arc<Security>>,
    pub crashed: bool,
    /// It was open the last time, and nobody has looked at it yet.
    pub asleep: bool,
    /// A page opened it, so a page can close it.
    pub(crate) by_page: bool,
    pub(crate) alone: Alone,
    pub zoom: f32,
    pub hover: String,
    pub dialog: Option<Dialog>,
    pub cursor: Cursor,
    pub pixels: Pixmap,
    /// It has drawn the document that it has now.
    pub drawn: bool,
    /// When what it shows was asked for.
    since: Instant,
    waiting_shown: bool,
    sent_view: Option<View>,
    /// What was being written in the address bar when leaving the tab.
    pub draft: Option<Line>,
}

impl Tab {
    pub fn url(&self) -> Option<&Url> {
        self.entries.get(self.at).map(|e| &e.url)
    }
    pub fn is_loading(&self) -> bool {
        self.load.is_some() || self.progress > 0.0 && self.progress < 1.0
    }
    pub fn shown_url(&self) -> Option<&Url> {
        self.load
            .as_ref()
            .filter(|l| l.how == How::New && self.entries.is_empty())
            .map(|l| &l.url)
            .or(self.url())
    }
    /// `None`: there is nothing to see yet.
    pub fn name(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        match self.shown_url() {
            Some(u) => crate::profile::short(&u.to_string()).to_string(),
            None => t(T::NewTab).into(),
        }
    }
    pub fn scroll(&self) -> (f32, f32) {
        self.entries.get(self.at).map_or((0.0, 0.0), |e| e.scroll)
    }
    pub(crate) fn process_number(&self) -> u64 {
        self.process_id
    }
    /// The processes of its frames.
    pub fn guest_processes(&self) -> Vec<u32> {
        self.guests.processes().map(Process::id).collect()
    }
    pub fn process(&self) -> Option<&Process> {
        self.process.as_ref()
    }
    pub(crate) fn process_mut(&mut self) -> Option<&mut Process> {
        self.process.as_mut()
    }
    pub(crate) fn send(&mut self, m: ToPage) {
        if let Some(p) = &mut self.process {
            p.send(m);
        }
    }
}

pub struct Setup {
    pub service: Arc<Service>,
    pub profile: Option<PathBuf>,
    pub fonts: Fonts,
    /// What is run for each page.
    pub program: PathBuf,
    pub theme: Theme,
    pub post: Arc<dyn Fn(Event) + Send + Sync>,
    /// Tells in the terminal what the pages write in their console and how long they take.
    pub tells: bool,
    /// The frames of other sites have a process of their own.
    pub apart: bool,
}

pub struct App {
    pub(crate) service: Arc<Service>,
    pub profile: Profile,
    pub theme: Theme,
    watcher: Option<Watcher>,
    pub(crate) program: PathBuf,
    tells: bool,
    pub(crate) apart: bool,
    pub(crate) post: Arc<dyn Fn(Event) + Send + Sync>,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub(crate) closed: Vec<Vec<Entry>>,
    pub(crate) session: Session,
    next: u64,
    pub downloads: Vec<Download>,
    downloads_folder: Option<PathBuf>,
    pub(crate) effects: Vec<Effect>,
    pub ui: Ui,
    pub(crate) focused: bool,
    pub(crate) visible: bool,
    pub(crate) fullscreen: bool,
    /// Parts of the page that have changed, in pixels of the page.
    pub(crate) page_damage: Vec<PixelRect>,
    save_at: Option<Instant>,
    picking: Option<Picking>,
    pub(crate) bonds: Vec<Bond>,
}

impl App {
    pub fn new(s: Setup) -> Self {
        Self {
            service: s.service,
            session: Session::new(s.profile.as_ref()),
            profile: Profile::load(s.profile),
            ui: Ui::new(&s.fonts),
            theme: s.theme,
            watcher: None,
            program: s.program,
            post: s.post,
            tells: s.tells,
            apart: s.apart,
            tabs: vec![],
            active: 0,
            closed: vec![],
            next: 1,
            downloads: vec![],
            downloads_folder: crate::store::downloads(),
            effects: vec![],
            focused: true,
            visible: true,
            fullscreen: false,
            page_damage: vec![],
            save_at: None,
            picking: None,
            bonds: vec![],
        }
    }

    /// Follows the colors of the system while it is open.
    pub fn follow_theme(&mut self) {
        self.watcher = Some(Watcher::new());
        self.look_at_theme();
    }

    pub fn look_at_theme(&mut self) {
        if let Some(theme) = self.watcher.as_mut().and_then(Watcher::changed)
            && theme != self.theme
        {
            self.theme = theme;
            self.send_views();
            // Its own pages carry the colors written inside.
            for i in 0..self.tabs.len() {
                if self.tabs[i].url().is_some_and(|u| u.scheme() == "liminal") {
                    self.reload_own(i);
                }
            }
        }
    }

    pub fn set_downloads_folder(&mut self, folder: PathBuf) {
        self.downloads_folder = Some(folder);
    }

    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub(crate) fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub(crate) fn find(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    // --- Tabs.

    /// `None`: the page with the bookmarks.
    pub fn new_tab(&mut self, url: Option<Url>, show: bool) -> usize {
        let i = self.empty_tab(show);
        match url {
            Some(u) => self.go(i, Request::navigate(u), How::New, false),
            None => {
                if self.active == i {
                    self.focus_address();
                }
                if let Ok(u) = pages::HOME.parse() {
                    self.go(i, Request::navigate(u), How::New, false);
                }
            }
        }
        i
    }

    /// At the end, and without showing it.
    pub(crate) fn sleeping_tab(&mut self, entries: Vec<Entry>, at: usize, zoom: f32) {
        self.active = self.tabs.len();
        let i = self.empty_tab(false);
        let near = |z: &&f32| (**z - zoom).abs() < 0.01;
        let t = &mut self.tabs[i];
        t.title.clone_from(&entries[at].title);
        t.zoom = ZOOMS.iter().find(near).copied().unwrap_or(1.0);
        (t.entries, t.at, t.asleep) = (entries, at, true);
    }

    pub(crate) fn empty_tab(&mut self, show: bool) -> usize {
        let id = self.number();
        let after = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(
            after,
            Tab {
                id,
                process: None,
                process_id: 0,
                guests: Guests::default(),
                site: String::new(),
                entries: vec![],
                at: 0,
                load: None,
                title: String::new(),
                icon: None,
                progress: 0.0,
                security: None,
                crashed: false,
                asleep: false,
                by_page: false,
                alone: Alone::No,
                zoom: 1.0,
                hover: String::new(),
                dialog: None,
                cursor: Cursor::Default,
                pixels: Pixmap::default(),
                drawn: false,
                since: Instant::now(),
                waiting_shown: false,
                sent_view: None,
                draft: None,
            },
        );
        if show || self.tabs.len() == 1 {
            self.show_tab(after);
        }
        after
    }

    pub fn show_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.leave_address();
        self.active = i;
        self.wake(i);
        self.send_views();
        self.enter_tab();
        self.changed();
        self.damage_page();
        self.tell_title();
    }

    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from < self.tabs.len() && to < self.tabs.len() && from != to {
            let t = self.tabs.remove(from);
            self.tabs.insert(to, t);
            self.active = to;
            self.changed();
        }
    }

    pub fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let opener = self.opener_of(self.tabs[i].id).filter(|_| i == self.active);
        let tab = self.tabs.remove(i);
        self.untie(|b| b.opener == tab.id || b.child == tab.id);
        if let Some(l) = &tab.load {
            l.cancel.cancel();
        }
        if tab.url().is_some_and(|u| u.scheme() != "liminal") {
            self.closed.push(tab.entries[..=tab.at].to_vec());
            let extra = self.closed.len().saturating_sub(20);
            self.closed.drain(..extra);
        }
        if self.tabs.is_empty() {
            self.effects.push(Effect::Quit);
            return;
        }
        let next = if let Some(o) = opener.and_then(|o| self.find(o)) {
            o
        } else if i < self.active {
            self.active - 1
        } else {
            self.active.min(self.tabs.len() - 1)
        };
        self.show_tab(next);
    }

    pub fn reopen_tab(&mut self) {
        let Some(entries) = self.closed.pop() else {
            return;
        };
        let Some(last) = entries.last().map(|e| e.url.clone()) else {
            return;
        };
        let i = self.new_tab(Some(last), true);
        let at = entries.len() - 1;
        self.tabs[i].entries = entries;
        self.tabs[i].at = at;
        if let Some(l) = &mut self.tabs[i].load {
            l.how = How::Entry(at);
        }
    }

    // --- Going to places.

    /// What was written in the bar.
    pub fn open_text(&mut self, text: &str, new_tab: bool) {
        let Some(wanted) = address::read(text) else {
            return;
        };
        let guessed = matches!(wanted, Wanted::Address { guessed: true, .. });
        let url = wanted.url().clone();
        let i = if new_tab {
            self.empty_tab(true)
        } else {
            self.active
        };
        self.leave_address();
        self.ui.focus_page();
        if let Some(t) = self.tabs.get_mut(i) {
            t.draft = None;
        }
        self.go(i, Request::navigate(url), How::New, guessed);
    }

    pub fn open(&mut self, url: Url) {
        self.go(self.active, Request::navigate(url), How::New, false);
    }

    /// Of the browser: from its menu, in a new tab unless this one is empty.
    pub fn open_own(&mut self, page: &str) {
        let Ok(url) = page.parse::<Url>() else { return };
        if let Some(i) = self.tabs.iter().position(|t| {
            t.url()
                .is_some_and(|u| u.path() == url.path() && u.scheme() == "liminal")
        }) {
            self.show_tab(i);
            self.reload_own(i);
            return;
        }
        let empty = self
            .tab()
            .is_some_and(|t| t.url().is_some_and(|u| u.to_string() == pages::HOME));
        if empty {
            self.open(url);
        } else {
            self.new_tab(Some(url), true);
        }
        self.ui.focus_page();
    }

    pub fn reload(&mut self, whole: bool) {
        let i = self.active;
        let Some(t) = self.tabs.get(i) else { return };
        let Some(url) = t.url().cloned() else { return };
        let at = t.at;
        let mut r = Request::navigate(url);
        r.cache = if whole {
            CacheMode::Reload
        } else {
            CacheMode::NoCache
        };
        self.go(i, r, How::Entry(at), false);
    }

    fn reload_own(&mut self, i: usize) {
        let t = &self.tabs[i];
        if let Some(u) = t.url().cloned() {
            let at = t.at;
            self.go(i, Request::navigate(u), How::Entry(at), false);
        }
    }

    pub fn stop(&mut self) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        if let Some(l) = t.load.take() {
            l.cancel.cancel();
        }
        t.send(ToPage::Stop);
        t.progress = 1.0;
    }

    pub fn can_go(&self, steps: i32) -> bool {
        self.tab().is_some_and(|t| {
            (t.at as i64 + i64::from(steps)) >= 0
                && (t.at as i64 + i64::from(steps)) < t.entries.len() as i64
        })
    }

    pub fn go_steps(&mut self, i: usize, steps: i32) {
        let Some(t) = self.tabs.get_mut(i) else {
            return;
        };
        let to = t.at as i64 + i64::from(steps);
        if to < 0 || to >= t.entries.len() as i64 || steps == 0 {
            return;
        }
        let to = to as usize;
        let e = t.entries[to].clone();
        if e.document == t.entries[t.at].document && t.process.is_some() && !t.crashed {
            t.at = to;
            t.send(ToPage::Traverse {
                url: e.url,
                state: e.state,
                scroll: e.scroll,
            });
            self.tell_title();
            return;
        }
        let mut r = Request::navigate(e.url);
        // As it was, if it is still kept.
        r.cache = CacheMode::ForceCache;
        self.go(i, r, How::Entry(to), false);
    }

    pub(crate) fn go(&mut self, i: usize, request: Request, how: How, guessed: bool) {
        let id = self.number();
        let Some(tab) = self.tabs.get_mut(i) else {
            return;
        };
        if let Some(l) = tab.load.take() {
            l.cancel.cancel();
        }
        let cancel = Cancel::default();
        let url = request.url.clone();
        tab.load = Some(Load {
            id,
            cancel: cancel.clone(),
            how,
            url: url.clone(),
            guessed,
        });
        tab.progress = 0.1;
        tab.since = Instant::now();
        let number = tab.id;
        if url.scheme() == "liminal" {
            let result = Ok(self.own(&url));
            self.loaded(number, id, result);
            return;
        }
        let (fetcher, post) = (self.service.fetcher.clone(), self.post.clone());
        self.service.spawn(move || {
            let result = match fetcher.open(request, &cancel) {
                Ok(o) => {
                    let kind = o
                        .head
                        .headers
                        .get("content-type")
                        .and_then(lb_net::mime::Mime::parse);
                    if downloads::is_file(&o.head, &kind.map(|k| k.essence).unwrap_or_default()) {
                        post(Event::File {
                            tab: Some(number),
                            load: id,
                            opened: Box::new(o),
                            name: String::new(),
                        });
                        return;
                    }
                    o.finish()
                }
                Err(e) => Err(e),
            };
            post(Event::Loaded {
                tab: number,
                load: id,
                result: Box::new(result),
            });
        });
    }

    fn own(&self, url: &Url) -> Response {
        let search = url
            .query()
            .and_then(|q| form_parse(q).into_iter().find(|p| p.0 == "q"))
            .map(|p| p.1)
            .unwrap_or_default();
        let html = match url.path().as_str() {
            "historial" => pages::history(&self.theme, &self.profile, &search),
            "marcadores" => pages::bookmarks(&self.theme, &self.profile),
            "descargas" => pages::downloads(&self.theme, &self.downloads),
            "nueva" => pages::home(&self.theme, &self.profile),
            _ => pages::failure(&self.theme, url, &Error::InvalidUrl),
        };
        own_page(url.clone(), html)
    }

    fn loaded(&mut self, tab: u64, load: u64, result: Result<Response, Error>) {
        let Some(i) = self.find(tab) else { return };
        let Some(l) = self.tabs[i].load.take_if(|l| l.id == load) else {
            return;
        };
        if let Err(e) = &result
            && l.guessed
            && matches!(e, Error::Refused | Error::Timeout)
        {
            // Nobody answers with encryption. It never happens if there is a certificate, even a bad one.
            let mut u = l.url.clone();
            u.set_protocol("http");
            self.go(i, Request::navigate(u), l.how, false);
            return;
        }
        let own = l.url.scheme() == "liminal";
        let (response, failed) = match result {
            Ok(r) => (r, false),
            Err(Error::Cancelled) => {
                self.tabs[i].progress = 1.0;
                return;
            }
            Err(e) => (
                own_page(l.url.clone(), pages::failure(&self.theme, &l.url, &e)),
                true,
            ),
        };
        let (response, failed) = match response.head.status {
            s if s >= 400 && response.body.is_empty() => {
                let url = response.head.url.clone();
                let page = pages::refused(&self.theme, &url, s);
                (own_page(url, page), true)
            }
            _ => (response, failed),
        };
        let mut url = response.head.url.clone();
        if url.fragment().is_none()
            && let Some(f) = l.url.fragment()
        {
            url.set_fragment(f);
        }
        let site = if own || failed {
            "liminal:".to_string()
        } else {
            site::of(&url)
        };
        let number = self.number();
        let tab = &mut self.tabs[i];
        tab.security = response.head.security.clone().filter(|_| !failed);
        let entry = Entry {
            url: url.clone(),
            title: String::new(),
            state: None,
            scroll: (0.0, 0.0),
            document: number,
        };
        let (state, scroll) = match l.how {
            How::Entry(to) if to < tab.entries.len() => {
                let old = tab.entries[to].document;
                let kept = (tab.entries[to].state.clone(), tab.entries[to].scroll);
                // Its neighbors of the same document still are.
                for e in tab.entries.iter_mut().filter(|e| e.document == old) {
                    e.document = number;
                }
                tab.entries[to].url = url.clone();
                tab.at = to;
                kept
            }
            How::Replace if !tab.entries.is_empty() => {
                let at = tab.at;
                tab.entries[at] = entry;
                (None, (0.0, 0.0))
            }
            _ => {
                tab.entries.truncate(tab.at + 1);
                tab.entries.push(entry);
                if tab.entries.len() > MAX_ENTRIES {
                    tab.entries.remove(0);
                }
                tab.at = tab.entries.len() - 1;
                (None, (0.0, 0.0))
            }
        };
        tab.title.clear();
        tab.icon = None;
        tab.hover.clear();
        // The new page only tells what is not this.
        tab.cursor = Cursor::Default;
        let shown = i == self.active && self.ui.over_page;
        tab.dialog = None;
        tab.progress = 0.3;
        tab.drawn = false;
        if shown {
            self.effects.push(Effect::Cursor(Cursor::Default));
        }
        if !failed {
            self.profile.visit(&url, "");
        }
        self.changed();
        let mut response = response;
        response.head.url = url;
        self.before_document(i, &response.head, failed || own);
        self.drop_guests(i);
        // A process does not see two sites, not even one after the other.
        if self.tabs[i].process.is_none() || self.tabs[i].crashed || self.tabs[i].site != site {
            self.start(i, site);
        }
        self.send_view(i);
        if self.opener_of(self.tabs[i].id).is_some() {
            self.tabs[i].send(ToPage::Opened);
        }
        let tab = &mut self.tabs[i];
        if let Some(p) = &mut tab.process {
            p.desk
                .open(number, response, state, scroll, !own && !failed);
        }
        if i == self.active {
            self.tell_title();
        }
        self.address_changed();
    }

    fn start(&mut self, i: usize, site: String) {
        let number = self.number();
        let (post, id) = (self.post.clone(), self.tabs[i].id);
        let made = Process::start(&self.program, self.service.clone(), move |what| {
            post(Event::Page {
                tab: id,
                process: number,
                what,
            });
        });
        let hook = self.hook(id, (number, 0));
        let tab = &mut self.tabs[i];
        tab.process_id = number;
        tab.site = site;
        tab.sent_view = None;
        tab.waiting_shown = false;
        tab.crashed = made.is_err();
        tab.process = made.ok();
        if let Some(p) = &mut tab.process {
            p.desk.elsewhere = hook;
        }
    }

    // --- What arrives from other threads.

    pub fn event(&mut self, e: Event) {
        match e {
            Event::Pasted(text) => self.paste(&text),
            Event::Picked(n, Ok(paths)) if !paths.is_empty() => {
                let post = self.post.clone();
                self.service
                    .spawn(move || post(Event::PickedRead(n, picker::read(&paths))));
            }
            Event::Picked(n, result) => {
                self.picked(n, result.map(|_| vec![]).map_err(|_| T::NoPicker));
            }
            Event::PickedRead(n, result) => self.picked(n, result.map_err(|_| T::NoFiles)),
            Event::Open(text) if text.trim().is_empty() => {
                self.new_tab(None, true);
            }
            Event::Open(text) => self.open_text(&text, true),
            Event::Loaded { tab, load, result } => self.loaded(tab, load, *result),
            Event::Landed { tab, place, landed } => self.landed(tab, place, *landed),
            Event::Page { tab, process, what } => {
                let Some(i) = self.find(tab) else { return };
                if self.tabs[i].guests.has(process) {
                    return self.said_by_room(i, process, what);
                }
                if self.tabs[i].process_id != process {
                    return;
                }
                match what {
                    // The process of a tab has only its page.
                    FromPage::Gone | FromPage::Guest(..) => self.gone(i),
                    FromPage::Message(m) => self.message(i, m),
                }
            }
            Event::File {
                tab,
                load,
                opened,
                name,
            } => {
                if let Some(i) = tab.and_then(|t| self.find(t)) {
                    let t = &mut self.tabs[i];
                    if t.load.take_if(|l| l.id == load).is_none() {
                        return;
                    }
                    t.progress = 1.0;
                    if !t.process.as_ref().is_none_or(Process::may_give_file) {
                        return;
                    }
                    // A tab that was opened only for this has nothing to show.
                    if t.entries.is_empty() && self.tabs.len() > 1 {
                        self.close_tab(i);
                    }
                }
                self.save_file(*opened, &name);
            }
            Event::Download { id, progress } => {
                let Some(d) = self.downloads.iter_mut().find(|d| d.id == id) else {
                    return;
                };
                match progress {
                    Progress::Started { path, total } => {
                        d.name = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        (d.path, d.total) = (Some(path), total);
                    }
                    Progress::Got(n) => d.got = n,
                    Progress::End(s) => {
                        d.status = s;
                        self.refresh_own("descargas");
                    }
                }
            }
        }
    }

    fn gone(&mut self, i: usize) {
        let id = self.tabs[i].id;
        self.untie(|b| b.opener == id);
        self.drop_guests(i);
        let t = &mut self.tabs[i];
        if let Some(mut p) = t.process.take() {
            eprintln!(
                "liminal-browser: se cerró el proceso de una página ({})",
                p.ending()
            );
        }
        t.crashed = true;
        t.dialog = None;
        t.progress = 1.0;
        t.pixels = Pixmap::default();
        self.damage_page();
    }

    pub(crate) fn message(&mut self, i: usize, m: ToShell) {
        let Some(p) = &mut self.tabs[i].process else {
            return;
        };
        let m = match p.desk.handle(m) {
            Ok(None) => return,
            Ok(Some(stored)) => {
                let from = self.tabs[i].id;
                for t in &mut self.tabs {
                    let same = t.id != from
                        && t.process
                            .as_ref()
                            .is_some_and(|p| p.desk.origin() == Some(&stored.origin));
                    if same {
                        t.send(stored.message.clone());
                    }
                }
                return;
            }
            Err(m) => m,
        };
        let first = (self.tabs[i].process_id, 0);
        let Err(m) = self.between_frames(i, first, m) else {
            return;
        };
        let Err(m) = self.between_windows(i, first, m) else {
            return;
        };
        self.asked(i, first, m);
    }

    /// What a page asks of the window, from the tab or, if it may, from one of its frames.
    pub(crate) fn asked(&mut self, i: usize, from: Place, m: ToShell) {
        let shown = i == self.active;
        let tab = &mut self.tabs[i];
        match m {
            ToShell::Frame {
                width,
                height,
                damage,
            } => self.frame(i, (width, height), &damage),
            ToShell::Title { title } => {
                let title: String = title.chars().take(500).collect();
                tab.title.clone_from(&title);
                let at = tab.at;
                if let Some(e) = tab.entries.get_mut(at) {
                    e.title.clone_from(&title);
                    let url = e.url.clone();
                    if self.tabs[i].site != "liminal:" {
                        self.profile.set_title(&url, &title);
                        self.changed();
                    }
                }
                if shown {
                    self.tell_title();
                }
            }
            ToShell::Icon { pixels } => {
                if pixels.0.len() == 32 * 32 * 4 {
                    // In memory it is blue, green, red and alpha; an image is the other way around and without
                    // multiplying.
                    let rgba = pixels
                        .0
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| {
                            let a = u32::from(p[3]).max(1);
                            let c = |v: u8| (u32::from(v) * 255 / a).min(255) as u8;
                            [c(p[2]), c(p[1]), c(p[0]), p[3]]
                        })
                        .collect();
                    tab.icon = Some(Arc::new(Image {
                        width: 32,
                        height: 32,
                        pixels: rgba,
                    }));
                }
            }
            ToShell::Progress { value } => {
                if tab.load.is_none() && value.is_finite() {
                    tab.progress = value.clamp(0.1, 1.0);
                    if self.tells && value >= 1.0 {
                        eprintln!("{}: {} ms", t(T::Loaded), tab.since.elapsed().as_millis());
                        tab.send(ToPage::Memory);
                    }
                    if shown && value >= 1.0 {
                        // Nothing moves any more: what is under the mouse may be something else.
                        self.point_again();
                    }
                }
            }
            ToShell::Cursor { cursor } => {
                tab.cursor = cursor;
                if shown && self.ui.over_page {
                    self.effects.push(Effect::Cursor(cursor));
                }
            }
            ToShell::Hover { url } => tab.hover = url.chars().take(2000).collect(),
            ToShell::ScrollAt { x, y } => {
                let at = tab.at;
                if let Some(e) = tab.entries.get_mut(at) {
                    e.scroll = (x, y);
                }
                self.changed();
            }
            ToShell::Entry {
                url,
                state,
                replace,
            } => {
                if state.as_ref().is_some_and(|s| s.len() > MAX_STATE) {
                    return;
                }
                // A page can only change its address inside its own origin.
                let Some(now) = tab.url() else { return };
                let same = url.origin() == now.origin() || url.equals_without_fragment(now);
                if !same || tab.load.is_some() && tab.entries.is_empty() {
                    return;
                }
                let old = &tab.entries[tab.at];
                let e = Entry {
                    url: url.clone(),
                    title: old.title.clone(),
                    state,
                    scroll: old.scroll,
                    document: old.document,
                };
                if replace {
                    let at = tab.at;
                    tab.entries[at] = e;
                } else {
                    tab.entries.truncate(tab.at + 1);
                    tab.entries.push(e);
                    if tab.entries.len() > MAX_ENTRIES {
                        tab.entries.remove(0);
                    }
                    tab.at = tab.entries.len() - 1;
                }
                self.address_changed();
                self.changed();
            }
            ToShell::Navigate {
                document,
                url,
                method,
                body,
                kind,
                replace,
                new_tab,
                ..
            } => {
                let form = (method, body.0, kind);
                self.page_navigates(i, from, document, url, form, replace, new_tab);
            }
            ToShell::Reload => {
                let at = tab.at;
                if let Some(u) = tab.url().cloned() {
                    let mut r = Request::navigate(u);
                    r.cache = CacheMode::NoCache;
                    self.go(i, r, How::Entry(at), false);
                }
            }
            ToShell::Go { steps } => self.go_steps(i, steps),
            ToShell::Clipboard { text, html } => {
                if shown && tab.acted(from) {
                    self.effects.push(if html.is_empty() {
                        Effect::Clipboard(text)
                    } else {
                        Effect::Formatted(text, html)
                    });
                }
            }
            ToShell::Paste => {
                // Only right after the person asked for it: a page must not read the clipboard by itself.
                let acted = shown && tab.acted(from);
                if acted && tab.process.as_mut().is_some_and(Process::may_paste) {
                    self.effects.push(Effect::Paste);
                }
            }
            ToShell::Menu {
                x,
                y,
                link,
                image,
                selection,
                editable,
            } => {
                if shown {
                    self.page_menu((x, y), link, image, selection, editable);
                }
            }
            ToShell::Found { current, total } => {
                if shown {
                    self.ui.found = Some((current, total));
                }
            }
            ToShell::Download { url, name } => {
                let may = |p: &Process| p.is_active() && p.may_give_file();
                if tab.process.as_ref().is_some_and(may) {
                    self.download(i, url, name);
                }
            }
            ToShell::PickFiles {
                id,
                document,
                accept,
                several,
            } => self.pick(i, from, (id, document), &accept, several),
            ToShell::Ask { question } => self.ask(i, question),
            ToShell::Caret { rect } => {
                if shown {
                    self.ui.page_caret = rect.map(|(x, (y, (w, h)))| lb_gfx::Rect::new(x, y, w, h));
                }
            }
            ToShell::Console { level, text } if self.tells => {
                let text: String = text.chars().take(2000).collect();
                eprintln!("[{level}] {}", text.replace(char::is_control, " "));
            }
            ToShell::Console { .. } | ToShell::Internal { .. } => {}
            // `Desk` has already dealt with the rest.
            _ => {}
        }
    }

    fn frame(&mut self, i: usize, size: (u32, u32), damage: &[Zone]) {
        let shown = i == self.active;
        let tab = &mut self.tabs[i];
        let Some(p) = &tab.process else { return };
        if !shown {
            // Nobody sees it: when it is seen again, it will be asked for whole.
            tab.waiting_shown = false;
            tab.send(ToPage::Shown);
            return;
        }
        let before = (tab.pixels.width, tab.pixels.height);
        let damage = &*zones(size, damage);
        if p.read_frame(size, damage, &mut tab.pixels).is_err() {
            // What it says of its own memory is not true.
            self.gone(i);
            return;
        }
        let first = !std::mem::replace(&mut tab.drawn, true);
        tab.waiting_shown = true;
        if first || before != size {
            self.damage_page();
            if first {
                if self.tells {
                    let ms = self.tabs[i].since.elapsed().as_millis();
                    eprintln!("{}: {ms} ms", t(T::Visible));
                }
                self.point_again();
            }
        } else {
            let all = damage.iter().map(|&(x, (y, (width, height)))| PixelRect {
                x,
                y,
                width,
                height,
            });
            self.page_damage.extend(all);
            if self.page_damage.len() > 4096 {
                self.damage_page();
            }
        }
    }

    /// What was drawn is on the screen: the page can make another frame.
    pub fn shown(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active)
            && std::mem::take(&mut t.waiting_shown)
        {
            t.send(ToPage::Shown);
        }
    }

    pub(crate) fn damage_page(&mut self) {
        self.page_damage = vec![PixelRect {
            x: 0,
            y: 0,
            width: i32::MAX / 4,
            height: i32::MAX / 4,
        }];
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn page_navigates(
        &mut self,
        i: usize,
        from: Place,
        document: u64,
        url: Url,
        (method, body, kind): (String, Arc<Vec<u8>>, String),
        replace: bool,
        new_tab: bool,
    ) {
        let tab = &mut self.tabs[i];
        let (own, active) = (tab.site == "liminal:", tab.acted(from));
        // A frame does not speak for the page it is in.
        let Some(client) = tab.desk_at(from).and_then(|d| d.client_of(document)) else {
            return;
        };
        let from_file = tab.site.starts_with("file:");
        match url.scheme() {
            "http" | "https" => {}
            "file" if from_file || own => {}
            "liminal" if own && active => {
                self.own_action(i, &url);
                return;
            }
            // Pages do not open the ones of the browser, nor `data:` in the bar: it is used to deceive.
            _ => return,
        }
        let mut r = Request::navigate(url);
        if method.eq_ignore_ascii_case("POST") {
            r.method = "POST".into();
            r.body = Arc::unwrap_or_clone(body);
            r.headers.set("content-type", kind);
        }
        // From one of ours it is as if the person had written it.
        r.client = (!own).then(|| Arc::new(client));
        if new_tab {
            // Without having touched the page, it is an advertisement.
            let process = self.tabs[i].process.as_mut();
            if active && process.is_some_and(Process::may_open_tab) {
                let n = self.new_tab(Some(r.url.clone()), !self.ui.ctrl);
                if let Some(l) = self.tabs[n].load.take() {
                    l.cancel.cancel();
                }
                self.go(n, r, How::New, false);
            }
            return;
        }
        // One that changes by itself does not leave the person without a way back.
        let how = if replace || !active && self.tabs[i].progress < 1.0 {
            How::Replace
        } else {
            How::New
        };
        self.go(i, r, how, false);
    }

    fn own_action(&mut self, i: usize, url: &Url) {
        let of = || Some(form_parse(url.query()?).into_iter().find(|p| p.0 == "u")?.1);
        match url.path().as_str() {
            "olvidar" => {
                if let Some(u) = of() {
                    self.profile.forget(&u);
                }
            }
            "quitar-marcador" => {
                if let Some(u) = of().filter(|u| self.profile.is_bookmarked(u)) {
                    self.profile.toggle_bookmark(&u, "");
                }
            }
            "carpeta" => {
                if let Some(f) = self.downloads_folder.clone() {
                    self.effects.push(Effect::OpenFolder(f));
                }
                return;
            }
            _ => {
                self.go(i, Request::navigate(url.clone()), How::New, false);
                return;
            }
        }
        self.changed();
        self.reload_own(i);
    }

    pub(crate) fn refresh_own(&mut self, page: &str) {
        for i in 0..self.tabs.len() {
            if self.tabs[i]
                .url()
                .is_some_and(|u| u.scheme() == "liminal" && u.path() == page)
            {
                self.reload_own(i);
            }
        }
    }

    // --- Questions.

    fn ask(&mut self, i: usize, q: Question) {
        let name = self.tabs[i]
            .url()
            .map(|u| u.host_and_port())
            .filter(|h| !h.is_empty());
        let title = with(
            T::SiteSays,
            &[&name.unwrap_or_else(|| t(T::LocalPage).into())],
        );
        let cut = |s: String| s.chars().take(2000).collect::<String>();
        let (text, field, what) = match q {
            Question::Alert { text } => (text, None, DialogFor::Alert),
            Question::Confirm { text } => (text, None, DialogFor::Confirm),
            Question::Prompt { text, value } => {
                let mut l = Line::new(&cut(value));
                l.select_all();
                (text, Some(l), DialogFor::Prompt)
            }
            _ => return,
        };
        self.tabs[i].dialog = Some(Dialog {
            title,
            text: cut(text),
            field,
            can_cancel: what != DialogFor::Alert,
            accept: t(T::Accept),
            what,
        });
        if i == self.active {
            self.ui.focus_dialog();
        }
    }

    pub fn ask_clear(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active)
            && t.dialog.is_none()
        {
            t.dialog = Some(Dialog {
                title: crate::texts::t(T::ClearAsk).into(),
                text: crate::texts::t(T::ClearHelp).into(),
                field: None,
                can_cancel: true,
                accept: crate::texts::t(T::Clear),
                what: DialogFor::ClearData,
            });
            self.ui.focus_dialog();
        }
    }

    pub fn answer(&mut self, yes: bool) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        let Some(d) = t.dialog.take() else { return };
        let answer = match d.what {
            DialogFor::Alert | DialogFor::Confirm => Answer::Yes { yes },
            DialogFor::Prompt => Answer::Text {
                text: d.field.filter(|_| yes).map(|l| l.text),
            },
            DialogFor::Notice => {
                self.ui.focus_page();
                return;
            }
            DialogFor::ClearData => {
                if yes {
                    self.profile.clear_history();
                    let _ = self.service.clear_data();
                    self.forget_session();
                    self.changed();
                    self.refresh_own("historial");
                    self.refresh_own("nueva");
                }
                self.ui.focus_page();
                return;
            }
        };
        t.send(ToPage::Answer { answer });
        self.ui.focus_page();
    }

    // --- Files for the pages.

    fn pick(
        &mut self,
        i: usize,
        place: Place,
        (id, document): (u64, u64),
        accept: &str,
        several: bool,
    ) {
        let (shown, number) = (i == self.active, self.number());
        let tab = &mut self.tabs[i];
        let who = tab.desk_at(place).and_then(|d| d.client_of(document));
        let may = shown && self.picking.is_none() && who.is_some() && tab.acted(place);
        let may = may && tab.process.as_mut().is_some_and(Process::may_pick);
        let Some(who) = who.filter(|_| may) else {
            tab.send_at(place, ToPage::Files { id, files: vec![] });
            return;
        };
        self.picking = Some(Picking {
            number,
            tab: tab.id,
            place,
            document,
            id,
        });
        let host = Some(who.url.host_and_port()).filter(|h| !h.is_empty());
        let host = host.unwrap_or_else(|| t(T::LocalPage).into());
        let (endings, kinds) = picker::accept(accept);
        let title = if several { T::PickFiles } else { T::PickFile };
        self.effects.push(Effect::Pick(
            number,
            picker::Wanted {
                title: with(title, &[&host]),
                several,
                endings,
                kinds,
            },
        ));
    }

    fn picked(&mut self, number: u64, result: Result<Vec<PickedFile>, T>) {
        let Some(who) = self.picking.take_if(|p| p.number == number) else {
            return;
        };
        let Some(i) = self.find(who.tab) else { return };
        let tab = &mut self.tabs[i];
        // They were chosen for one document: another one, even of the same site, does not get them.
        let there = tab.desk_at(who.place);
        if there.is_none_or(|d| d.client_of(who.document).is_none()) {
            return;
        }
        let files = result.unwrap_or_else(|why| {
            if tab.dialog.is_none() {
                tab.dialog = Some(Dialog {
                    title: t(T::NotSent).into(),
                    text: t(why).into(),
                    field: None,
                    can_cancel: false,
                    accept: t(T::Accept),
                    what: DialogFor::Notice,
                });
                if i == self.active {
                    self.ui.focus_dialog();
                }
            }
            vec![]
        });
        self.tabs[i].send_at(who.place, ToPage::Files { id: who.id, files });
    }

    // --- Downloads.

    pub fn download(&mut self, i: usize, url: Url, name: String) {
        if !matches!(url.scheme(), "http" | "https" | "data") {
            return;
        }
        // On behalf of a page, one of `data:` would not be let through, so that it cannot be shown in a tab. This one
        // is only saved, and has nobody to say who asks for it.
        let own = url.scheme() == "data";
        let mut r = Request::navigate(url);
        r.client = self
            .tabs
            .get(i)
            .filter(|_| !own)
            .and_then(|t| t.process.as_ref()?.desk.client().cloned())
            .map(Arc::new);
        let (fetcher, post) = (self.service.fetcher.clone(), self.post.clone());
        self.service.spawn(move || {
            if let Ok(o) = fetcher.open(r, &Cancel::default()) {
                post(Event::File {
                    tab: None,
                    load: 0,
                    opened: Box::new(o),
                    name,
                });
            }
        });
    }

    fn save_file(&mut self, opened: Opened, name: &str) {
        let Some(folder) = self.downloads_folder.clone() else {
            return;
        };
        let id = self.number();
        let name = downloads::file_name(&opened.head, name);
        let cancel = Cancel::default();
        self.downloads.push(Download {
            id,
            name: name.clone(),
            path: None,
            got: 0,
            total: None,
            status: Status::Running,
            cancel: cancel.clone(),
        });
        self.ui.show_downloads();
        let post = self.post.clone();
        let run = move || {
            downloads::save(opened, &name, &folder, &cancel, |progress| {
                post(Event::Download { id, progress })
            });
        };
        // With its own thread: one that takes an hour must not leave pages waiting.
        let _ = std::thread::Builder::new()
            .name("descarga".into())
            .spawn(run);
    }

    // --- How each page is seen.

    pub(crate) fn view_of(&self, i: usize) -> View {
        let r = self.page_rect();
        View {
            width: r.width.max(1.0),
            height: r.height.max(1.0),
            scale: self.ui.scale,
            zoom: self.tabs[i].zoom,
            dark: self.theme.dark,
            reduced_motion: false,
            visible: self.visible && i == self.active,
            focused: self.focused && i == self.active && self.ui.page_has_focus(),
        }
    }

    fn send_view(&mut self, i: usize) {
        let view = self.view_of(i);
        let t = &mut self.tabs[i];
        if t.process.is_none() || t.sent_view == Some(view) {
            return;
        }
        let was_hidden = t.sent_view.is_none_or(|v| !v.visible);
        t.sent_view = Some(view);
        t.send(ToPage::View { view });
        if !view.visible {
            // What is not seen takes no memory here.
            t.pixels = Pixmap::default();
        } else if was_hidden {
            // Also if nothing of it has been seen yet: its first drawing may have arrived when nobody was looking.
            t.send(ToPage::Shown);
            t.send(ToPage::Redraw);
        }
        self.send_guest_views(i);
    }

    pub(crate) fn send_views(&mut self) {
        for i in 0..self.tabs.len() {
            self.send_view(i);
        }
    }

    pub(crate) fn tell_page(&mut self, m: ToPage) {
        if let Some(t) = self.tabs.get_mut(self.active)
            && t.dialog.is_none()
        {
            t.send(m);
        }
    }

    pub fn zoom(&mut self, by: i32) {
        let Some(t) = self.tabs.get_mut(self.active) else {
            return;
        };
        let now = ZOOMS
            .iter()
            .position(|z| (*z - t.zoom).abs() < 0.01)
            .unwrap_or(5) as i32;
        let next = if by == 0 {
            5
        } else {
            (now + by).clamp(0, ZOOMS.len() as i32 - 1)
        };
        t.zoom = ZOOMS[next as usize];
        self.send_view(self.active);
    }

    pub fn toggle_bookmark(&mut self) {
        let Some((url, title)) = self
            .tab()
            .and_then(|t| Some((t.url()?.to_string(), t.title.clone())))
        else {
            return;
        };
        if !url.starts_with("liminal:") {
            self.profile.toggle_bookmark(&url, &title);
            self.changed();
            self.refresh_own("marcadores");
        }
    }

    pub(crate) fn tell_title(&mut self) {
        let name = self.tab().map(Tab::name).unwrap_or_default();
        self.effects
            .push(Effect::Title(format!("{name} - Liminal Browser")));
    }

    // --- The disk.

    fn changed(&mut self) {
        self.save_at.get_or_insert_with(|| Instant::now() + SAVE);
    }

    /// When it has to be called again, if nothing else happens.
    pub fn tick(&mut self) -> Option<Instant> {
        let due = |t: Option<Instant>| t.is_some_and(|t| t <= Instant::now());
        if due(self.save_at) || due(self.session.next()) {
            self.save();
        }
        self.save_at.into_iter().chain(self.session.next()).min()
    }

    pub fn save(&mut self) {
        self.save_at = None;
        self.save_session();
        for r in [self.profile.save(), self.service.save()] {
            if let Err(e) = r {
                eprintln!("liminal-browser: {e}");
            }
        }
    }
}
