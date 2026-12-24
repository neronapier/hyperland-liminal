//! Arithmetic of premultiplied `0xAARRGGBB` pixels.
use crate::{Blend, Color};

pub fn pack(c: Color) -> u32 {
    let a = c.a.clamp(0.0, 1.0);
    let f = |v: f32| (v.clamp(0.0, 1.0) * a * 255.0 + 0.5) as u32;
    ((a * 255.0 + 0.5) as u32) << 24 | f(c.r) << 16 | f(c.g) << 8 | f(c.b)
}

/// All four channels by `a / 255`, rounded.
#[inline(always)]
pub fn mul(c: u32, a: u32) -> u32 {
    let rb = (c & 0x00ff_00ff) * a + 0x0080_0080;
    let ag = (c >> 8 & 0x00ff_00ff) * a + 0x0080_0080;
    let rb = (rb + (rb >> 8 & 0x00ff_00ff)) >> 8 & 0x00ff_00ff;
    let ag = (ag + (ag >> 8 & 0x00ff_00ff)) & 0xff00_ff00;
    rb | ag
}

#[inline(always)]
pub fn over(below: u32, above: u32) -> u32 {
    above + mul(below, 255 - (above >> 24))
}

#[inline(always)]
pub fn mul8(a: u8, b: u8) -> u8 {
    let v = a as u32 * b as u32 + 128;
    ((v + (v >> 8)) >> 8) as u8
}

fn split(c: u32) -> [f32; 4] {
    let a = (c >> 24) as f32 / 255.0;
    let d = if a > 0.0 { 255.0 * a } else { 1.0 };
    [
        (c >> 16 & 255) as f32 / d,
        (c >> 8 & 255) as f32 / d,
        (c & 255) as f32 / d,
        a,
    ]
}

/// The formulas of Compositing and Blending Level 1.
pub fn blend(below: u32, above: u32, mode: Blend) -> u32 {
    if above >> 24 == 0 {
        return below;
    }
    if mode == Blend::Normal {
        return over(below, above);
    }
    if mode == Blend::Add {
        let f = |s: u32| ((below >> s & 255) + (above >> s & 255)).min(255) << s;
        return f(24) | f(16) | f(8) | f(0);
    }
    let ([br, bg, bb, ba], [sr, sg, sb, sa]) = (split(below), split(above));
    let (b, s) = ([br, bg, bb], [sr, sg, sb]);
    let mixed = match mode {
        Blend::Hue => set_lum(set_sat(s, sat(b)), lum(b)),
        Blend::Saturation => set_lum(set_sat(b, sat(s)), lum(b)),
        Blend::Color => set_lum(s, lum(b)),
        Blend::Luminosity => set_lum(b, lum(s)),
        _ => [0, 1, 2].map(|i| channel(b[i], s[i], mode)),
    };
    let a = sa + ba * (1.0 - sa);
    let c = [0, 1, 2]
        .map(|i| sa * (1.0 - ba) * s[i] + sa * ba * mixed[i] + (1.0 - sa) * ba * b[i])
        .map(|v| (v.clamp(0.0, a) * 255.0 + 0.5) as u32);
    ((a * 255.0 + 0.5) as u32) << 24 | c[0] << 16 | c[1] << 8 | c[2]
}

fn channel(b: f32, s: f32, mode: Blend) -> f32 {
    let hard = |b: f32, s: f32| {
        if s <= 0.5 {
            b * 2.0 * s
        } else {
            let s = 2.0 * s - 1.0;
            b + s - b * s
        }
    };
    match mode {
        Blend::Multiply => b * s,
        Blend::Screen => b + s - b * s,
        Blend::Overlay => hard(s, b),
        Blend::Darken => b.min(s),
        Blend::Lighten => b.max(s),
        Blend::ColorDodge if b == 0.0 => 0.0,
        Blend::ColorDodge if s >= 1.0 => 1.0,
        Blend::ColorDodge => (b / (1.0 - s)).min(1.0),
        Blend::ColorBurn if b >= 1.0 => 1.0,
        Blend::ColorBurn if s <= 0.0 => 0.0,
        Blend::ColorBurn => 1.0 - ((1.0 - b) / s).min(1.0),
        Blend::HardLight => hard(b, s),
        Blend::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
        Blend::SoftLight => {
            let d = if b <= 0.25 {
                ((16.0 * b - 12.0) * b + 4.0) * b
            } else {
                b.sqrt()
            };
            b + (2.0 * s - 1.0) * (d - b)
        }
        Blend::Difference => (b - s).abs(),
        Blend::Exclusion => b + s - 2.0 * b * s,
        _ => s,
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let c = c.map(|v| v + d);
    let (l, n, x) = (lum(c), c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    c.map(|mut v| {
        if n < 0.0 {
            v = l + (v - l) * l / (l - n);
        }
        if x > 1.0 {
            v = l + (v - l) * (1.0 - l) / (x - l);
        }
        v
    })
}
fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x <= n {
        return [0.0; 3];
    }
    c.map(|v| (v - n) * s / (x - n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_are_exact_at_the_ends() {
        for c in [0u32, 0xffff_ffff, 0x8040_2010] {
            assert_eq!((mul(c, 255), mul(c, 0)), (c, 0));
        }
        assert_eq!(over(0xffff_ffff, 0x8000_0000), 0xff7f_7f7f);
    }

    #[test]
    fn modes() {
        let (white, red) = (0xffff_ffff, 0xffff_0000);
        assert_eq!(blend(white, red, Blend::Multiply), red);
        assert_eq!(blend(white, red, Blend::Difference), 0xff00_ffff);
        assert_eq!(blend(0, red, Blend::Multiply), red);
        assert_eq!(blend(white, red, Blend::Luminosity), 0xff4d_4d4d);
    }
}
