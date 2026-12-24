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
    pixels(data).map(|i| Picture::pixels(Arc::new(i), density))
}

fn svg_document(data: &[u8]) -> lb_dom::Document {
    let options = lb_html::Options::default();
    lb_html::parse(data, Some("utf-8"), &options).document
}

fn looks_like_svg(data: &[u8]) -> bool {
    let start = &data[..data.len().min(1024)];
    start.trim_ascii_start().starts_with(b"<") && start.windows(4).any(|w| w == b"<svg")
}

pub fn pixels(data: &[u8]) -> Option<Image> {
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
    Some(Image {
        width: i.width(),
        height: i.height(),
        pixels: i.into_raw(),
    })
}

/// The best of `srcset` for this window: its address and its density.
pub fn choose(
    srcset: &str,
    sizes: Option<&str>,
    src: Option<&str>,
    viewport: f32,
    scale: f32,
) -> Option<(String, f32)> {
    let mut all: Vec<(String, f32)> = vec![];
    let mut rest = srcset;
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
            number(w).map(|w| w / source_size(sizes, viewport))
        } else {
            None
        };
        if let Some(d) = density {
            all.push((url.into(), d));
        }
    }
    if let Some(s) = src.filter(|s| !s.trim().is_empty())
        && !all.iter().any(|a| a.1 == 1.0)
        && !srcset.contains("w")
    {
        all.push((s.into(), 1.0));
    }
    if all.is_empty() {
        return src
            .filter(|s| !s.trim().is_empty())
            .map(|s| (s.into(), 1.0));
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    let enough = all.iter().position(|a| a.1 >= scale * 0.95);
    Some(all.swap_remove(enough.unwrap_or(all.len() - 1)))
}

/// `sizes`, in pixels. It understands the usual: a list of `(max-width: …) size`.
fn source_size(sizes: Option<&str>, viewport: f32) -> f32 {
    let length = |s: &str| -> Option<f32> {
        let s = s.trim();
        let cut = s.find(|c: char| c.is_ascii_alphabetic() || c == '%')?;
        let n: f32 = s[..cut].trim().parse().ok()?;
        Some(match &s[cut..] {
            "px" => n,
            "vw" => n * viewport / 100.0,
            "em" | "rem" => n * 16.0,
            _ => return None,
        })
    };
    for part in sizes.unwrap_or("100vw").split(',') {
        let part = part.trim();
        let (condition, size) = match part.rfind(')') {
            Some(i) if part.starts_with('(') => (&part[..=i], &part[i + 1..]),
            _ => ("", part),
        };
        let fits = condition.split("and").all(|c| {
            let c = c.trim().trim_matches(['(', ')']);
            let Some((k, v)) = c.split_once(':') else {
                return c.is_empty();
            };
            match (k.trim(), length(v)) {
                ("max-width", Some(v)) => viewport <= v,
                ("min-width", Some(v)) => viewport >= v,
                _ => false,
            }
        });
        if fits && let Some(l) = length(size) {
            return l.max(1.0);
        }
    }
    viewport.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing() {
        let c = |set: &str, sizes, src, w, s| choose(set, sizes, src, w, s).map(|(u, _)| u);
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

    #[test]
    fn not_an_image() {
        assert!(pixels(b"hola").is_none() && pixels(b"\x89PNG\r\n\x1a\n").is_none());
    }
}
