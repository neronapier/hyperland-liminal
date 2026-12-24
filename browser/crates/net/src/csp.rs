//! `Content-Security-Policy`: which addresses and which scripts written in the page itself are allowed.
use crate::{Destination, Url, url::default_port};

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Policies(pub Vec<Policy>);

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Policy {
    directives: Vec<(String, Vec<String>)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Inline {
    Script,
    Style,
    /// `onclick="…"` and `javascript:`.
    ScriptAttribute,
    StyleAttribute,
}

impl Policies {
    /// Adds what a header, or a `<meta>`, says. Several separated by commas are several policies, and all count.
    pub fn add(&mut self, header: &str, from_meta: bool) {
        for text in header.split(',') {
            let mut p = Policy::default();
            for d in text.split(';') {
                let mut words = d.split_ascii_whitespace();
                let Some(name) = words.next().map(str::to_ascii_lowercase) else {
                    continue;
                };
                let ignored = from_meta
                    && matches!(name.as_str(), "report-uri" | "frame-ancestors" | "sandbox");
                if !ignored && !p.directives.iter().any(|(n, _)| *n == name) {
                    p.directives.push((name, words.map(Into::into).collect()));
                }
            }
            if !p.directives.is_empty() && self.0.len() < 64 {
                self.0.push(p);
            }
        }
    }

    pub fn allows(
        &self,
        directive: &str,
        url: &Url,
        own: &Url,
        nonce: &str,
        redirected: bool,
    ) -> bool {
        self.0
            .iter()
            .all(|p| p.allows(directive, url, own, nonce, redirected))
    }

    pub fn allows_request(
        &self,
        destination: Destination,
        url: &Url,
        own: &Url,
        nonce: &str,
        redirected: bool,
    ) -> bool {
        let directive = match destination {
            Destination::Document => return true,
            Destination::Empty => "connect-src",
            Destination::Frame => "frame-src",
            Destination::Style => "style-src-elem",
            Destination::Script | Destination::AddedScript => "script-src-elem",
            Destination::Worker => "worker-src",
            Destination::Image => "img-src",
            Destination::Font => "font-src",
            Destination::Media => "media-src",
        };
        let added = destination == Destination::AddedScript;
        self.0.iter().all(|p| {
            p.allows(directive, url, own, nonce, redirected)
                || (added
                    && p.sources(directive)
                        .is_some_and(|s| has(s, "'strict-dynamic'")))
        })
    }

    /// `code` is what is written in the page, for the ones that name its hash.
    pub fn allows_inline(&self, kind: Inline, nonce: &str, code: &str) -> bool {
        let name = match kind {
            Inline::Script => "script-src-elem",
            Inline::Style => "style-src-elem",
            Inline::ScriptAttribute => "script-src-attr",
            Inline::StyleAttribute => "style-src-attr",
        };
        let attribute = matches!(kind, Inline::ScriptAttribute | Inline::StyleAttribute);
        self.0.iter().all(|p| {
            let Some(sources) = p.sources(name) else {
                return true;
            };
            let named = |s: &&String| {
                let s = s.to_ascii_lowercase();
                s.starts_with("'nonce-") || is_hash(&s) || s == "'strict-dynamic'"
            };
            let unsafe_inline =
                has(sources, "'unsafe-inline'") && !sources.iter().any(|s| named(&s));
            unsafe_inline
                || (!attribute && matches_nonce(sources, nonce))
                || ((!attribute || has(sources, "'unsafe-hashes'")) && matches_hash(sources, code))
        })
    }

    pub fn allows_eval(&self) -> bool {
        self.0.iter().all(|p| {
            p.sources("script-src")
                .is_none_or(|s| has(s, "'unsafe-eval'"))
        })
    }

    /// Whether a document can still do what `word` says, such as `allow-scripts`. Without `sandbox`, everything.
    pub fn sandbox_allows(&self, word: &str) -> bool {
        self.0
            .iter()
            .all(|p| p.get("sandbox").is_none_or(|s| has(s, word)))
    }

    pub fn upgrades_insecure(&self) -> bool {
        self.0
            .iter()
            .any(|p| p.get("upgrade-insecure-requests").is_some())
    }

    /// Whether `parents`, from the closest to the tab, can show this document inside.
    pub fn allows_framing(&self, own: &Url, parents: &[Url]) -> bool {
        self.0.iter().all(|p| {
            p.get("frame-ancestors")
                .is_none_or(|s| parents.iter().all(|u| source_list(s, u, own, false)))
        })
    }
}

fn has(sources: &[String], word: &str) -> bool {
    sources.iter().any(|s| s.eq_ignore_ascii_case(word))
}

fn matches_nonce(sources: &[String], nonce: &str) -> bool {
    !nonce.is_empty()
        && sources.iter().any(|s| {
            s.get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case("'nonce-"))
                && s[7..].strip_suffix('\'') == Some(nonce)
        })
}

fn is_hash(lower: &str) -> bool {
    ["'sha256-", "'sha384-", "'sha512-"]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn matches_hash(sources: &[String], code: &str) -> bool {
    sources
        .iter()
        .filter(|s| is_hash(&s.to_ascii_lowercase()))
        .any(|s| crate::integrity::matches_one(s.trim_matches('\''), code.as_bytes()))
}

impl Policy {
    fn get(&self, name: &str) -> Option<&[String]> {
        self.directives
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_slice())
    }

    /// The directive that rules, with those that stand in for it when it is missing.
    fn sources(&self, name: &str) -> Option<&[String]> {
        let fallback: &[&str] = match name {
            "script-src-elem" | "script-src-attr" => &["script-src", "default-src"],
            "style-src-elem" | "style-src-attr" => &["style-src", "default-src"],
            "frame-src" => &["child-src", "default-src"],
            "worker-src" => &["child-src", "script-src", "default-src"],
            "form-action" | "base-uri" | "frame-ancestors" => &[],
            _ => &["default-src"],
        };
        std::iter::once(&name)
            .chain(fallback)
            .find_map(|n| self.get(n))
    }

    fn allows(&self, name: &str, url: &Url, own: &Url, nonce: &str, redirected: bool) -> bool {
        let Some(sources) = self.sources(name) else {
            return true;
        };
        let elements = matches!(name, "script-src-elem" | "style-src-elem");
        if elements && matches_nonce(sources, nonce) {
            return true;
        }
        if name == "script-src-elem" && has(sources, "'strict-dynamic'") {
            return false;
        }
        source_list(sources, url, own, redirected)
    }
}

fn source_list(sources: &[String], url: &Url, own: &Url, redirected: bool) -> bool {
    sources.iter().any(|s| {
        if s.eq_ignore_ascii_case("'self'") {
            // A `ws:` of its own place is its own.
            let mut url = url.clone();
            match url.scheme() {
                "ws" => url.set_protocol("http"),
                "wss" => url.set_protocol("https"),
                _ => {}
            }
            return url.origin() == own.origin()
                || (url.host() == own.host()
                    && own.scheme() == "http"
                    && url.scheme() == "https"
                    && own.port().is_none()
                    && url.port().is_none());
        }
        !s.starts_with('\'') && matches_source(s, url, own, redirected)
    })
}

fn scheme_matches(wanted: &str, url: &str) -> bool {
    wanted.eq_ignore_ascii_case(url)
        || matches!(
            (wanted.to_ascii_lowercase().as_str(), url),
            ("http", "https" | "ws" | "wss") | ("https" | "ws", "wss") | ("wss", "https")
        )
}

fn matches_source(source: &str, url: &Url, own: &Url, redirected: bool) -> bool {
    if source == "*" {
        return matches!(url.scheme(), "http" | "https" | "ws" | "wss")
            || url.scheme() == own.scheme();
    }
    if let Some(scheme) = source.strip_suffix(':') {
        return scheme_matches(scheme, url.scheme());
    }
    let rest = match source.split_once("://") {
        Some((scheme, rest)) => {
            if !scheme_matches(scheme, url.scheme()) {
                return false;
            }
            rest
        }
        None => {
            if !scheme_matches(own.scheme(), url.scheme()) {
                return false;
            }
            source
        }
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    let (host, name) = (host.to_ascii_lowercase(), url.hostname());
    let host_ok = match host.strip_prefix('*') {
        Some("") => true,
        Some(suffix) => name.ends_with(suffix),
        None => name == host,
    };
    let actual = url.port_or_default();
    let port_ok = match port {
        Some("*") => true,
        Some(p) => p.parse().ok() == actual || (p == "80" && actual == Some(443)),
        None => actual == default_port(url.scheme()),
    };
    let path_ok = path.is_empty() || path == "/" || redirected || {
        let wanted = crate::url::percent_decode(path.as_bytes());
        let has = crate::url::percent_decode(url.path().as_bytes());
        if wanted.ends_with(b"/") {
            has.starts_with(&wanted)
        } else {
            has == wanted
        }
    };
    host_ok && port_ok && path_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(s: &str) -> Policies {
        let mut p = Policies::default();
        p.add(s, false);
        p
    }
    fn ok(p: &str, d: Destination, url: &str) -> bool {
        let own = "https://example.com/a".parse().unwrap();
        policy(p).allows_request(d, &url.parse().unwrap(), &own, "", false)
    }

    #[test]
    fn addresses() {
        use Destination::*;
        let p = "default-src 'self'; img-src https://*.example.org data:; script-src cdn.example.net/js/";
        assert!(ok(p, Style, "https://example.com/x.css"));
        assert!(!ok(p, Style, "https://example.net/x.css"));
        assert!(ok(p, Image, "https://a.example.org/x.png") && ok(p, Image, "data:,x"));
        assert!(!ok(p, Image, "https://example.org/x.png"));
        assert!(!ok(p, Image, "http://a.example.org/x.png"));
        assert!(ok(p, Script, "https://cdn.example.net/js/a.js"));
        assert!(!ok(p, Script, "https://cdn.example.net/otro/a.js"));
        assert!(!ok("default-src 'none'", Empty, "https://example.com/"));
        assert!(ok("", Script, "https://example.net/"));
        assert!(!ok(
            "img-src *, img-src 'self'",
            Image,
            "https://example.net/"
        ));
    }

    #[test]
    fn scripts_that_bring_others() {
        use Destination::*;
        let p = "script-src 'nonce-abc' 'strict-dynamic' https: 'unsafe-inline'";
        let u = "https://cdn.example.net/a.js";
        assert!(ok(p, AddedScript, u) && !ok(p, Script, u));
        assert!(!ok("script-src 'nonce-abc'", AddedScript, u));
        let both = "script-src 'nonce-abc' 'strict-dynamic', script-src 'self'";
        assert!(!ok(both, AddedScript, u));
    }

    #[test]
    fn written_in_the_page() {
        let i = |p: &str, k, nonce: &str| policy(p).allows_inline(k, nonce, "alert(1)");
        assert!(!i("script-src 'self'", Inline::Script, ""));
        assert!(i("script-src 'unsafe-inline'", Inline::ScriptAttribute, ""));
        assert!(!i(
            "script-src 'unsafe-inline' 'nonce-abc'",
            Inline::Script,
            ""
        ));
        assert!(i("script-src 'nonce-abc'", Inline::Script, "abc"));
        assert!(!i("script-src 'nonce-abc'", Inline::ScriptAttribute, "abc"));
        let hash = "script-src 'sha256-bhHHL3z2vDgxUt0W3dWQOrprscmda2Y5pLsLg4GF+pI='";
        assert!(i(hash, Inline::Script, ""));
        assert!(!policy(hash).allows_inline(Inline::Script, "", "alert(2)"));
    }
}
