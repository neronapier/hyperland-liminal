//! From text to tokens.
use crate::ast::Source;
use crate::convert::{is_space, parse_decimal, parse_radix};
use crate::cx::Cx;
use crate::text::{Text, decode_wtf8, push_code_point};
use crate::unicode::{is_id_continue, is_id_start};
use crate::value::Str;
use std::rc::Rc;

pub struct SynErr {
    pub msg: String,
    pub pos: u32,
    /// Too deep for the native stack: a RangeError.
    pub range: bool,
}
pub type P<T> = Result<T, Box<SynErr>>;
pub fn err<T>(pos: u32, msg: impl Into<String>) -> P<T> {
    Err(Box::new(SynErr {
        msg: msg.into(),
        pos,
        range: false,
    }))
}

macro_rules! words {
    ($($name:ident $text:literal),*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Kw { $($name),* }
        fn keyword(s: &[u8]) -> Option<Kw> {
            Some(match s { $($text => Kw::$name,)* _ => return None })
        }
        impl Kw { pub fn text(self) -> &'static [u8] { match self { $(Kw::$name => $text),* } } }
    };
}
words! {
    Break b"break", Case b"case", Catch b"catch", Class b"class", Const b"const", Continue b"continue",
    Debugger b"debugger", Default b"default", Delete b"delete", Do b"do", Else b"else", Enum b"enum",
    Export b"export", Extends b"extends", False b"false", Finally b"finally", For b"for", Function b"function",
    If b"if", Import b"import", In b"in", InstanceOf b"instanceof", New b"new", Null b"null", Return b"return",
    Super b"super", Switch b"switch", This b"this", Throw b"throw", True b"true", Try b"try", Typeof b"typeof",
    Var b"var", Void b"void", While b"while", With b"with"
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tok {
    Eof,
    Name(Str),
    /// A reserved word. With an escape inside it is only good as a property name.
    Kw(Kw),
    Private(Str),
    Num(f64),
    BigInt(Str),
    Str(Str),
    /// A piece of template: cooked, raw, and whether it is the last.
    Template(Option<Str>, Str, bool),
    /// Punctuation, as its characters in a row.
    P(u32),
}
pub const fn p(s: &str) -> u32 {
    let b = s.as_bytes();
    let mut i = 0;
    let mut n = 0;
    while i < b.len() {
        n = n << 8 | b[i] as u32;
        i += 1;
    }
    n
}

#[derive(Clone)]
pub struct Lexer {
    pub src: Rc<Source>,
    pub at: usize,
    pub tok: Tok,
    pub start: u32,
    pub end: u32,
    pub prev_end: u32,
    /// There is a line break before the token.
    pub newline: bool,
    /// The word has a Unicode escape.
    pub escaped: bool,
    /// The literal is one that strict code does not accept, and why.
    pub legacy: Option<&'static str>,
    pub module: bool,
}

impl Lexer {
    pub fn new(src: Rc<Source>, module: bool) -> Lexer {
        let mut l = Lexer {
            src,
            at: 0,
            tok: Tok::Eof,
            start: 0,
            end: 0,
            prev_end: 0,
            newline: true,
            escaped: false,
            legacy: None,
            module,
        };
        if l.src.text.starts_with(b"#!") {
            l.skip_line();
        }
        l
    }
    #[inline]
    fn peek(&self, k: usize) -> u8 {
        self.src.text.get(self.at + k).copied().unwrap_or(0)
    }
    fn code(&self) -> (u32, usize) {
        decode_wtf8(&self.src.text, self.at)
    }
    fn skip_line(&mut self) {
        while self.at < self.src.text.len() {
            let (c, n) = self.code();
            if matches!(c, 10 | 13 | 0x2028 | 0x2029) {
                break;
            }
            self.at += n;
        }
    }
    fn skip_blank(&mut self) -> P<()> {
        loop {
            match self.peek(0) {
                b' ' | b'\t' | 11 | 12 => self.at += 1,
                b'\n' | b'\r' => {
                    self.newline = true;
                    self.at += 1;
                }
                b'/' if self.peek(1) == b'/' => self.skip_line(),
                b'/' if self.peek(1) == b'*' => {
                    let from = self.at;
                    self.at += 2;
                    loop {
                        if self.at >= self.src.text.len() {
                            return err(from as u32, "Unterminated comment");
                        }
                        let (c, n) = self.code();
                        if c == b'*' as u32 && self.peek(1) == b'/' {
                            self.at += 2;
                            break;
                        }
                        self.newline |= matches!(c, 10 | 13 | 0x2028 | 0x2029);
                        self.at += n;
                    }
                }
                b'<' if !self.module && self.src.text[self.at..].starts_with(b"<!--") => {
                    self.skip_line()
                }
                b'-' if !self.module
                    && self.newline
                    && self.src.text[self.at..].starts_with(b"-->") =>
                {
                    self.skip_line()
                }
                c if c >= 128 => {
                    let (c, n) = self.code();
                    if !is_space(c) {
                        return Ok(());
                    }
                    self.newline |= c == 0x2028 || c == 0x2029;
                    self.at += n;
                }
                _ => return Ok(()),
            }
        }
    }
    pub fn advance(&mut self, cx: &mut Cx) -> P<()> {
        self.prev_end = self.end;
        self.newline = self.end == 0;
        self.escaped = false;
        self.legacy = None;
        self.skip_blank()?;
        self.start = self.at as u32;
        self.tok = self.scan(cx)?;
        self.end = self.at as u32;
        Ok(())
    }
    fn scan(&mut self, cx: &mut Cx) -> P<Tok> {
        if self.at >= self.src.text.len() {
            return Ok(Tok::Eof);
        }
        let c = self.peek(0);
        if c.is_ascii_alphabetic() || c == b'$' || c == b'_' || c == b'\\' || c >= 128 {
            return self.word(cx);
        }
        if c.is_ascii_digit() || c == b'.' && self.peek(1).is_ascii_digit() {
            return self.number(cx);
        }
        match c {
            b'"' | b'\'' => return self.string(cx, c),
            b'`' => {
                self.at += 1;
                return self.template(cx);
            }
            b'#' => {
                self.at += 1;
                let (c, _) = self.code();
                if !is_id_start(c) && c != b'\\' as u32 {
                    return err(self.start, "Invalid or unexpected token");
                }
                let (name, _) = self.name_text()?;
                let mut t = vec![b'#'];
                t.extend(name);
                return Ok(Tok::Private(intern(cx, &t)));
            }
            _ => {}
        }
        let rest = &self.src.text[self.at..];
        let list: &[&str] = match c {
            b'{' | b'}' | b'(' | b')' | b'[' | b']' | b';' | b',' | b'~' | b':' | b'@' => &[],
            b'.' => &["..."],
            b'<' => &["<<=", "<=", "<<"],
            b'>' => &[">>>=", ">>>", ">>=", ">=", ">>"],
            b'=' => &["===", "==", "=>"],
            b'!' => &["!==", "!="],
            b'+' => &["++", "+="],
            b'-' => &["--", "-="],
            b'*' => &["**=", "**", "*="],
            b'/' => &["/="],
            b'%' => &["%="],
            b'&' => &["&&=", "&&", "&="],
            b'|' => &["||=", "||", "|="],
            b'^' => &["^="],
            b'?' => &["??=", "??", "?."],
            _ => return err(self.start, "Invalid or unexpected token"),
        };
        for s in list {
            if rest.starts_with(s.as_bytes()) {
                // `a?.5:b` is a conditional.
                if *s == "?." && rest.get(2).is_some_and(u8::is_ascii_digit) {
                    continue;
                }
                self.at += s.len();
                return Ok(Tok::P(p(s)));
            }
        }
        self.at += 1;
        Ok(Tok::P(c as u32))
    }
    fn hex(&mut self, max: usize, min: usize) -> Option<u32> {
        let mut v = 0u32;
        let mut n = 0;
        while n < max {
            let Some(d) = (self.peek(0) as char).to_digit(16) else {
                break;
            };
            v = v.checked_mul(16)?.checked_add(d)?;
            self.at += 1;
            n += 1;
        }
        (n >= min).then_some(v)
    }
    /// After `\u`.
    fn unicode_escape(&mut self) -> Option<u32> {
        if self.peek(0) == b'{' {
            self.at += 1;
            let v = self.hex(usize::MAX, 1)?;
            if self.peek(0) != b'}' || v > 0x10FFFF {
                return None;
            }
            self.at += 1;
            return Some(v);
        }
        self.hex(4, 4)
    }
    fn name_text(&mut self) -> P<(Vec<u8>, bool)> {
        let mut t = vec![];
        let mut escaped = false;
        loop {
            let from = self.at;
            let (mut c, n) = self.code();
            self.at += n;
            if c == b'\\' as u32 {
                escaped = true;
                let ok = self.peek(0) == b'u';
                self.at += 1;
                c = match self.unicode_escape() {
                    Some(c) if ok => c,
                    _ => return err(from as u32, "Invalid Unicode escape sequence"),
                };
                if !(if t.is_empty() {
                    is_id_start(c)
                } else {
                    is_id_continue(c)
                }) {
                    return err(from as u32, "Invalid Unicode escape sequence");
                }
            } else if n == 0
                || !(if t.is_empty() {
                    is_id_start(c)
                } else {
                    is_id_continue(c)
                })
            {
                self.at = from;
                break;
            }
            crate::text::push_wtf8(&mut t, c);
        }
        if t.is_empty() {
            return err(self.start, "Invalid or unexpected token");
        }
        Ok((t, escaped))
    }
    fn word(&mut self, cx: &mut Cx) -> P<Tok> {
        // Almost all are plain ASCII.
        let from = self.at;
        while self.peek(0).is_ascii_alphanumeric() || matches!(self.peek(0), b'$' | b'_') {
            self.at += 1;
        }
        let c = self.peek(0);
        if c < 128 && c != b'\\' && self.at > from {
            let s = &self.src.text[from..self.at];
            if let Some(k) = keyword(s) {
                return Ok(Tok::Kw(k));
            }
            let t = Text::L(s.into());
            return Ok(Tok::Name(cx.heap.intern_text(t)));
        }
        self.at = from;
        let (t, escaped) = self.name_text()?;
        self.escaped = escaped;
        if let Some(k) = keyword(&t) {
            return Ok(Tok::Kw(k));
        }
        Ok(Tok::Name(intern(cx, &t)))
    }
    fn digits(&mut self, out: &mut Vec<u8>, radix: u32) -> P<()> {
        let mut last = 0;
        loop {
            let c = self.peek(0);
            if (c as char).is_digit(radix) {
                out.push(c);
            } else if c == b'_' {
                if !(last as char).is_digit(radix) || !(self.peek(1) as char).is_digit(radix) {
                    return err(self.at as u32, "Numeric separators are not allowed here");
                }
            } else {
                return Ok(());
            }
            last = c;
            self.at += 1;
        }
    }
    fn number(&mut self, cx: &mut Cx) -> P<Tok> {
        let mut d = vec![];
        let radix = match self.peek(1) | 32 {
            _ if self.peek(0) != b'0' => 10,
            b'x' => 16,
            b'o' => 8,
            b'b' => 2,
            _ => 10,
        };
        let tok;
        if radix != 10 {
            self.at += 2;
            self.digits(&mut d, radix)?;
            if d.is_empty() {
                return err(self.start, "Invalid or unexpected token");
            }
            if self.peek(0) == b'n' {
                self.at += 1;
                let big = crate::bigint::BigInt::parse(&d, radix)
                    .unwrap_or_default()
                    .to_radix(10);
                tok = Tok::BigInt(cx.intern(&big));
            } else {
                tok = Tok::Num(parse_radix(&d, radix).unwrap_or(f64::NAN));
            }
        } else if self.peek(0) == b'0' && (self.peek(1).is_ascii_digit() || self.peek(1) == b'_') {
            while self.peek(0).is_ascii_digit() {
                d.push(self.peek(0));
                self.at += 1;
            }
            if self.peek(0) == b'_' {
                return err(
                    self.at as u32,
                    "Numeric separator can not be used after leading 0",
                );
            }
            if d.iter().all(|c| *c < b'8') {
                self.legacy = Some("Octal literals are not allowed in strict mode.");
                tok = Tok::Num(parse_radix(&d, 8).unwrap_or(f64::NAN));
            } else {
                self.legacy = Some("Decimals with leading zeros are not allowed in strict mode.");
                self.fraction(&mut d)?;
                tok = Tok::Num(decimal(&d));
            }
        } else {
            self.digits(&mut d, 10)?;
            if self.peek(0) == b'n' {
                self.at += 1;
                tok = Tok::BigInt(intern(cx, &d));
            } else {
                self.fraction(&mut d)?;
                tok = Tok::Num(decimal(&d));
            }
        }
        let (c, _) = self.code();
        if is_id_start(c) || c == b'\\' as u32 || self.peek(0).is_ascii_digit() {
            return err(self.at as u32, "Invalid or unexpected token");
        }
        Ok(tok)
    }
    fn fraction(&mut self, d: &mut Vec<u8>) -> P<()> {
        if self.peek(0) == b'.' {
            self.at += 1;
            d.push(b'.');
            if self.peek(0) == b'_' {
                return err(self.at as u32, "Numeric separators are not allowed here");
            }
            self.digits(d, 10)?;
        }
        if self.peek(0) | 32 == b'e' {
            self.at += 1;
            d.push(b'e');
            if matches!(self.peek(0), b'+' | b'-') {
                d.push(self.peek(0));
                self.at += 1;
            }
            if !self.peek(0).is_ascii_digit() {
                return err(self.at as u32, "Invalid or unexpected token");
            }
            self.digits(d, 10)?;
        }
        Ok(())
    }
    fn string(&mut self, cx: &mut Cx, quote: u8) -> P<Tok> {
        self.at += 1;
        let from = self.at;
        while !matches!(self.peek(0), b'\\' | b'\n' | b'\r' | 0 | 128..) && self.peek(0) != quote {
            self.at += 1;
        }
        if self.peek(0) == quote {
            let t = Text::L(self.src.text[from..self.at].into());
            self.at += 1;
            return Ok(Tok::Str(cx.heap.intern_text(t)));
        }
        let mut out: Vec<u16> = self.src.text[from..self.at]
            .iter()
            .map(|&c| c as u16)
            .collect();
        loop {
            if self.at >= self.src.text.len() {
                return err(self.start, "Invalid or unexpected token");
            }
            let (c, n) = self.code();
            self.at += n;
            match c {
                _ if c == quote as u32 => break,
                10 | 13 => return err(self.start, "Invalid or unexpected token"),
                0x5C => {
                    let at = self.at as u32 - 1;
                    match self.escape(&mut out, false)? {
                        true => {}
                        false => return err(at, "Invalid escape sequence"),
                    }
                }
                _ => push_code_point(&mut out, c),
            }
        }
        Ok(Tok::Str(cx.heap.intern_text(Text::from_units(&out))))
    }
    /// After the backslash. False if it is wrong, which a tagged template admits.
    fn escape(&mut self, out: &mut Vec<u16>, template: bool) -> P<bool> {
        let (c, n) = self.code();
        self.at += n;
        let plain = match c as u8 {
            _ if c >= 128 => {
                if c != 0x2028 && c != 0x2029 {
                    push_code_point(out, c);
                }
                return Ok(true);
            }
            b'n' => 10,
            b't' => 9,
            b'r' => 13,
            b'b' => 8,
            b'v' => 11,
            b'f' => 12,
            b'\r' => {
                if self.peek(0) == b'\n' {
                    self.at += 1;
                }
                return Ok(true);
            }
            b'\n' => return Ok(true),
            b'x' => match self.hex(2, 2) {
                Some(v) => v,
                None => return Ok(false),
            },
            b'u' => match self.unicode_escape() {
                Some(v) => v,
                None => return Ok(false),
            },
            b'0'..=b'9' => {
                if c == 0x30 && !self.peek(0).is_ascii_digit() {
                    out.push(0);
                    return Ok(true);
                }
                if template {
                    return Ok(false);
                }
                self.legacy = Some("Octal escape sequences are not allowed in strict mode.");
                if c >= 0x38 {
                    c
                } else {
                    let mut v = c - 0x30;
                    let max = if v < 4 { 2 } else { 1 };
                    for _ in 0..max {
                        if !(b'0'..b'8').contains(&self.peek(0)) {
                            break;
                        }
                        v = v * 8 + (self.peek(0) - b'0') as u32;
                        self.at += 1;
                    }
                    v
                }
            }
            _ => c,
        };
        push_code_point(out, plain);
        Ok(true)
    }
    /// A piece of template, from after "`" or "}".
    fn template(&mut self, cx: &mut Cx) -> P<Tok> {
        let mut cooked = Some(vec![]);
        let mut raw = vec![];
        let tail = loop {
            if self.at >= self.src.text.len() {
                return err(self.start, "Unterminated template literal");
            }
            let from = self.at;
            let (c, n) = self.code();
            self.at += n;
            match c {
                0x60 => break true,
                0x24 if self.peek(0) == b'{' => {
                    self.at += 1;
                    break false;
                }
                0x5C => {
                    let mut out = cooked.take().unwrap_or_default();
                    let ok = self.escape(&mut out, true)?;
                    if ok {
                        cooked = Some(out);
                    }
                    let t = self.src.clone();
                    let mut i = from;
                    while i < self.at {
                        let (c, n) = decode_wtf8(&t.text, i);
                        i += n;
                        if c == 13 {
                            raw.push(10);
                            if i < self.at && t.text[i] == b'\n' {
                                i += 1;
                            }
                        } else {
                            push_code_point(&mut raw, c);
                        }
                    }
                    if !ok {
                        self.bad_template(&mut raw)?;
                        let tail = self.src.text[self.at - 1] == b'`';
                        let raw = cx.heap.intern_text(Text::from_units(&raw));
                        return Ok(Tok::Template(None, raw, tail));
                    }
                }
                _ => {
                    let c = if c == 13 {
                        if self.peek(0) == b'\n' {
                            self.at += 1;
                        }
                        10
                    } else {
                        c
                    };
                    push_code_point(&mut raw, c);
                    if let Some(k) = &mut cooked {
                        push_code_point(k, c);
                    }
                }
            }
        };
        let raw = cx.heap.intern_text(Text::from_units(&raw));
        let cooked = cooked.map(|c| cx.heap.intern_text(Text::from_units(&c)));
        Ok(Tok::Template(cooked, raw, tail))
    }
    /// The rest of a piece with a wrong escape: only the raw text counts.
    fn bad_template(&mut self, raw: &mut Vec<u16>) -> P<()> {
        loop {
            if self.at >= self.src.text.len() {
                return err(self.start, "Unterminated template literal");
            }
            let (c, n) = self.code();
            self.at += n;
            match c {
                0x60 => return Ok(()),
                0x24 if self.peek(0) == b'{' => {
                    self.at += 1;
                    return Ok(());
                }
                0x5C => {
                    raw.push(0x5C);
                    let (c, n) = self.code();
                    if c != 13 {
                        self.at += n;
                        push_code_point(raw, c);
                    }
                }
                13 => {
                    if self.peek(0) == b'\n' {
                        self.at += 1;
                    }
                    raw.push(10);
                }
                _ => push_code_point(raw, c),
            }
        }
    }
    /// Reads the token at `}` again, as the next piece of a template.
    pub fn retoken_template(&mut self, cx: &mut Cx) -> P<()> {
        self.at = self.start as usize + 1;
        self.tok = self.template(cx)?;
        self.end = self.at as u32;
        Ok(())
    }
    /// Reads the token at `/` again, as a regular expression: its source and its flags.
    pub fn retoken_regex(&mut self, cx: &mut Cx) -> P<(Str, Str)> {
        self.at = self.start as usize + 1;
        let from = self.at;
        let mut class = false;
        loop {
            let (c, n) = self.code();
            if n == 0 || matches!(c, 10 | 13 | 0x2028 | 0x2029) {
                return err(self.start, "Invalid regular expression: missing /");
            }
            self.at += n;
            match c {
                0x5C => {
                    let (c, n) = self.code();
                    if n == 0 || matches!(c, 10 | 13 | 0x2028 | 0x2029) {
                        return err(self.start, "Invalid regular expression: missing /");
                    }
                    self.at += n;
                }
                0x5B => class = true,
                0x5D => class = false,
                0x2F if !class => break,
                _ => {}
            }
        }
        let source = intern(cx, &self.src.text[from..self.at - 1]);
        let from = self.at;
        loop {
            let (c, n) = self.code();
            if n == 0 || !is_id_continue(c) {
                break;
            }
            self.at += n;
        }
        if self.peek(0) == b'\\' {
            return err(self.start, "Invalid regular expression flags");
        }
        let flags = intern(cx, &self.src.text[from..self.at]);
        self.end = self.at as u32;
        Ok((source, flags))
    }
}

fn decimal(d: &[u8]) -> f64 {
    std::str::from_utf8(d)
        .ok()
        .and_then(parse_decimal)
        .unwrap_or(f64::NAN)
}
/// The interned string of some WTF-8.
pub fn intern(cx: &mut Cx, s: &[u8]) -> Str {
    if s.is_ascii() {
        return cx.heap.intern_text(Text::L(s.into()));
    }
    let mut u = vec![];
    let mut i = 0;
    while i < s.len() {
        let (c, n) = decode_wtf8(s, i);
        push_code_point(&mut u, c);
        i += n.max(1);
    }
    cx.heap.intern_text(Text::from_units(&u))
}
