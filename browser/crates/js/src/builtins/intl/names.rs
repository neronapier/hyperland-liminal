//! `Intl.DisplayNames`: how languages and countries are called.
use super::*;
use std::{collections::HashMap, sync::OnceLock};

#[derive(Clone)]
pub(crate) struct Names {
    loc: Loc,
    /// The language that was asked for, although there is no data of it: it knows how to say its own name.
    own: String,
    kind: &'static str,
    style: &'static str,
    fallback: &'static str,
    dialect: &'static str,
}

const KINDS: [&str; 6] = [
    "language",
    "region",
    "script",
    "currency",
    "calendar",
    "dateTimeField",
];

/// By `l|es` and `r|PE`: in English, in Spanish and in itself.
fn known(kind: char, code: &str) -> Option<&'static [&'static str]> {
    static ALL: OnceLock<HashMap<String, Vec<&'static str>>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        include_str!("names.txt")
            .lines()
            .filter_map(|l| {
                let mut p = l.split('|');
                let key = p.next()?.to_string() + p.next()?;
                Some((key, p.collect()))
            })
            .collect()
    });
    all.get(&format!("{kind}{code}")).map(Vec::as_slice)
}

impl Names {
    fn of(&self, kind: char, code: &str) -> Option<&'static str> {
        let all = known(kind, code)?;
        let own = (kind == 'l' && self.own == code)
            .then(|| all.get(2))
            .flatten();
        let n = usize::from(self.loc.lang == Lang::Es);
        own.filter(|o| !o.is_empty())
            .or_else(|| all.get(n))
            .copied()
    }

    /// The code as it has to be written, and its name; `None` if it is not a code.
    fn name(&self, code: &str) -> Option<(String, Option<String>)> {
        let letters = |n: std::ops::RangeInclusive<usize>| {
            n.contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphabetic())
        };
        Some(match self.kind {
            "language" => {
                let t = Tag::parse(code).filter(|t| t.words.is_empty() && t.private.is_empty())?;
                let name = self.of('l', &t.language).map(|l| {
                    let of = self.of('r', &t.region);
                    let more: Vec<&str> = [t.script.as_str(), of.unwrap_or(&t.region)]
                        .into_iter()
                        .filter(|p| !p.is_empty())
                        .collect();
                    if more.is_empty() {
                        l.to_string()
                    } else {
                        format!("{l} ({})", more.join(", "))
                    }
                });
                (t.base(), name)
            }
            "region" => {
                let number = code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit());
                (letters(2..=2) || number).then_some(())?;
                let code = code.to_ascii_uppercase();
                let name = self.of('r', &code).map(str::to_string);
                (code, name)
            }
            "script" => {
                letters(4..=4).then_some(())?;
                let (a, b) = code.split_at(1);
                (a.to_ascii_uppercase() + &b.to_ascii_lowercase(), None)
            }
            "currency" => {
                letters(3..=3).then_some(())?;
                (code.to_ascii_uppercase(), None)
            }
            "calendar" => {
                locale::is_type(code).then_some(())?;
                (code.to_ascii_lowercase(), None)
            }
            _ => {
                const FIELDS: [&str; 12] = [
                    "era",
                    "year",
                    "quarter",
                    "month",
                    "weekOfYear",
                    "weekday",
                    "day",
                    "dayPeriod",
                    "hour",
                    "minute",
                    "second",
                    "timeZoneName",
                ];
                FIELDS.contains(&code).then_some(())?;
                (code.to_string(), None)
            }
        })
    }
}

fn this(cx: &mut Cx, a: &Args) -> JsResult<Names> {
    match cx.intl_data(a.this) {
        Some(What::Names(f)) => Ok((**f).clone()),
        _ => Err(cx.wrong_this(a, "Intl.DisplayNames")),
    }
}

pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(
        intl,
        "DisplayNames",
        2,
        |cx, a| {
            cx.need_new(a, "Intl.DisplayNames")?;
            let made = cx.create(a, Intr::DisplayNamesProto, Kind::Ordinary)?;
            let own = cx.locale_list(a.get(0))?;
            let own = own.first().map(|t| t.language.clone()).unwrap_or_default();
            let mut loc = cx.resolve_locale(a.get(0))?;
            loc.keep(&[]);
            if a.get(1).is_undefined() {
                return Err(cx.type_error("Intl.DisplayNames needs options"));
            }
            let o = cx.options(a.get(1), false)?;
            cx.matcher(o)?;
            let style = cx.choose(o, "style", &["long", "short", "narrow"])?;
            // It has no default: it has to be said.
            let mut all = vec![""];
            all.extend(KINDS);
            let kind = cx.choose(o, "type", &all)?;
            if kind.is_empty() {
                return Err(cx.type_error("Intl.DisplayNames needs a type"));
            }
            let fallback = cx.choose(o, "fallback", &["code", "none"])?;
            let dialect = cx.choose(o, "languageDisplay", &["dialect", "standard"])?;
            let names = Names {
                loc,
                own,
                kind,
                style,
                fallback,
                dialect,
            };
            cx.intl_fill(made, What::Names(Box::new(names)));
            Ok(made.into())
        },
        Intr::DisplayNamesProto,
    );
    let p = cx.intr(Intr::DisplayNamesProto);
    cx.methods(
        p,
        &[
            ("of", 1, |cx, a| {
                let f = this(cx, a)?;
                let code = cx.to_rust_string(a.get(0))?;
                Ok(match f.name(&code) {
                    None => return Err(cx.range_error("Invalid code for Intl.DisplayNames")),
                    Some((_, Some(name))) => cx.str_value(&name),
                    Some((code, None)) if f.fallback == "code" => cx.str_value(&code),
                    Some(_) => Value::UNDEFINED,
                })
            }),
            ("resolvedOptions", 0, |cx, a| {
                let f = this(cx, a)?;
                let mut v = vec![
                    ("locale", cx.str_value(&f.loc.tag)),
                    ("style", cx.str_value(f.style)),
                    ("type", cx.str_value(f.kind)),
                    ("fallback", cx.str_value(f.fallback)),
                ];
                if f.kind == "language" {
                    v.push(("languageDisplay", cx.str_value(f.dialect)));
                }
                Ok(cx.intl_object(&v))
            }),
        ],
    );
}
