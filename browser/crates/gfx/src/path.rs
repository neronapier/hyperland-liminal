use crate::{Corners, Point, Rect, Transform};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Path {
    pub segments: Vec<Segment>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Stroke {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub miter_limit: f32,
    /// Lengths of what is drawn and what is not, one after the other. Empty: without gaps.
    pub dashes: Vec<f32>,
    pub dash_offset: f32,
}

impl Default for Stroke {
    fn default() -> Self {
        Self {
            width: 1.0,
            cap: Cap::Butt,
            join: Join::Miter,
            miter_limit: 4.0,
            dashes: vec![],
            dash_offset: 0.0,
        }
    }
}

/// How far from the curve its lines can be, in pixels.
const TOLERANCE: f32 = 0.08;
/// A page cannot ask for more pieces than this in one dashed line.
const MOST_DASHES: usize = 20_000;

fn p(x: f32, y: f32) -> Point {
    Point { x, y }
}
fn mix(a: Point, b: Point, t: f32) -> Point {
    p(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

impl Path {
    pub fn move_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::Move(p(x, y)));
    }
    pub fn line_to(&mut self, x: f32, y: f32) {
        self.segments.push(Segment::Line(p(x, y)));
    }
    pub fn cubic_to(&mut self, a: Point, b: Point, to: Point) {
        self.segments.push(Segment::Cubic(a, b, to));
    }
    pub fn close(&mut self) {
        self.segments.push(Segment::Close);
    }

    pub fn polygon(points: &[Point]) -> Self {
        let mut s: Vec<_> = points.iter().map(|q| Segment::Line(*q)).collect();
        if let Some(f) = points.first() {
            s[0] = Segment::Move(*f);
            s.push(Segment::Close);
        }
        Self { segments: s }
    }

    /// The same single closed outline, walked the other way.
    pub(crate) fn reversed(&self) -> Self {
        let mut s = Self::default();
        let end = |g: &Segment| match *g {
            Segment::Move(a) | Segment::Line(a) => Some(a),
            Segment::Quad(_, a) | Segment::Cubic(_, _, a) => Some(a),
            Segment::Close => None,
        };
        let drawn: Vec<&Segment> = self.segments.iter().filter(|g| end(g).is_some()).collect();
        if let Some(a) = drawn.last().and_then(|g| end(g)) {
            s.move_to(a.x, a.y);
        }
        for w in drawn.windows(2).rev() {
            let Some(to) = end(w[0]) else { continue };
            s.segments.push(match *w[1] {
                Segment::Quad(a, _) => Segment::Quad(a, to),
                Segment::Cubic(a, b, _) => Segment::Cubic(b, a, to),
                _ => Segment::Line(to),
            });
        }
        s.close();
        s
    }

    /// Clockwise from the end of the first corner.
    pub fn rounded(rect: Rect, corners: Corners) -> Self {
        // Distance of the control points that draws a quarter of a circle.
        const K: f32 = 1.0 - 0.552_284_8;
        let c = corners.fit(rect).0;
        let (l, t, r, b) = (rect.x, rect.y, rect.right(), rect.bottom());
        let mut s = Self::default();
        s.move_to(l + c[0].0, t);
        s.line_to(r - c[1].0, t);
        let corner = |s: &mut Self, (x, y): (f32, f32), a: Point, b: Point, to: Point| {
            if x > 0.0 && y > 0.0 {
                s.cubic_to(a, b, to);
            }
        };
        corner(
            &mut s,
            c[1],
            p(r - c[1].0 * K, t),
            p(r, t + c[1].1 * K),
            p(r, t + c[1].1),
        );
        s.line_to(r, b - c[2].1);
        corner(
            &mut s,
            c[2],
            p(r, b - c[2].1 * K),
            p(r - c[2].0 * K, b),
            p(r - c[2].0, b),
        );
        s.line_to(l + c[3].0, b);
        corner(
            &mut s,
            c[3],
            p(l + c[3].0 * K, b),
            p(l, b - c[3].1 * K),
            p(l, b - c[3].1),
        );
        s.line_to(l, t + c[0].1);
        corner(
            &mut s,
            c[0],
            p(l, t + c[0].1 * K),
            p(l + c[0].0 * K, t),
            p(l + c[0].0, t),
        );
        s.close();
        s
    }

    pub fn ellipse(center: Point, rx: f32, ry: f32) -> Self {
        let r = Rect::new(center.x - rx, center.y - ry, rx * 2.0, ry * 2.0);
        Self::rounded(r, Corners([(rx, ry); 4]))
    }

    /// The smallest rectangle with all its points, control ones included.
    pub fn bounds(&self) -> Rect {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut add = |p: Point| {
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        };
        for s in &self.segments {
            match *s {
                Segment::Move(p) | Segment::Line(p) => add(p),
                Segment::Quad(a, p) => [a, p].into_iter().for_each(&mut add),
                Segment::Cubic(a, b, p) => [a, b, p].into_iter().for_each(&mut add),
                Segment::Close => {}
            }
        }
        if b[0] > b[2] {
            return Rect::default();
        }
        Rect {
            x: b[0],
            y: b[1],
            width: b[2] - b[0],
            height: b[3] - b[1],
        }
    }

    pub fn transformed(&self, t: &Transform) -> Self {
        let f = |q: Point| t.apply(q);
        let segments = self.segments.iter().map(|s| match *s {
            Segment::Move(a) => Segment::Move(f(a)),
            Segment::Line(a) => Segment::Line(f(a)),
            Segment::Quad(a, b) => Segment::Quad(f(a), f(b)),
            Segment::Cubic(a, b, c) => Segment::Cubic(f(a), f(b), f(c)),
            Segment::Close => Segment::Close,
        });
        Self {
            segments: segments.collect(),
        }
    }

    /// Its lines, once transformed, as separate contours, and whether each one is closed.
    pub(crate) fn contours(&self, t: &Transform) -> Vec<(Vec<Point>, bool)> {
        let mut all: Vec<(Vec<Point>, bool)> = vec![];
        let mut now: Vec<Point> = vec![];
        let ok = |q: Point| q.x.is_finite() && q.y.is_finite();
        let steps = |d: f32| ((d / TOLERANCE).sqrt().ceil() as usize).clamp(1, 256);
        let flat =
            |a: Point, b: Point, c: Point| (a.x - 2.0 * b.x + c.x).hypot(a.y - 2.0 * b.y + c.y);
        for s in &self.segments {
            let last = now.last().copied();
            match *s {
                Segment::Move(a) => {
                    if now.len() > 1 {
                        all.push((std::mem::take(&mut now), false));
                    }
                    now.clear();
                    now.push(t.apply(a));
                }
                Segment::Line(a) => now.push(t.apply(a)),
                Segment::Quad(b, c) => {
                    let (b, c) = (t.apply(b), t.apply(c));
                    let a = last.unwrap_or(b);
                    if !ok(a) || !ok(b) || !ok(c) {
                        continue;
                    }
                    let n = steps(flat(a, b, c) / 4.0);
                    now.extend((1..=n).map(|i| {
                        let u = i as f32 / n as f32;
                        mix(mix(a, b, u), mix(b, c, u), u)
                    }));
                }
                Segment::Cubic(b, c, d) => {
                    let (b, c, d) = (t.apply(b), t.apply(c), t.apply(d));
                    let a = last.unwrap_or(b);
                    if !ok(a) || !ok(b) || !ok(c) || !ok(d) {
                        continue;
                    }
                    let n = steps(flat(a, b, c).max(flat(b, c, d)) * 0.75);
                    now.extend((1..=n).map(|i| {
                        let u = i as f32 / n as f32;
                        let (x, y, z) = (mix(a, b, u), mix(b, c, u), mix(c, d, u));
                        mix(mix(x, y, u), mix(y, z, u), u)
                    }));
                }
                Segment::Close => {
                    if let Some(first) = now.first().copied() {
                        all.push((std::mem::take(&mut now), true));
                        now.push(first);
                    }
                }
            }
        }
        if now.len() > 1 {
            all.push((now, false));
        }
        for (c, _) in &mut all {
            c.retain(|q| ok(*q));
        }
        all
    }

    /// How long all of its lines are.
    pub fn length(&self, scale: f32) -> f32 {
        let far = |a: Point, b: Point| (b.x - a.x).hypot(b.y - a.y);
        let one = |(c, closed): (Vec<Point>, bool)| {
            let end = match (closed, c.first(), c.last()) {
                (true, Some(a), Some(b)) => far(*a, *b),
                _ => 0.0,
            };
            c.windows(2).map(|w| far(w[0], w[1])).sum::<f32>() + end
        };
        let all = self.contours(&Transform::scale(scale, scale));
        all.into_iter().map(one).sum::<f32>() / scale
    }

    /// The outline of what a pen would draw along it. `scale` is how much it will be enlarged, to choose how fine
    /// the curves are.
    pub fn stroke(&self, stroke: &Stroke, scale: f32) -> Path {
        let mut out = Path::default();
        let r = stroke.width / 2.0;
        if !(r > 0.0 && scale > 0.0) {
            return out;
        }
        let zoom = Transform::scale(scale, scale);
        let mut lines: Vec<(Vec<Point>, bool)> = self
            .contours(&zoom)
            .into_iter()
            .filter(|(c, _)| !c.is_empty())
            .map(|(c, closed)| {
                let mut c: Vec<_> = c.iter().map(|q| p(q.x / scale, q.y / scale)).collect();
                c.dedup();
                if closed && c.len() > 1 && c.first() == c.last() {
                    c.pop();
                }
                (c, closed)
            })
            .collect();
        let total: f32 = stroke.dashes.iter().sum();
        if total > 0.0 && stroke.dashes.iter().all(|d| *d >= 0.0) {
            lines = dash(&lines, &stroke.dashes, stroke.dash_offset);
        }
        for (c, closed) in &lines {
            let n = c.len();
            if n == 1 {
                match stroke.cap {
                    Cap::Round => out.segments.extend(Path::ellipse(c[0], r, r).segments),
                    Cap::Square => {
                        let q = Rect::new(c[0].x - r, c[0].y - r, r * 2.0, r * 2.0);
                        out.segments
                            .extend(Path::rounded(q, Corners::default()).segments);
                    }
                    Cap::Butt => {}
                }
                continue;
            }
            let count = if *closed { n } else { n.saturating_sub(1) };
            // Every piece goes in the same direction, so that where they overlap they do not cancel out.
            for i in 0..count {
                let (mut a, mut b) = (c[i], c[(i + 1) % n]);
                let l = (b.x - a.x).hypot(b.y - a.y);
                if l <= 0.0 {
                    continue;
                }
                let d = p((b.x - a.x) / l * r, (b.y - a.y) / l * r);
                if stroke.cap == Cap::Square && !closed {
                    if i == 0 {
                        a = p(a.x - d.x, a.y - d.y);
                    }
                    if i + 1 == count {
                        b = p(b.x + d.x, b.y + d.y);
                    }
                }
                let o = p(d.y, -d.x);
                out.segments.extend(
                    Path::polygon(&[
                        p(a.x + o.x, a.y + o.y),
                        p(b.x + o.x, b.y + o.y),
                        p(b.x - o.x, b.y - o.y),
                        p(a.x - o.x, a.y - o.y),
                    ])
                    .segments,
                );
            }
            if stroke.cap == Cap::Round && !closed {
                for q in [c[0], c[n - 1]] {
                    out.segments.extend(Path::ellipse(q, r, r).segments);
                }
            }
            let joins = if *closed {
                0..n
            } else {
                1..n.saturating_sub(1)
            };
            for i in joins {
                join(
                    &mut out,
                    c[(i + n - 1) % n],
                    c[i],
                    c[(i + 1) % n],
                    r,
                    stroke,
                );
            }
        }
        out
    }
}

fn join(out: &mut Path, a: Point, b: Point, c: Point, r: f32, stroke: &Stroke) {
    let unit = |a: Point, b: Point| {
        let l = (b.x - a.x).hypot(b.y - a.y).max(1e-9);
        p((b.x - a.x) / l, (b.y - a.y) / l)
    };
    let (u, v) = (unit(a, b), unit(b, c));
    let cross = u.x * v.y - u.y * v.x;
    let dot = u.x * v.x + u.y * v.y;
    if cross.abs() < 1e-4 && dot > 0.0 {
        return;
    }
    // In a curve the pieces almost follow on: a bevel closes the gap.
    if stroke.join == Join::Round && dot < 0.98 {
        out.segments.extend(Path::ellipse(b, r, r).segments);
        return;
    }
    let side = if cross > 0.0 { r } else { -r };
    let from = p(b.x + u.y * side, b.y - u.x * side);
    let to = p(b.x + v.y * side, b.y - v.x * side);
    let mut points = vec![b, from];
    // The sine of half the angle between both.
    let half = ((1.0 + dot) / 2.0).max(0.0).sqrt();
    if stroke.join == Join::Miter && half > 0.0 && 1.0 / half <= stroke.miter_limit {
        let m = p(u.y * side + v.y * side, -u.x * side - v.x * side);
        let k = 1.0 / (1.0 + dot);
        points.push(p(b.x + m.x * k, b.y + m.y * k));
    }
    points.push(to);
    if cross < 0.0 {
        points.reverse();
    }
    out.segments.extend(Path::polygon(&points).segments);
}

fn dash(lines: &[(Vec<Point>, bool)], dashes: &[f32], offset: f32) -> Vec<(Vec<Point>, bool)> {
    let mut out = vec![];
    // With an odd count, the second round goes with drawn and not drawn swapped.
    let rounds = if dashes.len() % 2 == 1 { 2 } else { 1 };
    let total: f32 = dashes.iter().sum::<f32>() * rounds as f32;
    for (c, closed) in lines {
        let mut at = 0;
        let mut left = offset.rem_euclid(total);
        while left >= dashes[at % dashes.len()] {
            left -= dashes[at % dashes.len()];
            at += 1;
            if at > dashes.len() * 2 {
                break;
            }
        }
        let mut left = dashes[at % dashes.len()] - left;
        let mut now = if at % 2 == 0 { vec![c[0]] } else { vec![] };
        let n = c.len();
        for i in 0..if *closed { n } else { n.saturating_sub(1) } {
            let (a, b) = (c[i], c[(i + 1) % n]);
            let l = (b.x - a.x).hypot(b.y - a.y);
            let mut done = 0.0;
            while l - done > left {
                done += left;
                let q = mix(a, b, done / l);
                if at % 2 == 0 {
                    now.push(q);
                    now.dedup();
                    out.push((std::mem::take(&mut now), false));
                    if out.len() > MOST_DASHES {
                        return out;
                    }
                } else {
                    now = vec![q];
                }
                at += 1;
                left = dashes[at % dashes.len()];
                if left <= 0.0 && l > 0.0 && total <= 0.0 {
                    return out;
                }
            }
            left -= l - done;
            if at % 2 == 0 {
                now.push(b);
            }
        }
        now.dedup();
        if at % 2 == 0 && !now.is_empty() {
            out.push((now, false));
        }
    }
    out
}

impl Corners {
    /// Two corners cannot take more than the side they share: all are reduced alike.
    pub fn fit(&self, rect: Rect) -> Self {
        let mut c = self.0.map(|(x, y)| {
            if x > 0.0 && y > 0.0 {
                (x, y)
            } else {
                (0.0, 0.0)
            }
        });
        let f = [
            rect.width / (c[0].0 + c[1].0),
            rect.width / (c[3].0 + c[2].0),
            rect.height / (c[0].1 + c[3].1),
            rect.height / (c[1].1 + c[2].1),
        ]
        .into_iter()
        .filter(|v| !v.is_nan())
        .fold(1.0, f32::min)
        .max(0.0);
        if f < 1.0 {
            c = c.map(|(x, y)| (x * f, y * f));
        }
        Self(c)
    }

    /// Those of a rectangle that is `by` smaller on each side (top, right, bottom, left); with negatives, larger.
    pub fn inset(&self, by: [f32; 4]) -> Self {
        let c = self.0;
        let f = |v: f32, by: f32| if v > 0.0 { (v - by).max(0.0) } else { 0.0 };
        Self([
            (f(c[0].0, by[3]), f(c[0].1, by[0])),
            (f(c[1].0, by[1]), f(c[1].1, by[0])),
            (f(c[2].0, by[1]), f(c[2].1, by[2])),
            (f(c[3].0, by[3]), f(c[3].1, by[2])),
        ])
    }

    pub fn is_square(&self) -> bool {
        self.0.iter().all(|c| c.0 <= 0.0 || c.1 <= 0.0)
    }
}
