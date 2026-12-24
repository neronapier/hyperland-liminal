//! `property: value`, in a rule or in a `style` attribute.
use crate::css::Writer;
use crate::parser::{Options, Parser};
use crate::properties::{Id, LOGICAL, Logical, Value};
use crate::shorthands::{Join, SHORTHANDS, Shorthand, canonical};
use crate::style::{AnimationComposition, ComputedStyle, Easing};
use crate::tokens::{Token, preprocess, tokenize, write_ident};
use std::cell::Cell;
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Property {
    Longhand(Id),
    /// By its place in `LOGICAL`.
    Logical(u8),
    /// With its two dashes.
    Custom(Arc<str>),
}

impl Property {
    pub fn logical(&self) -> Option<&'static Logical> {
        match self {
            Self::Logical(n) => LOGICAL.get(usize::from(*n)),
            _ => None,
        }
    }
    /// The one it is, or one that reads the same values.
    pub fn any_id(&self) -> Id {
        match self {
            Self::Longhand(id) => *id,
            _ => self.logical().map_or(Id::Color, |l| l.to[0]),
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Longhand(id) => id.name(),
            Self::Logical(_) => self.logical().map_or("", |l| l.name),
            Self::Custom(n) => n,
        }
    }
}

/// What every property accepts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Wide {
    Initial,
    Inherit,
    Unset,
    Revert,
    RevertLayer,
}

/// Words that mean something in any property, so nothing can be called like that without quotes.
pub(crate) fn is_reserved(name: &str) -> bool {
    Wide::from_name(name).is_some()
        || name.eq_ignore_ascii_case("default")
        || name.eq_ignore_ascii_case("none")
}

impl Wide {
    pub fn from_name(name: &str) -> Option<Self> {
        const ALL: [Wide; 5] = [
            Wide::Initial,
            Wide::Inherit,
            Wide::Unset,
            Wide::Revert,
            Wide::RevertLayer,
        ];
        ALL.into_iter()
            .find(|w| name.eq_ignore_ascii_case(w.name()))
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Initial => "initial",
            Self::Inherit => "inherit",
            Self::Unset => "unset",
            Self::Revert => "revert",
            Self::RevertLayer => "revert-layer",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Declared {
    Value(Value),
    /// A shorthand did not mention it.
    Omitted,
    Wide(Wide),
    /// It has to wait until there is an element, for its variables or for its font.
    Unparsed(Arc<Unparsed>),
    /// Of a custom property: its text, and whether it uses others.
    Custom(Arc<str>, bool),
}

#[derive(PartialEq, Debug)]
pub(crate) struct Unparsed {
    pub text: Box<str>,
    /// The one that was written, if it was not the property itself.
    pub shorthand: Option<&'static str>,
    pub base: Option<Arc<str>>,
    pub quirks: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Declaration {
    pub property: Property,
    pub value: Declared,
    pub important: bool,
}

pub(crate) fn find_longhand(name: &str) -> Option<Property> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static NAMES: OnceLock<HashMap<&'static str, Property>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let own = Id::ALL
            .iter()
            .map(|id| (id.name(), Property::Longhand(*id)));
        let logical = LOGICAL.iter().enumerate();
        own.chain(logical.map(|(n, l)| (l.name, Property::Logical(n as u8))))
            .collect()
    });
    names.get(name).cloned()
}

pub(crate) fn find_shorthand(name: &str) -> Option<&'static Shorthand> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static NAMES: OnceLock<HashMap<&'static str, &'static Shorthand>> = OnceLock::new();
    NAMES
        .get_or_init(|| SHORTHANDS.iter().map(|s| (s.name, s)).collect())
        .get(name)
        .copied()
}

/// Until the comma, something; and if there is a block, only the block, with something inside.
fn argument(p: &mut Parser) -> bool {
    let (mut parts, mut block) = (0, false);
    while let Some(t) = p.peek() {
        match t {
            Token::Comma => break,
            Token::Brace => {
                p.next();
                block = true;
                if p.inside().at_end() {
                    return false;
                }
            }
            _ => {
                p.skip_spaces();
                p.skip();
            }
        }
        parts += 1;
    }
    parts > 0 && (!block || parts == 1)
}

/// If it starts with a block, it cannot be mixed with anything else.
fn fallback(mut p: Parser) -> bool {
    if p.peek() != Some(&Token::Brace) {
        return true;
    }
    p.next();
    p.inside();
    p.at_end()
}

/// `true` if there is some `var()` or `env()`, and `None` if one of them, or the value itself, is badly written.
pub(crate) fn scan(mut p: Parser) -> Option<bool> {
    let mut found = false;
    let mut brace = false;
    let mut depth_ends: Vec<usize> = vec![];
    while let Some(t) = p.raw() {
        while depth_ends.last().is_some_and(|e| p.at > *e + 1) {
            depth_ends.pop();
        }
        match t {
            Token::BadString | Token::BadUrl => return None,
            Token::Close(_) => {
                // The one of an open block is right where it said it would be.
                if depth_ends.last() != Some(&(p.at - 1)) {
                    return None;
                }
                depth_ends.pop();
            }
            Token::Semicolon | Token::Delim('!') if depth_ends.is_empty() => return None,
            Token::Function(name) => {
                let is_var = name.eq_ignore_ascii_case("var");
                if is_var || name.eq_ignore_ascii_case("env") {
                    let mut inner = Parser { ..p }.inside();
                    if is_var {
                        // What the name turns out to be is only known with everything in its place.
                        if !argument(&mut inner) {
                            return None;
                        }
                    } else {
                        inner.any_ident()?;
                        while inner.integer(0).is_some() {}
                    }
                    if !inner.at_end() && !(inner.comma() && fallback(inner)) {
                        return None;
                    }
                    found = true;
                }
                depth_ends.push(p.tokens[p.at - 1].close as usize);
            }
            Token::Paren | Token::Bracket => depth_ends.push(p.tokens[p.at - 1].close as usize),
            Token::Brace => {
                brace |= depth_ends.is_empty();
                depth_ends.push(p.tokens[p.at - 1].close as usize);
            }
            _ => {}
        }
    }
    // In normal properties a `{}` can only be the whole value, and then there is none that accepts it.
    if brace && found { None } else { Some(found) }
}

/// Adds what `name: value` means to `out`. `false` if it is not valid.
pub(crate) fn declare(
    name: &str,
    value: Parser,
    important: bool,
    out: &mut Vec<Declaration>,
) -> bool {
    let wide = {
        let mut p = value;
        p.any_ident()
            .filter(|_| p.at_end())
            .and_then(Wide::from_name)
    };
    if name.starts_with("--") {
        if name.len() == 2 {
            return false;
        }
        let property = Property::Custom(name.into());
        let value = match wide {
            Some(w) => Declared::Wide(w),
            None => match scan_custom(value) {
                Some(uses) => Declared::Custom(value.rest().into(), uses),
                None => return false,
            },
        };
        out.push(Declaration {
            property,
            value,
            important,
        });
        return true;
    }
    let lower = name.to_ascii_lowercase();
    let name = canonical(&lower);
    let options = Options {
        prefixed: lower.starts_with("-webkit-"),
        ..value.options
    };
    let value = shorten(value, options);
    if name == "all" {
        let Some(w) = wide else { return false };
        let ids = Id::ALL
            .iter()
            .filter(|id| !matches!(id, Id::Direction | Id::UnicodeBidi));
        out.extend(ids.map(|id| Declaration {
            property: Property::Longhand(*id),
            value: Declared::Wide(w),
            important,
        }));
        return true;
    }
    let longhand = find_longhand(name);
    let shorthand = if longhand.is_none() {
        find_shorthand(name)
    } else {
        None
    };
    let own: [Property; 1];
    let parts: &[Property] = match (&longhand, shorthand) {
        (Some(l), _) => {
            own = [l.clone()];
            &own
        }
        (None, Some(s)) => s.parts,
        (None, None) => return false,
    };
    let mut all = |v: Declared| {
        out.extend(parts.iter().map(|p| Declaration {
            property: p.clone(),
            value: v.clone(),
            important,
        }));
        true
    };
    if let Some(w) = wide {
        return all(Declared::Wide(w));
    }
    let unparsed = |p: Parser| {
        Declared::Unparsed(Arc::new(Unparsed {
            text: p.rest().into(),
            shorthand: shorthand.map(|s| s.name),
            base: p.options.base.cloned(),
            quirks: p.options.quirks,
        }))
    };
    match scan(value) {
        None => return false,
        Some(true) => return all(unparsed(value)),
        Some(false) => {}
    }
    let wanted = Cell::new(false);
    // With shorter names for the lifetimes: the cell only has to last while it is read.
    let read = |out: &mut Vec<Declaration>| -> bool {
        let options = Options {
            wanted: Some(&wanted),
            ..value.options
        };
        read_parts(
            longhand.as_ref(),
            shorthand,
            shorten(value, options),
            important,
            out,
        )
    };
    if read(out) {
        return true;
    }
    if wanted.get() {
        let v = unparsed(value);
        out.extend(parts.iter().map(|p| Declaration {
            property: p.clone(),
            value: v.clone(),
            important,
        }));
        return true;
    }
    false
}

fn shorten<'a>(p: Parser<'a>, options: Options<'a>) -> Parser<'a> {
    Parser { options, ..p }
}

/// Without variables.
pub(crate) fn read_parts(
    longhand: Option<&Property>,
    shorthand: Option<&'static Shorthand>,
    mut p: Parser,
    important: bool,
    out: &mut Vec<Declaration>,
) -> bool {
    let quirks = p.options.quirks;
    if let Some(l) = longhand {
        let id = l.any_id();
        p.options.quirks = quirks && matches!(l, Property::Longhand(_)) && id.has_quirks();
        return match id.read(p) {
            Some(v) => {
                out.push(Declaration {
                    property: l.clone(),
                    value: Declared::Value(v),
                    important,
                });
                true
            }
            None => false,
        };
    }
    let Some(s) = shorthand else { return false };
    p.options.quirks = quirks
        && matches!(
            s.name,
            "margin" | "padding" | "inset" | "border-width" | "border-color"
        );
    let mut read = Vec::with_capacity(s.parts.len());
    if (s.read)(&mut p, s.parts, &mut read).is_none() || !p.at_end() {
        return false;
    }
    let start = out.len();
    out.extend(read.into_iter().map(|(property, value)| Declaration {
        property,
        value,
        important,
    }));
    for part in s.parts {
        if !out[start..].iter().any(|d| d.property == *part) {
            out.push(Declaration {
                property: part.clone(),
                value: Declared::Omitted,
                important,
            });
        }
    }
    true
}

fn scan_custom(p: Parser) -> Option<bool> {
    let mut has_brace = p;
    // A block is a perfectly good value here.
    let mut outside = false;
    while let Some(t) = has_brace.skip() {
        outside |= *t == Token::Brace;
    }
    if !outside {
        return scan(p);
    }
    // `scan` refuses `{}` next to a `var()`, but in a custom property it is fine.
    let mut q = p;
    let mut found = false;
    while let Some(t) = q.raw() {
        match t {
            Token::BadString | Token::BadUrl => return None,
            Token::Function(n) => {
                found |= n.eq_ignore_ascii_case("var") || n.eq_ignore_ascii_case("env")
            }
            _ => {}
        }
    }
    Some(found)
}

/// The end of the declaration that starts here, without its `;`, and whether it says `!important`. `None` if there is
/// a `{` and there cannot be one: then it is a rule, as `a:hover {`.
fn value_of<'i>(p: &mut Parser<'i>, braces: bool) -> Option<(Parser<'i>, bool)> {
    p.skip_spaces();
    let start = p.at;
    while let Some(t) = p.peek_raw() {
        match t {
            Token::Semicolon => break,
            Token::Brace if !braces => return None,
            _ => p.skip(),
        };
    }
    let mut value = Parser {
        at: start,
        end: p.at,
        ..*p
    };
    p.raw();
    let trim = |value: &mut Parser| {
        while value.end > value.at && value.tokens[value.end - 1].token == Token::Space {
            value.end -= 1;
        }
    };
    trim(&mut value);
    let last =
        |v: &Parser, f: &dyn Fn(&Token) -> bool| v.end > v.at && f(&v.tokens[v.end - 1].token);
    let mut important = false;
    let back = value;
    if last(
        &value,
        &|t| matches!(t, Token::Ident(i) if i.eq_ignore_ascii_case("important")),
    ) {
        value.end -= 1;
        trim(&mut value);
        if last(&value, &|t| *t == Token::Delim('!')) {
            value.end -= 1;
            trim(&mut value);
            important = true;
        } else {
            value = back;
        }
    }
    Some((value, important))
}

/// One declaration, with its `;`. `None`, and `p` stays where it was, if it does not even look like one; `Some(false)`
/// if it does but it is not valid.
pub(crate) fn declaration(p: &mut Parser, out: &mut Vec<Declaration>) -> Option<bool> {
    let (name, value, important) = p.attempt(|p| {
        let name = p.any_ident()?;
        (*p.next()? == Token::Colon).then_some(())?;
        let (value, important) = value_of(p, name.starts_with("--"))?;
        Some((name, value, important))
    })?;
    Some(declare(name, value, important, out))
}

/// The declarations of an element or of a rule, as scripts see them: `element.style`.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Declarations {
    pub(crate) items: Vec<Declaration>,
}

impl Declarations {
    /// What a frame of an animation says about how to go to the next one, which is not animated.
    pub(crate) fn take_frame_options(&mut self) -> (Option<Easing>, Option<AnimationComposition>) {
        let (mut easing, mut composition) = (None, None);
        self.items.retain(|d| {
            match (&d.property, &d.value) {
                (_, Declared::Value(Value::AnimationTimingFunction(e))) => {
                    easing = e.first().cloned()
                }
                (_, Declared::Value(Value::AnimationComposition(c))) => {
                    composition = c.first().copied()
                }
                (Property::Longhand(id), _) if id.group() == "motion" => {}
                _ => return true,
            }
            false
        });
        (easing, composition)
    }

    /// From the text of a `style` attribute.
    pub fn parse(text: &str) -> Self {
        Self::parse_with(text, false)
    }

    pub(crate) fn parse_with(text: &str, quirks: bool) -> Self {
        let text = preprocess(text);
        let tokens = tokenize(&text);
        let mut p = Parser::new(
            &text,
            &tokens,
            Options {
                quirks,
                ..Default::default()
            },
        );
        let mut out = Self::default();
        let mut read = vec![];
        while !p.at_end() {
            if declaration(&mut p, &mut read).is_none() {
                skip_declaration(&mut p);
            }
        }
        out.extend(read);
        out
    }

    /// The last one of each property wins, unless the one before was important and this one is not.
    pub(crate) fn extend(&mut self, new: Vec<Declaration>) {
        use std::collections::HashMap;
        self.items.extend(new);
        let mut best: HashMap<Property, usize> = HashMap::with_capacity(self.items.len());
        for (n, d) in self.items.iter().enumerate() {
            match best.get(&d.property) {
                Some(&b) if self.items[b].important && !d.important => {}
                _ => {
                    best.insert(d.property.clone(), n);
                }
            }
        }
        if best.len() < self.items.len() {
            let mut n = 0;
            self.items.retain(|d| {
                n += 1;
                best.get(&d.property) == Some(&(n - 1))
            });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The names, in order and without shorthands (`style[0]`).
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.items.iter().map(|d| d.property.name())
    }

    fn find(&self, p: &Property) -> Option<&Declaration> {
        self.items.iter().find(|d| d.property == *p)
    }

    /// `getPropertyValue()`: empty if it is not there, or if a shorthand cannot be written.
    pub fn get(&self, name: &str) -> String {
        let (longhand, shorthand) = lookup(name);
        if let Some(l) = longhand {
            return self
                .find(&l)
                .map_or(String::new(), |d| written(&d.value, &d.property));
        }
        let Some(s) = shorthand else {
            return String::new();
        };
        let Some(all) = s
            .parts
            .iter()
            .map(|p| self.find(p))
            .collect::<Option<Vec<_>>>()
        else {
            return String::new();
        };
        let equal = |f: fn(&Declaration) -> bool| all.iter().all(|d| f(d) == f(all[0]));
        if !equal(|d| d.important) {
            return String::new();
        }
        if let Declared::Unparsed(u) = &all[0].value {
            let same = all
                .iter()
                .all(|d| matches!(&d.value, Declared::Unparsed(v) if Arc::ptr_eq(u, v)));
            return if same {
                u.text.to_string()
            } else {
                String::new()
            };
        }
        if let Declared::Wide(w) = &all[0].value {
            let same = all.iter().all(|d| d.value == all[0].value);
            return if same { w.name().into() } else { String::new() };
        }
        if all
            .iter()
            .any(|d| matches!(d.value, Declared::Unparsed(_) | Declared::Wide(_)))
        {
            return String::new();
        }
        let texts: Vec<String> = all.iter().map(|d| written(&d.value, &d.property)).collect();
        join(s, &texts).unwrap_or_default()
    }

    /// `getPropertyPriority()`.
    pub fn is_important(&self, name: &str) -> bool {
        parts_of(name).is_some_and(|p| p.iter().all(|p| self.find(p).is_some_and(|d| d.important)))
    }

    /// `setProperty()`. An empty value removes it. `false`, and nothing changes, if it is not valid.
    pub fn set(&mut self, name: &str, value: &str, important: bool) -> bool {
        if value.trim().is_empty() {
            return self.remove(name);
        }
        let text = preprocess(value);
        let tokens = tokenize(&text);
        let p = Parser::new(&text, &tokens, Options::default());
        let mut read = vec![];
        if !declare(name, p, important, &mut read) {
            return false;
        }
        for new in read {
            // In its place, as browsers do.
            match self.items.iter_mut().find(|d| d.property == new.property) {
                Some(d) => *d = new,
                None => self.items.push(new),
            }
        }
        true
    }

    /// `false` if it was not there.
    pub fn remove(&mut self, name: &str) -> bool {
        let Some(parts) = parts_of(name) else {
            return false;
        };
        let before = self.items.len();
        self.items.retain(|d| !parts.contains(&d.property));
        self.items.len() < before
    }

    /// `cssText`, or what the `style` attribute has to say now.
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut done = vec![false; self.items.len()];
        let mut add = |name: &str, value: &str, important: bool| {
            if !out.is_empty() {
                out.push(' ');
            }
            if name.starts_with("--") {
                write_ident(name, &mut out);
            } else {
                out.push_str(name);
            }
            out.push_str(": ");
            out.push_str(value);
            out.push_str(if important { " !important;" } else { ";" });
        };
        for (n, d) in self.items.iter().enumerate() {
            if done[n] {
                continue;
            }
            // The largest shorthand that says the same.
            let mut candidates: Vec<&Shorthand> = SHORTHANDS
                .iter()
                .filter(|s| s.parts.contains(&d.property))
                .collect();
            candidates.sort_by_key(|s| std::cmp::Reverse(s.parts.len()));
            let mut written_as_one = false;
            for s in candidates {
                let places: Option<Vec<usize>> = s
                    .parts
                    .iter()
                    .map(|p| self.items.iter().position(|d| d.property == *p))
                    .collect();
                let Some(places) = places else { continue };
                if places.iter().any(|&n| done[n]) {
                    continue;
                }
                let text = self.get(s.name);
                if !text.is_empty() {
                    add(s.name, &text, d.important);
                    places.iter().for_each(|&n| done[n] = true);
                    written_as_one = true;
                    break;
                }
            }
            if !written_as_one {
                add(
                    d.property.name(),
                    &written(&d.value, &d.property),
                    d.important,
                );
            }
        }
        out
    }
}

pub(crate) fn skip_declaration(p: &mut Parser) {
    while let Some(t) = p.skip() {
        if *t == Token::Semicolon {
            break;
        }
    }
}

/// The property called like this, or the shorthand.
pub(crate) fn lookup(name: &str) -> (Option<Property>, Option<&'static Shorthand>) {
    if name.starts_with("--") {
        return (Some(Property::Custom(name.into())), None);
    }
    let lower = name.to_ascii_lowercase();
    let name = canonical(&lower);
    (find_longhand(name), find_shorthand(name))
}

pub(crate) fn parts_of(name: &str) -> Option<Vec<Property>> {
    match lookup(name) {
        (Some(p), _) => Some(vec![p]),
        (None, Some(s)) => Some(s.parts.to_vec()),
        _ => None,
    }
}

fn written(v: &Declared, p: &Property) -> String {
    match v {
        Declared::Value(v) => {
            let mut w = Writer::default();
            v.write(&mut w);
            w.out
        }
        Declared::Omitted => initial_text(p.any_id()),
        Declared::Wide(w) => w.name().into(),
        // Of a shorthand there is nothing that can be said of each one.
        Declared::Unparsed(u) if u.shorthand.is_some() => String::new(),
        Declared::Unparsed(u) => u.text.to_string(),
        Declared::Custom(t, _) => t.to_string(),
    }
}

pub(crate) fn initial_text(id: Id) -> String {
    match id {
        // As it is declared, not as it ends up when there is no line.
        Id::BorderTopWidth
        | Id::BorderRightWidth
        | Id::BorderBottomWidth
        | Id::BorderLeftWidth
        | Id::OutlineWidth
        | Id::ColumnRuleWidth => "medium".into(),
        Id::FontSize => "medium".into(),
        _ => {
            let mut w = Writer::default();
            id.write(ComputedStyle::initial(), &mut w);
            w.out
        }
    }
}

/// A shorthand from the texts of its parts. `None` if there is no way to say it.
pub(crate) fn join(s: &Shorthand, texts: &[String]) -> Option<String> {
    let t = |n: usize| texts[n].as_str();
    let initial = |n: usize| initial_text(s.parts[n].any_id());
    let is_initial = |n: usize| {
        let i = initial(n);
        t(n) == i || (i == "medium" && t(n) == "3px")
    };
    let four = |v: [&str; 4]| {
        let [a, b, c, d] = v;
        if b != d {
            format!("{a} {b} {c} {d}")
        } else if a != c {
            format!("{a} {b} {c}")
        } else if a != b {
            format!("{a} {b}")
        } else {
            a.to_owned()
        }
    };
    let words = |numbers: &mut dyn Iterator<Item = usize>| {
        let some: Vec<&str> = numbers.filter(|&n| !is_initial(n)).map(t).collect();
        (!some.is_empty()).then(|| some.join(" "))
    };
    match s.join {
        Join::Sides => Some(four([t(0), t(1), t(2), t(3)])),
        Join::Pair if t(0) == t(1) => Some(texts[0].clone()),
        Join::Pair => Some(format!("{} {}", t(0), t(1))),
        Join::Words => Some(
            words(&mut (0..texts.len())).unwrap_or_else(|| match s.name {
                "border-top" | "border-right" | "border-bottom" | "border-left" => "medium".into(),
                "columns" => "auto".into(),
                "text-wrap" => "wrap".into(),
                "list-style" => "outside".into(),
                "font-variant" => "normal".into(),
                "flex-flow" => "row".into(),
                n if n.starts_with("border-") => "medium".into(),
                _ => "none".into(),
            }),
        ),
        Join::Border => {
            let kinds = if s.name == "border" { 4 } else { 2 };
            let same = |n: usize| (1..kinds).all(|k| t(n * kinds) == t(n * kinds + k));
            if !(0..3).all(same) || !(3 * kinds..texts.len()).all(is_initial) {
                return None;
            }
            Some(words(&mut (0..3).map(|n| n * kinds)).unwrap_or_else(|| "medium".into()))
        }
        Join::Layers => layers(s, texts),
        Join::Special => special(s.name, texts, &is_initial, &four),
    }
}

/// Splits by the commas that are not inside of anything.
fn split_commas(s: &str) -> Vec<&str> {
    let tokens = tokenize(s);
    let mut p = Parser::new(s, &tokens, Options::default());
    let (mut out, mut start) = (vec![], 0);
    while let Some(t) = p.skip() {
        if *t == Token::Comma {
            out.push(p.slice_of(s, start, p.at - 1));
            start = p.at;
        }
    }
    out.push(p.slice_of(s, start, p.at));
    out
}

/// If one says from which edge it goes, the other one has to say it too.
fn both_axes(x: &str, y: &str) -> String {
    let away = |s: &str| {
        ["left ", "right ", "top ", "bottom "]
            .iter()
            .any(|e| s.starts_with(e))
    };
    let length = |s: &str| !s.starts_with(|c: char| "lrtb".contains(c)) && s != "center";
    let edge = |name: &str, s: &str, other: &str| {
        if away(other) && (length(s) || s.starts_with("calc(")) {
            format!("{name} {s}")
        } else {
            s.to_owned()
        }
    };
    format!("{} {}", edge("left", x, y), edge("top", y, x))
}

fn layers(s: &Shorthand, texts: &[String]) -> Option<String> {
    let background = matches!(s.name, "background" | "mask");
    let lists: Vec<Vec<&str>> = texts.iter().map(|t| split_commas(t)).collect();
    let count = lists[if s.name == "animation" { 7 } else { 0 }].len();
    let color = (s.name == "background").then_some(8);
    let composition = (s.name == "animation").then_some(8);
    if (0..lists.len()).any(|n| ![color, composition].contains(&Some(n)) && lists[n].len() != count)
    {
        return None;
    }
    let initial: Vec<String> = s.parts.iter().map(|p| initial_text(p.any_id())).collect();
    let mut out = vec![];
    for layer in 0..count {
        let mut words: Vec<String> = vec![];
        for (n, list) in lists.iter().enumerate() {
            let v = if Some(n) == color {
                if layer + 1 < count {
                    continue;
                }
                list[0]
            } else if Some(n) == composition {
                list.iter().find(|v| **v != "replace").unwrap_or(&list[0])
            } else {
                list[layer]
            };
            if background {
                match n {
                    1 => {
                        // Position and size go together.
                        let (y, size) = (lists[2][layer], lists[3][layer]);
                        if v != "0%" || y != "0%" || size != "auto" {
                            words.push(both_axes(v, y));
                        }
                        if size != "auto" {
                            words.push(format!("/ {size}"));
                        }
                        continue;
                    }
                    2 | 3 => continue,
                    _ => {}
                }
                let (origin, clip) = if color.is_some() { (6, 7) } else { (5, 6) };
                if n == origin {
                    let c = lists[clip][layer];
                    if v == c {
                        if color.is_some() || v != initial[n] {
                            words.push(v.to_owned());
                        }
                    } else if v != initial[origin] || c != initial[clip] {
                        words.push(format!("{v} {c}"));
                    }
                    continue;
                }
                if n == clip {
                    continue;
                }
            }
            if s.name == "transition" && n == 1 && v == "0s" && lists[3][layer] != "0s" {
                words.push(v.to_owned());
            }
            if s.name == "animation" && n == 0 && v == "0s" && lists[2][layer] != "0s" {
                words.push(v.to_owned());
                continue;
            }
            if s.name == "animation" && n == 8 {
                if v != "replace" {
                    return None;
                }
                continue;
            }
            if v != initial[n] {
                words.push(v.to_owned());
            }
        }
        if words.is_empty() {
            words.push(
                if s.name == "transition" {
                    "all"
                } else {
                    "none"
                }
                .into(),
            );
        }
        out.push(words.join(" "));
    }
    Some(out.join(", "))
}

fn special(
    name: &str,
    texts: &[String],
    is_initial: &dyn Fn(usize) -> bool,
    four: &dyn Fn([&str; 4]) -> String,
) -> Option<String> {
    let t = |n: usize| texts[n].as_str();
    // A line that the shorthand would guess by itself from the other.
    let guessed = |a: &str, b: &str| {
        let number = |s: &str| {
            s.trim_start_matches('-')
                .starts_with(|c: char| c.is_ascii_digit())
                || s.starts_with("span ")
        };
        b == if number(a) { "auto" } else { a }
    };
    Some(match name {
        "border-radius" => {
            let halves: Vec<(&str, &str)> = texts
                .iter()
                .map(|t| split_space(t).unwrap_or((t.as_str(), t.as_str())))
                .collect();
            let h = four([halves[0].0, halves[1].0, halves[2].0, halves[3].0]);
            let v = four([halves[0].1, halves[1].1, halves[2].1, halves[3].1]);
            if h == v { h } else { format!("{h} / {v}") }
        }
        "border-image" => {
            let mut out: Vec<String> = vec![];
            if !is_initial(0) {
                out.push(texts[0].clone());
            }
            if !is_initial(1) || !is_initial(2) || !is_initial(3) {
                let mut part = texts[1].clone();
                if !is_initial(2) || !is_initial(3) {
                    part += " / ";
                    if !is_initial(2) {
                        part += t(2);
                        part.push(' ');
                    }
                    if !is_initial(3) {
                        part += "/ ";
                        part += t(3);
                    }
                }
                out.push(part.trim_end().to_owned());
            }
            if !is_initial(4) {
                out.push(texts[4].clone());
            }
            if out.is_empty() {
                "none".into()
            } else {
                out.join(" ")
            }
        }
        "background-position" | "mask-position" => {
            let (x, y) = (split_commas(t(0)), split_commas(t(1)));
            if x.len() != y.len() {
                return None;
            }
            x.iter()
                .zip(y)
                .map(|(x, y)| both_axes(x, y))
                .collect::<Vec<_>>()
                .join(", ")
        }
        "font" => {
            if !(7..texts.len()).all(is_initial) {
                return None;
            }
            const WIDTHS: [(&str, &str); 8] = [
                ("50%", "ultra-condensed"),
                ("62.5%", "extra-condensed"),
                ("75%", "condensed"),
                ("87.5%", "semi-condensed"),
                ("112.5%", "semi-expanded"),
                ("125%", "expanded"),
                ("150%", "extra-expanded"),
                ("200%", "ultra-expanded"),
            ];
            let mut out: Vec<&str> = vec![];
            for n in 0..4 {
                if is_initial(n) {
                    continue;
                }
                out.push(match n {
                    1 if t(1) != "small-caps" => return None,
                    3 => WIDTHS.iter().find(|w| w.0 == t(3))?.1,
                    n => t(n),
                });
            }
            let size = if t(5) == "normal" {
                t(4).to_owned()
            } else {
                format!("{} / {}", t(4), t(5))
            };
            out.push(&size);
            out.push(t(6));
            out.join(" ")
        }
        "font-synthesis" => match (t(0), t(1)) {
            ("auto", "auto") => "weight style".into(),
            ("auto", _) => "weight".into(),
            (_, "auto") => "style".into(),
            _ => "none".into(),
        },
        "white-space" => match (t(0), t(1)) {
            ("collapse", "wrap") => "normal".into(),
            ("collapse", _) => "nowrap".into(),
            ("preserve", "nowrap") => "pre".into(),
            ("preserve", _) => "pre-wrap".into(),
            ("preserve-breaks", "wrap") => "pre-line".into(),
            (c, "wrap") => c.into(),
            (c, w) => format!("{c} {w}"),
        },
        "flex" => format!("{} {} {}", t(0), t(1), t(2)),
        "grid-row" | "grid-column" if guessed(t(0), t(1)) => texts[0].clone(),
        "grid-row" | "grid-column" => format!("{} / {}", t(0), t(1)),
        "grid-area" => {
            let mut count = 4;
            if guessed(t(1), t(3)) {
                count = 3;
                if guessed(t(0), t(2)) {
                    count = 2;
                    if guessed(t(0), t(1)) {
                        count = 1;
                    }
                }
            }
            texts[..count].join(" / ")
        }
        "grid-template" | "grid" => {
            if name == "grid" && !(3..6).all(is_initial) {
                let (rows, columns, flow) = (t(0), t(1), t(3));
                if t(2) != "none" {
                    return None;
                }
                let dense = if flow.contains("dense") { " dense" } else { "" };
                let auto = |v: &str| {
                    if v == "auto" {
                        String::new()
                    } else {
                        format!(" {v}")
                    }
                };
                if flow.starts_with("column") && columns == "none" && is_initial(4) {
                    return Some(format!("{rows} / auto-flow{dense}{}", auto(t(5))));
                }
                if !flow.starts_with("column") && rows == "none" && is_initial(5) {
                    return Some(format!("auto-flow{dense}{} / {columns}", auto(t(4))));
                }
                return None;
            }
            if t(2) == "none" {
                return Some(if t(0) == "none" && t(1) == "none" {
                    "none".into()
                } else {
                    format!("{} / {}", t(0), t(1))
                });
            }
            template_with_areas(t(0), t(1), t(2))?
        }
        "container" if t(1) == "normal" => texts[0].clone(),
        "container" => format!("{} / {}", t(0), t(1)),
        "marker" => {
            if t(0) != t(1) || t(1) != t(2) {
                return None;
            }
            texts[0].clone()
        }
        _ => return None,
    })
}

fn template_with_areas(rows: &str, columns: &str, areas: &str) -> Option<String> {
    let row_tokens = tokenize(rows);
    let mut r = Parser::new(rows, &row_tokens, Options::default());
    let area_tokens = tokenize(areas);
    let mut a = Parser::new(areas, &area_tokens, Options::default());
    let mut out: Vec<String> = vec![];
    loop {
        r.skip_spaces();
        while r.peek_raw() == Some(&Token::Bracket) {
            let start = r.at;
            r.skip();
            out.push(r.slice(start, r.at).into());
            r.skip_spaces();
        }
        let Some(names) = a.string() else { break };
        let mut w = Writer::default();
        w.string(names);
        out.push(w.out);
        let start = r.at;
        let size = r.skip()?;
        if matches!(size, Token::Function(f) if f.eq_ignore_ascii_case("repeat")) {
            return None;
        }
        let size = r.slice(start, r.at);
        if size != "auto" {
            out.push(size.into());
        }
    }
    if !r.at_end() || columns.contains("repeat(") || columns.starts_with("subgrid") {
        return None;
    }
    if columns != "none" {
        out.push(format!("/ {columns}"));
    }
    Some(out.join(" "))
}

/// The two halves of a pair, if there are two.
fn split_space(s: &str) -> Option<(&str, &str)> {
    let tokens = tokenize(s);
    let mut p = Parser::new(s, &tokens, Options::default());
    p.skip()?;
    let middle = p.at;
    if p.at_end() {
        return None;
    }
    Some((
        p.slice_of(s, 0, middle),
        p.slice_of(s, middle, tokens.len()),
    ))
}
