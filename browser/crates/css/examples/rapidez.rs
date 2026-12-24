//! How long the styles of a large page take, and how much memory: `cargo run --release -p lb-css --example rapidez`.
//! With the path of a page kept in the disk, it is that one, with the sheets that are beside it.
use lb_css::{Engine, Environment, Origin, State, Stylesheet};
use lb_dom::{Attribute, Document, Element, Namespace, NodeData, NodeId};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

struct Counting;
static USED: AtomicUsize = AtomicUsize::new(0);

#[allow(unsafe_code)]
// SAFETY: it only adds up what is asked of the allocator of the system, that does all the work.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        USED.fetch_add(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        USED.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

fn page(elements: usize, dice: &mut Dice) -> (Document, Vec<NodeId>) {
    let mut d = Document::new();
    let tags = [
        "div", "div", "div", "span", "span", "p", "a", "ul", "li", "b", "section", "img",
    ];
    let mut all: Vec<NodeId> = vec![];
    let add = |d: &mut Document, parent: NodeId, tag: &str, attributes: Vec<(&str, String)>| {
        let attributes = attributes
            .into_iter()
            .map(|(n, value)| Attribute {
                name: n.into(),
                value,
            })
            .collect();
        let e = Element {
            namespace: Namespace::Html,
            name: tag.into(),
            attributes,
            template: None,
        };
        let id = d.create(NodeData::Element(e));
        d.append(parent, id);
        id
    };
    let root = d.root();
    let html = add(&mut d, root, "html", vec![]);
    let body = add(&mut d, html, "body", vec![]);
    all.push(body);
    let mut open = vec![body];
    while all.len() < elements {
        // As real pages: some twelve levels, and many siblings.
        match dice.roll(10) {
            0..=3 if open.len() < 14 => {}
            4..=6 if open.len() > 3 => {
                open.pop();
            }
            _ => {}
        }
        let mut attributes = vec![];
        if dice.roll(10) < 7 {
            let classes: Vec<String> = (0..=dice.roll(3))
                .map(|_| format!("c{}", dice.roll(1500)))
                .collect();
            attributes.push(("class", classes.join(" ")));
        }
        if dice.roll(20) == 0 {
            attributes.push(("id", format!("i{}", dice.roll(500))));
        }
        if dice.roll(50) == 0 {
            attributes.push(("style", format!("width: {}px", dice.roll(300))));
        }
        let parent = open[open.len() - 1];
        let id = add(
            &mut d,
            parent,
            tags[dice.roll(tags.len() as u64) as usize],
            attributes,
        );
        all.push(id);
        if dice.roll(10) < 5 && open.len() < 14 {
            open.push(id);
        }
    }
    (d, all)
}

fn rules(count: usize, dice: &mut Dice) -> String {
    let mut out = String::from(":root { --a: 4px; --b: #123456 }");
    let tags = ["div", "span", "p", "a", "li", "b"];
    let bodies = [
        "color: #333; margin: 0 auto",
        "padding: var(--a) 8px",
        "display: flex; gap: 1rem",
        "font: 14px/1.5 Arial, sans-serif",
        "background: var(--b) url(x.png) no-repeat",
        "border: 1px solid rgba(0,0,0,.1); border-radius: 4px",
        "width: calc(100% - 20px); max-width: 60rem",
        "position: absolute; top: 0; left: 0",
        "opacity: .8; transition: opacity .2s ease",
    ];
    for _ in 0..count {
        let class = |d: &mut Dice| format!(".c{}", d.roll(1500));
        let tag = tags[dice.roll(6) as usize];
        let selector = match dice.roll(20) {
            0..=8 => class(dice),
            9..=11 => format!("{} {}", class(dice), class(dice)),
            12 => format!("{} > {}", class(dice), tag),
            13 => format!("{} {} {}", class(dice), tag, class(dice)),
            14 => format!("{tag}{}", class(dice)),
            15 => format!("{}:hover", class(dice)),
            16 => format!("{}:not({}) {tag}", class(dice), class(dice)),
            17 => format!("#i{} {}", dice.roll(500), class(dice)),
            18 => format!("{}:first-child, {}::before", class(dice), class(dice)),
            _ => format!("{} + {}", class(dice), class(dice)),
        };
        let _ = writeln!(
            out,
            "{selector} {{ {} }}",
            bodies[dice.roll(bodies.len() as u64) as usize]
        );
    }
    out
}

fn median(mut f: impl FnMut() -> f64) -> f64 {
    let mut all: Vec<f64> = (0..21).map(|_| f()).collect();
    all.sort_by(f64::total_cmp);
    all[10]
}

fn time(f: impl FnOnce()) -> f64 {
    let start = Instant::now();
    f();
    start.elapsed().as_secs_f64() * 1000.0
}

/// A page of the disk, with the sheets that it names and are in its folder.
fn from_disk(path: &str) -> (Document, Vec<Arc<Stylesheet>>) {
    let bytes = std::fs::read(path).expect("the page");
    let folder = std::path::Path::new(path).parent().expect("its folder");
    let document = lb_html::parse(&bytes, None, &lb_html::Options::default()).document;
    let mut sheets = vec![];
    for n in document.subtree(document.root()) {
        let Some(e) = document.element(n) else {
            continue;
        };
        let text = match &*e.name {
            "style" => document.text(n),
            "link" if e.attribute("rel") == Some("stylesheet") => {
                let name = e.attribute("href").unwrap_or("").replace(['/', '\\'], "");
                std::fs::read_to_string(folder.join(name)).unwrap_or_default()
            }
            _ => continue,
        };
        sheets.push(Arc::new(Stylesheet::parse(&text, Origin::Author)));
    }
    (document, sheets)
}

fn main() {
    let (mut document, all, sheets) = if let Some(path) = std::env::args().nth(1) {
        let (document, sheets) = from_disk(&path);
        let all: Vec<NodeId> = document
            .subtree(document.root())
            .filter(|n| document.element(*n).is_some())
            .collect();
        println!("{} elements, {} sheets", all.len(), sheets.len());
        (document, all, sheets)
    } else {
        let mut dice = Dice(0x1234_5678_9abc_def1);
        let (document, all) = page(10_000, &mut dice);
        let css = rules(5_000, &mut dice);
        println!(
            "{} elements, 5000 rules ({} KiB)",
            all.len(),
            css.len() / 1024
        );
        println!(
            "parse the sheet       {:8.3} ms",
            median(|| time(|| drop(Stylesheet::parse(&css, Origin::Author))))
        );
        let sheet = Arc::new(Stylesheet::parse(&css, Origin::Author));
        (document, all, vec![sheet])
    };
    // Twenty-one of them, all over the page.
    let some = |n: usize| all[n * (all.len() / 22)];
    let state = State::default();
    let new = || {
        let mut e = Engine::new(Environment::default());
        e.set_sheets(sheets.clone());
        e
    };
    new().update(&document, &state);
    println!(
        "everything            {:8.3} ms",
        median(|| {
            let mut e = new();
            time(|| drop(e.update(&document, &state)))
        })
    );
    let before = USED.load(Ordering::Relaxed);
    let mut engine = new();
    engine.update(&document, &state);
    let used = USED.load(Ordering::Relaxed) - before;
    engine.set_sheets(vec![]);
    println!(
        "memory                {:8} bytes per element, with the index of the rules",
        used / all.len()
    );
    let mut styles: Vec<_> = engine.styles().all().map(|s| Arc::as_ptr(s.1)).collect();
    styles.sort();
    styles.dedup();
    println!("different styles      {:8}", styles.len());
    let mut engine = new();
    engine.update(&document, &state);
    let changes = |what: &str,
                   document: &mut Document,
                   engine: &mut Engine,
                   f: &mut dyn FnMut(&mut Document, usize)| {
        let mut n = 0;
        let mut computed = 0;
        let t = median(|| {
            n += 1;
            f(document, n);
            time(|| computed += engine.update(document, &state).computed)
        });
        println!("{what:22}{t:8.3} ms   {} computed", computed / 21);
    };
    changes("nothing", &mut document, &mut engine, &mut |_, _| {});
    changes("a class of one", &mut document, &mut engine, &mut |d, n| {
        if let NodeData::Element(e) = d.data_mut(some(n)) {
            e.attributes.retain(|a| a.name != "class");
            e.attributes.push(Attribute {
                name: "class".into(),
                value: format!("c{n}"),
            });
        }
    });
    changes("a style of one", &mut document, &mut engine, &mut |d, n| {
        if let NodeData::Element(e) = d.data_mut(some(n)) {
            e.attributes.retain(|a| a.name != "style");
            e.attributes.push(Attribute {
                name: "style".into(),
                value: format!("width: {n}px"),
            });
        }
    });
    changes("a new element", &mut document, &mut engine, &mut |d, n| {
        let e = Element {
            namespace: Namespace::Html,
            name: "p".into(),
            attributes: vec![],
            template: None,
        };
        let id = d.create(NodeData::Element(e));
        d.append(some(n), id);
    });
    let mut n = 0;
    let mut computed = 0;
    let t = median(|| {
        n += 1;
        let state = State {
            hover: Some(some(n)),
            ..Default::default()
        };
        time(|| computed += engine.update(&document, &state).computed)
    });
    println!("{:22}{t:8.3} ms   {} computed", "hover", computed / 21);
}
