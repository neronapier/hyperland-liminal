//! Between the fonts that a style names and those that `lb-text` finds.
use crate::{cssx::FontFace, state::FontSource};
use lb_css::style::{
    Font, FontCaps, FontFamily, FontStyle, GenericFamily, OpticalSizing, Synthesis,
};
use lb_net::Url;
use lb_text::{FaceInfo, Family, Generic, Query};

pub fn query(f: &Font) -> Query {
    Query {
        families: f
            .family
            .iter()
            .map(|f| match f {
                FontFamily::Name(n) => Family::Name(n.to_string().into()),
                FontFamily::Generic(g) => Family::Generic(match g {
                    GenericFamily::Serif | GenericFamily::UiSerif => Generic::Serif,
                    GenericFamily::Monospace | GenericFamily::UiMonospace => Generic::Monospace,
                    GenericFamily::Cursive => Generic::Cursive,
                    GenericFamily::Fantasy => Generic::Fantasy,
                    GenericFamily::Emoji => Generic::Emoji,
                    GenericFamily::Math => Generic::Math,
                    GenericFamily::SystemUi => Generic::SystemUi,
                    _ => Generic::SansSerif,
                }),
            })
            .collect(),
        size: f.size,
        weight: f.weight,
        italic: matches!(f.style, FontStyle::Italic),
        oblique: match f.style {
            FontStyle::Oblique(d) => Some(d),
            _ => None,
        },
        variations: f.variations.iter().map(|v| (v.tag, v.value)).collect(),
        features: f.features.iter().map(|v| (v.tag, v.value as u32)).collect(),
        fake_bold: f.synthesis_weight == Synthesis::Auto,
        fake_slant: f.synthesis_style == Synthesis::Auto,
        optical_size: f.optical_sizing == OpticalSizing::Auto,
        small_caps: f.caps == FontCaps::SmallCaps,
        ..Query::default()
    }
}

/// What a `@font-face` says, and from where it can be taken, in order.
pub fn face(f: &FontFace, sheet: Option<&str>, base: &Url) -> (FaceInfo, Vec<FontSource>) {
    let base = sheet
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| base.clone());
    let info = FaceInfo {
        family: f.family.clone(),
        weight: f.weight,
        italic: f.italic,
        stretch: f.stretch,
        ranges: f.ranges.clone(),
    };
    let sources = f
        .sources
        .iter()
        .filter_map(|s| match s {
            crate::cssx::Source::Local(n) => Some(FontSource::Local(n.clone())),
            crate::cssx::Source::Url { url, format } => {
                let known = format.as_deref().is_none_or(|f| {
                    let f = f.to_ascii_lowercase();
                    ["woff2", "woff", "truetype", "opentype"]
                        .iter()
                        .any(|k| f.starts_with(k))
                });
                known
                    .then(|| base.join(url).ok())
                    .flatten()
                    .map(FontSource::Url)
            }
        })
        .collect();
    (info, sources)
}
