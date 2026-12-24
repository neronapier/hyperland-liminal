//! Measures that the standards say, with fonts of known sizes: in Ahem each letter is a square.
mod support;

use lb_gfx::Rect;
use lb_layout::{Scroll, Size};
use std::path::Path;
use support::Page;

const VIEW: Size = Size {
    width: 800.0,
    height: 600.0,
};

fn page(name: &str, html: &str) -> Page {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lb-layout");
    std::fs::create_dir_all(&folder).expect("folder");
    let path = folder.join(format!("{name}-{}.html", std::process::id()));
    let html = format!(
        "<!DOCTYPE html><style>body{{margin:0;font:20px/1 Ahem}}div{{min-width:0}}</style>{html}"
    );
    std::fs::write(&path, html).expect("write");
    let p = Page::open(&path, Path::new("/"), VIEW, &support::test_fonts()).expect("open");
    let _ = std::fs::remove_file(&path);
    p
}

fn rects(name: &str, html: &str, ids: &[&str]) -> Vec<Rect> {
    let p = page(name, html);
    let l = p.layout();
    ids.iter()
        .map(|i| {
            l.bounding_rect(&Scroll::default(), p.find(i))
                .unwrap_or_else(|| panic!("#{i} has no box"))
        })
        .collect()
}

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x, y, w, h)
}

#[test]
fn margins_collapse_between_brothers_and_through_parents() {
    let got = rects(
        "margins",
        "<div id=a style='margin:10px 0 30px;height:10px'></div>
         <div id=b><div id=c style='margin:20px 0 -5px;height:10px'></div></div><div id=d style='height:1px'></div>",
        &["a", "b", "c", "d"],
    );
    assert_eq!(got[0], r(0.0, 10.0, 800.0, 10.0));
    assert_eq!(got[1], r(0.0, 50.0, 800.0, 10.0));
    assert_eq!(got[2], got[1]);
    assert_eq!(got[3].y, 55.0);
}

#[test]
fn floats_make_lines_shorter_and_clear_goes_below() {
    let got = rects(
        "floats",
        "<div style='width:100px'><div id=f style='float:left;width:50px;height:30px'></div><span id=a>aa</span> <span id=b>bbb</span>
         <div id=c style='clear:both;height:5px'></div></div>",
        &["f", "a", "b", "c"],
    );
    assert_eq!(got[0], r(0.0, 0.0, 50.0, 30.0));
    assert_eq!(got[1], r(50.0, 0.0, 40.0, 20.0));
    // Below the float, because it does not fit beside it.
    assert_eq!(got[2], r(0.0, 30.0, 60.0, 20.0));
    assert_eq!(got[3].y, 50.0);
}

#[test]
fn flexible_boxes_grow_shrink_and_align() {
    let got = rects(
        "flex",
        "<div style='display:flex;width:300px;height:60px;align-items:center'>
         <div id=a style='flex:1 1 0;height:20px'></div><div id=b style='flex:2 1 0;align-self:stretch'></div></div>
         <div style='display:flex;width:100px'><div id=c style='width:100px;flex-shrink:1'></div>
         <div id=d style='width:100px;flex-shrink:3;height:9px'></div></div>",
        &["a", "b", "c", "d"],
    );
    assert_eq!(got[0], r(0.0, 20.0, 100.0, 20.0));
    assert_eq!(got[1], r(100.0, 0.0, 200.0, 60.0));
    assert_eq!(got[2], r(0.0, 60.0, 75.0, 9.0));
    assert_eq!(got[3], r(75.0, 60.0, 25.0, 9.0));
}

#[test]
fn grids_share_fractions_and_place_by_themselves() {
    let got = rects(
        "grid",
        "<div style='display:grid;width:300px;grid-template-columns:100px 1fr 1fr;gap:10px;grid-auto-rows:20px'>
         <div id=a></div><div id=b style='grid-column:span 2'></div><div id=c style='grid-row:2/4;grid-column:3'></div></div>",
        &["a", "b", "c"],
    );
    assert_eq!(got[0], r(0.0, 0.0, 100.0, 20.0));
    assert_eq!(got[1], r(110.0, 0.0, 190.0, 20.0));
    assert_eq!(got[2], r(210.0, 30.0, 90.0, 50.0));
}

#[test]
fn tables_give_each_column_what_it_needs() {
    let got = rects(
        "table",
        "<table style='border-spacing:0;font:20px/1 Ahem'><tr><td id=a style='padding:0'>aaa<td id=b style='padding:0' rowspan=2>b
         <tr><td id=c style='padding:0'>a</table>",
        &["a", "b", "c"],
    );
    assert_eq!(got[0], r(0.0, 0.0, 60.0, 20.0));
    assert_eq!(got[1], r(60.0, 0.0, 20.0, 40.0));
    assert_eq!(got[2], r(0.0, 20.0, 60.0, 20.0));
}

#[test]
fn table_parts_in_the_wrong_place_end() {
    let kinds = [
        "table",
        "table-row",
        "table-cell",
        "table-row-group",
        "table-column",
        "table-column-group",
        "table-caption",
        "block",
        "inline",
        "flex",
    ];
    let mut html = String::new();
    for a in kinds {
        for b in kinds {
            for c in kinds {
                html += &format!(
                    "<div style='display:{a}'>x<div style='display:{b}'><div style='display:{c}'>y</div></div></div>"
                );
            }
        }
    }
    let p = page("parts", &html);
    assert!(p.layout().page_size().height > 600.0);
}

#[test]
fn thousands_of_nested_elements_do_not_overflow_the_stack() {
    use lb_dom::{Attribute, Element, Namespace, NodeData};
    for display in [
        "block",
        "inline",
        "flex",
        "grid",
        "table",
        "inline-block",
        "float",
        "block;columns:2",
    ] {
        let mut p = page("deep", "<div id=a></div>");
        let mut at = p.find("a");
        for _ in 0..4000 {
            let how = if display == "float" {
                "float:left".into()
            } else {
                format!("display:{display}")
            };
            let e = Element {
                name: "div".into(),
                namespace: Namespace::Html,
                attributes: vec![Attribute {
                    name: "style".into(),
                    value: how,
                }],
                template: None,
            };
            let n = p.document.create(NodeData::Element(e));
            p.document.append(at, n);
            at = n;
        }
        p.engine.update(&p.document, &lb_css::State::default());
        let l = p.layout();
        l.display_list(&Scroll::default());
        l.hit(&Scroll::default(), lb_gfx::Point { x: 1.0, y: 1.0 });
    }
}

#[test]
fn a_word_in_several_pieces_goes_whole_to_the_next_line() {
    let got = rects(
        "pieces",
        "<div style='width:120px'><span id=a>aa bb</span><span id=b>bb</span></div>
         <div style='width:120px'><span id=c style='padding-right:40px'>aa bbb</span></div>",
        &["a", "b", "c"],
    );
    assert_eq!(got[0].height, 40.0);
    assert_eq!(got[1], r(40.0, 20.0, 40.0, 20.0));
    assert_eq!(got[2].height, 40.0);
}

#[test]
fn isolated_texts_can_be_separated_after_a_space() {
    let got = rects(
        "isolated",
        "<div style='width:100px'><i style='unicode-bidi:isolate'>aaa </i><i id=a style='unicode-bidi:isolate'>bbb</i></div>",
        &["a"],
    );
    assert_eq!(got[0], r(0.0, 20.0, 60.0, 20.0));
}

#[test]
fn columns_share_their_content() {
    let block = "<div style='height:20px;break-inside:avoid'></div>";
    let html = format!(
        "<div id=c style='columns:2;column-gap:20px;width:220px'>{block}{block}<p id=a style='margin:0;height:20px;break-inside:avoid'></p>
         <div id=s style='column-span:all;height:10px'></div>{block}<p id=b style='margin:0;height:20px;break-inside:avoid'></p></div>"
    );
    let got = rects("columns", &html, &["c", "a", "s", "b"]);
    assert_eq!(got[0], r(0.0, 0.0, 220.0, 70.0));
    assert_eq!(got[1], r(120.0, 0.0, 100.0, 20.0));
    assert_eq!(got[2], r(0.0, 40.0, 220.0, 10.0));
    assert_eq!(got[3], r(120.0, 50.0, 100.0, 20.0));
}
