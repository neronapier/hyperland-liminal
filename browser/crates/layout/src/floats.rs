//! What floats inside a formatting context, in its coordinates.
use crate::reuse::{FloatsMemo, at_corner};
use lb_css::style::Clear;
use lb_gfx::{Point, Rect};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub type SharedFloats = Rc<RefCell<Floats>>;

pub struct Floats {
    /// With their margins, and whether it goes to the left.
    all: Vec<(Rect, bool)>,
    /// A float is never above the one before.
    top: f32,
    bottom: f32,
    /// The highest point that somebody has wanted to know about since it was set.
    asked: Cell<f32>,
}

/// What sums of fractions can be wrong by: two floats that share less than this are not one beside the other.
const LEAST: f32 = 0.02;

impl Default for Floats {
    fn default() -> Self {
        Self {
            all: vec![],
            top: 0.0,
            bottom: 0.0,
            asked: Cell::new(f32::INFINITY),
        }
    }
}

/// Where a block began to look.
pub struct Watch {
    asked: f32,
    count: usize,
    top: f32,
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn same(a: &(Rect, bool), b: &(Rect, bool)) -> bool {
    let (r, s) = (&a.0, &b.0);
    a.1 == b.1
        && close(r.x, s.x)
        && close(r.y, s.y)
        && close(r.width, s.width)
        && close(r.height, s.height)
}

impl Floats {
    fn ask(&self, y: f32) {
        self.asked.set(self.asked.get().min(y));
    }

    pub fn watch(&self) -> Watch {
        Watch {
            asked: self.asked.replace(f32::INFINITY),
            count: self.all.len(),
            top: self.top,
        }
    }

    /// What a block with its corner in `at` has seen and done since then. `None` if it is too much to remember.
    pub fn watched(&self, w: &Watch, at: Point) -> Option<FloatsMemo> {
        let asked = self.asked.get();
        self.ask(w.asked);
        let (before, added) = self.all.split_at(w.count);
        let seen = before
            .iter()
            .filter(|f| f.0.bottom() > asked)
            .map(|f| at_corner(f, at));
        let seen: Vec<_> = seen.take(33).collect();
        (seen.len() <= 32).then(|| FloatsMemo {
            asked: asked - at.y,
            seen,
            seen_top: (w.top > asked).then_some(w.top - at.y),
            added: added.iter().map(|f| at_corner(f, at)).collect(),
            top: self.top - at.y,
        })
    }

    /// If a block that saw that would now see the same, it does the same again.
    pub fn repeat(&mut self, m: &FloatsMemo, at: Point) -> bool {
        let asked = m.asked + at.y;
        let mut seen = m.seen.iter();
        let mut now = self.all.iter().filter(|f| f.0.bottom() > asked);
        if self.bottom > asked || !m.seen.is_empty() {
            loop {
                match (seen.next(), now.next()) {
                    (None, None) => break,
                    (Some(a), Some(b)) if same(a, &at_corner(b, at)) => {}
                    _ => return false,
                }
            }
        }
        let top = (self.top > asked).then_some(self.top - at.y);
        match (top, m.seen_top) {
            (None, None) => {}
            (Some(a), Some(b)) if close(a, b) => {}
            _ => return false,
        }
        self.ask(asked);
        for (r, left) in &m.added {
            let r = r.moved(at.x, at.y);
            self.bottom = self.bottom.max(r.bottom());
            self.all.push((r, *left));
            self.top = m.top + at.y;
        }
        true
    }

    /// If they are all above.
    pub fn passed(&self, y: f32) -> bool {
        self.ask(y);
        self.all.is_empty() || y >= self.bottom
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn bottom(&self) -> f32 {
        self.bottom
    }

    /// The free ends between `left` and `right` for something from `y` with this height.
    pub fn free(&self, y: f32, height: f32, left: f32, right: f32) -> (f32, f32) {
        self.ask(y);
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
        self.ask(y);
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
        self.ask(y);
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

    /// Below which height there are none on that side, if it is further down than `y`.
    pub fn clear(&self, side: Clear, rtl: bool, y: f32) -> Option<f32> {
        let (l, r) = match side {
            Clear::None => return None,
            Clear::Both => (true, true),
            Clear::Left => (true, false),
            Clear::Right => (false, true),
            Clear::InlineStart => (!rtl, rtl),
            Clear::InlineEnd => (rtl, !rtl),
        };
        self.ask(y);
        self.all
            .iter()
            .filter(|f| if f.1 { l } else { r })
            .map(|f| f.0.bottom())
            .filter(|b| *b > y)
            .reduce(f32::max)
    }
}
