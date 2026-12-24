//! The types of the rest of the properties: how they are read, computed and written.
use crate::color::Color;
use crate::context::Context;
use crate::css::{
    Css, Field, LENGTH, LENGTH_PERCENT, POSITIVE, POSITIVE_PERCENT, Range, Writer, between,
};
use crate::images::{lerp_shadows, multiply, shadow};
use crate::parser::Parser;
use crate::style::*;
use crate::tokens::Token;
use crate::values::{Edge, Length, Position2, Repr, Url};
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------- wrappers

macro_rules! optional {
    ($($(#[$m:meta])* $name:ident $word:literal;)+) => {$(
        $(#[$m])*
        #[derive(Clone, PartialEq, Debug)]
        pub(crate) struct $name<T>(pub Option<T>);
        impl<T: Css> Css for $name<T> {
            fn compute(&self, cx: &Context) -> Self {
                Self(self.0.as_ref().map(|v| v.compute(cx)))
            }
            fn write(&self, w: &mut Writer) {
                match &self.0 {
                    Some(v) => v.write(w),
                    None => w.text($word),
                }
            }
            fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
                Some(Self(Some(self.0.as_ref()?.lerp(to.0.as_ref()?, t)?)))
            }
        }
        impl<T: Css> Field<Option<T>> for $name<T> {
            fn set(&self, cx: &Context, slot: &mut Option<T>) {
                *slot = self.compute(cx).0;
            }
            fn get(slot: &Option<T>) -> Self {
                Self(slot.clone())
            }
        }
        impl<T> $name<T> {
            pub fn read(p: &mut Parser, f: impl FnOnce(&mut Parser) -> Option<T>) -> Option<Self> {
                if p.ident($word) { Some(Self(None)) } else { f(p).map(|v| Self(Some(v))) }
            }
        }
    )+};
}
optional! {
    OrAuto "auto";
    OrNone "none";
    OrNormal "normal";
}

/// Shared lists, separated by commas.
impl<T: Css> Css for Arc<[T]> {
    fn compute(&self, cx: &Context) -> Self {
        if self.is_empty() {
            self.clone()
        } else {
            self.iter().map(|v| v.compute(cx)).collect()
        }
    }
    fn write(&self, w: &mut Writer) {
        if self.is_empty() {
            w.text("normal");
        }
        w.list(self, ", ", |w, v| v.write(w));
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        if self.len() != to.len() {
            return None;
        }
        self.iter()
            .zip(to.iter())
            .map(|(a, b)| a.lerp(b, t))
            .collect()
    }
}

macro_rules! number_like {
    ($($(#[$m:meta])* $name:ident($min:expr, $max:expr, $times:expr, $unit:literal);)+) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Debug)]
        pub(crate) struct $name(pub f32);
        impl Css for $name {
            fn write(&self, w: &mut Writer) {
                if self.0 == f32::INFINITY {
                    return w.text("infinite");
                }
                w.number(self.0 * $times);
                w.text($unit);
            }
            fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
                Some(Self(between(self.0, to.0, t).clamp($min, $max)))
            }
        }
        impl Field<f32> for $name {
            fn set(&self, _: &Context, slot: &mut f32) {
                *slot = self.0;
            }
            fn get(slot: &f32) -> Self {
                Self(*slot)
            }
        }
        impl Field<Vec<f32>> for Vec<$name> {
            fn set(&self, _: &Context, slot: &mut Vec<f32>) {
                *slot = self.iter().map(|v| v.0).collect();
            }
            fn get(slot: &Vec<f32>) -> Self {
                slot.iter().map(|v| $name(*v)).collect()
            }
        }
    )+};
}
number_like! {
    /// From 0 to 1.
    Unit(0.0, 1.0, 1.0, "");
    Positive(0.0, f32::MAX, 1.0, "");
    Seconds(f32::MIN, f32::MAX, 1.0, "s");
    Stretch(0.0, f32::MAX, 100.0, "%");
    Iterations(0.0, f32::MAX, 1.0, "");
}

pub(crate) fn opacity(p: &mut Parser) -> Option<Unit> {
    p.number_or_percentage(f32::MIN)
        .map(|v| Unit(v.clamp(0.0, 1.0)))
}
pub(crate) fn positive(p: &mut Parser) -> Option<Positive> {
    p.number(0.0).map(Positive)
}

// ---------------------------------------------------------------------------------------------- fonts

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum FontSize {
    Length(Length),
    /// Times `medium`.
    Keyword(f32),
    Larger,
    Smaller,
}

const SIZES: [(&str, f32); 8] = [
    ("xx-small", 9.0 / 16.0),
    ("x-small", 10.0 / 16.0),
    ("small", 13.0 / 16.0),
    ("medium", 1.0),
    ("large", 18.0 / 16.0),
    ("x-large", 24.0 / 16.0),
    ("xx-large", 32.0 / 16.0),
    ("xxx-large", 48.0 / 16.0),
];

pub(crate) fn font_size(p: &mut Parser) -> Option<FontSize> {
    p.keyword(|k| match k {
        "larger" => Some(FontSize::Larger),
        "smaller" => Some(FontSize::Smaller),
        "-webkit-xxx-large" => Some(FontSize::Keyword(3.0)),
        k => SIZES
            .iter()
            .find(|s| s.0 == k)
            .map(|s| FontSize::Keyword(s.1)),
    })
    .or_else(|| p.length(POSITIVE_PERCENT).map(FontSize::Length))
}

impl Css for FontSize {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Length(l) => l.write(w),
            Self::Keyword(k) => w.text(SIZES.iter().find(|s| s.1 == *k).map_or("medium", |s| s.0)),
            Self::Larger => w.text("larger"),
            Self::Smaller => w.text("smaller"),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Length(a), Self::Length(b)) => Some(Self::Length(a.lerp(b, t)?.at_least_zero())),
            _ => None,
        }
    }
}
impl Field<f32> for FontSize {
    fn set(&self, cx: &Context, slot: &mut f32) {
        let parent = cx.parent_font.size;
        let v = match self {
            Self::Length(l) => l.compute(cx).resolve(parent),
            Self::Keyword(k) => k * cx.environment.font_size,
            Self::Larger => parent * 1.2,
            Self::Smaller => parent / 1.2,
        };
        // Bigger than this there is nothing to be read, and the glyphs would take all the memory.
        *slot = v.clamp(0.0, 10_000.0);
    }
    fn get(slot: &f32) -> Self {
        Self::Length(Length::px(*slot))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum FontWeight {
    Number(f32),
    Bolder,
    Lighter,
}
pub(crate) fn font_weight(p: &mut Parser) -> Option<FontWeight> {
    p.keyword(|k| {
        Some(match k {
            "normal" => FontWeight::Number(400.0),
            "bold" => FontWeight::Number(700.0),
            "bolder" => FontWeight::Bolder,
            "lighter" => FontWeight::Lighter,
            _ => return None,
        })
    })
    .or_else(|| match p.peek()? {
        Token::Number(v, _) if !(1.0..=1000.0).contains(v) => None,
        _ => p
            .number(f32::MIN)
            .map(|v| FontWeight::Number(v.clamp(1.0, 1000.0))),
    })
}
impl Css for FontWeight {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Number(v) => w.number(*v),
            Self::Bolder => w.text("bolder"),
            Self::Lighter => w.text("lighter"),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Number(a), Self::Number(b)) => {
                Some(Self::Number(between(*a, *b, t).clamp(1.0, 1000.0)))
            }
            _ => None,
        }
    }
}
impl Field<f32> for FontWeight {
    fn set(&self, cx: &Context, slot: &mut f32) {
        let parent = cx.parent_font.weight;
        *slot = match self {
            Self::Number(v) => *v,
            Self::Bolder => match parent {
                p if p < 350.0 => 400.0,
                p if p < 550.0 => 700.0,
                p => p.max(900.0),
            },
            Self::Lighter => match parent {
                p if p < 100.0 => p,
                p if p < 550.0 => 100.0,
                p if p < 750.0 => 400.0,
                _ => 700.0,
            },
        };
    }
    fn get(slot: &f32) -> Self {
        Self::Number(*slot)
    }
}

pub(crate) fn stretch_keyword(k: &str) -> Option<Stretch> {
    Some(Stretch(match k {
        "ultra-condensed" => 0.5,
        "extra-condensed" => 0.625,
        "condensed" => 0.75,
        "semi-condensed" => 0.875,
        "normal" => 1.0,
        "semi-expanded" => 1.125,
        "expanded" => 1.25,
        "extra-expanded" => 1.5,
        "ultra-expanded" => 2.0,
        _ => return None,
    }))
}
pub(crate) fn font_stretch(p: &mut Parser) -> Option<Stretch> {
    p.keyword(stretch_keyword)
        .or_else(|| p.percentage(0.0, f32::MAX).map(Stretch))
}

pub(crate) fn font_style(p: &mut Parser) -> Option<FontStyle> {
    Some(match p.one_of(&["normal", "italic", "oblique"])? {
        0 => FontStyle::Normal,
        1 => FontStyle::Italic,
        _ => {
            let a = p.attempt(|p| p.angle(true));
            if a.is_some_and(|a| !(-90.0..=90.0).contains(&a)) {
                return None;
            }
            FontStyle::Oblique(a.unwrap_or(14.0))
        }
    })
}
impl Css for FontStyle {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Normal => w.text("normal"),
            Self::Italic => w.text("italic"),
            Self::Oblique(a) => {
                w.text("oblique");
                if *a != 14.0 {
                    w.text(" ");
                    w.number(*a);
                    w.text("deg");
                }
            }
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let angle = |s: &Self| match s {
            Self::Normal => Some(0.0),
            Self::Oblique(a) => Some(*a),
            Self::Italic => None,
        };
        Some(Self::Oblique(
            between(angle(self)?, angle(to)?, t).clamp(-90.0, 90.0),
        ))
    }
}

pub(crate) fn font_families(p: &mut Parser) -> Option<Arc<[FontFamily]>> {
    let list = p.list(|p| {
        if let Some(s) = p.string() {
            return Some(FontFamily::Name(s.into()));
        }
        let words = p.many(Parser::any_ident)?;
        if let [one] = words[..] {
            let lower = one.to_ascii_lowercase();
            if let Some(g) = GenericFamily::from_keyword(&lower) {
                return Some(FontFamily::Generic(g));
            }
            if matches!(
                &*lower,
                "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "default"
            ) {
                return None;
            }
        }
        Some(FontFamily::Name(words.join(" ").into()))
    })?;
    Some(list.into())
}
impl Css for FontFamily {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Generic(g) => g.write(w),
            Self::Name(n) => {
                let plain = |word: &str| {
                    !word.is_empty()
                        && word.bytes().all(crate::tokens::is_name)
                        && !word.starts_with(|c: char| c.is_ascii_digit() || c == '-')
                };
                let known = GenericFamily::from_keyword(&n.to_ascii_lowercase()).is_some();
                if plain(n) && !known && !crate::declaration::is_reserved(n) {
                    w.text(n);
                } else {
                    w.string(n);
                }
            }
        }
    }
}

pub(crate) fn font_settings(p: &mut Parser, feature: bool) -> Option<Arc<[FontSetting]>> {
    if p.ident("normal") {
        return Some(Arc::new([]));
    }
    let mut list = p.list(|p| {
        let tag: [u8; 4] = p.string()?.as_bytes().try_into().ok()?;
        if !tag.iter().all(|b| (0x20..=0x7e).contains(b)) {
            return None;
        }
        let value = if !feature {
            p.number(f32::MIN)?
        } else if let Some(n) = p.one_of(&["off", "on"]) {
            n as f32
        } else {
            p.integer(0).unwrap_or(1) as f32
        };
        Some(FontSetting { tag, value })
    })?;
    // The last one of each wins, and the order does not matter.
    let mut n = 0;
    list.retain(|_| true);
    while n < list.len() {
        if list[n + 1..].iter().take(256).any(|s| s.tag == list[n].tag) {
            list.remove(n);
        } else {
            n += 1;
        }
    }
    list.sort_by_key(|s| s.tag);
    Some(list.into())
}
impl Css for FontSetting {
    fn write(&self, w: &mut Writer) {
        w.string(&String::from_utf8_lossy(&self.tag));
        if self.value != 1.0 {
            w.text(" ");
            w.number(self.value);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        (self.tag == to.tag).then(|| Self {
            tag: self.tag,
            value: between(self.value, to.value, t),
        })
    }
}

/// Sets of words, each with what it turns on.
macro_rules! flags {
    ($t:ty, $none:literal, $fn:ident, [$($word:literal $(| $alias:literal)* => |$s:ident| $test:expr, $set:expr;)+]) => {
        impl Css for $t {
            fn write(&self, w: &mut Writer) {
                let words: Vec<&str> = [$(($word, { let $s = self; $test })),+].iter().filter(|f| f.1).map(|f| f.0).collect();
                w.text(&if words.is_empty() { $none.to_owned() } else { words.join(" ") });
            }
        }
        pub(crate) fn $fn(p: &mut Parser) -> Option<$t> {
            let mut out = <$t>::default();
            if p.ident($none) {
                return Some(out);
            }
            let mut some = false;
            while let Some(word) = p.attempt(|p| p.any_ident().map(str::to_ascii_lowercase)) {
                match &*word {
                    $($word $(| $alias)* => {
                        let $s = &mut out;
                        let before = $s.clone();
                        $set;
                        // Repeated, or against another one.
                        if before == *$s { return None; }
                    })+
                    _ => return None,
                }
                some = true;
            }
            some.then_some(out)
        }
    };
}
flags!(FontLigatures, "normal", ligatures_inner, [
    "common-ligatures" => |s| s.common == Some(true), s.common = s.common.or(Some(true));
    "no-common-ligatures" => |s| s.common == Some(false), s.common = s.common.or(Some(false));
    "discretionary-ligatures" => |s| s.discretionary == Some(true), s.discretionary = s.discretionary.or(Some(true));
    "no-discretionary-ligatures" => |s| s.discretionary == Some(false), s.discretionary = s.discretionary.or(Some(false));
    "historical-ligatures" => |s| s.historical == Some(true), s.historical = s.historical.or(Some(true));
    "no-historical-ligatures" => |s| s.historical == Some(false), s.historical = s.historical.or(Some(false));
    "contextual" => |s| s.contextual == Some(true), s.contextual = s.contextual.or(Some(true));
    "no-contextual" => |s| s.contextual == Some(false), s.contextual = s.contextual.or(Some(false));
]);
pub(crate) const NO_LIGATURES: FontLigatures = FontLigatures {
    common: Some(false),
    discretionary: Some(false),
    historical: Some(false),
    contextual: Some(false),
};
pub(crate) fn font_ligatures(p: &mut Parser) -> Option<FontLigatures> {
    if p.ident("none") {
        Some(NO_LIGATURES)
    } else {
        ligatures_inner(p)
    }
}
flags!(FontNumeric, "normal", font_numeric, [
    "lining-nums" => |s| s.lining, s.lining = !s.old_style;
    "oldstyle-nums" => |s| s.old_style, s.old_style = !s.lining;
    "proportional-nums" => |s| s.proportional, s.proportional = !s.tabular;
    "tabular-nums" => |s| s.tabular, s.tabular = !s.proportional;
    "diagonal-fractions" => |s| s.diagonal_fractions, s.diagonal_fractions = !s.stacked_fractions;
    "stacked-fractions" => |s| s.stacked_fractions, s.stacked_fractions = !s.diagonal_fractions;
    "ordinal" => |s| s.ordinal, s.ordinal = true;
    "slashed-zero" => |s| s.slashed_zero, s.slashed_zero = true;
]);
flags!(DecorationLine, "none", decoration_line, [
    "underline" => |s| s.underline, s.underline = true;
    "overline" => |s| s.overline, s.overline = true;
    "line-through" => |s| s.line_through, s.line_through = true;
    "blink" => |s| s.blink, s.blink = true;
    "spelling-error" => |s| s.spelling_error, s.spelling_error = true;
    "grammar-error" => |s| s.grammar_error, s.grammar_error = true;
]);
flags!(UnderlinePosition, "auto", underline_position, [
    "from-font" => |s| s.from_font, s.from_font = !s.under;
    "under" => |s| s.under, s.under = !s.from_font;
    "left" => |s| s.left, s.left = !s.right;
    "right" => |s| s.right, s.right = !s.left;
]);
flags!(Contain, "none", contain_words, [
    "size" => |s| s.size, s.size = !s.inline_size;
    "inline-size" => |s| s.inline_size, s.inline_size = !s.size;
    "layout" => |s| s.layout, s.layout = true;
    "style" => |s| s.style, s.style = true;
    "paint" => |s| s.paint, s.paint = true;
]);
pub(crate) fn contain(p: &mut Parser) -> Option<Contain> {
    let content = Contain {
        layout: true,
        style: true,
        paint: true,
        ..Default::default()
    };
    match p.one_of(&["content", "strict"]) {
        Some(0) => Some(content),
        Some(_) => Some(Contain {
            size: true,
            ..content
        }),
        None => contain_words(p),
    }
}
flags!(TextTransform, "none", transform_words, [
    "capitalize" => |s| s.case == TextCase::Capitalize, s.case = TextCase::Capitalize;
    "uppercase" => |s| s.case == TextCase::Uppercase, s.case = TextCase::Uppercase;
    "lowercase" => |s| s.case == TextCase::Lowercase, s.case = TextCase::Lowercase;
    "full-width" => |s| s.full_width, s.full_width = true;
    "full-size-kana" => |s| s.full_size_kana, s.full_size_kana = true;
]);
pub(crate) fn text_transform(p: &mut Parser) -> Option<TextTransform> {
    let words = {
        let mut q = *p;
        std::iter::from_fn(|| q.any_ident())
            .take(9)
            .filter(|w| {
                w.to_ascii_lowercase().ends_with("case") || w.eq_ignore_ascii_case("capitalize")
            })
            .count()
    };
    if words > 1 { None } else { transform_words(p) }
}

/// `letter-spacing` and `word-spacing`: percentages of the font size.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Spacing(pub Length);
pub(crate) fn spacing(p: &mut Parser) -> Option<Spacing> {
    if p.ident("normal") {
        Some(Spacing(Length::ZERO))
    } else {
        p.length(LENGTH_PERCENT).map(Spacing)
    }
}
impl Css for Spacing {
    fn write(&self, w: &mut Writer) {
        if self.0.is_zero() {
            w.text("normal")
        } else {
            self.0.write(w)
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        self.0.lerp(&to.0, t).map(Self)
    }
}
impl Field<Length> for Spacing {
    fn set(&self, cx: &Context, slot: &mut Length) {
        *slot = Length::px(self.0.compute(cx).resolve(cx.font.size));
    }
    fn get(slot: &Length) -> Self {
        Self(slot.clone())
    }
}

pub(crate) fn line_height(p: &mut Parser) -> Option<LineHeight> {
    if p.ident("normal") {
        return Some(LineHeight::Normal);
    }
    if let Some(n) = p.number(0.0) {
        return Some(LineHeight::Number(n));
    }
    p.length(POSITIVE_PERCENT).map(LineHeight::Length)
}
impl Css for LineHeight {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(Length::px(l.compute(cx).resolve(cx.font.size))),
            l => l.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Normal => w.text("normal"),
            Self::Number(n) => w.number(*n),
            Self::Length(l) => l.write(w),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Number(a), Self::Number(b)) => Self::Number(between(*a, *b, t).max(0.0)),
            (Self::Length(a), Self::Length(b)) => Self::Length(a.lerp(b, t)?.at_least_zero()),
            _ => return None,
        })
    }
}

// ---------------------------------------------------------------------------------------------- text

pub(crate) fn text_indent(p: &mut Parser) -> Option<TextIndent> {
    let mut out = TextIndent::default();
    let mut some = false;
    p.any_order(3, |p, n| match n {
        0 => {
            some = p.length(LENGTH_PERCENT).map(|l| out.length = l).is_some();
            some
        }
        1 if p.ident("hanging") => {
            out.hanging = true;
            true
        }
        2 if p.ident("each-line") => {
            out.each_line = true;
            true
        }
        _ => false,
    });
    some.then_some(out)
}
impl Css for TextIndent {
    fn compute(&self, cx: &Context) -> Self {
        Self {
            length: self.length.compute(cx),
            ..*self
        }
    }
    fn write(&self, w: &mut Writer) {
        self.length.write(w);
        if self.hanging {
            w.text(" hanging");
        }
        if self.each_line {
            w.text(" each-line");
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let same = self.hanging == to.hanging && self.each_line == to.each_line;
        same.then(|| {
            Some(Self {
                length: self.length.lerp(&to.length, t)?,
                ..*self
            })
        })?
    }
}

pub(crate) fn tab_size(p: &mut Parser) -> Option<TabSize> {
    p.number(0.0)
        .map(TabSize::Number)
        .or_else(|| p.length(POSITIVE).map(TabSize::Length))
}
impl Css for TabSize {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            n => n.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Number(n) => w.number(*n),
            Self::Length(l) => l.write(w),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Number(a), Self::Number(b)) => Self::Number(between(*a, *b, t).max(0.0)),
            (Self::Length(a), Self::Length(b)) => Self::Length(a.lerp(b, t)?.at_least_zero()),
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct TextShadows(pub Vec<Shadow>);
impl TextShadows {
    pub fn read(p: &mut Parser) -> Option<Self> {
        if p.ident("none") {
            Some(Self(vec![]))
        } else {
            p.list(|p| shadow(p, true)).map(Self)
        }
    }
}
impl Css for TextShadows {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        w.list(&self.0, ", ", |w, s| s.write_text(w));
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        lerp_shadows(&self.0, &to.0, t).map(Self)
    }
}
impl Field<Arc<[Shadow]>> for TextShadows {
    fn set(&self, cx: &Context, slot: &mut Arc<[Shadow]>) {
        *slot = self.0.iter().map(|s| s.compute(cx)).collect();
    }
    fn get(slot: &Arc<[Shadow]>) -> Self {
        Self(slot.to_vec())
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct BoxShadows(pub Vec<Shadow>);
impl BoxShadows {
    pub fn read(p: &mut Parser) -> Option<Self> {
        if p.ident("none") {
            Some(Self(vec![]))
        } else {
            p.list(|p| shadow(p, false)).map(Self)
        }
    }
}
impl Css for BoxShadows {
    fn write(&self, w: &mut Writer) {
        self.0.write(w);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        lerp_shadows(&self.0, &to.0, t).map(Self)
    }
}
impl Field<Vec<Shadow>> for BoxShadows {
    fn set(&self, cx: &Context, slot: &mut Vec<Shadow>) {
        *slot = self.0.compute(cx);
    }
    fn get(slot: &Vec<Shadow>) -> Self {
        Self(slot.clone())
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Filters(pub Vec<Filter>);
impl Filters {
    pub fn read(p: &mut Parser) -> Option<Self> {
        if p.ident("none") {
            Some(Self(vec![]))
        } else {
            p.many(crate::images::filter).map(Self)
        }
    }
}
impl Css for Filters {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        w.list(&self.0, " ", |w, f| f.write(w));
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        (0..self.0.len().max(to.0.len()))
            .map(|n| match (self.0.get(n), to.0.get(n)) {
                (Some(a), Some(b)) => a.lerp(b, t),
                (Some(a), None) => a.lerp(&a.neutral()?, t),
                (None, Some(b)) => b.neutral()?.lerp(b, t),
                (None, None) => None,
            })
            .collect::<Option<_>>()
            .map(Self)
    }
}
impl Field<Vec<Filter>> for Filters {
    fn set(&self, cx: &Context, slot: &mut Vec<Filter>) {
        *slot = self.0.iter().map(|f| f.compute(cx)).collect();
    }
    fn get(slot: &Vec<Filter>) -> Self {
        Self(slot.clone())
    }
}

pub(crate) fn emphasis(p: &mut Parser) -> Option<TextEmphasis> {
    if p.ident("none") {
        return Some(TextEmphasis::None);
    }
    if let Some(s) = p.string() {
        return Some(TextEmphasis::Mark(s.into()));
    }
    let (mut open, mut mark) = (false, None);
    p.any_order(2, |p, n| match n {
        0 => p
            .one_of(&["filled", "open"])
            .map(|n| open = n == 1)
            .is_some(),
        _ => p
            .one_of(&["dot", "circle", "double-circle", "triangle", "sesame"])
            .map(|n| mark = Some(n))
            .is_some(),
    })
    .then_some(())?;
    let marks = [["•", "◦"], ["●", "○"], ["◉", "◎"], ["▲", "△"], ["﹅", "﹆"]];
    Some(TextEmphasis::Mark(
        marks[mark.unwrap_or(1)][usize::from(open)].into(),
    ))
}
impl Css for TextEmphasis {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::Mark(s) => w.string(s),
        }
    }
}

pub(crate) fn color_scheme(p: &mut Parser) -> Option<ColorScheme> {
    let mut out = ColorScheme::default();
    if p.ident("normal") {
        return Some(out);
    }
    let mut some = false;
    while let Some(word) = p.custom_ident(&["normal", "none"]) {
        match &*word.to_ascii_lowercase() {
            "light" => out.light = true,
            "dark" => out.dark = true,
            "only" if !out.only => {
                out.only = true;
                continue;
            }
            "only" => return None,
            _ => out.other.push(word),
        }
        some = true;
    }
    some.then_some(out)
}
impl Css for ColorScheme {
    fn write(&self, w: &mut Writer) {
        let mut words: Vec<&str> = vec![];
        if self.light {
            words.push("light");
        }
        if self.dark {
            words.push("dark");
        }
        words.extend(self.other.iter().map(|a| &**a));
        if words.is_empty() {
            return w.text("normal");
        }
        if self.only {
            words.push("only");
        }
        w.text(&words.join(" "));
    }
}

pub(crate) fn cursor(p: &mut Parser) -> Option<Cursor> {
    let mut images = vec![];
    while let Some(i) = p.image() {
        let at = p.attempt(|p| Some((p.number(f32::MIN)?, p.number(f32::MIN)?)));
        images.push((i, at));
        p.comma().then_some(())?;
    }
    Some(Cursor {
        images,
        kind: p.keyword(CursorKind::from_keyword)?,
    })
}
impl Css for Cursor {
    fn compute(&self, cx: &Context) -> Self {
        let images = self
            .images
            .iter()
            .map(|(i, at)| (i.compute(cx), *at))
            .collect();
        Self {
            images,
            kind: self.kind,
        }
    }
    fn write(&self, w: &mut Writer) {
        for (i, at) in &self.images {
            i.write(w);
            if let Some((x, y)) = at {
                w.text(" ");
                w.number(*x);
                w.text(" ");
                w.number(*y);
            }
            w.text(", ");
        }
        self.kind.write(w);
    }
}

pub(crate) fn list_style_type(p: &mut Parser) -> Option<ListStyleType> {
    if p.ident("none") {
        return Some(ListStyleType::None);
    }
    if let Some(s) = p.string() {
        return Some(ListStyleType::Text(s.into()));
    }
    counter_style(p)
}
fn counter_style(p: &mut Parser) -> Option<ListStyleType> {
    if let Some(mut inner) = p.function("symbols") {
        inner.one_of(&["cyclic", "numeric", "alphabetic", "symbolic", "fixed"]);
        let symbols = inner.many(|p| p.string().map(Atom::from))?;
        return inner
            .at_end()
            .then(|| ListStyleType::Symbols(symbols.into()));
    }
    let name = p.custom_ident(&["none"])?;
    let lower = name.to_ascii_lowercase();
    let known = crate::counters::is_known(&lower);
    Some(ListStyleType::Name(if known { lower.into() } else { name }))
}
impl Css for ListStyleType {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::Name(n) => w.ident(n),
            Self::Text(s) => w.string(s),
            Self::Symbols(s) => {
                w.text("symbols(");
                w.list(s, " ", |w, s| w.string(s));
                w.text(")");
            }
        }
    }
}

pub(crate) fn quotes(p: &mut Parser) -> Option<Quotes> {
    match p.one_of(&["auto", "none"]) {
        Some(0) => return Some(Quotes::Auto),
        Some(_) => return Some(Quotes::None),
        None => {}
    }
    let pairs = p.many(|p| Some((Atom::from(p.string()?), Atom::from(p.string()?))))?;
    Some(Quotes::Pairs(pairs.into()))
}
impl Css for Quotes {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Auto => w.text("auto"),
            Self::None => w.text("none"),
            Self::Pairs(v) => w.list(v, " ", |w, p| {
                w.string(&p.0);
                w.text(" ");
                w.string(&p.1);
            }),
        }
    }
}

pub(crate) type SharedColors = Arc<(Color, Color)>;
impl Css for SharedColors {
    fn compute(&self, cx: &Context) -> Self {
        Self::new((self.0.compute(cx), self.1.compute(cx)))
    }
    fn write(&self, w: &mut Writer) {
        self.0.write(w);
        w.text(" ");
        self.1.write(w);
    }
}

// ---------------------------------------------------------------------------------------------- the box

macro_rules! size_type {
    ($t:ident, $empty:ident $word:literal) => {
        impl Css for $t {
            fn compute(&self, cx: &Context) -> Self {
                match self {
                    Self::Length(l) => Self::Length(l.compute(cx)),
                    Self::FitContent(Some(l)) => Self::FitContent(Some(l.compute(cx))),
                    s => s.clone(),
                }
            }
            #[allow(unreachable_patterns)]
            fn write(&self, w: &mut Writer) {
                match self {
                    Self::$empty => w.text($word),
                    Self::Length(l) => l.write(w),
                    Self::MinContent => w.text("min-content"),
                    Self::MaxContent => w.text("max-content"),
                    Self::FitContent(None) => w.text("fit-content"),
                    Self::FitContent(Some(l)) => {
                        w.text("fit-content(");
                        l.write(w);
                        w.text(")");
                    }
                    Self::Stretch => w.text("stretch"),
                    _ => w.text("content"),
                }
            }
            fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
                match (self, to) {
                    (Self::Length(a), Self::Length(b)) => {
                        Some(Self::Length(a.lerp(b, t)?.at_least_zero()))
                    }
                    _ => None,
                }
            }
        }
        impl $t {
            pub(crate) fn read(p: &mut Parser) -> Option<Self> {
                p.keyword(|k| {
                    Some(match k {
                        $word => Self::$empty,
                        "min-content" | "-webkit-min-content" | "-moz-min-content" => {
                            Self::MinContent
                        }
                        "max-content"
                        | "-webkit-max-content"
                        | "-moz-max-content"
                        | "intrinsic" => Self::MaxContent,
                        "fit-content" | "-webkit-fit-content" | "-moz-fit-content" => {
                            Self::FitContent(None)
                        }
                        "stretch" | "-webkit-fill-available" | "-moz-available" => Self::Stretch,
                        _ => return None,
                    })
                })
                .or_else(|| {
                    let mut inner = p.function("fit-content")?;
                    let l = inner.length(POSITIVE_PERCENT)?;
                    inner.at_end().then_some(Self::FitContent(Some(l)))
                })
                .or_else(|| p.length(POSITIVE_PERCENT).map(Self::Length))
            }
        }
    };
}
size_type!(Size, Auto "auto");
size_type!(MaxSize, None "none");

pub(crate) fn flex_basis(p: &mut Parser) -> Option<Size> {
    if p.ident("content") {
        Some(Size::Content)
    } else {
        Size::read(p)
    }
}

impl Css for LengthOrAuto {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            Self::Auto => Self::Auto,
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Length(l) => l.write(w),
            Self::Auto => w.text("auto"),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Length(a), Self::Length(b)) => Some(Self::Length(a.lerp(b, t)?)),
            _ => None,
        }
    }
}
impl LengthOrAuto {
    pub(crate) fn read(p: &mut Parser, range: Range) -> Option<Self> {
        if p.ident("auto") {
            Some(Self::Auto)
        } else {
            p.length(range).map(Self::Length)
        }
    }
}
pub(crate) fn margin(p: &mut Parser) -> Option<LengthOrAuto> {
    LengthOrAuto::read(p, LENGTH_PERCENT)
}
pub(crate) fn positive_or_auto(p: &mut Parser) -> Option<LengthOrAuto> {
    LengthOrAuto::read(p, POSITIVE_PERCENT)
}
pub(crate) fn padding(p: &mut Parser) -> Option<Length> {
    p.length(POSITIVE_PERCENT)
}
pub(crate) fn plain_length(p: &mut Parser) -> Option<Length> {
    p.length(LENGTH)
}
pub(crate) fn positive_length(p: &mut Parser) -> Option<Length> {
    p.length(POSITIVE)
}

/// Of borders, outlines and lines between columns: whole pixels of the screen, and never less than one.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct LineWidth(pub Length);
pub(crate) fn line_width(p: &mut Parser) -> Option<LineWidth> {
    let named = p
        .one_of(&["thin", "medium", "thick"])
        .map(|n| Length::px([1.0, 3.0, 5.0][n]));
    named.or_else(|| p.length(POSITIVE)).map(LineWidth)
}
impl Css for LineWidth {
    fn write(&self, w: &mut Writer) {
        self.0.write(w);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        self.0.lerp(&to.0, t).map(|l| Self(l.at_least_zero()))
    }
}
impl Field<Length> for LineWidth {
    fn set(&self, cx: &Context, slot: &mut Length) {
        let v = self.0.compute(cx).resolve(0.0);
        let dots = v * cx.environment.scale;
        let whole = if dots > 0.0 && dots < 1.0 {
            1.0
        } else {
            (dots + 1e-3).floor()
        };
        *slot = Length::px(whole / cx.environment.scale.max(0.01));
    }
    fn get(slot: &Length) -> Self {
        Self(slot.clone())
    }
}
impl Field<ColumnRuleWidth> for LineWidth {
    fn set(&self, cx: &Context, slot: &mut ColumnRuleWidth) {
        Field::<Length>::set(self, cx, &mut slot.0);
    }
    fn get(slot: &ColumnRuleWidth) -> Self {
        Self(slot.0.clone())
    }
}

pub(crate) fn display(p: &mut Parser) -> Option<Display> {
    let mut words = p.many(Parser::any_ident)?;
    if words.len() == 1 {
        return Display::from_keyword(&words[0].to_ascii_lowercase());
    }
    if words.len() > 3 {
        return None;
    }
    // Outside, inside and `list-item`, in any order.
    let place = |w: &&str| match &*w.to_ascii_lowercase() {
        "block" | "inline" => 0,
        "list-item" => 2,
        _ => 1,
    };
    words.sort_by_key(place);
    Display::from_keyword(&words.join(" ").to_ascii_lowercase())
}

pub(crate) fn aspect_ratio(p: &mut Parser) -> Option<AspectRatio> {
    let mut out = AspectRatio::default();
    p.any_order(2, |p, n| match n {
        0 => {
            out.auto = p.ident("auto");
            out.auto
        }
        _ => p.ratio().map(|r| out.ratio = Some(r)).is_some(),
    });
    (out.auto || out.ratio.is_some()).then_some(out)
}
impl Parser<'_> {
    pub fn ratio(&mut self) -> Option<(f32, f32)> {
        let a = self.number(0.0)?;
        let b = if self.delim('/') {
            self.number(0.0)?
        } else {
            1.0
        };
        Some((a, b))
    }
}
impl Css for AspectRatio {
    fn write(&self, w: &mut Writer) {
        // The initial one has nothing.
        if self.auto || self.ratio.is_none() {
            w.text("auto");
        }
        if let Some((a, b)) = self.ratio {
            if self.auto {
                w.text(" ");
            }
            w.number(a);
            w.text(" / ");
            w.number(b);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let ((a, b), (c, d)) = (self.ratio?, to.ratio?);
        if self.auto || to.auto || a * b * c * d == 0.0 {
            return None;
        }
        Some(Self {
            ratio: Some((between((a / b).ln(), (c / d).ln(), t).exp(), 1.0)),
            auto: false,
        })
    }
}

pub(crate) fn vertical_align(p: &mut Parser) -> Option<VerticalAlign> {
    use VerticalAlign::*;
    const ALL: [VerticalAlign; 8] = [
        Baseline, Sub, Super, Top, TextTop, Middle, Bottom, TextBottom,
    ];
    p.one_of(&VERTICAL)
        .map(|n| ALL[n].clone())
        .or_else(|| p.length(LENGTH_PERCENT).map(Length))
}
const VERTICAL: [&str; 8] = [
    "baseline",
    "sub",
    "super",
    "top",
    "text-top",
    "middle",
    "bottom",
    "text-bottom",
];
impl Css for VerticalAlign {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            v => v.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        w.text(match self {
            Self::Baseline => VERTICAL[0],
            Self::Sub => VERTICAL[1],
            Self::Super => VERTICAL[2],
            Self::Top => VERTICAL[3],
            Self::TextTop => VERTICAL[4],
            Self::Middle => VERTICAL[5],
            Self::Bottom => VERTICAL[6],
            Self::TextBottom => VERTICAL[7],
            Self::Length(l) => return l.write(w),
        });
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Length(a), Self::Length(b)) => Some(Self::Length(a.lerp(b, t)?)),
            _ => None,
        }
    }
}

pub(crate) fn snap_type(p: &mut Parser) -> Option<ScrollSnapType> {
    if p.ident("none") {
        return Some(ScrollSnapType::default());
    }
    let axis = Some(p.keyword(SnapAxis::from_keyword)?);
    let mandatory = p.one_of(&["proximity", "mandatory"]) == Some(1);
    Some(ScrollSnapType { axis, mandatory })
}
impl Css for ScrollSnapType {
    fn write(&self, w: &mut Writer) {
        match self.axis {
            Some(a) => a.write(w),
            None => w.text("none"),
        }
        if self.mandatory {
            w.text(" mandatory");
        }
    }
}
pub(crate) fn snap_align(p: &mut Parser) -> Option<(SnapAlign, SnapAlign)> {
    let a = p.keyword(SnapAlign::from_keyword)?;
    Some((a, p.keyword(SnapAlign::from_keyword).unwrap_or(a)))
}

pub(crate) fn max_lines(p: &mut Parser) -> Option<MaxLines> {
    let mut out = MaxLines::default();
    if p.ident("none") {
        return Some(out);
    }
    let mark = |p: &mut Parser| match p.one_of(&["auto", "no-ellipsis"]) {
        Some(0) => Some(TextOverflow::Ellipsis),
        Some(_) => Some(TextOverflow::Clip),
        None => p.string().map(|s| TextOverflow::Text(s.into())),
    };
    let first = mark(p);
    out.lines = Some(crate::properties::natural(p)?);
    if let Some(m) = first.or_else(|| mark(p)) {
        out.mark = m;
    }
    Some(out)
}
impl Css for MaxLines {
    fn write(&self, w: &mut Writer) {
        let Some(n) = self.lines else {
            return w.text("none");
        };
        w.text(&n.to_string());
        match &self.mark {
            TextOverflow::Ellipsis => {}
            TextOverflow::Clip => w.text(" no-ellipsis"),
            TextOverflow::Text(s) => {
                w.text(" ");
                w.string(s);
            }
        }
    }
}
pub(crate) fn text_overflow(p: &mut Parser) -> Option<TextOverflow> {
    let one = |p: &mut Parser| match p.one_of(&["clip", "ellipsis"]) {
        Some(0) => Some(TextOverflow::Clip),
        Some(_) => Some(TextOverflow::Ellipsis),
        None => p.string().map(|s| TextOverflow::Text(s.into())),
    };
    one(p)
}
impl Css for TextOverflow {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Clip => w.text("clip"),
            Self::Ellipsis => w.text("ellipsis"),
            Self::Text(s) => w.string(s),
        }
    }
}

pub(crate) fn touch_action(p: &mut Parser) -> Option<TouchAction> {
    let mut out = TouchAction {
        pan_x: false,
        pan_y: false,
        pinch_zoom: false,
        other: false,
    };
    match p.one_of(&["auto", "none", "manipulation"]) {
        Some(0) => return Some(TouchAction::default()),
        Some(1) => return Some(out),
        Some(_) => {
            return Some(TouchAction {
                other: false,
                ..Default::default()
            });
        }
        None => {}
    }
    p.any_order(3, |p, n| {
        let (words, flag): (&[&str], _) = match n {
            0 => (&["pan-x", "pan-left", "pan-right"], &mut out.pan_x),
            1 => (&["pan-y", "pan-up", "pan-down"], &mut out.pan_y),
            _ => (&["pinch-zoom"], &mut out.pinch_zoom),
        };
        *flag = p.one_of(words).is_some();
        *flag
    })
    .then_some(out)
}
impl Css for TouchAction {
    fn write(&self, w: &mut Writer) {
        w.text(
            match (self.pan_x, self.pan_y, self.pinch_zoom, self.other) {
                (true, true, true, true) => "auto",
                (true, true, true, false) => "manipulation",
                (true, true, false, _) => "pan-x pan-y",
                (true, false, true, _) => "pan-x pinch-zoom",
                (true, false, false, _) => "pan-x",
                (false, true, true, _) => "pan-y pinch-zoom",
                (false, true, false, _) => "pan-y",
                (false, false, true, _) => "pinch-zoom",
                (false, false, false, _) => "none",
            },
        );
    }
}

pub(crate) fn scrollbar_gutter(p: &mut Parser) -> Option<ScrollbarGutter> {
    if p.ident("auto") {
        return Some(ScrollbarGutter::Auto);
    }
    let both = p.ident("both-edges");
    p.ident("stable").then_some(())?;
    let both = both || p.ident("both-edges");
    Some(if both {
        ScrollbarGutter::BothEdges
    } else {
        ScrollbarGutter::Stable
    })
}

/// Names separated by spaces, or `none`.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Names(pub Vec<Atom>);
pub(crate) fn names(p: &mut Parser, forbidden: &[&str]) -> Option<Names> {
    if p.ident("none") {
        return Some(Names(vec![]));
    }
    p.many(|p| p.custom_ident(forbidden)).map(Names)
}
impl Css for Names {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        w.list(&self.0, " ", |w, n| w.ident(n));
    }
}
impl Field<Vec<Atom>> for Names {
    fn set(&self, _: &Context, slot: &mut Vec<Atom>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Vec<Atom>) -> Self {
        Self(slot.clone())
    }
}
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct WillChange(pub Vec<Atom>);
pub(crate) fn will_change(p: &mut Parser) -> Option<WillChange> {
    if p.ident("auto") {
        return Some(WillChange(vec![]));
    }
    p.list(|p| p.custom_ident(&["none", "all", "auto", "will-change"]))
        .map(WillChange)
}
impl Css for WillChange {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("auto");
        }
        w.list(&self.0, ", ", |w, n| w.ident(n));
    }
}
impl Field<Vec<Atom>> for WillChange {
    fn set(&self, _: &Context, slot: &mut Vec<Atom>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Vec<Atom>) -> Self {
        Self(slot.clone())
    }
}

// ---------------------------------------------------------------------------------------------- flex and grid

pub(crate) fn alignment(
    p: &mut Parser,
    content: bool,
    inline: bool,
    own: bool,
) -> Option<Alignment> {
    use Align::*;
    if p.ident("normal") {
        return Some(Alignment::NORMAL);
    }
    if own && p.ident("auto") {
        return Some(Alignment::AUTO);
    }
    if !content && p.ident("stretch") {
        return Some(Alignment::new(Stretch));
    }
    if !(content && inline) {
        let first = p.ident("first");
        let last = !first && p.ident("last");
        if p.ident("baseline") {
            return Some(Alignment::new(if last { LastBaseline } else { Baseline }));
        }
        if first || last {
            return None;
        }
    }
    let overflow = match p.one_of(&["safe", "unsafe"]) {
        Some(0) => AlignOverflow::Safe,
        Some(_) => AlignOverflow::Unsafe,
        None => AlignOverflow::Default,
    };
    let at = p.keyword(Align::from_keyword)?;
    let ok = match at {
        Start | End | Center | FlexStart | FlexEnd => true,
        Left | Right => inline,
        SelfStart | SelfEnd => !content,
        AnchorCenter => own,
        SpaceBetween | SpaceAround | SpaceEvenly | Stretch => {
            content && overflow == AlignOverflow::Default
        }
        _ => false,
    };
    ok.then_some(Alignment {
        at,
        overflow,
        legacy: false,
    })
}
pub(crate) fn justify_items(p: &mut Parser) -> Option<Alignment> {
    p.attempt(|p| {
        let before = p.ident("legacy");
        let at = p.one_of(&["left", "right", "center"]);
        let legacy = before || p.ident("legacy");
        let at = match at {
            _ if !legacy => return None,
            Some(n) => [Align::Left, Align::Right, Align::Center][n],
            None => Align::Normal,
        };
        Some(Alignment {
            legacy: true,
            ..Alignment::new(at)
        })
    })
    .or_else(|| alignment(p, false, true, false))
}
impl Css for Alignment {
    fn write(&self, w: &mut Writer) {
        if self.legacy {
            w.text("legacy");
            if self.at == Align::Normal {
                return;
            }
            w.text(" ");
        }
        match self.overflow {
            AlignOverflow::Default => {}
            AlignOverflow::Safe => w.text("safe "),
            AlignOverflow::Unsafe => w.text("unsafe "),
        }
        self.at.write(w);
    }
}

pub(crate) const MAX_TRACKS: usize = 10_000;

impl Css for TrackBreadth {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            b => b.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Length(l) => l.write(w),
            Self::Fr(v) => {
                w.number(*v);
                w.text("fr");
            }
            Self::Auto => w.text("auto"),
            Self::MinContent => w.text("min-content"),
            Self::MaxContent => w.text("max-content"),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Length(a), Self::Length(b)) => Self::Length(a.lerp(b, t)?.at_least_zero()),
            (Self::Fr(a), Self::Fr(b)) => Self::Fr(between(*a, *b, t).max(0.0)),
            (a, b) if a == b => a.clone(),
            _ => return None,
        })
    }
}
fn breadth(p: &mut Parser, flexible: bool) -> Option<TrackBreadth> {
    if let Some(n) = p.one_of(&["auto", "min-content", "max-content"]) {
        return Some(
            [
                TrackBreadth::Auto,
                TrackBreadth::MinContent,
                TrackBreadth::MaxContent,
            ][n]
                .clone(),
        );
    }
    if flexible {
        let fr = p.attempt(|p| match p.next()? {
            Token::Dimension(v, _, u) if u.eq_ignore_ascii_case("fr") && *v >= 0.0 => {
                Some(*v as f32)
            }
            _ => None,
        });
        if let Some(v) = fr.or_else(|| p.calc_number(crate::calc::Kind::Flex)) {
            return Some(TrackBreadth::Fr(v.max(0.0)));
        }
    }
    p.length(POSITIVE_PERCENT).map(TrackBreadth::Length)
}

impl Css for TrackSize {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Breadth(b) => Self::Breadth(b.compute(cx)),
            Self::MinMax(a, b) => Self::MinMax(a.compute(cx), b.compute(cx)),
            Self::FitContent(l) => Self::FitContent(l.compute(cx)),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Breadth(b) => return b.write(w),
            Self::MinMax(a, b) => {
                w.text("minmax(");
                a.write(w);
                w.text(", ");
                b.write(w);
            }
            Self::FitContent(l) => {
                w.text("fit-content(");
                l.write(w);
            }
        }
        w.text(")");
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Breadth(a), Self::Breadth(b)) => Self::Breadth(a.lerp(b, t)?),
            (Self::MinMax(a, b), Self::MinMax(c, d)) => Self::MinMax(a.lerp(c, t)?, b.lerp(d, t)?),
            (Self::FitContent(a), Self::FitContent(b)) => Self::FitContent(a.lerp(b, t)?),
            _ => return None,
        })
    }
}
pub(crate) fn track_size(p: &mut Parser) -> Option<TrackSize> {
    if let Some(mut inner) = p.function("minmax") {
        let a = breadth(&mut inner, false)?;
        inner.comma().then_some(())?;
        let b = breadth(&mut inner, true)?;
        return inner.at_end().then_some(TrackSize::MinMax(a, b));
    }
    if let Some(mut inner) = p.function("fit-content") {
        let l = inner.length(POSITIVE_PERCENT)?;
        return inner.at_end().then_some(TrackSize::FitContent(l));
    }
    breadth(p, true).map(TrackSize::Breadth)
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct AutoTracks(pub Vec<TrackSize>);
pub(crate) fn auto_tracks(p: &mut Parser) -> Option<AutoTracks> {
    p.many(track_size).map(AutoTracks)
}
impl Css for AutoTracks {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("auto");
        }
        w.list(&self.0, " ", |w, t| t.write(w));
    }
}
impl Field<Vec<TrackSize>> for AutoTracks {
    fn set(&self, cx: &Context, slot: &mut Vec<TrackSize>) {
        *slot = self.0.compute(cx);
    }
    fn get(slot: &Vec<TrackSize>) -> Self {
        Self(slot.clone())
    }
}

pub(crate) fn line_names(p: &mut Parser) -> Option<Vec<Atom>> {
    let mut inner = p.block(&Token::Bracket)?;
    let names = inner
        .many(|p| p.custom_ident(&["span", "auto"]))
        .unwrap_or_default();
    inner.at_end().then_some(names)
}

/// Tracks with their names. `depth` 0 is outside of any `repeat()`.
fn tracks(p: &mut Parser, inside: bool) -> Option<Vec<Track>> {
    let mut out = vec![];
    let mut size = false;
    let mut auto = false;
    loop {
        if let Some(n) = p.attempt(line_names) {
            // Two in a row are not valid.
            if matches!(out.last(), Some(Track::Names(_))) {
                return None;
            }
            if !n.is_empty() {
                out.push(Track::Names(n));
            }
        } else if let Some(mut inner) = if inside { None } else { p.function("repeat") } {
            let how = inner.one_of(&["auto-fill", "auto-fit"]);
            let count = if how.is_some() { 1 } else { inner.integer(1)? };
            inner.comma().then_some(())?;
            let inner_tracks = tracks(&mut inner, true)?;
            inner.at_end().then_some(())?;
            let fixed = |b: &TrackBreadth| matches!(b, TrackBreadth::Length(_));
            if let Some(n) = how {
                let ok = inner_tracks.iter().all(|t| match t {
                    Track::Size(TrackSize::Breadth(b)) => fixed(b),
                    Track::Size(TrackSize::MinMax(a, b)) => fixed(a) || fixed(b),
                    Track::Size(TrackSize::FitContent(_)) => false,
                    _ => true,
                });
                if auto || !ok {
                    return None;
                }
                auto = true;
                out.push(Track::AutoRepeat {
                    fit: n == 1,
                    tracks: inner_tracks,
                });
            } else {
                out.push(Track::Repeat(count as u32, inner_tracks));
            }
            size = true;
        } else if let Some(t) = p.attempt(track_size) {
            out.push(Track::Size(t));
            size = true;
        } else {
            break;
        }
    }
    size.then_some(out)
}

fn subgrid_names(p: &mut Parser) -> Option<Vec<Track>> {
    let mut out = vec![];
    loop {
        if let Some(n) = p.attempt(line_names) {
            out.push(Track::Names(n));
        } else if let Some(mut inner) = p.function("repeat") {
            let auto = inner.ident("auto-fill");
            let count = if auto { 1 } else { inner.integer(1)? };
            inner.comma().then_some(())?;
            let names = inner
                .many(line_names)?
                .into_iter()
                .map(Track::Names)
                .collect();
            inner.at_end().then_some(())?;
            out.push(if auto {
                Track::AutoRepeat {
                    fit: false,
                    tracks: names,
                }
            } else {
                Track::Repeat(count as u32, names)
            });
        } else {
            return Some(out);
        }
    }
}

pub(crate) fn grid_template(p: &mut Parser) -> Option<GridTemplate> {
    if p.ident("none") {
        return Some(GridTemplate::None);
    }
    if p.ident("subgrid") {
        return Some(GridTemplate::Subgrid(subgrid_names(p)?.into()));
    }
    Some(GridTemplate::Tracks(tracks(p, false)?.into()))
}

/// Without `Repeat`, and with the names that end up at the same line together.
fn unroll(tracks: &[Track], cx: &Context, subgrid: bool) -> Vec<Track> {
    fn add(out: &mut Vec<Track>, t: Track, subgrid: bool) {
        if let (false, Track::Names(n), Some(Track::Names(last))) = (subgrid, &t, out.last_mut()) {
            last.extend(n.iter().cloned());
        } else {
            out.push(t);
        }
    }
    let one = |t: &Track| match t {
        Track::Size(s) => Track::Size(s.compute(cx)),
        t => t.clone(),
    };
    let mut out = vec![];
    for t in tracks {
        match t {
            Track::Repeat(n, inner) => {
                for _ in 0..*n {
                    if out.len() + inner.len() > MAX_TRACKS {
                        break;
                    }
                    inner.iter().for_each(|t| add(&mut out, one(t), subgrid));
                }
            }
            Track::AutoRepeat { fit, tracks } => out.push(Track::AutoRepeat {
                fit: *fit,
                tracks: tracks.iter().map(one).collect(),
            }),
            t => add(&mut out, one(t), subgrid),
        }
    }
    out
}

impl Css for Track {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Names(n) => {
                w.text("[");
                w.list(n, " ", |w, n| w.ident(n));
                w.text("]");
            }
            Self::Size(s) => s.write(w),
            Self::AutoRepeat { fit, tracks } => {
                w.text(if *fit {
                    "repeat(auto-fit, "
                } else {
                    "repeat(auto-fill, "
                });
                w.list(tracks, " ", |w, t| t.write(w));
                w.text(")");
            }
            Self::Repeat(n, tracks) => {
                w.text(&format!("repeat({n}, "));
                w.list(tracks, " ", |w, t| t.write(w));
                w.text(")");
            }
        }
    }
}
impl Css for GridTemplate {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::None => Self::None,
            Self::Tracks(t) => Self::Tracks(unroll(t, cx, false).into()),
            Self::Subgrid(t) => Self::Subgrid(unroll(t, cx, true).into()),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::Tracks(t) => w.list(t, " ", |w, t| t.write(w)),
            Self::Subgrid(t) => {
                w.text("subgrid");
                for t in t.iter() {
                    w.text(" ");
                    t.write(w);
                }
            }
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let (Self::Tracks(a), Self::Tracks(b)) = (self, to) else {
            return None;
        };
        if a.len() != b.len() {
            return None;
        }
        let halfway = a.iter().zip(b.iter()).map(|(a, b)| match (a, b) {
            (Track::Size(a), Track::Size(b)) => a.lerp(b, t).map(Track::Size),
            (Track::Names(_), Track::Names(_)) => Some(if t < 0.5 { a.clone() } else { b.clone() }),
            _ => None,
        });
        halfway
            .collect::<Option<Vec<_>>>()
            .map(|v| Self::Tracks(v.into()))
    }
}

pub(crate) type SharedAreas = Arc<GridAreas>;

/// From the rows as they are written.
pub(crate) fn areas_from(rows: &[&str]) -> Option<SharedAreas> {
    let mut out = GridAreas::default();
    for (y, row) in rows.iter().enumerate() {
        let mut width = 0;
        let mut rest = row.trim_start_matches([' ', '\n', '\t']);
        while let Some(c) = rest.chars().next() {
            let end = if c == '.' {
                rest.find(|c| c != '.')
            } else {
                rest.find(|c: char| !(c.is_alphanumeric() || !c.is_ascii() || c == '-' || c == '_'))
            }
            .unwrap_or(rest.len());
            if end == 0 {
                return None;
            }
            out.cells.push((c != '.').then(|| rest[..end].into()));
            width += 1;
            rest = rest[end..].trim_start_matches([' ', '\n', '\t']);
        }
        if width == 0 || (y > 0 && width != out.columns) {
            return None;
        }
        out.columns = width;
    }
    if out.cells.len() > MAX_TRACKS {
        return None;
    }
    // Each name has to be a rectangle.
    let mut found: std::collections::HashMap<Atom, (usize, u32)> = Default::default();
    for (n, cell) in out.cells.iter().enumerate() {
        let Some(name) = cell else { continue };
        let (x, y) = (n as u32 % out.columns, n as u32 / out.columns);
        let next = found.len();
        let (at, count) = found.entry(name.clone()).or_insert((next, 0));
        *count += 1;
        if *at == next {
            out.areas.push(GridArea {
                name: name.clone(),
                rows: (y, y + 1),
                columns: (x, x + 1),
            });
        }
        let a = &mut out.areas[*at];
        a.rows.1 = y + 1;
        a.columns = (a.columns.0.min(x), a.columns.1.max(x + 1));
    }
    for a in &out.areas {
        let size = (a.rows.1 - a.rows.0) * (a.columns.1 - a.columns.0);
        if found.get(&a.name).is_none_or(|f| f.1 != size) {
            return None;
        }
    }
    Some(Arc::new(out))
}
pub(crate) fn grid_areas(p: &mut Parser) -> Option<OrNone<SharedAreas>> {
    OrNone::read(p, |p| areas_from(&p.many(Parser::string)?))
}
impl Css for SharedAreas {
    fn write(&self, w: &mut Writer) {
        let rows: Vec<_> = self.cells.chunks(self.columns.max(1) as usize).collect();
        w.list(&rows, " ", |w, row| {
            let names: Vec<&str> = row.iter().map(|c| c.as_deref().unwrap_or(".")).collect();
            w.string(&names.join(" "));
        });
    }
}

pub(crate) fn auto_flow(p: &mut Parser) -> Option<GridAutoFlow> {
    let mut out = GridAutoFlow::default();
    p.any_order(2, |p, n| match n {
        0 => p
            .one_of(&["row", "column"])
            .map(|n| out.column = n == 1)
            .is_some(),
        _ => {
            out.dense = p.ident("dense");
            out.dense
        }
    })
    .then_some(out)
}
impl Css for GridAutoFlow {
    fn write(&self, w: &mut Writer) {
        w.text(match (self.column, self.dense) {
            (false, false) => "row",
            (false, true) => "dense",
            (true, false) => "column",
            (true, true) => "column dense",
        });
    }
}

pub(crate) fn grid_line(p: &mut Parser) -> Option<GridLine> {
    if p.ident("auto") {
        return Some(GridLine::Auto);
    }
    let (mut span, mut number, mut name) = (false, None, None);
    let mut order = vec![];
    p.any_order(3, |p, n| {
        let read = match n {
            0 => {
                span = p.ident("span");
                span
            }
            1 => p.integer(i32::MIN).map(|v| number = Some(v)).is_some(),
            _ => p
                .custom_ident(&["span", "auto"])
                .map(|v| name = Some(v))
                .is_some(),
        };
        if read {
            order.push(n);
        }
        read
    })
    .then_some(())?;
    // `span` cannot go in the middle.
    if number == Some(0) || (order.len() == 3 && order[1] == 0) {
        return None;
    }
    let limit = MAX_TRACKS as i32;
    if span {
        if number.is_none() && name.is_none() || number.is_some_and(|n| n < 1) {
            return None;
        }
        return Some(GridLine::Span(number.unwrap_or(1).min(limit) as u32, name));
    }
    match (number, name) {
        (Some(n), name) => Some(GridLine::Line(n.clamp(-limit, limit), name)),
        (None, Some(name)) => Some(GridLine::Name(name)),
        (None, None) => None,
    }
}
impl Css for GridLine {
    fn write(&self, w: &mut Writer) {
        let mut with = |head: String, name: &Option<Atom>| {
            w.text(&head);
            if let Some(n) = name {
                w.text(" ");
                w.ident(n);
            }
        };
        match self {
            Self::Auto => w.text("auto"),
            Self::Line(n, name) => with(n.to_string(), name),
            Self::Name(n) => w.ident(n),
            Self::Span(1, name @ Some(_)) => with("span".into(), name),
            Self::Span(n, name) => with(format!("span {n}"), name),
        }
    }
}

// ---------------------------------------------------------------------------------------------- backgrounds

/// `repeat-x` and company.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct RepeatPair(pub (Repeat, Repeat));
pub(crate) fn repeat_pair(p: &mut Parser) -> Option<RepeatPair> {
    if let Some(n) = p.one_of(&["repeat-x", "repeat-y"]) {
        let pair = [
            (Repeat::Repeat, Repeat::NoRepeat),
            (Repeat::NoRepeat, Repeat::Repeat),
        ][n];
        return Some(RepeatPair(pair));
    }
    let one = |p: &mut Parser| {
        p.keyword(Repeat::from_keyword)
            .filter(|r| *r != Repeat::Stretch)
    };
    let a = one(p)?;
    Some(RepeatPair((a, p.attempt(one).unwrap_or(a))))
}
impl Css for RepeatPair {
    fn write(&self, w: &mut Writer) {
        match self.0 {
            (Repeat::Repeat, Repeat::NoRepeat) => w.text("repeat-x"),
            (Repeat::NoRepeat, Repeat::Repeat) => w.text("repeat-y"),
            pair => pair.write(w),
        }
    }
}
impl Field<Vec<(Repeat, Repeat)>> for Vec<RepeatPair> {
    fn set(&self, _: &Context, slot: &mut Vec<(Repeat, Repeat)>) {
        *slot = self.iter().map(|r| r.0).collect();
    }
    fn get(slot: &Vec<(Repeat, Repeat)>) -> Self {
        slot.iter().map(|r| RepeatPair(*r)).collect()
    }
}

pub(crate) fn background_size(p: &mut Parser) -> Option<BackgroundSize> {
    match p.one_of(&["cover", "contain"]) {
        Some(0) => return Some(BackgroundSize::Cover),
        Some(_) => return Some(BackgroundSize::Contain),
        None => {}
    }
    let a = positive_or_auto(p)?;
    Some(BackgroundSize::Size(
        a,
        positive_or_auto(p).unwrap_or_default(),
    ))
}
impl Css for BackgroundSize {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Size(a, b) => Self::Size(a.compute(cx), b.compute(cx)),
            s => s.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Cover => w.text("cover"),
            Self::Contain => w.text("contain"),
            Self::Size(LengthOrAuto::Auto, LengthOrAuto::Auto) => w.text("auto"),
            Self::Size(a, b) => {
                a.write(w);
                w.text(" ");
                b.write(w);
            }
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Size(a, b), Self::Size(c, d)) => {
                let half = |a: &LengthOrAuto, b: &LengthOrAuto| {
                    if a == b {
                        Some(a.clone())
                    } else {
                        a.lerp(b, t)
                    }
                };
                Some(Self::Size(half(a, c)?, half(b, d)?))
            }
            _ => None,
        }
    }
}

/// `background-position-x`, or `-y`.
pub(crate) fn position_axis(p: &mut Parser, names: [&str; 2]) -> Option<Length> {
    let edge = match p.one_of(&[names[0], names[1], "center"]) {
        Some(0) if names[0] == "left" => Edge::Left,
        Some(0) => Edge::Top,
        Some(1) if names[1] == "right" => Edge::Right,
        Some(1) => Edge::Bottom,
        Some(_) => return Some(Length(Repr::Edge(Edge::Center, None))),
        None => return p.length(LENGTH_PERCENT),
    };
    let away = p.length(LENGTH_PERCENT).map(Arc::new);
    Some(Length(Repr::Edge(edge, away)))
}

pub(crate) fn area(p: &mut Parser, clip: bool) -> Option<BackgroundBox> {
    use BackgroundBox::*;
    let b = p.keyword(BackgroundBox::from_keyword)?;
    match b {
        BorderBox | PaddingBox | ContentBox => Some(b),
        Text | BorderArea if clip => Some(b),
        _ => None,
    }
}
pub(crate) fn mask_area(p: &mut Parser, clip: bool) -> Option<BackgroundBox> {
    use BackgroundBox::*;
    let b = p.keyword(BackgroundBox::from_keyword)?;
    match b {
        BorderArea | MarginBox => None,
        NoClip | Text if !clip => None,
        _ => Some(b),
    }
}

impl Css for NumberOrLength {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            n => n.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Number(n) => w.number(*n),
            Self::Length(l) => l.write(w),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Number(a), Self::Number(b)) => Self::Number(between(*a, *b, t).max(0.0)),
            (Self::Length(a), Self::Length(b)) => Self::Length(a.lerp(b, t)?.at_least_zero()),
            _ => return None,
        })
    }
}
impl Css for Option<NumberOrLength> {
    fn compute(&self, cx: &Context) -> Self {
        self.as_ref().map(|v| v.compute(cx))
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Some(v) => v.write(w),
            None => w.text("auto"),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Some(self.as_ref()?.lerp(to.as_ref()?, t)?))
    }
}

/// `border-image-slice` and its `fill`.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Slice(pub Sides<NumberOrLength>, pub bool);
pub(crate) fn slice(p: &mut Parser) -> Option<Box<Slice>> {
    let before = p.ident("fill");
    let sides = p.sides(|p| {
        p.number(0.0).map(NumberOrLength::Number).or_else(|| {
            p.percentage(0.0, f32::MAX)
                .map(|v| NumberOrLength::Length(Length::percent(v)))
        })
    })?;
    let fill = before || p.ident("fill");
    Some(Box::new(Slice(sides, fill)))
}
impl Css for Slice {
    fn write(&self, w: &mut Writer) {
        self.0.write(w);
        if self.1 {
            w.text(" fill");
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        (self.1 == to.1).then(|| Some(Self(self.0.lerp(&to.0, t)?, self.1)))?
    }
}
impl Field<BorderImage> for Box<Slice> {
    fn set(&self, cx: &Context, slot: &mut BorderImage) {
        (slot.slice, slot.fill) = (self.0.compute(cx), self.1);
    }
    fn get(slot: &BorderImage) -> Self {
        Self::new(Slice(slot.slice.clone(), slot.fill))
    }
}
pub(crate) fn border_image_width(p: &mut Parser) -> Option<Box<Sides<Option<NumberOrLength>>>> {
    p.sides(|p| {
        if p.ident("auto") {
            return Some(None);
        }
        let n = p.number(0.0).map(NumberOrLength::Number);
        n.or_else(|| p.length(POSITIVE_PERCENT).map(NumberOrLength::Length))
            .map(Some)
    })
    .map(Box::new)
}
pub(crate) fn border_image_outset(p: &mut Parser) -> Option<Box<Sides<NumberOrLength>>> {
    p.sides(|p| {
        let n = p.number(0.0).map(NumberOrLength::Number);
        n.or_else(|| p.length(POSITIVE).map(NumberOrLength::Length))
    })
    .map(Box::new)
}
pub(crate) fn border_image_repeat(p: &mut Parser) -> Option<(Repeat, Repeat)> {
    let one = |p: &mut Parser| {
        p.keyword(Repeat::from_keyword)
            .filter(|r| *r != Repeat::NoRepeat)
    };
    let a = one(p)?;
    Some((a, p.attempt(one).unwrap_or(a)))
}

pub(crate) fn radius(p: &mut Parser) -> Option<(Length, Length)> {
    let a = p.length(POSITIVE_PERCENT)?;
    let b = p.length(POSITIVE_PERCENT).unwrap_or_else(|| a.clone());
    Some((a, b))
}

// ---------------------------------------------------------------------------------------------- transformations

/// `transform`, whose lists are halfway function by function, or with matrices if they do not match.
/// With the names they were written with, if they are not what was computed.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Transforms(pub Vec<TransformOp>, pub Vec<&'static str>);
impl Css for Transforms {
    fn compute(&self, cx: &Context) -> Self {
        Self(
            self.0.iter().map(|t| t.compute(cx)).collect(),
            self.1.clone(),
        )
    }
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        for (n, t) in self.0.iter().enumerate() {
            if n > 0 {
                w.text(" ");
            }
            t.write_as(self.1.get(n).copied().unwrap_or_default(), w);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let neutral = |op: &TransformOp| {
            Some(match op {
                TransformOp::Translate(..) => {
                    TransformOp::Translate(Length::ZERO, Length::ZERO, Length::ZERO)
                }
                TransformOp::Scale(..) => TransformOp::Scale(1.0, 1.0, 1.0),
                TransformOp::Rotate(axis, _) => TransformOp::Rotate(*axis, 0.0),
                TransformOp::Skew(..) => TransformOp::Skew(0.0, 0.0),
                _ => return None,
            })
        };
        let mut out = vec![];
        for n in 0..self.0.len().max(to.0.len()) {
            let halfway = match (self.0.get(n), to.0.get(n)) {
                (Some(a), Some(b)) => a.lerp(b, t),
                (Some(a), None) => neutral(a).and_then(|b| a.lerp(&b, t)),
                (None, Some(b)) => neutral(b).and_then(|a| a.lerp(b, t)),
                (None, None) => None,
            };
            match halfway {
                Some(op) => out.push(op),
                None => {
                    // The percentages cannot be known here: they count as 0.
                    let whole = |v: &[TransformOp]| {
                        v.iter().fold(crate::images::IDENTITY, |m, op| {
                            multiply(&m, &op.matrix(0.0, 0.0))
                        })
                    };
                    let (a, b) = (
                        whole(self.0.get(n..).unwrap_or(&[])),
                        whole(to.0.get(n..).unwrap_or(&[])),
                    );
                    out.push(crate::animate::lerp_matrix(&a, &b, t)?);
                    break;
                }
            }
        }
        Some(Self(out, vec![]))
    }
}
impl Field<Vec<TransformOp>> for Transforms {
    fn set(&self, cx: &Context, slot: &mut Vec<TransformOp>) {
        *slot = self.0.iter().map(|t| t.compute(cx)).collect();
    }
    fn get(slot: &Vec<TransformOp>) -> Self {
        Self(slot.clone(), vec![])
    }
}

type Three = (Length, Length, Length);
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Translate(pub Option<Three>);
pub(crate) fn translate(p: &mut Parser) -> Option<Translate> {
    if p.ident("none") {
        return Some(Translate(None));
    }
    let x = p.length(LENGTH_PERCENT)?;
    let y = p.length(LENGTH_PERCENT).unwrap_or(Length::ZERO);
    let z = p.length(LENGTH).unwrap_or(Length::ZERO);
    Some(Translate(Some((x, y, z))))
}
impl Css for Translate {
    fn write(&self, w: &mut Writer) {
        let Some((x, y, z)) = &self.0 else {
            return w.text("none");
        };
        x.write(w);
        if *y != Length::ZERO || !z.is_zero() {
            w.text(" ");
            y.write(w);
        }
        if !z.is_zero() {
            w.text(" ");
            z.write(w);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let still = (Length::ZERO, Length::ZERO, Length::ZERO);
        let (a, b) = (
            self.0.as_ref().unwrap_or(&still),
            to.0.as_ref().unwrap_or(&still),
        );
        Some(Self(Some((
            a.0.lerp(&b.0, t)?,
            a.1.lerp(&b.1, t)?,
            a.2.lerp(&b.2, t)?,
        ))))
    }
}
impl Field<Option<Three>> for Box<Translate> {
    fn set(&self, cx: &Context, slot: &mut Option<Three>) {
        *slot = (**self)
            .0
            .as_ref()
            .map(|t| (t.0.compute(cx), t.1.compute(cx), t.2.compute(cx)));
    }
    fn get(slot: &Option<Three>) -> Self {
        Self::new(Translate(slot.clone()))
    }
}

type AxisAngle = ([f32; 3], f32);
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Rotate(pub Option<AxisAngle>);
pub(crate) fn rotate(p: &mut Parser) -> Option<Rotate> {
    if p.ident("none") {
        return Some(Rotate(None));
    }
    let (mut axis, mut angle) = ([0.0, 0.0, 1.0], None);
    p.any_order(2, |p, n| match n {
        0 => p.angle(false).map(|a| angle = Some(a)).is_some(),
        _ => {
            if let Some(n) = p.one_of(&["x", "y", "z"]) {
                axis = [0.0; 3];
                axis[n] = 1.0;
                return true;
            }
            p.attempt(|p| {
                Some([
                    p.number(f32::MIN)?,
                    p.number(f32::MIN)?,
                    p.number(f32::MIN)?,
                ])
            })
            .map(|a| axis = a)
            .is_some()
        }
    });
    Some(Rotate(Some((axis, angle?))))
}
impl Css for Rotate {
    fn write(&self, w: &mut Writer) {
        let Some((axis, a)) = &self.0 else {
            return w.text("none");
        };
        // Around the axis that goes the other way, it is the other way around.
        let turn = |w: &mut Writer, axis: f32| {
            w.number(a * axis.signum());
            w.text("deg");
        };
        match axis {
            [0.0, 0.0, z] if *z != 0.0 => return turn(w, *z),
            [x, 0.0, 0.0] if *x != 0.0 => {
                w.text("x ");
                return turn(w, *x);
            }
            [0.0, y, 0.0] if *y != 0.0 => {
                w.text("y ");
                return turn(w, *y);
            }
            axis => {
                for v in axis {
                    w.number(*v);
                    w.text(" ");
                }
            }
        }
        turn(w, 1.0);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let (a, b) = match (self.0, to.0) {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, (a.0, 0.0)),
            (None, Some(b)) => ((b.0, 0.0), b),
            (None, None) => return Some(Self(None)),
        };
        (a.0 == b.0).then(|| Self(Some((a.0, between(a.1, b.1, t)))))
    }
}
impl Field<Option<AxisAngle>> for Rotate {
    fn set(&self, _: &Context, slot: &mut Option<AxisAngle>) {
        *slot = self.0;
    }
    fn get(slot: &Option<AxisAngle>) -> Self {
        Self(*slot)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Scale(pub Option<[f32; 3]>);
pub(crate) fn scale(p: &mut Parser) -> Option<Scale> {
    if p.ident("none") {
        return Some(Scale(None));
    }
    let x = p.number_or_percentage(f32::MIN)?;
    let y = p.number_or_percentage(f32::MIN).unwrap_or(x);
    let z = p.number_or_percentage(f32::MIN).unwrap_or(1.0);
    Some(Scale(Some([x, y, z])))
}
impl Css for Scale {
    fn write(&self, w: &mut Writer) {
        let Some([x, y, z]) = &self.0 else {
            return w.text("none");
        };
        w.number(*x);
        if x != y || *z != 1.0 {
            w.text(" ");
            w.number(*y);
        }
        if *z != 1.0 {
            w.text(" ");
            w.number(*z);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let (a, b) = (self.0.unwrap_or([1.0; 3]), to.0.unwrap_or([1.0; 3]));
        Some(Self(Some(std::array::from_fn(|n| between(a[n], b[n], t)))))
    }
}
impl Field<Option<[f32; 3]>> for Scale {
    fn set(&self, _: &Context, slot: &mut Option<[f32; 3]>) {
        *slot = self.0;
    }
    fn get(slot: &Option<[f32; 3]>) -> Self {
        Self(*slot)
    }
}

pub(crate) fn transform_origin(p: &mut Parser) -> Option<Box<Three>> {
    let two = p.position_of(2, false)?;
    let z = p.length(LENGTH).unwrap_or(Length::ZERO);
    Some(Box::new((two.x, two.y, z)))
}
impl Css for Three {
    fn compute(&self, cx: &Context) -> Self {
        (self.0.compute(cx), self.1.compute(cx), self.2.compute(cx))
    }
    fn write(&self, w: &mut Writer) {
        self.0.write(w);
        w.text(" ");
        self.1.write(w);
        if !self.2.is_zero() {
            w.text(" ");
            self.2.write(w);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some((
            self.0.lerp(&to.0, t)?,
            self.1.lerp(&to.1, t)?,
            self.2.lerp(&to.2, t)?,
        ))
    }
}

// ---------------------------------------------------------------------------------------------- generated content

pub(crate) fn content(p: &mut Parser) -> Option<Content> {
    match p.one_of(&["normal", "none"]) {
        Some(0) => return Some(Content::Normal),
        Some(_) => return Some(Content::None),
        None => {}
    }
    let items = p.many(|p| content_item(p, true))?;
    let alternative = if p.delim('/') {
        Some(p.many(|p| content_item(p, false))?.into())
    } else {
        None
    };
    Some(Content::Items(items.into(), alternative))
}
fn content_item(p: &mut Parser, images: bool) -> Option<ContentItem> {
    use ContentItem::*;
    if let Some(s) = p.string() {
        return Some(Text(s.into()));
    }
    if images {
        if let Some(n) = p.one_of(&[
            "open-quote",
            "close-quote",
            "no-open-quote",
            "no-close-quote",
        ]) {
            return Some([OpenQuote, CloseQuote, NoOpenQuote, NoCloseQuote][n].clone());
        }
        if let Some(i) = p.image() {
            return Some(Image(i));
        }
    }
    let (name, mut inner) = p.any_function()?;
    let p = &mut inner;
    let style = |p: &mut Parser| {
        if !p.comma() {
            return Some(ListStyleType::Name("decimal".into()));
        }
        if p.ident("none") {
            Some(ListStyleType::None)
        } else {
            counter_style(p)
        }
    };
    let item = match &*name.to_ascii_lowercase() {
        "attr" => {
            let name = p.any_ident()?;
            p.ident("string");
            let fallback = if p.comma() {
                Some(p.string()?.into())
            } else {
                None
            };
            Attribute(name.into(), fallback)
        }
        "counter" => {
            let name = p.custom_ident(&["none"])?;
            Counter(name, style(p)?)
        }
        "counters" => {
            let name = p.custom_ident(&["none"])?;
            p.comma().then_some(())?;
            let between = p.string()?.into();
            Counters(name, between, style(p)?)
        }
        _ => return None,
    };
    p.at_end().then_some(item)
}
impl Css for ContentItem {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Image(i) => Self::Image(i.compute(cx)),
            i => i.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        let style = |w: &mut Writer, s: &ListStyleType| {
            if *s != ListStyleType::Name("decimal".into()) {
                w.text(", ");
                s.write(w);
            }
            w.text(")");
        };
        match self {
            Self::Text(s) => w.string(s),
            Self::Image(i) => i.write(w),
            Self::Attribute(n, fallback) => {
                w.text("attr(");
                w.ident(n);
                if let Some(f) = fallback {
                    w.text(", ");
                    w.string(f);
                }
                w.text(")");
            }
            Self::Counter(n, s) => {
                w.text("counter(");
                w.ident(n);
                style(w, s);
            }
            Self::Counters(n, b, s) => {
                w.text("counters(");
                w.ident(n);
                w.text(", ");
                w.string(b);
                style(w, s);
            }
            Self::OpenQuote => w.text("open-quote"),
            Self::CloseQuote => w.text("close-quote"),
            Self::NoOpenQuote => w.text("no-open-quote"),
            Self::NoCloseQuote => w.text("no-close-quote"),
        }
    }
}
impl Css for Content {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Items(items, alternative) => Self::Items(
                items.iter().map(|i| i.compute(cx)).collect(),
                alternative.clone(),
            ),
            c => c.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Normal => w.text("normal"),
            Self::None => w.text("none"),
            Self::Items(items, alternative) => {
                w.list(items, " ", |w, i| i.write(w));
                if let Some(a) = alternative {
                    w.text(" / ");
                    w.list(a, " ", |w, i| i.write(w));
                }
            }
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct CounterSteps(pub Vec<(Atom, i32)>);
pub(crate) fn counter_steps(p: &mut Parser, default: i32) -> Option<CounterSteps> {
    if p.ident("none") {
        return Some(CounterSteps(vec![]));
    }
    p.many(|p| {
        let name = p.custom_ident(&["none"])?;
        Some((name, p.integer(i32::MIN).unwrap_or(default)))
    })
    .map(CounterSteps)
}
impl Css for CounterSteps {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        w.list(&self.0, " ", |w, (n, v)| {
            w.ident(n);
            w.text(&format!(" {v}"));
        });
    }
}
impl Field<Vec<(Atom, i32)>> for CounterSteps {
    fn set(&self, _: &Context, slot: &mut Vec<(Atom, i32)>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Vec<(Atom, i32)>) -> Self {
        Self(slot.clone())
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct CounterResets(pub Vec<CounterReset>);
pub(crate) fn counter_reset(p: &mut Parser) -> Option<CounterResets> {
    if p.ident("none") {
        return Some(CounterResets(vec![]));
    }
    p.many(|p| {
        if let Some(mut inner) = p.function("reversed") {
            let name = inner.custom_ident(&["none"])?;
            inner.at_end().then_some(())?;
            return Some(CounterReset {
                name,
                value: p.integer(i32::MIN),
                reversed: true,
            });
        }
        let name = p.custom_ident(&["none"])?;
        let value = Some(p.integer(i32::MIN).unwrap_or(0));
        Some(CounterReset {
            name,
            value,
            reversed: false,
        })
    })
    .map(CounterResets)
}
impl Css for CounterResets {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        w.list(&self.0, " ", |w, c| {
            if c.reversed {
                w.text("reversed(");
            }
            w.ident(&c.name);
            if c.reversed {
                w.text(")");
            }
            if let Some(v) = c.value {
                w.text(&format!(" {v}"));
            }
        });
    }
}
impl Field<Vec<CounterReset>> for CounterResets {
    fn set(&self, _: &Context, slot: &mut Vec<CounterReset>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Vec<CounterReset>) -> Self {
        Self(slot.clone())
    }
}

pub(crate) fn decoration_thickness(p: &mut Parser) -> Option<DecorationThickness> {
    match p.one_of(&["auto", "from-font"]) {
        Some(0) => Some(DecorationThickness::Auto),
        Some(_) => Some(DecorationThickness::FromFont),
        None => p.length(LENGTH_PERCENT).map(DecorationThickness::Length),
    }
}
impl Css for DecorationThickness {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            d => d.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Auto => w.text("auto"),
            Self::FromFont => w.text("from-font"),
            Self::Length(l) => l.write(w),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Length(a), Self::Length(b)) => Some(Self::Length(a.lerp(b, t)?)),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------- motion

/// Where `None` is `none` in each element.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct AnimationNames(pub Vec<Option<Atom>>);
pub(crate) fn animation_name(p: &mut Parser) -> Option<Option<Atom>> {
    if p.ident("none") {
        return Some(None);
    }
    p.string()
        .map(Atom::from)
        .or_else(|| p.custom_ident(&["none"]))
        .map(Some)
}
pub(crate) fn animation_names(p: &mut Parser) -> Option<AnimationNames> {
    p.list(animation_name).map(AnimationNames)
}
impl Css for AnimationNames {
    fn write(&self, w: &mut Writer) {
        w.list(&self.0, ", ", |w, n| match n {
            // As an identifier, it would say something else.
            Some(n) if crate::declaration::is_reserved(n) => w.string(n),
            Some(n) => w.ident(n),
            None => w.text("none"),
        });
    }
}
impl Field<Vec<Option<Atom>>> for AnimationNames {
    fn set(&self, _: &Context, slot: &mut Vec<Option<Atom>>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Vec<Option<Atom>>) -> Self {
        Self(slot.clone())
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Durations(pub Vec<Option<f32>>);
pub(crate) fn durations(p: &mut Parser) -> Option<Durations> {
    p.list(|p| {
        if p.ident("auto") {
            Some(None)
        } else {
            p.time(0.0).map(Some)
        }
    })
    .map(Durations)
}
impl Css for Durations {
    fn write(&self, w: &mut Writer) {
        w.list(&self.0, ", ", |w, d| {
            w.number(d.unwrap_or(0.0));
            w.text("s");
        });
    }
}
impl Field<Vec<Option<f32>>> for Durations {
    fn set(&self, _: &Context, slot: &mut Vec<Option<f32>>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Vec<Option<f32>>) -> Self {
        Self(slot.clone())
    }
}
pub(crate) fn iterations(p: &mut Parser) -> Option<Iterations> {
    if p.ident("infinite") {
        Some(Iterations(f32::INFINITY))
    } else {
        p.number(0.0).map(Iterations)
    }
}

pub(crate) fn transition_property(p: &mut Parser) -> Option<TransitionProperty> {
    match p.one_of(&["none", "all"]) {
        Some(0) => Some(TransitionProperty::None),
        Some(_) => Some(TransitionProperty::All),
        None => p.custom_ident(&["none"]).map(|n| {
            TransitionProperty::Name(if n.starts_with("--") {
                n
            } else {
                n.to_ascii_lowercase().into()
            })
        }),
    }
}
pub(crate) fn transition_properties(p: &mut Parser) -> Option<Vec<TransitionProperty>> {
    let v = p.list(transition_property)?;
    // `none` only alone.
    (v.len() == 1 || !v.contains(&TransitionProperty::None)).then_some(v)
}
impl Css for TransitionProperty {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::All => w.text("all"),
            Self::Name(n) => w.ident(n),
        }
    }
}

// ---------------------------------------------------------------------------------------------- drawings

pub(crate) fn paint(p: &mut Parser) -> Option<Paint> {
    if let Some(n) = p.one_of(&["none", "context-fill", "context-stroke"]) {
        return Some([Paint::None, Paint::ContextFill, Paint::ContextStroke][n].clone());
    }
    if let Some(u) = p.url() {
        if p.ident("none") {
            return Some(Paint::Url(u, None));
        }
        return Some(Paint::Url(u, p.color()));
    }
    p.color().map(Paint::Color)
}
impl Css for Paint {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Color(c) => Self::Color(c.compute(cx)),
            Self::Url(u, c) => Self::Url(u.clone(), c.as_ref().map(|c| c.compute(cx))),
            p => p.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::Color(c) => c.write(w),
            Self::Url(u, c) => {
                u.write(w);
                if let Some(c) = c {
                    w.text(" ");
                    c.write(w);
                }
            }
            Self::ContextFill => w.text("context-fill"),
            Self::ContextStroke => w.text("context-stroke"),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Color(a), Self::Color(b)) => Some(Self::Color(a.lerp(b, t)?)),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PaintOrder(pub [PaintStep; 3]);
pub(crate) fn paint_order(p: &mut Parser) -> Option<PaintOrder> {
    let all = [PaintStep::Fill, PaintStep::Stroke, PaintStep::Markers];
    if p.ident("normal") {
        return Some(PaintOrder(all));
    }
    let mut steps = p.many(|p| p.keyword(PaintStep::from_keyword))?;
    if (1..steps.len()).any(|n| steps[..n].contains(&steps[n])) {
        return None;
    }
    steps.extend(
        all.into_iter()
            .filter(|s| !steps.contains(s))
            .collect::<Vec<_>>(),
    );
    steps.try_into().ok().map(PaintOrder)
}
impl Css for PaintOrder {
    fn write(&self, w: &mut Writer) {
        use PaintStep::*;
        // Only what cannot be guessed.
        let count = match self.0 {
            [Fill, Stroke, Markers] => return w.text("normal"),
            [Fill, Markers, Stroke] | [Stroke, Markers, Fill] | [Markers, Stroke, Fill] => 2,
            _ => 1,
        };
        w.list(&self.0[..count], " ", |w, s| s.write(w));
    }
}
impl Field<[PaintStep; 3]> for PaintOrder {
    fn set(&self, _: &Context, slot: &mut [PaintStep; 3]) {
        *slot = self.0;
    }
    fn get(slot: &[PaintStep; 3]) -> Self {
        Self(*slot)
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Dashes(pub Vec<Length>);
pub(crate) fn dashes(p: &mut Parser) -> Option<Dashes> {
    if p.ident("none") {
        return Some(Dashes(vec![]));
    }
    let mut out = vec![];
    loop {
        out.push(svg_length(p, POSITIVE_PERCENT)?);
        if !p.comma() && p.at_end() {
            return Some(Dashes(out));
        }
    }
}
/// In the properties of drawings a number is a length, also in a sheet.
pub(crate) fn svg_length(p: &mut Parser, range: Range) -> Option<Length> {
    let before = std::mem::replace(&mut p.options.svg, true);
    let l = p.length(range);
    p.options.svg = before;
    l
}
impl Css for Dashes {
    fn write(&self, w: &mut Writer) {
        if self.0.is_empty() {
            w.text("none");
        }
        w.list(&self.0, ", ", |w, l| l.write(w));
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        self.0.lerp(&to.0, t).map(Self)
    }
}
impl Field<Vec<Length>> for Dashes {
    fn set(&self, cx: &Context, slot: &mut Vec<Length>) {
        *slot = self.0.compute(cx);
    }
    fn get(slot: &Vec<Length>) -> Self {
        Self(slot.clone())
    }
}
pub(crate) fn marker(p: &mut Parser) -> Option<OrNone<Url>> {
    OrNone::read(p, |p| p.url())
}

/// The `d` of a `<path>`.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PathData(pub Option<Atom>);
pub(crate) fn path_data(p: &mut Parser) -> Option<PathData> {
    if p.ident("none") {
        return Some(PathData(None));
    }
    let mut inner = p.function("path")?;
    let s = inner.string()?;
    inner.at_end().then(|| PathData(Some(s.into())))
}
impl Css for PathData {
    fn write(&self, w: &mut Writer) {
        match &self.0 {
            Some(d) => {
                w.text("path(");
                w.string(d);
                w.text(")");
            }
            None => w.text("none"),
        }
    }
}
impl Field<Option<Atom>> for PathData {
    fn set(&self, _: &Context, slot: &mut Option<Atom>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Option<Atom>) -> Self {
        Self(slot.clone())
    }
}
/// A text between quotes, or `auto`.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Hyphen(pub Option<Atom>);
impl Css for Hyphen {
    fn write(&self, w: &mut Writer) {
        match &self.0 {
            Some(s) => w.string(s),
            None => w.text("auto"),
        }
    }
}
impl Field<Option<Atom>> for Hyphen {
    fn set(&self, _: &Context, slot: &mut Option<Atom>) {
        slot.clone_from(&self.0);
    }
    fn get(slot: &Option<Atom>) -> Self {
        Self(slot.clone())
    }
}
pub(crate) fn hyphen(p: &mut Parser) -> Option<Hyphen> {
    if p.ident("auto") {
        Some(Hyphen(None))
    } else {
        p.string().map(|s| Hyphen(Some(s.into())))
    }
}

pub(crate) fn object_position(p: &mut Parser) -> Option<Box<Position2>> {
    p.position(false).map(Box::new)
}

/// `source-over` and the like, only with the name of before.
pub(crate) fn mask_composite(p: &mut Parser) -> Option<MaskComposite> {
    p.attempt(|p| {
        let old = matches!(p.peek()?, Token::Ident(i)
            if i.eq_ignore_ascii_case("xor") || i.get(..7).is_some_and(|i| i.eq_ignore_ascii_case("source-")));
        if old && !p.options.prefixed {
            return None;
        }
        p.keyword(MaskComposite::from_keyword)
    })
}

pub(crate) fn overflow_clip_margin(p: &mut Parser) -> Option<OverflowClipMargin> {
    use BackgroundBox::{BorderBox, ContentBox, PaddingBox};
    let mut out = OverflowClipMargin::default();
    p.any_order(2, |p, n| match n {
        0 => p.length(LENGTH).map(|l| out.away = l).is_some(),
        _ => p
            .attempt(|p| {
                p.keyword(BackgroundBox::from_keyword)
                    .filter(|b| matches!(b, BorderBox | PaddingBox | ContentBox))
            })
            .map(|b| out.area = b)
            .is_some(),
    })
    .then_some(out)
}
impl Css for OverflowClipMargin {
    fn compute(&self, cx: &Context) -> Self {
        Self {
            area: self.area,
            away: self.away.compute(cx),
        }
    }
    fn write(&self, w: &mut Writer) {
        let named = self.area != BackgroundBox::PaddingBox;
        if named {
            self.area.write(w);
        }
        if !named || self.away != Length::ZERO {
            if named {
                w.text(" ");
            }
            self.away.write(w);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        (self.area == to.area).then_some(())?;
        Some(Self {
            area: self.area,
            away: self.away.lerp(&to.away, t)?,
        })
    }
}
