//! What scripts see: the pages of `tests/paginas/api` try it themselves and tell it by the console.
#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;
use lb_page::protocol::{Edit, Input, Mods, PickedFile, ToPage, ToShell};
use lb_shell::{
    capture::{Options, Session, capture},
    service::Service,
};
use lb_text::Fonts;
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn open(name: &str) -> (Session, Vec<String>) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let at = servir::serve(folder.canonicalize().unwrap(), 0);
    let service = Service::new(lb_net::Config::default()).unwrap();
    let url = format!("http://{at}/paginas/{name}").parse().unwrap();
    let o = Options {
        whole: false,
        ..Options::default()
    };
    let (s, done) = capture(service, Fonts::system(), url, &o).unwrap();
    assert!(done, "{name} no terminó de cargar");
    (s, vec![])
}

fn said(s: &mut Session, all: &mut Vec<String>) {
    for m in s.told() {
        match m {
            ToShell::Console { text, .. } => all.push(text),
            ToShell::PickFiles { id, accept, .. } => {
                let file = |name: &str, kind: &str, modified, data: &[u8]| PickedFile {
                    name: name.into(),
                    kind: kind.into(),
                    modified,
                    data: lb_page::wire::Blob(data.to_vec().into()),
                };
                let files = if accept == ".nada" {
                    vec![]
                } else {
                    vec![
                        file("notas.txt", "text/plain", 1_700_000_000_000, b"hola, mundo"),
                        file("ñ \"1\".bin", "", 0, &[0, 255, 10]),
                    ]
                };
                s.send(ToPage::Files { id, files });
            }
            _ => {}
        }
    }
}

/// What a page asks for with `mano()`, of `prueba.js`: the mouse and the keyboard as the window sends them.
fn by_hand(s: &mut Session, orders: &str) {
    let key = |s: &mut Session, name: &str, mods: Mods| {
        let text = if name.chars().count() == 1 && !mods.ctrl {
            name.into()
        } else {
            String::new()
        };
        for down in [true, false] {
            s.send(ToPage::Input {
                input: Input::Key {
                    down,
                    key: name.into(),
                    code: String::new(),
                    text: if down { text.clone() } else { String::new() },
                    repeat: false,
                    mods,
                },
            });
        }
    };
    for order in orders.split('|') {
        let (what, rest) = order.split_once(' ').unwrap_or((order, ""));
        let words: Vec<&str> = rest.split(' ').collect();
        let n = |i: usize| words.get(i).and_then(|w| w.parse::<f32>().ok());
        let (x, y) = (n(0).unwrap_or_default(), n(1).unwrap_or_default());
        let mods = Mods {
            ctrl: words.contains(&"ctrl"),
            shift: words.contains(&"shift"),
            alt: words.contains(&"alt"),
            logo: false,
        };
        let input = match what {
            "mueve" => Input::Move { x, y, mods },
            "baja" => Input::Down {
                x,
                y,
                button: 0,
                clicks: n(2).unwrap_or(1.0) as u8,
                mods,
            },
            "sube" => Input::Up {
                x,
                y,
                button: 0,
                mods,
            },
            "foto" => {
                if let Ok(to) = std::env::var("LB_FOTOS") {
                    s.settle(Duration::from_millis(50));
                    let to = Path::new(&to).join(format!("{rest}.png"));
                    let saved = s.page.with_pixels(|p| lb_shell::capture::save(p, &to));
                    saved.unwrap().unwrap();
                }
                continue;
            }
            // Of an input method: `compone` what it has for now and `acaba` what stays.
            "compone" | "acaba" => Input::Compose {
                text: rest.into(),
                done: what == "acaba",
            },
            "pega" => Input::Text { text: rest.into() },
            // What is copied with its format comes back as text, for the page to see it.
            "copia" => {
                s.told();
                s.send(ToPage::Edit { edit: Edit::Copy });
                let html = s.told().into_iter().find_map(|m| match m {
                    ToShell::Clipboard { html, .. } => Some(html),
                    _ => None,
                });
                Input::Text {
                    text: html.unwrap_or_default(),
                }
            }
            "tecla" => {
                key(s, words[0], mods);
                continue;
            }
            "escribe" => {
                for c in rest.chars() {
                    key(s, &c.to_string(), Mods::default());
                }
                continue;
            }
            _ => panic!("no se sabe hacer «{order}»"),
        };
        s.send(ToPage::Input { input });
    }
    key(s, "F20", Mods::default());
}

fn run(name: &str) {
    let (s, all) = open(name);
    follow(name, s, all);
}

fn follow(name: &str, mut s: Session, mut all: Vec<String>) {
    let end = Instant::now() + Duration::from_secs(60);
    let mut read = 0;
    loop {
        said(&mut s, &mut all);
        for t in all.split_off(read) {
            match t.strip_prefix("MANO ") {
                Some(orders) => by_hand(&mut s, orders),
                None => all.push(t),
            }
        }
        read = all.len();
        if all.iter().any(|t| t.starts_with("FIN ")) || Instant::now() > end {
            break;
        }
        s.settle(Duration::from_millis(20));
    }
    let last = all.iter().find(|t| t.starts_with("FIN "));
    println!("{name}: {last:?}");
    // One without tests has broken before getting to them.
    let good = last.is_some_and(|t| t.ends_with(" 0 mal") && !t.starts_with("FIN 0 "));
    assert!(good, "{name}:\n{}", all.join("\n"));
}

/// The name and the message of a `DOMException` are getters of its prototype, unlike those of an `Error`.
#[test]
fn the_console_says_what_an_exception_says() {
    let (mut s, mut all) = open("api/consola.html");
    let end = Instant::now() + Duration::from_secs(20);
    while !all.iter().any(|t| t == "FIN") && Instant::now() < end {
        s.settle(Duration::from_millis(100));
        said(&mut s, &mut all);
    }
    for text in [
        "uno AbortError: se ha roto",
        "DataError: mía",
        "Promesa rechazada sin atender: NetworkError: promesa rota",
        "visto: Uncaught HierarchyRequestError: ",
    ] {
        assert!(all.iter().any(|t| t.starts_with(text)), "{text}: {all:#?}");
    }
}

#[test]
fn tree() {
    run("api/arbol.html");
}
#[test]
fn fields() {
    run("api/campos.html");
}
#[test]
fn table_headers_that_stay() {
    run("api/cabeceras.html");
}

#[test]
fn ranges_that_follow() {
    run("api/rangos.html");
}

#[test]
fn copies_with_format() {
    run("api/copiar.html");
}

#[test]
fn rich_text() {
    run("api/escribir.html");
}
#[test]
fn files() {
    run("api/archivos.html");
}
#[test]
fn controls() {
    run("api/controles.html");
}
#[test]
fn window() {
    run("api/ventana.html");
}
#[test]
fn workers() {
    run("api/obreros.html");
}
#[test]
fn motion() {
    run("api/movimiento.html");
}
#[test]
fn scripted_motion() {
    run("api/animar.html");
}
#[test]
fn trusted_scripts() {
    run("api/confianza.html");
}
#[test]
fn events() {
    run("api/eventos.html");
}
#[test]
fn databases() {
    run("api/bases.html");
}
#[test]
fn keys() {
    run("api/claves.html");
}
#[test]
fn network() {
    run("api/red.html");
}
#[test]
fn streams() {
    run("api/flujos.html");
}
#[test]
fn sockets() {
    run("api/enchufes.html");
}
#[test]
fn canvas() {
    run("api/lienzo.html");
}
#[test]
fn frames() {
    run("api/marcos.html");
}
#[test]
fn slots() {
    run("api/ranuras.html");
}
/// The `overflow` of `<body>` is only that of the window when `<html>` has none.
#[test]
fn a_body_that_hides_does_not_lock_the_page() {
    let (mut s, _) = open("api/ranuras.html");
    let input = Input::Wheel {
        x: 200.0,
        y: 300.0,
        dx: 0.0,
        dy: 400.0,
        smooth: false,
        mods: Mods::default(),
    };
    s.send(ToPage::Input { input });
    s.settle(Duration::from_secs(1));
    let w = s.page.world().unwrap().clone();
    let y = w.state.borrow().scroll.page.y;
    assert!(y > 100.0, "la página sigue en {y}");
}
#[test]
fn what_a_script_has_is_not_collected() {
    run("api/recoger.html");
    let (mut s, mut all) = open("api/recoger.html");
    let w = s.page.world().unwrap().clone();
    while !all.iter().any(|t| t.starts_with("FIN ")) {
        s.settle(Duration::from_millis(50));
        said(&mut s, &mut all);
    }
    w.collect_now();
    // 96 000 were made.
    let n = w.state.borrow().doc.len();
    assert!(n < 1000, "quedan {n} nodos");
}

/// Going over the memory is a problem of that page: its scripts stop, and what it had drawn can still be read.
#[test]
fn a_greedy_page_only_harms_itself() {
    let (mut s, mut all) = open("api/glotona.html");
    said(&mut s, &mut all);
    let left = s
        .page
        .world()
        .unwrap()
        .state
        .borrow()
        .doc
        .text(s.page.world().unwrap().state.borrow().body().unwrap());
    assert!(
        all.iter().any(|t| t.contains("más memoria")),
        "{all:?} {left}"
    );
    let w = s.page.world().unwrap();
    assert!(w.js.borrow().is_none());
    let st = w.state.borrow();
    assert!(st.doc.by_id("fin").is_some());
    assert_eq!(st.doc.text(st.doc.by_id("p").unwrap()), "antes");
}

#[test]
fn closing_a_page_frees_it_all() {
    for name in [
        "api/arbol.html",
        "api/eventos.html",
        "api/red.html",
        "api/recoger.html",
        "api/marcos.html",
        "api/lienzo.html",
    ] {
        let (mut s, mut all) = open(name);
        s.settle(Duration::from_millis(300));
        said(&mut s, &mut all);
        let w = std::rc::Rc::downgrade(s.page.world().unwrap());
        drop(s);
        assert_eq!(w.strong_count(), 0, "{name} sigue en la memoria");
    }
}

/// Any page that uses `mano()`, with its photos: `LB_PAGINA=archivo LB_FOTOS=carpeta [LB_OSCURO=1] cargo test … by_hand`.
#[test]
#[ignore = "necesita LB_PAGINA"]
fn a_page_by_hand() {
    let page = std::path::PathBuf::from(std::env::var("LB_PAGINA").unwrap());
    let at = servir::serve(page.parent().unwrap().to_path_buf(), 0);
    let name = page.file_name().unwrap().to_string_lossy().into_owned();
    let service = Service::new(lb_net::Config::default()).unwrap();
    let o = Options {
        whole: false,
        dark: std::env::var("LB_OSCURO").is_ok(),
        ..Options::default()
    };
    let url = format!("http://{at}/{name}").parse().unwrap();
    let (s, _) = capture(service, Fonts::system(), url, &o).unwrap();
    follow(&name, s, vec![]);
}

/// React, Vue, jQuery and lodash, that are not in the repository: `tests/README.md` says where they come from.
#[test]
#[ignore = "necesita tests/externas/bibliotecas"]
fn known_libraries() {
    run("bibliotecas/jquery.html");
    run("bibliotecas/vue.html");
    run("bibliotecas/react.html");
}
