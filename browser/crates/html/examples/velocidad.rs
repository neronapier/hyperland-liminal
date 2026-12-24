//! How long a page takes and how much memory its tree needs:
//! `cargo run --release -p lb-html --example velocidad -- pagina.html`
use lb_html::{Options, inner_html, parse};
use std::time::Instant;

/// Memory in use by the program, in bytes.
fn resident() -> usize {
    let text = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages = text.split(' ').nth(1).and_then(|n| n.parse::<usize>().ok());
    pages.unwrap_or(0) * 4096
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Falta la página: velocidad pagina.html");
        return;
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("No se puede leer {path}: {e}");
            return;
        }
    };
    let options = Options {
        scripting: true,
        ..Options::default()
    };
    let before = resident();
    let page = parse(&bytes, Some("utf-8"), &options);
    let (memory, nodes) = (resident().saturating_sub(before), page.document.len());
    println!(
        "{nodes} nodos, {} MB: {} B por nodo, {:.1} veces la página",
        memory >> 20,
        memory / nodes,
        memory as f64 / bytes.len() as f64
    );
    drop(page);
    let mut times: Vec<_> = (0..9)
        .map(|_| {
            let start = Instant::now();
            let page = parse(&bytes, Some("utf-8"), &options);
            let time = start.elapsed();
            assert_eq!(page.document.len(), nodes);
            time
        })
        .collect();
    times.sort();
    let speed = bytes.len() as f64 / 1e6 / times[4].as_secs_f64();
    println!("analizar: {:?} ({speed:.0} MB/s)", times[4]);
    let page = parse(&bytes, Some("utf-8"), &options);
    let start = Instant::now();
    let text = inner_html(&page.document, page.document.root());
    let speed = text.len() as f64 / 1e6 / start.elapsed().as_secs_f64();
    println!("volver a texto: {:?} ({speed:.0} MB/s)", start.elapsed());
}
