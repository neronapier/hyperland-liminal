//! Custom properties (`--name`): how they are kept, registered and put in the place of `var()`.
use crate::context::Context;
use crate::css::{Css, LENGTH, LENGTH_PERCENT, Writer};
use crate::kinds::Transforms;
use crate::parser::{Options, Parser};
use crate::sheet::descriptors;
use crate::style::Atom;
use crate::tokens::tokenize;
use crate::values::Repr;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Shared with the parent while the element does not add any.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct CustomProperties {
    pub(crate) values: BTreeMap<Arc<str>, Arc<str>>,
}

impl CustomProperties {
    /// With its two dashes.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(|v| &**v)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values.iter().map(|(n, v)| (&**n, &**v))
    }
}

/// `@property`.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PropertyRule {
    pub name: Atom,
    /// `None` is `*`: anything.
    pub syntax: Option<Syntax>,
    pub inherits: bool,
    pub initial: Option<Atom>,
}

impl PropertyRule {
    pub fn read(prelude: Parser, block: Parser) -> Option<Self> {
        let name =
            prelude.whole(|p| p.any_ident().filter(|n| n.starts_with("--") && n.len() > 2))?;
        let all = descriptors(block);
        let find = |n: &str| all.iter().find(|d| d.0 == n).map(|d| d.1);
        let syntax = find("syntax")?.whole(|p| p.string())?;
        let inherits = find("inherits")?.whole(|p| p.one_of(&["false", "true"]))? == 1;
        Self::new(
            name,
            syntax,
            inherits,
            find("initial-value").map(|p| p.rest()),
        )
    }

    /// As `CSS.registerProperty()`.
    pub fn new(name: &str, syntax: &str, inherits: bool, initial: Option<&str>) -> Option<Self> {
        let syntax = Syntax::parse(syntax)?;
        if syntax.is_some() {
            // Without anything that depends on where it is.
            let initial = initial?;
            syntax.as_ref()?.check(initial, None)?;
        }
        Some(Self {
            name: name.into(),
            syntax,
            inherits,
            initial: initial.map(Atom::from),
        })
    }
}

/// What `syntax` accepts: alternatives, each one alone or repeated.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Syntax(Vec<(Component, Repeat)>);

#[derive(Clone, PartialEq, Debug)]
enum Component {
    Length,
    Number,
    Percentage,
    LengthPercentage,
    Color,
    Image,
    Url,
    Integer,
    Angle,
    Time,
    Resolution,
    TransformFunction,
    TransformList,
    CustomIdent,
    Text,
    Word(Box<str>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Repeat {
    One,
    Spaces,
    Commas,
}

impl Syntax {
    /// `None` if it is not valid; `Some(None)` is `*`.
    pub fn parse(text: &str) -> Option<Option<Self>> {
        let text = text.trim();
        if text == "*" {
            return Some(None);
        }
        let parts = text.split('|').map(|part| {
            let part = part.trim();
            let (name, repeat) = if let Some(p) = part.strip_suffix('+') {
                (p, Repeat::Spaces)
            } else if let Some(p) = part.strip_suffix('#') {
                (p, Repeat::Commas)
            } else {
                (part, Repeat::One)
            };
            let component = match name {
                "<length>" => Component::Length,
                "<number>" => Component::Number,
                "<percentage>" => Component::Percentage,
                "<length-percentage>" => Component::LengthPercentage,
                "<color>" => Component::Color,
                "<image>" => Component::Image,
                "<url>" => Component::Url,
                "<integer>" => Component::Integer,
                "<angle>" => Component::Angle,
                "<time>" => Component::Time,
                "<resolution>" => Component::Resolution,
                "<transform-function>" => Component::TransformFunction,
                "<transform-list>" if repeat == Repeat::One => Component::TransformList,
                "<custom-ident>" => Component::CustomIdent,
                "<string>" => Component::Text,
                word => {
                    let ok = word.bytes().all(crate::tokens::is_name)
                        && !word.starts_with(|c: char| c.is_ascii_digit())
                        && !word.is_empty()
                        && crate::declaration::Wide::from_name(word).is_none();
                    Component::Word(ok.then(|| word.into())?)
                }
            };
            Some((component, repeat))
        });
        parts.collect::<Option<Vec<_>>>().map(|v| Some(Self(v)))
    }

    /// The value as it is once computed, if it is valid. Without `cx`, nothing can depend on the element.
    pub fn check(&self, text: &str, cx: Option<&Context>) -> Option<String> {
        let tokens = tokenize(text);
        let options = Options {
            context: cx,
            ..Default::default()
        };
        let p = Parser::new(text, &tokens, options);
        self.0.iter().find_map(|(component, repeat)| {
            p.whole(|p| {
                let mut w = Writer::default();
                loop {
                    component.read(p, cx, &mut w)?;
                    match repeat {
                        Repeat::One => break,
                        Repeat::Spaces if p.at_end() => break,
                        Repeat::Spaces => w.text(" "),
                        Repeat::Commas if p.comma() => w.text(", "),
                        Repeat::Commas => break,
                    }
                }
                Some(w.out)
            })
        })
    }
}

impl Component {
    fn read(&self, p: &mut Parser, cx: Option<&Context>, w: &mut Writer) -> Option<()> {
        fn put<T: Css>(v: T, cx: Option<&Context>, w: &mut Writer) -> Option<()> {
            match cx {
                Some(cx) => v.compute(cx).write(w),
                None => v.write(w),
            }
            Some(())
        }
        let length = |p: &mut Parser, range| {
            let l = p.length(range)?;
            let fixed = !matches!(&l.0, Repr::Unit(..))
                && !matches!(&l.0, Repr::Calc(n, _) if n.has_units());
            (cx.is_some() || fixed).then_some(l)
        };
        let with = |v: Option<f32>, unit: &str, w: &mut Writer| {
            w.number(v?);
            w.text(unit);
            Some(())
        };
        match self {
            Self::Length => put(length(p, LENGTH)?, cx, w),
            Self::LengthPercentage => put(length(p, LENGTH_PERCENT)?, cx, w),
            Self::Number => with(p.number(f32::MIN), "", w),
            Self::Percentage => with(p.percentage(f32::MIN, f32::MAX).map(|v| v * 100.0), "%", w),
            Self::Color => put(p.color()?, cx, w),
            Self::Image => put(p.image()?, cx, w),
            Self::Url => put(p.url()?, cx, w),
            Self::Integer => put(p.integer(i32::MIN)?, cx, w),
            Self::Angle => with(p.angle(false), "deg", w),
            Self::Time => with(p.time(f32::MIN), "s", w),
            Self::Resolution => with(p.resolution(), "dppx", w),
            Self::TransformFunction => {
                let one = p.attempt(|p| {
                    p.skip_spaces();
                    let at = p.at;
                    p.any_function()?;
                    Some(Parser {
                        at,
                        end: p.at,
                        ..*p
                    })
                })?;
                put(Transforms(one.whole(crate::images::transform)?), cx, w)
            }
            Self::TransformList => put(Transforms(crate::images::transform(p)?), cx, w),
            Self::CustomIdent => put(p.custom_ident(&[])?, cx, w),
            Self::Text => {
                w.string(p.string()?);
                Some(())
            }
            Self::Word(word) => {
                let i = p.any_ident()?;
                (*i == **word).then(|| w.ident(i))
            }
        }
    }
}
