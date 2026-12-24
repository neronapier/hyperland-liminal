use super::*;
use crate::text::Text;
impl Cx {
    pub(crate) fn init_intl(&mut self) {}
}
/// The order of `localeCompare`: first the letters, then their accents, and the case at the end.
pub(crate) fn collate(a: &Text, b: &Text) -> std::cmp::Ordering {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    /// Spaces and punctuation go before digits, and those before letters.
    fn class(c: char) -> u8 {
        match c {
            _ if c.is_whitespace() => 0,
            '_' | '-' => 1,
            _ if c.is_alphabetic() => 5,
            _ if c.is_numeric() => 4,
            _ if c.is_ascii_punctuation() => 2,
            _ => 3,
        }
    }
    let nfd = |t: &Text| -> Vec<char> { t.to_string().nfd().collect() };
    let (a, b) = (nfd(a), nfd(b));
    let base = |v: &[char]| -> Vec<(u8, char)> {
        let letters = v.iter().filter(|c| !is_combining_mark(**c));
        letters.flat_map(|c| c.to_lowercase()).map(|c| (class(c), c)).collect()
    };
    let marks = |v: &[char]| -> Vec<char> {
        // Where each mark is matters as much as which one it is.
        v.iter().map(|&c| if is_combining_mark(c) { c } else { '\0' }).collect()
    };
    let case = |v: &[char]| -> Vec<bool> { v.iter().map(|c| c.is_uppercase()).collect() };
    base(&a)
        .cmp(&base(&b))
        .then_with(|| marks(&a).cmp(&marks(&b)))
        .then_with(|| case(&a).cmp(&case(&b)))
}
pub(crate) fn date_locale(_cx: &mut Cx, _a: &Args, _date: bool, _time: bool) -> JsResult {
    Ok(Value::UNDEFINED)
}
