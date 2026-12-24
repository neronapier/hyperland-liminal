//! What counts as one site: the list of public suffixes says that `a.github.io` and `b.github.io` are two.
use crate::{Url, url::Host};

/// The part of a name that belongs to someone. `None` for a public suffix, a number or a name without dots.
pub fn registrable_domain(name: &str) -> Option<&str> {
    psl::domain_str(name).filter(|d| !is_public_suffix(d))
}

pub fn is_public_suffix(name: &str) -> bool {
    psl::suffix_str(name).is_some_and(|s| s == name)
}

/// Whether its ending exists. `archivo.txt` looks like a name, but nobody can have it.
pub fn has_known_suffix(name: &str) -> bool {
    psl::suffix(name.as_bytes()).is_some_and(|s| s.is_known()) && registrable_domain(name).is_some()
}

/// Scheme and domain with owner: the unit that gets its own process, cookies and storage.
pub fn of(url: &Url) -> String {
    match url.host() {
        Some(Host::Domain(d)) => {
            format!("{}://{}", url.scheme(), registrable_domain(d).unwrap_or(d))
        }
        Some(h) => format!("{}://{h}", url.scheme()),
        None => format!("{}:", url.scheme()),
    }
}

pub fn is_same_site(a: &Url, b: &Url) -> bool {
    of(a) == of(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owners() {
        let same = |a: &str, b: &str| is_same_site(&a.parse().unwrap(), &b.parse().unwrap());
        assert!(same("https://a.example.com/x", "https://example.com"));
        assert!(!same("https://a.github.io", "https://b.github.io"));
        assert!(!same("https://a.co.uk", "https://b.co.uk"));
        assert!(!same("http://example.com", "https://example.com"));
        assert!(!same("http://127.0.0.1", "http://127.0.0.2"));
        assert!(is_public_suffix("com.pe") && !is_public_suffix("example.com.pe"));
    }
}
