//! The tokenizer tests of html5lib-tests, if they have been downloaded (`browser/tests/README.md`), and some of ours.
use super::*;
use std::collections::BTreeMap;
use std::path::Path;

/// Just what is needed to read the files of the tests.
#[derive(Clone, PartialEq, Debug)]
enum Json {
    Null,
    Bool(bool),
    Number(usize),
    /// In UTF-16, because some have half a pair.
    Text(Vec<u16>),
    List(Vec<Json>),
    Map(Vec<(String, Json)>),
}

struct Reader<'a>(std::iter::Peekable<std::str::Chars<'a>>);

impl Reader<'_> {
    fn space(&mut self) {
        while self.0.next_if(|c| c.is_ascii_whitespace()).is_some() {}
    }
    fn unit(&mut self) -> u16 {
        let hex: String = self.0.by_ref().take(4).collect();
        u16::from_str_radix(&hex, 16).unwrap()
    }
    fn text(&mut self) -> Vec<u16> {
        let mut out = vec![];
        loop {
            let c = match self.0.next().unwrap() {
                '"' => return out,
                '\\' => match self.0.next().unwrap() {
                    'u' => {
                        out.push(self.unit());
                        continue;
                    }
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'f' => '\x0C',
                    'b' => '\x08',
                    c => c,
                },
                c => c,
            };
            out.extend(c.encode_utf16(&mut [0; 2]).iter());
        }
    }
    fn value(&mut self) -> Json {
        self.space();
        match self.0.next().unwrap() {
            '"' => Json::Text(self.text()),
            '[' => {
                let mut list = vec![];
                loop {
                    self.space();
                    if self.0.next_if(|c| matches!(c, ']')).is_some() {
                        return Json::List(list);
                    }
                    self.0.next_if_eq(&',');
                    self.space();
                    if self.0.peek() != Some(&']') {
                        list.push(self.value());
                    }
                }
            }
            '{' => {
                let mut map = vec![];
                loop {
                    self.space();
                    match self.0.next().unwrap() {
                        '}' => return Json::Map(map),
                        ',' => {}
                        '"' => {
                            let key = String::from_utf16(&self.text()).unwrap();
                            self.space();
                            assert_eq!(self.0.next(), Some(':'));
                            map.push((key, self.value()));
                        }
                        c => panic!("{c}"),
                    }
                }
            }
            c => {
                let mut word = String::from(c);
                while let Some(c) = self.0.next_if(char::is_ascii_alphanumeric) {
                    word.push(c);
                }
                match word.as_str() {
                    "null" => Json::Null,
                    "true" => Json::Bool(true),
                    "false" => Json::Bool(false),
                    n => Json::Number(n.parse().unwrap()),
                }
            }
        }
    }
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        let Json::Map(m) = self else { return None };
        m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn list(&self) -> &[Json] {
        match self {
            Json::List(l) => l,
            _ => &[],
        }
    }
    /// `None` if it is not text, or has half a pair: a Rust text cannot have it.
    fn text(&self, twice: bool) -> Option<String> {
        let Json::Text(t) = self else { return None };
        if !twice {
            return String::from_utf16(t).ok();
        }
        // The text has its own escapes.
        let t = String::from_utf16(t).ok()?;
        let mut units = vec![];
        let mut reader = Reader(t.chars().peekable());
        while let Some(c) = reader.0.next() {
            if c == '\\' && reader.0.next_if_eq(&'u').is_some() {
                units.push(reader.unit());
            } else {
                units.extend(c.encode_utf16(&mut [0; 2]).iter());
            }
        }
        String::from_utf16(&units).ok()
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Text(String),
    Start(String, BTreeMap<String, String>, bool),
    End(String),
    Comment(String),
    Instruction(String, String),
    /// The last one: whether it is correct.
    Doctype(Option<String>, Option<String>, Option<String>, bool),
}

#[derive(Default)]
struct List(Vec<Token>);

impl Sink for List {
    fn text(&mut self, text: &str) {
        assert!(!text.is_empty());
        match self.0.last_mut() {
            Some(Token::Text(t)) => t.push_str(text),
            _ => self.0.push(Token::Text(text.into())),
        }
    }
    fn null(&mut self) {
        self.text("\0");
    }
    fn start(&mut self, tag: &mut Tag) -> Next {
        let attributes = tag.attributes.drain(..).map(|a| (a.name, a.value));
        self.0.push(Token::Start(
            tag.name.clone(),
            attributes.collect(),
            tag.self_closing,
        ));
        Next::Go
    }
    fn end(&mut self, tag: &mut Tag) -> Next {
        self.0.push(Token::End(tag.name.clone()));
        Next::Go
    }
    fn comment(&mut self, text: String) {
        self.0.push(Token::Comment(text));
    }
    fn instruction(&mut self, target: String, data: String) {
        self.0.push(Token::Instruction(target, data));
    }
    fn doctype(&mut self, d: Doctype) {
        self.0
            .push(Token::Doctype(d.name, d.public, d.system, !d.force_quirks));
    }
    fn eof(&mut self) {}
    fn foreign(&self) -> bool {
        false
    }
}

type Errors = Vec<(usize, usize, String)>;

fn run(text: &str, state: State, last: &str, piece: usize) -> (Vec<Token>, Errors) {
    let mut t = Tokenizer::new(true);
    t.set(state, last);
    let mut list = List::default();
    let mut rest = text;
    while !rest.is_empty() {
        let mut n = piece.min(rest.len());
        while !rest.is_char_boundary(n) {
            n += 1;
        }
        t.feed(&rest[..n], &mut list);
        rest = &rest[n..];
    }
    t.finish(&mut list);
    let chars: Vec<u16> = text.encode_utf16().collect();
    let place = |e: &ParseError| {
        let before = &chars[..e.offset.min(chars.len())];
        let line = before.iter().filter(|c| **c == 10).count() + 1;
        let column = before.iter().rev().take_while(|c| **c != 10).count() + 1;
        (line, column, e.code.to_owned())
    };
    let mut errors: Vec<_> = t.errors().iter().map(place).collect();
    errors.sort();
    (list.0, errors)
}

fn expected(token: &Json, twice: bool) -> Option<Token> {
    let t = token.list();
    let text = |n: usize| t[n].text(twice);
    let maybe = |n: usize| match t[n] {
        Json::Null => Some(None),
        _ => Some(Some(t[n].text(twice)?)),
    };
    Some(match text(0)?.as_str() {
        "DOCTYPE" => Token::Doctype(maybe(1)?, maybe(2)?, maybe(3)?, t[4] == Json::Bool(true)),
        "StartTag" => {
            let Json::Map(m) = &t[2] else { panic!() };
            let pairs = m.iter().map(|(k, v)| {
                let key = Json::Text(k.encode_utf16().collect());
                Some((key.text(twice)?, v.text(twice)?))
            });
            Token::Start(text(1)?, pairs.collect::<Option<_>>()?, t.len() > 3)
        }
        "EndTag" => Token::End(text(1)?),
        "Comment" => Token::Comment(text(1)?),
        "ProcessingInstruction" => Token::Instruction(
            text(1)?,
            t.get(2).map_or(Some(String::new()), |t| t.text(twice))?,
        ),
        "Character" => Token::Text(text(1)?),
        other => panic!("{other}"),
    })
}

fn state(name: &str) -> State {
    match name {
        "Data state" => State::Data,
        "PLAINTEXT state" => State::Plaintext,
        "RCDATA state" => State::Rcdata,
        "RAWTEXT state" => State::Rawtext,
        "Script data state" => State::Script,
        "CDATA section state" => State::Cdata,
        other => panic!("{other}"),
    }
}

#[test]
fn html5lib() {
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/externas/html5lib-tests/tokenizer");
    let Ok(dir) = std::fs::read_dir(dir) else {
        eprintln!("html5lib-tests no está descargado: se salta");
        return;
    };
    let mut paths: Vec<_> = dir.map(|f| f.unwrap().path()).collect();
    paths.sort();
    let (mut good, mut good_errors, mut all, mut impossible, mut other) = (0, 0, 0, 0, 0);
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "test"))
    {
        let text = std::fs::read_to_string(path).unwrap();
        let file = Reader(text.chars().peekable()).value();
        let Some(tests) = file.get("tests") else {
            // How to turn the tree into XML: it is not for a browser.
            other += file.get("xmlViolationTests").map_or(0, |t| t.list().len());
            continue;
        };
        for test in tests.list() {
            let twice = test.get("doubleEscaped") == Some(&Json::Bool(true));
            let states: Vec<_> = match test.get("initialStates") {
                Some(s) => s
                    .list()
                    .iter()
                    .map(|s| state(&s.text(false).unwrap()))
                    .collect(),
                None => vec![State::Data],
            };
            let tokens = test.get("output").unwrap().list().iter();
            let tokens: Option<Vec<_>> = tokens.map(|t| expected(t, twice)).collect();
            let input = test.get("input").unwrap().text(twice);
            let (Some(input), Some(tokens)) = (input, tokens) else {
                impossible += states.len();
                continue;
            };
            let input = input.replace("\r\n", "\n").replace('\r', "\n");
            let last = test.get("lastStartTag").and_then(|t| t.text(twice));
            let errors = test.get("errors").map_or(&[][..], Json::list).iter();
            let mut errors: Errors = errors
                .map(|e| {
                    let number = |k| match e.get(k) {
                        Some(Json::Number(n)) => *n,
                        _ => 0,
                    };
                    let code = e.get("code").unwrap().text(false).unwrap();
                    (number("line"), number("col"), code)
                })
                .collect();
            errors.sort();
            for s in states {
                all += 1;
                let last = last.as_deref().unwrap_or_default();
                let whole = run(&input, s, last, usize::MAX);
                let same = whole.0 == tokens && run(&input, s, last, 1) == whole;
                good += usize::from(same);
                good_errors += usize::from(whole.1 == errors);
                if !same || whole.1 != errors {
                    println!(
                        "--- {} {s:?} {input:?}",
                        path.file_name().unwrap().display()
                    );
                    println!(
                        "se esperaba {tokens:?}\n  {errors:?}\nsalió {:?}\n  {:?}",
                        whole.0, whole.1
                    );
                }
            }
        }
    }
    let percent = |n: usize| 100.0 * n as f64 / all as f64;
    println!("tokenizer: {good}/{all} ({:.2} %)", percent(good));
    println!(
        "errores, con su línea y su columna: {good_errors}/{all} ({:.2} %)",
        percent(good_errors)
    );
    println!("fuera: {impossible} con medio par de UTF-16, {other} de conversión a XML");
    // `<?a a` and its fifteen sisters say that the text ends at column 4, where it does not end.
    assert_eq!((good, good_errors), (all, all - 16));
}

#[test]
fn own() {
    let tokens = |t| run(t, State::Data, "", 1).0;
    let text = |t: &str| Token::Text(t.into());
    assert_eq!(
        tokens("&notit; &amp &#x80;&#0;"),
        [text("¬it; & €\u{FFFD}")]
    );
    let link = [("href".into(), "?a=1&copy=2&lt".into())].into();
    assert_eq!(
        tokens("<A HREF=?a=1&copy=2&amp;lt b=1 b=2/>x"),
        [
            Token::Start(
                "a".into(),
                {
                    let mut l: BTreeMap<String, String> = link;
                    l.insert("b".into(), "1".into());
                    l
                },
                false
            ),
            text("x")
        ]
    );
    assert_eq!(
        tokens("<!--a--!>b<!doctype X>"),
        [
            Token::Comment("a".into()),
            text("b"),
            Token::Doctype(Some("x".into()), None, None, true)
        ]
    );
    assert_eq!(
        tokens("<?marker name=a?><?xml?>"),
        [
            Token::Instruction("marker".into(), "name=a".into()),
            Token::Comment("?xml?".into())
        ]
    );
    let script = "<!--<script></script>--></script>";
    assert_eq!(
        run(script, State::Script, "script", 1).0,
        [
            text("<!--<script></script>-->"),
            Token::End("script".into())
        ]
    );
}
