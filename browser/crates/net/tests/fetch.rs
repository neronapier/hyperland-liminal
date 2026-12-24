//! The whole way of a request, against a server of our own. Nothing goes out of the computer.
mod common;
use common::{Asked, Authority, Server, ok, reply};
use lb_net::{
    Blocked, CacheMode, Cancel, CertificateProblem, Client, Config, Credentials, Destination,
    Error, Fetcher, Mode, Redirect, Request, Response, Result, Tainting, Url,
};
use std::{io::Write, sync::Arc, thread, time::Duration};

fn fetcher(names: &[(&str, &Server)]) -> Arc<Fetcher> {
    with_roots(names, None)
}
fn with_roots(names: &[(&str, &Server)], roots: Option<rustls::RootCertStore>) -> Arc<Fetcher> {
    Fetcher::new(Config {
        roots: Some(roots.unwrap_or_else(rustls::RootCertStore::empty)),
        names: names
            .iter()
            .map(|(n, s)| ((*n).to_string(), s.address))
            .collect(),
        language: "es".into(),
        ..Config::default()
    })
    .unwrap()
}
fn u(s: &str) -> Url {
    s.parse().unwrap()
}
fn get(f: &Arc<Fetcher>, url: &str) -> Result<Response> {
    f.fetch(Request::navigate(u(url)), &Cancel::default())
}
fn text(r: &Response) -> String {
    String::from_utf8_lossy(&r.body).into()
}
fn page(url: &str) -> Arc<Client> {
    Arc::new(Client::new(u(url)))
}
fn from(f: &Arc<Fetcher>, c: &Arc<Client>, url: &str, d: Destination) -> Result<Response> {
    f.fetch(Request::resource(u(url), d, c.clone()), &Cancel::default())
}
fn cors(url: &str, c: &Arc<Client>) -> Request {
    Request {
        mode: Mode::Cors,
        ..Request::resource(u(url), Destination::Empty, c.clone())
    }
}

#[test]
fn connections_are_reused_and_nothing_is_told() {
    let s = Server::start(|a| ok("Content-Type: text/plain", &a.target));
    let f = fetcher(&[]);
    for i in 0..5 {
        assert_eq!(
            text(&get(&f, &s.url(&format!("/{i}")).to_string()).unwrap()),
            format!("/{i}")
        );
    }
    let asked = s.asked();
    assert!(asked.iter().all(|a| a.connection == 1), "{asked:?}");
    let agent = asked[0].header("user-agent");
    assert!(agent.contains("LiminalBrowser") && !agent.contains("Linux"));
    assert_eq!(asked[0].header("accept-language"), "es,en;q=0.5");
}

#[test]
fn a_connection_closed_while_idle_is_opened_again() {
    // It promises to go on, and closes.
    let s = Server::start(|_| {
        b"HTTP/1.1 200 X\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n0\r\n\r\n".to_vec()
    });
    let f = fetcher(&[]);
    for _ in 0..3 {
        assert_eq!(text(&get(&f, &s.url("/").to_string()).unwrap()), "a");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn redirections() {
    let s = Server::start(|a| match a.target.as_str() {
        "/303" => reply(303, "Location: /fin?x=ñ", b""),
        "/307" => reply(307, "Location: fin", b""),
        "/bucle" => reply(302, "Location: /bucle", b""),
        "/archivo" => reply(302, "Location: file:///etc/passwd", b""),
        _ => ok("", &format!("{} {}", a.method, a.body.len())),
    });
    let f = fetcher(&[]);
    let post = |p: &str| {
        let r = Request {
            method: "POST".into(),
            body: b"abc".to_vec(),
            ..Request::navigate(s.url(p))
        };
        f.fetch(r, &Cancel::default())
    };
    let r = post("/303#aqui").unwrap();
    assert_eq!(text(&r), "GET 0");
    assert!(
        r.redirected && r.url.to_string().ends_with("/fin?x=%C3%B1#aqui"),
        "{}",
        r.url
    );
    assert_eq!(text(&post("/307").unwrap()), "POST 3");
    assert_eq!(post("/bucle").unwrap_err(), Error::TooManyRedirects);
    assert_eq!(
        post("/archivo").unwrap_err(),
        Error::Blocked(Blocked::Scheme)
    );
    let manual = Request {
        redirect: Redirect::Manual,
        ..Request::get(s.url("/303"))
    };
    let r = f.fetch(manual, &Cancel::default()).unwrap();
    assert_eq!(r.tainting, Tainting::OpaqueRedirect);
}

#[test]
fn compression() {
    const TEXT: &str = "hola, hola, hola, hola desde el servidor";
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }
    let s = Server::start(|a| {
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
        let mut zlib = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::best());
        let mut raw = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::best());
        gz.write_all(TEXT.as_bytes()).unwrap();
        zlib.write_all(TEXT.as_bytes()).unwrap();
        raw.write_all(TEXT.as_bytes()).unwrap();
        let gz = gz.finish().unwrap();
        match a.target.as_str() {
            "/gzip" => reply(200, "Content-Encoding: gzip", &gz),
            "/cortado" => reply(200, "Content-Encoding: gzip", &gz[..20]),
            "/roto" => reply(200, "Content-Encoding: br", b"esto no es brotli"),
            "/zlib" => reply(200, "Content-Encoding: deflate", &zlib.finish().unwrap()),
            "/raw" => reply(200, "Content-Encoding: deflate", &raw.finish().unwrap()),
            "/br" => reply(200, "Content-Encoding: br", &hex(BROTLI)),
            "/zstd" => reply(200, "Content-Encoding: zstd", &hex(ZSTD)),
            "/vacio" => reply(200, "Content-Encoding: gzip", b""),
            _ => {
                // 200 MB of zeros in 200 KB.
                let mut e = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
                let block = vec![0; 1 << 20];
                (0..200).for_each(|_| e.write_all(&block).unwrap());
                reply(200, "Content-Encoding: gzip", &e.finish().unwrap())
            }
        }
    });
    let f = fetcher(&[]);
    let get = |p: &str| get(&f, &s.url(p).to_string());
    for p in ["/gzip", "/zlib", "/raw", "/br", "/zstd"] {
        assert_eq!(text(&get(p).unwrap()), TEXT, "{p}");
    }
    assert_eq!(text(&get("/vacio").unwrap()), "");
    assert_eq!(get("/cortado").unwrap_err(), Error::ConnectionLost);
    assert_eq!(get("/roto").unwrap_err(), Error::Protocol);
    assert_eq!(get("/bomba").unwrap_err(), Error::TooBig);
}

#[test]
fn cookies_first_party_only() {
    let s = Server::start(|a| match a.target.as_str() {
        "/poner" => ok(
            "Set-Cookie: a=1; SameSite=Strict|Set-Cookie: b=2; HttpOnly",
            "",
        ),
        _ => ok("", a.header("cookie")),
    });
    let f = fetcher(&[("tienda.example", &s), ("otro.example", &s)]);
    get(&f, "http://tienda.example/poner").unwrap();
    assert_eq!(
        text(&get(&f, "http://tienda.example/").unwrap()),
        "a=1; b=2"
    );
    let own = page("http://tienda.example/");
    assert_eq!(f.script_cookies(&own), "a=1");
    f.set_script_cookie(&own, "c=3");
    f.set_script_cookie(&own, "b=robada");
    let r = from(&f, &own, "http://tienda.example/x", Destination::Script).unwrap();
    assert_eq!(text(&r), "a=1; b=2; c=3");
    // Within another page, none. Following a link from another one, all but the strict.
    let other = page("http://otro.example/");
    from(&f, &other, "http://tienda.example/x", Destination::Image).unwrap();
    assert_eq!(s.asked().last().unwrap().header("cookie"), "");
    let link = Request {
        client: Some(other.clone()),
        ..Request::navigate(u("http://tienda.example/"))
    };
    let r = f.fetch(link, &Cancel::default()).unwrap();
    assert_eq!(text(&r), "b=2; c=3");
    from(
        &f,
        &other,
        "http://tienda.example/poner",
        Destination::Image,
    )
    .unwrap();
    assert!(
        !r.headers
            .0
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("set-cookie"))
    );
}

#[test]
fn cache() {
    let s = Server::start(|a| match a.target.as_str() {
        "/fijo" => ok("Cache-Control: max-age=100", "x"),
        "/etag" if a.header("if-none-match") == "\"1\"" => reply(304, "X-Nuevo: si", b""),
        "/etag" => ok("Cache-Control: no-cache|ETag: \"1\"|X-Nuevo: no", "y"),
        _ => ok("Cache-Control: no-store", "z"),
    });
    let f = fetcher(&[("a.example", &s), ("b.example", &s), ("c.example", &s)]);
    let count = || s.asked().len();
    assert!(!get(&f, "http://a.example/fijo").unwrap().from_cache);
    assert!(get(&f, "http://a.example/fijo").unwrap().from_cache);
    assert_eq!(count(), 1);
    let reload = Request {
        cache: CacheMode::Reload,
        ..Request::navigate(u("http://a.example/fijo"))
    };
    assert!(!f.fetch(reload, &Cancel::default()).unwrap().from_cache);
    get(&f, "http://a.example/etag").unwrap();
    let r = get(&f, "http://a.example/etag").unwrap();
    assert_eq!(
        (text(&r).as_str(), r.headers.get("x-nuevo")),
        ("y", Some("si"))
    );
    get(&f, "http://a.example/nada").unwrap();
    get(&f, "http://a.example/nada").unwrap();
    assert_eq!(count(), 6);
    // What a page loaded cannot be found out from another one.
    let load = |top: &str| {
        from(&f, &page(top), "http://c.example/fijo", Destination::Image)
            .unwrap()
            .from_cache
    };
    assert!(!load("http://a.example/") && load("http://a.example/"));
    assert!(!load("http://b.example/"));
}

#[test]
fn cors_rules() {
    let s = Server::start(|a| {
        let origin = a.header("origin").to_string();
        match (a.method.as_str(), a.target.as_str()) {
            (_, "/cerrado") => ok("", "secreto"),
            (_, "/todos") => ok("Access-Control-Allow-Origin: *|X-A: 1|Set-Cookie: z=1", "t"),
            ("OPTIONS", "/previo") => reply(
                204,
                &format!(
                    "Access-Control-Allow-Origin: {origin}|Access-Control-Allow-Methods: PUT|Access-Control-Allow-Headers: x-mio|Access-Control-Max-Age: 60"
                ),
                b"",
            ),
            (_, "/previo") => ok(
                &format!(
                    "Access-Control-Allow-Origin: {origin}|Access-Control-Expose-Headers: X-A|X-A: 1|X-B: 2"
                ),
                &a.method,
            ),
            _ => reply(403, "", b""),
        }
    });
    let f = fetcher(&[("api.example", &s)]);
    let c = page("http://web.example/");
    let run = |r: Request| f.fetch(r, &Cancel::default());
    let blocked = Error::Blocked(Blocked::Cors);
    assert_eq!(
        run(cors("http://api.example/cerrado", &c)).unwrap_err(),
        blocked
    );
    let r = run(cors("http://api.example/todos", &c));
    assert_eq!(
        r.unwrap_err(),
        blocked,
        "with credentials a star is not enough"
    );
    let anonymous = Request {
        credentials: Credentials::Omit,
        ..cors("http://api.example/todos", &c)
    };
    let r = run(anonymous).unwrap();
    assert_eq!(
        (text(&r).as_str(), r.tainting, r.headers.get("x-a")),
        ("t", Tainting::Cors, None)
    );
    let put = |header: &str| {
        let mut r = Request {
            method: "PUT".into(),
            credentials: Credentials::Omit,
            ..cors("http://api.example/previo", &c)
        };
        r.headers.set(header, "1");
        r.headers.set("Host", "falso");
        run(r)
    };
    let r = put("X-Mio").unwrap();
    assert_eq!(
        (r.headers.get("x-a"), r.headers.get("x-b")),
        (Some("1"), None)
    );
    put("X-Mio").unwrap();
    assert_eq!(put("X-Otro").unwrap_err(), blocked);
    let previous = s.asked().iter().filter(|a| a.method == "OPTIONS").count();
    assert_eq!(previous, 2, "the first permission is remembered");
    assert!(s.asked().iter().all(|a| a.header("host") == "api.example"));
    // Without asking for permission it can be drawn, but script only sees that there is something.
    let r = from(&f, &c, "http://api.example/todos", Destination::Image).unwrap();
    assert_eq!((r.tainting, r.headers.0.len()), (Tainting::Opaque, 0));
}

#[test]
fn data_of_others_does_not_reach_the_page() {
    let s = Server::start(|a| match a.target.as_str() {
        "/json" => ok("Content-Type: application/json", "{\"saldo\": 1}"),
        "/js" => ok(
            "Content-Type: text/plain|X-Content-Type-Options: nosniff",
            "x",
        ),
        _ => ok("Content-Type: image/png", "\u{89}PNG"),
    });
    let f = fetcher(&[("banco.example", &s)]);
    let c = page("http://web.example/");
    let load = |p: &str, d| from(&f, &c, &format!("http://banco.example{p}"), d);
    assert_eq!(load("/json", Destination::Image).unwrap().body.len(), 0);
    assert_eq!(load("/json", Destination::Script).unwrap().body.len(), 0);
    assert!(!load("/png", Destination::Image).unwrap().body.is_empty());
    assert!(load("/js", Destination::Script).is_err());
}

#[test]
fn certificates() {
    let ca = Authority::new();
    let hello = |_: &Asked| {
        ok(
            "Strict-Transport-Security: max-age=100; includeSubDomains",
            "hola",
        )
    };
    let good = Server::tls(ca.server("bueno.example", (2020, 2040)), hello);
    let old = Server::tls(ca.server("viejo.example", (2010, 2011)), hello);
    let early = Server::tls(ca.server("pronto.example", (2040, 2041)), hello);
    let stranger = Server::tls(Authority::new().server("raro.example", (2020, 2040)), hello);
    let f = with_roots(
        &[
            ("bueno.example", &good),
            ("sub.bueno.example", &good),
            ("viejo.example", &old),
            ("pronto.example", &early),
            ("raro.example", &stranger),
        ],
        Some(ca.roots),
    );
    let r = get(&f, "https://bueno.example/").unwrap();
    let sec = r.security.clone().unwrap();
    assert_eq!(
        (sec.protocol.as_str(), sec.issuer.as_str()),
        ("TLS 1.3", "Autoridad de prueba")
    );
    assert_eq!(
        lb_net::date::format(sec.valid_until),
        "Sun, 01 Jan 2040 00:00:00 GMT"
    );
    use CertificateProblem as P;
    for (name, e) in [
        ("sub.bueno.example", P::WrongName),
        ("viejo.example", P::Expired),
        ("pronto.example", P::NotYetValid),
        ("raro.example", P::UnknownIssuer),
    ] {
        let r = get(&f, &format!("https://{name}/"));
        assert_eq!(r.unwrap_err(), Error::Certificate(e), "{name}");
    }
    // It asked for TLS always: from now on `http:` is not even tried.
    assert_eq!(
        get(&f, "http://bueno.example/").unwrap().url.scheme(),
        "https"
    );
}

#[test]
fn mixed_content_and_policies() {
    let ca = Authority::new();
    let s = Server::tls(ca.server("web.example", (2020, 2040)), |a| {
        ok(
            "Content-Security-Policy: script-src 'self'; connect-src 'none'",
            &a.target,
        )
    });
    let f = with_roots(&[("web.example", &s)], Some(ca.roots));
    let r = get(&f, "https://web.example/").unwrap();
    let c = Arc::new(f.client_of(&r.head, None));
    let load = |url: &str, d| from(&f, &c, url, d).map(|r| r.url.scheme().to_string());
    let blocked = |b| Err(Error::Blocked(b));
    assert_eq!(
        load("http://web.example/a.js", Destination::Script),
        blocked(Blocked::MixedContent)
    );
    assert_eq!(
        load("http://web.example/a.png", Destination::Image),
        Ok("https".into())
    );
    assert_eq!(
        load("https://cdn.example/a.js", Destination::Script),
        blocked(Blocked::Csp)
    );
    assert_eq!(
        load("https://web.example/a.js", Destination::Script),
        Ok("https".into())
    );
    assert_eq!(
        load("https://web.example/a", Destination::Empty),
        blocked(Blocked::Csp)
    );
}

#[test]
fn files_of_the_computer() {
    let dir = std::env::temp_dir().join(format!("lb-net-{}", std::process::id()));
    let site = dir.join("mi web ñ");
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(site.join("a.html"), "<p>hola").unwrap();
    std::fs::write(site.join("b.css"), "p{}").unwrap();
    std::fs::write(dir.join("secreto.css"), "x").unwrap();
    std::os::unix::fs::symlink(dir.join("secreto.css"), site.join("enlace.css")).unwrap();
    let f = fetcher(&[]);
    let url = |p: &std::path::Path| Url::from_file_path(p).unwrap().to_string();
    let r = get(&f, &url(&site.join("a.html"))).unwrap();
    assert_eq!(
        (text(&r).as_str(), r.headers.get("content-type")),
        ("<p>hola", Some("text/html"))
    );
    let c = Arc::new(f.client_of(&r.head, None));
    let style =
        |c: &Arc<Client>, p: &std::path::Path| from(&f, c, &url(p), Destination::Style).map(|_| ());
    let denied = Err(Error::Blocked(Blocked::FileAccess));
    assert_eq!(style(&c, &site.join("b.css")), Ok(()));
    assert_eq!(style(&c, &dir.join("secreto.css")), denied);
    assert_eq!(style(&c, &site.join("enlace.css")), denied);
    assert_eq!(
        style(&page("https://web.example/"), &site.join("b.css")),
        denied
    );
    let nav = Request {
        client: Some(page("https://web.example/")),
        ..Request::navigate(u(&url(&site.join("a.html"))))
    };
    assert_eq!(f.fetch(nav, &Cancel::default()).map(|_| ()), denied);
    assert_eq!(
        get(&f, "file:///no/existe").unwrap_err(),
        Error::FileNotFound
    );
    assert_eq!(get(&f, "file:///dev/zero").unwrap_err(), Error::FileDenied);
    assert!(text(&get(&f, &url(&dir)).unwrap()).contains("mi web ñ/"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_goes_wrong() {
    let s = Server::start(|a| match a.target.as_str() {
        "/lento" => {
            thread::sleep(Duration::from_secs(20));
            vec![]
        }
        "/cierra" => vec![],
        _ => b"HTTP/1.1 200 X\r\nContent-Length: 100\r\nX-Cierra: si\r\n\r\ncorto".to_vec(),
    });
    let f = fetcher(&[]);
    let go = |p: &str| get(&f, &s.url(p).to_string());
    assert_eq!(go("/cierra").unwrap_err(), Error::ConnectionLost);
    assert_eq!(go("/corto").unwrap_err(), Error::ConnectionLost);
    let cancel = Cancel::default();
    let later = cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(200));
        later.cancel();
    });
    let start = std::time::Instant::now();
    let r = f.fetch(Request::navigate(s.url("/lento")), &cancel);
    assert_eq!(r.unwrap_err(), Error::Cancelled);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(
        get(&f, "http://127.0.0.1:1/").unwrap_err(),
        Error::Blocked(Blocked::BadPort)
    );
    assert_eq!(get(&f, "http://127.0.0.1:47/").unwrap_err(), Error::Refused);
    assert_eq!(
        get(&f, "javascript:1").unwrap_err(),
        Error::Blocked(Blocked::Scheme)
    );
}

#[test]
fn many_at_once() {
    let s = Server::start(|a| {
        thread::sleep(Duration::from_millis(20));
        ok("", &a.target)
    });
    let f = fetcher(&[]);
    thread::scope(|t| {
        for i in 0..40 {
            let (f, s) = (&f, &s);
            t.spawn(move || {
                let p = format!("/{i}");
                assert_eq!(text(&get(f, &s.url(&p).to_string()).unwrap()), p);
            });
        }
    });
    let connections = s.asked().iter().map(|a| a.connection).max();
    assert!(connections <= Some(6), "{connections:?}");
}

const BROTLI: &str =
    "1f2700f81d076e2ccd5b5ed2196b9030b43751d62c646c727a104d3c91471ee08e46b313d0b5786f7d";
const ZSTD: &str =
    "28b52ffd0458f50000c0686f6c612c2020646573646520656c207365727669646f720100414a11cdc00ce2";

/// A network where IPv6 seems to work, but nothing comes back.
#[test]
fn a_silent_ipv6_does_not_make_anyone_wait() {
    use std::net::{SocketAddr, TcpListener, TcpStream};
    let Ok(mute) = TcpListener::bind("[::1]:0") else {
        eprintln!("este equipo no tiene IPv6: no se prueba");
        return;
    };
    // With nobody to accept them and no room to wait, the system does not even answer those that come next.
    rustix::net::listen(&mute, 0).unwrap();
    let six = mute.local_addr().unwrap();
    let wait = Duration::from_millis(300);
    let full: Vec<_> = (0..20)
        .map(|_| TcpStream::connect_timeout(&six, wait))
        .take_while(|r| r.is_ok())
        .collect();
    assert!(full.len() < 20, "sigue contestando");
    let s = Server::start(|_| ok("Content-Type: text/plain", "vivo"));
    let with = |all: Vec<SocketAddr>| {
        Fetcher::new(Config {
            roots: Some(rustls::RootCertStore::empty()),
            addresses: [("dos.example".to_string(), all)].into(),
            ..Config::default()
        })
        .unwrap()
    };
    let start = std::time::Instant::now();
    let f = with(vec![six, s.address]);
    assert_eq!(text(&get(&f, "http://dos.example/").unwrap()), "vivo");
    let took = start.elapsed();
    assert!(took < Duration::from_secs(2), "{took:?}");
    // And one that refuses does not even take that.
    drop(mute);
    let start = std::time::Instant::now();
    let f = with(vec![six, s.address]);
    assert_eq!(text(&get(&f, "http://dos.example/").unwrap()), "vivo");
    assert!(start.elapsed() < Duration::from_millis(250));
}
