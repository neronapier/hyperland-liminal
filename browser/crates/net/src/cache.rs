//! Private cache of HTTP (RFC 9111), kept apart by site: a page cannot know what others have loaded.
use crate::{Head, Headers, Security, Tainting, Url, date, integrity};
use std::{
    collections::HashMap,
    fs, io,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

const MAX_MEMORY: usize = 48 * 1024 * 1024;
const MAX_DISK: u64 = 256 * 1024 * 1024;
pub const MAX_ENTRY: usize = 24 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Entry {
    pub status: u16,
    pub status_text: String,
    pub headers: Headers,
    pub body: Arc<Vec<u8>>,
    /// Of the request, those that `Vary` names.
    vary: Vec<(String, Option<String>)>,
    requested: i64,
    received: i64,
    pub security: Option<Arc<Security>>,
}

#[derive(Default, Debug)]
pub struct Cache {
    memory: HashMap<String, (u64, Entry)>,
    size: usize,
    clock: u64,
    folder: Option<PathBuf>,
}

pub fn key(top_site: &str, url: &Url) -> String {
    format!("{top_site} {}", url.without_fragment())
}

fn directive(h: &Headers, name: &str) -> Option<String> {
    h.all("cache-control")
        .flat_map(|v| v.split(','))
        .find_map(|d| {
            let (k, v) = d.split_once('=').unwrap_or((d, ""));
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().trim_matches('"').to_string())
        })
}

impl Entry {
    /// `None` if the standard, or whoever sent it, does not let it be kept.
    pub fn new(
        head: &Head,
        body: Arc<Vec<u8>>,
        request: &Headers,
        requested: i64,
        received: i64,
    ) -> Option<Self> {
        let h = &head.headers;
        let kept = matches!(
            head.status,
            200 | 203 | 204 | 300 | 301 | 308 | 404 | 410 | 414
        );
        if !kept
            || body.len() > MAX_ENTRY
            || directive(h, "no-store").is_some()
            || directive(request, "no-store").is_some()
            || h.has_token("vary", "*")
            || request.get("range").is_some()
            || (request.get("authorization").is_some() && directive(h, "public").is_none())
        {
            return None;
        }
        let vary = h
            .all("vary")
            .flat_map(|v| v.split(','))
            .map(|n| n.trim().to_ascii_lowercase())
            .filter(|n| !n.is_empty())
            .map(|n| {
                let v = request.joined(&n);
                (n, v)
            })
            .collect();
        let mut headers = h.clone();
        // The cookie was already kept: to get it again from here would bring back one that was deleted.
        headers.remove("set-cookie");
        let e = Self {
            status: head.status,
            status_text: head.status_text.clone(),
            headers,
            body,
            vary,
            requested,
            received,
            security: head.security.clone(),
        };
        (e.lifetime() > 0 || e.has_validator()).then_some(e)
    }

    pub fn has_validator(&self) -> bool {
        self.headers.get("etag").is_some() || self.headers.get("last-modified").is_some()
    }

    fn lifetime(&self) -> i64 {
        let h = &self.headers;
        if let Some(a) = directive(h, "max-age") {
            return a.parse().unwrap_or(0);
        }
        let date = h.get("date").and_then(date::parse).unwrap_or(self.received);
        if let Some(e) = h.get("expires") {
            return date::parse(e).map_or(0, |e| e - date);
        }
        // Nothing said: a tenth of how old it was, a week at most.
        h.get("last-modified")
            .and_then(date::parse)
            .map_or(0, |m| ((date - m) / 10).clamp(0, 7 * 86_400))
    }

    fn age(&self, now: i64) -> i64 {
        let date = self
            .headers
            .get("date")
            .and_then(date::parse)
            .unwrap_or(self.received);
        let said: i64 = self
            .headers
            .get("age")
            .and_then(|a| a.trim().parse().ok())
            .unwrap_or(0);
        let apparent = (self.received - date).max(0);
        let corrected = said.saturating_add(self.received - self.requested);
        apparent.max(corrected).saturating_add(now - self.received)
    }

    pub fn is_fresh(&self) -> bool {
        self.fresh_at(date::now())
    }
    fn fresh_at(&self, now: i64) -> bool {
        directive(&self.headers, "no-cache").is_none() && self.lifetime() > self.age(now)
    }

    fn matches(&self, request: &Headers) -> bool {
        self.vary.iter().all(|(n, v)| request.joined(n) == *v)
    }

    /// A 304 says that the body is still good, and brings new headers.
    pub fn refresh(&mut self, headers: &Headers, requested: i64, received: i64) {
        let skip = |n: &str| {
            [
                "content-length",
                "content-encoding",
                "content-type",
                "transfer-encoding",
                "set-cookie",
            ]
            .iter()
            .any(|s| n.eq_ignore_ascii_case(s))
        };
        for (n, _) in &headers.0 {
            if !skip(n) {
                self.headers.remove(n);
            }
        }
        for (n, v) in headers.0.iter().filter(|(n, _)| !skip(n)) {
            self.headers.add(n, v.clone());
        }
        (self.requested, self.received) = (requested, received);
    }

    pub fn head(&self, url: Url) -> Head {
        Head {
            url,
            status: self.status,
            status_text: self.status_text.clone(),
            headers: self.headers.clone(),
            tainting: Tainting::Basic,
            redirected: false,
            from_cache: true,
            security: self.security.clone(),
        }
    }

    fn write(&self, key: &str) -> Vec<u8> {
        let one = |s: &str| s.replace(['\n', '\r'], " ");
        let mut t = format!(
            "liminal-cache 1\n{key}\n{} {}\n{} {}\n",
            self.status,
            one(&self.status_text),
            self.requested,
            self.received
        );
        if let Some(s) = &self.security {
            t += &format!(
                "s{}\t{}\t{}\t{}\t{}\n",
                one(&s.protocol),
                one(&s.cipher),
                s.valid_from,
                s.valid_until,
                one(&s.issuer)
            );
        }
        for (n, v) in &self.vary {
            t += &match v {
                Some(v) => format!("v{n}: {}\n", one(v)),
                None => format!("w{n}\n"),
            };
        }
        for (n, v) in &self.headers.0 {
            t += &format!("h{n}: {}\n", one(v));
        }
        t.push('\n');
        let mut out = t.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }

    fn read(data: &[u8], key: &str) -> Option<Self> {
        let end = data.windows(2).position(|w| w == b"\n\n")?;
        let text = std::str::from_utf8(&data[..end]).ok()?;
        let mut lines = text.lines();
        if lines.next()? != "liminal-cache 1" || lines.next()? != key {
            return None;
        }
        let (status, status_text) = lines.next()?.split_once(' ')?;
        let (requested, received) = lines.next()?.split_once(' ')?;
        let mut e = Self {
            status: status.parse().ok()?,
            status_text: status_text.into(),
            headers: Headers::default(),
            body: Arc::new(data[end + 2..].to_vec()),
            vary: vec![],
            requested: requested.parse().ok()?,
            received: received.parse().ok()?,
            security: None,
        };
        for l in lines {
            let (kind, rest) = l.split_at_checked(1)?;
            match kind {
                "h" => {
                    let (n, v) = rest.split_once(": ")?;
                    e.headers.add(n, v);
                }
                "v" => {
                    let (n, v) = rest.split_once(": ")?;
                    e.vary.push((n.into(), Some(v.into())));
                }
                "w" => e.vary.push((rest.into(), None)),
                "s" => {
                    let p: Vec<&str> = rest.splitn(5, '\t').collect();
                    let [protocol, cipher, from, until, issuer] = p[..] else {
                        return None;
                    };
                    e.security = Some(Arc::new(Security {
                        protocol: protocol.into(),
                        cipher: cipher.into(),
                        issuer: issuer.into(),
                        valid_from: from.parse().ok()?,
                        valid_until: until.parse().ok()?,
                    }));
                }
                _ => return None,
            }
        }
        Some(e)
    }
}

impl Cache {
    pub fn new(folder: Option<PathBuf>) -> Self {
        let folder = folder.filter(|f| fs::create_dir_all(f).is_ok());
        let c = Self {
            folder,
            ..Self::default()
        };
        c.trim_disk();
        c
    }

    fn file(&self, key: &str) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(integrity::name_of(key)))
    }

    pub fn get(&mut self, key: &str, request: &Headers) -> Option<Entry> {
        self.clock += 1;
        if let Some((used, e)) = self.memory.get_mut(key) {
            *used = self.clock;
            return e.matches(request).then(|| e.clone());
        }
        let e = Entry::read(&fs::read(self.file(key)?).ok()?, key)?;
        self.keep(key, e.clone());
        e.matches(request).then_some(e)
    }

    pub fn put(&mut self, key: &str, e: Entry) {
        if let Some(f) = self.file(key) {
            let part = f.with_extension("parte");
            // Without disk there is still memory: a full one is not a reason to stop browsing.
            if fs::write(&part, e.write(key))
                .and_then(|()| fs::rename(&part, &f))
                .is_err()
            {
                let _ = fs::remove_file(&part);
            }
        }
        self.keep(key, e);
    }

    fn keep(&mut self, key: &str, e: Entry) {
        self.clock += 1;
        self.size += e.body.len();
        if let Some((_, old)) = self.memory.insert(key.into(), (self.clock, e)) {
            self.size -= old.body.len();
        }
        while self.size > MAX_MEMORY && self.memory.len() > 1 {
            let Some(old) = self
                .memory
                .iter()
                .min_by_key(|(_, (used, _))| *used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some((_, e)) = self.memory.remove(&old) {
                self.size -= e.body.len();
            }
        }
    }

    pub fn remove(&mut self, key: &str) {
        if let Some((_, e)) = self.memory.remove(key) {
            self.size -= e.body.len();
        }
        if let Some(f) = self.file(key) {
            let _ = fs::remove_file(f);
        }
    }

    pub fn clear(&mut self) -> io::Result<()> {
        self.memory.clear();
        self.size = 0;
        for f in self.files() {
            fs::remove_file(f.0)?;
        }
        Ok(())
    }

    fn files(&self) -> Vec<(PathBuf, u64, SystemTime)> {
        let Some(Ok(dir)) = self.folder.as_ref().map(fs::read_dir) else {
            return vec![];
        };
        dir.flatten()
            .filter_map(|f| {
                let m = f.metadata().ok()?;
                Some((f.path(), m.len(), m.modified().ok()?))
            })
            .collect()
    }

    /// At the start: the oldest go until it fits.
    fn trim_disk(&self) {
        let mut files = self.files();
        files.sort_by_key(|f| std::cmp::Reverse(f.2));
        let (mut total, old) = (0, SystemTime::now() - Duration::from_secs(60 * 86_400));
        for (path, size, when) in files {
            total += size;
            if total > MAX_DISK || when < old {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(headers: &[(&str, &str)], request: &[(&str, &str)]) -> Option<Entry> {
        let h = |l: &[(&str, &str)]| {
            Headers(l.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect())
        };
        let head = Head {
            url: "https://example.com/".parse().unwrap(),
            status: 200,
            status_text: "OK".into(),
            headers: h(headers),
            tainting: Tainting::Basic,
            redirected: false,
            from_cache: false,
            security: Some(Arc::new(Security::default())),
        };
        Entry::new(&head, Arc::new(b"a\n\nb".to_vec()), &h(request), 1000, 1000)
    }

    #[test]
    fn freshness() {
        let fresh = |h: &[(&str, &str)], now| entry(h, &[]).is_some_and(|e| e.fresh_at(now));
        assert!(fresh(&[("Cache-Control", "public, max-age=60")], 1059));
        assert!(!fresh(&[("Cache-Control", "max-age=60")], 1060));
        assert!(!fresh(
            &[("Cache-Control", "max-age=60"), ("Age", "50")],
            1015
        ));
        assert!(!fresh(&[("Cache-Control", "no-cache, max-age=60")], 1001));
        assert!(entry(&[("Cache-Control", "no-store, max-age=60")], &[]).is_none());
        assert!(entry(&[], &[]).is_none());
        assert!(fresh(
            &[
                ("Date", "Thu, 01 Jan 1970 00:16:40 GMT"),
                ("Expires", "Thu, 01 Jan 1970 00:17:40 GMT")
            ],
            1030
        ));
        assert!(entry(&[("Vary", "*"), ("Cache-Control", "max-age=60")], &[]).is_none());
        let private = [("Cache-Control", "max-age=60")];
        assert!(entry(&private, &[("Authorization", "x")]).is_none());
    }

    #[test]
    fn to_disk_and_back() {
        let e = entry(
            &[
                ("Cache-Control", "max-age=60"),
                ("Vary", "Accept, X-No"),
                ("Set-Cookie", "a=1"),
            ],
            &[("Accept", "text/html")],
        )
        .unwrap();
        let back = Entry::read(&e.write("k"), "k").unwrap();
        assert_eq!((back.body, back.vary), (e.body.clone(), e.vary.clone()));
        assert_eq!(back.headers, e.headers);
        assert!(back.headers.get("set-cookie").is_none() && back.security.is_some());
        assert!(Entry::read(&e.write("k"), "otra").is_none());
        assert!(!e.matches(&Headers::default()));
        for n in 0..60 {
            let _ = Entry::read(&e.write("k")[..n], "k");
        }
    }
}
