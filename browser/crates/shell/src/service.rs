//! The network and the storage, on behalf of the pages. It is the only one that touches them, and it believes nothing of
//! what a page says about itself: who asks is known from the document that was sent to it.
use crate::bases::{Bases, Seat};
use lb_net::{
    Blocked, Cancel, Config, Credentials, Destination, Error, Fetcher, Head, Headers, Held, Mode,
    Origin, Request, Response, Url,
    csp::Policies,
    fetch::{Opened, allows_framing, escape_html},
    types::Client,
    ws::{Order, Said},
};
use lb_page::{
    data::{News, Order as DataOrder},
    protocol::{Answer, Fetch, Question, ToPage, ToShell},
    wire::Blob,
};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{Sender, channel},
    },
    time::Duration,
};

/// `localStorage` of one origin, in UTF-8 bytes.
const MAX_STORAGE: usize = 5 << 20;
/// Requests at the same time, of each page and, apart, of the window.
const WORKERS: usize = 32;
/// Those of one page that wait for their turn.
const MAX_WAITING: usize = 4000;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bytes of an answer that a page has not read yet. With more, its server waits.
const WINDOW: usize = 1 << 20;
/// What a page can say without anyone hearing it.
const MAX_UNSENT: usize = 128 << 20;
/// Answers that arrive little by little and sockets, in one page.
const MAX_FLOWS: usize = 200;

/// Something that a page has asked for.
#[derive(Clone, Default)]
struct Asked {
    cancel: Cancel,
    credit: Arc<Credit>,
    /// Of a WebSocket: what it has to do, and how much has been said and has not gone out.
    line: Option<(Sender<Order>, Arc<AtomicUsize>)>,
}

/// How much has been sent and not read.
#[derive(Default)]
struct Credit {
    unread: Mutex<usize>,
    read: Condvar,
}

impl Credit {
    /// Waits until there is room.
    fn take(&self, n: usize, cancel: &Cancel) -> Result<(), Error> {
        let mut u = lock(&self.unread);
        while *u > 0 && *u + n > WINDOW {
            cancel.check()?;
            u = self
                .read
                .wait_timeout(u, Duration::from_millis(100))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        cancel.check()?;
        *u += n;
        Ok(())
    }
    /// It is the page who says it: at most, that it has read everything.
    fn give(&self, n: usize) {
        let mut u = lock(&self.unread);
        *u = u.saturating_sub(n);
        self.read.notify_one();
    }
}

/// An answer in pieces. Whatever happens, the page is told of its end.
struct Flow {
    id: u64,
    reply: Arc<dyn Fn(ToPage) + Send + Sync>,
    asked: Arc<Mutex<HashMap<u64, Asked>>>,
    running: Arc<AtomicUsize>,
    end: Option<Error>,
}

impl Flow {
    fn run(mut self, opened: Opened, a: &Asked) {
        let (id, reply) = (self.id, self.reply.clone());
        self.end = opened
            .flow(|data| {
                a.credit.take(data.len(), &a.cancel)?;
                reply(ToPage::Piece {
                    id,
                    data: Blob(data.into()),
                });
                Ok(())
            })
            .err();
    }
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.running.fetch_sub(1, Ordering::Relaxed);
        lock(&self.asked).remove(&self.id);
        (self.reply)(ToPage::End {
            id: self.id,
            error: self.end.take(),
        });
    }
}

/// One policy of a page.
const MAX_POLICY: usize = 64 << 10;
/// Of one origin: they are looked for one by one.
const MAX_ITEMS: usize = 50_000;

type Job = Box<dyn FnOnce() + Send>;

/// Threads that end when there is nothing to do.
#[derive(Clone, Default)]
struct Workers(Arc<Mutex<Line>>);

#[derive(Default)]
struct Line {
    waiting: VecDeque<Job>,
    running: usize,
}

impl Workers {
    fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let mut w = lock(&self.0);
        w.waiting.push_back(Box::new(job));
        if w.running >= WORKERS {
            return;
        }
        let workers = self.0.clone();
        let started = std::thread::Builder::new()
            .name("red".into())
            .spawn(move || {
                loop {
                    let job = {
                        let mut w = lock(&workers);
                        match w.waiting.pop_front() {
                            Some(j) => j,
                            None => {
                                w.running -= 1;
                                return;
                            }
                        }
                    };
                    // One that fails must not take the thread, and with it the count, away.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            });
        if started.is_ok() {
            w.running += 1;
        }
    }
}

pub struct Service {
    pub fetcher: Arc<Fetcher>,
    workers: Workers,
    storage: Mutex<Storage>,
    bases: Bases,
}

#[derive(Default)]
struct Storage {
    folder: Option<PathBuf>,
    origins: HashMap<String, Items>,
}

#[derive(Default)]
struct Items {
    items: Vec<(String, String)>,
    changed: bool,
}

/// One file for each origin, with a name that says nothing strange to the disk.
fn file_name(origin: &str) -> String {
    let safe: String = origin
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' => char::from(b).to_string(),
            _ => format!("_{b:02x}"),
        })
        .collect();
    format!("{}.json", &safe[..safe.len().min(200)])
}

impl Storage {
    fn of(&mut self, origin: &str) -> &mut Items {
        let folder = &self.folder;
        self.origins.entry(origin.into()).or_insert_with(|| {
            let items = folder
                .as_ref()
                .and_then(|f| std::fs::read(f.join(file_name(origin))).ok())
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default();
            Items {
                items,
                changed: false,
            }
        })
    }
}

impl Service {
    pub fn new(config: Config) -> lb_net::Result<Arc<Self>> {
        let folder = config.profile.as_ref().map(|p| p.join("almacen"));
        let bases = Bases::new(config.profile.as_ref().map(|p| p.join("bases")));
        Ok(Arc::new(Self {
            fetcher: Fetcher::new(config)?,
            workers: Workers::default(),
            bases,
            storage: Mutex::new(Storage {
                folder,
                origins: HashMap::new(),
            }),
        }))
    }

    pub fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        self.workers.spawn(job);
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.fetcher.save()?;
        let mut s = lock(&self.storage);
        let Some(folder) = s.folder.clone() else {
            return Ok(());
        };
        for (origin, items) in s.origins.iter_mut().filter(|o| o.1.changed) {
            let path = folder.join(file_name(origin));
            if items.items.is_empty() {
                let _ = std::fs::remove_file(path);
            } else {
                crate::store::write(&path, &serde_json::to_vec(&items.items)?)?;
            }
            items.changed = false;
        }
        Ok(())
    }

    pub fn clear_data(&self) -> std::io::Result<()> {
        let mut s = lock(&self.storage);
        s.origins.clear();
        if let Some(f) = &s.folder
            && f.exists()
        {
            std::fs::remove_dir_all(f)?;
        }
        drop(s);
        self.bases.clear()?;
        self.fetcher.clear_data()
    }
}

/// What the main process knows of the document that a page process has now, and what it may do in its name.
pub struct Desk {
    service: Arc<Service>,
    reply: Arc<dyn Fn(ToPage) + Send + Sync>,
    document: Option<(u64, Inner)>,
    /// Who opens in another process the frames of other sites. Without it, they stay in this one.
    pub(crate) elsewhere: Option<Arc<dyn Fn(Landed) + Send + Sync>>,
    /// Those of its `<iframe>`, by the number of the request that brought them.
    frames: Arc<Mutex<HashMap<u64, Inner>>>,
    /// The documents that use databases.
    seats: HashMap<u64, Seat>,
    asked: Arc<Mutex<HashMap<u64, Asked>>>,
    flows: Arc<AtomicUsize>,
    /// Its script is stopped until the answer to one arrives: there cannot be two.
    stopped: Arc<AtomicBool>,
    /// Its own, so that one that waits for a server that does not answer does not leave the others without network.
    workers: Workers,
}

/// What a frame will show, when the page that has it does not get it as an answer.
pub struct Landed {
    /// The document that has the frame.
    pub(crate) document: u64,
    /// The number of its request.
    pub(crate) id: u64,
    /// The one that was already in another process and goes to another place.
    pub(crate) frame: Option<u64>,
    /// It is for the process that has the frame, that already counts it among its own.
    pub(crate) stays: bool,
    pub(crate) result: Result<(Inner, Response), Error>,
}

/// The document of an `<iframe>`.
#[derive(Clone)]
pub(crate) struct Inner {
    pub(crate) client: Client,
    /// It is of another site than the tab, or it is in a sandbox: the process that has it is not its own, so it gets
    /// nothing that is of the user, neither cookies nor what is stored.
    pub(crate) stranger: bool,
    /// From the closest one to the tab.
    pub(crate) parents: Vec<Url>,
}

/// In one page, at any depth.
const MAX_FRAMES: usize = 200;

/// A change in a `localStorage`, that the other pages of the same origin have to know.
pub struct Stored {
    pub origin: Origin,
    pub message: ToPage,
}

impl Desk {
    pub fn new(service: Arc<Service>, reply: Arc<dyn Fn(ToPage) + Send + Sync>) -> Self {
        Self {
            service,
            reply,
            document: None,
            elsewhere: None,
            frames: Arc::default(),
            seats: HashMap::new(),
            asked: Arc::default(),
            flows: Arc::default(),
            stopped: Arc::default(),
            workers: Workers::default(),
        }
    }

    pub fn service(&self) -> &Arc<Service> {
        &self.service
    }

    pub fn origin(&self) -> Option<&Origin> {
        self.document.as_ref().map(|d| &d.1.client.origin)
    }

    pub fn document(&self) -> Option<u64> {
        self.document.as_ref().map(|d| d.0)
    }

    pub fn client(&self) -> Option<&Client> {
        self.document.as_ref().map(|d| &d.1.client)
    }

    /// Gives the process a document. From now on, whatever it asks is asked by this one.
    pub fn open(
        &mut self,
        id: u64,
        response: Response,
        state: Option<String>,
        scroll: (f32, f32),
        scripts: bool,
    ) {
        let client = self.service.fetcher.client_of(&response.head, None);
        let who = Inner {
            client,
            stranger: false,
            parents: vec![],
        };
        self.open_as(id, who, response, state, scroll, scripts);
    }

    /// The same, already knowing who it is.
    pub(crate) fn open_as(
        &mut self,
        id: u64,
        who: Inner,
        response: Response,
        state: Option<String>,
        scroll: (f32, f32),
        scripts: bool,
    ) {
        self.cancel_all();
        self.frames = Arc::default();
        self.seats.clear();
        let runs = who.client.policies.sandbox_allows("allow-scripts");
        self.document = Some((id, who));
        (self.reply)(ToPage::Open {
            document: id,
            head: response.head,
            body: Blob(response.body),
            state,
            scroll,
            scripts: scripts && runs,
        });
    }

    pub fn cancel_all(&self) {
        for (_, a) in lock(&self.asked).drain() {
            a.cancel.cancel();
        }
    }

    /// `None`: it was something for the network or the storage. The rest is for the window.
    // It is not an error, but what is left for another: it is not kept anywhere.
    #[allow(clippy::result_large_err)]
    pub fn handle(&mut self, message: ToShell) -> Result<Option<Stored>, ToShell> {
        match message {
            ToShell::Fetch {
                id,
                document,
                fetch,
            } => {
                let reply = self.reply.clone();
                let answer = move |result| reply(ToPage::Reply { id, result });
                match self.who(document) {
                    Some(d) if fetch.destination == Destination::Frame => {
                        let by = fetch.by.filter(|n| *n != document);
                        match by.map(|n| self.who(n)) {
                            Some(None) => answer(Err(Error::Cancelled)),
                            by => self.fetch_frame(id, document, fetch, d, by.flatten(), None),
                        }
                    }
                    Some(d) => self.fetch(Some(id), request(fetch, &d), answer),
                    None => answer(Err(Error::Cancelled)),
                }
            }
            ToShell::Flow {
                id,
                document,
                fetch,
            } => match self.who(document) {
                Some(d) if fetch.destination != Destination::Frame => {
                    self.fetch_flow(id, request(fetch, &d));
                }
                _ => (self.reply)(ToPage::Reply {
                    id,
                    result: Err(Error::Cancelled),
                }),
            },
            ToShell::Cancel { id } => {
                if let Some(a) = lock(&self.asked).remove(&id) {
                    a.cancel.cancel();
                }
            }
            ToShell::Socket {
                id,
                document,
                url,
                protocols,
            } => self.socket(id, self.who(document), url, protocols),
            ToShell::Say { id, text, data } => {
                let mut all = lock(&self.asked);
                let Some((line, unsent)) = all.get(&id).and_then(|a| a.line.as_ref()) else {
                    return Ok(None);
                };
                let (data, n) = (data.0.clone(), data.0.len());
                let full = unsent.fetch_add(n, Ordering::Relaxed) + n > MAX_UNSENT;
                let big = n > lb_net::ws::MAX_MESSAGE;
                if full || big || line.send(Order::Send { text, data }).is_err() {
                    all.remove(&id).inspect(|a| a.cancel.cancel());
                }
            }
            ToShell::Hang { id, code, reason } => {
                let mut all = lock(&self.asked);
                let code = code.filter(|c| lb_net::ws::is_real_code(*c));
                match all.get(&id).map(|a| &a.line) {
                    Some(Some((line, _))) => drop(line.send(Order::Close { code, reason })),
                    // It had not connected yet.
                    Some(None) => drop(all.remove(&id).inspect(|a| a.cancel.cancel())),
                    None => {}
                }
            }
            ToShell::Taken { id, bytes } => {
                if let Some(a) = lock(&self.asked).get(&id) {
                    a.credit.give(bytes as usize);
                }
            }
            ToShell::Policy { document, text } => self.change(document, |c| {
                // One that is not understood whole does not let anything through.
                let text = match text.len() > MAX_POLICY {
                    true => "default-src 'none'".into(),
                    false => text,
                };
                let mut p = Policies::clone(&c.policies);
                p.add(&text, true);
                c.policies = Arc::new(p);
            }),
            ToShell::Referrer { document, policy } => {
                self.change(document, |c| c.referrer = policy)
            }
            ToShell::Apart { document, of } => {
                if let Some(mut d) = self.who(of) {
                    d.stranger = true;
                    d.client.origin = Origin::new_opaque();
                    let mut all = lock(&self.frames);
                    if all.len() < MAX_FRAMES || all.contains_key(&document) {
                        all.insert(document, d);
                    }
                }
            }
            ToShell::Data {
                document,
                conn,
                order,
            } => self.data(document, conn, order),
            ToShell::Gone { document } => {
                self.seats.remove(&document);
                lock(&self.frames).remove(&document);
            }
            ToShell::SetCookie { document, text } => {
                if let Some(d) = self.who(document).filter(|d| !d.stranger) {
                    self.service.fetcher.set_script_cookie(&d.client, &text);
                }
            }
            ToShell::Store {
                document,
                key,
                value,
            } => {
                let d = self.who(document).filter(|d| !d.stranger);
                return Ok(d.and_then(|d| self.store(&d.client, key, value)));
            }
            ToShell::Ask { question } => {
                let answer = match question {
                    Question::Cookies { document } => Answer::Text {
                        text: self
                            .who(document)
                            .filter(|d| !d.stranger)
                            .map(|d| self.service.fetcher.script_cookies(&d.client)),
                    },
                    Question::Storage { document } => Answer::Items {
                        items: match self
                            .who(document)
                            .filter(|d| !d.stranger && !d.client.origin.is_opaque())
                        {
                            Some(d) => lock(&self.service.storage)
                                .of(&d.client.origin.to_string())
                                .items
                                .clone(),
                            None => vec![],
                        },
                    },
                    Question::Fetch { document, fetch } => {
                        let (reply, stopped) = (self.reply.clone(), self.stopped.clone());
                        if stopped.swap(true, Ordering::Relaxed) {
                            return Ok(None);
                        }
                        let answer = move |result| {
                            stopped.store(false, Ordering::Relaxed);
                            reply(ToPage::Answer {
                                answer: Answer::Fetched { result },
                            })
                        };
                        match self.who(document) {
                            Some(d) => self.fetch(None, request(fetch, &d), answer),
                            None => answer(Err(Error::Cancelled)),
                        }
                        return Ok(None);
                    }
                    q => return Err(ToShell::Ask { question: q }),
                };
                (self.reply)(ToPage::Answer { answer });
            }
            other => return Err(other),
        }
        Ok(None)
    }

    fn data(&mut self, document: u64, conn: u64, order: DataOrder) {
        let refuse = |error: &str| {
            (self.reply)(ToPage::Data {
                conn,
                news: News::Failed {
                    request: conn,
                    error: error.into(),
                },
            });
        };
        let Some(d) = self.who(document) else {
            return refuse("InvalidStateError");
        };
        if let std::collections::hash_map::Entry::Vacant(v) = self.seats.entry(document) {
            // Another site inside the page has its own, that nobody else sees and that goes with it.
            let own = !d.stranger && !d.client.origin.is_opaque();
            let folder = own.then(|| file_name(&d.client.origin.to_string()));
            let folder = folder.as_deref().map(|f| f.trim_end_matches(".json"));
            match self.service.bases.sit(folder, self.reply.clone()) {
                Ok(s) => drop(v.insert(s)),
                Err(_) => return refuse("UnknownError"),
            }
        }
        if !self.seats[&document].order(conn, order) {
            // What is lost would leave the page waiting: it is better that it begins again.
            self.seats.remove(&document);
            refuse("QuotaExceededError");
        }
    }

    /// Who a document of this process is, also if it is that of a frame.
    pub fn client_of(&self, document: u64) -> Option<Client> {
        self.who(document).map(|d| d.client)
    }

    /// The document that says it is `id`, if this process has it.
    pub(crate) fn who(&self, id: u64) -> Option<Inner> {
        match &self.document {
            Some((n, d)) if *n == id => Some(d.clone()),
            _ => lock(&self.frames).get(&id).cloned(),
        }
    }

    fn change(&mut self, id: u64, f: impl FnOnce(&mut Client)) {
        match &mut self.document {
            Some((n, d)) if *n == id => f(&mut d.client),
            _ => {
                if let Some(d) = lock(&self.frames).get_mut(&id) {
                    f(&mut d.client);
                }
            }
        }
    }

    /// What an `<iframe>` of `of` will show. From its answer on, there is one more document that can ask.
    fn fetch_frame(
        &self,
        id: u64,
        document: u64,
        f: Fetch,
        of: Inner,
        by: Option<Inner>,
        frame: Option<u64>,
    ) {
        let (reply, elsewhere) = (self.reply.clone(), self.elsewhere.clone());
        let taken = Arc::new(AtomicBool::new(false));
        let (took, hook) = (taken.clone(), elsewhere.clone());
        let answer = move |result: Result<(Head, Blob), Error>| match (frame, hook) {
            _ if taken.load(Ordering::Relaxed) => {}
            (Some(_), Some(tell)) => {
                let l = Landed {
                    document,
                    id,
                    frame,
                    result: Err(result.err().unwrap_or(Error::Cancelled)),
                    stays: false,
                };
                // This can be the thread of the window, that is who has to hear it.
                let _ = std::thread::Builder::new().spawn(move || tell(l));
            }
            _ => reply(ToPage::Reply { id, result }),
        };
        let own = self.client().map(|c| c.url.clone());
        let parent = of.client.clone();
        let apart = of.stranger;
        let credentials = f.credentials;
        let mut r = request(f, by.as_ref().unwrap_or(&of));
        r.mode = Mode::Navigate;
        if let Some(c) = by.map(|b| b.client) {
            // Whoever sends it is who asks, with the cookies that go from one site to another; but the rules about what
            // can be inside are those of the page around.
            if !allowed(&of.client, &r.url, false) {
                return answer(Err(Error::Blocked(Blocked::Csp)));
            }
            r.client = Some(Arc::new(Client {
                policies: Arc::default(),
                ..c
            }));
            r.credentials = if apart {
                Credentials::Omit
            } else {
                credentials
            };
        }
        let foreign = move |u: &Url| apart || !lb_net::site::is_same_site(u, &parent.top);
        if foreign(&r.url) {
            r.credentials = Credentials::Omit;
        }
        let with = r.credentials != Credentials::Omit;
        let (fetcher, frames) = (self.service.fetcher.clone(), self.frames.clone());
        let again = Request {
            method: "GET".into(),
            body: vec![],
            headers: Headers::default(),
            ..r.clone()
        };
        let parents: Vec<Url> = std::iter::once(of.client.url.clone())
            .chain(of.parents)
            .collect();
        let parent = of.client;
        self.fetch_then(
            Some(id),
            r,
            move |fetcher2, first, cancel| {
                let mut out = first?;
                // It ended up in another site: what was asked for with the cookies of the user is not for this process.
                if with && foreign(&out.head.url) {
                    let url = out.head.url.clone();
                    out = fetcher2.fetch(
                        Request {
                            url,
                            credentials: Credentials::Omit,
                            ..again
                        },
                        cancel,
                    )?;
                }
                let stranger = foreign(&out.head.url) || out.head.url.origin().is_opaque();
                if !allowed(&parent, &out.head.url, true) {
                    return Err(Error::Blocked(Blocked::Csp));
                }
                let client = fetcher.client_of(&out.head, Some(&parent));
                if !allows_framing(&out.head, &client, &parents) {
                    return Err(Error::Blocked(Blocked::Framing));
                }
                let who = Inner {
                    client,
                    stranger,
                    parents,
                };
                let url = &out.head.url;
                let away = elsewhere.is_some()
                    && matches!(url.scheme(), "http" | "https")
                    && own.is_some_and(|o| !lb_net::site::is_same_site(url, &o));
                if !away {
                    let mut all = lock(&frames);
                    if all.len() >= MAX_FRAMES {
                        return Err(Error::Cancelled);
                    }
                    all.insert(id, who.clone());
                }
                let Some(tell) = elsewhere.filter(|_| away || frame.is_some()) else {
                    return Ok(out);
                };
                took.store(true, Ordering::Relaxed);
                tell(Landed {
                    document,
                    id,
                    frame,
                    result: Ok((who, out)),
                    stays: !away,
                });
                Err(Error::Cancelled)
            },
            answer,
        );
    }

    /// Takes to another place a frame of `document` that is in another process, in the name of `by`.
    pub(crate) fn lead(&self, id: u64, document: u64, frame: u64, by: Inner, f: Fetch) {
        if let Some(of) = self.who(document) {
            self.fetch_frame(id, document, f, of, Some(by), Some(frame));
        }
    }

    fn fetch(
        &self,
        id: Option<u64>,
        request: Request,
        answer: impl FnOnce(Result<(Head, Blob), Error>) + Send + 'static,
    ) {
        self.fetch_then(id, request, |_, r, _| r, answer);
    }

    /// Remembers what is being asked for. `None`: there is too much, or that number is already taken.
    fn note(&self, id: Option<u64>) -> Option<Asked> {
        let new = Asked::default();
        if let Some(id) = id {
            let mut a = lock(&self.asked);
            if a.len() >= MAX_WAITING || a.contains_key(&id) {
                return None;
            }
            a.insert(id, new.clone());
        }
        Some(new)
    }

    fn socket(&self, id: u64, who: Option<Inner>, url: Url, protocols: Vec<String>) {
        let (reply, running) = (self.reply.clone(), self.flows.clone());
        let closed = move |error| ToPage::Closed {
            id,
            code: 1006,
            reason: String::new(),
            clean: false,
            error,
        };
        let (Some(who), Some(a)) = (who, self.note(Some(id))) else {
            return reply(closed(Some(Error::Cancelled)));
        };
        let (fetcher, asked) = (self.service.fetcher.clone(), self.asked.clone());
        self.workers.spawn(move || {
            let gone = |e| {
                lock(&asked).remove(&id);
                reply(closed(Some(e)));
            };
            if running.load(Ordering::Relaxed) >= MAX_FLOWS {
                return gone(Error::TooBig);
            }
            let client = Arc::new(who.client);
            let s = match fetcher.socket(client, url, !who.stranger, &protocols, &a.cancel) {
                Ok(s) => s,
                Err(e) => return gone(e),
            };
            let (line, orders) = channel();
            let unsent = Arc::new(AtomicUsize::new(0));
            let line = Some((line, unsent.clone()));
            let there = lock(&asked).get_mut(&id).map(|a| a.line = line);
            if there.is_none() {
                return gone(Error::Cancelled);
            }
            running.fetch_add(1, Ordering::Relaxed);
            let (reply, asked, count) = (reply.clone(), asked.clone(), running.clone());
            let made = std::thread::Builder::new()
                .name("socket".into())
                .stack_size(256 << 10)
                .spawn(move || {
                    let protocol = s.protocol.clone();
                    reply(ToPage::Connected { id, protocol });
                    let mut held = Held::new(fetcher);
                    let say = move |m| {
                        reply(match m {
                            Said::Message { text, data } => {
                                a.credit.take(data.len(), &a.cancel)?;
                                let data = Blob(data.into());
                                ToPage::Message { id, text, data }
                            }
                            Said::Sent(n) => {
                                unsent.fetch_sub(n, Ordering::Relaxed);
                                let bytes = u32::try_from(n).unwrap_or(u32::MAX);
                                ToPage::Sent { id, bytes }
                            }
                            Said::Closed {
                                code,
                                reason,
                                clean,
                            } => {
                                lock(&asked).remove(&id);
                                running.fetch_sub(1, Ordering::Relaxed);
                                ToPage::Closed {
                                    id,
                                    code,
                                    reason,
                                    clean,
                                    error: None,
                                }
                            }
                        });
                        Ok(())
                    };
                    s.run(orders, move |n| held.set(n), say);
                });
            if made.is_err() {
                count.fetch_sub(1, Ordering::Relaxed);
                gone(Error::Offline);
            }
        });
    }

    /// Answers with `Head`, `Piece` and `End`; or with `Reply`, if it has to be whole.
    fn fetch_flow(&self, id: u64, request: Request) {
        let (reply, running) = (self.reply.clone(), self.flows.clone());
        let Some(a) = self.note(Some(id)) else {
            return reply(ToPage::Reply {
                id,
                result: Err(Error::Cancelled),
            });
        };
        let (fetcher, asked) = (self.service.fetcher.clone(), self.asked.clone());
        self.workers.spawn(move || {
            let opened = (a.cancel.check()).and_then(|()| fetcher.open_flow(request, &a.cancel));
            let opened = match opened {
                Ok(o) if o.can_flow() && running.load(Ordering::Relaxed) < MAX_FLOWS => o,
                other => {
                    let result = other.and_then(Opened::finish);
                    lock(&asked).remove(&id);
                    return reply(ToPage::Reply {
                        id,
                        result: result.map(|r| (r.head, Blob(r.body))),
                    });
                }
            };
            running.fetch_add(1, Ordering::Relaxed);
            reply(ToPage::Head {
                id,
                head: opened.head.clone(),
            });
            let flow = Flow {
                id,
                reply,
                asked,
                running,
                // For whoever drops it without running it.
                end: Some(Error::Cancelled),
            };
            // With its own thread: one that lasts for hours must not take the place of an image.
            let _ = std::thread::Builder::new()
                .name("flujo".into())
                .stack_size(256 << 10)
                .spawn(move || flow.run(opened, &a));
        });
    }

    fn fetch_then(
        &self,
        id: Option<u64>,
        request: Request,
        then: impl FnOnce(&Arc<Fetcher>, Result<Response, Error>, &Cancel) -> Result<Response, Error>
        + Send
        + 'static,
        answer: impl FnOnce(Result<(Head, Blob), Error>) + Send + 'static,
    ) {
        let Some(Asked { cancel, .. }) = self.note(id) else {
            return answer(Err(Error::Cancelled));
        };
        let asked = self.asked.clone();
        let fetcher = self.service.fetcher.clone();
        self.workers.spawn(move || {
            let result = cancel
                .check()
                .and_then(|()| fetcher.fetch(request, &cancel));
            let result = then(&fetcher, result, &cancel);
            if let Some(id) = id {
                lock(&asked).remove(&id);
            }
            answer(result.map(|r| (r.head, Blob(r.body))));
        });
    }

    fn store(&self, c: &Client, key: Option<String>, value: Option<String>) -> Option<Stored> {
        if c.origin.is_opaque() {
            return None;
        }
        let mut s = lock(&self.service.storage);
        let i = s.of(&c.origin.to_string());
        let place = key
            .as_ref()
            .and_then(|k| i.items.iter().position(|x| x.0 == *k));
        let old = place.map(|p| i.items[p].1.clone());
        match (&key, &value) {
            (Some(k), Some(v)) => {
                let size: usize = i.items.iter().map(|x| x.0.len() + x.1.len()).sum();
                let full = place.is_none() && i.items.len() >= MAX_ITEMS;
                if full || size + k.len() + v.len() > MAX_STORAGE {
                    return None;
                }
                match place {
                    Some(p) => i.items[p].1.clone_from(v),
                    None => i.items.push((k.clone(), v.clone())),
                }
            }
            (Some(_), None) => {
                i.items.remove(place?);
            }
            (None, _) => i.items.clear(),
        }
        i.changed = true;
        Some(Stored {
            origin: c.origin.clone(),
            message: ToPage::StorageChanged {
                key,
                old,
                new: value,
                url: c.url.to_string(),
            },
        })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

/// Whether the page `of` lets something of `url` be inside of it.
fn allowed(of: &Client, url: &Url, redirected: bool) -> bool {
    of.policies
        .allows_request(Destination::Frame, url, &of.url, "", redirected)
}

fn request(f: Fetch, who: &Inner) -> Request {
    // Only the window navigates: this would bring back what a page may not read.
    let mode = if f.mode == Mode::Navigate {
        Mode::NoCors
    } else {
        f.mode
    };
    let destination = match f.destination {
        Destination::Document => Destination::Empty,
        d => d,
    };
    Request {
        method: f.method,
        headers: f.headers,
        body: Arc::unwrap_or_clone(f.body.0),
        destination,
        mode,
        credentials: if who.stranger {
            Credentials::Omit
        } else {
            f.credentials
        },
        redirect: f.redirect,
        cache: f.cache,
        referrer: f.referrer,
        client: Some(Arc::new(who.client.clone())),
        nonce: f.nonce,
        ..Request::get(f.url)
    }
}

/// A page that the browser writes itself.
pub fn own_page(url: Url, html: String) -> Response {
    let mut head = Head {
        url,
        status: 200,
        status_text: "OK".into(),
        headers: lb_net::Headers::default(),
        tainting: lb_net::Tainting::Basic,
        redirected: false,
        from_cache: false,
        security: None,
    };
    head.headers.set("content-type", "text/html; charset=utf-8");
    // It writes texts of others, such as titles: even if one escaped, it could do nothing.
    head.headers.set(
        "content-security-policy",
        "default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action liminal:",
    );
    Response {
        head,
        body: Arc::new(html.into_bytes()),
    }
}

pub fn text(s: &str) -> String {
    escape_html(s)
}
