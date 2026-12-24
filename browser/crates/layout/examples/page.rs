//! Draws an HTML file: `cargo run --release -p lb-layout --example page -- in.html out.png [width height [scroll]]`.
#[path = "../tests/support/mod.rs"]
mod support;

use lb_gfx::{Pixmap, Point, Renderer};
use lb_layout::{Scroll, Size};
use std::path::Path;
use support::{Page, timed};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, rest @ ..] = &args[..] else {
        eprintln!("page in.html out.png [width height [scroll]]");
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
}
