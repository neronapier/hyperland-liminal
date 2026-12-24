//! Each page of `pages` has to be seen the same as its `-ref`, that gets there by another way. With the fonts of the
//! repository, so that the result is the same everywhere.
mod support;

use lb_layout::Size;
use std::path::Path;
use support::{Page, differ, save, test_fonts};

#[test]
fn in_parts_it_is_the_same_as_whole() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pages");
    let fonts = test_fonts();
    let size = Size {
        width: 400.0,
        height: 300.0,
    };
    for f in std::fs::read_dir(&folder).expect("pages").flatten() {
        for seed in 1..4 {
            let mut p = Page::open(&f.path(), &folder, size, &fonts).expect("page");
            if let Err(e) = p.shake(15, seed * 7919) {
                panic!("{:?}, {seed}: {e}", f.file_name());
            }
        }
    }
}

#[test]
fn each_page_looks_like_its_reference() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pages");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let fonts = test_fonts();
    let size = Size {
        width: 400.0,
        height: 300.0,
    };
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .expect("pages")
        .filter_map(|f| f.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix("-ref.html").map(str::to_owned))
        .collect();
    names.sort();
    assert!(names.len() >= 16, "only {}", names.len());
    let mut wrong = vec![];
    for n in &names {
        let draw = |file: String| {
            Page::open(&folder.join(file), &folder, size, &fonts)
                .expect("page")
                .draw()
        };
        let (a, b) = (draw(format!("{n}.html")), draw(format!("{n}-ref.html")));
        assert!(
            b.pixels.iter().any(|p| *p != b.pixels[0]),
            "{n}: an empty reference"
        );
        let (most, count) = differ(&a, &b);
        if count > 0 {
            save(&a, &out.join(format!("{n}.png")));
            save(&b, &out.join(format!("{n}-ref.png")));
            wrong.push(format!("{n}: {count} points, up to {most}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}\nin {}", out.display());
}
