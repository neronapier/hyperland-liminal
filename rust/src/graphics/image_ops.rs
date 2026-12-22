//! Image loading, resizing and colour conversion shared by the colour and region tools.
use crate::util::{fail, run_for};
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::{
    io::Cursor,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

/// For ffmpeg and ImageMagick with one file.
pub const LIMIT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Image,
    Video,
}

/// By its extension. FileUtils.qml has the same list of videos.
pub fn kind(path: &Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "avif" | "bmp" | "svg" | "gif" | "tif" | "tiff" | "jxl" | "heic" | "heif" => {
            Some(Kind::Image)
        }
        "mp4" | "webm" | "mkv" | "avi" | "mov" | "m4v" | "ogv" | "wmv" | "flv" | "mpg" | "mpeg" => Some(Kind::Video),
        _ => None,
    }
}

/// Interleaved 8-bit image.
#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub c: usize,
    pub px: Vec<u8>,
}

type Axis = Vec<(isize, Vec<f64>)>;

/// Calls `job` with the number and the contents of every row, sharing them among the processors.
fn rows<T: Send>(data: &mut [T], len: usize, job: impl Fn(usize, &mut [T]) + Sync) {
    // More threads than this cost more to start than what they save.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let len = len.max(1);
    let each = (data.len() / len).div_ceil(threads).max(1);
    let part = |n: usize, rows: &mut [T]| rows.chunks_exact_mut(len).enumerate().for_each(|(i, r)| job(n * each + i, r));
    std::thread::scope(|s| {
        let mut parts = data.chunks_mut(each * len).enumerate();
        let first = parts.next();
        for (n, rows) in parts {
            let part = &part;
            s.spawn(move || part(n, rows));
        }
        if let Some((n, rows)) = first {
            part(n, rows);
        }
    });
}

/// Resizes one row of `C` channels.
fn across<const C: usize>(src: &[u8], out: &mut [f64], x: &Axis, round: fn(f64) -> f64) {
    let src = src.as_chunks::<C>().0;
    for (o, (first, ws)) in out.as_chunks_mut::<C>().0.iter_mut().zip(x) {
        let mut sum = [0f64; C];
        let mut add = |p: &[u8; C], wt: f64| (0..C).for_each(|i| sum[i] += wt * p[i] as f64);
        match usize::try_from(*first).ok().and_then(|f| src.get(f..f + ws.len())) {
            Some(near) => near.iter().zip(ws).for_each(|(p, wt)| add(p, *wt)),
            // Beyond the edges, the last pixel repeats.
            None => ws.iter().enumerate().for_each(|(k, wt)| {
                add(&src[(first + k as isize).clamp(0, src.len() as isize - 1) as usize], *wt);
            }),
        }
        *o = sum.map(round);
    }
}

/// Rectangle inside an image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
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
    let mut img = eight_bits(DynamicImage::from_decoder(dec).ok()?);
    img.apply_orientation(turn);
    Some(img)
}

/// Keeps the high byte of 16-bit images, like libpng; the `image` crate rounds instead.
fn eight_bits(img: DynamicImage) -> DynamicImage {
    use DynamicImage::*;
    fn high<P: image::Pixel<Subpixel = u16> + 'static, Q: image::Pixel<Subpixel = u8> + 'static>(
        b: image::ImageBuffer<P, Vec<u16>>,
    ) -> image::ImageBuffer<Q, Vec<u8>> {
        let (w, h) = b.dimensions();
        image::ImageBuffer::from_raw(w, h, b.into_raw().into_iter().map(|v| (v >> 8) as u8).collect()).unwrap()
    }
    match img {
        ImageLuma16(b) => ImageLuma8(high(b)),
        ImageLumaA16(b) => ImageLumaA8(high(b)),
        ImageRgb16(b) => ImageRgb8(high(b)),
        ImageRgba16(b) => ImageRgba8(high(b)),
        other => other,
    }
}

pub fn from_bytes(bytes: &[u8]) -> Option<DynamicImage> {
    decode(bytes)
}

/// ImageMagick reading `path`. By stdin: it gives a meaning to some characters of file names.
fn magick(path: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| fail(path, e))?;
    let mut cmd = Command::new("magick");
    let out = run_for(LIMIT, cmd.args(args).stdin(file).stdout(Stdio::piped()).stderr(Stdio::null()))?;
    if out.status.success() { Ok(out.stdout) } else { Err(unreadable(path)) }
}

fn unreadable(path: &Path) -> String {
    format!("no se pudo leer la imagen {}", path.display())
}

/// Opens any image; formats we don't decode (AVIF, JXL, SVG…) go through ImageMagick.
pub fn open(path: &Path) -> Result<DynamicImage, String> {
    let bytes = std::fs::read(path).map_err(|e| fail(path, e))?;
    if let Some(i) = decode(&bytes) {
        return Ok(i);
    }
    decode(&magick(path, &["-[0]", "png:-"])?).ok_or_else(|| unreadable(path))
}

/// Width and height, without decoding the pixels.
pub fn size(path: &Path) -> Result<(u32, u32), String> {
    let reader = ImageReader::open(path).and_then(ImageReader::with_guessed_format).map_err(|e| fail(path, e))?;
    if let Ok(s) = reader.into_dimensions() {
        return Ok(s);
    }
    let text = magick(path, &["identify", "-ping", "-format", "%w %h", "-[0]"])?;
    let both = String::from_utf8_lossy(&text).split_once(' ').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    both.ok_or_else(|| unreadable(path))
}

impl Img {
    pub fn rgb(d: &DynamicImage) -> Self {
        let b = d.to_rgb8();
        Self { w: b.width() as usize, h: b.height() as usize, c: 3, px: b.into_raw() }
    }

    /// Four channels, colour multiplied by alpha: how Pillow resizes transparent images.
    pub fn premultiplied(d: &DynamicImage) -> Self {
        let b = d.to_rgba8();
        let (w, h) = (b.width() as usize, b.height() as usize);
        let mul = |v: u8, a: u8| {
            let t = v as u32 * a as u32 + 128;
            (((t >> 8) + t) >> 8) as u8
        };
        let px = b
            .into_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [mul(p[0], p[3]), mul(p[1], p[3]), mul(p[2], p[3]), p[3]])
            .collect();
        Self { w, h, c: 4, px }
    }

    pub fn unpremultiplied(&self) -> Self {
        let div = |v: u8, a: u8| if a == 0 { v } else { (v as u32 * 255 / a as u32).min(255) as u8 };
        let px = self.px.as_chunks::<4>().0.iter().flat_map(|p| [div(p[0], p[3]), div(p[1], p[3]), div(p[2], p[3])]).collect();
        Self { c: 3, px, ..*self }
    }

    /// Grey as libpng computes it, which truncates.
    pub fn gray_png(&self) -> Self {
        let luma = |p: &[u8; 3]| ((p[0] as u32 * 9797 + p[1] as u32 * 19234 + p[2] as u32 * 3737) >> 15) as u8;
        Self { w: self.w, h: self.h, c: 1, px: self.px.as_chunks::<3>().0.iter().map(luma).collect() }
    }

    pub fn gray(&self) -> Self {
        let px = self.px.as_chunks::<3>().0.iter().map(|p| luma(p[0], p[1], p[2])).collect();
        Self { w: self.w, h: self.h, c: 1, px }
    }

    /// Separable resize: each axis gives the first source index and the weights of every output pixel.
    fn separable(&self, x: &Axis, y: &Axis, mid_round: fn(f64) -> f64, round: fn(f64) -> f64) -> Self {
        let (w, h, c) = (x.len(), y.len(), self.c);
        // Only the source rows in use.
        let top = y.iter().map(|a| a.0).min().unwrap_or(0).clamp(0, self.h as isize - 1) as usize;
        let end = y.iter().map(|a| a.0 + a.1.len() as isize).max().unwrap_or(0).clamp(1, self.h as isize) as usize;
        let mut mid = vec![0f64; w * (end - top) * c];
        rows(&mut mid, w * c, |n, out| {
            let src = &self.px[(top + n) * self.w * c..][..self.w * c];
            // A fixed number of channels lets the compiler unroll the inner loop.
            match c {
                1 => across::<1>(src, out, x, mid_round),
                3 => across::<3>(src, out, x, mid_round),
                _ => across::<4>(src, out, x, mid_round),
            }
        });
        let mut px = vec![0u8; w * h * c];
        rows(&mut px, w * c, |n, out| {
            let (first, ws) = &y[n];
            let mut acc = vec![0f64; w * c];
            for (k, wt) in ws.iter().enumerate() {
                let p = (first + k as isize).clamp(0, self.h as isize - 1) as usize - top;
                for (a, m) in acc.iter_mut().zip(&mid[p * w * c..(p + 1) * w * c]) {
                    *a += wt * m;
                }
            }
            for (o, a) in out.iter_mut().zip(&acc) {
                *o = round(*a) as u8;
            }
        });
        Self { w, h, c, px }
    }

    /// Pillow's resize (antialiased when shrinking).
    pub fn resize_pillow(&self, w: usize, h: usize, support: f64, f: fn(f64) -> f64) -> Self {
        // Weights have 22 fractional bits.
        const UNIT: f64 = (1 << 22) as f64;
        let axis = |from: usize, to: usize| -> Axis {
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
                    ws.iter_mut().for_each(|w| *w = (*w / t * UNIT + 0.5 * w.signum()).trunc() / UNIT);
                    (lo, ws)
                })
                .collect()
        };
        let round = |v: f64| (v + 0.5).floor().clamp(0.0, 255.0);
        self.separable(&axis(self.w, w), &axis(self.h, h), round, round)
    }

    /// Averages the covered area (OpenCV's INTER_AREA when shrinking).
    pub fn resize_area(&self, w: usize, h: usize) -> Self {
        if self.w.is_multiple_of(w) && self.h.is_multiple_of(h) {
            return self.resize_blocks(w, h);
        }
        let axis = |from: usize, to: usize| -> Axis {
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
        self.separable(&axis(self.w, w), &axis(self.h, h), |v| v, f64::round_ties_even)
    }

    /// Averages whole blocks of pixels. OpenCV rounds ties to even, but not in blocks of 2x2.
    fn resize_blocks(&self, w: usize, h: usize) -> Self {
        let (bw, bh, c) = (self.w / w, self.h / h, self.c);
        let mut px = vec![0u8; w * h * c];
        rows(&mut px, w * c, |y, out| {
            let mut sums = vec![0u32; w * c];
            for row in self.px[y * bh * self.w * c..(y + 1) * bh * self.w * c].chunks_exact(self.w * c) {
                for (s, block) in sums.chunks_exact_mut(c).zip(row.chunks_exact(bw * c)) {
                    for p in block.chunks_exact(c) {
                        s.iter_mut().zip(p).for_each(|(s, v)| *s += *v as u32);
                    }
                }
            }
            let scale = 1.0 / (bw * bh) as f32;
            let half = bw == 2 && bh == 2;
            for (o, s) in out.iter_mut().zip(sums) {
                *o = if half { (s + 2) / 4 } else { (s as f32 * scale).round_ties_even() as u32 } as u8;
            }
        });
        Self { w, h, c, px }
    }

    /// Resizes to `w`x`h` and keeps only `part`, with OpenCV's INTER_LANCZOS4: 8 taps, no
    /// antialiasing, 11-bit weights.
    pub fn resize_lanczos4(&self, w: usize, h: usize, part: Part) -> Self {
        if (w, h) == (self.w, self.h) {
            return self.crop(part.x, part.y, part.w, part.h);
        }
        let axis = |from: usize, to: usize, start: usize, len: usize| -> Axis {
            let scale = from as f64 / to as f64;
            (start..start + len)
                .map(|i| {
                    let c = ((i as f64 + 0.5) * scale - 0.5) as f32 as f64;
                    let lo = c.floor() as isize - 3;
                    let mut ws: Vec<f64> = (0..8).map(|k| lanczos((lo + k) as f64 - c, 4.0)).collect();
                    let t: f64 = ws.iter().sum();
                    ws.iter_mut().for_each(|w| *w = (*w / t * 2048.0).round_ties_even() / 2048.0);
                    (lo, ws)
                })
                .collect()
        };
        let round = |v: f64| (v + 0.5).floor().clamp(0.0, 255.0);
        self.separable(&axis(self.w, w, part.x, part.w), &axis(self.h, h, part.y, part.h), |v| v, round)
    }

    pub fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Self {
        let mut px = Vec::with_capacity(w * h * self.c);
        for r in y..y + h {
            px.extend_from_slice(&self.px[(r * self.w + x) * self.c..(r * self.w + x + w) * self.c]);
        }
        Self { w, h, c: self.c, px }
    }

    /// Draws a rectangle outline inside the given bounds.
    pub fn outline(&mut self, x: usize, y: usize, w: usize, h: usize, thick: usize, color: [u8; 3]) {
        for py in y..(y + h).min(self.h) {
            for px in x..(x + w).min(self.w) {
                if px < x + thick || py < y + thick || px + thick >= x + w || py + thick >= y + h {
                    self.px[(py * self.w + px) * 3..][..3].copy_from_slice(&color);
                }
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        image::save_buffer(path, &self.px, self.w as u32, self.h as u32, image::ExtendedColorType::Rgb8)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn plane(&self, ch: usize) -> Vec<f32> {
        self.px.iter().skip(ch).step_by(self.c).map(|&v| v as f32).collect()
    }

    pub fn map3(&self, f: impl Fn(u8, u8, u8) -> [u8; 3]) -> Self {
        let px = self.px.as_chunks::<3>().0.iter().flat_map(|p| f(p[0], p[1], p[2])).collect();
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
    ((r as u32 * 9798 + g as u32 * 19235 + b as u32 * 3735 + (1 << 14)) >> 15) as u8
}

/// 8-bit HSV as OpenCV computes it (hue halved, fixed point).
pub fn hsv8(r: u8, g: u8, b: u8) -> [u8; 3] {
    let (r, g, b) = (r as i32, g as i32, b as i32);
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    let div = |n: i32, by: i32| if by == 0 { 0 } else { ((n << 12) as f64 / by as f64).round_ties_even() as i32 };
    let s = (d * div(255, v) + (1 << 11)) >> 12;
    let h = if v == r {
        g - b
    } else if v == g {
        b - r + 2 * d
    } else {
        r - g + 4 * d
    };
    let h = (h * div(180, 6 * d) + (1 << 11)) >> 12;
    [(if h < 0 { h + 180 } else { h }) as u8, s as u8, v as u8]
}

/// 8-bit CIE Lab as OpenCV computes it (fixed point with tables).
pub fn lab8() -> impl Fn(u8, u8, u8) -> [u8; 3] {
    let gamma: Vec<i32> = (0..256)
        .map(|i| {
            let v = i as f64 / 255.0;
            let v = if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            (v * 2040.0).round_ties_even() as i32
        })
        .collect();
    let cube: Vec<i32> = (0..3072)
        .map(|i| {
            let v = i as f64 / 2040.0;
            let v = if v < 216.0 / 24389.0 { v * (841.0 / 108.0) + 16.0 / 116.0 } else { v.cbrt() };
            (v * 32768.0).round_ties_even() as i32
        })
        .collect();
    let row = |c: [f64; 3], white: f64| c.map(|v| (v / white * 4096.0).round_ties_even() as i32);
    let x = row([0.412453, 0.357580, 0.180423], 0.950456);
    let y = row([0.212671, 0.715160, 0.072169], 1.0);
    let z = row([0.019334, 0.119193, 0.950227], 1.088754);
    move |r, g, b| {
        let (r, g, b) = (gamma[r as usize], gamma[g as usize], gamma[b as usize]);
        let f = |c: [i32; 3]| cube[((r * c[0] + g * c[1] + b * c[2] + 2048) >> 12) as usize];
        let (fx, fy, fz) = (f(x), f(y), f(z));
        let q = |v: i32| ((v + (1 << 14)) >> 15).clamp(0, 255) as u8;
        [q(296 * fy - 1336934), q(500 * (fx - fy) + (128 << 15)), q(200 * (fy - fz) + (128 << 15))]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind(Path::new("/a b/c.x.MP4")), Some(Kind::Video));
        assert_eq!(kind(Path::new("a.jpg")), Some(Kind::Image));
        assert_eq!((kind(Path::new("/mp4")), kind(Path::new("a.txt"))), (None, None));
    }

    /// The interface has to agree on what is a video.
    #[test]
    fn same_videos_in_the_interface() {
        let qml = include_str!("../../../dots/.config/quickshell/ii/modules/common/functions/FileUtils.qml");
        let list = regex::Regex::new(r"/\\\.\(([a-z0-9|]+)\)\$/i").unwrap().captures(qml).expect("isVideo")[1].to_owned();
        assert_eq!(list.split('|').count(), 11);
        for e in list.split('|') {
            assert_eq!(kind(Path::new(&format!("x.{e}"))), Some(Kind::Video), "{e}");
        }
    }

    #[test]
    fn broken_images_are_rejected() {
        let file = std::env::temp_dir().join(format!("liminal-rota-{}.jpg", std::process::id()));
        std::fs::write(&file, "<html>404</html>").unwrap();
        assert!(size(&file).is_err() && open(&file).is_err());
        DynamicImage::new_rgb8(7, 5).save(&file).unwrap();
        assert_eq!(size(&file), Ok((7, 5)));
        std::fs::remove_file(&file).unwrap();
    }
}
