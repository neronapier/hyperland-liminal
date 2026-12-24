//! What a response is, from its header and, when that does not say, from its first bytes.
use crate::Headers;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Mime {
    /// `text/html`, in lower case.
    pub essence: String,
    pub charset: Option<String>,
}

impl Mime {
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split(';');
        let essence = parts.next()?.trim().to_ascii_lowercase();
        let (a, b) = essence.split_once('/')?;
        if !crate::types::is_token(a) || !crate::types::is_token(b) {
            return None;
        }
        let charset = parts.find_map(|p| {
            let (k, v) = p.split_once('=')?;
            let v = v.trim().trim_matches('"');
            (k.trim().eq_ignore_ascii_case("charset") && !v.is_empty()).then(|| v.into())
        });
        Some(Self { essence, charset })
    }

    pub fn is_html(&self) -> bool {
        self.essence == "text/html"
    }
    pub fn is_xml(&self) -> bool {
        matches!(self.essence.as_str(), "text/xml" | "application/xml")
            || self.essence.ends_with("+xml")
    }
    pub fn is_image(&self) -> bool {
        self.essence.starts_with("image/")
    }
    pub fn is_json(&self) -> bool {
        matches!(self.essence.as_str(), "application/json" | "text/json")
            || self.essence.ends_with("+json")
    }
    pub fn is_script(&self) -> bool {
        matches!(
            self.essence.as_str(),
            "text/javascript"
                | "application/javascript"
                | "application/x-javascript"
                | "application/ecmascript"
                | "text/ecmascript"
                | "text/jscript"
                | "text/x-javascript"
        )
    }
    /// What can be shown as text.
    pub fn is_text(&self) -> bool {
        self.essence.starts_with("text/") || self.is_json() || self.is_script() || self.is_xml()
    }
}

/// That of the header, corrected as <https://mimesniff.spec.whatwg.org/> says.
pub fn of(headers: &Headers, body: &[u8]) -> Mime {
    let declared = headers
        .joined("content-type")
        .and_then(|h| h.split(',').rev().find_map(Mime::parse));
    if headers.get("x-content-type-options").is_some_and(|v| {
        v.split(',')
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff"))
    }) {
        return declared.unwrap_or_else(|| Mime {
            essence: "application/octet-stream".into(),
            charset: None,
        });
    }
    match declared {
        Some(m) if m.is_image() && m.essence != "image/svg+xml" => Mime {
            essence: image(body).map_or(m.essence, Into::into),
            charset: None,
        },
        Some(m) if m.essence == "text/plain" && m.charset.is_none() && is_binary(body) => Mime {
            essence: "application/octet-stream".into(),
            charset: None,
        },
        Some(m)
            if !matches!(
                m.essence.as_str(),
                "unknown/unknown" | "application/unknown"
            ) =>
        {
            m
        }
        _ => Mime {
            essence: sniff(body).into(),
            charset: None,
        },
    }
}

fn is_binary(body: &[u8]) -> bool {
    let b = &body[..body.len().min(1445)];
    !matches!(
        b,
        [0xfe, 0xff, ..] | [0xff, 0xfe, ..] | [0xef, 0xbb, 0xbf, ..]
    ) && b
        .iter()
        .any(|b| matches!(b, 0..=8 | 0x0b | 0x0e..=0x1a | 0x1c..=0x1f))
}

pub fn image(b: &[u8]) -> Option<&'static str> {
    Some(match b {
        [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            b'V',
            b'P',
            ..,
        ] => "image/webp",
        [b'B', b'M', ..] => "image/bmp",
        [0, 0, 1 | 2, 0, ..] => "image/x-icon",
        [
            _,
            _,
            _,
            _,
            b'f',
            b't',
            b'y',
            b'p',
            b'a',
            b'v',
            b'i',
            b'f' | b's',
            ..,
        ] => "image/avif",
        _ => return None,
    })
}

fn sniff(body: &[u8]) -> &'static str {
    let body = &body[..body.len().min(1445)];
    let start = body
        .iter()
        .position(|b| !matches!(b, 9 | 10 | 12 | 13 | 32))
        .unwrap_or(body.len());
    let text = &body[start..];
    const TAGS: [&str; 17] = [
        "<!doctype html",
        "<html",
        "<head",
        "<script",
        "<iframe",
        "<h1",
        "<div",
        "<font",
        "<table",
        "<a",
        "<style",
        "<title",
        "<b",
        "<body",
        "<br",
        "<p",
        "<!--",
    ];
    let tag = TAGS.iter().any(|t| {
        text.get(..t.len())
            .is_some_and(|x| x.eq_ignore_ascii_case(t.as_bytes()))
            && (*t == "<!--" || matches!(text.get(t.len()), Some(b' ' | b'>')))
    });
    if tag {
        "text/html"
    } else if text.starts_with(b"<?xml") {
        "text/xml"
    } else if text.starts_with(b"%PDF-") {
        "application/pdf"
    } else if let Some(i) = image(body) {
        i
    } else if is_binary(body) {
        "application/octet-stream"
    } else {
        "text/plain"
    }
}

/// For files of this computer, that come without header.
pub fn from_extension(path: &std::path::Path) -> Option<&'static str> {
    let e = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match e.as_str() {
        "html" | "htm" => "text/html",
        "xhtml" => "application/xhtml+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" | "md" | "rs" | "toml" | "log" => "text/plain",
        "xml" => "text/xml",
        "pdf" => "application/pdf",
        _ => return None,
    })
}
