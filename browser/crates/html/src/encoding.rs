//! Which encoding the bytes are in, and turning them into text. The tables are those of `encoding_rs`.
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};

/// How much is looked at for a `<meta>` before starting, as the standard advises.
pub(crate) const PRESCAN: usize = 1024;

/// The standard name of the encoding a label stands for: `latin1` is `windows-1252`.
pub fn encoding_name(label: &str) -> Option<&'static str> {
    Some(Encoding::for_label(label.as_bytes())?.name())
}

/// The encoding declared by the first bytes: their byte order mark, a `<meta>` or an XML declaration. For what
/// arrives without `charset` in its header. The last value says whether it is certain.
pub(crate) fn sniff(bytes: &[u8]) -> Option<(&'static Encoding, bool)> {
    if let Some((e, _)) = Encoding::for_bom(bytes) {
        return Some((e, true));
    }
    let head = &bytes[..bytes.len().min(PRESCAN)];
    Some((prescan(head).or_else(|| xml_declaration(head))?, false))
}

/// A declaration inside the page cannot be right if it says UTF-16: it has been read as ASCII.
pub(crate) fn from_page(e: &'static Encoding) -> &'static Encoding {
    if e == UTF_16LE || e == UTF_16BE {
        UTF_8
    } else if e == X_USER_DEFINED {
        WINDOWS_1252
    } else {
        e
    }
}

fn is_space(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | 0x0C | b'\r' | b' ')
}

/// `None` also when the bytes run out: a tag cut in half says nothing.
fn prescan(b: &[u8]) -> Option<&'static Encoding> {
    if b.starts_with(b"<\0?\0x\0") {
        return Some(UTF_16LE);
    }
    if b.starts_with(b"\0<\0?\0x") {
        return Some(UTF_16BE);
    }
    let mut at = 0;
    while at < b.len() {
        at += memchr::memchr(b'<', &b[at..])?;
        let rest = &b[at..];
        if rest.starts_with(b"<!--") {
            at += 2 + memchr::memmem::find(&rest[2..], b"-->")? + 3;
            continue;
        }
        let letter = |i: usize| rest.get(i).is_some_and(u8::is_ascii_alphabetic);
        if rest.len() > 5
            && rest[1..5].eq_ignore_ascii_case(b"meta")
            && (is_space(rest[5]) || rest[5] == b'/')
        {
            at += 5;
            if let Some(e) = meta(b, &mut at)? {
                return Some(e);
            }
        } else if letter(1) || rest.get(1) == Some(&b'/') && letter(2) {
            at += rest.iter().position(|b| is_space(*b) || *b == b'>')?;
            while attribute(b, &mut at)?.is_some() {}
        } else if matches!(rest.get(1)?, b'!' | b'/' | b'?') {
            at += memchr::memchr(b'>', rest)?;
        }
        at += 1;
    }
    None
}

/// The outer `None`: no more bytes. The inner one: this `<meta>` does not declare anything.
fn meta(b: &[u8], at: &mut usize) -> Option<Option<&'static Encoding>> {
    let (mut seen, mut pragma, mut needs_pragma): (Vec<Vec<u8>>, _, _) = (vec![], false, None);
    // `Some(None)`: declared, and unknown.
    let mut charset: Option<Option<&'static Encoding>> = None;
    while let Some((name, value)) = attribute(b, at)? {
        if seen.contains(&name) {
            continue;
        }
        match name.as_slice() {
            b"http-equiv" => pragma |= value == b"content-type",
            b"content" => {
                if charset.is_none()
                    && let Some(e) = from_content(&String::from_utf8_lossy(&value))
                {
                    charset = Some(Some(e));
                    needs_pragma = Some(true);
                }
            }
            b"charset" => {
                charset = Some(Encoding::for_label(&value));
                needs_pragma = Some(false);
            }
            _ => {}
        }
        seen.push(name);
    }
    Some(match needs_pragma {
        None => None,
        Some(true) if !pragma => None,
        Some(_) => charset.flatten().map(from_page),
    })
}

type Pair = (Vec<u8>, Vec<u8>);

fn attribute(b: &[u8], at: &mut usize) -> Option<Option<Pair>> {
    while is_space(*b.get(*at)?) || b[*at] == b'/' {
        *at += 1;
    }
    if b[*at] == b'>' {
        return Some(None);
    }
    let (mut name, mut value) = (vec![], vec![]);
    loop {
        match *b.get(*at)? {
            b'=' if !name.is_empty() => break,
            c if is_space(c) => {
                while is_space(*b.get(*at)?) {
                    *at += 1;
                }
                if b[*at] != b'=' {
                    return Some(Some((name, value)));
                }
                break;
            }
            b'/' | b'>' => return Some(Some((name, value))),
            c => name.push(c.to_ascii_lowercase()),
        }
        *at += 1;
    }
    *at += 1;
    while is_space(*b.get(*at)?) {
        *at += 1;
    }
    match b[*at] {
        quote @ (b'"' | b'\'') => {
            let end = memchr::memchr(quote, &b[*at + 1..])?;
            value = b[*at + 1..][..end].to_ascii_lowercase();
            *at += end + 2;
        }
        _ => {
            while !is_space(*b.get(*at)?) && b[*at] != b'>' {
                value.push(b[*at].to_ascii_lowercase());
                *at += 1;
            }
        }
    }
    Some(Some((name, value)))
}

/// The encoding in the `content` of a `<meta http-equiv=content-type>`.
pub(crate) fn from_content(content: &str) -> Option<&'static Encoding> {
    // Lower case does not change the places: only ASCII is touched.
    let lower = content.to_ascii_lowercase();
    let mut at = 0;
    loop {
        at += lower[at..].find("charset")? + "charset".len();
        let rest = lower[at..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let label = match value.chars().next()? {
            quote @ ('"' | '\'') => {
                let inside = &value[1..];
                &inside[..inside.find(quote)?]
            }
            _ => value
                .split(|c: char| c.is_ascii_whitespace() || c == ';')
                .next()?,
        };
        return Encoding::for_label(label.as_bytes());
    }
}

fn xml_declaration(b: &[u8]) -> Option<&'static Encoding> {
    if !b.starts_with(b"<?xml") {
        return None;
    }
    let b = &b[..memchr::memchr(b'>', b)?];
    let trim = |b: &'_ [u8]| b.iter().take_while(|b| **b <= b' ').count();
    let mut b = &b[memchr::memmem::find(b, b"encoding")? + 8..];
    b = &b[trim(b)..];
    b = b.strip_prefix(b"=")?;
    b = &b[trim(b)..];
    let (quote, b) = b.split_first()?;
    if !matches!(quote, b'"' | b'\'') {
        return None;
    }
    let label = &b[..memchr::memchr(*quote, b)?];
    if label.iter().any(|b| *b <= b' ') {
        return None;
    }
    Some(from_page(Encoding::for_label(label)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(page: &[u8]) -> &'static str {
        sniff(page).map_or("", |(e, _)| e.name())
    }

    #[test]
    fn looks_at_the_first_bytes() {
        let meta = br#"<!DOCTYPE HTML><script>f('<meta charset="iso8859-2">')</script>"#;
        assert_eq!(found(meta), "ISO-8859-2");
        let page = crate::parse(meta, None, &crate::Options::default());
        assert_eq!(page.encoding, "ISO-8859-2");
        assert_eq!(found(b"<p a=<meta charset=big5>"), "");
        assert_eq!(
            found(b"<!-- <meta charset=big5> --><meta charset=utf-16>"),
            "UTF-8"
        );
        assert_eq!(found(b"<meta charset=big5"), "");
        assert_eq!(found(b"<meta content='a;charset = \"big5\"'>"), "");
        assert_eq!(
            found(b"<META content='a;charset = \"big5\"' http-equiv=Content-Type>"),
            "Big5"
        );
        assert_eq!(found(b"<?xml encoding = 'koi8-r' ?>"), "KOI8-R");
        assert_eq!(found(b"\xFF\xFEh\0"), "UTF-16LE");
        assert_eq!(found(b"<\0?\0x\0"), "UTF-16LE");
    }
}
