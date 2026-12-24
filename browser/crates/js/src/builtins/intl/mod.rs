//! `Intl` with data for two languages, English and Spanish, and their countries. For any other it answers with the
//! default locale and `supportedLocalesOf` says so, as the standard allows: nothing here pretends to know more.
mod collate;
pub(crate) mod dates;
mod lists;
mod locale;
mod names;
mod numbers;
mod segment;

use super::*;
use crate::atoms::sym;
pub(crate) use collate::collate;
pub(crate) use dates::date_locale;
pub(crate) use locale::dotted;
use locale::{Lang, Loc, Tag};
pub(crate) use numbers::number_locale;

/// An object of `Intl`.
pub(crate) struct Data {
    pub what: What,
    /// The bound function that `format` and `compare` give, or the text that a segmenter divides.
    pub bound: Value,
}
pub(crate) enum What {
    Number(Box<numbers::Format>),
    Date(Box<dates::Format>),
    Collator(Box<collate::Options>),
    Plural(Box<lists::Plural>),
    List(Box<lists::List>),
    Names(Box<names::Names>),
    Relative(Box<lists::Relative>),
    Locale(Box<Tag>),
    Segmenter(Box<segment::Segmenter>),
    Segments(segment::Unit),
    SegmentIter(segment::Unit, usize),
}
/// The pieces of a text, each with its type for `formatToParts`.
pub(crate) type Parts = Vec<(&'static str, String)>;

impl Cx {
    pub(crate) fn init_intl(&mut self) {
        let intl = self.namespace("Intl");
        self.methods(
            intl,
            &[
                ("getCanonicalLocales", 1, |cx, a| {
                    let list = cx.locale_list(a.get(0))?;
                    let list = list.iter().map(|t| cx.str_value(&t.full())).collect();
                    Ok(cx.new_array(list).into())
                }),
                ("supportedValuesOf", 1, values_of),
            ],
        );
        locale::init(self, intl);
        numbers::init(self, intl);
        dates::init(self, intl);
        collate::init(self, intl);
        lists::init(self, intl);
        names::init(self, intl);
        segment::init(self, intl);
    }
    fn intl_class(
        &mut self,
        intl: Object,
        name: &str,
        len: u32,
        f: NativeFn,
        proto: Intr,
    ) -> Object {
        let c = self.hidden_constructor(name, len, f, proto);
        let key = self.key(name);
        self.put_raw(intl, key, c.into(), WC);
        if name != "Locale" {
            self.method(c, "supportedLocalesOf", 1, locale::supported);
        }
        let p = self.intr(proto);
        self.tag(p, &format!("Intl.{name}"));
        c
    }
    fn intl_data(&self, v: Value) -> Option<&What> {
        match self.kind_of(v) {
            Kind::Intl(d) => Some(&d.what),
            _ => None,
        }
    }
    fn intl_new(&mut self, proto: Intr, what: What) -> Object {
        self.new_intr(
            proto,
            Kind::Intl(Box::new(Data {
                what,
                bound: Value::UNDEFINED,
            })),
        )
    }
    fn intl_fill(&mut self, o: Object, what: What) {
        self.om(o).kind = Kind::Intl(Box::new(Data {
            what,
            bound: Value::UNDEFINED,
        }));
    }

    // --- The options.
    /// Of old, anything is turned into an object; the newer classes only take objects.
    fn options(&mut self, v: Value, coerce: bool) -> JsResult<Option<Object>> {
        if v.is_undefined() {
            return Ok(None);
        }
        if coerce {
            let o = self.to_object(v)?;
            self.root(o);
            return Ok(Some(o));
        }
        match v.as_object() {
            Some(o) => Ok(Some(o)),
            None => Err(self.type_error("Incorrect options information provided")),
        }
    }
    fn option_value(&mut self, o: Option<Object>, name: &str) -> JsResult {
        let Some(o) = o else {
            return Ok(Value::UNDEFINED);
        };
        let key = self.key(name);
        self.get(o, key)
    }
    /// A text, which has to be one of `list` unless it is empty.
    fn option(&mut self, o: Option<Object>, name: &str, list: &[&str]) -> JsResult<Option<String>> {
        let v = self.option_value(o, name)?;
        if v.is_undefined() {
            return Ok(None);
        }
        let s = self.to_rust_string(v)?;
        if !list.is_empty() && !list.contains(&s.as_str()) {
            return Err(self.range_error(format!(
                "Value {s} out of range for Intl options property {name}"
            )));
        }
        Ok(Some(s))
    }
    /// The same, as one of the texts of `list`; the first is the default.
    fn choose(
        &mut self,
        o: Option<Object>,
        name: &str,
        list: &[&'static str],
    ) -> JsResult<&'static str> {
        let s = self.option(o, name, list)?;
        let found = s.and_then(|s| list.iter().find(|x| **x == s));
        Ok(found.or(list.first()).copied().unwrap_or_default())
    }
    /// The same without a default.
    fn choose_or_none(
        &mut self,
        o: Option<Object>,
        name: &str,
        list: &[&'static str],
    ) -> JsResult<Option<&'static str>> {
        let s = self.option(o, name, list)?;
        Ok(s.and_then(|s| list.iter().find(|x| **x == s)).copied())
    }
    fn option_bool(&mut self, o: Option<Object>, name: &str) -> JsResult<Option<bool>> {
        let v = self.option_value(o, name)?;
        Ok(if v.is_undefined() {
            None
        } else {
            Some(self.truthy(v))
        })
    }
    fn option_int(
        &mut self,
        o: Option<Object>,
        name: &str,
        min: u32,
        max: u32,
    ) -> JsResult<Option<u32>> {
        let v = self.option_value(o, name)?;
        self.int_in(v, name, min, max)
    }
    fn int_in(&mut self, v: Value, name: &str, min: u32, max: u32) -> JsResult<Option<u32>> {
        if v.is_undefined() {
            return Ok(None);
        }
        let n = self.to_number(v)?;
        if n.is_nan() || n < min as f64 || n > max as f64 {
            return Err(self.range_error(format!("{name} value is out of range.")));
        }
        Ok(Some(n as u32))
    }
    fn matcher(&mut self, o: Option<Object>) -> JsResult<()> {
        self.choose(o, "localeMatcher", &["best fit", "lookup"])
            .map(|_| ())
    }
    /// `numberingSystem` or `calendar`: whatever is asked for, there is only one, but the text has to be proper.
    fn typed_option(&mut self, o: Option<Object>, name: &str) -> JsResult<Option<String>> {
        let Some(s) = self.option(o, name, &[])? else {
            return Ok(None);
        };
        if !locale::is_type(&s) {
            return Err(self.range_error(format!("Invalid {name} : {s}")));
        }
        Ok(Some(s.to_ascii_lowercase()))
    }

    // --- The results.
    fn intl_object(&mut self, list: &[(&str, Value)]) -> Value {
        let o = self.new_object();
        for (k, v) in list {
            if !v.is_undefined() {
                self.put(o, k, *v);
            }
        }
        o.into()
    }
    /// The array of `formatToParts`. `more` adds a property to each piece.
    fn parts_array(&mut self, parts: &[(&'static str, String, &'static str)], more: &str) -> Value {
        let mut out = vec![];
        for (ty, text, extra) in parts {
            let ty = self.str_value(ty);
            let text = self.str_value(text);
            let extra = if extra.is_empty() {
                Value::UNDEFINED
            } else {
                self.str_value(extra)
            };
            let o = self.intl_object(&[("type", ty), ("value", text), (more, extra)]);
            out.push(o);
        }
        self.new_array(out).into()
    }
    /// The bound function of a getter such as `format`, which is always the same for an object.
    fn intl_bound(&mut self, o: Object, len: u32, f: NativeFn) -> Value {
        if let Kind::Intl(d) = self.kind_of(o.into())
            && !d.bound.is_undefined()
        {
            return d.bound;
        }
        let f: Value = self.new_function_with("", len, f, vec![o.into()]).into();
        if let Kind::Intl(d) = &mut self.om(o).kind {
            d.bound = f;
        }
        f
    }
    /// What `NumberFormat` and `DateTimeFormat` do when they are called as functions over an object of theirs, as
    /// the first edition allowed.
    fn intl_legacy(&mut self, a: &Args, made: Object) -> JsResult {
        if !a.is_construct()
            && let Some(o) = a.this.as_object()
            && self.has_instance(a.callee.into(), a.this)?
        {
            let d = PropDesc {
                value: Some(made.into()),
                ..Default::default()
            };
            let d = PropDesc {
                writable: Some(false),
                enumerable: Some(false),
                configurable: Some(false),
                ..d
            };
            self.define_or_throw(o, PropKey::Sym(sym::intl_legacy), d)?;
            return Ok(a.this);
        }
        Ok(made.into())
    }
    fn intl_unwrap(&mut self, v: Value, class: Intr) -> JsResult {
        if self.intl_data(v).is_some() {
            return Ok(v);
        }
        let p = self.intr(class);
        let c = self.get(p, PropKey::Str(atom::constructor))?;
        if let Some(o) = v.as_object()
            && self.is_callable(c)
            && self.has_instance(c, v)?
        {
            return self.get(o, PropKey::Sym(sym::intl_legacy));
        }
        Ok(v)
    }
}
/// A text made of its pieces.
fn joined(parts: &Parts) -> String {
    parts.iter().map(|p| p.1.as_str()).collect()
}
fn values_of(cx: &mut Cx, a: &Args) -> JsResult {
    let key = cx.to_rust_string(a.get(0))?;
    let mut list: Vec<String> = match key.as_str() {
        "calendar" => vec!["gregory".into()],
        "collation" => vec![],
        "currency" => numbers::CURRENCIES.iter().map(|c| c.0.into()).collect(),
        "numberingSystem" => vec!["latn".into()],
        "timeZone" => dates::zones(),
        "unit" => numbers::UNITS.iter().map(|u| u.0.into()).collect(),
        _ => return Err(cx.range_error(format!("Invalid key : {key}"))),
    };
    list.sort();
    let list = list.iter().map(|s| cx.str_value(s)).collect();
    Ok(cx.new_array(list).into())
}
