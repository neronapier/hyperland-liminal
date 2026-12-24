//! `ReadableStream`: what reads a body in pieces, and what a page makes for itself.
use super::core::{Call, Data, Obj, Table, class, members, option};
use lb_js::{Cx, ElemType, JsResult, Object, Value};
use std::sync::Arc;

/// The body, that has arrived whole, in one piece.
pub fn of_body(c: &mut Call, bytes: Arc<Vec<u8>>) -> JsResult<Object> {
    if let Some(Data::Net(super::net::Net::Body { used, .. })) =
        c.cx.host_mut::<Obj>(c.me).map(|o| &mut o.data)
    {
        *used = true;
    }
    let s = c.make("ReadableStream", Data::Plain)?;
    let queue = if bytes.is_empty() {
        vec![]
    } else {
        vec![c.cx.new_typed_array(ElemType::U8, bytes.to_vec()).into()]
    };
    start(c.cx, s, queue, true);
    Ok(s)
}

fn start(cx: &mut Cx, s: Object, queue: Vec<Value>, closed: bool) {
    let (q, w) = (cx.new_array(queue), cx.new_array(vec![]));
    if let Some(d) = cx.host_mut::<Obj>(s) {
        d.fields = vec![
            ("queue", q.into()),
            ("waiting", w.into()),
            ("closed", Value::bool(closed)),
            ("locked", Value::FALSE),
        ];
    }
}

fn field(cx: &Cx, o: Object, name: &str) -> Value {
    cx.host::<Obj>(o)
        .and_then(|o| o.field(name))
        .unwrap_or_default()
}

fn result(cx: &mut Cx, v: Value, done: bool) -> JsResult {
    let o = cx.new_object();
    cx.set_str(o, "value", v)?;
    cx.set_str(o, "done", done)?;
    Ok(o.into())
}

fn shift(cx: &mut Cx, list: Value) -> JsResult<Option<Value>> {
    let Some(l) = list.as_object() else {
        return Ok(None);
    };
    if cx.get_str(l, "length")?.as_number() == Some(0.0) {
        return Ok(None);
    }
    let f = cx.get_str(l, "shift")?;
    cx.call(f, list, &[]).map(Some)
}
fn push(cx: &mut Cx, list: Value, v: Value) -> JsResult<()> {
    let Some(l) = list.as_object() else {
        return Ok(());
    };
    let f = cx.get_str(l, "push")?;
    cx.call(f, list, &[v]).map(|_| ())
}

/// Gives what there is to those who were waiting.
fn settle(cx: &mut Cx, s: Object) -> JsResult<()> {
    let (queue, waiting) = (field(cx, s, "queue"), field(cx, s, "waiting"));
    loop {
        let error = field(cx, s, "error");
        let closed = field(cx, s, "closed") == Value::TRUE;
        let empty = option(cx, queue, "length")?.as_number() == Some(0.0);
        if empty && !closed && error.is_undefined() {
            return Ok(());
        }
        let Some(p) = shift(cx, waiting)?.and_then(Value::as_object) else {
            return Ok(());
        };
        if !error.is_undefined() {
            cx.reject_promise(p, error);
            continue;
        }
        let v = shift(cx, queue)?;
        let r = result(cx, v.unwrap_or_default(), v.is_none())?;
        cx.resolve_promise(p, r);
    }
}

fn read(c: &mut Call) -> JsResult<Object> {
    let p = c.cx.new_promise();
    let Some(s) = c.field("stream")?.as_object() else {
        return Err(c.cx.type_error("This reader has been released"));
    };
    let waiting = field(c.cx, s, "waiting");
    push(c.cx, waiting, p.into())?;
    settle(c.cx, s)?;
    // Whoever makes the pieces does it when someone wants them.
    let pull = field(c.cx, s, "pull");
    let left = option(c.cx, waiting, "length")?;
    if c.cx.is_callable(pull) && left.as_number().is_some_and(|n| n > 0.0) {
        let (source, control) = (field(c.cx, s, "source"), field(c.cx, s, "controller"));
        c.cx.call(pull, source, &[control])?;
    }
    Ok(p)
}

pub fn classes(t: &mut Table) {
    class!(t, "ReadableStreamDefaultController", "", |c| {
        get "desiredSize" { 1 }
        fun "enqueue" 1 {
            if let Some(s) = c.field("stream")?.as_object() {
                let q = field(c.cx, s, "queue");
                push(c.cx, q, c.arg(0))?;
                settle(c.cx, s)?;
            }
        }
        fun "close" 0 {
            if let Some(s) = c.field("stream")?.as_object() {
                if let Some(d) = c.cx.host_mut::<Obj>(s) { d.set_field("closed", Value::TRUE); }
                settle(c.cx, s)?;
            }
        }
        fun "error" 1 {
            let e = c.arg(0);
            if let Some(s) = c.field("stream")?.as_object() {
                if let Some(d) = c.cx.host_mut::<Obj>(s) { d.set_field("error", if e.is_undefined() { Value::NULL } else { e }); }
                settle(c.cx, s)?;
            }
        }
    });
    class!(t, "ReadableStream", "", |c| {
        new 0 {
            let source = c.arg(0);
            let s = c.build("ReadableStream", Data::Plain)?;
            start(c.cx, s, vec![], false);
            let control = c.make("ReadableStreamDefaultController", Data::Plain)?;
            if let Some(d) = c.cx.host_mut::<Obj>(control) { d.fields = vec![("stream", s.into())]; }
            let pull = option(c.cx, source, "pull")?;
            if let Some(d) = c.cx.host_mut::<Obj>(s) { d.fields.extend([("source", source), ("pull", pull), ("controller", control.into())]); }
            let begin = option(c.cx, source, "start")?;
            if c.cx.is_callable(begin) { c.cx.call(begin, source, &[control.into()])?; }
            s
        }
        get "locked" { c.field("locked")? }
        fun "getReader" 0 {
            if c.field("locked")? == Value::TRUE { return Err(c.cx.type_error("ReadableStream is locked")); }
            c.set_field("locked", Value::TRUE)?;
            let r = c.make("ReadableStreamDefaultReader", Data::Plain)?;
            if let Some(d) = c.cx.host_mut::<Obj>(r) { d.fields = vec![("stream", c.me.into())]; }
            r
        }
        fun "cancel" 0 { c.set_field("closed", Value::TRUE)?; let p = c.cx.new_promise(); c.cx.resolve_promise(p, Value::UNDEFINED); p }
    });
    class!(t, "ReadableStreamDefaultReader", "", |c| {
        fun "read" 0 { read(c)? }
        fun "releaseLock" 0 {
            if let Some(s) = c.field("stream")?.as_object() && let Some(d) = c.cx.host_mut::<Obj>(s) { d.set_field("locked", Value::FALSE); }
            c.set_field("stream", Value::NULL)?;
        }
        fun "cancel" 0 {
            if let Some(s) = c.field("stream")?.as_object() && let Some(d) = c.cx.host_mut::<Obj>(s) { d.set_field("closed", Value::TRUE); }
            let p = c.cx.new_promise();
            c.cx.resolve_promise(p, Value::UNDEFINED);
            p
        }
        get "closed" { c.cx.new_promise() }
    });
}
