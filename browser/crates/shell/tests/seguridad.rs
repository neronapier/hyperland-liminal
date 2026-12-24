//! What a page, or whoever has taken over its process, cannot get from the main one.
#[allow(dead_code)]
mod comun;
use comun::Window;
use lb_net::{Destination, Request, Url};
use lb_page::{
    protocol::{Fetch, Mods, ToPage, ToShell},
    wire::Blob,
};
use lb_shell::service::{Desk, Service};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};

/// Answers `body(path)` and remembers the requests, each one as it came.
struct Site {
    at: SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
}

fn site(body: impl Fn(&str) -> (String, String) + Send + Sync + 'static) -> Site {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(vec![]));
    let (log, body) = (asked.clone(), Arc::new(body));
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let (log, body) = (log.clone(), body.clone());
            std::thread::spawn(move || {
                let mut out = c.try_clone().unwrap();
                let mut r = BufReader::new(c);
                loop {
                    let mut text = String::new();
                    while !text.ends_with("\r\n\r\n") {
                        if r.read_line(&mut text).unwrap_or(0) == 0 {
                            return;
                        }
                    }
                    let n = text
                        .to_lowercase()
                        .split("content-length: ")
                        .nth(1)
                        .and_then(|t| t.lines().next()?.parse().ok())
                        .unwrap_or(0);
                    let mut data = vec![0; n];
                    r.read_exact(&mut data).unwrap();
                    log.lock().unwrap().push(text.clone());
                    let (headers, b) = body(text.split(' ').nth(1).unwrap_or("/"));
                    let head = format!(
                        "HTTP/1.1 200 X\r\nContent-Type: text/html\r\n{headers}Content-Length: {}\r\n\r\n",
                        b.len()
                    );
                    let _ = out.write_all(&[head.as_bytes(), b.as_bytes()].concat());
                }
            });
        }
    });
    Site { at, asked }
}

impl Site {
    /// The last request for `path`.
    fn last(&self, path: &str) -> Option<String> {
        let all = self.asked.lock().unwrap();
        all.iter()
            .rev()
            .find(|a| a.split(' ').nth(1) == Some(path))
            .cloned()
    }
}

fn header(request: &str, name: &str) -> Option<String> {
    request.lines().find_map(|l| {
        let (n, v) = l.split_once(": ")?;
        n.eq_ignore_ascii_case(name).then(|| v.to_string())
    })
}

/// A page process that says what it wants, without being one.
struct Taken {
    desk: Desk,
    rx: Receiver<ToPage>,
}

impl Taken {
    fn new(s: &Site, names: &[&str]) -> Self {
        let service = Service::new(lb_net::Config {
            names: names
                .iter()
                .map(|n| ((*n).to_string(), s.at))
                .collect::<HashMap<_, _>>(),
            ..Default::default()
        })
        .unwrap();
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let desk = Desk::new(
            service,
            Arc::new(move |m| {
                let _ = tx.lock().unwrap().send(m);
            }),
        );
        Self { desk, rx }
    }

    fn open(&mut self, service: &Arc<Service>, id: u64, url: &str) {
        let r = service
            .fetcher
            .fetch(Request::navigate(u(url)), &Default::default())
            .unwrap();
        self.desk.open(id, r, None, (0.0, 0.0), true);
        assert!(matches!(self.next(), ToPage::Open { .. }));
    }

    fn next(&self) -> ToPage {
        self.rx
            .recv_timeout(Duration::from_secs(10))
            .expect("sin respuesta")
    }

    /// Asks for a frame of the document 1 and waits for it.
    fn frame(&mut self, id: u64, f: Fetch) -> bool {
        let _ = self.desk.handle(ToShell::Fetch {
            id,
            document: 1,
            fetch: f,
        });
        matches!(self.next(), ToPage::Reply { result: Ok(_), .. })
    }
}

fn u(s: &str) -> Url {
    s.parse().unwrap()
}

fn wants(url: &str, destination: Destination) -> Fetch {
    let r = Request::get(u(url));
    Fetch {
        url: r.url,
        method: "GET".into(),
        headers: r.headers,
        body: Blob::default(),
        destination,
        mode: r.mode,
        credentials: lb_net::Credentials::Include,
        redirect: r.redirect,
        cache: r.cache,
        referrer: None,
        nonce: String::new(),
        by: None,
    }
}

const COOKIES: &str =
    "Set-Cookie: estricta=1; SameSite=Strict\r\nSet-Cookie: laxa=1; SameSite=Lax\r\n";

#[test]
fn a_frame_of_another_site_does_not_speak_for_the_page() {
    let s = site(|p| {
        let h = if p == "/" { COOKIES } else { "" };
        (h.into(), "x".into())
    });
    let mut t = Taken::new(&s, &["banco.example", "malo.example"]);
    let service = t.desk.service().clone();
    t.open(&service, 1, "http://banco.example/");
    assert!(t.frame(10, wants("http://malo.example/anuncio", Destination::Frame)));
    assert_eq!(header(&s.last("/anuncio").unwrap(), "cookie"), None);
    let send = |by| Fetch {
        method: "POST".into(),
        body: Blob(Arc::new(b"a=1".to_vec())),
        by,
        ..wants("http://banco.example/transfiere", Destination::Frame)
    };
    // The page itself, and then the advertisement that is inside.
    assert!(t.frame(11, send(None)));
    let own = s.last("/transfiere").unwrap();
    assert_eq!(
        header(&own, "cookie").as_deref(),
        Some("estricta=1; laxa=1")
    );
    assert!(t.frame(12, send(Some(10))));
    let other = s.last("/transfiere").unwrap();
    assert_eq!(header(&other, "cookie"), None);
    assert_eq!(
        header(&other, "origin").as_deref(),
        Some("http://malo.example")
    );
    // One that does not exist cannot ask for anything.
    assert!(!t.frame(13, send(Some(99))));
}

/// With the mouse, in the window: a form of an advertisement whose `target` is the whole tab.
#[test]
fn a_form_of_a_frame_sends_the_tab_in_its_own_name() {
    let inner = Arc::new(Mutex::new(String::new()));
    let kept = inner.clone();
    let s = site(move |p| match p {
        "/" => (
            COOKIES.into(),
            format!(
                "<title>Banco</title><body style=margin:0><iframe src='{}' style='border:0;width:400px;height:300px'></iframe>",
                kept.lock().unwrap()
            ),
        ),
        "/anuncio" => (
            String::new(),
            format!(
                "<body style=margin:0><form method=post action='{}' target=_top><button style='width:400px;height:300px'>Premio</button></form>",
                kept.lock()
                    .unwrap()
                    .replace("localhost", "127.0.0.1")
                    .replace("anuncio", "transfiere")
            ),
        ),
        _ => (String::new(), "<title>Hecho</title>x".into()),
    });
    let port = s.at.port();
    *inner.lock().unwrap() = format!("http://localhost:{port}/anuncio");
    let mut w = Window::new("marco-manda", true, (1000.0, 700.0));
    w.app
        .new_tab(Some(u(&format!("http://127.0.0.1:{port}/"))), true);
    w.until("el banco", |a| a.tab().unwrap().title == "Banco");
    w.loaded();
    w.pump(Duration::from_millis(300));
    let r = w.app.page_rect();
    w.app
        .pointer_move(r.x + 150.0, r.y + 100.0, Mods::default());
    w.pump(Duration::from_millis(100));
    for down in [true, false] {
        w.app.pointer_button(0, down, Mods::default());
        w.pump(Duration::from_millis(50));
    }
    w.until("llegar", |a| a.tab().unwrap().title == "Hecho");
    let r = s.last("/transfiere").unwrap();
    assert!(r.starts_with("POST"), "{r}");
    assert_eq!(header(&r, "cookie"), None, "{r}");
    assert_eq!(
        header(&r, "origin"),
        Some(format!("http://localhost:{port}"))
    );
}

#[test]
fn a_policy_with_sandbox_also_stops_the_scripts() {
    let s = site(|p| {
        let h = match p {
            "/caja" => "Content-Security-Policy: sandbox\r\n",
            _ => "",
        };
        (h.into(), "x".into())
    });
    let mut t = Taken::new(&s, &["web.example"]);
    let service = t.desk.service().clone();
    for (path, runs) in [("/", true), ("/caja", false)] {
        let r = Request::navigate(u(&format!("http://web.example{path}")));
        let r = service.fetcher.fetch(r, &Default::default()).unwrap();
        t.desk.open(1, r, None, (0.0, 0.0), true);
        match t.next() {
            ToPage::Open { scripts, .. } => assert_eq!(scripts, runs, "{path}"),
            _ => panic!("no abre"),
        }
    }
}
