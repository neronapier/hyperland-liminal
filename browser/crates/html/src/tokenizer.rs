//! From text to tags, by section 13.2.5 of the HTML standard. Each state has the name it has there.
//!
//! The text can be cut anywhere: what is half read is kept in the tokenizer, never looked for again. So nothing is read
//! twice, and the time is linear.
use crate::ParseError;
use crate::entities::ENTITIES;
use lb_dom::Attribute;
use memchr::{memchr, memchr2, memchr3};
use std::collections::HashSet;

#[derive(Default, Debug)]
pub(crate) struct Tag {
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub self_closing: bool,
}

impl Tag {
    /// In a list of the exact size: one that grows keeps room for four, and most tags have one or two. The tag keeps
    /// its own for the next one.
    #[allow(clippy::drain_collect)] // It is what makes the size exact.
    pub(crate) fn take_attributes(&mut self) -> Vec<Attribute> {
        self.attributes.drain(..).collect()
    }
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        let a = self.attributes.iter().find(|a| a.name == name)?;
        Some(&a.value)
    }
}

#[derive(Default, Debug)]
pub(crate) struct Doctype {
    pub name: Option<String>,
    pub public: Option<String>,
    pub system: Option<String>,
    pub force_quirks: bool,
}

/// How to go on after a tag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Next {
    Go,
    /// Return from `feed`: there is something to attend to.
    Stop,
    Rcdata,
    Rawtext,
    Script,
    Plaintext,
}

/// Who receives the tokens.
pub(crate) trait Sink {
    /// Never empty, and without U+0000. One run of text can come in several pieces.
    fn text(&mut self, text: &str);
    /// U+0000, where its meaning depends on the place.
    fn null(&mut self);
    /// It can take the attributes, but not the name.
    fn start(&mut self, tag: &mut Tag) -> Next;
    fn end(&mut self, tag: &mut Tag) -> Next;
    fn comment(&mut self, text: String);
    fn instruction(&mut self, target: String, data: String);
    fn doctype(&mut self, doctype: Doctype);
    fn eof(&mut self);
    /// Whether it is inside SVG or MathML, where CDATA sections exist.
    fn foreign(&self) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum State {
    Data,
    Rcdata,
    Rawtext,
    Script,
    Plaintext,
    TagOpen,
    EndTagOpen,
    TagName,
    /// The *less-than sign*, *end tag open* and *end tag name* of the four states with raw text, which is in `base`.
    RawLess,
    RawEndTagOpen,
    RawEndTagName,
    ScriptEscapeStart,
    ScriptEscapeStartDash,
    ScriptEscaped,
    ScriptEscapedDash,
    ScriptEscapedDashDash,
    ScriptDoubleEscapeStart,
    ScriptDoubleEscaped,
    ScriptDoubleEscapedDash,
    ScriptDoubleEscapedDashDash,
    ScriptDoubleEscapedLess,
    ScriptDoubleEscapeEnd,
    BeforeAttributeName,
    AttributeName,
    AfterAttributeName,
    BeforeAttributeValue,
    DoubleQuoted,
    SingleQuoted,
    Unquoted,
    AfterQuoted,
    SelfClosing,
    BogusComment,
    MarkupDeclarationOpen,
    CommentStart,
    CommentStartDash,
    Comment,
    CommentLess,
    CommentLessBang,
    CommentLessBangDash,
    CommentLessBangDashDash,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    Doctype,
    BeforeDoctypeName,
    DoctypeName,
    AfterDoctypeName,
    AfterPublicKeyword,
    BeforePublicId,
    PublicId,
    AfterPublicId,
    BetweenIds,
    AfterSystemKeyword,
    BeforeSystemId,
    SystemId,
    AfterSystemId,
    BogusDoctype,
    Cdata,
    CdataBracket,
    CdataEnd,
    InstructionOpen,
    InstructionTarget,
    AfterInstructionTarget,
    InstructionData,
    InstructionQuestion,
    Reference,
    NamedReference,
    AmbiguousAmpersand,
    NumericReference,
    HexStart,
    Hex,
    Decimal,
}

/// From this many attributes on, repeated ones are looked for in a table.
const MANY: usize = 16;
/// A page made of errors does not fill the memory with them.
const MAX_ERRORS: usize = 10_000;

pub(crate) struct Tokenizer {
    state: State,
    /// Where to go back to after a character reference.
    back: State,
    /// Which raw text it is in.
    base: State,
    tag: Tag,
    is_end: bool,
    attribute: Attribute,
    /// Whether `attribute` is open, and whether it has to be thrown away because its name is repeated.
    has_attribute: bool,
    repeated: bool,
    names: HashSet<String>,
    /// The name of the last start tag: the only end tag that closes raw text.
    last: String,
    comment: String,
    target: String,
    doctype: Doctype,
    quote: u8,
    temp: String,
    /// In a named reference: the entities that begin with what has been read, and the longest already whole.
    range: (usize, usize),
    found: Option<(usize, &'static str)>,
    code: u32,
    errors: Option<Errors>,
}

#[derive(Default)]
struct Errors {
    list: Vec<ParseError>,
    /// UTF-16 units before the piece being read.
    before: usize,
    /// The last place counted in this piece, in bytes and in units, so as not to count from the start each time.
    counted: (usize, usize),
    /// Where the reference or keyword being read started.
    mark: usize,
}

impl Errors {
    fn place(&mut self, text: &str, at: usize) -> usize {
        let at = at.min(text.len());
        let (bytes, chars) = self.counted;
        let now = if at >= bytes {
            chars + units(&text[bytes..at])
        } else {
            chars - units(&text[at..bytes])
        };
        self.counted = (at, now);
        self.before + now
    }
    fn add(&mut self, code: &'static str, offset: usize) {
        if self.list.len() < MAX_ERRORS {
            self.list.push(ParseError { code, offset });
        }
    }
}

fn units(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0C | b' ')
}

fn is_noncharacter(c: u32) -> bool {
    (0xFDD0..=0xFDEF).contains(&c) || c & 0xFFFE == 0xFFFE
}

impl Tokenizer {
    pub(crate) fn new(errors: bool) -> Self {
        Self {
            state: State::Data,
            back: State::Data,
            base: State::Data,
            tag: Tag::default(),
            is_end: false,
            attribute: Attribute {
                name: String::new(),
                value: String::new(),
            },
            has_attribute: false,
            repeated: false,
            names: HashSet::new(),
            last: String::new(),
            comment: String::new(),
            target: String::new(),
            doctype: Doctype::default(),
            quote: 0,
            temp: String::new(),
            range: (0, 0),
            found: None,
            code: 0,
            errors: errors.then(Errors::default),
        }
    }

    /// To start inside an element, or in the middle of a test.
    pub(crate) fn set(&mut self, state: State, last_start_tag: &str) {
        self.state = state;
        self.base = state;
        self.last = last_start_tag.into();
    }

    pub(crate) fn errors(&self) -> &[ParseError] {
        self.errors.as_ref().map_or(&[], |e| &e.list)
    }

    #[cold]
    fn error(&mut self, code: &'static str, text: &str, at: usize) {
        if let Some(e) = &mut self.errors {
            let offset = e.place(text, at);
            e.add(code, offset);
        }
    }
    #[cold]
    fn error_at_mark(&mut self, code: &'static str) {
        if let Some(e) = &mut self.errors {
            e.add(code, e.mark);
        }
    }
    fn mark(&mut self, text: &str, at: usize) {
        if let Some(e) = &mut self.errors {
            e.mark = e.place(text, at);
        }
    }

    fn in_attribute(&self) -> bool {
        matches!(
            self.back,
            State::DoubleQuoted | State::SingleQuoted | State::Unquoted
        )
    }

    /// Where what comes from a character reference goes.
    fn refer(&mut self, text: &str, to: &mut impl Sink) {
        if self.in_attribute() {
            self.attribute.value.push_str(text);
        } else if !text.is_empty() {
            to.text(text);
        }
    }
    fn refer_temp(&mut self, to: &mut impl Sink) {
        let temp = std::mem::take(&mut self.temp);
        self.refer(&temp, to);
        self.temp = temp;
    }

    fn new_tag(&mut self, end: bool) {
        self.is_end = end;
        self.tag.name.clear();
        self.tag.attributes.clear();
        self.tag.self_closing = false;
        self.has_attribute = false;
        self.names.clear();
        self.state = State::TagName;
    }

    fn new_attribute(&mut self) {
        self.close_attribute();
        self.has_attribute = true;
        self.repeated = false;
        self.state = State::AttributeName;
    }

    /// The name is complete: is it new?
    fn check_name(&mut self, text: &str, at: usize) {
        let (name, others) = (&self.attribute.name, &self.tag.attributes);
        self.repeated = if others.len() < MANY {
            others.iter().any(|a| a.name == *name)
        } else {
            if self.names.is_empty() {
                self.names.extend(others.iter().map(|a| a.name.clone()));
            }
            !self.names.insert(name.clone())
        };
        if self.repeated {
            self.error("duplicate-attribute", text, at);
        }
    }

    fn close_attribute(&mut self) {
        if std::mem::take(&mut self.has_attribute) && !self.repeated {
            let name = std::mem::take(&mut self.attribute.name);
            let value = std::mem::take(&mut self.attribute.value);
            self.tag.attributes.push(Attribute { name, value });
        } else {
            self.attribute.name.clear();
            self.attribute.value.clear();
        }
    }

    /// Whether to stop.
    fn emit_tag(&mut self, to: &mut impl Sink, text: &str, at: usize) -> bool {
        self.close_attribute();
        self.state = State::Data;
        let next = if self.is_end {
            if !self.tag.attributes.is_empty() {
                self.error("end-tag-with-attributes", text, at);
            }
            if self.tag.self_closing {
                self.error("end-tag-with-trailing-solidus", text, at);
            }
            to.end(&mut self.tag)
        } else {
            to.start(&mut self.tag)
        };
        self.state = match next {
            Next::Go | Next::Stop => State::Data,
            Next::Rcdata => State::Rcdata,
            Next::Rawtext => State::Rawtext,
            Next::Script => State::Script,
            Next::Plaintext => State::Plaintext,
        };
        self.base = self.state;
        if !matches!(next, Next::Go | Next::Stop) {
            self.last.clone_from(&self.tag.name);
        }
        next == Next::Stop
    }

    fn emit_comment(&mut self, to: &mut impl Sink) {
        self.state = State::Data;
        to.comment(std::mem::take(&mut self.comment));
    }

    fn emit_instruction(&mut self, to: &mut impl Sink) {
        self.state = State::Data;
        to.instruction(
            std::mem::take(&mut self.target),
            std::mem::take(&mut self.comment),
        );
    }

    fn emit_doctype(&mut self, to: &mut impl Sink) {
        self.state = State::Data;
        to.doctype(std::mem::take(&mut self.doctype));
    }

    /// What was read as an instruction is a comment.
    fn turn_to_comment(&mut self) {
        self.comment = std::mem::take(&mut self.temp);
        self.state = State::BogusComment;
    }
}

impl Tokenizer {
    /// Reads `text` until its end, or until a tag asks to stop. Returns how many bytes it has read.
    pub(crate) fn feed(&mut self, text: &str, to: &mut impl Sink) -> usize {
        let read = self.read(text, to);
        if let Some(e) = &mut self.errors {
            e.input(&text[..read]);
        }
        read
    }

    fn read(&mut self, text: &str, to: &mut impl Sink) -> usize {
        use State::*;
        let b = text.as_bytes();
        let mut i = 0;
        // Everything looked for is ASCII, so every cut falls between characters.
        while let Some(&c) = b.get(i) {
            let rest = &b[i..];
            // Each branch either reads `c` and gets to the end, or changes the state and leaves it for the next turn.
            match self.state {
                Data => {
                    let n = memchr3(b'<', b'&', 0, rest).unwrap_or(rest.len());
                    if n > 0 {
                        to.text(&text[i..i + n]);
                        i += n;
                        continue;
                    }
                    match c {
                        b'<' => {
                            self.mark(text, i);
                            self.state = TagOpen;
                        }
                        b'&' => self.start_reference(text, i),
                        _ => {
                            self.error("unexpected-null-character", text, i);
                            to.null();
                        }
                    }
                }
                Rcdata => {
                    let n = memchr3(b'<', b'&', 0, rest).unwrap_or(rest.len());
                    if n > 0 {
                        to.text(&text[i..i + n]);
                        i += n;
                        continue;
                    }
                    match c {
                        b'<' => self.state = RawLess,
                        b'&' => self.start_reference(text, i),
                        _ => self.null_in_text(text, i, to),
                    }
                }
                Rawtext | Script => {
                    let n = memchr2(b'<', 0, rest).unwrap_or(rest.len());
                    if n > 0 {
                        to.text(&text[i..i + n]);
                        i += n;
                        continue;
                    }
                    if c == b'<' {
                        self.state = RawLess;
                    } else {
                        self.null_in_text(text, i, to);
                    }
                }
                Plaintext => {
                    let n = memchr(0, rest).unwrap_or(rest.len());
                    if n > 0 {
                        to.text(&text[i..i + n]);
                        i += n;
                        continue;
                    }
                    self.null_in_text(text, i, to);
                }
                TagOpen => match c {
                    b'!' => {
                        self.temp.clear();
                        self.mark(text, i + 1);
                        self.state = MarkupDeclarationOpen;
                    }
                    b'/' => self.state = EndTagOpen,
                    b'a'..=b'z' | b'A'..=b'Z' => {
                        self.new_tag(false);
                        continue;
                    }
                    b'?' => {
                        self.temp.clear();
                        self.temp.push('?');
                        self.state = InstructionOpen;
                    }
                    _ => {
                        self.error("invalid-first-character-of-tag-name", text, i);
                        to.text("<");
                        self.state = Data;
                        continue;
                    }
                },
                EndTagOpen => match c {
                    b'a'..=b'z' | b'A'..=b'Z' => {
                        self.new_tag(true);
                        continue;
                    }
                    b'>' => {
                        self.error("missing-end-tag-name", text, i);
                        self.state = Data;
                    }
                    _ => {
                        self.error("invalid-first-character-of-tag-name", text, i);
                        self.comment.clear();
                        self.state = BogusComment;
                        continue;
                    }
                },
                TagName => {
                    let n = rest
                        .iter()
                        .position(|b| is_space(*b) || matches!(b, b'/' | b'>' | 0))
                        .unwrap_or(rest.len());
                    let from = self.tag.name.len();
                    self.tag.name.push_str(&text[i..i + n]);
                    self.tag.name[from..].make_ascii_lowercase();
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'/') => self.state = SelfClosing,
                        Some(b'>') => {
                            if self.emit_tag(to, text, i) {
                                return i + 1;
                            }
                        }
                        Some(0) => {
                            self.error("unexpected-null-character", text, i);
                            self.tag.name.push('\u{FFFD}');
                        }
                        Some(_) => self.state = BeforeAttributeName,
                    }
                }
                RawLess => match c {
                    b'/' => {
                        self.temp.clear();
                        self.state = RawEndTagOpen;
                    }
                    b'!' if self.base == Script => {
                        to.text("<!");
                        self.state = ScriptEscapeStart;
                    }
                    b'a'..=b'z' | b'A'..=b'Z' if self.base == ScriptEscaped => {
                        self.temp.clear();
                        to.text("<");
                        self.state = ScriptDoubleEscapeStart;
                        continue;
                    }
                    _ => {
                        to.text("<");
                        self.state = self.base;
                        continue;
                    }
                },
                RawEndTagOpen => {
                    if c.is_ascii_alphabetic() {
                        self.state = RawEndTagName;
                    } else {
                        to.text("</");
                        self.state = self.base;
                    }
                    continue;
                }
                RawEndTagName => {
                    if c.is_ascii_alphabetic() {
                        let n = rest
                            .iter()
                            .position(|b| !b.is_ascii_alphabetic())
                            .unwrap_or(rest.len());
                        self.temp.push_str(&text[i..i + n]);
                        i += n;
                        continue;
                    }
                    if (is_space(c) || matches!(c, b'/' | b'>'))
                        && self.temp.eq_ignore_ascii_case(&self.last)
                    {
                        self.new_tag(true);
                        self.tag.name.push_str(&self.last);
                    } else {
                        to.text("</");
                        to.text(&self.temp);
                        self.state = self.base;
                    }
                    continue;
                }
                ScriptEscapeStart | ScriptEscapeStartDash => {
                    if c != b'-' {
                        self.state = Script;
                        continue;
                    }
                    to.text("-");
                    self.state = if self.state == ScriptEscapeStart {
                        ScriptEscapeStartDash
                    } else {
                        ScriptEscapedDashDash
                    };
                }
                ScriptEscaped | ScriptEscapedDash | ScriptEscapedDashDash => {
                    self.base = ScriptEscaped;
                    let n = memchr3(b'<', b'-', 0, rest).unwrap_or(rest.len());
                    if c == b'>' && self.state == ScriptEscapedDashDash {
                        to.text(">");
                        self.state = Script;
                        self.base = Script;
                    } else if n > 0 {
                        to.text(&text[i..i + n]);
                        self.state = ScriptEscaped;
                        i += n;
                        continue;
                    } else if c == b'<' {
                        self.state = RawLess;
                    } else if c == b'-' {
                        to.text("-");
                        self.state = if self.state == ScriptEscaped {
                            ScriptEscapedDash
                        } else {
                            ScriptEscapedDashDash
                        };
                    } else {
                        self.null_in_text(text, i, to);
                        self.state = ScriptEscaped;
                    }
                }
                ScriptDoubleEscapeStart | ScriptDoubleEscapeEnd => {
                    let start = self.state == ScriptDoubleEscapeStart;
                    let (yes, no) = if start {
                        (ScriptDoubleEscaped, ScriptEscaped)
                    } else {
                        (ScriptEscaped, ScriptDoubleEscaped)
                    };
                    if is_space(c) || matches!(c, b'/' | b'>') {
                        let is_script = self.temp.eq_ignore_ascii_case("script");
                        self.state = if is_script { yes } else { no };
                        to.text(&text[i..=i]);
                    } else if c.is_ascii_alphabetic() {
                        // Longer than `script`, it is all the same.
                        if self.temp.len() <= 6 {
                            self.temp.push(c as char);
                        }
                        to.text(&text[i..=i]);
                    } else {
                        self.state = no;
                        continue;
                    }
                }
                ScriptDoubleEscaped | ScriptDoubleEscapedDash | ScriptDoubleEscapedDashDash => {
                    let n = memchr3(b'<', b'-', 0, rest).unwrap_or(rest.len());
                    if c == b'>' && self.state == ScriptDoubleEscapedDashDash {
                        to.text(">");
                        self.state = Script;
                        self.base = Script;
                    } else if n > 0 {
                        to.text(&text[i..i + n]);
                        self.state = ScriptDoubleEscaped;
                        i += n;
                        continue;
                    } else if c == b'<' {
                        to.text("<");
                        self.state = ScriptDoubleEscapedLess;
                    } else if c == b'-' {
                        to.text("-");
                        self.state = if self.state == ScriptDoubleEscaped {
                            ScriptDoubleEscapedDash
                        } else {
                            ScriptDoubleEscapedDashDash
                        };
                    } else {
                        self.null_in_text(text, i, to);
                        self.state = ScriptDoubleEscaped;
                    }
                }
                ScriptDoubleEscapedLess => {
                    if c != b'/' {
                        self.state = ScriptDoubleEscaped;
                        continue;
                    }
                    self.temp.clear();
                    to.text("/");
                    self.state = ScriptDoubleEscapeEnd;
                }
                BeforeAttributeName => match c {
                    _ if is_space(c) => {}
                    b'/' | b'>' => {
                        self.state = AfterAttributeName;
                        continue;
                    }
                    b'=' => {
                        self.error("unexpected-equals-sign-before-attribute-name", text, i);
                        self.new_attribute();
                        self.attribute.name.push('=');
                    }
                    _ => {
                        self.new_attribute();
                        continue;
                    }
                },
                AttributeName => {
                    let n = rest
                        .iter()
                        .position(|b| {
                            is_space(*b)
                                || matches!(b, b'/' | b'>' | b'=' | 0 | b'"' | b'\'' | b'<')
                        })
                        .unwrap_or(rest.len());
                    let from = self.attribute.name.len();
                    self.attribute.name.push_str(&text[i..i + n]);
                    self.attribute.name[from..].make_ascii_lowercase();
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'=') => {
                            self.check_name(text, i);
                            self.state = BeforeAttributeValue;
                        }
                        Some(0) => {
                            self.error("unexpected-null-character", text, i);
                            self.attribute.name.push('\u{FFFD}');
                        }
                        Some(c @ (b'"' | b'\'' | b'<')) => {
                            self.error("unexpected-character-in-attribute-name", text, i);
                            self.attribute.name.push(*c as char);
                        }
                        Some(_) => {
                            self.check_name(text, i);
                            self.state = AfterAttributeName;
                            continue;
                        }
                    }
                }
                AfterAttributeName => match c {
                    _ if is_space(c) => {}
                    b'/' => self.state = SelfClosing,
                    b'=' => self.state = BeforeAttributeValue,
                    b'>' => {
                        if self.emit_tag(to, text, i) {
                            return i + 1;
                        }
                    }
                    _ => {
                        self.new_attribute();
                        continue;
                    }
                },
                BeforeAttributeValue => match c {
                    _ if is_space(c) => {}
                    b'"' => self.state = DoubleQuoted,
                    b'\'' => self.state = SingleQuoted,
                    b'>' => {
                        self.error("missing-attribute-value", text, i);
                        if self.emit_tag(to, text, i) {
                            return i + 1;
                        }
                    }
                    _ => {
                        self.state = Unquoted;
                        continue;
                    }
                },
                DoubleQuoted | SingleQuoted => {
                    let quote = if self.state == DoubleQuoted {
                        b'"'
                    } else {
                        b'\''
                    };
                    let n = memchr3(quote, b'&', 0, rest).unwrap_or(rest.len());
                    self.attribute.value.push_str(&text[i..i + n]);
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'&') => self.start_reference(text, i),
                        Some(0) => {
                            self.error("unexpected-null-character", text, i);
                            self.attribute.value.push('\u{FFFD}');
                        }
                        Some(_) => self.state = AfterQuoted,
                    }
                }
                Unquoted => {
                    let n = rest
                        .iter()
                        .position(|b| {
                            is_space(*b)
                                || matches!(b, b'>' | b'&' | 0 | b'"' | b'\'' | b'<' | b'=' | b'`')
                        })
                        .unwrap_or(rest.len());
                    self.attribute.value.push_str(&text[i..i + n]);
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'&') => self.start_reference(text, i),
                        Some(b'>') => {
                            if self.emit_tag(to, text, i) {
                                return i + 1;
                            }
                        }
                        Some(0) => {
                            self.error("unexpected-null-character", text, i);
                            self.attribute.value.push('\u{FFFD}');
                        }
                        Some(c) if is_space(*c) => self.state = BeforeAttributeName,
                        Some(c) => {
                            let code = "unexpected-character-in-unquoted-attribute-value";
                            self.error(code, text, i);
                            self.attribute.value.push(*c as char);
                        }
                    }
                }
                AfterQuoted => match c {
                    _ if is_space(c) => self.state = BeforeAttributeName,
                    b'/' => self.state = SelfClosing,
                    b'>' => {
                        if self.emit_tag(to, text, i) {
                            return i + 1;
                        }
                    }
                    _ => {
                        self.error("missing-whitespace-between-attributes", text, i);
                        self.state = BeforeAttributeName;
                        continue;
                    }
                },
                SelfClosing => {
                    if c != b'>' {
                        self.error("unexpected-solidus-in-tag", text, i);
                        self.state = BeforeAttributeName;
                        continue;
                    }
                    self.tag.self_closing = true;
                    if self.emit_tag(to, text, i) {
                        return i + 1;
                    }
                }
                BogusComment => {
                    let n = memchr2(b'>', 0, rest).unwrap_or(rest.len());
                    self.comment.push_str(&text[i..i + n]);
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(0) => self.null_in_comment(text, i),
                        Some(_) => self.emit_comment(to),
                    }
                }
                MarkupDeclarationOpen => {
                    if c.is_ascii() {
                        self.temp.push(c as char);
                        let is_start = |of: &str| {
                            of.get(..self.temp.len())
                                .is_some_and(|s| s.eq_ignore_ascii_case(&self.temp))
                        };
                        if self.temp == "--" {
                            self.comment.clear();
                            self.state = CommentStart;
                        } else if self.temp.eq_ignore_ascii_case("doctype") {
                            self.state = Doctype;
                        } else if self.temp == "[CDATA[" {
                            if to.foreign() {
                                self.state = Cdata;
                            } else {
                                self.error("cdata-in-html-content", text, i);
                                self.turn_to_comment();
                            }
                        } else if !(is_start("--")
                            || is_start("doctype")
                            || "[CDATA[".starts_with(&self.temp))
                        {
                            self.temp.pop();
                            self.error_at_mark("incorrectly-opened-comment");
                            self.turn_to_comment();
                            continue;
                        }
                    } else {
                        self.error_at_mark("incorrectly-opened-comment");
                        self.turn_to_comment();
                        continue;
                    }
                }
                CommentStart | CommentStartDash => match c {
                    b'-' if self.state == CommentStart => self.state = CommentStartDash,
                    b'-' => self.state = CommentEnd,
                    b'>' => {
                        self.error("abrupt-closing-of-empty-comment", text, i);
                        self.emit_comment(to);
                    }
                    _ => {
                        if self.state == CommentStartDash {
                            self.comment.push('-');
                        }
                        self.state = Comment;
                        continue;
                    }
                },
                Comment => {
                    let n = memchr3(b'<', b'-', 0, rest).unwrap_or(rest.len());
                    self.comment.push_str(&text[i..i + n]);
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'<') => {
                            self.comment.push('<');
                            self.state = CommentLess;
                        }
                        Some(b'-') => self.state = CommentEndDash,
                        Some(_) => self.null_in_comment(text, i),
                    }
                }
                CommentLess => match c {
                    b'!' => {
                        self.comment.push('!');
                        self.state = CommentLessBang;
                    }
                    b'<' => self.comment.push('<'),
                    _ => {
                        self.state = Comment;
                        continue;
                    }
                },
                CommentLessBang => {
                    if c != b'-' {
                        self.state = Comment;
                        continue;
                    }
                    self.state = CommentLessBangDash;
                }
                CommentLessBangDash => {
                    if c != b'-' {
                        self.state = CommentEndDash;
                        continue;
                    }
                    self.state = CommentLessBangDashDash;
                }
                CommentLessBangDashDash => {
                    if c != b'>' {
                        self.error("nested-comment", text, i);
                    }
                    self.state = CommentEnd;
                    continue;
                }
                CommentEndDash => {
                    if c != b'-' {
                        self.comment.push('-');
                        self.state = Comment;
                        continue;
                    }
                    self.state = CommentEnd;
                }
                CommentEnd => match c {
                    b'>' => self.emit_comment(to),
                    b'!' => self.state = CommentEndBang,
                    b'-' => self.comment.push('-'),
                    _ => {
                        self.comment.push_str("--");
                        self.state = Comment;
                        continue;
                    }
                },
                CommentEndBang => match c {
                    b'>' => {
                        self.error("incorrectly-closed-comment", text, i);
                        self.emit_comment(to);
                    }
                    b'-' => {
                        self.comment.push_str("--!");
                        self.state = CommentEndDash;
                    }
                    _ => {
                        self.comment.push_str("--!");
                        self.state = Comment;
                        continue;
                    }
                },
                Doctype => {
                    self.doctype = Default::default();
                    self.state = BeforeDoctypeName;
                    if !is_space(c) {
                        if c != b'>' {
                            self.error("missing-whitespace-before-doctype-name", text, i);
                        }
                        continue;
                    }
                }
                BeforeDoctypeName => match c {
                    _ if is_space(c) => {}
                    b'>' => {
                        self.error("missing-doctype-name", text, i);
                        self.doctype.force_quirks = true;
                        self.emit_doctype(to);
                    }
                    _ => {
                        self.doctype.name = Some(String::new());
                        self.state = DoctypeName;
                        continue;
                    }
                },
                DoctypeName => {
                    let n = rest
                        .iter()
                        .position(|b| is_space(*b) || matches!(b, b'>' | 0))
                        .unwrap_or(rest.len());
                    let name = self.doctype.name.get_or_insert_default();
                    let from = name.len();
                    name.push_str(&text[i..i + n]);
                    name[from..].make_ascii_lowercase();
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'>') => self.emit_doctype(to),
                        Some(0) => {
                            name.push('\u{FFFD}');
                            self.error("unexpected-null-character", text, i);
                        }
                        Some(_) => {
                            self.temp.clear();
                            self.state = AfterDoctypeName;
                        }
                    }
                }
                AfterDoctypeName => {
                    if self.temp.is_empty() {
                        if is_space(c) {
                            i += 1;
                            continue;
                        }
                        if c == b'>' {
                            self.emit_doctype(to);
                            i += 1;
                            continue;
                        }
                        self.mark(text, i);
                    }
                    if c.is_ascii() {
                        self.temp.push(c.to_ascii_lowercase() as char);
                    }
                    if self.temp == "public" {
                        self.state = AfterPublicKeyword;
                    } else if self.temp == "system" {
                        self.state = AfterSystemKeyword;
                    } else if !c.is_ascii()
                        || !("public".starts_with(&self.temp) || "system".starts_with(&self.temp))
                    {
                        self.error_at_mark("invalid-character-sequence-after-doctype-name");
                        self.doctype.force_quirks = true;
                        self.state = BogusDoctype;
                        continue;
                    }
                }
                AfterPublicKeyword | BeforePublicId => match c {
                    _ if is_space(c) => self.state = BeforePublicId,
                    b'"' | b'\'' => {
                        if self.state == AfterPublicKeyword {
                            let code = "missing-whitespace-after-doctype-public-keyword";
                            self.error(code, text, i);
                        }
                        self.quote = c;
                        self.doctype.public = Some(String::new());
                        self.state = PublicId;
                    }
                    b'>' => {
                        self.bad_doctype("missing-doctype-public-identifier", text, i);
                        self.emit_doctype(to);
                    }
                    _ => {
                        self.bad_doctype("missing-quote-before-doctype-public-identifier", text, i);
                        self.state = BogusDoctype;
                        continue;
                    }
                },
                PublicId | SystemId => {
                    let public = self.state == PublicId;
                    let n = memchr3(self.quote, b'>', 0, rest).unwrap_or(rest.len());
                    let id = if public {
                        &mut self.doctype.public
                    } else {
                        &mut self.doctype.system
                    };
                    let id = id.get_or_insert_default();
                    id.push_str(&text[i..i + n]);
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(0) => {
                            id.push('\u{FFFD}');
                            self.error("unexpected-null-character", text, i);
                        }
                        Some(b'>') => {
                            let code = if public {
                                "abrupt-doctype-public-identifier"
                            } else {
                                "abrupt-doctype-system-identifier"
                            };
                            self.bad_doctype(code, text, i);
                            self.emit_doctype(to);
                        }
                        Some(_) if public => self.state = AfterPublicId,
                        Some(_) => self.state = AfterSystemId,
                    }
                }
                AfterPublicId | BetweenIds | AfterSystemKeyword | BeforeSystemId => match c {
                    _ if is_space(c) => {
                        self.state = match self.state {
                            AfterPublicId => BetweenIds,
                            AfterSystemKeyword => BeforeSystemId,
                            other => other,
                        }
                    }
                    b'"' | b'\'' => {
                        if self.state == AfterPublicId {
                            let code =
                                "missing-whitespace-between-doctype-public-and-system-identifiers";
                            self.error(code, text, i);
                        } else if self.state == AfterSystemKeyword {
                            let code = "missing-whitespace-after-doctype-system-keyword";
                            self.error(code, text, i);
                        }
                        self.quote = c;
                        self.doctype.system = Some(String::new());
                        self.state = SystemId;
                    }
                    b'>' => {
                        if matches!(self.state, AfterSystemKeyword | BeforeSystemId) {
                            self.bad_doctype("missing-doctype-system-identifier", text, i);
                        }
                        self.emit_doctype(to);
                    }
                    _ => {
                        self.bad_doctype("missing-quote-before-doctype-system-identifier", text, i);
                        self.state = BogusDoctype;
                        continue;
                    }
                },
                AfterSystemId => match c {
                    _ if is_space(c) => {}
                    b'>' => self.emit_doctype(to),
                    _ => {
                        let code = "unexpected-character-after-doctype-system-identifier";
                        self.error(code, text, i);
                        self.state = BogusDoctype;
                        continue;
                    }
                },
                BogusDoctype => {
                    i += memchr2(b'>', 0, rest).unwrap_or(rest.len());
                    match b.get(i) {
                        None => break,
                        Some(0) => self.error("unexpected-null-character", text, i),
                        Some(_) => self.emit_doctype(to),
                    }
                }
                Cdata => {
                    let n = memchr2(b']', 0, rest).unwrap_or(rest.len());
                    if n > 0 {
                        to.text(&text[i..i + n]);
                        i += n;
                        continue;
                    }
                    if c == b']' {
                        self.state = CdataBracket;
                    } else {
                        // It is only an error for whoever receives it.
                        to.null();
                    }
                }
                CdataBracket => {
                    if c != b']' {
                        to.text("]");
                        self.state = Cdata;
                        continue;
                    }
                    self.state = CdataEnd;
                }
                CdataEnd => match c {
                    b']' => to.text("]"),
                    b'>' => self.state = Data,
                    _ => {
                        to.text("]]");
                        self.state = Cdata;
                        continue;
                    }
                },
                InstructionOpen => {
                    if c.is_ascii_alphabetic() || c == b'_' {
                        self.state = InstructionTarget;
                    } else {
                        let code = "invalid-first-character-of-processing-instruction-target";
                        self.error(code, text, i);
                        self.turn_to_comment();
                    }
                    continue;
                }
                InstructionTarget => {
                    if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_') {
                        self.temp.push(c as char);
                    } else if is_space(c) || matches!(c, b'?' | b'>') {
                        let target = &self.temp[1..];
                        if target.eq_ignore_ascii_case("xml")
                            || target.eq_ignore_ascii_case("xml-stylesheet")
                        {
                            self.error("disallowed-processing-instruction-target", text, i);
                            self.turn_to_comment();
                        } else {
                            self.target = target.into();
                            self.comment.clear();
                            self.state = AfterInstructionTarget;
                        }
                        continue;
                    } else {
                        self.error("invalid-processing-instruction-target", text, i);
                        self.turn_to_comment();
                        continue;
                    }
                }
                AfterInstructionTarget => {
                    if !is_space(c) {
                        self.state = InstructionData;
                        continue;
                    }
                }
                InstructionData => {
                    let n = memchr2(b'?', b'>', rest).unwrap_or(rest.len());
                    self.comment.push_str(&text[i..i + n]);
                    i += n;
                    match b.get(i) {
                        None => break,
                        Some(b'?') => self.state = InstructionQuestion,
                        Some(_) => self.emit_instruction(to),
                    }
                }
                InstructionQuestion => {
                    if c != b'>' {
                        self.comment.push('?');
                        self.state = InstructionData;
                        continue;
                    }
                    self.emit_instruction(to);
                }
                Reference => {
                    if c == b'#' {
                        self.temp.push('#');
                        self.code = 0;
                        self.state = NumericReference;
                    } else if c.is_ascii_alphanumeric() {
                        self.range = (0, ENTITIES.len());
                        self.found = None;
                        self.state = NamedReference;
                        continue;
                    } else {
                        self.refer_temp(to);
                        self.state = self.back;
                        continue;
                    }
                }
                NamedReference => {
                    if !self.narrow(c) {
                        self.end_named(Some(c), text, i, to);
                        continue;
                    }
                }
                AmbiguousAmpersand => {
                    if c.is_ascii_alphanumeric() {
                        self.refer(&text[i..=i], to);
                    } else {
                        if c == b';' {
                            self.error("unknown-named-character-reference", text, i);
                        }
                        self.state = self.back;
                        continue;
                    }
                }
                NumericReference => {
                    if matches!(c, b'x' | b'X') {
                        self.temp.push(c as char);
                        self.state = HexStart;
                    } else if c.is_ascii_digit() {
                        self.state = Decimal;
                        continue;
                    } else {
                        self.no_digits(text, i, to);
                        continue;
                    }
                }
                HexStart => {
                    if c.is_ascii_hexdigit() {
                        self.state = Hex;
                    } else {
                        self.no_digits(text, i, to);
                    }
                    continue;
                }
                Hex | Decimal => {
                    let radix = if self.state == Hex { 16 } else { 10 };
                    if let Some(d) = (c as char).to_digit(radix) {
                        self.code = self.code.saturating_mul(radix).saturating_add(d);
                    } else {
                        if c != b';' {
                            let code = "missing-semicolon-after-character-reference";
                            self.error(code, text, i);
                        }
                        let whole = c == b';';
                        self.end_numeric(text, i + usize::from(whole), to);
                        if !whole {
                            continue;
                        }
                    }
                }
            }
            i += 1;
        }
        b.len()
    }

    fn null_in_text(&mut self, text: &str, at: usize, to: &mut impl Sink) {
        self.error("unexpected-null-character", text, at);
        to.text("\u{FFFD}");
    }
    fn null_in_comment(&mut self, text: &str, at: usize) {
        self.error("unexpected-null-character", text, at);
        self.comment.push('\u{FFFD}');
    }
    fn bad_doctype(&mut self, code: &'static str, text: &str, at: usize) {
        self.error(code, text, at);
        self.doctype.force_quirks = true;
    }

    fn start_reference(&mut self, text: &str, at: usize) {
        self.mark(text, at);
        self.back = self.state;
        self.temp.clear();
        self.temp.push('&');
        self.state = State::Reference;
    }

    /// Whether some entity goes on with `c`.
    fn narrow(&mut self, c: u8) -> bool {
        let at = self.temp.len() - 1;
        let (from, to) = self.range;
        let list = &ENTITIES[from..to];
        let byte = |e: &(&str, &str)| e.0.as_bytes().get(at).copied();
        let start = list.partition_point(|e| byte(e) < Some(c));
        let end = list.partition_point(|e| byte(e) <= Some(c));
        if start == end {
            return false;
        }
        self.range = (from + start, from + end);
        self.temp.push(c as char);
        let (name, value) = ENTITIES[from + start];
        if name.len() == at + 1 {
            self.found = Some((name.len(), value));
        }
        true
    }

    fn end_named(&mut self, next: Option<u8>, text: &str, at: usize, to: &mut impl Sink) {
        self.state = self.back;
        let Some((len, value)) = self.found.take() else {
            self.refer_temp(to);
            self.state = State::AmbiguousAmpersand;
            return;
        };
        // What was read past the name is only letters and digits: text, wherever it was.
        let whole = self.temp.as_bytes()[len] == b';';
        let after = self.temp.as_bytes().get(len + 1).copied().or(next);
        if !whole
            && self.in_attribute()
            && after.is_some_and(|c| c == b'=' || c.is_ascii_alphanumeric())
        {
            self.refer_temp(to);
            return;
        }
        if !whole && let Some(e) = &mut self.errors {
            let offset = e.place(text, at) - (self.temp.len() - 1 - len);
            e.add("missing-semicolon-after-character-reference", offset);
        }
        let rest = self.temp.split_off(len + 1);
        self.refer(value, to);
        self.refer(&rest, to);
    }

    fn no_digits(&mut self, text: &str, at: usize, to: &mut impl Sink) {
        self.error("absence-of-digits-in-numeric-character-reference", text, at);
        self.refer_temp(to);
        self.state = self.back;
    }

    fn end_numeric(&mut self, text: &str, at: usize, to: &mut impl Sink) {
        /// What windows-1252 has from 0x80 to 0x9F: many pages wrote it so.
        const WINDOWS: [u16; 32] = [
            0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160,
            0x2039, 0x152, 0x8D, 0x17D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
            0x2014, 0x2DC, 0x2122, 0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178,
        ];
        let n = self.code;
        let mut c = char::from_u32(n).unwrap_or('\u{FFFD}');
        let wrong = match n {
            0 => {
                c = '\u{FFFD}';
                "null-character-reference"
            }
            0x11_0000.. => "character-reference-outside-unicode-range",
            0xD800..=0xDFFF => "surrogate-character-reference",
            _ if is_noncharacter(n) => "noncharacter-character-reference",
            0x80..=0x9F => {
                let real = WINDOWS[n as usize - 0x80];
                c = char::from_u32(real.into()).unwrap_or(c);
                "control-character-reference"
            }
            0x0D | 0x7F | 1..=8 | 0x0B | 0x0E..=0x1F => "control-character-reference",
            _ => "",
        };
        if !wrong.is_empty() {
            self.error(wrong, text, at);
        }
        self.refer(c.encode_utf8(&mut [0; 4]), to);
        self.state = self.back;
    }

    /// There is no more text.
    pub(crate) fn finish(&mut self, to: &mut impl Sink) {
        use State::*;
        // First the character reference, which may be inside something else.
        match self.state {
            Reference => {
                self.refer_temp(to);
                self.state = self.back;
            }
            NamedReference => {
                self.end_named(None, "", 0, to);
                if self.state == AmbiguousAmpersand {
                    self.state = self.back;
                }
            }
            AmbiguousAmpersand => self.state = self.back,
            NumericReference | HexStart => self.no_digits("", 0, to),
            Hex | Decimal => {
                self.error("missing-semicolon-after-character-reference", "", 0);
                self.end_numeric("", 0, to);
            }
            _ => {}
        }
        match self.state {
            Data | Rcdata | Rawtext | Script | Plaintext => {}
            TagOpen => {
                self.error("eof-before-tag-name", "", 0);
                to.text("<");
            }
            EndTagOpen => {
                self.error("eof-before-tag-name", "", 0);
                to.text("</");
            }
            RawLess => to.text("<"),
            RawEndTagOpen => to.text("</"),
            RawEndTagName => {
                to.text("</");
                to.text(&self.temp);
            }
            TagName | BeforeAttributeName | AttributeName | AfterAttributeName
            | BeforeAttributeValue | DoubleQuoted | SingleQuoted | Unquoted | AfterQuoted
            | SelfClosing => {
                if self.state == AttributeName {
                    self.check_name("", 0);
                }
                self.error("eof-in-tag", "", 0);
            }
            ScriptEscapeStart
            | ScriptEscapeStartDash
            | ScriptEscaped
            | ScriptEscapedDash
            | ScriptEscapedDashDash
            | ScriptDoubleEscapeStart
            | ScriptDoubleEscaped
            | ScriptDoubleEscapedDash
            | ScriptDoubleEscapedDashDash
            | ScriptDoubleEscapedLess
            | ScriptDoubleEscapeEnd => {}
            BogusComment => self.emit_comment(to),
            MarkupDeclarationOpen => {
                self.error_at_mark("incorrectly-opened-comment");
                self.turn_to_comment();
                self.emit_comment(to);
            }
            CommentStart
            | CommentStartDash
            | Comment
            | CommentLess
            | CommentLessBang
            | CommentLessBangDash
            | CommentLessBangDashDash
            | CommentEndDash
            | CommentEnd
            | CommentEndBang => {
                self.error("eof-in-comment", "", 0);
                self.emit_comment(to);
            }
            Doctype => {
                self.doctype = Default::default();
                self.bad_doctype("eof-in-doctype", "", 0);
                self.emit_doctype(to);
            }
            AfterDoctypeName if !self.temp.is_empty() => {
                self.error_at_mark("invalid-character-sequence-after-doctype-name");
                self.doctype.force_quirks = true;
                self.emit_doctype(to);
            }
            BeforeDoctypeName | DoctypeName | AfterDoctypeName | AfterPublicKeyword
            | BeforePublicId | PublicId | AfterPublicId | BetweenIds | AfterSystemKeyword
            | BeforeSystemId | SystemId | AfterSystemId => {
                self.bad_doctype("eof-in-doctype", "", 0);
                self.emit_doctype(to);
            }
            BogusDoctype => self.emit_doctype(to),
            Cdata => self.error("eof-in-cdata", "", 0),
            CdataBracket => {
                to.text("]");
                self.error("eof-in-cdata", "", 0);
            }
            CdataEnd => {
                to.text("]]");
                self.error("eof-in-cdata", "", 0);
            }
            InstructionOpen
            | InstructionTarget
            | AfterInstructionTarget
            | InstructionData
            | InstructionQuestion => {
                self.error("eof-in-processing-instruction", "", 0);
            }
            // Resolved above.
            Reference | NamedReference | AmbiguousAmpersand | NumericReference | HexStart | Hex
            | Decimal => {}
        }
        if matches!(
            self.state,
            ScriptEscaped
                | ScriptEscapedDash
                | ScriptEscapedDashDash
                | ScriptDoubleEscaped
                | ScriptDoubleEscapedDash
                | ScriptDoubleEscapedDashDash
                | ScriptDoubleEscapedLess
                | ScriptDoubleEscapeStart
                | ScriptDoubleEscapeEnd
        ) || matches!(self.state, RawLess | RawEndTagOpen | RawEndTagName)
            && self.base == ScriptEscaped
        {
            self.error("eof-in-script-html-comment-like-text", "", 0);
        }
        self.state = Data;
        to.eof();
    }
}

impl Errors {
    /// Control characters and those that are not characters, wherever they are, once the piece has been read.
    fn input(&mut self, text: &str) {
        let mut chars = 0;
        for c in text.chars() {
            let n = u32::from(c);
            if is_noncharacter(n) {
                self.add("noncharacter-in-input-stream", self.before + chars);
            } else if c.is_control() && !matches!(c, '\0' | '\t' | '\n' | '\x0C') {
                self.add("control-character-in-input-stream", self.before + chars);
            }
            chars += c.len_utf16();
        }
        self.before += chars;
        self.counted = (0, 0);
    }
}

#[cfg(test)]
mod tests;
