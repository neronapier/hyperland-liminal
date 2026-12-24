//! `data:` addresses, as in <https://fetch.spec.whatwg.org/#data-urls>.
use crate::{Error, Headers, Result, Url, url::percent_decode};
use base64::{
    Engine,
    alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
};

/// The loose rules of `atob`: spaces are ignored and the padding is optional.
pub fn forgiving_base64(data: &[u8]) -> Option<Vec<u8>> {
    let mut clean: Vec<u8> = data
        .iter()
        .copied()
        .filter(|b| !matches!(b, 9 | 10 | 12 | 13 | 32))
        .collect();
    if clean.len().is_multiple_of(4) {
        for _ in 0..2 {
            if clean.last() == Some(&b'=') {
                clean.pop();
            }
        }
    }
    let config = GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true);
    GeneralPurpose::new(&alphabet::STANDARD, config)
        .decode(clean)
        .ok()
}

pub fn load(url: &Url) -> Result<(Headers, Vec<u8>)> {
    let text = url.without_fragment().to_string();
    let rest = text.strip_prefix("data:").ok_or(Error::InvalidUrl)?;
    let (kind, data) = rest.split_once(',').ok_or(Error::InvalidUrl)?;
    let kind = kind.trim_matches([' ', '\t', '\n', '\r', '\u{c}']);
    let mut body = percent_decode(data.as_bytes());
    let mut kind = kind.to_string();
    if let Some(i) = kind.rfind(';')
        && kind[i + 1..].trim().eq_ignore_ascii_case("base64")
    {
        body = forgiving_base64(&body).ok_or(Error::InvalidUrl)?;
        kind.truncate(i);
    }
    if kind.starts_with(';') {
        kind.insert_str(0, "text/plain");
    }
    if crate::mime::Mime::parse(&kind).is_none() {
        kind = "text/plain;charset=US-ASCII".into();
    }
    let mut headers = Headers::default();
    headers.set("Content-Type", kind);
    Ok((headers, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn several() {
        let get = |s: &str| {
            load(&s.parse().unwrap()).map(|(h, b)| {
                (
                    h.get("content-type").unwrap().to_string(),
                    String::from_utf8(b).unwrap(),
                )
            })
        };
        let plain = "text/plain;charset=US-ASCII".to_string();
        assert_eq!(get("data:,a%20b#c"), Ok((plain.clone(), "a b".into())));
        assert_eq!(
            get("data:text/html;base64,aG9sYQ"),
            Ok(("text/html".into(), "hola".into()))
        );
        assert_eq!(
            get("data:;charset=utf-8,x"),
            Ok(("text/plain;charset=utf-8".into(), "x".into()))
        );
        assert_eq!(get("data:cosa,x"), Ok((plain, "x".into())));
        assert_eq!(get("data:text/html"), Err(Error::InvalidUrl));
        assert_eq!(get("data:;base64,%%%"), Err(Error::InvalidUrl));
    }
}
