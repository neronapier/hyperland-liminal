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

/// `word-break` and `line-break`.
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
pub fn breaks(text: &str, rules: BreakRules) -> Vec<Break> {
    if !text.contains(is_bidi_control) {
        return breaks_of(text, rules);
    }
    // The marks of direction are not there for this: a break goes after what they close and before what they open.
    let bare: String = text.chars().filter(|c| !is_bidi_control(*c)).collect();
    let mut out = breaks_of(&bare, rules);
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

fn breaks_of(text: &str, rules: BreakRules) -> Vec<Break> {
    let mut out: Vec<Break> = linebreaks(text)
        .filter(|(at, _)| *at < text.len())
        .map(|(at, o)| Break {
            at,
            forced: o == BreakOpportunity::Mandatory,
            hyphen: text[..at].ends_with('\u{ad}'),
        })
        .collect();
    match rules {
        BreakRules::Normal => {}
        BreakRules::KeepAll => out.retain(|b| {
            let before = text[..b.at].chars().next_back();
            let after = text[b.at..].chars().next();
            b.forced || !(before.is_some_and(is_letter) && after.is_some_and(is_letter))
        }),
        BreakRules::BreakAll | BreakRules::Anywhere => {
            let mut before = None;
            for (at, g) in text.grapheme_indices(true) {
                let first = g.chars().next();
                let fits = |c: Option<char>| c.is_some_and(is_letter);
                if at > 0
                    && first != Some('\n')
                    && (rules == BreakRules::Anywhere || (fits(before) && fits(first)))
                {
                    out.push(Break {
                        at,
                        forced: false,
                        hyphen: false,
                    });
                }
                before = g.chars().next_back();
            }
            out.sort_by_key(|b| (b.at, !b.forced));
            out.dedup_by_key(|b| b.at);
        }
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
        assert!(breaks("a\nb", BreakRules::Normal)[0].forced);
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
