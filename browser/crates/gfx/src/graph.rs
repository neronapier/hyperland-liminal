//! The filters of SVG: several steps, each one with what comes out of others.
use crate::{Blend, Color, PixelRect, Point, Rect, Transform, blend, raster};
use std::sync::{Arc, OnceLock};

/// More is not a drawing.
pub const MOST_STEPS: usize = 48;
/// Of all that is kept at once.
const PIXELS: usize = 64 << 20;
const MOST_RADIUS: i32 = 64;

#[derive(Clone, PartialEq, Debug)]
pub struct Graph {
    pub steps: Vec<Primitive>,
    /// Nothing gets out of here.
    pub region: Rect,
    /// To the coordinates in which noise is made.
    pub to_user: Transform,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Primitive {
    pub op: Op,
    pub inputs: Vec<Input>,
    /// `None` is all of the filter.
    pub region: Option<Rect>,
    /// The sums are of light, and not of the numbers of sRGB.
    pub linear: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Input {
    Graphic,
    /// Black, and as opaque as the drawing.
    Alpha,
    /// What came out of that step.
    Step(usize),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Flood(Color),
    Blur(f32, f32),
    Offset(Point),
    Matrix([f32; 20]),
    /// What each value of red, green, blue and alpha turns into.
    Transfer(Arc<[[u8; 256]; 4]>),
    /// The first input over the second.
    Blend(Blend),
    Composite(Composite),
    /// One over the other: the first is at the bottom.
    Merge,
    Morphology {
        grow: bool,
        x: f32,
        y: f32,
    },
    Turbulence(Arc<Noise>),
    /// Repeats what there is in there.
    Tile(Rect),
    /// Moves each pixel of the first input by what the second one says in these channels, from red to alpha.
    Displace {
        by: Point,
        x: u8,
        y: u8,
    },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Composite {
    Over,
    In,
    Out,
    Atop,
    Xor,
    Lighter,
    Arithmetic([f32; 4]),
}

impl Graph {
    /// Its places through `now`, and its sizes by `zoom`.
    pub fn moved(&self, zoom: f32, now: &Transform) -> Self {
        let mut out = self.clone();
        out.region = now.apply_rect(self.region);
        let back = now.invert().unwrap_or_default();
        out.to_user = self.to_user.over(&back);
        for s in &mut out.steps {
            s.region = s.region.map(|r| now.apply_rect(r));
            match &mut s.op {
                Op::Blur(x, y) | Op::Morphology { x, y, .. } => {
                    (*x, *y) = ((*x * zoom).clamp(0.0, 300.0), (*y * zoom).clamp(0.0, 300.0));
                }
                Op::Tile(r) => *r = now.apply_rect(*r),
                Op::Displace { by: p, .. } | Op::Offset(p) => (p.x, p.y) = (p.x * zoom, p.y * zoom),
                _ => {}
            }
        }
        out
    }

    /// How far what comes into a point can be.
    pub fn reach(&self) -> f32 {
        let of = |s: &Primitive| match s.op {
            Op::Blur(x, y) => x.max(y) * 3.0,
            Op::Offset(p) => p.x.abs().max(p.y.abs()),
            Op::Displace { by, .. } => by.x.abs().max(by.y.abs()) / 2.0,
            Op::Tile(r) => r.width.max(r.height),
            Op::Morphology { x, y, .. } => x.max(y),
            _ => 0.0,
        };
        self.steps.iter().map(of).sum()
    }

    /// `px` has what is in `rect`.
    pub(crate) fn run(&self, px: &mut Vec<u32>, rect: PixelRect) {
        let w = rect.width.max(0) as usize;
        let n = self.steps.len();
        // Until when each one is needed.
        let mut last = vec![0; n];
        for (i, s) in self.steps.iter().enumerate() {
            for k in &s.inputs {
                if let Input::Step(k) = k
                    && let Some(l) = last.get_mut(*k)
                {
                    *l = i;
                }
            }
        }
        if w == 0 || n == 0 || n > MOST_STEPS {
            return px.fill(0);
        }
        let mut done: Vec<Option<Vec<u32>>> = vec![None; n];
        let whole = PixelRect::around(self.region).intersect(&rect);
        for (i, s) in self.steps.iter().enumerate() {
            let alive = done.iter().flatten().count() + s.inputs.len() + 2;
            if alive * px.len() > PIXELS {
                return;
            }
            let displaces = matches!(s.op, Op::Displace { .. });
            let input = |k: usize| -> Vec<u32> {
                let mut v = match s.inputs.get(k) {
                    Some(Input::Graphic) => px.clone(),
                    Some(Input::Alpha) => px.iter().map(|p| p & 0xff00_0000).collect(),
                    Some(Input::Step(k)) => {
                        let v = done.get(*k).and_then(|v| v.clone());
                        v.unwrap_or_else(|| vec![0; px.len()])
                    }
                    None => vec![0; px.len()],
                };
                // What is moved is not mixed.
                if s.linear && !(displaces && k == 0) {
                    convert(&mut v, &tables().0);
                }
                v
            };
            let mut out = s.op.run(&input, s.inputs.len(), w, rect, &self.to_user);
            let own = displaces || matches!(s.op, Op::Flood(_) | Op::Turbulence(_));
            if s.linear && !own {
                convert(&mut out, &tables().1);
            }
            let r = (s.region).map_or(whole, |r| PixelRect::around(r).intersect(&whole));
            crop(&mut out, rect, r);
            done[i] = Some(out);
            for (k, l) in last.iter().enumerate() {
                if *l <= i && k < i && k + 1 != n {
                    done[k] = None;
                }
            }
        }
        if let Some(Some(v)) = done.pop() {
            *px = v;
        }
    }
}

fn crop(px: &mut [u32], rect: PixelRect, keep: PixelRect) {
    if keep == rect {
        return;
    }
    let w = rect.width as usize;
    for (y, row) in (rect.y..).zip(px.chunks_mut(w)) {
        if keep.is_empty() || y < keep.y || y >= keep.bottom() {
            row.fill(0);
        } else {
            row[..(keep.x - rect.x) as usize].fill(0);
            row[(keep.right() - rect.x) as usize..].fill(0);
        }
    }
}

type Table = [u8; 256];

/// To light and back.
fn tables() -> &'static (Table, Table) {
    static ALL: OnceLock<(Table, Table)> = OnceLock::new();
    ALL.get_or_init(|| {
        let of = |f: &dyn Fn(f32) -> f32| {
            std::array::from_fn(|i| (f(i as f32 / 255.0) * 255.0).round().clamp(0.0, 255.0) as u8)
        };
        let light = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let back = |v: f32| {
            if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            }
        };
        (of(&light), of(&back))
    })
}

fn convert(px: &mut [u32], t: &Table) {
    each(px, |[r, g, b, a]| {
        [t[r as usize], t[g as usize], t[b as usize], a]
    });
}

/// Over the values without the alpha multiplied in.
fn each(px: &mut [u32], f: impl Fn([u8; 4]) -> [u8; 4]) {
    let clear = f([0; 4])[3] > 0;
    let mut last = (0, 0);
    for p in px.iter_mut() {
        if *p == 0 && !clear {
            continue;
        }
        if *p == last.0 && last.1 != 0 {
            *p = last.1;
            continue;
        }
        let from = *p;
        let a = *p >> 24;
        let of = |s: u32| {
            let v = (*p >> s & 255) * 255 + a / 2;
            v.checked_div(a).map_or(0, |v| v.min(255) as u8)
        };
        let [r, g, b, a] = f([of(16), of(8), of(0), a as u8]).map(u32::from);
        *p = blend::mul(0xff00_0000 | r << 16 | g << 8 | b, a);
        last = (from, *p);
    }
}

impl Op {
    fn run(
        &self,
        input: &dyn Fn(usize) -> Vec<u32>,
        inputs: usize,
        w: usize,
        rect: PixelRect,
        to_user: &Transform,
    ) -> Vec<u32> {
        let len = w * rect.height.max(0) as usize;
        match self {
            Op::Flood(c) => vec![blend::pack(*c); len],
            Op::Blur(x, y) => {
                let mut v = input(0);
                raster::blur(&mut v, w, *x, *y);
                v
            }
            Op::Offset(p) => {
                let far = |v: f32| v.clamp(-1e8, 1e8).round() as i64;
                let (dx, dy) = (far(p.x), far(p.y));
                let from = input(0);
                let mut out = vec![0; len];
                let (w, h) = (w as i64, i64::from(rect.height));
                for y in dy.max(0)..(h + dy).min(h) {
                    let (a, b) = (dx.max(0), (w + dx).min(w));
                    if a < b {
                        let at = ((y - dy) * w + a - dx) as usize;
                        let n = (b - a) as usize;
                        let to = (y * w + a) as usize;
                        out[to..to + n].copy_from_slice(&from[at..at + n]);
                    }
                }
                out
            }
            Op::Matrix(m) => {
                let mut v = input(0);
                raster::matrix(&mut v, m);
                v
            }
            Op::Transfer(t) => {
                let mut v = input(0);
                each(&mut v, |c| std::array::from_fn(|i| t[i][c[i] as usize]));
                v
            }
            Op::Blend(mode) => {
                let mut v = input(1);
                for (d, s) in v.iter_mut().zip(input(0)) {
                    *d = blend::blend(*d, s, *mode);
                }
                v
            }
            Op::Merge => {
                let mut v = input(0);
                for k in 1..inputs {
                    for (d, s) in v.iter_mut().zip(input(k)) {
                        *d = blend::over(*d, s);
                    }
                }
                v
            }
            Op::Composite(how) => {
                let mut v = input(1);
                for (d, s) in v.iter_mut().zip(input(0)) {
                    *d = how.of(s, *d);
                }
                v
            }
            Op::Morphology { grow, x, y } => {
                let mut v = input(0);
                let of = |r: f32| (r.round() as i32).min(MOST_RADIUS);
                let (x, y) = (of(*x), of(*y));
                if x <= 0 && y <= 0 {
                    return v;
                }
                let mut to = vec![0; len];
                spread(&v, &mut to, (1, w), (w, len / w), x, *grow);
                spread(&to, &mut v, (w, len / w), (1, w), y, *grow);
                v
            }
            Op::Tile(r) => {
                let from = input(0);
                let r = PixelRect::around(*r).intersect(&rect);
                if r.is_empty() {
                    return vec![0; len];
                }
                let mut out = Vec::with_capacity(len);
                for y in rect.y..rect.bottom() {
                    let v = (y - r.y).rem_euclid(r.height) + r.y - rect.y;
                    for x in rect.x..rect.right() {
                        let u = (x - r.x).rem_euclid(r.width) + r.x - rect.x;
                        out.push(from[v as usize * w + u as usize]);
                    }
                }
                out
            }
            Op::Displace { by, x, y } => {
                let (from, map) = (input(0), input(1));
                let shift = |c: u8| [16, 8, 0, 24][usize::from(c.min(3))];
                let of = |p: u32, c: u8| {
                    let a = (p >> 24) as f32;
                    let v = (p >> shift(c) & 255) as f32;
                    match a {
                        0.0 => -0.5,
                        _ if c == 3 => a / 255.0 - 0.5,
                        _ => v / a - 0.5,
                    }
                };
                let mut out = Vec::with_capacity(len);
                for (i, p) in map.iter().enumerate() {
                    let u = (i % w) as f32 + 0.5 + by.x * of(*p, *x);
                    let v = (i / w) as f32 + 0.5 + by.y * of(*p, *y);
                    let inside = u >= 0.0 && v >= 0.0 && u < w as f32;
                    let at = (v.max(0.0) as usize).saturating_mul(w) + u.max(0.0) as usize;
                    out.push(from.get(at).copied().filter(|_| inside).unwrap_or(0));
                }
                out
            }
            Op::Turbulence(n) => {
                let mut out = Vec::with_capacity(len);
                for y in rect.y..rect.bottom() {
                    for x in rect.x..rect.right() {
                        let p = to_user.apply(Point {
                            x: x as f32,
                            y: y as f32,
                        });
                        out.push(n.color(p));
                    }
                }
                out
            }
        }
    }
}

/// The highest or the lowest of each channel, along one direction. `(step, count)` along it and across it.
fn spread(
    from: &[u32],
    to: &mut [u32],
    (step, n): (usize, usize),
    (across, rows): (usize, usize),
    r: i32,
    grow: bool,
) {
    let best = |a: u32, b: u32| {
        [24, 16, 8, 0]
            .map(|s| {
                let (a, b) = (a >> s & 255, b >> s & 255);
                (if grow { a.max(b) } else { a.min(b) }) << s
            })
            .iter()
            .sum::<u32>()
    };
    let r = r.max(0) as usize;
    for k in 0..rows {
        for i in 0..n {
            // Outside there is nothing.
            let out = i < r || i + r >= n;
            let first = if grow || out { 0 } else { u32::MAX };
            let all =
                (i.saturating_sub(r)..(i + r + 1).min(n)).map(|j| from[k * across + j * step]);
            to[k * across + i * step] = all.fold(first, best);
        }
    }
}

impl Composite {
    fn of(self, s: u32, d: u32) -> u32 {
        let (sa, da) = (s >> 24, d >> 24);
        let add = |a: u32, b: u32| blend::blend(a, b, Blend::Add);
        let (ks, kd) = match self {
            Self::Over => return blend::over(d, s),
            Self::In => (da, 0),
            Self::Out => (255 - da, 0),
            Self::Atop => (da, 255 - sa),
            Self::Xor => (255 - da, 255 - sa),
            Self::Lighter => (255, 255),
            Self::Arithmetic([a, b, c, e]) => {
                let of = |k: u32| {
                    let (s, d) = ((s >> k & 255) as f32 / 255.0, (d >> k & 255) as f32 / 255.0);
                    ((a * s * d + b * s + c * d + e).clamp(0.0, 1.0) * 255.0 + 0.5) as u32
                };
                let alpha = of(24);
                return alpha << 24
                    | of(16).min(alpha) << 16
                    | of(8).min(alpha) << 8
                    | of(0).min(alpha);
            }
        };
        let scaled = |c: u32, k: u32| if k == 0 { 0 } else { blend::mul(c, k) };
        add(scaled(d, kd), scaled(s, ks))
    }
}

/// `feTurbulence`: the standard gives the code, so that all make the same noise.
#[derive(PartialEq, Debug)]
pub struct Noise {
    lattice: Vec<usize>,
    gradient: Vec<[[f32; 2]; 4]>,
    base: (f32, f32),
    octaves: u32,
    fractal: bool,
    /// The size of what repeats, if its edges have to match.
    stitch: Option<Rect>,
    linear: bool,
}

const SIZE: usize = 256;

impl Noise {
    pub fn new(
        seed: f32,
        mut base: (f32, f32),
        octaves: u32,
        fractal: bool,
        stitch: Option<Rect>,
        linear: bool,
    ) -> Self {
        let mut seed = seed.trunc() as i64;
        if seed <= 0 {
            seed = -(seed % 2_147_483_646) + 1;
        }
        seed = seed.min(2_147_483_646);
        let mut random = || {
            let v = 16807 * (seed % 127_773) - 2836 * (seed / 127_773);
            seed = if v <= 0 { v + 2_147_483_647 } else { v };
            seed
        };
        let total = SIZE * 2 + 2;
        let mut gradient = vec![[[0.0f32; 2]; 4]; total];
        let mut lattice = vec![0; total];
        // First all of a channel, and then the next one.
        #[allow(clippy::needless_range_loop)]
        for k in 0..4 {
            for i in 0..SIZE {
                lattice[i] = i;
                let v = [0, 1].map(|_| {
                    let s = SIZE as i64;
                    ((random() % (s + s)) - s) as f32 / SIZE as f32
                });
                let len = v[0].hypot(v[1]).max(1e-6);
                gradient[i][k] = v.map(|v| v / len);
            }
        }
        for i in (1..SIZE).rev() {
            let j = (random() % SIZE as i64) as usize;
            lattice.swap(i, j);
        }
        for i in 0..SIZE + 2 {
            lattice[SIZE + i] = lattice[i];
            gradient[SIZE + i] = gradient[i];
        }
        if let Some(r) = stitch {
            // The closest frequency with a whole number of turns.
            let fit = |f: f32, size: f32| {
                if f <= 0.0 || size <= 0.0 {
                    return f;
                }
                let (low, high) = ((size * f).floor() / size, (size * f).ceil() / size);
                if low > 0.0 && f / low < high / f {
                    low
                } else {
                    high
                }
            };
            base = (fit(base.0, r.width), fit(base.1, r.height));
        }
        Self {
            lattice,
            gradient,
            base,
            octaves: octaves.min(9),
            fractal,
            stitch,
            linear,
        }
    }

    fn at(&self, k: usize, x: f32, y: f32, wrap: Option<[i64; 4]>) -> f32 {
        let split = |v: f32| {
            let t = v + 4096.0;
            let whole = t.floor();
            (whole as i64, t - whole)
        };
        let ((mut x0, fx), (mut y0, fy)) = (split(x), split(y));
        let (mut x1, mut y1) = (x0 + 1, y0 + 1);
        if let Some([w, wx, h, wy]) = wrap {
            let of = |v: &mut i64, size: i64, end: i64| {
                if *v >= end {
                    *v -= size;
                }
            };
            of(&mut x0, w, wx);
            of(&mut x1, w, wx);
            of(&mut y0, h, wy);
            of(&mut y1, h, wy);
        }
        let of = |v: i64| (v & 255) as usize;
        let (i, j) = (self.lattice[of(x0)], self.lattice[of(x1)]);
        let get = |a: usize, b: i64| self.gradient[self.lattice[a + of(b)]][k];
        let dot = |g: [f32; 2], x: f32, y: f32| g[0] * x + g[1] * y;
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        let (sx, sy) = (ease(fx), ease(fy));
        let a = lerp(sx, dot(get(i, y0), fx, fy), dot(get(j, y0), fx - 1.0, fy));
        let b = lerp(
            sx,
            dot(get(i, y1), fx, fy - 1.0),
            dot(get(j, y1), fx - 1.0, fy - 1.0),
        );
        lerp(sy, a, b)
    }

    fn color(&self, p: Point) -> u32 {
        let channel = |k: usize| {
            let (mut x, mut y) = (p.x * self.base.0, p.y * self.base.1);
            let mut wrap = self.stitch.map(|r| {
                let of = |size: f32, start: f32, f: f32| {
                    let n = (size * f + 0.5) as i64;
                    [n, (start * f) as i64 + 4096 + n]
                };
                let ([a, b], [c, d]) = (
                    of(r.width, r.x, self.base.0),
                    of(r.height, r.y, self.base.1),
                );
                [a, b, c, d]
            });
            let (mut sum, mut ratio) = (0.0, 1.0);
            for _ in 0..self.octaves {
                let v = self.at(k, x, y, wrap);
                sum += (if self.fractal { v } else { v.abs() }) / ratio;
                (x, y, ratio) = (x * 2.0, y * 2.0, ratio * 2.0);
                wrap = wrap.map(|[w, wx, h, wy]| [w * 2, 2 * wx - 4096, h * 2, 2 * wy - 4096]);
            }
            let v = if self.fractal { (sum + 1.0) / 2.0 } else { sum };
            (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
        };
        let mut c = [0, 1, 2, 3].map(channel);
        if self.linear {
            for v in &mut c[..3] {
                *v = u32::from(tables().1[*v as usize]);
            }
        }
        blend::mul(0xff00_0000 | c[0] << 16 | c[1] << 8 | c[2], c[3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shadow_step_by_step() {
        let step = |op, inputs| Primitive {
            op,
            inputs,
            region: None,
            linear: false,
        };
        let black = Color::BLACK;
        let g = Graph {
            steps: vec![
                step(Op::Flood(black), vec![]),
                step(
                    Op::Composite(Composite::In),
                    vec![Input::Step(0), Input::Alpha],
                ),
                step(Op::Offset(Point { x: 1.0, y: 0.0 }), vec![Input::Step(1)]),
                step(Op::Merge, vec![Input::Step(2), Input::Graphic]),
            ],
            region: Rect::new(0.0, 0.0, 3.0, 1.0),
            to_user: Transform::default(),
        };
        let mut px = vec![0xffff_0000, 0xffff_0000, 0, 0];
        g.run(&mut px, PixelRect::new(0, 0, 4, 1));
        assert_eq!(px, [0xffff_0000, 0xffff_0000, 0xff00_0000, 0]);
    }

    #[test]
    fn growing_and_shrinking() {
        let run = |grow, from: Vec<u32>| {
            let op = Op::Morphology {
                grow,
                x: 1.0,
                y: 0.0,
            };
            op.run(
                &|_| from.clone(),
                1,
                5,
                PixelRect::new(0, 0, 5, 1),
                &Transform::default(),
            )
        };
        let k = 0xff00_0000;
        assert_eq!(run(true, vec![0, 0, k, 0, 0]), [0, k, k, k, 0]);
        assert_eq!(run(false, vec![0, k, k, k, 0]), [0, 0, k, 0, 0]);
    }
}
