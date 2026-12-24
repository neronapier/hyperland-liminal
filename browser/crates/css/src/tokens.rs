//! From text to tokens (CSS Syntax 3, section 4).
use std::borrow::Cow;

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Token<'a> {
    Ident(Cow<'a, str>),
    /// Its closing one is in `Spanned::close`, as in the other three that open.
    Function(Cow<'a, str>),
    At(Cow<'a, str>),
    /// And whether it could be the name of an id.
    Hash(Cow<'a, str>, bool),
    String(Cow<'a, str>),
    BadString,
    Url(Cow<'a, str>),
    BadUrl,
    Delim(char),
    /// And whether it was written as an integer.
    Number(f64, bool),
    /// As written: 50 for `50%`.
    Percentage(f64),
    Dimension(f64, bool, Cow<'a, str>),
    Space,
    Cdo,
    Cdc,
    Colon,
    Semicolon,
    Comma,
    Paren,
    Bracket,
    Brace,
    /// `)`, `]` or `}`.
    Close(char),
}

#[derive(Clone, Debug)]
pub(crate) struct Spanned<'a> {
    pub token: Token<'a>,
    /// Where it starts in the text.
    pub start: u32,
    /// For those that open something, the index of the token that closes it, or how many there are.
    pub close: u32,
}

/// CR, FF and NUL do not exist after this.
pub(crate) fn preprocess(text: &str) -> Cow<'_, str> {
    if !text.bytes().any(|b| matches!(b, 0 | b'\r' | 0x0c)) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.replace("\r\n", "\n")
            .replace(['\r', '\x0c'], "\n")
            .replace('\0', "\u{fffd}"),
    )
}

/// `text` has to come from `preprocess`. Whatever comes after 4 GiB is ignored.
pub(crate) fn tokenize(text: &str) -> Vec<Spanned<'_>> {
    let mut limit = text.len().min(u32::MAX as usize - 1);
    while !text.is_char_boundary(limit) {
        limit -= 1;
    }
    let mut t = Tokenizer {
        text: &text[..limit],
        at: 0,
    };
    let mut out: Vec<Spanned> = Vec::with_capacity(limit / 5);
    let mut open: Vec<(u32, char)> = vec![];
    while let Some((token, start)) = t.next() {
        let n = out.len() as u32;
        match &token {
            Token::Function(_) | Token::Paren => open.push((n, ')')),
            Token::Bracket => open.push((n, ']')),
            Token::Brace => open.push((n, '}')),
            // One that does not match closes nothing: it is just another token.
            Token::Close(c) if open.last().is_some_and(|o| o.1 == *c) => {
                if let Some((o, _)) = open.pop() {
                    out[o as usize].close = n;
                }
            }
            _ => {}
        }
        out.push(Spanned {
            token,
            start: start as u32,
            close: n,
        });
    }
    let end = out.len() as u32;
    for (o, _) in open {
        out[o as usize].close = end;
    }
    out
}

struct Tokenizer<'a> {
    text: &'a str,
    at: usize,
}

pub(crate) fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}
pub(crate) fn is_name(b: u8) -> bool {
    is_name_start(b) || b.is_ascii_digit() || b == b'-'
}

impl<'a> Tokenizer<'a> {
    fn byte(&self, n: usize) -> u8 {
        self.text.as_bytes().get(self.at + n).copied().unwrap_or(0)
    }
    fn ended(&self) -> bool {
        self.at >= self.text.len()
    }
    fn char(&mut self) -> Option<char> {
        let c = self.text[self.at..].chars().next()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn is_escape(&self, n: usize) -> bool {
        self.byte(n) == b'\\' && self.byte(n + 1) != b'\n' && self.at + n + 1 < self.text.len()
    }
    fn starts_ident(&self, n: usize) -> bool {
        match self.byte(n) {
            b'-' => {
                is_name_start(self.byte(n + 1)) || self.byte(n + 1) == b'-' || self.is_escape(n + 1)
            }
            b'\\' => self.is_escape(n) || self.at + n + 1 == self.text.len(),
            b => is_name_start(b),
        }
    }
    fn starts_number(&self) -> bool {
        let n = usize::from(matches!(self.byte(0), b'+' | b'-'));
        self.byte(n).is_ascii_digit() || (self.byte(n) == b'.' && self.byte(n + 1).is_ascii_digit())
    }

    /// After the backslash.
    fn escape(&mut self) -> char {
        let start = self.at;
        while self.at - start < 6 && self.byte(0).is_ascii_hexdigit() {
            self.at += 1;
        }
        if self.at == start {
            return self.char().unwrap_or('\u{fffd}');
        }
        let code = u32::from_str_radix(&self.text[start..self.at], 16).unwrap_or(0);
        if matches!(self.byte(0), b' ' | b'\n' | b'\t') {
            self.at += 1;
        }
        match code {
            0 => '\u{fffd}',
            c => char::from_u32(c).unwrap_or('\u{fffd}'),
        }
    }

    fn name(&mut self) -> Cow<'a, str> {
        let start = self.at;
        while is_name(self.byte(0)) {
            self.at += 1;
        }
        let text = self.text;
        if self.byte(0) != b'\\' {
            return Cow::Borrowed(&text[start..self.at]);
        }
        let mut out = text[start..self.at].to_owned();
        loop {
            if is_name(self.byte(0)) {
                out.extend(self.char());
            } else if self.is_escape(0) || (self.byte(0) == b'\\' && self.at + 1 == text.len()) {
                self.at += 1;
                out.push(self.escape());
            } else {
                return Cow::Owned(out);
            }
        }
    }

    fn number(&mut self) -> (f64, bool) {
        let start = self.at;
        let mut integer = true;
        if matches!(self.byte(0), b'+' | b'-') {
            self.at += 1;
        }
        let digits = |s: &mut Self| {
            while s.byte(0).is_ascii_digit() {
                s.at += 1;
            }
        };
        digits(self);
        if self.byte(0) == b'.' && self.byte(1).is_ascii_digit() {
            integer = false;
            self.at += 1;
            digits(self);
        }
        if matches!(self.byte(0), b'e' | b'E') {
            let sign = usize::from(matches!(self.byte(1), b'+' | b'-'));
            if self.byte(1 + sign).is_ascii_digit() {
                integer = false;
                self.at += 1 + sign;
                digits(self);
            }
        }
        let v: f64 = self.text[start..self.at].parse().unwrap_or(0.0);
        (v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)), integer)
    }

    fn string(&mut self, quote: u8) -> Token<'a> {
        let text = self.text;
        let start = self.at;
        loop {
            match self.byte(0) {
                b if b == quote => {
                    self.at += 1;
                    return Token::String(Cow::Borrowed(&text[start..self.at - 1]));
                }
                b'\n' => return Token::BadString,
                b'\\' => break,
                _ if self.ended() => return Token::String(Cow::Borrowed(&text[start..])),
                _ => self.at += 1,
            }
        }
        let mut out = text[start..self.at].to_owned();
        loop {
            match self.byte(0) {
                b if b == quote => {
                    self.at += 1;
                    return Token::String(Cow::Owned(out));
                }
                b'\n' => return Token::BadString,
                b'\\' => {
                    self.at += 1;
                    if self.byte(0) == b'\n' {
                        self.at += 1;
                    } else if !self.ended() {
                        out.push(self.escape());
                    }
                }
                _ => match self.char() {
                    Some(c) => out.push(c),
                    None => return Token::String(Cow::Owned(out)),
                },
            }
        }
    }

    fn spaces(&mut self) {
        while matches!(self.byte(0), b' ' | b'\n' | b'\t') {
            self.at += 1;
        }
    }

    /// After `url(` and with no quotes.
    fn url(&mut self) -> Token<'a> {
        self.spaces();
        let text = self.text;
        let start = self.at;
        let mut owned: Option<String> = None;
        loop {
            let end = self.at;
            let done = |owned: Option<String>| {
                Token::Url(owned.map_or(Cow::Borrowed(&text[start..end]), Cow::Owned))
            };
            match self.byte(0) {
                b')' => {
                    self.at += 1;
                    return done(owned);
                }
                b' ' | b'\n' | b'\t' => {
                    self.spaces();
                    if self.byte(0) == b')' || self.ended() {
                        self.at += usize::from(!self.ended());
                        return done(owned);
                    }
                    break;
                }
                b'\\' if self.is_escape(0) => {
                    let so_far = owned.get_or_insert_with(|| text[start..end].to_owned());
                    self.at += 1;
                    let c = self.escape();
                    so_far.push(c);
                }
                0 if self.ended() => return done(owned),
                b'"' | b'\'' | b'(' | b'\\' | 1..=8 | 0x0b | 0x0e..=0x1f | 0x7f => break,
                _ => {
                    let c = self.char();
                    if let Some(o) = &mut owned {
                        o.extend(c);
                    }
                }
            }
        }
        while !self.ended() {
            if self.byte(0) == b')' {
                self.at += 1;
                break;
            }
            if self.is_escape(0) {
                self.at += 1;
                self.escape();
            } else {
                self.char();
            }
        }
        Token::BadUrl
    }

    fn next(&mut self) -> Option<(Token<'a>, usize)> {
        while self.byte(0) == b'/' && self.byte(1) == b'*' {
            self.at = self.text[self.at + 2..]
                .find("*/")
                .map_or(self.text.len(), |n| self.at + n + 4);
        }
        if self.ended() {
            return None;
        }
        let start = self.at;
        let b = self.byte(0);
        let one = |s: &mut Self, t| {
            s.at += 1;
            t
        };
        let token = match b {
            b' ' | b'\n' | b'\t' => {
                self.spaces();
                Token::Space
            }
            b'"' | b'\'' => {
                self.at += 1;
                self.string(b)
            }
            b'#' if is_name(self.byte(1)) || self.is_escape(1) => {
                self.at += 1;
                let id = self.starts_ident(0);
                Token::Hash(self.name(), id)
            }
            b'(' => one(self, Token::Paren),
            b'[' => one(self, Token::Bracket),
            b'{' => one(self, Token::Brace),
            b')' | b']' | b'}' => one(self, Token::Close(b as char)),
            b',' => one(self, Token::Comma),
            b':' => one(self, Token::Colon),
            b';' => one(self, Token::Semicolon),
            b'-' if self.byte(1) == b'-' && self.byte(2) == b'>' => {
                self.at += 3;
                Token::Cdc
            }
            b'<' if self.text[start..].starts_with("<!--") => {
                self.at += 4;
                Token::Cdo
            }
            b'@' if {
                self.at += 1;
                let yes = self.starts_ident(0);
                self.at -= 1;
                yes
            } =>
            {
                self.at += 1;
                Token::At(self.name())
            }
            b'0'..=b'9' | b'+' | b'-' | b'.' if self.starts_number() => {
                let (v, integer) = self.number();
                if self.byte(0) == b'%' {
                    self.at += 1;
                    Token::Percentage(v)
                } else if self.starts_ident(0) {
                    Token::Dimension(v, integer, self.name())
                } else {
                    Token::Number(v, integer)
                }
            }
            _ if self.starts_ident(0) => {
                let name = self.name();
                if self.byte(0) != b'(' {
                    Token::Ident(name)
                } else {
                    self.at += 1;
                    if name.eq_ignore_ascii_case("url") {
                        let back = self.at;
                        self.spaces();
                        if matches!(self.byte(0), b'"' | b'\'') {
                            self.at = back;
                            Token::Function(name)
                        } else {
                            self.url()
                        }
                    } else {
                        Token::Function(name)
                    }
                }
            }
            _ => Token::Delim(self.char().unwrap_or('\u{fffd}')),
        };
        Some((token, start))
    }
}

/// Writes a name so that it is read again as the same one.
pub(crate) fn write_ident(name: &str, out: &mut String) {
    let mut chars = name.chars().enumerate().peekable();
    let dash = name.starts_with('-');
    if name == "-" {
        return out.push_str("\\-");
    }
    while let Some((n, c)) = chars.next() {
        match c {
            '\0' => out.push('\u{fffd}'),
            '\x01'..='\x1f' | '\x7f' => out.push_str(&format!("\\{:x} ", c as u32)),
            '0'..='9' if n == 0 || (n == 1 && dash) => out.push_str(&format!("\\{:x} ", c as u32)),
            c if c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii() => out.push(c),
            c => {
                out.push('\\');
                out.push(c);
            }
        }
    }
}

pub(crate) fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '\0' => out.push('\u{fffd}'),
            '\x01'..='\x1f' | '\x7f' => out.push_str(&format!("\\{:x} ", c as u32)),
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
