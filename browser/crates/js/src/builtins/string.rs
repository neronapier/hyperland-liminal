//! `String`.
use super::regexp::{Match, is_regexp, substitute};
use super::*;
use crate::convert::trim;
use crate::text::{Builder, Text};
use unicode_normalization::UnicodeNormalization;

impl Cx {
    pub(crate) fn init_string(&mut self) {
        let p = self.intr(Intr::StringProto);
        self.om(p).kind = Kind::Primitive(atom::empty.into());
        self.om(p).flags |= EXOTIC;
        let c = self.constructor("String", 1, string, Intr::StringProto);
        self.methods(
            c,
            &[
                ("fromCharCode", 1, from_char_code),
                ("fromCodePoint", 1, from_code_point),
                ("raw", 1, raw),
            ],
        );
        self.methods(
            p,
            &[
                ("at", 1, |cx, a| {
                    let t = this_text(cx, a)?;
                    let i = cx.to_integer(a.get(0))?;
                    let i = if i < 0.0 { i + t.len() as f64 } else { i };
                    Ok(unit_at(cx, &t, i).unwrap_or_default())
                }),
                ("charAt", 1, |cx, a| {
                    let t = this_text(cx, a)?;
                    let i = cx.to_integer(a.get(0))?;
                    Ok(unit_at(cx, &t, i).unwrap_or(atom::empty.into()))
                }),
                ("charCodeAt", 1, |cx, a| {
                    if let (Some(s), Some(i)) = (a.this.as_string(), a.get(0).as_int()) {
                        // Without copying the text, not even its count.
                        return Ok(
                            match usize::try_from(i).ok().and_then(|i| cx.heap.text(s).get(i)) {
                                Some(c) => Value::int(c as i32),
                                None => Value::double(f64::NAN),
                            },
                        );
                    }
                    let t = this_text(cx, a)?;
                    let i = cx.to_integer(a.get(0))?;
                    Ok(position(&t, i)
                        .map_or(Value::double(f64::NAN), |i| Value::int(t.at(i) as i32)))
                }),
                ("codePointAt", 1, |cx, a| {
                    let t = this_text(cx, a)?;
                    let i = cx.to_integer(a.get(0))?;
                    Ok(
                        position(&t, i)
                            .map_or(Value::UNDEFINED, |i| Value::from(t.code_point(i).0)),
                    )
                }),
                ("concat", 1, |cx, a| {
                    let mut s = this_string(cx, a)?;
                    for &v in a.slice() {
                        let v = cx.to_string(v)?;
                        s = cx.concat(s, v)?;
                        cx.root(s);
                    }
                    Ok(s.into())
                }),
                ("endsWith", 1, |cx, a| {
                    let (t, x) = with_text(cx, a)?;
                    let end = if a.get(1).is_undefined() {
                        t.len() as f64
                    } else {
                        cx.to_integer(a.get(1))?
                    };
                    let end = end.clamp(0.0, t.len() as f64) as usize;
                    Ok((x.len() <= end && t.starts_at(&x, end - x.len())).into())
                }),
                ("includes", 1, |cx, a| {
                    let (t, x) = with_text(cx, a)?;
                    let from = cx.to_integer(a.get(1))?.clamp(0.0, t.len() as f64) as usize;
                    Ok(t.index_of(&x, from).is_some().into())
                }),
                ("startsWith", 1, |cx, a| {
                    let (t, x) = with_text(cx, a)?;
                    let from = cx.to_integer(a.get(1))?.clamp(0.0, t.len() as f64) as usize;
                    Ok(t.starts_at(&x, from).into())
                }),
                ("indexOf", 1, |cx, a| {
                    let t = this_text(cx, a)?;
                    let x = cx.to_text(a.get(0))?;
                    let from = cx.to_integer(a.get(1))?.clamp(0.0, t.len() as f64) as usize;
                    Ok(t.index_of(&x, from).map_or(Value::int(-1), Value::from))
                }),
                ("lastIndexOf", 1, |cx, a| {
                    let t = this_text(cx, a)?;
                    let x = cx.to_text(a.get(0))?;
                    let n = cx.to_number(a.get(1))?;
                    let Some(max) = t.len().checked_sub(x.len()) else {
                        return Ok(Value::int(-1));
                    };
                    let from = if n.is_nan() {
                        max
                    } else {
                        n.trunc().clamp(0.0, max as f64) as usize
                    };
                    for i in (0..=from).rev() {
                        cx.poll()?;
                        if t.starts_at(&x, i) {
                            return Ok(Value::from(i));
                        }
                    }
                    Ok(Value::int(-1))
                }),
                ("isWellFormed", 0, |cx, a| {
                    let t = this_text(cx, a)?;
                    Ok((!t.code_points().any(|c| (0xD800..0xE000).contains(&c))).into())
                }),
                ("toWellFormed", 0, |cx, a| {
                    let t = this_text(cx, a)?;
                    if matches!(t, Text::L(_)) {
                        return Ok(cx.text_value(t));
                    }
                    let mut out = Builder::default();
                    t.code_points().for_each(|c| {
                        out.code_point(if (0xD800..0xE000).contains(&c) {
                            0xFFFD
                        } else {
                            c
                        })
                    });
                    Ok(cx.text_value(out.finish()))
                }),
                ("localeCompare", 1, |cx, a| {
                    let t = this_text(cx, a)?;
                    let x = cx.to_text(a.get(0))?;
                    super::intl::collate(cx, &t, &x, a).map(|o| Value::int(o as i32))
                }),
                ("match", 1, |cx, a| by_symbol(cx, a, sym::match_, None)),
                ("matchAll", 1, |cx, a| {
                    if a.get(0).is_object() && !a.this.is_nullish() && is_regexp(cx, a.get(0))? {
                        need_global(cx, a.get(0), "matchAll")?;
                    }
                    by_symbol(cx, a, sym::match_all, Some("g"))
                }),
                ("search", 1, |cx, a| by_symbol(cx, a, sym::search, None)),
                ("normalize", 0, normalize),
                ("padEnd", 1, |cx, a| pad(cx, a, false)),
                ("padStart", 1, |cx, a| pad(cx, a, true)),
                ("repeat", 1, repeat),
                ("replace", 2, |cx, a| replace(cx, a, false)),
                ("replaceAll", 2, |cx, a| replace(cx, a, true)),
                ("slice", 2, |cx, a| {
                    let t = this_text(cx, a)?;
                    let n = t.len() as u64;
                    let from = cx.to_relative(a.get(0), n, 0)?;
                    let to = cx.to_relative(a.get(1), n, n)?;
                    Ok(cx.text_value(t.slice(from as usize, to.max(from) as usize)))
                }),
                ("split", 2, split),
                ("substring", 2, |cx, a| {
                    let t = this_text(cx, a)?;
                    let n = t.len() as f64;
                    let from = cx.to_integer(a.get(0))?.clamp(0.0, n) as usize;
                    let to = if a.get(1).is_undefined() {
                        n
                    } else {
                        cx.to_integer(a.get(1))?.clamp(0.0, n)
                    } as usize;
                    Ok(cx.text_value(t.slice(from.min(to), from.max(to))))
                }),
                ("substr", 2, |cx, a| {
                    let t = this_text(cx, a)?;
                    let n = t.len() as u64;
                    let from = cx.to_relative(a.get(0), n, 0)?;
                    let len = if a.get(1).is_undefined() {
                        n as f64
                    } else {
                        cx.to_integer(a.get(1))?
                    };
                    let to = (from as f64 + len.clamp(0.0, n as f64)).min(n as f64) as usize;
                    Ok(cx.text_value(t.slice(from as usize, to)))
                }),
                ("toLowerCase", 0, |cx, a| {
                    this_string(cx, a).and_then(|s| change_case(cx, s, false))
                }),
                ("toUpperCase", 0, |cx, a| {
                    this_string(cx, a).and_then(|s| change_case(cx, s, true))
                }),
                ("toLocaleLowerCase", 0, |cx, a| locale_case(cx, a, false)),
                ("toLocaleUpperCase", 0, |cx, a| locale_case(cx, a, true)),
                ("toString", 0, |cx, a| this_primitive(cx, a).map(Into::into)),
                ("valueOf", 0, |cx, a| this_primitive(cx, a).map(Into::into)),
                ("trim", 0, |cx, a| {
                    let t = this_text(cx, a)?;
                    let (i, j) = trim(&t, true, true);
                    Ok(cx.text_value(t.slice(i, j)))
                }),
            ],
        );
        for (name, old, f) in [
            (
                "trimStart",
                "trimLeft",
                (|cx, a| {
                    let t = this_text(cx, a)?;
                    let (i, j) = trim(&t, true, false);
                    Ok(cx.text_value(t.slice(i, j)))
                }) as NativeFn,
            ),
            ("trimEnd", "trimRight", |cx, a| {
                let t = this_text(cx, a)?;
                let (i, j) = trim(&t, false, true);
                Ok(cx.text_value(t.slice(i, j)))
            }),
        ] {
            let f = self.method(p, name, 0, f);
            let k = self.key(old);
            self.put_raw(p, k, f.into(), WC);
        }
        let f = self.method(p, "@@iterator", 0, |cx, a| {
            let s = this_string(cx, a)?;
            Ok(cx
                .new_iter(IterKind::String, IterItem::Values, s.into())
                .into())
        });
        self.set_intr(Intr::StringIterator, f);
        macro_rules! html {
            ($($name:literal $len:literal $tag:literal $attr:literal),* $(,)?) => {
                self.methods(p, &[$(($name, $len, |cx, a| html(cx, a, $tag, $attr))),*]);
            };
        }
        html! {
            "anchor" 1 "a" "name", "big" 0 "big" "", "blink" 0 "blink" "", "bold" 0 "b" "", "fixed" 0 "tt" "",
            "fontcolor" 1 "font" "color", "fontsize" 1 "font" "size", "italics" 0 "i" "", "link" 1 "a" "href",
            "small" 0 "small" "", "strike" 0 "strike" "", "sub" 0 "sub" "", "sup" 0 "sup" "",
        }
    }
}

fn string(cx: &mut Cx, a: &Args) -> JsResult {
    let s = if a.is_empty() {
        atom::empty
    } else if let (Some(s), false) = (a.get(0).as_symbol(), a.is_construct()) {
        let t = cx.key_text(PropKey::Sym(s));
        cx.string(&t)
    } else {
        cx.to_string(a.get(0))?
    };
    if !a.is_construct() {
        return Ok(s.into());
    }
    cx.root(s);
    let o = cx.create(a, Intr::StringProto, Kind::Primitive(s.into()))?;
    cx.om(o).flags |= EXOTIC;
    Ok(o.into())
}
fn this_string(cx: &mut Cx, a: &Args) -> JsResult<Str> {
    if let Some(s) = a.this.as_string() {
        return Ok(s);
    }
    if a.this.is_nullish() {
        let f = cx.function_name(a.callee);
        return Err(cx.type_error(format!("String.prototype.{f} called on null or undefined")));
    }
    let s = cx.to_string(a.this)?;
    cx.root(s);
    Ok(s)
}
fn this_text(cx: &mut Cx, a: &Args) -> JsResult<Text> {
    let s = this_string(cx, a)?;
    Ok(cx.text(s))
}
fn this_primitive(cx: &mut Cx, a: &Args) -> JsResult<Str> {
    if let Some(s) = a.this.as_string() {
        return Ok(s);
    }
    if let Kind::Primitive(v) = cx.kind_of(a.this)
        && let Some(s) = v.as_string()
    {
        return Ok(s);
    }
    Err(cx.wrong_this(a, "String"))
}
fn position(t: &Text, i: f64) -> Option<usize> {
    (i >= 0.0 && i < t.len() as f64).then_some(i as usize)
}
fn unit_at(cx: &mut Cx, t: &Text, i: f64) -> Option<Value> {
    position(t, i).map(|i| cx.unit_str(t.at(i)).into())
}
/// The text of `this` and the one looked for, which cannot be a regular expression.
fn with_text(cx: &mut Cx, a: &Args) -> JsResult<(Text, Text)> {
    let t = this_text(cx, a)?;
    if is_regexp(cx, a.get(0))? {
        return Err(cx.type_error("The first argument must not be a regular expression"));
    }
    let x = cx.to_text(a.get(0))?;
    Ok((t, x))
}
fn from_char_code(cx: &mut Cx, a: &Args) -> JsResult {
    if let (1, Some(c)) = (a.len(), a.get(0).as_int()) {
        return Ok(cx.unit_str(c as u16).into());
    }
    let mut out = Builder::default();
    for &v in a.slice() {
        out.unit(cx.to_uint32(v)? as u16);
    }
    Ok(cx.text_value(out.finish()))
}
fn from_code_point(cx: &mut Cx, a: &Args) -> JsResult {
    let mut out = Builder::default();
    for &v in a.slice() {
        let f = cx.to_number(v)?;
        if !(0.0..=1114111.0).contains(&f) || f.trunc() != f {
            let d = cx.describe(v);
            return Err(cx.range_error(format!("Invalid code point {d}")));
        }
        out.code_point(f as u32);
    }
    Ok(cx.text_value(out.finish()))
}
fn raw(cx: &mut Cx, a: &Args) -> JsResult {
    let o = cx.to_object(a.get(0))?;
    let r = cx.get(o, PropKey::Str(atom::raw))?;
    let r = cx.to_object(r)?;
    cx.root(r);
    let mut out = Builder::default();
    let n = cx.length_of(r)?;
    for i in 0..n {
        cx.poll()?;
        let v = cx.get_index(r, i)?;
        out.text(&cx.to_text(v)?);
        if i + 1 < n && (i as usize) < a.len().saturating_sub(1) {
            out.text(&cx.to_text(a.get(i as usize + 1))?);
        }
        if out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
    }
    Ok(cx.text_value(out.finish()))
}
fn need_global(cx: &mut Cx, v: Value, name: &str) -> JsResult<()> {
    let f = cx.get_v(v, PropKey::Str(atom::flags))?;
    if f.is_nullish() {
        return Err(cx.type_error("The flags of the regular expression are null or undefined"));
    }
    let f = cx.to_text(f)?;
    if f.units().any(|c| c == b'g' as u16) {
        return Ok(());
    }
    Err(cx.type_error(format!(
        "String.prototype.{name} called with a non-global RegExp argument"
    )))
}
/// What methods that take a regular expression do: to ask it, or to make one.
fn by_symbol(cx: &mut Cx, a: &Args, s: Symbol, flags: Option<&str>) -> JsResult {
    if a.this.is_nullish() {
        this_string(cx, a)?;
    }
    let x = a.get(0);
    if x.is_object()
        && let Some(f) = cx.get_method(x, PropKey::Sym(s))?
    {
        return cx.call(f, x, &[a.this]);
    }
    let t = this_string(cx, a)?;
    let flags = match flags {
        Some(f) => cx.str_value(f),
        None => Value::UNDEFINED,
    };
    let rx = cx.new_regexp(x, flags)?;
    cx.invoke(rx.into(), PropKey::Sym(s), &[t.into()])
}
fn normalize(cx: &mut Cx, a: &Args) -> JsResult {
    let t = this_text(cx, a)?;
    let form = if a.get(0).is_undefined() {
        "NFC".to_string()
    } else {
        cx.to_rust_string(a.get(0))?
    };
    if !["NFC", "NFD", "NFKC", "NFKD"].contains(&form.as_str()) {
        return Err(cx.range_error("The normalization form should be one of NFC, NFD, NFKC, NFKD"));
    }
    if t.as_ascii().is_some() {
        return Ok(cx.text_value(t));
    }
    cx.reserve(t.len() * 8)?;
    let mut out = Builder::default();
    by_pieces(&t, &mut out, |s, out| {
        let mut put = |c: char| out.code_point(c as u32);
        match form.as_str() {
            "NFC" => s.nfc().for_each(&mut put),
            "NFD" => s.nfd().for_each(&mut put),
            "NFKC" => s.nfkc().for_each(&mut put),
            _ => s.nfkd().for_each(&mut put),
        }
    });
    Ok(cx.text_value(out.finish()))
}
/// Goes over the well formed pieces; lone surrogates pass as they are.
fn by_pieces(t: &Text, out: &mut Builder, mut f: impl FnMut(&str, &mut Builder)) {
    let mut s = String::with_capacity(t.len());
    for c in t.code_points() {
        match char::from_u32(c) {
            Some(c) => s.push(c),
            None => {
                f(&s, out);
                s.clear();
                out.code_point(c);
            }
        }
    }
    f(&s, out);
}
fn locale_case(cx: &mut Cx, a: &Args, up: bool) -> JsResult {
    let s = this_string(cx, a)?;
    if !super::intl::dotted(cx, a.get(0))? {
        return change_case(cx, s, up);
    }
    let t = cx.text(s);
    cx.reserve(t.len() * 4)?;
    let mut out: Vec<u16> = Vec::with_capacity(t.len());
    // After a capital I, a dot above that belongs to it goes away.
    let mut open = false;
    for i in 0..t.len() {
        let c = t.at(i);
        let marks = (0x300..0x370).contains(&c) || (0xD800..0xE000).contains(&c);
        match (c, up) {
            (0x69, true) => out.push(0x130),
            (0x130, false) => out.push(0x69),
            (0x49, false) => {
                let mut rest = (i + 1..t.len()).map(|j| t.at(j));
                let dot = rest
                    .find(|c| !(0x316..0x334).contains(c) && !(0xD800..0xE000).contains(c))
                    == Some(0x307);
                out.push(if dot { 0x69 } else { 0x131 });
                open = dot;
                continue;
            }
            (0x307, false) if open => open = false,
            _ => {
                out.push(c);
                open &= marks;
            }
        }
    }
    let s = cx.string_from_units(&out);
    change_case(cx, s, up)
}
fn change_case(cx: &mut Cx, s: Str, up: bool) -> JsResult {
    let t = cx.text(s);
    if let Text::L(b) = &t
        && b.is_ascii()
    {
        let there = |c: &u8| {
            if up {
                c.is_ascii_lowercase()
            } else {
                c.is_ascii_uppercase()
            }
        };
        if !b.iter().any(there) {
            return Ok(s.into());
        }
        let b = if up {
            b.to_ascii_uppercase()
        } else {
            b.to_ascii_lowercase()
        };
        return Ok(cx.text_value(Text::L(b.into())));
    }
    cx.reserve(t.len() * 8)?;
    let mut out = Builder::default();
    by_pieces(&t, &mut out, |s, out| {
        let r = if up {
            s.to_uppercase()
        } else {
            s.to_lowercase()
        };
        r.chars().for_each(|c| out.code_point(c as u32));
    });
    Ok(cx.text_value(out.finish()))
}
/// `n` units of the repetition of `t`.
fn fill(out: &mut Builder, t: &Text, n: usize) {
    for _ in 0..n / t.len() {
        out.text(t);
    }
    out.part(t, 0, n % t.len());
}
fn pad(cx: &mut Cx, a: &Args, start: bool) -> JsResult {
    let s = this_string(cx, a)?;
    let t = cx.text(s);
    let n = cx.to_length(a.get(0))?;
    if n <= t.len() as u64 {
        return Ok(s.into());
    }
    let x = if a.get(1).is_undefined() {
        " ".into()
    } else {
        cx.to_text(a.get(1))?
    };
    if x.is_empty() {
        return Ok(s.into());
    }
    if n > cx.max_string() as u64 {
        return Err(cx.range_error("Invalid string length"));
    }
    cx.reserve(n as usize * 2)?;
    let wide = matches!(t, Text::U(_)) || matches!(x, Text::U(_));
    let mut out = Builder::with_capacity(n as usize, wide);
    if !start {
        out.text(&t);
    }
    fill(&mut out, &x, n as usize - t.len());
    if start {
        out.text(&t);
    }
    Ok(cx.text_value(out.finish()))
}
fn repeat(cx: &mut Cx, a: &Args) -> JsResult {
    let t = this_text(cx, a)?;
    let n = cx.to_integer(a.get(0))?;
    if n < 0.0 || n.is_infinite() {
        return Err(cx.range_error("Invalid count value for repeat"));
    }
    if n == 0.0 || t.is_empty() {
        return Ok(atom::empty.into());
    }
    let size = n * t.len() as f64;
    if size > cx.max_string() as f64 {
        return Err(cx.range_error("Invalid string length"));
    }
    cx.reserve(size as usize * 2)?;
    let mut out = Builder::with_capacity(size as usize, matches!(t, Text::U(_)));
    fill(&mut out, &t, size as usize);
    Ok(cx.text_value(out.finish()))
}
fn replace(cx: &mut Cx, a: &Args, all: bool) -> JsResult {
    if a.this.is_nullish() {
        this_string(cx, a)?;
    }
    let x = a.get(0);
    if x.is_object() {
        if all && is_regexp(cx, x)? {
            need_global(cx, x, "replaceAll")?;
        }
        if let Some(f) = cx.get_method(x, PropKey::Sym(sym::replace))? {
            return cx.call(f, x, &[a.this, a.get(1)]);
        }
    }
    let s = this_string(cx, a)?;
    let t = cx.text(s);
    let x = cx.to_string(x)?;
    cx.root(x);
    let xt = cx.text(x);
    let f = a.get(1);
    let call = cx.is_callable(f);
    let with = if call { "".into() } else { cx.to_text(f)? };
    let mut out = Builder::default();
    let mut next = 0;
    let mut at = t.index_of(&xt, 0);
    if at.is_none() {
        return Ok(s.into());
    }
    while let Some(i) = at {
        cx.poll()?;
        out.part(&t, next, i);
        next = i + xt.len();
        if call {
            let n = cx.tmp.len();
            let r = cx.call(f, Value::UNDEFINED, &[x.into(), Value::from(i), s.into()])?;
            out.text(&cx.to_text(r)?);
            cx.tmp.truncate(n);
        } else {
            let m = Match {
                text: &t,
                from: i,
                to: next,
                groups: &[],
                named: Value::UNDEFINED,
            };
            substitute(cx, &mut out, &m, &with)?;
        }
        if out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
        at = if all {
            t.index_of(&xt, i + xt.len().max(1))
        } else {
            None
        };
    }
    out.part(&t, next, t.len());
    Ok(cx.text_value(out.finish()))
}
fn split(cx: &mut Cx, a: &Args) -> JsResult {
    if a.this.is_nullish() {
        this_string(cx, a)?;
    }
    let x = a.get(0);
    if x.is_object()
        && let Some(f) = cx.get_method(x, PropKey::Sym(sym::split))?
    {
        return cx.call(f, x, &[a.this, a.get(1)]);
    }
    let s = this_string(cx, a)?;
    let t = cx.text(s);
    let limit = if a.get(1).is_undefined() {
        u32::MAX
    } else {
        cx.to_uint32(a.get(1))?
    } as usize;
    let sep = cx.to_text(x)?;
    if limit == 0 {
        return Ok(cx.new_array(vec![]).into());
    }
    if x.is_undefined() {
        return Ok(cx.new_array(vec![s.into()]).into());
    }
    let r = cx.new_array(vec![]);
    if sep.is_empty() {
        for c in t.units().take(limit) {
            cx.poll()?;
            let v = cx.unit_str(c).into();
            cx.push_raw(r, v);
        }
        return Ok(r.into());
    }
    let mut from = 0;
    for _ in 0..limit {
        cx.poll()?;
        let end = t.index_of(&sep, from);
        // The collector cannot run here, so the pieces do not need to be kept one by one.
        let v = cx.text_value(t.slice(from, end.unwrap_or(t.len())));
        cx.push_raw(r, v);
        match end {
            Some(e) => from = e + sep.len(),
            None => break,
        }
    }
    Ok(r.into())
}
fn html(cx: &mut Cx, a: &Args, tag: &str, attr: &str) -> JsResult {
    let t = this_text(cx, a)?;
    let mut out = Builder::default();
    out.ascii(format!("<{tag}").as_bytes());
    if !attr.is_empty() {
        let v = cx.to_text(a.get(0))?;
        out.ascii(format!(" {attr}=\"").as_bytes());
        for c in v.units() {
            if c == b'"' as u16 {
                out.ascii(b"&quot;")
            } else {
                out.unit(c)
            }
        }
        out.ascii(b"\"");
    }
    out.ascii(b">");
    out.text(&t);
    out.ascii(format!("</{tag}>").as_bytes());
    Ok(cx.text_value(out.finish()))
}
