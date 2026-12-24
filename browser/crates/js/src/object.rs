//! The internal methods of objects: ordinary ones, arrays, proxies and the rest of exotic objects.
use crate::atoms::atom;
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::value::*;

/// Where an own property is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Loc {
    Slot(u32),
    Elem(u32),
    Length,
}

/// What an exotic object says of one of its keys.
enum Own {
    Has(PropDesc),
    No,
    /// Look at its ordinary properties.
    Ordinary,
}

const MAX_SHARED: u32 = 128;

pub(crate) const ABSENT: u32 = u32::MAX;
/// One entry of the memory of lookups that all the accesses share.
#[derive(Clone, Copy)]
pub(crate) struct Memo {
    pub shape: Option<ShapeId>,
    key: PropKey,
    pub holder: Option<Object>,
    pub slot: u32,
    pub epoch: u32,
}
impl Memo {
    pub const NONE: Memo = Memo {
        shape: None,
        key: PropKey::Index(0),
        holder: None,
        slot: 0,
        epoch: 0,
    };
    pub const COUNT: usize = 1024;
    pub fn at(shape: ShapeId, key: PropKey) -> usize {
        let k = match key {
            PropKey::Str(s) => s.index(),
            PropKey::Sym(s) => s.index(),
            PropKey::Index(i) => i as usize,
        };
        (shape.index() ^ k.wrapping_mul(7)) % Memo::COUNT
    }
}

impl Cx {
    pub(crate) fn proto_of(&self, o: Object) -> Option<Object> {
        self.heap.shapes[self.o(o).shape].proto
    }
    #[inline]
    pub(crate) fn has_flag(&self, o: Object, f: u16) -> bool {
        self.o(o).flags & f != 0
    }

    // --- Raw access to ordinary properties.
    #[inline]
    pub(crate) fn find(&self, o: Object, key: PropKey) -> Option<(Loc, u8)> {
        let c = self.o(o);
        if let PropKey::Index(i) = key {
            return match &c.elems {
                Elems::Dense(v) => v
                    .get(i as usize)
                    .filter(|v| !v.is_hole())
                    .map(|_| (Loc::Elem(i), WEC)),
                Elems::Sparse(m) => m.get(&i).map(|e| (Loc::Elem(i), e.1)),
            };
        }
        let s = &self.heap.shapes[c.shape];
        let t = &self.heap.tables[s.table];
        if let Some(i) = t.find(key, s.count) {
            return Some((Loc::Slot(i), t.props[i as usize].1));
        }
        if key == PropKey::Str(atom::length) && matches!(c.kind, Kind::Array(_)) {
            return Some((Loc::Length, if c.flags & LENGTH_RO == 0 { W } else { 0 }));
        }
        None
    }
    #[inline]
    pub(crate) fn load(&mut self, o: Object, l: Loc) -> Value {
        let c = self.o(o);
        match l {
            Loc::Slot(i) => {
                let v = c.slots.get(i as usize).copied().unwrap_or_default();
                if v == Value::LAZY {
                    self.make_prototype(o, i)
                } else {
                    v
                }
            }
            Loc::Elem(i) => match &c.elems {
                Elems::Dense(v) => v.get(i as usize).copied().unwrap_or_default(),
                Elems::Sparse(m) => m.get(&i).map_or(Value::UNDEFINED, |e| e.0),
            },
            Loc::Length => match c.kind {
                Kind::Array(n) => Value::from(n),
                _ => Value::UNDEFINED,
            },
        }
    }
    /// The `prototype` of a function, made when somebody looks at it: most never need it.
    #[cold]
    fn make_prototype(&mut self, o: Object, slot: u32) -> Value {
        let (realm, generator) = match self.kind(o) {
            Kind::Closure(c) => (c.realm, c.func.generator_proto()),
            _ => (self.realm, None),
        };
        let r = &self.realms[realm.0 as usize];
        let proto = r
            .intr
            .get(generator.unwrap_or(Intr::ObjectProto) as usize)
            .copied();
        let p = self.new_object_with_proto(proto);
        if generator.is_none() {
            self.add_prop(p, PropKey::Str(atom::constructor), o.into(), WC);
        }
        self.om(o).slots[slot as usize] = p.into();
        p.into()
    }
    #[inline]
    pub(crate) fn store(&mut self, o: Object, l: Loc, v: Value) {
        let c = self.om(o);
        match l {
            Loc::Slot(i) => {
                if let Some(s) = c.slots.get_mut(i as usize) {
                    *s = v;
                }
            }
            Loc::Elem(i) => match &mut c.elems {
                Elems::Dense(d) => d[i as usize] = v,
                Elems::Sparse(m) => {
                    if let Some(e) = m.get_mut(&i) {
                        e.0 = v;
                    }
                }
            },
            Loc::Length => {}
        }
    }
    fn touch_proto(&mut self, o: Object) {
        if self.has_flag(o, IS_PROTO) {
            self.heap.epoch += 1;
        }
    }
    /// Gives the object a shape of its own.
    fn make_unique(&mut self, o: Object) {
        let old = self.o(o).shape;
        let (proto, table, count, cached, unique) = {
            let s = &self.heap.shapes[old];
            (s.proto, s.table, s.count, s.cached, s.unique)
        };
        if unique && !cached {
            return;
        }
        let table = if unique {
            // Nobody else uses the table: only the name changes, so that caches stop matching.
            table
        } else {
            let mut t = PropTable {
                live: true,
                ..Default::default()
            };
            for i in 0..count as usize {
                let (k, a) = self.heap.tables[table].props[i];
                t.push(k, a);
            }
            self.heap.tables.alloc(t)
        };
        self.heap.bytes += 80;
        let s = Shape {
            proto,
            table,
            count,
            live: true,
            unique: true,
            ..Shape::vacant()
        };
        self.om(o).shape = self.heap.shapes.alloc(s);
    }
    pub(crate) fn make_sparse(
        &mut self,
        o: Object,
    ) -> &mut std::collections::BTreeMap<u32, (Value, u8)> {
        let c = self.om(o);
        if let Elems::Dense(v) = &mut c.elems {
            let m = v
                .vec()
                .drain(..)
                .enumerate()
                .filter(|v| !v.1.is_hole())
                .map(|(i, v)| (i as u32, (v, WEC)));
            c.elems = Elems::Sparse(Box::new(m.collect()));
        }
        match &mut c.elems {
            Elems::Sparse(m) => m,
            Elems::Dense(_) => unreachable!("just converted"),
        }
    }
    /// Adds a property that the object does not have.
    pub(crate) fn add_prop(&mut self, o: Object, key: PropKey, v: Value, attrs: u8) {
        self.touch_proto(o);
        if let PropKey::Index(i) = key {
            let c = self.om(o);
            if let Kind::Array(n) = &mut c.kind {
                *n = (*n).max(i + 1);
            }
            let i = i as usize;
            let grown = match &mut c.elems {
                Elems::Dense(d) if attrs == WEC && i <= d.len() + 1024 + d.len() / 2 => {
                    let cap = d.capacity();
                    if i < d.len() {
                        d[i] = v;
                    } else {
                        let d = d.vec();
                        d.resize(i, Value::HOLE);
                        d.push(v);
                    }
                    d.capacity() - cap
                }
                _ => {
                    self.make_sparse(o).insert(i as u32, (v, attrs));
                    4
                }
            };
            self.heap.bytes += grown * 8;
            return;
        }
        let shape = self.o(o).shape;
        let s = &self.heap.shapes[shape];
        if s.unique {
            // Caches that found this name in a prototype must stop matching.
            self.make_unique(o);
            let shape = self.o(o).shape;
            let t = self.heap.shapes[shape].table;
            self.heap.shapes[shape].count += 1;
            self.heap.tables[t].push(key, attrs);
        } else if s.count >= MAX_SHARED {
            self.make_unique(o);
            return self.add_prop(o, key, v, attrs);
        } else {
            let next = self.heap.extend_shape(shape, key, attrs);
            self.om(o).shape = next;
        }
        self.push_slot(o, v);
    }
    #[inline]
    pub(crate) fn push_slot(&mut self, o: Object, v: Value) {
        let c = self.om(o);
        let cap = c.slots.outside();
        c.slots.push(v);
        let grown = c.slots.outside() - cap;
        self.heap.bytes += grown * 8;
    }
    fn set_attrs(&mut self, o: Object, l: Loc, attrs: u8) {
        self.touch_proto(o);
        match l {
            Loc::Slot(i) => {
                self.make_unique(o);
                let t = self.heap.shapes[self.o(o).shape].table;
                self.heap.tables[t].props[i as usize].1 = attrs;
            }
            Loc::Elem(i) => {
                if let Some(e) = self.make_sparse(o).get_mut(&i) {
                    e.1 = attrs;
                }
            }
            Loc::Length => {
                if attrs & W == 0 {
                    self.om(o).flags |= LENGTH_RO;
                }
            }
        }
    }
    pub(crate) fn remove(&mut self, o: Object, l: Loc) {
        self.touch_proto(o);
        match l {
            Loc::Slot(i) => {
                self.make_unique(o);
                let shape = self.o(o).shape;
                let ti = self.heap.shapes[shape].table;
                let t = &mut self.heap.tables[ti];
                let key = std::mem::replace(&mut t.props[i as usize], (TOMB, 0)).0;
                if let Some(m) = &mut t.map {
                    m.remove(&key);
                }
                self.om(o).slots[i as usize] = Value::UNDEFINED;
                if i as usize + 1 == self.heap.tables[ti].props.len() {
                    self.heap.tables[ti].props.pop();
                    self.heap.shapes[shape].count -= 1;
                    self.om(o).slots.pop();
                    return;
                }
                let t = &self.heap.tables[ti];
                let dead = match &t.map {
                    Some(m) => t.props.len() - m.len(),
                    None => t.props.iter().filter(|p| p.0 == TOMB).count(),
                };
                if t.props.len() >= 16 && i % 8 == 0 && dead * 2 > t.props.len() {
                    let keep: Vec<bool> = t.props.iter().map(|p| p.0 != TOMB).collect();
                    let mut n = PropTable {
                        live: true,
                        ..Default::default()
                    };
                    for p in t.props.iter().filter(|p| p.0 != TOMB) {
                        n.push(p.0, p.1);
                    }
                    let count = n.props.len() as u32;
                    self.heap.shapes[shape].cached = true;
                    self.make_unique(o);
                    let shape = self.o(o).shape;
                    self.heap.shapes[shape].count = count;
                    self.heap.shapes[shape].table = self.heap.tables.alloc(n);
                    let mut k = keep.iter();
                    self.om(o)
                        .slots
                        .retain(|_| k.next().copied().unwrap_or(false));
                }
            }
            Loc::Elem(i) => match &mut self.om(o).elems {
                Elems::Dense(d) => {
                    if i as usize + 1 == d.len() {
                        d.pop();
                    } else {
                        d[i as usize] = Value::HOLE;
                    }
                }
                Elems::Sparse(m) => {
                    m.remove(&i);
                }
            },
            Loc::Length => {}
        }
    }
    pub(crate) fn desc_at(&mut self, o: Object, l: Loc, attrs: u8) -> PropDesc {
        let v = self.load(o, l);
        match v.as_pair() {
            Some(p) => {
                let p = &self.heap.pairs[p];
                PropDesc::accessor(p.0, p.1, attrs & E != 0, attrs & C != 0)
            }
            None => PropDesc::attrs(v, attrs),
        }
    }
    /// Defines or replaces a property without asking anybody.
    pub(crate) fn put_raw(&mut self, o: Object, key: PropKey, v: Value, attrs: u8) {
        match self.find(o, key) {
            Some((l, a)) => {
                self.store(o, l, v);
                if a != attrs {
                    self.set_attrs(o, l, attrs);
                }
            }
            None => self.add_prop(o, key, v, attrs),
        }
    }
    pub(crate) fn put_accessor(
        &mut self,
        o: Object,
        key: PropKey,
        get: Value,
        set: Value,
        attrs: u8,
    ) {
        self.heap.bytes += 16;
        let p = self.heap.pairs.alloc(Pair(get, set));
        self.put_raw(o, key, Value::pair(p), attrs & !W | ACC);
    }
    /// A data property as an assignment on a fresh object would leave it.
    pub(crate) fn put(&mut self, o: Object, key: &str, v: impl Into<Value>) {
        let k = self.key(key);
        self.put_raw(o, k, v.into(), WEC);
    }

    // --- [[GetPrototypeOf]] and company.
    pub fn get_prototype_of(&mut self, o: Object) -> JsResult<Option<Object>> {
        let Kind::Proxy(p) = self.kind(o) else {
            return Ok(self.proto_of(o));
        };
        let inner = p.inner;
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::get_prototype_of)? else {
            return self.get_prototype_of(inner.map_or(o, |i| i.0));
        };
        let r = self.call(trap, handler, &[target.into()])?;
        if !r.is_object() && !r.is_null() {
            return Err(
                self.type_error("'getPrototypeOf' on proxy: trap returned neither object nor null")
            );
        }
        let r = r.as_object();
        if !self.is_extensible(target)? && self.get_prototype_of(target)? != r {
            return Err(self.type_error(
                "'getPrototypeOf' on proxy: proxy target is non-extensible but the trap did not return its actual prototype",
            ));
        }
        Ok(r)
    }
    pub fn set_prototype_of(&mut self, o: Object, proto: Option<Object>) -> JsResult<bool> {
        if let Kind::Proxy(p) = self.kind(o) {
            let inner = p.inner;
            self.check_stack()?;
            let Some((target, handler, trap)) = self.trap(inner, atom::set_prototype_of)? else {
                return self.set_prototype_of(inner.map_or(o, |i| i.0), proto);
            };
            let v = proto.map_or(Value::NULL, Into::into);
            let r = self.call(trap, handler, &[target.into(), v])?;
            if !self.truthy(r) {
                return Ok(false);
            }
            if !self.is_extensible(target)? && self.get_prototype_of(target)? != proto {
                return Err(self.type_error(
                    "'setPrototypeOf' on proxy: trap returned truish for setting a new prototype on the non-extensible proxy target",
                ));
            }
            return Ok(true);
        }
        if self.proto_of(o) == proto {
            return Ok(true);
        }
        if self.o(o).flags & EXTENSIBLE == 0
            || matches!(self.kind(o), Kind::Namespace(_))
            || self.immutable_proto(o)
        {
            return Ok(false);
        }
        let mut p = proto;
        while let Some(x) = p {
            if x == o {
                return Ok(false);
            }
            if matches!(self.kind(x), Kind::Proxy(_)) {
                break;
            }
            p = self.proto_of(x);
        }
        self.change_proto(o, proto);
        Ok(true)
    }
    fn immutable_proto(&self, o: Object) -> bool {
        self.realms.iter().any(|r| r.intr.first() == Some(&o))
    }
    pub(crate) fn change_proto(&mut self, o: Object, proto: Option<Object>) {
        self.touch_proto(o);
        if let Some(p) = proto {
            self.om(p).flags |= IS_PROTO;
        }
        let shape = self.o(o).shape;
        let (table, count, unique) = {
            let s = &self.heap.shapes[shape];
            (s.table, s.count, s.unique)
        };
        if unique {
            self.make_unique(o);
            let shape = self.o(o).shape;
            self.heap.shapes[shape].proto = proto;
            // The new name may be the old one if nothing remembered it.
            return;
        }
        let mut s = self.heap.root_shape(proto);
        for i in 0..count as usize {
            let (k, a) = self.heap.tables[table].props[i];
            s = self.heap.extend_shape(s, k, a);
        }
        self.om(o).shape = s;
    }
    pub fn is_extensible(&mut self, o: Object) -> JsResult<bool> {
        let Kind::Proxy(p) = self.kind(o) else {
            return Ok(self.has_flag(o, EXTENSIBLE));
        };
        let inner = p.inner;
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::is_extensible)? else {
            return self.is_extensible(inner.map_or(o, |i| i.0));
        };
        let r = self.call(trap, handler, &[target.into()])?;
        let r = self.truthy(r);
        if r != self.is_extensible(target)? {
            return Err(self.type_error("'isExtensible' on proxy: trap result does not reflect extensibility of proxy target"));
        }
        Ok(r)
    }
    pub fn prevent_extensions(&mut self, o: Object) -> JsResult<bool> {
        if let Kind::Proxy(p) = self.kind(o) {
            let inner = p.inner;
            self.check_stack()?;
            let Some((target, handler, trap)) = self.trap(inner, atom::prevent_extensions)? else {
                return self.prevent_extensions(inner.map_or(o, |i| i.0));
            };
            let r = self.call(trap, handler, &[target.into()])?;
            let r = self.truthy(r);
            if r && self.is_extensible(target)? {
                return Err(self.type_error("'preventExtensions' on proxy: trap returned truish but the proxy target is extensible"));
            }
            return Ok(r);
        }
        if let Kind::Typed(v) = self.kind(o) {
            let fixed = v.len.is_some()
                && matches!(self.kind(v.buffer), Kind::Buffer(b) if b.max.is_none() || b.shared);
            if !fixed {
                return Ok(false);
            }
        }
        self.touch_proto(o);
        // The cached additions of its old shape must stop matching.
        if !self.heap.shapes[self.o(o).shape].unique {
            self.make_unique(o);
        } else {
            let s = self.o(o).shape;
            self.heap.shapes[s].cached = true;
            self.make_unique(o);
        }
        self.om(o).flags &= !EXTENSIBLE;
        Ok(true)
    }

    // --- Proxies.
    /// The trap of the handler, or `None` when the operation goes to the target.
    fn trap(
        &mut self,
        inner: Option<(Object, Object)>,
        name: Str,
    ) -> JsResult<Option<(Object, Value, Value)>> {
        let Some((target, handler)) = inner else {
            let n = self.text(name);
            return Err(self.type_error(format!(
                "Cannot perform '{n}' on a proxy that has been revoked"
            )));
        };
        self.root(target);
        self.root(handler);
        let f = self.get(handler, PropKey::Str(name))?;
        if f.is_nullish() {
            return Ok(None);
        }
        if !self.is_callable(f) {
            let n = self.text(name);
            return Err(self.type_error(format!("proxy trap '{n}' is not a function")));
        }
        Ok(Some((target, handler.into(), f)))
    }
    fn proxy_error(&mut self, trap: &str, key: PropKey, what: &str) -> Error {
        let k = self.key_text(key);
        self.type_error(format!("'{trap}' on proxy: {what} for property '{k}'"))
    }

    // --- [[GetOwnProperty]].
    fn exotic_own(&mut self, o: Object, key: PropKey) -> JsResult<Own> {
        match self.kind(o) {
            Kind::Typed(_) => {
                let Some(i) = self.typed_key(key) else {
                    return Ok(Own::Ordinary);
                };
                Ok(match i.and_then(|i| self.typed_get(o, i)) {
                    Some(v) => {
                        let free = self.typed_mutable(o);
                        Own::Has(PropDesc::data(v, free, true, free))
                    }
                    None => Own::No,
                })
            }
            Kind::Primitive(v) => {
                let Some(s) = v.as_string() else {
                    return Ok(Own::Ordinary);
                };
                Ok(match key {
                    PropKey::Str(atom::length) => Own::Has(PropDesc::data(
                        Value::from(self.heap.strs[s].len),
                        false,
                        false,
                        false,
                    )),
                    PropKey::Index(i) if i < self.heap.strs[s].len => {
                        let c = self.heap.text(s).at(i as usize);
                        let c = self.unit_str(c);
                        Own::Has(PropDesc::data(c.into(), false, true, false))
                    }
                    _ => Own::Ordinary,
                })
            }
            Kind::Arguments(Some(a)) => {
                let PropKey::Index(i) = key else {
                    return Ok(Own::Ordinary);
                };
                let Some(Some(slot)) = a.slots.get(i as usize).copied() else {
                    return Ok(Own::Ordinary);
                };
                let v = self.heap.envs[a.env].vals[slot as usize];
                let Some((_, attrs)) = self.find(o, key) else {
                    return Ok(Own::No);
                };
                Ok(Own::Has(PropDesc::attrs(v, attrs)))
            }
            Kind::Namespace(m) => {
                let m = *m;
                let PropKey::Sym(_) = key else {
                    return Ok(match self.namespace_get(m, key)? {
                        Some(v) => Own::Has(PropDesc::data(v, true, true, false)),
                        None => Own::No,
                    });
                };
                Ok(Own::Ordinary)
            }
            Kind::Host(h) => {
                let Some(x) = self.classes[h.class.0 as usize].exotic.clone() else {
                    return Ok(Own::Ordinary);
                };
                Ok(match x.get_own(self, o, key)? {
                    Some(d) => Own::Has(d),
                    None => Own::Ordinary,
                })
            }
            _ => Ok(Own::Ordinary),
        }
    }
    pub fn get_own_property(&mut self, o: Object, key: PropKey) -> JsResult<Option<PropDesc>> {
        if self.has_flag(o, EXOTIC) {
            if let Kind::Proxy(p) = self.kind(o) {
                if let PropKey::Sym(s) = key
                    && self.is_private(s)
                {
                    return Ok(self.find(o, key).map(|(l, a)| self.desc_at(o, l, a)));
                }
                let inner = p.inner;
                return self.proxy_get_own(inner, key);
            }
            match self.exotic_own(o, key)? {
                Own::Has(d) => {
                    self.root(d.value.unwrap_or_default());
                    return Ok(Some(d));
                }
                Own::No => return Ok(None),
                Own::Ordinary => {}
            }
        }
        let Some((l, a)) = self.find(o, key) else {
            return Ok(None);
        };
        let d = self.desc_at(o, l, a);
        for v in [d.value, d.get, d.set].into_iter().flatten() {
            self.root(v);
        }
        Ok(Some(d))
    }
    fn proxy_get_own(
        &mut self,
        inner: Option<(Object, Object)>,
        key: PropKey,
    ) -> JsResult<Option<PropDesc>> {
        self.check_stack()?;
        const T: &str = "getOwnPropertyDescriptor";
        let Some((target, handler, trap)) = self.trap(inner, atom::get_own_property_descriptor)?
        else {
            return match inner {
                Some((t, _)) => self.get_own_property(t, key),
                None => Ok(None),
            };
        };
        let k = self.key_value(key);
        let r = self.call(trap, handler, &[target.into(), k])?;
        if !r.is_object() && !r.is_undefined() {
            return Err(self.proxy_error(T, key, "trap returned neither object nor undefined"));
        }
        let own = self.get_own_property(target, key)?;
        let Some(r) = r.as_object() else {
            if let Some(d) = own {
                if d.configurable == Some(false) {
                    return Err(self.proxy_error(
                        T,
                        key,
                        "trap returned undefined for a non-configurable property",
                    ));
                }
                if !self.is_extensible(target)? {
                    return Err(self.proxy_error(
                        T,
                        key,
                        "trap returned undefined and the target is not extensible",
                    ));
                }
            }
            return Ok(None);
        };
        let ext = self.is_extensible(target)?;
        let mut d = self.to_descriptor(r.into())?;
        // Complete it.
        if !d.is_accessor() {
            d.value.get_or_insert(Value::UNDEFINED);
            d.writable.get_or_insert(false);
        } else {
            d.get.get_or_insert(Value::UNDEFINED);
            d.set.get_or_insert(Value::UNDEFINED);
        }
        d.enumerable.get_or_insert(false);
        d.configurable.get_or_insert(false);
        if !self.compatible(ext, &d, own.as_ref()) {
            return Err(self.proxy_error(T, key, "trap returned an incompatible descriptor"));
        }
        if d.configurable == Some(false) {
            let bad = match own {
                None => true,
                Some(t) => {
                    t.configurable == Some(true)
                        || d.writable == Some(false) && t.writable == Some(true)
                }
            };
            if bad {
                return Err(self.proxy_error(
                    T,
                    key,
                    "trap reported non-configurability of a configurable property",
                ));
            }
        }
        Ok(Some(d))
    }

    // --- [[DefineOwnProperty]].
    fn compatible(&mut self, extensible: bool, d: &PropDesc, own: Option<&PropDesc>) -> bool {
        let Some(c) = own else { return extensible };
        if c.configurable == Some(false) {
            if d.configurable == Some(true) || d.enumerable.is_some_and(|e| Some(e) != c.enumerable)
            {
                return false;
            }
            if !d.is_accessor() && !d.is_data() {
                return true;
            }
            if d.is_accessor() != c.is_accessor() {
                return false;
            }
            if c.is_accessor() {
                return d.get.is_none_or(|g| Some(g) == c.get)
                    && d.set.is_none_or(|s| Some(s) == c.set);
            }
            if c.writable == Some(false) {
                return d.writable != Some(true)
                    && d.value
                        .is_none_or(|v| self.same_value(v, c.value.unwrap_or_default()));
            }
        }
        true
    }
    pub fn define_own_property(&mut self, o: Object, key: PropKey, d: PropDesc) -> JsResult<bool> {
        for v in [d.value, d.get, d.set].into_iter().flatten() {
            self.root(v);
        }
        if self.has_flag(o, EXOTIC)
            && let Some(r) = self.exotic_define(o, key, &d)?
        {
            return Ok(r);
        }
        if let Kind::Array(len) = *self.kind(o) {
            match key {
                PropKey::Str(atom::length) => return self.define_length(o, d),
                PropKey::Index(i) if i >= len && self.has_flag(o, LENGTH_RO) => return Ok(false),
                _ => {}
            }
        }
        Ok(self.define_ordinary(o, key, d))
    }
    pub(crate) fn define_ordinary(&mut self, o: Object, key: PropKey, d: PropDesc) -> bool {
        let at = self.find(o, key);
        let own = at.map(|(l, a)| self.desc_at(o, l, a));
        let ext = self.has_flag(o, EXTENSIBLE);
        if !self.compatible(ext, &d, own.as_ref()) {
            return false;
        }
        let Some((loc, old)) = at else {
            if d.is_accessor() {
                let (g, s) = (d.get.unwrap_or_default(), d.set.unwrap_or_default());
                self.put_accessor(o, key, g, s, d.flag_bits());
            } else {
                self.add_prop(o, key, d.value.unwrap_or_default(), d.flag_bits());
            }
            return true;
        };
        let own = own.unwrap_or_default();
        let pick = |n: Option<bool>, bit: u8| match n {
            Some(true) => bit,
            Some(false) => 0,
            None => old & bit,
        };
        let mut attrs = pick(d.enumerable, E) | pick(d.configurable, C);
        if d.is_accessor() {
            let g = d.get.or(own.get).unwrap_or_default();
            let s = d.set.or(own.set).unwrap_or_default();
            self.put_accessor(o, key, g, s, attrs);
            return true;
        }
        if own.is_accessor() {
            if d.is_data() {
                attrs |= if d.writable == Some(true) { W } else { 0 };
                self.put_raw(o, key, d.value.unwrap_or_default(), attrs);
            } else if old != attrs | ACC {
                self.set_attrs(o, loc, attrs | ACC);
            }
            return true;
        }
        attrs |= pick(d.writable, W);
        if let Some(v) = d.value {
            self.store(o, loc, v);
        }
        if attrs != old {
            self.set_attrs(o, loc, attrs);
        }
        true
    }
    fn define_length(&mut self, o: Object, d: PropDesc) -> JsResult<bool> {
        let mut new = None;
        if let Some(v) = d.value {
            let n = self.to_uint32(v)?;
            if n as f64 != self.to_number(v)? {
                return Err(self.range_error("Invalid array length"));
            }
            new = Some(n);
        }
        if d.is_accessor() || d.configurable == Some(true) || d.enumerable == Some(true) {
            return Ok(false);
        }
        let ro = self.has_flag(o, LENGTH_RO);
        let Kind::Array(old) = *self.kind(o) else {
            return Ok(false);
        };
        if ro && (d.writable == Some(true) || new.is_some_and(|n| n != old)) {
            return Ok(false);
        }
        let ok = new.is_none_or(|n| self.set_array_length(o, n));
        if d.writable == Some(false) {
            self.om(o).flags |= LENGTH_RO;
        }
        Ok(ok)
    }
    /// Whether every element past the end could be deleted.
    pub(crate) fn set_array_length(&mut self, o: Object, n: u32) -> bool {
        let c = self.om(o);
        let mut to = n;
        match &mut c.elems {
            Elems::Dense(d) => {
                let d = d.vec();
                d.truncate(n as usize);
                if d.capacity() > 64 && d.len() * 4 < d.capacity() {
                    d.shrink_to(d.len() * 2);
                }
            }
            Elems::Sparse(m) => {
                if let Some((&i, _)) = m.range(n..).rev().find(|e| e.1.1 & C == 0) {
                    to = i + 1;
                }
                m.split_off(&to);
            }
        }
        if let Kind::Array(l) = &mut c.kind {
            *l = to;
        }
        to == n
    }
    fn exotic_define(&mut self, o: Object, key: PropKey, d: &PropDesc) -> JsResult<Option<bool>> {
        match self.kind(o) {
            Kind::Proxy(p) => {
                let inner = p.inner;
                if let PropKey::Sym(s) = key
                    && self.is_private(s)
                {
                    return Ok(None);
                }
                self.check_stack()?;
                const T: &str = "defineProperty";
                let Some((target, handler, trap)) = self.trap(inner, atom::define_property)? else {
                    return self
                        .define_own_property(inner.map_or(o, |i| i.0), key, *d)
                        .map(Some);
                };
                let k = self.key_value(key);
                let obj = self.from_descriptor(d);
                let r = self.call(trap, handler, &[target.into(), k, obj])?;
                if !self.truthy(r) {
                    return Ok(Some(false));
                }
                let own = self.get_own_property(target, key)?;
                let ext = self.is_extensible(target)?;
                let fixed = d.configurable == Some(false);
                let bad = match own {
                    None => !ext || fixed,
                    Some(t) => {
                        !self.compatible(ext, d, Some(&t))
                            || fixed && t.configurable == Some(true)
                            || t.is_data()
                                && t.configurable == Some(false)
                                && t.writable == Some(true)
                                && d.writable == Some(false)
                    }
                };
                if bad {
                    return Err(self.proxy_error(
                        T,
                        key,
                        "trap returned truish for an incompatible descriptor",
                    ));
                }
                Ok(Some(true))
            }
            Kind::Typed(_) => {
                let Some(i) = self.typed_key(key) else {
                    return Ok(None);
                };
                let Some(i) = i.filter(|&i| self.typed_get(o, i).is_some()) else {
                    return Ok(Some(false));
                };
                let no = |b: Option<bool>| b == Some(false);
                if !self.typed_mutable(o) {
                    let own = self.get_own_property(o, key)?;
                    return Ok(Some(self.compatible(false, d, own.as_ref())));
                }
                if no(d.configurable) || no(d.enumerable) || d.is_accessor() || no(d.writable) {
                    return Ok(Some(false));
                }
                if let Some(v) = d.value {
                    self.typed_set(o, i, v)?;
                }
                Ok(Some(true))
            }
            Kind::Primitive(_) => Ok(match self.exotic_own(o, key)? {
                Own::Has(own) => Some(self.compatible(self.has_flag(o, EXTENSIBLE), d, Some(&own))),
                _ => None,
            }),
            Kind::Arguments(Some(a)) => {
                let PropKey::Index(i) = key else {
                    return Ok(None);
                };
                let env = a.env;
                let Some(Some(slot)) = a.slots.get(i as usize).copied() else {
                    return Ok(None);
                };
                let mut d2 = *d;
                if !d.is_accessor() && d.value.is_none() && d.writable == Some(false) {
                    d2.value = Some(self.heap.envs[env].vals[slot as usize]);
                }
                if !self.define_ordinary(o, key, d2) {
                    return Ok(Some(false));
                }
                if let Some(v) = d.value {
                    self.heap.envs[env].vals[slot as usize] = v;
                }
                if (d.is_accessor() || d.writable == Some(false))
                    && let Kind::Arguments(Some(a)) = &mut self.om(o).kind
                {
                    a.slots[i as usize] = None;
                }
                Ok(Some(true))
            }
            Kind::Namespace(_) => {
                if let PropKey::Sym(_) = key {
                    return Ok(None);
                }
                let Some(own) = self.get_own_property(o, key)? else {
                    return Ok(Some(false));
                };
                let ok = d.configurable != Some(true)
                    && d.enumerable != Some(false)
                    && !d.is_accessor()
                    && d.writable != Some(false)
                    && d.value
                        .is_none_or(|v| self.same_value(v, own.value.unwrap_or_default()));
                Ok(Some(ok))
            }
            Kind::Host(h) => match self.classes[h.class.0 as usize].exotic.clone() {
                Some(x) => x.define(self, o, key, d),
                None => Ok(None),
            },
            _ => Ok(None),
        }
    }
    /// CreateDataProperty.
    #[inline]
    pub fn create_data(&mut self, o: Object, key: PropKey, v: Value) -> JsResult<bool> {
        let c = self.o(o);
        if c.flags & (EXOTIC | EXTENSIBLE | LENGTH_RO) == EXTENSIBLE && self.find(o, key).is_none()
        {
            self.add_prop(o, key, v, WEC);
            return Ok(true);
        }
        self.define_own_property(o, key, PropDesc::data(v, true, true, true))
    }
    pub(crate) fn create_data_or_throw(
        &mut self,
        o: Object,
        key: PropKey,
        v: Value,
    ) -> JsResult<()> {
        if !self.create_data(o, key, v)? {
            let k = self.key_text(key);
            return Err(
                self.type_error(format!("Cannot add property {k}, object is not extensible"))
            );
        }
        Ok(())
    }
    pub(crate) fn define_or_throw(&mut self, o: Object, key: PropKey, d: PropDesc) -> JsResult<()> {
        if !self.define_own_property(o, key, d)? {
            let k = self.key_text(key);
            return Err(self.type_error(format!("Cannot redefine property: {k}")));
        }
        Ok(())
    }

    // --- [[HasProperty]].
    pub fn has_property(&mut self, o: Object, key: PropKey) -> JsResult<bool> {
        let mut cur = o;
        loop {
            if self.has_flag(cur, EXOTIC) {
                if let Kind::Proxy(p) = self.kind(cur) {
                    let inner = p.inner;
                    return self.proxy_has(inner, key);
                }
                if let Kind::Namespace(m) = *self.kind(cur)
                    && !matches!(key, PropKey::Sym(_))
                {
                    return Ok(self.namespace_find(m, key).is_some());
                }
                match self.exotic_own(cur, key)? {
                    Own::Has(_) => return Ok(true),
                    Own::No if matches!(self.kind(cur), Kind::Typed(_)) => return Ok(false),
                    _ => {}
                }
            }
            if self.find(cur, key).is_some() {
                return Ok(true);
            }
            match self.proto_of(cur) {
                Some(p) => cur = p,
                None => return Ok(false),
            }
        }
    }
    fn proxy_has(&mut self, inner: Option<(Object, Object)>, key: PropKey) -> JsResult<bool> {
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::has)? else {
            return match inner {
                Some((t, _)) => self.has_property(t, key),
                None => Ok(false),
            };
        };
        let k = self.key_value(key);
        let r = self.call(trap, handler, &[target.into(), k])?;
        let r = self.truthy(r);
        if !r
            && let Some(d) = self.get_own_property(target, key)?
            && (d.configurable == Some(false) || !self.is_extensible(target)?)
        {
            return Err(self.proxy_error("has", key, "trap returned falsish"));
        }
        Ok(r)
    }

    // --- [[Get]].
    /// The property `key` of `o`. The result stays alive as `root` says.
    pub fn get(&mut self, o: Object, key: PropKey) -> JsResult {
        let v = self.get_from(o, key, o.into())?;
        self.root(v);
        Ok(v)
    }
    pub fn get_str(&mut self, o: Object, key: &str) -> JsResult {
        let k = self.key(key);
        self.get(o, k)
    }
    pub(crate) fn get_from(&mut self, o: Object, key: PropKey, receiver: Value) -> JsResult {
        let mut cur = o;
        // Only what is ordinary up to where it is found can be remembered.
        let mut plain = false;
        loop {
            if self.has_flag(cur, EXOTIC) {
                plain = false;
                if let Kind::Proxy(p) = self.kind(cur) {
                    let inner = p.inner;
                    return self.proxy_get(inner, key, receiver);
                }
                match self.exotic_own(cur, key)? {
                    Own::Has(d) => {
                        if let Some(g) = d.get {
                            return if g.is_undefined() {
                                Ok(g)
                            } else {
                                self.call(g, receiver, &[])
                            };
                        }
                        return Ok(d.value.unwrap_or_default());
                    }
                    Own::No if matches!(self.kind(cur), Kind::Typed(_)) => {
                        return Ok(Value::UNDEFINED);
                    }
                    _ => {}
                }
            } else if cur == o {
                if let Some(v) = self.remembered(o, key) {
                    return Ok(v);
                }
                plain = true;
            }
            if let Some((l, _)) = self.find(cur, key) {
                let v = self.load(cur, l);
                let Some(p) = v.as_pair() else {
                    if let (Loc::Slot(slot), true) = (l, plain) {
                        self.remember(o, key, cur, slot);
                    }
                    return Ok(v);
                };
                let g = self.heap.pairs[p].0;
                return if g.is_undefined() {
                    Ok(g)
                } else {
                    self.call(g, receiver, &[])
                };
            }
            match self.proto_of(cur) {
                Some(p) => cur = p,
                None => {
                    if plain {
                        self.remember(o, key, o, ABSENT);
                    }
                    return Ok(Value::UNDEFINED);
                }
            }
        }
    }
    pub(crate) fn is_enumerable(&mut self, o: Object, key: PropKey) -> JsResult<bool> {
        if !self.has_flag(o, EXOTIC) {
            return Ok(self.find(o, key).is_some_and(|(_, a)| a & E != 0));
        }
        let d = self.get_own_property(o, key)?;
        Ok(d.is_some_and(|d| d.enumerable == Some(true)))
    }
    pub(crate) fn has_own(&mut self, o: Object, key: PropKey) -> JsResult<bool> {
        if !self.has_flag(o, EXOTIC) {
            return Ok(self.find(o, key).is_some());
        }
        Ok(self.get_own_property(o, key)?.is_some())
    }
    /// What a property of an ordinary object was the last time that somebody looked in one with its shape.
    #[inline]
    pub(crate) fn remembered(&self, o: Object, key: PropKey) -> Option<Value> {
        let c = self.o(o);
        let m = &self.memo[Memo::at(c.shape, key)];
        if m.shape != Some(c.shape) || m.key != key || m.epoch != self.heap.epoch {
            return None;
        }
        if m.slot == ABSENT {
            return Some(Value::UNDEFINED);
        }
        let v = match m.holder {
            Some(h) => self.o(h).slots.get(m.slot as usize),
            None => c.slots.get(m.slot as usize),
        }?;
        (*v != Value::LAZY && v.as_pair().is_none()).then_some(*v)
    }
    pub(crate) fn remember(&mut self, o: Object, key: PropKey, holder: Object, slot: u32) {
        if let PropKey::Index(_) = key {
            return;
        }
        if slot == ABSENT && matches!(self.kind(o), Kind::Array(_)) {
            return;
        }
        let shape = self.o(o).shape;
        self.heap.shapes[shape].cached = true;
        self.memo[Memo::at(shape, key)] = Memo {
            shape: Some(shape),
            key,
            holder: (holder != o).then_some(holder),
            slot,
            epoch: self.heap.epoch,
        };
    }
    fn proxy_get(
        &mut self,
        inner: Option<(Object, Object)>,
        key: PropKey,
        receiver: Value,
    ) -> JsResult {
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::get)? else {
            return match inner {
                Some((t, _)) => self.get_from(t, key, receiver),
                None => Ok(Value::UNDEFINED),
            };
        };
        let k = self.key_value(key);
        let r = self.call(trap, handler, &[target.into(), k, receiver])?;
        if let Some(d) = self.get_own_property(target, key)?
            && d.configurable == Some(false)
        {
            let wrong =
                d.writable == Some(false) && !self.same_value(d.value.unwrap_or_default(), r);
            if wrong || d.get == Some(Value::UNDEFINED) && !r.is_undefined() {
                return Err(self.proxy_error(
                    "get",
                    key,
                    "trap returned a value that differs from the target",
                ));
            }
        }
        Ok(r)
    }
    /// Property of any value: primitives look into the prototype of their kind.
    pub fn get_v(&mut self, v: Value, key: PropKey) -> JsResult {
        let r = self.get_v_raw(v, key)?;
        self.root(r);
        Ok(r)
    }
    pub(crate) fn get_v_raw(&mut self, v: Value, key: PropKey) -> JsResult {
        if let Some(o) = v.as_object() {
            return self.get_from(o, key, v);
        }
        if let Some(s) = v.as_string() {
            match key {
                PropKey::Str(atom::length) => return Ok(Value::from(self.heap.strs[s].len)),
                PropKey::Index(i) if i < self.heap.strs[s].len => {
                    let c = self.heap.text(s).at(i as usize);
                    return Ok(self.unit_str(c).into());
                }
                _ => {}
            }
        }
        let Some(p) = self.primitive_proto(v) else {
            let k = self.key_text(key);
            let v = if v.is_null() { "null" } else { "undefined" };
            return Err(self.type_error(format!("Cannot read properties of {v} (reading '{k}')")));
        };
        self.get_from(p, key, v)
    }
    pub(crate) fn primitive_proto(&self, v: Value) -> Option<Object> {
        Some(self.intr(match v.kind() {
            ValueKind::String(_) => Intr::StringProto,
            ValueKind::Number(_) => Intr::NumberProto,
            ValueKind::Bool(_) => Intr::BooleanProto,
            ValueKind::Symbol(_) => Intr::SymbolProto,
            ValueKind::BigInt(_) => Intr::BigIntProto,
            _ => return None,
        }))
    }
    pub(crate) fn get_method(&mut self, v: Value, key: PropKey) -> JsResult<Option<Value>> {
        let f = self.get_v(v, key)?;
        if f.is_nullish() {
            return Ok(None);
        }
        if !self.is_callable(f) {
            let k = self.key_text(key);
            return Err(self.type_error(format!("{k} is not a function")));
        }
        Ok(Some(f))
    }
    /// Calls the method `key` of `v`.
    pub fn invoke(&mut self, v: Value, key: PropKey, args: &[Value]) -> JsResult {
        let f = self.get_v(v, key)?;
        if !self.is_callable(f) {
            let k = self.key_text(key);
            return Err(self.type_error(format!("{k} is not a function")));
        }
        self.call(f, v, args)
    }

    // --- [[Set]].
    /// Assigns as strict code does: failing is a TypeError.
    pub fn set(&mut self, o: Object, key: PropKey, v: Value) -> JsResult<()> {
        if !self.set_from(o, key, v, o.into())? {
            let k = self.key_text(key);
            return Err(self.type_error(format!(
                "Cannot assign to read only property '{k}' of object"
            )));
        }
        Ok(())
    }
    pub fn set_str(&mut self, o: Object, key: &str, v: impl Into<Value>) -> JsResult<()> {
        let k = self.key(key);
        self.set(o, k, v.into())
    }
    pub(crate) fn set_from(
        &mut self,
        o: Object,
        key: PropKey,
        v: Value,
        receiver: Value,
    ) -> JsResult<bool> {
        let mut cur = o;
        loop {
            let mut own = None;
            if self.has_flag(cur, EXOTIC) {
                let same = receiver == cur.into();
                match self.kind(cur) {
                    Kind::Proxy(p) => {
                        let inner = p.inner;
                        return self.proxy_set(inner, key, v, receiver);
                    }
                    Kind::Typed(_) => {
                        if let Some(i) = self.typed_key(key) {
                            if !self.typed_mutable(cur) {
                                return Ok(false);
                            }
                            if same {
                                if let Some(i) = i {
                                    self.typed_set(cur, i, v)?;
                                } else {
                                    self.typed_convert(cur, v)?;
                                }
                                return Ok(true);
                            }
                            if i.and_then(|i| self.typed_get(cur, i)).is_none() {
                                return Ok(true);
                            }
                        }
                    }
                    Kind::Namespace(_) => return Ok(false),
                    Kind::Host(h) => {
                        if let Some(x) = self.classes[h.class.0 as usize].exotic.clone()
                            && let Some(r) = x.set(self, cur, key, v, receiver)?
                        {
                            return Ok(r);
                        }
                    }
                    _ => {}
                }
                match self.exotic_own(cur, key)? {
                    Own::Has(d) => own = Some(d),
                    Own::No => {}
                    Own::Ordinary => {
                        own = self.find(cur, key).map(|(l, a)| self.desc_at(cur, l, a))
                    }
                }
            } else if let Some((l, a)) = self.find(cur, key) {
                if a & ACC == 0 {
                    if a & W == 0 {
                        return Ok(false);
                    }
                    if receiver == cur.into() && l != Loc::Length {
                        self.store(cur, l, v);
                        return Ok(true);
                    }
                }
                own = Some(self.desc_at(cur, l, a));
            }
            if let Some(d) = own {
                if d.is_accessor() {
                    let s = d.set.unwrap_or_default();
                    if s.is_undefined() {
                        return Ok(false);
                    }
                    self.call(s, receiver, &[v])?;
                    return Ok(true);
                }
                if d.writable == Some(false) {
                    return Ok(false);
                }
                break;
            }
            match self.proto_of(cur) {
                Some(p) => cur = p,
                None => break,
            }
        }
        let Some(r) = receiver.as_object() else {
            return Ok(false);
        };
        if !self.has_flag(r, EXOTIC) && self.find(r, key).is_none() {
            if !self.has_flag(r, EXTENSIBLE) {
                return Ok(false);
            }
            if let (Kind::Array(n), PropKey::Index(i)) = (self.kind(r), key)
                && i >= *n
                && self.has_flag(r, LENGTH_RO)
            {
                return Ok(false);
            }
            self.add_prop(r, key, v, WEC);
            return Ok(true);
        }
        match self.get_own_property(r, key)? {
            Some(d) => {
                if d.is_accessor() || d.writable == Some(false) {
                    return Ok(false);
                }
                self.define_own_property(
                    r,
                    key,
                    PropDesc {
                        value: Some(v),
                        ..Default::default()
                    },
                )
            }
            None => self.define_own_property(r, key, PropDesc::data(v, true, true, true)),
        }
    }
    fn proxy_set(
        &mut self,
        inner: Option<(Object, Object)>,
        key: PropKey,
        v: Value,
        receiver: Value,
    ) -> JsResult<bool> {
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::set)? else {
            return match inner {
                Some((t, _)) => self.set_from(t, key, v, receiver),
                None => Ok(false),
            };
        };
        let k = self.key_value(key);
        let r = self.call(trap, handler, &[target.into(), k, v, receiver])?;
        if !self.truthy(r) {
            return Ok(false);
        }
        if let Some(d) = self.get_own_property(target, key)?
            && d.configurable == Some(false)
        {
            let wrong =
                d.writable == Some(false) && !self.same_value(d.value.unwrap_or_default(), v);
            if wrong || d.set == Some(Value::UNDEFINED) {
                return Err(self.proxy_error(
                    "set",
                    key,
                    "trap returned truish for a property that cannot change",
                ));
            }
        }
        Ok(true)
    }

    // --- [[Delete]].
    pub fn delete_property(&mut self, o: Object, key: PropKey) -> JsResult<bool> {
        if self.has_flag(o, EXOTIC) {
            match self.kind(o) {
                Kind::Proxy(p) => {
                    let inner = p.inner;
                    return self.proxy_delete(inner, key);
                }
                Kind::Host(h) => {
                    if let Some(x) = self.classes[h.class.0 as usize].exotic.clone()
                        && let Some(r) = x.delete(self, o, key)?
                    {
                        return Ok(r);
                    }
                }
                Kind::Arguments(Some(_)) => {}
                &Kind::Namespace(m) if !matches!(key, PropKey::Sym(_)) => {
                    return Ok(self.namespace_find(m, key).is_none());
                }
                _ => match self.exotic_own(o, key)? {
                    Own::Has(d) => {
                        return Ok(
                            d.configurable == Some(true) && !matches!(self.kind(o), Kind::Typed(_))
                        );
                    }
                    Own::No => return Ok(true),
                    Own::Ordinary => {}
                },
            }
        }
        let Some((l, a)) = self.find(o, key) else {
            return Ok(true);
        };
        if a & C == 0 {
            return Ok(false);
        }
        self.remove(o, l);
        if let (Kind::Arguments(Some(m)), PropKey::Index(i)) = (&mut self.om(o).kind, key)
            && let Some(s) = m.slots.get_mut(i as usize)
        {
            *s = None;
        }
        Ok(true)
    }
    fn proxy_delete(&mut self, inner: Option<(Object, Object)>, key: PropKey) -> JsResult<bool> {
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::delete_property)? else {
            return match inner {
                Some((t, _)) => self.delete_property(t, key),
                None => Ok(false),
            };
        };
        let k = self.key_value(key);
        let r = self.call(trap, handler, &[target.into(), k])?;
        if !self.truthy(r) {
            return Ok(false);
        }
        if let Some(d) = self.get_own_property(target, key)?
            && (d.configurable == Some(false) || !self.is_extensible(target)?)
        {
            return Err(self.proxy_error("deleteProperty", key, "trap returned truish"));
        }
        Ok(true)
    }

    // --- [[OwnPropertyKeys]].
    pub fn own_keys(&mut self, o: Object) -> JsResult<Vec<PropKey>> {
        // The list, and something with each key later.
        let n = match (self.kind(o), &self.o(o).elems) {
            (Kind::Typed(_), _) => self.typed_len(o).unwrap_or(0),
            (Kind::Primitive(v), _) => v.as_string().map_or(0, |s| self.heap.strs[s].len as usize),
            (_, Elems::Dense(d)) => d.len(),
            (_, Elems::Sparse(m)) => m.len(),
        };
        if n > 1 << 16 {
            self.reserve(n * 16)?;
            self.heap.work(n);
        }
        let mut keys: Vec<PropKey> = vec![];
        match self.kind(o) {
            Kind::Proxy(p) => {
                let inner = p.inner;
                return self.proxy_keys(inner);
            }
            Kind::Typed(_) => {
                let n = self.typed_len(o).unwrap_or(0);
                keys.extend((0..n as u32).map(PropKey::Index));
            }
            Kind::Primitive(v) => {
                if let Some(s) = v.as_string() {
                    keys.extend((0..self.heap.strs[s].len).map(PropKey::Index));
                }
            }
            Kind::Namespace(m) => {
                let m = *m;
                keys = self.namespace_keys(m);
            }
            Kind::Host(h) => {
                if let Some(x) = self.classes[h.class.0 as usize].exotic.clone() {
                    keys = x.own_keys(self, o)?;
                    if !keys.is_empty() {
                        let mut seen: FxSet<PropKey> = FxSet::default();
                        keys.retain(|k| seen.insert(*k));
                        keys.extend(
                            self.ordinary_keys(o)
                                .into_iter()
                                .filter(|k| !seen.contains(k)),
                        );
                        // Indices first, then names, then symbols, each in its order.
                        keys.sort_by_key(|k| match k {
                            PropKey::Index(_) => 0,
                            PropKey::Str(_) => 1,
                            PropKey::Sym(_) => 2,
                        });
                        return Ok(keys);
                    }
                }
            }
            _ => {}
        }
        if keys.is_empty() {
            return Ok(self.ordinary_keys(o));
        }
        keys.extend(self.ordinary_keys(o));
        if matches!(self.kind(o), Kind::Primitive(_)) {
            let at = keys
                .iter()
                .position(|k| !matches!(k, PropKey::Index(_)))
                .unwrap_or(keys.len());
            keys.insert(at, PropKey::Str(atom::length));
        }
        Ok(keys)
    }
    fn ordinary_keys(&self, o: Object) -> Vec<PropKey> {
        let c = self.o(o);
        let mut keys: Vec<PropKey> = match &c.elems {
            Elems::Dense(v) => (0..v.len())
                .filter(|&i| !v[i].is_hole())
                .map(|i| PropKey::Index(i as u32))
                .collect(),
            Elems::Sparse(m) => m.keys().map(|&i| PropKey::Index(i)).collect(),
        };
        if matches!(c.kind, Kind::Array(_)) {
            keys.push(PropKey::Str(atom::length));
        }
        if let Kind::Primitive(v) = c.kind
            && v.as_string().is_some_and(|s| self.heap.strs[s].len == 0)
        {
            keys.push(PropKey::Str(atom::length));
        }
        let s = &self.heap.shapes[c.shape];
        let props = &self.heap.tables[s.table].props[..s.count as usize];
        keys.reserve_exact(props.len());
        let mut symbols = false;
        for (k, _) in props {
            match k {
                PropKey::Str(_) => keys.push(*k),
                PropKey::Sym(_) => symbols = true,
                PropKey::Index(_) => {}
            }
        }
        if symbols {
            let mine = |k: &PropKey| matches!(k, PropKey::Sym(s) if !self.is_private(*s));
            keys.extend(props.iter().map(|p| p.0).filter(mine));
        }
        keys
    }
    fn proxy_keys(&mut self, inner: Option<(Object, Object)>) -> JsResult<Vec<PropKey>> {
        self.check_stack()?;
        let Some((target, handler, trap)) = self.trap(inner, atom::own_keys)? else {
            return match inner {
                Some((t, _)) => self.own_keys(t),
                None => Ok(vec![]),
            };
        };
        let r = self.call(trap, handler, &[target.into()])?;
        let Some(list) = r.as_object() else {
            return Err(self.type_error("CreateListFromArrayLike called on non-object"));
        };
        let n = self.length_of(list)?;
        let mut keys = vec![];
        let mut seen: FxSet<PropKey> = FxSet::default();
        for i in 0..n {
            let v = self.get_index(list, i)?;
            if !v.is_string() && v.as_symbol().is_none() {
                return Err(self.type_error(
                    "'ownKeys' on proxy: trap result must contain only strings and symbols",
                ));
            }
            let k = self.to_key(v)?;
            if !seen.insert(k) {
                return Err(self.type_error("'ownKeys' on proxy: trap returned duplicate entries"));
            }
            keys.push(k);
        }
        let ext = self.is_extensible(target)?;
        let mut fixed = false;
        let own = self.own_keys(target)?;
        for &k in &own {
            let d = self.get_own_property(target, k)?;
            let hard = d.is_some_and(|d| d.configurable == Some(false));
            fixed |= hard;
            if (hard || !ext) && !seen.contains(&k) {
                return Err(self.proxy_error("ownKeys", k, "trap result did not include the key"));
            }
        }
        let _ = fixed;
        if !ext && keys.len() != own.len() {
            return Err(self.type_error(
                "'ownKeys' on proxy: trap returned extra keys but proxy target is non-extensible",
            ));
        }
        Ok(keys)
    }

    // --- Descriptors as objects.
    pub(crate) fn to_descriptor(&mut self, v: Value) -> JsResult<PropDesc> {
        let Some(o) = v.as_object() else {
            let t = self.describe(v);
            return Err(self.type_error(format!("Property description must be an object: {t}")));
        };
        let mut d = PropDesc::default();
        let field = |cx: &mut Cx, k: Str| -> JsResult<Option<Value>> {
            let k = PropKey::Str(k);
            if cx.has_property(o, k)? {
                cx.get(o, k).map(Some)
            } else {
                Ok(None)
            }
        };
        d.enumerable = field(self, atom::enumerable)?.map(|v| self.truthy(v));
        d.configurable = field(self, atom::configurable)?.map(|v| self.truthy(v));
        d.value = field(self, atom::value)?;
        d.writable = field(self, atom::writable)?.map(|v| self.truthy(v));
        d.get = field(self, atom::get)?;
        d.set = field(self, atom::set)?;
        for (f, what) in [(d.get, "Getter"), (d.set, "Setter")] {
            if let Some(f) = f
                && !f.is_undefined()
                && !self.is_callable(f)
            {
                let t = self.describe(f);
                return Err(self.type_error(format!("{what} must be a function: {t}")));
            }
        }
        if d.is_accessor() && d.is_data() {
            return Err(self.type_error(
                "Invalid property descriptor. Cannot both specify accessors and a value or writable attribute",
            ));
        }
        Ok(d)
    }
    #[allow(clippy::wrong_self_convention)]
    pub(crate) fn from_descriptor(&mut self, d: &PropDesc) -> Value {
        let o = self.new_object();
        let b = |b: Option<bool>| b.map(Value::bool);
        let all = [
            (atom::value, d.value),
            (atom::writable, b(d.writable)),
            (atom::get, d.get),
            (atom::set, d.set),
            (atom::enumerable, b(d.enumerable)),
            (atom::configurable, b(d.configurable)),
        ];
        for (k, v) in all {
            if let Some(v) = v {
                self.add_prop(o, PropKey::Str(k), v, WEC);
            }
        }
        o.into()
    }

    // --- Lists.
    pub(crate) fn length_of(&mut self, o: Object) -> JsResult<u64> {
        if let Kind::Array(n) = self.kind(o) {
            return Ok(*n as u64);
        }
        let v = self.get(o, PropKey::Str(atom::length))?;
        self.to_length(v)
    }
    pub(crate) fn index_key(&mut self, i: u64) -> PropKey {
        if i < u32::MAX as u64 {
            PropKey::Index(i as u32)
        } else {
            self.key(&i.to_string())
        }
    }
    pub(crate) fn get_index(&mut self, o: Object, i: u64) -> JsResult {
        let k = self.index_key(i);
        self.get(o, k)
    }
    /// The elements of an array or anything with `length`.
    pub fn list_from(&mut self, v: Value) -> JsResult<Vec<Value>> {
        let Some(o) = v.as_object() else {
            return Err(self.type_error("CreateListFromArrayLike called on non-object"));
        };
        let n = self.length_of(o)?;
        if let (Kind::Array(_), Elems::Dense(d)) = (self.kind(o), &self.o(o).elems)
            && d.len() as u64 == n
            && !d.contains(&Value::HOLE)
        {
            return Ok(d.to_vec());
        }
        if n > MAX_STACK as u64 * 16 {
            return Err(self.range_error("Invalid array length"));
        }
        (0..n).map(|i| self.get_index(o, i)).collect()
    }
}
