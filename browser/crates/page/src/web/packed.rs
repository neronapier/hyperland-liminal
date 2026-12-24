//! What one engine sends to another: a copy without anything of the engine it comes from.
use super::{
    core::{Data, dom_error, make},
    net::{Net, net},
};
use crate::world::World;
use lb_js::{Cx, JsResult, Object, PropKey, Value};
use std::{collections::HashMap, rc::Rc, sync::Arc};

const MAX_DEPTH: usize = 200;

pub enum Packed {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    BigInt(String),
    /// One that has already gone by, in the order in which they are made.
    Again(usize),
    List(Vec<Packed>),
    Object(Vec<(String, Packed)>),
    /// `Map` and `Set`.
    Collection(&'static str, Vec<(Packed, Packed)>),
    /// `Date` and the objects of simple values.
    Boxed(&'static str, Box<Packed>),
    Expression(String, String),
    Bytes(Vec<u8>),
    /// A typed array, by the name of its class.
    View(&'static str, Vec<u8>),
    Error(String, String),
    Blob {
        bytes: Arc<Vec<u8>>,
        kind: String,
        name: Option<String>,
    },
}

pub fn pack(cx: &mut Cx, w: &Rc<World>, v: Value) -> JsResult<Packed> {
    go_in(cx, w, v, &mut HashMap::new(), 0)
}

fn go_in(
    cx: &mut Cx,
    w: &Rc<World>,
    v: Value,
    seen: &mut HashMap<Value, usize>,
    depth: usize,
) -> JsResult<Packed> {
    let refuse = |cx: &mut Cx, why: &str| Err(dom_error(cx, w, "DataCloneError", why));
    let Some(o) = v.as_object() else {
        return Ok(if v.is_undefined() {
            Packed::Undefined
        } else if v.is_null() {
            Packed::Null
        } else if let Some(b) = v.as_bool() {
            Packed::Bool(b)
        } else if let Some(n) = v.as_number() {
            Packed::Number(n)
        } else if v.as_string().is_some() {
            Packed::Text(cx.to_rust_string(v)?)
        } else if v.as_symbol().is_some() {
            return refuse(cx, "A symbol could not be cloned.");
        } else {
            Packed::BigInt(cx.to_rust_string(v)?)
        });
    };
    if let Some(i) = seen.get(&v) {
        return Ok(Packed::Again(*i));
    }
    if depth > MAX_DEPTH {
        return refuse(cx, "The object is nested too deep to be cloned.");
    }
    cx.poll()?;
    seen.insert(v, seen.len());
    let kind = cx.class_name(o);
    Ok(match kind {
        "Array" => {
            let mut out = vec![];
            for x in cx.list_from(v)? {
                out.push(go_in(cx, w, x, seen, depth + 1)?);
            }
            Packed::List(out)
        }
        "Map" | "Set" => {
            let mut out = vec![];
            for (k, x) in cx.collection_entries(o) {
                let k = go_in(cx, w, k, seen, depth + 1)?;
                out.push((k, go_in(cx, w, x, seen, depth + 1)?));
            }
            Packed::Collection(kind, out)
        }
        "Date" | "Number" | "String" | "Boolean" => {
            let inner = cx.inner_value(o).unwrap_or_default();
            Packed::Boxed(kind, Box::new(go_in(cx, w, inner, seen, depth + 1)?))
        }
        "RegExp" => {
            let (s, f) = (cx.get_str(o, "source")?, cx.get_str(o, "flags")?);
            Packed::Expression(cx.to_rust_string(s)?, cx.to_rust_string(f)?)
        }
        "ArrayBuffer" => Packed::Bytes(cx.bytes(o).unwrap_or_default().to_vec()),
        k if k.ends_with("Array") || k == "DataView" => {
            Packed::View(kind, cx.bytes(o).unwrap_or_default().to_vec())
        }
        "Error" => {
            let (n, m) = (cx.get_str(o, "name")?, cx.get_str(o, "message")?);
            Packed::Error(cx.to_rust_string(n)?, cx.to_rust_string(m)?)
        }
        "Object" => {
            let mut out = vec![];
            for k in cx.own_keys(o)? {
                if matches!(k, PropKey::Sym(_))
                    || cx.get_own_property(o, k)?.and_then(|d| d.enumerable) != Some(true)
                {
                    continue;
                }
                let x = cx.get(o, k)?;
                let name = cx.key_value(k);
                out.push((cx.to_rust_string(name)?, go_in(cx, w, x, seen, depth + 1)?));
            }
            Packed::Object(out)
        }
        "Blob" | "File" => {
            let name = if kind == "File" {
                let n = cx.get_str(o, "name")?;
                Some(cx.to_rust_string(n)?)
            } else {
                None
            };
            match net(cx, v) {
                Some(Net::Blob { bytes, kind }) => Packed::Blob {
                    bytes: bytes.clone(),
                    kind: kind.clone(),
                    name,
                },
                _ => return refuse(cx, "A Blob could not be cloned."),
            }
        }
        _ => return refuse(cx, &format!("A {kind} could not be cloned.")),
    })
}

pub fn unpack(cx: &mut Cx, w: &Rc<World>, p: &Packed) -> JsResult {
    // Those already made are held by the list, that the collector can see.
    let made = cx.new_array(vec![]);
    let held = cx.global_handle(made);
    let v = go_out(cx, w, p, made, &mut 0)?;
    drop(held);
    Ok(v)
}

fn build(cx: &mut Cx, name: &str, args: &[Value]) -> JsResult {
    let g = cx.global();
    let f = cx.get_str(g, name)?;
    cx.construct(f, args)
}

/// So that it can be found if it comes again.
fn keep(cx: &mut Cx, made: Object, count: &mut u32, v: Value) -> JsResult<()> {
    cx.set(made, PropKey::Index(*count), v)?;
    *count += 1;
    Ok(())
}

fn go_out(cx: &mut Cx, w: &Rc<World>, p: &Packed, made: Object, count: &mut u32) -> JsResult {
    Ok(match p {
        Packed::Undefined => Value::UNDEFINED,
        Packed::Null => Value::NULL,
        Packed::Bool(b) => (*b).into(),
        Packed::Number(n) => Value::number(*n),
        Packed::Text(t) => cx.string(t).into(),
        Packed::BigInt(t) => {
            let g = cx.global();
            let (f, t) = (cx.get_str(g, "BigInt")?, cx.string(t).into());
            cx.call(f, Value::UNDEFINED, &[t])?
        }
        Packed::Again(i) => cx.get(made, PropKey::Index(*i as u32))?,
        Packed::List(all) => {
            let new = cx.new_array(vec![]);
            keep(cx, made, count, new.into())?;
            for (i, x) in all.iter().enumerate() {
                let x = go_out(cx, w, x, made, count)?;
                cx.set(new, PropKey::Index(i as u32), x)?;
            }
            new.into()
        }
        Packed::Object(all) => {
            let new = cx.new_object();
            keep(cx, made, count, new.into())?;
            for (k, x) in all {
                let x = go_out(cx, w, x, made, count)?;
                cx.define_value(new, k, x);
            }
            new.into()
        }
        Packed::Collection(kind, all) => {
            let new = build(cx, kind, &[])?;
            keep(cx, made, count, new)?;
            let Some(o) = new.as_object() else {
                return Ok(new);
            };
            let add = cx.get_str(o, if *kind == "Map" { "set" } else { "add" })?;
            for (k, x) in all {
                let k = go_out(cx, w, k, made, count)?;
                let held = cx.global_handle(k);
                let x = go_out(cx, w, x, made, count)?;
                cx.call(add, new, &[held.get(), x])?;
            }
            new
        }
        Packed::Boxed(kind, inner) => {
            let at = *count;
            keep(cx, made, count, Value::UNDEFINED)?;
            let inner = go_out(cx, w, inner, made, count)?;
            let new = build(cx, kind, &[inner])?;
            cx.set(made, PropKey::Index(at), new)?;
            new
        }
        Packed::Expression(s, f) => {
            let (s, f) = (cx.string(s).into(), cx.string(f).into());
            let new = build(cx, "RegExp", &[s, f])?;
            keep(cx, made, count, new)?;
            new
        }
        Packed::Bytes(b) => {
            let new = cx.new_array_buffer(b.clone()).into();
            keep(cx, made, count, new)?;
            new
        }
        Packed::View(kind, b) => {
            let b = cx.new_array_buffer(b.clone()).into();
            let new = build(cx, kind, &[b])?;
            keep(cx, made, count, new)?;
            new
        }
        Packed::Error(name, message) => {
            let known = ["TypeError", "RangeError", "SyntaxError", "ReferenceError"];
            let kind = known.iter().find(|k| *k == name).unwrap_or(&"Error");
            let message = cx.string(message).into();
            let new = build(cx, kind, &[message])?;
            keep(cx, made, count, new)?;
            if let Some(o) = new.as_object() {
                let name = cx.string(name);
                cx.define_value(o, "name", name);
            }
            new
        }
        Packed::Blob { bytes, kind, name } => {
            let data = Data::Net(Net::Blob {
                bytes: bytes.clone(),
                kind: kind.clone(),
            });
            let class = if name.is_some() { "File" } else { "Blob" };
            let new = make(cx, w, class, data)?;
            keep(cx, made, count, new.into())?;
            if let Some(n) = name {
                let n = cx.string(n).into();
                if let Some(o) = cx.host_mut::<super::core::Obj>(new) {
                    o.fields = vec![("name", n), ("lastModified", Value::int(0))];
                }
            }
            new.into()
        }
    })
}
