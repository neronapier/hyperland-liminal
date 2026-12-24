//! Lengths, positions and addresses.
use crate::calc::{Kind, Node, Unit};
use std::sync::Arc;

/// A length, a percentage or a sum of both. In a computed style there is nothing relative left except percentages.
#[derive(Clone, PartialEq, Debug)]
pub struct Length(pub(crate) Repr);

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Repr {
    Px(f32),
    /// 1 is 100%.
    Percent(f32),
    Unit(f32, Unit),
    /// And whether a negative result becomes 0.
    Calc(Arc<Node>, bool),
    /// Of a cone: a turn is 100%.
    Degrees(f32),
    /// Only in what is declared: `right`, or how far from there.
    Edge(Edge, Option<Arc<Length>>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Edge {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

impl Edge {
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Center => "center",
        }
    }
    /// The same as a length from the start.
    pub fn plain(self, away: Option<&Length>) -> Length {
        let far = matches!(self, Self::Right | Self::Bottom);
        match (self, away) {
            (Self::Center, _) => Length::percent(0.5),
            (_, Some(l)) if !far => l.clone(),
            (_, Some(l)) => l.mirrored(),
            _ => Length::percent(if far { 1.0 } else { 0.0 }),
        }
    }
}

impl Default for Length {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Length {
    pub const ZERO: Self = Self(Repr::Px(0.0));

    pub const fn px(v: f32) -> Self {
        Self(Repr::Px(v))
    }
    /// 1 is 100%.
    pub const fn percent(v: f32) -> Self {
        Self(Repr::Percent(v))
    }

    /// In pixels, with `base` as 100%.
    pub fn resolve(&self, base: f32) -> f32 {
        let v = match &self.0 {
            Repr::Px(v) => *v,
            Repr::Percent(p) => p * base,
            Repr::Unit(v, u) => v * u.fixed().unwrap_or(0.0),
            Repr::Calc(n, positive) => {
                let v = n.eval(&|n| match n {
                    Node::Value(v, Kind::Percent) => v * f64::from(base),
                    Node::Value(v, Kind::Degrees) => v / 360.0 * f64::from(base),
                    n => n.resolve(0.0),
                }) as f32;
                if *positive { v.max(0.0) } else { v }
            }
            Repr::Degrees(v) => v / 360.0 * base,
            Repr::Edge(e, away) => e.plain(away.as_deref()).resolve(base),
        };
        crate::calc::sane(f64::from(v)) as f32
    }

    /// `None` if it depends on a percentage.
    pub fn as_px(&self) -> Option<f32> {
        (!self.has_percent()).then(|| self.resolve(0.0))
    }

    /// With no size to refer to, layout has to treat it in some other way (often, as `auto`).
    pub fn has_percent(&self) -> bool {
        match &self.0 {
            Repr::Percent(_) | Repr::Degrees(_) | Repr::Edge(..) => true,
            Repr::Calc(n, _) => n.has_percent(),
            _ => false,
        }
    }

    pub fn is_zero(&self) -> bool {
        matches!(self.0, Repr::Px(0.0) | Repr::Percent(0.0))
    }
}

/// Of an image or a center inside a box: the percentages are of what is left (`resolve(box - image)`).
#[derive(Clone, PartialEq, Debug)]
pub struct Position2 {
    pub x: Length,
    pub y: Length,
}

impl Position2 {
    pub const CENTER: Self = Self {
        x: Length::percent(0.5),
        y: Length::percent(0.5),
    };
}

impl Default for Position2 {
    fn default() -> Self {
        Self::CENTER
    }
}

/// An address as it was written, and the one of the sheet it was written in (`None`: the one of the document).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Url {
    pub text: Arc<str>,
    pub base: Option<Arc<str>>,
}
