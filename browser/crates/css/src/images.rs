//! Images, gradients, shapes, filters and transformations.

use crate::calc::Kind;
use crate::color::{Color, Interpolation, Space};
use crate::context::Context;
use crate::css::{Css, LENGTH, LENGTH_PERCENT, POSITIVE, POSITIVE_PERCENT, Writer, between};
use crate::kinds::Transforms;
use crate::parser::Parser;
use crate::style::*;
use crate::values::{Length, Position2, Repr};
use std::sync::Arc;

impl Css for Image {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::None | Self::Url(_) => self.clone(),
            Self::Gradient(g) => {
                let position = |p: &Position2| p.compute(cx);
                let kind = match &g.kind {
                    GradientKind::Radial {
                        circle,
                        size,
                        center,
                    } => GradientKind::Radial {
                        circle: *circle,
                        size: match size {
                            RadialSize::Radii(a, b) => {
                                RadialSize::Radii(a.compute(cx), b.compute(cx))
                            }
                            s => s.clone(),
                        },
                        center: position(center),
                    },
                    GradientKind::Conic { from, center } => GradientKind::Conic {
                        from: *from,
                        center: position(center),
                    },
                    k => k.clone(),
                };
                let stops = g.stops.iter().map(|s| GradientStop {
                    color: s.color.as_ref().map(|c| c.compute(cx)),
                    at: s.at.as_ref().map(|l| l.compute(cx)),
                });
                let stops: Vec<_> = stops.collect();
                // What a mix gives is not an old color, although it is made of them.
                let modern = |s: &GradientStop| {
                    s.color
                        .as_ref()
                        .is_some_and(|c| !c.absolute(&crate::color::Absolute::BLACK, false).legacy)
                };
                let mut space = g.space;
                if space.implicit && stops.iter().any(modern) {
                    space.space = Space::Oklab;
                }
                Self::Gradient(Arc::new(Gradient {
                    kind,
                    repeating: g.repeating,
                    stops,
                    space,
                }))
            }
            Self::Set(options) => {
                // The smallest one that is enough for the screen or, if there is none, the largest.
                let scale = cx.environment.scale;
                let mut best: Option<&(Image, f32)> = None;
                for o in options.iter() {
                    let better = match best {
                        None => true,
                        Some(b) if b.1 >= scale => o.1 >= scale && o.1 < b.1,
                        Some(b) => o.1 > b.1,
                    };
                    if better {
                        best = Some(o);
                    }
                }
                match best {
                    None => Self::None,
                    Some((i, 1.0)) => i.compute(cx),
                    // How many of its points go in each pixel says how large it is.
                    Some((i, x)) => Self::Set([(i.compute(cx), *x)].into()),
                }
            }
            Self::Fade(all) => {
                let said: f32 = all.iter().filter_map(|i| i.1).sum();
                let quiet = all.iter().filter(|i| i.1.is_none()).count().max(1) as f32;
                let rest = (1.0 - said).max(0.0) / quiet;
                // More than everything does not fit.
                let most = said.max(1.0);
                let each =
                    |i: &(Image, Option<f32>)| (i.0.compute(cx), Some(i.1.unwrap_or(rest) / most));
                Self::Fade(all.iter().map(each).collect())
            }
        }
    }

    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::Url(u) => u.write(w),
            Self::Gradient(g) => g.write(w),
            Self::Set(options) => {
                w.text("image-set(");
                w.list(options, ", ", |w, (i, x)| {
                    i.write(w);
                    w.text(" ");
                    w.number(*x);
                    w.text("dppx");
                });
                w.text(")");
            }
            Self::Fade(all) => {
                w.text("cross-fade(");
                w.list(all, ", ", |w, (i, much)| {
                    if let Some(p) = much {
                        w.number(p * 100.0);
                        w.text("% ");
                    }
                    match i {
                        Self::Gradient(g) if g.kind == GradientKind::LinearTo(0, 0) => {
                            if let Some(c) = g.stops.first().and_then(|s| s.color.as_ref()) {
                                c.write(w);
                            }
                        }
                        i => i.write(w),
                    }
                });
                w.text(")");
            }
        }
    }
}

impl Gradient {
    /// `image(red)`: from a color to the same one, towards nowhere.
    fn plain(color: Color) -> Arc<Self> {
        let stop = GradientStop {
            color: Some(color),
            at: None,
        };
        Arc::new(Self {
            kind: GradientKind::LinearTo(0, 0),
            repeating: false,
            stops: vec![stop.clone(), stop],
            space: Interpolation::default(),
        })
    }

    fn write(&self, w: &mut Writer) {
        if self.kind == GradientKind::LinearTo(0, 0)
            && let Some(GradientStop { color: Some(c), .. }) = self.stops.first()
        {
            w.text("image(");
            c.write(w);
            return w.text(")");
        }
        if self.repeating {
            w.text("repeating-");
        }
        let start;
        let default_space = self.space.implicit;
        let space = |w: &mut Writer, some: bool| {
            if !default_space {
                if some {
                    w.text(" ");
                }
                self.space.write(&mut w.out);
            }
        };
        match &self.kind {
            GradientKind::Linear(a) => {
                w.text("linear-gradient(");
                start = w.out.len();
                if *a != 180.0 {
                    w.number(*a);
                    w.text("deg");
                }
                let some = w.out.len() > start;
                space(w, some);
            }
            GradientKind::LinearTo(x, y) => {
                w.text("linear-gradient(");
                start = w.out.len();
                if (*x, *y) != (0, 1) {
                    w.text("to");
                    w.text(match x {
                        -1 => " left",
                        1 => " right",
                        _ => "",
                    });
                    w.text(match y {
                        -1 => " top",
                        1 => " bottom",
                        _ => "",
                    });
                }
                let some = w.out.len() > start;
                space(w, some);
            }
            GradientKind::Radial {
                circle,
                size,
                center,
            } => {
                w.text("radial-gradient(");
                start = w.out.len();
                match size {
                    RadialSize::Radii(a, b) => {
                        a.write(w);
                        if !circle {
                            w.text(" ");
                            b.write(w);
                        }
                    }
                    s => {
                        if *circle {
                            w.text("circle");
                        }
                        let name = match s {
                            RadialSize::ClosestSide => "closest-side",
                            RadialSize::FarthestSide => "farthest-side",
                            RadialSize::ClosestCorner => "closest-corner",
                            _ => "",
                        };
                        if *circle && !name.is_empty() {
                            w.text(" ");
                        }
                        w.text(name);
                    }
                }
                if *center != Position2::CENTER {
                    if w.out.len() > start {
                        w.text(" ");
                    }
                    w.text("at ");
                    center.write(w);
                }
                let some = w.out.len() > start;
                space(w, some);
            }
            GradientKind::Conic { from, center } => {
                w.text("conic-gradient(");
                start = w.out.len();
                if *from != 0.0 {
                    w.text("from ");
                    w.number(*from);
                    w.text("deg");
                }
                if *center != Position2::CENTER {
                    if w.out.len() > start {
                        w.text(" ");
                    }
                    w.text("at ");
                    center.write(w);
                }
                let some = w.out.len() > start;
                space(w, some);
            }
        }
        if w.out.len() > start {
            w.text(", ");
        }
        w.list(&self.stops, ", ", |w, s| {
            if let Some(c) = &s.color {
                c.write(w);
            }
            if let Some(at) = &s.at {
                if s.color.is_some() {
                    w.text(" ");
                }
                at.write(w);
            }
        });
        w.text(")");
    }
}

impl Parser<'_> {
    /// `-webkit-perspective` and `-webkit-transform` took it without unit.
    pub fn old_perspective(&mut self) -> Option<Length> {
        let literal = matches!(self.peek()?, crate::tokens::Token::Number(..));
        let v = (literal && self.options.prefixed).then(|| self.number(0.0))??;
        Some(Length::px(v))
    }

    /// Also `none`.
    pub fn image_or_none(&mut self) -> Option<Image> {
        if self.ident("none") {
            Some(Image::None)
        } else {
            self.image()
        }
    }

    pub fn image(&mut self) -> Option<Image> {
        if let Some(u) = self.url() {
            return Some(Image::Url(u));
        }
        self.attempt(|p| {
            let (name, mut inner) = p.any_function()?;
            let mut name = name.to_ascii_lowercase();
            if matches!(&*name, "image-set" | "-webkit-image-set") {
                return inner.image_set();
            }
            if matches!(&*name, "cross-fade" | "-webkit-cross-fade") {
                return inner.cross_fade();
            }
            if name == "image" {
                let color = inner.color()?;
                return inner
                    .at_end()
                    .then(|| Image::Gradient(Gradient::plain(color)));
            }
            let old = name.starts_with("-webkit-");
            if old {
                name = name["-webkit-".len()..].to_owned();
            }
            let repeating = name.starts_with("repeating-");
            let kind = name.trim_start_matches("repeating-").to_owned();
            let g = match (&*kind, old) {
                ("linear-gradient", false) => inner.linear()?,
                ("radial-gradient", false) => inner.radial()?,
                ("conic-gradient", false) => inner.conic()?,
                ("linear-gradient", true) => inner.old_linear()?,
                ("radial-gradient", true) => inner.old_radial()?,
                _ => return None,
            };
            inner
                .at_end()
                .then(|| Image::Gradient(Arc::new(Gradient { repeating, ..g })))
        })
    }

    fn cross_fade(mut self) -> Option<Image> {
        const DEEPEST: usize = 8;
        fn depth(i: &Image) -> usize {
            match i {
                Image::Fade(all) => 1 + all.iter().map(|i| depth(&i.0)).max().unwrap_or(0),
                Image::Set(all) => all.iter().map(|i| depth(&i.0)).max().unwrap_or(0),
                _ => 0,
            }
        }
        let all = self.list(|p| {
            let mut much = p.percentage(0.0, 1.0);
            let color = |p: &mut Self| p.color().map(|c| Image::Gradient(Gradient::plain(c)));
            let image = p.image().or_else(|| color(p));
            if much.is_none() {
                much = p.percentage(0.0, 1.0);
            }
            let fine = image
                .as_ref()
                .map_or(much.is_some(), |i| depth(i) < DEEPEST);
            fine.then_some((image, much))
        })?;
        let all: Vec<_> = match &all[..] {
            // The old way: two images, and how much of the second one.
            [(Some(a), None), (Some(b), None), (None, much)] => {
                vec![(a.clone(), None), (b.clone(), *much)]
            }
            _ => (all.into_iter())
                .map(|(i, much)| Some((i?, much)))
                .collect::<Option<_>>()?,
        };
        self.at_end().then(|| Image::Fade(all.into()))
    }

    fn image_set(mut self) -> Option<Image> {
        let options = self.list(|p| {
            let image = match p.string() {
                Some(s) => Image::Url(crate::values::Url {
                    text: s.into(),
                    base: p.options.base.cloned(),
                }),
                None => p.image()?,
            };
            if matches!(image, Image::Set(_)) {
                return None;
            }
            let (mut x, mut supported) = (1.0, true);
            p.any_order(2, |p, n| match n {
                0 => p.resolution().map(|v| x = v).is_some(),
                _ => match p.function("type").and_then(|mut t| t.string()) {
                    Some(t) => {
                        const KNOWN: [&str; 7] =
                            ["png", "jpeg", "gif", "webp", "svg+xml", "avif", "bmp"];
                        supported = t.strip_prefix("image/").is_some_and(|t| KNOWN.contains(&t));
                        true
                    }
                    None => false,
                },
            });
            Some((image, x, supported))
        })?;
        self.at_end().then_some(())?;
        let usable = options.into_iter().filter(|o| o.2).map(|o| (o.0, o.1));
        Some(Image::Set(usable.collect()))
    }

    fn space(&mut self) -> Option<Interpolation> {
        self.attempt(|p| {
            if p.ident("in") {
                p.interpolation()
            } else {
                None
            }
        })
    }

    /// Stops of a gradient: at least one color, and no hints at the ends or together.
    fn stops(
        &mut self,
        kind: GradientKind,
        space: Option<Interpolation>,
        cone: bool,
    ) -> Option<Gradient> {
        let mut stops: Vec<GradientStop> = vec![];
        let at = |p: &mut Self| {
            if cone {
                if let Some(p) = p.percentage(f32::MIN, f32::MAX) {
                    return Some(Length::percent(p));
                }
                if let Some(a) = p.angle(true) {
                    return Some(Length(Repr::Degrees(a)));
                }
                // Both in the same sum.
                let node = crate::calc::parse(p, Kind::Degrees, Some(Kind::Degrees))?;
                return (!node.has_units()).then(|| Length::declared(node, false));
            }
            p.length(LENGTH_PERCENT)
        };
        loop {
            let before = at(self);
            match (self.color(), before) {
                (Some(color), before) => {
                    let first = before.or_else(|| at(self));
                    stops.push(GradientStop {
                        color: Some(color.clone()),
                        at: first,
                    });
                    if stops.last().is_some_and(|s| s.at.is_some())
                        && let Some(second) = at(self)
                    {
                        stops.push(GradientStop {
                            color: Some(color),
                            at: Some(second),
                        });
                    }
                }
                (None, Some(hint)) => {
                    if stops.last().is_none_or(|s| s.color.is_none()) {
                        return None;
                    }
                    stops.push(GradientStop {
                        color: None,
                        at: Some(hint),
                    });
                }
                (None, None) => return None,
            }
            if !self.comma() {
                break;
            }
        }
        stops.last()?.color.as_ref()?;
        let modern = |s: &GradientStop| {
            s.color
                .as_ref()
                .is_some_and(|c| matches!(&c.0, crate::color::Repr::Absolute(a) if !a.legacy))
        };
        let space = space.unwrap_or(Interpolation {
            space: if stops.iter().any(modern) {
                Space::Oklab
            } else {
                Space::Srgb
            },
            implicit: true,
            ..Default::default()
        });
        Some(Gradient {
            kind,
            repeating: false,
            stops,
            space,
        })
    }

    /// `left`, `top right`… as -1, 0 or 1 in each axis.
    fn side_or_corner(&mut self) -> Option<(i8, i8)> {
        let (mut x, mut y) = (0, 0);
        let some = self.any_order(2, |p, n| {
            let names = [["left", "right"], ["top", "bottom"]][n];
            match p.one_of(&names) {
                Some(i) => {
                    *[&mut x, &mut y][n] = if i == 0 { -1 } else { 1 };
                    true
                }
                None => false,
            }
        });
        some.then_some((x, y))
    }

    fn linear(&mut self) -> Option<Gradient> {
        let mut space = self.space();
        let mut kind = GradientKind::Linear(180.0);
        let mut some = true;
        if self.ident("to") {
            let (x, y) = self.side_or_corner()?;
            kind = GradientKind::LinearTo(x, y);
        } else if let Some(a) = self.angle(true) {
            kind = GradientKind::Linear(a);
        } else {
            some = false;
        }
        space = space.or_else(|| self.space());
        if (some || space.is_some()) && !self.comma() {
            return None;
        }
        self.stops(kind, space, false)
    }

    fn radial(&mut self) -> Option<Gradient> {
        let mut space = self.space();
        let (mut shape, mut size) = (None, None);
        let mut some = self.any_order(2, |p, n| match n {
            0 => p
                .one_of(&["circle", "ellipse"])
                .map(|n| shape = Some(n == 0))
                .is_some(),
            _ => p.radial_size().map(|s| size = Some(s)).is_some(),
        });
        let circle = match (shape, &size) {
            (Some(c), Some((RadialSize::Radii(..), one))) if c != *one => return None,
            (Some(c), _) => c,
            (None, Some((RadialSize::Radii(..), one))) => *one,
            (None, _) => false,
        };
        let size = size.map_or(RadialSize::FarthestCorner, |s| s.0);
        if circle && matches!(&size, RadialSize::Radii(r, _) if r.has_percent()) {
            return None;
        }
        let mut center = Position2::CENTER;
        if self.ident("at") {
            center = self.position(false)?;
            some = true;
        }
        space = space.or_else(|| self.space());
        if (some || space.is_some()) && !self.comma() {
            return None;
        }
        self.stops(
            GradientKind::Radial {
                circle,
                size,
                center,
            },
            space,
            false,
        )
    }

    /// And whether it is a single number.
    fn radial_size(&mut self) -> Option<(RadialSize, bool)> {
        const NAMES: [&str; 4] = [
            "closest-side",
            "farthest-side",
            "closest-corner",
            "farthest-corner",
        ];
        if let Some(n) = self.one_of(&NAMES) {
            let all = [
                RadialSize::ClosestSide,
                RadialSize::FarthestSide,
                RadialSize::ClosestCorner,
                RadialSize::FarthestCorner,
            ];
            return Some((all[n].clone(), false));
        }
        let a = self.length(POSITIVE_PERCENT)?;
        Some(match self.length(POSITIVE_PERCENT) {
            Some(b) => (RadialSize::Radii(a, b), false),
            None => (RadialSize::Radii(a.clone(), a), true),
        })
    }

    fn conic(&mut self) -> Option<Gradient> {
        let mut space = self.space();
        let (mut from, mut center, mut some) = (0.0, Position2::CENTER, false);
        if self.ident("from") {
            from = self.angle(true)?;
            some = true;
        }
        if self.ident("at") {
            center = self.position(false)?;
            some = true;
        }
        space = space.or_else(|| self.space());
        if (some || space.is_some()) && !self.comma() {
            return None;
        }
        self.stops(GradientKind::Conic { from, center }, space, true)
    }

    /// `-webkit-linear-gradient`: the side is where it starts, and the angles go the other way round.
    fn old_linear(&mut self) -> Option<Gradient> {
        let kind = if let Some((x, y)) = self.side_or_corner() {
            self.comma().then_some(())?;
            GradientKind::LinearTo(-x, -y)
        } else if let Some(a) = self.angle(true) {
            self.comma().then_some(())?;
            GradientKind::Linear(90.0 - a)
        } else {
            GradientKind::Linear(180.0)
        };
        self.stops(kind, None, false)
    }

    fn old_radial(&mut self) -> Option<Gradient> {
        let center = self.attempt(|p| {
            let c = p.position(false)?;
            p.comma().then_some(c)
        });
        let (mut circle, mut size) = (false, RadialSize::FarthestCorner);
        let some = self.any_order(2, |p, n| match n {
            0 => p
                .one_of(&["circle", "ellipse"])
                .map(|n| circle = n == 0)
                .is_some(),
            _ if p.ident("cover") => true,
            _ if p.ident("contain") => {
                size = RadialSize::ClosestSide;
                true
            }
            _ => p.radial_size().map(|s| size = s.0).is_some(),
        });
        if some && !self.comma() {
            return None;
        }
        let center = center.unwrap_or(Position2::CENTER);
        self.stops(
            GradientKind::Radial {
                circle,
                size,
                center,
            },
            None,
            false,
        )
    }
}

// ---------------------------------------------------------------------------------------------- shapes

impl Css for ShapeRadius {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Length(l) => Self::Length(l.compute(cx)),
            r => r.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::ClosestSide => w.text("closest-side"),
            Self::FarthestSide => w.text("farthest-side"),
            Self::Length(l) => l.write(w),
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Length(a), Self::Length(b)) => Some(Self::Length(a.lerp(b, t)?)),
            (a, b) if a == b => Some(a.clone()),
            _ => None,
        }
    }
}

impl<T: Css> Css for Sides<T> {
    fn compute(&self, cx: &Context) -> Self {
        self.map(|v| v.compute(cx))
    }
    /// With as few values as possible.
    fn write(&self, w: &mut Writer) {
        let count = if self.left != self.right {
            4
        } else if self.bottom != self.top {
            3
        } else if self.right != self.top {
            2
        } else {
            1
        };
        w.list(&self.array()[..count], " ", |w, v| v.write(w));
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Self {
            top: self.top.lerp(&to.top, t)?,
            right: self.right.lerp(&to.right, t)?,
            bottom: self.bottom.lerp(&to.bottom, t)?,
            left: self.left.lerp(&to.left, t)?,
        })
    }
}

impl Css for Corners<(Length, Length)> {
    fn compute(&self, cx: &Context) -> Self {
        Self {
            top_left: self.top_left.compute(cx),
            top_right: self.top_right.compute(cx),
            bottom_right: self.bottom_right.compute(cx),
            bottom_left: self.bottom_left.compute(cx),
        }
    }
    fn write(&self, w: &mut Writer) {
        let half = |f: fn(&(Length, Length)) -> &Length| Sides {
            top: f(&self.top_left).clone(),
            right: f(&self.top_right).clone(),
            bottom: f(&self.bottom_right).clone(),
            left: f(&self.bottom_left).clone(),
        };
        let (h, v) = (half(|c| &c.0), half(|c| &c.1));
        h.write(w);
        if h != v {
            w.text(" / ");
            v.write(w);
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Self {
            top_left: self.top_left.lerp(&to.top_left, t)?,
            top_right: self.top_right.lerp(&to.top_right, t)?,
            bottom_right: self.bottom_right.lerp(&to.bottom_right, t)?,
            bottom_left: self.bottom_left.lerp(&to.bottom_left, t)?,
        })
    }
}

impl Css for BasicShape {
    fn compute(&self, cx: &Context) -> Self {
        let at = |p: &Option<Position2>| p.as_ref().map(|p| p.compute(cx));
        match self {
            Self::Inset(s, c) => Self::Inset(s.compute(cx), c.compute(cx)),
            Self::Circle(r, p) => Self::Circle(r.compute(cx), at(p)),
            Self::Ellipse(a, b, p) => Self::Ellipse(a.compute(cx), b.compute(cx), at(p)),
            Self::Polygon(f, points) => Self::Polygon(
                *f,
                points
                    .iter()
                    .map(|p| (p.0.compute(cx), p.1.compute(cx)))
                    .collect(),
            ),
            Self::Path(..) => self.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        let at = |w: &mut Writer, p: &Option<Position2>, some: bool| {
            if let Some(p) = p {
                w.text(if some { " at " } else { "at " });
                p.write(w);
            }
        };
        match self {
            Self::Inset(s, c) => {
                w.text("inset(");
                s.write(w);
                if *c != Corners::default() {
                    w.text(" round ");
                    c.write(w);
                }
            }
            Self::Circle(r, p) => {
                w.text("circle(");
                if *r != ShapeRadius::ClosestSide {
                    r.write(w);
                }
                at(w, p, *r != ShapeRadius::ClosestSide);
            }
            Self::Ellipse(a, b, p) => {
                w.text("ellipse(");
                let some = *a != ShapeRadius::ClosestSide || *b != ShapeRadius::ClosestSide;
                if some {
                    a.write(w);
                    if a != b {
                        w.text(" ");
                        b.write(w);
                    }
                }
                at(w, p, some);
            }
            Self::Polygon(f, points) => {
                w.text("polygon(");
                if *f == FillRule::EvenOdd {
                    w.text("evenodd, ");
                }
                w.list(points, ", ", |w, p| {
                    p.0.write(w);
                    w.text(" ");
                    p.1.write(w);
                });
            }
            Self::Path(f, d) => {
                w.text("path(");
                if *f == FillRule::EvenOdd {
                    w.text("evenodd, ");
                }
                w.string(d);
            }
        }
        w.text(")");
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let at = |a: &Option<Position2>, b: &Option<Position2>| {
            let c = Position2::CENTER;
            a.as_ref().unwrap_or(&c).lerp(b.as_ref().unwrap_or(&c), t)
        };
        Some(match (self, to) {
            (Self::Inset(a, c), Self::Inset(b, d)) => Self::Inset(a.lerp(b, t)?, c.lerp(d, t)?),
            (Self::Circle(a, p), Self::Circle(b, q)) => Self::Circle(a.lerp(b, t)?, at(p, q)),
            (Self::Ellipse(a, c, p), Self::Ellipse(b, d, q)) => {
                Self::Ellipse(a.lerp(b, t)?, c.lerp(d, t)?, at(p, q))
            }
            (Self::Polygon(f, a), Self::Polygon(g, b)) if f == g && a.len() == b.len() => {
                let points = a.iter().zip(b);
                let halfway = |(a, b): (&(Length, Length), &(Length, Length))| {
                    Some((a.0.lerp(&b.0, t)?, a.1.lerp(&b.1, t)?))
                };
                Self::Polygon(*f, points.map(halfway).collect::<Option<_>>()?)
            }
            (a, b) if a == b => a.clone(),
            _ => return None,
        })
    }
}

impl Css for Clip {
    fn compute(&self, cx: &Context) -> Self {
        Self(self.0.as_ref().map(|s| s.compute(cx)))
    }
    fn write(&self, w: &mut Writer) {
        let Some(s) = &self.0 else {
            return w.text("auto");
        };
        w.text("rect(");
        w.list(&[&s.top, &s.right, &s.bottom, &s.left], ", ", |w, l| {
            l.write(w)
        });
        w.text(")");
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Self(Some(self.0.as_ref()?.lerp(to.0.as_ref()?, t)?)))
    }
}

/// `rect()` also without commas, as it was written long ago.
pub(crate) fn clip(p: &mut Parser) -> Option<Clip> {
    if p.ident("auto") {
        return Some(Clip(None));
    }
    let mut inner = p.function("rect")?;
    let p = &mut inner;
    let mut commas = 0;
    let mut sides = vec![];
    for n in 0..4 {
        if n > 0 && p.comma() {
            commas += 1;
        }
        sides.push(LengthOrAuto::read(p, LENGTH)?);
    }
    let [top, right, bottom, left] = sides.try_into().ok()?;
    (p.at_end() && matches!(commas, 0 | 3)).then_some(Clip(Some(Sides {
        top,
        right,
        bottom,
        left,
    })))
}

impl Css for ClipPath {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Shape(s, b) => Self::Shape(Arc::new(s.compute(cx)), *b),
            c => c.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        match self {
            Self::None => w.text("none"),
            Self::Url(u) => u.write(w),
            Self::Box(b) => b.write(w),
            Self::Shape(s, b) => {
                s.write(w);
                if *b != BackgroundBox::BorderBox {
                    w.text(" ");
                    b.write(w);
                }
            }
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Shape(a, b), Self::Shape(c, d)) if b == d => {
                Some(Self::Shape(Arc::new(a.lerp(c, t)?), *b))
            }
            _ => None,
        }
    }
}

pub(crate) fn clip_path(p: &mut Parser) -> Option<ClipPath> {
    if p.ident("none") {
        return Some(ClipPath::None);
    }
    if let Some(u) = p.url() {
        return Some(ClipPath::Url(u));
    }
    let (mut shape, mut area) = (None, None);
    p.any_order(2, |p, n| match n {
        0 => p.shape().map(|s| shape = Some(s)).is_some(),
        _ => match p.keyword(BackgroundBox::from_keyword) {
            Some(BackgroundBox::Text | BackgroundBox::NoClip | BackgroundBox::BorderArea)
            | None => false,
            Some(b) => {
                area = Some(b);
                true
            }
        },
    });
    match (shape, area) {
        (Some(s), b) => Some(ClipPath::Shape(
            Arc::new(s),
            b.unwrap_or(BackgroundBox::BorderBox),
        )),
        (None, Some(b)) => Some(ClipPath::Box(b)),
        (None, None) => None,
    }
}

impl Parser<'_> {
    /// From one to four values, for the four sides.
    pub fn sides<T: Clone>(
        &mut self,
        mut f: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Sides<T>> {
        let top = f(self)?;
        let right = self.attempt(&mut f).unwrap_or_else(|| top.clone());
        let bottom = self.attempt(&mut f);
        let left = if bottom.is_some() {
            self.attempt(&mut f)
        } else {
            None
        };
        Some(Sides {
            bottom: bottom.unwrap_or_else(|| top.clone()),
            left: left.unwrap_or_else(|| right.clone()),
            top,
            right,
        })
    }

    pub fn radii(&mut self) -> Option<Corners<(Length, Length)>> {
        let h = self.sides(|p| p.length(POSITIVE_PERCENT))?;
        let v = if self.delim('/') {
            self.sides(|p| p.length(POSITIVE_PERCENT))?
        } else {
            h.clone()
        };
        Some(Corners {
            top_left: (h.top, v.top),
            top_right: (h.right, v.right),
            bottom_right: (h.bottom, v.bottom),
            bottom_left: (h.left, v.left),
        })
    }

    fn shape(&mut self) -> Option<BasicShape> {
        self.attempt(|p| {
            let (name, mut inner) = p.any_function()?;
            let p = &mut inner;
            let radius = |p: &mut Self| match p.one_of(&["closest-side", "farthest-side"]) {
                Some(0) => Some(ShapeRadius::ClosestSide),
                Some(_) => Some(ShapeRadius::FarthestSide),
                None => p.length(POSITIVE_PERCENT).map(ShapeRadius::Length),
            };
            let at = |p: &mut Self| {
                if p.ident("at") {
                    p.position(false).map(Some)
                } else {
                    Some(None)
                }
            };
            let rule = |p: &mut Self| {
                p.attempt(|p| {
                    let r = p.keyword(FillRule::from_keyword)?;
                    p.comma().then_some(r)
                })
                .unwrap_or_default()
            };
            let round = |p: &mut Self| {
                if p.ident("round") {
                    p.radii()
                } else {
                    Some(Corners::default())
                }
            };
            let shape = match &*name.to_ascii_lowercase() {
                "inset" => BasicShape::Inset(p.sides(|p| p.length(LENGTH_PERCENT))?, round(p)?),
                "rect" => {
                    let edge = |p: &mut Self, end: f32| {
                        if p.ident("auto") {
                            Some(Length::percent(end))
                        } else {
                            p.length(LENGTH_PERCENT)
                        }
                    };
                    let (top, right) = (edge(p, 0.0)?, edge(p, 1.0)?);
                    let (bottom, left) = (edge(p, 1.0)?, edge(p, 0.0)?);
                    let (right, bottom) = (right.mirrored(), bottom.mirrored());
                    BasicShape::Inset(
                        Sides {
                            top,
                            right,
                            bottom,
                            left,
                        },
                        round(p)?,
                    )
                }
                "xywh" => {
                    let (x, y) = (p.length(LENGTH_PERCENT)?, p.length(LENGTH_PERCENT)?);
                    let (w, h) = (p.length(POSITIVE_PERCENT)?, p.length(POSITIVE_PERCENT)?);
                    let right = x.combine(1.0, &w, 1.0).mirrored();
                    let bottom = y.combine(1.0, &h, 1.0).mirrored();
                    BasicShape::Inset(
                        Sides {
                            top: y,
                            right,
                            bottom,
                            left: x,
                        },
                        round(p)?,
                    )
                }
                "circle" => BasicShape::Circle(radius(p).unwrap_or_default(), at(p)?),
                "ellipse" => match radius(p) {
                    Some(a) => {
                        let b = radius(p).unwrap_or_else(|| a.clone());
                        BasicShape::Ellipse(a, b, at(p)?)
                    }
                    None => BasicShape::Ellipse(Default::default(), Default::default(), at(p)?),
                },
                "polygon" => {
                    let r = rule(p);
                    BasicShape::Polygon(
                        r,
                        p.list(|p| Some((p.length(LENGTH_PERCENT)?, p.length(LENGTH_PERCENT)?)))?,
                    )
                }
                "path" => {
                    let r = rule(p);
                    let d = p.string()?;
                    if d.trim().is_empty() {
                        return None;
                    }
                    BasicShape::Path(r, d.into())
                }
                _ => return None,
            };
            p.at_end().then_some(shape)
        })
    }
}

// ---------------------------------------------------------------------------------------------- shadows and filters

impl Css for Shadow {
    fn compute(&self, cx: &Context) -> Self {
        Self {
            x: self.x.compute(cx),
            y: self.y.compute(cx),
            blur: self.blur.compute(cx),
            spread: self.spread.compute(cx),
            color: self.color.compute(cx),
            inset: self.inset,
        }
    }
    fn write(&self, w: &mut Writer) {
        let zero = |l: &Length| *l == Length::ZERO;
        // As it is declared, without what would be there anyway.
        if w.current.is_none() && zero(&self.spread) {
            self.write_short(w);
        } else {
            self.write_text(w);
            w.text(" ");
            self.spread.write(w);
        }
        if self.inset {
            w.text(" inset");
        }
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        (self.inset == to.inset).then_some(())?;
        Some(Self {
            x: self.x.lerp(&to.x, t)?,
            y: self.y.lerp(&to.y, t)?,
            blur: self.blur.lerp(&to.blur, t)?.at_least_zero(),
            spread: self.spread.lerp(&to.spread, t)?,
            color: self.color.lerp(&to.color, t)?,
            inset: self.inset,
        })
    }
}

impl Shadow {
    fn write_short(&self, w: &mut Writer) {
        if !self.color.is_current() {
            self.color.write(w);
            w.text(" ");
        }
        self.x.write(w);
        w.text(" ");
        self.y.write(w);
        if self.blur != Length::ZERO {
            w.text(" ");
            self.blur.write(w);
        }
    }
    pub(crate) fn write_text(&self, w: &mut Writer) {
        self.color.write(w);
        for l in [&self.x, &self.y, &self.blur] {
            w.text(" ");
            l.write(w);
        }
    }
    fn nothing(inset: bool) -> Self {
        Self {
            x: Length::ZERO,
            y: Length::ZERO,
            blur: Length::ZERO,
            spread: Length::ZERO,
            color: Color::TRANSPARENT,
            inset,
        }
    }
}

/// The shorter list is completed with shadows that are not seen.
pub(crate) fn lerp_shadows(a: &[Shadow], b: &[Shadow], t: f32) -> Option<Vec<Shadow>> {
    (0..a.len().max(b.len()))
        .map(|n| match (a.get(n), b.get(n)) {
            (Some(a), Some(b)) => a.lerp(b, t),
            (Some(a), None) => a.lerp(&Shadow::nothing(a.inset), t),
            (None, Some(b)) => Shadow::nothing(b.inset).lerp(b, t),
            (None, None) => None,
        })
        .collect()
}

pub(crate) fn shadow(p: &mut Parser, text: bool) -> Option<Shadow> {
    let mut s = Shadow {
        color: Color::CURRENT,
        ..Shadow::nothing(false)
    };
    let mut lengths = false;
    p.any_order(3, |p, n| match n {
        0 => p.color().map(|c| s.color = c).is_some(),
        1 => {
            let read = p.attempt(|p| {
                s.x = p.length(LENGTH)?;
                s.y = p.length(LENGTH)?;
                if let Some(b) = p.length(LENGTH) {
                    // Read as any other to refuse the whole if it is negative.
                    if b.as_px().is_some_and(|v| v < 0.0)
                        || matches!(b.0, crate::values::Repr::Unit(v, _) if v < 0.0)
                    {
                        return None;
                    }
                    s.blur = b;
                    if !text && let Some(l) = p.length(LENGTH) {
                        s.spread = l;
                    }
                }
                Some(())
            });
            lengths = read.is_some();
            lengths
        }
        _ if !text && p.ident("inset") => {
            s.inset = true;
            true
        }
        _ => false,
    });
    lengths.then_some(s)
}

impl Css for Filter {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Blur(l) => Self::Blur(l.compute(cx)),
            Self::DropShadow(s) => Self::DropShadow(s.compute(cx)),
            f => f.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        let (name, v) = match self {
            Self::Blur(l) => {
                w.text("blur(");
                l.write(w);
                return w.text(")");
            }
            Self::DropShadow(s) => {
                w.text("drop-shadow(");
                s.write_text(w);
                return w.text(")");
            }
            Self::Url(u) => return u.write(w),
            Self::HueRotate(v) => {
                w.text("hue-rotate(");
                w.number(*v);
                return w.text("deg)");
            }
            Self::Brightness(v) => ("brightness", v),
            Self::Contrast(v) => ("contrast", v),
            Self::Grayscale(v) => ("grayscale", v),
            Self::Invert(v) => ("invert", v),
            Self::Opacity(v) => ("opacity", v),
            Self::Saturate(v) => ("saturate", v),
            Self::Sepia(v) => ("sepia", v),
        };
        w.text(name);
        w.text("(");
        w.number(*v);
        w.text(")");
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let up = |a: &f32, b: &f32| between(*a, *b, t).max(0.0);
        let unit = |a: &f32, b: &f32| between(*a, *b, t).clamp(0.0, 1.0);
        Some(match (self, to) {
            (Self::Blur(a), Self::Blur(b)) => Self::Blur(a.lerp(b, t)?.at_least_zero()),
            (Self::Brightness(a), Self::Brightness(b)) => Self::Brightness(up(a, b)),
            (Self::Contrast(a), Self::Contrast(b)) => Self::Contrast(up(a, b)),
            (Self::Grayscale(a), Self::Grayscale(b)) => Self::Grayscale(unit(a, b)),
            (Self::HueRotate(a), Self::HueRotate(b)) => Self::HueRotate(between(*a, *b, t)),
            (Self::Invert(a), Self::Invert(b)) => Self::Invert(unit(a, b)),
            (Self::Opacity(a), Self::Opacity(b)) => Self::Opacity(unit(a, b)),
            (Self::Saturate(a), Self::Saturate(b)) => Self::Saturate(up(a, b)),
            (Self::Sepia(a), Self::Sepia(b)) => Self::Sepia(unit(a, b)),
            (Self::DropShadow(a), Self::DropShadow(b)) => Self::DropShadow(a.lerp(b, t)?),
            _ => return None,
        })
    }
}

impl Filter {
    /// The same one, doing nothing.
    pub(crate) fn neutral(&self) -> Option<Self> {
        Some(match self {
            Self::Blur(_) => Self::Blur(Length::ZERO),
            Self::Brightness(_) => Self::Brightness(1.0),
            Self::Contrast(_) => Self::Contrast(1.0),
            Self::Grayscale(_) => Self::Grayscale(0.0),
            Self::HueRotate(_) => Self::HueRotate(0.0),
            Self::Invert(_) => Self::Invert(0.0),
            Self::Opacity(_) => Self::Opacity(1.0),
            Self::Saturate(_) => Self::Saturate(1.0),
            Self::Sepia(_) => Self::Sepia(0.0),
            Self::DropShadow(_) => Self::DropShadow(Shadow::nothing(false)),
            Self::Url(_) => return None,
        })
    }
}

pub(crate) fn filter(p: &mut Parser) -> Option<Filter> {
    if let Some(u) = p.url() {
        return Some(Filter::Url(u));
    }
    let (name, mut inner) = p.any_function()?;
    let p = &mut inner;
    let amount = |p: &mut Parser, max: f32| {
        if p.at_end() {
            Some(1.0)
        } else {
            p.number_or_percentage(0.0).map(|v| v.min(max))
        }
    };
    let f = match &*name.to_ascii_lowercase() {
        "blur" if p.at_end() => Filter::Blur(Length::ZERO),
        "blur" => Filter::Blur(p.length(POSITIVE)?),
        "brightness" => Filter::Brightness(amount(p, f32::MAX)?),
        "contrast" => Filter::Contrast(amount(p, f32::MAX)?),
        "grayscale" => Filter::Grayscale(amount(p, 1.0)?),
        "hue-rotate" if p.at_end() => Filter::HueRotate(0.0),
        "hue-rotate" => Filter::HueRotate(p.angle(true)?),
        "invert" => Filter::Invert(amount(p, 1.0)?),
        "opacity" => Filter::Opacity(amount(p, 1.0)?),
        "saturate" => Filter::Saturate(amount(p, f32::MAX)?),
        "sepia" => Filter::Sepia(amount(p, 1.0)?),
        "drop-shadow" => Filter::DropShadow(shadow(p, true)?),
        _ => return None,
    };
    p.at_end().then_some(f)
}

// ---------------------------------------------------------------------------------------------- transformations

impl Css for TransformOp {
    fn compute(&self, cx: &Context) -> Self {
        match self {
            Self::Translate(x, y, z) => {
                Self::Translate(x.compute(cx), y.compute(cx), z.compute(cx))
            }
            Self::Perspective(Some(l)) => Self::Perspective(Some(l.compute(cx))),
            t => t.clone(),
        }
    }
    fn write(&self, w: &mut Writer) {
        self.write_as("", w);
    }
    fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Translate(a, b, c), Self::Translate(x, y, z)) => {
                Self::Translate(a.lerp(x, t)?, b.lerp(y, t)?, c.lerp(z, t)?)
            }
            (Self::Scale(a, b, c), Self::Scale(x, y, z)) => {
                Self::Scale(between(*a, *x, t), between(*b, *y, t), between(*c, *z, t))
            }
            (Self::Rotate(a, x), Self::Rotate(b, y)) if a == b => {
                Self::Rotate(*a, between(*x, *y, t))
            }
            (Self::Skew(a, b), Self::Skew(x, y)) => {
                Self::Skew(between(*a, *x, t), between(*b, *y, t))
            }
            (a, b) if a == b => a.clone(),
            _ => return None,
        })
    }
}

impl TransformOp {
    /// With the function it was written with, or `""` for the one that says it best.
    pub(crate) fn write_as(&self, name: &str, w: &mut Writer) {
        let one = |w: &mut Writer, v: &dyn Fn(&mut Writer)| {
            w.text(name);
            w.text("(");
            v(w);
            w.text(")");
        };
        let degrees = |v: f32| {
            move |w: &mut Writer| {
                w.number(v);
                w.text("deg");
            }
        };
        match (self, name) {
            (Self::Translate(x, _, _), "translateX") => return one(w, &|w| x.write(w)),
            (Self::Translate(_, y, _), "translateY") => return one(w, &|w| y.write(w)),
            (Self::Translate(_, _, z), "translateZ") => return one(w, &|w| z.write(w)),
            (Self::Scale(x, _, _), "scalex") => return one(w, &|w| w.number(*x)),
            (Self::Scale(_, y, _), "scaley") => return one(w, &|w| w.number(*y)),
            (Self::Scale(_, _, z), "scalez") => return one(w, &|w| w.number(*z)),
            (Self::Rotate(_, a), "rotateX" | "rotateY" | "rotateZ") => return one(w, &degrees(*a)),
            (Self::Skew(x, _), "skewx") => return one(w, &degrees(*x)),
            (Self::Skew(_, y), "skewy") => return one(w, &degrees(*y)),
            _ => {}
        }
        match self {
            Self::Translate(x, y, z) => {
                let flat = name != "translate3d" && z.is_zero();
                w.text(if flat { "translate(" } else { "translate3d(" });
                x.write(w);
                if !flat || *y != Length::ZERO {
                    w.text(", ");
                    y.write(w);
                }
                if !flat {
                    w.text(", ");
                    z.write(w);
                }
            }
            Self::Scale(x, y, z) => {
                let flat = name != "scale3d" && *z == 1.0;
                w.text(if flat { "scale(" } else { "scale3d(" });
                w.number(*x);
                if !flat || x != y {
                    w.text(", ");
                    w.number(*y);
                }
                if !flat {
                    w.text(", ");
                    w.number(*z);
                }
            }
            Self::Rotate(axis, a) => {
                if name != "rotate3d" && *axis == [0.0, 0.0, 1.0] {
                    w.text("rotate(");
                } else {
                    w.text("rotate3d(");
                    for v in axis {
                        w.number(*v);
                        w.text(", ");
                    }
                }
                w.number(*a);
                w.text("deg");
            }
            Self::Skew(x, y) => {
                w.text("skew(");
                w.number(*x);
                w.text("deg");
                if *y != 0.0 {
                    w.text(", ");
                    w.number(*y);
                    w.text("deg");
                }
            }
            Self::Matrix(m) => {
                w.text("matrix(");
                w.list(m, ", ", |w, v| w.number(*v));
            }
            Self::Matrix3d(m) => {
                w.text("matrix3d(");
                w.list(&m[..], ", ", |w, v| w.number(*v));
            }
            Self::Perspective(l) => {
                w.text("perspective(");
                match l {
                    Some(l) => l.write(w),
                    None => w.text("none"),
                }
            }
        }
        w.text(")");
    }
}

pub(crate) fn transform(p: &mut Parser) -> Option<Transforms> {
    if p.ident("none") {
        return Some(Transforms::default());
    }
    let (ops, names) = p.many(transform_function)?.into_iter().unzip();
    Some(Transforms(ops, names))
}

fn transform_function(p: &mut Parser) -> Option<(TransformOp, &'static str)> {
    /// With the case browsers write them.
    const NAMES: &[&str] = &[
        "translateX",
        "translateY",
        "translateZ",
        "translate3d",
        "scalex",
        "scaley",
        "scalez",
        "scale3d",
        "rotateX",
        "rotateY",
        "rotateZ",
        "rotate3d",
        "skewx",
        "skewy",
    ];
    use TransformOp::*;
    const ZERO: Length = Length::ZERO;
    let (name, mut inner) = p.any_function()?;
    let p = &mut inner;
    let second = |p: &mut Parser, f: &dyn Fn(&mut Parser) -> Option<f32>, other: f32| {
        if p.comma() { f(p) } else { Some(other) }
    };
    let number = |p: &mut Parser| p.number_or_percentage(f32::MIN);
    let angle = |p: &mut Parser| p.angle(true);
    fn numbers<const N: usize>(p: &mut Parser) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for (n, o) in out.iter_mut().enumerate() {
            if n > 0 && !p.comma() {
                return None;
            }
            *o = p.number(f32::MIN)?;
        }
        Some(out)
    }
    let op = match &*name.to_ascii_lowercase() {
        "matrix" => Matrix(numbers(p)?),
        "matrix3d" => Matrix3d(Box::new(numbers(p)?)),
        "translate" => {
            let x = p.length(LENGTH_PERCENT)?;
            Translate(
                x,
                if p.comma() {
                    p.length(LENGTH_PERCENT)?
                } else {
                    ZERO
                },
                ZERO,
            )
        }
        "translatex" => Translate(p.length(LENGTH_PERCENT)?, ZERO, ZERO),
        "translatey" => Translate(ZERO, p.length(LENGTH_PERCENT)?, ZERO),
        "translatez" => Translate(ZERO, ZERO, p.length(LENGTH)?),
        "translate3d" => {
            let x = p.length(LENGTH_PERCENT)?;
            p.comma().then_some(())?;
            let y = p.length(LENGTH_PERCENT)?;
            p.comma().then_some(())?;
            Translate(x, y, p.length(LENGTH)?)
        }
        "scale" => {
            let x = number(p)?;
            Scale(x, second(p, &number, x)?, 1.0)
        }
        "scalex" => Scale(number(p)?, 1.0, 1.0),
        "scaley" => Scale(1.0, number(p)?, 1.0),
        "scalez" => Scale(1.0, 1.0, number(p)?),
        "scale3d" => {
            let x = number(p)?;
            p.comma().then_some(())?;
            let y = number(p)?;
            p.comma().then_some(())?;
            Scale(x, y, number(p)?)
        }
        "rotate" | "rotatez" => Rotate([0.0, 0.0, 1.0], angle(p)?),
        "rotatex" => Rotate([1.0, 0.0, 0.0], angle(p)?),
        "rotatey" => Rotate([0.0, 1.0, 0.0], angle(p)?),
        "rotate3d" => {
            let axis = numbers::<3>(p)?;
            p.comma().then_some(())?;
            Rotate(axis, angle(p)?)
        }
        "skew" => Skew(angle(p)?, second(p, &angle, 0.0)?),
        "skewx" => Skew(angle(p)?, 0.0),
        "skewy" => Skew(0.0, angle(p)?),
        "perspective" if p.ident("none") => Perspective(None),
        "perspective" => Perspective(Some(p.length(POSITIVE).or_else(|| p.old_perspective())?)),
        _ => return None,
    };
    let written = NAMES.iter().find(|n| n.eq_ignore_ascii_case(name));
    p.at_end()
        .then_some((op, written.copied().unwrap_or_default()))
}

/// By columns, as in `matrix3d()`.
pub(crate) type Matrix4 = [f32; 16];

pub(crate) const IDENTITY: Matrix4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// First `b` and then `a`.
pub(crate) fn multiply(a: &Matrix4, b: &Matrix4) -> Matrix4 {
    std::array::from_fn(|n| {
        let (column, row) = (n / 4, n % 4);
        (0..4).map(|k| a[k * 4 + row] * b[column * 4 + k]).sum()
    })
}

fn translation(x: f32, y: f32, z: f32) -> Matrix4 {
    let mut m = IDENTITY;
    (m[12], m[13], m[14]) = (x, y, z);
    m
}

fn rotation([x, y, z]: [f32; 3], degrees: f32) -> Matrix4 {
    let l = (x * x + y * y + z * z).sqrt();
    if l == 0.0 {
        return IDENTITY;
    }
    let (x, y, z) = (x / l, y / l, z / l);
    // The quarter turns, exact: if not, letters and lines come out blurred.
    let (s, c) = match degrees.rem_euclid(360.0) {
        0.0 => (0.0, 1.0),
        90.0 => (1.0, 0.0),
        180.0 => (0.0, -1.0),
        270.0 => (-1.0, 0.0),
        d => d.to_radians().sin_cos(),
    };
    let k = 1.0 - c;
    [
        x * x * k + c,
        y * x * k + z * s,
        z * x * k - y * s,
        0.0,
        x * y * k - z * s,
        y * y * k + c,
        z * y * k + x * s,
        0.0,
        x * z * k + y * s,
        y * z * k - x * s,
        z * z * k + c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

impl TransformOp {
    /// The percentages, of the size of the box.
    pub fn matrix(&self, width: f32, height: f32) -> [f32; 16] {
        let mut m = IDENTITY;
        match self {
            Self::Translate(x, y, z) => {
                m = translation(x.resolve(width), y.resolve(height), z.resolve(0.0))
            }
            Self::Scale(x, y, z) => (m[0], m[5], m[10]) = (*x, *y, *z),
            Self::Rotate(axis, a) => m = rotation(*axis, *a),
            Self::Skew(x, y) => (m[4], m[1]) = (x.to_radians().tan(), y.to_radians().tan()),
            Self::Matrix([a, b, c, d, e, f]) => {
                (m[0], m[1], m[4], m[5], m[12], m[13]) = (*a, *b, *c, *d, *e, *f);
            }
            Self::Matrix3d(v) => m = **v,
            Self::Perspective(Some(l)) => m[11] = -1.0 / l.resolve(0.0).max(1.0),
            Self::Perspective(None) => {}
        }
        m
    }
}

impl Effects {
    /// All that moves the box (`translate`, `rotate`, `scale` and `transform`), around its origin, for a box of this
    /// size with its corner at 0, 0. By columns, as `matrix3d()`. `None` if it does not move.
    pub fn matrix(&self, width: f32, height: f32) -> Option<[f32; 16]> {
        let still = self.transform.is_empty()
            && self.translate.is_none()
            && self.rotate.is_none()
            && self.scale.is_none();
        if still {
            return None;
        }
        let o = &self.transform_origin;
        let (x, y, z) = (o.0.resolve(width), o.1.resolve(height), o.2.resolve(0.0));
        let mut m = translation(x, y, z);
        let mut add = |op: TransformOp| m = multiply(&m, &op.matrix(width, height));
        if let Some((x, y, z)) = self.translate.clone() {
            add(TransformOp::Translate(x, y, z));
        }
        if let Some((axis, a)) = self.rotate {
            add(TransformOp::Rotate(axis, a));
        }
        if let Some([x, y, z]) = self.scale {
            add(TransformOp::Scale(x, y, z));
        }
        self.transform.iter().for_each(|t| add(t.clone()));
        Some(multiply(&m, &translation(-x, -y, -z)))
    }

    /// The same, seen from the front: `[a, b, c, d, e, f]` of `matrix()`.
    pub fn matrix_2d(&self, width: f32, height: f32) -> Option<[f32; 6]> {
        self.matrix(width, height)
            .map(|m| [m[0], m[1], m[4], m[5], m[12], m[13]])
    }
}

/// `transform` once it is computed for scripts: only one matrix.
pub(crate) fn write_matrix(m: &Matrix4, w: &mut Writer) {
    let flat =
        [2, 3, 6, 7, 8, 9, 11, 14].iter().all(|n| m[*n] == 0.0) && m[10] == 1.0 && m[15] == 1.0;
    if flat {
        TransformOp::Matrix([m[0], m[1], m[4], m[5], m[12], m[13]]).write(w);
    } else {
        TransformOp::Matrix3d(Box::new(*m)).write(w);
    }
}

pub(crate) fn easing(p: &mut Parser) -> Option<Easing> {
    if let Some(e) = p.keyword(|k| {
        Some(match k {
            "ease" => Easing::EASE,
            "linear" => Easing::Linear(Arc::new([(0.0, 0.0), (1.0, 1.0)])),
            "ease-in" => Easing::Cubic([0.42, 0.0, 1.0, 1.0]),
            "ease-out" => Easing::Cubic([0.0, 0.0, 0.58, 1.0]),
            "ease-in-out" => Easing::Cubic([0.42, 0.0, 0.58, 1.0]),
            "step-start" => Easing::Steps(1, StepPosition::JumpStart),
            "step-end" => Easing::Steps(1, StepPosition::JumpEnd),
            _ => return None,
        })
    }) {
        return Some(e);
    }
    p.attempt(|p| {
        let (name, mut inner) = p.any_function()?;
        let p = &mut inner;
        let e = match &*name.to_ascii_lowercase() {
            "cubic-bezier" => {
                let mut n = 0;
                let v = p.list(|p| {
                    n += 1;
                    if n % 2 == 0 {
                        return p.number(f32::MIN);
                    }
                    // What is calculated is brought to the range, and what is written out of it is wrong.
                    if matches!(p.peek(), Some(crate::tokens::Token::Function(_))) {
                        return p
                            .calc_number(crate::calc::Kind::Number)
                            .map(|x| x.clamp(0.0, 1.0));
                    }
                    p.number(0.0).filter(|x| *x <= 1.0)
                })?;
                Easing::Cubic(v.try_into().ok()?)
            }
            "steps" => {
                let n = p.integer(1)?;
                let at = if p.comma() {
                    p.keyword(StepPosition::from_keyword)?
                } else {
                    StepPosition::JumpEnd
                };
                if at == StepPosition::JumpNone && n < 2 {
                    return None;
                }
                Easing::Steps(n as u32, at)
            }
            "linear" => {
                let mut points: Vec<(Option<f32>, f32)> = vec![];
                p.list(|p| {
                    // One or two places, all before or all after.
                    let places = |p: &mut Parser| {
                        let first = p.percentage(f32::MIN, f32::MAX);
                        (first, first.and_then(|_| p.percentage(f32::MIN, f32::MAX)))
                    };
                    let mut at = places(p);
                    let v = p.number(f32::MIN)?;
                    if at.0.is_none() {
                        at = places(p);
                    }
                    points.push((at.0, v));
                    if at.1.is_some() {
                        points.push((at.1, v));
                    }
                    Some(())
                })?;
                if points.len() < 2 {
                    return None;
                }
                Easing::Linear(fill_points(&mut points).into())
            }
            _ => return None,
        };
        p.at_end().then_some(e)
    })
}

/// The points without a place go at equal distances, and none goes backwards.
fn fill_points(points: &mut [(Option<f32>, f32)]) -> Vec<(f32, f32)> {
    let last = points.len() - 1;
    points[0].0.get_or_insert(0.0);
    points[last].0.get_or_insert(1.0);
    let mut most = f32::MIN;
    for p in points.iter_mut() {
        if let Some(v) = &mut p.0 {
            *v = v.max(most);
            most = *v;
        }
    }
    let mut n = 0;
    while n < points.len() {
        if points[n].0.is_none() {
            let end = (n..points.len())
                .find(|&k| points[k].0.is_some())
                .unwrap_or(last);
            let (from, to) = (points[n - 1].0.unwrap_or(0.0), points[end].0.unwrap_or(1.0));
            let steps = (end - n + 1) as f32;
            for (k, p) in points[n..end].iter_mut().enumerate() {
                p.0 = Some(from + (to - from) * (k + 1) as f32 / steps);
            }
            n = end;
        }
        n += 1;
    }
    points.iter().map(|p| (p.0.unwrap_or(0.0), p.1)).collect()
}

impl Css for Easing {
    fn write(&self, w: &mut Writer) {
        match self {
            Self::Cubic(v) => {
                let named = [
                    ("ease", [0.25, 0.1, 0.25, 1.0]),
                    ("ease-in", [0.42, 0.0, 1.0, 1.0]),
                    ("ease-out", [0.0, 0.0, 0.58, 1.0]),
                    ("ease-in-out", [0.42, 0.0, 0.58, 1.0]),
                ];
                if let Some(n) = named.iter().find(|n| n.1 == *v) {
                    return w.text(n.0);
                }
                w.text("cubic-bezier(");
                w.list(v, ", ", |w, v| w.number(*v));
                w.text(")");
            }
            Self::Steps(n, at) => {
                w.text(&format!("steps({n}"));
                match at {
                    StepPosition::JumpEnd => {}
                    StepPosition::JumpStart => w.text(", start"),
                    at => {
                        w.text(", ");
                        w.text(at.keyword());
                    }
                }
                w.text(")");
            }
            Self::Linear(points) if points[..] == [(0.0, 0.0), (1.0, 1.0)] => w.text("linear"),
            Self::Linear(points) => {
                w.text("linear(");
                w.list(points, ", ", |w, p| {
                    w.number(p.1);
                    w.text(" ");
                    w.number(p.0 * 100.0);
                    w.text("%");
                });
                w.text(")");
            }
        }
    }
}
