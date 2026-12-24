//! Whole pages, from the file to the drawing, in the same process.
use lb_page::protocol::{Input, Mods, ToPage, ToShell};
use lb_shell::{
    capture::{Options, Session, capture},
    service::Service,
};
use lb_text::Fonts;
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

fn service() -> Arc<Service> {
    Service::new(lb_net::Config {
        language: "es".into(),
        ..Default::default()
    })
    .unwrap()
}

fn open(name: &str) -> Session {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/paginas")
        .join(name);
    let url = lb_net::Url::from_file_path(&path.canonicalize().unwrap()).unwrap();
    let (s, done) = capture(service(), Fonts::system(), url, &Options::default()).unwrap();
    assert!(done, "{name} no terminó de cargar");
    s
}

fn key(s: &mut Session, key: &str, text: &str) {
    for down in [true, false] {
        let input = Input::Key {
            down,
            key: key.into(),
            code: String::new(),
            text: if down { text.into() } else { String::new() },
            repeat: false,
            mods: Mods::default(),
        };
        s.send(ToPage::Input { input });
    }
}

#[test]
fn loads_everything_a_page_names() {
    let s = open("basica.html");
    let told = s.told();
    assert!(
        told.contains(&ToShell::Title {
            title: "Página básica".into()
        }),
        "{told:?}"
    );
    assert!(told.contains(&ToShell::Progress { value: 1.0 }));
    let w = s.page.world().unwrap().state.borrow();
    assert_eq!(w.sheets.len(), 2);
    assert_eq!(w.shown.images.len(), 1);
    // The green of the drawing, that comes from another file.
    assert!(w.pixmap.pixels.contains(&0xff2d_6a4f));
}

#[test]
fn a_form_is_written_and_sent() {
    let mut s = open("basica.html");
    s.told();
    let field = {
        let w = s.page.world().unwrap().clone();
        let st = w.state.borrow();
        st.doc
            .subtree(st.doc.root())
            .find(|n| lb_page::state::tag(&st.doc, *n) == "input")
            .unwrap()
    };
    let w = s.page.world().unwrap().clone();
    w.run(|r| r.focus(Some(field), true));
    assert_eq!(w.state.borrow().style_state.focus, Some(field));
    // It was all selected: writing replaces it.
    for c in ["l", "o", "r", "o", "s"] {
        key(&mut s, c, c);
    }
    key(&mut s, "Backspace", "");
    key(&mut s, "Enter", "");
    let sent = s.told().into_iter().find_map(|m| match m {
        ToShell::Navigate { url, method, .. } => Some((url.to_string(), method)),
        _ => None,
    });
    let (url, method) = sent.expect("no se envió el formulario");
    assert!(url.ends_with("/paginas/busca?q=loro"), "{url}");
    assert_eq!(method, "GET");
}

#[test]
fn containers_and_shadow_trees_have_their_styles() {
    let s = open("contenedores.html");
    let w = s.page.world().unwrap().state.borrow();
    let height = |id: &str| {
        let n = w.doc.by_id(id).unwrap();
        w.layout.metrics(n).unwrap().border.height
    };
    assert_eq!((height("a"), height("b")), (20.0, 60.0));
    // Without margins, what is narrower than its space goes to the left.
    let a = w.doc.by_id("a").unwrap();
    assert_eq!(w.layout.metrics(a).unwrap().border.x, 18.0);
    assert_eq!(height("aparte"), 33.0);
    assert!(height("fuera") < 30.0);
}

/// The web of the project uses addresses from the root: it has to be served.
fn serve(folder: PathBuf) -> std::net::SocketAddr {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for c in l.incoming().map_while(Result::ok) {
            let folder = folder.clone();
            std::thread::spawn(move || {
                let mut out = c.try_clone().unwrap();
                let mut lines = BufReader::new(c).lines().map_while(Result::ok);
                while let Some(first) = lines.next() {
                    while lines.next().is_some_and(|l| !l.is_empty()) {}
                    let path = first.split(' ').nth(1).unwrap_or("/").trim_start_matches('/').to_string();
                    let body = std::fs::read(folder.join(&path));
                    let kind = match path.rsplit('.').next().unwrap_or_default() {
                        "html" => "text/html; charset=utf-8",
                        "css" => "text/css",
                        "js" => "text/javascript",
                        "svg" => "image/svg+xml",
                        "woff2" => "font/woff2",
                        "webp" => "image/webp",
                        "avif" => "image/avif",
                        "png" => "image/png",
                        "jpg" => "image/jpeg",
                        _ => "application/octet-stream",
                    };
                    let (status, body) = body.map_or((404, vec![]), |b| (200, b));
                    let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n", body.len());
                    if out.write_all(head.as_bytes()).and_then(|()| out.write_all(&body)).is_err() {
                        break;
                    }
                }
            });
        }
    });
    at
}

/// To be looked at: the pages of the tests and the web of the project, that is in this same repository.
#[test]
fn photos() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("capturas");
    std::fs::create_dir_all(&out).unwrap();
    for folder in ["tests/paginas", "../web"] {
        let folder = root.join(folder).canonicalize().unwrap();
        let at = serve(folder.clone());
        for f in std::fs::read_dir(&folder).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "html") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            for (kind, width, dark) in [("", 1366, false), ("-oscuro", 1366, true), ("-estrecha", 420, false)] {
                let start = std::time::Instant::now();
                let o = Options { width, dark, ..Options::default() };
                let url = format!("http://{at}/{name}.html").parse().unwrap();
                let (s, done) = capture(service(), Fonts::system(), url, &o).unwrap();
                println!("{name}{kind}: {} ms", start.elapsed().as_millis());
                for m in s.told() {
                    if let ToShell::Console { text, .. } = m {
                        println!("  {text}");
                    }
                }
                assert!(done, "{name} no terminó de cargar");
                let to = out.join(format!("{name}{kind}.png"));
                s.page.with_pixels(|p| lb_shell::capture::save(p, &to)).unwrap().unwrap();
            }
        }
    }
}
