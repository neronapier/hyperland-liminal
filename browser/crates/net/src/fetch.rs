//! From a `Request` to its answer: who can ask for what, cookies, cache, redirections and the network.
use crate::{
    Blocked, CacheMode, Cancel, Client, Credentials, Destination, Error, Head, Headers, Mode,
    Origin, Redirect, ReferrerPolicy, Request, Response, Result, Security, Tainting, Url,
    cache::{self, Cache, Entry},
    conn::{self, Connection, Key, Limits, Permit, Pool, Space, Turn, lock},
    cookies::{self, Context, Jar},
    cors,
    csp::Policies,
    data, date, decode, h2,
    hsts::{Hsts, Preload},
    http1::{self, Framing},
    mime,
    revoked::Revoked,
    site,
    url::Host,
    ws::{self, Socket},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use rustls::RootCertStore;
use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, Read, Write},
    net::SocketAddr,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_REDIRECTS: usize = 20;
const IDLE: Duration = Duration::from_secs(45);
/// The same, for what a program reads as it arrives: there, silence is not a failure.
const PATIENT: Duration = Duration::from_secs(300);
/// For what a page loads. A download can take as long as it needs, while something keeps coming.
const TOTAL: Duration = Duration::from_secs(300);
/// A few kilobytes can unpack into a hundred megabytes, and a page can ask for many.
const MAX_LOADING: usize = 768 << 20;

/// Only the browser: neither the system, nor the computer, nor its owner. Without `compatible`, that is how the robots
/// of search engines introduce themselves: some sites give them a page without programs. With `Gecko`, because others
/// (all the forums made with Discourse) take for a robot whoever does not name a known engine.
pub const USER_AGENT: &str = concat!(
    "Mozilla/5.0 (like Gecko) LiminalBrowser/",
    env!("CARGO_PKG_VERSION")
);

#[derive(Default)]
pub struct Config {
    /// Where cookies, cache and the rest are kept. `None`: nothing outlives the program.
    pub profile: Option<PathBuf>,
    /// Of `Accept-Language`: only the language of the interface, `es` or `en`.
    pub language: String,
    /// `None`: those of the system.
    pub roots: Option<RootCertStore>,
    /// Names with a fixed address, for the tests.
    pub names: HashMap<String, SocketAddr>,
    /// The same, for those with several. They are tried in this order.
    pub addresses: HashMap<String, Vec<SocketAddr>>,
    /// Bytes that can be arriving at the same time, among all pages. 0: the usual ones.
    pub max_loading: usize,
    /// Where packed bodies are opened. `None`, for the tests: here.
    pub unpack: Option<Arc<dyn decode::Unpack>>,
    /// The folder of the package `liminal-browser-datos`.
    pub data: Option<PathBuf>,
}

pub struct Fetcher {
    pool: Arc<Pool>,
    pub cookies: Mutex<Jar>,
    hsts: Mutex<Hsts>,
    cache: Mutex<Cache>,
    preflights: Mutex<HashMap<String, i64>>,
    profile: Option<PathBuf>,
    language: String,
    arriving: AtomicUsize,
    max_loading: usize,
    unpack: Option<Arc<dyn decode::Unpack>>,
}

/// The room that what is arriving takes, until it is given to whoever asked.
struct Room<'a> {
    fetcher: &'a Fetcher,
    taken: usize,
}

impl Room<'_> {
    fn take(&mut self, n: usize) -> Result<()> {
        self.taken += n;
        let all = self.fetcher.arriving.fetch_add(n, Ordering::Relaxed) + n;
        if all > self.fetcher.max_loading {
            return Err(Error::TooBig);
        }
        Ok(())
    }
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        self.fetcher
            .arriving
            .fetch_sub(self.taken, Ordering::Relaxed);
    }
}

/// The same room, for what arrives without being an answer.
pub struct Held {
    fetcher: Arc<Fetcher>,
    taken: usize,
}

impl Held {
    pub fn new(fetcher: Arc<Fetcher>) -> Self {
        Self { fetcher, taken: 0 }
    }
    /// What it has now. `false`: it does not fit.
    pub fn set(&mut self, n: usize) -> bool {
        let all = &self.fetcher.arriving;
        let before = all.fetch_add(n, Ordering::Relaxed);
        all.fetch_sub(self.taken, Ordering::Relaxed);
        let old = std::mem::replace(&mut self.taken, n);
        before - old + n <= self.fetcher.max_loading
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.set(0);
    }
}

/// An answer whose body is still arriving.
pub struct Opened {
    pub head: Head,
    body: Body,
    max: usize,
    store: Option<Store>,
    destination: Destination,
    fetcher: Arc<Fetcher>,
}

struct Store {
    key: String,
    request: Headers,
    requested: i64,
    raw: Head,
}

enum Body {
    Memory(Arc<Vec<u8>>, usize),
    Stream(Box<dyn Read + Send>),
}

impl Read for Opened {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.body {
            Body::Memory(data, at) => {
                let n = (&data[*at..]).read(buf)?;
                *at += n;
                Ok(n)
            }
            Body::Stream(s) => s.read(buf),
        }
    }
}

impl Opened {
    /// Reads it whole, and keeps it if it can be used again.
    pub fn finish(mut self) -> Result<Response> {
        let mut out = vec![];
        let body = match self.body {
            Body::Memory(data, 0) => data,
            Body::Memory(data, at) => Arc::new(data[at..].to_vec()),
            Body::Stream(ref mut s) => {
                let fetcher = self.fetcher.clone();
                let mut room = Room {
                    fetcher: &fetcher,
                    taken: 0,
                };
                let mut piece = vec![0; 64 << 10];
                loop {
                    let n = match s.read(&mut piece) {
                        Ok(0) => break,
                        Ok(n) => n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(conn::unwrap(&e)),
                    };
                    room.take(n)?;
                    if out.len() + n > self.max {
                        return Err(Error::TooBig);
                    }
                    out.extend_from_slice(&piece[..n]);
                }
                Arc::new(out)
            }
        };
        if let Some(s) = self.store
            && let Some(e) = Entry::new(&s.raw, body.clone(), &s.request, s.requested, date::now())
        {
            lock(&self.fetcher.cache).put(&s.key, e);
        }
        let hide = cors::must_hide(&self.head, self.destination, &body);
        Ok(Response {
            head: self.head,
            body: if hide { Arc::default() } else { body },
        })
    }

    /// Whether whoever asked may see it before it is whole. What is hidden from them needs to be looked at first.
    pub fn can_flow(&self) -> bool {
        matches!(self.head.tainting, Tainting::Basic | Tainting::Cors)
    }

    /// Gives it as it arrives, for as long as `give` lets it. It is also kept, if it is not too big for that.
    pub fn flow(mut self, mut give: impl FnMut(Vec<u8>) -> Result<()>) -> Result<()> {
        let fetcher = self.fetcher.clone();
        let mut room = Room {
            fetcher: &fetcher,
            taken: 0,
        };
        let mut copy = self.store.is_some().then(Vec::new);
        let mut piece = vec![0; 64 << 10];
        loop {
            let n = match self.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(conn::unwrap(&e)),
            };
            if let Some(c) = &mut copy {
                if c.len() + n > cache::MAX_ENTRY || room.take(n).is_err() {
                    copy = None;
                } else {
                    c.extend_from_slice(&piece[..n]);
                }
            }
            give(piece[..n].to_vec())?;
        }
        if let (Some(s), Some(c)) = (self.store, copy)
            && let Some(e) = Entry::new(&s.raw, c.into(), &s.request, s.requested, date::now())
        {
            lock(&self.fetcher.cache).put(&s.key, e);
        }
        Ok(())
    }

    pub fn error(e: &io::Error) -> Error {
        conn::unwrap(e)
    }
}

/// The body of a message, that when it ends gives its connection back.
struct Wire {
    connection: Option<(Permit, Connection)>,
    framing: Framing,
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let Some((_, c)) = &mut self.connection else {
            return Ok(0);
        };
        let n = self.framing.read(&mut c.stream, buf)?;
        if self.framing.finish(c.stream.buffer()) {
            c.stream.consume(http1::LAST_CHUNK.len());
        }
        if self.framing.is_done()
            && let Some((permit, c)) = self.connection.take()
            && self.framing.reusable
        {
            permit.give_back(c);
        }
        Ok(n)
    }
}

struct Exchange {
    status: u16,
    text: String,
    headers: Headers,
    body: Box<dyn Read + Send>,
    security: Option<Arc<Security>>,
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let part = path.with_extension("parte");
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&part)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    fs::rename(part, path)
}

/// Ports of other services, that a page could try to talk to pretending to be a browser.
fn is_bad_port(p: u16) -> bool {
    const BAD: [u16; 83] = [
        0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95,
        101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179,
        389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601,
        636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566,
        6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
    ];
    BAD.contains(&p)
}

fn is_http(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https")
}

fn to_https(u: &Url) -> Url {
    let mut u = u.clone();
    u.set_protocol("https");
    u
}

impl Fetcher {
    pub fn new(config: Config) -> Result<Arc<Self>> {
        let roots = config.roots.unwrap_or_else(|| {
            let mut store = RootCertStore::empty();
            store.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
            store
        });
        let read = |name: &str| {
            config
                .profile
                .as_ref()
                .and_then(|p| fs::read_to_string(p.join(name)).ok())
                .unwrap_or_default()
        };
        Ok(Arc::new(Self {
            pool: Pool::new(
                roots,
                config.data.as_ref().map(|d| d.join("revocados")),
                (config.names.into_iter().map(|(n, a)| (n, vec![a])))
                    .chain(config.addresses)
                    .collect(),
            )?,
            cookies: Mutex::new(Jar::load(&read("cookies"))),
            hsts: Mutex::new({
                let list = config.data.as_ref().map(|d| d.join("solo-https"));
                let list = list.and_then(|p| Preload::read(&fs::read(p).ok()?));
                let mut h = Hsts::load(&read("hsts"));
                h.known = list.unwrap_or_default();
                h
            }),
            cache: Mutex::new(Cache::new(config.profile.as_ref().map(|p| p.join("cache")))),
            preflights: Mutex::default(),
            unpack: config.unpack,
            profile: config.profile,
            arriving: AtomicUsize::new(0),
            max_loading: match config.max_loading {
                0 => MAX_LOADING,
                n => n,
            },
            language: if config.language.is_empty() {
                "en".into()
            } else {
                config.language
            },
        }))
    }

    /// Up to when it is known which certificates were cancelled, and whether that is too long ago. `None`: not at all.
    pub fn revoked_until(&self) -> Option<(i64, bool)> {
        self.pool.revoked().map(Revoked::until)
    }

    /// Bytes of answers that have not finished arriving.
    pub fn loading(&self) -> usize {
        self.arriving.load(Ordering::Relaxed)
    }

    /// Writes what has changed. Whoever has the program calls it now and then, and when closing.
    pub fn save(&self) -> io::Result<()> {
        let Some(p) = &self.profile else {
            return Ok(());
        };
        fs::create_dir_all(p)?;
        // Written without the lock: a slow disk must not stop those who browse.
        let cookies = {
            let mut j = lock(&self.cookies);
            std::mem::take(&mut j.dirty).then(|| j.save())
        };
        let hsts = {
            let mut h = lock(&self.hsts);
            std::mem::take(&mut h.dirty).then(|| h.save())
        };
        if let Some(t) = cookies {
            write_private(&p.join("cookies"), &t)?;
        }
        if let Some(t) = hsts {
            write_private(&p.join("hsts"), &t)?;
        }
        Ok(())
    }

    pub fn clear_data(&self) -> io::Result<()> {
        lock(&self.cookies).clear(None);
        lock(&self.hsts).clear();
        lock(&self.preflights).clear();
        self.pool.close_idle();
        lock(&self.cache).clear()?;
        self.save()
    }

    /// `document.cookie`.
    pub fn script_cookies(&self, client: &Client) -> String {
        if client.origin.is_opaque() || !cookies::is_first_party(&client.url, &client.top) {
            return String::new();
        }
        lock(&self.cookies).get(&client.url, Self::script_context())
    }
    pub fn set_script_cookie(&self, client: &Client, text: &str) {
        if !client.origin.is_opaque() && cookies::is_first_party(&client.url, &client.top) {
            lock(&self.cookies).set(&client.url, text, Self::script_context());
        }
    }
    fn script_context() -> Context {
        Context {
            http: false,
            same_site: true,
            safe_navigation: false,
        }
    }

    /// The document that an answer to a navigation becomes. `parent`: that of the frame it is in.
    pub fn client_of(&self, head: &Head, parent: Option<&Client>) -> Client {
        let mut c = Client::new(head.url.clone());
        let mut p = Policies::default();
        for h in head.headers.all("content-security-policy") {
            p.add(h, false);
        }
        if let Some(r) = head
            .headers
            .joined("referrer-policy")
            .and_then(|h| ReferrerPolicy::parse(&h))
        {
            c.referrer = r;
        }
        if let Some(parent) = parent {
            c.top = parent.top.clone();
        }
        if !p.sandbox_allows("allow-same-origin") {
            c.origin = Origin::new_opaque();
        }
        c.policies = Arc::new(p);
        c
    }

    pub fn fetch(self: &Arc<Self>, request: Request, cancel: &Cancel) -> Result<Response> {
        let limits = Limits {
            cancel: cancel.clone(),
            idle: IDLE,
            deadline: Some(Instant::now() + TOTAL),
        };
        self.open_with(request, &limits)?.finish()
    }

    /// Without waiting for the body: for what may end up in a file.
    pub fn open(self: &Arc<Self>, request: Request, cancel: &Cancel) -> Result<Opened> {
        self.open_for(request, cancel, IDLE)
    }
    /// For `Opened::flow`.
    pub fn open_flow(self: &Arc<Self>, request: Request, cancel: &Cancel) -> Result<Opened> {
        self.open_for(request, cancel, PATIENT)
    }
    fn open_for(self: &Arc<Self>, r: Request, cancel: &Cancel, idle: Duration) -> Result<Opened> {
        let limits = Limits {
            cancel: cancel.clone(),
            idle,
            deadline: None,
        };
        self.open_with(r, &limits)
    }

    fn local(self: &Arc<Self>, r: &Request, url: Url, headers: Headers, body: Vec<u8>) -> Opened {
        Opened {
            head: Head {
                url,
                status: 200,
                status_text: "OK".into(),
                headers,
                tainting: Tainting::Basic,
                redirected: false,
                from_cache: false,
                security: None,
            },
            body: Body::Memory(Arc::new(body), 0),
            max: r.max_body,
            store: None,
            destination: r.destination,
            fetcher: self.clone(),
        }
    }

    /// What has to be changed in an address, or why it cannot be asked for.
    fn police(&self, r: &Request, url: &mut Url, redirected: bool, socket: bool) -> Result<()> {
        let blocked = |b| Err(Error::Blocked(b));
        if let Some(c) = &r.client {
            if c.policies.upgrades_insecure()
                && url.scheme() == "http"
                && (r.destination != Destination::Document || url.hostname() == c.url.hostname())
            {
                *url = to_https(url);
            }
            if r.destination != Destination::Document
                // One of `data:` is as safe as the page it is in.
                && (c.url.scheme() == "https" || c.top.scheme() == "https")
                && url.scheme() == "http"
                && !url.origin().is_trustworthy()
            {
                // Images are only seen, and are worth a try over TLS; the rest could change the page.
                if matches!(r.destination, Destination::Image | Destination::Media) {
                    *url = to_https(url);
                } else {
                    return blocked(Blocked::MixedContent);
                }
            }
            // The policy of a page says `wss:`, not `https:`.
            let mut seen = url.clone();
            if socket {
                seen.set_protocol(if url.scheme() == "https" { "wss" } else { "ws" });
            }
            if !c
                .policies
                .allows_request(r.destination, &seen, &c.url, &r.nonce, redirected)
            {
                return blocked(Blocked::Csp);
            }
        }
        if is_http(url) {
            if url.scheme() == "http" && lock(&self.hsts).applies(url) {
                *url = to_https(url);
            }
            if url.port().is_some_and(is_bad_port) {
                return blocked(Blocked::BadPort);
            }
            if matches!(url.host(), None | Some(Host::Empty)) {
                return Err(Error::InvalidUrl);
            }
        }
        Ok(())
    }

    fn open_file(self: &Arc<Self>, r: &Request, url: &Url) -> Result<Opened> {
        let path = url
            .to_file_path()
            .ok_or(Error::Blocked(Blocked::FileAccess))?;
        let io_error = |e: io::Error| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Error::FileNotFound,
            _ => Error::FileDenied,
        };
        let real = path.canonicalize().map_err(io_error)?;
        if let Some(c) = &r.client {
            // A local page sees what is beside it or below, as it would if it were in a server; not the rest of the home.
            let inside = c
                .url
                .to_file_path()
                .and_then(|p| p.canonicalize().ok())
                .and_then(|p| p.parent().map(|d| real.starts_with(d)));
            let navigates = r.destination == Destination::Document;
            if c.url.scheme() != "file" || !(navigates || inside == Some(true)) {
                return Err(Error::Blocked(Blocked::FileAccess));
            }
            // It can use them, but not read them: what is beside a downloaded page is not of who wrote it.
            let reads = r.destination == Destination::Empty
                || (r.mode == Mode::Cors
                    && matches!(r.destination, Destination::Image | Destination::Media));
            if reads {
                return Err(Error::Blocked(Blocked::FileAccess));
            }
        }
        let meta = fs::metadata(&real).map_err(io_error)?;
        let mut headers = Headers::default();
        if meta.is_dir() {
            if r.destination != Destination::Document {
                return Err(Error::FileDenied);
            }
            headers.set("Content-Type", "text/html; charset=utf-8");
            let body = list_folder(&real).map_err(io_error)?;
            let mut url = url.clone();
            if !url.path().ends_with('/') {
                url.set_path(&format!("{}/", url.path()));
            }
            return Ok(self.local(r, url, headers, body.into_bytes()));
        }
        // Neither a pipe nor a device: they would never end.
        if !meta.is_file() {
            return Err(Error::FileDenied);
        }
        let mut body = vec![];
        fs::File::open(&real)
            .and_then(|f| f.take(r.max_body as u64 + 1).read_to_end(&mut body))
            .map_err(io_error)?;
        if body.len() > r.max_body {
            return Err(Error::TooBig);
        }
        if let Some(m) = mime::from_extension(&real) {
            headers.set("Content-Type", m);
        }
        let mut out = self.local(r, url.clone(), headers, body);
        if r.client.is_some() && r.mode == Mode::NoCors {
            out.head.tainting = Tainting::Opaque;
        }
        Ok(out)
    }

    fn open_with(self: &Arc<Self>, mut r: Request, limits: &Limits) -> Result<Opened> {
        let mut url = r.url.clone();
        let own = r.client.as_ref().map(|c| c.origin.clone());
        let (mut hops, mut tainted_origin, mut crossed) = (0, false, false);
        r.headers.0.retain(|(n, v)| {
            crate::types::is_token(n)
                && crate::types::is_header_value(v)
                && !cors::is_forbidden_header(n, v)
        });
        // What asks may be a process that someone has taken over: what its API would not let through is stopped here too.
        if !crate::types::is_token(&r.method) || cors::is_forbidden_method(&r.method) {
            return Err(Error::Protocol);
        }
        if matches!(r.mode, Mode::NoCors | Mode::Navigate)
            && (!cors::is_simple_method(&r.method) || !cors::unsafe_names(&r.headers).is_empty())
        {
            return Err(Error::Blocked(Blocked::Cors));
        }
        loop {
            limits.cancel.check()?;
            self.police(&r, &mut url, hops > 0, false)?;
            match url.scheme() {
                "data" if hops == 0 && r.mode != Mode::SameOrigin => {
                    // Opening one in a tab would show someone else's page without saying whose it is.
                    if r.destination == Destination::Document && r.client.is_some() {
                        return Err(Error::Blocked(Blocked::Scheme));
                    }
                    let (headers, body) = data::load(&url)?;
                    return Ok(self.local(&r, url, headers, body));
                }
                "about" if hops == 0 && url.path() == "blank" => {
                    let mut h = Headers::default();
                    h.set("Content-Type", "text/html;charset=utf-8");
                    return Ok(self.local(&r, url, h, vec![]));
                }
                "file" if hops == 0 => return self.open_file(&r, &url),
                "http" | "https" => {}
                _ => return Err(Error::Blocked(Blocked::Scheme)),
            }
            let same = own.as_ref().is_none_or(|o| *o == url.origin());
            crossed |= !same;
            let tainting = match r.mode {
                Mode::Navigate => Tainting::Basic,
                _ if !crossed => Tainting::Basic,
                Mode::SameOrigin => return Err(Error::Blocked(Blocked::Cors)),
                Mode::NoCors => Tainting::Opaque,
                Mode::Cors => Tainting::Cors,
            };
            let credentials = match r.credentials {
                Credentials::Omit => false,
                Credentials::Include => true,
                Credentials::SameOrigin => tainting == Tainting::Basic,
            };
            let origin = match &own {
                Some(o) if !tainted_origin => cors::origin_text(o),
                _ => "null".into(),
            };
            let names = cors::unsafe_names(&r.headers);
            if tainting == Tainting::Cors
                && (!cors::is_simple_method(&r.method) || !names.is_empty())
            {
                self.preflight(&r, &url, &origin, &names, credentials, limits)?;
            }
            let (head, body, store) = self.one(&r, &url, tainting, credentials, &origin, limits)?;
            if tainting == Tainting::Cors && !cors::check(&head.headers, &origin, credentials) {
                return Err(Error::Blocked(Blocked::Cors));
            }
            let location = matches!(head.status, 301 | 302 | 303 | 307 | 308)
                .then(|| head.headers.get("location"))
                .flatten();
            if let Some(l) = location {
                match r.redirect {
                    Redirect::Error => return Err(Error::Blocked(Blocked::Cors)),
                    Redirect::Manual => {
                        let mut head = head;
                        head.tainting = Tainting::OpaqueRedirect;
                        // Where it goes can carry a key.
                        head.headers = Headers::default();
                        return Ok(Opened {
                            head,
                            body: Body::Memory(Arc::default(), 0),
                            max: 0,
                            store: None,
                            destination: r.destination,
                            fetcher: self.clone(),
                        });
                    }
                    Redirect::Follow => {}
                }
                hops += 1;
                if hops > MAX_REDIRECTS {
                    return Err(Error::TooManyRedirects);
                }
                // The bytes of the header are UTF-8 more often than Latin-1.
                let bytes: Vec<u8> = l.chars().map(|c| c as u8).collect();
                let mut next = url
                    .join(&String::from_utf8_lossy(&bytes))
                    .map_err(|_| Error::Protocol)?;
                if !is_http(&next) {
                    return Err(Error::Blocked(Blocked::Scheme));
                }
                if next.fragment().is_none()
                    && let Some(f) = url.fragment()
                {
                    next.set_fragment(f);
                }
                if tainting == Tainting::Cors
                    && (!next.username().is_empty() || !next.password().is_empty())
                {
                    return Err(Error::Blocked(Blocked::Cors));
                }
                if next.origin() != url.origin() {
                    r.headers.remove("authorization");
                    tainted_origin |= !same;
                }
                if (matches!(head.status, 301 | 302) && r.method == "POST")
                    || (head.status == 303 && !matches!(r.method.as_str(), "GET" | "HEAD"))
                {
                    r.method = "GET".into();
                    r.body.clear();
                    for h in ["content-type", "content-encoding", "content-language"] {
                        r.headers.remove(h);
                    }
                }
                if let Some(p) = head
                    .headers
                    .joined("referrer-policy")
                    .and_then(|h| ReferrerPolicy::parse(&h))
                {
                    r.referrer = Some(p);
                }
                url = next;
                continue;
            }
            let mut out = Opened {
                store,
                head,
                body,
                max: r.max_body,
                destination: r.destination,
                fetcher: self.clone(),
            };
            out.head.redirected = hops > 0;
            out.head.tainting = tainting;
            check_type(&out.head, r.destination)?;
            if r.mode != Mode::Navigate {
                cors::filter(&mut out.head, credentials);
            }
            return Ok(out);
        }
    }

    fn preflight(
        &self,
        r: &Request,
        url: &Url,
        origin: &str,
        names: &[String],
        credentials: bool,
        limits: &Limits,
    ) -> Result<()> {
        let mut key = format!(
            "{origin} {credentials} {} {}",
            url.without_fragment(),
            r.method
        );
        names.iter().for_each(|n| {
            key.push(' ');
            key.push_str(n);
        });
        let now = date::now();
        if lock(&self.preflights).get(&key).is_some_and(|t| *t > now) {
            return Ok(());
        }
        let mut h = self.common(r, url);
        h.set("Accept", "*/*");
        h.set("Origin", origin);
        h.set("Access-Control-Request-Method", r.method.clone());
        if !names.is_empty() {
            h.set("Access-Control-Request-Headers", names.join(","));
        }
        let x = self.exchange(r, url, "OPTIONS", &h, &[], limits)?;
        if !(200..300).contains(&x.status)
            || !cors::check(&x.headers, origin, credentials)
            || !cors::preflight_allows(&x.headers, &r.method, names, credentials)
        {
            return Err(Error::Blocked(Blocked::Cors));
        }
        let age = x
            .headers
            .get("access-control-max-age")
            .and_then(|a| a.trim().parse().ok())
            .unwrap_or(5i64);
        let mut kept = lock(&self.preflights);
        kept.retain(|_, t| *t > now);
        if kept.len() < 1000 {
            kept.insert(key, now + age.clamp(0, 7200));
        }
        Ok(())
    }

    fn common(&self, r: &Request, url: &Url) -> Headers {
        let mut h = Headers::default();
        h.set("Host", url.host_and_port());
        h.set("User-Agent", USER_AGENT);
        h.set(
            "Accept",
            match r.destination {
                Destination::Document | Destination::Frame => {
                    "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8"
                }
                Destination::Image => "image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5",
                Destination::Style => "text/css,*/*;q=0.1",
                _ => "*/*",
            },
        );
        h.set(
            "Accept-Language",
            if self.language == "en" {
                "en".into()
            } else {
                format!("{},en;q=0.5", self.language)
            },
        );
        h.set("Accept-Encoding", decode::ACCEPTED);
        if url.origin().is_trustworthy() {
            let site = match &r.client {
                None => "none",
                Some(c) if c.origin == url.origin() => "same-origin",
                Some(c) if site::is_same_site(&c.url, url) => "same-site",
                Some(_) => "cross-site",
            };
            h.set(
                "Sec-Fetch-Dest",
                match r.destination {
                    Destination::Empty => "empty",
                    Destination::Document => "document",
                    Destination::Frame => "iframe",
                    Destination::Style => "style",
                    Destination::Script | Destination::AddedScript => "script",
                    Destination::Worker => "worker",
                    Destination::Image => "image",
                    Destination::Font => "font",
                    Destination::Media => "video",
                },
            );
            h.set(
                "Sec-Fetch-Mode",
                match r.mode {
                    Mode::Navigate => "navigate",
                    Mode::SameOrigin => "same-origin",
                    Mode::NoCors => "no-cors",
                    Mode::Cors => "cors",
                },
            );
            h.set("Sec-Fetch-Site", site);
        }
        if let Some(c) = &r.client
            && let Some(f) = r.referrer.unwrap_or(c.referrer).referrer(&c.url, url)
        {
            h.set("Referer", f);
        }
        h
    }

    fn one(
        self: &Arc<Self>,
        r: &Request,
        url: &Url,
        tainting: Tainting,
        credentials: bool,
        origin: &str,
        limits: &Limits,
    ) -> Result<(Head, Body, Option<Store>)> {
        let mut h = self.common(r, url);
        for (n, v) in &r.headers.0 {
            h.set(n, v.clone());
        }
        let get = matches!(r.method.as_str(), "GET" | "HEAD");
        if !get || tainting == Tainting::Cors {
            h.set("Origin", origin);
        }
        if !r.body.is_empty() || matches!(r.method.as_str(), "POST" | "PUT" | "PATCH") {
            h.set("Content-Length", r.body.len().to_string());
        }
        let top = top_of(r, url);
        let first_party = credentials && cookies::is_first_party(url, top);
        let context = context(r, url);
        if first_party {
            let text = lock(&self.cookies).get(url, context);
            if !text.is_empty() {
                h.set("Cookie", text);
            }
        }
        if credentials && r.mode == Mode::Navigate && !url.username().is_empty() {
            let decode = |s: &str| crate::url::percent_decode(s.as_bytes());
            let mut pair = decode(url.username());
            pair.push(b':');
            pair.extend(decode(url.password()));
            h.set(
                "Authorization",
                format!("Basic {}", BASE64_STANDARD.encode(pair)),
            );
        }
        let key = cache::key(&site::of(top), url);
        let uses_cache = r.method == "GET" && r.cache != CacheMode::NoStore;
        let mut old = None;
        if uses_cache && r.cache != CacheMode::Reload {
            old = lock(&self.cache).get(&key, &h);
        }
        if let Some(e) = &old {
            let good = match r.cache {
                CacheMode::ForceCache | CacheMode::OnlyIfCached => true,
                CacheMode::NoCache => false,
                _ => e.is_fresh(),
            };
            if good {
                return Ok((e.head(url.clone()), Body::Memory(e.body.clone(), 0), None));
            }
        }
        if r.cache == CacheMode::OnlyIfCached {
            return Err(Error::NotCached);
        }
        let request = h.clone();
        if let Some(e) = &old {
            if let Some(t) = e.headers.get("etag") {
                h.set("If-None-Match", t);
            }
            if let Some(t) = e.headers.get("last-modified") {
                h.set("If-Modified-Since", t);
            }
        }
        if matches!(r.cache, CacheMode::NoCache | CacheMode::Reload) {
            h.set("Cache-Control", "no-cache");
        }
        let requested = date::now();
        let x = self.exchange(r, url, &r.method, &h, &r.body, limits)?;
        if first_party {
            self.keep_cookies(url, &x.headers, context);
        }
        if url.scheme() == "https"
            && let Some(s) = x.headers.get("strict-transport-security")
        {
            lock(&self.hsts).note(url, s);
        }
        if x.status == 304
            && let Some(mut e) = old
        {
            e.refresh(&x.headers, requested, date::now());
            let out = (e.head(url.clone()), Body::Memory(e.body.clone(), 0), None);
            lock(&self.cache).put(&key, e);
            return Ok(out);
        }
        if !get && (200..400).contains(&x.status) {
            lock(&self.cache).remove(&key);
        }
        let head = Head {
            url: url.clone(),
            status: x.status,
            status_text: x.text,
            headers: x.headers,
            tainting,
            redirected: false,
            from_cache: false,
            security: x.security,
        };
        let store = uses_cache.then(|| Store {
            key,
            request,
            requested,
            raw: head.clone(),
        });
        Ok((head, Body::Stream(x.body), store))
    }

    fn keep_cookies(&self, url: &Url, headers: &Headers, context: Context) {
        let mut jar = lock(&self.cookies);
        for c in headers.all("set-cookie") {
            // The bytes of a cookie are UTF-8 for almost everybody.
            let bytes: Vec<u8> = c.chars().map(|c| c as u8).collect();
            jar.set(url, &String::from_utf8_lossy(&bytes), context);
        }
    }

    /// Opens a WebSocket for a page, with the same rules as any other request of its own. `url` is `ws:` or `wss:`.
    pub fn socket(
        self: &Arc<Self>,
        client: Arc<Client>,
        mut url: Url,
        credentials: bool,
        protocols: &[String],
        cancel: &Cancel,
    ) -> Result<Socket> {
        match url.scheme() {
            "wss" => url.set_protocol("https"),
            "ws" => url.set_protocol("http"),
            _ => return Err(Error::Blocked(Blocked::Scheme)),
        }
        let repeated = |(i, p): (usize, &String)| protocols[..i].contains(p);
        if !protocols.iter().all(|p| crate::types::is_token(p))
            || protocols.iter().enumerate().any(repeated)
        {
            return Err(Error::Protocol);
        }
        let mut r = Request::resource(url.clone(), Destination::Empty, client.clone());
        // Neither the name nor the key written in an address go to the server.
        r.referrer = Some(ReferrerPolicy::NoReferrer);
        self.police(&r, &mut url, false, true)?;
        let limits = Limits {
            cancel: cancel.clone(),
            idle: IDLE,
            deadline: Some(Instant::now() + IDLE),
        };
        let key = ws::new_key()?;
        let mut h = self.common(&r, &url);
        h.remove("accept");
        for (n, v) in [
            ("Origin", cors::origin_text(&client.origin)),
            ("Connection", "Upgrade".into()),
            ("Upgrade", "websocket".into()),
            ("Cache-Control", "no-cache".into()),
            ("Sec-WebSocket-Version", "13".into()),
            ("Sec-WebSocket-Key", key.clone()),
        ] {
            h.set(n, v);
        }
        if h.get("sec-fetch-mode").is_some() {
            h.set("Sec-Fetch-Mode", "websocket");
        }
        if !protocols.is_empty() {
            h.set("Sec-WebSocket-Protocol", protocols.join(", "));
        }
        let first_party = credentials && cookies::is_first_party(&url, &client.top);
        let context = context(&r, &url);
        if first_party {
            let text = lock(&self.cookies).get(&url, context);
            if !text.is_empty() {
                h.set("Cookie", text);
            }
        }
        let place = Key {
            tls: url.scheme() == "https",
            host: url.hostname(),
            port: url.port_or_default().ok_or(Error::InvalidUrl)?,
            partition: site::of(&client.top),
        };
        // `POST`: it is not a link that can be followed.
        let from = self.reach(&r, "POST", &url)?.unwrap_or(Space::Public);
        let mut c = self.pool.open_alone(&place, &limits, from)?;
        let head = http1::write_request(c.stream.get_mut(), "GET", &url.request_target(), &h, &[])
            .and_then(|()| http1::read_head(&mut c.stream))
            .map_err(|e| conn::unwrap(&e))?
            .ok_or(Error::ConnectionLost)?;
        if first_party {
            self.keep_cookies(&url, &head.headers, context);
        }
        if url.scheme() == "https"
            && let Some(s) = head.headers.get("strict-transport-security")
        {
            lock(&self.hsts).note(&url, s);
        }
        let protocol = head.headers.joined("sec-websocket-protocol");
        let good = head.status == 101
            && head.headers.has_token("connection", "upgrade")
            && (head.headers.get("upgrade")).is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
            && head.headers.joined("sec-websocket-accept") == Some(ws::accept(&key))
            // None was offered.
            && head.headers.joined("sec-websocket-extensions").is_none_or(|e| e.is_empty())
            && protocol.as_ref().is_none_or(|p| protocols.contains(p));
        if !good {
            return Err(Error::Protocol);
        }
        Socket::new(protocol.unwrap_or_default(), c)
    }

    fn unpacked(
        &self,
        headers: &Headers,
        body: Box<dyn Read + Send>,
        url: &Url,
    ) -> Result<Box<dyn Read + Send>> {
        decode::decoder(headers, body, self.unpack.clone(), &site::of(url))
    }

    fn multiplexed(
        &self,
        c: &Arc<h2::Connection>,
        url: &Url,
        method: &str,
        headers: &Headers,
        body: &[u8],
        limits: &Limits,
    ) -> Result<Exchange> {
        let (status, headers, incoming) = c.request(
            method,
            &url.host_and_port(),
            &url.request_target(),
            headers,
            body,
            limits,
        )?;
        Ok(Exchange {
            status,
            text: String::new(),
            body: self.unpacked(&headers, Box::new(incoming), url)?,
            headers,
            security: c.security.clone(),
        })
    }

    /// How close to this computer a request can get. `None`: as much as it takes.
    fn reach(&self, r: &Request, method: &str, url: &Url) -> Result<Option<Space>> {
        let Some(c) = &r.client else {
            return Ok(None);
        };
        // What is not known yet, such as a page that came from the cache, is taken for the farthest.
        let from = match c.url.scheme() {
            "http" | "https" => {
                let same = url.hostname() == c.url.hostname();
                let far = if same { Space::Local } else { Space::Public };
                self.pool.space(&c.url.hostname()).unwrap_or(far)
            }
            // Almost always it was downloaded.
            "file" => Space::Public,
            _ => self.pool.space(&c.top.hostname()).unwrap_or(Space::Public),
        };
        let to = self.pool.space(&url.hostname());
        // A link to the router can be followed, but nothing can be sent to it, nor can a name that was outside move.
        let link = r.destination == Destination::Document && matches!(method, "GET" | "HEAD");
        if link {
            return Ok(to);
        }
        if to.is_some_and(|to| to < from) {
            return Err(Error::Blocked(Blocked::LocalNetwork));
        }
        Ok(Some(from))
    }

    /// Asks and reads up to the body.
    fn exchange(
        &self,
        r: &Request,
        url: &Url,
        method: &str,
        headers: &Headers,
        body: &[u8],
        limits: &Limits,
    ) -> Result<Exchange> {
        let key = Key {
            tls: url.scheme() == "https",
            host: url.hostname(),
            port: url.port_or_default().ok_or(Error::InvalidUrl)?,
            partition: r
                .client
                .as_ref()
                .map_or_else(|| site::of(url), |c| site::of(&c.top)),
        };
        let from = self.reach(r, method, url)?;
        let mut fresh = false;
        loop {
            let (permit, mut c) = match self.pool.take(&key, limits, fresh)? {
                Turn::Shared(c) => match self.multiplexed(&c, url, method, headers, body, limits) {
                    Err(Error::ConnectionLost) if is_repeatable(method) => {
                        fresh = true;
                        continue;
                    }
                    r => return r,
                },
                Turn::Own(permit, Some(mut c)) => {
                    c.stream.get_mut().set_limits(limits.clone());
                    (permit, c)
                }
                Turn::Own(permit, None) => {
                    let c = self.pool.open(&key, limits, from)?;
                    if c.h2 {
                        let c = h2::Connection::start(c)?;
                        permit.share(c.clone());
                        return self.multiplexed(&c, url, method, headers, body, limits);
                    }
                    (permit, c)
                }
            };
            let sent = http1::write_request(
                c.stream.get_mut(),
                method,
                &url.request_target(),
                headers,
                body,
            )
            .and_then(|()| http1::read_head(&mut c.stream));
            let head = match sent {
                Ok(Some(h)) => h,
                // The server had closed it while it was idle: nothing was done, so it can be asked again.
                r if c.reused
                    && matches!(method, "GET" | "HEAD" | "OPTIONS" | "PUT" | "DELETE") =>
                {
                    let e = r.err().map(|e| conn::unwrap(&e));
                    match e {
                        None | Some(Error::ConnectionLost) => {
                            fresh = true;
                            continue;
                        }
                        Some(e) => return Err(e),
                    }
                }
                Ok(None) => return Err(Error::ConnectionLost),
                Err(e) => return Err(conn::unwrap(&e)),
            };
            let framing = Framing::new(method, &head)?;
            let security = c.security.clone();
            let mut wire = Wire {
                connection: Some((permit, c)),
                framing,
            };
            if wire.framing.is_done() {
                let _ = wire.read(&mut [0]);
            }
            let body = self.unpacked(&head.headers, Box::new(wire), url)?;
            return Ok(Exchange {
                status: head.status,
                text: head.text,
                headers: head.headers,
                body,
                security,
            });
        }
    }
}

fn top_of<'a>(r: &'a Request, url: &'a Url) -> &'a Url {
    match &r.client {
        Some(c) if r.destination != Destination::Document => &c.top,
        _ => url,
    }
}

fn context(r: &Request, url: &Url) -> Context {
    Context {
        http: true,
        // One in a sandbox keeps its address, but it does not speak for it.
        same_site: r
            .client
            .as_ref()
            .is_none_or(|c| !c.origin.is_opaque() && site::is_same_site(&c.url, url)),
        safe_navigation: r.destination == Destination::Document
            && matches!(r.method.as_str(), "GET" | "HEAD"),
    }
}

/// Asking for it twice is the same as asking once.
fn is_repeatable(method: &str) -> bool {
    matches!(method, "GET" | "HEAD" | "OPTIONS" | "PUT" | "DELETE")
}

/// `X-Content-Type-Options: nosniff`, and what can never be a script.
fn check_type(head: &Head, destination: Destination) -> Result<()> {
    let nosniff = head
        .headers
        .joined("x-content-type-options")
        .is_some_and(|v| {
            v.split(',')
                .next()
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff"))
        });
    let m = head
        .headers
        .joined("content-type")
        .and_then(|h| h.split(',').rev().find_map(mime::Mime::parse));
    let bad = match destination {
        Destination::Script | Destination::AddedScript | Destination::Worker => {
            m.as_ref().is_some_and(|m| {
                m.essence.starts_with("image/")
                    || m.essence.starts_with("audio/")
                    || m.essence.starts_with("video/")
                    || m.essence == "text/csv"
            }) || (nosniff && !m.as_ref().is_some_and(mime::Mime::is_script))
        }
        Destination::Style => nosniff && m.as_ref().is_none_or(|m| m.essence != "text/css"),
        _ => false,
    };
    if bad {
        Err(Error::Blocked(Blocked::Cors))
    } else {
        Ok(())
    }
}

pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn list_folder(path: &Path) -> io::Result<String> {
    let mut entries: Vec<(bool, String, PathBuf)> = fs::read_dir(path)?
        .flatten()
        .map(|e| {
            (
                !e.path().is_dir(),
                e.file_name().to_string_lossy().into_owned(),
                e.path(),
            )
        })
        .filter(|e| !e.1.starts_with('.'))
        .take(20_000)
        .collect();
    entries.sort_by_key(|a| (a.0, a.1.to_lowercase()));
    let title = escape_html(&path.to_string_lossy());
    let mut out = format!(
        "<!doctype html><meta charset=utf-8><title>{title}</title><style>body{{font:15px/1.7 sans-serif;max-width:60em;margin:32px auto;padding:0 24px}}ul{{list-style:none;padding:0}}</style><h1>{title}</h1><ul>"
    );
    if let Some(up) = path.parent().and_then(Url::from_file_path) {
        out += &format!("<li><a href=\"{}\">..</a>", escape_html(&up.to_string()));
    }
    for (file, name, path) in entries {
        if let Some(u) = Url::from_file_path(&path) {
            out += &format!(
                "<li><a href=\"{}\">{}{}</a>",
                escape_html(&u.to_string()),
                escape_html(&name),
                if file { "" } else { "/" }
            );
        }
    }
    Ok(out + "</ul>")
}

/// Whether a document can be shown inside a frame of `parents`, from the closest one to the tab.
pub fn allows_framing(head: &Head, client: &Client, parents: &[Url]) -> bool {
    let origins: Vec<Origin> = parents.iter().map(Url::origin).collect();
    let named = head
        .headers
        .all("content-security-policy")
        .any(|h| h.to_ascii_lowercase().contains("frame-ancestors"));
    client.policies.allows_framing(&client.url, parents)
        && (named || cors::frame_options_allow(&head.headers, &client.origin, &origins))
}
