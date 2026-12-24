//! Pages made to hurt: nothing here can take the program down, nor grow faster than the page.
use lb_dom::{Document, NodeData, NodeId};
use lb_html::{Options, Parser, Step, inner_html, outer_html, parse, parse_fragment, parse_str};
use std::time::{Duration, Instant};

fn options() -> Options {
    Options {
        scripting: true,
        shadow_roots: true,
        ..Options::default()
    }
}

fn depth(doc: &Document) -> usize {
    let (mut most, mut now) = (0, 0);
    let mut at = doc.root();
    loop {
        most = most.max(now);
        if let Some(c) = doc.first_child(at) {
            (at, now) = (c, now + 1);
            continue;
        }
        while doc.next_sibling(at).is_none() {
            let Some(p) = doc.parent(at) else { return most };
            (at, now) = (p, now - 1);
        }
        at = doc.next_sibling(at).unwrap();
    }
}

/// Every pattern, repeated until it fills `size` bytes: before, repeated, after.
const PATTERNS: &[(&str, &str, &str)] = &[
    ("", "<div>", ""),
    ("", "<b>", ""),
    ("", "<b><div>", "</b></b></b>"),
    ("", "<a><div>", ""),
    ("", "<table>", ""),
    ("", "<table><tr><td>", ""),
    ("<table>", "<b>x", ""),
    ("", "<template>", ""),
    ("", "<template><tr>", "</template>"),
    ("", "<svg>", ""),
    ("<svg>", "<g></x>", ""),
    ("<svg>", "<g>", "<p>"),
    ("", "<svg><foreignObject>", ""),
    ("", "<math><mi>", ""),
    ("", "<select><option>", ""),
    ("", "<li>", ""),
    ("", "<ul><li>", ""),
    ("", "<nobr>", ""),
    ("", "<button>", ""),
    ("", "<p><button>", "</p></p></p>"),
    ("<p><button>", "<x><div>", ""),
    ("", "<object>", ""),
    ("", "<form>", ""),
    ("", "<ruby><rt>", ""),
    ("<x>", "<y>", "</z>"),
    ("", "</p>", ""),
    ("", "</br>", ""),
    ("", "<body a=1>", ""),
    ("", "<frameset>", ""),
    ("", "<h1>", ""),
    ("", "&", ""),
    ("", "&amp", ""),
    ("", "&notit;", ""),
    ("&#", "9", ";"),
    ("&", "a", ""),
    ("", "\0", ""),
    ("<table>", "\0 ", ""),
    ("", "\r", ""),
    ("", "<", ""),
    ("", "</", ""),
    ("", "<!", ""),
    ("", "<!--", ""),
    ("<!--", "-", ""),
    ("<!--", "--!", ""),
    ("", "<!---->", ""),
    ("", "<?a?>", ""),
    ("", "<!DOCTYPE ", ""),
    ("<script>", "<!--<script>", ""),
    ("<script>", "</scrip", ""),
    ("<title>", "</titl", ""),
    ("<", "a", ">"),
    ("<a ", "a", ">"),
    ("<a a=", "a", ">"),
    ("<a a='", "&quot;", "'>"),
    ("<a ", "a ", ">"),
    ("<svg>", "<![CDATA[]]", ""),
    ("", "<div><template shadowrootmode=open>", ""),
    (
        "<body><?marker name=a>",
        "<template for=a><?marker name=a>",
        "",
    ),
    (
        "<select><button><selectedcontent></button>",
        "<option selected>x",
        "",
    ),
    ("<select><button><selectedcontent>", "<option>", ""),
];

#[test]
fn a_million_of_everything() {
    let start = Instant::now();
    for (before, repeated, after) in PATTERNS {
        let count = 4_000_000 / repeated.len().max(4);
        let page = [*before, &repeated.repeat(count), &after.repeat(count / 4)].concat();
        let one = Instant::now();
        let page = parse(page.as_bytes(), None, &options()).document;
        let time = one.elapsed();
        println!(
            "{time:>12.1?} {:>9} nodos  {before}{repeated}{after}",
            page.len()
        );
        assert!(depth(&page) <= 520, "{repeated}");
        assert!(page.len() < 40_000_000);
        // Slow machines exist, but anything quadratic would need hours.
        assert!(time < Duration::from_secs(60), "{repeated}: {time:?}");
    }
    println!("en total, {:?}", start.elapsed());
}

/// What the parser adds on its own has a limit.
#[test]
fn formatting_does_not_multiply() {
    let mut page: String = (0..5_000).map(|n| format!("<b a={n}>")).collect();
    page += &"<p>x".repeat(200_000);
    let doc = parse_str(&page, &options());
    assert!(doc.len() < 3_000_000, "{}", doc.len());

    let mut page = format!("<b a='{}'>", "x".repeat(1_000_000));
    page += &"<p>x".repeat(200_000);
    let doc = parse_str(&page, &options());
    let kept = doc.subtree(doc.root()).filter_map(|n| doc.element(n));
    let size: usize = kept
        .flat_map(|e| &e.attributes)
        .map(|a| a.value.len())
        .sum();
    assert!(size < 200_000_000, "{size}");
}

#[test]
fn many_different_attributes() {
    let page: String = (0..300_000).map(|n| format!(" a{n}=1")).collect();
    let doc = parse_str(&format!("<p{page}{page}><body{page}>"), &options());
    let p = doc.subtree(doc.root()).filter_map(|n| doc.element(n));
    let p = p.into_iter().find(|e| e.name == "p").unwrap();
    assert_eq!(p.attributes.len(), 300_000);
}

/// xorshift: the same pages every time.
struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

const PIECES: &[&str] = &[
    "a",
    "b",
    "i",
    "p",
    "div",
    "table",
    "tr",
    "td",
    "tbody",
    "caption",
    "colgroup",
    "col",
    "select",
    "option",
    "optgroup",
    "template",
    "svg",
    "math",
    "mi",
    "annotation-xml",
    "foreignObject",
    "title",
    "script",
    "style",
    "textarea",
    "button",
    "form",
    "input",
    "li",
    "ul",
    "dd",
    "h1",
    "h2",
    "nobr",
    "object",
    "body",
    "html",
    "head",
    "frameset",
    "frame",
    "noframes",
    "noscript",
    "ruby",
    "rt",
    "rtc",
    "br",
    "hr",
    "img",
    "x-y",
    "g",
    "desc",
    "selectedcontent",
    "plaintext",
    "xmp",
    "iframe",
    "pre",
    "font",
    "meta",
    "image",
];
const OTHER: &[&str] = &[
    "x",
    " ",
    "\n",
    "\0",
    "&amp;",
    "&lt",
    "&#x41;",
    "&",
    "<",
    ">",
    "'",
    "\"",
    "=",
    "/",
    "-",
    "--",
    "<!--",
    "-->",
    "<!",
    "<?marker name=m?>",
    "<?start name=m?>",
    "<?end?>",
    "<![CDATA[",
    "]]>",
    "<!DOCTYPE html>",
    "\r",
    "\r\n",
    "ñ",
    "\u{1f600}",
    "</",
    "<template for=m>",
    "<div><template shadowrootmode=open>",
    "<input type=hidden>",
    "<option selected>",
    "<b a=1>",
    "<b a=2>",
    "<font color=red>",
    "<script>",
    "</script>",
    "<annotation-xml encoding=text/html>",
];

fn random_page(r: &mut Random) -> String {
    let mut page = String::new();
    for _ in 0..r.below(60) {
        match r.below(5) {
            0 | 1 => page += &format!("<{}>", PIECES[r.below(PIECES.len())]),
            2 => page += &format!("</{}>", PIECES[r.below(PIECES.len())]),
            _ => page += OTHER[r.below(OTHER.len())],
        }
    }
    page
}

/// The links say the same in both directions.
fn check(doc: &Document, top: NodeId) {
    for n in doc.subtree(top) {
        assert!(doc.is_alive(n));
        let mut previous = None;
        for c in doc.children(n) {
            assert_eq!(
                (doc.parent(c), doc.previous_sibling(c)),
                (Some(n), previous)
            );
            previous = Some(c);
        }
        assert_eq!(doc.last_child(n), previous);
    }
}

#[test]
fn random_pages() {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    for n in 0..60_000 {
        let page = random_page(&mut r);
        let whole = parse(page.as_bytes(), Some("utf-8"), &options()).document;
        check(&whole, whole.root());
        let html = outer_html(&whole, whole.root());

        // In pieces of any size, collecting what is loose at each stop.
        let mut doc = Document::new();
        let mut parser = Parser::new(options(), Some("utf-8"));
        let mut rest = page.as_bytes();
        while !rest.is_empty() {
            let (now, later) = rest.split_at(1 + r.below(rest.len()));
            parser.push(now);
            rest = later;
            while let Step::Script(_) = parser.run(&mut doc) {
                doc.collect(parser.held());
            }
            doc.collect(parser.held());
        }
        parser.end();
        while let Step::Script(_) = parser.run(&mut doc) {}
        assert_eq!(outer_html(&doc, doc.root()), html, "{n}: {page:?}");
        doc.collect([]);
        check(&doc, doc.root());

        let mut doc = whole;
        let all: Vec<_> = doc.subtree(doc.root()).collect();
        let context = all[r.below(all.len())];
        let fragment = parse_fragment(&mut doc, context, &random_page(&mut r), &options());
        check(&doc, fragment);
        assert!(matches!(doc.node(fragment).data, NodeData::Fragment));
        inner_html(&doc, fragment);
    }
}

#[test]
fn random_bytes() {
    let mut r = Random(42);
    let bytes = b"<>/=\"'&#;-!?[]abpx \n\r\0\x80\xC3\xE2\xF0\xFF\xFE\x1B$B";
    for _ in 0..60_000 {
        let page: Vec<u8> = (0..r.below(80))
            .map(|_| bytes[r.below(bytes.len())])
            .collect();
        let charset = [
            None,
            Some("utf-8"),
            Some("utf-16le"),
            Some("shift_jis"),
            Some("iso-2022-jp"),
            Some("nada"),
        ];
        let charset = charset[r.below(6)];
        let whole = parse(&page, charset, &options());
        check(&whole.document, whole.document.root());
        if charset.is_some_and(|c| c != "nada") {
            let mut doc = Document::new();
            let mut parser = Parser::new(options(), charset);
            for b in &page {
                parser.push(&[*b]);
                while let Step::Script(_) = parser.run(&mut doc) {}
            }
            parser.end();
            while let Step::Script(_) = parser.run(&mut doc) {}
            assert_eq!(
                outer_html(&doc, doc.root()),
                outer_html(&whole.document, whole.document.root()),
                "{page:?} {charset:?}"
            );
        }
    }
}

/// Script can do anything to the tree while the parser waits.
#[test]
fn script_breaks_everything() {
    let mut r = Random(7);
    for _ in 0..30_000 {
        let page = random_page(&mut r);
        let mut doc = Document::new();
        let mut parser = Parser::new(options(), Some("utf-8"));
        let mut rest = page.as_str();
        while !rest.is_empty() {
            let mut n = 1 + r.below(rest.len().min(12));
            while !rest.is_char_boundary(n) {
                n += 1;
            }
            parser.push(&rest.as_bytes()[..n]);
            rest = &rest[n..];
            loop {
                let step = parser.run(&mut doc);
                let held: Vec<_> = parser.held().collect();
                for _ in 0..r.below(4) {
                    let all: Vec<_> = doc
                        .subtree(doc.root())
                        .chain(held.iter().copied())
                        .collect();
                    let (a, b) = (all[r.below(all.len())], all[r.below(all.len())]);
                    match r.below(4) {
                        0 => doc.detach(a),
                        1 => drop(doc.append(a, b)),
                        // Wrong on purpose: the parser was using it.
                        2 => drop(doc.release(a)),
                        _ => doc.remove_children(a),
                    }
                }
                if let Step::Script(_) = step {
                    let written = random_page(&mut r);
                    let mut step = parser.write(&mut doc, &written);
                    for _ in 0..20 {
                        let Step::Script(_) = step else { break };
                        parser.script_done();
                        step = parser.write(&mut doc, "");
                    }
                } else {
                    break;
                }
            }
        }
        parser.end();
        while let Step::Script(_) = parser.run(&mut doc) {}
        check(&doc, doc.root());
        doc.collect([]);
        check(&doc, doc.root());
    }
}
