//! `RegExp` over the engine of `regexp.rs`.
use super::*;
use crate::regexp::{self, Captures, GLOBAL, HAS_INDICES, Program, SETS, STICKY, Stop, UNICODE};
use crate::text::{Builder, Text};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

impl Cx {
    pub(crate) fn init_regexp(&mut self) {
        let p = self.intr(Intr::RegExpProto);
        let c = self.constructor("RegExp", 2, construct, Intr::RegExpProto);
        self.set_intr(Intr::RegExp, c);
        self.add_species(c);
        self.method(c, "escape", 1, escape);
        let f = self.method(p, "exec", 1, |cx, a| {
            let (o, _) = this_regexp(cx, a)?;
            let t = cx.to_text(a.get(0))?;
            exec_native(cx, o, &t, a.get(0))
        });
        self.set_intr(Intr::RegExpExec, f);
        self.methods(
            p,
            &[
                ("compile", 2, compile),
                ("toString", 0, |cx, a| {
                    let o = this_object(cx, a)?;
                    let s = cx.get(o, PropKey::Str(atom::source))?;
                    let s = cx.to_text(s)?;
                    let f = cx.get(o, PropKey::Str(atom::flags))?;
                    let f = cx.to_text(f)?;
                    cx.join_texts(&["".into(), s, f], &"/".into())
                }),
                ("test", 1, |cx, a| {
                    let o = this_object(cx, a)?;
                    let t = cx.to_text(a.get(0))?;
                    if cx.pristine(o) {
                        return Ok(run(cx, o, &t)?.is_some().into());
                    }
                    let s = cx.text_value(t);
                    Ok((!regexp_exec(cx, o, s)?.is_null()).into())
                }),
                ("@@match", 1, match_),
                ("@@matchAll", 1, match_all),
                ("@@replace", 2, replace),
                ("@@search", 1, search),
                ("@@split", 2, split),
            ],
        );
        self.getters(
            p,
            &[
                ("flags", |cx, a| {
                    let o = this_object(cx, a)?;
                    let mut out = String::new();
                    for (letter, name) in FLAG_NAMES {
                        let v = cx.get(o, PropKey::Str(name))?;
                        if cx.truthy(v) {
                            out.push(letter);
                        }
                    }
                    Ok(cx.str_value(&out))
                }),
                ("source", |cx, a| {
                    if a.this == cx.intr(Intr::RegExpProto).into() {
                        return Ok(cx.str_value("(?:)"));
                    }
                    let (_, s) = this_regexp(cx, a)?;
                    let t = cx.text(s);
                    let t = escape_source(&t);
                    Ok(cx.text_value(t))
                }),
                ("hasIndices", |cx, a| flag(cx, a, HAS_INDICES)),
                ("global", |cx, a| flag(cx, a, GLOBAL)),
                ("ignoreCase", |cx, a| flag(cx, a, regexp::IGNORE_CASE)),
                ("multiline", |cx, a| flag(cx, a, regexp::MULTILINE)),
                ("dotAll", |cx, a| flag(cx, a, regexp::DOT_ALL)),
                ("unicode", |cx, a| flag(cx, a, UNICODE)),
                ("unicodeSets", |cx, a| flag(cx, a, SETS)),
                ("sticky", |cx, a| flag(cx, a, STICKY)),
            ],
        );
        self.init_legacy(c);
        // To know later whether somebody has changed it.
        let slots = self.o(p).slots.to_vec();
        let snapshot = self.new_array(slots);
        self.set_intr(Intr::RegExpSnapshot, snapshot);
    }
    /// `RegExp.$1` and company, which old pages use.
    fn init_legacy(&mut self, c: Object) {
        type Part = fn(&Text, &Captures) -> Option<(usize, usize)>;
        fn part(cx: &mut Cx, a: &Args, f: Part) -> JsResult {
            if a.this != cx.intr(Intr::RegExp).into() {
                return Err(cx.type_error("RegExp static property accessed on another object"));
            }
            let t = match &cx.r().last_match {
                Some((t, c)) => f(t, c).map(|(a, b)| t.slice(a, b)),
                None => None,
            };
            Ok(cx.text_value(t.unwrap_or_else(|| "".into())))
        }
        fn group(c: &Captures, i: usize) -> Option<(usize, usize)> {
            c.get(i)
                .copied()
                .flatten()
                .map(|(a, b)| (a as usize, b as usize))
        }
        macro_rules! legacy {
            ($($name:literal = $f:expr),* $(,)?) => {
                $(let f: NativeFn = |cx, a| part(cx, a, $f);
                self.accessor(c, $name, f, None);)*
            };
        }
        legacy! {
            "$1" = |_, c| group(c, 1), "$2" = |_, c| group(c, 2), "$3" = |_, c| group(c, 3),
            "$4" = |_, c| group(c, 4), "$5" = |_, c| group(c, 5), "$6" = |_, c| group(c, 6),
            "$7" = |_, c| group(c, 7), "$8" = |_, c| group(c, 8), "$9" = |_, c| group(c, 9),
            "lastMatch" = |_, c| group(c, 0), "$&" = |_, c| group(c, 0),
            "lastParen" = |_, c| if c.len() > 1 { group(c, c.len() - 1) } else { None },
            "$+" = |_, c| if c.len() > 1 { group(c, c.len() - 1) } else { None },
            "leftContext" = |_, c| Some((0, group(c, 0)?.0)), "$`" = |_, c| Some((0, group(c, 0)?.0)),
            "rightContext" = |t, c| Some((group(c, 0)?.1, t.len())), "$'" = |t, c| Some((group(c, 0)?.1, t.len())),
        }
        let get: NativeFn = |cx, a| part(cx, a, |t, _| Some((0, t.len())));
        let set: NativeFn = |cx, a| {
            if a.this != cx.intr(Intr::RegExp).into() {
                return Err(cx.type_error("RegExp static property accessed on another object"));
            }
            let t = cx.to_text(a.get(0))?;
            let r = cx.r_mut();
            let c = r.last_match.take().map(|m| m.1).unwrap_or_default();
            r.last_match = Some((t, c));
            Ok(Value::UNDEFINED)
        };
        self.accessor(c, "input", get, Some(set));
        self.accessor(c, "$_", get, Some(set));
    }

    fn program(&mut self, source: &Text, flags: &Text) -> JsResult<Rc<Program>> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut h);
        flags.hash(&mut h);
        let h = h.finish();
        if let Some((s, f, p)) = self.regexps.get(&h)
            && s == source
            && f == flags
        {
            return Ok(p.clone());
        }
        match regexp::compile(source, flags) {
            Ok(p) => {
                if self.regexps.len() >= 256 {
                    self.regexps.clear();
                }
                let p = Rc::new(p);
                self.regexps
                    .insert(h, (source.clone(), flags.clone(), p.clone()));
                Ok(p)
            }
            Err(m) => Err(self.syntax_error(format!(
                "Invalid regular expression: /{source}/{flags}: {m}"
            ))),
        }
    }
    /// A literal, or what a method needs.
    pub(crate) fn new_regexp(&mut self, source: Value, flags: Value) -> JsResult<Object> {
        let proto = self.intr(Intr::RegExpProto);
        self.make_regexp(source, flags, Some(proto), true)
    }
    fn regexp_data(&mut self, source: Value, flags: Value, legacy: bool) -> JsResult<RegExpData> {
        let s = if source.is_undefined() {
            atom::empty
        } else {
            self.to_string(source)?
        };
        self.root(s);
        let f = if flags.is_undefined() {
            atom::empty
        } else {
            self.to_string(flags)?
        };
        self.root(f);
        let (st, ft) = (self.text(s), self.text(f));
        let program = self.program(&st, &ft)?;
        Ok(RegExpData {
            source: s,
            flags: f,
            program,
            realm: self.realm,
            legacy,
        })
    }
    fn make_regexp(
        &mut self,
        source: Value,
        flags: Value,
        proto: Option<Object>,
        legacy: bool,
    ) -> JsResult<Object> {
        let data = self.regexp_data(source, flags, legacy)?;
        let o = self.new_kind(proto, Kind::RegExp(Box::new(data)), 0);
        self.add_prop(o, LAST_INDEX, Value::int(0), W);
        Ok(o)
    }
    /// Whether a regular expression and its prototype are as they were born, so that nobody can see if we
    /// skip the steps in which a script could take part.
    pub(crate) fn pristine(&self, o: Object) -> bool {
        let c = self.o(o);
        if !matches!(c.kind, Kind::RegExp(_)) || c.slots.len() != 1 {
            return false;
        }
        let p = self.intr(Intr::RegExpProto);
        if self.proto_of(o) != Some(p) || !c.slots[0].is_int() {
            return false;
        }
        let snapshot = self.o(self.intr(Intr::RegExpSnapshot));
        matches!(&snapshot.elems, Elems::Dense(v) if v[..] == self.o(p).slots[..])
    }
    pub(crate) fn regexp_iter_next(&mut self, a: &Args) -> JsResult {
        let o = match a.this.as_object() {
            Some(o) if matches!(self.kind(o), Kind::Iter(i) if i.kind == IterKind::RegExp) => o,
            _ => return Err(self.wrong_this(a, "RegExp String Iterator")),
        };
        let (rx, s, global, unicode) = match self.kind(o) {
            Kind::Iter(i) => (i.target, i.text, i.global, i.unicode),
            _ => return Ok(Value::UNDEFINED),
        };
        let Some(rx) = rx.as_object() else {
            return Ok(self.iter_result(Value::UNDEFINED, true));
        };
        let end = |cx: &mut Cx| {
            if let Kind::Iter(i) = &mut cx.om(o).kind {
                i.target = Value::HOLE;
            }
        };
        let r = match regexp_exec(self, rx, s) {
            Ok(r) => r,
            Err(e) => {
                end(self);
                return Err(e);
            }
        };
        if r.is_null() {
            end(self);
            return Ok(self.iter_result(Value::UNDEFINED, true));
        }
        if !global {
            end(self);
        } else if let Some(m) = r.as_object() {
            let m = self.item(m, 0)?;
            if self.to_text(m)?.is_empty() {
                let t = self.to_text(s)?;
                advance(self, rx, &t, unicode)?;
            }
        }
        Ok(self.iter_result(r, false))
    }
}
const LAST_INDEX: PropKey = PropKey::Str(atom::last_index);
const FLAG_NAMES: [(char, Str); 8] = [
    ('d', atom::has_indices),
    ('g', atom::global),
    ('i', atom::ignore_case),
    ('m', atom::multiline),
    ('s', atom::dot_all),
    ('u', atom::unicode),
    ('v', atom::unicode_sets),
    ('y', atom::sticky),
];
fn this_object(cx: &mut Cx, a: &Args) -> JsResult<Object> {
    a.this.as_object().ok_or_else(|| cx.wrong_this(a, "RegExp"))
}
fn this_regexp(cx: &mut Cx, a: &Args) -> JsResult<(Object, Str)> {
    match (a.this.as_object(), cx.kind_of(a.this)) {
        (Some(o), Kind::RegExp(r)) => Ok((o, r.source)),
        _ => Err(cx.wrong_this(a, "RegExp")),
    }
}
fn flag(cx: &mut Cx, a: &Args, bit: u8) -> JsResult {
    if let Kind::RegExp(r) = cx.kind_of(a.this) {
        return Ok((r.program.flags & bit != 0).into());
    }
    if a.this == cx.intr(Intr::RegExpProto).into() {
        return Ok(Value::UNDEFINED);
    }
    Err(cx.wrong_this(a, "RegExp"))
}
/// IsRegExp.
pub(crate) fn is_regexp(cx: &mut Cx, v: Value) -> JsResult<bool> {
    let Some(o) = v.as_object() else {
        return Ok(false);
    };
    let m = cx.get(o, PropKey::Sym(sym::match_))?;
    if !m.is_undefined() {
        return Ok(cx.truthy(m));
    }
    Ok(matches!(cx.kind(o), Kind::RegExp(_)))
}
fn escape_source(t: &Text) -> Text {
    if t.is_empty() {
        return "(?:)".into();
    }
    let mut out = Builder::default();
    let mut class = false;
    let mut escaped = false;
    for c in t.units() {
        let line = match c {
            10 => "n",
            13 => "r",
            0x2028 => "u2028",
            0x2029 => "u2029",
            _ => "",
        };
        if !line.is_empty() {
            if !escaped {
                out.unit(0x5C);
            }
            out.ascii(line.as_bytes());
            escaped = false;
            continue;
        }
        if !escaped {
            match c {
                0x5B => class = true,
                0x5D => class = false,
                0x2F if !class => out.unit(0x5C),
                _ => {}
            }
        }
        escaped = c == 0x5C && !escaped;
        out.unit(c);
    }
    out.finish()
}
fn construct(cx: &mut Cx, a: &Args) -> JsResult {
    let (pattern, flags) = (a.get(0), a.get(1));
    let is = is_regexp(cx, pattern)?;
    let me: Value = a.callee.into();
    if !a.is_construct() && is && flags.is_undefined() {
        let c = cx.get_v(pattern, PropKey::Str(atom::constructor))?;
        if cx.same_value(c, me) {
            return Ok(pattern);
        }
    }
    let (p, f) = if let Kind::RegExp(r) = cx.kind_of(pattern) {
        (
            r.source.into(),
            if flags.is_undefined() {
                r.flags.into()
            } else {
                flags
            },
        )
    } else if is {
        let p = cx.get_v(pattern, PropKey::Str(atom::source))?;
        cx.root(p);
        (
            p,
            if flags.is_undefined() {
                cx.get_v(pattern, PropKey::Str(atom::flags))?
            } else {
                flags
            },
        )
    } else {
        (pattern, flags)
    };
    let legacy = !a.is_construct() || a.new_target == me;
    let o = cx.create(a, Intr::RegExpProto, Kind::Ordinary)?;
    let data = cx.regexp_data(p, f, legacy)?;
    cx.om(o).kind = Kind::RegExp(Box::new(data));
    cx.add_prop(o, LAST_INDEX, Value::int(0), W);
    Ok(o.into())
}
fn compile(cx: &mut Cx, a: &Args) -> JsResult {
    let (o, _) = this_regexp(cx, a)?;
    let mine = matches!(cx.kind(o), Kind::RegExp(r) if r.legacy && r.realm == cx.realm);
    if !mine {
        return Err(
            cx.type_error("RegExp.prototype.compile called on a subclass or on another realm")
        );
    }
    let (mut p, mut f) = (a.get(0), a.get(1));
    if let Kind::RegExp(r) = cx.kind_of(p) {
        let (s, g) = (r.source, r.flags);
        if !f.is_undefined() {
            return Err(
                cx.type_error("Cannot supply flags when constructing one RegExp from another")
            );
        }
        (p, f) = (s.into(), g.into());
    }
    let data = cx.regexp_data(p, f, true)?;
    cx.om(o).kind = Kind::RegExp(Box::new(data));
    cx.set(o, LAST_INDEX, Value::int(0))?;
    Ok(o.into())
}
fn escape(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(s) = a.get(0).as_string() else {
        return Err(cx.type_error("RegExp.escape needs a string"));
    };
    let t = cx.text(s);
    let mut out = Builder::default();
    for (i, c) in t.code_points().enumerate() {
        let ch = char::from_u32(c).unwrap_or('\0');
        let hex = match ch {
            _ if i == 0 && ch.is_ascii_alphanumeric() => true,
            '\t' | '\n' | '\x0B' | '\x0C' | '\r' => {
                out.ascii(&[b'\\', b"tnvfr"[c as usize - 9]]);
                continue;
            }
            '^' | '$' | '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
            | '/' => {
                out.ascii(&[b'\\', c as u8]);
                continue;
            }
            ',' | '-' | '=' | '<' | '>' | '#' | '&' | '!' | '%' | ':' | ';' | '@' | '~' | '\''
            | '`' | '"' => true,
            _ => crate::convert::is_space(c) || (0xD800..0xE000).contains(&c),
        };
        if !hex {
            out.code_point(c);
        } else if c < 256 {
            out.ascii(format!("\\x{c:02x}").as_bytes());
        } else {
            out.ascii(format!("\\u{c:04x}").as_bytes());
        }
    }
    Ok(cx.text_value(out.finish()))
}

/// Looks in `t` from `at` on, without touching any object.
fn find(cx: &mut Cx, p: &Program, t: &Text, at: usize, sticky: bool) -> JsResult<Option<Captures>> {
    let r = p.exec(t, at, sticky, &mut || cx.poll().is_err());
    match r {
        Ok(r) => Ok(r),
        Err(Stop::Asked) => {
            for _ in 0..1024 {
                cx.poll()?;
            }
            Err(cx.range_error("Out of memory"))
        }
        Err(Stop::Limit) => {
            Err(cx.range_error("The regular expression takes too long for this text"))
        }
    }
}
fn set_last(cx: &mut Cx, o: Object, n: usize) -> JsResult<()> {
    cx.set(o, LAST_INDEX, Value::from(n))
}
/// RegExpBuiltinExec up to the captures.
fn run(cx: &mut Cx, o: Object, t: &Text) -> JsResult<Option<Captures>> {
    let last = cx.get(o, LAST_INDEX)?;
    let last = cx.to_length(last)?;
    let (p, realm, legacy) = match cx.kind(o) {
        Kind::RegExp(r) => (r.program.clone(), r.realm, r.legacy),
        _ => return Ok(None),
    };
    let moves = p.flags & (GLOBAL | STICKY) != 0;
    let at = if moves { last } else { 0 };
    let r = if at > t.len() as u64 {
        None
    } else {
        find(cx, &p, t, at as usize, p.flags & STICKY != 0)?
    };
    match &r {
        None if moves => set_last(cx, o, 0)?,
        Some(c) => {
            if moves {
                set_last(cx, o, c[0].map_or(0, |c| c.1 as usize))?;
            }
            remember(cx, realm, legacy, t, c);
        }
        _ => {}
    }
    Ok(r)
}
fn remember(cx: &mut Cx, realm: RealmId, legacy: bool, t: &Text, c: &Captures) {
    if realm == cx.realm {
        cx.r_mut().last_match = legacy.then(|| (t.clone(), c.clone()));
    }
}
fn exec_native(cx: &mut Cx, o: Object, t: &Text, input: Value) -> JsResult {
    let Some(c) = run(cx, o, t)? else {
        return Ok(Value::NULL);
    };
    let Kind::RegExp(r) = cx.kind(o) else {
        return Ok(Value::NULL);
    };
    let p = r.program.clone();
    let input = if input.is_string() {
        input
    } else {
        cx.text_value(t.clone())
    };
    cx.root(input);
    result(cx, &p, t, input, &c)
}
/// The array that `exec` gives.
fn result(cx: &mut Cx, p: &Program, t: &Text, input: Value, c: &Captures) -> JsResult {
    let r = cx.new_array(vec![]);
    for g in c {
        let v = match g {
            Some((a, b)) => cx.text_value(t.slice(*a as usize, *b as usize)),
            None => Value::UNDEFINED,
        };
        cx.push_raw(r, v);
    }
    let at = c[0].map_or(0, |c| c.0);
    cx.add_prop(r, PropKey::Str(atom::index), Value::from(at), WEC);
    cx.add_prop(r, PropKey::Str(atom::input), input, WEC);
    let groups = if p.names.is_empty() {
        Value::UNDEFINED
    } else {
        named(cx, p, c, |cx, i| cx.item(r, i as u64))?
    };
    cx.add_prop(r, PropKey::Str(atom::groups), groups, WEC);
    if p.flags & HAS_INDICES != 0 {
        let d = cx.new_array(vec![]);
        for g in c {
            let v = match g {
                Some((a, b)) => cx.new_array(vec![Value::from(*a), Value::from(*b)]).into(),
                None => Value::UNDEFINED,
            };
            cx.push_raw(d, v);
        }
        let groups = if p.names.is_empty() {
            Value::UNDEFINED
        } else {
            named(cx, p, c, |cx, i| cx.item(d, i as u64))?
        };
        cx.add_prop(d, PropKey::Str(atom::groups), groups, WEC);
        cx.add_prop(r, PropKey::Str(atom::indices), d.into(), WEC);
    }
    Ok(r.into())
}
/// An object with the named groups. Of those with the same name, the one that took part.
fn named(
    cx: &mut Cx,
    p: &Program,
    c: &Captures,
    get: impl Fn(&mut Cx, usize) -> JsResult,
) -> JsResult {
    let o = cx.new_object_with_proto(None);
    for (n, groups) in &p.names {
        let v = match groups.iter().find(|&&g| c[g as usize].is_some()) {
            Some(&g) => get(cx, g as usize)?,
            None => Value::UNDEFINED,
        };
        let s = cx.heap.intern_text(n.clone());
        cx.root(s);
        let k = cx.key_of_str(s);
        cx.put_raw(o, k, v, WEC);
    }
    Ok(o.into())
}
/// RegExpExec: through the `exec` that scripts can see.
pub(crate) fn regexp_exec(cx: &mut Cx, o: Object, s: Value) -> JsResult {
    let f = cx.get(o, PropKey::Str(atom::exec))?;
    if f == cx.intr(Intr::RegExpExec).into() && matches!(cx.kind(o), Kind::RegExp(_)) {
        let t = cx.to_text(s)?;
        return exec_native(cx, o, &t, s);
    }
    if cx.is_callable(f) {
        let r = cx.call(f, o.into(), &[s])?;
        if !r.is_object() && !r.is_null() {
            return Err(cx.type_error("The result of exec must be an object or null"));
        }
        return Ok(r);
    }
    if !matches!(cx.kind(o), Kind::RegExp(_)) {
        return Err(cx.type_error("RegExp.prototype.exec called on incompatible receiver"));
    }
    let t = cx.to_text(s)?;
    exec_native(cx, o, &t, s)
}
/// AdvanceStringIndex.
fn step(t: &Text, i: u64, unicode: bool) -> u64 {
    if unicode && i < t.len() as u64 {
        i + t.code_point(i as usize).1 as u64
    } else {
        i + 1
    }
}
/// After an empty match.
fn advance(cx: &mut Cx, rx: Object, t: &Text, unicode: bool) -> JsResult<()> {
    let i = cx.get(rx, LAST_INDEX)?;
    let i = cx.to_length(i)?;
    cx.set(rx, LAST_INDEX, Value::number(step(t, i, unicode) as f64))
}
fn flags_of(cx: &mut Cx, o: Object) -> JsResult<Text> {
    let f = cx.get(o, PropKey::Str(atom::flags))?;
    cx.to_text(f)
}
fn has(f: &Text, c: u8) -> bool {
    f.units().any(|x| x == c as u16)
}
/// All the matches of an untouched expression with `g`, or the only one without it.
fn all(
    cx: &mut Cx,
    o: Object,
    t: &Text,
    f: &mut dyn FnMut(&mut Cx, &Captures) -> JsResult<()>,
) -> JsResult<()> {
    let (p, realm, legacy) = match cx.kind(o) {
        Kind::RegExp(r) => (r.program.clone(), r.realm, r.legacy),
        _ => return Ok(()),
    };
    if p.flags & GLOBAL == 0 {
        if let Some(c) = run(cx, o, t)? {
            f(cx, &c)?;
        }
        return Ok(());
    }
    let sticky = p.flags & STICKY != 0;
    let unicode = p.flags & (UNICODE | SETS) != 0;
    let mut at = 0;
    let mut last = None;
    set_last(cx, o, 0)?;
    while at <= t.len() {
        cx.poll()?;
        let Some(c) = find(cx, &p, t, at, sticky)? else {
            break;
        };
        let (a, b) = c[0].unwrap_or_default();
        at = b as usize;
        if a == b {
            at = step(t, at as u64, unicode) as usize;
        }
        f(cx, &c)?;
        last = Some(c);
    }
    if let Some(c) = last {
        remember(cx, realm, legacy, t, &c);
    }
    Ok(())
}
fn match_(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this_object(cx, a)?;
    let s = cx.to_string(a.get(0))?;
    cx.root(s);
    let t = cx.text(s);
    let f = flags_of(cx, o)?;
    if !has(&f, b'g') {
        return regexp_exec(cx, o, s.into());
    }
    let r = cx.new_array(vec![]);
    if cx.pristine(o) {
        let mut any = false;
        all(cx, o, &t, &mut |cx, c| {
            let (a, b) = c[0].unwrap_or_default();
            let n = cx.tmp.len();
            let v = cx.text_value(t.slice(a as usize, b as usize));
            cx.push_raw(r, v);
            cx.tmp.truncate(n);
            any = true;
            Ok(())
        })?;
        return Ok(if any { r.into() } else { Value::NULL });
    }
    let unicode = has(&f, b'u') || has(&f, b'v');
    set_last(cx, o, 0)?;
    let mut any = false;
    loop {
        cx.poll()?;
        let n = cx.tmp.len();
        let m = regexp_exec(cx, o, s.into())?;
        let Some(m) = m.as_object() else {
            return Ok(if any { r.into() } else { Value::NULL });
        };
        any = true;
        let v = cx.item(m, 0)?;
        let v = cx.to_string(v)?;
        cx.push_raw(r, v.into());
        if v == atom::empty || cx.text(v).is_empty() {
            advance(cx, o, &t, unicode)?;
        }
        cx.tmp.truncate(n);
    }
}
fn match_all(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this_object(cx, a)?;
    let s = cx.to_string(a.get(0))?;
    cx.root(s);
    let c = cx.species(o, Intr::RegExp)?;
    let f = cx.get(o, PropKey::Str(atom::flags))?;
    let f = cx.to_string(f)?;
    cx.root(f);
    let m = cx.construct(c, &[o.into(), f.into()])?;
    let last = cx.get(o, LAST_INDEX)?;
    let last = cx.to_length(last)?;
    let Some(rx) = m.as_object() else {
        return Ok(Value::UNDEFINED);
    };
    cx.set(rx, LAST_INDEX, Value::number(last as f64))?;
    let ft = cx.text(f);
    let it = cx.new_iter(IterKind::RegExp, IterItem::Values, m);
    if let Kind::Iter(i) = &mut cx.om(it).kind {
        i.text = s.into();
        i.global = has(&ft, b'g');
        i.unicode = has(&ft, b'u') || has(&ft, b'v');
    }
    Ok(it.into())
}
fn search(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this_object(cx, a)?;
    let s = cx.to_string(a.get(0))?;
    cx.root(s);
    let before = cx.get(o, LAST_INDEX)?;
    if !cx.same_value(before, Value::int(0)) {
        set_last(cx, o, 0)?;
    }
    let r = regexp_exec(cx, o, s.into())?;
    let now = cx.get(o, LAST_INDEX)?;
    if !cx.same_value(before, now) {
        cx.set(o, LAST_INDEX, before)?;
    }
    if r.is_null() {
        Ok(Value::int(-1))
    } else {
        cx.get_v(r, PropKey::Str(atom::index))
    }
}
fn split(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this_object(cx, a)?;
    let s = cx.to_string(a.get(0))?;
    cx.root(s);
    let t = cx.text(s);
    let limit = |cx: &mut Cx| -> JsResult<u32> {
        if a.get(1).is_undefined() {
            Ok(u32::MAX)
        } else {
            cx.to_uint32(a.get(1))
        }
    };
    let c = cx.species(o, Intr::RegExp)?;
    let out = cx.new_array(vec![]);
    let push = |cx: &mut Cx, v: Value| -> u32 {
        cx.push_raw(out, v);
        match cx.kind(out) {
            Kind::Array(n) => *n,
            _ => 0,
        }
    };
    if cx.pristine(o) && c == cx.intr(Intr::RegExp).into() && !a.get(1).is_object() {
        let Kind::RegExp(r) = cx.kind(o) else {
            return Ok(out.into());
        };
        let p = r.program.clone();
        let limit = limit(cx)?;
        if limit == 0 {
            return Ok(out.into());
        }
        if t.is_empty() {
            if find(cx, &p, &t, 0, true)?.is_none() {
                push(cx, s.into());
            }
            return Ok(out.into());
        }
        let unicode = p.flags & (UNICODE | SETS) != 0;
        let (mut from, mut at) = (0, 0);
        while at < t.len() {
            cx.poll()?;
            let Some(c) = find(cx, &p, &t, at, false)? else {
                break;
            };
            let (a, b) = c[0].map_or((0, 0), |c| (c.0 as usize, c.1 as usize));
            if a >= t.len() {
                break;
            }
            if b == from {
                at = step(&t, a.max(at) as u64, unicode) as usize;
                continue;
            }
            // An empty match in the middle of nothing: the next one starts further on.
            let n = cx.tmp.len();
            let v = cx.text_value(t.slice(from, a));
            if push(cx, v) == limit {
                return Ok(out.into());
            }
            for g in &c[1..] {
                let v = match g {
                    Some((a, b)) => cx.text_value(t.slice(*a as usize, *b as usize)),
                    None => Value::UNDEFINED,
                };
                if push(cx, v) == limit {
                    return Ok(out.into());
                }
            }
            cx.tmp.truncate(n);
            from = b;
            at = if a == b {
                step(&t, b as u64, unicode) as usize
            } else {
                b
            };
        }
        let v = cx.text_value(t.slice(from, t.len()));
        push(cx, v);
        return Ok(out.into());
    }
    let f = flags_of(cx, o)?;
    let unicode = has(&f, b'u') || has(&f, b'v');
    let mut new = Builder::default();
    new.text(&f);
    if !has(&f, b'y') {
        new.unit(b'y' as u16);
    }
    let new = cx.text_value(new.finish());
    let rx = cx.construct(c, &[o.into(), new])?;
    let limit = limit(cx)?;
    if limit == 0 {
        return Ok(out.into());
    }
    let Some(rx) = rx.as_object() else {
        return Ok(out.into());
    };
    if t.is_empty() {
        if regexp_exec(cx, rx, s.into())?.is_null() {
            push(cx, s.into());
        }
        return Ok(out.into());
    }
    let (mut p, mut q) = (0usize, 0usize);
    while q < t.len() {
        cx.poll()?;
        let n = cx.tmp.len();
        set_last(cx, rx, q)?;
        let z = regexp_exec(cx, rx, s.into())?;
        let Some(z) = z.as_object() else {
            q = step(&t, q as u64, unicode) as usize;
            continue;
        };
        let e = cx.get(rx, LAST_INDEX)?;
        let e = cx.to_length(e)?.min(t.len() as u64) as usize;
        if e == p {
            q = step(&t, q as u64, unicode) as usize;
            continue;
        }
        let v = cx.text_value(t.slice(p, q));
        if push(cx, v) == limit {
            return Ok(out.into());
        }
        p = e;
        for i in 1..cx.length_of(z)?.max(1) {
            let v = cx.get_index(z, i)?;
            if push(cx, v) == limit {
                return Ok(out.into());
            }
        }
        q = p;
        cx.tmp.truncate(n);
    }
    let v = cx.text_value(t.slice(p, t.len()));
    push(cx, v);
    Ok(out.into())
}

/// What `$1`, `$&` and the like stand for.
pub(crate) struct Match<'a> {
    pub text: &'a Text,
    pub from: usize,
    pub to: usize,
    /// From the first group on.
    pub groups: &'a [Option<Text>],
    pub named: Value,
}
/// GetSubstitution.
pub(crate) fn substitute(cx: &mut Cx, out: &mut Builder, m: &Match, with: &Text) -> JsResult<()> {
    let n = with.len();
    let mut i = 0;
    while i < n {
        let c = with.at(i);
        if c != b'$' as u16 || i + 1 >= n {
            out.unit(c);
            i += 1;
            continue;
        }
        let d = with.at(i + 1);
        i += 2;
        match u8::try_from(d).unwrap_or(0) {
            b'$' => out.unit(c),
            b'&' => out.part(m.text, m.from, m.to),
            b'`' => out.part(m.text, 0, m.from),
            b'\'' => out.part(m.text, m.to, m.text.len()),
            x @ b'0'..=b'9' => {
                let mut k = (x - b'0') as usize;
                if let Some(y @ 48..=57) = with.get(i) {
                    let two = k * 10 + (y - 48) as usize;
                    if (1..=m.groups.len()).contains(&two) {
                        k = two;
                        i += 1;
                    }
                }
                if (1..=m.groups.len()).contains(&k) {
                    if let Some(t) = &m.groups[k - 1] {
                        out.text(t);
                    }
                } else {
                    out.unit(c);
                    out.unit(d);
                }
            }
            b'<' if !m.named.is_undefined() => match with.index_of(&">".into(), i) {
                None => out.ascii(b"$<"),
                Some(end) => {
                    let k = cx.text_value(with.slice(i, end));
                    let k = cx.to_key(k)?;
                    let v = cx.get_v(m.named, k)?;
                    if !v.is_undefined() {
                        let t = cx.to_text(v)?;
                        out.text(&t);
                    }
                    i = end + 1;
                }
            },
            _ => {
                out.unit(c);
                out.unit(d);
            }
        }
        if out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
    }
    Ok(())
}
fn replace(cx: &mut Cx, a: &Args) -> JsResult {
    let o = this_object(cx, a)?;
    let s = cx.to_string(a.get(0))?;
    cx.root(s);
    let t = cx.text(s);
    let mut with = a.get(1);
    let call = cx.is_callable(with);
    if !call {
        with = cx.to_string(with)?.into();
        cx.root(with);
    }
    let wt = if call { "".into() } else { cx.to_text(with)? };
    let mut out = Builder::default();
    let mut next = 0;
    if cx.pristine(o) {
        let Kind::RegExp(r) = cx.kind(o) else {
            return Ok(s.into());
        };
        let p = r.program.clone();
        let plain = !call && !has(&wt, b'$');
        all(cx, o, &t, &mut |cx, c| {
            let (a, b) = c[0].map_or((0, 0), |c| (c.0 as usize, c.1 as usize));
            out.part(&t, next, a);
            next = b;
            if plain {
                out.text(&wt);
            } else {
                let n = cx.tmp.len();
                let get = |g: &Option<(u32, u32)>| g.map(|(a, b)| t.slice(a as usize, b as usize));
                let named = |cx: &mut Cx| {
                    if p.names.is_empty() {
                        return Ok(Value::UNDEFINED);
                    }
                    named(cx, &p, c, |cx, i| {
                        Ok(match get(&c[i]) {
                            Some(t) => cx.text_value(t),
                            None => Value::UNDEFINED,
                        })
                    })
                };
                if call {
                    let mut args = Vec::with_capacity(c.len() + 3);
                    for g in c {
                        let v = match get(g) {
                            Some(t) => cx.text_value(t),
                            None => Value::UNDEFINED,
                        };
                        cx.root(v);
                        args.push(v);
                    }
                    args.push(Value::from(a));
                    args.push(s.into());
                    let g = named(cx)?;
                    if !g.is_undefined() {
                        args.push(g);
                    }
                    let r = cx.call(with, Value::UNDEFINED, &args)?;
                    let r = cx.to_text(r)?;
                    out.text(&r);
                } else {
                    let groups: Vec<_> = c[1..].iter().map(get).collect();
                    let named = named(cx)?;
                    substitute(
                        cx,
                        &mut out,
                        &Match {
                            text: &t,
                            from: a,
                            to: b,
                            groups: &groups,
                            named,
                        },
                        &wt,
                    )?;
                }
                cx.tmp.truncate(n);
            }
            if out.len() > cx.max_string() {
                return Err(cx.range_error("Invalid string length"));
            }
            Ok(())
        })?;
        if next == 0 && out.len() == 0 {
            return Ok(s.into());
        }
        out.part(&t, next, t.len());
        return Ok(cx.text_value(out.finish()));
    }
    let f = flags_of(cx, o)?;
    let global = has(&f, b'g');
    let unicode = has(&f, b'u') || has(&f, b'v');
    if global {
        set_last(cx, o, 0)?;
    }
    let mut results = vec![];
    loop {
        cx.poll()?;
        let r = regexp_exec(cx, o, s.into())?;
        let Some(r) = r.as_object() else { break };
        cx.root(r);
        results.push(r);
        if !global {
            break;
        }
        let m = cx.item(r, 0)?;
        if cx.to_text(m)?.is_empty() {
            advance(cx, o, &t, unicode)?;
        }
    }
    for r in results {
        cx.poll()?;
        let count = cx.length_of(r)?.max(1);
        let m = cx.item(r, 0)?;
        let m = cx.to_string(m)?;
        cx.root(m);
        let mt = cx.text(m);
        let pos = cx.get(r, PropKey::Str(atom::index))?;
        let pos = cx.to_integer(pos)?.clamp(0.0, t.len() as f64) as usize;
        let mut args = vec![m.into()];
        let mut groups = vec![];
        for i in 1..count {
            cx.poll()?;
            let v = cx.get_index(r, i)?;
            if v.is_undefined() {
                groups.push(None);
                args.push(v);
            } else {
                let v = cx.to_string(v)?;
                cx.root(v);
                groups.push(Some(cx.text(v)));
                args.push(v.into());
            }
        }
        let named = cx.get(r, PropKey::Str(atom::groups))?;
        let mut new = Builder::default();
        if call {
            args.push(Value::from(pos));
            args.push(s.into());
            if !named.is_undefined() {
                args.push(named);
            }
            let r = cx.call(with, Value::UNDEFINED, &args)?;
            let r = cx.to_text(r)?;
            new.text(&r);
        } else {
            let named = if named.is_undefined() {
                named
            } else {
                cx.to_object(named)?.into()
            };
            let to = (pos + mt.len()).min(t.len());
            // `$&` is what `exec` said, which may not be what is there.
            let there = Match {
                text: &t,
                from: pos,
                to,
                groups: &groups,
                named,
            };
            if t.slice(pos, to) == mt {
                substitute(cx, &mut new, &there, &wt)?;
            } else {
                let mut full = Builder::default();
                full.part(&t, 0, pos);
                full.text(&mt);
                full.part(&t, to, t.len());
                let full = full.finish();
                substitute(
                    cx,
                    &mut new,
                    &Match {
                        text: &full,
                        to: pos + mt.len(),
                        ..there
                    },
                    &wt,
                )?;
            }
        }
        if pos >= next {
            out.part(&t, next, pos);
            out.text(&new.finish());
            next = pos + mt.len();
        }
        if out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
    }
    out.part(&t, next, t.len());
    Ok(cx.text_value(out.finish()))
}
