//! What is written in the bar: an address or something to search for.
use lb_net::{Url, site, url::encode_component};

#[derive(Clone, PartialEq, Debug)]
pub enum Wanted {
    /// `guessed`: `https` was put by us, so if nobody answers there `http` can be tried.
    Address {
        url: Url,
        guessed: bool,
    },
    Search(Url),
}

impl Wanted {
    pub fn url(&self) -> &Url {
        match self {
            Self::Address { url, .. } | Self::Search(url) => url,
        }
    }
}

/// The one without scripts: it works from the first day, and nothing about the person is added.
pub fn search(text: &str) -> Option<Url> {
    format!(
        "https://html.duckduckgo.com/html/?q={}",
        encode_component(text)
    )
    .parse()
    .ok()
}

pub fn read(text: &str) -> Option<Wanted> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let exact = |url| {
        Some(Wanted::Address {
            url,
            guessed: false,
        })
    };
    if text.starts_with('/')
        && let Some(u) = Url::from_file_path(std::path::Path::new(text))
    {
        return exact(u);
    }
    if let Ok(u) = text.parse::<Url>() {
        // `localhost:8080` and `ejemplo.com:80` also look like a scheme.
        let known = matches!(
            u.scheme(),
            "http" | "https" | "file" | "liminal" | "about" | "data"
        );
        if known && (!u.is_special() || text.contains("//")) {
            return exact(u);
        }
    }
    if !text.contains(char::is_whitespace) {
        let host = text.split(['/', '?', '#']).next().unwrap_or_default();
        let (name, port) = match host.rsplit_once(':') {
            Some((n, p)) if p.parse::<u16>().is_ok() => (n, true),
            _ => (host, false),
        };
        let local = name.eq_ignore_ascii_case("localhost") || name.ends_with(".localhost");
        let scheme = if local || name.parse::<std::net::Ipv4Addr>().is_ok() || name.starts_with('[')
        {
            "http"
        } else {
            "https"
        };
        if let Ok(u) = format!("{scheme}://{text}").parse::<Url>() {
            let real = u.hostname();
            // `3.14` or `archivo.txt` are not addresses: the ending has to exist.
            let known = !name.contains('@') && site::has_known_suffix(&real);
            if scheme == "http" || known || port {
                return Some(Wanted::Address {
                    url: u,
                    guessed: scheme == "https",
                });
            }
        }
    }
    search(text).map(Wanted::Search)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_searches() {
        for (text, url) in [
            ("example.com", "https://example.com/"),
            (
                "  es.wikipedia.org/wiki/Ñandú ",
                "https://es.wikipedia.org/wiki/%C3%91and%C3%BA",
            ),
            ("http://example.com", "http://example.com/"),
            ("localhost:8080/a", "http://localhost:8080/a"),
            ("192.168.1.1", "http://192.168.1.1/"),
            ("equipo:9000", "https://equipo:9000/"),
            ("/tmp/a.html", "file:///tmp/a.html"),
            ("españa.es", "https://xn--espaa-rta.es/"),
            ("liminal:historial", "liminal:historial"),
        ] {
            match read(text) {
                Some(Wanted::Address { url: u, .. }) => assert_eq!(u.to_string(), url, "{text}"),
                w => panic!("{text}: {w:?}"),
            }
        }
        for text in [
            "hola",
            "qué es rust",
            "3.14",
            "archivo.txt",
            "¿qué hora es?",
            "a@b.com",
            "javascript:alert(1)",
            "nota: comprar pan",
        ] {
            assert!(
                matches!(read(text), Some(Wanted::Search(_))),
                "{text}: {:?}",
                read(text)
            );
        }
        assert_eq!(read("  "), None);
        assert!(
            read("a&b c")
                .unwrap()
                .url()
                .to_string()
                .ends_with("?q=a%26b%20c")
        );
    }
}
