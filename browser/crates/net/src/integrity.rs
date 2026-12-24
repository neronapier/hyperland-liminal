//! The `integrity` attribute: what arrives has to be what the page expected.
use base64::{Engine, prelude::BASE64_STANDARD};
use ring::digest;

fn strength(name: &str) -> Option<(&'static digest::Algorithm, u8)> {
    match name.to_ascii_lowercase().as_str() {
        "sha256" => Some((&digest::SHA256, 0)),
        "sha384" => Some((&digest::SHA384, 1)),
        "sha512" => Some((&digest::SHA512, 2)),
        _ => None,
    }
}

/// One expression: `sha256-…`.
pub fn matches_one(expression: &str, data: &[u8]) -> bool {
    let Some((name, value)) = expression.split_once('-') else {
        return false;
    };
    let value = value.split('?').next().unwrap_or_default();
    let value = value.replace('-', "+").replace('_', "/");
    strength(name).is_some_and(|(a, _)| {
        BASE64_STANDARD
            .decode(value)
            .is_ok_and(|v| v == digest::digest(a, data).as_ref())
    })
}

/// The whole attribute: one of the strongest has to match. Without any that is understood, everything is good.
pub fn matches(attribute: &str, data: &[u8]) -> bool {
    let known = || {
        attribute.split_ascii_whitespace().filter_map(|e| {
            let (_, s) = strength(e.split_once('-')?.0)?;
            Some((e, s))
        })
    };
    let Some(best) = known().map(|(_, s)| s).max() else {
        return true;
    };
    known().any(|(e, s)| s == best && matches_one(e, data))
}

pub(crate) fn name_of(key: &str) -> String {
    digest::digest(&digest::SHA256, key.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
