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
