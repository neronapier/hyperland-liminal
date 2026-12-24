//! History and bookmarks. They stay in this computer.
use crate::store;
use lb_net::Url;
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_VISITS: usize = 10_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// The last one, in seconds since 1970.
    pub time: i64,
    pub times: u32,
}

#[derive(Default)]
pub struct Profile {
    folder: Option<PathBuf>,
    /// The most recent, last.
    pub visits: Vec<Visit>,
    pub bookmarks: Vec<(String, String)>,
    changed: bool,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Without accents or capitals, to search as one thinks.
pub fn plain(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

impl Profile {
    pub fn load(folder: Option<PathBuf>) -> Self {
        let read = |name: &str| -> Option<serde_json::Value> {
            serde_json::from_slice(&std::fs::read(folder.as_ref()?.join(name)).ok()?).ok()
        };
        let list = |v: Option<serde_json::Value>| {
            v.and_then(|v| v.as_array().cloned()).unwrap_or_default()
        };
        let text =
            |v: &serde_json::Value, k: &str| v.get(k).and_then(|t| t.as_str()).map(str::to_string);
        let visits = list(read("historial.json"))
            .iter()
            .filter_map(|v| {
                Some(Visit {
                    url: text(v, "url")?,
                    title: text(v, "titulo")?,
                    time: v.get("fecha")?.as_i64()?,
                    times: v.get("veces")?.as_u64()? as u32,
                })
            })
            .collect();
        let bookmarks = list(read("marcadores.json"))
            .iter()
            .filter_map(|v| Some((text(v, "url")?, text(v, "titulo")?)))
            .collect();
        Self {
            folder,
            visits,
            bookmarks,
            changed: false,
        }
    }

    pub fn is_changed(&self) -> bool {
        self.changed
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        if !std::mem::take(&mut self.changed) {
            return Ok(());
        }
        let Some(f) = &self.folder else { return Ok(()) };
        let visits: Vec<_> = self
            .visits
            .iter()
            .map(|v| serde_json::json!({ "url": v.url, "titulo": v.title, "fecha": v.time, "veces": v.times }))
            .collect();
        let marks: Vec<_> = self
            .bookmarks
            .iter()
            .map(|b| serde_json::json!({ "url": b.0, "titulo": b.1 }))
            .collect();
        store::write(&f.join("historial.json"), &serde_json::to_vec(&visits)?)?;
        store::write(
            &f.join("marcadores.json"),
            &serde_json::to_vec_pretty(&marks)?,
        )
    }

    pub fn visit(&mut self, url: &Url, title: &str) {
        if !matches!(url.scheme(), "http" | "https" | "file") {
            return;
        }
        let url = url.without_credentials().without_fragment().to_string();
        let old = self
            .visits
            .iter()
            .rposition(|v| v.url == url)
            .map(|i| self.visits.remove(i));
        let times = old.as_ref().map_or(0, |o| o.times).saturating_add(1);
        let title = if title.is_empty() {
            old.map(|o| o.title).unwrap_or_default()
        } else {
            title.into()
        };
        self.visits.push(Visit {
            url,
            title,
            time: now(),
            times,
        });
        if self.visits.len() > MAX_VISITS {
            self.visits.drain(..MAX_VISITS / 10);
        }
        self.changed = true;
    }

    /// The title arrives after the visit.
    pub fn set_title(&mut self, url: &Url, title: &str) {
        let url = url.without_credentials().without_fragment().to_string();
        if let Some(v) = self.visits.iter_mut().rev().take(50).find(|v| v.url == url)
            && !title.is_empty()
            && v.title != title
        {
            v.title = title.into();
            self.changed = true;
        }
    }

    pub fn forget(&mut self, url: &str) {
        self.visits.retain(|v| v.url != url);
        self.changed = true;
    }

    pub fn clear_history(&mut self) {
        self.visits.clear();
        self.changed = true;
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.0 == url)
    }

    /// Puts it or takes it away. `true`: now it is there.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        self.changed = true;
        if let Some(i) = self.bookmarks.iter().position(|b| b.0 == url) {
            self.bookmarks.remove(i);
            return false;
        }
        let title = if title.trim().is_empty() { url } else { title };
        self.bookmarks.push((url.into(), title.into()));
        true
    }

    /// The ones visited the most, and lately.
    pub fn frequent(&self, n: usize) -> Vec<&Visit> {
        let now = now();
        let score = |v: &Visit| {
            let days = ((now - v.time) / 86_400).max(0) as f64;
            f64::from(v.times) / (1.0 + days / 7.0)
        };
        let mut all: Vec<&Visit> = self.visits.iter().collect();
        all.sort_by(|a, b| score(b).total_cmp(&score(a)));
        all.truncate(n);
        all
    }

    /// For what is being written in the address bar: address and title, bookmarks first.
    pub fn suggest(&self, text: &str, n: usize) -> Vec<(String, String)> {
        let words: Vec<String> = plain(text).split_whitespace().map(Into::into).collect();
        if words.is_empty() {
            return vec![];
        }
        let fits = |url: &str, title: &str| {
            let all = plain(&format!("{} {title}", short(url)));
            words.iter().all(|w| all.contains(w.as_str()))
        };
        let mut scores: HashMap<&str, (f64, &str)> = HashMap::new();
        for (i, v) in self
            .visits
            .iter()
            .enumerate()
            .filter(|(_, v)| fits(&v.url, &v.title))
        {
            let start = if short(&v.url).starts_with(words[0].as_str()) {
                20.0
            } else {
                0.0
            };
            let recent = i as f64 / self.visits.len() as f64;
            scores.insert(
                &v.url,
                (start + f64::from(v.times.min(50)) + recent, &v.title),
            );
        }
        for (u, t) in self.bookmarks.iter().filter(|b| fits(&b.0, &b.1)) {
            let e = scores.entry(u).or_insert((0.0, t));
            e.0 += 30.0;
        }
        let mut all: Vec<(&str, (f64, &str))> = scores.into_iter().collect();
        all.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.0.cmp(b.0)));
        all.into_iter()
            .take(n)
            .map(|(u, (_, t))| (u.into(), t.into()))
            .collect()
    }
}

/// As it is read by a person: without what goes without saying.
pub fn short(url: &str) -> &str {
    let s = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let s = s.strip_prefix("www.").unwrap_or(s);
    match s.strip_suffix('/') {
        Some(host) if !host.contains('/') => host,
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_suggests() {
        let mut p = Profile::default();
        for (u, t) in [
            ("https://es.example.org/Ñandú", "Ñandú, la enciclopedia"),
            ("https://example.com/", "Ejemplo"),
            ("https://example.com/", ""),
        ] {
            p.visit(&u.parse().unwrap(), t);
        }
        assert_eq!(p.visits.len(), 2);
        assert_eq!(
            (p.visits[1].times, p.visits[1].title.as_str()),
            (2, "Ejemplo")
        );
        assert_eq!(p.suggest("nandu encic", 5).len(), 1);
        assert_eq!(p.suggest("exam", 5)[0].0, "https://example.com/");
        assert!(p.toggle_bookmark("https://es.example.org/", ""));
        assert_eq!(p.suggest("example", 5)[0].0, "https://es.example.org/");
        assert!(p.suggest("  ", 5).is_empty());
        p.visit(&"liminal:nueva".parse().unwrap(), "no");
        assert_eq!(p.visits.len(), 2);
    }

    #[test]
    fn short_addresses() {
        assert_eq!(short("https://www.example.com/"), "example.com");
        assert_eq!(short("http://example.com/a/"), "example.com/a/");
    }
}
