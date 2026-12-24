//! From the bytes of an image to something that can be drawn.
use image::{ImageDecoder, ImageReader, Limits};
use lb_gfx::Image;
use lb_layout::{Picture, svg_picture};
use lb_text::Fonts;
use std::{io::Cursor, sync::Arc};

/// On each side. More than any screen, and less than what would fill the memory.
const MAX_SIDE: u32 = 16_384;
const MAX_BYTES: u64 = 512 * 1024 * 1024;

pub fn decode(data: &[u8], mime: &str, density: f32, fonts: &Fonts) -> Option<Picture> {
    if mime == "image/svg+xml" || looks_like_svg(data) {
        return svg_picture(&svg_document(data), fonts);
    }
    pixels(data).map(|(i, turn)| Picture::pixels(Arc::new(i), density).turned(turn))
}

fn svg_document(data: &[u8]) -> lb_dom::Document {
    let options = lb_html::Options::default();
    let mut d = lb_html::parse(data, Some("utf-8"), &options).document;
    // The parser of pages puts it inside `<body>`, and here it is the whole document.
    let root = d.root();
    let svg = d
        .subtree(root)
        .find(|n| d.element(*n).is_some_and(|e| e.name == "svg"));
    if let Some(svg) = svg {
        while let Some(c) = d.first_child(root) {
            d.detach(c);
        }
        d.detach(svg);
        d.append(root, svg);
    }
    d
}

fn looks_like_svg(data: &[u8]) -> bool {
    let start = &data[..data.len().min(1024)];
    start.trim_ascii_start().starts_with(b"<") && start.windows(4).any(|w| w == b"<svg")
}

/// Already turned as its Exif says, that is the second one.
pub fn pixels(data: &[u8]) -> Option<(Image, u8)> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().ok();
    let mut i = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(t) = turn {
        i.apply_orientation(t);
    }
    let i = i.into_rgba8();
    let image = Image {
        width: i.width(),
        height: i.height(),
        pixels: i.into_raw(),
    };
    Some((image, turn.map_or(1, |t| t.to_exif())))
}

/// The best of `srcset` for this window: its address and its density.
pub fn choose(
    srcset: &str,
    sizes: Option<&str>,
    src: Option<&str>,
    env: &lb_css::Environment,
) -> Option<(String, f32)> {
    let mut all: Vec<(String, f32)> = vec![];
    let mut rest = srcset;
    let mut widths = false;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() || all.len() > 100 {
            break;
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(rest.len());
        let (mut url, mut after) = rest.split_at(end);
        let mut descriptor = "";
        if url.ends_with(',') {
            url = url.trim_end_matches(',');
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (descriptor, after) = after.split_at(end);
        }
        rest = after;
        let d = descriptor.trim();
        let number = |s: &str| s.parse::<f32>().ok().filter(|n| n.is_finite() && *n > 0.0);
        let density = if d.is_empty() {
            Some(1.0)
        } else if let Some(x) = d.strip_suffix('x') {
            number(x)
        } else if let Some(w) = d
            .split_ascii_whitespace()
            .next()
            .and_then(|d| d.strip_suffix('w'))
        {
            widths = true;
            number(w).map(|w| w / lb_css::source_size(sizes.unwrap_or("100vw"), env).max(1.0))
        } else {
            None
        };
        if let Some(d) = density {
            all.push((url.into(), d));
        }
    }
    if let Some(s) = src.filter(|s| !s.trim().is_empty())
        && !all.iter().any(|a| a.1 == 1.0)
        && !widths
    {
        all.push((s.into(), 1.0));
    }
    if all.is_empty() {
        return src
            .filter(|s| !s.trim().is_empty())
            .map(|s| (s.into(), 1.0));
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    let enough = all.iter().position(|a| a.1 >= env.scale * 0.95);
    Some(all.swap_remove(enough.unwrap_or(all.len() - 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing() {
        let c = |set: &str, sizes, src, width, scale| {
            let env = lb_css::Environment {
                width,
                scale,
                ..Default::default()
            };
            choose(set, sizes, src, &env).map(|(u, _)| u)
        };
        assert_eq!(
            c("a.png 1x, b.png 2x", None, None, 800.0, 2.0).as_deref(),
            Some("b.png")
        );
        assert_eq!(
            c("b.png 2x", None, Some("a.png"), 800.0, 1.0).as_deref(),
            Some("a.png")
        );
        let set = "a.png 400w, b.png 800w, c.png 1600w";
        assert_eq!(c(set, None, None, 700.0, 1.0).as_deref(), Some("b.png"));
        let sizes = Some("(max-width: 900px) 50vw, 200px");
        assert_eq!(c(set, sizes, None, 700.0, 1.0).as_deref(), Some("a.png"));
        assert_eq!(c("", None, Some("x"), 1.0, 1.0).as_deref(), Some("x"));
        assert_eq!(
            c("data:image/png;base64,AA 1x", None, None, 1.0, 1.0).as_deref(),
            Some("data:image/png;base64,AA")
        );
        assert_eq!(c("", None, Some(" "), 1.0, 1.0), None);
    }

    /// A camera held sideways: what is drawn is upright, and layout knows how it was in the file.
    #[test]
    fn turned_as_its_exif_says() {
        use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
        let mut file = vec![];
        let mut e = PngEncoder::new(&mut file);
        let exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        e.set_exif_metadata(exif.to_vec()).unwrap();
        e.write_image(&[0; 3 * 2 * 4], 3, 2, ExtendedColorType::Rgba8)
            .unwrap();
        let p = decode(&file, "image/png", 1.0, &Fonts::default()).unwrap();
        assert_eq!((p.width, p.height, p.turn), (Some(2.0), Some(3.0), 6));
    }

    #[test]
    fn not_an_image() {
        assert!(pixels(b"hola").is_none() && pixels(b"\x89PNG\r\n\x1a\n").is_none());
    }
}
