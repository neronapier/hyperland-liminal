//! Wallpapers. Computed in linear light and dithered, so that the long gradients show no bands.
use crate::Res;
use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use std::{fs::File, io::BufWriter, path::Path, thread};

type C = [f32; 3];

fn c(hex: u32) -> C {
    [16, 8, 0].map(|s| {
        let v = ((hex >> s) & 255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
}
fn mix(a: C, b: C, t: f32) -> C {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}
fn add(a: C, b: C, t: f32) -> C {
    [0, 1, 2].map(|i| a[i] + b[i] * t)
}
fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Distance to an arch: half width `r`, top at `top`, open below. Negative inside.
fn arch(x: f32, y: f32, cx: f32, top: f32, r: f32) -> f32 {
    let dy = (top + r - y).max(0.0);
    (x - cx).hypot(dy) - r
}
/// 1 inside a shape and 0 outside, over `w`.
fn inside(d: f32, w: f32) -> f32 {
    step(w, -w, d)
}

struct Room {
    wall: [C; 2],
    floor: [C; 2],
    jamb: C,
    sky: [C; 3],
    beam: C,
    glow: f32,
    /// Colour of the light on the wall, and how much of it near and far.
    halo: C,
    reach: [f32; 2],
}

/// The mark of Liminal OS as a place: the opening, and its light on the floor.
fn room(x: f32, y: f32, px: f32, p: &Room) -> C {
    const CX: f32 = 1.04;
    const R: f32 = 0.15;
    const TOP: f32 = 0.2;
    const GROUND: f32 = 0.735;
    let d = arch(x, y, CX, TOP, R);
    if y < GROUND {
        let out = d.max(0.0);
        let mut wall = mix(p.wall[0], p.wall[1], step(-0.1, 1.9, x * 0.55 + y));
        wall = add(wall, p.halo, (-out / 0.05).exp() * p.reach[0] + (-out / 0.34).exp() * p.reach[1]);
        // Where the wall meets the floor there is always less light.
        wall = mix(wall, p.floor[1], 0.35 * (-(GROUND - y) / 0.03).exp());
        let v = (y - TOP) / (GROUND - TOP);
        let sky = mix(mix(p.sky[0], p.sky[1], step(-0.1, 0.72, v)), p.sky[2], step(0.35, 1.05, v));
        // The thickness of the wall, on the side that faces the light.
        let far = arch(x, y, CX + 0.022, TOP + 0.012, R);
        let open = mix(mix(p.jamb, p.sky[1], 0.25 * v), sky, inside(far, px));
        mix(wall, open, inside(d, px))
    } else {
        let t = y - GROUND;
        let floor = mix(p.floor[0], p.floor[1], t / (1.0 - GROUND));
        let soft = px + t * 0.13;
        let center = CX + t * 1.25;
        let half = R + t * 0.22;
        let beam = inside((x - center).abs() - half, soft);
        let near = (x - center).abs() - half;
        let floor = add(floor, p.beam, p.glow * 0.13 * (-near.max(0.0) / 0.2).exp() * (-t / 0.3).exp());
        mix(floor, p.beam, beam * (0.9 * (-t / 0.17).exp() + 0.06))
    }
}

/// Arches one behind another, towards the light.
fn arches(x: f32, y: f32, px: f32, from: C, to: C, light: C, shade: f32) -> C {
    const N: usize = 7;
    let curve = |i: usize| (i as f32 / N as f32).powf(1.35);
    let shape = |i: usize| {
        let s = 0.80f32.powi(i as i32);
        (1.13 + 0.10 * (1.0 - s), 1.0 - 0.94 * s.powf(0.82), 0.74 * s)
    };
    let mut col = mix(from, to, curve(0) + 0.05 * y);
    for i in 1..=N {
        let (cx, top, r) = shape(i - 1);
        let d = arch(x, y, cx, top, r);
        let next = if i == N { light } else { mix(from, to, curve(i)) };
        // The arch in front leaves this one in shadow near its edge, more on the left.
        let side = 0.5 + 0.5 * ((cx - x) / r).clamp(-1.0, 1.0);
        let dark = shade * (d / (0.10 * r + 0.012)).exp() * (0.35 + 0.65 * side);
        let next = mix(next, from, dark.min(0.75));
        let next = add(next, light, 0.05 * (1.0 - y) * i as f32 / N as f32);
        col = mix(col, next, inside(d, px));
    }
    col
}

/// The cone of shadow behind a disc: umbra, penumbra and light.
fn eclipse(x: f32, y: f32, px: f32) -> C {
    let (cx, cy, r) = (1.12, 0.47, 0.25);
    let (dx, dy) = (x - cx, y - cy);
    let l = dx.hypot(dy);
    let lit = ((dx * 0.72 + dy * 0.70) / l.max(1e-4)).clamp(-1.0, 1.0) * 0.5 + 0.5;
    let out = (l - r).max(0.0);
    let mut sky = mix(c(0x0f1018), c(0x24233a), step(0.0, 2.2, x * 0.6 + y));
    sky = add(sky, c(0x6d6a9c), 0.55 * (-out / 0.30).exp() * lit);
    sky = add(sky, c(0xf0935a), 1.1 * (-out / 0.085).exp() * lit.powf(2.2));
    sky = add(sky, c(0xffe0c4), 1.5 * (-out / 0.012).exp() * lit.powf(4.0));
    let disc = add(c(0x0e0f16), c(0x6d6a9c), 0.10 * step(0.55, 1.0, l / r) * lit);
    mix(sky, disc, inside(l - r, px))
}

pub fn all(out: &Path, w: u32, h: u32) -> Res {
    std::fs::create_dir_all(out)?;
    // The wall is lit in apricot, not mauve: the colours of the desktop come from it.
    let night = Room {
        wall: [c(0x181a26), c(0x1d1d2a)],
        floor: [c(0x171930), c(0x0f1020)],
        jamb: c(0x9a5f55),
        sky: [c(0xbd7f70), c(0xfaa05a), c(0xffd09f)],
        beam: c(0xffb27c),
        glow: 1.0,
        halo: c(0xe88a42),
        reach: [0.18, 0.26],
    };
    let day = Room {
        wall: [c(0xeee3dc), c(0xe0d3d0)],
        floor: [c(0xd6c5bf), c(0xbfaab0)],
        jamb: c(0xc79a86),
        sky: [c(0x9e9bd6), c(0xffab78), c(0xffe6c8)],
        beam: c(0xffeedd),
        glow: 0.35,
        halo: c(0xf0885a),
        reach: [0.042, 0.0455],
    };
    let px = 0.8 / h as f32;
    type Paint<'a> = Box<dyn Fn(f32, f32) -> C + Sync + 'a>;
    let images: [(&str, Paint); 5] = [
        ("liminal_wallpaper", Box::new(|x, y| room(x, y, px, &night))),
        ("liminal_wallpaper-light", Box::new(|x, y| room(x, y, px, &day))),
        ("arcadas-dark", Box::new(|x, y| arches(x, y, px, c(0x14151f), c(0xb8657a), c(0xffc79c), 0.5))),
        ("arcadas-light", Box::new(|x, y| arches(x, y, px, c(0x9f9cc4), c(0xf7d9c6), c(0xfff6ea), 0.34))),
        ("eclipse", Box::new(|x, y| eclipse(x, y, px))),
    ];
    for (name, paint) in &images {
        let mut data = vec![0u8; (w * h * 3) as usize];
        let threads = thread::available_parallelism().map_or(4, usize::from);
        let rows = (h as usize).div_ceil(threads);
        thread::scope(|s| {
            for (n, part) in data.chunks_mut(rows * w as usize * 3).enumerate() {
                s.spawn(move || {
                    for (i, pixel) in part.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                        let (col, row) = (i % w as usize, n * rows + i / w as usize);
                        let v = paint((col as f32 + 0.5) / h as f32, (row as f32 + 0.5) / h as f32);
                        let grain = noise(col as u32, row as u32) + noise(row as u32 ^ 0x5bd1, col as u32) - 1.0;
                        for (p, v) in pixel.iter_mut().zip(v) {
                            let v = v.clamp(0.0, 1.0);
                            let v = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
                            *p = (v * 255.0 + grain * 1.3 + 0.5).clamp(0.0, 255.0) as u8;
                        }
                    }
                });
            }
        });
        let file = BufWriter::new(File::create(out.join(format!("{name}.jpg")))?);
        JpegEncoder::new_with_quality(file, 96).encode(&data, w, h, ExtendedColorType::Rgb8)?;
    }
    Ok(())
}

/// The default wallpaper as the login screen wants it: small and blurred, like «liminal wallpaper» leaves the user's.
pub fn login(wallpapers: &Path, out: &Path) -> Res {
    let small = image::open(wallpapers.join("liminal_wallpaper.jpg"))?.thumbnail(2048, 288).to_rgb8();
    let file = BufWriter::new(File::create(out)?);
    Ok(JpegEncoder::new_with_quality(file, 92).encode_image(&image::imageops::blur(&small, 7.0))?)
}

/// A repeatable random number in 0..1 for each pixel.
fn noise(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}
