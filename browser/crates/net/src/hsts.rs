//! Sites that asked to be visited only over TLS (RFC 6797).
use crate::{Url, date, url::Host};
use std::collections::HashMap;

#[derive(Default, Debug)]
pub struct Hsts {
    hosts: HashMap<String, (i64, bool)>,
    pub dirty: bool,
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
        if age <= 0 {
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
            if let Some((until, sub)) = self.hosts.get(name)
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
            dirty: false,
        }
    }
}
