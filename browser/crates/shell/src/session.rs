//! The tabs that were open, to find them again. They are written as they change, so that not even a power cut loses them.
use crate::{
    app::{App, Entry, How},
    store,
};
use lb_net::{Request, Url};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};

const MAX_TABS: usize = 500;
/// Before and after where each tab is.
const NEAR: usize = 25;
/// What `history.state` can take of the file. A page finds its way without it.
const MAX_STATE: usize = 32 << 10;
/// If it has not failed in this time, it is not because of what was open.
const TRIAL: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Session {
    path: Option<PathBuf>,
    /// What the file says.
    written: Vec<u8>,
    /// Times in a row that the browser has closed right after opening these tabs.
    failures: u64,
    trial: Option<Instant>,
}

impl Session {
    pub fn new(folder: Option<&PathBuf>) -> Self {
        Self {
            path: folder.map(|f| f.join("sesion.json")),
            ..Self::default()
        }
    }
    /// When it will be known that everything is fine.
    pub fn next(&self) -> Option<Instant> {
        self.trial
    }
}

/// Those that can be opened again just by going there.
fn is_kept(u: &Url) -> bool {
    matches!(u.scheme(), "http" | "https" | "file" | "liminal")
}

impl App {
    /// Opens what was open the last time. Only the tab in front asks the network; the others, when they are looked at.
    /// `false`: there was nothing.
    /// `look`: the one that was in front is seen, and so it is asked for. Without it, something else is about to be opened.
    pub fn restore(&mut self, look: bool) -> bool {
        let read = |p: &PathBuf| std::fs::read(p).ok();
        let Some(data) = self.session.path.as_ref().and_then(read) else {
            return false;
        };
        let Ok(v) = serde_json::from_slice::<Value>(&data) else {
            return false;
        };
        self.session.failures = v["fallos"].as_u64().unwrap_or(0);
        let front = v["activa"].as_u64().unwrap_or(0) as usize;
        let mut active = 0;
        let list = v["pestanas"].as_array().map_or(&[][..], Vec::as_slice);
        for (n, t) in list.iter().take(MAX_TABS).enumerate() {
            let mut documents = HashMap::new();
            let entries: Vec<Entry> = (t["entradas"].as_array())
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(|e| {
                    let at = |k| match e[k].as_f64().unwrap_or(0.0) as f32 {
                        n if n.is_finite() => n,
                        _ => 0.0,
                    };
                    Some(Entry {
                        url: e["url"].as_str()?.parse().ok().filter(is_kept)?,
                        title: e["titulo"].as_str().unwrap_or_default().into(),
                        state: e["estado"].as_str().map(Into::into),
                        scroll: (at("x"), at("y")),
                        document: *documents
                            .entry(e["documento"].as_u64())
                            .or_insert_with(|| self.number()),
                    })
                })
                .collect();
            if entries.is_empty() {
                continue;
            }
            if n <= front {
                active = self.tabs.len();
            }
            let zoom = t["zoom"].as_f64().unwrap_or(1.0) as f32;
            let at = (t["en"].as_u64().unwrap_or(0) as usize).min(entries.len() - 1);
            self.sleeping_tab(entries, at, zoom);
        }
        if self.tabs.is_empty() {
            return false;
        }
        self.active = active;
        self.session.trial = Some(Instant::now() + TRIAL);
        self.session.failures += 1;
        // Now, and not later: what comes next may be what fails.
        self.save_session();
        if !look {
            self.active = self.tabs.len() - 1;
        } else if self.session.failures > 2 {
            // Something of what was open closes the browser. It is all there, but nothing is opened by itself.
            self.active = self.tabs.len() - 1;
            self.new_tab(None, true);
        } else {
            self.show_tab(active);
            let home = |u: &Url| u.to_string() == crate::pages::HOME;
            if self.tab().and_then(|t| t.url()).is_some_and(home) {
                self.focus_address();
            }
        }
        true
    }

    /// The tab has its history, but nothing has been asked for yet.
    pub(crate) fn wake(&mut self, i: usize) {
        let Some(t) = self.tabs.get_mut(i).filter(|t| t.asleep) else {
            return;
        };
        t.asleep = false;
        let at = t.at;
        if let Some(u) = t.url().cloned() {
            self.go(i, Request::navigate(u), How::Entry(at), false);
        }
    }

    pub(crate) fn save_session(&mut self) {
        if self.session.trial.is_some_and(|t| t <= Instant::now()) {
            self.session.trial = None;
            self.session.failures = 0;
        }
        let Some(path) = &self.session.path else {
            return;
        };
        let tabs: Vec<Value> = (self.tabs.iter().take(MAX_TABS))
            .filter_map(|t| {
                let first = t.at.saturating_sub(NEAR);
                let near = t.entries.iter().skip(first).take(2 * NEAR + 1);
                let kept: Vec<_> = near.enumerate().filter(|(_, e)| is_kept(&e.url)).collect();
                let at = kept.iter().rposition(|(i, _)| first + i <= t.at)?;
                let entries: Vec<Value> = kept.iter().map(|(_, e)| entry(e)).collect();
                Some(json!({ "en": at, "zoom": t.zoom, "entradas": entries }))
            })
            .collect();
        let v = json!({ "fallos": self.session.failures, "activa": self.active, "pestanas": tabs });
        let data = v.to_string().into_bytes();
        if data != self.session.written {
            match store::write(path, &data) {
                Ok(()) => self.session.written = data,
                Err(e) => eprintln!("liminal-browser: {e}"),
            }
        }
    }

    /// The person closes the window: if it opened badly, it was not by itself.
    pub fn close(&mut self) {
        self.session.trial = Some(Instant::now());
        self.save();
    }

    /// Of each tab, only what is seen.
    pub(crate) fn forget_session(&mut self) {
        self.closed.clear();
        for t in &mut self.tabs {
            if t.at < t.entries.len() {
                t.entries = vec![t.entries.swap_remove(t.at)];
                t.at = 0;
            }
        }
    }
}

fn entry(e: &Entry) -> Value {
    let state = e.state.as_ref().filter(|s| s.len() <= MAX_STATE);
    json!({
        "url": e.url.without_credentials().to_string(),
        "titulo": e.title,
        "estado": state,
        "x": e.scroll.0,
        "y": e.scroll.1,
        "documento": e.document,
    })
}
