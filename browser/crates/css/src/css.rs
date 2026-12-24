//! What all values can do: be computed, be written and be halfway between two. And how the basic ones are read.
use crate::calc::{self, Kind, Node, Unit, write_number};
use crate::color::{Absolute, Color};
use crate::context::Context;
use crate::parser::Parser;
use crate::style::Atom;
use crate::tokens::{Token, write_ident, write_string};
use crate::values::{Edge, Length, Position2, Repr, Url};
use std::sync::Arc;

/// Where values are written.
#[derive(Default)]
pub(crate) struct Writer {
    pub out: String,
    /// If it is there, `currentcolor` is written as this.
    pub current: Option<Absolute>,
}

impl Writer {
    pub fn text(&mut self, s: &str) {
        self.out.push_str(s);
    }
    pub fn number(&mut self, v: f32) {
        write_number(f64::from(v), &mut self.out);
    }
    pub fn ident(&mut self, s: &str) {
        write_ident(s, &mut self.out);
    }
    pub fn string(&mut self, s: &str) {
        write_string(s, &mut self.out);
    }
    pub fn px(&mut self, v: f32) {
        self.number(v);
        self.text("px");
    }
    pub fn list<T>(&mut self, items: &[T], between: &str, mut f: impl FnMut(&mut Self, &T)) {
        for (n, i) in items.iter().enumerate() {
            if n > 0 {
                self.text(between);
            }
            f(self, i);
        }
    }
}

/// The same type serves for what is declared and for what is computed: `compute` leaves in it only what is absolute.
pub(crate) trait Css: Clone + PartialEq {
    fn compute(&self, _cx: &Context) -> Self {
        self.clone()
    }
    fn write(&self, w: &mut Writer);
    /// `None` if there is nothing in between: it jumps from one to the other.
    fn lerp(&self, _to: &Self, _t: f32) -> Option<Self> {
        None
    }
}

/// How a declared value is kept in a style. Most are kept as they are.
pub(crate) trait Field<T>: Css {
    fn set(&self, cx: &Context, slot: &mut T);
    fn get(slot: &T) -> Self;
}

impl<T: Css> Field<T> for T {
    fn set(&self, cx: &Context, slot: &mut T) {
        *slot = self.compute(cx);
    }
    fn get(slot: &T) -> Self {
        slot.clone()
    }
}

impl<T: Css> Css for Box<T> {
    fn compute(&self, cx: &Context) -> Self {
        Self::new((**self).compute(cx))
    }
    fn write(&self, w: &mut Writer) {
        (**self).write(w);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        (**self).lerp(to, t).map(Self::new)
    }
}
impl<T: Css> Field<T> for Box<T> {
    fn set(&self, cx: &Context, slot: &mut T) {
        *slot = (**self).compute(cx);
    }
    fn get(slot: &T) -> Self {
        Self::new(slot.clone())
    }
}

pub(crate) fn between(a: f32, b: f32, t: f32) -> f32 {
    if a == b { a } else { a * (1.0 - t) + b * t }
}

impl Css for f32 {
    fn write(&self, w: &mut Writer) {
        w.number(*self);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(between(*self, *to, t))
    }
}
impl Css for i32 {
    fn write(&self, w: &mut Writer) {
        w.text(&self.to_string());
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let v = f64::from(*self) + (f64::from(*to) - f64::from(*self)) * f64::from(t);
        Some((v + 0.5).floor() as i32)
    }
}
impl Css for u32 {
    fn write(&self, w: &mut Writer) {
        w.text(&self.to_string());
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let v = f64::from(*self) + (f64::from(*to) - f64::from(*self)) * f64::from(t);
        Some((v + 0.5).floor().max(1.0) as u32)
    }
}

/// Separated by commas; an empty list is `none`.
impl<T: Css> Css for Vec<T> {
    fn compute(&self, cx: &Context) -> Self {
        self.iter().map(|v| v.compute(cx)).collect()
    }
    fn write(&self, w: &mut Writer) {
        if self.is_empty() {
            w.text("none");
        }
        w.list(self, ", ", |w, v| v.write(w));
    }
    /// Each one repeats until both have the same length.
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let (a, b) = (self.len(), to.len());
        if a == 0 || b == 0 {
            return None;
        }
        let gcd = |mut a: usize, mut b: usize| {
            while b != 0 {
                (a, b) = (b, a % b);
            }
            a
        };
        let n = a / gcd(a, b) * b;
        if n > 1000 {
            return None;
        }
        (0..n).map(|n| self[n % a].lerp(&to[n % b], t)).collect()
    }
}

impl<A: Css, B: Css> Css for (A, B) {
    fn compute(&self, cx: &Context) -> Self {
        (self.0.compute(cx), self.1.compute(cx))
    }
    /// Once if both are equal.
    fn write(&self, w: &mut Writer) {
        let start = w.out.len();
        self.0.write(w);
        let middle = w.out.len();
        w.text(" ");
        self.1.write(w);
        if w.out[start..middle] == w.out[middle + 1..] {
            w.out.truncate(middle);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some((self.0.lerp(&to.0, t)?, self.1.lerp(&to.1, t)?))
    }
}

impl Css for Color {
    fn compute(&self, cx: &Context) -> Self {
        self.computed(cx.dark)
    }
    fn write(&self, w: &mut Writer) {
        Self::write(self, w);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        crate::color::between(self, to, t)
    }
}

impl Length {
    pub(crate) fn from_node(node: Node, positive: bool) -> Self {
        let clamp = |v: f64| calc::sane(if positive { v.max(0.0) } else { v }) as f32;
        match node {
            Node::Value(v, Kind::Px) => Self::px(clamp(v)),
            Node::Value(v, Kind::Percent) if !positive || v >= 0.0 => {
                Self::percent(calc::sane(v) as f32)
            }
            n => Self(Repr::Calc(Arc::new(n), positive)),
        }
    }
    fn node(&self) -> Node {
        match &self.0 {
            Repr::Px(v) => Node::Value(f64::from(*v), Kind::Px),
            Repr::Percent(v) => Node::Value(f64::from(*v), Kind::Percent),
            Repr::Unit(v, u) => Node::Unit(f64::from(*v), *u),
            Repr::Calc(n, _) => (**n).clone(),
            Repr::Degrees(v) => Node::Value(f64::from(*v), Kind::Degrees),
            Repr::Edge(e, away) => e.plain(away.as_deref()).node(),
        }
    }
    /// As it is declared: a calculation is still one even if its result is known.
    pub(crate) fn declared(node: Node, positive: bool) -> Self {
        Self(Repr::Calc(Arc::new(node), positive))
    }
    /// `a` times this, plus `b` times the other.
    pub(crate) fn combine(&self, a: f32, other: &Self, b: f32) -> Self {
        match (&self.0, &other.0) {
            (Repr::Px(x), Repr::Px(y)) => Self::px(x * a + y * b),
            (Repr::Percent(x), Repr::Percent(y)) => Self::percent(x * a + y * b),
            _ => Self::from_node(calc::weighted(self.node(), a, other.node(), b), false),
        }
    }
    /// After going past the ends of an animation.
    pub(crate) fn at_least_zero(&self) -> Self {
        match &self.0 {
            Repr::Px(v) => Self::px(v.max(0.0)),
            Repr::Percent(v) => Self::percent(v.max(0.0)),
            Repr::Unit(v, u) => Self(Repr::Unit(v.max(0.0), *u)),
            Repr::Calc(n, _) => Self(Repr::Calc(n.clone(), true)),
            Repr::Degrees(_) | Repr::Edge(..) => self.clone(),
        }
    }
    /// 100% minus this: how `right 10px` is kept.
    pub(crate) fn mirrored(&self) -> Self {
        Self::percent(1.0).combine(1.0, self, -1.0)
    }
}

impl Css for Length {
    fn compute(&self, cx: &Context) -> Self {
        match &self.0 {
            Repr::Px(_) | Repr::Percent(_) | Repr::Degrees(_) => self.clone(),
            Repr::Edge(e, away) => e.plain(away.as_ref().map(|l| l.compute(cx)).as_ref()),
            Repr::Unit(v, u) => Self::px(calc::sane(f64::from(v * cx.unit(*u))) as f32),
            Repr::Calc(n, positive) => {
                let n = n.compute(cx);
                if n.has_nan() {
                    Self::ZERO
                } else if n.has_percent() {
                    Self::from_node(n, *positive)
                } else {
                    Self::from_node(Node::Value(n.resolve(0.0), Kind::Px), *positive)
                }
            }
        }
    }
    fn write(&self, w: &mut Writer) {
        match &self.0 {
            Repr::Px(v) => w.px(*v),
            Repr::Percent(v) => {
                w.number(v * 100.0);
                w.text("%");
            }
            Repr::Unit(v, u) => {
                w.number(*v);
                w.text(u.name());
            }
            Repr::Calc(n, _) => n.write(&mut w.out),
            Repr::Degrees(v) => {
                w.number(*v);
                w.text("deg");
            }
            Repr::Edge(e, away) => {
                w.text(e.name());
                if let Some(l) = away {
                    w.text(" ");
                    l.write(w);
                }
            }
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(self.combine(1.0 - t, to, t))
    }
}

impl Css for Position2 {
    fn compute(&self, cx: &Context) -> Self {
        Self {
            x: self.x.compute(cx),
            y: self.y.compute(cx),
        }
    }
    fn write(&self, w: &mut Writer) {
        self.x.write(w);
        w.text(" ");
        self.y.write(w);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Self {
            x: self.x.lerp(&to.x, t)?,
            y: self.y.lerp(&to.y, t)?,
        })
    }
}

impl Css for Url {
    fn write(&self, w: &mut Writer) {
        w.text("url(");
        w.string(&self.text);
        w.text(")");
    }
}

impl Css for Atom {
    fn write(&self, w: &mut Writer) {
        w.ident(self);
    }
}

// ---------------------------------------------------------------------------------------------- reading

/// What a length can be.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Range {
    pub percent: bool,
    pub negative: bool,
}

pub(crate) const LENGTH: Range = Range {
    percent: false,
    negative: true,
};
pub(crate) const POSITIVE: Range = Range {
    percent: false,
    negative: false,
};
pub(crate) const LENGTH_PERCENT: Range = Range {
    percent: true,
    negative: true,
};
pub(crate) const POSITIVE_PERCENT: Range = Range {
    percent: true,
    negative: false,
};

impl Parser<'_> {
    pub fn length(&mut self, range: Range) -> Option<Length> {
        self.attempt(|p| {
            let back = *p;
            let allowed = |v: f64| range.negative || v >= 0.0;
            match p.next()? {
                Token::Dimension(v, _, unit) => {
                    let u = Unit::from_name(unit)?;
                    let l = match u.fixed() {
                        Some(px) => Length::px(calc::sane(v * f64::from(px)) as f32),
                        None => Length(Repr::Unit(*v as f32, u)),
                    };
                    allowed(*v).then_some(l)
                }
                Token::Percentage(v) if range.percent => {
                    allowed(*v).then(|| Length::percent((v / 100.0) as f32))
                }
                Token::Number(v, _) if *v == 0.0 => Some(Length::ZERO),
                Token::Number(v, _) if p.options.quirks || p.options.svg => {
                    allowed(*v).then(|| Length::px(calc::sane(*v) as f32))
                }
                Token::Function(_) => {
                    *p = back;
                    if let Some(n) = calc::parse(p, Kind::Px, range.percent.then_some(Kind::Px)) {
                        return Some(Length::declared(n, !range.negative));
                    }
                    let n = p.options.svg.then(|| p.calc_number(Kind::Number))??;
                    Some(Length::px(n))
                }
                _ => None,
            }
        })
    }

    fn quantity(
        &mut self,
        kind: Kind,
        literal: impl Fn(&Token) -> Option<f64>,
        min: f32,
        max: f32,
    ) -> Option<f32> {
        self.attempt(|p| {
            if let Some(v) = literal(p.peek()?) {
                p.next();
                let v = v as f32;
                return (v >= min).then_some(v.min(max));
            }
            p.calc_number(kind).map(|v| v.clamp(min, max))
        })
    }

    pub fn number(&mut self, min: f32) -> Option<f32> {
        let literal = |t: &Token| match t {
            Token::Number(v, _) => Some(*v),
            _ => None,
        };
        self.quantity(Kind::Number, literal, min, f32::MAX)
    }
    /// 1 is 100%. More than `max` becomes `max`.
    pub fn percentage(&mut self, min: f32, max: f32) -> Option<f32> {
        let literal = |t: &Token| match t {
            Token::Percentage(v) => Some(*v / 100.0),
            _ => None,
        };
        self.quantity(Kind::Percent, literal, min, max)
    }
    pub fn number_or_percentage(&mut self, min: f32) -> Option<f32> {
        self.number(min).or_else(|| self.percentage(min, f32::MAX))
    }
    pub fn integer(&mut self, min: i32) -> Option<i32> {
        self.attempt(|p| match p.peek()? {
            Token::Number(v, true) => {
                p.next();
                let v = *v as i32;
                (v >= min).then_some(v)
            }
            Token::Function(_) => {
                let v = p.calc_number(Kind::Number)?;
                Some(((f64::from(v) + 0.5).floor() as i32).max(min))
            }
            _ => None,
        })
    }
    /// In degrees. `zero` if a 0 without unit is good.
    pub fn angle(&mut self, zero: bool) -> Option<f32> {
        let literal = |t: &Token| match t {
            Token::Dimension(v, _, u) => Kind::from_unit(u)
                .filter(|k| k.0 == Kind::Degrees)
                .map(|k| v * k.1),
            Token::Number(v, _) if zero && *v == 0.0 => Some(0.0),
            _ => None,
        };
        self.quantity(Kind::Degrees, literal, f32::MIN, f32::MAX)
    }
    /// In seconds.
    pub fn time(&mut self, min: f32) -> Option<f32> {
        let literal = |t: &Token| match t {
            Token::Dimension(v, _, u) => Kind::from_unit(u)
                .filter(|k| k.0 == Kind::Seconds)
                .map(|k| v * k.1),
            _ => None,
        };
        self.quantity(Kind::Seconds, literal, min, f32::MAX)
    }
    /// In dots per pixel.
    pub fn resolution(&mut self) -> Option<f32> {
        let literal = |t: &Token| match t {
            Token::Dimension(v, _, u) => Kind::from_unit(u)
                .filter(|k| k.0 == Kind::Resolution)
                .map(|k| v * k.1),
            _ => None,
        };
        self.quantity(Kind::Resolution, literal, 0.0, f32::MAX)
    }

    /// A name chosen by the page, that cannot be one of the words that mean something in every property.
    pub fn custom_ident(&mut self, forbidden: &[&str]) -> Option<Atom> {
        self.attempt(|p| {
            let i = p.any_ident()?;
            let reserved = [
                "initial",
                "inherit",
                "unset",
                "revert",
                "revert-layer",
                "default",
            ];
            let bad = |list: &[&str]| list.iter().any(|r| i.eq_ignore_ascii_case(r));
            (!bad(&reserved) && !bad(forbidden)).then(|| i.into())
        })
    }

    pub fn url(&mut self) -> Option<Url> {
        self.attempt(|p| {
            let text: Arc<str> = match p.next()? {
                Token::Url(u) => (&**u).into(),
                Token::Function(f)
                    if f.eq_ignore_ascii_case("url") || f.eq_ignore_ascii_case("src") =>
                {
                    let mut inner = p.inside();
                    let s = inner.string()?;
                    // There can be modifiers after it: nobody uses them yet.
                    while !inner.at_end() {
                        inner
                            .any_ident()
                            .map(|_| ())
                            .or_else(|| inner.any_function().map(|_| ()))?;
                    }
                    s.into()
                }
                _ => return None,
            };
            Some(Url {
                text,
                base: p.options.base.cloned(),
            })
        })
    }

    /// `<position>`: from one to four parts. With three, as in `background-position`, if `three`.
    pub fn position(&mut self, three: bool) -> Option<Position2> {
        self.position_of(4, three)
    }

    /// What does not fit in `most` parts is left for whoever comes next.
    pub fn position_of(&mut self, most: usize, three: bool) -> Option<Position2> {
        #[derive(Clone)]
        enum Part {
            X(Edge),
            Y(Edge),
            Center,
            Length(Length),
        }
        let mut parts = vec![];
        while parts.len() < most {
            let part = self.attempt(|p| {
                if let Some(n) = p.one_of(&["left", "right", "top", "bottom", "center"]) {
                    return Some(match n {
                        0 => Part::X(Edge::Left),
                        1 => Part::X(Edge::Right),
                        2 => Part::Y(Edge::Top),
                        3 => Part::Y(Edge::Bottom),
                        _ => Part::Center,
                    });
                }
                p.length(LENGTH_PERCENT).map(Part::Length)
            });
            match part {
                Some(p) => parts.push(p),
                None => break,
            }
        }
        let at = |e: &Edge| Length(Repr::Edge(*e, None));
        let from = |e: &Edge, l: &Length| Length(Repr::Edge(*e, Some(Arc::new(l.clone()))));
        let half = at(&Edge::Center);
        let (x, y) = match &parts[..] {
            [Part::X(x)] => (at(x), half),
            [Part::Y(y)] => (half, at(y)),
            [Part::Center] => (half.clone(), half),
            [Part::Length(l)] => (l.clone(), half),
            [a, b] => {
                let (a, b) = if matches!(a, Part::Y(_)) || matches!(b, Part::X(_)) {
                    (b, a)
                } else {
                    (a, b)
                };
                // `top 10px` is not valid: with a length the order is fixed.
                if matches!(
                    (&parts[0], &parts[1]),
                    (Part::Y(_), Part::Length(_)) | (Part::Length(_), Part::X(_))
                ) {
                    return None;
                }
                let x = match a {
                    Part::X(e) => at(e),
                    Part::Center => half.clone(),
                    Part::Length(l) => l.clone(),
                    Part::Y(_) => return None,
                };
                let y = match b {
                    Part::Y(e) => at(e),
                    Part::Center => half,
                    Part::Length(l) => l.clone(),
                    Part::X(_) => return None,
                };
                (x, y)
            }
            [Part::X(x), Part::Length(l), Part::Y(y), Part::Length(m)]
            | [Part::Y(y), Part::Length(m), Part::X(x), Part::Length(l)] => {
                (from(x, l), from(y, m))
            }
            [Part::X(x), Part::Length(l), Part::Y(y)] if three => (from(x, l), at(y)),
            [Part::X(x), Part::Length(l), Part::Center] if three => (from(x, l), half),
            [Part::X(x), Part::Y(y), Part::Length(m)] if three => (at(x), from(y, m)),
            [Part::Y(y), Part::Length(m), Part::X(x)] if three => (at(x), from(y, m)),
            [Part::Y(y), Part::Length(m), Part::Center] if three => (half, from(y, m)),
            [Part::Y(y), Part::X(x), Part::Length(l)] if three => (from(x, l), at(y)),
            [Part::Center, Part::X(x), Part::Length(l)] if three => (from(x, l), half),
            [Part::Center, Part::Y(y), Part::Length(m)] if three => (half, from(y, m)),
            _ => return None,
        };
        Some(Position2 { x, y })
    }

    /// Each option at most once, in any order, and at least one. `f` gets which ones are still free.
    pub fn any_order(&mut self, count: usize, mut f: impl FnMut(&mut Self, usize) -> bool) -> bool {
        let mut done = vec![false; count];
        let mut some = false;
        'next: loop {
            for (n, done) in done.iter_mut().enumerate() {
                if !*done && f(self, n) {
                    *done = true;
                    some = true;
                    continue 'next;
                }
            }
            return some;
        }
    }
}
