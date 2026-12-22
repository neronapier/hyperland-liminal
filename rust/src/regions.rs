//! Finds interface regions in a screenshot. Port of OpenCV's selective search
//! (opencv_contrib/ximgproc, Apache-2.0): graph segmentation + hierarchical grouping.
use crate::image_ops::{Img, hsv8, lab8};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    fn union(self, o: Self) -> Self {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Self { x, y, w: (self.x + self.w).max(o.x + o.w) - x, h: (self.y + self.h).max(o.y + o.h) - y }
    }
    pub fn area(&self) -> i64 {
        self.w as i64 * self.h as i64
    }
}

fn reflect(i: isize, n: usize) -> usize {
    if n == 1 {
        return 0;
    }
    let n = n as isize;
    let mut i = i;
    while i < 0 || i >= n {
        i = if i < 0 { -i } else { 2 * n - 2 - i };
    }
    i as usize
}

fn blur(src: &[f32], w: usize, h: usize, sigma: f64) -> Vec<f32> {
    let size = ((sigma * 4.0 * 2.0 + 1.0).round() as usize) | 1;
    let r = (size / 2) as isize;
    let mut k: Vec<f64> = (-r..=r).map(|i| (-((i * i) as f64) / (2.0 * sigma * sigma)).exp()).collect();
    let t: f64 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= t);
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                out[y * w + x] = k
                    .iter()
                    .enumerate()
                    .map(|(i, kv)| {
                        let d = i as isize - r;
                        let p = if horizontal {
                            y * w + reflect(x as isize + d, w)
                        } else {
                            reflect(y as isize + d, h) * w + x
                        };
                        kv * src[p] as f64
                    })
                    .sum::<f64>() as f32;
            }
        }
        out
    };
    pass(&pass(src, true), false)
}

struct Sets(Vec<(usize, i32)>);
impl Sets {
    fn base(&mut self, p: usize) -> usize {
        let mut b = p;
        while b != self.0[b].0 {
            b = self.0[b].0;
        }
        self.0[p].0 = b;
        b
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = if self.0[a].1 < self.0[b].1 { (b, a) } else { (a, b) };
        self.0[b].0 = a;
        self.0[a].1 += self.0[b].1;
    }
}

fn segment(img: &Img, k: f32, sigma: f64, min_size: i32) -> (Vec<usize>, usize) {
    let (w, h) = (img.w, img.h);
    let planes: Vec<Vec<f32>> = (0..img.c).map(|c| blur(&img.plane(c), w, h, sigma)).collect();
    let mut edges: Vec<(f32, usize, usize)> = Vec::with_capacity(w * h * 4);
    for y in 0..h as isize {
        for x in 0..w as isize {
            for (dy, dx) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
                let (y2, x2) = (y + dy, x + dx);
                if y2 < 0 || x2 < 0 || y2 >= h as isize || x2 >= w as isize {
                    continue;
                }
                let (a, b) = (y as usize * w + x as usize, y2 as usize * w + x2 as usize);
                let d: f32 = planes.iter().map(|p| (p[a] - p[b]) * (p[a] - p[b])).sum();
                edges.push((d.sqrt(), a, b));
            }
        }
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut s = Sets((0..w * h).map(|i| (i, 1)).collect());
    let mut limit = vec![k; w * h];
    for e in &mut edges {
        let (a, b) = (s.base(e.1), s.base(e.2));
        if a != b && e.0 <= limit[a] && e.0 <= limit[b] {
            s.join(a, b);
            let a = s.base(a);
            limit[a] = e.0 + k / s.0[a].1 as f32;
            e.0 = 0.0;
        }
    }
    for e in &edges {
        if e.0 > 0.0 {
            let (a, b) = (s.base(e.1), s.base(e.2));
            if a != b && (s.0[a].1 < min_size || s.0[b].1 < min_size) {
                s.join(a, b);
            }
        }
    }
    let mut ids = vec![usize::MAX; w * h];
    let mut n = 0;
    let map = (0..w * h)
        .map(|i| {
            let p = s.base(i);
            if ids[p] == usize::MAX {
                ids[p] = n;
                n += 1;
            }
            ids[p]
        })
        .collect();
    (map, n)
}

fn color_histograms(img: &Img, seg: &[usize], n: usize) -> Vec<Vec<f32>> {
    let bins = 25;
    let mut hist = vec![vec![0f32; bins * img.c]; n];
    for (i, &s) in seg.iter().enumerate() {
        for c in 0..img.c {
            let b = (img.px[i * img.c + c] as f32 * bins as f32 / 256.0) as usize;
            hist[s][c * bins + b] += 1.0;
        }
    }
    normalise(hist)
}

fn normalise(mut hist: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    for h in &mut hist {
        let t: f32 = h.iter().sum();
        h.iter_mut().for_each(|v| *v /= t.max(1.0));
    }
    hist
}

fn scharr(p: &[f32], w: usize, h: usize, dx: bool) -> Vec<f32> {
    let at = |x: isize, y: isize| p[reflect(y, h) * w + reflect(x, w)];
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h as isize {
        for x in 0..w as isize {
            out.push(if dx {
                3.0 * (at(x + 1, y - 1) - at(x - 1, y - 1))
                    + 10.0 * (at(x + 1, y) - at(x - 1, y))
                    + 3.0 * (at(x + 1, y + 1) - at(x - 1, y + 1))
            } else {
                3.0 * (at(x - 1, y + 1) - at(x - 1, y - 1))
                    + 10.0 * (at(x, y + 1) - at(x, y - 1))
                    + 3.0 * (at(x + 1, y + 1) - at(x + 1, y - 1))
            });
        }
    }
    out
}

/// Rotates around the centre by `sign`·45°, black outside.
fn rotate45(p: &[f32], w: usize, h: usize, tw: usize, th: usize, sign: f64) -> Vec<f32> {
    let a = std::f64::consts::FRAC_1_SQRT_2;
    let get = |x: isize, y: isize| {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize { 0.0 } else { p[y as usize * w + x as usize] as f64 }
    };
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            let (dx, dy) = (x as f64 - tw as f64 / 2.0, y as f64 - th as f64 / 2.0);
            let sx = a * dx - sign * a * dy + w as f64 / 2.0;
            let sy = sign * a * dx + a * dy + h as f64 / 2.0;
            let (fx, fy) = (sx.floor(), sy.floor());
            let (tx, ty) = (sx - fx, sy - fy);
            let (ix, iy) = (fx as isize, fy as isize);
            out.push(
                ((get(ix, iy) * (1.0 - tx) + get(ix + 1, iy) * tx) * (1.0 - ty)
                    + (get(ix, iy + 1) * (1.0 - tx) + get(ix + 1, iy + 1) * tx) * ty) as f32,
            );
        }
    }
    out
}

fn texture_histograms(img: &Img, seg: &[usize], n: usize) -> Vec<Vec<f32>> {
    let (w, h, bins) = (img.w, img.h, 10);
    let mut hist = vec![vec![0f32; bins * 8 * img.c]; n];
    let side = ((w + h) as f64 * std::f64::consts::FRAC_1_SQRT_2).ceil() as usize + 1;
    for c in 0..img.c {
        let p = img.plane(c);
        let rot = rotate45(&p, w, h, side, side, 1.0);
        let grads = [
            scharr(&p, w, h, true),
            scharr(&p, w, h, false),
            rotate45(&scharr(&rot, side, side, true), side, side, w, h, -1.0),
            rotate45(&scharr(&rot, side, side, false), side, side, w, h, -1.0),
        ];
        for (g, grad) in grads.iter().enumerate() {
            for half in 0..2 {
                let v: Vec<f32> = grad.iter().map(|&x| if half == 0 { x.max(0.0) } else { x.min(0.0) }).collect();
                let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
                let range = (hi - lo).max(1e-6);
                let slot = (c * 8 + g * 2 + half) * bins;
                for (i, &s) in seg.iter().enumerate() {
                    let b = (((v[i] - lo) * 255.0 / range).round() / 25.6) as usize;
                    hist[s][slot + b.min(bins - 1)] += 1.0;
                }
            }
        }
    }
    normalise(hist)
}

/// What makes two regions similar: always one or more of colour, texture, size and fill.
struct Strategy {
    color: Option<Vec<Vec<f32>>>,
    texture: Option<Vec<Vec<f32>>>,
    size: bool,
    fill: bool,
    sizes: Vec<i32>,
    boxes: Vec<Rect>,
    total: f32,
}

impl Strategy {
    fn get(&self, a: usize, b: usize) -> f32 {
        let both = self.sizes[a] + self.sizes[b];
        let (mut sum, mut parts) = (0.0, 0.0);
        for h in self.color.iter().chain(&self.texture) {
            sum += h[a].iter().zip(&h[b]).map(|(x, y)| x.min(*y)).sum::<f32>();
            parts += 1.0;
        }
        if self.size {
            sum += (1.0 - both as f32 / self.total).clamp(0.0, 1.0);
            parts += 1.0;
        }
        if self.fill {
            let empty = self.boxes[a].union(self.boxes[b]).area() - both as i64;
            sum += (1.0 - empty as f32 / self.total).clamp(0.0, 1.0);
            parts += 1.0;
        }
        sum / parts
    }
    fn merge(&mut self, a: usize, b: usize) {
        let (sa, sb) = (self.sizes[a] as f32, self.sizes[b] as f32);
        for h in self.color.iter_mut().chain(&mut self.texture) {
            let m: Vec<f32> = h[a].iter().zip(&h[b]).map(|(x, y)| (x * sa + y * sb) / (sa + sb)).collect();
            h[b].clone_from(&m);
            h[a] = m;
        }
        self.boxes[a] = self.boxes[a].union(self.boxes[b]);
        self.boxes[b] = self.boxes[a];
        self.sizes[a] += self.sizes[b];
        self.sizes[b] = self.sizes[a];
    }
}

fn group(mut s: Strategy, near: &BTreeSet<(usize, usize)>, out: &mut BTreeSet<Rect>) {
    let mut regions: Vec<(usize, Rect)> = s.boxes.iter().copied().enumerate().collect();
    let mut sims: Vec<(f32, usize, usize)> = near.iter().map(|&(a, b)| (s.get(a, b), a, b)).collect();
    while !sims.is_empty() {
        // Last maximum, like taking the back of a sorted list.
        let best = (0..sims.len()).max_by(|&a, &b| sims[a].0.total_cmp(&sims[b].0)).unwrap();
        let (_, from, to) = sims.swap_remove(best);
        let (a, b) = (regions[from], regions[to]);
        regions.push((a.0.min(b.0), a.1.union(b.1)));
        s.merge(a.0, b.0);
        let mut around = Vec::new();
        sims.retain(|&(_, f, t)| {
            let touches_from = f == from || f == to;
            if !touches_from && t != from && t != to {
                return true;
            }
            let other = if touches_from { t } else { f };
            if !around.contains(&other) {
                around.push(other);
            }
            false
        });
        let new = regions.len() - 1;
        for o in around {
            sims.push((s.get(regions[new].0, regions[o].0), new, o));
        }
    }
    out.extend(regions.into_iter().map(|r| r.1));
}

/// Every candidate rectangle (selective search, "fast" or "quality" mode).
pub fn search(img: &Img, k: i32, step: i32, sigma: f64, quality: bool) -> BTreeSet<Rect> {
    let mut out = BTreeSet::new();
    let mut images = vec![img.map3(hsv8), img.map3(lab8())];
    if quality {
        let gray = img.gray();
        let hue = images[0].px.iter().copied().step_by(3).collect();
        let rgi = img.px.as_chunks::<3>().0.iter().zip(&gray.px).flat_map(|(p, &i)| [p[0], p[1], i]).collect();
        images.extend([gray, Img { c: 1, px: hue, ..*img }, Img { px: rgi, ..*img }]);
    }
    let results: Vec<BTreeSet<Rect>> = std::thread::scope(|sc| {
        let jobs: Vec<_> = images
            .iter()
            .flat_map(|im| (0..if quality { 5 } else { 3 }).map(move |i| (im, k + step * i)))
            .map(|(im, k)| {
                sc.spawn(move || {
                    let mut out = BTreeSet::new();
                    let (seg, n) = segment(im, k as f32, sigma, 100);
                    let mut near = BTreeSet::new();
                    let mut sizes = vec![0i32; n];
                    let mut lim = vec![(i32::MAX, i32::MAX, 0, 0); n];
                    for y in 0..im.h {
                        for x in 0..im.w {
                            let s = seg[y * im.w + x];
                            sizes[s] += 1;
                            let l = &mut lim[s];
                            *l = (l.0.min(x as i32), l.1.min(y as i32), l.2.max(x as i32), l.3.max(y as i32));
                            if x > 0 && y > 0 {
                                for o in [seg[y * im.w + x - 1], seg[(y - 1) * im.w + x], seg[(y - 1) * im.w + x - 1]] {
                                    if o != s {
                                        near.insert((s.min(o), s.max(o)));
                                    }
                                }
                            }
                        }
                    }
                    let boxes: Vec<Rect> =
                        lim.iter().map(|l| Rect { x: l.0, y: l.1, w: l.2 - l.0 + 1, h: l.3 - l.1 + 1 }).collect();
                    let texture = Some(texture_histograms(im, &seg, n));
                    let total = (im.w * im.h) as f32;
                    let color = Some(color_histograms(im, &seg, n));
                    let mut kinds = vec![(color, texture.clone(), true, true), (None, texture, true, true)];
                    if quality {
                        kinds.extend([(None, None, false, true), (None, None, true, false)]);
                    }
                    for (color, texture, size, fill) in kinds {
                        let (sizes, boxes) = (sizes.clone(), boxes.clone());
                        group(Strategy { color, texture, size, fill, sizes, boxes, total }, &near, &mut out);
                    }
                    out
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().expect("hilo")).collect()
    });
    results.into_iter().for_each(|r| out.extend(r));
    out
}

fn iou(a: &Rect, b: &Rect) -> f64 {
    let w = ((a.x + a.w).min(b.x + b.w) - a.x.max(b.x)).max(0) as i64;
    let h = ((a.y + a.h).min(b.y + b.h) - a.y.max(b.y)).max(0) as i64;
    let i = w * h;
    let u = a.area() + b.area() - i;
    if u > 0 { i as f64 / u as f64 } else { 0.0 }
}

/// Drops near-duplicates, keeping the largest.
pub fn dedup(mut v: Vec<Rect>) -> Vec<Rect> {
    v.sort_by_key(|r| std::cmp::Reverse(r.area()));
    let mut keep: Vec<Rect> = Vec::new();
    for r in v {
        if keep.iter().all(|k| iou(k, &r) < 0.7) {
            keep.push(r);
        }
    }
    keep
}
