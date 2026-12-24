//! What one engine sends to another: a copy without anything of the engine it comes from.
use super::{
    core::{Data, dom_error, make},
    net::{Net, net},
};
use crate::{wire::Wire, world::World};
use lb_js::{Cx, JsResult, Object, PropKey, Value};
use std::{collections::HashMap, rc::Rc, sync::Arc};

const MAX_DEPTH: usize = 200;

#[derive(Debug, PartialEq)]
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

/// What one message to another process can have: each thing takes more room in memory than on its way.
const MAX_BYTES: usize = 16 << 20;
const MAX_THINGS: usize = 500_000;

/// The names that go in `Packed` come from a list: whoever writes them may be another process.
const NAMES: &[&str] = &[
    "Map",
    "Set",
    "Date",
    "Number",
    "String",
    "Boolean",
    "DataView",
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
];

fn put_name(n: &str, out: &mut Vec<u8>) {
    out.push(NAMES.iter().position(|x| *x == n).unwrap_or(0) as u8);
}
fn take_name(input: &mut &[u8], from: std::ops::Range<usize>) -> Option<&'static str> {
    let i = usize::from(u8::take(input)?);
    NAMES.get(i).filter(|_| from.contains(&i)).copied()
}

impl Packed {
    /// `None`: it is too big.
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let (mut out, mut left) = (vec![], MAX_THINGS);
        self.put(&mut out, &mut left)?;
        Some(out)
    }

    fn put(&self, out: &mut Vec<u8>, left: &mut usize) -> Option<()> {
        *left = left.checked_sub(1)?;
        let mut tag = |t: u8| out.push(t);
        match self {
            Self::Undefined => tag(0),
            Self::Null => tag(1),
            Self::Bool(b) => {
                tag(2);
                b.put(out);
            }
            Self::Number(n) => {
                tag(3);
                n.put(out);
            }
            Self::Text(t) => {
                tag(4);
                t.put(out);
            }
            Self::BigInt(t) => {
                tag(5);
                t.put(out);
            }
            Self::Again(i) => {
                tag(6);
                (*i as u32).put(out);
            }
            Self::List(all) => {
                tag(7);
                (all.len() as u32).put(out);
                all.iter().try_for_each(|x| x.put(out, left))?;
            }
            Self::Object(all) => {
                tag(8);
                (all.len() as u32).put(out);
                for (k, x) in all {
                    k.put(out);
                    x.put(out, left)?;
                }
            }
            Self::Collection(name, all) => {
                tag(9);
                put_name(name, out);
                (all.len() as u32).put(out);
                for (k, x) in all {
                    k.put(out, left)?;
                    x.put(out, left)?;
                }
            }
            Self::Boxed(name, x) => {
                tag(10);
                put_name(name, out);
                x.put(out, left)?;
            }
            Self::Expression(a, b) => {
                tag(11);
                a.put(out);
                b.put(out);
            }
            Self::Bytes(b) => {
                tag(12);
                (b.len() as u32).put(out);
                out.extend_from_slice(b);
            }
            Self::View(name, b) => {
                tag(13);
                put_name(name, out);
                (b.len() as u32).put(out);
                out.extend_from_slice(b);
            }
            Self::Error(a, b) => {
                tag(14);
                a.put(out);
                b.put(out);
            }
            Self::Blob { bytes, kind, name } => {
                tag(15);
                crate::wire::Blob(bytes.clone()).put(out);
                kind.put(out);
                name.put(out);
            }
        }
        (out.len() <= MAX_BYTES).then_some(())
    }

    pub fn from_bytes(mut b: &[u8]) -> Option<Self> {
        let p = Self::take(&mut b, &mut { MAX_THINGS }, 0)?;
        b.is_empty().then_some(p)
    }

    fn take(input: &mut &[u8], left: &mut usize, depth: usize) -> Option<Self> {
        *left = left.checked_sub(1)?;
        if depth > MAX_DEPTH + 1 {
            return None;
        }
        let raw = |input: &mut &[u8]| Some(crate::wire::Blob::take(input)?.0);
        Some(match u8::take(input)? {
            0 => Self::Undefined,
            1 => Self::Null,
            2 => Self::Bool(bool::take(input)?),
            3 => Self::Number(f64::take(input)?),
            4 => Self::Text(String::take(input)?),
            5 => Self::BigInt(String::take(input)?),
            6 => Self::Again(u32::take(input)? as usize),
            7 => {
                let mut all = vec![];
                for _ in 0..u32::take(input)? {
                    all.push(Self::take(input, left, depth + 1)?);
                }
                Self::List(all)
            }
            8 => {
                let mut all = vec![];
                for _ in 0..u32::take(input)? {
                    let k = String::take(input)?;
                    all.push((k, Self::take(input, left, depth + 1)?));
                }
                Self::Object(all)
            }
            9 => {
                let name = take_name(input, 0..2)?;
                let mut all = vec![];
                for _ in 0..u32::take(input)? {
                    let k = Self::take(input, left, depth + 1)?;
                    all.push((k, Self::take(input, left, depth + 1)?));
                }
                Self::Collection(name, all)
            }
            10 => {
                let name = take_name(input, 2..6)?;
                Self::Boxed(name, Box::new(Self::take(input, left, depth + 1)?))
            }
            11 => Self::Expression(String::take(input)?, String::take(input)?),
            12 => Self::Bytes(raw(input)?.to_vec()),
            13 => {
                let name = take_name(input, 6..NAMES.len())?;
                Self::View(name, raw(input)?.to_vec())
            }
            14 => Self::Error(String::take(input)?, String::take(input)?),
            15 => Self::Blob {
                bytes: raw(input)?,
                kind: String::take(input)?,
                name: Wire::take(input)?,
            },
            _ => return None,
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_through_another_process() {
        let all = Packed::List(vec![
            Packed::Object(vec![
                ("ñ".into(), Packed::Number(-0.5)),
                ("b".into(), Packed::Again(0)),
            ]),
            Packed::Collection("Set", vec![(Packed::Null, Packed::Undefined)]),
            Packed::Boxed("Date", Box::new(Packed::Number(7.0))),
            Packed::Expression("a+".into(), "gi".into()),
            Packed::View("Float64Array", vec![1; 16]),
            Packed::Bytes(vec![]),
            Packed::BigInt("9".into()),
            Packed::Error("TypeError".into(), "mal".into()),
            Packed::Blob {
                bytes: Arc::new(vec![1, 2]),
                kind: "a/b".into(),
                name: Some("c".into()),
            },
            Packed::Bool(true),
        ]);
        let b = all.to_bytes().unwrap();
        assert_eq!(Packed::from_bytes(&b).as_ref(), Some(&all));
        // Cut or changed anywhere, it is read or refused, but nothing else.
        for i in 0..b.len() {
            assert_eq!(Packed::from_bytes(&b[..i]), None);
            for v in [0, 1, 6, 7, 9, 13, 255] {
                let mut c = b.clone();
                c[i] = v;
                Packed::from_bytes(&c);
            }
        }
    }

    #[test]
    fn a_hostile_one_does_not_fill_the_memory() {
        // Lists inside lists, and many things in few bytes.
        let deep = [7, 1, 0, 0, 0].repeat(100_000);
        assert_eq!(Packed::from_bytes(&deep), None);
        let many = [&[7][..], &2_000_000u32.to_le_bytes(), &vec![0; 2_000_000]].concat();
        assert_eq!(Packed::from_bytes(&many), None);
        assert_eq!(Packed::from_bytes(&[13, 0, 0, 0, 0, 0]), None);
        assert!(Packed::Bytes(vec![0; MAX_BYTES]).to_bytes().is_none());
    }
}
