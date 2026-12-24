//! What the window receives: the language of the texts, the events and the progress.
use crate::sys;
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
};

static ENGLISH: AtomicBool = AtomicBool::new(false);
/// Which of `OTHERS` is spoken, besides English for what it lacks.
static OTHER: AtomicUsize = AtomicUsize::new(usize::MAX);
static WARNINGS: Mutex<Vec<String>> = Mutex::new(vec![]);
/// Where the current phase starts, how much of the total it is, and the last percentage said.
static PROGRESS: Mutex<(f64, f64, u32)> = Mutex::new((0.0, 0.0, 0));

/// What is most seen, in other languages: `English = translation`, with %1 for what changes.
const OTHERS: [(&str, &str); 12] = [
    ("de", include_str!("texts/de.txt")),
    ("fr", include_str!("texts/fr.txt")),
    ("he", include_str!("texts/he.txt")),
    ("id", include_str!("texts/id.txt")),
    ("it", include_str!("texts/it.txt")),
    ("ja", include_str!("texts/ja.txt")),
    ("pt", include_str!("texts/pt.txt")),
    ("ru", include_str!("texts/ru.txt")),
    ("tr", include_str!("texts/tr.txt")),
    ("uk", include_str!("texts/uk.txt")),
    ("vi", include_str!("texts/vi.txt")),
    ("zh", include_str!("texts/zh.txt")),
];

/// An unknown language is English, not an error.
pub fn set_language(code: &str) {
    let base = code.split(['_', '-', '.']).next().unwrap_or_default();
    ENGLISH.store(!["", "es"].contains(&base), Relaxed);
    OTHER.store(OTHERS.iter().position(|(l, _)| *l == base).unwrap_or(usize::MAX), Relaxed);
}

/// The language that is spoken, when it is not Spanish nor English.
pub fn other() -> Option<&'static str> {
    OTHERS.get(OTHER.load(Relaxed)).map(|(l, _)| *l)
}

pub fn english() -> bool {
    ENGLISH.load(Relaxed)
}

/// The text in the user's language. The log always has the Spanish one.
pub fn t(es: &str, en: &str) -> String {
    sys::note(es);
    if english() { spoken(en) } else { es.to_owned() }
}

/// An English text in the language that is spoken.
pub fn spoken(text: &str) -> String {
    OTHERS.get(OTHER.load(Relaxed)).map_or_else(|| text.to_owned(), |(_, words)| translate(words, text))
}

/// The most precise line that fits wins; what goes in place of each %1 may be one of these texts too.
fn translate(words: &str, text: &str) -> String {
    let fits = words.lines().filter_map(|l| l.split_once(" = ")).filter_map(|(en, t)| Some((en.len(), t, fit(en, text)?)));
    let Some((_, line, parts)) = fits.max_by_key(|f| f.0) else { return text.to_owned() };
    let mut pieces = line.split('%');
    let mut out = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        let (number, rest) = piece.split_at(1);
        let part = number.parse::<usize>().ok().and_then(|n| parts.get(n - 1)).copied().unwrap_or_default();
        out += &(if part.len() < text.len() { translate(words, part) } else { part.to_owned() });
        out += rest;
    }
    out
}

/// What is in the place of each %1, %2… if the text has that shape.
fn fit<'a>(shape: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut fixed = shape.split('%').enumerate().map(|(i, s)| if i == 0 { s } else { &s[1..] });
    let mut rest = text.strip_prefix(fixed.next()?)?;
    let mut parts = vec![];
    let mut fixed = fixed.peekable();
    while let Some(next) = fixed.next() {
        let at = if fixed.peek().is_none() { rest.ends_with(next).then(|| rest.len() - next.len())? } else { rest.find(next)? };
        parts.push(&rest[..at]);
        rest = &rest[at + next.len()..];
    }
    rest.is_empty().then_some(parts)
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
    if !english() || other().is_some_and(|l| !["he", "ja", "zh"].contains(&l)) {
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
    fn other_languages() {
        let de = OTHERS[0].1;
        assert_eq!(translate(de, "Copying the system"), "System wird kopiert");
        assert_eq!(
            translate(de, "Create /dev/vda2 (Btrfs, 20 GiB, encrypted) for the system"),
            "/dev/vda2 erstellen (Btrfs, 20 GiB, verschlüsselt) für das System"
        );
        assert_eq!(translate(de, "Create /dev/vda3 (Btrfs, 5 GiB)"), "/dev/vda3 erstellen (Btrfs, 5 GiB)");
        assert_eq!(
            translate(de, "Use /dev/vda1 (Windows 11, 1 GiB) for booting, erasing nothing"),
            "/dev/vda1 (Windows 11, 1 GiB) für den Start verwenden, ohne etwas zu löschen"
        );
        assert_eq!(translate(de, "Something new"), "Something new");
    }

    #[test]
    fn every_language_is_complete() {
        // What changes, in the sources, is between braces.
        let mut sources = String::new();
        for (name, text) in [
            ("disks", include_str!("disks.rs")),
            ("extras", include_str!("extras.rs")),
            ("install", include_str!("install.rs")),
            ("layout", include_str!("layout.rs")),
            ("partition", include_str!("partition.rs")),
            ("probe", include_str!("probe.rs")),
            ("sys", include_str!("sys.rs")),
            ("ui", include_str!("ui.rs")),
        ] {
            assert!(!text.is_empty(), "{name}");
            sources += text;
        }
        let keys = |words: &'static str| words.lines().map(|l| l.split_once(" = ").unwrap_or_else(|| panic!("{l}")).0);
        for (lang, words) in OTHERS {
            assert!(keys(words).eq(keys(OTHERS[0].1)), "{lang}: no tiene las mismas líneas que {}", OTHERS[0].0);
            for line in words.lines() {
                let (en, text) = line.split_once(" = ").unwrap();
                let marks = |t: &str| (1..=9).map(|n| t.matches(&format!("%{n}")).count()).collect::<Vec<_>>();
                assert!(!text.is_empty() && marks(en) == marks(text), "{lang}: {line}");
                let mut fixed = en.split('%').enumerate().map(|(i, s)| if i == 0 { s } else { &s[1..] });
                assert!(fixed.all(|s| sources.contains(s.trim_end_matches('/'))), "{lang}: el instalador ya no dice «{en}»");
            }
        }
    }

    #[test]
    fn sizes() {
        assert_eq!((gib(49 << 30).as_str(), gib(700 << 20).as_str()), ("49 GiB", "700 MiB"));
        assert_eq!((gib((39 << 30) - 1).as_str(), gib((39 << 30) + (100 << 20)).as_str()), ("39 GiB", "39,1 GiB"));
        assert_eq!((gib(3 << 29).as_str(), gib(3 << 39).as_str()), ("1,5 GiB", "1,50 TiB"));
        assert_eq!((fs_name("btrfs"), fs_name("ext4"), fs_name("swap")), ("Btrfs", "ext4", "Intercambio"));
    }
}
