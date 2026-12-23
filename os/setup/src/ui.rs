//! What the window receives: the language of the texts, the events and the progress.
use crate::sys;
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

static ENGLISH: AtomicBool = AtomicBool::new(false);
static WARNINGS: Mutex<Vec<String>> = Mutex::new(vec![]);
/// Where the current phase starts, how much of the total it is, and the last percentage said.
static PROGRESS: Mutex<(f64, f64, u32)> = Mutex::new((0.0, 0.0, 0));

/// An unknown language is English, not an error.
pub fn set_language(code: &str) {
    let spanish = code.is_empty() || code == "es" || code.starts_with("es_") || code.starts_with("es-");
    ENGLISH.store(!spanish, Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Relaxed)
}

/// The text in the user's language. The log always has the Spanish one.
pub fn t(es: &str, en: &str) -> String {
    sys::note(es);
    if english() { en } else { es }.to_owned()
}

pub fn say(v: Value) {
    let mut out = std::io::stdout().lock();
    // If the window has died, the installation goes on: half a system is worse.
    let _ = writeln!(out, "{v}").and_then(|()| out.flush());
}

/// Something the user must know but that does not stop the installation.
pub fn warn(text: String) {
    say(json!({ "log": &text }));
    WARNINGS.lock().unwrap_or_else(|e| e.into_inner()).push(text);
}

pub fn warnings() -> Vec<String> {
    WARNINGS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The next `span` percent of the total starts.
pub fn phase(span: f64) {
    {
        let mut p = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
        *p = (p.0 + p.1, span, p.2);
    }
    progress(0.0);
}

/// Part done of the current phase, from 0 to 1. It never goes back.
pub fn progress(done: f64) {
    let mut p = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    let now = (p.0 + p.1 * done.clamp(0.0, 1.0)).min(100.0) as u32;
    if now > p.2 {
        p.2 = now;
        say(json!({ "percent": now }));
    }
}

/// Reads the percentages of a program whose output arrives in pieces: `12` alone in its line, `12%` or `12.34 percent`.
#[derive(Default)]
pub struct Percent {
    number: String,
    /// A space came after the number: what follows decides.
    ended: bool,
}

impl Percent {
    pub fn feed(&mut self, text: &str) {
        text.chars().filter_map(|c| self.next(c)).for_each(|n| progress(n / 100.0));
    }

    fn next(&mut self, c: char) -> Option<f64> {
        if !self.ended && (c.is_ascii_digit() || (c == '.' && !self.number.is_empty())) {
            self.number.push(c);
            return None;
        }
        if c == ' ' && !self.number.is_empty() {
            self.ended = true;
            return None;
        }
        let number = std::mem::take(&mut self.number).parse().ok().filter(|n| *n <= 100.0 && "\r\n%p".contains(c));
        self.ended = false;
        if c.is_ascii_digit() {
            self.number.push(c);
        }
        number
    }
}

/// A size as the window writes it: «1,5 GiB» or “1.5 GiB”, and «35 GiB» if it is exact.
pub fn gib(bytes: u64) -> String {
    let (mib, gib, tib) = (1u64 << 20, 1u64 << 30, 1u64 << 40);
    let (unit, name, decimals) = match bytes {
        b if b >= tib => (tib, "TiB", 2),
        b if b >= gib => (gib, "GiB", usize::from((b * 10 + gib / 2) / gib % 10 != 0)),
        _ => (mib, "MiB", 0),
    };
    let mut n = format!("{:.decimals$}", bytes as f64 / unit as f64);
    if !english() {
        // Spanish only groups the digits from five on, and there are never that many.
        n = n.replace('.', ",");
    } else if n.split('.').next().is_some_and(|whole| whole.len() == 4) {
        n.insert(1, ',');
    }
    format!("{n} {name}")
}

/// The name of a file system for people, the same as in the window.
pub fn fs_name(key: &str) -> &str {
    match key {
        "btrfs" => "Btrfs",
        "xfs" => "XFS",
        "f2fs" => "F2FS",
        "fat32" | "vfat" => "FAT32",
        "exfat" => "exFAT",
        "ntfs" => "NTFS",
        "swap" if english() => "Swap",
        "swap" => "Intercambio",
        "crypto_LUKS" if english() => "Encrypted",
        "crypto_LUKS" => "Cifrada",
        "linux_raid_member" => "RAID",
        "LVM2_member" => "LVM",
        k => k,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages() {
        let read = |text: &str| {
            let mut p = Percent::default();
            text.chars().filter_map(|c| p.next(c)).collect::<Vec<_>>()
        };
        assert_eq!(read("1\n2\n100\n"), [1.0, 2.0, 100.0]);
        assert_eq!(read(" 12.50 percent completed\r 13.00 percent completed\r"), [12.5, 13.0]);
        assert_eq!(read("Space in use: 72 MB (0.1%)\nCluster size: 4096 bytes\n10 20 MB"), [0.1]);
    }

    #[test]
    fn sizes() {
        assert_eq!((gib(49 << 30).as_str(), gib(700 << 20).as_str()), ("49 GiB", "700 MiB"));
        assert_eq!((gib((39 << 30) - 1).as_str(), gib((39 << 30) + (100 << 20)).as_str()), ("39 GiB", "39,1 GiB"));
        assert_eq!((gib(3 << 29).as_str(), gib(3 << 39).as_str()), ("1,5 GiB", "1,50 TiB"));
        assert_eq!((fs_name("btrfs"), fs_name("ext4"), fs_name("swap")), ("Btrfs", "ext4", "Intercambio"));
    }
}
