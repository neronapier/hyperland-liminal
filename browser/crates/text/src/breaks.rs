//! Where a line can end, and in which order the pieces of a line with several directions go.
use unicode_bidi::{BidiInfo, Level};
use unicode_linebreak::{BreakClass, BreakOpportunity, break_property, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Break {
    /// The first byte of the next line.
    pub at: usize,
    /// It has to end there.
    pub forced: bool,
    /// It is seen that the word goes on.
    pub hyphen: bool,
}

/// `word-break`, and `line-break: anywhere`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum BreakRules {
    #[default]
    Normal,
    /// Between any two letters, but not next to punctuation that does not allow it.
    BreakAll,
    /// Not between ideographs either.
    KeepAll,
    /// Anywhere.
    Anywhere,
}

/// The rest of `line-break`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Strictness {
    #[default]
    Auto,
    Loose,
    Normal,
    Strict,
}

/// Everything that decides where a line can end.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Breaking {
    pub rules: BreakRules,
    pub strictness: Strictness,
    /// In Chinese or in Japanese.
    pub cjk: bool,
}

impl From<BreakRules> for Breaking {
    fn from(rules: BreakRules) -> Self {
        Self {
            rules,
            ..Self::default()
        }
    }
}

fn is_letter(c: char) -> bool {
    use BreakClass::*;
    matches!(
        break_property(c as u32),
        Alphabetic
            | Numeric
            | Ideographic
            | HebrewLetter
            | HangulLvSyllable
            | HangulLvtSyllable
            | HangulLJamo
            | HangulVJamo
            | HangulTJamo
            | ConditionalJapaneseStarter
            | EmojiBase
            | ComplexContext
            | Ambiguous
    )
}

/// The places where the text can or must be broken, in order. The end of the text is not one of them.
pub fn breaks(text: &str, how: impl Into<Breaking>) -> Vec<Break> {
    let how = how.into();
    if !text.contains(is_bidi_control) {
        return breaks_of(text, how);
    }
    // The marks of direction are not there for this: a break goes after what they close and before what they open.
    let bare: String = text.chars().filter(|c| !is_bidi_control(*c)).collect();
    let mut out = breaks_of(&bare, how);
    let mut all = text.char_indices().peekable();
    let mut passed = 0;
    for b in &mut out {
        let mut at = text.len();
        while let Some(&(i, c)) = all.peek() {
            let closes = matches!(c, '\u{202c}' | '\u{2069}');
            if passed == b.at && !closes {
                at = i;
                break;
            }
            if !is_bidi_control(c) {
                passed += c.len_utf8();
            }
            all.next();
        }
        b.at = at;
    }
    out
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Takes the place of what behaves as an ideograph.
const IDEOGRAPH: char = '一';

/// What each letter counts as, if it is not what Unicode says.
fn counts_as(c: char, before: Option<char>, how: Breaking) -> char {
    use BreakClass::*;
    let class = break_property(c as u32);
    let Breaking {
        rules, strictness, ..
    } = how;
    let loose = strictness == Strictness::Loose;
    let was = before.map(|c| break_property(c as u32));
    let ideograph = match c {
        // Small kana, and the mark that makes a vowel longer.
        _ if class == ConditionalJapaneseStarter => match strictness {
            Strictness::Strict => false,
            Strictness::Auto => how.cjk,
            _ => true,
        },
        '〜' | '゠' => how.cjk && matches!(strictness, Strictness::Normal | Strictness::Loose),
        _ if !loose => false,
        '々' | '〻' | 'ゝ' | 'ゞ' | 'ヽ' | 'ヾ' => true,
        '‐' | '–' => matches!(was, Some(Ideographic | ConditionalJapaneseStarter)),
        _ if class == Inseparable => was == Some(Inseparable),
        '・' | '：' | '；' | '･' | '‼' | '⁇' | '⁈' | '⁉' | '！' | '？' => how.cjk,
        '％' | '￠' | '°' | '‰' | '′' | '″' | '℃' => how.cjk,
        '￥' | '＄' | '￡' | '№' | '€' | '±' => how.cjk,
        _ => false,
    };
    if ideograph {
        return IDEOGRAPH;
    }
    match rules {
        BreakRules::BreakAll
            if matches!(
                class,
                Alphabetic | HebrewLetter | Numeric | ComplexContext | Ambiguous
            ) =>
        {
            IDEOGRAPH
        }
        BreakRules::KeepAll
            if matches!(
                class,
                Ideographic
                    | HangulLvSyllable
                    | HangulLvtSyllable
                    | HangulLJamo
                    | HangulVJamo
                    | HangulTJamo
                    | ConditionalJapaneseStarter
            ) =>
        {
            'a'
        }
        _ => c,
    }
}

/// Those that Chinese, Japanese and Korean are written with.
fn is_east_asian(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe4f
        | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x20000..=0x3ffff)
}

fn breaks_of(text: &str, how: Breaking) -> Vec<Break> {
    use unicode_properties::{GeneralCategory as G, UnicodeGeneralCategory};
    let rules = how.rules;
    let mut out: Vec<Break> = vec![];
    // Nothing in ASCII changes by itself.
    let plain = text.is_ascii() && matches!(rules, BreakRules::Normal | BreakRules::KeepAll);
    let mut other = String::new();
    if !plain {
        other.reserve(text.len());
        let mut before = None;
        for c in text.chars() {
            other.push(counts_as(c, before, how));
            before = Some(c);
        }
    }
    let read = if plain { text } else { &other };
    // Both go letter by letter, that can take more or less.
    let mut pairs = read.char_indices().zip(text.char_indices()).peekable();
    for (at, o) in linebreaks(read) {
        while pairs.next_if(|((r, _), _)| *r < at).is_some() {}
        let Some((_, (at, _))) = pairs.peek().copied() else {
            break;
        };
        out.push(Break {
            at,
            forced: o == BreakOpportunity::Mandatory,
            hyphen: text[..at].ends_with('\u{ad}'),
        });
    }
    let sort = |out: &mut Vec<Break>| {
        out.sort_by_key(|b| (b.at, !b.forced));
        out.dedup_by_key(|b| b.at);
    };
    let free = |at: usize| Break {
        at,
        forced: false,
        hyphen: false,
    };
    match rules {
        BreakRules::KeepAll => out.retain(|b| {
            use G::{
                ClosePunctuation as Close, FinalPunctuation as Final,
                InitialPunctuation as Initial, OpenPunctuation as Open,
            };
            let around = |c: Option<char>| {
                c.is_some_and(|c| {
                    is_letter(c) || matches!(c.general_category(), Open | Close | Initial | Final)
                })
            };
            let before = text[..b.at].chars().next_back();
            let after = text[b.at..].chars().next();
            b.forced || !(around(before) && around(after))
        }),
        BreakRules::Anywhere => {
            let all = text.grapheme_indices(true).skip(1);
            out.extend(
                all.filter(|(_, g)| !g.starts_with('\n'))
                    .map(|(at, _)| free(at)),
            );
            sort(&mut out);
        }
        // A letter with its marks stays whole.
        BreakRules::BreakAll if !text.is_ascii() => {
            let whole: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
            out.retain(|b| whole.binary_search(&b.at).is_ok());
        }
        _ => {}
    }
    // Between ideographs it is known which quotes open and which ones close.
    if rules != BreakRules::KeepAll && text.contains(['“', '”', '‘', '’']) {
        let all: Vec<(usize, char)> = text.char_indices().collect();
        for w in all.windows(3) {
            if !is_east_asian(w[0].1) || !is_east_asian(w[2].1) {
                continue;
            }
            let bare = |c: char| break_property(c as u32) == BreakClass::Ideographic;
            match w[1].1 {
                '“' | '‘' if bare(w[0].1) => out.push(free(w[1].0)),
                '”' | '’' if bare(w[2].1) => out.push(free(w[2].0)),
                _ => {}
            }
        }
        sort(&mut out);
    }
    out
}

/// If a line can end between the end of one text and the start of the next one.
pub fn can_break_between(before: &str, after: &str) -> bool {
    let tail: String = {
        let mut t: Vec<char> = before.chars().rev().take(8).collect();
        t.reverse();
        t.into_iter().collect()
    };
    let head: String = after.chars().take(8).collect();
    let all = format!("{tail}{head}");
    linebreaks(&all).any(|(at, _)| at == tail.len() && at < all.len())
}

/// If it goes together with the first letter of a text (`::first-letter`): before it, or after it.
pub fn joins_first_letter(c: char, after: bool) -> bool {
    use unicode_properties::{GeneralCategory as G, UnicodeGeneralCategory};
    match c.general_category() {
        G::OpenPunctuation | G::DashPunctuation => !after,
        G::ClosePunctuation
        | G::InitialPunctuation
        | G::FinalPunctuation
        | G::ConnectorPunctuation
        | G::OtherPunctuation => true,
        _ => false,
    }
}

/// Words, with where they start: for double click and `text-transform: capitalize`.
pub fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.unicode_word_indices()
}

/// The level of each byte: even ones go from left to right. `base` is the direction of the paragraph: `None` to take
/// it from the text.
pub fn levels(text: &str, rtl: Option<bool>) -> (Vec<u8>, bool) {
    let base = rtl.map(|r| if r { Level::rtl() } else { Level::ltr() });
    let info = BidiInfo::new(text, base);
    let rtl = rtl.unwrap_or_else(|| info.paragraphs.first().is_some_and(|p| p.level.is_rtl()));
    (info.levels.iter().map(|l| l.number()).collect(), rtl)
}

/// In which order pieces with these levels are placed, from left to right.
pub fn reorder(levels: &[u8]) -> Vec<usize> {
    let l: Vec<Level> = levels
        .iter()
        .map(|l| Level::new(*l).unwrap_or(Level::ltr()))
        .collect();
    BidiInfo::reorder_visual(&l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: &str, r: BreakRules) -> Vec<usize> {
        breaks(t, r).iter().map(|b| b.at).collect()
    }

    #[test]
    fn rules() {
        assert_eq!(at("uno dos-tres", BreakRules::Normal), [4, 8]);
        assert_eq!(at("ab c.", BreakRules::BreakAll), [1, 3]);
        // Between two isolated texts: after the mark that closes the first one.
        assert_eq!(
            at("\u{2066}a \u{2069}\u{2066}b\u{2069}", BreakRules::Normal),
            [8]
        );
        assert_eq!(at("ab.", BreakRules::Anywhere), [1, 2]);
        assert_eq!(at("水火 木", BreakRules::Normal), [3, 7]);
        assert_eq!(at("水火 木", BreakRules::KeepAll), [7]);
        assert_eq!(at("彼は、「切符（席）は", BreakRules::KeepAll), [9]);
        // The bar goes with what comes after it.
        assert_eq!(at("abc\\d", BreakRules::BreakAll), [1, 2, 3]);
        assert_eq!(at("e\u{301}e", BreakRules::BreakAll), [3]);
        assert_eq!(at("中”中“中", BreakRules::Normal), [6, 9]);
        assert!(breaks("a\nb", BreakRules::Normal)[0].forced);
        let with = |t: &str, strictness, cjk| -> Vec<usize> {
            let how = Breaking {
                strictness,
                cjk,
                ..Breaking::default()
            };
            breaks(t, how).iter().map(|b| b.at).collect()
        };
        assert_eq!(with("水ぁ", Strictness::Strict, true), []);
        assert_eq!(with("水ぁ", Strictness::Auto, false), []);
        assert_eq!(with("水ぁ", Strictness::Auto, true), [3]);
        assert_eq!(with("水々", Strictness::Normal, true), []);
        assert_eq!(with("水々", Strictness::Loose, false), [3]);
        assert_eq!(with("水！", Strictness::Loose, true), [3]);
        assert!(can_break_between("uno ", "dos") && !can_break_between("uno", "dos"));
    }

    #[test]
    fn directions() {
        let (l, rtl) = levels("abc אבג", None);
        assert!(!rtl);
        assert_eq!((l[0], l[5]), (0, 1));
        assert!(levels("אבג", None).1);
        assert_eq!(reorder(&[0, 1, 1, 0]), [0, 2, 1, 3]);
    }
}
