//! What scripts see: the pages of `tests/paginas/api` try it themselves and tell it by the console.
#[path = "../examples/servir.rs"]
#[allow(dead_code)]
mod servir;
use lb_page::protocol::ToShell;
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
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paginas/api");
    let at = servir::serve(folder.canonicalize().unwrap(), 0);
    let service = Service::new(lb_net::Config::default()).unwrap();
    let url = format!("http://{at}/{name}").parse().unwrap();
    let o = Options { whole: false, ..Options::default() };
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
    assert!(last.is_some_and(|t| t.ends_with(" 0 mal")), "{name}:\n{}", all.join("\n"));
}

#[test]
fn tree() {
    run("arbol.html");
}
#[test]
fn events() {
    run("eventos.html");
}
#[test]
fn network() {
    run("red.html");
}
#[test]
fn what_a_script_has_is_not_collected() {
    run("recoger.html");
    let (mut s, mut all) = open("recoger.html");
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
    let (s, mut all) = open("glotona.html");
    said(&s, &mut all);
    let left = s.page.world().unwrap().state.borrow().doc.text(s.page.world().unwrap().state.borrow().body().unwrap());
    assert!(all.iter().any(|t| t.contains("más memoria")), "{all:?} {left}");
    let w = s.page.world().unwrap();
    assert!(w.js.borrow().is_none());
    let st = w.state.borrow();
    assert!(st.doc.by_id("fin").is_some());
    assert_eq!(st.doc.text(st.doc.by_id("p").unwrap()), "antes");
}

#[test]
fn closing_a_page_frees_it_all() {
    for name in ["arbol.html", "eventos.html", "red.html", "recoger.html"] {
        let (mut s, mut all) = open(name);
        s.settle(Duration::from_millis(300));
        said(&s, &mut all);
        let w = std::rc::Rc::downgrade(s.page.world().unwrap());
        drop(s);
        assert_eq!(w.strong_count(), 0, "{name} sigue en la memoria");
    }
}
