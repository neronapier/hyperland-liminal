//! The network and the storage, on behalf of the pages. It is the only one that touches them, and it believes nothing of
//! what a page says about itself: who asks is known from the document that was sent to it.
use lb_net::{
    Cancel, Config, Error, Fetcher, Head, Mode, Origin, Request, Response, Url, csp::Policies,
    fetch::escape_html, types::Client,
};
use lb_page::{
    protocol::{Answer, Fetch, Question, ToPage, ToShell},
    wire::Blob,
};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// `localStorage` of one origin, in UTF-8 bytes.
const MAX_STORAGE: usize = 5 << 20;
/// Requests at the same time, among all pages.
const WORKERS: usize = 32;
/// Those of one page that wait for their turn.
const MAX_WAITING: usize = 4000;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

type Job = Box<dyn FnOnce() + Send>;

/// Threads that end when there is nothing to do.
#[derive(Default)]
struct Workers {
    waiting: VecDeque<Job>,
    running: usize,
}

pub struct Service {
    pub fetcher: Arc<Fetcher>,
    workers: Arc<Mutex<Workers>>,
    storage: Mutex<Storage>,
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
        Ok(Arc::new(Self {
            fetcher: Fetcher::new(config)?,
            workers: Arc::default(),
            storage: Mutex::new(Storage {
                folder,
                origins: HashMap::new(),
            }),
        }))
    }

    pub fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let mut w = lock(&self.workers);
        w.waiting.push_back(Box::new(job));
        if w.running >= WORKERS {
            return;
        }
        let workers = self.workers.clone();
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
        self.fetcher.clear_data()
    }
}

/// What the main process knows of the document that a page process has now, and what it may do in its name.
pub struct Desk {
    service: Arc<Service>,
    reply: Arc<dyn Fn(ToPage) + Send + Sync>,
    document: Option<(u64, Client)>,
    asked: Arc<Mutex<HashMap<u64, Cancel>>>,
}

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
            asked: Arc::default(),
        }
    }

    pub fn origin(&self) -> Option<&Origin> {
        self.document.as_ref().map(|d| &d.1.origin)
    }

    pub fn client(&self) -> Option<&Client> {
        self.document.as_ref().map(|d| &d.1)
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
        self.cancel_all();
        let client = self.service.fetcher.client_of(&response.head, None);
        self.document = Some((id, client));
        (self.reply)(ToPage::Open {
            document: id,
            head: response.head,
            body: Blob(response.body),
            state,
            scroll,
            scripts,
        });
    }

    pub fn cancel_all(&self) {
        for (_, c) in lock(&self.asked).drain() {
            c.cancel();
        }
    }

    /// `None`: it was something for the network or the storage. The rest is for the window.
    pub fn handle(&mut self, message: ToShell) -> Result<Option<Stored>, ToShell> {
        let now = self.document.as_ref().map(|d| d.0);
        let mine = |d: &u64| now == Some(*d);
        match message {
            ToShell::Fetch {
                id,
                document,
                fetch,
            } => {
                let reply = self.reply.clone();
                let answer = move |result| reply(ToPage::Reply { id, result });
                match self.document.as_ref().filter(|_| mine(&document)) {
                    Some((_, c)) => self.fetch(Some(id), request(fetch, c), answer),
                    None => answer(Err(Error::Cancelled)),
                }
            }
            ToShell::Cancel { id } => {
                if let Some(c) = lock(&self.asked).remove(&id) {
                    c.cancel();
                }
            }
            ToShell::Policy { document, text } if mine(&document) => {
                if let Some((_, c)) = &mut self.document {
                    let mut p = Policies::clone(&c.policies);
                    p.add(&text, true);
                    c.policies = Arc::new(p);
                }
            }
            ToShell::Referrer { document, policy } if mine(&document) => {
                if let Some((_, c)) = &mut self.document {
                    c.referrer = policy;
                }
            }
            ToShell::SetCookie { document, text } if mine(&document) => {
                if let Some((_, c)) = &self.document {
                    self.service.fetcher.set_script_cookie(c, &text);
                }
            }
            ToShell::Store {
                document,
                key,
                value,
            } if mine(&document) => return Ok(self.store(key, value)),
            ToShell::Policy { .. }
            | ToShell::Referrer { .. }
            | ToShell::SetCookie { .. }
            | ToShell::Store { .. } => {}
            ToShell::Ask { question } => {
                let c = self.document.as_ref();
                let of = |d: &u64| c.filter(|c| c.0 == *d).map(|c| &c.1);
                let answer = match question {
                    Question::Cookies { document } => Answer::Text {
                        text: of(&document).map(|c| self.service.fetcher.script_cookies(c)),
                    },
                    Question::Storage { document } => Answer::Items {
                        items: match of(&document).filter(|c| !c.origin.is_opaque()) {
                            Some(c) => lock(&self.service.storage)
                                .of(&c.origin.to_string())
                                .items
                                .clone(),
                            None => vec![],
                        },
                    },
                    Question::Fetch { document, fetch } => {
                        let reply = self.reply.clone();
                        let answer = move |result| {
                            reply(ToPage::Answer {
                                answer: Answer::Fetched { result },
                            })
                        };
                        match of(&document) {
                            Some(c) => self.fetch(None, request(fetch, c), answer),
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

    fn fetch(
        &self,
        id: Option<u64>,
        request: Request,
        answer: impl FnOnce(Result<(Head, Blob), Error>) + Send + 'static,
    ) {
        let cancel = Cancel::default();
        let asked = self.asked.clone();
        if let Some(id) = id {
            let mut a = lock(&asked);
            if a.len() >= MAX_WAITING {
                drop(a);
                answer(Err(Error::Cancelled));
                return;
            }
            a.insert(id, cancel.clone());
        }
        let fetcher = self.service.fetcher.clone();
        self.service.spawn(move || {
            let result = cancel
                .check()
                .and_then(|()| fetcher.fetch(request, &cancel));
            if let Some(id) = id {
                lock(&asked).remove(&id);
            }
            answer(result.map(|r| (r.head, Blob(r.body))));
        });
    }

    fn store(&self, key: Option<String>, value: Option<String>) -> Option<Stored> {
        let (_, c) = self.document.as_ref()?;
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
                if size + k.len() + v.len() > MAX_STORAGE {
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

fn request(f: Fetch, client: &Client) -> Request {
    // Only the window navigates: this would bring back what a page may not read.
    let mode = if f.mode == Mode::Navigate {
        Mode::NoCors
    } else {
        f.mode
    };
    let destination = match f.destination {
        lb_net::Destination::Document => lb_net::Destination::Empty,
        d => d,
    };
    Request {
        method: f.method,
        headers: f.headers,
        body: Arc::unwrap_or_clone(f.body.0),
        destination,
        mode,
        credentials: f.credentials,
        redirect: f.redirect,
        cache: f.cache,
        referrer: f.referrer,
        client: Some(Arc::new(client.clone())),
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
