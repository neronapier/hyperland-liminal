//! `indexedDB`: what `idb.js` needs from the engine. The keys are written as bytes that have the same order as them, and
//! the values as those of a message to another window.
use super::{core::world, event, packed};
use crate::{
    data::{Index, NUMBER, News, Order, Range, Scan, Store, Work},
    protocol::{Host, ToShell},
    state::next_number,
    wire::Blob,
    world::{Run, World},
};
use lb_js::{Args, Cx, ElemType, Global, JsResult, Value};
use std::{cell::RefCell, collections::HashSet, rc::Rc};

const DATE: u8 = 2;
const TEXT: u8 = 3;
const BYTES: u8 = 4;
const LIST: u8 = 5;
/// Lists inside lists.
const MAX_DEPTH: usize = 30;
const MAX_KEY: usize = 64 << 10;

const LAZY: &str = r#"((read, native) => {
    Object.assign(native, { Object, Array, Map, Set, WeakMap, JSON, Event, EventTarget, DOMException, TypeError, Promise, String, Number, Math, Uint8Array, Blob });
    let made;
    const load = () => made ??= read()(native);
    const put = (k, value) => Object.defineProperty(globalThis, k, { value, writable: true, configurable: true });
    for (const k of ("IDBCursor IDBCursorWithValue IDBDatabase IDBFactory IDBIndex IDBKeyRange IDBObjectStore " +
        "IDBOpenDBRequest IDBRequest IDBTransaction IDBVersionChangeEvent indexedDB").split(" "))
        Object.defineProperty(globalThis, k, {
            get() { const v = load().all[k]; put(k, v); return v; },
            set(v) { put(k, v); },
            configurable: true,
        });
    return load;
})"#;

/// The connections of a document, and whoever hears what comes for them.
#[derive(Default)]
pub struct Bases {
    open: RefCell<HashSet<u64>>,
    host: RefCell<Option<(Rc<dyn Host>, u64)>>,
    load: RefCell<Option<Global>>,
}

impl Bases {
    pub fn has(&self, conn: u64) -> bool {
        self.open.borrow().contains(&conn)
    }
    /// What a worker that ends had begun does not leave the others waiting.
    pub fn forget(&self) {
        *self.load.borrow_mut() = None;
        let open = std::mem::take(&mut *self.open.borrow_mut());
        if let Some((host, document)) = self.host.borrow_mut().take() {
            for conn in open {
                host.send(ToShell::Data {
                    document,
                    conn,
                    order: Order::Quit,
                });
            }
        }
    }
}

pub fn define(cx: &mut Cx, w: &Rc<World>) -> JsResult<()> {
    let native = cx.new_object();
    let held = cx.global_handle(native);
    cx.define_function(native, "number", 0, |_, _| {
        Ok(Value::number(next_number() as f64))
    });
    cx.define_function(native, "send", 2, |cx, a| {
        let conn = whole(cx, a.get(0))?;
        let Some(order) = order(cx, a)? else {
            return Err(cx.type_error("Illegal invocation"));
        };
        if let Some(w) = world(cx) {
            let s = w.state.borrow();
            let b = &w.web.bases;
            if b.open.borrow_mut().insert(conn) {
                *b.host.borrow_mut() = Some((s.host.clone(), s.id));
            }
            s.host.send(ToShell::Data {
                document: s.id,
                conn,
                order,
            });
        }
        Ok(Value::UNDEFINED)
    });
    cx.define_function(native, "later", 1, |cx, a| {
        let f = cx.global_handle(a.get(0));
        if let Some(w) = world(cx) {
            w.web.later(move |cx, w| {
                if let Err(e) = cx.call(f.get(), Value::UNDEFINED, &[]) {
                    event::report(cx, w, e);
                }
                settle(cx, w);
            });
        }
        Ok(Value::UNDEFINED)
    });
    cx.define_function(native, "key", 1, |cx, a| {
        let mut out = vec![];
        let good = write(cx, a.get(0), &mut out, 0)?;
        Ok(match good {
            true => cx.new_typed_array(ElemType::U8, out).into(),
            false => Value::NULL,
        })
    });
    cx.define_function(native, "unkey", 1, |cx, a| {
        let b = cx.bytes(a.get(0)).map(<[u8]>::to_vec).unwrap_or_default();
        Ok(read(cx, &mut &b[..], 0)?.unwrap_or_default())
    });
    cx.define_function(native, "pack", 1, |cx, a| {
        let Some(w) = world(cx) else {
            return Ok(Value::NULL);
        };
        let p = packed::pack(cx, &w, a.get(0))?;
        match p.to_bytes() {
            Some(b) => Ok(cx.new_typed_array(ElemType::U8, b).into()),
            None => Err(super::core::dom_error(
                cx,
                &w,
                "DataCloneError",
                "The value is too big.",
            )),
        }
    });
    cx.define_function(native, "unpack", 1, |cx, a| {
        let b = cx.bytes(a.get(0)).map(<[u8]>::to_vec).unwrap_or_default();
        match (world(cx), packed::Packed::from_bytes(&b)) {
            (Some(w), Some(p)) => packed::unpack(cx, &w, &p),
            _ => Ok(Value::NULL),
        }
    });
    let f = cx.eval_script(LAZY, "", 1)?;
    let read = cx.new_closure("", 0, |cx, _| cx.eval_script(include_str!("idb.js"), "", 1));
    let load = cx.call(f, Value::UNDEFINED, &[read.into(), held.get()])?;
    *w.web.bases.load.borrow_mut() = Some(cx.global_handle(load));
    Ok(())
}

fn whole(cx: &mut Cx, v: Value) -> JsResult<u64> {
    Ok(cx.to_number(v)?.max(0.0) as u64)
}

/// `null` or nothing is none.
fn bytes(cx: &Cx, v: Value) -> Option<Blob> {
    cx.bytes(v).map(|b| Blob(b.to_vec().into()))
}

fn range(cx: &mut Cx, v: Value) -> JsResult<Range> {
    let Some(o) = v.as_object() else {
        return Ok(Range::default());
    };
    let (low, high) = (cx.get_str(o, "low")?, cx.get_str(o, "high")?);
    let (a, b) = (cx.get_str(o, "lowOpen")?, cx.get_str(o, "highOpen")?);
    Ok(Range {
        low: bytes(cx, low),
        high: bytes(cx, high),
        low_open: cx.truthy(a),
        high_open: cx.truthy(b),
    })
}

/// `send(conn, what, …)`.
fn order(cx: &mut Cx, a: &Args) -> JsResult<Option<Order>> {
    let text = |cx: &mut Cx, i: usize| cx.to_rust_string(a.get(i));
    let maybe = |cx: &mut Cx, i: usize| match a.get(i).is_undefined() {
        true => Ok(None),
        false => cx.to_rust_string(a.get(i)).map(Some),
    };
    let yes = |cx: &Cx, i: usize| cx.truthy(a.get(i));
    let kind = text(cx, 1)?;
    Ok(Some(match kind.as_str() {
        "open" => Order::Open {
            name: text(cx, 2)?,
            version: match a.get(3).is_undefined() {
                true => None,
                false => Some(whole(cx, a.get(3))?),
            },
        },
        "delete" => Order::Delete { name: text(cx, 2)? },
        "list" => Order::List,
        "heard" => Order::Heard,
        "close" => Order::Close,
        "commit" => Order::Commit {
            tx: whole(cx, a.get(2))?,
        },
        "abort" => Order::Abort {
            tx: whole(cx, a.get(2))?,
        },
        "begin" => {
            let mut stores = vec![];
            for v in cx.list_from(a.get(3))? {
                stores.push(cx.to_rust_string(v)?);
            }
            Order::Begin {
                tx: whole(cx, a.get(2))?,
                stores,
                write: yes(cx, 4),
            }
        }
        "do" => {
            let (tx, request) = (whole(cx, a.get(2))?, whole(cx, a.get(3))?);
            let what = text(cx, 4)?;
            let store = text(cx, 5)?;
            let work = match what.as_str() {
                "put" => {
                    let all = cx.list_from(a.get(8))?;
                    let mut entries = vec![];
                    for e in all.as_chunks::<2>().0 {
                        let name = cx.to_rust_string(e[0])?;
                        entries.extend(bytes(cx, e[1]).map(|k| (name, k)));
                    }
                    Work::Put {
                        store,
                        key: bytes(cx, a.get(6)),
                        value: bytes(cx, a.get(7)).unwrap_or_default(),
                        entries,
                        add: yes(cx, 9),
                    }
                }
                "scan" => Work::Scan {
                    store,
                    scan: Scan {
                        index: maybe(cx, 6)?,
                        range: range(cx, a.get(7))?,
                        after: bytes(cx, a.get(8)).zip(bytes(cx, a.get(9))),
                        back: yes(cx, 10),
                        unique: yes(cx, 11),
                        skip: whole(cx, a.get(12))? as u32,
                        limit: whole(cx, a.get(13))? as u32,
                        values: yes(cx, 14),
                    },
                },
                "count" => Work::Count {
                    store,
                    index: maybe(cx, 6)?,
                    range: range(cx, a.get(7))?,
                },
                "remove" => Work::Remove {
                    store,
                    range: range(cx, a.get(6))?,
                },
                "newstore" => Work::NewStore {
                    store: Store {
                        name: store,
                        path: text(cx, 6)?,
                        numbers: yes(cx, 7),
                        indexes: vec![],
                    },
                },
                "dropstore" => Work::DropStore { name: store },
                "newindex" => Work::NewIndex {
                    store,
                    index: Index {
                        name: text(cx, 6)?,
                        path: text(cx, 7)?,
                        unique: yes(cx, 8),
                        many: yes(cx, 9),
                    },
                },
                "dropindex" => Work::DropIndex {
                    store,
                    name: text(cx, 6)?,
                },
                "fill" => {
                    let all = cx.list_from(a.get(7))?;
                    let pairs = all.as_chunks::<2>().0.iter();
                    Work::Fill {
                        store,
                        index: text(cx, 6)?,
                        entries: pairs
                            .filter_map(|e| bytes(cx, e[0]).zip(bytes(cx, e[1])))
                            .collect(),
                    }
                }
                _ => return Ok(None),
            };
            Order::Do { tx, request, work }
        }
        _ => return Ok(None),
    }))
}

fn number(n: f64, tag: u8, out: &mut Vec<u8>) -> bool {
    if n.is_nan() {
        return false;
    }
    // The two zeros are the same key.
    let bits = (n + 0.0).to_bits();
    let bits = if bits >> 63 == 1 {
        !bits
    } else {
        bits | 1 << 63
    };
    out.push(tag);
    out.extend_from_slice(&bits.to_be_bytes());
    true
}

/// Writes a key. `false`: it is not one.
fn write(cx: &mut Cx, v: Value, out: &mut Vec<u8>, depth: usize) -> JsResult<bool> {
    if depth > MAX_DEPTH || out.len() > MAX_KEY {
        return Ok(false);
    }
    if let Some(n) = v.as_number() {
        return Ok(number(n, NUMBER, out));
    }
    if v.as_string().is_some() {
        let t = cx.to_rust_string(v)?;
        out.push(TEXT);
        // 0 ends it, so it and the one that says it goes with another behind.
        for u in t.encode_utf16() {
            if u < 2 {
                out.extend_from_slice(&[0, 1]);
            }
            out.extend_from_slice(&u.to_be_bytes());
        }
        out.extend_from_slice(&[0, 0]);
        return Ok(out.len() <= MAX_KEY);
    }
    let Some(o) = v.as_object() else {
        return Ok(false);
    };
    if let Some(b) = cx.bytes(o) {
        out.push(BYTES);
        for b in b.iter().take(MAX_KEY) {
            if *b < 2 {
                out.push(1);
            }
            out.push(*b);
        }
        let whole = b.len() <= MAX_KEY;
        out.push(0);
        return Ok(whole && out.len() <= MAX_KEY);
    }
    match cx.class_name(o) {
        "Date" => {
            let t = cx.inner_value(o).and_then(Value::as_number);
            Ok(number(t.unwrap_or(f64::NAN), DATE, out))
        }
        "Array" => {
            out.push(LIST);
            let n = cx.get_str(o, "length")?;
            // One with a lot of holes would take as long as a long one.
            if cx.to_number(n)? > MAX_KEY as f64 {
                return Ok(false);
            }
            for x in cx.list_from(v)? {
                if !write(cx, x, out, depth + 1)? {
                    return Ok(false);
                }
            }
            out.push(0);
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn read(cx: &mut Cx, b: &mut &[u8], depth: usize) -> JsResult<Option<Value>> {
    let Some((tag, rest)) = b.split_first() else {
        return Ok(None);
    };
    *b = rest;
    Ok(match *tag {
        NUMBER | DATE => {
            let Some((n, rest)) = b.split_first_chunk() else {
                return Ok(None);
            };
            *b = rest;
            let n = u64::from_be_bytes(*n);
            let n = f64::from_bits(if n >> 63 == 1 { n & !(1 << 63) } else { !n });
            let n = Value::number(n);
            if *tag == NUMBER {
                return Ok(Some(n));
            }
            let g = cx.global();
            let f = cx.get_str(g, "Date")?;
            Some(cx.construct(f, &[n])?)
        }
        TEXT => {
            let mut t = vec![];
            while let Some((u, rest)) = b.split_first_chunk() {
                *b = rest;
                match u16::from_be_bytes(*u) {
                    0 => break,
                    1 => {
                        let Some((u, rest)) = b.split_first_chunk() else {
                            break;
                        };
                        *b = rest;
                        t.push(u16::from_be_bytes(*u));
                    }
                    u => t.push(u),
                }
            }
            Some(cx.string(&String::from_utf16_lossy(&t)).into())
        }
        BYTES => {
            let mut t = vec![];
            while let Some((x, rest)) = b.split_first() {
                *b = rest;
                match (x, b.split_first()) {
                    (1, Some((x, rest))) => {
                        *b = rest;
                        t.push(*x);
                    }
                    (0 | 1, _) => break,
                    _ => t.push(*x),
                }
            }
            Some(cx.new_array_buffer(t).into())
        }
        LIST if depth <= MAX_DEPTH => {
            let new = cx.new_array(vec![]);
            let held = cx.global_handle(new);
            let mut i = 0;
            while b.first().is_some_and(|t| *t != 0) {
                let Some(x) = read(cx, b, depth + 1)? else {
                    break;
                };
                cx.set(new, lb_js::PropKey::Index(i), x)?;
                i += 1;
            }
            *b = b.get(1..).unwrap_or_default();
            Some(held.get())
        }
        _ => None,
    })
}

/// Runs what the page has left for afterwards, and then ends the transactions that nobody goes on with.
fn settle(cx: &mut Cx, w: &Rc<World>) {
    event::settle(cx, w);
    let load = w.web.bases.load.borrow().as_ref().map(Global::get);
    let done = cx
        .call(load.unwrap_or_default(), Value::UNDEFINED, &[])
        .and_then(|all| {
            let f = super::core::option(cx, all, "settle")?;
            cx.call(f, all, &[])
        });
    if let Err(e) = done {
        event::report(cx, w, e);
    }
}

fn about(cx: &mut Cx, all: Vec<Store>) -> JsResult {
    let list = cx.new_array(vec![]);
    let held = cx.global_handle(list);
    for (i, s) in all.into_iter().enumerate() {
        let o = cx.new_object();
        cx.set(list, lb_js::PropKey::Index(i as u32), o.into())?;
        let t = cx.string(&s.name);
        cx.set_str(o, "name", t)?;
        let t = cx.string(&s.path);
        cx.set_str(o, "path", t)?;
        cx.set_str(o, "numbers", s.numbers)?;
        let inside = cx.new_array(vec![]);
        cx.set_str(o, "indexes", inside)?;
        for (i, x) in s.indexes.into_iter().enumerate() {
            let o = cx.new_object();
            cx.set(inside, lb_js::PropKey::Index(i as u32), o.into())?;
            let t = cx.string(&x.name);
            cx.set_str(o, "name", t)?;
            let t = cx.string(&x.path);
            cx.set_str(o, "path", t)?;
            cx.set_str(o, "unique", x.unique)?;
            cx.set_str(o, "many", x.many)?;
        }
    }
    Ok(held.get())
}

/// What `hear` gets after the connection.
fn tell(cx: &mut Cx, news: News) -> JsResult<Vec<Global>> {
    let n = |n: u64| Value::number(n as f64);
    let maybe = |v: Option<u64>| v.map_or(Value::NULL, n);
    let mut out: Vec<Global> = vec![];
    let mut put = |cx: &mut Cx, v: Value| out.push(cx.global_handle(v));
    let mut kind = |cx: &mut Cx, t: &str| {
        let t = cx.string(t).into();
        put(cx, t);
    };
    match news {
        News::Opened { version, stores } => {
            kind(cx, "opened");
            put(cx, n(version));
            let v = about(cx, stores)?;
            put(cx, v);
        }
        News::Upgrade { old, new, stores } => {
            kind(cx, "upgrade");
            put(cx, n(new));
            let v = about(cx, stores)?;
            put(cx, v);
            put(cx, n(old));
        }
        News::Wanted { old, new } | News::Blocked { old, new } => {
            kind(cx, "wanted");
            put(cx, n(old));
            put(cx, maybe(new));
        }
        News::Deleted { old } => {
            kind(cx, "deleted");
            put(cx, n(old));
        }
        News::Names { all } => {
            kind(cx, "names");
            let list = cx.new_array(vec![]);
            put(cx, list.into());
            for (i, (name, version)) in all.into_iter().enumerate() {
                let o = cx.new_object();
                cx.set(list, lb_js::PropKey::Index(i as u32), o.into())?;
                let t = cx.string(&name);
                cx.set_str(o, "name", t)?;
                cx.set_str(o, "version", n(version))?;
            }
        }
        News::Lost => kind(cx, "lost"),
        News::Key { request, key } => {
            kind(cx, "key");
            put(cx, n(request));
            let k = cx.new_typed_array(ElemType::U8, key.0.to_vec());
            put(cx, k.into());
        }
        News::Rows {
            request,
            rows,
            more,
        } => {
            kind(cx, "rows");
            put(cx, n(request));
            let list = cx.new_array(vec![]);
            put(cx, list.into());
            for (i, r) in rows.into_iter().enumerate() {
                let all = [Some(r.key), r.main, r.value];
                for (j, b) in all.into_iter().enumerate() {
                    let v = match b {
                        Some(b) => cx.new_typed_array(ElemType::U8, b.0.to_vec()).into(),
                        None => Value::NULL,
                    };
                    cx.set(list, lb_js::PropKey::Index((3 * i + j) as u32), v)?;
                }
            }
            put(cx, more.into());
        }
        News::Count { request, count } => {
            kind(cx, "count");
            put(cx, n(request));
            put(cx, n(count));
        }
        News::Done { request } => {
            kind(cx, "done");
            put(cx, n(request));
        }
        News::Failed { request, error } => {
            kind(cx, "failed");
            put(cx, n(request));
            let e = cx.string(&error).into();
            put(cx, e);
        }
        News::Finished { tx, error } => {
            kind(cx, "finished");
            put(cx, n(tx));
            let e = error.map_or(Value::NULL, |e| cx.string(&e).into());
            put(cx, e);
        }
    }
    Ok(out)
}

impl Run<'_> {
    pub fn base_news(&mut self, conn: u64, news: News) {
        let Some(cx) = &mut self.cx else { return };
        let w = self.w.clone();
        if !w.web.bases.has(conn) {
            return;
        }
        let ends = match &news {
            News::Deleted { .. } | News::Names { .. } | News::Lost => true,
            News::Failed { request, .. } => *request == conn,
            _ => false,
        };
        if ends {
            w.web.bases.open.borrow_mut().remove(&conn);
        }
        let blocked = matches!(news, News::Blocked { .. });
        let load = w.web.bases.load.borrow().as_ref().map(Global::get);
        let done = (|| {
            let all = cx.call(load.unwrap_or_default(), Value::UNDEFINED, &[])?;
            let f = super::core::option(cx, all, "hear")?;
            let news = tell(cx, news)?;
            let mut args = vec![Value::number(conn as f64)];
            args.extend(news.iter().map(Global::get));
            if blocked {
                args[1] = cx.string("blocked").into();
            }
            cx.call(f, all, &args)
        })();
        if let Err(e) = done {
            event::report(cx, &w, e);
        }
        settle(cx, &w);
    }
}
