//! Cookies, as in RFC 6265bis. Those of a third party are neither kept nor sent.
use crate::{Url, date, site, url::Host};

const MAX_TOTAL: usize = 5000;
const MAX_PER_SITE: usize = 180;
const MAX_AGE: i64 = 400 * 86_400;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SameSite {
    Strict,
    Lax,
    None,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: SameSite,
    /// `None`: until the browser closes.
    pub expires: Option<i64>,
    created: u64,
}

/// Who asks for a cookie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Context {
    /// `false` for `document.cookie`, that cannot see those with `HttpOnly`.
    pub http: bool,
    pub same_site: bool,
    /// Following a link from another site: `Lax` goes and `Strict` does not.
    pub safe_navigation: bool,
}

#[derive(Default, Debug)]
pub struct Jar {
    cookies: Vec<Cookie>,
    counter: u64,
    pub dirty: bool,
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|h| h.ends_with('.') && !is_ip(host))
}

fn is_ip(host: &str) -> bool {
    host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok()
}

fn path_matches(path: &str, cookie: &str) -> bool {
    path.strip_prefix(cookie)
        .is_some_and(|r| r.is_empty() || cookie.ends_with('/') || r.starts_with('/'))
}

fn default_path(url: &Url) -> String {
    let p = url.path();
    match p.rfind('/') {
        None | Some(0) => "/".into(),
        Some(i) => p[..i].into(),
    }
}

impl Jar {
    /// What `Set-Cookie`, or a page with `document.cookie`, asks to keep. `false` if it does not follow the rules.
    pub fn set(&mut self, url: &Url, header: &str, cx: Context) -> bool {
        self.set_at(url, header, cx, date::now()).is_some()
    }

    fn set_at(&mut self, url: &Url, header: &str, cx: Context, now: i64) -> Option<()> {
        if header.bytes().any(|b| matches!(b, 0..=8 | 10..=31 | 127)) {
            return None;
        }
        let mut parts = header.split(';');
        let first = parts.next()?;
        let (name, value) = first.split_once('=').unwrap_or(("", first));
        let (name, value) = (name.trim(), value.trim());
        if (name.is_empty() && value.is_empty()) || name.len() + value.len() > 4096 {
            return None;
        }
        let host = url.hostname();
        let secure_origin = url.origin().is_trustworthy();
        let mut c = Cookie {
            name: name.into(),
            value: value.into(),
            domain: host.clone(),
            host_only: true,
            path: default_path(url),
            secure: false,
            http_only: false,
            same_site: SameSite::Lax,
            expires: None,
            created: 0,
        };
        let (mut max_age, mut domain) = (None, String::new());
        for p in parts {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if v.len() > 1024 {
                continue;
            }
            match k.as_str() {
                "expires" => c.expires = date::parse(v).or(c.expires),
                "max-age" => {
                    let digits = v.strip_prefix('-').unwrap_or(v);
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                        max_age = Some(if v.starts_with('-') {
                            -1
                        } else {
                            v.parse().unwrap_or(MAX_AGE)
                        });
                    }
                }
                "domain" => domain = v.strip_prefix('.').unwrap_or(v).to_ascii_lowercase(),
                "path" => {
                    c.path = if v.starts_with('/') {
                        v.into()
                    } else {
                        default_path(url)
                    }
                }
                "secure" => c.secure = true,
                "httponly" => c.http_only = true,
                "samesite" => {
                    c.same_site = match v.to_ascii_lowercase().as_str() {
                        "strict" => SameSite::Strict,
                        "none" => SameSite::None,
                        _ => SameSite::Lax,
                    }
                }
                _ => {}
            }
        }
        if let Some(a) = max_age {
            c.expires = Some(if a <= 0 {
                i64::MIN
            } else {
                now + a.min(MAX_AGE)
            });
        }
        c.expires = c.expires.map(|e| e.min(now + MAX_AGE));
        if !domain.is_empty() {
            // `Domain=com.pe` would be for everybody. That of a suffix that is itself a page is only for it.
            if site::is_public_suffix(&domain) {
                if domain != host {
                    return None;
                }
            } else {
                if !domain_matches(&host, &domain) {
                    return None;
                }
                c.host_only = false;
                c.domain = domain.clone();
            }
        }
        let prefixed = |p: &str| {
            let n = if c.name.is_empty() { &c.value } else { &c.name };
            n.get(..p.len()).is_some_and(|x| x.eq_ignore_ascii_case(p))
        };
        if (c.secure && !secure_origin)
            || (c.http_only && !cx.http)
            || (c.same_site == SameSite::None && !c.secure)
            || (c.same_site != SameSite::None && !cx.same_site && !cx.safe_navigation)
            || (prefixed("__Secure-") && !c.secure)
            || (prefixed("__Host-")
                && !(c.secure && c.host_only && domain.is_empty() && c.path == "/"))
        {
            return None;
        }
        // A page without TLS cannot step on what one with TLS left.
        if !secure_origin
            && self.cookies.iter().any(|o| {
                o.secure
                    && o.name == c.name
                    && (domain_matches(&o.domain, &c.domain)
                        || domain_matches(&c.domain, &o.domain))
                    && path_matches(&c.path, &o.path)
            })
        {
            return None;
        }
        self.counter += 1;
        c.created = self.counter;
        let same = |o: &Cookie| {
            o.name == c.name
                && o.domain == c.domain
                && o.path == c.path
                && o.host_only == c.host_only
        };
        if let Some(i) = self.cookies.iter().position(same) {
            if self.cookies[i].http_only && !cx.http {
                return None;
            }
            c.created = self.cookies.remove(i).created;
        }
        self.dirty = true;
        if c.expires.is_none_or(|e| e > now) {
            self.make_room(&c.domain, now);
            self.cookies.push(c);
        }
        Some(())
    }

    fn make_room(&mut self, domain: &str, now: i64) {
        self.cookies.retain(|c| c.expires.is_none_or(|e| e > now));
        let owner = |d: &str| site::registrable_domain(d).unwrap_or(d).to_string();
        let own = owner(domain);
        let count = self
            .cookies
            .iter()
            .filter(|c| owner(&c.domain) == own)
            .count();
        if count >= MAX_PER_SITE
            && let Some(i) = self.cookies.iter().position(|c| owner(&c.domain) == own)
        {
            self.cookies.remove(i);
        }
        if self.cookies.len() >= MAX_TOTAL {
            self.cookies.remove(0);
        }
    }

    /// The `Cookie` header, or `document.cookie`.
    pub fn get(&self, url: &Url, cx: Context) -> String {
        self.get_at(url, cx, date::now())
    }

    fn get_at(&self, url: &Url, cx: Context, now: i64) -> String {
        let (host, path) = (url.hostname(), url.path());
        let secure = url.origin().is_trustworthy();
        let mut found: Vec<&Cookie> = self
            .cookies
            .iter()
            .filter(|c| {
                (if c.host_only {
                    host == c.domain
                } else {
                    domain_matches(&host, &c.domain)
                }) && path_matches(&path, &c.path)
                    && (!c.secure || secure)
                    && (!c.http_only || cx.http)
                    && c.expires.is_none_or(|e| e > now)
                    && (cx.same_site
                        || c.same_site == SameSite::None
                        || (c.same_site == SameSite::Lax && cx.safe_navigation))
            })
            .collect();
        found.sort_by_key(|c| (std::cmp::Reverse(c.path.len()), c.created));
        found
            .iter()
            .map(|c| {
                if c.name.is_empty() {
                    c.value.clone()
                } else {
                    format!("{}={}", c.name, c.value)
                }
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    pub fn iter(&self) -> impl Iterator<Item = &Cookie> {
        self.cookies.iter()
    }

    /// Those of a site, or all of them.
    pub fn clear(&mut self, site_domain: Option<&str>) {
        self.cookies.retain(|c| {
            site_domain
                .is_some_and(|d| site::registrable_domain(&c.domain).unwrap_or(&c.domain) != d)
        });
        self.dirty = true;
    }

    /// Only those that have to survive.
    pub fn save(&self) -> String {
        let mut out = String::new();
        for c in &self.cookies {
            let Some(e) = c.expires else { continue };
            let flags: String = [
                (c.host_only, 'h'),
                (c.secure, 's'),
                (c.http_only, 'o'),
                (c.same_site == SameSite::Strict, 'S'),
                (c.same_site == SameSite::None, 'N'),
            ]
            .iter()
            .filter(|f| f.0)
            .map(|f| f.1)
            .collect();
            // A name or a value can carry tabulators, but not line breaks.
            let clean = |s: &str| s.replace('%', "%25").replace('\t', "%09");
            out.push_str(&format!(
                "{e}\t-{flags}\t{}\t{}\t{}\t{}\n",
                c.domain,
                clean(&c.path),
                clean(&c.name),
                clean(&c.value)
            ));
        }
        out
    }

    pub fn load(text: &str) -> Self {
        let mut jar = Self::default();
        let clean = |s: &str| s.replace("%09", "\t").replace("%25", "%");
        for l in text.lines().take(MAX_TOTAL) {
            let p: Vec<&str> = l.split('\t').collect();
            let [e, flags, domain, path, name, value] = p[..] else {
                continue;
            };
            let Ok(e) = e.parse() else { continue };
            jar.counter += 1;
            jar.cookies.push(Cookie {
                name: clean(name),
                value: clean(value),
                domain: domain.into(),
                host_only: flags.contains('h'),
                path: clean(path),
                secure: flags.contains('s'),
                http_only: flags.contains('o'),
                same_site: if flags.contains('S') {
                    SameSite::Strict
                } else if flags.contains('N') {
                    SameSite::None
                } else {
                    SameSite::Lax
                },
                expires: Some(e),
                created: jar.counter,
            });
        }
        jar
    }
}

/// Whether cookies can go with a request to `url` from a tab that shows `top`.
pub fn is_first_party(url: &Url, top: &Url) -> bool {
    matches!(
        url.host(),
        Some(Host::Domain(_) | Host::Ipv4(_) | Host::Ipv6(_))
    ) && url.hostname() == top.hostname()
        || match (url.host(), top.host()) {
            (Some(Host::Domain(a)), Some(Host::Domain(b))) => {
                site::registrable_domain(a).is_some()
                    && site::registrable_domain(a) == site::registrable_domain(b)
            }
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAME: Context = Context {
        http: true,
        same_site: true,
        safe_navigation: false,
    };
    fn u(s: &str) -> Url {
        s.parse().unwrap()
    }

    #[test]
    fn where_each_one_goes() {
        let mut j = Jar::default();
        let a = u("https://tienda.example.com/cesta/ver");
        assert!(j.set(&a, "a=1", SAME));
        assert!(j.set(&a, "b=2; Domain=.example.com; Path=/", SAME));
        assert!(!j.set(&a, "c=3; Domain=otro.com", SAME));
        assert!(!j.set(&u("https://x.com.pe/"), "c=3; Domain=com.pe", SAME));
        assert_eq!(j.get(&a, SAME), "a=1; b=2");
        assert_eq!(j.get(&u("https://tienda.example.com/cestas"), SAME), "b=2");
        assert_eq!(j.get(&u("https://example.com/"), SAME), "b=2");
        assert_eq!(j.get(&u("https://malexample.com/"), SAME), "");
        j.set(&a, "a=; Max-Age=0", SAME);
        assert_eq!(j.get(&a, SAME), "b=2");
    }

    #[test]
    fn protections() {
        let mut j = Jar::default();
        let (s, h) = (u("https://example.com/"), u("http://example.com/"));
        assert!(!j.set(&h, "a=1; Secure", SAME));
        assert!(j.set(&s, "a=1; Secure; HttpOnly", SAME));
        assert_eq!(j.get(&h, SAME), "");
        assert!(!j.set(&h, "a=robada", SAME));
        let script = Context {
            http: false,
            ..SAME
        };
        assert_eq!(j.get(&s, script), "");
        assert!(!j.set(&s, "a=robada", script));
        assert!(!j.set(&s, "n=1; SameSite=None", SAME));
        assert!(!j.set(&s, "__Secure-n=1", SAME));
        assert!(!j.set(&s, "__Host-n=1; Secure; Path=/x", SAME));
        assert!(!j.set(&s, "__Host-n=1; Secure; Path=/; Domain=example.com", SAME));
        assert!(j.set(&s, "__Host-n=1; Secure; Path=/", SAME));
        assert!(!j.set(&s, "x=1\r\nSet-Cookie: y=1", SAME));
    }

    #[test]
    fn from_another_site() {
        let mut j = Jar::default();
        let s = u("https://example.com/");
        j.set(&s, "strict=1; SameSite=Strict", SAME);
        j.set(&s, "lax=1", SAME);
        j.set(&s, "none=1; SameSite=None; Secure", SAME);
        let cx = |safe_navigation| Context {
            http: true,
            same_site: false,
            safe_navigation,
        };
        assert_eq!(j.get(&s, cx(true)), "lax=1; none=1");
        assert_eq!(j.get(&s, cx(false)), "none=1");
    }

    #[test]
    fn to_disk_and_back() {
        let mut j = Jar::default();
        let s = u("https://example.com/");
        j.set(&s, "sesion=1", SAME);
        j.set(
            &s,
            "a=con%09 cosas; Max-Age=1000; Secure; HttpOnly; SameSite=Strict",
            SAME,
        );
        let mut back = Jar::load(&j.save());
        assert_eq!(back.cookies.len(), 1);
        back.cookies[0].created = j.cookies[1].created;
        assert_eq!(back.cookies[0], j.cookies[1]);
        assert_eq!(Jar::load("basura\n1\t2\n").cookies.len(), 0);
    }
}
