//! From the font of a style to the question that `lb-text` understands.
use lb_css::style::{
    Font, FontCaps, FontFamily, FontKerning, FontPosition, FontStyle, GenericFamily, OpticalSizing,
    Synthesis,
};
use lb_text::{Family, Generic, Query};

pub fn query(f: &Font) -> Query {
    let generic = |g: GenericFamily| match g {
        GenericFamily::Serif | GenericFamily::UiSerif => Generic::Serif,
        GenericFamily::SansSerif | GenericFamily::UiSansSerif | GenericFamily::UiRounded => {
            Generic::SansSerif
        }
        GenericFamily::Monospace | GenericFamily::UiMonospace => Generic::Monospace,
        GenericFamily::Cursive => Generic::Cursive,
        GenericFamily::Fantasy => Generic::Fantasy,
        GenericFamily::SystemUi => Generic::SystemUi,
        GenericFamily::Emoji => Generic::Emoji,
        GenericFamily::Math => Generic::Math,
    };
    let mut families: Vec<Family> = f
        .family
        .iter()
        .map(|n| match n {
            FontFamily::Name(n) => Family::Name(n.clone()),
            FontFamily::Generic(g) => Family::Generic(generic(*g)),
        })
        .collect();
    if !families.iter().any(|f| matches!(f, Family::Generic(_))) {
        families.push(Family::Generic(Generic::Serif));
    }
    let mut features: Vec<([u8; 4], u32)> = vec![];
    let mut on = |tag: &[u8; 4], v: u32| features.push((*tag, v));
    if f.kerning == FontKerning::None {
        on(b"kern", 0);
    }
    let l = &f.ligatures;
    for (tags, v) in [
        (&[b"liga", b"clig"][..], l.common),
        (&[b"dlig"], l.discretionary),
        (&[b"hlig"], l.historical),
        (&[b"calt"], l.contextual),
    ] {
        if let Some(v) = v {
            tags.iter().for_each(|t| on(t, u32::from(v)));
        }
    }
    let n = &f.numeric;
    for (tag, v) in [
        (b"lnum", n.lining),
        (b"onum", n.old_style),
        (b"pnum", n.proportional),
        (b"tnum", n.tabular),
        (b"frac", n.diagonal_fractions),
        (b"afrc", n.stacked_fractions),
        (b"ordn", n.ordinal),
        (b"zero", n.slashed_zero),
        (b"subs", f.position == FontPosition::Sub),
        (b"sups", f.position == FontPosition::Super),
        (b"titl", f.caps == FontCaps::TitlingCaps),
        (b"unic", f.caps == FontCaps::Unicase),
    ] {
        if v {
            on(tag, 1);
        }
    }
    features.extend(f.features.iter().map(|s| (s.tag, s.value.max(0.0) as u32)));
    Query {
        families,
        size: f.size.clamp(0.0, 10_000.0),
        weight: f.weight,
        oblique: match f.style {
            FontStyle::Oblique(d) => Some(d),
            _ => None,
        },
        italic: f.style == FontStyle::Italic,
        stretch: f.stretch,
        features,
        variations: f.variations.iter().map(|s| (s.tag, s.value)).collect(),
        letter_spacing: f.letter_spacing.resolve(f.size),
        word_spacing: f.word_spacing.resolve(f.size),
        fake_bold: f.synthesis_weight == Synthesis::Auto,
        fake_slant: f.synthesis_style == Synthesis::Auto,
        optical_size: f.optical_sizing == OpticalSizing::Auto,
        small_caps: matches!(
            f.caps,
            FontCaps::SmallCaps
                | FontCaps::AllSmallCaps
                | FontCaps::PetiteCaps
                | FontCaps::AllPetiteCaps
        ),
        language: "".into(),
    }
}

/// The sizes that `ex`, `ch` and the like need, from the real fonts.
pub struct RealMetrics(pub lb_text::Fonts);

impl lb_css::FontMetrics for RealMetrics {
    fn measure(&self, font: &Font) -> lb_css::Measures {
        let f = self.0.select(&query(font));
        let m = f.metrics();
        lb_css::Measures {
            x_height: m.x_height,
            cap_height: m.cap_height,
            zero: m.zero,
            ideograph: m.ideograph,
            line_height: m.line_height(),
        }
    }
}
