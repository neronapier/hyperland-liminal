//! Capital and small letters, that are not the same ones in every language.

/// The languages that write or cut something in their own way.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Speech {
    #[default]
    Other,
    /// Chinese or Japanese.
    Cjk,
    Dutch,
    Greek,
    /// Or Azerbaijani.
    Turkish,
}

impl Speech {
    /// From what `lang` says.
    pub fn from_tag(tag: &str) -> Self {
        let mut parts = tag.trim().split(['-', '_']);
        let main = parts.next().unwrap_or_default();
        // In another alphabet these letters are others.
        let latin = !parts.any(|p| p.len() == 4 && !p.eq_ignore_ascii_case("latn"));
        let is = |all: &[&str]| all.iter().any(|l| main.eq_ignore_ascii_case(l));
        if is(&["zh", "ja", "yue", "zho", "jpn"]) {
            Self::Cjk
        } else if is(&["nl"]) {
            Self::Dutch
        } else if is(&["el"]) {
            Self::Greek
        } else if is(&["tr", "az", "tur", "aze"]) && latin {
            Self::Turkish
        } else {
            Self::Other
        }
    }

    /// The first letter of `text` in capitals, and how many of its letters are used.
    pub fn upper(self, text: &str, before: Option<char>, out: &mut String) -> usize {
        let mut all = text.chars();
        let Some(c) = all.next() else { return 0 };
        match self {
            Self::Turkish if c == 'i' => out.push('İ'),
            Self::Greek => {
                let after = all.next();
                let letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
                // "Or" keeps it, so that it is not "the".
                if matches!(c, 'ή' | 'Ή') && !letter(before) && !letter(after) {
                    out.push('Ή');
                    return 1;
                }
                let bare = match c {
                    'ά' | 'Ά' => 'Α',
                    'έ' | 'Έ' => 'Ε',
                    'ή' | 'Ή' => 'Η',
                    'ί' | 'Ί' => 'Ι',
                    'ό' | 'Ό' => 'Ο',
                    'ύ' | 'Ύ' => 'Υ',
                    'ώ' | 'Ώ' => 'Ω',
                    'ΐ' => 'Ϊ',
                    'ΰ' => 'Ϋ',
                    c => {
                        out.extend(c.to_uppercase());
                        return 1;
                    }
                };
                out.push(bare);
                // Without the accent, only two dots say that the two vowels are not one sound.
                let (ai, ay) = (
                    matches!(bare, 'Α' | 'Ε' | 'Ο' | 'Υ'),
                    matches!(bare, 'Α' | 'Ε' | 'Η' | 'Ο'),
                );
                match after {
                    Some('ι' | 'Ι') if ai => out.push('Ϊ'),
                    Some('υ' | 'Υ') if ay => out.push('Ϋ'),
                    _ => return 1,
                }
                return 2;
            }
            _ => out.extend(c.to_uppercase()),
        }
        1
    }

    /// The first letter of `text` in small ones, and how many of its letters are used.
    pub fn lower(self, text: &str, out: &mut String) -> usize {
        let mut all = text.chars();
        let Some(c) = all.next() else { return 0 };
        match (self, c) {
            (Self::Turkish, 'I') if all.next() == Some('\u{307}') => {
                out.push('i');
                return 2;
            }
            (Self::Turkish, 'I') => out.push('ı'),
            (Self::Turkish, 'İ') => out.push('i'),
            _ => out.extend(c.to_lowercase()),
        }
        1
    }

    /// The first letter of a word as it goes in a title, and how many of its letters are used.
    pub fn title(self, word: &str, out: &mut String) -> usize {
        let mut all = word.chars();
        let Some(c) = all.next() else { return 0 };
        let one = |c: char, by: u32| char::from_u32(c as u32 + by).unwrap_or(c);
        let new = match c {
            'i' if self == Self::Turkish => 'İ',
            'i' | 'I' if self == Self::Dutch && matches!(all.next(), Some('j' | 'J')) => {
                out.push_str("IJ");
                return 2;
            }
            // Two letters in one: only the first of them changes.
            'Ǆ'..='ǆ' => 'ǅ',
            'Ǉ'..='ǉ' => 'ǈ',
            'Ǌ'..='ǌ' => 'ǋ',
            'Ǳ'..='ǳ' => 'ǲ',
            'ᾀ'..='ᾇ' | 'ᾐ'..='ᾗ' | 'ᾠ'..='ᾧ' => one(c, 8),
            'ᾳ' | 'ῃ' | 'ῳ' => one(c, 9),
            _ => {
                let mut up = c.to_uppercase();
                out.extend(up.next());
                up.for_each(|c| out.extend(c.to_lowercase()));
                return 1;
            }
        };
        out.push(new);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(t: &str, f: impl Fn(&str, Option<char>, &mut String) -> usize) -> String {
        let (mut out, mut rest, mut before) = (String::new(), t, None);
        while !rest.is_empty() {
            for _ in 0..f(rest, before, &mut out) {
                before = rest.chars().next();
                rest = &rest[before.map_or(0, char::len_utf8)..];
            }
        }
        out
    }

    #[test]
    fn each_language_has_its_own() {
        let up = |t, s: Speech| all(t, |t, b, o| s.upper(t, b, o));
        let low = |t, s: Speech| all(t, |t, _, o| s.lower(t, o));
        assert_eq!(up("iı ß", Speech::from_tag("tr-TR")), "İI SS");
        assert_eq!(low("İI I\u{307}", Speech::Turkish), "iı i");
        assert_eq!(up("iı", Speech::Other), "II");
        assert_eq!(
            up("ευφυΐα Νεράιδα ή ήσουν", Speech::Greek),
            "ΕΥΦΥΪΑ ΝΕΡΑΪΔΑ Ή ΗΣΟΥΝ"
        );
        let title = |t: &str, s: Speech| {
            let mut out = String::new();
            let n = s.title(t, &mut out);
            out.extend(t.chars().skip(n));
            out
        };
        assert_eq!(title("ijsland", Speech::Dutch), "IJsland");
        assert_eq!(title("ijsland", Speech::Other), "Ijsland");
        assert_eq!(title("ßa", Speech::Other), "Ssa");
        assert_eq!(title("ǆa", Speech::Other), "ǅa");
    }
}
