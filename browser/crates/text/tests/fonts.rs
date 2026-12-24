use lb_text::*;
use std::path::PathBuf;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts")
}
fn fonts() -> Fonts {
    Fonts::only(&[folder()], &[(Generic::SansSerif, "Noto Sans")])
}
fn query(name: &str, size: f32) -> Query {
    Query {
        families: vec![Family::Name(name.into())],
        size,
        ..Default::default()
    }
}

#[test]
fn ahem_measures_what_it_says() {
    let f = fonts().select(&query("ahem", 20.0));
    assert_eq!((f.metrics().ascent, f.metrics().descent), (16.0, 4.0));
    let s = f.shape("Xxx x", false);
    assert_eq!(s.width, 100.0);
    assert_eq!(s.advance_to(3), 60.0);
    assert_eq!(s.byte_at(49.0, "Xxx x"), 2);
    assert_eq!(s.byte_at(51.0, "Xxx x"), 3);
}

#[test]
fn weight_and_slant() {
    let all = fonts();
    let id = |q: &Query| all.select(q).shape("a", false).runs[0].font();
    let q = query("Noto Sans", 16.0);
    let plain = id(&q);
    let bold = id(&Query {
        weight: 700.0,
        ..q.clone()
    });
    let italic = id(&Query {
        italic: true,
        ..q.clone()
    });
    assert!(plain != bold && plain != italic);
    assert_eq!((bold.embolden, italic.slant), (0.0, 0.0));
    let both = id(&Query {
        weight: 700.0,
        italic: true,
        ..q
    });
    assert!(
        both.embolden > 0.0,
        "there is no bold italic: the bold is faked"
    );
}

#[test]
fn a_missing_letter_comes_from_another_font() {
    let f = fonts().select(&query("Noto Sans", 16.0));
    let text = "año אבג";
    let s = f.shape(text, false);
    assert_eq!(s.runs.len(), 2);
    assert_eq!(s.runs[1].range, 5..11);
    assert!(s.runs[1].glyphs.iter().all(|g| g.id != 0));
    // From right to left, the first letter is the one on the right.
    let r = f.shape("אבג", true);
    let c: Vec<_> = r.runs[0].glyphs.iter().map(|g| g.cluster).collect();
    assert_eq!(c, [4, 2, 0]);
    assert!(r.advance_to(2) > 0.0 && r.advance_to(2) < r.width);
}

#[test]
fn wrapped_fonts_are_the_same() {
    let read = |n: &str| std::fs::read(folder().join(n)).unwrap();
    let mut shapes = vec![];
    for n in [
        "NotoSans-Regular.ttf",
        "NotoSans-Regular.woff",
        "NotoSans-Regular.woff2",
    ] {
        let data = unwrap_font(read(n)).expect(n);
        let page = fonts().for_page();
        assert!(page.add(FaceInfo::new("Mía"), data), "{n}");
        let f = page.select(&query("mía", 32.0));
        let s = f.shape("Ñandú, ábaco & gráfico 1/2", false);
        let font = s.runs[0].font();
        let mut map = lb_gfx::Pixmap::new(600, 60);
        let mut x = 5.0;
        let glyphs = s.runs[0]
            .glyphs
            .iter()
            .map(|g| {
                let at = lb_gfx::Point { x, y: 40.0 };
                x += g.advance;
                lb_gfx::Glyph { id: g.id, at }
            })
            .collect();
        let list = lb_gfx::DisplayList {
            items: vec![lb_gfx::Item::Glyphs {
                face: font,
                size: 32.0,
                paint: lb_gfx::Paint::Solid(lb_gfx::Color::BLACK),
                glyphs,
            }],
        };
        lb_gfx::Renderer::new().draw(&list, &mut map, 1.0, None);
        assert!(map.pixels.iter().filter(|p| **p >> 24 > 200).count() > 500);
        shapes.push((s.width, map));
    }
    assert!(shapes.iter().all(|s| *s == shapes[0]));
}

#[test]
fn broken_fonts_do_no_harm() {
    for n in [
        "NotoSans-Regular.ttf",
        "NotoSans-Regular.woff",
        "NotoSans-Regular.woff2",
    ] {
        let good = std::fs::read(folder().join(n)).unwrap();
        for i in 0..300usize {
            let mut bad = good.clone();
            if i % 3 == 0 {
                bad.truncate(i * i % bad.len());
            } else {
                for k in 0..6 {
                    let at = (i * 7919 + k * 104_729) % if i % 2 == 0 { 400 } else { bad.len() };
                    bad[at] ^= (i * 31 + k * 17) as u8 | 1;
                }
            }
            if let Some(data) = unwrap_font(bad) {
                let page = fonts().for_page();
                if page.add(FaceInfo::new("x"), data) {
                    page.select(&query("x", 16.0))
                        .shape("Hola, ¿qué tal?", false);
                }
            }
        }
    }
}

#[test]
fn spacing() {
    let all = fonts();
    let w = |l, s| {
        let q = Query {
            letter_spacing: l,
            word_spacing: s,
            ..query("Ahem", 10.0)
        };
        all.select(&q).width("ab c")
    };
    assert_eq!((w(0.0, 0.0), w(2.0, 0.0), w(0.0, 5.0)), (40.0, 48.0, 45.0));
}

#[test]
fn unicode_range_chooses_by_letter() {
    let page = fonts().for_page();
    let read = |n: &str| std::fs::read(folder().join(n)).unwrap();
    let info = FaceInfo {
        ranges: vec![(0x61, 0x63)],
        ..FaceInfo::new("dos")
    };
    assert!(page.add(FaceInfo::new("dos"), read("NotoSans-Regular.ttf")));
    assert!(page.add(info, read("Ahem.ttf")));
    let s = page.select(&query("dos", 10.0)).shape("abcd", false);
    assert_eq!(s.runs.len(), 2);
    assert_eq!((s.runs[0].range.clone(), s.runs[0].width), (0..3, 30.0));
}

/// The size of the directory is written with 16 bits.
#[test]
fn a_font_of_too_many_tables() {
    let n = 5000u16;
    let mut b = [&b"wOFF\0\x01\0\0"[..], &[0; 4], &n.to_be_bytes(), &[0; 30]].concat();
    for i in 0..u32::from(n) {
        b.extend(i.to_be_bytes());
        b.extend([0; 16]);
    }
    assert!(!fonts().add(FaceInfo::new("mil"), b));
}
