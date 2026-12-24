//! What a page, or whoever has taken over its process, cannot get from the main one.
#[allow(dead_code)]
mod comun;
use comun::Window;
use lb_net::{Destination, Request, Url};
use lb_page::{
    protocol::{Answer, Fetch, Mods, Question, ToPage, ToShell},
    wire::Blob,
};
use lb_shell::app::Event;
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
        let names: Vec<_> = names.iter().map(|n| (*n, s.at)).collect();
        Self::with(&names)
    }

    fn with(names: &[(&str, SocketAddr)]) -> Self {
        let names: HashMap<_, _> = names.iter().map(|n| (n.0.to_string(), n.1)).collect();
        let config = lb_net::Config {
            names,
            ..Default::default()
        };
        Self::on(Service::new(config).unwrap())
    }

    fn on(service: Arc<Service>) -> Self {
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

/// A server that accepts and never answers.
fn silent() -> (SocketAddr, TcpListener) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    (l.local_addr().unwrap(), l)
}

#[test]
fn a_page_cannot_ask_without_end() {
    let s = site(|_| (String::new(), "x".into()));
    let (at, _alive) = silent();
    let mut t = Taken::with(&[("web.example", s.at), ("mudo.example", at)]);
    let service = t.desk.service().clone();
    t.open(&service, 1, "http://web.example/");
    let ask = |id| ToShell::Fetch {
        id,
        document: 1,
        fetch: wants("http://mudo.example/", Destination::Image),
    };
    // With the same number, they were not counted.
    for _ in 0..5 {
        let _ = t.desk.handle(ask(7));
    }
    for _ in 0..4 {
        assert!(matches!(
            t.next(),
            ToPage::Reply {
                id: 7,
                result: Err(_)
            }
        ));
    }
    // Nor those that a script waits for.
    let _ = t.desk.handle(ToShell::Cancel { id: 7 });
    let stop = || ToShell::Ask {
        question: Question::Fetch {
            document: 1,
            fetch: wants("http://web.example/dos", Destination::Empty),
        },
    };
    for id in 100..140 {
        let _ = t.desk.handle(ask(id));
    }
    for _ in 0..10 {
        let _ = t.desk.handle(stop());
    }
    t.desk.cancel_all();
    let mut answers = 0;
    while let Ok(m) = t.rx.recv_timeout(Duration::from_secs(2)) {
        answers += usize::from(matches!(m, ToPage::Answer { .. }));
    }
    assert_eq!(answers, 1);
}

#[test]
fn a_page_that_waits_does_not_leave_the_others_without_network() {
    let s = site(|_| (String::new(), "x".into()));
    let (at, _alive) = silent();
    let names: Vec<(String, SocketAddr)> = (0..60)
        .map(|i| (format!("mudo{i}.example"), at))
        .chain([("web.example".into(), s.at)])
        .collect();
    let names: Vec<(&str, SocketAddr)> = names.iter().map(|n| (n.0.as_str(), n.1)).collect();
    let mut a = Taken::with(&names);
    let service = a.desk.service().clone();
    a.open(&service, 1, "http://web.example/");
    for i in 0..60 {
        let _ = a.desk.handle(ToShell::Fetch {
            id: 100 + i,
            document: 1,
            fetch: wants(&format!("http://mudo{i}.example/"), Destination::Image),
        });
    }
    let mut b = Taken::on(service.clone());
    b.open(&service, 1, "http://web.example/");
    let start = std::time::Instant::now();
    assert!(b.frame(10, wants("http://web.example/b", Destination::Frame)));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn what_is_stored_has_an_end() {
    let s = site(|_| (String::new(), "x".into()));
    let mut t = Taken::new(&s, &["web.example"]);
    let service = t.desk.service().clone();
    t.open(&service, 1, "http://web.example/");
    for i in 0..50_100 {
        let _ = t.desk.handle(ToShell::Store {
            document: 1,
            key: Some(i.to_string()),
            value: Some(String::new()),
        });
    }
    let _ = t.desk.handle(ToShell::Ask {
        question: Question::Storage { document: 1 },
    });
    match t.next() {
        ToPage::Answer {
            answer: Answer::Items { items },
        } => assert_eq!(items.len(), 50_000),
        _ => panic!("no contesta"),
    }
}

#[test]
fn a_touch_opens_one_tab() {
    let s = site(|p| {
        match p {
        "/" => (
            String::new(),
            "<title>Avisos</title><body style=height:500px onclick=\"for (let i = 0; i < 8; i++) window.open('/otra' + i)\">x".into(),
        ),
        _ => (String::new(), "<title>Otra</title>x".into()),
    }
    });
    let mut w = Window::new("un-toque", true, (1000.0, 700.0));
    w.app.new_tab(Some(u(&format!("http://{}/", s.at))), true);
    w.until("la página", |a| a.tab().unwrap().title == "Avisos");
    w.loaded();
    let r = w.app.page_rect();
    for n in 2..4 {
        w.app.show_tab(0);
        w.press(r.x + 200.0, r.y + 200.0, 0);
        for _ in 0..20 {
            w.pump(Duration::from_millis(20));
        }
        assert_eq!(w.app.tabs.len(), n);
    }
}

#[test]
fn a_page_does_not_fill_the_disk_with_files() {
    let s = site(|p| {
        match p {
        "/" => (
            String::new(),
            "<title>Llena</title><script>let n = 0; setInterval(() => { if (n++ < 60) location.href = '/a' + n }, 25)</script>x".into(),
        ),
        _ => (
            "Content-Disposition: attachment; filename=a.bin\r\n".into(),
            "x".into(),
        ),
    }
    });
    let mut w = Window::new("sin-pedir", true, (1000.0, 700.0));
    w.app.new_tab(Some(u(&format!("http://{}/", s.at))), true);
    w.until("la página", |a| a.tab().unwrap().title == "Llena");
    let end = std::time::Instant::now() + Duration::from_secs(4);
    while std::time::Instant::now() < end {
        w.pump(Duration::from_millis(20));
    }
    let n = w.app.downloads.len();
    assert!((1..=10).contains(&n), "{n}");
}

#[test]
fn the_clipboard_is_given_only_after_asking_for_it() {
    use lb_page::protocol::Input;
    let service = Service::new(Default::default()).unwrap();
    let program = std::path::Path::new(env!("CARGO_BIN_EXE_liminal-browser"));
    let mut p = lb_shell::process::Process::start(program, service, |_| {}).unwrap();
    let key = |key: &str, ctrl| ToPage::Input {
        input: Input::Key {
            down: true,
            key: key.into(),
            code: String::new(),
            text: String::new(),
            repeat: false,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
        },
    };
    p.send(ToPage::Input {
        input: Input::Down {
            x: 1.0,
            y: 1.0,
            button: 0,
            clicks: 1,
            mods: Mods::default(),
        },
    });
    p.send(key("v", false));
    assert!(p.is_active() && !p.may_paste());
    p.send(key("v", true));
    p.send(key("a", false));
    assert!(p.may_paste() && !p.may_paste());
}

#[test]
fn a_very_long_name_does_not_hide_whose_it_is() {
    let bar = |name: &str| {
        let part = "a".repeat(60);
        let mut w = Window::new(&format!("nombre-{name}"), true, (900.0, 600.0));
        w.app.new_tab(
            Some(u(&format!(
                "http://banco.example.{part}.{part}.{part}.{name}.localhost:1/"
            ))),
            true,
        );
        w.loaded();
        w.app.pointer_move(500.0, 400.0, Mods::default());
        w.app.forget_drawing();
        w.app.draw();
        let p = w.app.pixels();
        let (from, to) = (50 * p.width as usize, 78 * p.width as usize);
        p.pixels[from..to].to_vec()
    };
    assert!(bar("uno") != bar("dos"), "no se ve de quién es la página");
}

/// The dialog opens only for who has been touched, once, and what is chosen is for the document that asked.
#[test]
fn files_are_for_who_asked_for_them() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paginas");
    let html = std::fs::read_to_string(folder.join("archivo.html")).unwrap();
    let s = site(move |_| (String::new(), html.clone()));
    let mut w = Window::new("archivos", true, (1000.0, 700.0));
    let address = |p: &str| u(&format!("http://{}{p}", s.at));
    w.app.new_tab(Some(address("/")), true);
    w.loaded();
    let asked = |w: &mut Window| {
        for _ in 0..20 {
            w.pump(Duration::from_millis(20));
        }
        let all = std::mem::take(&mut w.effects);
        all.into_iter()
            .filter_map(|e| match e {
                lb_shell::app::Effect::Pick(n, wanted) => Some((n, wanted)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert!(asked(&mut w).is_empty(), "sin que nadie toque la página");
    w.press(500.0, 400.0, 0);
    let all = asked(&mut w);
    assert_eq!(all.len(), 1);
    let (n, wanted) = &all[0];
    assert!(wanted.title.contains(&s.at.to_string()) && wanted.several);
    assert_eq!(wanted.kinds, ["image/*"]);
    let file = folder.join("archivo.html");
    // One that nobody asked for is not of anyone.
    w.app.event(Event::Picked(n + 1000, Ok(vec![file.clone()])));
    w.app.event(Event::Picked(*n, Ok(vec![file.clone()])));
    w.until("el archivo", |a| a.tab().unwrap().title == "elegido");
    // It goes to another document while the dialog is open.
    w.press(500.0, 400.0, 0);
    let (n, _) = asked(&mut w).remove(0);
    w.app.open(address("/otra"));
    w.until("la otra", |a| {
        a.tab().unwrap().url().unwrap().path() == "/otra"
    });
    w.loaded();
    w.app.event(Event::Picked(n, Ok(vec![file])));
    assert!(asked(&mut w).is_empty());
    assert_eq!(w.app.tab().unwrap().title, "-");
    // What cannot be read is told, and nobody waits.
    w.press(500.0, 400.0, 0);
    let (n, _) = asked(&mut w).remove(0);
    w.app.event(Event::Picked(n, Ok(vec!["/dev/zero".into()])));
    w.until("el aviso", |a| a.tab().unwrap().dialog.is_some());
    w.app.answer(true);
    w.until("cancelado", |a| a.tab().unwrap().title == "nada");
}

/// An answer that never ends: it is the main process who has to hold it, not the page.
#[test]
fn an_endless_answer_waits_for_its_reader() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut first = String::new();
                let mut r = BufReader::new(c.try_clone().unwrap());
                let _ = r.read_line(&mut first);
                let more = if first.contains(" / ") {
                    "Content-Length: 1\r\n\r\nx"
                } else {
                    "\r\n"
                };
                let _ = write!(c, "HTTP/1.1 200 X\r\nContent-Type: text/html\r\n{more}");
                while !first.contains(" / ") && c.write_all(&[b'x'; 65536]).is_ok() {}
            });
        }
    });
    let mut t = Taken::with(&[("web.example", at)]);
    let service = t.desk.service().clone();
    t.open(&service, 1, "http://web.example/");
    let ask = |t: &mut Taken, id, document| {
        let _ = t.desk.handle(ToShell::Flow {
            id,
            document,
            fetch: wants("http://web.example/sinfin", Destination::Empty),
        });
    };
    // A document that does not exist cannot ask either.
    ask(&mut t, 5, 99);
    assert!(matches!(t.next(), ToPage::Reply { result: Err(_), .. }));
    ask(&mut t, 6, 1);
    assert!(matches!(t.next(), ToPage::Head { id: 6, .. }));
    let arrived = |t: &Taken| {
        let mut n = 0;
        while let Ok(m) = t.rx.recv_timeout(Duration::from_millis(500)) {
            match m {
                ToPage::Piece { id: 6, data } => n += data.0.len(),
                _ => panic!("no es un trozo"),
            }
        }
        n
    };
    let window = 1 << 20;
    let n = arrived(&t);
    assert!(n > 0 && n <= window, "{n}");
    // It says that it has read more than there was: that does not open the door for the rest.
    for id in [6, 6, 7] {
        let _ = t.desk.handle(ToShell::Taken {
            id,
            bytes: u32::MAX,
        });
    }
    let n = arrived(&t);
    assert!(n > 0 && n <= 2 * window, "{n}");
    // Neither does repeating its number.
    ask(&mut t, 6, 1);
    assert!(matches!(
        t.next(),
        ToPage::Reply {
            id: 6,
            result: Err(_)
        }
    ));
    let _ = t.desk.handle(ToShell::Cancel { id: 6 });
    assert!(matches!(
        t.next(),
        ToPage::End {
            id: 6,
            error: Some(_)
        }
    ));
}

#[test]
fn a_socket_is_of_the_document_that_the_main_process_knows() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(vec![]));
    let log = asked.clone();
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut r = BufReader::new(c.try_clone().unwrap());
            let mut t = String::new();
            while !t.ends_with("\r\n\r\n") && r.read_line(&mut t).unwrap_or(0) > 0 {}
            log.lock().unwrap().push(t.clone());
            let out = match header(&t, "sec-websocket-key") {
                // A server that does not stop talking.
                Some(k) => {
                    let head = format!("HTTP/1.1 101 X\r\nUpgrade: websocket\r\nConnection: upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", lb_net::ws::accept(&k));
                    [head.as_bytes(), &[&[0x82, 0x7e, 0xff, 0xff][..], &[7; 65535]].concat().repeat(200)].concat()
                }
                None => format!("HTTP/1.1 200 X\r\nConnection: close\r\n{COOKIES}Content-Type: text/html\r\n\r\nx").into(),
            };
            std::thread::spawn(move || c.write_all(&out));
        }
    });
    let mut t = Taken::with(&[("banco.example", at), ("malo.example", at)]);
    let service = t.desk.service().clone();
    t.open(&service, 1, "http://banco.example/");
    assert!(t.frame(10, wants("http://malo.example/anuncio", Destination::Frame)));
    let ask = |t: &mut Taken, id, document, url: &str| {
        let _ = t.desk.handle(ToShell::Socket {
            id,
            document,
            url: u(url),
            protocols: vec![],
        });
        t.next()
    };
    let refused = |m| {
        matches!(
            m,
            ToPage::Closed {
                clean: false,
                error: Some(_),
                ..
            }
        )
    };
    let before = asked.lock().unwrap().len();
    // One that does not exist, this computer, and something that is not a socket.
    assert!(refused(ask(&mut t, 20, 99, "ws://banco.example/")));
    assert!(refused(ask(
        &mut t,
        21,
        1,
        &format!("ws://127.0.0.1:{}/", at.port())
    )));
    assert!(refused(ask(&mut t, 22, 1, "file:///etc/passwd")));
    assert_eq!(asked.lock().unwrap().len(), before);
    // The advertisement speaks in its own name, and without the cookies of the bank.
    assert!(matches!(
        ask(&mut t, 23, 10, "ws://banco.example/"),
        ToPage::Connected { id: 23, .. }
    ));
    let r = asked.lock().unwrap().last().unwrap().clone();
    assert_eq!(header(&r, "cookie"), None, "{r}");
    assert_eq!(header(&r, "origin").as_deref(), Some("http://malo.example"));
    // And what it is told waits for it.
    let mut n = 0;
    while let Ok(m) = t.rx.recv_timeout(Duration::from_millis(500)) {
        assert!(matches!(m, ToPage::Message { id: 23, .. }));
        n += 1;
    }
    assert!((1..=16).contains(&n), "{n}");
    // Nobody connects to a number that is not theirs, nor speaks through one that has closed.
    let _ = t.desk.handle(ToShell::Cancel { id: 23 });
    assert!(matches!(t.next(), ToPage::Closed { id: 23, .. }));
    for id in [23, 99] {
        let data = Blob(Arc::new(vec![0; 10]));
        let _ = t.desk.handle(ToShell::Say {
            id,
            text: false,
            data,
        });
        let _ = t.desk.handle(ToShell::Hang {
            id,
            code: Some(1000),
            reason: String::new(),
        });
    }
    assert!(matches!(
        ask(&mut t, 24, 1, "ws://banco.example/"),
        ToPage::Connected { .. }
    ));
    let r = asked.lock().unwrap().last().unwrap().clone();
    assert_eq!(header(&r, "cookie").as_deref(), Some("estricta=1; laxa=1"));
}

/// Two tabs that know each other and what a taken process would say from each one.
#[test]
fn a_window_only_gets_what_is_for_it() {
    let s = site(|p| {
        let header = match p {
            "/sola" => "Cross-Origin-Opener-Policy: same-origin\r\n",
            "/caja" => "Content-Security-Policy: sandbox allow-scripts allow-popups\r\n",
            _ => "",
        };
        let body = match p {
            "/" | "/caja" => {
                "<title>Una</title><body style=height:500px onclick=\"p = window.open('about:blank'); document.title = String(p)\">x"
            }
            _ => "<title>Otra</title>x",
        };
        (header.into(), body.into())
    });
    let mut w = Window::new("para-ella", true, (1000.0, 700.0));
    let one = format!("http://{}", s.at);
    let two = format!("http://localhost:{}", s.at.port());
    let r = w.app.page_rect();
    // In a sandbox, not even the window.
    w.app.new_tab(Some(u(&format!("{one}/caja"))), true);
    w.until("la caja", |a| a.tab().unwrap().title == "Una");
    w.loaded();
    w.press(r.x + 200.0, r.y + 200.0, 0);
    w.until("que diga que no", |a| a.tab().unwrap().title == "null");
    assert_eq!(w.app.tabs.len(), 1);

    let say = |w: &mut Window, tab: usize, m: ToShell| w.app.pretend(tab, m);
    for (path, together) in [("/otra", true), ("/sola", false)] {
        w.app.new_tab(Some(u(&format!("{one}/"))), true);
        w.until("la página", |a| a.tab().unwrap().title == "Una");
        w.loaded();
        let (a, opener) = (w.app.active, w.app.tab().unwrap().id);
        w.press(r.x + 200.0, r.y + 200.0, 0);
        w.until("la ventana", |x| x.tab().unwrap().id != opener);
        w.loaded();
        let b = w.app.active;
        let number = w.app.links()[0];
        let document = |w: &Window, i: usize| {
            let p = w.app.tabs[i].process().unwrap();
            p.desk.document().unwrap()
        };
        let from = document(&w, a);
        let steer = |peer, url: &str| ToShell::Steer {
            document: from,
            peer,
            url: Some(u(url)),
        };
        // Neither a number that is not its own nor another kind of address.
        say(&mut w, a, steer(number + 1, &format!("{two}/mal")));
        say(&mut w, a, steer(number, "file:///etc/passwd"));
        say(&mut w, a, steer(number, "liminal:historial"));
        assert_eq!(w.app.tabs[b].url().unwrap().to_string(), "about:blank");
        assert!(!w.app.tabs[b].is_loading());
        say(&mut w, a, steer(number, &format!("{two}{path}")));
        w.until("la otra", |a| a.tab().unwrap().title == "Otra");
        w.loaded();
        assert_eq!(w.app.links().len(), usize::from(together), "{path}");
        let to = document(&w, b);
        let titles = |w: &mut Window| {
            for _ in 0..10 {
                w.pump(Duration::from_millis(20));
            }
            (
                w.app.tabs[a].url().unwrap().to_string(),
                w.app.tabs[b].url().unwrap().to_string(),
            )
        };
        let before = titles(&mut w);
        // Another site does not take the first one anywhere, nor closes it, nor speaks as if it were a frame of it.
        for m in [
            ToShell::Steer {
                document: to,
                peer: 0,
                url: Some(u(&format!("{two}/mal"))),
            },
            ToShell::Shut {
                document: to,
                peer: Some(0),
            },
            ToShell::Shut {
                document: from,
                peer: None,
            },
            ToShell::Steer {
                document: from,
                peer: number,
                url: Some(u(&format!("{two}/mal"))),
            },
        ] {
            say(&mut w, b, m);
        }
        // Nor does the first one close itself: a person opened it.
        say(
            &mut w,
            a,
            ToShell::Shut {
                document: from,
                peer: None,
            },
        );
        assert_eq!(titles(&mut w), before);
        // What is not understood is not a message.
        let post = ToShell::Post {
            document: from,
            peer: number,
            target: "*".into(),
            data: Blob(vec![9; 40].into()),
        };
        say(&mut w, a, post);
        titles(&mut w);
        assert!(!w.app.tabs[b].crashed);
        say(
            &mut w,
            b,
            ToShell::Shut {
                document: to,
                peer: None,
            },
        );
        assert!(w.app.links().is_empty());
        assert_eq!(w.app.active, if together { a } else { w.app.active });
    }
    assert!(s.last("/mal").is_none());
}

/// The page process has very few system calls, and `ring` asks the processor and the system for things.
#[test]
fn makes_keys_inside_its_walls() {
    let s = site(|_| {
        let script = "const a = {name: 'ECDSA', namedCurve: 'P-256', hash: 'SHA-256'}, s = crypto.subtle; (async () => { \
            const k = await s.generateKey(a, false, ['sign', 'verify']), d = new Uint8Array(9); \
            document.title = 'firma ' + await s.verify(a, k.publicKey, await s.sign(a, k.privateKey, d), d); })()";
        (String::new(), format!("<script>{script}</script>x"))
    });
    let mut w = Window::new("claves", true, (600.0, 400.0));
    w.app.new_tab(Some(u(&format!("http://{}/", s.at))), true);
    w.until("la firma", |a| a.tab().unwrap().title == "firma true");
}

#[test]
fn the_databases_are_of_the_origin_that_the_main_process_knows() {
    use lb_page::data::{News, Order, Store, Work};
    let s = site(|_| (String::new(), "x".into()));
    let mut t = Taken::new(&s, &["web.example", "sub.web.example", "malo.example"]);
    let service = t.desk.service().clone();
    let say = |t: &mut Taken, document: u64, conn: u64, order: Order| {
        t.desk
            .handle(ToShell::Data {
                document,
                conn,
                order,
            })
            .unwrap();
    };
    let next = |t: &Taken| match t.next() {
        ToPage::Data { conn, news } => (conn, news),
        m => panic!("{m:?}"),
    };
    let names = |t: &mut Taken, document: u64| {
        say(t, document, 99, Order::List);
        match next(t).1 {
            News::Names { all } => all.len(),
            n => panic!("{n:?}"),
        }
    };
    t.open(&service, 1, "http://web.example/");
    let open = |name: &str| Order::Open {
        name: name.into(),
        version: None,
    };
    say(&mut t, 1, 5, open("cuentas"));
    assert!(matches!(next(&t), (5, News::Upgrade { .. })));
    // Without the page of the browser, anything can be said: none of it is a reason to stop.
    let work = |tx, work| Order::Do {
        tx,
        request: 6,
        work,
    };
    let store = |name: &str| Work::NewStore {
        store: Store {
            name: name.into(),
            path: String::new(),
            numbers: false,
            indexes: vec![],
        },
    };
    say(&mut t, 1, 5, work(5, store("a")));
    assert_eq!(next(&t).1, News::Done { request: 6 });
    say(&mut t, 1, 5, work(8, store("b")));
    assert!(matches!(next(&t).1, News::Failed { .. }));
    say(&mut t, 1, 5, open("otra"));
    assert!(matches!(next(&t).1, News::Failed { .. }));
    let put = Work::Put {
        store: "a".into(),
        key: None,
        value: Blob::default(),
        entries: vec![("nada".into(), Blob::default())],
        add: true,
    };
    say(&mut t, 1, 5, work(5, put));
    assert!(matches!(next(&t).1, News::Failed { .. }));
    say(&mut t, 1, 5, Order::Commit { tx: 5 });
    assert_eq!(next(&t).1, News::Finished { tx: 5, error: None });
    assert_eq!(names(&mut t, 1), 1);
    // A document that is not its own, and a part of its own with no rights.
    say(&mut t, 2, 7, open("cuentas"));
    assert!(matches!(next(&t), (7, News::Failed { .. })));
    t.desk
        .handle(ToShell::Apart { document: 3, of: 1 })
        .unwrap();
    assert_eq!(names(&mut t, 3), 0);

    // Neither does another origin see them, even of the same site; and the same one does, after closing.
    t.open(&service, 10, "http://sub.web.example/");
    assert_eq!(names(&mut t, 10), 0);
    t.open(&service, 11, "http://malo.example/");
    assert_eq!(names(&mut t, 11), 0);
    // This profile is not kept, so someone has to be looking.
    let mut other = Taken::on(service.clone());
    other.open(&service, 20, "http://web.example/");
    say(&mut other, 20, 1, open("cuentas"));
    next(&other);
    say(&mut other, 20, 1, Order::Commit { tx: 1 });
    next(&other);
    t.open(&service, 12, "http://web.example/");
    assert_eq!(names(&mut t, 12), 1);
    service.clear_data().unwrap();
    assert_eq!(next(&other), (1, News::Lost));
    assert_eq!(names(&mut t, 12), 0);
}
