//! A computed style as text: `getComputedStyle()`.
use crate::css::Writer;
use crate::declaration::{Property, join, lookup};
use crate::images::write_matrix;
use crate::properties::Id;
use crate::style::{ComputedStyle, LineHeight};

impl ComputedStyle {
    /// The value of a property or of a shorthand, with its colors resolved. Percentages stay as such: what a script
    /// expects of `width`, `height`, `top` or the margins of something that has a box is its size, and that is for
    /// layout to say. `None` if there is no such property.
    pub fn property(&self, name: &str) -> Option<String> {
        self.property_with_size(name, (0.0, 0.0))
    }

    /// `size` is the one of the border box: `transform` comes out as a matrix, and the origins in pixels if it is
    /// not nothing.
    pub fn property_with_size(&self, name: &str, size: (f32, f32)) -> Option<String> {
        let (longhand, shorthand) = lookup(name);
        if let Some(p) = longhand {
            return match p {
                Property::Custom(n) => self.custom.get(&n).map(str::to_owned),
                p => Some(self.longhand(&p, size)),
            };
        }
        let s = shorthand?;
        let mut texts: Vec<String> = s.parts.iter().map(|p| self.longhand(p, size)).collect();
        // The color of a line is not worth saying if it is the one of the text.
        if s.name == "text-decoration" && self.content.decoration.color.is_current() {
            for (p, t) in s.parts.iter().zip(&mut texts) {
                if p.any_id() == Id::TextDecorationColor {
                    *t = "currentcolor".into();
                }
            }
        }
        Some(join(s, &texts).unwrap_or_default())
    }

    /// The names of all of them, as `getComputedStyle()` lists them.
    pub fn property_names() -> impl Iterator<Item = &'static str> {
        Id::ALL.iter().map(|id| id.name())
    }

    fn longhand(&self, p: &Property, size: (f32, f32)) -> String {
        let id = match p.logical() {
            Some(l) => l.resolve(self.text.writing_mode, self.text.direction),
            None => p.any_id(),
        };
        let mut w = Writer {
            current: Some(
                self.text
                    .color
                    .absolute(&crate::color::Absolute::BLACK, self.text.dark),
            ),
            ..Default::default()
        };
        match id {
            Id::Transform if !self.effects.transform.is_empty() => {
                let m = self
                    .effects
                    .transform
                    .iter()
                    .fold(crate::images::IDENTITY, |m, op| {
                        crate::images::multiply(&m, &op.matrix(size.0, size.1))
                    });
                write_matrix(&m, &mut w);
            }
            Id::PerspectiveOrigin | Id::TransformOrigin if size != (0.0, 0.0) => {
                let e = &self.effects;
                let (x, y, z) = if id == Id::TransformOrigin {
                    (
                        &e.transform_origin.0,
                        &e.transform_origin.1,
                        Some(&e.transform_origin.2),
                    )
                } else {
                    (&e.perspective_origin.x, &e.perspective_origin.y, None)
                };
                w.px(x.resolve(size.0));
                w.text(" ");
                w.px(y.resolve(size.1));
                if let Some(z) = z.filter(|z| !z.is_zero()) {
                    w.text(" ");
                    w.px(z.resolve(0.0));
                }
            }
            Id::LineHeight if let LineHeight::Number(n) = self.font.line_height => {
                w.px(n * self.font.size)
            }
            id => id.write(self, &mut w),
        }
        w.out
    }
}
