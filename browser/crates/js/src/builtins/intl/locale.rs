//! Language tags: their form, their canonical spelling and which ones this engine really speaks.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Lang {
    En,
    Es,
}
/// A locale that has been resolved: a language with data and its region.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Loc {
    pub tag: String,
    pub lang: Lang,
    pub region: String,
    /// The keywords of `-u-` that were asked for.
    pub words: Vec<(String, String)>,
}
impl Loc {
    /// Spanish of America, which writes numbers and dates in its own way.
    pub fn latin(&self) -> bool {
        self.lang == Lang::Es && !matches!(self.region.as_str(), "" | "ES")
    }
    /// Leaves in the tag the keywords that have been obeyed: those of the list that were asked with that value.
    pub fn keep(&mut self, list: &[(&str, &str)]) {
        let kept: Vec<String> = self
            .words
            .iter()
            .filter(|(k, v)| list.iter().any(|x| x == &(k.as_str(), v.as_str())))
            .map(|(k, v)| {
                if v.is_empty() {
                    format!("-{k}")
                } else {
                    format!("-{k}-{v}")
                }
            })
            .collect();
        if !kept.is_empty() {
            self.tag += "-u";
            self.tag += &kept.concat();
        }
    }
    pub fn word(&self, key: &str) -> Option<&str> {
        self.words.iter().find(|w| w.0 == key).map(|w| w.1.as_str())
    }
}

const EN: &str = "US GB AU CA IN IE NZ ZA";
const ES: &str = "ES MX PE AR CO CL US 419 EC BO UY PY VE CR GT HN SV NI PA DO PR CU";

#[derive(Clone, Default, Debug)]
pub(crate) struct Tag {
    pub language: String,
    pub script: String,
    pub region: String,
    pub variants: Vec<String>,
    /// The extensions other than `-u-`, each with its letter in front.
    pub others: Vec<String>,
    pub attributes: Vec<String>,
    pub words: Vec<(String, String)>,
    pub private: String,
}

fn alpha(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphabetic())
}
fn digit(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}
fn is_variant(s: &str) -> bool {
    (5..=8).contains(&s.len()) || s.len() == 4 && s.as_bytes()[0].is_ascii_digit()
}

impl Tag {
    /// Nothing if the text is not a well-formed tag.
    pub fn parse(text: &str) -> Option<Tag> {
        if text.is_empty() || text.len() > 512 {
            return None;
        }
        let low = text.to_ascii_lowercase();
        let parts: Vec<&str> = low.split('-').collect();
        if parts
            .iter()
            .any(|p| p.is_empty() || p.len() > 8 || !p.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return None;
        }
        let mut t = Tag::default();
        let mut i = 1;
        let first = parts[0];
        if !alpha(first) || !matches!(first.len(), 2 | 3 | 5..=8) {
            return None;
        }
        t.language = first.into();
        let at = |i: usize| parts.get(i).copied().unwrap_or_default();
        if at(i).len() == 4 && alpha(at(i)) {
            t.script = title(at(i));
            i += 1;
        }
        if at(i).len() == 2 && alpha(at(i)) || at(i).len() == 3 && digit(at(i)) {
            t.region = at(i).to_ascii_uppercase();
            i += 1;
        }
        while is_variant(at(i)) {
            if t.variants.iter().any(|v| v == at(i)) {
                return None;
            }
            t.variants.push(at(i).into());
            i += 1;
        }
        t.variants.sort();
        let mut seen = String::new();
        while i < parts.len() {
            let s = at(i);
            if s.len() != 1 || seen.contains(s) {
                return None;
            }
            seen += s;
            i += 1;
            let start = i;
            if s == "x" {
                if start == parts.len() {
                    return None;
                }
                t.private = format!("x-{}", parts[start..].join("-"));
                break;
            }
            while at(i).len() > 1 {
                i += 1;
            }
            if i == start {
                return None;
            }
            match s {
                "u" => {
                    let bad = |p: &&str| p.len() == 2 && p.as_bytes()[1].is_ascii_digit();
                    if parts[start..i].iter().any(bad) {
                        return None;
                    }
                    t.unicode(&parts[start..i]);
                }
                "t" => t
                    .others
                    .push(format!("t-{}", transformed(&parts[start..i])?)),
                _ => t.others.push(format!("{s}-{}", parts[start..i].join("-"))),
            }
        }
        t.others.sort();
        t.modernise();
        Some(t)
    }
    fn unicode(&mut self, parts: &[&str]) {
        let mut i = 0;
        while i < parts.len() && parts[i].len() > 2 {
            if !self.attributes.iter().any(|a| a == parts[i]) {
                self.attributes.push(parts[i].into());
            }
            i += 1;
        }
        self.attributes.sort();
        while i < parts.len() {
            let key = parts[i];
            i += 1;
            let start = i;
            while i < parts.len() && parts[i].len() > 2 {
                i += 1;
            }
            let mut value = parts[start..i].join("-");
            let yes = value == "yes" || value.is_empty();
            if value == "true" || yes && ["kb", "kc", "kh", "kk", "kn"].contains(&key) {
                value.clear();
            }
            value = match (key, value.as_str()) {
                ("ca", "gregorian") => "gregory".into(),
                ("ca", "ethiopic-amete-alem") => "ethioaa".into(),
                ("ca", "islamicc") => "islamic-civil".into(),
                ("ks", "primary") => "level1".into(),
                ("ks", "tertiary") => "level3".into(),
                ("ms", "imperial") => "uksystem".into(),
                ("tz", "cnckg") => "cnsha".into(),
                ("tz", "eire") => "iedub".into(),
                ("tz", "est") => "papty".into(),
                ("tz", "gmt0") => "gmt".into(),
                ("tz", "uct" | "zulu") => "utc".into(),
                _ => value,
            };
            if !self.words.iter().any(|w| w.0 == key) {
                self.words.push((key.into(), value));
            }
        }
        self.words.sort();
    }
    /// The old names that the registry has replaced, of which only the usual ones are known.
    fn modernise(&mut self) {
        let new = match self.language.as_str() {
            "iw" => "he",
            "in" => "id",
            "ji" => "yi",
            "jw" => "jv",
            "mo" => "ro",
            "tl" => "fil",
            "cmn" => "zh",
            "no" if self.variants.iter().any(|v| v == "nynorsk") => "nn",
            "sh" => {
                if self.script.is_empty() {
                    self.script = "Latn".into();
                }
                "sr"
            }
            "cnr" => {
                if self.region.is_empty() {
                    self.region = "ME".into();
                }
                "sr"
            }
            _ => "",
        };
        if !new.is_empty() {
            self.language = new.into();
        }
        let new = match self.region.as_str() {
            "BU" => "MM",
            "DD" => "DE",
            "FX" => "FR",
            "TP" => "TL",
            "YD" => "YE",
            "ZR" => "CD",
            "UK" => "GB",
            "554" => "NZ",
            "840" => "US",
            "724" => "ES",
            "604" => "PE",
            "SU" => "RU",
            _ => "",
        };
        if !new.is_empty() {
            self.region = new.into();
        }
    }
    pub fn base(&self) -> String {
        let mut s = self.language.clone();
        for p in [&self.script, &self.region]
            .into_iter()
            .filter(|p| !p.is_empty())
            .chain(&self.variants)
        {
            s += "-";
            s += p;
        }
        s
    }
    pub fn full(&self) -> String {
        let mut all = self.others.clone();
        if !self.words.is_empty() || !self.attributes.is_empty() {
            let mut u = "u".to_string();
            self.attributes.iter().for_each(|a| u += &format!("-{a}"));
            for (k, v) in &self.words {
                u += &if v.is_empty() {
                    format!("-{k}")
                } else {
                    format!("-{k}-{v}")
                };
            }
            all.push(u);
        }
        all.sort();
        if !self.private.is_empty() {
            all.push(self.private.clone());
        }
        all.iter().fold(self.base(), |s, e| s + "-" + e)
    }
    pub fn resolve(&self) -> Option<Loc> {
        let (lang, regions) = match self.language.as_str() {
            "en" => (Lang::En, EN),
            "es" => (Lang::Es, ES),
            _ => return None,
        };
        if !matches!(self.script.as_str(), "" | "Latn") {
            return None;
        }
        let known = !self.region.is_empty()
            && self.script.is_empty()
            && regions.split(' ').any(|r| r == self.region);
        let region = if known {
            self.region.clone()
        } else {
            String::new()
        };
        let tag = if known {
            format!("{}-{region}", self.language)
        } else {
            self.language.clone()
        };
        Some(Loc {
            tag,
            lang,
            region,
            words: self.words.clone(),
        })
    }
    /// With the script and the region that go without saying, for the languages that are known here.
    pub fn maximize(&mut self) {
        let likely = LIKELY.iter().find(|l| l.0 == self.language);
        if let Some((_, script, region)) = likely {
            if self.script.is_empty() {
                self.script = (*script).into();
            }
            if self.region.is_empty() {
                self.region = (*region).into();
            }
        }
    }
    pub fn minimize(&mut self) {
        self.maximize();
        let max = (self.script.clone(), self.region.clone());
        for (script, region) in [("", ""), ("", max.1.as_str()), (max.0.as_str(), "")] {
            let mut t = Tag {
                language: self.language.clone(),
                script: script.into(),
                region: region.into(),
                ..Tag::default()
            };
            t.maximize();
            if (&t.script, &t.region) == (&max.0, &max.1) {
                (self.script, self.region) = (script.into(), region.into());
                return;
            }
        }
    }
}
/// From CLDR, the languages with most speakers on the web.
const LIKELY: [(&str, &str, &str); 44] = [
    ("aa", "Latn", "ET"),
    ("af", "Latn", "ZA"),
    ("ar", "Arab", "EG"),
    ("ay", "Latn", "BO"),
    ("bg", "Cyrl", "BG"),
    ("bn", "Beng", "BD"),
    ("ca", "Latn", "ES"),
    ("cs", "Latn", "CZ"),
    ("da", "Latn", "DK"),
    ("de", "Latn", "DE"),
    ("el", "Grek", "GR"),
    ("en", "Latn", "US"),
    ("es", "Latn", "ES"),
    ("et", "Latn", "EE"),
    ("eu", "Latn", "ES"),
    ("fa", "Arab", "IR"),
    ("fi", "Latn", "FI"),
    ("fil", "Latn", "PH"),
    ("fr", "Latn", "FR"),
    ("gl", "Latn", "ES"),
    ("he", "Hebr", "IL"),
    ("hi", "Deva", "IN"),
    ("hr", "Latn", "HR"),
    ("hu", "Latn", "HU"),
    ("id", "Latn", "ID"),
    ("it", "Latn", "IT"),
    ("ja", "Jpan", "JP"),
    ("ko", "Kore", "KR"),
    ("lt", "Latn", "LT"),
    ("lv", "Latn", "LV"),
    ("nl", "Latn", "NL"),
    ("pl", "Latn", "PL"),
    ("pt", "Latn", "BR"),
    ("qu", "Latn", "PE"),
    ("ro", "Latn", "RO"),
    ("ru", "Cyrl", "RU"),
    ("sk", "Latn", "SK"),
    ("sr", "Cyrl", "RS"),
    ("sv", "Latn", "SE"),
    ("th", "Thai", "TH"),
    ("tr", "Latn", "TR"),
    ("uk", "Cyrl", "UA"),
    ("vi", "Latn", "VN"),
    ("zh", "Hans", "CN"),
];
fn title(s: &str) -> String {
    let mut s = s.to_string();
    s[..1].make_ascii_uppercase();
    s
}
/// The content of `-t-`: a language and fields such as `m0-true`.
fn transformed(parts: &[&str]) -> Option<String> {
    let is_key = |p: &str| {
        p.len() == 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1].is_ascii_digit()
    };
    let n = parts.iter().position(|p| is_key(p)).unwrap_or(parts.len());
    let mut out = vec![];
    if n > 0 {
        let t = Tag::parse(&parts[..n].join("-"))?;
        out.push(t.base().to_ascii_lowercase());
    }
    let mut fields: Vec<String> = vec![];
    let mut i = n;
    while i < parts.len() {
        if !is_key(parts[i]) || parts.get(i + 1).is_none_or(|p| p.len() < 3) {
            return None;
        }
        let start = i;
        i += 1;
        while i < parts.len() && parts[i].len() > 2 {
            i += 1;
        }
        fields.push(parts[start..i].join("-"));
    }
    fields.sort();
    out.extend(fields);
    Some(out.join("-"))
}

impl Cx {
    /// CanonicalizeLocaleList.
    pub(super) fn locale_list(&mut self, v: Value) -> JsResult<Vec<Tag>> {
        if v.is_undefined() {
            return Ok(vec![]);
        }
        if v.is_string() {
            return self.locale_tag(v).map(|t| vec![t]);
        }
        if let Some(t) = self.locale_of(v) {
            return Ok(vec![t]);
        }
        let o = self.to_object(v)?;
        self.root(o);
        let mut out: Vec<Tag> = vec![];
        for i in 0..self.length_of(o)? {
            self.poll()?;
            let key = self.index_key(i);
            if !self.has_property(o, key)? {
                continue;
            }
            let v = self.get(o, key)?;
            if !v.is_string() && !v.is_object() {
                return Err(self.type_error("Incorrect locale information provided"));
            }
            let t = match self.locale_of(v) {
                Some(t) => t,
                None => self.locale_tag(v)?,
            };
            if !out.iter().any(|x| x.full() == t.full()) {
                out.push(t);
            }
        }
        Ok(out)
    }
    fn locale_of(&self, v: Value) -> Option<Tag> {
        match self.kind_of(v) {
            Kind::Intl(d) => match &d.what {
                What::Locale(t) => Some((**t).clone()),
                _ => None,
            },
            _ => None,
        }
    }
    pub(super) fn locale_tag(&mut self, v: Value) -> JsResult<Tag> {
        let s = self.to_rust_string(v)?;
        match Tag::parse(&s) {
            Some(t) => Ok(t),
            None => Err(self.range_error(format!("Incorrect locale information provided: {s}"))),
        }
    }
    /// The first of the list that this engine speaks, or that of the user.
    pub(super) fn resolve_locale(&mut self, v: Value) -> JsResult<Loc> {
        let list = self.locale_list(v)?;
        Ok(list
            .iter()
            .find_map(Tag::resolve)
            .unwrap_or_else(|| self.default_locale()))
    }
    pub(super) fn default_locale(&self) -> Loc {
        Tag::parse(&self.locale)
            .and_then(|t| t.resolve())
            .unwrap_or_else(|| Loc {
                tag: "en-US".into(),
                lang: Lang::En,
                region: "US".into(),
                words: vec![],
            })
    }
}
/// Whether the case of the letters has to follow the rules of Turkish, with its two i.
pub(crate) fn dotted(cx: &mut Cx, locales: Value) -> JsResult<bool> {
    let list = cx.locale_list(locales)?;
    Ok(list
        .first()
        .is_some_and(|t| matches!(t.language.as_str(), "tr" | "az")))
}
pub(super) fn supported(cx: &mut Cx, a: &Args) -> JsResult {
    let list = cx.locale_list(a.get(0))?;
    let o = cx.options(a.get(1), true)?;
    cx.matcher(o)?;
    let list: Vec<Value> = list
        .iter()
        .filter(|t| t.resolve().is_some())
        .map(|t| cx.str_value(&t.full()))
        .collect();
    Ok(cx.new_array(list).into())
}

// --- `Intl.Locale`.
pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(intl, "Locale", 1, locale, Intr::LocaleProto);
    let p = cx.intr(Intr::LocaleProto);
    cx.methods(
        p,
        &[
            ("toString", 0, |cx, a| {
                this(cx, a).map(|t| t.full()).map(|s| cx.str_value(&s))
            }),
            ("maximize", 0, |cx, a| {
                let mut t = this(cx, a)?;
                t.maximize();
                Ok(make(cx, t))
            }),
            ("minimize", 0, |cx, a| {
                let mut t = this(cx, a)?;
                t.minimize();
                Ok(make(cx, t))
            }),
        ],
    );
    macro_rules! words {
        ($($name:literal $key:literal),*) => { [$(($name, (|cx, a| {
            let t = this(cx, a)?;
            Ok(match t.words.iter().find(|w| w.0 == $key) {
                Some(w) => cx.str_value(&w.1),
                None => Value::UNDEFINED,
            })
        }) as NativeFn)),*] };
    }
    cx.getters(p, &words!["calendar" "ca", "caseFirst" "kf", "collation" "co", "firstDayOfWeek" "fw", "hourCycle" "hc", "numberingSystem" "nu"]);
    fn part(cx: &mut Cx, s: String) -> JsResult {
        Ok(if s.is_empty() {
            Value::UNDEFINED
        } else {
            cx.str_value(&s)
        })
    }
    cx.getters(
        p,
        &[
            ("baseName", |cx, a| {
                this(cx, a).and_then(|t| part(cx, t.base()))
            }),
            ("language", |cx, a| {
                this(cx, a).and_then(|t| part(cx, t.language))
            }),
            ("script", |cx, a| {
                this(cx, a).and_then(|t| part(cx, t.script))
            }),
            ("region", |cx, a| {
                this(cx, a).and_then(|t| part(cx, t.region))
            }),
            ("variants", |cx, a| {
                this(cx, a).and_then(|t| part(cx, t.variants.join("-")))
            }),
            ("numeric", |cx, a| {
                Ok(this(cx, a)?
                    .words
                    .iter()
                    .any(|w| w.0 == "kn" && w.1.is_empty())
                    .into())
            }),
        ],
    );
}
fn this(cx: &mut Cx, a: &Args) -> JsResult<Tag> {
    match cx.locale_of(a.this) {
        Some(t) => Ok(t),
        None => Err(cx.wrong_this(a, "Intl.Locale")),
    }
}
fn make(cx: &mut Cx, t: Tag) -> Value {
    cx.new_intr(
        Intr::LocaleProto,
        Kind::Intl(Box::new(Data {
            what: What::Locale(Box::new(t)),
            bound: Value::UNDEFINED,
        })),
    )
    .into()
}
pub(super) fn is_type(s: &str) -> bool {
    !s.is_empty()
        && s.split('-')
            .all(|p| (3..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}
fn locale(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Intl.Locale")?;
    let v = a.get(0);
    if !v.is_string() && !v.is_object() {
        return Err(
            cx.type_error("First argument to Intl.Locale constructor can't be empty or missing")
        );
    }
    let made = cx.create(a, Intr::LocaleProto, Kind::Ordinary)?;
    let mut t = match cx.locale_of(v) {
        Some(t) => t,
        None => cx.locale_tag(v)?,
    };
    let o = cx.options(a.get(1), false)?;
    let bad =
        |cx: &mut Cx, name: &str| cx.range_error(format!("Incorrect {name} information provided"));
    for (name, fine) in [
        (
            "language",
            (|s| matches!(s.len(), 2 | 3 | 5..=8) && alpha(s)) as fn(&str) -> bool,
        ),
        ("script", |s| s.len() == 4 && alpha(s)),
        ("region", |s| {
            s.len() == 2 && alpha(s) || s.len() == 3 && digit(s)
        }),
    ] {
        if let Some(s) = cx.option(o, name, &[])? {
            if !fine(&s) {
                return Err(bad(cx, name));
            }
            match name {
                "language" => t.language = s.to_ascii_lowercase(),
                "script" => t.script = title(&s.to_ascii_lowercase()),
                _ => t.region = s.to_ascii_uppercase(),
            }
        }
    }
    if let Some(s) = cx.option(o, "variants", &[])? {
        let list: Vec<String> = s.to_ascii_lowercase().split('-').map(Into::into).collect();
        let twice = list.iter().enumerate().any(|(i, v)| list[..i].contains(v));
        if twice
            || !list
                .iter()
                .all(|v| is_variant(v) && v.bytes().all(|b| b.is_ascii_alphanumeric()))
        {
            return Err(bad(cx, "variants"));
        }
        t.variants = list;
        t.variants.sort();
    }
    let mut words = vec![];
    for (name, key, list) in [
        ("calendar", "ca", &[][..]),
        ("collation", "co", &[]),
        ("firstDayOfWeek", "fw", &[]),
        ("hourCycle", "hc", &["h11", "h12", "h23", "h24"]),
        ("caseFirst", "kf", &["upper", "lower", "false"]),
        ("numeric", "kn", &[]),
        ("numberingSystem", "nu", &[]),
    ] {
        if name == "numeric" {
            if let Some(b) = cx.option_bool(o, name)? {
                words.push((key, if b { String::new() } else { "false".into() }));
            }
            continue;
        }
        if let Some(mut s) = cx.option(o, name, list)? {
            if key == "fw" {
                let days = ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sun"];
                if let Some(d) = s.parse::<usize>().ok().and_then(|n| days.get(n)) {
                    s = (*d).into();
                }
            }
            if !is_type(&s) {
                return Err(bad(cx, name));
            }
            words.push((key, s.to_ascii_lowercase()));
        }
    }
    for (k, v) in words {
        t.words.retain(|w| w.0 != k);
        // Through the parser, which knows the canonical names.
        let mut one = Tag::default();
        one.unicode(
            &[
                &[k][..],
                &v.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>(),
            ]
            .concat(),
        );
        t.words.append(&mut one.words);
    }
    t.words.sort();
    t.modernise();
    cx.om(made).kind = Kind::Intl(Box::new(Data {
        what: What::Locale(Box::new(t)),
        bound: Value::UNDEFINED,
    }));
    Ok(made.into())
}
