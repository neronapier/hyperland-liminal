//! Runs the reftests of web-platform-tests: two pages drawn by this engine have to be equal.
//! `LETRA_FIJA=carpeta:Familia` gives it a monospaced font, that many tests of text count on.
//! With `--cambios` first, each page is changed at random and what is compared is laying it out in parts and whole.
//! `cargo run --release -p lb-layout --example reftests -- <wpt> [--fallos carpeta] css/css-flexbox css/CSS2/floats …`
#[path = "../tests/support/mod.rs"]
mod support;

use lb_layout::Size;
use lb_text::Fonts;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use support::{Page, differ, save};

#[derive(Debug)]
enum End {
    Pass,
    Fail(String),
    Out(&'static str),
}

struct Reference {
    path: PathBuf,
    equal: bool,
}

struct Test {
    path: PathBuf,
    references: Vec<Reference>,
    /// Most difference in a point, and in how many of them.
    fuzzy: (u32, usize),
    out: Option<&'static str>,
}

/// The value of an attribute, in a tag already found.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        let rest = tag[at + name.len()..].trim_start();
        from = at + name.len();
        let before = tag[..at].chars().next_back();
        if before.is_some_and(|c| !c.is_whitespace() && c != '"' && c != '\'') {
            continue;
        }
        let Some(v) = rest.strip_prefix('=') else {
            continue;
        };
        let v = v.trim_start();
        return match v.chars().next()? {
            q @ ('"' | '\'') => v[1..].split(q).next(),
            _ => v.split([' ', '>', '/', '\n']).next(),
        };
    }
    None
}

fn tags<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find(name) {
        let Some(e) = rest[i..].find('>') else { break };
        out.push(&rest[i..i + e]);
        rest = &rest[i + e..];
    }
    out
}

fn read(root: &Path, path: &Path) -> Option<Test> {
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    let mut references = vec![];
    let links = ["<link", "<h:link", "<html:link", "<xhtml:link"];
    for t in links.iter().flat_map(|l| tags(&text, l)) {
        let equal = match attribute(t, "rel") {
            Some("match") => true,
            Some("mismatch") => false,
            _ => continue,
        };
        let href = attribute(t, "href")?.trim();
        let to = match href.strip_prefix('/') {
            Some(h) => root.join(h),
            None => path.parent()?.join(href),
        };
        references.push(Reference { path: to, equal });
    }
    if references.is_empty() {
        return None;
    }
    let mut fuzzy = (0, 0);
    for t in tags(&text, "<meta") {
        if attribute(t, "name") != Some("fuzzy") {
            continue;
        }
        let c = attribute(t, "content").unwrap_or_default();
        let c = c.rsplit(':').next().unwrap_or_default();
        let mut parts = c.split(';').map(|p| {
            let v = p.split('=').next_back().unwrap_or_default();
            v.split('-')
                .next_back()
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0)
        });
        fuzzy = (parts.next().unwrap_or(0) as u32, parts.next().unwrap_or(0));
    }
    let any = |list: &[&str]| list.iter().any(|w| text.contains(w));
    let out = if any(&["<script", "reftest-wait", "onload="]) {
        Some("con JavaScript")
    } else if any(&[
        "writing-mode: vertical",
        "writing-mode:vertical",
        "writing-mode: sideways",
        "writing-mode: tb",
        "writing-mode:sideways",
    ]) {
        Some("escritura vertical")
    } else if any(&["@page", "class=\"print\""]) {
        Some("impresión")
    } else if path.components().any(|c| c.as_os_str() == "grid-lanes") {
        Some("grid-lanes")
    } else if path.components().any(|c| c.as_os_str() == "balance") {
        Some("flex-wrap: balance")
    } else if any(&["<math"]) {
        Some("MathML")
    } else {
        None
    };
    Some(Test {
        path: path.to_owned(),
        references,
        fuzzy,
        out,
    })
}

/// Changes the page at random, to see if laying it out in parts gives the same as from nothing.
fn shake(t: &Test, root: &Path, fonts: &Fonts) -> End {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let Some(mut page) = Page::open(&t.path, root, size, fonts) else {
        return End::Out("no se puede leer");
    };
    match page.shake(12, 0x9e37_79b9_7f4a_7c15) {
        Ok(()) => End::Pass,
        Err(e) => End::Fail(e.replace('\n', " ")),
    }
}

fn run(t: &Test, root: &Path, fonts: &Fonts, save_to: Option<&Path>) -> End {
    if let Some(o) = t.out {
        return End::Out(o);
    }
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let Some(page) = Page::open(&t.path, root, size, fonts) else {
        return End::Out("no se puede leer");
    };
    let ours = page.draw();
    let mut why = String::new();
    // Several equal ones are alternatives; the different ones have to be all.
    let mut equal = !t.references.iter().any(|r| r.equal);
    for r in &t.references {
        let Some(page) = Page::open(&r.path, root, size, fonts) else {
            return End::Out("sin referencia");
        };
        let theirs = page.draw();
        let (most, count) = differ(&ours, &theirs);
        let same = most <= t.fuzzy.0 && count <= t.fuzzy.1 || count == 0;
        if r.equal {
            equal |= same;
        } else if same {
            return End::Fail("iguales".into());
        }
        if !same {
            why = format!("{count} puntos, hasta {most}");
            if let Some(f) = save_to {
                let name = t.path.file_stem().unwrap_or_default().to_string_lossy();
                save(&ours, &f.join(format!("{name}.png")));
                save(&theirs, &f.join(format!("{name}-ref.png")));
            }
        }
    }
    if equal { End::Pass } else { End::Fail(why) }
}

/// Each test in a process of its own: a page that wants all the memory, or that never ends, only takes itself away.
fn apart(t: &Test, root: &Path, save_to: Option<&Path>, changes: bool) -> End {
    if let Some(o) = t.out {
        return End::Out(o);
    }
    let Ok(me) = std::env::current_exe() else {
        return End::Out("sin ejecutable");
    };
    let mut c = Command::new("timeout");
    c.args(["-k", "1", "10", "prlimit", "--as=1500000000", "--"])
        .arg(me)
        .arg(if changes { "--cambiada" } else { "--una" })
        .args([root, &t.path]);
    if let Some(s) = save_to {
        c.arg(s);
    }
    let Ok(o) = c.output() else {
        return End::Out("sin timeout o prlimit");
    };
    let said = String::from_utf8_lossy(&o.stdout);
    match said.trim().split_once(' ') {
        Some(("PASA", _)) => End::Pass,
        Some(("FALLA", why)) => End::Fail(why.into()),
        Some(("FUERA", _)) => End::Out("sin referencia o ilegible"),
        _ if o.status.code() == Some(124) => End::Fail("TIEMPO".into()),
        _ => {
            let e = String::from_utf8_lossy(&o.stderr);
            let line = e
                .lines()
                .find(|l| l.contains("panicked"))
                .unwrap_or("muere");
            End::Fail(format!("PÁNICO {line}"))
        }
    }
}

fn alone(mut args: impl Iterator<Item = String>, changes: bool) {
    let (Some(root), Some(path)) = (args.next(), args.next()) else {
        return;
    };
    let (root, path) = (Path::new(&root), Path::new(&path));
    let save_to = args.next().map(PathBuf::from);
    let Some(t) = read(root, path) else { return };
    let mono = std::env::var("LETRA_FIJA").unwrap_or_default();
    let fonts = support::fonts_with(mono.split_once(':'));
    let end = if changes {
        shake(&t, root, &fonts)
    } else {
        run(&t, root, &fonts, save_to.as_deref())
    };
    match end {
        End::Pass => println!("PASA ."),
        End::Fail(why) => println!("FALLA {why}"),
        End::Out(why) => println!("FUERA {why}"),
    }
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    if args.next_if(|a| a == "--una").is_some() {
        return alone(args, false);
    }
    if args.next_if(|a| a == "--cambiada").is_some() {
        return alone(args, true);
    }
    let changes = args.next_if(|a| a == "--cambios").is_some();
    let Some(root) = args.next().map(PathBuf::from) else {
        eprintln!("reftests [--cambios] <wpt> [--fallos carpeta] carpetas…");
        return;
    };
    let mut save_to = None;
    if args.peek().is_some_and(|a| a == "--fallos") {
        args.next();
        save_to = args.next().map(PathBuf::from);
    }
    let mut all = (0, 0, 0);
    println!(
        "{:<44} {:>6} {:>6} {:>7} {:>6}",
        "carpeta", "pasan", "de", "%", "fuera"
    );
    for folder in args {
        let mut files = vec![];
        let mut stack = vec![root.join(&folder)];
        while let Some(p) = stack.pop() {
            if p.is_dir() {
                let inside = p.file_name().is_some_and(|n| {
                    n == "reference"
                        || n == "references"
                        || n == "support"
                        || n == "resources"
                        || n == "tentative"
                });
                if !inside && let Ok(d) = std::fs::read_dir(&p) {
                    stack.extend(d.flatten().map(|e| e.path()));
                }
            } else if p
                .extension()
                .is_some_and(|e| e == "html" || e == "htm" || e == "xht" || e == "svg")
            {
                files.push(p);
            }
        }
        files.sort();
        let tests: Vec<Test> = files.iter().filter_map(|f| read(&root, f)).collect();
        let next = AtomicUsize::new(0);
        let ends: Mutex<BTreeMap<usize, End>> = Mutex::default();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    loop {
                        let n = next.fetch_add(1, Ordering::Relaxed);
                        let Some(t) = tests.get(n) else { break };
                        let end = apart(t, &root, save_to.as_deref(), changes);
                        if let Ok(mut e) = ends.lock() {
                            e.insert(n, end);
                        }
                    }
                });
            }
        });
        let ends = ends.into_inner().unwrap_or_default();
        let (mut pass, mut fail) = (0, 0);
        let mut out: BTreeMap<&str, usize> = BTreeMap::new();
        for (n, e) in &ends {
            match e {
                End::Pass => pass += 1,
                End::Fail(why) => {
                    fail += 1;
                    let p = tests[*n]
                        .path
                        .strip_prefix(&root)
                        .unwrap_or(&tests[*n].path);
                    eprintln!("FALLA {} ({why})", p.display());
                }
                End::Out(why) => *out.entry(why).or_default() += 1,
            }
        }
        let n: usize = out.values().sum();
        let part = 100.0 * pass as f32 / (pass + fail).max(1) as f32;
        println!(
            "{folder:<44} {pass:>6} {:>6} {part:>6.1}% {n:>6}  {out:?}",
            pass + fail
        );
        all = (all.0 + pass, all.1 + pass + fail, all.2 + n);
    }
    let part = 100.0 * all.0 as f32 / all.1.max(1) as f32;
    println!(
        "{:<44} {:>6} {:>6} {part:>6.1}% {:>6}",
        "TOTAL", all.0, all.1, all.2
    );
}
