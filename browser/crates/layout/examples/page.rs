//! Draws an HTML file: `cargo run --release -p lb-layout --example page -- in.html out.png [width height [scroll [frames]]]`.
//! With `frames`, it also measures going down the page 40 points at a time.
#[path = "../tests/support/mod.rs"]
mod support;

use lb_gfx::{Pixmap, Point, Renderer};
use lb_layout::{Scroll, Size};
use std::path::Path;
use support::{Page, timed};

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
    let mut times: Vec<f32> = (0..frames)
        .map(|n| {
            let scroll = Scroll {
                page: Point {
                    x: 0.0,
                    y: n as f32 * 40.0 % most,
                },
                ..Scroll::default()
            };
            let ((), t) = timed(|| {
                renderer.draw(&layout.display_list(&scroll), &mut pixmap, 1.0, None);
            });
            t.as_secs_f32() * 1000.0
        })
        .collect();
    times.sort_by(f32::total_cmp);
    let at = |p: f32| times[((times.len() - 1) as f32 * p) as usize];
    println!(
        "scroll: half {:.1} ms, 99 % {:.1} ms, worst {:.1} ms, {:.1} ms of processor each",
        at(0.5),
        at(0.99),
        at(1.0),
        (cpu_ms() - cpu) / frames as f32
    );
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
