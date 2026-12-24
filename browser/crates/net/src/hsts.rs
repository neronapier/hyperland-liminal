//! Sites that asked to be visited only over TLS (RFC 6797).
use crate::{Url, date, url::Host};
use ring::digest::{SHA256, digest};
use std::collections::HashMap;

#[derive(Default, Debug)]
pub struct Hsts {
    hosts: HashMap<String, (i64, bool)>,
    pub dirty: bool,
    pub known: Preload,
}

/// Those that everybody knows from the beginning, so that not even the first visit goes without TLS. It is the list of
/// Firefox, that comes from that of Chromium without those that do not answer any more.
///
/// Of each name, 47 bits of its hash and one that says whether it counts for those under it. That two are the same by
/// chance happens once in a thousand million names, and then it only is that a site is asked for over TLS.
#[derive(Default, Debug)]
pub struct Preload {
    until: i64,
    names: Vec<[u8; 6]>,
}

const LIST: &[u8; 8] = b"LBSTS001";

fn short(name: &str) -> [u8; 6] {
    let h = digest(&SHA256, name.as_bytes());
    let mut out = [0; 6];
    out.copy_from_slice(&h.as_ref()[..6]);
    out[5] &= !1;
    out
}

impl Preload {
    /// From the file of Firefox, `nsSTSPreloadList.inc`.
    pub fn pack(text: &str) -> Option<Vec<u8>> {
        let until = text.split_once("gPreloadListExpirationTime = INT64_C(")?.1;
        let until: i64 = until.split_once(')')?.0.parse().ok()?;
        let mut names = vec![];
        for l in text.split("%%").nth(1)?.lines().filter(|l| !l.is_empty()) {
            let (name, sub) = l.split_once(", ")?;
            let mut n = short(name);
            n[5] |= u8::from(sub == "1");
            names.push(n);
        }
        names.sort_unstable();
        names.dedup();
        let mut out = LIST.to_vec();
        out.extend((until / 1_000_000).to_le_bytes());
        out.extend(names.concat());
        // With fewer than there have always been, it is not that list.
        (names.len() > 1000).then_some(out)
    }

    pub fn read(data: &[u8]) -> Option<Self> {
        let (until, names) = data.strip_prefix(LIST)?.split_first_chunk()?;
        let (names, rest) = names.as_chunks::<6>();
        (rest.is_empty() && names.is_sorted()).then(|| Self {
            until: i64::from_le_bytes(*until),
            names: names.to_vec(),
        })
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
    /// From then on it does not count: a site that has given up TLS could not be seen.
    pub fn until(&self) -> i64 {
        self.until
    }

    /// Whether it is there, and if it counts for those under it.
    fn get(&self, name: &str) -> Option<bool> {
        let n = short(name);
        let at = self.names.partition_point(|x| *x < n);
        let found = self.names.get(at)?;
        (found[..5] == n[..5] && found[5] & !1 == n[5]).then_some(found[5] & 1 == 1)
    }
}

impl Hsts {
    /// Only what comes over TLS counts, and never for a number.
    pub fn note(&mut self, url: &Url, header: &str) {
        let Some(Host::Domain(host)) = url.host() else {
            return;
        };
        let (mut age, mut sub) = (None, false);
        for d in header.split(';') {
            let (k, v) = d.split_once('=').unwrap_or((d, ""));
            match k.trim().to_ascii_lowercase().as_str() {
                "max-age" => age = v.trim().trim_matches('"').parse::<i64>().ok(),
                "includesubdomains" => sub = true,
                _ => {}
            }
        }
        let Some(age) = age else { return };
        self.dirty = true;
        if age <= 0 && self.known.get(host).is_some() {
            // It is on the list and does not want to be: with its certificate, it can say so.
            self.hosts.insert(host.clone(), (0, false));
        } else if age <= 0 {
            self.hosts.remove(host);
        } else if self.hosts.len() < 20_000 {
            let until = date::now().saturating_add(age.min(2 * 365 * 86_400));
            self.hosts.insert(host.clone(), (until, sub));
        }
    }

    pub fn applies(&self, url: &Url) -> bool {
        let Some(Host::Domain(host)) = url.host() else {
            return false;
        };
        let now = date::now();
        let mut name = host.as_str();
        loop {
            let own = self.hosts.get(name);
            if own.is_none_or(|o| o.0 != 0)
                && self.known.until > now
                && self.known.get(name).is_some_and(|sub| sub || name == host)
            {
                return true;
            }
            if let Some((until, sub)) = own
                && *until > now
                && (*sub || name == host)
            {
                return true;
            }
            match name.split_once('.') {
                Some((_, rest)) => name = rest,
                None => return false,
            }
        }
    }

    pub fn clear(&mut self) {
        self.hosts.clear();
        self.dirty = true;
    }

    pub fn save(&self) -> String {
        self.hosts
            .iter()
            .map(|(h, (t, s))| format!("{h}\t{t}\t{}\n", u8::from(*s)))
            .collect()
    }

    pub fn load(text: &str) -> Self {
        let line = |l: &str| {
            let mut p = l.split('\t');
            Some((
                p.next()?.to_string(),
                (p.next()?.parse().ok()?, p.next()? == "1"),
            ))
        };
        Self {
            hosts: text.lines().take(20_000).filter_map(line).collect(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_that_comes_with_it() {
        let filler: String = (0..1200)
            .map(|n| format!("relleno{n}.example, 0\n"))
            .collect();
        let text = |until: i64| {
            let until = until * 1_000_000;
            format!(
                "const PRTime gPreloadListExpirationTime = INT64_C({until});\n%%\nuno.example, 1\ndos.example, 0\n{filler}%%\n"
            )
        };
        let with = |until| Hsts {
            known: Preload::read(&Preload::pack(&text(until)).unwrap()).unwrap(),
            ..Hsts::default()
        };
        let u = |t: &str| t.parse::<Url>().unwrap();
        let mut h = with(date::now() + 1000);
        for (url, right) in [
            ("http://uno.example/", true),
            ("http://a.b.uno.example/", true),
            ("http://dos.example/", true),
            ("http://a.dos.example/", false),
            ("http://tres.example/", false),
            ("http://127.0.0.1/", false),
        ] {
            assert_eq!(h.applies(&u(url)), right, "{url}");
        }
        // One can leave it, saying so with its certificate, and it is remembered.
        h.note(&u("https://uno.example/"), "max-age=0");
        let known = std::mem::take(&mut h.known);
        let mut h = Hsts {
            known,
            ..Hsts::load(&h.save())
        };
        assert!(!h.applies(&u("http://uno.example/")) && h.applies(&u("http://dos.example/")));
        h.note(&u("https://uno.example/"), "max-age=100");
        assert!(h.applies(&u("http://uno.example/")));
        assert!(!with(date::now() - 1).applies(&u("http://uno.example/")));
        assert!(Preload::pack("%%\nuno.example, 1\n%%").is_none());
        assert!(Preload::read(b"LBSTS0010000000012345").is_none());
    }
}
