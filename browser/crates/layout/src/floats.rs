//! What floats inside a formatting context, in its coordinates.
use lb_css::style::Clear;
use lb_gfx::{Point, Rect};
use std::{cell::RefCell, rc::Rc};

pub type SharedFloats = Rc<RefCell<Floats>>;

#[derive(Default)]
pub struct Floats {
    /// With their margins, and whether it goes to the left.
    all: Vec<(Rect, bool)>,
    /// A float is never above the one before.
    top: f32,
    bottom: f32,
}

/// What sums of fractions can be wrong by: two floats that share less than this are not one beside the other.
const LEAST: f32 = 0.02;

impl Floats {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn bottom(&self) -> f32 {
        self.bottom
    }

    /// The free ends between `left` and `right` for something from `y` with this height.
    pub fn free(&self, y: f32, height: f32, left: f32, right: f32) -> (f32, f32) {
        let (mut l, mut r) = (left, right);
        let from = y + LEAST;
        if from >= self.bottom {
            return (l, r);
        }
        let end = y + height.max(LEAST * 2.0) - LEAST;
        for (f, to_left) in &self.all {
            if f.y < end && f.bottom() > from && f.height > 0.0 {
                if *to_left {
                    l = l.max(f.right());
                } else {
                    r = r.min(f.x);
                }
            }
        }
        (l, r)
    }

    /// The next height from which there can be more room.
    pub fn next(&self, y: f32) -> Option<f32> {
        self.all
            .iter()
            .map(|f| f.0.bottom())
            .filter(|b| *b > y + LEAST)
            .reduce(f32::min)
    }

    /// Puts one of this size, as high as it fits from `y`. Returns its corner.
    pub fn place(
        &mut self,
        size: (f32, f32),
        y: f32,
        left: f32,
        right: f32,
        to_left: bool,
    ) -> Point {
        let mut y = y.max(self.top);
        loop {
            // Those on the other side can be further away than the edge of what contains it.
            let (l, r) = self.free(y, size.1, f32::MIN, f32::MAX);
            let fits = if to_left {
                let x = l.max(left);
                // With nothing before it, it goes there even if it sticks out.
                x + size.0 <= r + 0.01 && (x + size.0 <= right + 0.01 || l <= left)
            } else {
                let x = r.min(right) - size.0;
                x >= l - 0.01 && (x >= left - 0.01 || r >= right)
            };
            let (l, r) = (l.max(left), r.min(right));
            if fits {
                let x = if to_left { l } else { r - size.0 };
                let rect = Rect::new(x, y, size.0, size.1);
                self.all.push((rect, to_left));
                self.top = y;
                self.bottom = self.bottom.max(rect.bottom());
                return Point { x, y };
            }
            match self.next(y) {
                Some(n) => y = n,
                None => return Point { x: l, y },
            }
        }
    }

    /// Below which height there are none on that side.
    pub fn clear(&self, side: Clear, rtl: bool) -> Option<f32> {
        let (l, r) = match side {
            Clear::None => return None,
            Clear::Both => (true, true),
            Clear::Left => (true, false),
            Clear::Right => (false, true),
            Clear::InlineStart => (!rtl, rtl),
            Clear::InlineEnd => (rtl, !rtl),
        };
        self.all
            .iter()
            .filter(|f| if f.1 { l } else { r })
            .map(|f| f.0.bottom())
            .reduce(f32::max)
    }
}
