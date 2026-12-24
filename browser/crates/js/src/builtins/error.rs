//! `Error` and its relatives.
use super::*;

impl Cx {
    pub(crate) fn init_error(&mut self) {
        let base = self.constructor(
            "Error",
            1,
            |cx, a| error(cx, a, Intr::ErrorProto, 0),
            Intr::ErrorProto,
        );
        self.methods(
            base,
            &[
                ("captureStackTrace", 2, capture_stack),
                ("isError", 1, |cx, a| {
                    Ok(matches!(cx.kind_of(a.get(0)), Kind::Error(_)).into())
                }),
            ],
        );
        self.put(base, "stackTraceLimit", 10);
        let p = self.intr(Intr::ErrorProto);
        self.error_proto(p, "Error");
        self.methods(p, &[("toString", 0, to_string)]);
        self.accessor(p, "stack", get_stack, Some(set_stack));
        for (name, i, len, f) in [
            (
                "TypeError",
                Intr::TypeErrorProto,
                1,
                (|cx, a| error(cx, a, Intr::TypeErrorProto, 0)) as NativeFn,
            ),
            ("RangeError", Intr::RangeErrorProto, 1, |cx, a| {
                error(cx, a, Intr::RangeErrorProto, 0)
            }),
            ("SyntaxError", Intr::SyntaxErrorProto, 1, |cx, a| {
                error(cx, a, Intr::SyntaxErrorProto, 0)
            }),
            ("ReferenceError", Intr::ReferenceErrorProto, 1, |cx, a| {
                error(cx, a, Intr::ReferenceErrorProto, 0)
            }),
            ("EvalError", Intr::EvalErrorProto, 1, |cx, a| {
                error(cx, a, Intr::EvalErrorProto, 0)
            }),
            ("URIError", Intr::UriErrorProto, 1, |cx, a| {
                error(cx, a, Intr::UriErrorProto, 0)
            }),
            ("AggregateError", Intr::AggregateErrorProto, 2, |cx, a| {
                error(cx, a, Intr::AggregateErrorProto, 1)
            }),
            ("SuppressedError", Intr::SuppressedErrorProto, 3, |cx, a| {
                error(cx, a, Intr::SuppressedErrorProto, 2)
            }),
        ] {
            let q = self.new_object_with_proto(Some(p));
            self.set_intr(i, q);
            let c = self.constructor(name, len, f, i);
            self.change_proto(c, Some(base));
            self.error_proto(q, name);
        }
    }
    fn error_proto(&mut self, p: Object, name: &str) {
        let n = self.str_const(name);
        self.put_raw(p, PropKey::Str(atom::name), n, WC);
        self.put_raw(p, PropKey::Str(atom::message), atom::empty.into(), WC);
    }
    /// The text of `stack`, as other engines write it: scripts look for `at name (file:line:column)`.
    pub(crate) fn stack_text(&mut self, o: Object) -> String {
        let info = self.exception_info(o.into());
        let mut s = match (info.name.is_empty(), info.message.is_empty()) {
            (_, true) => info.name,
            (true, _) => info.message,
            _ => format!("{}: {}", info.name, info.message),
        };
        for f in info.stack.iter().take(10) {
            let at = format!("{}:{}:{}", f.file, f.line, f.column);
            s += &if f.function.is_empty() {
                format!("\n    at {at}")
            } else {
                format!("\n    at {} ({at})", f.function)
            };
        }
        s
    }
}

/// `at`: where the message is among the arguments.
fn error(cx: &mut Cx, a: &Args, proto: Intr, at: usize) -> JsResult {
    let trace = cx.capture_trace();
    let o = cx.create(a, proto, Kind::Error(Box::new(trace)))?;
    if !a.get(at).is_undefined() {
        let m = cx.to_string(a.get(at))?;
        cx.put_raw(o, PropKey::Str(atom::message), m.into(), WC);
    }
    if at < 2
        && let Some(opts) = a.get(at + 1).as_object()
        && cx.has_property(opts, PropKey::Str(atom::cause))?
    {
        let c = cx.get(opts, PropKey::Str(atom::cause))?;
        cx.put_raw(o, PropKey::Str(atom::cause), c, WC);
    }
    if at == 1 {
        let list = cx.array_of(a.get(0))?;
        cx.put_raw(o, PropKey::Str(atom::errors), list.into(), WC);
    }
    if at == 2 {
        cx.put_raw(o, PropKey::Str(atom::error), a.get(0), WC);
        cx.put_raw(o, PropKey::Str(atom::suppressed), a.get(1), WC);
    }
    Ok(o.into())
}
fn to_string(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.this.as_object() else {
        return Err(cx.wrong_this(a, "Error"));
    };
    let name = cx.get(o, PropKey::Str(atom::name))?;
    let name = if name.is_undefined() {
        cx.string("Error")
    } else {
        cx.to_string(name)?
    };
    cx.root(name);
    let msg = cx.get(o, PropKey::Str(atom::message))?;
    let msg = if msg.is_undefined() {
        atom::empty
    } else {
        cx.to_string(msg)?
    };
    if cx.heap.strs[name].len == 0 {
        return Ok(msg.into());
    }
    if cx.heap.strs[msg].len == 0 {
        return Ok(name.into());
    }
    let sep = cx.string(": ");
    let s = cx.concat(name, sep)?;
    Ok(cx.concat(s, msg)?.into())
}
fn get_stack(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.this.as_object() else {
        return Err(cx.wrong_this(a, "Error"));
    };
    if !matches!(cx.kind(o), Kind::Error(_)) {
        return Ok(Value::UNDEFINED);
    }
    let s = cx.stack_text(o);
    Ok(cx.str_value(&s))
}
fn set_stack(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.this.as_object() else {
        return Err(cx.wrong_this(a, "Error"));
    };
    if !a.get(0).is_string() {
        return Err(cx.type_error("The stack must be a string"));
    }
    let key = PropKey::Str(atom::stack);
    if o == cx.intr(Intr::ErrorProto) {
        return Err(cx.type_error("Cannot assign to the stack of Error.prototype"));
    }
    match cx.get_own_property(o, key)? {
        None => cx.create_data_or_throw(o, key, a.get(0))?,
        Some(_) => cx.set(o, key, a.get(0))?,
    }
    Ok(Value::UNDEFINED)
}
fn capture_stack(cx: &mut Cx, a: &Args) -> JsResult {
    let Some(o) = a.get(0).as_object() else {
        return Err(cx.type_error("Invalid object passed to captureStackTrace"));
    };
    let e = cx.new_error(Intr::ErrorProto, "");
    let s = cx.stack_text(e);
    let first = if matches!(cx.kind(o), Kind::Error(_)) {
        cx.stack_text(o)
    } else {
        "Error".into()
    };
    let head = first
        .split("\n    at ")
        .next()
        .unwrap_or_default()
        .to_string();
    let rest = s.find("\n    at ").map_or("", |i| &s[i..]);
    let v = cx.str_value(&(head + rest));
    cx.define_or_throw(o, PropKey::Str(atom::stack), PropDesc::attrs(v, WC))?;
    Ok(Value::UNDEFINED)
}
