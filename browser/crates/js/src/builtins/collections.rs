//! `Map`, `Set`, their weak relatives, `WeakRef`, `FinalizationRegistry` and the stacks of `using`.
use super::base::{entry, groups};
use super::*;

impl Cx {
    pub(crate) fn init_collections(&mut self) {
        // Map.
        let c = self.constructor("Map", 0, map, Intr::MapProto);
        self.set_intr(Intr::Map, c);
        self.add_species(c);
        self.method(c, "groupBy", 2, |cx, a| {
            let all = groups(cx, a, false)?;
            let mut m = MapData::default();
            for (k, g) in all {
                let n = cx.map_key(k);
                m.insert(n, k, g.into());
            }
            Ok(cx.new_intr(Intr::MapProto, Kind::Map(Box::new(m))).into())
        });
        let p = self.intr(Intr::MapProto);
        self.methods(
            p,
            &[
                ("get", 1, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    Ok(this_map(cx, a)?.get(k).unwrap_or_default())
                }),
                ("has", 1, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    Ok(this_map(cx, a)?.index.contains_key(&k).into())
                }),
                ("delete", 1, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    Ok(this_map(cx, a)?.remove(k).into())
                }),
                ("clear", 0, |cx, a| {
                    this_map(cx, a)?.clear();
                    Ok(Value::UNDEFINED)
                }),
                ("forEach", 1, |cx, a| {
                    this_map(cx, a)?;
                    for_each(cx, a)
                }),
                ("keys", 0, |cx, a| {
                    this_map(cx, a)?;
                    Ok(cx.new_iter(IterKind::Map, IterItem::Keys, a.this).into())
                }),
                ("values", 0, |cx, a| {
                    this_map(cx, a)?;
                    Ok(cx.new_iter(IterKind::Map, IterItem::Values, a.this).into())
                }),
                ("getOrInsert", 2, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    if let Some(v) = this_map(cx, a)?.get(k) {
                        return Ok(v);
                    }
                    add(cx, a, k, a.get(1))?;
                    Ok(a.get(1))
                }),
                ("getOrInsertComputed", 2, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    let found = this_map(cx, a)?.get(k);
                    cx.need_function(a.get(1))?;
                    if let Some(v) = found {
                        return Ok(v);
                    }
                    cx.root(k);
                    let key = plain_zero(a.get(0));
                    let v = cx.call(a.get(1), Value::UNDEFINED, &[key])?;
                    add(cx, a, k, v)?;
                    Ok(v)
                }),
            ],
        );
        let f = self.method(p, "set", 2, |cx, a| {
            let k = cx.map_key(a.get(0));
            this_map(cx, a)?;
            add(cx, a, k, a.get(1))?;
            Ok(a.this)
        });
        self.set_intr(Intr::MapSet, f);
        let f = self.method(p, "entries", 0, |cx, a| {
            this_map(cx, a)?;
            Ok(cx.new_iter(IterKind::Map, IterItem::Entries, a.this).into())
        });
        self.set_intr(Intr::MapEntries, f);
        self.put_raw(p, PropKey::Sym(sym::iterator), f.into(), WC);
        self.getters(
            p,
            &[("size", |cx, a| Ok(Value::from(this_map(cx, a)?.live())))],
        );
        self.tag(p, "Map");

        // Set.
        let c = self.constructor("Set", 0, set, Intr::SetProto);
        self.set_intr(Intr::Set, c);
        self.add_species(c);
        let p = self.intr(Intr::SetProto);
        self.methods(
            p,
            &[
                ("has", 1, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    Ok(this_set(cx, a)?.index.contains_key(&k).into())
                }),
                ("delete", 1, |cx, a| {
                    let k = cx.map_key(a.get(0));
                    Ok(this_set(cx, a)?.remove(k).into())
                }),
                ("clear", 0, |cx, a| {
                    this_set(cx, a)?.clear();
                    Ok(Value::UNDEFINED)
                }),
                ("forEach", 1, |cx, a| {
                    this_set(cx, a)?;
                    for_each(cx, a)
                }),
                ("entries", 0, |cx, a| {
                    this_set(cx, a)?;
                    Ok(cx.new_iter(IterKind::Set, IterItem::Entries, a.this).into())
                }),
                ("union", 1, |cx, a| combine(cx, a, Mix::Union)),
                ("intersection", 1, |cx, a| combine(cx, a, Mix::Intersection)),
                ("difference", 1, |cx, a| combine(cx, a, Mix::Difference)),
                ("symmetricDifference", 1, |cx, a| {
                    combine(cx, a, Mix::Symmetric)
                }),
                ("isSubsetOf", 1, is_subset),
                ("isSupersetOf", 1, is_superset),
                ("isDisjointFrom", 1, is_disjoint),
            ],
        );
        let f = self.method(p, "add", 1, |cx, a| {
            let k = cx.map_key(a.get(0));
            this_set(cx, a)?;
            add(cx, a, k, plain_zero(a.get(0)))?;
            Ok(a.this)
        });
        self.set_intr(Intr::SetAdd, f);
        let f = self.method(p, "values", 0, |cx, a| {
            this_set(cx, a)?;
            Ok(cx.new_iter(IterKind::Set, IterItem::Values, a.this).into())
        });
        self.set_intr(Intr::SetValues, f);
        self.put_raw(p, PropKey::Str(atom::keys), f.into(), WC);
        self.put_raw(p, PropKey::Sym(sym::iterator), f.into(), WC);
        self.getters(
            p,
            &[("size", |cx, a| Ok(Value::from(this_set(cx, a)?.live())))],
        );
        self.tag(p, "Set");

        self.init_weak();
        self.init_disposers();
    }
    fn init_weak(&mut self) {
        self.constructor(
            "WeakMap",
            0,
            |cx, a| {
                cx.need_new(a, "WeakMap")?;
                let o = cx.create(a, Intr::WeakMapProto, Kind::WeakMap(Box::default()))?;
                fill_entries(cx, o, a.get(0))
            },
            Intr::WeakMapProto,
        );
        let p = self.intr(Intr::WeakMapProto);
        self.methods(
            p,
            &[
                ("get", 1, |cx, a| {
                    Ok(this_weak(cx, a, true)?
                        .get(&a.get(0))
                        .copied()
                        .unwrap_or_default())
                }),
                ("has", 1, |cx, a| {
                    Ok(this_weak(cx, a, true)?.contains_key(&a.get(0)).into())
                }),
                ("delete", 1, |cx, a| {
                    Ok(this_weak(cx, a, true)?.remove(&a.get(0)).is_some().into())
                }),
                ("set", 2, |cx, a| {
                    this_weak(cx, a, true)?;
                    need_weak(cx, a.get(0))?;
                    cx.heap.bytes += 24;
                    this_weak(cx, a, true)?.insert(a.get(0), a.get(1));
                    Ok(a.this)
                }),
                ("getOrInsert", 2, |cx, a| {
                    this_weak(cx, a, true)?;
                    need_weak(cx, a.get(0))?;
                    Ok(*this_weak(cx, a, true)?.entry(a.get(0)).or_insert(a.get(1)))
                }),
                ("getOrInsertComputed", 2, |cx, a| {
                    this_weak(cx, a, true)?;
                    need_weak(cx, a.get(0))?;
                    cx.need_function(a.get(1))?;
                    if let Some(&v) = this_weak(cx, a, true)?.get(&a.get(0)) {
                        return Ok(v);
                    }
                    let v = cx.call(a.get(1), Value::UNDEFINED, &[a.get(0)])?;
                    this_weak(cx, a, true)?.insert(a.get(0), v);
                    Ok(v)
                }),
            ],
        );
        self.tag(p, "WeakMap");
        self.constructor(
            "WeakSet",
            0,
            |cx, a| {
                cx.need_new(a, "WeakSet")?;
                let o = cx.create(a, Intr::WeakSetProto, Kind::WeakSet(Box::default()))?;
                fill_items(cx, o, a.get(0))
            },
            Intr::WeakSetProto,
        );
        let p = self.intr(Intr::WeakSetProto);
        self.methods(
            p,
            &[
                ("add", 1, |cx, a| {
                    this_weak(cx, a, false)?;
                    need_weak(cx, a.get(0))?;
                    cx.heap.bytes += 24;
                    this_weak(cx, a, false)?.insert(a.get(0), Value::TRUE);
                    Ok(a.this)
                }),
                ("has", 1, |cx, a| {
                    Ok(this_weak(cx, a, false)?.contains_key(&a.get(0)).into())
                }),
                ("delete", 1, |cx, a| {
                    Ok(this_weak(cx, a, false)?.remove(&a.get(0)).is_some().into())
                }),
            ],
        );
        self.tag(p, "WeakSet");
        self.constructor(
            "WeakRef",
            1,
            |cx, a| {
                cx.need_new(a, "WeakRef")?;
                need_weak(cx, a.get(0))?;
                // It stays alive until the end of this turn.
                cx.kept.push(a.get(0));
                cx.create(a, Intr::WeakRefProto, Kind::WeakRef(a.get(0)))
                    .map(Into::into)
            },
            Intr::WeakRefProto,
        );
        let p = self.intr(Intr::WeakRefProto);
        self.methods(
            p,
            &[("deref", 0, |cx, a| {
                let Kind::WeakRef(v) = cx.kind_of(a.this) else {
                    return Err(cx.wrong_this(a, "WeakRef"));
                };
                let v = *v;
                if v.is_cell() && cx.kept.last() != Some(&v) {
                    cx.kept.push(v);
                }
                Ok(v)
            })],
        );
        self.tag(p, "WeakRef");
        self.constructor(
            "FinalizationRegistry",
            1,
            |cx, a| {
                cx.need_new(a, "FinalizationRegistry")?;
                cx.need_function(a.get(0))?;
                let f = Finalizer {
                    callback: a.get(0),
                    entries: vec![],
                    dead: vec![],
                };
                cx.create(a, Intr::FinalizerProto, Kind::Finalizer(Box::new(f)))
                    .map(Into::into)
            },
            Intr::FinalizerProto,
        );
        let p = self.intr(Intr::FinalizerProto);
        self.methods(
            p,
            &[
                ("register", 2, |cx, a| {
                    this_finalizer(cx, a)?;
                    need_weak(cx, a.get(0))?;
                    if cx.same_value(a.get(0), a.get(1)) {
                        return Err(
                            cx.type_error("The target and the held value must not be the same")
                        );
                    }
                    if !a.get(2).is_undefined() {
                        need_weak(cx, a.get(2))?;
                    }
                    this_finalizer(cx, a)?
                        .entries
                        .push((a.get(0), a.get(1), a.get(2)));
                    Ok(Value::UNDEFINED)
                }),
                ("unregister", 1, |cx, a| {
                    this_finalizer(cx, a)?;
                    need_weak(cx, a.get(0))?;
                    let f = this_finalizer(cx, a)?;
                    let n = f.entries.len();
                    f.entries.retain(|e| e.2 != a.get(0));
                    Ok((f.entries.len() < n).into())
                }),
                ("cleanupSome", 0, |cx, a| {
                    this_finalizer(cx, a)?;
                    if !a.get(0).is_undefined() {
                        cx.need_function(a.get(0))?;
                    }
                    Ok(Value::UNDEFINED)
                }),
            ],
        );
        self.tag(p, "FinalizationRegistry");
    }

    // --- `DisposableStack` and `AsyncDisposableStack`.
    fn init_disposers(&mut self) {
        self.constructor(
            "DisposableStack",
            0,
            |cx, a| {
                cx.need_new(a, "DisposableStack")?;
                cx.create(a, Intr::DisposerProto, Kind::Disposer(Box::default()))
                    .map(Into::into)
            },
            Intr::DisposerProto,
        );
        let p = self.intr(Intr::DisposerProto);
        self.methods(
            p,
            &[
                ("adopt", 2, |cx, a| adopt(cx, a, false)),
                ("defer", 1, |cx, a| defer(cx, a, false)),
                ("move", 0, |cx, a| move_stack(cx, a, false)),
                ("use", 1, |cx, a| use_resource(cx, a, false)),
            ],
        );
        let f = self.method(p, "dispose", 0, |cx, a| {
            if !take_open(cx, a, false)? {
                return Ok(Value::UNDEFINED);
            }
            let mut err: Option<Value> = None;
            loop {
                match cx.dispose_next(a.this) {
                    Ok(None) => break,
                    Ok(Some(_)) => {}
                    Err(Error::Throw(e)) => {
                        err = Some(match err {
                            Some(before) => cx.suppressed_error(e, before),
                            None => e,
                        });
                        cx.root(err);
                    }
                    Err(e) => return Err(e),
                }
            }
            err.map_or(Ok(Value::UNDEFINED), |e| Err(Error::Throw(e)))
        });
        self.put_raw(p, PropKey::Sym(sym::dispose), f.into(), WC);
        self.getters(
            p,
            &[("disposed", |cx, a| {
                Ok(this_disposer(cx, a, false)?.disposed.into())
            })],
        );
        self.tag(p, "DisposableStack");

        self.constructor(
            "AsyncDisposableStack",
            0,
            |cx, a| {
                cx.need_new(a, "AsyncDisposableStack")?;
                let d = Disposer {
                    is_async: true,
                    ..Default::default()
                };
                cx.create(a, Intr::AsyncDisposerProto, Kind::Disposer(Box::new(d)))
                    .map(Into::into)
            },
            Intr::AsyncDisposerProto,
        );
        let p = self.intr(Intr::AsyncDisposerProto);
        self.methods(
            p,
            &[
                ("adopt", 2, |cx, a| adopt(cx, a, true)),
                ("defer", 1, |cx, a| defer(cx, a, true)),
                ("move", 0, |cx, a| move_stack(cx, a, true)),
                ("use", 1, |cx, a| use_resource(cx, a, true)),
            ],
        );
        let f = self.method(p, "disposeAsync", 0, dispose_async);
        self.put_raw(p, PropKey::Sym(sym::async_dispose), f.into(), WC);
        self.getters(
            p,
            &[("disposed", |cx, a| {
                Ok(this_disposer(cx, a, true)?.disposed.into())
            })],
        );
        self.tag(p, "AsyncDisposableStack");
    }
}

fn plain_zero(v: Value) -> Value {
    if v.as_number() == Some(0.0) {
        Value::int(0)
    } else {
        v
    }
}
fn this_map<'a>(cx: &'a mut Cx, a: &Args) -> JsResult<&'a mut MapData> {
    if !matches!(cx.kind_of(a.this), Kind::Map(_)) {
        return Err(cx.wrong_this(a, "Map"));
    }
    data(cx, a.this).ok_or(Error::Fatal(Fatal::Interrupted))
}
fn this_set<'a>(cx: &'a mut Cx, a: &Args) -> JsResult<&'a mut MapData> {
    if !matches!(cx.kind_of(a.this), Kind::Set(_)) {
        return Err(cx.wrong_this(a, "Set"));
    }
    data(cx, a.this).ok_or(Error::Fatal(Fatal::Interrupted))
}
fn data(cx: &mut Cx, v: Value) -> Option<&mut MapData> {
    match &mut cx.om(v.as_object()?).kind {
        Kind::Map(m) | Kind::Set(m) => Some(m),
        _ => None,
    }
}
fn add(cx: &mut Cx, a: &Args, norm: Value, v: Value) -> JsResult<()> {
    put(cx, a.this, norm, a.get(0), v)?;
    Ok(())
}
/// Whether it was a collection.
fn put(cx: &mut Cx, to: Value, norm: Value, k: Value, v: Value) -> JsResult<bool> {
    let Some(m) = data(cx, to) else {
        return Ok(false);
    };
    // Growing takes a table of double size while the old one is still there.
    let n = m.index.len();
    if n > 1 << 12 && n == m.index.capacity() {
        cx.reserve(n * 100)?;
    }
    cx.heap.bytes += 32;
    if let Some(m) = data(cx, to) {
        m.insert(norm, plain_zero(k), v);
    }
    Ok(true)
}
fn for_each(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_function(a.get(0))?;
    // An iterator, because the collector may move the entries meanwhile.
    let it = cx.new_iter(IterKind::Map, IterItem::Entries, a.this);
    loop {
        cx.poll()?;
        let n = cx.tmp.len();
        let Some(e) = cx.iter_step(it)? else {
            return Ok(Value::UNDEFINED);
        };
        let Some(e) = e.as_object() else {
            return Ok(Value::UNDEFINED);
        };
        let (k, v) = (cx.item(e, 0)?, cx.item(e, 1)?);
        cx.call(a.get(0), a.get(1), &[v, k, a.this])?;
        cx.tmp.truncate(n);
    }
}
/// Fills a new collection with the method `add` or `set` that scripts can see.
fn fill_entries(cx: &mut Cx, o: Object, items: Value) -> JsResult {
    if items.is_nullish() {
        return Ok(o.into());
    }
    let f = cx.get(o, PropKey::Str(atom::set))?;
    cx.need_function(f)?;
    let direct = f == cx.intr(Intr::MapSet).into();
    cx.iterate(items, |cx, e| {
        let (k, v) = entry(cx, e)?;
        if direct {
            let norm = cx.map_key(k);
            if put(cx, o.into(), norm, k, v)? {
                return Ok(true);
            }
        }
        cx.call(f, o.into(), &[k, v])?;
        Ok(true)
    })?;
    Ok(o.into())
}
fn fill_items(cx: &mut Cx, o: Object, items: Value) -> JsResult {
    if items.is_nullish() {
        return Ok(o.into());
    }
    let f = cx.get(o, PropKey::Str(atom::add))?;
    cx.need_function(f)?;
    let direct = f == cx.intr(Intr::SetAdd).into();
    cx.iterate(items, |cx, v| {
        if direct {
            let norm = cx.map_key(v);
            if put(cx, o.into(), norm, v, plain_zero(v))? {
                return Ok(true);
            }
        }
        cx.call(f, o.into(), &[v])?;
        Ok(true)
    })?;
    Ok(o.into())
}
fn map(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Map")?;
    let o = cx.create(a, Intr::MapProto, Kind::Map(Box::default()))?;
    fill_entries(cx, o, a.get(0))
}
fn set(cx: &mut Cx, a: &Args) -> JsResult {
    cx.need_new(a, "Set")?;
    let o = cx.create(a, Intr::SetProto, Kind::Set(Box::default()))?;
    fill_items(cx, o, a.get(0))
}

// --- Operations between sets.
#[derive(Clone, Copy, PartialEq)]
enum Mix {
    Union,
    Intersection,
    Difference,
    Symmetric,
}
/// Something that behaves like a set: itself, its size, `has` and `keys`.
struct SetLike(Value, f64, Value, Value);
fn set_like(cx: &mut Cx, v: Value) -> JsResult<SetLike> {
    let Some(o) = v.as_object() else {
        let d = cx.describe(v);
        return Err(cx.type_error(format!("{d} is not an object")));
    };
    let n = cx.get(o, PropKey::Str(atom::size))?;
    let n = cx.to_number(n)?;
    if n.is_nan() {
        return Err(cx.type_error("The size of the set is not a number"));
    }
    if n.trunc() < 0.0 {
        return Err(cx.range_error("The size of the set is negative"));
    }
    let has = cx.get(o, PropKey::Str(atom::has))?;
    cx.need_function(has)?;
    let keys = cx.get(o, PropKey::Str(atom::keys))?;
    cx.need_function(keys)?;
    Ok(SetLike(v, n.trunc(), has, keys))
}
impl SetLike {
    fn has(&self, cx: &mut Cx, v: Value) -> JsResult<bool> {
        let r = cx.call(self.2, self.0, &[v])?;
        Ok(cx.truthy(r))
    }
    fn open(&self, cx: &mut Cx) -> JsResult<(Value, Value)> {
        let it = cx.call(self.3, self.0, &[])?;
        if !it.is_object() {
            return Err(cx.type_error("The result of 'keys' is not an object"));
        }
        cx.direct_iterator(it)
    }
    fn each(
        &self,
        cx: &mut Cx,
        f: &mut dyn FnMut(&mut Cx, Value) -> JsResult<bool>,
    ) -> JsResult<()> {
        let (it, next) = self.open(cx)?;
        cx.iterate_direct(it, next, f)
    }
}
/// Goes over the items of `this`, which may change meanwhile.
fn own_items(
    cx: &mut Cx,
    a: &Args,
    f: &mut dyn FnMut(&mut Cx, Value) -> JsResult<bool>,
) -> JsResult<()> {
    let it = cx.new_iter(IterKind::Set, IterItem::Values, a.this);
    while let Some(v) = cx.iter_step(it)? {
        cx.poll()?;
        cx.root(v);
        if !f(cx, v)? {
            break;
        }
    }
    Ok(())
}
type Each<'a> = &'a mut dyn FnMut(&mut Cx, Value) -> JsResult<bool>;
fn run(cx: &mut Cx, iter: Option<(Value, Value)>, f: Each) -> JsResult<()> {
    iter.map_or(Ok(()), |(it, next)| cx.iterate_direct(it, next, f))
}
fn combine(cx: &mut Cx, a: &Args, mix: Mix) -> JsResult {
    this_set(cx, a)?;
    let other = set_like(cx, a.get(0))?;
    let size = this_set(cx, a)?.live() as f64;
    let r = cx.new_intr(Intr::SetProto, Kind::Set(Box::default()));
    let put = |cx: &mut Cx, v: Value| {
        let k = cx.map_key(v);
        cx.heap.bytes += 32;
        if let Some(m) = data(cx, r.into()) {
            m.insert(k, plain_zero(v), plain_zero(v));
        }
    };
    // Asking for the iterator may change this set: the copy comes after.
    let iter = if matches!(mix, Mix::Union | Mix::Symmetric) {
        Some(other.open(cx)?)
    } else {
        None
    };
    let mut copy: Vec<Value> = vec![];
    if mix != Mix::Intersection {
        copy = this_set(cx, a)?
            .entries
            .iter()
            .filter(|e| !e.0.is_hole())
            .map(|e| e.0)
            .collect();
        for &v in &copy {
            put(cx, v);
        }
    }
    match mix {
        Mix::Union => run(cx, iter, &mut |cx, v| {
            put(cx, v);
            Ok(true)
        })?,
        Mix::Intersection if size <= other.1 => own_items(cx, a, &mut |cx, v| {
            if other.has(cx, v)? {
                put(cx, v);
            }
            Ok(true)
        })?,
        Mix::Intersection => other.each(cx, &mut |cx, v| {
            let k = cx.map_key(v);
            if data(cx, a.this).is_some_and(|m| m.index.contains_key(&k)) {
                put(cx, v);
            }
            Ok(true)
        })?,
        Mix::Difference if size <= other.1 => {
            // The items are safe from the script in here.
            cx.new_array(copy.clone());
            for v in copy {
                cx.poll()?;
                if other.has(cx, v)? {
                    let k = cx.map_key(v);
                    if let Some(m) = data(cx, r.into()) {
                        m.remove(k);
                    }
                }
            }
        }
        Mix::Difference => other.each(cx, &mut |cx, v| {
            let k = cx.map_key(v);
            if let Some(m) = data(cx, r.into()) {
                m.remove(k);
            }
            Ok(true)
        })?,
        Mix::Symmetric => run(cx, iter, &mut |cx, v| {
            let k = cx.map_key(v);
            if data(cx, a.this).is_some_and(|m| m.index.contains_key(&k)) {
                if let Some(m) = data(cx, r.into()) {
                    m.remove(k);
                }
            } else {
                put(cx, v);
            }
            Ok(true)
        })?,
    }
    // The removed ones have left holes.
    if let Some(m) = data(cx, r.into()) {
        m.compact();
    }
    Ok(r.into())
}
fn is_subset(cx: &mut Cx, a: &Args) -> JsResult {
    this_set(cx, a)?;
    let other = set_like(cx, a.get(0))?;
    if this_set(cx, a)?.live() as f64 > other.1 {
        return Ok(Value::FALSE);
    }
    let mut all = true;
    own_items(cx, a, &mut |cx, v| {
        all = other.has(cx, v)?;
        Ok(all)
    })?;
    Ok(all.into())
}
fn is_superset(cx: &mut Cx, a: &Args) -> JsResult {
    this_set(cx, a)?;
    let other = set_like(cx, a.get(0))?;
    if (this_set(cx, a)?.live() as f64) < other.1 {
        return Ok(Value::FALSE);
    }
    let mut all = true;
    other.each(cx, &mut |cx, v| {
        let k = cx.map_key(v);
        all = data(cx, a.this).is_some_and(|m| m.index.contains_key(&k));
        Ok(all)
    })?;
    Ok(all.into())
}
fn is_disjoint(cx: &mut Cx, a: &Args) -> JsResult {
    this_set(cx, a)?;
    let other = set_like(cx, a.get(0))?;
    let mut none = true;
    if this_set(cx, a)?.live() as f64 <= other.1 {
        own_items(cx, a, &mut |cx, v| {
            none = !other.has(cx, v)?;
            Ok(none)
        })?;
    } else {
        other.each(cx, &mut |cx, v| {
            let k = cx.map_key(v);
            none = !data(cx, a.this).is_some_and(|m| m.index.contains_key(&k));
            Ok(none)
        })?;
    }
    Ok(none.into())
}

// --- Weak ones.
fn need_weak(cx: &mut Cx, v: Value) -> JsResult<()> {
    let fine = v.is_object()
        || v.as_symbol()
            .is_some_and(|s| cx.heap.syms[s].kind == SymKind::Normal);
    if fine {
        return Ok(());
    }
    let d = cx.describe(v);
    Err(cx.type_error(format!("{d} cannot be held weakly")))
}
fn this_weak<'a>(cx: &'a mut Cx, a: &Args, map: bool) -> JsResult<&'a mut FxMap<Value, Value>> {
    let fine = match cx.kind_of(a.this) {
        Kind::WeakMap(_) => map,
        Kind::WeakSet(_) => !map,
        _ => false,
    };
    match a.this.as_object() {
        Some(o) if fine => match &mut cx.om(o).kind {
            Kind::WeakMap(m) | Kind::WeakSet(m) => Ok(m),
            _ => Err(Error::Fatal(Fatal::Interrupted)),
        },
        _ => Err(cx.wrong_this(a, if map { "WeakMap" } else { "WeakSet" })),
    }
}
fn this_finalizer<'a>(cx: &'a mut Cx, a: &Args) -> JsResult<&'a mut Finalizer> {
    match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Finalizer(_)) => match &mut cx.om(o).kind {
            Kind::Finalizer(f) => Ok(f),
            _ => Err(Error::Fatal(Fatal::Interrupted)),
        },
        _ => Err(cx.wrong_this(a, "FinalizationRegistry")),
    }
}

// --- Stacks of resources.
fn this_disposer<'a>(cx: &'a mut Cx, a: &Args, is_async: bool) -> JsResult<&'a mut Disposer> {
    match a.this.as_object() {
        Some(o) if matches!(cx.kind(o), Kind::Disposer(d) if d.is_async == is_async) => {
            match &mut cx.om(o).kind {
                Kind::Disposer(d) => Ok(d),
                _ => Err(Error::Fatal(Fatal::Interrupted)),
            }
        }
        _ => Err(cx.wrong_this(
            a,
            if is_async {
                "AsyncDisposableStack"
            } else {
                "DisposableStack"
            },
        )),
    }
}
fn open_disposer<'a>(cx: &'a mut Cx, a: &Args, is_async: bool) -> JsResult<&'a mut Disposer> {
    if this_disposer(cx, a, is_async)?.disposed {
        return Err(cx.reference_error("The stack has already been disposed"));
    }
    this_disposer(cx, a, is_async)
}
/// Marks it as disposed. False if it already was.
fn take_open(cx: &mut Cx, a: &Args, is_async: bool) -> JsResult<bool> {
    Ok(!std::mem::replace(
        &mut this_disposer(cx, a, is_async)?.disposed,
        true,
    ))
}
fn use_resource(cx: &mut Cx, a: &Args, is_async: bool) -> JsResult {
    open_disposer(cx, a, is_async)?;
    cx.add_resource(a.this, a.get(0), is_async)?;
    Ok(a.get(0))
}
fn adopt(cx: &mut Cx, a: &Args, is_async: bool) -> JsResult {
    open_disposer(cx, a, is_async)?;
    cx.need_function(a.get(1))?;
    let f = cx.new_function_with(
        "",
        0,
        |cx, a| {
            let (f, v) = (cx.capture(a, 0), cx.capture(a, 1));
            cx.call(f, Value::UNDEFINED, &[v])
        },
        vec![a.get(1), a.get(0)],
    );
    open_disposer(cx, a, is_async)?
        .stack
        .push((Value::UNDEFINED, f.into(), is_async));
    Ok(a.get(0))
}
fn defer(cx: &mut Cx, a: &Args, is_async: bool) -> JsResult {
    open_disposer(cx, a, is_async)?;
    cx.need_function(a.get(0))?;
    open_disposer(cx, a, is_async)?
        .stack
        .push((Value::UNDEFINED, a.get(0), is_async));
    Ok(Value::UNDEFINED)
}
fn move_stack(cx: &mut Cx, a: &Args, is_async: bool) -> JsResult {
    let d = open_disposer(cx, a, is_async)?;
    let new = Disposer {
        stack: std::mem::take(&mut d.stack),
        disposed: false,
        is_async,
    };
    d.disposed = true;
    let proto = if is_async {
        Intr::AsyncDisposerProto
    } else {
        Intr::DisposerProto
    };
    Ok(cx.new_intr(proto, Kind::Disposer(Box::new(new))).into())
}
fn dispose_async(cx: &mut Cx, a: &Args) -> JsResult {
    let p = cx.new_promise();
    match take_open(cx, a, true) {
        Err(e) => cx.reject_with(p, e),
        Ok(false) => cx.resolve_promise(p, Value::UNDEFINED),
        Ok(true) => {
            // The error on its way, the promise and the stack travel from one step to the next.
            let step = cx.new_function_with(
                "",
                1,
                dispose_step,
                vec![Value::HOLE, p.into(), a.this, Value::FALSE],
            );
            cx.set_step(step);
            cx.call(step.into(), Value::UNDEFINED, &[])?;
        }
    }
    Ok(p.into())
}
impl Cx {
    /// The step refers to itself and to its version for errors.
    fn set_step(&mut self, step: Object) {
        let failed = self.new_function_with(
            "",
            1,
            |cx, a| {
                let step = cx.capture(a, 0);
                cx.call(step, Value::TRUE, &[a.get(0)])
            },
            vec![step.into()],
        );
        if let Kind::Native(n) = &mut self.om(step).kind {
            n.captures.push(failed.into());
        }
    }
}
fn dispose_step(cx: &mut Cx, a: &Args) -> JsResult {
    let join = |cx: &mut Cx, e: Value| {
        let before = cx.capture(a, 0);
        let e = if before.is_hole() {
            e
        } else {
            cx.suppressed_error(e, before)
        };
        cx.set_capture(a, 0, e);
    };
    if a.this == Value::TRUE {
        join(cx, a.get(0));
    }
    let Some(p) = cx.capture(a, 1).as_object() else {
        return Ok(Value::UNDEFINED);
    };
    loop {
        let r = match cx.dispose_next(cx.capture(a, 2)) {
            Ok(None) => {
                let e = cx.capture(a, 0);
                if e.is_hole() {
                    cx.resolve_promise(p, Value::UNDEFINED)
                } else {
                    cx.reject_promise(p, e)
                }
                return Ok(Value::UNDEFINED);
            }
            Ok(Some(v)) => cx.promise_resolve_value(if v.is_null() { Value::UNDEFINED } else { v }),
            Err(e) => Err(e),
        };
        match r {
            Ok(q) => {
                let failed = cx.capture(a, 4);
                let ok = Handler::Call(a.callee.into());
                cx.perform_then(
                    q,
                    Reaction {
                        cap: None,
                        ok,
                        err: Handler::Call(failed),
                    },
                );
                return Ok(Value::UNDEFINED);
            }
            Err(Error::Throw(e)) => join(cx, e),
            Err(e) => return Err(e),
        }
    }
}
