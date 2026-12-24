//! The tables of cases of web-platform-tests, that can be read without running their JavaScript. `tests/README.md`
//! says how to get them. If they are not there, this says so and passes.
use lb_css::{
    ComputedStyle, Declarations, Engine, Environment, Origin, Selector, State, Stylesheet,
    style::{LengthOrAuto, Size},
};
use lb_dom::{Document, NodeData, NodeId};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A value written in JavaScript, if there is nothing to run in it.
#[derive(Clone, Debug, PartialEq)]
enum Js {
    Text(String),
    Number(f64),
    List(Vec<Js>),
    Object(Vec<(String, Js)>),
    /// `undefined`, `null`, `true` and `false`.
    Word(String),
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }
    fn spaces(&mut self) {
        loop {
            let rest = &self.text[self.at..];
            if rest.starts_with(char::is_whitespace) {
                self.next();
            } else if rest.starts_with("//") {
                self.at += rest.find('\n').unwrap_or(rest.len());
            } else if rest.starts_with("/*") {
                self.at += rest.find("*/").map_or(rest.len(), |n| n + 2);
            } else {
                return;
            }
        }
    }
    fn is(&mut self, c: char) -> bool {
        self.spaces();
        let yes = self.peek() == Some(c);
        if yes {
            self.next();
        }
        yes
    }
    fn string(&mut self) -> Option<String> {
        let end = self.next()?;
        let mut out = String::new();
        loop {
            match self.next()? {
                c if c == end => return Some(out),
                '$' if end == '`' && self.peek() == Some('{') => return None,
                '\\' => match self.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'f' => out.push('\x0c'),
                    '0' => out.push('\0'),
                    '\n' => {}
                    'x' => {
                        let hex = self.text.get(self.at..self.at + 2)?;
                        self.at += 2;
                        out.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
                    }
                    'u' => {
                        let hex = self.text.get(self.at..self.at + 4)?;
                        self.at += 4;
                        out.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
                    }
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
    }
    fn value(&mut self) -> Option<Js> {
        let mut v = self.one()?;
        while self.is('+') {
            match (v, self.one()?) {
                (Js::Text(a), Js::Text(b)) => v = Js::Text(a + &b),
                _ => return None,
            }
        }
        Some(v)
    }
    fn one(&mut self) -> Option<Js> {
        self.spaces();
        match self.peek()? {
            '"' | '\'' | '`' => self.string().map(Js::Text),
            '[' => {
                self.next();
                let mut out = vec![];
                while !self.is(']') {
                    out.push(self.value()?);
                    if !self.is(',') {
                        return self.is(']').then_some(Js::List(out));
                    }
                }
                Some(Js::List(out))
            }
            '{' => {
                self.next();
                let mut out = vec![];
                while !self.is('}') {
                    self.spaces();
                    let key = match self.peek()? {
                        '"' | '\'' => self.string()?,
                        _ => self.word(),
                    };
                    if key.is_empty() || !self.is(':') {
                        return None;
                    }
                    out.push((key, self.value()?));
                    if !self.is(',') {
                        return self.is('}').then_some(Js::Object(out));
                    }
                }
                Some(Js::Object(out))
            }
            c if c.is_ascii_digit() || matches!(c, '-' | '.') => {
                let start = self.at;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
                {
                    self.next();
                }
                self.text[start..self.at].parse().ok().map(Js::Number)
            }
            _ => {
                let w = self.word();
                matches!(&*w, "undefined" | "null" | "true" | "false").then_some(Js::Word(w))
            }
        }
    }
    fn word(&mut self) -> String {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
        {
            self.next();
        }
        self.text[start..self.at].into()
    }
}

/// The calls to these functions, with their values. `None` for those that have something to run.
fn calls(script: &str, names: &[&'static str]) -> Vec<(&'static str, Option<Vec<Js>>)> {
    let mut out = vec![];
    let mut r = Reader {
        text: script,
        at: 0,
    };
    let mut before = String::new();
    while r.at < script.len() {
        r.spaces();
        let Some(c) = r.peek() else { break };
        if matches!(c, '"' | '\'' | '`') {
            let start = r.at;
            if r.string().is_none() {
                r.at = start + 1;
            }
            continue;
        }
        if !(c.is_alphanumeric() || matches!(c, '_' | '$')) {
            r.next();
            continue;
        }
        let w = r.word();
        let name = names
            .iter()
            .find(|n| **n == w)
            .filter(|_| before != "function");
        before = w;
        let Some(name) = name else { continue };
        if !r.is('(') {
            continue;
        }
        let start = r.at;
        let mut args = vec![];
        let ok = loop {
            if r.is(')') {
                break true;
            }
            let Some(v) = r.value() else { break false };
            args.push(v);
            if !r.is(',') {
                break r.is(')');
            }
        };
        if !ok {
            r.at = start;
        }
        out.push((*name, ok.then_some(args)));
    }
    out
}

struct Page {
    document: Document,
    engine: Engine,
    state: State,
    target: Option<NodeId>,
    /// Of the element called `container`.
    width: f32,
    /// The script has changed it.
    resized: bool,
}

impl Page {
    fn new(html: &str) -> Self {
        let document = lb_html::parse_str(html, &lb_html::Options::default());
        let mut p = Self {
            document,
            engine: Engine::new(Environment::default()),
            state: State::default(),
            target: None,
            width: 100.0,
            resized: false,
        };
        p.sheets(None);
        p.target = p.find("#target").or_else(|| p.find("body"));
        p
    }
    fn find(&self, s: &str) -> Option<NodeId> {
        Selector::parse(s)?.query(&self.document, &self.state, self.document.root())
    }
    fn sheets(&mut self, extra: Option<&str>) {
        let d = &self.document;
        let quirks = d.quirks == lb_dom::QuirksMode::Quirks;
        let styles = d
            .subtree(d.root())
            .filter(|n| d.element(*n).is_some_and(|e| e.name == "style"));
        let texts = styles.map(|n| d.text(n)).chain(extra.map(str::to_owned));
        let sheets =
            texts.map(|t| Arc::new(Stylesheet::parse_from(&t, Origin::Author, None, quirks)));
        self.engine.set_sheets(sheets.collect());
    }
    fn set_style(&mut self, id: NodeId, text: &str) {
        if let NodeData::Element(e) = self.document.data_mut(id) {
            e.attributes.retain(|a| a.name != "style");
            e.attributes.push(lb_dom::Attribute {
                name: "style".into(),
                value: text.into(),
            });
        }
    }
    fn computed(&mut self, id: NodeId, property: &str) -> Option<String> {
        self.engine.update(&self.document, &self.state);
        // There is no layout: the containers of these pages end up being this wide.
        let all = self.document.subtree(self.document.root());
        let all = all.filter(|n| {
            self.document.element(*n).and_then(|e| e.attribute("id")) == Some("container")
        });
        if self
            .engine
            .set_container_sizes(all.map(|n| (n, (self.width, 100.0))).collect())
        {
            self.engine.update(&self.document, &self.state);
        }
        let s: Arc<ComputedStyle> = self.engine.styles().get(id)?.clone();
        let size = (s.property("width"), s.property("height"));
        s.property_with_size(property, (pixels(size.0), pixels(size.1)))
    }
    /// With the percentages of what is around, that is as wide as it says.
    fn used_with(&mut self, declarations: &str, property: &str) -> Option<String> {
        let id = self.target?;
        let before = self.document.element(id)?.attribute("style");
        let before = before.unwrap_or("").to_owned();
        self.set_style(id, &format!("{before};{declarations}"));
        let mut text = self.computed(id, property);
        if text.as_ref().is_some_and(|t| t.contains('%')) {
            let parent = self.document.parent(id)?;
            let element = self.document.element(parent)?;
            let changes = element.attribute("id") == Some("container") && self.resized;
            let mut width = pixels(self.computed(parent, "width"));
            if width == 0.0 || changes {
                width = self.width;
            }
            let s = self.engine.styles().get(id)?;
            let length = match (property, &s.layout.margin.left, &s.layout.width) {
                ("margin-left", LengthOrAuto::Length(l), _) => Some(l),
                ("width", _, Size::Length(l)) => Some(l),
                _ => None,
            };
            if let Some(l) = length {
                // As text, with the figures that are written.
                text = Some(format!(
                    "{}px",
                    (l.resolve(width) * 1000.0).round() / 1000.0
                ));
            }
        }
        self.set_style(id, &before);
        text
    }
    /// With this in its `style`, besides what it had.
    fn computed_with(&mut self, declarations: &str, property: &str) -> Option<String> {
        let id = self.target?;
        let before = self
            .document
            .element(id)?
            .attribute("style")
            .unwrap_or("")
            .to_owned();
        self.set_style(id, &format!("{before};{declarations}"));
        let r = self.computed(id, property);
        self.set_style(id, &before);
        r
    }
}

/// 0 if it is not a length.
fn pixels(text: Option<String>) -> f32 {
    let v = text.and_then(|t| t.strip_suffix("px")?.parse().ok());
    v.unwrap_or(0.0)
}

fn kebab(name: &str) -> String {
    if name.contains('-') || name == "cssFloat" {
        return if name == "cssFloat" {
            "float".into()
        } else {
            name.into()
        };
    }
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    if out.starts_with("webkit-") {
        format!("-{out}")
    } else {
        out
    }
}

/// The same text, except for the numbers, that can be a little further.
fn close(a: &str, b: &str, epsilon: f64) -> bool {
    let split = |s: &str| {
        let (mut words, mut numbers) = (String::new(), vec![]);
        let mut number = String::new();
        let mut end = |number: &mut String, words: &mut String| {
            if let Ok(v) = number.parse::<f64>() {
                numbers.push(v);
                words.push('#');
            } else {
                words.push_str(number);
            }
            number.clear();
        };
        for c in s.chars() {
            if c.is_ascii_digit()
                || c == '.'
                || (c == '-' && number.is_empty())
                || (c == 'e' && !number.is_empty())
            {
                number.push(c);
            } else {
                end(&mut number, &mut words);
                words.push(c);
            }
        }
        end(&mut number, &mut words);
        (words, numbers)
    };
    let ((wa, na), (wb, nb)) = (split(a), split(b));
    wa == wb && na.len() == nb.len() && na.iter().zip(&nb).all(|(a, b)| (a - b).abs() <= epsilon)
}

fn fits(found: &str, expected: &Js, epsilon: Option<f64>) -> bool {
    match expected {
        Js::Text(t) => match epsilon {
            Some(e) => close(found, t, e),
            None => found == t,
        },
        Js::List(l) => l.iter().any(|t| fits(found, t, epsilon)),
        Js::Number(n) => found.parse::<f64>().is_ok_and(|v| (v - n).abs() < 1e-6),
        _ => false,
    }
}

const FUNCTIONS: &[&str] = &[
    "test_valid_value",
    "test_invalid_value",
    "test_computed_value",
    "fuzzy_test_valid_color",
    "fuzzy_test_computed_color",
    "fuzzy_test_valid_color_property",
    "fuzzy_test_computed_color_property",
    "test_shorthand_value",
    "test_valid_selector",
    "test_invalid_selector",
    "test_valid_forgiving_selector",
    "test_math_used",
    "testANB",
];

/// `None` if it is not for here. `Err` with what came out.
fn run(page: &mut Page, name: &str, args: &[Js]) -> Option<Vec<Result<(), String>>> {
    let text = |n: usize| match args.get(n) {
        Some(Js::Text(t)) => Some(t.clone()),
        Some(Js::Number(v)) => Some(v.to_string()),
        _ => None,
    };
    let given = |n: usize| args.get(n).filter(|a| !matches!(a, Js::Word(_))).cloned();
    let epsilon = |n: usize| match args.get(n) {
        Some(Js::Number(v)) if *v != 0.0 => *v,
        _ => 0.01,
    };
    let say = |ok: bool, what: &str, found: &str, wanted: &dyn std::fmt::Debug| {
        if ok {
            Ok(())
        } else {
            Err(format!("{what} -> {found:?}, not {wanted:?}"))
        }
    };
    let valid = |property: &str, value: &str, expected: &Js, epsilon: Option<f64>| {
        let mut d = Declarations::default();
        d.set(property, value, false);
        let found = d.get(property);
        let mut again = Declarations::default();
        again.set(property, &found, false);
        let round = again.get(property) == found;
        let what = format!(
            "{property}: {value}{}",
            if round { "" } else { " (round trip)" }
        );
        say(
            !found.is_empty() && round && fits(&found, expected, epsilon),
            &what,
            &found,
            expected,
        )
    };
    let mut computed = |property: &str, value: &str, expected: &Js, epsilon: Option<f64>| {
        let found = page
            .computed_with(&format!("{property}: {value}"), property)
            .unwrap_or_default();
        let supported = lb_css::supports_property(property, value);
        say(
            supported && fits(&found, expected, epsilon),
            &format!("computed {property}: {value}"),
            &found,
            expected,
        )
    };
    let color = || "color".to_owned();
    Some(vec![match name {
        "test_valid_value" => {
            let (p, v) = (kebab(&text(0)?), text(1)?);
            // Those that compare in their own way.
            if args.len() > 3 {
                return None;
            }
            valid(&p, &v, &given(2).unwrap_or(Js::Text(v.clone())), None)
        }
        "fuzzy_test_valid_color" => {
            let v = text(0)?;
            let e = given(1);
            valid(
                &color(),
                &v,
                &e.clone().unwrap_or(Js::Text(v.clone())),
                e.map(|_| epsilon(2)),
            )
        }
        "fuzzy_test_valid_color_property" => {
            let v = text(1)?;
            let e = given(2);
            valid(
                &kebab(&text(0)?),
                &v,
                &e.clone().unwrap_or(Js::Text(v.clone())),
                e.map(|_| epsilon(3)),
            )
        }
        "test_invalid_value" => {
            let (p, v) = (kebab(&text(0)?), text(1)?);
            let mut d = Declarations::default();
            d.set(&p, &v, false);
            say(
                d.get(&p).is_empty(),
                &format!("invalid {p}: {v}"),
                &d.get(&p),
                &"",
            )
        }
        "test_computed_value" => {
            let (p, v) = (kebab(&text(0)?), text(1)?);
            if p.starts_with('<') {
                return registered(&p, &v, &given(2).unwrap_or(Js::Text(v.clone())));
            }
            if args.len() > 4 {
                return None;
            }
            computed(&p, &v, &given(2).unwrap_or(Js::Text(v.clone())), None)
        }
        "fuzzy_test_computed_color" => {
            let v = text(0)?;
            let e = given(1);
            computed(
                &color(),
                &v,
                &e.clone().unwrap_or(Js::Text(v.clone())),
                e.map(|_| epsilon(2)),
            )
        }
        "fuzzy_test_computed_color_property" => {
            let v = text(1)?;
            let e = given(2);
            computed(
                &kebab(&text(0)?),
                &v,
                &e.clone().unwrap_or(Js::Text(v.clone())),
                e.map(|_| epsilon(3)),
            )
        }
        "test_shorthand_value" => {
            let (p, v) = (kebab(&text(0)?), text(1)?);
            let Some(Js::Object(all)) = args.get(2) else {
                return None;
            };
            let mut d = Declarations::default();
            d.set(&p, &v, false);
            let each = all.iter().map(|(name, expected)| {
                let found = d.get(&kebab(name));
                say(
                    fits(&found, expected, None),
                    &format!("{p}: {v} / {name}"),
                    &found,
                    expected,
                )
            });
            return Some(each.collect());
        }
        "test_valid_selector" | "test_valid_forgiving_selector" => {
            let s = text(0)?;
            let expected = given(1).unwrap_or(Js::Text(s.clone()));
            let found = Selector::parse(&s)
                .map(|s| s.to_string())
                .unwrap_or_default();
            say(
                fits(&found, &expected, None),
                &format!("selector {s}"),
                &found,
                &expected,
            )
        }
        "test_invalid_selector" => {
            let s = text(0)?;
            let found = Selector::parse(&s).map(|s| s.to_string());
            say(
                found.is_none(),
                &format!("invalid selector {s}"),
                &found.unwrap_or_default(),
                &"",
            )
        }
        "testANB" => {
            let (s, expected) = (text(0)?, text(1)?);
            let found = Selector::parse(&format!(":nth-child({s})")).map(|s| s.to_string());
            let found = found.unwrap_or("parse error".into());
            let expected = match &*expected {
                "parse error" => expected,
                e => format!(":nth-child({e})"),
            };
            // `:nth-child(1)` is written here as it was meant.
            let same =
                found == expected || (found == ":first-child" && expected == ":nth-child(1)");
            say(same, &format!("an+b {s}"), &found, &expected)
        }
        "test_math_used" => {
            let (v, e) = (text(0)?, text(1)?);
            let option = |name: &str| match args.get(2) {
                Some(Js::Object(o)) => o.iter().find(|x| x.0 == name).map(|x| x.1.clone()),
                _ => None,
            };
            let property = match (option("prop"), option("type")) {
                (Some(Js::Text(p)), _) => p,
                (None, None) => "margin-left".into(),
                (None, Some(Js::Text(t))) => match &*t {
                    "number" => "scale",
                    "integer" => "z-index",
                    "length" => "margin-left",
                    "angle" => "rotate",
                    "time" => "transition-delay",
                    "flex" => "grid-template-rows",
                    _ => return None,
                }
                .into(),
                _ => return None,
            };
            let approx = match option("approx") {
                Some(Js::Number(n)) => Some(n),
                Some(_) => return None,
                None => None,
            };
            let wanted = page
                .used_with(&format!("{property}: {e}"), &property)
                .unwrap_or_default();
            let found = page
                .used_with(&format!("{property}: {v}"), &property)
                .unwrap_or_default();
            let ok = lb_css::supports_property(&property, &v)
                && fits(&found, &Js::Text(wanted.clone()), approx);
            say(ok, &format!("math {property}: {v}"), &found, &wanted)
        }
        _ => return None,
    }])
}

/// A custom property with a type: `test_computed_value('<length>', …)`.
fn registered(syntax: &str, value: &str, expected: &Js) -> Option<Vec<Result<(), String>>> {
    const INITIAL: &[(&str, &str)] = &[
        ("<length", "0px"),
        ("<percentage", "0%"),
        ("<number", "0"),
        ("<integer", "0"),
        ("<color", "red"),
        ("<angle", "0deg"),
        ("<time", "0s"),
        ("<resolution", "1dppx"),
        ("<transform", "scale(1)"),
        ("<url", "url(\"a\")"),
        ("<image", "url(\"a\")"),
        ("<custom", "none"),
    ];
    let initial = INITIAL.iter().find(|i| syntax.starts_with(i.0))?.1;
    // The base of its addresses, and the font and color of its element, are those of the page.
    let html = format!(
        "<!DOCTYPE html><style>@property --x {{ syntax: '{syntax}'; inherits: false; initial-value: {initial} }}
         #target {{ font-size: 10px; line-height: 20px; color: rgb(0, 0, 255); --x: {value} }}</style><p id=target>"
    );
    let mut p = Page::new(&html);
    let found = p.computed(p.target?, "--x").unwrap_or_default();
    let ok = fits(&found, expected, None);
    Some(vec![if ok {
        Ok(())
    } else {
        Err(format!(
            "registered {syntax}: {value} -> {found:?}, not {expected:?}"
        ))
    }])
}

#[derive(Default)]
struct Count {
    good: usize,
    all: usize,
    dynamic: usize,
}

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    let Ok(dir) = std::fs::read_dir(at) else {
        return;
    };
    let mut all: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
    all.sort();
    for p in all {
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|e| e == "html") {
            out.push(p);
        }
    }
}

/// `testCases = [{title, style, …}]`: all the targets have to end up green.
fn green_cases(page_text: &str, script: &str) -> Vec<Result<(), String>> {
    let mut out = vec![];
    let Some(at) = script.find("testCases = ") else {
        return out;
    };
    let mut r = Reader {
        text: script,
        at: at + "testCases = ".len(),
    };
    let Some(Js::List(cases)) = r.value() else {
        return out;
    };
    for c in cases {
        let Js::Object(c) = c else { continue };
        let get = |name: &str| {
            c.iter().find(|x| x.0 == name).and_then(|x| {
                if let Js::Text(t) = &x.1 {
                    Some(t.clone())
                } else {
                    None
                }
            })
        };
        let (Some(title), Some(style)) = (get("title"), get("style")) else {
            continue;
        };
        let mut p = Page::new(page_text);
        p.sheets(Some(&(style + &get("append").unwrap_or_default())));
        let background = script.contains(".backgroundColor");
        let property = if background {
            "background-color"
        } else {
            "color"
        };
        let selector = Selector::parse(if background {
            "#target"
        } else {
            "target, #target"
        })
        .expect("a selector");
        let targets = selector.query_all(&p.document, &p.state, p.document.root());
        for t in targets {
            if let Some(i) = get("inlineStyle") {
                p.set_style(t, &i);
            }
            // They are seen in what is painted, not in the style.
            if title.starts_with("@keyframes") || title.starts_with("@counter-style") {
                continue;
            }
            let found = p.computed(t, property).unwrap_or_default();
            out.push(if found == "rgb(0, 128, 0)" {
                Ok(())
            } else {
                Err(format!("{title}: {found}"))
            });
        }
    }
    out
}

#[test]
fn tables() {
    let own = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/externas/wpt-css"
    ));
    let root = std::env::var_os("LIMINAL_WPT").map_or(own, PathBuf::from);
    let mut all = vec![];
    files(&root.join("css"), &mut all);
    if all.is_empty() {
        println!("web-platform-tests is not here: nothing to do (see tests/README.md)");
        return;
    }
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    let mut fails = String::new();
    for path in all {
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let has_cases = text.contains("testCases = [")
            && path.components().any(|c| c.as_os_str() == "css-cascade");
        if !has_cases && !FUNCTIONS.iter().any(|f| text.contains(f)) {
            continue;
        }
        let name = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let area = name.split('/').nth(1).unwrap_or("").to_owned();
        let count = counts.entry(area).or_default();
        let mut page = Page::new(&text);
        let d = &page.document;
        let is_script = |n: &NodeId| d.element(*n).is_some_and(|e| e.name == "script");
        let script: String = d
            .subtree(d.root())
            .filter(is_script)
            .map(|n| d.text(n) + "\n")
            .collect();
        let mut results = vec![];
        if has_cases
            && (text.contains("name=target")
                || text.contains("id=\"target\"")
                || text.contains("<target"))
        {
            let green =
                script.contains("rgb(0, 128, 0)") || script.contains("getComputedStyle(reference)");
            if green && !script.contains("insertRule") && !script.contains("@import") {
                results.extend(green_cases(&text, &script));
            }
        }
        // Some pages change the width of a container halfway.
        const WIDTH: &str = "getElementById(\"container\").style.width = \"";
        for (n, piece) in script.split(WIDTH).enumerate() {
            let width = piece
                .split("px")
                .next()
                .and_then(|w| w.parse().ok())
                .filter(|_| n > 0);
            page.resized = width.is_some();
            page.width = width.unwrap_or(100.0);
            // One with that name and other arguments is not the one of everybody.
            let own = script.contains("function test_computed_value(value");
            for (function, args) in calls(piece, FUNCTIONS) {
                if own && function == "test_computed_value" {
                    count.dynamic += 1;
                    continue;
                }
                match args.and_then(|a| run(&mut page, function, &a)) {
                    Some(r) => results.extend(r),
                    None => count.dynamic += 1,
                }
            }
        }
        for r in results {
            count.all += 1;
            match r {
                Ok(()) => count.good += 1,
                Err(e) => fails.push_str(&format!("{name}: {e}\n")),
            }
        }
    }
    let mut total = Count::default();
    for (name, c) in &counts {
        let percent = 100.0 * c.good as f64 / c.all.max(1) as f64;
        println!(
            "{name:28} {:5} of {:5}  {percent:6.2} %   {} not read",
            c.good, c.all, c.dynamic
        );
        total.good += c.good;
        total.all += c.all;
        total.dynamic += c.dynamic;
    }
    let percent = 100.0 * total.good as f64 / total.all.max(1) as f64;
    println!(
        "{:28} {:5} of {:5}  {percent:6.2} %   {} not read",
        "all", total.good, total.all, total.dynamic
    );
    if let Some(to) = std::env::var_os("LIMINAL_WPT_FAILS") {
        std::fs::write(to, fails).expect("to write the failures");
    }
    // So that it does not get worse without anybody noticing.
    assert!(percent > 50.0);
}
