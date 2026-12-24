//! Style sheets: from their text to rules without anything inside, each with the conditions it was under.
use crate::counters::CounterStyle;
use crate::custom::PropertyRule;
use crate::declaration::{Declaration, Declarations, declaration, skip_declaration};
use crate::kinds::{FontWeight, font_settings, font_stretch, font_style, font_weight};
use crate::media::{ContainerQuery, MediaList, supports};
use crate::parser::{Options, Parser};
use crate::selectors::{Compound, List, PseudoClass, Reader, Simple};
use crate::style::{AnimationComposition, Atom, Easing, FontSetting, FontStyle};
use crate::tokens::{Token, preprocess, tokenize};
use crate::values::Url;
use lb_dom::Namespace;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Who wrote it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Origin {
    Browser,
    User,
    Author,
}

#[derive(Clone, Debug)]
pub struct Stylesheet {
    pub origin: Origin,
    /// Its address, to resolve those inside. `None`: the one of the document.
    pub url: Option<Arc<str>>,
    /// The `media` of its `<link>` or `<style>`.
    pub media: Option<MediaList>,
    pub(crate) rules: Vec<Arc<Rule>>,
    pub(crate) quirks: bool,
    reader: Reader,
}

/// One of the outermost rules, as scripts count them.
#[derive(Debug)]
pub(crate) struct Rule {
    pub text: Box<str>,
    pub items: Vec<Item>,
}

/// What is left of a rule when the ones that contain others are taken apart.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub within: Option<Arc<Within>>,
    /// With those it is inside of, separated by dots.
    pub layer: Option<Atom>,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub(crate) enum Kind {
    Style(Arc<List>, Arc<Declarations>),
    /// Puts the layer of the item in its place, if it was not there yet.
    Layer,
    Import(Import),
    FontFace(Arc<FontFace>),
    Keyframes(Arc<Keyframes>),
    Property(Arc<PropertyRule>),
    CounterStyle(Arc<CounterStyle>),
}

/// A condition, and the one it is inside of.
#[derive(Debug)]
pub(crate) struct Within {
    pub parent: Option<Arc<Within>>,
    pub condition: Limit,
}

#[derive(Debug)]
pub(crate) enum Limit {
    Media(MediaList),
    Container(ContainerQuery),
    /// `@scope (from) to (until)`.
    Scope(Option<List>, Option<List>),
}

/// `@import`. Whoever loads the pages gets the sheet and hands it over with `Stylesheet::set_import`.
#[derive(Clone, Debug)]
pub struct Import {
    pub url: Url,
    /// If it does not match there is no need to get it yet, but it can match later.
    pub media: Option<MediaList>,
    /// Its `supports()` is not true: it must not be fetched.
    pub unsupported: bool,
    pub sheet: Option<Arc<Stylesheet>>,
}

/// `@font-face`.
#[derive(Clone, PartialEq, Debug)]
pub struct FontFace {
    pub family: Atom,
    /// To try in order.
    pub sources: Vec<FontSource>,
    /// From the lightest to the boldest that it can draw; equal if it is only one.
    pub weight: (f32, f32),
    /// 1 is the normal width.
    pub stretch: (f32, f32),
    pub style: FontStyle,
    /// Until which angle, if `style` is `Oblique` with two.
    pub style_until: Option<f32>,
    /// The characters it is for, with both ends included. Empty: all.
    pub unicode_range: Vec<(u32, u32)>,
    pub display: FontDisplay,
    pub features: Arc<[FontSetting]>,
    pub variations: Arc<[FontSetting]>,
    /// Times the size that was asked for.
    pub size_adjust: f32,
    /// Times the font size. `None`: what the font says.
    pub ascent: Option<f32>,
    pub descent: Option<f32>,
    pub line_gap: Option<f32>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum FontSource {
    Url {
        url: Url,
        /// `woff2`, `truetype`… in lower case.
        format: Option<Atom>,
        tech: Vec<Atom>,
    },
    /// One of the system, by its full name.
    Local(Atom),
}

crate::keywords::keywords! {
    FontDisplay { Auto = "auto", Block = "block", Swap = "swap", Fallback = "fallback", Optional = "optional" }
}

/// `@keyframes`.
#[derive(Clone, PartialEq, Debug)]
pub struct Keyframes {
    pub name: Atom,
    /// In order.
    pub frames: Vec<Keyframe>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Keyframe {
    /// From 0 to 1.
    pub at: f32,
    pub declarations: Arc<Declarations>,
    /// Until the next one, if it is not the one of the animation.
    pub easing: Option<Easing>,
    pub composition: Option<AnimationComposition>,
}

/// Rules inside rules, deeper than this, are ignored.
const MAX_DEPTH: u32 = 64;

/// What is around the rules that are being read.
#[derive(Clone)]
struct Around {
    within: Option<Arc<Within>>,
    layer: Option<Atom>,
    reader: Reader,
    depth: u32,
}

impl Around {
    fn inside(&self, condition: Limit) -> Self {
        let within = Some(Arc::new(Within {
            parent: self.within.clone(),
            condition,
        }));
        Self {
            within,
            ..self.clone()
        }
    }
    fn item(&self, kind: Kind) -> Item {
        Item {
            within: self.within.clone(),
            layer: self.layer.clone(),
            kind,
        }
    }
    fn layer_named(&self, name: &str) -> Atom {
        match &self.layer {
            Some(l) => format!("{l}.{name}").into(),
            None => name.into(),
        }
    }
}

impl Stylesheet {
    /// It never fails: what is not understood is skipped, as the specification says.
    pub fn parse(text: &str, origin: Origin) -> Self {
        Self::parse_from(text, origin, None, false)
    }

    /// `quirks` is the one of its document.
    pub fn parse_from(text: &str, origin: Origin, url: Option<Arc<str>>, quirks: bool) -> Self {
        let mut sheet = Self {
            origin,
            url,
            media: None,
            rules: vec![],
            quirks,
            reader: Reader::default(),
        };
        let text = preprocess(text);
        let tokens = tokenize(&text);
        let base = sheet.url.clone();
        let options = Options {
            quirks,
            base: base.as_ref(),
            ..Default::default()
        };
        let mut p = Parser::new(&text, &tokens, options);
        // `@import` goes at the beginning, and `@namespace` right after.
        let mut stage = 0;
        loop {
            p.skip_spaces();
            let start = p.at;
            match p.peek_raw() {
                None => break,
                Some(Token::Cdo | Token::Cdc) => {
                    p.raw();
                    continue;
                }
                _ => {}
            }
            if let Some(items) = sheet.rule(&mut p, &mut stage) {
                sheet.rules.push(Arc::new(Rule {
                    text: p.slice(start, p.at).into(),
                    items,
                }));
            }
        }
        sheet
    }

    fn rule(&mut self, p: &mut Parser, stage: &mut u8) -> Option<Vec<Item>> {
        let around = Around {
            within: None,
            layer: None,
            reader: self.reader.clone(),
            depth: 0,
        };
        let mut items = vec![];
        let name = match p.peek_raw() {
            Some(Token::At(name)) => name.to_ascii_lowercase(),
            _ => {
                *stage = 2;
                return style_rule(p, &around, false, &mut items).then_some(items);
            }
        };
        match &*name {
            "charset" => {
                skip_at_rule(p);
                return None;
            }
            "import" => {
                p.raw();
                let (prelude, block) = prelude(p);
                if *stage > 0 || block.is_some() {
                    return None;
                }
                items.extend(import(prelude, &around)?);
                return Some(items);
            }
            "namespace" => {
                p.raw();
                let (prelude, block) = prelude(p);
                if *stage > 1 || block.is_some() {
                    return None;
                }
                let (prefix, uri) = prelude.whole(|p| {
                    let prefix = p.any_ident();
                    let uri = p
                        .string()
                        .map(str::to_owned)
                        .or_else(|| p.url().map(|u| u.text.to_string()))?;
                    Some((prefix, uri))
                })?;
                *stage = 1;
                let n = match &*uri {
                    "http://www.w3.org/1999/xhtml" => Some(Namespace::Html),
                    "http://www.w3.org/2000/svg" => Some(Namespace::Svg),
                    "http://www.w3.org/1998/Math/MathML" => Some(Namespace::MathMl),
                    _ => None,
                };
                match prefix {
                    Some(prefix) => self.reader.prefixes.push((prefix.into(), n, false)),
                    None => self.reader.default = Some(n),
                }
                return Some(items);
            }
            _ => {}
        }
        let known = at_rule(p, &around, false, &mut items);
        // Layers without a block can go before the imports.
        if known && !(name == "layer" && items.iter().all(|i| matches!(i.kind, Kind::Layer))) {
            *stage = 2;
        }
        known.then_some(items)
    }

    /// How many rules it has (`cssRules.length`).
    pub fn len(&self) -> usize {
        self.rules.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }
    /// As it was written.
    pub fn rule_text(&self, n: usize) -> Option<&str> {
        self.rules.get(n).map(|r| &*r.text)
    }

    /// `insertRule()`. `false` if it is not one valid rule, or there is no such place.
    pub fn insert_rule(&mut self, text: &str, at: usize) -> bool {
        if at > self.rules.len() {
            return false;
        }
        let text = preprocess(text);
        let tokens = tokenize(&text);
        let base = self.url.clone();
        let options = Options {
            quirks: self.quirks,
            base: base.as_ref(),
            ..Default::default()
        };
        let mut p = Parser::new(&text, &tokens, options);
        let is_import = |r: &Arc<Rule>| r.items.iter().any(|i| matches!(i.kind, Kind::Import(_)));
        let mut stage = if self.rules[..at].iter().all(is_import) {
            0
        } else {
            2
        };
        let Some(items) = self.rule(&mut p, &mut stage) else {
            return false;
        };
        if !p.at_end() {
            return false;
        }
        self.rules.insert(
            at,
            Arc::new(Rule {
                text: p.rest_from_start().into(),
                items,
            }),
        );
        true
    }

    /// `deleteRule()`.
    pub fn delete_rule(&mut self, n: usize) -> bool {
        if n >= self.rules.len() {
            return false;
        }
        self.rules.remove(n);
        true
    }

    fn items(&self) -> impl Iterator<Item = &Item> {
        self.rules.iter().flat_map(|r| &r.items)
    }

    /// Its `@import`, in order. The numbers are for `set_import`.
    pub fn imports(&self) -> Vec<(usize, &Import)> {
        let imports = self.items().filter_map(|i| match &i.kind {
            Kind::Import(i) => Some(i),
            _ => None,
        });
        imports.enumerate().collect()
    }

    /// Hangs a sheet that has already arrived where it was asked for.
    pub fn set_import(&mut self, number: usize, sheet: Arc<Self>) {
        let mut n = 0;
        for rule in &mut self.rules {
            let here = rule
                .items
                .iter()
                .filter(|i| matches!(i.kind, Kind::Import(_)))
                .count();
            if number < n + here {
                let mut items = rule.items.clone();
                for item in &mut items {
                    if let Kind::Import(i) = &mut item.kind {
                        if n == number {
                            i.sheet = Some(sheet.clone());
                        }
                        n += 1;
                    }
                }
                *rule = Arc::new(Rule {
                    text: rule.text.clone(),
                    items,
                });
                return;
            }
            n += here;
        }
    }

    /// Those whose media queries match, with the ones of the sheets it imports.
    pub fn font_faces(&self, environment: &crate::Environment) -> Vec<Arc<FontFace>> {
        let mut out = vec![];
        self.visit(environment, &mut |i, _| {
            if let Kind::FontFace(f) = &i.kind {
                out.push(f.clone());
            }
        });
        out
    }

    /// All that is under a true media query, going into the imports. The layer is the whole one.
    pub(crate) fn visit(
        &self,
        environment: &crate::Environment,
        f: &mut dyn FnMut(&Item, Option<Atom>),
    ) {
        self.visit_at(environment, None, 0, f);
    }

    fn visit_at(
        &self,
        environment: &crate::Environment,
        layer: Option<&Atom>,
        depth: u32,
        f: &mut dyn FnMut(&Item, Option<Atom>),
    ) {
        if depth > 16 || self.media.as_ref().is_some_and(|m| !m.matches(environment)) {
            return;
        }
        // Rules that go together share their condition.
        let mut last: Option<(*const Within, bool)> = None;
        for i in self.items() {
            if let Some(w) = &i.within {
                let known = last.filter(|l| std::ptr::eq(l.0, &**w)).map(|l| l.1);
                let yes = known.unwrap_or_else(|| w.media_matches(environment));
                last = Some((&**w, yes));
                if !yes {
                    continue;
                }
            }
            let whole = match (layer, &i.layer) {
                (Some(a), Some(b)) => Some(format!("{a}.{b}").into()),
                (a, b) => a.or(b.as_ref()).cloned(),
            };
            if let Kind::Import(import) = &i.kind {
                f(
                    &Item {
                        within: None,
                        layer: None,
                        kind: Kind::Layer,
                    },
                    whole.clone(),
                );
                let media = import.media.as_ref().is_none_or(|m| m.matches(environment));
                if let (Some(s), true, false) = (&import.sheet, media, import.unsupported) {
                    s.visit_at(environment, whole.as_ref(), depth + 1, f);
                }
            } else {
                f(i, whole);
            }
        }
    }
}

impl Within {
    fn media_matches(&self, environment: &crate::Environment) -> bool {
        let mut at = Some(self);
        while let Some(w) = at {
            if let Limit::Media(m) = &w.condition
                && !m.matches(environment)
            {
                return false;
            }
            at = w.parent.as_deref();
        }
        true
    }
    /// The conditions that depend on the element, from the inside to the outside.
    pub fn limits(&self) -> impl Iterator<Item = &Limit> {
        std::iter::successors(Some(self), |w| w.parent.as_deref())
            .map(|w| &w.condition)
            .filter(|c| !matches!(c, Limit::Media(_)))
    }
}

/// What goes before the `{` or the `;`, and the block if there is one.
fn prelude<'i>(p: &mut Parser<'i>) -> (Parser<'i>, Option<Parser<'i>>) {
    p.skip_spaces();
    let start = p.at;
    loop {
        match p.peek_raw() {
            None => {
                return (
                    Parser {
                        at: start,
                        end: p.at,
                        ..*p
                    },
                    None,
                );
            }
            Some(Token::Semicolon) => {
                let r = Parser {
                    at: start,
                    end: p.at,
                    ..*p
                };
                p.raw();
                return (r, None);
            }
            Some(Token::Brace) => {
                let r = Parser {
                    at: start,
                    end: p.at,
                    ..*p
                };
                p.raw();
                return (r, Some(p.inside()));
            }
            _ => {
                p.skip();
            }
        }
    }
}

fn skip_at_rule(p: &mut Parser) {
    p.raw();
    prelude(p);
}

fn import(prelude: Parser, around: &Around) -> Option<Vec<Item>> {
    let mut p = prelude;
    let url = match p.string() {
        Some(s) => Url {
            text: s.into(),
            base: p.options.base.cloned(),
        },
        None => p.url()?,
    };
    let mut layer = None;
    if p.ident("layer") {
        layer = Some(anonymous_layer());
    } else if let Some(name) = p.attempt(|p| p.function("layer")?.whole(layer_name)) {
        layer = Some(name.into());
    }
    let mut unsupported = false;
    if let Some(inner) = p.function("supports") {
        let mut q = inner;
        let bare = q.any_ident().is_some() && q.token(&Token::Colon);
        let ok = if bare {
            let mut out = vec![];
            let mut q = inner;
            declaration(&mut q, &mut out) == Some(true)
        } else {
            supports(inner, &around.reader)
        };
        unsupported = !ok;
    }
    let media = (!p.at_end()).then(|| MediaList::read(p));
    let i = Import {
        url,
        media,
        unsupported,
        sheet: None,
    };
    Some(vec![Item {
        within: None,
        layer,
        kind: Kind::Import(i),
    }])
}

fn anonymous_layer() -> Atom {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // Nobody can write a name with a space.
    format!("anonymous {}", NEXT.fetch_add(1, Ordering::Relaxed)).into()
}

/// `a.b.c`, without spaces.
fn layer_name(p: &mut Parser) -> Option<String> {
    let mut name = p.custom_ident(&[])?.to_string();
    let mut parts = 1;
    while p.peek_raw() == Some(&Token::Delim('.')) {
        p.raw();
        match p.raw()? {
            Token::Ident(i) => {
                parts += 1;
                if parts > 32 {
                    return None;
                }
                name.push('.');
                name.push_str(i);
            }
            _ => return None,
        }
    }
    Some(name)
}

/// The rules of a block, or its declarations if it is inside of a style rule.
fn contents(p: Parser, around: &Around, nested: bool, out: &mut Vec<Item>) {
    if around.depth > MAX_DEPTH {
        return;
    }
    let around = Around {
        depth: around.depth + 1,
        ..around.clone()
    };
    if nested {
        return style_block(p, &around, out);
    }
    let mut p = p;
    loop {
        p.skip_spaces();
        match p.peek_raw() {
            None => return,
            Some(Token::At(_)) => {
                at_rule(&mut p, &around, false, out);
            }
            _ => {
                style_rule(&mut p, &around, false, out);
            }
        }
    }
}

/// Declarations and rules, mixed. The declarations are for the selectors of `around`.
fn style_block(mut p: Parser, around: &Around, out: &mut Vec<Item>) {
    let Some(selectors) = around.reader.parent.clone() else {
        return;
    };
    let mut pending: Vec<Declaration> = vec![];
    let flush = |pending: &mut Vec<Declaration>, out: &mut Vec<Item>| {
        if !pending.is_empty() {
            let mut d = Declarations::default();
            d.extend(std::mem::take(pending));
            out.push(around.item(Kind::Style(selectors.clone(), Arc::new(d))));
        }
    };
    loop {
        while matches!(p.peek_raw(), Some(Token::Space | Token::Semicolon)) {
            p.raw();
        }
        match p.peek_raw() {
            None => break,
            Some(Token::At(_)) => {
                flush(&mut pending, out);
                at_rule(&mut p, around, true, out);
            }
            _ => {
                let back = p;
                if declaration(&mut p, &mut pending) == Some(true) {
                    continue;
                }
                p = back;
                flush(&mut pending, out);
                style_rule(&mut p, around, true, out);
            }
        }
    }
    flush(&mut pending, out);
}

/// `false` if it was not valid; in any case it is gone from `p`.
fn style_rule(p: &mut Parser, around: &Around, nested: bool, out: &mut Vec<Item>) -> bool {
    let start = p.at;
    // Outside of a rule, a `;` does not end anything.
    loop {
        match p.peek_raw() {
            None => return false,
            Some(Token::Semicolon) if nested => {
                p.raw();
                return false;
            }
            Some(Token::Brace) => break,
            _ => {
                p.skip();
            }
        }
    }
    let prelude = Parser {
        at: start,
        end: p.at,
        ..*p
    };
    p.raw();
    let block = p.inside();
    let list = if nested || around.reader.parent.is_some() {
        around.reader.nested_list(prelude)
    } else {
        around.reader.list(prelude)
    };
    let Some(list) = list else { return false };
    if around.depth > MAX_DEPTH {
        return false;
    }
    let mut inner = Around {
        depth: around.depth + 1,
        ..around.clone()
    };
    inner.reader.parent = Some(Arc::new(list));
    style_block(block, &inner, out);
    true
}

/// `false` if nobody knows it.
fn at_rule(p: &mut Parser, around: &Around, nested: bool, out: &mut Vec<Item>) -> bool {
    let Some(Token::At(name)) = p.raw() else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let (prelude, block) = prelude(p);
    let bare = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-moz-"))
        .unwrap_or(&name);
    match (&*name, block) {
        ("media", Some(b)) => {
            contents(
                b,
                &around.inside(Limit::Media(MediaList::read(prelude))),
                nested,
                out,
            );
        }
        ("supports", Some(b)) => {
            if supports(prelude, &around.reader) {
                contents(b, around, nested, out);
            }
        }
        ("container", Some(b)) => {
            let Some(q) = ContainerQuery::read(prelude) else {
                return false;
            };
            contents(b, &around.inside(Limit::Container(q)), nested, out);
        }
        ("layer", Some(b)) => {
            let name = if prelude.at_end() {
                anonymous_layer().to_string()
            } else {
                match prelude.whole(layer_name) {
                    Some(n) => n,
                    None => return false,
                }
            };
            let inner = Around {
                layer: Some(around.layer_named(&name)),
                ..around.clone()
            };
            out.push(inner.item(Kind::Layer));
            contents(b, &inner, nested, out);
        }
        ("layer", None) if !nested => {
            let Some(names) = prelude.whole(|p| p.list(layer_name)) else {
                return false;
            };
            for n in names {
                let inner = Around {
                    layer: Some(around.layer_named(&n)),
                    ..around.clone()
                };
                out.push(inner.item(Kind::Layer));
            }
        }
        ("scope", Some(b)) => {
            let Some((from, until)) = prelude.whole(|p| {
                let from = match p.parens() {
                    Some(inner) => Some(around.reader.nested_list(inner)?),
                    None => None,
                };
                let until = if p.ident("to") {
                    Some(around.reader.list(p.parens()?)?)
                } else {
                    None
                };
                Some((from, until))
            }) else {
                return false;
            };
            let mut inner = around.inside(Limit::Scope(from, until));
            // `&` and what goes loose are the root of the scope.
            let part = Compound {
                simples: vec![Simple::State(PseudoClass::Scope)],
                combinator: None,
            };
            let root = crate::selectors::Complex {
                parts: vec![part],
                pseudo: None,
                slotted: None,
                part: None,
                specificity: 0,
            };
            inner.reader.parent = Some(Arc::new(List(vec![root])));
            if nested {
                contents(b, &inner, true, out);
            } else {
                scope_contents(b, &inner, out);
            }
        }
        ("font-face", Some(b)) => match font_face(b) {
            Some(f) => out.push(around.item(Kind::FontFace(Arc::new(f)))),
            None => return true,
        },
        ("property", Some(b)) => {
            let Some(r) = PropertyRule::read(prelude, b) else {
                return false;
            };
            out.push(around.item(Kind::Property(Arc::new(r))));
        }
        ("counter-style", Some(b)) => {
            let Some(c) = CounterStyle::read(prelude, b) else {
                return false;
            };
            out.push(around.item(Kind::CounterStyle(Arc::new(c))));
        }
        (_, Some(b)) if bare == "keyframes" => {
            let name = prelude.whole(|p| {
                p.string()
                    .map(Atom::from)
                    .or_else(|| p.custom_ident(&["none"]))
            });
            let Some(name) = name else { return false };
            out.push(around.item(Kind::Keyframes(Arc::new(keyframes(name, b)))));
        }
        (
            "page"
            | "font-feature-values"
            | "font-palette-values"
            | "starting-style"
            | "view-transition"
            | "position-try",
            Some(_),
        ) => {}
        _ => return false,
    }
    true
}

/// In a `@scope` that is not inside of a rule, the selectors do not get `&` in front, but there can be declarations.
fn scope_contents(mut p: Parser, around: &Around, out: &mut Vec<Item>) {
    let mut plain = Around {
        depth: around.depth + 1,
        ..around.clone()
    };
    if plain.depth > MAX_DEPTH {
        return;
    }
    plain.reader.parent = None;
    let mut pending = vec![];
    loop {
        p.skip_spaces();
        match p.peek_raw() {
            None => break,
            Some(Token::Semicolon) => {
                p.raw();
            }
            Some(Token::At(_)) => {
                at_rule(&mut p, &plain, false, out);
            }
            _ => {
                let back = p;
                if declaration(&mut p, &mut pending) != Some(true) {
                    p = back;
                    style_rule(&mut p, &plain, false, out);
                }
            }
        }
    }
    if let (Some(root), false) = (&around.reader.parent, pending.is_empty()) {
        let mut d = Declarations::default();
        d.extend(pending);
        out.push(around.item(Kind::Style(root.clone(), Arc::new(d))));
    }
}

/// The descriptors of a block: name and value, with the last ones first.
pub(crate) fn descriptors<'i>(mut p: Parser<'i>) -> Vec<(String, Parser<'i>)> {
    let mut out = vec![];
    while !p.at_end() {
        while matches!(p.peek_raw(), Some(Token::Space | Token::Semicolon)) {
            p.raw();
        }
        let start = p;
        let read = p.attempt(|p| {
            let name = p.any_ident()?.to_ascii_lowercase();
            (*p.next()? == Token::Colon).then_some(())?;
            p.skip_spaces();
            let at = p.at;
            while p.peek_raw().is_some_and(|t| *t != Token::Semicolon) {
                p.skip();
            }
            Some((
                name,
                Parser {
                    at,
                    end: p.at,
                    ..start
                },
            ))
        });
        match read {
            Some(d) => out.push(d),
            None => skip_declaration(&mut p),
        }
    }
    out.reverse();
    out
}

fn font_face(block: Parser) -> Option<FontFace> {
    let all = descriptors(block);
    fn find<'i, T>(
        all: &[(String, Parser<'i>)],
        name: &str,
        f: impl Fn(&mut Parser<'i>) -> Option<T>,
    ) -> Option<T> {
        all.iter()
            .filter(|d| d.0 == name)
            .find_map(|d| d.1.whole(&f))
    }
    let percent = |p: &mut Parser| p.percentage(0.0, f32::MAX);
    let or_normal = |p: &mut Parser| {
        if p.ident("normal") {
            Some(None)
        } else {
            percent(p).map(Some)
        }
    };
    let family = find(&all, "font-family", |p| {
        p.string().map(Atom::from).or_else(|| {
            let words = p.many(|p| p.any_ident())?;
            Some(words.join(" ").into())
        })
    })?;
    let range = |a: f32, b: Option<f32>| {
        let b = b.unwrap_or(a);
        (a.min(b), a.max(b))
    };
    let weight = |p: &mut Parser| match font_weight(p)? {
        FontWeight::Number(v) => Some(v),
        _ => None,
    };
    let style = find(&all, "font-style", |p| {
        let s = font_style(p)?;
        let until = if matches!(s, FontStyle::Oblique(_)) {
            p.attempt(|p| p.angle(true))
        } else {
            None
        };
        Some((s, until))
    });
    let (style, style_until) = style.unwrap_or((FontStyle::Normal, None));
    Some(FontFace {
        family,
        sources: find(&all, "src", font_sources)?,
        weight: find(&all, "font-weight", |p| {
            if p.ident("auto") {
                return Some((1.0, 1000.0));
            }
            Some(range(weight(p)?, p.attempt(weight)))
        })
        .unwrap_or((400.0, 400.0)),
        stretch: find(&all, "font-stretch", |p| {
            if p.ident("auto") {
                return Some((0.0, f32::MAX));
            }
            Some(range(
                font_stretch(p)?.0,
                p.attempt(font_stretch).map(|s| s.0),
            ))
        })
        .unwrap_or((1.0, 1.0)),
        style,
        style_until,
        unicode_range: find(&all, "unicode-range", |p| {
            let text = p.rest();
            p.at = p.end;
            unicode_ranges(text)
        })
        .unwrap_or_default(),
        display: find(&all, "font-display", |p| {
            p.keyword(FontDisplay::from_keyword)
        })
        .unwrap_or_default(),
        features: find(&all, "font-feature-settings", |p| font_settings(p, true))
            .unwrap_or(Arc::new([])),
        variations: find(&all, "font-variation-settings", |p| font_settings(p, false))
            .unwrap_or(Arc::new([])),
        size_adjust: find(&all, "size-adjust", percent).unwrap_or(1.0),
        ascent: find(&all, "ascent-override", or_normal).flatten(),
        descent: find(&all, "descent-override", or_normal).flatten(),
        line_gap: find(&all, "line-gap-override", or_normal).flatten(),
    })
}

/// Those that are not understood are left out.
fn font_sources(p: &mut Parser) -> Option<Vec<FontSource>> {
    let mut out = vec![];
    while !p.at_end() {
        let start = p.at;
        while p.peek_raw().is_some_and(|t| *t != Token::Comma) {
            p.skip();
        }
        let piece = Parser {
            at: start,
            end: p.at,
            ..*p
        };
        p.raw();
        out.extend(piece.whole(|p| {
            if let Some(mut inner) = p.function("local") {
                let name = match inner.string() {
                    Some(s) => s.into(),
                    None => inner.many(|p| p.any_ident())?.join(" ").into(),
                };
                return inner.at_end().then_some(FontSource::Local(name));
            }
            let url = p.url()?;
            let mut format = None;
            if let Some(mut f) = p.function("format") {
                format = Some(
                    f.string()
                        .or_else(|| f.any_ident())?
                        .to_ascii_lowercase()
                        .into(),
                );
            }
            let mut tech = vec![];
            if let Some(mut t) = p.function("tech") {
                tech = t.list(|p| p.any_ident().map(Atom::from))?;
            }
            Some(FontSource::Url { url, format, tech })
        }));
    }
    (!out.is_empty()).then_some(out)
}

/// `U+26, U+0-7F, U+4??`. The tokens are of no use here.
fn unicode_ranges(text: &str) -> Option<Vec<(u32, u32)>> {
    text.split(',')
        .map(|r| {
            let r = r.trim().strip_prefix(['u', 'U'])?.strip_prefix('+')?;
            let hex = |s: &str| {
                let ok = !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_hexdigit());
                if ok {
                    u32::from_str_radix(s, 16).ok()
                } else {
                    None
                }
            };
            let (a, b) = match r.split_once('-') {
                Some((a, b)) => (hex(a)?, hex(b)?),
                None if r.contains('?') => {
                    let digits = r.trim_end_matches('?');
                    if digits.contains('?') {
                        return None;
                    }
                    (hex(&r.replace('?', "0"))?, hex(&r.replace('?', "F"))?)
                }
                None => (hex(r)?, hex(r)?),
            };
            (a <= b && a <= 0x10_ffff).then_some((a, b.min(0x10_ffff)))
        })
        .collect()
}

fn keyframes(name: Atom, mut p: Parser) -> Keyframes {
    let mut frames: Vec<Keyframe> = vec![];
    while !p.at_end() {
        let (selector, block) = prelude(&mut p);
        let Some(mut block) = block else { continue };
        let places = selector.whole(|p| {
            p.list(|p| match p.one_of(&["from", "to"]) {
                Some(n) => Some(n as f32),
                None => match p.next()? {
                    Token::Percentage(v) if (0.0..=100.0).contains(v) => Some((*v / 100.0) as f32),
                    _ => None,
                },
            })
        });
        let Some(places) = places else { continue };
        let mut read = vec![];
        while !block.at_end() {
            if block.token(&Token::Semicolon) {
                continue;
            }
            if declaration(&mut block, &mut read).is_none() {
                skip_declaration(&mut block);
            }
        }
        // `!important` does not count here, and an animation does not animate animations.
        read.retain(|d| !d.important);
        let mut all = Declarations::default();
        all.extend(read);
        let (easing, composition) = all.take_frame_options();
        let declarations = Arc::new(all);
        frames.extend(places.into_iter().map(|at| Keyframe {
            at,
            declarations: declarations.clone(),
            easing: easing.clone(),
            composition,
        }));
    }
    frames.sort_by(|a, b| a.at.total_cmp(&b.at));
    Keyframes { name, frames }
}
