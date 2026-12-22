//! Colour quantizer of `materialyoucolor` (Google's C++ version). The `material_colors` one is
//! ported from another language and picks other clusters, so wallpapers would change colour.
use material_colors::{
    color::{Lab, Rgb},
    quantize::{Quantizer, QuantizerWu},
};
use std::collections::{BTreeMap, HashMap};

/// Up to `max` representative colours and how many pixels each one stands for.
pub fn quantize(pixels: &[Rgb], max: usize) -> BTreeMap<u32, u32> {
    let mut index = HashMap::new();
    let mut points: Vec<(Lab, u32)> = Vec::new();
    for p in pixels {
        let i = *index.entry(*p).or_insert_with(|| {
            points.push((Lab::from(*p), 0));
            points.len() - 1
        });
        points[i].1 += 1;
    }
    let mut clusters: Vec<Lab> =
        QuantizerWu::quantize(pixels, max).color_to_count.into_keys().map(Lab::from).take(points.len()).collect();
    let mut out = BTreeMap::new();
    if clusters.is_empty() {
        return out;
    }
    let mut random = Rand::new(42688);
    let mut of: Vec<usize> = points.iter().map(|_| random.next() as usize % clusters.len()).collect();
    let mut counts = vec![0; clusters.len()];
    for round in 0..100 {
        let between: Vec<Vec<f64>> = clusters.iter().map(|a| clusters.iter().map(|b| distance(a, b)).collect()).collect();
        let mut moved = false;
        for ((p, _), of) in points.iter().zip(&mut of) {
            let before = distance(p, &clusters[*of]);
            let (mut least, mut best) = (before, *of);
            for (j, c) in clusters.iter().enumerate() {
                // Triangle inequality: these can't be closer.
                if between[*of][j] < 4.0 * before {
                    let d = distance(p, c);
                    if d < least {
                        (least, best) = (d, j);
                    }
                }
            }
            // "> 3" in the source, but on an integer abs().
            if before.sqrt() - least.sqrt() >= 4.0 {
                moved = true;
                *of = best;
            }
        }
        if !moved && round > 0 {
            break;
        }
        let mut sums = vec![[0.0; 3]; clusters.len()];
        counts.fill(0);
        for ((p, n), &of) in points.iter().zip(&of) {
            counts[of] += n;
            for (s, v) in sums[of].iter_mut().zip([p.l, p.a, p.b]) {
                *s += v * *n as f64;
            }
        }
        for ((c, s), &n) in clusters.iter_mut().zip(&sums).zip(&counts) {
            *c = if n == 0 { Lab::new(0.0, 0.0, 0.0) } else { Lab::new(s[0] / n as f64, s[1] / n as f64, s[2] / n as f64) };
        }
    }
    for (c, n) in clusters.into_iter().zip(counts).filter(|c| c.1 > 0) {
        *out.entry(rgb(&c)).or_default() += n;
    }
    out
}

fn distance(a: &Lab, b: &Lab) -> f64 {
    (a.l - b.l) * (a.l - b.l) + (a.a - b.a) * (a.a - b.a) + (a.b - b.b) * (a.b - b.b)
}

/// Lab to RGB with the C++ library's rounded matrix, which moves some colours by one.
fn rgb(c: &Lab) -> u32 {
    let fy = (c.l + 16.0) / 116.0;
    let inv = |f: f64| if f * f * f > 216.0 / 24389.0 { f * f * f } else { (116.0 * f - 16.0) / (24389.0 / 27.0) };
    let (x, y, z) = (inv(c.a / 500.0 + fy) * 95.047, inv(fy) * 100.0, inv(fy - c.b / 200.0) * 108.883);
    let channel = |m: [f64; 3]| {
        let v = (m[0] * x + m[1] * y + m[2] * z) / 100.0;
        let v = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0).round().clamp(0.0, 255.0) as u32
    };
    channel([3.2406, -1.5372, -0.4986]) << 16 | channel([-0.9689, 1.8758, 0.0415]) << 8 | channel([0.0557, -0.2040, 1.0570])
}

/// glibc's rand(), which decides the starting clusters.
struct Rand(Vec<u32>);

impl Rand {
    fn new(seed: i32) -> Self {
        let mut r = vec![seed];
        for i in 1..31 {
            r.push((16807 * r[i - 1] as i64).rem_euclid(2147483647) as i32);
        }
        let mut s = Self(r.into_iter().map(|v| v as u32).collect());
        for i in 31..34 {
            s.0.push(s.0[i - 31]);
        }
        (0..310).for_each(|_| {
            s.next();
        });
        s
    }
    fn next(&mut self) -> u32 {
        let n = self.0.len();
        self.0.push(self.0[n - 31].wrapping_add(self.0[n - 3]));
        self.0[n] >> 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_rand_as_glibc() {
        let mut r = Rand::new(42688);
        // SAFETY: only this test uses the C generator.
        unsafe { libc::srand(42688) };
        for _ in 0..1000 {
            assert_eq!(r.next() as i32, unsafe { libc::rand() });
        }
    }

    #[test]
    fn few_colours() {
        let (a, b) = (Rgb::new(255, 0, 0), Rgb::new(0, 0, 255));
        assert_eq!(quantize(&[a, b, a], 128), BTreeMap::from([(a.as_u32(), 2), (b.as_u32(), 1)]));
        assert!(quantize(&[], 128).is_empty());
    }
}
