//! Draws an HTML file: `cargo run --release -p lb-layout --example page -- in.html out.png [width height [scroll [frames]]]`.
//! With `frames`, it also measures going down the page 40 points at a time.
#[path = "../tests/support/mod.rs"]
mod support;

use lb_gfx::{Pixmap, Point, Renderer};
use lb_layout::{Layout, Scroll, Size};
use std::path::Path;
use support::{Page, timed};

/// What it costs that a script changes something small, in the middle of the page.
fn change(mut page: Page, mut layout: Layout) -> Layout {
    let d = &page.document;
    let all: Vec<_> = d
        .subtree(d.root())
        .filter(|n| d.element(*n).is_some_and(|e| e.name == "p"))
        .collect();
    let Some(p) = all.get(all.len() / 2).copied() else {
        return layout;
    };
    // In the middle of the window.
    let viewport = page.viewport;
    let y = (layout.bounding_rect(&Scroll::default(), p)).map_or(0.0, |r| r.y - 300.0);
    let scroll = Scroll {
        page: Point {
            x: 0.0,
            y: y.max(0.0).round(),
        },
        ..Scroll::default()
    };
    let mut renderer = Renderer::new();
    let mut pixmap = Pixmap::new(viewport.width as u32, viewport.height as u32);
    let mut old = layout.display_list(&scroll);
    renderer.draw(&old, &mut pixmap, 1.0, None);
    for (what, name, value) in [
        ("color", "style", "color: red"),
        (
            "words",
            "",
            "palabras nuevas que ocupan otra línea de texto ",
        ),
        ("size", "style", "padding: 20px"),
        ("nothing", "data-x", "1"),
    ] {
        if name.is_empty() {
            page.document.insert_text(p, None, &value.repeat(4));
        } else {
            page.document.set_attribute(p, name, value);
        }
        let (_, s) = timed(|| {
            page.engine
                .update(&page.document, &lb_css::State::default())
        });
        let (new, t) = timed(|| page.layout_after(layout));
        layout = new;
        let list = layout.display_list(&scroll);
        let (places, d) = timed(|| {
            let places = old.damage(&list, 1.0);
            for zone in &places {
                renderer.draw(&list, &mut pixmap, 1.0, Some(*zone));
            }
            places
        });
        let area: i64 = (places.iter())
            .map(|r| i64::from(r.width) * i64::from(r.height))
            .sum();
        old = list;
        let all = viewport.width * viewport.height;
        println!(
            "change of {what}: style {s:?}, layout {t:?}, draw {d:?} ({:.1} % of the window)",
            area as f32 / all * 100.0
        );
    }
    layout
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, rest @ ..] = &args[..] else {
        eprintln!("page in.html out.png [width height [scroll [frames]]]");
        return;
    };
    let number = |n: usize, or: f32| rest.get(n).and_then(|v| v.parse().ok()).unwrap_or(or);
    let viewport = Size {
        width: number(0, 1280.0),
        height: number(1, 720.0),
    };
    let path = Path::new(from);
    let root = path.parent().unwrap_or(path);
    let fonts = lb_text::Fonts::system();
    let (page, t) = timed(|| Page::open(path, root, viewport, &fonts));
    let Some(page) = page else {
        eprintln!("{from}: ?");
        return;
    };
    println!("parse and style {t:?}");
    let (layout, t) = timed(|| page.layout());
    println!("layout {t:?}, page {:?}", layout.page_size());
    let layout = change(page, layout);
    let scroll = Scroll {
        page: Point {
            x: 0.0,
            y: number(2, 0.0),
        },
        ..Scroll::default()
    };
    let (list, t) = timed(|| layout.display_list(&scroll));
    println!("list {t:?}, {} items", list.items.len());
    let mut pixmap = Pixmap::new(viewport.width as u32, viewport.height as u32);
    let mut renderer = Renderer::new();
    let ((), t) = timed(|| renderer.draw(&list, &mut pixmap, 1.0, None));
    println!("draw {t:?}");
    support::save(&pixmap, Path::new(to));
    let frames = number(3, 0.0) as u32;
    if frames == 0 {
        return;
    }
    let cpu = cpu_ms();
    let most = (layout.page_size().height - viewport.height).max(1.0);
    let at_frame = |n: u32| Scroll {
        page: Point {
            x: 0.0,
            y: (n as f32 * 40.0 % most).round(),
        },
        ..Scroll::default()
    };
    let show = |what: &str, mut times: Vec<f32>, cpu: f32| {
        times.sort_by(f32::total_cmp);
        let at = |p: f32| times[((times.len() - 1) as f32 * p) as usize];
        println!(
            "{what}: half {:.2} ms, 99 % {:.2} ms, worst {:.2} ms, {:.2} ms of processor each",
            at(0.5),
            at(0.99),
            at(1.0),
            (cpu_ms() - cpu) / frames as f32
        );
    };
    let ms = |t: std::time::Duration| t.as_secs_f32() * 1000.0;
    let times = (0..frames)
        .map(|n| {
            let draw = || {
                renderer.draw(&layout.display_list(&at_frame(n)), &mut pixmap, 1.0, None);
            };
            ms(timed(draw).1)
        })
        .collect();
    show("scroll", times, cpu);
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = |n: &str| status.lines().find(|l| l.starts_with(n)).unwrap_or("?");
    println!("{}, {}", line("VmRSS"), line("VmHWM"));
}

/// Processor time of all the threads.
fn cpu_ms() -> f32 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or_default();
    let ticks = |n: usize| -> f32 {
        after
            .split_whitespace()
            .nth(n)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0)
    };
    // The kernel counts them in hundredths of a second.
    (ticks(11) + ticks(12)) * 10.0
}
