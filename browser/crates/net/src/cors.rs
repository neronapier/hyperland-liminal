//! What a page can ask of another site, and what it can read of the answer.
use crate::{Destination, Head, Headers, Origin, Tainting, mime};

pub fn is_simple_method(m: &str) -> bool {
    matches!(m, "GET" | "HEAD" | "POST")
}

/// Those that no page can write: they would let it pass for the browser, or break the message.
pub fn is_forbidden_header(name: &str, value: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "accept-charset"
            | "accept-encoding"
            | "access-control-request-headers"
            | "access-control-request-method"
            | "connection"
            | "content-length"
            | "cookie"
            | "cookie2"
            | "date"
            | "dnt"
            | "expect"
            | "host"
            | "keep-alive"
            | "origin"
            | "referer"
            | "set-cookie"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "user-agent"
            | "via"
    ) || n.starts_with("proxy-")
        || n.starts_with("sec-")
        || (matches!(
            n.as_str(),
            "x-http-method" | "x-http-method-override" | "x-method-override"
        ) && value.split(',').any(|m| is_forbidden_method(m.trim())))
}

pub fn is_forbidden_method(m: &str) -> bool {
    ["CONNECT", "TRACE", "TRACK"]
        .iter()
        .any(|f| m.eq_ignore_ascii_case(f))
}

fn is_safelisted(name: &str, value: &str) -> bool {
    let unsafe_byte = |b: u8| (b < 0x20 && b != 9) || b"\"():<>?@[\\]{}\x7f".contains(&b);
    if value.len() > 128 {
        return false;
    }
    match name.to_ascii_lowercase().as_str() {
        "accept" => !value.bytes().any(unsafe_byte),
        "accept-language" | "content-language" => value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" *,-.;=".contains(&b)),
        "content-type" => {
            !value.bytes().any(unsafe_byte)
                && mime::Mime::parse(value).is_some_and(|m| {
                    matches!(
                        m.essence.as_str(),
                        "application/x-www-form-urlencoded" | "multipart/form-data" | "text/plain"
                    )
                })
        }
        _ => false,
    }
}

/// In lower case, sorted and without repeating, as they go in `Access-Control-Request-Headers`.
pub fn unsafe_names(headers: &Headers) -> Vec<String> {
    let mut out: Vec<String> = headers
        .0
        .iter()
        .filter(|(n, v)| !is_safelisted(n, v))
        .map(|(n, _)| n.to_ascii_lowercase())
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn check(headers: &Headers, origin: &str, credentials: bool) -> bool {
    match headers.joined("access-control-allow-origin").as_deref() {
        Some("*") => !credentials,
        Some(o) => {
            o == origin
                && (!credentials
                    || headers
                        .joined("access-control-allow-credentials")
                        .as_deref()
                        == Some("true"))
        }
        None => false,
    }
}

/// Whether the answer to the previous question allows the real request.
pub fn preflight_allows(
    headers: &Headers,
    method: &str,
    names: &[String],
    credentials: bool,
) -> bool {
    let list = |n: &str| -> Vec<String> {
        headers
            .all(n)
            .flat_map(|v| v.split(','))
            .map(|v| v.trim().to_string())
            .collect()
    };
    let methods = list("access-control-allow-methods");
    let allowed = list("access-control-allow-headers");
    let star = |l: &[String]| !credentials && l.iter().any(|v| v == "*");
    (is_simple_method(method) || methods.iter().any(|m| m == method) || star(&methods))
        && names.iter().all(|n| {
            allowed.iter().any(|a| a.eq_ignore_ascii_case(n))
                || (star(&allowed) && n != "authorization")
        })
}

/// Takes away what the page must not see. It is done here, before the answer reaches its process.
pub fn filter(head: &mut Head, credentials: bool) {
    head.headers.remove("set-cookie");
    head.headers.remove("set-cookie2");
    match head.tainting {
        Tainting::Basic => {}
        Tainting::Cors => {
            let exposed: Vec<String> = head
                .headers
                .all("access-control-expose-headers")
                .flat_map(|v| v.split(','))
                .map(|v| v.trim().to_ascii_lowercase())
                .collect();
            let all = !credentials && exposed.iter().any(|e| e == "*");
            head.headers.0.retain(|(n, _)| {
                let n = n.to_ascii_lowercase();
                all || exposed.contains(&n)
                    || matches!(
                        n.as_str(),
                        "cache-control"
                            | "content-language"
                            | "content-length"
                            | "content-type"
                            | "expires"
                            | "last-modified"
                            | "pragma"
                    )
            });
        }
        // Whoever draws needs to know what it is; script is told nothing.
        Tainting::Opaque | Tainting::OpaqueRedirect => head
            .headers
            .0
            .retain(|(n, _)| n.eq_ignore_ascii_case("content-type")),
    }
}

/// Data of another site that asks for no permission and that neither an image nor a script can use: it does not
/// even reach the process of the page, that could have been taken over.
pub fn must_hide(head: &Head, destination: Destination, body: &[u8]) -> bool {
    if head.tainting != Tainting::Opaque {
        return false;
    }
    let m = mime::of(&head.headers, body);
    match destination {
        Destination::Style => m.essence != "text/css",
        Destination::Script
        | Destination::AddedScript
        | Destination::Image
        | Destination::Media
        | Destination::Font => {
            m.is_html()
                || m.is_json()
                || (m.is_xml() && m.essence != "image/svg+xml")
                || m.essence == "application/pdf"
        }
        _ => true,
    }
}

pub fn origin_text(o: &Origin) -> String {
    o.to_string()
}

/// `X-Frame-Options`, for those that do not use `frame-ancestors`.
pub fn frame_options_allow(headers: &Headers, own: &Origin, parents: &[Origin]) -> bool {
    let values: Vec<String> = headers
        .all("x-frame-options")
        .flat_map(|v| v.split(','))
        .map(|v| v.trim().to_ascii_lowercase())
        .collect();
    if values.iter().any(|v| v == "deny") {
        return false;
    }
    !values.iter().any(|v| v == "sameorigin") || parents.iter().all(|p| p == own)
}
