//! Measures that the standards say, with fonts of known sizes: in Ahem each letter is a square.
mod support;

use lb_gfx::{Point, Rect};
use lb_layout::{Move, Scroll, Size, TextPosition};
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

/// A field without border nor padding, whose first letter is at (0, 0) and are 20 by 20.
fn field(name: &str, html: &str) -> (Page, lb_layout::Layout, lb_dom::NodeId) {
    let style =
        "<style>input,textarea{border:0;padding:0;margin:0;font:20px/1 Ahem;display:block}</style>";
    let p = page(name, &format!("{style}{html}"));
    let l = p.layout();
    let n = p.find("f");
    (p, l, n)
}

fn at(node: lb_dom::NodeId, offset: usize) -> TextPosition {
    TextPosition { node, offset }
}

#[test]
fn the_caret_of_a_field_goes_between_its_letters() {
    let (_p, l, n) = field("caret", "<input id=f value='añb' style='width:200px'>");
    let s = Scroll::default();
    let x = |o| l.caret(&s, at(n, o)).expect("caret").x;
    // The ñ takes two bytes.
    assert_eq!([x(0), x(1), x(3), x(4)], [0.0, 20.0, 40.0, 60.0]);
    assert_eq!(l.caret(&s, at(n, 0)).expect("caret").height, 20.0);
    let on = |x: f32| l.position_at(&s, Point { x, y: 10.0 });
    assert_eq!(on(8.0), Some(at(n, 0)));
    assert_eq!(on(12.0), Some(at(n, 1)));
    assert_eq!(on(33.0), Some(at(n, 3)));
    assert_eq!(on(190.0), Some(at(n, 4)));
}

#[test]
fn an_empty_field_has_a_place_for_the_caret() {
    for (name, html) in [
        (
            "empty-i",
            "<input id=f placeholder='abc' style='width:200px'>",
        ),
        (
            "empty-t",
            "<textarea id=f style='width:200px;height:60px'></textarea>",
        ),
    ] {
        let (_p, l, n) = field(name, html);
        let c = l.caret(&Scroll::default(), at(n, 0)).expect("caret");
        assert_eq!((c.x, c.height), (0.0, 20.0), "{name}");
        let on = l.position_at(&Scroll::default(), Point { x: 50.0, y: 8.0 });
        assert_eq!(on, Some(at(n, 0)), "{name}");
    }
}

#[test]
fn a_password_does_not_say_its_letters_and_keeps_their_places() {
    let (_p, l, n) = field(
        "secret",
        "<input id=f type=password value='añb' style='width:300px'>",
    );
    let s = Scroll::default();
    let x = |o| l.caret(&s, at(n, o)).expect("caret").x;
    assert!(x(0) < x(1) && x(1) < x(3) && x(3) < x(4));
    let middle = (x(3) + x(4)) / 2.0 + 1.0;
    let on = l.position_at(&s, Point { x: middle, y: 10.0 });
    assert_eq!(on, Some(at(n, 4)));
}

#[test]
fn the_caret_of_an_area_goes_through_its_lines() {
    // Lines: `aaa `, `bbb`, an empty one and `c`.
    let html =
        "<textarea id=f style='width:80px;height:100px;overflow:hidden'>aaa bbb\n\nc</textarea>";
    let (_p, l, n) = field("area", html);
    let s = Scroll::default();
    let place = |o| {
        let c = l.caret(&s, at(n, o)).expect("caret");
        (c.x, c.y)
    };
    assert_eq!(place(2), (40.0, 0.0));
    assert_eq!(place(5), (20.0, 20.0));
    assert_eq!(place(7), (60.0, 20.0));
    assert_eq!(place(8), (0.0, 40.0));
    assert_eq!(place(10), (20.0, 60.0));
    let go = |o, m| l.move_caret(at(n, o), m).map(|p| p.offset);
    assert_eq!(go(2, Move::Down), Some(6));
    assert_eq!(go(6, Move::Up), Some(2));
    assert_eq!(go(6, Move::Down), Some(8));
    assert_eq!(go(8, Move::Down), Some(9));
    assert_eq!(go(5, Move::LineStart), Some(4));
    assert_eq!(go(5, Move::LineEnd), Some(7));
    // Below everything, the end.
    let on = l.position_at(&s, Point { x: 70.0, y: 95.0 });
    assert_eq!(on, Some(at(n, 10)));
}

#[test]
fn the_caret_after_the_last_break_is_in_a_line_of_its_own() {
    let (_p, l, n) = field(
        "last",
        "<textarea id=f style='width:80px;height:100px'>a\n</textarea>",
    );
    let c = l.caret(&Scroll::default(), at(n, 2)).expect("caret");
    assert_eq!((c.x, c.y), (0.0, 20.0));
}

#[test]
fn what_is_chosen_in_a_field() {
    let html =
        "<textarea id=f style='width:80px;height:100px;overflow:hidden'>aaa bbb\n\nc</textarea>";
    let (_p, l, n) = field("chosen", html);
    let s = Scroll::default();
    assert_eq!(l.selected_text(at(n, 1), at(n, 6)), "aa bb");
    // The same from the end to the start.
    assert_eq!(l.selected_text(at(n, 6), at(n, 1)), "aa bb");
    let all = l.selection(&s, at(n, 1), at(n, 6));
    let line = |y: f32| {
        let mine = all.iter().filter(|r| r.y == y);
        mine.fold((f32::MAX, 0.0f32), |a, r| {
            (a.0.min(r.x), a.1.max(r.right()))
        })
    };
    assert_eq!(line(0.0).0, 20.0);
    assert!(line(0.0).1 >= 60.0);
    assert_eq!(line(20.0), (0.0, 40.0));
    assert!(l.selection(&s, at(n, 3), at(n, 3)).is_empty());
}

#[test]
fn a_long_value_is_scrolled_inside_of_its_field() {
    let (_p, l, n) = field(
        "long",
        "<input id=f value='abcdefghij' style='width:100px'>",
    );
    let mut s = Scroll::default();
    let m = l.metrics(n).expect("metrics");
    assert!(m.scroll.width >= 200.0, "{m:?}");
    s.nodes.insert(n, Point { x: 60.0, y: 0.0 });
    assert_eq!(l.caret(&s, at(n, 3)).expect("caret").x, 0.0);
    let on = l.position_at(&s, Point { x: 1.0, y: 10.0 });
    assert_eq!(on, Some(at(n, 3)));
}

#[test]
fn a_frame_shows_what_it_is_given() {
    let html = "<iframe id=f style='display:block;border:0;width:50px;height:40px'></iframe>";
    let mut p = page("frame", html);
    let mut l = p.layout();
    let n = p.find("f");
    let size = Size {
        width: 50.0,
        height: 40.0,
    };
    assert_eq!(l.frames(), [(n, size)]);
    let before = l.display_list(&Scroll::default()).items.len();
    let inside = page("inside", "hola")
        .layout()
        .display_list(&Scroll::default());
    l.set_frame(n, Some(std::sync::Arc::new(inside)));
    let l = p.layout_after(l);
    assert!(l.display_list(&Scroll::default()).items.len() > before + 2);
}

#[test]
fn drawings_inside_of_drawings_have_an_end() {
    let html = "<svg><foreignObject width=100 height=100><div>".repeat(300);
    let p = page("deep", &html);
    assert!(!p.layout().display_list(&Scroll::default()).items.is_empty());
}

#[test]
fn a_page_inside_of_a_drawing_can_be_pressed_and_selected() {
    let p = page(
        "foreign",
        "<div style='padding:10px'><svg width=200 height=100 viewBox='0 0 100 50' style='display:block'>
         <foreignObject x=10 y=10 width=80 height=40><div id=a>ab cd</div></foreignObject></svg></div>",
    );
    let l = p.layout();
    let still = Scroll::default();
    let a = p.find("a");
    assert_eq!(l.bounding_rect(&still, a), Some(r(30.0, 30.0, 160.0, 80.0)));
    let hit = l.hit(&still, Point { x: 40.0, y: 40.0 }).expect("hit");
    assert_eq!(hit.element, a);
    let text = hit.text.expect("text");
    let from = l.position_at(&still, Point { x: 31.0, y: 40.0 });
    assert_eq!(from.map(|f| (f.node, f.offset)), Some((text, 0)));
    let to = TextPosition {
        node: text,
        offset: 2,
    };
    assert_eq!(l.selected_text(from.expect("from"), to), "ab");
    let marked = l.selection(&still, from.expect("from"), to);
    assert_eq!(marked, vec![r(30.0, 30.0, 80.0, 40.0)]);
}

/// A side menu that waits out of the window is not a reason to move the page sideways, moved with `transform` or not.
#[test]
fn what_is_fixed_does_not_widen_the_page() {
    for style in ["left: 1000px", "right: 0; transform: translateX(300px)"] {
        let p = page(
            "fijo",
            &format!(
                "<body><div style='position: fixed; top: 0; width: 200px; height: 9000px; {style}'><p>a</p></div>"
            ),
        );
        let size = p.layout().page_size();
        assert_eq!((size.width, size.height), (800.0, 600.0), "{style}");
    }
}
