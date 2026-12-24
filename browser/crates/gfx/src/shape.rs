//! How much of each pixel a shape covers, from 0 to 255.
use crate::{Corners, Path, PixelRect, Point, Rect, Transform, blend::mul8};
use std::sync::OnceLock;

impl PixelRect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }
    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height)
    }
    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }
    pub fn intersect(&self, o: &Self) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Self {
            x,
            y,
            width: self.right().min(o.right()).saturating_sub(x).max(0),
            height: self.bottom().min(o.bottom()).saturating_sub(y).max(0),
        }
    }
    pub fn union(&self, o: &Self) -> Self {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Self {
            x,
            y,
            width: self.right().max(o.right()).saturating_sub(x),
            height: self.bottom().max(o.bottom()).saturating_sub(y),
        }
    }
    pub fn grown(&self, by: i32) -> Self {
        Self {
            x: self.x.saturating_sub(by),
            y: self.y.saturating_sub(by),
            width: self.width.saturating_add(by.saturating_mul(2)),
            height: self.height.saturating_add(by.saturating_mul(2)),
        }
    }
    /// All the pixels it touches.
    pub fn around(r: Rect) -> Self {
        // Far from where `i32` ends, so that no sum afterwards goes over.
        let f = |v: f32| v.clamp(-1e8, 1e8) as i32;
        let (x, y) = (f(r.x.floor()), f(r.y.floor()));
        Self {
            x,
            y,
            width: f(r.right().ceil()) - x,
            height: f(r.bottom().ceil()) - y,
        }
    }
    /// With its edges at the closest pixel.
    pub fn snapped(r: Rect) -> Self {
        let f = |v: f32| (v + 0.5).floor().clamp(-1e8, 1e8) as i32;
        let (x, y) = (f(r.x), f(r.y));
        Self {
            x,
            y,
            width: f(r.right()) - x,
            height: f(r.bottom()) - y,
        }
    }
    pub fn rect(&self) -> Rect {
        Rect::new(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }
}

/// A rectangle with round corners, already in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Round {
    pub rect: Rect,
    pub corners: Corners,
}

impl Round {
    pub fn new(rect: Rect, corners: Corners) -> Self {
        Self {
            rect,
            corners: corners.fit(rect),
        }
    }

    /// The coverage of a row of pixels, from `x`.
    pub fn row(&self, x: i32, y: i32, out: &mut [u8]) {
        let r = &self.rect;
        let (py, w) = (y as f32, out.len() as i32);
        let cy = (r.bottom().min(py + 1.0) - r.y.max(py)).clamp(0.0, 1.0);
        if cy <= 0.0 || r.width <= 0.0 {
            out.fill(0);
            return;
        }
        let at = |v: f32| (v.clamp(-1e8, 1e8) as i32 - x).clamp(0, w) as usize;
        let (first, last) = (at(r.x.floor()), at(r.right().ceil()));
        out[..first].fill(0);
        out[last.max(first)..].fill(0);
        if first >= last {
            return;
        }
        out[first..last].fill((cy * 255.0 + 0.5) as u8);
        let mut edge = |px: f32| {
            let c = (r.right().min(px + 1.0) - r.x.max(px)).clamp(0.0, 1.0);
            let i = px as i32 - x;
            if (0..w).contains(&i) && c < 1.0 {
                out[i as usize] = (c * cy * 255.0 + 0.5) as u8;
            }
        };
        edge(r.x.floor());
        edge(r.right().ceil() - 1.0);
        let my = py + 0.5;
        for (i, (rx, ry)) in self.corners.0.into_iter().enumerate() {
            let (left, top) = (i == 0 || i == 3, i < 2);
            if rx <= 0.0 || ry <= 0.0 {
                continue;
            }
            let oy = if top { r.y + ry } else { r.bottom() - ry };
            let dy = if top { oy - my } else { my - oy };
            if dy <= -0.5 {
                continue;
            }
            let dy = dy.max(0.0) / ry;
            let ox = if left { r.x + rx } else { r.right() - rx };
            let (a, b) = if left {
                (at(r.x.floor()), at(ox.ceil()))
            } else {
                (at(ox.floor()), at(r.right().ceil()))
            };
            for (n, o) in out[a..b.max(a)].iter_mut().enumerate() {
                let mx = (x + (a + n) as i32) as f32 + 0.5;
                let dx = (if left { ox - mx } else { mx - ox }).max(0.0) / rx;
                let k = dx.hypot(dy);
                if k <= 0.0 {
                    continue;
                }
                // Distance to the ellipse: its value over its slope.
                let slope = (dx / rx).hypot(dy / ry) / k;
                let c = (0.5 - (k - 1.0) / slope.max(1e-9)).clamp(0.0, 1.0);
                *o = (*o).min((c * 255.0 + 0.5) as u8);
            }
        }
    }

    /// Where the row is covered whole, to go faster.
    fn solid(&self, y: i32) -> Option<(i32, i32)> {
        let (r, py) = (&self.rect, y as f32);
        if py < r.y || py + 1.0 > r.bottom() {
            return None;
        }
        let c = &self.corners.0;
        let side = |top: (f32, f32), bottom: (f32, f32)| {
            let (t, b) = (py < r.y + top.1, py + 1.0 > r.bottom() - bottom.1);
            (if t { top.0 } else { 0.0 }).max(if b { bottom.0 } else { 0.0 })
        };
        let a = (r.x + side(c[0], c[3])).ceil() as i32;
        let b = (r.right() - side(c[1], c[2])).floor() as i32;
        (a < b).then_some((a, b))
    }
}

/// The integral of the normal distribution.
fn normal(x: f32) -> f32 {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    const N: usize = 768;
    let t = TABLE.get_or_init(|| {
        let step = 6.0 / N as f64;
        let f = |x: f64| (-x * x / 2.0).exp() / std::f64::consts::TAU.sqrt();
        let mut sum = f(-3.0) / 2.0;
        let mut v: Vec<f64> = vec![0.0];
        for i in 1..=N {
            let a = -3.0 + step * i as f64;
            sum += (f(a - step) + 4.0 * f(a - step / 2.0) + f(a)) / 6.0;
            v.push(sum);
        }
        let (a, b) = (v[0], v[N]);
        v.iter().map(|x| ((x - a) / (b - a)) as f32).collect()
    });
    let u = (x + 3.0) / 6.0 * N as f32;
    if u.is_nan() || u <= 0.0 {
        return 0.0;
    }
    let i = u as usize;
    if i >= N {
        return 1.0;
    }
    t[i] + (t[i + 1] - t[i]) * (u - i as f32)
}

#[derive(Clone, Debug)]
pub enum Shape {
    /// Whole pixels.
    Rect(PixelRect),
    Round(Round),
    Ring(Round, Round),
    Lines {
        lines: Vec<[f32; 4]>,
        even_odd: bool,
    },
    Shadow {
        round: Round,
        sigma: f32,
        /// The box: a shadow is not drawn under it, and an inset one only inside.
        edge: Round,
        inset: bool,
    },
}

/// What a row turned out to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cover {
    None,
    Full,
    Partial,
}

/// Scratch memory of a thread.
#[derive(Default)]
pub struct Scratch {
    sums: Vec<f32>,
    row: Vec<u8>,
}

impl Shape {
    pub fn lines(path: &Path, t: &Transform, even_odd: bool) -> Self {
        let mut lines = vec![];
        for (c, _) in path.contours(t) {
            let n = c.len();
            lines.extend((0..n).filter_map(|i| {
                let (a, b) = (c[i], c[(i + 1) % n]);
                // The horizontal ones do not cover anything.
                (a.y != b.y).then_some([a.x, a.y, b.x, b.y])
            }));
        }
        Self::Lines { lines, even_odd }
    }

    pub fn bounds(&self) -> PixelRect {
        match self {
            Self::Rect(r) => *r,
            Self::Round(r) | Self::Ring(r, _) => PixelRect::around(r.rect),
            Self::Shadow { edge, inset, .. } if *inset => PixelRect::around(edge.rect),
            Self::Shadow { round, sigma, .. } => {
                PixelRect::around(round.rect.grown([sigma * 3.0; 4]))
            }
            Self::Lines { lines, .. } => {
                let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for l in lines {
                    b[0] = b[0].min(l[0]).min(l[2]);
                    b[1] = b[1].min(l[1]).min(l[3]);
                    b[2] = b[2].max(l[0]).max(l[2]);
                    b[3] = b[3].max(l[1]).max(l[3]);
                }
                if b[0] > b[2] {
                    return PixelRect::default();
                }
                PixelRect::around(Rect::new(b[0], b[1], b[2] - b[0], b[3] - b[1]))
            }
        }
    }

    /// Before asking for the rows of `zone`.
    pub fn prepare(&self, zone: PixelRect, s: &mut Scratch) {
        if let Self::Lines { lines, .. } = self {
            fill_sums(lines, zone, &mut s.sums);
        }
    }

    /// The row `y` of `zone`.
    pub fn row(&self, zone: PixelRect, y: i32, out: &mut [u8], s: &mut Scratch) -> Cover {
        match self {
            Self::Rect(_) => return Cover::Full,
            Self::Round(r) => {
                if r.solid(y)
                    .is_some_and(|(a, b)| a <= zone.x && b >= zone.right())
                {
                    return Cover::Full;
                }
                r.row(zone.x, y, out);
            }
            Self::Ring(outer, inner) => {
                outer.row(zone.x, y, out);
                s.row.resize(out.len(), 0);
                inner.row(zone.x, y, &mut s.row);
                if inner
                    .solid(y)
                    .is_some_and(|(a, b)| a <= zone.x && b >= zone.right())
                {
                    return Cover::None;
                }
                for (o, i) in out.iter_mut().zip(&s.row) {
                    *o = mul8(*o, 255 - i);
                }
            }
            Self::Lines { even_odd, .. } => {
                let w = zone.width as usize + 2;
                let at = (y - zone.y) as usize * w;
                let Some(row) = s.sums.get(at..at + w) else {
                    return Cover::None;
                };
                let mut sum = 0.0;
                for (o, d) in out.iter_mut().zip(row) {
                    sum += d;
                    let c = if *even_odd {
                        let m = sum.abs() % 2.0;
                        if m > 1.0 { 2.0 - m } else { m }
                    } else {
                        sum.abs().min(1.0)
                    };
                    *o = (c * 255.0 + 0.5) as u8;
                }
            }
            Self::Shadow {
                round,
                sigma,
                edge,
                inset,
            } => {
                s.row.resize(out.len(), 0);
                edge.row(zone.x, y, &mut s.row);
                shadow_row(round, *sigma, zone.x, y, out);
                for (o, e) in out.iter_mut().zip(&s.row) {
                    *o = if *inset {
                        mul8(255 - *o, *e)
                    } else {
                        mul8(*o, 255 - e)
                    };
                }
            }
        }
        Cover::Partial
    }
}

fn shadow_row(round: &Round, sigma: f32, x: i32, y: i32, out: &mut [u8]) {
    if sigma < 0.1 {
        return round.row(x, y, out);
    }
    let (r, my) = (&round.rect, y as f32 + 0.5);
    let n = ((sigma * 1.5) as usize).clamp(6, 16);
    let mut slices = [(0.0f32, 0.0f32, 0.0f32); 16];
    let mut used = 0;
    let (mut inner_l, mut inner_r) = (f32::MIN, f32::MAX);
    // Horizontal slices of the shape around this row, each one with its weight and its two ends.
    let (top, bottom) = (
        (my - 3.0 * sigma).max(r.y),
        (my + 3.0 * sigma).min(r.bottom()),
    );
    if bottom > top {
        for i in 0..n {
            let (a, b) = (
                top + (bottom - top) * i as f32 / n as f32,
                top + (bottom - top) * (i + 1) as f32 / n as f32,
            );
            let weight = normal((b - my) / sigma) - normal((a - my) / sigma);
            let m = (a + b) / 2.0;
            let cut = |(rx, ry): (f32, f32), d: f32| {
                if ry <= 0.0 || d >= ry {
                    0.0
                } else {
                    let k = 1.0 - d / ry;
                    rx * (1.0 - (1.0 - k * k).max(0.0).sqrt())
                }
            };
            let c = &round.corners.0;
            let (t, u) = (m - r.y, r.bottom() - m);
            let l = r.x + cut(c[0], t).max(cut(c[3], u));
            let e = r.right() - cut(c[1], t).max(cut(c[2], u));
            slices[used] = (weight, l, e);
            used += 1;
            (inner_l, inner_r) = (inner_l.max(l), inner_r.min(e));
        }
    }
    let slices = &slices[..used];
    let total: f32 = slices.iter().map(|s| s.0).sum();
    let middle = (total * 255.0 + 0.5) as u8;
    for (i, o) in out.iter_mut().enumerate() {
        let mx = (x + i as i32) as f32 + 0.5;
        *o = if used == 0 || mx < r.x - 3.0 * sigma || mx > r.right() + 3.0 * sigma {
            0
        } else if mx > inner_l + 3.0 * sigma && mx < inner_r - 3.0 * sigma {
            middle
        } else {
            let c: f32 = slices
                .iter()
                .map(|(w, l, e)| w * (normal((mx - l) / sigma) - normal((mx - e) / sigma)))
                .sum();
            (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
        };
    }
}

/// Leaves in each pixel how much the covered area changes with respect to the one on its left; adding along the row
/// gives the exact area. Two more columns than `zone`, for what is on its right.
fn fill_sums(lines: &[[f32; 4]], zone: PixelRect, sums: &mut Vec<f32>) {
    let (w, h) = (zone.width as usize + 2, zone.height as usize);
    sums.clear();
    sums.resize(w * h, 0.0);
    let (zx, zy) = (zone.x as f32, zone.y as f32);
    let (fw, fh) = (zone.width as f32, zone.height as f32);
    for l in lines {
        let (a, b) = (
            Point {
                x: l[0] - zx,
                y: l[1] - zy,
            },
            Point {
                x: l[2] - zx,
                y: l[3] - zy,
            },
        );
        let (dir, a, b) = if a.y < b.y { (1.0, a, b) } else { (-1.0, b, a) };
        let (y0, y1) = (a.y.max(0.0), b.y.min(fh));
        if y0 >= y1 {
            continue;
        }
        let slope = (b.x - a.x) / (b.y - a.y);
        let mut y = y0;
        let mut row = y0 as usize;
        while y < y1 && row < h {
            let next = ((row + 1) as f32).min(y1);
            let (x0, x1) = (a.x + (y - a.y) * slope, a.x + (next - a.y) * slope);
            row_sums(
                &mut sums[row * w..(row + 1) * w],
                x0,
                x1,
                (next - y) * dir,
                fw,
            );
            y = next;
            row += 1;
        }
    }
}

/// A piece of line inside one row, from `x0` to `x1`, that covers `d` of its height.
fn row_sums(row: &mut [f32], x0: f32, x1: f32, d: f32, width: f32) {
    let (l, r) = if x0 < x1 { (x0, x1) } else { (x1, x0) };
    if l >= width || d == 0.0 {
        return;
    }
    if r <= 0.0 {
        row[0] += d;
        return;
    }
    // What sticks out is as if it went straight along the edge.
    if l < 0.0 || r > width {
        let k = d / (r - l);
        if l < 0.0 {
            row[0] += k * -l;
        }
        let (a, b) = (l.max(0.0), r.min(width));
        if b > a {
            inner_sums(row, a, b, k * (b - a));
        }
        return;
    }
    inner_sums(row, l, r, d);
}

fn inner_sums(row: &mut [f32], l: f32, r: f32, d: f32) {
    let i = l as usize;
    let end = r.ceil() as usize;
    if end <= i + 1 {
        let m = (l + r) * 0.5 - i as f32;
        row[i] += d * (1.0 - m);
        row[i + 1] += d * m;
        return;
    }
    // Area to the right of the line in each pixel it goes through, less that of the one before.
    let k = d / (r - l);
    let first = i as f32 + 1.0 - l;
    let mut before = 0.5 * k * first * first;
    row[i] += before;
    let mut sum = k * first;
    for (n, v) in row.iter_mut().enumerate().take(end).skip(i + 1) {
        let w = (r - n as f32).min(1.0);
        let area = sum + k * w * (1.0 - w * 0.5);
        *v += area - before;
        before = area;
        sum += k * w;
    }
    row[end] += d - before;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(shape: &Shape, zone: PixelRect) -> Vec<Vec<u8>> {
        let mut s = Scratch::default();
        shape.prepare(zone, &mut s);
        (zone.y..zone.bottom())
            .map(|y| {
                let mut row = vec![0; zone.width as usize];
                match shape.row(zone, y, &mut row, &mut s) {
                    Cover::Full => row.fill(255),
                    Cover::None => row.fill(0),
                    Cover::Partial => {}
                }
                row
            })
            .collect()
    }
    fn total(c: &[Vec<u8>]) -> f32 {
        c.iter().flatten().map(|v| *v as f32 / 255.0).sum()
    }

    #[test]
    fn areas_are_exact() {
        let tri = Path::polygon(&[
            Point { x: 1.3, y: 0.7 },
            Point { x: 18.2, y: 5.1 },
            Point { x: 4.4, y: 17.9 },
        ]);
        let s = Shape::lines(&tri, &Transform::default(), false);
        let area = 0.5 * ((16.9 * 17.2) - (3.1 * 4.4f32)).abs();
        assert!((total(&cover(&s, PixelRect::new(0, 0, 20, 20))) - area).abs() < 0.3);
        // A window that cuts it sees the same pixels.
        let (all, part) = (
            cover(&s, PixelRect::new(0, 0, 20, 20)),
            cover(&s, PixelRect::new(6, 4, 5, 6)),
        );
        for y in 0..6 {
            for x in 0..5 {
                assert!(all[y + 4][x + 6].abs_diff(part[y][x]) <= 1);
            }
        }
    }

    #[test]
    fn holes() {
        let mut p = Path::rounded(Rect::new(0.0, 0.0, 10.0, 10.0), Corners::default());
        p.segments
            .extend(Path::rounded(Rect::new(2.0, 2.0, 6.0, 6.0), Corners::default()).segments);
        let t = Transform::default();
        let z = PixelRect::new(0, 0, 10, 10);
        assert_eq!(total(&cover(&Shape::lines(&p, &t, false), z)), 100.0);
        assert_eq!(total(&cover(&Shape::lines(&p, &t, true), z)), 64.0);
    }

    #[test]
    fn round_equals_its_path() {
        let r = Rect::new(2.0, 3.0, 40.0, 30.0);
        let c = Corners([(12.0, 12.0), (20.0, 8.0), (3.0, 3.0), (0.0, 0.0)]);
        let z = PixelRect::new(0, 0, 45, 36);
        let a = cover(&Shape::Round(Round::new(r, c)), z);
        let b = cover(
            &Shape::lines(&Path::rounded(r, c), &Transform::default(), false),
            z,
        );
        for (y, (a, b)) in a.iter().zip(&b).enumerate() {
            for (x, (a, b)) in a.iter().zip(b).enumerate() {
                assert!(a.abs_diff(*b) < 26, "{x},{y}: {a} {b}");
            }
        }
    }

    #[test]
    fn shadows_keep_their_area() {
        let r = Round::new(Rect::new(30.0, 30.0, 40.0, 20.0), Corners::default());
        let s = Shape::Shadow {
            round: r,
            sigma: 5.0,
            edge: Round::new(Rect::default(), Corners::default()),
            inset: false,
        };
        let c = cover(&s, PixelRect::new(0, 0, 100, 100));
        assert!((total(&c) - 800.0).abs() < 12.0, "{}", total(&c));
        // Two deviations to each side: 95.45 %.
        assert!(c[40][50].abs_diff(243) <= 1);
    }

    #[test]
    fn stroke_does_not_leave_seams() {
        let mut p = Path::default();
        p.move_to(5.0, 5.0);
        p.line_to(25.0, 5.0);
        p.line_to(25.0, 25.0);
        let s = p.stroke(
            &crate::Stroke {
                width: 4.0,
                ..Default::default()
            },
            1.0,
        );
        let c = cover(
            &Shape::lines(&s, &Transform::default(), false),
            PixelRect::new(0, 0, 30, 30),
        );
        assert_eq!(c[3][26], 255, "the corner of the miter");
        assert!((total(&c) - 4.0 * 40.0).abs() < 0.1);
    }
}
