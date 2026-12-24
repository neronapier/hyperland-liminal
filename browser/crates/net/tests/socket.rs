//! WebSocket against a server of our own, and what it may not be used for.
mod common;
use common::{Asked, Authority, Server, agrees, ok};
use lb_net::{
    Blocked, Cancel, Client, Config, Credentials, Destination, Error, Fetcher, Held, Origin,
    Request, Result, Url,
    ws::{Order, Said, Socket},
};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
};

fn u(s: &str) -> Url {
    s.parse().unwrap()
}
fn fetcher(names: &[(&str, &Server)], roots: rustls::RootCertStore) -> Arc<Fetcher> {
    Fetcher::new(Config {
        roots: Some(roots),
        names: (names.iter().map(|(n, s)| ((*n).to_string(), s.address))).collect(),
        max_loading: 20 << 20,
        ..Config::default()
    })
    .unwrap()
}
fn none() -> rustls::RootCertStore {
    rustls::RootCertStore::empty()
}
fn open(f: &Arc<Fetcher>, from: &str, to: &str, protocols: &[&str]) -> Result<Socket> {
    by(f, Client::new(u(from)), to, protocols)
}
fn by(f: &Arc<Fetcher>, c: Client, to: &str, protocols: &[&str]) -> Result<Socket> {
    let p: Vec<String> = protocols.iter().map(|p| (*p).into()).collect();
    f.socket(Arc::new(c), u(to), true, &p, &Cancel::default())
}

fn talk(f: &Arc<Fetcher>, s: Socket) -> (Sender<Order>, Receiver<Said>) {
    let (orders, rx) = channel();
    let (tx, said) = channel();
    let tx = Mutex::new(tx);
    let mut held = Held::new(f.clone());
    thread::spawn(move || {
        s.run(
            rx,
            move |n| held.set(n),
            move |m| {
                let _ = tx.lock().unwrap().send(m);
                Ok(())
            },
        );
    });
    (orders, said)
}
fn hear(r: &Receiver<Said>) -> Said {
    r.recv_timeout(Duration::from_secs(10)).expect("silencio")
}
fn text(t: &str) -> Order {
    Order::Send {
        text: true,
        data: Arc::new(t.as_bytes().to_vec()),
    }
}
fn message(t: &str) -> Said {
    Said::Message {
        text: true,
        data: t.into(),
    }
}
fn closed(code: u16, reason: &str, clean: bool) -> Said {
    Said::Closed {
        code,
        reason: reason.into(),
        clean,
    }
}

#[test]
fn there_and_back() {
    let a = Authority::new();
    let answer = |a: &Asked| {
        agrees(
            a,
            "Sec-WebSocket-Protocol: chat|Set-Cookie: s=2",
            b"\x81\x04hola",
        )
    };
    let safe = Server::tls(a.server("web.example", (2020, 2040)), answer);
    let f = fetcher(&[("web.example", &safe)], a.roots);
    let to = format!("wss://web.example:{}/a?b", safe.address.port());
    let mut held = vec![];
    for n in 0..3 {
        let s = open(&f, "https://web.example/", &to, &["otro", "chat"]).unwrap();
        assert_eq!(s.protocol, "chat");
        let (orders, said) = talk(&f, s);
        // It came together with the answer.
        assert_eq!(hear(&said), message("hola"));
        let big = "ñ".repeat(300_000);
        for t in ["uno", &big] {
            orders.send(text(t)).unwrap();
            let mut got = [hear(&said), hear(&said)];
            got.sort_by_key(|g| matches!(g, Said::Sent(_)));
            assert_eq!(got, [message(t), Said::Sent(t.len())]);
        }
        held.push(orders);
        if n == 2 {
            let o = held.pop().unwrap();
            o.send(Order::Close {
                code: Some(4000),
                reason: "adiós".into(),
            })
            .unwrap();
            assert_eq!(hear(&said), closed(4000, "adiós", true));
        }
    }
    let r = &safe.asked()[2];
    assert_eq!(
        (r.header("origin"), r.header("cookie")),
        ("https://web.example", "s=2")
    );
    assert_eq!((r.target.as_str(), r.header("referer")), ("/a?b", ""));
    assert_eq!(r.header("sec-websocket-protocol"), "otro, chat");
    let keys: Vec<_> = safe
        .asked()
        .iter()
        .map(|a| a.header("sec-websocket-key").to_string())
        .collect();
    assert!(keys[0] != keys[1] && keys[0].len() == 24);
}

#[test]
fn an_answer_that_is_not_right_is_not_a_socket() {
    let s = Server::start(|a| match a.target.as_str() {
        "/web" => ok("", "hola"),
        "/va" => common::reply(302, "Location: /bien", b""),
        "/clave" => agrees(&Asked::default(), "", b""),
        "/idioma" => agrees(a, "Sec-WebSocket-Protocol: otro", b""),
        "/extension" => agrees(a, "Sec-WebSocket-Extensions: permessage-deflate", b""),
        _ => agrees(a, "", b""),
    });
    let f = fetcher(&[("web.example", &s)], none());
    let go = |p: &str, l: &[&str]| {
        open(
            &f,
            "http://web.example/",
            &format!("ws://web.example{p}"),
            l,
        )
        .map(|_| ())
    };
    assert_eq!(go("/bien", &[]), Ok(()));
    for p in ["/web", "/va", "/clave", "/idioma", "/extension"] {
        assert_eq!(go(p, &["chat"]), Err(Error::Protocol), "{p}");
    }
    let before = s.asked().len();
    for l in [&["a", "a"][..], &["a b"], &["a\r\nX: 1"], &[""]] {
        assert_eq!(go("/bien", l), Err(Error::Protocol), "{l:?}");
    }
    assert_eq!(s.asked().len(), before);
}

#[test]
fn it_keeps_the_rules_of_the_page() {
    let s = Server::start(|a| agrees(a, "Set-Cookie: tercera=1", b""));
    let f = fetcher(&[("web.example", &s), ("malo.example", &s)], none());
    let warm = Request::navigate(u("http://web.example/"));
    drop(f.fetch(warm, &Cancel::default()));
    let with = |policy: &str| {
        let mut c = Client::new(u("http://web.example/"));
        Arc::make_mut(&mut c.policies).add(policy, false);
        c
    };
    let csp = Err(Error::Blocked(Blocked::Csp));
    for (policy, to, good) in [
        ("connect-src 'self'", "ws://web.example/", true),
        ("connect-src 'self'", "ws://malo.example/", false),
        ("default-src 'none'", "ws://web.example/", false),
        ("connect-src ws://malo.example", "ws://malo.example/", true),
        ("connect-src http://web.example", "ws://web.example/", true),
        ("connect-src wss:", "ws://web.example/", false),
    ] {
        let r = by(&f, with(policy), to, &[]).map(|_| ());
        assert_eq!(r, if good { Ok(()) } else { csp.clone() }, "{policy} {to}");
    }
    // Without cipher from a page that has it, to a port of another thing, or to what is not one.
    let blocked = |from: &str, to: &str| open(&f, from, to, &[]).map(|_| ()).unwrap_err();
    let is = Error::Blocked;
    assert_eq!(
        blocked("https://web.example/", "ws://web.example/"),
        is(Blocked::MixedContent)
    );
    assert_eq!(
        blocked("http://web.example/", "ws://web.example:25/"),
        is(Blocked::BadPort)
    );
    for to in ["http://web.example/", "file:///etc/passwd", "data:,x"] {
        assert_eq!(blocked("http://web.example/", to), is(Blocked::Scheme));
    }
    // To this computer, from outside.
    let port = s.address.port();
    let before = s.asked().len();
    for host in ["127.0.0.1", "localhost", "[::1]", "192.168.1.1"] {
        let to = format!("ws://{host}:{port}/");
        assert_eq!(
            blocked("http://web.example/", &to),
            is(Blocked::LocalNetwork),
            "{host}"
        );
    }
    assert_eq!(s.asked().len(), before);
    // Another site neither gets nor leaves cookies, and says who asks.
    open(&f, "http://web.example/", "ws://malo.example/", &[]).unwrap();
    open(&f, "http://web.example/", "ws://malo.example/", &[]).unwrap();
    let last = s.asked().pop().unwrap();
    assert_eq!(
        (last.header("cookie"), last.header("origin")),
        ("", "http://web.example")
    );
    let mut apart = Client::new(u("http://web.example/"));
    apart.origin = Origin::new_opaque();
    by(&f, apart, "ws://web.example/", &[]).unwrap();
    assert_eq!(s.asked().pop().unwrap().header("origin"), "null");
    let _ = (Credentials::Omit, Destination::Empty);
}

#[test]
fn a_hostile_server_does_not_get_far() {
    let s = Server::start(|a| {
        let then = match a.target.as_str() {
            "/mascara" => b"\x81\x81aaaab".to_vec(),
            "/enorme" => b"\x82\x7f\0\0\0\xff\0\0\0\0".to_vec(),
            // Under the limit of a message, but more than what there is room for.
            "/lleno" => [&b"\x82\x7f\0\0\0\0\x03\0\0\0"[..], &vec![0; 30 << 20]].concat(),
            "/pings" => b"\x89\x01!".repeat(200_000),
            _ => b"\x88\x02\x03\xe9".to_vec(),
        };
        agrees(a, "", &then)
    });
    let f = fetcher(&[("web.example", &s)], none());
    let end = |p: &str| {
        let s = open(
            &f,
            "http://web.example/",
            &format!("ws://web.example{p}"),
            &[],
        )
        .unwrap();
        let (_orders, said) = talk(&f, s);
        said.recv_timeout(Duration::from_secs(20))
    };
    for p in ["/mascara", "/enorme", "/lleno"] {
        assert_eq!(end(p), Ok(closed(1006, "", false)), "{p}");
    }
    assert_eq!(end("/adios"), Ok(closed(1001, "", true)));
    assert_eq!(f.loading(), 0);
    // It answers them or gives up, but it does not keep them.
    let s = open(&f, "http://web.example/", "ws://web.example/pings", &[]).unwrap();
    let (orders, said) = talk(&f, s);
    drop(orders);
    assert!(matches!(hear(&said), Said::Closed { .. }));
}
