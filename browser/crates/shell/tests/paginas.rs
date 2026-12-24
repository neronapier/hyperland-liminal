//! Whole pages, from the file to the drawing, in the same process.
use lb_page::protocol::{Input, Mods, ToPage, ToShell};
use lb_shell::{
    capture::{Options, Session, capture},
    service::Service,
};
use lb_text::Fonts;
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
    assert_eq!(height("aparte"), 33.0);
    assert!(height("fuera") < 30.0);
}

/// To be looked at: the pages of the tests and the web of the project, that is in this same repository.
#[test]
fn photos() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("capturas");
    std::fs::create_dir_all(&out).unwrap();
    for folder in ["tests/paginas", "../web"] {
        for f in std::fs::read_dir(root.join(folder)).unwrap() {
            let path = f.unwrap().path().canonicalize().unwrap();
            if path.extension().is_none_or(|e| e != "html") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            for (kind, width, dark) in [("", 1366, false), ("-oscuro", 1366, true), ("-estrecha", 420, false)] {
                let start = std::time::Instant::now();
                let o = Options { width, dark, ..Options::default() };
                let url = lb_net::Url::from_file_path(&path).unwrap();
                let (s, done) = capture(service(), Fonts::system(), url, &o).unwrap();
                assert!(done, "{name} no terminó de cargar");
                println!("{name}{kind}: {} ms", start.elapsed().as_millis());
                let to = out.join(format!("{name}{kind}.png"));
                s.page.with_pixels(|p| lb_shell::capture::save(p, &to)).unwrap().unwrap();
            }
        }
    }
}
