//! Where a word can be cut with a hyphen, with the patterns of TeX (Liang's method).
use std::{collections::HashMap, sync::OnceLock};

/// Those whose words can be cut.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Language {
    Dutch,
    English,
    French,
    German,
    Italian,
    Polish,
    Portuguese,
    Spanish,
}

impl Language {
    /// From what `lang` says: `es`, `es-PE`, `en_US`…
    pub fn from_tag(tag: &str) -> Option<Self> {
        let main = tag.trim().split(['-', '_']).next()?;
        Some(match main.to_ascii_lowercase().as_str() {
            "de" => Self::German,
            "en" => Self::English,
            "es" => Self::Spanish,
            "fr" => Self::French,
            "it" => Self::Italian,
            "nl" => Self::Dutch,
            "pl" => Self::Polish,
            "pt" => Self::Portuguese,
            _ => return None,
        })
    }

    fn patterns(self) -> &'static Patterns {
        macro_rules! read {
            ($file:literal, $after:literal) => {{
                static ALL: OnceLock<Patterns> = OnceLock::new();
                ALL.get_or_init(|| {
                    Patterns::read(
                        include_str!(concat!("../data/hyphens-", $file, ".txt")),
                        $after,
                    )
                })
            }};
        }
        match self {
            Self::Dutch => read!("nl", 2),
            Self::English => read!("en", 3),
            Self::French => read!("fr", 2),
            Self::German => read!("de", 2),
            Self::Italian => read!("it", 2),
            Self::Polish => read!("pl", 2),
            Self::Portuguese => read!("pt", 3),
            Self::Spanish => read!("es", 2),
        }
    }
}

/// How many letters stay at least in the first line.
const BEFORE: usize = 2;
/// Nobody writes them longer, and the cost grows with the length.
const LONGEST: usize = 100;

struct Patterns {
    /// By their letters: how good or bad each place between them is.
    all: HashMap<Box<str>, Box<[u8]>>,
    /// Words with places of their own.
    known: HashMap<String, Vec<usize>>,
    /// The letters of the longest one.
    longest: usize,
    after: usize,
}

impl Patterns {
    fn read(text: &str, after: usize) -> Self {
        let mut out = Self {
            all: HashMap::new(),
            known: HashMap::new(),
            longest: 0,
            after,
        };
        for line in text.lines().filter(|l| !l.starts_with('%')) {
            if let Some(words) = line.strip_prefix('=') {
                for w in words.split_whitespace() {
                    let mut at = 0;
                    let mut places = vec![];
                    for part in w.split('-') {
                        at += part.chars().count();
                        places.push(at);
                    }
                    places.pop();
                    out.known.insert(w.replace('-', ""), places);
                }
                continue;
            }
            for p in line.split_whitespace() {
                let mut letters = String::new();
                let mut values = vec![0];
                for c in p.chars() {
                    match c.to_digit(10) {
                        Some(d) => *values.last_mut().unwrap_or(&mut 0) = d as u8,
                        None => {
                            letters.push(c);
                            values.push(0);
                        }
                    }
                }
                out.longest = out.longest.max(values.len() - 1);
                out.all.insert(letters.into(), values.into());
            }
        }
        out
    }
}

/// The bytes of `word` where it can be cut, in order. Only for a word, without spaces nor punctuation.
pub fn hyphens(word: &str, language: Language) -> Vec<usize> {
    let count = word.chars().count();
    let p = language.patterns();
    if count < BEFORE + p.after || count > LONGEST {
        return vec![];
    }
    let mut places: Vec<usize> = word.char_indices().map(|(i, _)| i).collect();
    places.push(word.len());
    let lower: String = word
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let fits = |n: &usize| *n >= BEFORE && *n + p.after <= count;
    if let Some(k) = p.known.get(&lower) {
        return k.iter().filter(|n| fits(n)).map(|n| places[*n]).collect();
    }
    let dotted = format!(".{lower}.");
    let mut starts: Vec<usize> = dotted.char_indices().map(|(i, _)| i).collect();
    starts.push(dotted.len());
    let mut best = vec![0u8; starts.len()];
    for from in 0..starts.len() - 1 {
        for to in from + 1..starts.len().min(from + p.longest + 1) {
            if let Some(v) = p.all.get(&dotted[starts[from]..starts[to]]) {
                for (b, v) in best[from..].iter_mut().zip(v) {
                    *b = (*b).max(*v);
                }
            }
        }
    }
    // The dot goes before the first letter.
    let good = (0..count).filter(|n| best[n + 1] % 2 == 1);
    good.filter(fits).map(|n| places[n]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(word: &str, l: Language) -> String {
        let mut out = String::new();
        let mut from = 0;
        for i in hyphens(word, l) {
            out += &word[from..i];
            out.push('-');
            from = i;
        }
        out + &word[from..]
    }

    #[test]
    fn words_are_cut_by_syllables() {
        let es = |w| cut(w, Language::Spanish);
        assert_eq!(es("murciélago"), "mur-cié-la-go");
        assert_eq!(es("Constitución"), "Cons-ti-tu-ción");
        assert_eq!(es("desarrollo"), "de-sa-rro-llo");
        assert_eq!(es("sol"), "sol");
        let en = |w| cut(w, Language::English);
        assert_eq!(en("hyphenation"), "hy-phen-ation");
        assert_eq!(en("implementation"), "im-ple-men-ta-tion");
        assert_eq!(en("associate"), "as-so-ciate");
        assert_eq!(en("project"), "project");
        assert_eq!(cut(&"a".repeat(5000), Language::Spanish).len(), 5000);
    }

    #[test]
    fn languages() {
        assert_eq!(Language::from_tag("es-PE"), Some(Language::Spanish));
        assert_eq!(Language::from_tag("EN_us"), Some(Language::English));
        let has = |w: &str, l| cut(w, l);
        assert_eq!(has("Silbentrennung", Language::German), "Sil-ben-tren-nung");
        assert_eq!(has("bibliothèque", Language::French), "bi-blio-thèque");
        assert_eq!(has("informazione", Language::Italian), "in-for-ma-zio-ne");
        assert_eq!(
            has("desenvolvimento", Language::Portuguese),
            "de-sen-vol-vi-mento"
        );
        assert_eq!(has("lettergrepen", Language::Dutch), "let-ter-gre-pen");
        assert_eq!(has("najmniej", Language::Polish), "naj-mniej");
        assert_eq!(Language::from_tag("est"), None);
        assert_eq!(Language::from_tag(""), None);
    }
}
