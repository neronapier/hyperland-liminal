//! `JSON`.
use super::base::is_array;
use super::*;
use crate::text::{Builder, Text, push_code_point};

impl Cx {
    pub(crate) fn init_json(&mut self) {
        let j = self.namespace("JSON");
        self.methods(
            j,
            &[
                ("parse", 2, parse),
                ("stringify", 3, stringify),
                ("rawJSON", 1, raw),
                ("isRawJSON", 1, |cx, a| {
                    Ok(matches!(cx.kind_of(a.get(0)), Kind::RawJson).into())
                }),
            ],
        );
    }
    /// `JSON.parse` for the host. Fails with a `SyntaxError`.
    pub fn parse_json(&mut self, text: &str) -> JsResult {
        self.parse_json_text(&text.into(), false).map(|p| p.0)
    }
    /// `JSON.stringify` for the host; nothing if the value has no JSON, as a function.
    pub fn stringify_json(&mut self, v: Value) -> JsResult<Option<String>> {
        let r = write_json(self, v, Value::UNDEFINED, Value::UNDEFINED)?;
        Ok(r.as_string().map(|s| self.text(s).to_string()))
    }
    fn parse_json_text(&mut self, t: &Text, spans: bool) -> JsResult<(Value, Span)> {
        let ascii;
        let units;
        match t {
            Text::L(s) => {
                ascii = s.clone();
                Parser {
                    t: &ascii[..],
                    i: 0,
                    spans,
                    stack: vec![],
                }
                .run(self)
            }
            Text::U(s) => {
                units = s.clone();
                Parser {
                    t: &units[..],
                    i: 0,
                    spans,
                    stack: vec![],
                }
                .run(self)
            }
        }
    }
}

/// What a reviver receives in `context.source`: where each primitive was, in the shape of the value.
#[derive(Default)]
struct Span {
    value: Value,
    source: Option<(usize, usize)>,
    items: Vec<Span>,
    keys: Vec<(PropKey, Span)>,
}
impl Drop for Span {
    /// Without recursion, however deep it is.
    fn drop(&mut self) {
        let mut todo = std::mem::take(&mut self.items);
        todo.extend(self.keys.drain(..).map(|k| k.1));
        while let Some(mut s) = todo.pop() {
            todo.append(&mut s.items);
            todo.extend(s.keys.drain(..).map(|k| k.1));
        }
    }
}
/// A container half way through.
struct Open {
    o: Object,
    is_array: bool,
    key: PropKey,
    span: Span,
}
trait Unit: Copy + Into<u32> {}
impl Unit for u8 {}
impl Unit for u16 {}

/// Without recursion: a text with a million brackets only costs memory.
struct Parser<'a, T> {
    t: &'a [T],
    i: usize,
    spans: bool,
    stack: Vec<Open>,
}
impl<T: Unit> Parser<'_, T> {
    #[inline]
    fn peek(&self) -> u32 {
        self.t.get(self.i).map_or(u32::MAX, |&c| c.into())
    }
    fn space(&mut self) {
        while matches!(self.peek(), 32 | 9 | 10 | 13) {
            self.i += 1;
        }
    }
    fn fail<R>(&self, cx: &mut Cx) -> JsResult<R> {
        Err(cx.syntax_error(match self.t.get(self.i) {
            None => "Unexpected end of JSON input".to_string(),
            Some(&c) => {
                let c = char::from_u32(c.into()).unwrap_or('\u{FFFD}');
                format!("Unexpected token '{c}' in JSON at position {}", self.i)
            }
        }))
    }
    /// Before another container: there may be millions, one in another.
    fn room(&self, cx: &mut Cx) -> JsResult<()> {
        if self.stack.len() == self.stack.capacity() {
            cx.reserve(self.stack.len() * 3 * size_of::<Open>())?;
        }
        Ok(())
    }
    fn run(mut self, cx: &mut Cx) -> JsResult<(Value, Span)> {
        // The containers keep alive what they hold; this one, the outermost.
        loop {
            self.space();
            cx.poll()?;
            let start = self.i;
            let mut span = Span::default();
            let v = match self.peek() {
                0x7B => {
                    self.i += 1;
                    let o = cx.new_object();
                    self.room(cx)?;
                    self.stack.push(Open {
                        o,
                        is_array: false,
                        key: PropKey::Index(0),
                        span,
                    });
                    self.space();
                    if self.peek() != 0x7D {
                        self.key(cx)?;
                        continue;
                    }
                    self.i += 1;
                    let Some(open) = self.stack.pop() else {
                        return self.fail(cx);
                    };
                    span = open.span;
                    open.o.into()
                }
                0x5B => {
                    self.i += 1;
                    let o = cx.new_array(vec![]);
                    self.room(cx)?;
                    self.stack.push(Open {
                        o,
                        is_array: true,
                        key: PropKey::Index(0),
                        span,
                    });
                    self.space();
                    if self.peek() != 0x5D {
                        continue;
                    }
                    self.i += 1;
                    let Some(open) = self.stack.pop() else {
                        return self.fail(cx);
                    };
                    span = open.span;
                    open.o.into()
                }
                0x22 => {
                    let t = self.string(cx)?;
                    cx.text_value(t)
                }
                0x2D | 0x30..=0x39 => self.number(cx)?,
                0x74 => self.word(cx, "true", Value::TRUE)?,
                0x66 => self.word(cx, "false", Value::FALSE)?,
                0x6E => self.word(cx, "null", Value::NULL)?,
                _ => return self.fail(cx),
            };
            if !v.is_object() {
                span.source = Some((start, self.i));
            }
            span.value = v;
            // A finished value: it goes into its container, which may finish as well.
            let mut v = v;
            loop {
                self.space();
                let Some(top) = self.stack.last_mut() else {
                    if self.i < self.t.len() {
                        return self.fail(cx);
                    }
                    return Ok((v, span));
                };
                if top.is_array {
                    cx.push_raw(top.o, v);
                    if self.spans {
                        top.span.items.push(span);
                    }
                } else {
                    let key = top.key;
                    if matches!(key, PropKey::Str(_)) && cx.find(top.o, key).is_none() {
                        cx.add_prop(top.o, key, v, WEC);
                    } else {
                        cx.put_raw(top.o, key, v, WEC);
                    }
                    if self.spans {
                        top.span.keys.retain(|k| k.0 != key);
                        top.span.keys.push((key, span));
                    }
                }
                let is_array = top.is_array;
                match self.peek() {
                    0x2C => {
                        self.i += 1;
                        if !is_array {
                            self.space();
                            self.key(cx)?;
                        }
                        break;
                    }
                    0x5D if is_array => {}
                    0x7D if !is_array => {}
                    _ => return self.fail(cx),
                }
                self.i += 1;
                let Some(open) = self.stack.pop() else {
                    return self.fail(cx);
                };
                v = open.o.into();
                span = open.span;
                span.value = v;
            }
            // What is already in a container does not need more roots.
            if let Some(first) = self.stack.first() {
                let first = first.o.into();
                if cx.tmp.len() > 4096 + self.stack.len() * 2
                    && let Some(at) = cx.tmp.iter().rposition(|v| *v == first)
                {
                    cx.tmp.truncate(at + 1);
                    for o in &self.stack {
                        cx.tmp.push(o.o.into());
                    }
                }
            }
        }
    }
    fn key(&mut self, cx: &mut Cx) -> JsResult<()> {
        if self.peek() != 0x22 {
            return self.fail(cx);
        }
        let t = self.string(cx)?;
        let s = cx.heap.intern_text(t);
        let key = cx.key_of_str(s);
        cx.root(s);
        if let Some(top) = self.stack.last_mut() {
            top.key = key;
        }
        self.space();
        if self.peek() != 0x3A {
            return self.fail(cx);
        }
        self.i += 1;
        Ok(())
    }
    fn word(&mut self, cx: &mut Cx, w: &str, v: Value) -> JsResult {
        for c in w.bytes() {
            if self.peek() != c as u32 {
                return self.fail(cx);
            }
            self.i += 1;
        }
        Ok(v)
    }
    fn digits(&mut self) -> bool {
        let from = self.i;
        while matches!(self.peek(), 0x30..=0x39) {
            self.i += 1;
        }
        self.i > from
    }
    fn number(&mut self, cx: &mut Cx) -> JsResult {
        let start = self.i;
        if self.peek() == 0x2D {
            self.i += 1;
        }
        if self.peek() == 0x30 {
            self.i += 1;
        } else if !self.digits() {
            return self.fail(cx);
        }
        let mut simple = self.i - start < 10;
        if self.peek() == 0x2E {
            simple = false;
            self.i += 1;
            if !self.digits() {
                return self.fail(cx);
            }
        }
        if matches!(self.peek(), 0x65 | 0x45) {
            simple = false;
            self.i += 1;
            if matches!(self.peek(), 0x2B | 0x2D) {
                self.i += 1;
            }
            if !self.digits() {
                return self.fail(cx);
            }
        }
        let text = &self.t[start..self.i];
        if simple {
            let neg = text[0].into() == 0x2D;
            let n = text[neg as usize..]
                .iter()
                .fold(0i32, |n, &c| n * 10 + (c.into() as i32 - 48));
            if n != 0 || !neg {
                return Ok(Value::int(if neg { -n } else { n }));
            }
        }
        let s: String = text
            .iter()
            .filter_map(|&c| char::from_u32(c.into()))
            .collect();
        Ok(Value::number(s.parse().unwrap_or(f64::NAN)))
    }
    fn string(&mut self, cx: &mut Cx) -> JsResult<Text> {
        self.i += 1;
        let start = self.i;
        let mut wide = false;
        loop {
            match self.peek() {
                0x22 => {
                    let s = &self.t[start..self.i];
                    self.i += 1;
                    return Ok(if wide {
                        Text::from_units(&s.iter().map(|&c| c.into() as u16).collect::<Vec<_>>())
                    } else {
                        Text::L(s.iter().map(|&c| c.into() as u8).collect())
                    });
                }
                0x5C => break,
                0..=0x1F | u32::MAX => return self.fail(cx),
                c => {
                    wide |= c > 255;
                    self.i += 1;
                }
            }
        }
        let mut out: Vec<u16> = self.t[start..self.i]
            .iter()
            .map(|&c| c.into() as u16)
            .collect();
        loop {
            let c = self.peek();
            match c {
                0x22 => {
                    self.i += 1;
                    return Ok(Text::from_units(&out));
                }
                0x5C => {
                    self.i += 1;
                    let c = match self.peek() {
                        c @ (0x22 | 0x5C | 0x2F) => c,
                        0x62 => 8,
                        0x66 => 12,
                        0x6E => 10,
                        0x72 => 13,
                        0x74 => 9,
                        0x75 => {
                            let mut v = 0;
                            for _ in 0..4 {
                                self.i += 1;
                                let Some(d) =
                                    char::from_u32(self.peek()).and_then(|c| c.to_digit(16))
                                else {
                                    return self.fail(cx);
                                };
                                v = v * 16 + d;
                            }
                            v
                        }
                        _ => return self.fail(cx),
                    };
                    self.i += 1;
                    push_code_point(&mut out, c);
                }
                0..=0x1F | u32::MAX => return self.fail(cx),
                c => {
                    out.push(c as u16);
                    self.i += 1;
                }
            }
        }
    }
}

fn parse(cx: &mut Cx, a: &Args) -> JsResult {
    let t = cx.to_text(a.get(0))?;
    let f = a.get(1);
    let revive = cx.is_callable(f);
    let (v, span) = cx.parse_json_text(&t, revive)?;
    if !revive {
        return Ok(v);
    }
    let root = cx.new_object();
    let key = PropKey::Str(atom::empty);
    cx.put_raw(root, key, v, WEC);
    revive_at(cx, root, key, f, Some(&span), &t)
}
fn revive_at(
    cx: &mut Cx,
    holder: Object,
    key: PropKey,
    f: Value,
    span: Option<&Span>,
    t: &Text,
) -> JsResult {
    cx.check_stack()?;
    cx.poll()?;
    let v = cx.get(holder, key)?;
    cx.root(v);
    // If somebody has changed the value, the text no longer speaks of it.
    let span = span.filter(|s| cx.same_value(s.value, v));
    let ctx = cx.new_object();
    if let Some(o) = v.as_object() {
        let keys = if is_array(cx, v)? {
            (0..cx.length_of(o)?).map(|i| cx.index_key(i)).collect()
        } else {
            let mut keys = vec![];
            for k in cx.own_keys(o)? {
                if !matches!(k, PropKey::Sym(_))
                    && cx
                        .get_own_property(o, k)?
                        .is_some_and(|d| d.enumerable == Some(true))
                {
                    keys.push(k);
                }
            }
            keys
        };
        for k in keys {
            let inner = span.and_then(|s| match k {
                PropKey::Index(i) if s.keys.is_empty() => s.items.get(i as usize),
                _ => s.keys.iter().find(|x| x.0 == k).map(|x| &x.1),
            });
            let n = cx.tmp.len();
            let r = revive_at(cx, o, k, f, inner, t)?;
            if r.is_undefined() {
                cx.delete_property(o, k)?;
            } else {
                cx.create_data(o, k, r)?;
            }
            cx.tmp.truncate(n);
        }
    } else if let Some((a, b)) = span.and_then(|s| s.source) {
        let s = cx.text_value(t.slice(a, b));
        cx.put_raw(ctx, PropKey::Str(atom::source), s, WEC);
    }
    let k = cx.key_value(key);
    cx.call(f, holder.into(), &[k, v, ctx.into()])
}
fn raw(cx: &mut Cx, a: &Args) -> JsResult {
    let s = cx.to_string(a.get(0))?;
    let t = cx.text(s);
    let edge = |i: usize| matches!(t.get(i), None | Some(9 | 10 | 13 | 32));
    let starts = |c: u8| t.get(0) == Some(c as u16);
    if edge(0) || edge(t.len() - 1) || starts(b'{') || starts(b'[') {
        return Err(cx.syntax_error("Invalid value for JSON.rawJSON"));
    }
    cx.parse_json_text(&t, false)?;
    let o = cx.new_kind(None, Kind::RawJson, 0);
    cx.put_raw(o, PropKey::Str(atom::raw_json), s.into(), E);
    cx.om(o).flags &= !EXTENSIBLE;
    Ok(o.into())
}

struct Writer {
    out: Builder,
    gap: Text,
    replacer: Value,
    only: Option<Vec<PropKey>>,
    stack: Vec<Object>,
}
impl Writer {
    fn ascii(&mut self, s: &[u8]) {
        self.out.ascii(s);
    }
    fn quote(&mut self, t: &Text) {
        self.ascii(b"\"");
        let plain = |c: u8| c >= 0x20 && c != b'"' && c != b'\\';
        if let Text::L(s) = t
            && s.iter().all(|&c| plain(c))
        {
            self.ascii(s);
            return self.ascii(b"\"");
        }
        for (i, c) in t.units().enumerate() {
            let short = match c {
                8 => b"\\b",
                9 => b"\\t",
                10 => b"\\n",
                12 => b"\\f",
                13 => b"\\r",
                0x22 => b"\\\"",
                0x5C => b"\\\\",
                0..=0x1F => {
                    self.ascii(format!("\\u{c:04x}").as_bytes());
                    continue;
                }
                0xD800..=0xDFFF => {
                    let pair = if c < 0xDC00 {
                        matches!(t.get(i + 1), Some(0xDC00..=0xDFFF))
                    } else {
                        i > 0 && matches!(t.get(i - 1), Some(0xD800..=0xDBFF))
                    };
                    if pair {
                        self.out.unit(c);
                    } else {
                        self.ascii(format!("\\u{c:04x}").as_bytes());
                    }
                    continue;
                }
                _ => {
                    self.out.unit(c);
                    continue;
                }
            };
            self.ascii(short);
        }
        self.ascii(b"\"");
    }
    fn line(&mut self) {
        if self.gap.is_empty() {
            return;
        }
        self.ascii(b"\n");
        let gap = self.gap.clone();
        for _ in 0..self.stack.len() {
            self.out.text(&gap);
        }
    }
    /// False if the value has no JSON.
    fn value(
        &mut self,
        cx: &mut Cx,
        holder: Option<Object>,
        key: PropKey,
        mut v: Value,
    ) -> JsResult<bool> {
        if self.out.len() > cx.max_string() {
            return Err(cx.range_error("Invalid string length"));
        }
        cx.poll()?;
        if v.is_object() || v.as_bigint().is_some() {
            let f = cx.get_v(v, PropKey::Str(atom::to_json))?;
            if cx.is_callable(f) {
                let k = cx.key_value(key);
                v = cx.call(f, v, &[k])?;
            }
        }
        if !self.replacer.is_undefined() {
            let holder = match holder {
                Some(h) => h,
                None => {
                    let h = cx.new_object();
                    cx.put_raw(h, key, v, WEC);
                    h
                }
            };
            let k = cx.key_value(key);
            v = cx.call(self.replacer, holder.into(), &[k, v])?;
        }
        match cx.kind_of(v) {
            Kind::Primitive(p) => {
                let p = *p;
                if p.is_number() {
                    v = Value::number(cx.to_number(v)?);
                } else if p.is_string() {
                    v = cx.to_string(v)?.into();
                } else if p.as_bool().is_some() || p.as_bigint().is_some() {
                    v = p;
                }
            }
            Kind::RawJson => {
                let t = cx.get_v(v, PropKey::Str(atom::raw_json))?;
                let t = cx.to_text(t)?;
                self.out.text(&t);
                return Ok(true);
            }
            _ => {}
        }
        if let Some(s) = v.as_string() {
            let t = cx.text(s);
            self.quote(&t);
        } else if let Some(i) = v.as_int() {
            self.ascii(i.to_string().as_bytes());
        } else if let Some(f) = v.as_number() {
            let s = if f.is_finite() {
                crate::convert::number_to_string(f)
            } else {
                "null".into()
            };
            self.ascii(s.as_bytes());
        } else if let Some(b) = v.as_bool() {
            self.ascii(if b { b"true" } else { b"false" });
        } else if v.is_null() {
            self.ascii(b"null");
        } else if v.as_bigint().is_some() {
            return Err(cx.type_error("Do not know how to serialize a BigInt"));
        } else if let Some(o) = v.as_object().filter(|_| !cx.is_callable(v)) {
            self.object(cx, o)?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }
    fn object(&mut self, cx: &mut Cx, o: Object) -> JsResult<()> {
        cx.check_stack()?;
        if self.stack.contains(&o) {
            return Err(cx.type_error("Converting circular structure to JSON"));
        }
        self.stack.push(o);
        cx.root(o);
        let mut any = false;
        let array = is_array(cx, o.into())?;
        self.ascii(if array { b"[" } else { b"{" });
        if array {
            for i in 0..cx.length_of(o)? {
                let n = cx.tmp.len();
                if any {
                    self.ascii(b",");
                }
                any = true;
                self.line();
                let v = cx.item(o, i)?;
                cx.root(v);
                let k = cx.index_key(i);
                if !self.value(cx, Some(o), k, v)? {
                    self.ascii(b"null");
                }
                cx.tmp.truncate(n);
            }
        } else {
            let keys = match &self.only {
                Some(k) => k.clone(),
                None => {
                    let exotic = cx.has_flag(o, EXOTIC);
                    let mut keys = cx.own_keys(o)?;
                    let mut fail = None;
                    keys.retain(|&k| {
                        if matches!(k, PropKey::Sym(_)) || fail.is_some() {
                            return false;
                        }
                        if !exotic {
                            return cx.find(o, k).is_some_and(|(_, a)| a & E != 0);
                        }
                        match cx.get_own_property(o, k) {
                            Ok(d) => d.is_some_and(|d| d.enumerable == Some(true)),
                            Err(e) => {
                                fail = Some(e);
                                false
                            }
                        }
                    });
                    if let Some(e) = fail {
                        return Err(e);
                    }
                    keys
                }
            };
            for k in keys {
                let n = cx.tmp.len();
                let v = cx.get(o, k)?;
                cx.root(v);
                // If it turns out to have no value, what was written goes away.
                let mark = self.out.len();
                if any {
                    self.ascii(b",");
                }
                self.line();
                let kt = match k {
                    PropKey::Str(s) => cx.text(s),
                    _ => cx.key_text(k).as_str().into(),
                };
                self.quote(&kt);
                self.ascii(if self.gap.is_empty() { b":" } else { b": " });
                if self.value(cx, Some(o), k, v)? {
                    any = true;
                } else {
                    self.out.truncate(mark);
                }
                cx.tmp.truncate(n);
            }
        }
        self.stack.pop();
        if any {
            self.line();
        }
        self.ascii(if array { b"]" } else { b"}" });
        Ok(())
    }
    fn new() -> Writer {
        Writer {
            out: Builder::default(),
            gap: "".into(),
            replacer: Value::UNDEFINED,
            only: None,
            stack: vec![],
        }
    }
}
fn write_json(cx: &mut Cx, v: Value, replacer: Value, space: Value) -> JsResult {
    let mut w = Writer::new();
    if cx.is_callable(replacer) {
        w.replacer = replacer;
    } else if is_array(cx, replacer)?
        && let Some(o) = replacer.as_object()
    {
        let mut keys: Vec<PropKey> = vec![];
        for i in 0..cx.length_of(o)? {
            let v = cx.item(o, i)?;
            let fine = v.is_string()
                || v.is_number()
                || matches!(cx.kind_of(v), Kind::Primitive(p) if p.is_string() || p.is_number());
            if fine {
                let s = cx.to_string(v)?;
                let k = cx.key_of_str(s);
                if let PropKey::Str(s) = k {
                    cx.root(s);
                }
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        w.only = Some(keys);
    }
    let mut space = space;
    if let Kind::Primitive(p) = cx.kind_of(space) {
        if p.is_number() {
            space = Value::number(cx.to_number(space)?);
        } else if p.is_string() {
            space = cx.to_string(space)?.into();
        }
    }
    if space.is_number() {
        let n = cx.to_integer(space)?.clamp(0.0, 10.0) as usize;
        w.gap = " ".repeat(n).as_str().into();
    } else if let Some(s) = space.as_string() {
        let t = cx.text(s);
        w.gap = t.slice(0, t.len().min(10));
    }
    if !w.value(cx, None, PropKey::Str(atom::empty), v)? {
        return Ok(Value::UNDEFINED);
    }
    let t = w.out.finish();
    if t.len() > cx.max_string() {
        return Err(cx.range_error("Invalid string length"));
    }
    Ok(cx.text_value(t))
}
fn stringify(cx: &mut Cx, a: &Args) -> JsResult {
    write_json(cx, a.get(0), a.get(1), a.get(2))
}
