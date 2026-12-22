//! Material You dynamic colours, ported from the Python library `materialyoucolor` 2.0.10
//! (the one illogical-impulse used), including its deviations from Google's reference,
//! so that a wallpaper keeps giving exactly the same palette.
use material_colors::{color::Rgb, contrast, hct::Hct, temperature::TemperatureCache};

pub fn hct(rgb: Rgb) -> Hct {
    Hct::new(rgb)
}

pub fn rgb(h: &Hct) -> Rgb {
    Rgb::from(*h)
}

/// Python's round(): ties go to the even number.
pub fn pyround(x: f64) -> f64 {
    x.round_ties_even()
}

pub fn sanitize(d: f64) -> f64 {
    d.rem_euclid(360.0)
}

pub fn difference_degrees(a: f64, b: f64) -> f64 {
    180.0 - ((a - b).abs() - 180.0).abs()
}

pub fn rotation_direction(from: f64, to: f64) -> f64 {
    if sanitize(to - from) <= 180.0 { 1.0 } else { -1.0 }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Variant {
    Content,
    Expressive,
    Fidelity,
    FruitSalad,
    Monochrome,
    Neutral,
    Rainbow,
    TonalSpot,
    Vibrant,
}

impl Variant {
    pub fn parse(s: &str) -> Self {
        match s.strip_prefix("scheme-").unwrap_or(s) {
            "content" => Self::Content,
            "expressive" => Self::Expressive,
            "fidelity" => Self::Fidelity,
            "fruit-salad" => Self::FruitSalad,
            "monochrome" => Self::Monochrome,
            "neutral" => Self::Neutral,
            "rainbow" => Self::Rainbow,
            "vibrant" => Self::Vibrant,
            _ => Self::TonalSpot,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub hue: f64,
    pub chroma: f64,
    pub key: Hct,
}

impl Palette {
    fn new(hue: f64, chroma: f64) -> Self {
        Self { hue, chroma, key: key_color(hue, chroma) }
    }
    fn from_hct(h: Hct) -> Self {
        Self { hue: h.get_hue(), chroma: h.get_chroma(), key: h }
    }
    pub fn tone(&self, tone: f64) -> Rgb {
        rgb(&Hct::from(self.hue, self.chroma, tone))
    }
}

fn key_color(hue: f64, chroma: f64) -> Hct {
    let max = |t: i32| Hct::from(hue, 200.0, t as f64).get_chroma();
    let (mut lo, mut hi) = (0i32, 100i32);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let here = max(mid);
        if here >= chroma - 0.01 {
            if (lo - 50).abs() < (hi - 50).abs() {
                hi = mid;
            } else {
                if lo == mid {
                    break;
                }
                lo = mid;
            }
        } else if here < max(mid + 1) {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Hct::from(hue, chroma, lo as f64)
}

pub fn fix_if_disliked(h: Hct) -> Hct {
    let hue = pyround(h.get_hue());
    if (90.0..=111.0).contains(&hue) && pyround(h.get_chroma()) > 16.0 && pyround(h.get_tone()) < 65.0 {
        return Hct::from(h.get_hue(), h.get_chroma(), 70.0);
    }
    h
}

pub struct Scheme {
    pub variant: Variant,
    pub dark: bool,
    pub source: Hct,
    pub primary: Palette,
    pub secondary: Palette,
    pub tertiary: Palette,
    pub neutral: Palette,
    pub neutral_variant: Palette,
    pub error: Palette,
}

fn rotated(hue: f64, rotations: [f64; 9]) -> f64 {
    const HUES: [f64; 9] = [0.0, 21.0, 51.0, 121.0, 151.0, 191.0, 271.0, 321.0, 360.0];
    for i in 0..8 {
        if HUES[i] < hue && hue < HUES[i + 1] {
            return sanitize(hue + rotations[i]);
        }
    }
    hue
}

fn rotated_vibrant(hue: f64, rotations: [f64; 9]) -> f64 {
    const HUES: [f64; 9] = [0.0, 41.0, 61.0, 101.0, 131.0, 181.0, 251.0, 301.0, 360.0];
    for i in 0..8 {
        if HUES[i] < hue && hue < HUES[i + 1] {
            return sanitize(hue + rotations[i]);
        }
    }
    hue
}

impl Scheme {
    pub fn new(source: Hct, variant: Variant, dark: bool) -> Self {
        let (h, c) = (source.get_hue(), source.get_chroma());
        let p = Palette::new;
        let sat = |tertiary: Hct| {
            [
                p(h, c),
                p(h, (c - 32.0).max(c * 0.5)),
                Palette::from_hct(hct(rgb(&fix_if_disliked(tertiary)))),
                p(h, c / 8.0),
                p(h, c / 8.0 + 4.0),
            ]
        };
        let [primary, secondary, tertiary, neutral, neutral_variant] = match variant {
            Variant::Content => sat(TemperatureCache::new(source).analogous_generic::<3, 6>()[2]),
            Variant::Fidelity => sat(TemperatureCache::new(source).complement()),
            Variant::Expressive => [
                p(sanitize(h + 240.0), 40.0),
                p(rotated(h, [45.0, 95.0, 45.0, 20.0, 45.0, 90.0, 45.0, 45.0, 45.0]), 24.0),
                p(rotated(h, [120.0, 120.0, 20.0, 45.0, 20.0, 15.0, 20.0, 120.0, 120.0]), 32.0),
                p(h + 15.0, 8.0),
                p(h + 15.0, 12.0),
            ],
            Variant::FruitSalad => [p(sanitize(h - 50.0), 48.0), p(sanitize(h - 50.0), 36.0), p(h, 36.0), p(h, 10.0), p(h, 16.0)],
            Variant::Monochrome => [p(h, 0.0); 5],
            Variant::Neutral => [p(h, 12.0), p(h, 8.0), p(h, 16.0), p(h, 2.0), p(h, 2.0)],
            Variant::Rainbow => [p(h, 48.0), p(h, 16.0), p(sanitize(h + 60.0), 24.0), p(h, 0.0), p(h, 0.0)],
            Variant::TonalSpot => [p(h, 36.0), p(h, 16.0), p(sanitize(h + 60.0), 24.0), p(h, 6.0), p(h, 8.0)],
            Variant::Vibrant => [
                p(h, 200.0),
                p(rotated_vibrant(h, [18.0, 15.0, 10.0, 12.0, 15.0, 18.0, 15.0, 12.0, 12.0]), 24.0),
                p(rotated_vibrant(h, [35.0, 30.0, 20.0, 25.0, 30.0, 35.0, 30.0, 25.0, 25.0]), 32.0),
                p(h, 10.0),
                p(h, 12.0),
            ],
        };
        Self { variant, dark, source, primary, secondary, tertiary, neutral, neutral_variant, error: p(25.0, 84.0) }
    }

    fn mono(&self) -> bool {
        self.variant == Variant::Monochrome
    }
    fn fidelity(&self) -> bool {
        matches!(self.variant, Variant::Fidelity | Variant::Content)
    }

    /// Every colour, with the names and order the shell and its templates expect.
    pub fn colors(&self) -> Vec<(&'static str, Rgb)> {
        ROLES
            .iter()
            .map(|r| {
                let first = self.palette(r.palette).tone(self.tone(r));
                // The Python library converts to 8 bits and back, twice.
                (r.name, rgb(&hct(first)))
            })
            .collect()
    }

    /// The same colours with more or less chroma and lighter or darker backgrounds, as KDE apps get them.
    /// The original truncates the tone of backgrounds even with both multipliers at 1.
    pub fn adjusted(&self, chroma: f64, tone: f64) -> Vec<(&'static str, Rgb)> {
        let chroma = chroma.clamp(0.0, 10.0);
        let tone = tone.clamp(if self.dark { 0.0 } else { 0.5 }, 1.5);
        ROLES
            .iter()
            .map(|r| {
                let mut h = hct(self.palette(r.palette).tone(self.tone(r)));
                if r.name == "background" || r.name.starts_with("surface") || r.pair.is_some() {
                    h.set_tone((h.get_tone() * tone).trunc());
                }
                h.set_chroma(h.get_chroma() * chroma);
                (r.name, rgb(&h))
            })
            .collect()
    }

    fn palette(&self, p: P) -> &Palette {
        match p {
            P::Primary => &self.primary,
            P::Secondary => &self.secondary,
            P::Tertiary => &self.tertiary,
            P::Neutral => &self.neutral,
            P::NeutralVariant => &self.neutral_variant,
            P::Error => &self.error,
        }
    }

    fn base_tone(&self, name: &str) -> f64 {
        let (d, m) = (self.dark, self.mono());
        let dl = |a: f64, b: f64| if d { a } else { b };
        let mo = |a: f64, b: f64| if m { a } else { b };
        match name {
            "primary_paletteKeyColor" => self.primary.key.get_tone(),
            "secondary_paletteKeyColor" => self.secondary.key.get_tone(),
            "tertiary_paletteKeyColor" => self.tertiary.key.get_tone(),
            "neutral_paletteKeyColor" => self.neutral.key.get_tone(),
            "neutral_variant_paletteKeyColor" => self.neutral_variant.key.get_tone(),
            "background" | "surface" => dl(6.0, 98.0),
            "surfaceDim" => dl(6.0, 87.0),
            "surfaceBright" => dl(24.0, 98.0),
            "surfaceContainerLowest" => dl(4.0, 100.0),
            "surfaceContainerLow" => dl(10.0, 96.0),
            "surfaceContainer" => dl(12.0, 94.0),
            "surfaceContainerHigh" => dl(17.0, 92.0),
            "surfaceContainerHighest" => dl(22.0, 90.0),
            "onBackground" | "onSurface" => dl(90.0, 10.0),
            "surfaceVariant" => dl(30.0, 90.0),
            "onSurfaceVariant" => dl(80.0, 30.0),
            "inverseSurface" => dl(90.0, 20.0),
            "inverseOnSurface" => dl(20.0, 95.0),
            "outline" => dl(60.0, 50.0),
            "outlineVariant" => dl(30.0, 80.0),
            "shadow" | "scrim" => 0.0,
            "surfaceTint" | "secondary" | "error" => dl(80.0, 40.0),
            "primary" => mo(100.0, dl(80.0, 40.0)),
            "onPrimary" | "onSecondary" => mo(10.0, dl(20.0, 100.0)),
            "primaryContainer" if self.fidelity() => self.source.get_tone(),
            "primaryContainer" => mo(85.0, dl(30.0, 90.0)),
            "onPrimaryContainer" if self.fidelity() => foreground_tone(self.base_tone("primaryContainer"), 4.5),
            "onPrimaryContainer" => mo(0.0, dl(90.0, 30.0)),
            "inversePrimary" => dl(40.0, 80.0),
            "secondaryContainer" => {
                let initial = dl(30.0, 90.0);
                if m {
                    dl(30.0, 85.0)
                } else if self.fidelity() {
                    initial
                } else {
                    desired_chroma_tone(self.secondary.hue, self.secondary.chroma, initial, !d)
                }
            }
            "onSecondaryContainer" if m => dl(90.0, 10.0),
            "onSecondaryContainer" if !self.fidelity() => dl(90.0, 30.0),
            "onSecondaryContainer" => foreground_tone(self.base_tone("secondaryContainer"), 4.5),
            "tertiary" => {
                if m {
                    dl(90.0, 25.0)
                } else {
                    dl(80.0, 40.0)
                }
            }
            "onTertiary" => {
                if m {
                    dl(10.0, 90.0)
                } else {
                    dl(20.0, 100.0)
                }
            }
            // Inverted conditions in the original library; kept on purpose.
            "tertiaryContainer" => {
                if m {
                    dl(30.0, 90.0)
                } else {
                    dl(60.0, 49.0)
                }
            }
            "onTertiaryContainer" => {
                if m {
                    dl(90.0, 30.0)
                } else {
                    dl(0.0, 100.0)
                }
            }
            "onError" => dl(20.0, 100.0),
            "errorContainer" => dl(30.0, 90.0),
            "onErrorContainer" => dl(90.0, mo(10.0, 30.0)),
            "primaryFixed" | "tertiaryFixed" => mo(40.0, 90.0),
            "primaryFixedDim" | "tertiaryFixedDim" => mo(30.0, 80.0),
            "onPrimaryFixed" | "onTertiaryFixed" => mo(100.0, 10.0),
            "onPrimaryFixedVariant" | "onTertiaryFixedVariant" => mo(90.0, 30.0),
            "secondaryFixed" => mo(80.0, 90.0),
            "secondaryFixedDim" => mo(70.0, 80.0),
            "onSecondaryFixed" => 10.0,
            "onSecondaryFixedVariant" => mo(25.0, 30.0),
            _ => unreachable!("rol desconocido: {name}"),
        }
    }

    fn tone_of(&self, name: &str) -> f64 {
        self.tone(ROLES.iter().find(|r| r.name == name).expect("rol"))
    }

    fn background(&self, bg: &'static str) -> &'static str {
        match bg {
            "highest" if self.dark => "surfaceBright",
            "highest" => "surfaceDim",
            other => other,
        }
    }

    fn tone(&self, r: &Role) -> f64 {
        let ratio = contrast::ratio_of_tones;
        if let Some((a, b, lighter)) = r.pair {
            let bg = self.tone_of(self.background(r.bg));
            let a_nearer = !lighter || !self.dark;
            let (near, far) = if a_nearer { (a, b) } else { (b, a) };
            let dir = if self.dark { 1.0 } else { -1.0 };
            let curve = |n: &str| ROLES.iter().find(|x| x.name == n).unwrap().contrast;
            let settle = |n: &str| {
                let t = self.base_tone(n);
                if ratio(bg, t) >= curve(n) { t } else { foreground_tone(bg, curve(n)) }
            };
            let (mut n, mut f) = (settle(near), settle(far));
            if (f - n) * dir < 10.0 {
                f = (f - 10.0 * dir).clamp(0.0, 100.0);
            }
            let push = |n: f64, f: f64| {
                if dir > 0.0 { (60.0, f.max(n + 10.0 * dir)) } else { (49.0, f.min(n + 10.0 * dir)) }
            };
            if (50.0..60.0).contains(&n) || ((50.0..60.0).contains(&f) && lighter) {
                (n, f) = push(n, f);
            } else if (50.0..60.0).contains(&f) {
                f = if dir > 0.0 { 60.0 } else { 49.0 };
            }
            return if r.name == near { n } else { f };
        }

        let mut answer = self.base_tone(r.name);
        if r.bg.is_empty() {
            return answer;
        }
        let bg = self.tone_of(self.background(r.bg));
        if ratio(bg, answer) < r.contrast {
            answer = foreground_tone(bg, r.contrast);
        }
        // Colours without an explicit is_background are treated as backgrounds there.
        if (50.0..60.0).contains(&answer) {
            answer = if ratio(49.0, bg) >= r.contrast { 49.0 } else { 60.0 };
        }
        if !r.bg2.is_empty() {
            let bg2 = self.tone_of(r.bg2);
            let (upper, lower) = (bg.max(bg2), bg.min(bg2));
            if ratio(upper, answer) >= r.contrast && ratio(lower, answer) >= r.contrast {
                return answer;
            }
            let light = contrast::lighter(upper, r.contrast);
            let dark = contrast::darker(lower, r.contrast);
            let prefers_light = pyround(bg) < 60.0 || pyround(bg2) < 60.0;
            let missing = light.is_none() || dark.is_none();
            return (if prefers_light && missing { light } else { dark }).unwrap_or(-1.0);
        }
        answer
    }
}

fn foreground_tone(bg: f64, ratio: f64) -> f64 {
    // Black comes out a hair below 0 here, and the crate rejects tones out of range.
    let bg = bg.clamp(0.0, 100.0);
    let light = contrast::lighter_unsafe(bg, ratio);
    let dark = contrast::darker_unsafe(bg, ratio);
    let lr = contrast::ratio_of_tones(light, bg);
    let dr = contrast::ratio_of_tones(dark, bg);
    if pyround(bg) < 60.0 {
        let negligible = (lr - dr).abs() < 0.1 && lr < ratio && dr < ratio;
        if lr >= ratio || lr >= dr || negligible { light } else { dark }
    } else if dr >= ratio || dr >= lr {
        dark
    } else {
        light
    }
}

fn desired_chroma_tone(hue: f64, chroma: f64, tone: f64, decreasing: bool) -> f64 {
    let mut answer = tone;
    let mut closest = Hct::from(hue, chroma, tone).get_chroma();
    if closest < chroma {
        let mut peak = closest;
        while closest < chroma {
            answer += if decreasing { -1.0 } else { 1.0 };
            let c = Hct::from(hue, chroma, answer).get_chroma();
            if peak > c || (c - chroma).abs() < 0.4 {
                break;
            }
            if (c - chroma).abs() < (closest - chroma).abs() {
                closest = c;
            }
            peak = peak.max(c);
        }
    }
    answer
}

#[derive(Clone, Copy)]
enum P {
    Primary,
    Secondary,
    Tertiary,
    Neutral,
    NeutralVariant,
    Error,
}

struct Role {
    name: &'static str,
    palette: P,
    bg: &'static str,
    bg2: &'static str,
    /// Contrast wanted at the default contrast level.
    contrast: f64,
    /// (role a, role b, polarity is "lighter" and both stay together)
    pair: Option<(&'static str, &'static str, bool)>,
}

const fn r(name: &'static str, palette: P, bg: &'static str, contrast: f64) -> Role {
    Role { name, palette, bg, bg2: "", contrast, pair: None }
}
const fn pr(name: &'static str, palette: P, contrast: f64, a: &'static str, b: &'static str, lighter: bool) -> Role {
    Role { name, palette, bg: "highest", bg2: "", contrast, pair: Some((a, b, lighter)) }
}
const fn fx(name: &'static str, palette: P, bg: &'static str, bg2: &'static str, contrast: f64) -> Role {
    Role { name, palette, bg, bg2, contrast, pair: None }
}

static ROLES: &[Role] = {
    use P::*;
    &[
        r("primary_paletteKeyColor", Primary, "", 0.0),
        r("secondary_paletteKeyColor", Secondary, "", 0.0),
        r("tertiary_paletteKeyColor", Tertiary, "", 0.0),
        r("neutral_paletteKeyColor", Neutral, "", 0.0),
        r("neutral_variant_paletteKeyColor", NeutralVariant, "", 0.0),
        r("background", Neutral, "", 0.0),
        r("onBackground", Neutral, "background", 3.0),
        r("surface", Neutral, "", 0.0),
        r("surfaceDim", Neutral, "", 0.0),
        r("surfaceBright", Neutral, "", 0.0),
        r("surfaceContainerLowest", Neutral, "", 0.0),
        r("surfaceContainerLow", Neutral, "", 0.0),
        r("surfaceContainer", Neutral, "", 0.0),
        r("surfaceContainerHigh", Neutral, "", 0.0),
        r("surfaceContainerHighest", Neutral, "", 0.0),
        r("onSurface", Neutral, "highest", 7.0),
        r("surfaceVariant", NeutralVariant, "", 0.0),
        r("onSurfaceVariant", NeutralVariant, "highest", 4.5),
        r("inverseSurface", Neutral, "", 0.0),
        r("inverseOnSurface", Neutral, "inverseSurface", 7.0),
        r("outline", NeutralVariant, "highest", 3.0),
        r("outlineVariant", NeutralVariant, "highest", 1.0),
        r("shadow", Neutral, "", 0.0),
        r("scrim", Neutral, "", 0.0),
        r("surfaceTint", Primary, "", 0.0),
        pr("primary", Primary, 4.5, "primaryContainer", "primary", false),
        r("onPrimary", Primary, "primary", 7.0),
        pr("primaryContainer", Primary, 1.0, "primaryContainer", "primary", false),
        r("onPrimaryContainer", Primary, "primaryContainer", 4.5),
        r("inversePrimary", Primary, "inverseSurface", 4.5),
        pr("secondary", Secondary, 4.5, "secondaryContainer", "secondary", false),
        r("onSecondary", Secondary, "secondary", 7.0),
        pr("secondaryContainer", Secondary, 1.0, "secondaryContainer", "secondary", false),
        r("onSecondaryContainer", Secondary, "secondaryContainer", 4.5),
        pr("tertiary", Tertiary, 4.5, "tertiaryContainer", "tertiary", false),
        r("onTertiary", Tertiary, "tertiary", 7.0),
        pr("tertiaryContainer", Tertiary, 1.0, "tertiaryContainer", "tertiary", false),
        r("onTertiaryContainer", Tertiary, "tertiaryContainer", 4.5),
        pr("error", Error, 4.5, "errorContainer", "error", false),
        r("onError", Error, "error", 7.0),
        pr("errorContainer", Error, 1.0, "errorContainer", "error", false),
        r("onErrorContainer", Error, "errorContainer", 4.5),
        pr("primaryFixed", Primary, 1.0, "primaryFixed", "primaryFixedDim", true),
        pr("primaryFixedDim", Primary, 1.0, "primaryFixed", "primaryFixedDim", true),
        fx("onPrimaryFixed", Primary, "primaryFixedDim", "primaryFixed", 7.0),
        fx("onPrimaryFixedVariant", Primary, "primaryFixedDim", "primaryFixed", 4.5),
        pr("secondaryFixed", Secondary, 1.0, "secondaryFixed", "secondaryFixedDim", true),
        pr("secondaryFixedDim", Secondary, 1.0, "secondaryFixed", "secondaryFixedDim", true),
        fx("onSecondaryFixed", Secondary, "secondaryFixedDim", "secondaryFixed", 7.0),
        fx("onSecondaryFixedVariant", Secondary, "secondaryFixedDim", "secondaryFixed", 4.5),
        pr("tertiaryFixed", Tertiary, 1.0, "tertiaryFixed", "tertiaryFixedDim", true),
        pr("tertiaryFixedDim", Tertiary, 1.0, "tertiaryFixed", "tertiaryFixedDim", true),
        fx("onTertiaryFixed", Tertiary, "tertiaryFixedDim", "tertiaryFixed", 7.0),
        fx("onTertiaryFixedVariant", Tertiary, "tertiaryFixedDim", "tertiaryFixed", 4.5),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Values from materialyoucolor 2.0.10.
    #[test]
    fn vibrant_matches_the_original() {
        for (seed, dark, want) in VIBRANT {
            let colors = Scheme::new(hct(Rgb::from_u32(seed)), Variant::Vibrant, dark).colors();
            for (name, value) in want {
                let got = colors.iter().find(|c| c.0 == name).unwrap().1;
                assert_eq!(got, Rgb::from_u32(value), "{name} {seed:06x} {dark}");
            }
        }
    }

    #[test]
    fn black_source_keeps_a_readable_foreground() {
        let colors = Scheme::new(hct(Rgb::from_u32(0)), Variant::Content, true).colors();
        assert_eq!(colors.iter().find(|c| c.0 == "onPrimaryContainer").unwrap().1, Rgb::from_u32(0x757575));
    }

    #[rustfmt::skip]
    type Case = (u32, bool, [(&'static str, u32); 5]);
    const VIBRANT: [Case; 3] = [
        (
            0x3f7ab5,
            true,
            [
                ("primary", 0x9ecaff),
                ("secondary", 0xb9c6ea),
                ("tertiaryContainer", 0x8a8cc1),
                ("surface", 0x0d141c),
                ("outline", 0x89919e),
            ],
        ),
        (
            0xc0392b,
            false,
            [
                ("primary", 0xc00003),
                ("secondary", 0x80543e),
                ("tertiaryContainer", 0x9d6937),
                ("surface", 0xfff8f6),
                ("outline", 0x896e6a),
            ],
        ),
        (
            0xa8a020,
            true,
            [
                ("primary", 0xd5cb00),
                ("secondary", 0xc4cb97),
                ("tertiaryContainer", 0x7f9960),
                ("surface", 0x151407),
                ("outline", 0x959179),
            ],
        ),
    ];
}
