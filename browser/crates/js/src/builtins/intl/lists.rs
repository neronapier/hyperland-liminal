//! `Intl.PluralRules`, `Intl.ListFormat` and `Intl.RelativeTimeFormat`.
use super::numbers::{Class, Decimal, Digits, Format as NumberFormat};
use super::*;

pub(crate) struct Plural {
    loc: Loc,
    ordinal: bool,
    notation: &'static str,
    compact: &'static str,
    digits: Digits,
}
impl Plural {
    fn select(&self, x: &Decimal) -> &'static str {
        if x.class != Class::Finite {
            return "other";
        }
        let s = self.digits.show(x);
        let last = |n: usize| {
            s.integer[s.integer.len().saturating_sub(n)..]
                .parse::<u32>()
                .unwrap_or(0)
        };
        let whole = s.fraction.bytes().all(|b| b == b'0');
        match (self.loc.lang, self.ordinal) {
            (Lang::En, true) if whole => match (last(1), last(2)) {
                (1, n) if n != 11 => "one",
                (2, n) if n != 12 => "two",
                (3, n) if n != 13 => "few",
                _ => "other",
            },
            (_, true) => "other",
            (Lang::En, _) if s.integer == "1" && s.fraction.is_empty() => "one",
            (Lang::Es, _) if s.value.digits == [1] && s.value.point == 1 => "one",
            // One million «de» things.
            (Lang::Es, _) if s.fraction.is_empty() && self.many(x, &s.integer) => "many",
            _ => "other",
        }
    }
    fn many(&self, x: &Decimal, integer: &str) -> bool {
        if self.notation == "compact" {
            return x.point > 6;
        }
        self.notation == "standard" && integer.len() > 6 && integer.ends_with("000000")
    }
}
fn plural(cx: &mut Cx, a: &Args) -> JsResult<Plural> {
    let mut loc = cx.resolve_locale(a.get(0))?;
    loc.keep(&[]);
    let o = cx.options(a.get(1), true)?;
    cx.matcher(o)?;
    let ordinal = cx.choose(o, "type", &["cardinal", "ordinal"])? == "ordinal";
    let notation = cx.choose(
        o,
        "notation",
        &["standard", "compact", "scientific", "engineering"],
    )?;
    let compact = cx.choose(o, "compactDisplay", &["short", "long"])?;
    let digits = Digits::read(cx, o, 0, 3, notation == "compact")?;
    Ok(Plural {
        loc,
        ordinal,
        notation,
        compact,
        digits,
    })
}

#[derive(Clone)]
pub(crate) struct List {
    loc: Loc,
    kind: &'static str,
    style: &'static str,
}
impl List {
    /// What goes between two, in the middle and before the last one of several.
    fn joints(&self, last: &str) -> (String, String, String) {
        let es = self.loc.lang == Lang::Es;
        let low = last.to_lowercase();
        let word = match (es, self.kind) {
            (false, "conjunction") if self.style == "short" && self.loc.region != "GB" => "&",
            (false, "conjunction") => "and",
            (false, _) => "or",
            // «e» before the sound of an i, and «u» before that of an o.
            (true, "conjunction") => {
                let i =
                    low.starts_with(['i', 'í']) || low.starts_with("hi") || low.starts_with("hí");
                if i && !low.starts_with("hia") && !low.starts_with("hie") && !low.starts_with("io")
                {
                    "e"
                } else {
                    "y"
                }
            }
            (true, _) => {
                let o = low.starts_with(['o', 'ó', '8'])
                    || low.starts_with("ho")
                    || low.starts_with("hó")
                    || low == "11";
                if o { "u" } else { "o" }
            }
        };
        let comma = || ", ".to_string();
        if self.kind == "unit" {
            return match (es, self.style) {
                (_, "narrow") => (" ".into(), " ".into(), " ".into()),
                (true, "long") => (" y ".into(), comma(), " y ".into()),
                (true, _) => (" y ".into(), comma(), comma()),
                _ => (comma(), comma(), comma()),
            };
        }
        if !es && self.style == "narrow" && self.kind == "conjunction" {
            return (comma(), comma(), comma());
        }
        let oxford = !es && matches!(self.loc.region.as_str(), "" | "US" | "CA");
        (
            format!(" {word} "),
            comma(),
            format!("{} {word} ", if oxford { "," } else { "" }),
        )
    }
    fn parts(&self, list: &[String]) -> Parts {
        let mut out: Parts = vec![];
        let n = list.len();
        let (pair, middle, last) = self.joints(list.last().map_or("", |s| s));
        for (i, s) in list.iter().enumerate() {
            if i > 0 {
                let j = if n == 2 {
                    &pair
                } else if i + 1 == n {
                    &last
                } else {
                    &middle
                };
                out.push(("literal", j.clone()));
            }
            out.push(("element", s.clone()));
        }
        out
    }
}
fn list(cx: &mut Cx, a: &Args) -> JsResult<Parts> {
    let f = match cx.intl_data(a.this) {
        Some(What::List(f)) => (**f).clone(),
        _ => return Err(cx.wrong_this(a, "Intl.ListFormat")),
    };
    let mut items = vec![];
    let mut size = 0;
    if !a.get(0).is_undefined() {
        cx.iterate(a.get(0), |cx, v| {
            if !v.is_string() {
                return Err(cx.type_error("Iterable yielded a value which is not a string"));
            }
            let s = cx.to_rust_string(v)?;
            size += s.len() * 4 + 64;
            cx.reserve(size)?;
            items.push(s);
            Ok(true)
        })?;
    }
    Ok(f.parts(&items))
}

#[derive(Clone)]
pub(crate) struct Relative {
    loc: Loc,
    style: &'static str,
    auto: bool,
}
/// Unit; one and many in English, short and narrow; one and many in Spanish, and short.
type Unit = (
    &'static str,
    [&'static str; 2],
    &'static str,
    [&'static str; 2],
    &'static str,
    bool,
);
const UNITS: [Unit; 8] = [
    (
        "second",
        ["sec.", "sec."],
        "s",
        ["segundo", "segundos"],
        "s",
        false,
    ),
    (
        "minute",
        ["min.", "min."],
        "min",
        ["minuto", "minutos"],
        "min",
        false,
    ),
    ("hour", ["hr.", "hr."], "h", ["hora", "horas"], "h", true),
    ("day", ["day", "days"], "d", ["día", "días"], "d", false),
    (
        "week",
        ["wk.", "wk."],
        "w",
        ["semana", "semanas"],
        "sem.",
        true,
    ),
    ("month", ["mo.", "mo."], "mo", ["mes", "meses"], "m", false),
    (
        "quarter",
        ["qtr.", "qtrs."],
        "q",
        ["trimestre", "trimestres"],
        "trim.",
        false,
    ),
    ("year", ["yr.", "yr."], "y", ["año", "años"], "a", false),
];
impl Relative {
    /// `yesterday` and the like.
    fn word(&self, x: f64, u: &Unit) -> Option<String> {
        let es = self.loc.lang == Lang::Es;
        let plain = match (es, u.0, x as i32) {
            _ if x.fract() != 0.0 || x.abs() > 2.0 => return None,
            (false, "second", 0) => "now",
            (true, "second", 0) => "ahora",
            (false, "day", 0) => "today",
            (false, "day", 1) => "tomorrow",
            (false, "day", -1) => "yesterday",
            (true, "day", 0) => "hoy",
            (true, "day", 1) => "mañana",
            (true, "day", -1) => "ayer",
            (true, "day", 2) => "pasado mañana",
            (true, "day", -2) => {
                if self.loc.region == "MX" {
                    "antier"
                } else {
                    "anteayer"
                }
            }
            _ => "",
        };
        if !plain.is_empty() {
            return Some(plain.into());
        }
        let n = x as i32;
        if n != 0 && (n.abs() == 2 || matches!(u.0, "second" | "minute" | "hour")) {
            return None;
        }
        let name = if es || self.style == "long" {
            if es { u.3[0] } else { u.0 }
        } else {
            u.1[0]
        };
        Some(match (es, n) {
            (false, 0) => format!("this {name}"),
            (false, 1) => format!("next {name}"),
            (false, _) => format!("last {name}"),
            (true, 0) => format!("{} {name}", if u.5 { "esta" } else { "este" }),
            (true, 1) => format!("{} {name}", if u.5 { "la próxima" } else { "el próximo" }),
            (true, _) if u.5 => format!("la {name} pasada"),
            (true, _) => format!("el {name} pasado"),
        })
    }
    fn parts(&self, x: f64, u: &Unit) -> Vec<(&'static str, String, &'static str)> {
        if self.auto
            && let Some(w) = self.word(x, u)
        {
            return vec![("literal", w, "")];
        }
        let es = self.loc.lang == Lang::Es;
        let f = NumberFormat::plain(self.loc.clone());
        let d = Decimal::from_f64(x.abs());
        let number = f.parts(&d);
        let one = x.abs() == 1.0;
        let past = x.is_sign_negative();
        let (narrow, long) = (self.style == "narrow", self.style == "long");
        let name = match (es, long) {
            (true, true) => u.3[!one as usize].to_string(),
            (true, false) => u.4.into(),
            (false, true) => format!("{}{}", u.0, if one { "" } else { "s" }),
            (false, false) if narrow => u.2.into(),
            (false, false) => u.1[!one as usize].into(),
        };
        let space = if narrow && !es { "" } else { " " };
        let (before, after) = match (es, past) {
            (false, false) => ("in ", format!("{space}{name}")),
            (false, true) => ("", format!("{space}{name} ago")),
            (true, false) => ("dentro de ", format!(" {name}")),
            (true, true) => ("hace ", format!(" {name}")),
        };
        let mut out = vec![];
        if !before.is_empty() {
            out.push(("literal", before.into(), ""));
        }
        out.extend(number.into_iter().map(|p| (p.0, p.1, u.0)));
        out.push(("literal", after, ""));
        out
    }
}
fn relative(cx: &mut Cx, a: &Args) -> JsResult<Vec<(&'static str, String, &'static str)>> {
    let f = match cx.intl_data(a.this) {
        Some(What::Relative(f)) => (**f).clone(),
        _ => return Err(cx.wrong_this(a, "Intl.RelativeTimeFormat")),
    };
    let x = cx.to_number(a.get(0))?;
    let unit = cx.to_rust_string(a.get(1))?;
    let Some(u) = UNITS
        .iter()
        .find(|u| unit.strip_suffix('s').unwrap_or(&unit) == u.0)
    else {
        return Err(cx.range_error(format!("Invalid unit argument for format() '{unit}'")));
    };
    if !x.is_finite() {
        return Err(cx.range_error("Invalid time value"));
    }
    Ok(f.parts(x, u))
}

pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(
        intl,
        "PluralRules",
        0,
        |cx, a| {
            cx.need_new(a, "Intl.PluralRules")?;
            let made = cx.create(a, Intr::PluralRulesProto, Kind::Ordinary)?;
            let p = plural(cx, a)?;
            cx.intl_fill(made, What::Plural(Box::new(p)));
            Ok(made.into())
        },
        Intr::PluralRulesProto,
    );
    let p = cx.intr(Intr::PluralRulesProto);
    cx.methods(
        p,
        &[
            ("select", 1, |cx, a| {
                if !matches!(cx.intl_data(a.this), Some(What::Plural(_))) {
                    return Err(cx.wrong_this(a, "Intl.PluralRules"));
                }
                let x = cx.intl_number(a.get(0))?;
                let s = match cx.intl_data(a.this) {
                    Some(What::Plural(p)) => p.select(&x),
                    _ => "other",
                };
                Ok(cx.str_value(s))
            }),
            ("selectRange", 2, |cx, a| {
                if !matches!(cx.intl_data(a.this), Some(What::Plural(_))) {
                    return Err(cx.wrong_this(a, "Intl.PluralRules"));
                }
                if a.get(0).is_undefined() || a.get(1).is_undefined() {
                    return Err(cx.type_error("Invalid argument"));
                }
                let x = cx.intl_number(a.get(0))?;
                let y = cx.intl_number(a.get(1))?;
                if x.class == Class::Nan || y.class == Class::Nan {
                    return Err(cx.range_error("Invalid argument"));
                }
                // In both languages the end of the range decides.
                let s = match cx.intl_data(a.this) {
                    Some(What::Plural(p)) if x == y || p.loc.lang == Lang::Es => p.select(&y),
                    _ => "other",
                };
                Ok(cx.str_value(s))
            }),
            ("resolvedOptions", 0, |cx, a| {
                let (tag, kind, notation, compact, digits, es) = match cx.intl_data(a.this) {
                    Some(What::Plural(p)) => {
                        let kind = if p.ordinal { "ordinal" } else { "cardinal" };
                        (
                            p.loc.tag.clone(),
                            kind,
                            p.notation,
                            p.compact,
                            p.digits.clone(),
                            p.loc.lang == Lang::Es,
                        )
                    }
                    _ => return Err(cx.wrong_this(a, "Intl.PluralRules")),
                };
                let mut v = vec![("locale", cx.str_value(&tag)), ("type", cx.str_value(kind))];
                v.push(("notation", cx.str_value(notation)));
                if notation == "compact" {
                    v.push(("compactDisplay", cx.str_value(compact)));
                }
                v.extend(digits.resolved(cx));
                let list: &[&str] = match (es, kind) {
                    (false, "ordinal") => &["few", "one", "two", "other"],
                    (false, _) => &["one", "other"],
                    (true, "ordinal") => &["other"],
                    _ => &["one", "many", "other"],
                };
                let list = list.iter().map(|s| cx.str_value(s)).collect();
                v.push(("pluralCategories", cx.new_array(list).into()));
                v.extend(digits.resolved_rounding(cx));
                Ok(cx.intl_object(&v))
            }),
        ],
    );

    cx.intl_class(
        intl,
        "ListFormat",
        0,
        |cx, a| {
            cx.need_new(a, "Intl.ListFormat")?;
            let made = cx.create(a, Intr::ListFormatProto, Kind::Ordinary)?;
            let mut loc = cx.resolve_locale(a.get(0))?;
            loc.keep(&[]);
            let o = cx.options(a.get(1), false)?;
            cx.matcher(o)?;
            let kind = cx.choose(o, "type", &["conjunction", "disjunction", "unit"])?;
            let style = cx.choose(o, "style", &["long", "short", "narrow"])?;
            cx.intl_fill(made, What::List(Box::new(List { loc, kind, style })));
            Ok(made.into())
        },
        Intr::ListFormatProto,
    );
    let p = cx.intr(Intr::ListFormatProto);
    cx.methods(
        p,
        &[
            ("format", 1, |cx, a| {
                let parts = list(cx, a)?;
                Ok(cx.str_value(&joined(&parts)))
            }),
            ("formatToParts", 1, |cx, a| {
                let parts: Vec<_> = list(cx, a)?.into_iter().map(|p| (p.0, p.1, "")).collect();
                Ok(cx.parts_array(&parts, ""))
            }),
            ("resolvedOptions", 0, |cx, a| {
                let f = match cx.intl_data(a.this) {
                    Some(What::List(f)) => (**f).clone(),
                    _ => return Err(cx.wrong_this(a, "Intl.ListFormat")),
                };
                let v = [
                    ("locale", cx.str_value(&f.loc.tag)),
                    ("type", cx.str_value(f.kind)),
                    ("style", cx.str_value(f.style)),
                ];
                Ok(cx.intl_object(&v))
            }),
        ],
    );

    cx.intl_class(
        intl,
        "RelativeTimeFormat",
        0,
        |cx, a| {
            cx.need_new(a, "Intl.RelativeTimeFormat")?;
            let made = cx.create(a, Intr::RelativeTimeFormatProto, Kind::Ordinary)?;
            let mut loc = cx.resolve_locale(a.get(0))?;
            let o = cx.options(a.get(1), true)?;
            cx.matcher(o)?;
            cx.typed_option(o, "numberingSystem")?;
            loc.keep(&[("nu", "latn")]);
            let style = cx.choose(o, "style", &["long", "short", "narrow"])?;
            let auto = cx.choose(o, "numeric", &["always", "auto"])? == "auto";
            cx.intl_fill(
                made,
                What::Relative(Box::new(Relative { loc, style, auto })),
            );
            Ok(made.into())
        },
        Intr::RelativeTimeFormatProto,
    );
    let p = cx.intr(Intr::RelativeTimeFormatProto);
    cx.methods(
        p,
        &[
            ("format", 2, |cx, a| {
                let s: String = relative(cx, a)?.into_iter().map(|p| p.1).collect();
                Ok(cx.str_value(&s))
            }),
            ("formatToParts", 2, |cx, a| {
                let parts = relative(cx, a)?;
                Ok(cx.parts_array(&parts, "unit"))
            }),
            ("resolvedOptions", 0, |cx, a| {
                let f = match cx.intl_data(a.this) {
                    Some(What::Relative(f)) => (**f).clone(),
                    _ => return Err(cx.wrong_this(a, "Intl.RelativeTimeFormat")),
                };
                let v = [
                    ("locale", cx.str_value(&f.loc.tag)),
                    ("style", cx.str_value(f.style)),
                    (
                        "numeric",
                        cx.str_value(if f.auto { "auto" } else { "always" }),
                    ),
                    ("numberingSystem", cx.str_value("latn")),
                ];
                Ok(cx.intl_object(&v))
            }),
        ],
    );
}
