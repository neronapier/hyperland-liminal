//! Conditions: media queries, `@supports` and the sizes of containers.

use crate::context::Context;
use crate::css::LENGTH;
use crate::declaration;
use crate::engine::Environment;
use crate::parser::{Options, Parser};
use crate::selectors::Reader;
use crate::style::{Atom, Font};
use crate::tokens::{Token, preprocess, tokenize};
use crate::values::Length;
use lb_dom::{Document, NodeId};
use std::sync::Arc;

/// `not`, `and` and `or` of something.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Condition<T> {
    Not(Box<Self>),
    All(Vec<Self>),
    Any(Vec<Self>),
    Is(T),
    /// Well written, but nobody knows what it means: neither it nor its opposite is true.
    Unknown,
}

const MAX_DEPTH: u32 = 32;

impl<T> Condition<T> {
    /// `None` is not knowing.
    pub fn evaluate(&self, leaf: &mut dyn FnMut(&T) -> Option<bool>) -> Option<bool> {
        match self {
            Self::Not(c) => c.evaluate(leaf).map(|b| !b),
            Self::All(v) => {
                let mut all = Some(true);
                for c in v {
                    match c.evaluate(leaf) {
                        Some(false) => return Some(false),
                        None => all = None,
                        Some(true) => {}
                    }
                }
                all
            }
            Self::Any(v) => {
                let mut any = Some(false);
                for c in v {
                    match c.evaluate(leaf) {
                        Some(true) => return Some(true),
                        None => any = None,
                        Some(false) => {}
                    }
                }
                any
            }
            Self::Is(t) => leaf(t),
            Self::Unknown => None,
        }
    }

    /// `leaf` reads what goes between parentheses, or a function.
    pub fn read(
        p: &mut Parser,
        allow_or: bool,
        leaf: &dyn Fn(&mut Parser) -> Option<Self>,
        depth: u32,
    ) -> Option<Self> {
        if depth > MAX_DEPTH {
            return None;
        }
        let one = |p: &mut Parser| {
            if let Some(c) = p.attempt(leaf) {
                return Some(c);
            }
            // Another condition between parentheses or, if it is not understood, whatever it is.
            if let Some(inner) = p.parens() {
                let nested = inner.whole(|p| Self::read(p, true, leaf, depth + 1));
                return nested.or_else(|| is_general(inner).then_some(Self::Unknown));
            }
            let (_, inner) = p.any_function()?;
            is_general(inner).then_some(Self::Unknown)
        };
        if p.ident("not") {
            return Some(Self::Not(Box::new(one(p)?)));
        }
        let mut list = vec![one(p)?];
        if p.ident("and") {
            loop {
                list.push(one(p)?);
                if !p.ident("and") {
                    return Some(Self::All(list));
                }
            }
        }
        if allow_or && p.ident("or") {
            loop {
                list.push(one(p)?);
                if !p.ident("or") {
                    return Some(Self::Any(list));
                }
            }
        }
        list.pop()
    }
}

fn is_general(mut p: Parser) -> bool {
    if p.at_end() {
        return false;
    }
    while let Some(t) = p.skip() {
        if matches!(
            t,
            Token::BadString | Token::BadUrl | Token::Close(_) | Token::Semicolon
        ) {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Comparison {
    Equal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

impl Comparison {
    fn holds(self, a: f64, b: f64) -> bool {
        // What was written in other units does not have to be exact.
        let equal = (a - b).abs() < 1e-3;
        match self {
            Self::Equal => equal,
            Self::Less => a < b && !equal,
            Self::LessEqual => a < b || equal,
            Self::Greater => a > b && !equal,
            Self::GreaterEqual => a > b || equal,
        }
    }
    fn flipped(self) -> Self {
        match self {
            Self::Equal => Self::Equal,
            Self::Less => Self::Greater,
            Self::LessEqual => Self::GreaterEqual,
            Self::Greater => Self::Less,
            Self::GreaterEqual => Self::LessEqual,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum FeatureValue {
    Word(Box<str>),
    Number(f32),
    Ratio(f32, f32),
    Length(Length),
    /// In dots per pixel.
    Resolution(f32),
}

/// `(width >= 600px)`. Without comparisons, if it is something different from nothing.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Feature {
    pub name: Box<str>,
    pub tests: Vec<(Comparison, FeatureValue)>,
}

fn comparison(p: &mut Parser) -> Option<Comparison> {
    p.attempt(|p| {
        let c = match p.next()? {
            Token::Delim(c @ ('<' | '>' | '=')) => *c,
            _ => return None,
        };
        let equal = c != '=' && p.peek_raw() == Some(&Token::Delim('='));
        if equal {
            p.raw();
        }
        Some(match (c, equal) {
            ('<', false) => Comparison::Less,
            ('<', true) => Comparison::LessEqual,
            ('>', false) => Comparison::Greater,
            ('>', true) => Comparison::GreaterEqual,
            _ => Comparison::Equal,
        })
    })
}

fn feature_value(p: &mut Parser) -> Option<FeatureValue> {
    let ratio = p.attempt(|p| {
        let a = p.number(f32::MIN)?;
        p.delim('/').then_some(())?;
        Some(FeatureValue::Ratio(a, p.number(f32::MIN)?))
    });
    ratio
        .or_else(|| {
            p.any_ident()
                .map(|i| FeatureValue::Word(i.to_ascii_lowercase().into()))
        })
        .or_else(|| p.number(f32::MIN).map(FeatureValue::Number))
        .or_else(|| p.length(LENGTH).map(FeatureValue::Length))
        .or_else(|| p.resolution().map(FeatureValue::Resolution))
}

/// The inside of the parentheses.
fn feature(p: Parser) -> Option<Feature> {
    // `width`, `width: 5px`, `width > 5px`.
    let by_name = p.whole(|p| {
        let name = p.any_ident()?.to_ascii_lowercase();
        if p.at_end() {
            return Some(Feature {
                name: name.into(),
                tests: vec![],
            });
        }
        if p.token(&Token::Colon) {
            let v = feature_value(p)?;
            let (how, bare) = if let Some(n) = name.strip_prefix("min-") {
                (Comparison::GreaterEqual, n.to_owned())
            } else if let Some(n) = name.strip_prefix("max-") {
                (Comparison::LessEqual, n.to_owned())
            } else if let Some(n) = name.strip_prefix("-webkit-min-") {
                (Comparison::GreaterEqual, format!("-webkit-{n}"))
            } else if let Some(n) = name.strip_prefix("-webkit-max-") {
                (Comparison::LessEqual, format!("-webkit-{n}"))
            } else {
                (Comparison::Equal, name.clone())
            };
            return Some(Feature {
                name: bare.into(),
                tests: vec![(how, v)],
            });
        }
        let how = comparison(p)?;
        Some(Feature {
            name: name.into(),
            tests: vec![(how, feature_value(p)?)],
        })
    });
    by_name.or_else(|| {
        // `5px < width`, `5px < width <= 10px`.
        p.whole(|p| {
            let first = feature_value(p)?;
            let how = comparison(p)?;
            let name = p.any_ident()?.to_ascii_lowercase();
            let mut tests = vec![(how.flipped(), first)];
            if !p.at_end() {
                let second = comparison(p)?;
                let up = |c| matches!(c, Comparison::Less | Comparison::LessEqual);
                if how == Comparison::Equal || second == Comparison::Equal || up(how) != up(second)
                {
                    return None;
                }
                tests.push((second, feature_value(p)?));
            }
            Some(Feature {
                name: name.into(),
                tests,
            })
        })
    })
}

/// What a feature measures here.
enum Measure {
    Length(f32),
    /// Width by height.
    Ratio(f32, f32),
    Number(f32),
    Resolution(f32),
    /// The word that is true now, and the ones that could be.
    Word(&'static str, &'static [&'static str]),
}

fn compare(f: &Feature, m: &Measure, px: &dyn Fn(&Length) -> f32) -> Option<bool> {
    if f.tests.is_empty() {
        return Some(match m {
            Measure::Length(v) | Measure::Number(v) | Measure::Resolution(v) => *v != 0.0,
            Measure::Ratio(a, _) => *a != 0.0,
            Measure::Word(w, _) => !matches!(*w, "none" | "no-preference" | "slow-none"),
        });
    }
    let mut all = true;
    for (how, v) in &f.tests {
        let (a, b) = match (m, v) {
            (Measure::Word(now, all), FeatureValue::Word(w)) if *how == Comparison::Equal => {
                if !all.contains(&&**w) {
                    return None;
                }
                if *now != &**w {
                    return Some(false);
                }
                continue;
            }
            (Measure::Length(v), FeatureValue::Length(l)) => (*v, px(l)),
            (Measure::Length(v), FeatureValue::Number(0.0)) => (*v, 0.0),
            (Measure::Number(v), FeatureValue::Number(n)) => (*v, *n),
            (Measure::Resolution(v), FeatureValue::Resolution(r)) => (*v, *r),
            (Measure::Resolution(v), FeatureValue::Word(w)) if &**w == "infinite" => {
                (*v, f32::INFINITY)
            }
            // Multiplied across, there is no division by zero.
            (Measure::Ratio(w, h), FeatureValue::Ratio(a, b)) => (w * b, a * h),
            (Measure::Ratio(w, h), FeatureValue::Number(n)) => (*w, n * h),
            _ => return None,
        };
        all &= how.holds(f64::from(a), f64::from(b));
    }
    Some(all)
}

fn media_feature(f: &Feature, e: &Environment) -> Option<bool> {
    let orientation = if e.height >= e.width {
        "portrait"
    } else {
        "landscape"
    };
    let choose = |b: bool, yes: &'static str, no: &'static str| if b { yes } else { no };
    let m = match &*f.name {
        "width" | "device-width" => Measure::Length(e.width),
        "height" | "device-height" => Measure::Length(e.height),
        "aspect-ratio" | "device-aspect-ratio" => Measure::Ratio(e.width, e.height),
        "orientation" => Measure::Word(orientation, &["portrait", "landscape"]),
        "resolution" => Measure::Resolution(e.scale),
        "-webkit-device-pixel-ratio" => Measure::Number(e.scale),
        "-webkit-transform-3d" => Measure::Number(1.0),
        "color" => Measure::Number(8.0),
        "color-index" | "monochrome" | "grid" => Measure::Number(0.0),
        "prefers-color-scheme" => {
            Measure::Word(choose(e.dark, "dark", "light"), &["light", "dark"])
        }
        "prefers-reduced-motion" => Measure::Word(
            choose(e.reduced_motion, "reduce", "no-preference"),
            &["no-preference", "reduce"],
        ),
        "prefers-reduced-transparency" | "prefers-reduced-data" => {
            Measure::Word("no-preference", &["no-preference", "reduce"])
        }
        "prefers-contrast" => Measure::Word(
            choose(e.more_contrast, "more", "no-preference"),
            &["no-preference", "more", "less", "custom"],
        ),
        "forced-colors" => Measure::Word("none", &["none", "active"]),
        "inverted-colors" => Measure::Word("none", &["none", "inverted"]),
        "hover" | "any-hover" => {
            Measure::Word(choose(e.mouse, "hover", "none"), &["none", "hover"])
        }
        "pointer" | "any-pointer" => Measure::Word(
            choose(e.mouse, "fine", "coarse"),
            &["none", "coarse", "fine"],
        ),
        "update" => Measure::Word(choose(e.print, "none", "fast"), &["none", "slow", "fast"]),
        "overflow-block" => Measure::Word(
            choose(e.print, "paged", "scroll"),
            &["none", "scroll", "paged"],
        ),
        "overflow-inline" => Measure::Word("scroll", &["none", "scroll"]),
        "color-gamut" => match f.tests.first() {
            None => return Some(true),
            // The wider ones include the narrower ones: here there is only the first.
            Some((Comparison::Equal, FeatureValue::Word(w))) => {
                return ["srgb", "p3", "rec2020"]
                    .contains(&&**w)
                    .then_some(&**w == "srgb");
            }
            _ => return None,
        },
        "dynamic-range" | "video-dynamic-range" => Measure::Word("standard", &["standard", "high"]),
        "display-mode" => Measure::Word(
            "browser",
            &[
                "browser",
                "fullscreen",
                "standalone",
                "minimal-ui",
                "picture-in-picture",
                "window-controls-overlay",
            ],
        ),
        "scripting" => Measure::Word("enabled", &["none", "initial-only", "enabled"]),
        "scan" => Measure::Word("progressive", &["interlace", "progressive"]),
        _ => return None,
    };
    // `min-` only makes sense for what can be more or less.
    let font = Font {
        size: e.font_size,
        ..Default::default()
    };
    let px = |l: &Length| with_font(e, &font, |cx| crate::css::Css::compute(l, cx).resolve(0.0));
    compare(f, &m, &px)
}

/// Where there is no element: the font is the initial one.
fn with_font<T>(e: &Environment, font: &Font, f: impl FnOnce(&Context) -> T) -> T {
    f(&Context::without_element(e, font))
}

#[derive(Clone, PartialEq, Debug)]
struct Query {
    negated: bool,
    /// `None` is `all`.
    medium: Option<Box<str>>,
    condition: Option<Condition<Feature>>,
}

/// A list of media queries: the one of `@media`, of `media=""` or of `matchMedia()`.
#[derive(Clone, PartialEq, Debug)]
pub struct MediaList {
    text: Arc<str>,
    /// `None` is one that is not valid, which is `not all`.
    queries: Vec<Option<Query>>,
}

impl MediaList {
    pub fn parse(text: &str) -> Self {
        let text = preprocess(text);
        let tokens = tokenize(&text);
        Self::read(Parser::new(&text, &tokens, Options::default()))
    }

    pub(crate) fn read(mut p: Parser) -> Self {
        let text = p.rest().into();
        let mut queries = vec![];
        while !p.at_end() {
            let start = p.at;
            while p.peek_raw().is_some_and(|t| *t != Token::Comma) {
                p.skip();
            }
            let piece = Parser {
                at: start,
                end: p.at,
                ..p
            };
            queries.push(piece.whole(query));
            let comma = p.raw().is_some();
            if comma && p.at_end() {
                queries.push(None);
            }
        }
        Self { text, queries }
    }

    /// As it was written.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// An empty list always matches.
    pub fn matches(&self, environment: &Environment) -> bool {
        self.queries.is_empty()
            || self.queries.iter().flatten().any(|q| {
                let medium = match q.medium.as_deref() {
                    None => true,
                    Some("screen") => !environment.print,
                    Some("print") => environment.print,
                    Some(_) => false,
                };
                let condition = || match &q.condition {
                    Some(c) => c.evaluate(&mut |f| media_feature(f, environment)),
                    None => Some(true),
                };
                // Not knowing is not matching, also with `not` in front.
                let all = if medium { condition() } else { Some(false) };
                all.is_some_and(|b| b != q.negated)
            })
    }
}

fn feature_in_parens(p: &mut Parser) -> Option<Condition<Feature>> {
    let inner = p.parens()?;
    feature(inner).map(Condition::Is)
}

fn query(p: &mut Parser) -> Option<Query> {
    let whole = p.attempt(|p| {
        let c = Condition::read(p, true, &feature_in_parens, 0)?;
        p.at_end().then_some(c)
    });
    if let Some(c) = whole {
        return Some(Query {
            negated: false,
            medium: None,
            condition: Some(c),
        });
    }
    let negated = p.ident("not");
    if !negated {
        p.ident("only");
    }
    let medium = p.any_ident()?.to_ascii_lowercase();
    if matches!(&*medium, "not" | "and" | "or" | "only" | "layer") {
        return None;
    }
    let condition = if p.ident("and") {
        if p.ident("not") {
            let c = p
                .attempt(feature_in_parens)
                .or_else(|| Condition::read(p, false, &feature_in_parens, 0))?;
            Some(Condition::Not(Box::new(c)))
        } else {
            Some(Condition::read(p, false, &feature_in_parens, 0)?)
        }
    } else {
        None
    };
    Some(Query {
        negated,
        medium: (medium != "all").then(|| medium.into()),
        condition,
    })
}

// ---------------------------------------------------------------------------------------------- @supports

/// After `@supports`, or as `CSS.supports("(display: grid)")`.
pub(crate) fn supports(p: Parser, reader: &Reader) -> bool {
    let leaf = |p: &mut Parser| {
        if let Some(inner) = p.function("selector") {
            let ok = reader.list(inner).is_some_and(|l| l.0.len() == 1);
            return Some(Condition::Is(ok));
        }
        if let Some(mut inner) = p.function("font-format") {
            let known = ["woff2", "woff", "opentype", "truetype", "collection"];
            let name = inner.any_ident().or_else(|| inner.string())?;
            return Some(Condition::Is(
                known.iter().any(|k| name.eq_ignore_ascii_case(k)),
            ));
        }
        if let Some(mut inner) = p.function("font-tech") {
            let known = ["variations", "features-opentype"];
            let name = inner.any_ident()?;
            return Some(Condition::Is(
                known.iter().any(|k| name.eq_ignore_ascii_case(k)),
            ));
        }
        let mut inner = p.parens()?;
        supports_declaration(&mut inner).map(Condition::Is)
    };
    let c = p.whole(|p| Condition::read(p, true, &leaf, 0));
    c.and_then(|c| c.evaluate(&mut |b| Some(*b))) == Some(true)
}

/// `None` if it is not even a declaration.
fn supports_declaration(p: &mut Parser) -> Option<bool> {
    let name = p.any_ident()?;
    (*p.next()? == Token::Colon).then_some(())?;
    p.skip_spaces();
    let mut out = vec![];
    let mut value = *p;
    // `!important` can be there.
    let mut q = *p;
    while let Some(t) = q.peek_raw() {
        if *t == Token::Delim('!') {
            value.end = q.at;
            q.raw();
            q.ident("important").then_some(())?;
            q.at_end().then_some(())?;
            break;
        }
        q.skip();
    }
    while value.end > value.at && value.tokens[value.end - 1].token == Token::Space {
        value.end -= 1;
    }
    Some(declaration::declare(name, value, false, &mut out))
}

/// `CSS.supports(property, value)`.
pub fn supports_property(name: &str, value: &str) -> bool {
    let text = preprocess(value);
    let tokens = tokenize(&text);
    let p = Parser::new(&text, &tokens, Options::default());
    !p.at_end() && declaration::declare(name, p, false, &mut vec![])
}

/// `CSS.supports(condition)`.
pub fn supports_condition(condition: &str) -> bool {
    let text = preprocess(condition);
    let tokens = tokenize(&text);
    let p = Parser::new(&text, &tokens, Options::default());
    let bare = || supports_declaration(&mut { p }) == Some(true);
    supports(p, &Reader::default()) || bare()
}

// ---------------------------------------------------------------------------------------------- containers

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum ContainerTest {
    Size(Feature),
    /// `style(--name: value)`; without a value, that it has one.
    Style(Atom, Option<Box<str>>),
}

/// What `@container` asks for.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct ContainerQuery {
    pub name: Option<Atom>,
    pub condition: Condition<ContainerTest>,
    /// If it needs containers with a size in the horizontal axis and in the vertical one.
    pub needs: (bool, bool),
}

/// A possible container of an element.
pub(crate) struct Container<'a> {
    /// Of its content, if layout has said it already.
    pub size: Option<(f32, f32)>,
    pub context: Context<'a>,
    pub custom: &'a crate::custom::CustomProperties,
}

impl ContainerQuery {
    pub fn read(p: Parser) -> Option<Self> {
        let leaf = |p: &mut Parser| {
            if let Some(inner) = p.function("style") {
                let style = |p: &mut Parser| {
                    let mut inner = p.parens().unwrap_or(*p);
                    let name = inner.any_ident().filter(|n| n.starts_with("--"))?;
                    let value = inner.token(&Token::Colon).then(|| inner.rest().into());
                    if value.is_none() && !inner.at_end() {
                        return None;
                    }
                    p.at = p.end;
                    Some(Condition::Is(ContainerTest::Style(name.into(), value)))
                };
                return inner.whole(style).or(Some(Condition::Unknown));
            }
            let inner = p.parens()?;
            feature(inner).map(|f| Condition::Is(ContainerTest::Size(f)))
        };
        p.whole(|p| {
            let name = p.custom_ident(&["none", "and", "or", "not"]);
            if p.at_end() {
                return None;
            }
            let condition = Condition::read(p, true, &leaf, 0)?;
            let mut needs = (false, false);
            condition.evaluate(&mut |t| {
                if let ContainerTest::Size(f) = t {
                    match &*f.name {
                        "width" | "inline-size" => needs.0 = true,
                        "height" | "block-size" => needs.1 = true,
                        _ => needs = (true, true),
                    }
                }
                None
            });
            Some(Self {
                name,
                condition,
                needs,
            })
        })
    }

    pub fn matches(&self, c: &Container) -> bool {
        let r = self.condition.evaluate(&mut |t| match t {
            ContainerTest::Style(name, None) => Some(c.custom.get(name).is_some()),
            ContainerTest::Style(name, Some(v)) => Some(
                c.custom
                    .get(name)
                    .is_some_and(|now| now.split_whitespace().eq(v.split_whitespace())),
            ),
            ContainerTest::Size(f) => {
                let (w, h) = c.size?;
                let (inline, block) = if c.context.vertical { (h, w) } else { (w, h) };
                let m = match &*f.name {
                    "width" => Measure::Length(w),
                    "height" => Measure::Length(h),
                    "inline-size" => Measure::Length(inline),
                    "block-size" => Measure::Length(block),
                    "aspect-ratio" => Measure::Ratio(w, h),
                    "orientation" => Measure::Word(
                        if h >= w { "portrait" } else { "landscape" },
                        &["portrait", "landscape"],
                    ),
                    _ => return None,
                };
                compare(f, &m, &|l| {
                    crate::css::Css::compute(l, &c.context).resolve(0.0)
                })
            }
        });
        r == Some(true)
    }
}

/// The `<source>` that a `<picture>` chooses for its image, if any is good for it.
pub fn picture_source(d: &Document, image: NodeId, environment: &Environment) -> Option<NodeId> {
    const KNOWN: [&str; 7] = ["png", "jpeg", "gif", "webp", "svg+xml", "bmp", "x-icon"];
    let picture = d.parent(image)?;
    if d.element(picture)?.name.as_str() != "picture" {
        return None;
    }
    d.children(picture).take_while(|c| *c != image).find(|c| {
        let Some(e) = d.element(*c).filter(|e| e.name.as_str() == "source") else {
            return false;
        };
        let kind = e.attribute("type").and_then(|t| t.strip_prefix("image/"));
        (e.attribute("type").is_none() || kind.is_some_and(|k| KNOWN.contains(&k)))
            && e.attribute("srcset").is_some_and(|s| !s.trim().is_empty())
            && (e.attribute("media")).is_none_or(|m| MediaList::parse(m).matches(environment))
    })
}

/// `sizes=""` of an image: the first one whose condition is true. In pixels.
pub fn source_size(sizes: &str, environment: &Environment) -> f32 {
    let text = preprocess(sizes);
    let tokens = tokenize(&text);
    let mut p = Parser::new(&text, &tokens, Options::default());
    let font = Font {
        size: environment.font_size,
        ..Default::default()
    };
    while !p.at_end() {
        let start = p.at;
        while p.peek_raw().is_some_and(|t| *t != Token::Comma) {
            p.skip();
        }
        let piece = Parser {
            at: start,
            end: p.at,
            ..p
        };
        p.raw();
        let found = piece.whole(|p| {
            let length = |p: &mut Parser| {
                let l = p.length(crate::css::POSITIVE)?;
                p.at_end().then(|| {
                    with_font(environment, &font, |cx| {
                        crate::css::Css::compute(&l, cx).resolve(0.0)
                    })
                })
            };
            if let Some(v) = p.attempt(length) {
                return Some(v);
            }
            let c = Condition::read(p, true, &feature_in_parens, 0)?;
            let v = length(p)?;
            (c.evaluate(&mut |f| media_feature(f, environment)) == Some(true)).then_some(v)
        });
        if let Some(v) = found {
            return v;
        }
    }
    environment.width
}
