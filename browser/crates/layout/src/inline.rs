//! The content of a box with lines: a single text with everything inside, and what each part of it is.
use crate::{
    flow::{Flow, is_rtl},
    tree::BoxId,
};
use lb_css::{
    ComputedStyle,
    style::{
        Clear, Direction, Hyphens, LineBreak, OverflowWrap, TextCase, TextWrapMode, UnicodeBidi,
        WhiteSpaceCollapse, WordBreak,
    },
};
use lb_dom::NodeId;
use lb_text::{Break, BreakRules, Breaking, Language, Shaped, Speech, Strictness};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, OnceLock},
};

/// Stands in the text for what is not text.
const OBJECT: char = '\u{fffc}';

pub enum Item {
    Text(TextItem),
    /// `edge`: it starts here, and is not the rest of one that a block has cut.
    Open {
        id: BoxId,
        edge: bool,
        at: usize,
    },
    Close {
        id: BoxId,
        edge: bool,
        at: usize,
    },
    Atomic {
        id: BoxId,
        at: usize,
    },
    /// Floating or out of flow.
    Moved {
        id: BoxId,
        float: bool,
        at: usize,
    },
    Break {
        clear: Clear,
        at: usize,
    },
}

pub struct TextItem {
    pub node: Option<NodeId>,
    pub range: Range<usize>,
    pub style: Arc<ComputedStyle>,
    /// The inline it is in; `None` if it hangs from the container.
    pub parent: Option<BoxId>,
    /// Pairs of a byte of the text and one of the node, wherever the distance between them changes.
    pub map: Vec<(u32, u32)>,
    /// Where its words can be cut by themselves.
    pub language: Option<Language>,
    /// It is in Chinese or in Japanese.
    pub cjk: bool,
    /// How long what is written is, without what is added to make room for the caret.
    pub limit: usize,
}

impl TextItem {
    pub fn to_node(&self, byte: usize) -> usize {
        let i = self.map.partition_point(|m| m.0 as usize <= byte);
        let Some(m) = i.checked_sub(1).map(|i| self.map[i]) else {
            return 0;
        };
        let d = byte - m.0 as usize;
        // What has been collapsed or changed does not go beyond the next mark.
        let most = self.map.get(i).map_or(usize::MAX, |n| n.1 as usize);
        (m.1 as usize).saturating_add(d).min(most).min(self.limit)
    }
    pub fn byte_of(&self, byte: usize) -> usize {
        let i = self.map.partition_point(|m| m.1 as usize <= byte);
        let Some(m) = i.checked_sub(1).map(|i| self.map[i]) else {
            return self.range.start;
        };
        let most = self.map.get(i).map_or(self.range.end, |n| n.0 as usize);
        (m.0 as usize).saturating_add(byte - m.1 as usize).min(most)
    }
}

pub struct Inline {
    pub text: String,
    pub items: Vec<Item>,
    /// If there is anything that makes a line.
    pub has_content: bool,
    pub rtl: bool,
    plaintext: bool,
    needs_bidi: bool,
    units: OnceLock<Units>,
    pub first: Option<Box<FirstLine>>,
}

/// How the first line is, with `::first-line`.
pub struct FirstLine {
    /// Goes around everything in the line.
    pub id: BoxId,
    pub style: Arc<ComputedStyle>,
    /// By the address of the one that the same thing has in the other lines.
    styles: HashMap<usize, Arc<ComputedStyle>>,
    units: OnceLock<Units>,
}

impl FirstLine {
    pub fn of<'a>(&'a self, s: &'a Arc<ComputedStyle>) -> &'a Arc<ComputedStyle> {
        self.styles.get(&(Arc::as_ptr(s) as usize)).unwrap_or(s)
    }
}

/// `s`, that inherits from `from`, once `::first-line` is between them: what it has the same as `from` changes with what
/// it says, that is where `line` is not like `block`, its element.
pub fn inherit(
    s: &ComputedStyle,
    from: &ComputedStyle,
    block: &ComputedStyle,
    line: &ComputedStyle,
) -> ComputedStyle {
    let mut out = s.clone();
    macro_rules! each {
        ($group:ident: $($f:ident)+) => {
            let (a, b, c) = (&s.$group, &from.$group, &line.$group);
            let t = Arc::make_mut(&mut out.$group);
            $(if a.$f == b.$f && c.$f != block.$group.$f { t.$f.clone_from(&c.$f); })+
        };
    }
    each!(font: family size weight stretch style line_height letter_spacing word_spacing caps);
    each!(text: color fill_color shadow);
    if s.visited == from.visited && line.visited != block.visited {
        out.visited.clone_from(&line.visited);
    }
    out
}

pub struct Units {
    pub list: Vec<Unit>,
    pub breaks: Vec<Break>,
    pub rtl: bool,
}

/// What a line is filled with, in the order of the text.
pub enum Unit {
    Text {
        item: usize,
        range: Range<usize>,
        level: u8,
        shaped: Arc<Shaped>,
        tab: bool,
    },
    Item(usize, u8),
}

/// Fills an `Inline` while the document is traversed.
pub struct Builder {
    text: String,
    items: Vec<Item>,
    /// The last thing was a space that swallows those that follow.
    space: bool,
    content: bool,
    open: Vec<BoxId>,
    controls: Vec<u8>,
    rtl: bool,
    plaintext: bool,
    needs_bidi: bool,
    /// It is a password.
    pub masked: bool,
    /// What there is in the node before the text that is given.
    pub before: usize,
    /// With `hyphens: auto`, the one of the text that is given.
    pub language: Option<Language>,
    /// What it is written in, if it can matter.
    pub speech: Speech,
}

fn is_rtl_char(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x10800..=0x10fff | 0x1e800..=0x1efff
        | 0x200f | 0x202b | 0x202e | 0x2067)
}

/// Between two of these, a line break in the source is not a space.
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0xa4cf | 0xf900..=0xfaff | 0xfe30..=0xfe4f | 0xff00..=0xff60 | 0x20000..=0x3ffff)
}

impl Builder {
    pub fn new(style: &ComputedStyle) -> Self {
        let rtl = is_rtl(style);
        Self {
            text: String::new(),
            items: vec![],
            space: true,
            content: false,
            open: vec![],
            controls: vec![],
            rtl,
            plaintext: style.layout.unicode_bidi == UnicodeBidi::Plaintext,
            needs_bidi: rtl,
            masked: false,
            before: 0,
            language: None,
            speech: Speech::Other,
        }
    }

    pub fn has_items(&self) -> bool {
        !self.items.is_empty()
    }

    /// If it is more than spaces between two blocks.
    pub fn is_worth_it(&self) -> bool {
        self.content
            || self.items.iter().any(|i| {
                matches!(
                    i,
                    Item::Moved { .. } | Item::Atomic { .. } | Item::Break { .. }
                )
            })
            || self
                .items
                .iter()
                .any(|i| matches!(i, Item::Open { edge: true, .. }))
    }

    /// Only spaces, also if they are kept.
    pub fn is_blank(&self) -> bool {
        self.items.iter().all(|i| matches!(i, Item::Text(_)))
            && self
                .text
                .bytes()
                .all(|b| matches!(b, b' ' | b'\n' | b'\t' | b'\r' | 12))
    }

    pub fn finish(self) -> Inline {
        Inline {
            has_content: self.content,
            text: self.text,
            items: self.items,
            rtl: self.rtl,
            plaintext: self.plaintext,
            needs_bidi: self.needs_bidi,
            units: OnceLock::new(),
            first: None,
        }
    }

    pub fn open(&mut self, id: BoxId, style: &ComputedStyle, edge: bool) {
        let l = &style.layout;
        self.content |= edge && has_edges(style);
        let at = self.text.len();
        self.items.push(Item::Open { id, edge, at });
        self.open.push(id);
        let rtl = style.text.direction == Direction::Rtl;
        self.needs_bidi |= rtl;
        let c = match l.unicode_bidi {
            UnicodeBidi::Normal => "",
            UnicodeBidi::Embed if rtl => "\u{202b}",
            UnicodeBidi::Embed => "\u{202a}",
            UnicodeBidi::Isolate if rtl => "\u{2067}",
            UnicodeBidi::Isolate => "\u{2066}",
            UnicodeBidi::BidiOverride if rtl => "\u{202e}",
            UnicodeBidi::BidiOverride => "\u{202d}",
            UnicodeBidi::IsolateOverride if rtl => "\u{2068}\u{202e}",
            UnicodeBidi::IsolateOverride => "\u{2068}\u{202d}",
            UnicodeBidi::Plaintext => "\u{2068}",
        };
        self.needs_bidi |= matches!(
            l.unicode_bidi,
            UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
        );
        self.controls.push(match l.unicode_bidi {
            UnicodeBidi::Normal => 0,
            UnicodeBidi::Embed | UnicodeBidi::BidiOverride => 1,
            UnicodeBidi::IsolateOverride => 3,
            _ => 2,
        });
        self.text.push_str(c);
    }

    pub fn close(&mut self, id: BoxId, style: &ComputedStyle, edge: bool) {
        self.content |= edge && has_edges(style);
        let k = self.controls.pop().unwrap_or(0);
        if k & 1 != 0 {
            self.text.push('\u{202c}');
        }
        if k & 2 != 0 {
            self.text.push('\u{2069}');
        }
        self.open.pop();
        let at = self.text.len();
        self.items.push(Item::Close { id, edge, at });
    }

    pub fn atomic(&mut self, id: BoxId) {
        let at = self.text.len();
        self.text.push(OBJECT);
        self.items.push(Item::Atomic { id, at });
        self.space = false;
        self.content = true;
    }

    pub fn moved(&mut self, id: BoxId, float: bool) {
        let at = self.text.len();
        self.items.push(Item::Moved { id, float, at });
    }

    pub fn line_break(&mut self, clear: Clear) {
        self.trim_space();
        let at = self.text.len();
        self.text.push('\n');
        self.items.push(Item::Break { clear, at });
        self.space = true;
        self.content = true;
    }

    /// A collapsible space before a line break is not there.
    pub fn trim_space(&mut self) {
        if !self.space || !self.text.ends_with(' ') {
            return;
        }
        if let Some(Item::Text(t)) = self.items.last_mut()
            && t.range.end == self.text.len()
            && t.range.len() > 1
            && t.style.text.white_space == WhiteSpaceCollapse::Collapse
        {
            self.text.pop();
            t.range.end -= 1;
        }
    }

    pub fn text(&mut self, node: Option<NodeId>, source: &str, style: &Arc<ComputedStyle>) {
        let start = self.text.len();
        let mut map: Vec<(u32, u32)> = vec![];
        let t = &style.text;
        let case = t.transform.case;
        let collapse = matches!(
            t.white_space,
            WhiteSpaceCollapse::Collapse | WhiteSpaceCollapse::PreserveBreaks
        );
        let before = self.before;
        let mark = |map: &mut Vec<(u32, u32)>, here: usize, there: usize| {
            let there = there + before;
            let far = |m: &(u32, u32)| m.1 as i64 - m.0 as i64;
            let new = (here as u32, there as u32);
            if map.last().is_none_or(|m| far(m) != far(&new)) {
                map.push(new);
            }
        };
        let starts = |text: &str| {
            let mut back = text
                .chars()
                .rev()
                .filter(|c| !matches!(c, '\u{ad}' | '\u{2066}'..='\u{2069}'));
            // Between two letters these are part of the word; before the first one they are quotes.
            let last = match back.next() {
                Some('\'' | '’' | '·') => back.next(),
                c => c,
            };
            !last.is_some_and(char::is_alphanumeric)
        };
        let mut rest = source.char_indices().peekable();
        while let Some((i, ch)) = rest.next() {
            if collapse && matches!(ch, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                let mut lines = usize::from(ch == '\n');
                while let Some((_, n)) =
                    rest.next_if(|(_, n)| matches!(n, ' ' | '\t' | '\n' | '\r' | '\u{c}'))
                {
                    lines += usize::from(n == '\n');
                }
                if lines > 0 && t.white_space == WhiteSpaceCollapse::PreserveBreaks {
                    if self.space && self.text.len() > start && self.text.ends_with(' ') {
                        self.text.pop();
                    }
                    mark(&mut map, self.text.len(), i);
                    (0..lines).for_each(|_| self.text.push('\n'));
                    self.space = true;
                    self.content = true;
                    continue;
                }
                let next = rest.peek().map(|n| n.1);
                let wide = lines > 0
                    && self.text.chars().next_back().is_some_and(is_wide)
                    && next.is_some_and(is_wide);
                if !self.space && !wide {
                    mark(&mut map, self.text.len(), i);
                    self.text.push(' ');
                    self.space = true;
                }
                continue;
            }
            mark(&mut map, self.text.len(), i);
            let mut used = 1;
            match ch {
                _ if self.masked => self.text.push('•'),
                // The end of a line can come as one, as two or as the other one.
                '\r' if source[i + 1..].starts_with('\n') => continue,
                '\r' => self.text.push('\n'),
                ' ' if t.white_space == WhiteSpaceCollapse::PreserveSpaces => self.text.push(' '),
                '\t' | '\n' if t.white_space == WhiteSpaceCollapse::PreserveSpaces => {
                    self.text.push(' ');
                }
                _ if t.transform.full_width => self.text.push(full_width(ch)),
                _ => match case {
                    TextCase::None => self.text.push(ch),
                    TextCase::Uppercase => {
                        let before = source[..i].chars().next_back();
                        used = self.speech.upper(&source[i..], before, &mut self.text);
                    }
                    // At the end of a word the Greek sigma is another one.
                    TextCase::Lowercase
                        if ch == 'Σ'
                            && !starts(&self.text)
                            && !source[i + 2..].starts_with(char::is_alphabetic) =>
                    {
                        self.text.push('ς');
                    }
                    TextCase::Lowercase => {
                        used = self.speech.lower(&source[i..], &mut self.text);
                    }
                    TextCase::Capitalize if ch.is_alphabetic() && starts(&self.text) => {
                        used = self.speech.title(&source[i..], &mut self.text);
                    }
                    TextCase::Capitalize => self.text.push(ch),
                },
            }
            for _ in 1..used {
                rest.next();
            }
            self.space = false;
            self.content = true;
            self.needs_bidi |= is_rtl_char(ch);
        }
        if self.text.len() == start {
            return;
        }
        self.items.push(Item::Text(TextItem {
            node,
            range: start..self.text.len(),
            style: style.clone(),
            parent: self.open.last().copied(),
            map,
            language: self.language,
            cjk: self.speech == Speech::Cjk,
            limit: usize::MAX,
        }));
    }

    /// What is written in a field: there is always a last place for the caret, also when it is empty or after a break.
    pub fn field(&mut self, node: NodeId, value: &str, style: &Arc<ComputedStyle>) {
        let masked = self.masked;
        self.text(Some(node), value, style);
        self.masked = false;
        let at = self.text.len();
        self.text.push('\u{200b}');
        self.content = true;
        match self.items.last_mut() {
            Some(Item::Text(t)) if !value.is_empty() => {
                t.range.end = self.text.len();
                t.map.push((at as u32, value.len() as u32));
                t.limit = value.len();
            }
            _ => self.items.push(Item::Text(TextItem {
                node: Some(node),
                range: at..self.text.len(),
                style: style.clone(),
                parent: None,
                map: vec![(at as u32, 0)],
                language: None,
                cjk: false,
                limit: 0,
            })),
        }
        self.masked = masked;
    }
}

fn full_width(c: char) -> char {
    match c {
        ' ' => '\u{3000}',
        '!'..='~' => char::from_u32(c as u32 + 0xfee0).unwrap_or(c),
        c => c,
    }
}

pub fn wraps(s: &ComputedStyle) -> bool {
    s.text.wrap == TextWrapMode::Wrap
}

/// If a word that does not fit can be cut anywhere, and if that counts for its narrowest width.
pub fn cuts_words(s: &ComputedStyle) -> (bool, bool) {
    let t = &s.text;
    let anywhere =
        t.overflow_wrap == OverflowWrap::Anywhere || t.word_break == WordBreak::BreakWord;
    (
        anywhere || t.overflow_wrap == OverflowWrap::BreakWord,
        anywhere,
    )
}

fn rules(t: &TextItem) -> Breaking {
    let s = &t.style;
    let rules = match (s.text.line_break, s.text.word_break) {
        (LineBreak::Anywhere, _) => BreakRules::Anywhere,
        (_, WordBreak::BreakAll) => BreakRules::BreakAll,
        (_, WordBreak::KeepAll) => BreakRules::KeepAll,
        _ => BreakRules::Normal,
    };
    let strictness = match s.text.line_break {
        LineBreak::Loose => Strictness::Loose,
        LineBreak::Normal => Strictness::Normal,
        LineBreak::Strict => Strictness::Strict,
        LineBreak::Auto | LineBreak::Anywhere => Strictness::Auto,
    };
    Breaking {
        rules,
        strictness,
        cjk: t.cjk,
    }
}

impl Inline {
    /// The letters of all the text, and where it can be broken. It is done once.
    pub fn units(&self, e: &Flow) -> &Units {
        self.units.get_or_init(|| self.prepare(e, None))
    }

    pub fn same_direction(&self, o: &Self) -> bool {
        (self.rtl, self.plaintext, self.needs_bidi) == (o.rtl, o.plaintext, o.needs_bidi)
    }

    /// Those of one that is the same.
    pub fn take_units(&self, o: &mut Self) {
        if let Some(u) = o.units.take() {
            let _ = self.units.set(u);
        }
        if let (Some(a), Some(b)) = (&self.first, &mut o.first)
            && let Some(u) = b.units.take()
        {
            let _ = a.units.set(u);
        }
    }

    /// Those of the first line: the same ones, with other letters.
    pub fn first_units(&self, e: &Flow) -> &Units {
        match &self.first {
            Some(f) => f.units.get_or_init(|| self.prepare(e, Some(f))),
            None => self.units(e),
        }
    }

    /// The first line goes with `style`, and what is in it with what `dress` makes of its own.
    pub fn set_first(
        &mut self,
        id: BoxId,
        style: &Arc<ComputedStyle>,
        of: &dyn Fn(BoxId) -> Arc<ComputedStyle>,
        dress: &dyn Fn(&ComputedStyle) -> ComputedStyle,
    ) {
        let mut styles = HashMap::new();
        for i in &self.items {
            let s = match i {
                Item::Text(t) => t.style.clone(),
                Item::Open { id, .. } => of(*id),
                _ => continue,
            };
            styles
                .entry(Arc::as_ptr(&s) as usize)
                .or_insert_with(|| Arc::new(dress(&s)));
        }
        self.first = Some(Box::new(FirstLine {
            id,
            style: style.clone(),
            styles,
            units: OnceLock::new(),
        }));
    }

    fn prepare(&self, e: &Flow, first: Option<&FirstLine>) -> Units {
        let (levels, rtl) = if self.needs_bidi {
            lb_text::levels(&self.text, (!self.plaintext).then_some(self.rtl))
        } else {
            (vec![], false)
        };
        let base = u8::from(rtl);
        let level = |at: usize| levels.get(at).copied().unwrap_or(base);
        let mut list = vec![];
        for (n, item) in self.items.iter().enumerate() {
            match item {
                Item::Text(t) => {
                    let font = e.font(first.map_or(&t.style, |f| f.of(&t.style)));
                    let mut start = t.range.start;
                    // Same direction and without tabs in the middle.
                    for (i, c) in self.text[t.range.clone()].char_indices() {
                        let at = t.range.start + i;
                        let here = level(at);
                        let tab = c == '\t';
                        if at > start
                            && (tab || here != level(start) || self.text[start..].starts_with('\t'))
                        {
                            self.unit(&mut list, &font, n, start..at, level(start));
                            start = at;
                        }
                    }
                    if start < t.range.end {
                        self.unit(&mut list, &font, n, start..t.range.end, level(start));
                    }
                }
                Item::Open { at, .. }
                | Item::Atomic { at, .. }
                | Item::Moved { at, .. }
                | Item::Break { at, .. } => {
                    list.push(Unit::Item(n, level(*at)));
                }
                Item::Close { at, .. } => {
                    list.push(Unit::Item(n, level(at.saturating_sub(1))));
                }
            }
        }
        Units {
            list,
            breaks: self.breaks(),
            rtl,
        }
    }

    fn unit(
        &self,
        list: &mut Vec<Unit>,
        font: &lb_text::Selection,
        item: usize,
        range: Range<usize>,
        level: u8,
    ) {
        let text = &self.text[range.clone()];
        list.push(Unit::Text {
            item,
            level,
            shaped: font.shape(text, level % 2 == 1),
            tab: text == "\t",
            range,
        });
    }

    fn breaks(&self) -> Vec<Break> {
        let plain = |i: &Item| match i {
            Item::Text(t) => {
                wraps(&t.style)
                    && rules(t) == Breaking::default()
                    && t.language.is_none()
                    && t.style.text.white_space != WhiteSpaceCollapse::BreakSpaces
                    && t.style.text.hyphens != Hyphens::None
            }
            _ => true,
        };
        let mut all = lb_text::breaks(&self.text, BreakRules::Normal);
        // Next to an image the line can end even if there is a space that does not break.
        let hard = |c: Option<char>| c == Some('\u{a0}');
        for i in &self.items {
            let Item::Atomic { at, .. } = i else { continue };
            let end = at + OBJECT.len_utf8();
            let before = hard(self.text[..*at].chars().next_back());
            let after = hard(self.text.get(end..).and_then(|t| t.chars().next()));
            for (at, _) in [(*at, before), (end, after)].iter().filter(|x| x.1) {
                if let Err(n) = all.binary_search_by_key(at, |b| b.at) {
                    let b = Break {
                        at: *at,
                        forced: false,
                        hyphen: false,
                    };
                    all.insert(n, b);
                }
            }
        }
        if self.items.iter().all(plain) {
            return all;
        }
        let texts: Vec<&TextItem> = (self.items.iter())
            .filter_map(|i| match i {
                Item::Text(t) => Some(t),
                _ => None,
            })
            .collect();
        // Those that follow each other with the same rules are read together.
        for same in texts.chunk_by(|a, b| {
            a.range.end == b.range.start
                && rules(a) == rules(b)
                && wraps(&a.style) == wraps(&b.style)
        }) {
            let (Some(a), Some(z)) = (same.first(), same.last()) else {
                continue;
            };
            let how = rules(a);
            if !wraps(&a.style) || how == Breaking::default() {
                continue;
            }
            let (first, end) = (a.range.start, z.range.end);
            let edge = all.iter().find(|b| b.at == end).copied();
            all.retain(|b| b.forced || b.at <= first || b.at > end);
            let mine = lb_text::breaks(&self.text[first..end], how);
            all.extend(mine.iter().filter(|b| !b.forced).map(|b| Break {
                at: b.at + first,
                ..*b
            }));
            all.extend(edge.filter(|b| !b.forced));
            // Its edges are also between two letters.
            if how.rules != BreakRules::BreakAll {
                continue;
            }
            for at in [first, end] {
                let near = |c: Option<char>| c.map(String::from).unwrap_or_default();
                let pair = near(self.text[..at].chars().next_back());
                let after = near(self.text[at..].chars().next());
                let found = lb_text::breaks(&format!("{pair}{after}"), how);
                if after != OBJECT.to_string() && found.iter().any(|b| b.at == pair.len()) {
                    all.push(Break {
                        at,
                        forced: false,
                        hyphen: false,
                    });
                }
            }
        }
        for t in &texts {
            let inside = |b: &Break| b.at > t.range.start && b.at <= t.range.end;
            if !wraps(&t.style) {
                // The end of the text counts too: what decides is what goes before.
                all.retain(|b| b.forced || !inside(b));
            }
            if t.style.text.white_space == WhiteSpaceCollapse::BreakSpaces && wraps(&t.style) {
                // They take up room, and the line can end after any of them.
                let text = self.text[t.range.clone()].char_indices();
                let ends = text.filter(|(_, c)| matches!(c, ' ' | '\t' | '\u{3000}'));
                all.extend(ends.map(|(i, c)| Break {
                    at: t.range.start + i + c.len_utf8(),
                    forced: false,
                    hyphen: false,
                }));
            }
            if t.style.text.hyphens == Hyphens::None {
                all.retain(|b| b.forced || !b.hyphen || !inside(b));
            }
        }
        self.cut_words(&texts, &mut all);
        all.sort_by_key(|b| (b.at, !b.forced, b.hyphen));
        all.dedup_by_key(|b| b.at);
        all.retain(|b| b.at < self.text.len() || b.forced);
        all
    }

    /// Where the words can be cut by themselves: whole, although they are in several inlines.
    fn cut_words(&self, texts: &[&TextItem], all: &mut Vec<Break>) {
        if texts.iter().all(|t| t.language.is_none()) {
            return;
        }
        let mut n = 0;
        for (from, word) in lb_text::words(&self.text) {
            let end = from + word.len();
            while texts.get(n).is_some_and(|t| t.range.end <= from) {
                n += 1;
            }
            let Some(l) = texts.get(n).and_then(|t| t.language) else {
                continue;
            };
            let mut over = texts[n..].iter().take_while(|t| t.range.start < end);
            if !over.all(|t| t.language == Some(l) && wraps(&t.style)) {
                continue;
            }
            // Each side of an apostrophe goes by itself.
            let mut at = from;
            for part in word.split_inclusive(['\'', '’']) {
                let letters = part.trim_end_matches(['\'', '’']);
                // One that has its own ones knows better.
                if letters.chars().all(char::is_alphabetic) {
                    all.extend(lb_text::hyphens(letters, l).into_iter().map(|b| Break {
                        at: at + b,
                        forced: false,
                        hyphen: true,
                    }));
                }
                at += part.len();
            }
        }
    }

    pub fn text_item(&self, n: usize) -> Option<&TextItem> {
        match self.items.get(n)? {
            Item::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// It is seen although there is nothing in it.
fn has_edges(style: &ComputedStyle) -> bool {
    let (l, w) = (&style.layout, &style.border.width);
    [&l.padding.left, &l.padding.right, &w.left, &w.right]
        .iter()
        .any(|v| !v.is_zero())
        || [&l.margin.left, &l.margin.right]
            .iter()
            .any(|m| m.resolve(1.0).is_some_and(|v| v != 0.0))
}
