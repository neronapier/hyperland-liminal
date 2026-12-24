//! Images at the size they are drawn.
use crate::{Image, Rect, Sampling, blend::mul};

/// Premultiplied.
#[derive(Debug, PartialEq)]
pub struct Scaled {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Scaled {
    #[inline(always)]
    pub fn get(&self, x: i32, y: i32) -> u32 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.pixels[y * self.width as usize + x]
    }

    /// Between the four closest pixels.
    pub fn smooth(&self, x: f32, y: f32) -> u32 {
        let (x, y) = (x - 0.5, y - 0.5);
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (((x - ix) * 255.0) as u32, ((y - iy) * 255.0) as u32);
        let (ix, iy) = (ix as i32, iy as i32);
        let row = |y| mul(self.get(ix, y), 255 - fx) + mul(self.get(ix + 1, y), fx);
        mul(row(iy), 255 - fy) + mul(row(iy + 1), fy)
    }
}

fn is_sound(i: &Image, pixels: &[u8]) -> bool {
    i.width > 0 && i.height > 0 && pixels.len() as u64 >= i.width as u64 * i.height as u64 * 4
}

#[inline(always)]
fn premultiplied(p: &[u8; 4]) -> u32 {
    let a = p[3] as u32;
    a << 24 | (mul((p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32, a) & 0xff_ffff)
}

/// The part `source` of the image, at `width` × `height`.
pub fn scale(
    image: &Image,
    source: Rect,
    width: u32,
    height: u32,
    how: Sampling,
) -> Option<Scaled> {
    let all = Rect::new(0.0, 0.0, image.width as f32, image.height as f32);
    let s = source.intersect(&all);
    if s.is_empty() || width == 0 || height == 0 {
        return None;
    }
    let raw = image.pixels();
    if !is_sound(image, &raw) {
        return None;
    }
    let iw = image.width as usize;
    let same = s.width == width as f32 && s.height == height as f32;
    if same && s.x.fract() == 0.0 && s.y.fract() == 0.0 {
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height as usize {
            let at = ((s.y as usize + y) * iw + s.x as usize) * 4;
            let row = &raw[at..at + width as usize * 4];
            pixels.extend(row.as_chunks::<4>().0.iter().map(premultiplied));
        }
        return Some(Scaled {
            width,
            height,
            pixels,
        });
    }
    if how == Sampling::Nearest {
        let near = |i: u32, n: u32, from: f32, len: f32, most: u32| {
            ((from + (i as f32 + 0.5) * len / n as f32) as u32).min(most - 1) as usize
        };
        let xs: Vec<_> = (0..width)
            .map(|x| near(x, width, s.x, s.width, image.width))
            .collect();
        let pixels = (0..height).flat_map(|y| {
            let y = near(y, height, s.y, s.height, image.height);
            let line = raw.as_chunks::<4>().0;
            xs.iter().map(move |x| premultiplied(&line[y * iw + x]))
        });
        return Some(Scaled {
            width,
            height,
            pixels: pixels.collect(),
        });
    }
    let across = weights(s.x, s.width, width, image.width);
    let down = weights(s.y, s.height, height, image.height);
    let first = down.iter().map(|w| w.0).min()?;
    let last = down.iter().map(|w| w.0 + w.1.len()).max()?;
    let w = width as usize;
    // First by rows and then by columns, with the alpha multiplied in: what is transparent does not stain.
    let mut middle = vec![[0.0f32; 4]; w * (last - first)];
    in_parallel(&mut middle, w, |n, row| {
        let from = (first + n) * iw * 4;
        let line: Vec<[f32; 4]> = raw[from..from + iw * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let a = p[3] as f32 / 255.0;
                [
                    p[0] as f32 * a,
                    p[1] as f32 * a,
                    p[2] as f32 * a,
                    p[3] as f32,
                ]
            })
            .collect();
        for (o, (at, ws)) in row.iter_mut().zip(&across) {
            let mut v = [0.0f32; 4];
            for (p, k) in line[*at..].iter().zip(ws) {
                for c in 0..4 {
                    v[c] += p[c] * k;
                }
            }
            *o = v;
        }
    });
    let mut pixels = vec![0u32; w * height as usize];
    in_parallel(&mut pixels, w, |y, row| {
        let (at, ws) = &down[y];
        let mut sum = vec![[0.0f32; 4]; w];
        for (n, k) in ws.iter().enumerate() {
            let line = &middle[(at - first + n) * w..][..w];
            for (s, p) in sum.iter_mut().zip(line) {
                for c in 0..4 {
                    s[c] += p[c] * k;
                }
            }
        }
        for (o, v) in row.iter_mut().zip(&sum) {
            let a = v[3].clamp(0.0, 255.0);
            let f = |c: f32| (c.clamp(0.0, a) + 0.5) as u32;
            *o = f(a) << 24 | f(v[0]) << 16 | f(v[1]) << 8 | f(v[2]);
        }
    });
    Some(Scaled {
        width,
        height,
        pixels,
    })
}

/// Runs `f` over each row, in several threads if it is worth it.
fn in_parallel<T: Send>(data: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let threads = if data.len() < 200_000 {
        1
    } else {
        crate::raster::threads()
    };
    let rows = (data.len() / width.max(1)).div_ceil(threads).max(1);
    if threads == 1 {
        return data
            .chunks_mut(width)
            .enumerate()
            .for_each(|(i, r)| f(i, r));
    }
    std::thread::scope(|s| {
        for (n, part) in data.chunks_mut(rows * width).enumerate() {
            let f = &f;
            s.spawn(move || {
                for (i, r) in part.chunks_mut(width).enumerate() {
                    f(n * rows + i, r);
                }
            });
        }
    });
}

/// For each destination pixel, the first one of the source and how much each one counts. Catmull-Rom when enlarging;
/// when reducing, wide enough to count every pixel.
fn weights(from: f32, len: f32, to: u32, most: u32) -> Vec<(usize, Vec<f32>)> {
    let step = len / to as f32;
    let wide = step.max(1.0);
    let kernel = |x: f32| {
        let x = x.abs();
        if x < 1.0 {
            (1.5 * x - 2.5) * x * x + 1.0
        } else if x < 2.0 {
            ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
        } else {
            0.0
        }
    };
    let last = most as i64 - 1;
    (0..to)
        .map(|i| {
            let c = from + (i as f32 + 0.5) * step - 0.5;
            let a = (c - 2.0 * wide).ceil() as i64;
            let b = (c + 2.0 * wide).floor() as i64;
            let (x, y) = (a.clamp(0, last), b.clamp(0, last));
            let mut w = vec![0.0; (y - x + 1) as usize];
            for n in a..=b {
                // Outside, the one at the edge repeats.
                w[(n.clamp(0, last) - x) as usize] += kernel((n as f32 - c) / wide);
            }
            let sum: f32 = w.iter().sum();
            if sum.abs() > 1e-6 {
                w.iter_mut().for_each(|v| *v /= sum);
            } else {
                w[0] = 1.0;
            }
            (x as usize, w)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(w: u32, h: u32, p: [u8; 4]) -> Image {
        Image::new(w, h, p.repeat((w * h) as usize))
    }

    #[test]
    fn a_plain_color_stays() {
        let i = plain(37, 23, [200, 100, 50, 255]);
        for (w, h) in [(5, 4), (37, 23), (90, 100)] {
            let s = scale(&i, Rect::new(0.0, 0.0, 37.0, 23.0), w, h, Sampling::Smooth).unwrap();
            assert!(s.pixels.iter().all(|p| *p == 0xffc8_6432), "{w}×{h}");
        }
    }

    #[test]
    fn reducing_counts_every_pixel() {
        let mut pixels = [0, 0, 0, 255].repeat(64 * 64);
        for (n, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if (n % 64 + n / 64) % 2 == 0 {
                p[..3].fill(255);
            }
        }
        let i = Image::new(64, 64, pixels);
        let s = scale(&i, Rect::new(0.0, 0.0, 64.0, 64.0), 8, 8, Sampling::Smooth).unwrap();
        assert!(s.pixels.iter().all(|p| (p & 255).abs_diff(128) < 6));
    }

    #[test]
    fn broken_images_are_not_drawn() {
        let i = Image::new(4, 4, vec![0; 10]);
        assert_eq!(
            scale(&i, Rect::new(0.0, 0.0, 4.0, 4.0), 4, 4, Sampling::Smooth),
            None
        );
    }
}
