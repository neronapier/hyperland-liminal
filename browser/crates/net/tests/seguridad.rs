//! What a hostile page, or its process once taken over, tries to get out of the network.
mod common;
use common::{Asked, Authority, Server, ok, reply};
use lb_net::{
    Blocked, Cancel, Client, Config, Credentials, Destination, Error, Fetcher, Mode, Origin,
    Redirect, Request, Response, Result, Url,
};
use std::{io::Write, sync::Arc};

fn u(s: &str) -> Url {
    s.parse().unwrap()
}
fn fetcher(names: &[(&str, &Server)]) -> Arc<Fetcher> {
    configured(names, Config::default())
}
fn configured(names: &[(&str, &Server)], c: Config) -> Arc<Fetcher> {
    Fetcher::new(Config {
        roots: Some(c.roots.unwrap_or_else(rustls::RootCertStore::empty)),
        names: names
            .iter()
            .map(|(n, s)| ((*n).to_string(), s.address))
            .collect(),
        ..c
    })
    .unwrap()
}
fn run(f: &Arc<Fetcher>, r: Request) -> Result<Response> {
    f.fetch(r, &Cancel::default())
}
fn page(url: &str) -> Arc<Client> {
    Arc::new(Client::new(u(url)))
}
fn asks(c: &Arc<Client>, url: &str, mode: Mode) -> Request {
    Request {
        mode,
        credentials: Credentials::Include,
        ..Request::resource(u(url), Destination::Empty, c.clone())
    }
}
fn echo() -> Server {
    Server::start(|a: &Asked| ok("Content-Type: text/plain", &a.target))
}

#[test]
fn a_method_cannot_carry_another_request() {
    let s = echo();
    let f = fetcher(&[("web.example", &s)]);
    let c = page("http://web.example/");
    for m in [
        "GET /robo HTTP/1.1\r\nHost: web.example\r\n\r\nGET",
        "GET /robo",
        "",
        "CONNECT",
        "trace",
    ] {
        for mode in [Mode::SameOrigin, Mode::NoCors, Mode::Cors, Mode::Navigate] {
            let r = Request {
                method: m.into(),
                ..asks(&c, "http://web.example/", mode)
            };
            assert!(run(&f, r).is_err(), "{m:?} {mode:?}");
        }
    }
    assert!(s.asked().is_empty(), "{:?}", s.asked());
}

#[test]
fn without_permission_only_what_a_form_could_send() {
    let s = echo();
    let f = fetcher(&[("banco.example", &s)]);
    let c = page("http://web.example/");
    let base = || asks(&c, "http://banco.example/", Mode::NoCors);
    let put = Request {
        method: "PUT".into(),
        ..base()
    };
    assert_eq!(run(&f, put).unwrap_err(), Error::Blocked(Blocked::Cors));
    for (n, v) in [
        ("X-Token", "1"),
        ("Content-Type", "application/json"),
        ("Authorization", "x"),
    ] {
        let mut r = Request {
            method: "POST".into(),
            body: b"{}".to_vec(),
            ..base()
        };
        r.headers.set(n, v);
        assert_eq!(
            run(&f, r).unwrap_err(),
            Error::Blocked(Blocked::Cors),
            "{n}"
        );
    }
    let delete = Request {
        method: "DELETE".into(),
        ..asks(&c, "http://banco.example/", Mode::Navigate)
    };
    assert!(run(&f, delete).is_err());
    assert!(s.asked().is_empty(), "{:?}", s.asked());
    let mut form = Request {
        method: "POST".into(),
        body: b"a=1".to_vec(),
        ..base()
    };
    form.headers
        .set("Content-Type", "application/x-www-form-urlencoded");
    assert!(run(&f, form).is_ok());
}

#[test]
fn a_redirection_that_is_not_followed_does_not_say_where_it_goes() {
    let s = Server::start(|_| reply(302, "Location: /entrada?clave=secreta|X-A: 1", b""));
    let f = fetcher(&[("banco.example", &s)]);
    let r = Request {
        redirect: Redirect::Manual,
        ..asks(
            &page("http://web.example/"),
            "http://banco.example/",
            Mode::NoCors,
        )
    };
    let r = run(&f, r).unwrap();
    assert!(r.headers.0.is_empty(), "{:?}", r.headers);
}

#[test]
fn a_boxed_document_is_not_of_the_site_that_wrote_it() {
    let s = echo();
    let f = fetcher(&[("web.example", &s)]);
    let c = Client::new(u("http://web.example/"));
    f.set_script_cookie(&c, "estricta=1; SameSite=Strict");
    let boxed = Arc::new(Client {
        origin: Origin::new_opaque(),
        ..c.clone()
    });
    run(&f, asks(&boxed, "http://web.example/1", Mode::NoCors)).unwrap();
    run(&f, asks(&Arc::new(c), "http://web.example/2", Mode::NoCors)).unwrap();
    let cookies: Vec<String> = s
        .asked()
        .iter()
        .map(|a| a.header("cookie").into())
        .collect();
    assert_eq!(cookies, ["", "estricta=1"]);
}

/// What others uploaded is served by some sites from their own name with `sandbox`.
#[test]
fn a_policy_with_sandbox_takes_the_origin_away() {
    let s = Server::start(|a| {
        let p = match a.target.as_str() {
            "/caja" => "default-src *; sandbox allow-scripts",
            "/propia" => "sandbox allow-same-origin",
            _ => "default-src *",
        };
        ok(&format!("Content-Security-Policy: {p}"), "x")
    });
    let f = fetcher(&[("web.example", &s)]);
    let of = |p: &str| {
        let r = run(&f, Request::navigate(u(&format!("http://web.example{p}")))).unwrap();
        f.client_of(&r.head, None)
    };
    f.set_script_cookie(&of("/"), "a=1");
    assert_eq!(f.script_cookies(&of("/")), "a=1");
    assert!(of("/caja").origin.is_opaque());
    assert_eq!(f.script_cookies(&of("/caja")), "");
    assert!(!of("/propia").origin.is_opaque());
}

#[test]
fn a_document_without_address_inside_a_safe_page_is_as_safe() {
    let ca = Authority::new();
    let s = Server::tls(ca.server("web.example", (2020, 2040)), |_| ok("", "x"));
    let plain = echo();
    let f = configured(
        &[("web.example", &s), ("otra.example", &plain)],
        Config {
            roots: Some(ca.roots),
            ..Config::default()
        },
    );
    let top = run(&f, Request::navigate(u("https://web.example/"))).unwrap();
    let top = f.client_of(&top.head, None);
    let inner = run(&f, Request::navigate(u("data:text/html,x"))).unwrap();
    let inner = Arc::new(f.client_of(&inner.head, Some(&top)));
    let r = Request::resource(u("http://otra.example/a.js"), Destination::Script, inner);
    assert_eq!(
        run(&f, r).unwrap_err(),
        Error::Blocked(Blocked::MixedContent)
    );
}

#[test]
fn a_local_page_cannot_read_the_files_beside_it() {
    let dir = std::env::temp_dir().join(format!("lb-net-vecinos-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bajada.html"), "<p>hola").unwrap();
    std::fs::write(dir.join("nomina.txt"), "privado").unwrap();
    let f = fetcher(&[]);
    let url = |n: &str| Url::from_file_path(&dir.join(n)).unwrap().to_string();
    let c = page(&url("bajada.html"));
    for mode in [Mode::NoCors, Mode::SameOrigin, Mode::Cors] {
        let r = run(&f, asks(&c, &url("nomina.txt"), mode));
        assert_eq!(
            r.map(|r| r.body).unwrap_err(),
            Error::Blocked(Blocked::FileAccess),
            "{mode:?}"
        );
    }
    // As a picture it can be seen, but not read afterwards from a canvas.
    let r = run(
        &f,
        Request::resource(u(&url("nomina.txt")), Destination::Image, c),
    );
    assert_eq!(r.unwrap().tainting, lb_net::Tainting::Opaque);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_page_of_the_internet_does_not_reach_this_computer() {
    let s = echo();
    // The names of the tests count as if they were outside.
    let f = fetcher(&[("web.example", &s)]);
    let port = s.address.port();
    let c = page("http://web.example/");
    for host in [
        "127.0.0.1",
        "localhost",
        "a.localhost",
        "0.0.0.0",
        "2130706433",
        "[::ffff:127.0.0.1]",
    ] {
        let url = format!("http://{host}:{port}/");
        for d in [
            Destination::Image,
            Destination::Script,
            Destination::Frame,
            Destination::Empty,
        ] {
            let r = run(&f, Request::resource(u(&url), d, c.clone()));
            assert_eq!(
                r.map(|_| ()).unwrap_err(),
                Error::Blocked(Blocked::LocalNetwork),
                "{url} {d:?}"
            );
        }
        let post = Request {
            method: "POST".into(),
            client: Some(c.clone()),
            ..Request::navigate(u(&url))
        };
        assert!(run(&f, post).is_err(), "{url}");
    }
    assert!(s.asked().is_empty(), "{:?}", s.asked());
    // A link can be followed, and what is here can ask here.
    let link = Request {
        client: Some(c),
        ..Request::navigate(s.url("/enlace"))
    };
    assert!(run(&f, link).is_ok());
    let own = page(&s.url("/").to_string());
    assert!(run(&f, asks(&own, &s.url("/propio").to_string(), Mode::Cors)).is_ok());
    // Once there is an open connection it is still not for others.
    let r = asks(
        &page("http://web.example/"),
        &s.url("/").to_string(),
        Mode::NoCors,
    );
    assert!(run(&f, r).is_err());
}

#[test]
fn what_grows_when_unpacked_has_an_end() {
    let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
    let piece = vec![0u8; 1 << 20];
    for _ in 0..6 {
        z.write_all(&piece).unwrap();
    }
    let packed = z.finish().unwrap();
    assert!(packed.len() < 10_000);
    let s = Server::start(move |_| reply(200, "Content-Encoding: gzip", &packed));
    let f = fetcher(&[("web.example", &s)]);
    let one = Request {
        max_body: 5 << 20,
        ..Request::navigate(u("http://web.example/"))
    };
    assert_eq!(run(&f, one).unwrap_err(), Error::TooBig);
    assert!(run(&f, Request::navigate(u("http://web.example/"))).is_ok());
    // All that is arriving at the same time shares one room, that is given back at the end.
    let small = configured(
        &[("web.example", &s)],
        Config {
            max_loading: 4 << 20,
            ..Config::default()
        },
    );
    for _ in 0..2 {
        let r = run(&small, Request::navigate(u("http://web.example/")));
        assert_eq!(r.unwrap_err(), Error::TooBig);
        assert_eq!(small.loading(), 0);
    }
}
