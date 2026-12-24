//! Runs html5lib-tests and the tree construction tests of web-platform-tests, if they are in `browser/tests/externas`
//! (`browser/tests/README.md` says how to get them), and always the cases of `tests/casos`, in the same format.
use lb_dom::{Attribute, Document, Element, Namespace, NodeData, NodeId};
use lb_html::{Options, Parser, Step, parse, parse_fragment};
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn external(path: &str) -> Option<PathBuf> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/externas")
        .join(path);
    if !p.exists() {
        eprintln!("{path} no está descargado: se salta");
        return None;
    }
    Some(p)
}

fn files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut f: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == extension))
        .collect();
    f.sort();
    f
}

/// The sections of each case: `#data`, `#errors`, `#document`…
fn cases(path: &Path) -> Vec<Vec<(String, String)>> {
    let text = std::fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&text);
    let mut all: Vec<Vec<(String, String)>> = vec![];
    for line in text.split_inclusive('\n') {
        let name = line.trim_end_matches('\n');
        let known = [
            "#data",
            "#errors",
            "#new-errors",
            "#document-fragment",
            "#document",
            "#script-on",
            "#script-off",
            "#encoding",
            "#description",
        ];
        let last = all.last().and_then(|c| c.last());
        let in_data = last.is_some_and(|(n, _)| n == "#data");
        let ends = name == "#errors" || name == "#encoding" || name == "#script-on";
        if known.contains(&name) && (!in_data || ends) {
            if name == "#data" && last.is_none_or(|(n, _)| n != "#description")
                || name == "#description"
            {
                all.push(vec![]);
            }
            all.last_mut().unwrap().push((name.into(), String::new()));
        } else if let Some((_, body)) = all.last_mut().and_then(|c| c.last_mut()) {
            body.push_str(line);
        }
    }
    all
}

fn section<'a>(case: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let (_, text) = case.iter().find(|(n, _)| n == name)?;
    Some(text)
}

/// As the tests write a tree.
fn dump(doc: &Document, top: NodeId) -> String {
    let mut out = String::new();
    let mut pending: Vec<(Option<NodeId>, usize)> = vec![(doc.first_child(top), 0)];
    while let Some((node, depth)) = pending.pop() {
        let Some(n) = node else { continue };
        pending.push((doc.next_sibling(n), depth));
        let pad = "  ".repeat(depth);
        match &doc.node(n).data {
            NodeData::Element(e) => {
                let prefix = match e.namespace {
                    Namespace::Html => "",
                    Namespace::Svg => "svg ",
                    Namespace::MathMl => "math ",
                };
                writeln!(out, "| {pad}<{prefix}{}>", e.name).unwrap();
                let mut names: Vec<_> = e
                    .attributes
                    .iter()
                    .map(|a| (attribute_name(a, e.namespace), &a.value))
                    .collect();
                names.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
                for (name, value) in names {
                    writeln!(out, "| {pad}  {name}=\"{value}\"").unwrap();
                }
                pending.push((doc.first_child(n), depth + 1));
                if let Some(t) = e.template {
                    writeln!(out, "| {pad}  content").unwrap();
                    pending.push((doc.first_child(t), depth + 2));
                }
            }
            NodeData::Text(t) => writeln!(out, "| {pad}\"{t}\"").unwrap(),
            NodeData::Comment(t) => writeln!(out, "| {pad}<!-- {t} -->").unwrap(),
            NodeData::ProcessingInstruction { target, data } => {
                writeln!(out, "| {pad}<?{target} {data}?>").unwrap()
            }
            NodeData::Doctype {
                name,
                public_id,
                system_id,
            } => {
                write!(out, "| {pad}<!DOCTYPE {name}").unwrap();
                if !public_id.is_empty() || !system_id.is_empty() {
                    write!(out, " \"{public_id}\" \"{system_id}\"").unwrap();
                }
                out.push_str(">\n");
            }
            NodeData::Document | NodeData::Fragment => {}
        }
    }
    out
}

fn attribute_name(a: &Attribute, namespace: Namespace) -> String {
    if namespace != Namespace::Html {
        match a.name.as_str() {
            "xlink:actuate" | "xlink:arcrole" | "xlink:href" | "xlink:role" | "xlink:show"
            | "xlink:title" | "xlink:type" | "xml:lang" | "xml:space" | "xmlns:xlink" => {
                return a.name.replacen(':', " ", 1);
            }
            "xmlns" => return "xmlns xmlns".into(),
            _ => {}
        }
    }
    a.name.clone()
}

/// The tree, given the text in pieces of `size` bytes.
fn build(case: &[(String, String)], scripting: bool, size: usize) -> String {
    let data = section(case, "#data").unwrap();
    let data = data.strip_suffix('\n').unwrap_or(data);
    let options = Options {
        scripting,
        ..Options::default()
    };
    let mut doc = Document::new();
    if let Some(context) = section(case, "#document-fragment") {
        let context = context.trim_end_matches('\n');
        let (namespace, name) = match context.split_once(' ') {
            Some(("svg", n)) => (Namespace::Svg, n),
            Some(("math", n)) => (Namespace::MathMl, n),
            _ => (Namespace::Html, context),
        };
        let context = doc.create(NodeData::Element(Element {
            namespace,
            name: name.into(),
            ..Element::default()
        }));
        let fragment = parse_fragment(&mut doc, context, data, &options);
        return dump(&doc, fragment);
    }
    let mut parser = Parser::new(options, Some("utf-8"));
    for piece in data.as_bytes().chunks(size) {
        parser.push(piece);
        while let Step::Script(_) = parser.run(&mut doc) {}
        doc.collect(parser.held());
    }
    parser.end();
    while let Step::Script(_) = parser.run(&mut doc) {}
    dump(&doc, doc.root())
}

#[derive(Default)]
struct Count {
    good: usize,
    all: usize,
    bad: Vec<String>,
}

impl Count {
    fn add(&mut self, good: bool, about: impl FnOnce() -> String) {
        self.all += 1;
        self.good += usize::from(good);
        if !good {
            self.bad.push(about());
        }
    }
    /// Prints the percentage, and fails unless the failures are the `known` ones.
    fn end(self, what: &str, known: usize) {
        for b in &self.bad {
            println!("--- {b}");
        }
        let percent = 100.0 * self.good as f64 / self.all as f64;
        println!("{what}: {}/{} ({percent:.2} %)", self.good, self.all);
        assert!(self.all > 0);
        assert_eq!(
            self.bad.len(),
            known,
            "{what}: fallos distintos de los conocidos"
        );
    }
}

fn trees(paths: &[PathBuf], what: &str, known: usize) {
    let mut count = Count::default();
    for path in paths {
        for (n, case) in cases(path).iter().enumerate() {
            let expected = section(case, "#document").unwrap().trim_end_matches('\n');
            let modes: &[bool] = match (section(case, "#script-on"), section(case, "#script-off")) {
                (Some(_), _) => &[true],
                (_, Some(_)) => &[false],
                _ => &[true, false],
            };
            // Whole and byte by byte: it cannot matter how it arrives.
            let results = modes
                .iter()
                .flat_map(|s| [build(case, *s, usize::MAX), build(case, *s, 1)]);
            let wrong = results
                .into_iter()
                .find(|r| r.trim_end_matches('\n') != expected);
            count.add(wrong.is_none(), || {
                format!(
                    "{} n.º {n}\n{}\nse esperaba:\n{expected}\nsalió:\n{}",
                    path.file_name().unwrap().display(),
                    section(case, "#data").unwrap(),
                    wrong.unwrap()
                )
            });
        }
    }
    count.end(what, known);
}

#[test]
fn own_trees() {
    let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/casos");
    trees(&files(&own, "dat"), "árbol, casos propios", 0);
}

#[test]
fn tree_construction() {
    if let Some(dir) = external("wpt/html/syntax/parsing/resources") {
        // Those that need to run scripts have their own test in lb-page.
        let paths: Vec<_> = files(&dir, "dat")
            .into_iter()
            .filter(|p| {
                !p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("scripted_")
            })
            .collect();
        trees(&paths, "tree-construction", 0);
    }
}

#[test]
fn encoding() {
    let Some(dir) = external("html5lib-tests/encoding") else {
        return;
    };
    let mut count = Count::default();
    for path in files(&dir, "dat") {
        let text = std::fs::read(&path).unwrap();
        // By hand: here the bytes matter.
        for (n, case) in split(&text, b"#data\n").into_iter().skip(1).enumerate() {
            let parts = split(case, b"\n#encoding\n");
            let [data, expected] = parts[..] else {
                panic!("{} n.º {n}: mal escrito", path.display())
            };
            let expected = String::from_utf8_lossy(expected);
            let expected = expected.lines().next().unwrap().trim();
            let options = Options {
                fallback_encoding: Some("windows-1252"),
                ..Options::default()
            };
            let got = parse(data, None, &options).encoding;
            count.add(got.eq_ignore_ascii_case(expected), || {
                format!(
                    "{} n.º {n}: se esperaba {expected}, salió {got}\n{}",
                    path.file_name().unwrap().display(),
                    String::from_utf8_lossy(data)
                )
            });
        }
    }
    count.end("encoding", 0);
}

fn split<'a>(text: &'a [u8], by: &[u8]) -> Vec<&'a [u8]> {
    let mut parts = vec![];
    let mut rest = text;
    while let Some(at) = rest.windows(by.len()).position(|w| w == by) {
        parts.push(&rest[..at]);
        rest = &rest[at + by.len()..];
    }
    parts.push(rest);
    parts
}
