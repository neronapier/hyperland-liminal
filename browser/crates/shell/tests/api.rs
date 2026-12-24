//! What scripts see: the pages of `tests/paginas/api` try it themselves and tell it by the console.
#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;
use lb_page::protocol::{Input, Mods, ToPage, ToShell};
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

fn said(s: &Session, all: &mut Vec<String>) {
    all.extend(s.told().into_iter().filter_map(|m| match m {
        ToShell::Console { text, .. } => Some(text),
        _ => None,
    }));
}

fn run(name: &str) {
    let (mut s, mut all) = open(name);
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        said(&s, &mut all);
        if all.iter().any(|t| t.starts_with("FIN ")) || Instant::now() > end {
            break;
        }
        s.settle(Duration::from_secs(1));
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
        said(&s, &mut all);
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
        said(&s, &mut all);
    }
    w.collect_now();
    // 96 000 were made.
    let n = w.state.borrow().doc.len();
    assert!(n < 1000, "quedan {n} nodos");
}

/// Going over the memory is a problem of that page: its scripts stop, and what it had drawn can still be read.
#[test]
fn a_greedy_page_only_harms_itself() {
    let (s, mut all) = open("api/glotona.html");
    said(&s, &mut all);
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
        said(&s, &mut all);
        let w = std::rc::Rc::downgrade(s.page.world().unwrap());
        drop(s);
        assert_eq!(w.strong_count(), 0, "{name} sigue en la memoria");
    }
}

/// React, Vue, jQuery and lodash, that are not in the repository: `tests/README.md` says where they come from.
#[test]
#[ignore = "necesita tests/externas/bibliotecas"]
fn known_libraries() {
    run("bibliotecas/jquery.html");
    run("bibliotecas/vue.html");
    run("bibliotecas/react.html");
}
