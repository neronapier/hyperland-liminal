//! Image loading, resizing and colour conversion shared by the colour and region tools.
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::{io::Cursor, path::Path, process::Command};

/// Interleaved 8-bit image.
#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub c: usize,
    pub px: Vec<u8>,
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    if reader.format() == Some(image::ImageFormat::Gif) {
        // First frames are often blank: use the second one when there is one.
        use image::AnimationDecoder;
        let frames = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?.into_frames();
        let two: Vec<_> = frames.take(2).filter_map(Result::ok).collect();
        return two.into_iter().last().map(|f| DynamicImage::ImageRgba8(f.into_buffer()));
    }
    let mut dec = reader.into_decoder().ok()?;
    let turn = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(dec).ok()?;
    img.apply_orientation(turn);
    Some(img)
}

pub fn from_bytes(bytes: &[u8]) -> Option<DynamicImage> {
    decode(bytes)
}

/// Opens any image; formats we don't decode (AVIF, JXL, SVG…) go through ImageMagick.
pub fn open(path: &Path) -> Result<DynamicImage, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(i) = decode(&bytes) {
        return Ok(i);
    }
    let out = Command::new("magick").arg(path).arg("png:-").output().map_err(|e| format!("magick: {e}"))?;
    decode(&out.stdout).ok_or_else(|| format!("no se pudo leer la imagen {}", path.display()))
}

impl Img {
    pub fn rgb(d: &DynamicImage) -> Self {
        let b = d.to_rgb8();
        Self { w: b.width() as usize, h: b.height() as usize, c: 3, px: b.into_raw() }
    }

    pub fn gray(&self) -> Self {
        let px = self.px.chunks_exact(3).map(|p| luma(p[0], p[1], p[2])).collect();
        Self { w: self.w, h: self.h, c: 1, px }
    }

    /// Separable resize. `weights(i)` gives the first source index and weights of output `i`.
    fn separable(&self, w: usize, h: usize, x: &[(isize, Vec<f64>)], y: &[(isize, Vec<f64>)], round_between: bool) -> Self {
        let c = self.c;
        let mut mid = vec![0f64; w * self.h * c];
        for row in 0..self.h {
            let src = &self.px[row * self.w * c..(row + 1) * self.w * c];
            for (i, (first, ws)) in x.iter().enumerate() {
                for ch in 0..c {
                    let mut s = 0.0;
                    for (k, wt) in ws.iter().enumerate() {
                        let p = (first + k as isize).clamp(0, self.w as isize - 1) as usize;
                        s += wt * src[p * c + ch] as f64;
                    }
                    mid[(row * w + i) * c + ch] = if round_between { (s + 0.5).floor().clamp(0.0, 255.0) } else { s };
                }
            }
        }
        let mut px = vec![0u8; w * h * c];
        let mut acc = vec![0f64; w * c];
        for (j, (first, ws)) in y.iter().enumerate() {
            acc.fill(0.0);
            for (k, wt) in ws.iter().enumerate() {
                let p = (first + k as isize).clamp(0, self.h as isize - 1) as usize;
                for (a, m) in acc.iter_mut().zip(&mid[p * w * c..(p + 1) * w * c]) {
                    *a += wt * m;
                }
            }
            for (o, a) in px[j * w * c..(j + 1) * w * c].iter_mut().zip(&acc) {
                *o = (a + 0.5).floor().clamp(0.0, 255.0) as u8;
            }
        }
        Self { w, h, c, px }
    }

    /// Pillow's resize (antialiased when shrinking).
    pub fn resize_pillow(&self, w: usize, h: usize, support: f64, f: fn(f64) -> f64) -> Self {
        let axis = |from: usize, to: usize| -> Vec<(isize, Vec<f64>)> {
            let scale = from as f64 / to as f64;
            let fs = scale.max(1.0);
            let sup = support * fs;
            (0..to)
                .map(|i| {
                    let center = (i as f64 + 0.5) * scale;
                    let lo = ((center - sup + 0.5) as isize).max(0);
                    let hi = ((center + sup + 0.5) as isize).min(from as isize);
                    let mut ws: Vec<f64> = (lo..hi).map(|x| f((x as f64 - center + 0.5) / fs)).collect();
                    let t: f64 = ws.iter().sum();
                    ws.iter_mut().for_each(|w| *w /= t);
                    (lo, ws)
                })
                .collect()
        };
        self.separable(w, h, &axis(self.w, w), &axis(self.h, h), true)
    }

    /// Averages the covered area (OpenCV's INTER_AREA when shrinking).
    pub fn resize_area(&self, w: usize, h: usize) -> Self {
        let axis = |from: usize, to: usize| -> Vec<(isize, Vec<f64>)> {
            let scale = from as f64 / to as f64;
            (0..to)
                .map(|i| {
                    let (a, b) = (i as f64 * scale, ((i + 1) as f64 * scale).min(from as f64));
                    let lo = a.floor() as isize;
                    let hi = (b.ceil() as isize).max(lo + 1);
                    let mut ws: Vec<f64> =
                        (lo..hi).map(|x| ((x + 1) as f64).min(b) - (x as f64).max(a)).map(|v| v.max(0.0)).collect();
                    let t: f64 = ws.iter().sum();
                    ws.iter_mut().for_each(|w| *w /= t);
                    (lo, ws)
                })
                .collect()
        };
        self.separable(w, h, &axis(self.w, w), &axis(self.h, h), false)
    }

    /// 8-tap Lanczos without antialiasing (OpenCV's INTER_LANCZOS4).
    pub fn resize_lanczos4(&self, w: usize, h: usize) -> Self {
        let axis = |from: usize, to: usize| -> Vec<(isize, Vec<f64>)> {
            let scale = from as f64 / to as f64;
            (0..to)
                .map(|i| {
                    let c = (i as f64 + 0.5) * scale - 0.5;
                    let lo = c.floor() as isize - 3;
                    let mut ws: Vec<f64> = (0..8).map(|k| lanczos((lo + k) as f64 - c, 4.0)).collect();
                    let t: f64 = ws.iter().sum();
                    ws.iter_mut().for_each(|w| *w /= t);
                    (lo, ws)
                })
                .collect()
        };
        self.separable(w, h, &axis(self.w, w), &axis(self.h, h), false)
    }

    pub fn center_crop(self, tw: usize, th: usize) -> Self {
        if self.w == tw && self.h == th {
            return self;
        }
        let x = self.w.saturating_sub(tw) / 2;
        let y = self.h.saturating_sub(th) / 2;
        let (w, h) = (tw.min(self.w - x), th.min(self.h - y));
        self.crop(x, y, w, h)
    }

    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Self {
        let mut px = Vec::with_capacity(w * h * self.c);
        for r in y..y + h {
            px.extend_from_slice(&self.px[(r * self.w + x) * self.c..(r * self.w + x + w) * self.c]);
        }
        Self { w, h, c: self.c, px }
    }

    pub fn plane(&self, ch: usize) -> Vec<f32> {
        self.px.iter().skip(ch).step_by(self.c).map(|&v| v as f32).collect()
    }

    pub fn map3(&self, f: impl Fn(u8, u8, u8) -> [u8; 3]) -> Self {
        let px = self.px.chunks_exact(3).flat_map(|p| f(p[0], p[1], p[2])).collect();
        Self { w: self.w, h: self.h, c: 3, px }
    }
}

pub fn bicubic(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

fn lanczos(x: f64, a: f64) -> f64 {
    if x.abs() < 1e-9 {
        return 1.0;
    }
    if x.abs() >= a {
        return 0.0;
    }
    let p = std::f64::consts::PI * x;
    a * p.sin() * (p / a).sin() / (p * p)
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((r as u32 * 4899 + g as u32 * 9617 + b as u32 * 1868 + 8192) >> 14) as u8
}

/// 8-bit HSV as OpenCV stores it (hue halved).
pub fn hsv8(r: u8, g: u8, b: u8) -> [u8; 3] {
    let (r, g, b) = (r as f64, g as f64, b as f64);
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    let s = if v > 0.0 { 255.0 * d / v } else { 0.0 };
    let h = if d == 0.0 {
        0.0
    } else if v == r {
        60.0 * (g - b) / d
    } else if v == g {
        120.0 + 60.0 * (b - r) / d
    } else {
        240.0 + 60.0 * (r - g) / d
    };
    let h = (h.rem_euclid(360.0) / 2.0).round() as i32 % 180;
    [h as u8, s.round() as u8, v as u8]
}

/// 8-bit CIE Lab as OpenCV stores it.
pub fn lab8(r: u8, g: u8, b: u8) -> [u8; 3] {
    let lin = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let x = (0.412453 * r + 0.357580 * g + 0.180423 * b) / 0.950456;
    let y = 0.212671 * r + 0.715160 * g + 0.072169 * b;
    let z = (0.019334 * r + 0.119193 * g + 0.950227 * b) / 1.088754;
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let l = if y > 0.008856 { 116.0 * y.cbrt() - 16.0 } else { 903.3 * y };
    let q = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    [q(l * 2.55), q(500.0 * (f(x) - f(y)) + 128.0), q(200.0 * (f(y) - f(z)) + 128.0)]
}
