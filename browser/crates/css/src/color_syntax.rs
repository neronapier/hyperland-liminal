//! Reading and writing colors.
use crate::calc::{self, Kind, Node, write_number};
use crate::color::{
    Absolute, Color, Expression, Hue, Interpolation, Repr, Space, hsl_to_srgb, hwb_to_srgb,
};
use crate::css::Writer;
use crate::parser::Parser;
use crate::tokens::Token;
use std::sync::Arc;

/// Sorted by name.
#[rustfmt::skip]
const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0_f8ff), ("antiquewhite", 0xfa_ebd7), ("aqua", 0x00_ffff), ("aquamarine", 0x7f_ffd4),
    ("azure", 0xf0_ffff), ("beige", 0xf5_f5dc), ("bisque", 0xff_e4c4), ("black", 0x00_0000),
    ("blanchedalmond", 0xff_ebcd), ("blue", 0x00_00ff), ("blueviolet", 0x8a_2be2), ("brown", 0xa5_2a2a),
    ("burlywood", 0xde_b887), ("cadetblue", 0x5f_9ea0), ("chartreuse", 0x7f_ff00), ("chocolate", 0xd2_691e),
    ("coral", 0xff_7f50), ("cornflowerblue", 0x64_95ed), ("cornsilk", 0xff_f8dc), ("crimson", 0xdc_143c),
    ("cyan", 0x00_ffff), ("darkblue", 0x00_008b), ("darkcyan", 0x00_8b8b), ("darkgoldenrod", 0xb8_860b),
    ("darkgray", 0xa9_a9a9), ("darkgreen", 0x00_6400), ("darkgrey", 0xa9_a9a9), ("darkkhaki", 0xbd_b76b),
    ("darkmagenta", 0x8b_008b), ("darkolivegreen", 0x55_6b2f), ("darkorange", 0xff_8c00), ("darkorchid", 0x99_32cc),
    ("darkred", 0x8b_0000), ("darksalmon", 0xe9_967a), ("darkseagreen", 0x8f_bc8f), ("darkslateblue", 0x48_3d8b),
    ("darkslategray", 0x2f_4f4f), ("darkslategrey", 0x2f_4f4f), ("darkturquoise", 0x00_ced1),
    ("darkviolet", 0x94_00d3), ("deeppink", 0xff_1493), ("deepskyblue", 0x00_bfff), ("dimgray", 0x69_6969),
    ("dimgrey", 0x69_6969), ("dodgerblue", 0x1e_90ff), ("firebrick", 0xb2_2222), ("floralwhite", 0xff_faf0),
    ("forestgreen", 0x22_8b22), ("fuchsia", 0xff_00ff), ("gainsboro", 0xdc_dcdc), ("ghostwhite", 0xf8_f8ff),
    ("gold", 0xff_d700), ("goldenrod", 0xda_a520), ("gray", 0x80_8080), ("green", 0x00_8000),
    ("greenyellow", 0xad_ff2f), ("grey", 0x80_8080), ("honeydew", 0xf0_fff0), ("hotpink", 0xff_69b4),
    ("indianred", 0xcd_5c5c), ("indigo", 0x4b_0082), ("ivory", 0xff_fff0), ("khaki", 0xf0_e68c),
    ("lavender", 0xe6_e6fa), ("lavenderblush", 0xff_f0f5), ("lawngreen", 0x7c_fc00), ("lemonchiffon", 0xff_facd),
    ("lightblue", 0xad_d8e6), ("lightcoral", 0xf0_8080), ("lightcyan", 0xe0_ffff),
    ("lightgoldenrodyellow", 0xfa_fad2), ("lightgray", 0xd3_d3d3), ("lightgreen", 0x90_ee90),
    ("lightgrey", 0xd3_d3d3), ("lightpink", 0xff_b6c1), ("lightsalmon", 0xff_a07a), ("lightseagreen", 0x20_b2aa),
    ("lightskyblue", 0x87_cefa), ("lightslategray", 0x77_8899), ("lightslategrey", 0x77_8899),
    ("lightsteelblue", 0xb0_c4de), ("lightyellow", 0xff_ffe0), ("lime", 0x00_ff00), ("limegreen", 0x32_cd32),
    ("linen", 0xfa_f0e6), ("magenta", 0xff_00ff), ("maroon", 0x80_0000), ("mediumaquamarine", 0x66_cdaa),
    ("mediumblue", 0x00_00cd), ("mediumorchid", 0xba_55d3), ("mediumpurple", 0x93_70db),
    ("mediumseagreen", 0x3c_b371), ("mediumslateblue", 0x7b_68ee), ("mediumspringgreen", 0x00_fa9a),
    ("mediumturquoise", 0x48_d1cc), ("mediumvioletred", 0xc7_1585), ("midnightblue", 0x19_1970),
    ("mintcream", 0xf5_fffa), ("mistyrose", 0xff_e4e1), ("moccasin", 0xff_e4b5), ("navajowhite", 0xff_dead),
    ("navy", 0x00_0080), ("oldlace", 0xfd_f5e6), ("olive", 0x80_8000), ("olivedrab", 0x6b_8e23),
    ("orange", 0xff_a500), ("orangered", 0xff_4500), ("orchid", 0xda_70d6), ("palegoldenrod", 0xee_e8aa),
    ("palegreen", 0x98_fb98), ("paleturquoise", 0xaf_eeee), ("palevioletred", 0xdb_7093), ("papayawhip", 0xff_efd5),
    ("peachpuff", 0xff_dab9), ("peru", 0xcd_853f), ("pink", 0xff_c0cb), ("plum", 0xdd_a0dd),
    ("powderblue", 0xb0_e0e6), ("purple", 0x80_0080), ("rebeccapurple", 0x66_3399), ("red", 0xff_0000),
    ("rosybrown", 0xbc_8f8f), ("royalblue", 0x41_69e1), ("saddlebrown", 0x8b_4513), ("salmon", 0xfa_8072),
    ("sandybrown", 0xf4_a460), ("seagreen", 0x2e_8b57), ("seashell", 0xff_f5ee), ("sienna", 0xa0_522d),
    ("silver", 0xc0_c0c0), ("skyblue", 0x87_ceeb), ("slateblue", 0x6a_5acd), ("slategray", 0x70_8090),
    ("slategrey", 0x70_8090), ("snow", 0xff_fafa), ("springgreen", 0x00_ff7f), ("steelblue", 0x46_82b4),
    ("tan", 0xd2_b48c), ("teal", 0x00_8080), ("thistle", 0xd8_bfd8), ("tomato", 0xff_6347), ("turquoise", 0x40_e0d0),
    ("violet", 0xee_82ee), ("wheat", 0xf5_deb3), ("white", 0xff_ffff), ("whitesmoke", 0xf5_f5f5),
    ("yellow", 0xff_ff00), ("yellowgreen", 0x9a_cd32),
];

fn legacy(r: f32, g: f32, b: f32, alpha: f32) -> Color {
    Color(Repr::Absolute(Absolute {
        space: Space::Srgb,
        legacy: true,
        c: [r, g, b],
        alpha,
    }))
}

fn from_hex(hex: &str) -> Option<Color> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    let one = |shift: u32| (v >> shift & 0xf) as f32 * 17.0 / 255.0;
    let two = |shift: u32| (v >> shift & 0xff) as f32 / 255.0;
    Some(match hex.len() {
        3 => legacy(one(8), one(4), one(0), 1.0),
        4 => legacy(one(12), one(8), one(4), one(0)),
        6 => legacy(two(16), two(8), two(0), 1.0),
        8 => legacy(two(24), two(16), two(8), two(0)),
        _ => return None,
    })
}

/// In lower case.
pub(crate) fn named(name: &str) -> Option<[u8; 3]> {
    let n = NAMED.binary_search_by_key(&name, |c| c.0).ok()?;
    let [_, r, g, b] = NAMED[n].1.to_be_bytes();
    Some([r, g, b])
}

/// The one of a `Repr::Named`.
pub(crate) fn by_name(n: u8) -> Absolute {
    let (v, alpha) = NAMED.get(usize::from(n)).map_or((0, 0.0), |c| (c.1, 1.0));
    let [_, r, g, b] = v.to_be_bytes().map(|v| f32::from(v) / 255.0);
    Absolute {
        c: [r, g, b],
        alpha,
        ..Absolute::BLACK
    }
}

fn from_name(name: &str) -> Option<Color> {
    let name = name.to_ascii_lowercase();
    if let Ok(n) = NAMED.binary_search_by_key(&&*name, |c| c.0) {
        return Some(Color(Repr::Named(n as u8)));
    }
    match &*name {
        "currentcolor" => Some(Color::CURRENT),
        "transparent" => Some(Color(Repr::Named(NAMED.len() as u8))),
        n => crate::color::system_index(n).map(|n| Color(Repr::System(n))),
    }
}

/// A component as it was written: `none` is NaN.
enum Component {
    None,
    Number(f32),
    Percent(f32),
    Angle(f32),
}

const MAX_DEPTH: u32 = 16;

impl Parser<'_> {
    pub fn color(&mut self) -> Option<Color> {
        self.color_at(0)
    }

    fn color_at(&mut self, depth: u32) -> Option<Color> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.attempt(|p| match p.peek()? {
            Token::Hash(h, _) => {
                p.next();
                from_hex(h)
            }
            Token::Ident(name) => {
                p.next();
                from_name(name).or_else(|| {
                    if p.options.quirks {
                        from_hex(name)
                    } else {
                        None
                    }
                })
            }
            Token::Function(_) => p.color_function(depth),
            Token::Number(v, true) if p.options.quirks && *v >= 0.0 => {
                let written = p.slice(p.at, p.at + 1);
                p.next();
                from_hex(&format!("{:0>6}", written.trim_start_matches('+')))
            }
            Token::Dimension(_, true, _) if p.options.quirks => {
                let written = p.slice(p.at, p.at + 1);
                p.next();
                from_hex(&format!("{written:0>6}"))
            }
            _ => None,
        })
    }

    fn component(&mut self) -> Option<Component> {
        if self.ident("none") {
            return Some(Component::None);
        }
        if let Some(channels) = self.options.channels
            && let Some(Token::Ident(name)) = self.peek()
            && let Some(c) = channels.iter().find(|c| name.eq_ignore_ascii_case(c.0))
        {
            self.next();
            return Some(if c.1.is_nan() {
                Component::None
            } else {
                Component::Number(c.1)
            });
        }
        match self.peek()? {
            Token::Number(v, _) => {
                self.next();
                Some(Component::Number(*v as f32))
            }
            Token::Percentage(v) => {
                self.next();
                Some(Component::Percent((*v / 100.0) as f32))
            }
            Token::Dimension(..) => self.angle(false).map(Component::Angle),
            Token::Function(_) => {
                if let Some(v) = self.calc_number(Kind::Number) {
                    Some(Component::Number(v))
                } else if let Some(v) = self.calc_number(Kind::Percent) {
                    Some(Component::Percent(v))
                } else {
                    self.calc_number(Kind::Degrees).map(Component::Angle)
                }
            }
            _ => None,
        }
    }

    fn alpha(&mut self) -> Option<f32> {
        Some(match self.component()? {
            Component::None => f32::NAN,
            Component::Number(v) | Component::Percent(v) => v.clamp(0.0, 1.0),
            Component::Angle(_) => return None,
        })
    }

    fn color_function(&mut self, depth: u32) -> Option<Color> {
        let (name, mut inner) = self.any_function()?;
        let name = name.to_ascii_lowercase();
        let p = &mut inner;
        let out = match &*name {
            "color-mix" => p.color_mix(depth)?,
            "light-dark" => {
                let a = p.color_at(depth + 1)?;
                p.comma().then_some(())?;
                let b = p.color_at(depth + 1)?;
                Color(Repr::Expression(Arc::new(Expression::LightDark(a, b))))
            }
            "contrast-color" => {
                let c = p.color_at(depth + 1)?;
                Color(Repr::Expression(Arc::new(Expression::Contrast(c))))
            }
            _ => p.plain_function(&name, depth)?,
        };
        p.at_end().then_some(out)
    }

    fn plain_function(&mut self, name: &str, depth: u32) -> Option<Color> {
        // What a 100% is worth in each component.
        let (mut space, full, channels): (Space, [f32; 3], [&'static str; 3]) = match name {
            "rgb" | "rgba" => (Space::Srgb, [255.0; 3], ["r", "g", "b"]),
            "hsl" | "hsla" => (Space::Hsl, [0.0, 100.0, 100.0], ["h", "s", "l"]),
            "hwb" => (Space::Hwb, [0.0, 100.0, 100.0], ["h", "w", "b"]),
            "lab" => (Space::Lab, [100.0, 125.0, 125.0], ["l", "a", "b"]),
            "oklab" => (Space::Oklab, [1.0, 0.4, 0.4], ["l", "a", "b"]),
            "lch" => (Space::Lch, [100.0, 150.0, 0.0], ["l", "c", "h"]),
            "oklch" => (Space::Oklch, [1.0, 0.4, 0.0], ["l", "c", "h"]),
            "color" => (Space::Srgb, [1.0; 3], ["r", "g", "b"]),
            _ => return None,
        };
        let origin = if self.ident("from") {
            Some(self.color_at(depth + 1)?)
        } else {
            None
        };
        let mut channels = channels;
        if name == "color" {
            space = self.keyword(Space::from_keyword)?;
            if space.is_polar() || matches!(space, Space::Lab | Space::Oklab) {
                return None;
            }
            if matches!(space, Space::XyzD50 | Space::XyzD65) {
                channels = ["x", "y", "z"];
            }
        }
        if let Some(origin) = &origin {
            let known = matches!(&origin.0, Repr::Absolute(_) | Repr::Named(_));
            let from = match (known, self.options.context) {
                (true, _) => origin.absolute(&Absolute::BLACK, false),
                (false, Some(cx)) => origin.absolute(&cx.color, cx.dark),
                (false, None) => {
                    self.want_context();
                    return None;
                }
            };
            let from = from.convert_keeping_none(space);
            let times = if name.starts_with("rgb") { 255.0 } else { 1.0 };
            let [a, b, c] = channels;
            self.options.channels = Some([
                (a, from.c[0] * times),
                (b, from.c[1] * times),
                (c, from.c[2] * times),
                ("alpha", from.alpha),
            ]);
        }
        let first = self.component()?;
        let commas =
            origin.is_none() && matches!(name, "rgb" | "rgba" | "hsl" | "hsla") && self.comma();
        let second = self.component()?;
        if commas && !self.comma() {
            return None;
        }
        let parts = [first, second, self.component()?];
        if commas {
            let percent = |c: &Component| matches!(c, Component::Percent(_));
            let number = |c: &Component| matches!(c, Component::Number(_));
            let ok = if space == Space::Srgb {
                parts.iter().all(percent) || parts.iter().all(number)
            } else {
                !matches!(parts[0], Component::None) && percent(&parts[1]) && percent(&parts[2])
            };
            if !ok {
                return None;
            }
        }
        let hue = space.hue_index();
        let mut c = [0.0; 3];
        for (n, part) in parts.into_iter().enumerate() {
            c[n] = match part {
                Component::None => f32::NAN,
                Component::Angle(v) if hue == Some(n) => v.rem_euclid(360.0),
                Component::Angle(_) => return None,
                Component::Percent(_) if hue == Some(n) => return None,
                Component::Number(v) if hue == Some(n) => v.rem_euclid(360.0),
                Component::Number(v) => v,
                Component::Percent(v) => v * full[n],
            };
        }
        let alpha = if commas {
            if self.comma() {
                if self.ident("none") {
                    return None;
                }
                self.alpha()?
            } else {
                1.0
            }
        } else if self.delim('/') {
            self.alpha()?
        } else if let (Some(ch), true) = (self.options.channels, origin.is_some()) {
            ch[3].1
        } else {
            1.0
        };
        let relative = origin.is_some();
        match space {
            Space::Srgb if name != "color" => {
                c = c.map(|v| {
                    if relative {
                        v / 255.0
                    } else {
                        (v / 255.0).clamp(0.0, 1.0)
                    }
                });
            }
            Space::Hsl if !relative => {
                c[1] = c[1].clamp(0.0, if commas { 100.0 } else { f32::MAX });
            }
            Space::Lab | Space::Lch => c[0] = c[0].clamp(0.0, 100.0),
            Space::Oklab | Space::Oklch => c[0] = c[0].clamp(0.0, 1.0),
            _ => {}
        }
        if matches!(space, Space::Lch | Space::Oklch) {
            c[1] = c[1].clamp(0.0, f32::MAX);
        }
        let mut out = Absolute {
            space,
            legacy: true,
            c,
            alpha,
        };
        if relative || name == "color" || !matches!(space, Space::Srgb | Space::Hsl | Space::Hwb) {
            out = out.plain_polar();
        } else if c.iter().any(|v| v.is_nan()) || alpha.is_nan() {
            out.legacy = false;
        }
        Some(Color(Repr::Absolute(out)))
    }

    /// After `in`.
    pub fn interpolation(&mut self) -> Option<Interpolation> {
        let space = self.keyword(Space::from_keyword)?;
        let mut hue = Hue::Shorter;
        if space.is_polar()
            && let Some(h) = self.keyword(Hue::from_keyword)
        {
            hue = h;
            self.ident("hue").then_some(())?;
        }
        Some(Interpolation {
            space,
            hue,
            implicit: false,
        })
    }

    fn color_mix(&mut self, depth: u32) -> Option<Color> {
        let how = if self.ident("in") {
            let how = self.interpolation()?;
            self.comma().then_some(())?;
            how
        } else {
            Interpolation {
                space: Space::Oklab,
                implicit: true,
                ..Default::default()
            }
        };
        let parts = self.list(|p| {
            let before = p.share()?;
            let color = p.color_at(depth + 1)?;
            Some((color, if before.is_some() { before } else { p.share()? }))
        })?;
        let given: f32 = parts.iter().filter_map(|p| p.1).sum();
        let missing = parts.iter().filter(|p| p.1.is_none()).count();
        let each = if missing > 0 {
            (1.0 - given).max(0.0) / missing as f32
        } else {
            0.0
        };
        let parts = parts
            .into_iter()
            .map(|(c, w)| (c, w.unwrap_or(each)))
            .collect();
        Some(Color(Repr::Expression(Arc::new(Expression::Mix(
            how, parts,
        )))))
    }

    /// The part of a color in a mix, if it is written.
    fn share(&mut self) -> Option<Option<f32>> {
        match self.peek() {
            Some(Token::Percentage(v)) if !(0.0..=100.0).contains(v) => None,
            _ => Some(self.percentage(0.0, 1.0)),
        }
    }

    pub fn calc_number(&mut self, kind: Kind) -> Option<f32> {
        self.attempt(|p| {
            let n = calc::parse(p, kind, None)?;
            // There is nothing they could be of.
            if kind != Kind::Percent && n.has_percent() {
                return None;
            }
            p.evaluate(&n)
        })
    }

    pub fn evaluate(&self, n: &Node) -> Option<f32> {
        let v = if n.has_units() {
            let Some(cx) = self.options.context else {
                self.want_context();
                return None;
            };
            n.compute(cx).resolve(1.0)
        } else {
            n.resolve(1.0)
        };
        Some(if v.is_nan() {
            0.0
        } else {
            v.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
        })
    }

    pub fn want_context(&self) {
        if let Some(w) = self.options.wanted {
            w.set(true);
        }
    }
}

fn write_alpha(a: f32, out: &mut String) {
    if a.is_nan() {
        return out.push_str("none");
    }
    // Two decimals if they are enough to get the same byte.
    let byte = (a * 255.0).round();
    let short = (a * 100.0).round() / 100.0;
    let v = if (short * 255.0).round() == byte {
        short
    } else {
        (a * 1000.0).round() / 1000.0
    };
    write_number(f64::from(v), out);
}

impl Absolute {
    pub fn write(&self, out: &mut String) {
        if self.legacy {
            let c = match self.space {
                Space::Hsl => hsl_to_srgb(self.zeroed()),
                Space::Hwb => hwb_to_srgb(self.zeroed()),
                _ => self.zeroed(),
            };
            let [r, g, b] = c.map(|v| (v * 255.0 + 1e-4).round().clamp(0.0, 255.0));
            let alpha = if self.alpha.is_nan() { 0.0 } else { self.alpha };
            if alpha >= 1.0 {
                out.push_str(&format!("rgb({r}, {g}, {b})"));
            } else {
                out.push_str(&format!("rgba({r}, {g}, {b}, "));
                write_alpha(alpha, out);
                out.push(')');
            }
            return;
        }
        let polar = matches!(self.space, Space::Hsl | Space::Hwb);
        match self.space {
            Space::Lab | Space::Lch | Space::Oklab | Space::Oklch | Space::Hsl | Space::Hwb => {
                out.push_str(self.space.keyword());
                out.push('(');
            }
            s => {
                out.push_str("color(");
                out.push_str(s.keyword());
                out.push(' ');
            }
        }
        for (n, v) in self.c.iter().enumerate() {
            if n > 0 {
                out.push(' ');
            }
            if v.is_nan() {
                out.push_str("none");
            } else {
                write_number(f64::from(*v), out);
                if polar && n > 0 {
                    out.push('%');
                }
            }
        }
        if self.alpha.is_nan() || self.alpha < 1.0 {
            out.push_str(" / ");
            if self.alpha.is_nan() {
                out.push_str("none");
            } else {
                write_number(f64::from(self.alpha), out);
            }
        }
        out.push(')');
    }

    fn zeroed(&self) -> [f64; 3] {
        self.c.map(|v| if v.is_nan() { 0.0 } else { f64::from(v) })
    }
}

impl Interpolation {
    /// `in oklch longer hue`.
    pub fn write(&self, out: &mut String) {
        out.push_str("in ");
        out.push_str(self.space.keyword());
        if self.hue != Hue::Shorter {
            out.push(' ');
            out.push_str(self.hue.keyword());
            out.push_str(" hue");
        }
    }
}

impl Color {
    pub(crate) fn write(&self, w: &mut Writer) {
        if let Some(current) = &w.current {
            return self.absolute(current, false).write(&mut w.out);
        }
        match &self.0 {
            Repr::Absolute(a) => a.write(&mut w.out),
            Repr::Named(n) => w
                .out
                .push_str(NAMED.get(usize::from(*n)).map_or("transparent", |c| c.0)),
            Repr::Current => w.out.push_str("currentcolor"),
            Repr::System(n) => w.out.push_str(crate::color::system_name(*n)),
            Repr::Expression(e) => match &**e {
                Expression::LightDark(a, b) => {
                    w.out.push_str("light-dark(");
                    a.write(w);
                    w.out.push_str(", ");
                    b.write(w);
                    w.out.push(')');
                }
                Expression::Contrast(c) => {
                    w.out.push_str("contrast-color(");
                    c.write(w);
                    w.out.push(')');
                }
                Expression::Mix(how, parts) => {
                    w.out.push_str("color-mix(");
                    if (how.space, how.hue) != (Space::Oklab, Hue::Shorter) {
                        how.write(&mut w.out);
                        w.out.push_str(", ");
                    }
                    let equal = 1.0 / parts.len() as f32;
                    let all_equal = parts.iter().all(|p| (p.1 - equal).abs() < 1e-6);
                    for (n, (c, share)) in parts.iter().enumerate() {
                        if n > 0 {
                            w.out.push_str(", ");
                        }
                        c.write(w);
                        if !all_equal {
                            w.out.push(' ');
                            write_number(f64::from(*share) * 100.0, &mut w.out);
                            w.out.push('%');
                        }
                    }
                    w.out.push(')');
                }
            },
        }
    }
}
