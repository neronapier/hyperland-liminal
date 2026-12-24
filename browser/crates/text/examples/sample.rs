//! `cargo run --release -p lb-text --example sample out.png`: letters of many kinds with the fonts of the system.
use lb_gfx::*;
use lb_text::{Family, Fonts, Generic, Query};

fn main() {
    let start = std::time::Instant::now();
    let fonts = Fonts::system();
    println!("fuentes: {:?}", start.elapsed());
    let mut items = vec![Item::Fill {
        rect: Rect::new(0.0, 0.0, 900.0, 720.0),
        corners: Corners::default(),
        paint: Paint::Solid(Color::WHITE),
    }];
    let mut y = 10.0;
    let lines: &[(f32, Generic, f32, bool, &str)] = &[
        (
            13.0,
            Generic::SansSerif,
            400.0,
            false,
            "El veloz murciélago hindú comía feliz cardillo y kiwi. 0123456789 (13 px)",
        ),
        (
            16.0,
            Generic::SansSerif,
            400.0,
            false,
            "El veloz murciélago hindú comía feliz cardillo y kiwi. 0123456789 (16 px)",
        ),
        (
            16.0,
            Generic::Serif,
            400.0,
            false,
            "El veloz murciélago hindú comía feliz cardillo y kiwi: fi fl ffi AV To",
        ),
        (
            16.0,
            Generic::Serif,
            400.0,
            true,
            "La cigüeña tocaba el saxofón detrás del palenque de paja",
        ),
        (
            14.0,
            Generic::Monospace,
            400.0,
            false,
            "fn main() { println!(\"{:?}\", vec![1, 2, 3]); } // mono",
        ),
        (
            16.0,
            Generic::SansSerif,
            700.0,
            false,
            "Negrita de verdad · Ελληνικά · Русский · Tiếng Việt",
        ),
        (
            24.0,
            Generic::SansSerif,
            400.0,
            false,
            "日本語の文章 · 中文 · 한국어 · हिन्दी · ไทย",
        ),
        (
            28.0,
            Generic::SansSerif,
            400.0,
            false,
            "Emoji 😀 👨‍👩‍👧 🇵🇪 ❤️ 👍🏽 ☎ ☎️ 1️⃣",
        ),
        (48.0, Generic::SansSerif, 300.0, false, "Título ligero"),
    ];
    let start = std::time::Instant::now();
    for (size, family, weight, italic, text) in lines {
        let f = fonts.select(&Query {
            families: vec![Family::Generic(*family)],
            size: *size,
            weight: *weight,
            italic: *italic,
            ..Default::default()
        });
        let m = f.metrics();
        let mut x = 20.0;
        for r in &f.shape(text, false).runs {
            let mut glyphs = vec![];
            for g in &r.glyphs {
                let at = Point {
                    x: x + g.offset.0,
                    y: y + m.ascent + g.offset.1,
                };
                glyphs.push(Glyph { id: g.id, at });
                x += g.advance;
            }
            items.push(Item::Glyphs {
                face: r.font(),
                size: r.size,
                paint: Paint::Solid(Color::BLACK),
                glyphs,
            });
        }
        y += m.line_height() + 8.0;
    }
    println!("letras: {:?}", start.elapsed());
    let fill = |x, w, r: f32, paint| Item::Fill {
        rect: Rect::new(x, y + 20.0, w, 110.0),
        corners: Corners([(r, r); 4]),
        paint,
    };
    let c = |r, g, b| Color { r, g, b, a: 1.0 };
    let stops = vec![
        Stop {
            at: 0.0,
            color: c(0.2, 0.4, 1.0),
        },
        Stop {
            at: 1.0,
            color: c(1.0, 0.3, 0.5),
        },
    ];
    let at = |x, dy| Point {
        x,
        y: y + 20.0 + dy,
    };
    let card = Rect::new(20.0, y + 20.0, 150.0, 110.0);
    items.push(Item::Shadow {
        rect: card,
        corners: Corners([(16.0, 16.0); 4]),
        blur: 24.0,
        spread: 0.0,
        offset: Point { x: 0.0, y: 8.0 },
        color: Color {
            a: 0.3,
            ..Color::BLACK
        },
        inset: false,
    });
    items.push(fill(20.0, 150.0, 16.0, Paint::Solid(Color::WHITE)));
    items.push(fill(
        200.0,
        150.0,
        16.0,
        Paint::Linear {
            from: at(200.0, 0.0),
            to: at(350.0, 110.0),
            stops: stops.clone(),
            repeat: false,
        },
    ));
    items.push(fill(
        380.0,
        110.0,
        55.0,
        Paint::Radial {
            center: at(435.0, 55.0),
            radius: (55.0, 55.0),
            from: None,
            stops: stops.clone(),
            repeat: false,
        },
    ));
    items.push(fill(
        520.0,
        110.0,
        55.0,
        Paint::Conic {
            center: at(575.0, 55.0),
            angle: 0.0,
            stops,
            repeat: false,
        },
    ));
    for (i, s) in [
        Line::Solid,
        Line::Dashed,
        Line::Dotted,
        Line::Double,
        Line::Groove,
        Line::Ridge,
    ]
    .into_iter()
    .enumerate()
    {
        let (col, row) = ((i % 3) as f32, (i / 3) as f32);
        items.push(Item::Border {
            rect: Rect::new(660.0 + col * 75.0, y + 20.0 + row * 60.0, 65.0, 50.0),
            corners: Corners([if i % 2 == 0 { (12.0, 12.0) } else { (0.0, 0.0) }; 4]),
            widths: [if i == 0 { 1.0 } else { 4.0 }; 4],
            colors: [c(0.3, 0.3, 0.7); 4],
            styles: [s; 4],
        });
    }
    let mut map = Pixmap::new(900, 720);
    let list = DisplayList { items };
    let mut r = Renderer::new();
    for _ in 0..2 {
        let start = std::time::Instant::now();
        r.draw(&list, &mut map, 1.0, None);
        println!("dibujo: {:?}", start.elapsed());
    }
    let Some(path) = std::env::args().nth(1) else {
        return;
    };
    let file = std::fs::File::create(path).expect("no se puede escribir");
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), map.width, map.height);
    e.set_color(png::ColorType::Rgb);
    let bytes: Vec<u8> = map
        .pixels
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    e.write_header()
        .and_then(|mut w| w.write_image_data(&bytes))
        .expect("no se puede escribir");
}
