//! Colors of CSS Color 4 and 5.
use std::sync::Arc;

/// sRGB from 0 to 1, without the alpha multiplied in.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
}

/// `Color::resolve` gives what to paint; `ComputedStyle::color` does it with the text color of the element.
#[derive(Clone, PartialEq, Debug)]
pub struct Color(pub(crate) Repr);

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Repr {
    Absolute(Absolute),
    /// Written by its name: by its place in the table, and `transparent` is after the last one.
    Named(u8),
    Current,
    /// By its place in the table of system colors: it depends on `color-scheme`.
    System(u8),
    Expression(Arc<Expression>),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Expression {
    /// Colors with their share, as they were written: they may add up to anything.
    Mix(Interpolation, Vec<(Color, f32)>),
    LightDark(Color, Color),
    /// Black or white, the one that is read better over it.
    Contrast(Color),
}

impl Default for Color {
    fn default() -> Self {
        Self::CURRENT
    }
}

impl Color {
    pub const CURRENT: Self = Self(Repr::Current);
    pub const BLACK: Self = Self::srgb(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Self = Self::srgb(1.0, 1.0, 1.0, 1.0);
    pub const TRANSPARENT: Self = Self::srgb(0.0, 0.0, 0.0, 0.0);

    pub const fn srgb(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self(Repr::Absolute(Absolute {
            space: Space::Srgb,
            legacy: true,
            c: [r, g, b],
            alpha: a,
        }))
    }
    pub const fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self::srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }

    pub fn is_current(&self) -> bool {
        matches!(self.0, Repr::Current)
    }

    /// What to paint, given the text color.
    pub fn resolve(&self, current: Rgba) -> Rgba {
        let current = Absolute {
            space: Space::Srgb,
            legacy: true,
            c: [current.r, current.g, current.b],
            alpha: current.a,
        };
        self.absolute(&current, false).to_rgba()
    }

    /// The one of a page that is seen in dark and does not say any.
    pub(crate) fn text_of_dark() -> Self {
        let n = system_index("canvastext").unwrap_or(0);
        Self(Repr::Absolute(system_color(n, true)))
    }

    /// `dark` only matters for what has not been computed.
    pub(crate) fn absolute(&self, current: &Absolute, dark: bool) -> Absolute {
        match &self.0 {
            Repr::Absolute(a) => a.clone(),
            Repr::Named(n) => crate::color_syntax::by_name(*n),
            Repr::Current => current.clone(),
            Repr::System(n) => system_color(*n, dark),
            Repr::Expression(e) => match &**e {
                Expression::LightDark(l, d) => if dark { d } else { l }.absolute(current, dark),
                Expression::Contrast(c) => contrast(&c.absolute(current, dark)),
                Expression::Mix(space, parts) => {
                    let parts: Vec<_> = parts
                        .iter()
                        .map(|(c, w)| (c.absolute(current, dark), *w))
                        .collect();
                    mix_all(*space, &parts)
                }
            },
        }
    }

    pub(crate) fn depends_on_current(&self) -> bool {
        match &self.0 {
            Repr::Absolute(_) | Repr::Named(_) | Repr::System(_) => false,
            Repr::Current => true,
            Repr::Expression(e) => match &**e {
                Expression::LightDark(a, b) => a.depends_on_current() || b.depends_on_current(),
                Expression::Contrast(c) => c.depends_on_current(),
                Expression::Mix(_, parts) => parts.iter().any(|(c, _)| c.depends_on_current()),
            },
        }
    }

    /// Without system colors, `light-dark()` or mixes, unless they depend on `currentcolor`.
    pub(crate) fn computed(&self, dark: bool) -> Self {
        match &self.0 {
            Repr::Absolute(_) | Repr::Current => self.clone(),
            Repr::Expression(e) if self.depends_on_current() => match &**e {
                Expression::LightDark(l, d) => if dark { d } else { l }.computed(dark),
                Expression::Contrast(c) => Self(Repr::Expression(Arc::new(Expression::Contrast(
                    c.computed(dark),
                )))),
                Expression::Mix(space, parts) => {
                    let parts = parts.iter().map(|(c, w)| (c.computed(dark), *w)).collect();
                    Self(Repr::Expression(Arc::new(Expression::Mix(*space, parts))))
                }
            },
            _ => Self(Repr::Absolute(self.absolute(&Absolute::BLACK, dark))),
        }
    }
}

/// Where a gradient or a mix goes from one color to the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Interpolation {
    pub space: Space,
    pub hue: Hue,
    /// Nobody asked for a space: it is not written, and mixes of old colors use sRGB.
    pub implicit: bool,
}

crate::keywords::keywords! {
    Space {
        Srgb = "srgb", SrgbLinear = "srgb-linear", DisplayP3 = "display-p3", DisplayP3Linear = "display-p3-linear",
        A98 = "a98-rgb", ProPhoto = "prophoto-rgb", Rec2020 = "rec2020", XyzD65 = "xyz-d65" | "xyz", XyzD50 = "xyz-d50",
        Lab = "lab", Oklab = "oklab", Hsl = "hsl", Hwb = "hwb", Lch = "lch", Oklch = "oklch",
    }
    Hue { Shorter = "shorter", Longer = "longer", Increasing = "increasing", Decreasing = "decreasing" }
}

impl Space {
    pub(crate) fn is_polar(self) -> bool {
        self.hue_index().is_some()
    }
    pub(crate) fn hue_index(self) -> Option<usize> {
        match self {
            Self::Hsl | Self::Hwb => Some(0),
            Self::Lch | Self::Oklch => Some(2),
            _ => None,
        }
    }
    /// Of which kind each component is, to keep `none` when changing of space.
    fn kinds(self) -> [u8; 3] {
        const L: u8 = 1;
        const COLORFULNESS: u8 = 2;
        const HUE: u8 = 3;
        match self {
            Self::Hsl => [HUE, COLORFULNESS, L],
            Self::Hwb => [HUE, 0, 0],
            Self::Lab => [L, 7, 8],
            Self::Oklab => [L, 7, 8],
            Self::Lch | Self::Oklch => [L, COLORFULNESS, HUE],
            _ => [4, 5, 6],
        }
    }
}

/// A color in its own space. A component written as `none` is NaN.
#[derive(Clone, Debug)]
pub(crate) struct Absolute {
    pub space: Space,
    /// Written in one of the old forms, that end as `rgb()` with commas.
    pub legacy: bool,
    pub c: [f32; 3],
    pub alpha: f32,
}

impl PartialEq for Absolute {
    fn eq(&self, o: &Self) -> bool {
        let same = |a: f32, b: f32| a == b || (a.is_nan() && b.is_nan());
        self.space == o.space
            && self.legacy == o.legacy
            && same(self.alpha, o.alpha)
            && self.c.iter().zip(&o.c).all(|(a, b)| same(*a, *b))
    }
}

type V = [f64; 3];
type M = [V; 3];

fn mul(m: &M, v: V) -> V {
    [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

const SRGB_XYZ: M = [
    [
        0.412_390_799_265_959_5,
        0.357_584_339_383_877_96,
        0.180_480_788_401_834_3,
    ],
    [
        0.212_639_005_871_510_36,
        0.715_168_678_767_755_9,
        0.072_192_315_360_733_71,
    ],
    [
        0.019_330_818_715_591_85,
        0.119_194_779_794_625_99,
        0.950_532_152_249_660_6,
    ],
];
const XYZ_SRGB: M = [
    [
        3.240_969_941_904_521_3,
        -1.537_383_177_570_093_5,
        -0.498_610_760_293_003_3,
    ],
    [
        -0.969_243_636_280_879_8,
        1.875_967_501_507_720_7,
        0.041_555_057_407_175_61,
    ],
    [
        0.055_630_079_696_993_61,
        -0.203_976_958_888_976_57,
        1.056_971_514_242_878_6,
    ],
];
const P3_XYZ: M = [
    [
        0.486_570_948_648_216_2,
        0.265_667_693_169_093_06,
        0.198_217_285_234_362_5,
    ],
    [
        0.228_974_564_069_748_8,
        0.691_738_521_836_506_4,
        0.079_286_914_093_745,
    ],
    [0.0, 0.045_113_381_858_902_64, 1.043_944_368_900_976],
];
const XYZ_P3: M = [
    [
        2.493_496_911_941_425,
        -0.931_383_617_919_123_9,
        -0.402_710_784_450_716_84,
    ],
    [
        -0.829_488_969_561_574_7,
        1.762_664_060_318_346_3,
        0.023_624_685_841_943_577,
    ],
    [
        0.035_845_830_243_784_47,
        -0.076_172_389_268_041_82,
        0.956_884_524_007_687_2,
    ],
];
const A98_XYZ: M = [
    [
        0.576_669_042_910_131_3,
        0.185_558_237_906_546_3,
        0.188_228_646_234_994_7,
    ],
    [
        0.297_344_975_250_535_9,
        0.627_363_566_255_465_6,
        0.075_291_458_493_997_88,
    ],
    [
        0.027_031_361_386_412_34,
        0.070_688_852_535_827_23,
        0.991_337_536_837_638_8,
    ],
];
const XYZ_A98: M = [
    [
        2.041_587_903_810_746_5,
        -0.565_006_974_278_859_6,
        -0.344_731_350_778_329_56,
    ],
    [
        -0.969_243_636_280_879_5,
        1.875_967_501_507_720_2,
        0.041_555_057_407_175_59,
    ],
    [
        0.013_444_280_632_031_142,
        -0.118_362_392_231_018_38,
        1.015_174_994_391_204_5,
    ],
];
const REC2020_XYZ: M = [
    [
        0.636_958_048_301_291,
        0.144_616_903_586_208_32,
        0.168_880_975_164_172_1,
    ],
    [
        0.262_700_212_011_267,
        0.677_998_071_518_871,
        0.059_301_716_469_862,
    ],
    [0.0, 0.028_072_693_049_087_43, 1.060_985_057_710_791],
];
const XYZ_REC2020: M = [
    [
        1.716_651_187_971_268,
        -0.355_670_783_776_392_5,
        -0.253_366_281_373_659_9,
    ],
    [
        -0.666_684_351_832_489_2,
        1.616_481_236_634_939_5,
        0.015_768_545_813_911_1,
    ],
    [
        0.017_639_857_445_310_8,
        -0.042_770_613_257_808_5,
        0.942_103_121_235_473_8,
    ],
];
const PROPHOTO_XYZ50: M = [
    [
        0.797_766_644_906_464_2,
        0.135_181_297_400_531_84,
        0.031_347_738_103_521_64,
    ],
    [
        0.288_071_128_229_293_4,
        0.711_835_234_241_873_7,
        0.000_093_637_528_832_9,
    ],
    [0.0, 0.0, 0.825_104_602_510_460_2],
];
const XYZ50_PROPHOTO: M = [
    [
        1.345_780_002_020_872_4,
        -0.255_572_080_097_034_4,
        -0.051_101_870_507_561,
    ],
    [
        -0.544_630_738_518_787_6,
        1.508_232_803_194_841_3,
        0.020_527_428_743_604,
    ],
    [0.0, 0.0, 1.211_967_545_638_945],
];
const D65_D50: M = [
    [
        1.047_929_792_541_028_2,
        0.022_946_870_601_609_652,
        -0.050_192_266_289_205_24,
    ],
    [
        0.029_627_808_774_005_567,
        0.990_434_426_753_887_8,
        -0.017_073_799_063_418_83,
    ],
    [
        -0.009_243_040_646_204_504,
        0.015_055_191_490_298_15,
        0.751_874_289_958_099_2,
    ],
];
const D50_D65: M = [
    [
        0.955_473_421_488_075,
        -0.023_098_454_948_764_72,
        0.063_259_243_200_570_72,
    ],
    [
        -0.028_369_709_333_863_7,
        1.009_995_398_081_304_1,
        0.021_041_441_191_917_322,
    ],
    [
        0.012_314_014_864_481_998,
        -0.020_507_649_298_898_964,
        1.330_365_926_242_124,
    ],
];
const XYZ_LMS: M = [
    [
        0.819_022_437_996_703,
        0.361_906_260_052_890_4,
        -0.128_873_781_520_987_9,
    ],
    [
        0.032_983_653_932_388_47,
        0.929_286_861_586_343_4,
        0.036_144_666_350_642_36,
    ],
    [
        0.048_177_189_359_624_2,
        0.264_239_531_752_730_8,
        0.633_547_828_469_430_9,
    ],
];
const LMS_XYZ: M = [
    [
        1.226_879_875_845_924_3,
        -0.557_814_994_460_217_1,
        0.281_391_045_665_964_7,
    ],
    [
        -0.040_575_745_214_800_8,
        1.112_286_803_280_317,
        -0.071_711_058_065_516_4,
    ],
    [
        -0.076_372_936_674_660_1,
        -0.421_493_332_402_243_2,
        1.586_924_019_836_781_6,
    ],
];
const LMS_OKLAB: M = [
    [
        0.210_454_268_309_314,
        0.793_617_774_702_305_4,
        -0.004_072_043_011_619_3,
    ],
    [
        1.977_998_532_431_168_4,
        -2.428_592_242_048_58,
        0.450_593_709_617_411,
    ],
    [
        0.025_904_042_465_547_8,
        0.782_771_712_457_529_6,
        -0.808_675_754_923_077_4,
    ],
];
const OKLAB_LMS: M = [
    [1.0, 0.396_337_777_376_174_9, 0.215_803_757_309_913_64],
    [1.0, -0.105_561_345_815_658_57, -0.063_854_172_825_813_34],
    [1.0, -0.089_484_177_529_811_9, -1.291_485_548_019_409_2],
];
const D50: V = [0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585];

fn srgb_decode(v: f64) -> f64 {
    let a = v.abs();
    if a <= 0.04045 {
        v / 12.92
    } else {
        v.signum() * ((a + 0.055) / 1.055).powf(2.4)
    }
}
fn srgb_encode(v: f64) -> f64 {
    let a = v.abs();
    if a > 0.003_130_8 {
        v.signum() * (1.055 * a.powf(1.0 / 2.4) - 0.055)
    } else {
        12.92 * v
    }
}
fn power(v: f64, e: f64) -> f64 {
    v.signum() * v.abs().powf(e)
}
fn prophoto_decode(v: f64) -> f64 {
    if v.abs() <= 16.0 / 512.0 {
        v / 16.0
    } else {
        power(v, 1.8)
    }
}
fn prophoto_encode(v: f64) -> f64 {
    if v.abs() >= 1.0 / 512.0 {
        power(v, 1.0 / 1.8)
    } else {
        16.0 * v
    }
}

fn lab_to_xyz50([l, a, b]: V) -> V {
    const K: f64 = 24389.0 / 27.0;
    const E: f64 = 216.0 / 24389.0;
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (a / 500.0 + fy, fy - b / 200.0);
    let cube = |f: f64| {
        if f.powi(3) > E {
            f.powi(3)
        } else {
            (116.0 * f - 16.0) / K
        }
    };
    let y = if l > K * E { fy.powi(3) } else { l / K };
    [cube(fx) * D50[0], y * D50[1], cube(fz) * D50[2]]
}
fn xyz50_to_lab(v: V) -> V {
    const K: f64 = 24389.0 / 27.0;
    const E: f64 = 216.0 / 24389.0;
    let f = [0, 1, 2].map(|i| {
        let x = v[i] / D50[i];
        if x > E {
            x.cbrt()
        } else {
            (K * x + 16.0) / 116.0
        }
    });
    [
        116.0 * f[1] - 16.0,
        500.0 * (f[0] - f[1]),
        200.0 * (f[1] - f[2]),
    ]
}
fn to_polar([l, a, b]: V, epsilon: f64) -> V {
    let c = a.hypot(b);
    let h = if c <= epsilon {
        f64::NAN
    } else {
        b.atan2(a).to_degrees().rem_euclid(360.0)
    };
    [l, c, h]
}
fn from_polar([l, c, h]: V) -> V {
    let h = h.to_radians();
    [l, c * h.cos(), c * h.sin()]
}

/// Saturation and lightness from 0 to 100.
pub(crate) fn hsl_to_srgb([h, s, l]: V) -> V {
    let (h, s, l) = (h.rem_euclid(360.0), s / 100.0, l / 100.0);
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f64| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}
pub(crate) fn hwb_to_srgb([h, w, b]: V) -> V {
    let (w, b) = (w / 100.0, b / 100.0);
    if w + b >= 1.0 {
        return [w / (w + b); 3];
    }
    hsl_to_srgb([h, 100.0, 50.0]).map(|v| v * (1.0 - w - b) + w)
}
fn srgb_hue([r, g, b]: V) -> (f64, f64, f64) {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d.abs() < 1e-6 {
        f64::NAN
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, min, max)
}
fn srgb_to_hsl(v: V) -> V {
    let (mut h, min, max) = srgb_hue(v);
    let l = (min + max) / 2.0;
    let mut s = if l == 0.0 || l == 1.0 || h.is_nan() {
        0.0
    } else {
        (max - l) / l.min(1.0 - l)
    };
    // Very out of range colors.
    if s < 0.0 {
        h = (h + 180.0).rem_euclid(360.0);
        s = s.abs();
    }
    [h, s * 100.0, l * 100.0]
}
fn srgb_to_hwb(v: V) -> V {
    let (h, min, max) = srgb_hue(v);
    [h, min * 100.0, (1.0 - max) * 100.0]
}

fn to_xyz(space: Space, v: V) -> V {
    match space {
        Space::Srgb => mul(&SRGB_XYZ, v.map(srgb_decode)),
        Space::SrgbLinear => mul(&SRGB_XYZ, v),
        Space::Hsl => to_xyz(Space::Srgb, hsl_to_srgb(v)),
        Space::Hwb => to_xyz(Space::Srgb, hwb_to_srgb(v)),
        Space::DisplayP3 => mul(&P3_XYZ, v.map(srgb_decode)),
        Space::DisplayP3Linear => mul(&P3_XYZ, v),
        Space::A98 => mul(&A98_XYZ, v.map(|v| power(v, 563.0 / 256.0))),
        Space::Rec2020 => mul(&REC2020_XYZ, v.map(|v| power(v, 2.4))),
        Space::ProPhoto => mul(&D50_D65, mul(&PROPHOTO_XYZ50, v.map(prophoto_decode))),
        Space::XyzD65 => v,
        Space::XyzD50 => mul(&D50_D65, v),
        Space::Lab => mul(&D50_D65, lab_to_xyz50(v)),
        Space::Lch => to_xyz(Space::Lab, from_polar(v)),
        Space::Oklab => mul(&LMS_XYZ, mul(&OKLAB_LMS, v).map(|v| v.powi(3))),
        Space::Oklch => to_xyz(Space::Oklab, from_polar(v)),
    }
}
fn from_xyz(space: Space, v: V) -> V {
    match space {
        Space::Srgb => mul(&XYZ_SRGB, v).map(srgb_encode),
        Space::SrgbLinear => mul(&XYZ_SRGB, v),
        Space::Hsl => srgb_to_hsl(from_xyz(Space::Srgb, v)),
        Space::Hwb => srgb_to_hwb(from_xyz(Space::Srgb, v)),
        Space::DisplayP3 => mul(&XYZ_P3, v).map(srgb_encode),
        Space::DisplayP3Linear => mul(&XYZ_P3, v),
        Space::A98 => mul(&XYZ_A98, v).map(|v| power(v, 256.0 / 563.0)),
        Space::Rec2020 => mul(&XYZ_REC2020, v).map(|v| power(v, 1.0 / 2.4)),
        Space::ProPhoto => mul(&XYZ50_PROPHOTO, mul(&D65_D50, v)).map(prophoto_encode),
        Space::XyzD65 => v,
        Space::XyzD50 => mul(&D65_D50, v),
        Space::Lab => xyz50_to_lab(mul(&D65_D50, v)),
        Space::Lch => to_polar(from_xyz(Space::Lab, v), 0.0015),
        Space::Oklab => mul(&LMS_OKLAB, mul(&XYZ_LMS, v).map(f64::cbrt)),
        Space::Oklch => to_polar(from_xyz(Space::Oklab, v), 0.000_004),
    }
}

impl Absolute {
    pub const BLACK: Self = Self {
        space: Space::Srgb,
        legacy: true,
        c: [0.0; 3],
        alpha: 1.0,
    };

    /// `none` becomes 0.
    pub fn convert(&self, to: Space) -> Self {
        if self.space == to {
            return self.clone();
        }
        let v = self.c.map(|v| if v.is_nan() { 0.0 } else { f64::from(v) });
        // Without going through XYZ there is no rounding between forms of the same thing.
        let out = match (self.space, to) {
            (Space::Srgb, Space::Hsl) => srgb_to_hsl(v),
            (Space::Srgb, Space::Hwb) => srgb_to_hwb(v),
            (Space::Hsl, Space::Srgb) => hsl_to_srgb(v),
            (Space::Hwb, Space::Srgb) => hwb_to_srgb(v),
            (Space::Lab, Space::Lch) => to_polar(v, 0.0015),
            (Space::Oklab, Space::Oklch) => to_polar(v, 0.000_004),
            (Space::Lch, Space::Lab) | (Space::Oklch, Space::Oklab) => from_polar(v),
            _ => from_xyz(to, to_xyz(self.space, v)),
        };
        Self {
            space: to,
            legacy: false,
            c: out.map(|v| v as f32),
            alpha: self.alpha,
        }
    }

    /// As `convert`, but a missing component stays missing if the new space has one like it, and a hue that means nothing
    /// becomes missing.
    pub fn convert_keeping_none(&self, to: Space) -> Self {
        if self.space == to {
            return self.clone();
        }
        // So near to gray that the hue is only noise.
        let mut gray = self.clone();
        let c = gray.c;
        let gray_already = match self.space {
            Space::Hsl => c[1] <= 0.001_05,
            Space::Hwb => c[1] + c[2] >= 99.998_5,
            Space::Lch => c[1] <= 0.001_501,
            Space::Oklch => c[1] <= 0.000_004_05,
            _ => false,
        };
        match self.space {
            Space::Hsl | Space::Lch | Space::Oklch if gray_already => gray.c[1] = 0.0,
            Space::Hwb if gray_already => {
                let v = c[1] / (c[1] + c[2]) * 100.0;
                gray.c = [c[0], v, 100.0 - v];
            }
            _ => {}
        }
        let mut out = gray.convert(to);
        if gray_already && let Some(h) = to.hue_index() {
            out.c[h] = f32::NAN;
            if to != Space::Hwb {
                out.c[1] = 0.0;
            }
        }
        let missing = self.c.map(f32::is_nan);
        if missing == [true; 3] {
            out.c = [f32::NAN; 3];
            return out;
        }
        let (from_kinds, to_kinds) = (self.space.kinds(), to.kinds());
        for (value, kind) in self.c.iter().zip(from_kinds) {
            if value.is_nan() && kind != 0 {
                for (o, k) in out.c.iter_mut().zip(to_kinds) {
                    if k == kind {
                        *o = f32::NAN;
                    }
                }
            }
        }
        // Pairs that say the same together, as `a b` and the chroma.
        match (self.space, to) {
            (Space::Lab | Space::Oklab, Space::Lch | Space::Oklch | Space::Hsl)
                if missing[1] && missing[2] =>
            {
                out.c[1] = f32::NAN;
            }
            (Space::Hwb, Space::Lch | Space::Oklch) if missing[1] && missing[2] => {
                out.c[0] = f32::NAN;
                out.c[1] = f32::NAN;
            }
            (Space::Lch | Space::Oklch, Space::Hwb) if missing[0] && missing[1] => {
                out.c = [f32::NAN; 3];
            }
            (Space::Hsl, Space::Hwb) | (Space::Hwb, Space::Hsl) if missing[1] && missing[2] => {
                out.c = [self.c[0], f32::NAN, f32::NAN];
                if to == Space::Hwb {
                    out.c[0] = f32::NAN;
                }
            }
            _ => {}
        }
        out
    }

    /// The result of an operation in `hsl` or `hwb` is written in sRGB, unless something is missing.
    pub fn plain_polar(self) -> Self {
        let missing = self.c.iter().any(|v| v.is_nan()) || self.alpha.is_nan();
        let polar = matches!(self.space, Space::Hsl | Space::Hwb);
        let mut out = if polar && !missing {
            self.convert(Space::Srgb)
        } else {
            self
        };
        out.legacy = false;
        out
    }

    pub fn to_rgba(&self) -> Rgba {
        let c = self.convert(Space::Srgb).c;
        let unit = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        Rgba::new(unit(c[0]), unit(c[1]), unit(c[2]), unit(self.alpha))
    }
}

impl Interpolation {
    /// The color that is `t` of the way from one to the other.
    pub fn mix(self, current: Rgba, a: &Color, b: &Color, t: f32) -> Rgba {
        let current = Absolute {
            space: Space::Srgb,
            legacy: true,
            c: [current.r, current.g, current.b],
            alpha: current.a,
        };
        let [a, b] = [a, b].map(|c| c.absolute(&current, false));
        mix(self, &a, &b, t).to_rgba()
    }
}

/// `t` of `b` and the rest of `a`.
pub(crate) fn mix(how: Interpolation, a: &Absolute, b: &Absolute, t: f32) -> Absolute {
    let (mut a, mut b) = (
        a.convert_keeping_none(how.space),
        b.convert_keeping_none(how.space),
    );
    for i in 0..3 {
        if a.c[i].is_nan() {
            a.c[i] = b.c[i];
        } else if b.c[i].is_nan() {
            b.c[i] = a.c[i];
        }
    }
    if a.alpha.is_nan() {
        a.alpha = b.alpha;
    } else if b.alpha.is_nan() {
        b.alpha = a.alpha;
    }
    let hue = how.space.hue_index();
    if let Some(h) = hue
        && !a.c[h].is_nan()
    {
        let (x, mut y) = (a.c[h].rem_euclid(360.0), b.c[h].rem_euclid(360.0));
        let d = y - x;
        match how.hue {
            Hue::Shorter if d > 180.0 => y -= 360.0,
            Hue::Shorter if d < -180.0 => y += 360.0,
            Hue::Longer if d > 0.0 && d < 180.0 => y -= 360.0,
            Hue::Longer if d > -180.0 && d <= 0.0 => y += 360.0,
            Hue::Increasing if d < 0.0 => y += 360.0,
            Hue::Decreasing if d > 0.0 => y -= 360.0,
            _ => {}
        }
        (a.c[h], b.c[h]) = (x, y);
    }
    let lerp =
        |x: f32, y: f32| (f64::from(x) * (1.0 - f64::from(t)) + f64::from(y) * f64::from(t)) as f32;
    let alpha = lerp(a.alpha, b.alpha);
    let (wa, wb) = if alpha.is_nan() {
        (1.0, 1.0)
    } else {
        (a.alpha, b.alpha)
    };
    let c = std::array::from_fn(|i| {
        if hue == Some(i) {
            lerp(a.c[i], b.c[i]).rem_euclid(360.0)
        } else if !alpha.is_nan() && alpha <= 0.0 {
            // Nothing to see, but it has to be a number.
            lerp(a.c[i], b.c[i])
        } else {
            lerp(a.c[i] * wa, b.c[i] * wb) / if alpha.is_nan() { 1.0 } else { alpha }
        }
    });
    Absolute {
        space: how.space,
        legacy: false,
        c,
        alpha,
    }
}

fn contrast(c: &Absolute) -> Absolute {
    let c = c.to_rgba();
    let light = |v: f32| srgb_decode(f64::from(v));
    let y = 0.2126 * light(c.r) + 0.7152 * light(c.g) + 0.0722 * light(c.b);
    let white = 1.05 / (y + 0.05) >= (y + 0.05) / 0.05;
    Absolute {
        c: [if white { 1.0 } else { 0.0 }; 3],
        ..Absolute::BLACK
    }
}

fn mix_all(how: Interpolation, parts: &[(Absolute, f32)]) -> Absolute {
    let Some((first, rest)) = parts.split_first() else {
        return Absolute {
            alpha: 0.0,
            ..Absolute::BLACK
        };
    };
    let sum: f32 = parts.iter().map(|p| p.1).sum();
    let weight = |w: f32| if sum > 0.0 { w / sum } else { 1.0 };
    let (mut out, mut total) = (first.0.convert_keeping_none(how.space), weight(first.1));
    for (color, w) in rest {
        total += weight(*w);
        let t = if total > 0.0 { weight(*w) / total } else { 0.5 };
        out = mix(how, &out, color, t);
    }
    out.alpha *= sum.min(1.0);
    out.plain_polar()
}

/// In order: name, light and dark.
const SYSTEM: &[(&str, u32, u32)] = &[
    ("accentcolor", 0x0060_dfff, 0x60a5_faff),
    ("accentcolortext", 0xffff_ffff, 0x0000_00ff),
    ("activetext", 0xff00_00ff, 0xff66_66ff),
    ("buttonborder", 0x7676_76ff, 0x8585_85ff),
    ("buttonface", 0xefef_efff, 0x3b3b_3bff),
    ("buttontext", 0x0000_00ff, 0xffff_ffff),
    ("canvas", 0xffff_ffff, 0x1212_12ff),
    ("canvastext", 0x0000_00ff, 0xffff_ffff),
    ("field", 0xffff_ffff, 0x3b3b_3bff),
    ("fieldtext", 0x0000_00ff, 0xffff_ffff),
    ("graytext", 0x6d6d_6dff, 0xa0a0_a0ff),
    ("highlight", 0xb5d5_ffff, 0x2a4c_7dff),
    ("highlighttext", 0x0000_00ff, 0xffff_ffff),
    ("linktext", 0x0000_eeff, 0x9e9e_ffff),
    ("mark", 0xffff_00ff, 0xffff_00ff),
    ("marktext", 0x0000_00ff, 0x0000_00ff),
    ("selecteditem", 0x0060_dfff, 0x60a5_faff),
    ("selecteditemtext", 0xffff_ffff, 0x0000_00ff),
    ("visitedtext", 0x551a_8bff, 0xd0ad_f0ff),
    // The old names, that point to the new ones.
    ("activeborder", 0x7676_76ff, 0x8585_85ff),
    ("activecaption", 0xffff_ffff, 0x1212_12ff),
    ("appworkspace", 0xffff_ffff, 0x1212_12ff),
    ("background", 0xffff_ffff, 0x1212_12ff),
    ("buttonhighlight", 0xefef_efff, 0x3b3b_3bff),
    ("buttonshadow", 0xefef_efff, 0x3b3b_3bff),
    ("captiontext", 0x0000_00ff, 0xffff_ffff),
    ("inactiveborder", 0x7676_76ff, 0x8585_85ff),
    ("inactivecaption", 0xffff_ffff, 0x1212_12ff),
    ("inactivecaptiontext", 0x6d6d_6dff, 0xa0a0_a0ff),
    ("infobackground", 0xffff_ffff, 0x1212_12ff),
    ("infotext", 0x0000_00ff, 0xffff_ffff),
    ("menu", 0xffff_ffff, 0x1212_12ff),
    ("menutext", 0x0000_00ff, 0xffff_ffff),
    ("scrollbar", 0xffff_ffff, 0x1212_12ff),
    ("threeddarkshadow", 0x7676_76ff, 0x8585_85ff),
    ("threedface", 0xefef_efff, 0x3b3b_3bff),
    ("threedhighlight", 0x7676_76ff, 0x8585_85ff),
    ("threedlightshadow", 0x7676_76ff, 0x8585_85ff),
    ("threedshadow", 0x7676_76ff, 0x8585_85ff),
    ("window", 0xffff_ffff, 0x1212_12ff),
    ("windowframe", 0x7676_76ff, 0x8585_85ff),
    ("windowtext", 0x0000_00ff, 0xffff_ffff),
];

pub(crate) fn system_index(name: &str) -> Option<u8> {
    SYSTEM.iter().position(|s| s.0 == name).map(|n| n as u8)
}
pub(crate) fn system_name(n: u8) -> &'static str {
    SYSTEM.get(usize::from(n)).map_or("canvastext", |s| s.0)
}
fn system_color(n: u8, dark: bool) -> Absolute {
    let Some(s) = SYSTEM.get(usize::from(n)) else {
        return Absolute::BLACK;
    };
    let v = if dark { s.2 } else { s.1 };
    let byte = |shift: u32| (v >> shift & 0xff) as f32 / 255.0;
    Absolute {
        c: [byte(24), byte(16), byte(8)],
        alpha: byte(0),
        ..Absolute::BLACK
    }
}

/// Halfway of an animation: the old colors in sRGB and the rest, in Oklab.
pub(crate) fn between(a: &Color, b: &Color, t: f32) -> Option<Color> {
    if a == b {
        return Some(a.clone());
    }
    let old = |c: &Color| matches!(&c.0, Repr::Absolute(a) if a.legacy);
    if a.depends_on_current() || b.depends_on_current() {
        // The weights of a mix are shares: going past the ends stays at the end.
        let t = t.clamp(0.0, 1.0);
        let how = Interpolation {
            space: Space::Srgb,
            ..Default::default()
        };
        let parts = vec![(a.clone(), 1.0 - t), (b.clone(), t)];
        return Some(Color(Repr::Expression(Arc::new(Expression::Mix(
            how, parts,
        )))));
    }
    let legacy = old(a) && old(b);
    let how = Interpolation {
        space: if legacy { Space::Srgb } else { Space::Oklab },
        ..Default::default()
    };
    let (x, y) = (
        a.absolute(&Absolute::BLACK, false),
        b.absolute(&Absolute::BLACK, false),
    );
    let mut c = mix(how, &x, &y, t);
    c.alpha = c.alpha.clamp(0.0, 1.0);
    c.legacy = legacy;
    if legacy {
        c.c = c.c.map(|v| v.clamp(0.0, 1.0));
    }
    Some(Color(Repr::Absolute(c)))
}
