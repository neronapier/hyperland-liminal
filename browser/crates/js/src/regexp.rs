//! Regular expressions: our own parser and a matcher that goes back when it fails, with limits of steps and
//! memory. It knows nothing of objects.
use crate::heap::FxSet;
use crate::text::Text;
use crate::unicode::{
    self, Ranges, contains, fold, invert, is_id_continue, is_id_start, normalize,
};
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

pub const HAS_INDICES: u8 = 1;
pub const GLOBAL: u8 = 2;
pub const IGNORE_CASE: u8 = 4;
pub const MULTILINE: u8 = 8;
pub const DOT_ALL: u8 = 16;
pub const UNICODE: u8 = 32;
pub const SETS: u8 = 64;
pub const STICKY: u8 = 128;

/// In the order in which `flags` gives them.
pub const FLAGS: [(u8, u8); 8] = [
    (b'd', HAS_INDICES),
    (b'g', GLOBAL),
    (b'i', IGNORE_CASE),
    (b'm', MULTILINE),
    (b's', DOT_ALL),
    (b'u', UNICODE),
    (b'v', SETS),
    (b'y', STICKY),
];

type R<T> = Result<T, String>;
const INF: u32 = u32::MAX;
/// How deep groups may go.
const MAX_DEPTH: u32 = 700;
/// Ranges in the classes of one expression. One with all the letters has 650.
const MAX_WEIGHT: usize = 4_000_000;
const MAX_STEPS: u64 = 300_000_000;
const MAX_BACK: usize = 6_000_000;
const NONE: u32 = u32::MAX;

// --- Tree.
#[derive(Clone, Copy)]
struct Mode {
    icase: bool,
    multiline: bool,
    dot_all: bool,
}
enum Node {
    Empty,
    Char(u32, Mode),
    Any(Mode),
    Set(Rc<Set>),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, u32),
    Look {
        behind: bool,
        neg: bool,
        node: Box<Node>,
    },
    Back(u32, Mode),
    Named(Vec<u32>, Mode),
    Start(Mode),
    End(Mode),
    Word {
        neg: bool,
        mode: Mode,
    },
    /// `groups`: the range of captures inside, forgotten in each turn.
    Repeat {
        node: Box<Node>,
        min: u32,
        max: u32,
        greedy: bool,
        groups: (u32, u32),
    },
}
pub struct Set {
    low: [u64; 4],
    ranges: Ranges,
}
impl Set {
    fn new(ranges: Ranges) -> Set {
        let mut low = [0u64; 4];
        for &(a, b) in &ranges {
            for c in a..=b.min(255) {
                low[c as usize >> 6] |= 1 << (c & 63);
            }
        }
        Set { low, ranges }
    }
    #[inline]
    fn has(&self, c: u32) -> bool {
        if c < 256 {
            self.low[c as usize >> 6] >> (c & 63) & 1 != 0
        } else {
            contains(&self.ranges, c)
        }
    }
}

// --- Case.
/// Canonicalize.
fn canon(c: u32, unicode: bool) -> u32 {
    if c < 128 {
        return if !(c as u8).is_ascii_alphabetic() {
            c
        } else if unicode {
            c | 32
        } else {
            c & !32
        };
    }
    if unicode {
        return fold(c);
    }
    let Some(ch) = char::from_u32(c) else {
        return c;
    };
    let mut up = ch.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) if u as u32 >= 128 && (u as u32) < 0x10000 => u as u32,
        _ => c,
    }
}
thread_local! {
    static CASES: [OnceCell<Rc<Vec<Vec<u32>>>>; 2] = const { [OnceCell::new(), OnceCell::new()] };
}
/// The groups of characters that are the same but for the case.
fn case_groups(unicode: bool) -> Rc<Vec<Vec<u32>>> {
    CASES.with(|c| {
        c[unicode as usize]
            .get_or_init(|| {
                let mut by: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
                let end = if unicode { 0x1F000 } else { 0x10000 };
                for c in 0..end {
                    let k = canon(c, unicode);
                    if k != c {
                        by.entry(k).or_insert_with(|| vec![k]).push(c);
                    }
                }
                Rc::new(by.into_values().collect())
            })
            .clone()
    })
}
/// Adds what only differs in the case.
fn close(r: Ranges, unicode: bool) -> Ranges {
    // Everything, or everything but a little: the usual inverted classes do not grow more than this.
    let mut extra: Ranges = vec![];
    for g in case_groups(unicode).iter() {
        if g.iter().any(|&c| contains(&r, c)) {
            extra.extend(g.iter().map(|&c| (c, c)));
        }
    }
    let mut r = r;
    r.extend(extra);
    normalize(r)
}

// --- Parser.
struct Parser<'a> {
    p: &'a [u32],
    i: usize,
    /// `u` or `v`.
    u: bool,
    v: bool,
    mode: Mode,
    groups: u32,
    total: u32,
    has_names: bool,
    names: Vec<(Vec<u32>, u32)>,
    refs: Vec<Vec<u32>>,
    depth: u32,
    /// The ranges of all the classes so far.
    weight: std::cell::Cell<usize>,
    /// Inside a `v` class: more than one thing has been joined, and no other operation may come.
    union_started: bool,
}
/// The content of a class: characters and, with `v`, strings.
#[derive(Default, Clone)]
struct Content {
    ranges: Ranges,
    strings: Vec<Vec<u32>>,
}
fn ch(c: char) -> u32 {
    c as u32
}
fn is_syntax(c: u32) -> bool {
    char::from_u32(c).is_some_and(|c| "^$\\.*+?()[]{}|/".contains(c))
}
fn digit() -> Ranges {
    vec![(0x30, 0x39)]
}
fn space() -> Ranges {
    vec![
        (9, 13),
        (32, 32),
        (0xA0, 0xA0),
        (0x1680, 0x1680),
        (0x2000, 0x200A),
        (0x2028, 0x2029),
        (0x202F, 0x202F),
        (0x205F, 0x205F),
        (0x3000, 0x3000),
        (0xFEFF, 0xFEFF),
    ]
}
fn word(icase_u: bool) -> Ranges {
    let r = vec![(0x30, 0x39), (0x41, 0x5A), (0x5F, 0x5F), (0x61, 0x7A)];
    if icase_u { close(r, true) } else { r }
}

impl Parser<'_> {
    fn peek(&self) -> Option<u32> {
        self.p.get(self.i).copied()
    }
    fn at(&self, k: usize) -> Option<u32> {
        self.p.get(self.i + k).copied()
    }
    fn is(&self, c: char) -> bool {
        self.peek() == Some(c as u32)
    }
    fn eat(&mut self, s: &str) -> bool {
        let n = s.chars().count();
        if s.chars()
            .enumerate()
            .all(|(k, c)| self.at(k) == Some(c as u32))
        {
            self.i += n;
            return true;
        }
        false
    }
    /// Counts the groups and looks for names, which change how the rest is read.
    fn scan(&mut self) {
        let (mut i, mut class) = (0, false);
        while i < self.p.len() {
            let c = self.p[i];
            if c == ch('\\') {
                i += 1;
            } else if c == ch('[') {
                class = true;
            } else if c == ch(']') {
                class = false;
            } else if c == ch('(') && !class {
                if self.p.get(i + 1) != Some(&ch('?')) {
                    self.total += 1;
                } else if self.p.get(i + 2) == Some(&ch('<'))
                    && !matches!(self.p.get(i + 3), Some(&c) if c == ch('=') || c == ch('!'))
                {
                    self.total += 1;
                    self.has_names = true;
                }
            }
            i += 1;
        }
    }
    fn alternatives(&mut self, names: &mut Vec<Vec<u32>>) -> R<Node> {
        self.depth += 1;
        if self.depth > MAX_DEPTH || self.weight.get() > MAX_WEIGHT {
            return Err("Regular expression too large".into());
        }
        let mut alts = vec![];
        let mut all = vec![];
        loop {
            let mut mine = vec![];
            alts.push(self.sequence(&mut mine)?);
            all.extend(mine);
            if !self.eat("|") {
                break;
            }
        }
        for n in all {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        self.depth -= 1;
        Ok(if alts.len() == 1 {
            alts.remove(0)
        } else {
            Node::Alt(alts)
        })
    }
    fn sequence(&mut self, names: &mut Vec<Vec<u32>>) -> R<Node> {
        let mut out = vec![];
        while let Some(c) = self.peek() {
            if c == ch('|') || c == ch(')') {
                break;
            }
            if self.weight.get() > MAX_WEIGHT {
                return Err("Regular expression too large".into());
            }
            let first = self.groups;
            let mut mine = vec![];
            let (node, repeats) = self.term(&mut mine)?;
            for n in mine {
                if names.contains(&n) {
                    return Err("Duplicate capture group name".into());
                }
                names.push(n);
            }
            let from = self.i;
            match self.quantifier()? {
                Some(_) if !repeats => {
                    self.i = from;
                    return Err("Nothing to repeat".into());
                }
                Some((min, max, greedy)) => {
                    let groups = (first + 1, self.groups + 1);
                    out.push(Node::Repeat {
                        node: Box::new(node),
                        min,
                        max,
                        greedy,
                        groups,
                    });
                }
                None => out.push(node),
            }
        }
        Ok(match out.len() {
            0 => Node::Empty,
            1 => out.remove(0),
            _ => Node::Seq(out),
        })
    }
    fn number(&mut self) -> Option<u32> {
        let from = self.i;
        let mut n = 0u32;
        while let Some(d) = self.peek().filter(|c| (48..58).contains(c)) {
            n = n.saturating_mul(10).saturating_add(d - 48);
            self.i += 1;
        }
        (self.i > from).then_some(n)
    }
    /// `{2}`, `{2,}` or `{2,5}`; nothing (and nowhere further) if it is not one.
    fn braces(&mut self) -> Option<(u32, u32)> {
        let from = self.i;
        let r = (|| {
            if !self.eat("{") {
                return None;
            }
            let min = self.number()?;
            let max = if self.eat(",") {
                if self.is('}') { INF } else { self.number()? }
            } else {
                min
            };
            self.eat("}").then_some((min, max))
        })();
        if r.is_none() {
            self.i = from;
        }
        r
    }
    fn quantifier(&mut self) -> R<Option<(u32, u32, bool)>> {
        let (min, max) = if self.eat("*") {
            (0, INF)
        } else if self.eat("+") {
            (1, INF)
        } else if self.eat("?") {
            (0, 1)
        } else if self.is('{') {
            match self.braces() {
                Some(r) => r,
                None if self.u => return Err("Incomplete quantifier".into()),
                None => return Ok(None),
            }
        } else {
            return Ok(None);
        };
        if min > max {
            return Err("numbers out of order in {} quantifier".into());
        }
        Ok(Some((min, max, !self.eat("?"))))
    }
    /// A term, and whether it may be repeated.
    fn term(&mut self, names: &mut Vec<Vec<u32>>) -> R<(Node, bool)> {
        let mode = self.mode;
        let Some(c) = self.peek() else {
            return Ok((Node::Empty, false));
        };
        self.i += 1;
        let c8 = char::from_u32(c).unwrap_or('\0');
        Ok(match c8 {
            '^' => (Node::Start(mode), false),
            '$' => (Node::End(mode), false),
            '.' => (Node::Any(mode), true),
            '[' => (self.class()?, true),
            '(' => return self.group(names),
            '\\' if self.u && self.eat("A") => (
                Node::Start(Mode {
                    multiline: false,
                    ..mode
                }),
                false,
            ),
            '\\' if self.u && self.eat("z") => (
                Node::End(Mode {
                    multiline: false,
                    ..mode
                }),
                false,
            ),
            '\\' if self.u && self.eat("Z") => {
                // The end, or before the line terminator that ends the text.
                let line = |c: char| Node::Char(c as u32, mode);
                let pair = Node::Seq(vec![line('\r'), line('\n')]);
                let ends = vec![
                    pair,
                    line('\n'),
                    line('\r'),
                    line('\u{2028}'),
                    line('\u{2029}'),
                    Node::Empty,
                ];
                let node = Box::new(Node::Seq(vec![
                    Node::Alt(ends),
                    Node::End(Mode {
                        multiline: false,
                        ..mode
                    }),
                ]));
                (
                    Node::Look {
                        behind: false,
                        neg: false,
                        node,
                    },
                    false,
                )
            }
            '\\' => return self.escape(),
            '*' | '+' | '?' => return Err("Nothing to repeat".into()),
            '{' => {
                self.i -= 1;
                if self.u || self.braces().is_some() {
                    return Err("Nothing to repeat".into());
                }
                self.i += 1;
                (Node::Char(c, mode), true)
            }
            ']' | '}' if self.u => return Err("Lone quantifier brackets".into()),
            _ => (Node::Char(c, mode), true),
        })
    }
    fn group(&mut self, names: &mut Vec<Vec<u32>>) -> R<(Node, bool)> {
        if !self.eat("?") {
            return self.capture(names);
        }
        let look = |behind, neg| (behind, neg);
        let kind = if self.eat("=") {
            Some(look(false, false))
        } else if self.eat("!") {
            Some(look(false, true))
        } else if self.eat("<=") {
            Some(look(true, false))
        } else if self.eat("<!") {
            Some(look(true, true))
        } else {
            None
        };
        if let Some((behind, neg)) = kind {
            let node = Box::new(self.inside(names)?);
            return Ok((Node::Look { behind, neg, node }, !behind && !self.u));
        }
        if self.eat("<") {
            let n = self.name()?;
            self.names.push((n.clone(), self.groups + 1));
            names.push(n);
            return self.capture(names);
        }
        // `(?:`, or with flags for the inside.
        let before = self.mode;
        let mut seen = vec![];
        let mut on = true;
        let mut dash = false;
        while !self.eat(":") {
            let Some(c) = self.peek() else {
                return Err("Invalid group".into());
            };
            self.i += 1;
            if c == ch('-') && !dash {
                (on, dash) = (false, true);
                continue;
            }
            if seen.contains(&c) {
                return Err("Repeated regular expression flag".into());
            }
            seen.push(c);
            match char::from_u32(c) {
                Some('i') => self.mode.icase = on,
                Some('m') => self.mode.multiline = on,
                Some('s') => self.mode.dot_all = on,
                _ => return Err("Invalid group".into()),
            }
        }
        if dash && seen.is_empty() {
            return Err("Invalid flags in group".into());
        }
        let node = self.inside(names)?;
        self.mode = before;
        Ok((node, true))
    }
    fn inside(&mut self, names: &mut Vec<Vec<u32>>) -> R<Node> {
        // What is inside may repeat a name of the outside only in another alternative.
        let mut mine = vec![];
        let node = self.alternatives(&mut mine)?;
        if !self.eat(")") {
            return Err("Unterminated group".into());
        }
        for n in mine {
            if names.contains(&n) {
                return Err("Duplicate capture group name".into());
            }
            names.push(n);
        }
        Ok(node)
    }
    fn capture(&mut self, names: &mut Vec<Vec<u32>>) -> R<(Node, bool)> {
        self.groups += 1;
        let n = self.groups;
        let node = self.inside(names)?;
        Ok((Node::Group(Box::new(node), n), true))
    }
    /// After `<`, up to `>`.
    fn name(&mut self) -> R<Vec<u32>> {
        let bad = || "Invalid capture group name".to_string();
        let mut out = vec![];
        loop {
            let mut c = self.peek().ok_or_else(bad)?;
            self.i += 1;
            if c == ch('>') {
                break;
            }
            if c == ch('\\') {
                if !self.eat("u") {
                    return Err(bad());
                }
                c = self.unicode_escape(true).ok_or_else(bad)?;
            } else if (0xD800..0xDC00).contains(&c)
                && let Some(d) = self.peek().filter(|d| (0xDC00..0xE000).contains(d))
            {
                self.i += 1;
                c = 0x10000 + ((c - 0xD800) << 10) + (d - 0xDC00);
            }
            let fine = if out.is_empty() {
                is_id_start(c)
            } else {
                is_id_continue(c)
            };
            if !fine
                && c != ch('$')
                && !(c == ch('_'))
                && !(!out.is_empty() && (c == 0x200C || c == 0x200D))
            {
                return Err(bad());
            }
            out.push(c);
        }
        if out.is_empty() { Err(bad()) } else { Ok(out) }
    }
    fn hex(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for k in 0..n {
            v = v * 16 + char::from_u32(self.at(k)?)?.to_digit(16)?;
        }
        self.i += n;
        Some(v)
    }
    /// After `\u`.
    fn unicode_escape(&mut self, u: bool) -> Option<u32> {
        if u && self.is('{') {
            let mut k = 1;
            let mut v = 0u32;
            while let Some(d) = char::from_u32(self.at(k)?).and_then(|c| c.to_digit(16)) {
                v = v.saturating_mul(16).saturating_add(d);
                k += 1;
            }
            if k == 1 || self.at(k) != Some(ch('}')) || v > 0x10FFFF {
                return None;
            }
            self.i += k + 1;
            return Some(v);
        }
        let a = self.hex(4)?;
        if u && (0xD800..0xDC00).contains(&a) {
            let from = self.i;
            if self.eat("\\u")
                && !self.is('{')
                && let Some(b) = self.hex(4).filter(|b| (0xDC00..0xE000).contains(b))
            {
                return Some(0x10000 + ((a - 0xD800) << 10) + (b - 0xDC00));
            }
            self.i = from;
        }
        Some(a)
    }
    /// A class like `\d` or `\p{...}`. The backslash and the letter have been read.
    fn class_escape(&mut self, c: u32) -> R<Option<Content>> {
        let c = char::from_u32(c).unwrap_or('\0');
        let ranges = match c {
            'd' => digit(),
            'D' => invert(&digit()),
            's' => space(),
            'S' => invert(&space()),
            'w' => word(self.u && self.mode.icase),
            'W' => invert(&word(self.u && self.mode.icase)),
            'p' | 'P' if self.u => {
                let bad = || "Invalid property name".to_string();
                if !self.eat("{") {
                    return Err(bad());
                }
                let from = self.i;
                while self.peek().ok_or_else(bad)? != ch('}') {
                    self.i += 1;
                }
                let text: String = self.p[from..self.i]
                    .iter()
                    .filter_map(|&c| char::from_u32(c))
                    .collect();
                self.i += 1;
                if self.v
                    && let Some(set) = unicode::strings(&text)
                {
                    if c == 'P' {
                        return Err(bad());
                    }
                    self.weight.set(self.weight.get() + set.1.len() * 4);
                    return Ok(Some(Content {
                        ranges: set.0.clone(),
                        strings: set.1.clone(),
                    }));
                }
                let r = match text.split_once('=') {
                    Some((n, v)) => unicode::property(n, Some(v)),
                    None => unicode::property(&text, None),
                };
                let mut r = r.ok_or_else(bad)?;
                if self.v && self.mode.icase {
                    r = close(r, true);
                }
                if c == 'P' { invert(&r) } else { r }
            }
            _ => return Ok(None),
        };
        Ok(Some(Content {
            ranges,
            strings: vec![],
        }))
    }
    /// The character of an escape, with the letter not read yet.
    fn char_escape(&mut self, in_class: bool) -> R<u32> {
        let bad = || "Invalid escape".to_string();
        let c = self.peek().ok_or("\\ at end of pattern")?;
        self.i += 1;
        Ok(match char::from_u32(c).unwrap_or('\0') {
            't' => 9,
            'n' => 10,
            'v' => 11,
            'f' => 12,
            'r' => 13,
            'c' => {
                let next = self.peek().and_then(char::from_u32).filter(char::is_ascii);
                match next {
                    Some(l) if l.is_ascii_alphabetic() => {
                        self.i += 1;
                        l as u32 & 31
                    }
                    Some(l) if in_class && !self.u && (l.is_ascii_digit() || l == '_') => {
                        self.i += 1;
                        l as u32 & 31
                    }
                    _ if self.u => return Err("Invalid unicode escape".into()),
                    _ => {
                        self.i -= 1;
                        ch('\\')
                    }
                }
            }
            '0' if !matches!(self.peek(), Some(48..=57)) => 0,
            '0'..='7' if !self.u => {
                let mut v = c - 48;
                for _ in 0..2 {
                    let Some(d) = self.peek().filter(|d| (48..56).contains(d)) else {
                        break;
                    };
                    if v * 8 + d - 48 > 255 {
                        break;
                    }
                    v = v * 8 + d - 48;
                    self.i += 1;
                }
                v
            }
            'x' => match self.hex(2) {
                Some(v) => v,
                None if self.u => return Err(bad()),
                None => c,
            },
            'u' => match self.unicode_escape(self.u) {
                Some(v) => v,
                None if self.u => return Err("Invalid Unicode escape".into()),
                None => c,
            },
            _ if self.u => {
                let extra = in_class && c == ch('-');
                if !is_syntax(c) && !extra {
                    return Err(bad());
                }
                c
            }
            'k' if self.has_names => return Err("Invalid named reference".into()),
            _ => c,
        })
    }
    fn escape(&mut self) -> R<(Node, bool)> {
        let mode = self.mode;
        let Some(c) = self.peek() else {
            return Err("\\ at end of pattern".into());
        };
        match char::from_u32(c).unwrap_or('\0') {
            'b' | 'B' => {
                self.i += 1;
                return Ok((
                    Node::Word {
                        neg: c == ch('B'),
                        mode,
                    },
                    false,
                ));
            }
            '1'..='9' => {
                let from = self.i;
                let n = self.number().unwrap_or(0);
                if n <= self.total {
                    return Ok((Node::Back(n, mode), true));
                }
                if self.u {
                    return Err("Invalid escape".into());
                }
                self.i = from;
                if c >= 56 {
                    self.i += 1;
                    return Ok((Node::Char(c, mode), true));
                }
            }
            'k' if self.u || self.has_names => {
                self.i += 1;
                if !self.eat("<") {
                    return Err("Invalid named reference".into());
                }
                let n = self.name().map_err(|_| "Invalid named reference")?;
                self.refs.push(n);
                // Its groups are known at the end: for now, which reference it is.
                return Ok((Node::Named(vec![self.refs.len() as u32 - 1], mode), true));
            }
            _ => {}
        }
        self.i += 1;
        if let Some(set) = self.class_escape(c)? {
            return Ok((self.set_node(set, false), true));
        }
        self.i -= 1;
        Ok((Node::Char(self.char_escape(false)?, mode), true))
    }
    fn set_node(&self, set: Content, neg: bool) -> Node {
        let mut r = normalize(set.ranges);
        if self.mode.icase {
            r = close(r, self.u);
        }
        if neg {
            r = invert(&r);
        }
        self.weight.set(self.weight.get() + r.len());
        let node = Node::Set(Rc::new(Set::new(r)));
        if set.strings.is_empty() {
            return node;
        }
        // The longest first.
        let mut strings = set.strings;
        strings.sort_by_key(|s| std::cmp::Reverse(s.len()));
        strings.dedup();
        let mode = self.mode;
        let mut alts: Vec<Node> = vec![];
        let mut node = Some(node);
        for s in strings {
            if s.is_empty()
                && let Some(n) = node.take()
            {
                alts.push(n);
            }
            alts.push(match s.len() {
                0 => Node::Empty,
                _ => Node::Seq(s.into_iter().map(|c| Node::Char(c, mode)).collect()),
            });
        }
        alts.extend(node);
        Node::Alt(alts)
    }
    fn class(&mut self) -> R<Node> {
        let neg = self.eat("^");
        if self.v {
            let set = self.class_v()?;
            if neg && !set.strings.is_empty() {
                return Err("Negated character class may contain strings".into());
            }
            return Ok(self.set_node(set, neg));
        }
        let mut out = Content::default();
        loop {
            let Some(c) = self.peek() else {
                return Err("Unterminated character class".into());
            };
            if c == ch(']') {
                self.i += 1;
                return Ok(self.set_node(out, neg));
            }
            let a = self.class_atom()?;
            if !self.is('-') || self.at(1).is_none() || self.at(1) == Some(ch(']')) {
                match a {
                    Ok(c) => out.ranges.push((c, c)),
                    Err(s) => out.ranges.extend(s.ranges),
                }
                continue;
            }
            self.i += 1;
            let b = self.class_atom()?;
            match (a, b) {
                (Ok(a), Ok(b)) if a <= b => out.ranges.push((a, b)),
                (Ok(_), Ok(_)) => return Err("Range out of order in character class".into()),
                _ if self.u => return Err("Invalid character class".into()),
                (a, b) => {
                    out.ranges.push((45, 45));
                    for x in [a, b] {
                        match x {
                            Ok(c) => out.ranges.push((c, c)),
                            Err(s) => out.ranges.extend(s.ranges),
                        }
                    }
                }
            }
        }
    }
    /// A character, or a whole set.
    fn class_atom(&mut self) -> R<Result<u32, Content>> {
        let Some(c) = self.peek() else {
            return Err("Unterminated character class".into());
        };
        self.i += 1;
        if c != ch('\\') {
            return Ok(Ok(c));
        }
        let Some(c) = self.peek() else {
            return Err("\\ at end of pattern".into());
        };
        if c == ch('b') {
            self.i += 1;
            return Ok(Ok(8));
        }
        self.i += 1;
        if let Some(s) = self.class_escape(c)? {
            return Ok(Err(s));
        }
        self.i -= 1;
        if c == ch('k') && !self.u {
            self.i += 1;
            if self.has_names {
                return Err("Invalid escape".into());
            }
            return Ok(Ok(c));
        }
        self.char_escape(true).map(Ok)
    }
    /// The inside of a class with the flag `v`, up to its `]`.
    fn class_v(&mut self) -> R<Content> {
        self.depth += 1;
        if self.depth > MAX_DEPTH || self.weight.get() > MAX_WEIGHT {
            return Err("Regular expression too large".into());
        }
        let bad = || "Invalid set operation in character class".to_string();
        let mut out = Content::default();
        // 0 nothing yet, 1 union, 2 difference, 3 intersection.
        let mut op = 0;
        loop {
            if self.eat("]") {
                break;
            }
            if self.peek().is_none() {
                return Err("Unterminated character class".into());
            }
            if op != 0 {
                let next = if self.eat("--") {
                    2
                } else if self.eat("&&") {
                    if self.is('&') {
                        return Err(bad());
                    }
                    3
                } else {
                    1
                };
                if op > 1 && op != next
                    || op == 1
                        && next > 1
                        && out.ranges.len() + out.strings.len() != 0
                        && self.union_started
                {
                    return Err(bad());
                }
                op = next;
            }
            let (x, single) = self.operand_v()?;
            if let (Some(a), true) = (single, op < 2)
                && self.is('-')
                && self.at(1) != Some(ch('-'))
            {
                self.i += 1;
                let (_, Some(b)) = self.operand_v()? else {
                    return Err("Invalid character class".into());
                };
                if b < a {
                    return Err("Range out of order in character class".into());
                }
                out.ranges.push((a, b));
                self.union_started = true;
                op = 1;
                continue;
            }
            match op {
                2 | 3 => {
                    let (mut a, mut b) = (normalize(out.ranges), normalize(x.ranges));
                    if self.mode.icase {
                        (a, b) = (close(a, true), close(b, true));
                    }
                    let key = |s: &Vec<u32>| -> Vec<u32> {
                        if self.mode.icase {
                            s.iter().map(|&c| canon(c, true)).collect()
                        } else {
                            s.clone()
                        }
                    };
                    let there: FxSet<Vec<u32>> = x.strings.iter().map(key).collect();
                    out.strings.retain(|s| there.contains(&key(s)) == (op == 3));
                    let not_b = invert(&b);
                    // The common part of A and B is what is in neither of their complements.
                    let other = if op == 3 { b } else { not_b };
                    let mut lack = invert(&a);
                    lack.extend(invert(&other));
                    out.ranges = invert(&normalize(lack));
                }
                _ => {
                    self.union_started = op == 1;
                    out.ranges.extend(x.ranges);
                    out.strings.extend(x.strings);
                    op = 1;
                }
            }
        }
        out.ranges = normalize(out.ranges);
        self.depth -= 1;
        self.union_started = false;
        Ok(out)
    }
    fn operand_v(&mut self) -> R<(Content, Option<u32>)> {
        let one = |c: u32| {
            (
                Content {
                    ranges: vec![(c, c)],
                    strings: vec![],
                },
                Some(c),
            )
        };
        if self.eat("[") {
            let neg = self.eat("^");
            let before = self.union_started;
            self.union_started = false;
            let mut s = self.class_v()?;
            self.union_started = before;
            if neg {
                if !s.strings.is_empty() {
                    return Err("Negated character class may contain strings".into());
                }
                if self.mode.icase {
                    s.ranges = close(s.ranges, true);
                }
                s.ranges = invert(&s.ranges);
            }
            return Ok((s, None));
        }
        if self.eat("\\") {
            let Some(c) = self.peek() else {
                return Err("\\ at end of pattern".into());
            };
            self.i += 1;
            if c == ch('b') {
                return Ok(one(8));
            }
            if c == ch('q') {
                return Ok((self.strings()?, None));
            }
            if let Some(s) = self.class_escape(c)? {
                return Ok((s, None));
            }
            self.i -= 1;
            return Ok(one(self.char_v(c)?));
        }
        let Some(c) = self.peek() else {
            return Err("Unterminated character class".into());
        };
        let double = self.at(1) == Some(c)
            && char::from_u32(c).is_some_and(|c| "&!#$%*+,.:;<=>?@^`~".contains(c));
        if double || char::from_u32(c).is_some_and(|c| "()[]{}/-|".contains(c)) {
            return Err("Invalid character in character class".into());
        }
        self.i += 1;
        Ok(one(c))
    }
    fn char_v(&mut self, c: u32) -> R<u32> {
        if char::from_u32(c).is_some_and(|c| "&-!#%,:;<=>@`~".contains(c)) {
            self.i += 1;
            return Ok(c);
        }
        self.char_escape(true)
    }
    /// `\q{abc|d}`.
    fn strings(&mut self) -> R<Content> {
        if !self.eat("{") {
            return Err("Invalid escape".into());
        }
        let mut out = Content::default();
        let mut cur = vec![];
        loop {
            let Some(c) = self.peek() else {
                return Err("Invalid escape".into());
            };
            if c == ch('}') || c == ch('|') {
                self.i += 1;
                match cur.len() {
                    1 => out.ranges.push((cur[0], cur[0])),
                    _ => out.strings.push(std::mem::take(&mut cur)),
                }
                cur.clear();
                if c == ch('}') {
                    return Ok(out);
                }
                continue;
            }
            let (_, Some(c)) = self.operand_v()? else {
                return Err("Invalid escape".into());
            };
            cur.push(c);
        }
    }
}

// --- Code.
#[derive(Clone, Copy, Debug)]
enum Op {
    Char(u32),
    Char2(u32, u32),
    Set(u32),
    Any,
    AnyLine,
    /// The same, reading towards the start.
    BackChar(u32),
    BackChar2(u32, u32),
    BackSet(u32),
    BackAny,
    BackAnyLine,
    /// Tries the first one, and the second one later.
    Split(u32, u32),
    Jump(u32),
    Save(u32),
    Clear(u32, u32),
    /// Repeats the next instruction, which reads one character. Continues after it.
    Run {
        min: u32,
        max: u32,
        greedy: bool,
        /// What comes next cannot begin with any of these characters: there is no use in giving them back.
        keep: bool,
    },
    SetReg(u32),
    /// `reg` has the number of turns and `reg + 1` where the last one began.
    Loop {
        reg: u32,
        at: u32,
    },
    Turn {
        reg: u32,
        at: u32,
    },
    Look {
        neg: bool,
        end: u32,
    },
    LookEnd,
    Ref {
        group: u32,
        icase: bool,
        back: bool,
    },
    RefAny {
        list: u32,
        icase: bool,
        back: bool,
    },
    Start,
    StartLine,
    End,
    EndLine,
    Word {
        neg: bool,
        icase: bool,
    },
    Match,
}
struct LoopInfo {
    min: u32,
    max: u32,
    greedy: bool,
    exit: u32,
}
/// A compiled expression.
pub struct Program {
    ops: Vec<Op>,
    sets: Vec<Rc<Set>>,
    loops: Vec<LoopInfo>,
    lists: Vec<Vec<u32>>,
    /// Captures, with the whole match as the first one.
    pub groups: u32,
    /// Names in order of appearance, with the groups that have each one.
    pub names: Vec<(Text, Vec<u32>)>,
    pub flags: u8,
    regs: u32,
    /// It begins with `^`: only the start of the text will do.
    anchored: bool,
    /// The memory of the last search, for the next one.
    scratch: Cell<Vec<Back>>,
    /// What a match can start with, if that is known.
    first: Option<Set>,
    words: Set,
}

struct Compiler {
    ops: Vec<Op>,
    sets: Vec<Rc<Set>>,
    loops: Vec<LoopInfo>,
    lists: Vec<Vec<u32>>,
    refs: Vec<Vec<u32>>,
    regs: u32,
    u: bool,
}
impl Compiler {
    fn emit(&mut self, op: Op) -> usize {
        self.ops.push(op);
        self.ops.len() - 1
    }
    fn here(&self) -> u32 {
        self.ops.len() as u32
    }
    fn set(&mut self, s: &Rc<Set>) -> u32 {
        self.sets.push(s.clone());
        self.sets.len() as u32 - 1
    }
    /// The instruction of something that reads exactly one character.
    fn single(&mut self, n: &Node, back: bool) -> Option<Op> {
        Some(match n {
            Node::Char(c, m) => {
                let k = canon(*c, self.u);
                let same = m.icase.then(|| {
                    let ascii = *c < 128
                        && !(self.u && matches!(k, 0x6B | 0x73))
                        && self.u | !matches!(k, 0);
                    if ascii {
                        let c8 = *c as u8;
                        return if c8.is_ascii_alphabetic() {
                            vec![(c8 | 32) as u32, (c8 & !32) as u32]
                        } else {
                            vec![*c]
                        };
                    }
                    case_groups(self.u)
                        .iter()
                        .find(|g| g[0] == k)
                        .cloned()
                        .unwrap_or_else(|| vec![*c])
                });
                match same.as_deref() {
                    None | Some([_]) if back => Op::BackChar(*c),
                    None | Some([_]) => Op::Char(*c),
                    Some([a, b]) if back => Op::BackChar2(*a, *b),
                    Some([a, b]) => Op::Char2(*a, *b),
                    Some(all) => {
                        let s = Rc::new(Set::new(normalize(all.iter().map(|&c| (c, c)).collect())));
                        let i = self.set(&s);
                        if back { Op::BackSet(i) } else { Op::Set(i) }
                    }
                }
            }
            Node::Any(m) => match (m.dot_all, back) {
                (true, false) => Op::Any,
                (false, false) => Op::AnyLine,
                (true, true) => Op::BackAny,
                (false, true) => Op::BackAnyLine,
            },
            Node::Set(s) => {
                let i = self.set(s);
                if back { Op::BackSet(i) } else { Op::Set(i) }
            }
            _ => return None,
        })
    }
    /// Whether no character is good for both instructions, which read one.
    fn disjoint(&self, a: Op, b: Op) -> bool {
        fn has(c: &Compiler, op: Op, x: u32) -> bool {
            match op {
                Op::Char(y) => x == y,
                Op::Char2(y, z) => x == y || x == z,
                Op::Set(s) => c.sets[s as usize].has(x),
                Op::AnyLine => !is_line(x),
                _ => true,
            }
        }
        match (a, b) {
            (Op::Char(x), o) | (o, Op::Char(x)) => !has(self, o, x),
            (Op::Char2(x, y), o) | (o, Op::Char2(x, y)) => !has(self, o, x) && !has(self, o, y),
            (Op::Set(x), Op::Set(y)) => {
                let (x, y) = (&self.sets[x as usize].ranges, &self.sets[y as usize].ranges);
                let (mut i, mut j) = (0, 0);
                while i < x.len() && j < y.len() {
                    if x[i].1 < y[j].0 {
                        i += 1;
                    } else if y[j].1 < x[i].0 {
                        j += 1;
                    } else {
                        return false;
                    }
                }
                true
            }
            (Op::Set(s), Op::AnyLine) | (Op::AnyLine, Op::Set(s)) => {
                let r = &self.sets[s as usize].ranges;
                r.iter().all(|&(a, b)| b - a < 4 && (a..=b).all(is_line))
            }
            _ => false,
        }
    }
    /// Whether what comes from `pc` on fails for sure in front of a character that `op` accepts.
    fn fails(&self, op: Op, mut pc: usize, depth: u32) -> bool {
        for _ in 0..12 {
            match self.ops[pc] {
                Op::Save(_) | Op::Clear(..) | Op::SetReg(_) | Op::Turn { .. } => pc += 1,
                Op::Jump(a) => pc = a as usize,
                Op::Run { min: 0, .. } => {
                    if !self.disjoint(op, self.ops[pc + 1]) {
                        return false;
                    }
                    pc += 2;
                }
                Op::Run { .. } => return self.disjoint(op, self.ops[pc + 1]),
                Op::Split(a, b) => {
                    return depth < 6
                        && self.fails(op, a as usize, depth + 1)
                        && self.fails(op, b as usize, depth + 1);
                }
                Op::Loop { at, .. } => {
                    let exit = self.loops[at as usize].exit as usize;
                    return depth < 6
                        && self.fails(op, pc + 1, depth + 1)
                        && self.fails(op, exit, depth + 1);
                }
                Op::End => return true,
                Op::EndLine => {
                    return [10, 13, 0x2028, 0x2029]
                        .iter()
                        .all(|&c| self.disjoint(op, Op::Char(c)));
                }
                o => return self.disjoint(op, o),
            }
        }
        false
    }
    fn anchored(&self, mut pc: usize, depth: u32) -> bool {
        while let Op::Save(_) = self.ops[pc] {
            pc += 1;
        }
        match self.ops[pc] {
            Op::Start => true,
            Op::Split(a, b) if depth < 40 => {
                self.anchored(a as usize, depth + 1) && self.anchored(b as usize, depth + 1)
            }
            _ => false,
        }
    }
    fn node(&mut self, n: &Node, back: bool) -> R<()> {
        if self.ops.len() > 2_000_000 {
            return Err("Regular expression too large".into());
        }
        if let Some(op) = self.single(n, back) {
            self.emit(op);
            return Ok(());
        }
        match n {
            Node::Seq(v) if back => v.iter().rev().try_for_each(|n| self.node(n, back))?,
            Node::Seq(v) => v.iter().try_for_each(|n| self.node(n, back))?,
            Node::Alt(v) => {
                let mut ends = vec![];
                for (i, n) in v.iter().enumerate() {
                    if i + 1 < v.len() {
                        let s = self.emit(Op::Split(0, 0));
                        self.node(n, back)?;
                        ends.push(self.emit(Op::Jump(0)));
                        self.ops[s] = Op::Split(s as u32 + 1, self.here());
                    } else {
                        self.node(n, back)?;
                    }
                }
                let end = self.here();
                ends.into_iter().for_each(|e| self.ops[e] = Op::Jump(end));
            }
            Node::Group(n, i) => {
                self.emit(Op::Save(i * 2 + back as u32));
                self.node(n, back)?;
                self.emit(Op::Save(i * 2 + !back as u32));
            }
            Node::Look { behind, neg, node } => {
                let s = self.emit(Op::Look { neg: *neg, end: 0 });
                self.node(node, *behind)?;
                self.emit(Op::LookEnd);
                self.ops[s] = Op::Look {
                    neg: *neg,
                    end: self.here(),
                };
            }
            Node::Back(g, m) => {
                self.emit(Op::Ref {
                    group: *g,
                    icase: m.icase,
                    back,
                });
            }
            Node::Named(r, m) => {
                self.lists.push(self.refs[r[0] as usize].clone());
                self.emit(Op::RefAny {
                    list: self.lists.len() as u32 - 1,
                    icase: m.icase,
                    back,
                });
            }
            Node::Start(m) => {
                self.emit(if m.multiline {
                    Op::StartLine
                } else {
                    Op::Start
                });
            }
            Node::End(m) => {
                self.emit(if m.multiline { Op::EndLine } else { Op::End });
            }
            Node::Word { neg, mode } => {
                self.emit(Op::Word {
                    neg: *neg,
                    icase: mode.icase && self.u,
                });
            }
            Node::Repeat {
                node,
                min,
                max,
                greedy,
                groups,
            } => {
                let (min, max, greedy) = (*min, *max, *greedy);
                if max == 0 {
                    return Ok(());
                }
                if !back && let Some(op) = self.single(node, false) {
                    if (min, max) != (1, 1) {
                        self.emit(Op::Run {
                            min,
                            max,
                            greedy,
                            keep: false,
                        });
                    }
                    self.emit(op);
                    return Ok(());
                }
                let reg = self.regs;
                self.regs += 2;
                let at = self.loops.len() as u32;
                self.loops.push(LoopInfo {
                    min,
                    max,
                    greedy,
                    exit: 0,
                });
                self.emit(Op::SetReg(reg));
                let top = self.emit(Op::Loop { reg, at });
                if groups.0 < groups.1 {
                    self.emit(Op::Clear(groups.0 * 2, groups.1 * 2));
                }
                self.node(node, back)?;
                self.emit(Op::Turn { reg, at });
                self.emit(Op::Jump(top as u32));
                self.loops[at as usize].exit = self.here();
            }
            _ => {}
        }
        Ok(())
    }
}

/// The characters with which `n` can begin, added to `out`. True if it can match without reading any.
fn first(n: &Node, u: bool, out: &mut Ranges) -> Option<bool> {
    Some(match n {
        Node::Char(c, m) => {
            let r = vec![(*c, *c)];
            out.extend(if m.icase { close(r, u) } else { r });
            false
        }
        Node::Any(_) => return None,
        Node::Set(s) => {
            out.extend(&s.ranges);
            false
        }
        Node::Seq(v) => {
            for n in v {
                if !first(n, u, out)? {
                    return Some(false);
                }
            }
            true
        }
        Node::Alt(v) => {
            let mut any = false;
            for n in v {
                any |= first(n, u, out)?;
            }
            any
        }
        Node::Group(n, _) => first(n, u, out)?,
        Node::Repeat { node, min, max, .. } => {
            if *max == 0 {
                return Some(true);
            }
            first(node, u, out)? || *min == 0
        }
        Node::Back(..) | Node::Named(..) => return None,
        _ => true,
    })
}

fn parse_flags(f: &Text) -> Option<u8> {
    let mut out = 0;
    for c in f.units() {
        let (_, bit) = FLAGS.iter().find(|x| x.0 as u16 == c)?;
        if out & bit != 0 {
            return None;
        }
        out |= bit;
    }
    (out & (UNICODE | SETS) != UNICODE | SETS).then_some(out)
}
/// Whether a pattern and its flags are right.
pub fn check(pattern: &Text, flags: &Text) -> R<()> {
    parse(pattern, flags).map(|_| ())
}
struct Parsed {
    node: Node,
    flags: u8,
    groups: u32,
    refs: Vec<Vec<u32>>,
    names: Vec<(Text, Vec<u32>)>,
}
fn parse(pattern: &Text, flags: &Text) -> R<Parsed> {
    let flags = parse_flags(flags).ok_or("Invalid flags")?;
    let u = flags & (UNICODE | SETS) != 0;
    let p: Vec<u32> = if u {
        pattern.code_points().collect()
    } else {
        pattern.units().map(u32::from).collect()
    };
    let mode = Mode {
        icase: flags & IGNORE_CASE != 0,
        multiline: flags & MULTILINE != 0,
        dot_all: flags & DOT_ALL != 0,
    };
    let mut ps = Parser {
        p: &p,
        i: 0,
        u,
        v: flags & SETS != 0,
        mode,
        groups: 0,
        total: 0,
        has_names: false,
        names: vec![],
        refs: vec![],
        depth: 0,
        weight: Default::default(),
        union_started: false,
    };
    ps.scan();
    let node = ps.alternatives(&mut vec![])?;
    if ps.i < p.len() {
        return Err("Unmatched ')'".into());
    }
    let mut names: Vec<(Vec<u32>, Vec<u32>)> = vec![];
    for (n, g) in &ps.names {
        match names.iter_mut().find(|x| x.0 == *n) {
            Some(x) => x.1.push(*g),
            None => names.push((n.clone(), vec![*g])),
        }
    }
    let mut refs = vec![];
    for r in &ps.refs {
        let Some(x) = names.iter().find(|x| x.0 == *r) else {
            return Err("Invalid named capture referenced".into());
        };
        refs.push(x.1.clone());
    }
    let names = names
        .into_iter()
        .map(|(n, g)| {
            let mut t = vec![];
            n.into_iter()
                .for_each(|c| crate::text::push_code_point(&mut t, c));
            (Text::from_units(&t), g)
        })
        .collect();
    Ok(Parsed {
        node,
        flags,
        groups: ps.groups + 1,
        refs,
        names,
    })
}

pub fn compile(pattern: &Text, flags: &Text) -> R<Program> {
    let p = parse(pattern, flags)?;
    let u = p.flags & (UNICODE | SETS) != 0;
    let mut c = Compiler {
        ops: vec![],
        sets: vec![],
        loops: vec![],
        lists: vec![],
        refs: p.refs,
        regs: 0,
        u,
    };
    c.node(&p.node, false)?;
    c.emit(Op::Match);
    for i in 0..c.ops.len() {
        let next = c.ops.get(i + 1).copied().unwrap_or(Op::Match);
        let sure = matches!(c.ops[i], Op::Run { greedy: true, .. }) && c.fails(next, i + 2, 0);
        if let Op::Run { keep, .. } = &mut c.ops[i] {
            *keep = sure;
        }
    }
    let anchored = c.anchored(0, 0);
    let mut starts = vec![];
    let first = match first(&p.node, u, &mut starts) {
        Some(false) => Some(Set::new(normalize(starts))),
        _ => None,
    };
    let words = Set::new(word(
        u && c
            .ops
            .iter()
            .any(|o| matches!(o, Op::Word { icase: true, .. })),
    ));
    Ok(Program {
        ops: c.ops,
        sets: c.sets,
        loops: c.loops,
        lists: c.lists,
        groups: p.groups,
        names: p.names,
        flags: p.flags,
        regs: c.regs,
        anchored,
        scratch: Default::default(),
        first,
        words,
    })
}

// --- Matcher.
pub trait Input: Copy {
    fn len(&self) -> usize;
    fn unit(&self, i: usize) -> u32;
}
impl Input for &[u8] {
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }
    #[inline(always)]
    fn unit(&self, i: usize) -> u32 {
        self[i] as u32
    }
}
impl Input for &[u16] {
    fn len(&self) -> usize {
        <[u16]>::len(self)
    }
    #[inline(always)]
    fn unit(&self, i: usize) -> u32 {
        self[i] as u32
    }
}
/// What to undo, or where to go on, after a failure.
#[derive(Clone, Copy)]
enum Back {
    Branch {
        pc: u32,
        pos: u32,
    },
    Cap {
        i: u32,
        old: u32,
    },
    Reg {
        i: u32,
        old: u32,
    },
    /// One more turn of a lazy loop.
    Turn {
        reg: u32,
        pc: u32,
        pos: u32,
    },
    /// A run of characters that can give one back.
    Less {
        pc: u32,
        min: u32,
        pos: u32,
    },
    /// Or take another one, up to `left` more.
    More {
        pc: u32,
        pos: u32,
        left: u32,
    },
}
pub enum Stop {
    /// Too many steps or too much to remember.
    Limit,
    /// The caller wants to stop.
    Asked,
}
struct Matcher<'a, I> {
    p: &'a Program,
    s: I,
    u: bool,
    caps: Vec<u32>,
    regs: Vec<u32>,
    back: Vec<Back>,
    steps: u64,
    /// When to look at the limits again.
    next_look: u64,
    poll: &'a mut dyn FnMut() -> bool,
}

fn is_line(c: u32) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}
impl<I: Input> Matcher<'_, I> {
    #[inline(always)]
    fn next(&self, i: usize) -> Option<(u32, usize)> {
        if i >= self.s.len() {
            return None;
        }
        let c = self.s.unit(i);
        if self.u && c & 0xFC00 == 0xD800 && i + 1 < self.s.len() {
            let d = self.s.unit(i + 1);
            if d & 0xFC00 == 0xDC00 {
                return Some((0x10000 + ((c - 0xD800) << 10) + (d - 0xDC00), i + 2));
            }
        }
        Some((c, i + 1))
    }
    #[inline]
    fn prev(&self, i: usize) -> Option<(u32, usize)> {
        if i == 0 {
            return None;
        }
        let d = self.s.unit(i - 1);
        if self.u && d & 0xFC00 == 0xDC00 && i > 1 {
            let c = self.s.unit(i - 2);
            if c & 0xFC00 == 0xD800 {
                return Some((0x10000 + ((c - 0xD800) << 10) + (d - 0xDC00), i - 2));
            }
        }
        Some((d, i - 1))
    }
    #[inline(always)]
    fn one(&self, op: Op, i: usize) -> Option<usize> {
        let (c, n) = self.next(i)?;
        let hit = match op {
            Op::Char(x) => c == x,
            Op::Char2(x, y) => c == x || c == y,
            Op::Set(s) => self.p.sets[s as usize].has(c),
            Op::Any => true,
            _ => !is_line(c),
        };
        hit.then_some(n)
    }
    fn one_back(&self, op: Op, i: usize) -> Option<usize> {
        let (c, n) = self.prev(i)?;
        let hit = match op {
            Op::BackChar(x) => c == x,
            Op::BackChar2(x, y) => c == x || c == y,
            Op::BackSet(s) => self.p.sets[s as usize].has(c),
            Op::BackAny => true,
            _ => !is_line(c),
        };
        hit.then_some(n)
    }
    /// Whether going on from `pc` fails at once, as far as one glance can tell.
    #[inline]
    fn dead(&self, mut pc: usize, pos: usize) -> bool {
        for _ in 0..4 {
            match self.p.ops[pc] {
                Op::Save(_) | Op::Clear(..) | Op::SetReg(_) => pc += 1,
                Op::Jump(a) => pc = a as usize,
                op @ (Op::Char(_) | Op::Char2(..) | Op::Set(_) | Op::Any | Op::AnyLine) => {
                    return self.one(op, pos).is_none();
                }
                Op::Run { min: 1.., .. } => return self.one(self.p.ops[pc + 1], pos).is_none(),
                Op::End => return pos != self.s.len(),
                Op::Start => return pos != 0,
                _ => return false,
            }
        }
        false
    }
    fn word_at(&self, i: Option<usize>) -> bool {
        i.is_some_and(|i| i < self.s.len() && self.p.words.has(self.s.unit(i)))
    }
    fn set_cap(&mut self, i: u32, v: u32) {
        let old = std::mem::replace(&mut self.caps[i as usize], v);
        if old != v {
            self.back.push(Back::Cap { i, old });
        }
    }
    fn set_reg(&mut self, i: u32, v: u32) {
        let old = std::mem::replace(&mut self.regs[i as usize], v);
        if old != v {
            self.back.push(Back::Reg { i, old });
        }
    }
    fn reference(&self, group: u32, icase: bool, back: bool, pos: usize) -> Option<usize> {
        let (a, b) = (
            self.caps[group as usize * 2],
            self.caps[group as usize * 2 + 1],
        );
        if a == NONE || b == NONE {
            return Some(pos);
        }
        let (a, b) = (a as usize, b as usize);
        let n = b - a;
        let from = if back { pos.checked_sub(n)? } else { pos };
        if from + n > self.s.len() {
            return None;
        }
        if !icase {
            // With Unicode it cannot end in the middle of a pair.
            let edge = if back { from } else { from + n };
            let split = self.u
                && edge > 0
                && edge < self.s.len()
                && (0xDC00..0xE000).contains(&self.s.unit(edge))
                && (0xD800..0xDC00).contains(&self.s.unit(edge - 1));
            return (!split && (0..n).all(|k| self.s.unit(a + k) == self.s.unit(from + k)))
                .then_some(edge);
        }
        let (mut i, mut j) = (a, from);
        while i < b {
            let (x, ni) = self.next(i)?;
            let (y, nj) = self.next(j)?;
            if x != y && canon(x, self.u) != canon(y, self.u) {
                return None;
            }
            (i, j) = (ni, nj);
        }
        Some(if back { from } else { j })
    }
    /// Goes back to the last branch. Nothing if none is left above `bottom`.
    fn undo(&mut self, bottom: usize) -> Option<(usize, usize)> {
        while self.back.len() > bottom {
            let top = self.back.len() - 1;
            match self.back[top] {
                Back::Cap { i, old } => self.caps[i as usize] = old,
                Back::Reg { i, old } => self.regs[i as usize] = old,
                Back::Branch { pc, pos } => {
                    self.back.pop();
                    return Some((pc as usize, pos as usize));
                }
                Back::Turn { reg, pc, pos } => {
                    self.back.pop();
                    self.set_reg(reg + 1, pos);
                    return Some((pc as usize, pos as usize));
                }
                Back::Less { pc, min, pos } => {
                    if pos > min {
                        let mut to = pos;
                        let mut dead = true;
                        while dead && to > min {
                            // In the middle of a pair there is nothing to give back.
                            to = (self.prev(to as usize).map_or(0, |p| p.1) as u32).max(min);
                            dead = self.dead(pc as usize, to as usize);
                        }
                        self.steps += (pos - to) as u64 >> 3;
                        if dead {
                            self.back.pop();
                            continue;
                        }
                        if to == min {
                            self.back.pop();
                        } else {
                            self.back[top] = Back::Less { pc, min, pos: to };
                        }
                        return Some((pc as usize, to as usize));
                    }
                }
                Back::More { pc, pos, left } => {
                    if let Some(n) = self.one(self.p.ops[pc as usize - 1], pos as usize) {
                        if left > 1 {
                            let left = if left == INF { INF } else { left - 1 };
                            self.back[top] = Back::More {
                                pc,
                                pos: n as u32,
                                left,
                            };
                        } else {
                            self.back.pop();
                        }
                        return Some((pc as usize, n));
                    }
                }
            }
            self.back.pop();
        }
        None
    }
    fn run(&mut self, mut pc: usize, mut pos: usize) -> Result<Option<usize>, Stop> {
        let bottom = self.back.len();
        loop {
            self.steps += 1;
            if self.steps >= self.next_look {
                self.next_look = self.steps + (1 << 16);
                if self.steps > MAX_STEPS || self.back.len() > MAX_BACK {
                    return Err(Stop::Limit);
                }
                if (self.poll)() {
                    return Err(Stop::Asked);
                }
            }
            let op = self.p.ops[pc];
            pc += 1;
            let ok = match op {
                Op::Char(_) | Op::Char2(..) | Op::Set(_) | Op::Any | Op::AnyLine => {
                    match self.one(op, pos) {
                        Some(n) => {
                            pos = n;
                            true
                        }
                        None => false,
                    }
                }
                Op::BackChar(_)
                | Op::BackChar2(..)
                | Op::BackSet(_)
                | Op::BackAny
                | Op::BackAnyLine => match self.one_back(op, pos) {
                    Some(n) => {
                        pos = n;
                        true
                    }
                    None => false,
                },
                Op::Split(a, b) => {
                    if self.dead(a as usize, pos) {
                        pc = b as usize;
                        continue;
                    }
                    if !self.dead(b as usize, pos) {
                        self.back.push(Back::Branch {
                            pc: b,
                            pos: pos as u32,
                        });
                    }
                    pc = a as usize;
                    true
                }
                Op::Jump(a) => {
                    pc = a as usize;
                    true
                }
                Op::Save(i) => {
                    self.set_cap(i, pos as u32);
                    true
                }
                Op::Clear(a, b) => {
                    (a..b).for_each(|i| self.set_cap(i, NONE));
                    true
                }
                Op::Run {
                    min,
                    max,
                    greedy,
                    keep,
                } => {
                    let op = self.p.ops[pc];
                    pc += 1;
                    let mut n = 0;
                    let goal = if greedy { max } else { min };
                    let mut least = pos;
                    while n < goal {
                        let Some(to) = self.one(op, pos) else { break };
                        pos = to;
                        n += 1;
                        if n == min {
                            least = pos;
                        }
                    }
                    self.steps += n as u64 >> 3;
                    if n < min {
                        false
                    } else {
                        if greedy && !keep && pos > least {
                            self.back.push(Back::Less {
                                pc: pc as u32,
                                min: least as u32,
                                pos: pos as u32,
                            });
                        } else if !greedy && max > min {
                            let left = if max == INF { INF } else { max - min };
                            self.back.push(Back::More {
                                pc: pc as u32,
                                pos: pos as u32,
                                left,
                            });
                        }
                        true
                    }
                }
                Op::SetReg(r) => {
                    self.set_reg(r, 0);
                    true
                }
                Op::Loop { reg, at } => {
                    let l = &self.p.loops[at as usize];
                    let n = self.regs[reg as usize];
                    if n >= l.max && l.max != INF {
                        pc = l.exit as usize;
                    } else {
                        if n >= l.min {
                            if !l.greedy {
                                self.back.push(Back::Turn {
                                    reg,
                                    pc: pc as u32,
                                    pos: pos as u32,
                                });
                                pc = l.exit as usize;
                                continue;
                            }
                            if self.dead(pc, pos) {
                                pc = l.exit as usize;
                                continue;
                            }
                            if !self.dead(l.exit as usize, pos) {
                                self.back.push(Back::Branch {
                                    pc: l.exit,
                                    pos: pos as u32,
                                });
                            }
                        }
                        self.set_reg(reg + 1, pos as u32);
                    }
                    true
                }
                Op::Turn { reg, at } => {
                    let n = self.regs[reg as usize];
                    if n >= self.p.loops[at as usize].min
                        && self.regs[reg as usize + 1] == pos as u32
                    {
                        false
                    } else {
                        self.set_reg(reg, n.saturating_add(1).min(INF - 1));
                        true
                    }
                }
                Op::Look { neg, end } => {
                    let from = self.back.len();
                    let r = self.run(pc, pos)?;
                    if r.is_some() && !neg {
                        // What it captured stays, and is undone if somebody goes back further.
                        let mut keep = from;
                        for i in from..self.back.len() {
                            if matches!(self.back[i], Back::Cap { .. } | Back::Reg { .. }) {
                                self.back[keep] = self.back[i];
                                keep += 1;
                            }
                        }
                        self.back.truncate(keep);
                    } else {
                        while self.back.len() > from {
                            match self.back.pop() {
                                Some(Back::Cap { i, old }) => self.caps[i as usize] = old,
                                Some(Back::Reg { i, old }) => self.regs[i as usize] = old,
                                _ => {}
                            }
                        }
                    }
                    pc = end as usize;
                    r.is_some() != neg
                }
                Op::Ref { group, icase, back } => match self.reference(group, icase, back, pos) {
                    Some(n) => {
                        pos = n;
                        true
                    }
                    None => false,
                },
                Op::RefAny { list, icase, back } => {
                    let set = |g: &&u32| {
                        self.caps[**g as usize * 2 + 1] != NONE
                            && self.caps[**g as usize * 2] != NONE
                    };
                    match self.p.lists[list as usize].iter().find(set) {
                        None => true,
                        Some(&g) => match self.reference(g, icase, back, pos) {
                            Some(n) => {
                                pos = n;
                                true
                            }
                            None => false,
                        },
                    }
                }
                Op::Start => pos == 0,
                Op::StartLine => pos == 0 || is_line(self.s.unit(pos - 1)),
                Op::End => pos == self.s.len(),
                Op::EndLine => pos == self.s.len() || is_line(self.s.unit(pos)),
                Op::Word { neg, .. } => {
                    (self.word_at(pos.checked_sub(1)) != self.word_at(Some(pos))) != neg
                }
                Op::Match | Op::LookEnd => return Ok(Some(pos)),
            };
            if !ok {
                match self.undo(bottom) {
                    Some((p, at)) => (pc, pos) = (p, at),
                    None => return Ok(None),
                }
            }
        }
    }
}

impl Program {
    /// Looks for a match from `at` on, or only there if `sticky`. Gives the limits of each group.
    pub fn exec(
        &self,
        t: &Text,
        at: usize,
        sticky: bool,
        poll: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Captures>, Stop> {
        match t {
            Text::L(s) => self.search(&s[..], at, sticky, poll),
            Text::U(s) => self.search(&s[..], at, sticky, poll),
        }
    }
    fn search<I: Input>(
        &self,
        s: I,
        at: usize,
        sticky: bool,
        poll: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Captures>, Stop> {
        if self.anchored && at > 0 {
            return Ok(None);
        }
        let mut m = Matcher {
            p: self,
            s,
            u: self.flags & (UNICODE | SETS) != 0,
            caps: vec![NONE; self.groups as usize * 2],
            regs: vec![0; self.regs as usize],
            back: self.scratch.take(),
            steps: 0,
            next_look: 1 << 16,
            poll,
        };
        let r = m.search(at, sticky || self.anchored);
        if m.back.capacity() <= 4096 {
            m.back.clear();
            self.scratch.set(m.back);
        }
        r
    }
}
impl<I: Input> Matcher<'_, I> {
    fn search(&mut self, at: usize, sticky: bool) -> Result<Option<Captures>, Stop> {
        let m = self;
        let s = m.s;
        let mut i = at;
        if m.u && i > 0 && i < s.len() && m.next(i - 1).is_some_and(|n| n.1 == i + 1) {
            i -= 1;
        }
        loop {
            if let Some(f) = &m.p.first {
                loop {
                    let Some((c, n)) = m.next(i) else {
                        return Ok(None);
                    };
                    if f.has(c) {
                        break;
                    }
                    if sticky {
                        return Ok(None);
                    }
                    i = n;
                }
            }
            if let Some(end) = m.run(0, i)? {
                m.caps[0] = i as u32;
                m.caps[1] = end as u32;
                return Ok(Some(
                    m.caps
                        .chunks(2)
                        .map(|c| (c[0] != NONE && c[1] != NONE).then_some((c[0], c[1])))
                        .collect(),
                ));
            }
            if sticky {
                return Ok(None);
            }
            match m.next(i) {
                Some((_, n)) => i = n,
                None => return Ok(None),
            }
        }
    }
}
/// Start and end of each group; nothing for those that took no part.
pub type Captures = Vec<Option<(u32, u32)>>;

/// Whether all of `text` is what the `pattern` of a field says, or `None` if the pattern is wrong. It can be asked
/// without an engine, and it gives up on those that would take too long.
pub fn fits(pattern: &str, text: &str) -> Option<bool> {
    let (flags, whole) = (
        Text::from("v"),
        Text::from(format!("^(?:{pattern})$").as_str()),
    );
    check(&Text::from(pattern), &flags).ok()?;
    let p = compile(&whole, &flags).ok()?;
    let mut left = 64;
    let mut poll = || {
        left -= 1;
        left <= 0
    };
    p.exec(&Text::from(text), 0, true, &mut poll)
        .ok()
        .map(|m| m.is_some())
}
