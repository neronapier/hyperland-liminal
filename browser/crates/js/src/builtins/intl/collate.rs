//! The order of texts: `localeCompare` and `Intl.Collator`.
use super::*;
use crate::text::Text;
use std::cmp::Ordering;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone)]
pub(crate) struct Options {
    loc: Loc,
    search: bool,
    /// `base`, `accent`, `case` or `variant`.
    sensitivity: &'static str,
    no_punctuation: bool,
    numeric: bool,
    case_first: &'static str,
}
impl Options {
    fn usual(loc: Loc) -> Options {
        Options {
            loc,
            search: false,
            sensitivity: "variant",
            no_punctuation: false,
            numeric: false,
            case_first: "false",
        }
    }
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
/// A letter for the first comparison, or a whole number if they are compared by value.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Char(u8, char),
    /// Goes with the digits: how many it has, without zeros in front, and which.
    Number(u8, usize, String),
}
fn compare(a: &Text, b: &Text, o: &Options) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let spanish = o.loc.lang == Lang::Es;
    let nfd = |t: &Text| -> Vec<char> {
        let mut v: Vec<char> = t.to_string().nfd().filter(|c| !c.is_control()).collect();
        if o.no_punctuation {
            v.retain(|c| class(*c) >= 4 || is_combining_mark(*c));
        }
        v
    };
    let (a, b) = (nfd(a), nfd(b));
    let base = |v: &[char]| -> Vec<Key> {
        let mut out = vec![];
        let mut i = 0;
        while i < v.len() {
            let c = v[i];
            i += 1;
            if is_combining_mark(c) {
                continue;
            }
            if o.numeric && c.is_ascii_digit() {
                let start = i - 1;
                while v.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
                let s: String = v[start..i].iter().skip_while(|c| **c == '0').collect();
                out.push(Key::Number(4, s.len(), s));
                continue;
            }
            // In Spanish the ñ is a letter between the n and the o.
            if spanish && matches!(c, 'n' | 'N') && v.get(i) == Some(&'\u{303}') {
                out.push(Key::Char(5, 'n'));
                out.push(Key::Char(6, 'ñ'));
                continue;
            }
            out.extend(c.to_lowercase().map(|c| Key::Char(class(c), c)));
        }
        out
    };
    // Where each mark is matters as much as which one it is.
    let marks = |v: &[char]| -> Vec<char> {
        v.iter()
            .map(|&c| if is_combining_mark(c) { c } else { '\0' })
            .collect()
    };
    let upper = o.case_first == "upper";
    let case = |v: &[char]| -> Vec<bool> { v.iter().map(|c| c.is_uppercase() != upper).collect() };
    let mut r = base(&a).cmp(&base(&b));
    if matches!(o.sensitivity, "accent" | "variant") {
        r = r.then_with(|| marks(&a).cmp(&marks(&b)));
    }
    if matches!(o.sensitivity, "case" | "variant") {
        r = r.then_with(|| case(&a).cmp(&case(&b)));
    }
    r
}
/// `localeCompare`.
pub(crate) fn collate(cx: &mut Cx, a: &Text, b: &Text, args: &Args) -> JsResult<Ordering> {
    cx.reserve((a.len() + b.len()) * 40)?;
    if args.get(1).is_undefined() && args.get(2).is_undefined() {
        let o = Options::usual(cx.default_locale());
        return Ok(compare(a, b, &o));
    }
    let o = read(cx, args.get(1), args.get(2))?;
    Ok(compare(a, b, &o))
}
fn read(cx: &mut Cx, locales: Value, options: Value) -> JsResult<Options> {
    let loc = cx.resolve_locale(locales)?;
    let o = cx.options(options, true)?;
    let mut c = Options::usual(loc);
    c.search = cx.choose(o, "usage", &["sort", "search"])? == "search";
    cx.matcher(o)?;
    cx.typed_option(o, "collation")?;
    let numeric = cx.option_bool(o, "numeric")?;
    let first = cx.choose_or_none(o, "caseFirst", &["upper", "lower", "false"])?;
    let asked = match c.loc.word("kn") {
        Some("") => Some(true),
        Some("false") => Some(false),
        _ => None,
    };
    let asked_first = c
        .loc
        .word("kf")
        .and_then(|w| ["upper", "lower", "false"].into_iter().find(|x| *x == w));
    c.numeric = numeric.or(asked).unwrap_or(false);
    c.case_first = first.or(asked_first).unwrap_or("false");
    let kn = asked
        .filter(|a| numeric.is_none_or(|n| n == *a))
        .map(|a| if a { "" } else { "false" });
    let kf = asked_first.filter(|a| first.is_none_or(|f| f == *a));
    c.loc
        .keep(&[("kn", kn.unwrap_or("-")), ("kf", kf.unwrap_or("-"))]);
    c.sensitivity = cx.choose(o, "sensitivity", &["variant", "base", "accent", "case"])?;
    c.no_punctuation = cx.option_bool(o, "ignorePunctuation")?.unwrap_or(false);
    Ok(c)
}
pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(
        intl,
        "Collator",
        0,
        |cx, a| {
            let made = cx.create(a, Intr::CollatorProto, Kind::Ordinary)?;
            let c = read(cx, a.get(0), a.get(1))?;
            cx.intl_fill(made, What::Collator(Box::new(c)));
            Ok(made.into())
        },
        Intr::CollatorProto,
    );
    let p = cx.intr(Intr::CollatorProto);
    cx.accessor(
        p,
        "compare",
        |cx, a| match (a.this.as_object(), cx.intl_data(a.this)) {
            (Some(o), Some(What::Collator(_))) => Ok(cx.intl_bound(o, 2, |cx, a| {
                let x = cx.to_text(a.get(0))?;
                let y = cx.to_text(a.get(1))?;
                cx.reserve((x.len() + y.len()) * 40)?;
                let o = cx.capture(a, 0);
                Ok(Value::int(match cx.intl_data(o) {
                    Some(What::Collator(c)) => compare(&x, &y, c) as i32,
                    _ => 0,
                }))
            })),
            _ => Err(cx.wrong_this(a, "Intl.Collator")),
        },
        None,
    );
    cx.method(p, "resolvedOptions", 0, |cx, a| {
        let c = match cx.intl_data(a.this) {
            Some(What::Collator(c)) => (**c).clone(),
            _ => return Err(cx.wrong_this(a, "Intl.Collator")),
        };
        let v = [
            ("locale", cx.str_value(&c.loc.tag)),
            (
                "usage",
                cx.str_value(if c.search { "search" } else { "sort" }),
            ),
            ("sensitivity", cx.str_value(c.sensitivity)),
            ("ignorePunctuation", c.no_punctuation.into()),
            ("collation", cx.str_value("default")),
            ("numeric", c.numeric.into()),
            ("caseFirst", cx.str_value(c.case_first)),
        ];
        Ok(cx.intl_object(&v))
    });
}
