//! Draws an HTML file: `cargo run --release -p lb-layout --example page -- in.html out.png [width height]`.
use lb_css::{Engine, Environment, State};
use lb_gfx::{Pixmap, Renderer};
use lb_layout::{Input, Layout, Scroll, Size};
use lb_text::Fonts;
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |n: usize, or: f32| args.get(n).and_then(|v| v.parse().ok()).unwrap_or(or);
    let viewport = Size {
        width: number(2, 1280.0),
        height: number(3, 720.0),
    };
    let html = std::fs::read(&args[0]).expect("read");
    let document = lb_html::parse(&html, None, &lb_html::Options::default()).document;
    let mut engine = Engine::new(Environment::default());
    engine.update(&document, &State::default());
    let fonts = Fonts::system();
    let t = Instant::now();
    let layout = Layout::new(&Input {
        document: &document,
        styles: engine.styles(),
        fonts: &fonts,
        resources: &(),
        viewport,
    });
    println!("layout {:?}, page {:?}", t.elapsed(), layout.page_size());
    let t = Instant::now();
    let list = layout.display_list(&Scroll::default());
    println!("list {:?}, {} items", t.elapsed(), list.items.len());
    let mut pixmap = Pixmap::new(viewport.width as u32, viewport.height as u32);
    let mut renderer = Renderer::new();
    let t = Instant::now();
    renderer.draw(&list, &mut pixmap, 1.0, None);
    println!("draw {:?}", t.elapsed());
    let file = std::fs::File::create(&args[1]).expect("create");
    let mut e = png::Encoder::new(file, pixmap.width, pixmap.height);
    e.set_color(png::ColorType::Rgb);
    let mut w = e.write_header().expect("header");
    let bytes: Vec<u8> = pixmap
        .pixels
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    w.write_image_data(&bytes).expect("write");
}
