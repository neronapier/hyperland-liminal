//! What happens around scripts: stops, `document.write`, and pages that change their mind about the encoding.
use lb_dom::{Document, NodeData, NodeId, ShadowMode};
use lb_html::*;

fn page() -> Options {
    Options {
        scripting: true,
        shadow_roots: true,
        ..Options::default()
    }
}

fn body(doc: &Document) -> String {
    let html = outer_html(doc, doc.root());
    let from = html.find("<body>").map_or(0, |b| b + 6);
    html[from..].trim_end_matches("</body></html>").into()
}

/// Runs a page whose scripts are only `write` and what they write, with `%` instead of `<`. In the scripts they write in
/// turn it is `WRITE`. Those with `src` have to be fetched first.
fn run(html: &str) -> (Document, Vec<String>) {
    fn execute(p: &mut Parser, doc: &mut Document, s: NodeId, log: &mut Vec<String>) {
        let code = doc.text(s);
        log.push(code.clone());
        let word = if code.contains("write ") {
            "write "
        } else {
            "WRITE "
        };
        for text in code.split(word).skip(1) {
            // `%` instead of `<`, so that the inner tags do not end the script.
            let mut step = p.write(doc, &text.replace('%', "<"));
            while let Step::Script(inner) = step {
                if doc.element(inner).unwrap().attribute("src").is_some() {
                    p.script_waits();
                    log.push("espera".into());
                    WAITING.set(Some(inner));
                    break;
                }
                execute(p, doc, inner, log);
                p.script_done();
                step = p.write(doc, "");
            }
        }
    }
    thread_local!(static WAITING: std::cell::Cell<Option<NodeId>> = const { std::cell::Cell::new(None) });
    let (mut doc, mut log) = (Document::new(), vec![]);
    let mut p = Parser::new(page(), Some("utf-8"));
    p.push(html.as_bytes());
    p.end();
    while let Step::Script(s) = p.run(&mut doc) {
        execute(&mut p, &mut doc, s, &mut log);
        while let Some(s) = WAITING.take() {
            p.script_ready();
            execute(&mut p, &mut doc, s, &mut log);
        }
    }
    (doc, log)
}

#[test]
fn written_text_goes_where_the_script_is() {
    let (doc, _) = run("<body>1<script>write 2</script>3");
    assert_eq!(body(&doc), "1<script>write 2</script>23");
    // The text joins that of before and after, in the same node.
    assert!(
        matches!(&doc.node(doc.last_child(doc.last_child(doc.first_child(doc.root()).unwrap()).unwrap()).unwrap()).data,
        NodeData::Text(t) if t == "23")
    );

    // Half a tag now and half later.
    let (doc, _) = run("<body><script>write %b title='</script>x'>y");
    assert!(
        body(&doc).ends_with("<b title=\"x\">y</b>"),
        "{}",
        body(&doc)
    );
}

#[test]
fn scripts_that_write_scripts() {
    let (doc, log) =
        run("<body>1<script>write %script>WRITE 2%/script>%script>WRITE 3%/script></script>4");
    assert_eq!(log.len(), 3);
    assert!(
        body(&doc).ends_with("</script><script>WRITE 2</script>2<script>WRITE 3</script>34"),
        "{}",
        body(&doc)
    );
}

#[test]
fn a_written_script_that_has_to_be_fetched() {
    let (doc, log) = run("<body><script>write %script src=a>WRITE 1%/script>2write 3</script>4");
    assert_eq!(log[1..], ["espera", "WRITE 1"]);
    assert!(body(&doc).ends_with("</script>1234"), "{}", body(&doc));
}

/// The cases `scripted_*` of web-platform-tests, with the script done by hand.
#[test]
fn script_changes_what_the_parser_uses() {
    let go = |html: &str, script: &dyn Fn(&mut Document, NodeId)| {
        let mut doc = Document::new();
        let mut p = Parser::new(page(), Some("utf-8"));
        p.push(html.as_bytes());
        p.end();
        while let Step::Script(s) = p.run(&mut doc) {
            script(&mut doc, s);
        }
        doc
    };
    // adoption01: the copy has the attributes of the tag, not those the element has now.
    let doc = go("<p><b id=\"A\"><script></script></p>TEXT</b>", &|d, _| {
        let b = d.by_id("A").unwrap();
        d.set_attribute(b, "id", "B");
    });
    assert_eq!(
        body(&doc),
        "<p><b id=\"B\"><script></script></b></p><b id=\"A\">TEXT</b>"
    );

    // ark: also to count how many are equal.
    let doc = go(
        "<p><font size=4><font size=4><font size=4><script></script><font size=4><p>X",
        &|d, s| {
            let font = d.parent(s).unwrap();
            d.set_attribute(font, "size", "5");
        },
    );
    let four = "<font size=\"4\">";
    assert!(
        body(&doc).ends_with(&format!("<p>{four}{four}{four}X</font></font></font></p>")),
        "{}",
        body(&doc)
    );

    // foster01: the table is now the root of the document, where nothing else fits.
    for after in ["<b>", "FOSTERTEXT"] {
        let doc = go(&format!("<table><tr><script></script>{after}"), &|d, s| {
            let table = d.ancestors(s).nth(2).unwrap();
            let html = d.first_child(d.root()).unwrap();
            d.detach(html);
            d.append(d.root(), table);
        });
        assert_eq!(
            outer_html(&doc, doc.root()),
            "<table><tbody><tr><script></script></tr></tbody></table>"
        );
    }
}

#[test]
fn only_connected_scripts_stop() {
    let (_, log) = run(
        "<template><script>a</script></template><div><template shadowrootmode=open><script>b</script></template></div><svg><script>c</script><script/></svg><script>d",
    );
    assert_eq!(log, ["b", "c", ""]);
}

#[test]
fn fragments_do_not_run() {
    let mut doc = parse_str("<div>", &page());
    let div = doc.subtree(doc.root()).last().unwrap();
    let f = parse_fragment(&mut doc, div, "<script>1</script><td>x", &page());
    assert_eq!(inner_html(&doc, f), "<script>1</script>x");
    assert!(doc.script_started(doc.first_child(f).unwrap()));
}

#[test]
fn shadow_trees() {
    let html =
        "<div>a<template shadowrootmode=closed shadowrootserializable><b>s</b></template>b</div>";
    let doc = parse_str(html, &page());
    let host = doc
        .subtree(doc.root())
        .find(|n| doc.shadow(*n).is_some())
        .unwrap();
    let shadow = doc.shadow(host).unwrap();
    assert_eq!(
        (shadow.mode, inner_html(&doc, shadow.root)),
        (ShadowMode::Closed, "<b>s</b>".into())
    );
    assert_eq!(outer_html(&doc, host), "<div>ab</div>");
    let options = SerializeOptions {
        serializable_shadows: true,
        ..Default::default()
    };
    assert_eq!(
        serialize(&doc, host, true, options),
        "<div><template shadowrootmode=\"closed\" shadowrootserializable=\"\"><b>s</b></template>ab</div>"
    );
    // `innerHTML` does not make them.
    let doc = parse_str(html, &Options::default());
    assert!(doc.subtree(doc.root()).all(|n| doc.shadow(n).is_none()));
}

#[test]
fn late_encodings() {
    let far = " ".repeat(5000);
    // Nothing but ASCII before: it changes without starting again.
    let html = [far.as_bytes(), b"<meta charset=windows-1251><p>\xE9"].concat();
    let mut doc = Document::new();
    let mut p = Parser::new(page(), None);
    for piece in html.chunks(700) {
        p.push(piece);
        while p.run(&mut doc) != Step::NeedInput {}
    }
    p.end();
    p.run(&mut doc);
    assert_eq!((p.encoding(), p.better_encoding()), ("windows-1251", None));
    assert_eq!(doc.text(doc.root()).trim(), "й");

    // Something before: the whole page has to be read again.
    let html = [
        b"<!--\xE9-->",
        far.as_bytes(),
        b"<meta charset=windows-1251><p>\xE9",
    ]
    .concat();
    let page = parse(&html, None, &page());
    assert_eq!(page.encoding, "windows-1251");
    assert_eq!(page.document.text(page.document.root()).trim(), "й");
}

#[test]
fn encodings_that_win() {
    let get = |b: &[u8], h| {
        let p = parse(b, h, &Options::default());
        (p.encoding, p.document.text(p.document.root()))
    };
    // The mark, over the header; the header, over the page.
    assert_eq!(
        get(b"\xEF\xBB\xBF\xC3\xB1", Some("big5")),
        ("UTF-8", "ñ".into())
    );
    assert_eq!(get(b"\xFF\xFE\xF1\0", None), ("UTF-16LE", "ñ".into()));
    assert_eq!(
        get(b"<meta charset=utf-8>\xF1", Some("latin1")),
        ("windows-1252", "ñ".into())
    );
    assert_eq!(get(b"\xF1", None), ("windows-1252", "ñ".into()));
    assert_eq!(get(b"\xC3\xB1", None), ("UTF-8", "ñ".into()));
    assert_eq!(get(b"a\xC3", Some("utf-8")), ("UTF-8", "a\u{FFFD}".into()));
}

#[test]
fn forms_of_broken_pages() {
    let html =
        "<table><form id=f><tr><td><input id=a></form><input id=b></table><input id=c form=f>";
    let doc = parse_str(html, &page());
    let owner = |id| doc.form_owner(doc.by_id(id).unwrap());
    let form = doc.by_id("f");
    assert!(form.is_some());
    assert_eq!((owner("a"), owner("b"), owner("c")), (form, None, form));
}

#[test]
fn quirks() {
    use lb_dom::QuirksMode::*;
    let mode = |h: &str| parse_str(h, &Options::default()).quirks;
    assert_eq!(mode("<!DOCTYPE html>"), NoQuirks);
    assert_eq!(mode("<p>"), Quirks);
    assert_eq!(
        mode("<!DOCTYPE html PUBLIC '-//W3C//DTD HTML 4.01 Transitional//EN'>"),
        Quirks
    );
    assert_eq!(
        mode("<!DOCTYPE html PUBLIC '-//W3C//DTD HTML 4.01 Transitional//EN' 'x'>"),
        LimitedQuirks
    );
}

/// What is written can be read again and comes out the same.
#[test]
fn there_and_back() {
    let html = "<!DOCTYPE html><html><head><title>a&amp;b</title></head><body title=\"&quot;&nbsp;&lt;\">\
        <?m x?><!--c--><template><p>1</p></template><br><svg viewBox=\"0\"><path></path></svg>\
        <style>a>b</style></body></html>";
    let doc = parse_str(html, &page());
    assert_eq!(outer_html(&doc, doc.root()), html);
}
