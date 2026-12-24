//! Whole pages, from the file to the drawing, in the same process.
#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;
use lb_page::protocol::{Input, Mods, ToPage, ToShell};
use lb_shell::{
    capture::{Options, Session, capture},
    service::Service,
};
use lb_text::Fonts;
use servir::serve;
use std::{path::Path, sync::Arc};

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
fn an_icon_kept_out_of_sight_is_seen_where_it_is_used() {
    let s = open("iconos.html");
    let w = s.page.world().unwrap().state.borrow();
    assert!(w.pixmap.pixels.contains(&0xffc8_1e5a));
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

/// With the mouse still, a change of the page also takes it out of what it was over.
#[test]
fn the_page_moves_under_the_mouse() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paginas");
    let at = serve(folder.canonicalize().unwrap(), 0);
    let url = format!("http://{at}/raton.html").parse().unwrap();
    let o = Options {
        whole: false,
        width: 400,
        height: 600,
        ..Options::default()
    };
    let (mut s, _) = capture(service(), Fonts::system(), url, &o).unwrap();
    s.send(ToPage::Input {
        input: Input::Move {
            x: 20.0,
            y: 20.0,
            mods: Mods::default(),
        },
    });
    s.settle(std::time::Duration::from_millis(200));
    let w = s.page.world().unwrap().clone();
    assert_eq!(w.state.borrow().title, "entra-sale");
}

#[test]
fn the_clipboard_goes_through_the_page() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paginas");
    let at = serve(folder.canonicalize().unwrap(), 0);
    let url = format!("http://{at}/portapapeles.html").parse().unwrap();
    let (mut s, _) = capture(service(), Fonts::system(), url, &Options::default()).unwrap();
    s.send(ToPage::Input {
        input: Input::Text {
            text: "pegado".into(),
        },
    });
    s.settle(std::time::Duration::from_millis(200));
    let w = s.page.world().unwrap().clone();
    assert_eq!(
        w.state.borrow().title,
        "true,text/plain,pegado|pegado|",
        "y después ya no se puede leer"
    );
    s.told();
    s.send(ToPage::Edit {
        edit: lb_page::protocol::Edit::Copy,
    });
    let copied = s.told().into_iter().find_map(|m| match m {
        ToShell::Clipboard { text, .. } => Some(text),
        _ => None,
    });
    assert_eq!(copied.as_deref(), Some("de la página"));
}

/// What is pressed, written and scrolled over an `<iframe>` is for the page inside.
#[test]
fn a_frame_is_used_like_a_page() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paginas");
    let at = serve(folder.canonicalize().unwrap(), 0);
    let url = format!("http://{at}/marcos.html").parse().unwrap();
    let o = Options {
        whole: false,
        width: 800,
        height: 600,
        ..Options::default()
    };
    let (mut s, done) = capture(service(), Fonts::system(), url, &o).unwrap();
    assert!(done);
    let w = s.page.world().unwrap().clone();
    let place = |id: &str| {
        let s = w.state.borrow();
        let n = s.doc.by_id(id).unwrap();
        (n, s.layout.bounding_rect(&s.scroll, n).unwrap())
    };
    let (a, r) = place("a");
    let press = |s: &mut Session, x: f32, y: f32| {
        let mods = Mods::default();
        s.send(ToPage::Input {
            input: Input::Move { x, y, mods },
        });
        s.send(ToPage::Input {
            input: Input::Down {
                x,
                y,
                button: 0,
                clicks: 1,
                mods,
            },
        });
        s.send(ToPage::Input {
            input: Input::Up {
                x,
                y,
                button: 0,
                mods,
            },
        });
    };
    press(&mut s, r.x + 40.0, r.y + 28.0);
    for c in ["l", "o", "r", "o"] {
        key(&mut s, c, c);
    }
    press(&mut s, r.x + 250.0, r.y + 28.0);
    let wheel = |dy| Input::Wheel {
        x: r.x + 60.0,
        y: r.y + 60.0,
        dx: 0.0,
        dy,
        smooth: false,
        mods: Mods::default(),
    };
    s.send(ToPage::Input { input: wheel(30.0) });
    s.settle(std::time::Duration::from_millis(200));
    let c = w.frame(a).expect("el marco no tiene página");
    {
        let s = c.state.borrow();
        assert_eq!(s.shown.fields.values().next().unwrap().value, "loro");
        let button = s
            .doc
            .subtree(s.doc.root())
            .find(|n| lb_page::state::tag(&s.doc, *n) == "button")
            .unwrap();
        assert_eq!(s.doc.text(button), "Pulsado");
        assert_eq!(
            (s.scroll.page.y, w.state.borrow().scroll.page.y),
            (30.0, 0.0)
        );
    }
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("marcos.png");
    s.page
        .with_pixels(|p| lb_shell::capture::save(p, &out))
        .unwrap()
        .unwrap();
    // A link of the page outside, for the first of them.
    let l = {
        let s = w.state.borrow();
        let n = s
            .doc
            .subtree(s.doc.root())
            .find(|n| lb_page::state::tag(&s.doc, *n) == "a")
            .unwrap();
        s.layout.bounding_rect(&s.scroll, n).unwrap()
    };
    press(&mut s, l.x + 20.0, l.y + 8.0);
    s.settle(std::time::Duration::from_secs(1));
    let c = w.frame(a).unwrap();
    assert_eq!(c.state.borrow().title, "Otra");
}

/// Those of `tests/esperadas` have to look like the photo next to them. With `LB_ESCRIBE=1` the photos are made again:
/// they have to be looked at before keeping them.
#[test]
fn expected_captures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap();
    let folder = root.join("browser/tests/esperadas");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("esperadas");
    std::fs::create_dir_all(&out).unwrap();
    let at = serve(root, 0);
    let write = std::env::var_os("LB_ESCRIBE").is_some();
    let mut bad = vec![];
    for name in ["texto", "cajas", "rejilla", "formulario", "programa"] {
        for (kind, width) in [("", 800), ("-estrecha", 400)] {
            let url = format!("http://{at}/browser/tests/esperadas/{name}.html")
                .parse()
                .unwrap();
            let (s, done) = capture(
                service(),
                Fonts::system(),
                url,
                &Options {
                    width,
                    ..Options::default()
                },
            )
            .unwrap();
            assert!(done, "{name} no terminó de cargar");
            let new = s.page.with_pixels(lb_shell::capture::to_image).unwrap();
            let file = format!("{name}{kind}.png");
            if write {
                new.save(folder.join(&file)).unwrap();
                continue;
            }
            let old = image::open(folder.join(&file)).unwrap().into_rgb8();
            // A little of the edge of a curve can change with the rounding of another processor.
            let far = |a: &image::Rgb<u8>, b: &image::Rgb<u8>| {
                a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 12)
            };
            let count = old
                .pixels()
                .zip(new.pixels())
                .filter(|(a, b)| far(a, b))
                .count();
            if old.dimensions() != new.dimensions() || count > 30 {
                new.save(out.join(&file)).unwrap();
                bad.push(format!(
                    "{file}: {count} puntos distintos, {:?} y se esperaba {:?}",
                    new.dimensions(),
                    old.dimensions()
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{}\nLo que ha salido está en {}",
        bad.join("\n"),
        out.display()
    );
}

/// To be looked at: the pages of the tests and the web of the project, that is in this same repository.
#[test]
fn photos() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("capturas");
    std::fs::create_dir_all(&out).unwrap();
    for folder in ["tests/paginas", "../web"] {
        let folder = root.join(folder).canonicalize().unwrap();
        let at = serve(folder.clone(), 0);
        for f in std::fs::read_dir(&folder).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "html") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            for (kind, width, dark) in [
                ("", 1366, false),
                ("-oscuro", 1366, true),
                ("-estrecha", 420, false),
            ] {
                let start = std::time::Instant::now();
                let o = Options {
                    width,
                    dark,
                    ..Options::default()
                };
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
                s.page
                    .with_pixels(|p| lb_shell::capture::save(p, &to))
                    .unwrap()
                    .unwrap();
            }
        }
    }
}

/// With pages from outside, that are not in the repository: `LB_PAGINAS=carpeta cargo test … capture_those_of -- --ignored`.
/// The photos stay in `LB_FOTOS`.
#[test]
#[ignore = "necesita páginas guardadas"]
fn capture_those_of_a_folder() {
    let folder = std::path::PathBuf::from(std::env::var("LB_PAGINAS").unwrap());
    let out = std::path::PathBuf::from(std::env::var("LB_FOTOS").unwrap());
    let at = serve(folder.clone(), 0);
    let mut names: Vec<String> = vec![];
    for f in std::fs::read_dir(&folder).unwrap() {
        let path = f.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.join("index.html").exists() {
            names.push(format!("{name}/index.html"));
        } else if name.ends_with(".html") {
            names.push(name);
        }
    }
    names.sort();
    for n in names {
        let start = std::time::Instant::now();
        let o = Options {
            width: 1280,
            whole: false,
            height: 2000,
            time: std::time::Duration::from_secs(20),
            ..Options::default()
        };
        let url = format!("http://{at}/{n}").parse().unwrap();
        let (s, done) = capture(service(), Fonts::system(), url, &o).unwrap();
        let js = s.page.world().and_then(|w| {
            w.js.borrow()
                .as_ref()
                .map(|j| j.0.memory_usage().bytes >> 20)
        });
        println!(
            "{n}: {} ms, terminó: {done}, {js:?} MB de programas",
            start.elapsed().as_millis()
        );
        for m in s.told() {
            if let ToShell::Console { text, .. } = m {
                println!("  {}", text.chars().take(400).collect::<String>());
            }
        }
        let to = out.join(format!(
            "{}.png",
            n.trim_end_matches("/index.html").trim_end_matches(".html")
        ));
        s.page
            .with_pixels(|p| lb_shell::capture::save(p, &to))
            .unwrap()
            .unwrap();
    }
}
