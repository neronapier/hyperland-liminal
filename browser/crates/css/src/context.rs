//! What a value needs to know of its element to be computed.
use crate::calc::Unit;
use crate::engine::{Environment, Measures};
use crate::style::Font;
use std::cell::Cell;

/// Of the root element, for `rem` and the like.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Root {
    pub size: f32,
    pub line_height: f32,
    pub measures: Measures,
}

pub(crate) struct Context<'a> {
    pub environment: &'a Environment,
    /// The one `em` refers to: when computing the font itself, the one of the parent.
    pub font: &'a Font,
    /// The one inherited from.
    pub parent_font: &'a Font,
    /// `None` while computing the root itself.
    pub root: Option<Root>,
    /// In pixels, for `lh`.
    pub line_height: f32,
    pub vertical: bool,
    pub rtl: bool,
    pub dark: bool,
    /// The text color of the element.
    pub color: crate::color::Absolute,
    /// Width and height of the nearest containers, for `cqw` and `cqh`.
    pub container: (Option<f32>, Option<f32>),
    /// Some value depended on the size of the window.
    pub used_viewport: Cell<bool>,
    /// Or on the one of a container.
    pub used_container: Cell<bool>,
}

impl<'a> Context<'a> {
    /// For what does not hang from any element, as the queries.
    pub fn without_element(environment: &'a Environment, font: &'a Font) -> Self {
        Self {
            environment,
            font,
            parent_font: font,
            root: None,
            line_height: font.size * 1.2,
            vertical: false,
            rtl: false,
            dark: environment.dark,
            color: crate::color::Absolute::BLACK,
            container: (None, None),
            used_viewport: Cell::new(false),
            used_container: Cell::new(false),
        }
    }

    pub fn measures(&self) -> Measures {
        self.environment.metrics.measure(self.font)
    }

    /// Pixels in one.
    pub fn unit(&self, unit: Unit) -> f32 {
        use Unit::*;
        let root = || match self.root {
            Some(r) => r,
            None => Root {
                size: self.font.size,
                line_height: self.line_height,
                measures: self.measures(),
            },
        };
        let view = |horizontal: bool| {
            self.used_viewport.set(true);
            let e = self.environment;
            (if horizontal { e.width } else { e.height }) / 100.0
        };
        let container = |horizontal: bool| {
            self.used_container.set(true);
            let (w, h) = self.container;
            match if horizontal { w } else { h } {
                Some(v) => v / 100.0,
                None => view(horizontal),
            }
        };
        match unit {
            Em => self.font.size,
            Rem => root().size,
            Ex => self.measures().x_height,
            Ch => self.measures().zero,
            Cap => self.measures().cap_height,
            Ic => self.measures().ideograph,
            Lh => self.line_height,
            Rex => root().measures.x_height,
            Rch => root().measures.zero,
            Rcap => root().measures.cap_height,
            Ric => root().measures.ideograph,
            Rlh => root().line_height,
            Vw | Svw | Lvw | Dvw => view(true),
            Vh | Svh | Lvh | Dvh => view(false),
            Vi | Svi | Lvi | Dvi => view(!self.vertical),
            Vb | Svb | Lvb | Dvb => view(self.vertical),
            Vmin | Svmin | Lvmin | Dvmin => view(true).min(view(false)),
            Vmax | Svmax | Lvmax | Dvmax => view(true).max(view(false)),
            Cqw => container(true),
            Cqh => container(false),
            Cqi => container(!self.vertical),
            Cqb => container(self.vertical),
            Cqmin => container(true).min(container(false)),
            Cqmax => container(true).max(container(false)),
            Px | Pt | Cm | Mm | Q | In | Pc => unit.fixed().unwrap_or(1.0),
        }
    }
}
