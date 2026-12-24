//! The standard library.
mod array;
mod base;
mod buffer;
mod collections;
pub mod date;
mod error;
pub(crate) mod intl;
mod iterator;
mod json;
mod number;
pub mod promise;
mod reflect;
mod regexp;
mod string;
mod temporal;
pub mod typed;
mod views;
mod zone;

pub(crate) use temporal::Temporal;

use crate::atoms::{atom, sym};
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::value::*;

/// Name, length and code of a method. `@@name` is a well-known symbol.
pub(crate) type Method = (&'static str, u32, NativeFn);

impl Cx {
    pub(crate) fn new_realm(&mut self) -> RealmId {
        let id = RealmId(self.realms.len() as u32);
        let before = std::mem::replace(&mut self.realm, id);
        let root = self.heap.root_shape(None);
        let object = self.alloc_obj(root, Kind::Ordinary, 0);
        let shape = self.heap.root_shape(Some(object));
        let global = self.alloc_obj(shape, Kind::Ordinary, 0);
        self.realms.push(Realm {
            global,
            global_this: global,
            intr: vec![object; INTRINSICS],
            lex: FxMap::default(),
            lex_vals: vec![],
            classes: vec![],
            shapes: [shape; 5],
            alive: true,
            last_match: None,
            math_seed: 0,
        });
        self.init_realm();
        self.realm = before;
        id
    }
    fn init_realm(&mut self) {
        use Intr::*;
        let object = self.intr(ObjectProto);
        for i in FunctionProto as usize + 1..Intr::Object as usize {
            self.r_mut().intr[i] = self.new_object_with_proto(Some(object));
        }
        let s = self.heap.root_shape(Some(object));
        let s = self.heap.extend_shape(s, PropKey::Str(atom::value), WEC);
        self.r_mut().shapes[4] = self.heap.extend_shape(s, PropKey::Str(atom::done), WEC);
        let n = Native {
            f: nothing,
            quick: Quick::No,
            rust: None,
            captures: vec![],
            realm: self.realm,
        };
        let f = self.native_raw(atom::empty.into(), 0, n, object, 0);
        self.r_mut().intr[FunctionProto as usize] = f;
        let s = self.heap.root_shape(Some(f));
        let s = self.heap.extend_shape(s, PropKey::Str(atom::length), C);
        let s = self.heap.extend_shape(s, PropKey::Str(atom::name), C);
        self.r_mut().shapes[3] = s;
        self.r_mut().shapes[2] = self.heap.extend_shape(s, PropKey::Str(atom::prototype), W);

        self.init_base();
        self.init_error();
        self.init_iterator();
        self.init_array();
        self.init_number();
        self.init_string();
        self.init_regexp();
        self.init_collections();
        self.init_promise();
        self.init_buffer();
        self.init_typed();
        self.init_reflect();
        self.init_json();
        self.init_date();
        self.init_intl();
        self.init_temporal();
        self.mark_quick();
    }
    pub(crate) fn r_mut(&mut self) -> &mut Realm {
        &mut self.realms[self.realm.0 as usize]
    }
    pub(crate) fn set_intr(&mut self, i: Intr, o: Object) {
        self.r_mut().intr[i as usize] = o;
    }

    // --- To build the library.
    fn spec_key(&mut self, name: &str) -> (PropKey, Value) {
        if let Some(s) = name.strip_prefix("@@") {
            let full = format!("Symbol.{s}");
            let i = sym::TEXTS.iter().position(|t| *t == full).unwrap_or(0);
            let shown = self.heap.intern(&format!("[{full}]"));
            return (PropKey::Sym(Symbol::from_index(i as u32 + 1)), shown.into());
        }
        let s = self.heap.intern(name);
        (self.key_of_str(s), s.into())
    }
    /// Marks the functions that the interpreter knows how to do by itself.
    fn mark_quick(&mut self) {
        // What is found in them is remembered from the first moment, before any object inherits from them.
        use Intr::{BigIntProto, BooleanProto, NumberProto, StringProto, SymbolProto};
        for p in [
            StringProto,
            NumberProto,
            BooleanProto,
            SymbolProto,
            BigIntProto,
        ] {
            let p = self.intr(p);
            self.om(p).flags |= IS_PROTO;
        }
        for (path, q) in [
            ("String.prototype.charCodeAt", Quick::CharCodeAt),
            ("String.prototype.charAt", Quick::CharAt),
            ("String.fromCharCode", Quick::FromCharCode),
            ("Array.prototype.push", Quick::Push),
            ("Array.isArray", Quick::IsArray),
            ("Math.floor", Quick::Floor),
            ("Math.abs", Quick::Abs),
            ("Math.max", Quick::Max),
            ("Math.min", Quick::Min),
            ("Object.prototype.hasOwnProperty", Quick::HasOwn),
        ] {
            let mut at = Some(self.r().global);
            for name in path.split('.') {
                let k = self.key(name);
                at = at
                    .and_then(|o| self.find(o, k).map(|(l, _)| self.load(o, l)))
                    .and_then(|v| v.as_object());
            }
            if let Some(f) = at
                && let Kind::Native(n) = &mut self.om(f).kind
            {
                n.quick = q;
            }
        }
    }
    pub(crate) fn native(&mut self, name: Value, len: u32, f: NativeFn, flags: u16) -> Object {
        let proto = self.intr(Intr::FunctionProto);
        let n = Native {
            f,
            quick: Quick::No,
            rust: None,
            captures: vec![],
            realm: self.realm,
        };
        self.native_raw(name, len, n, proto, flags)
    }
    pub(crate) fn method(&mut self, o: Object, name: &str, len: u32, f: NativeFn) -> Object {
        let (key, shown) = self.spec_key(name);
        let f = self.native(shown, len, f, 0);
        self.put_raw(o, key, f.into(), WC);
        f
    }
    pub(crate) fn methods(&mut self, o: Object, list: &[Method]) {
        for &(name, len, f) in list {
            self.method(o, name, len, f);
        }
    }
    pub(crate) fn accessor(&mut self, o: Object, name: &str, get: NativeFn, set: Option<NativeFn>) {
        let (key, shown) = self.spec_key(name);
        let shown = shown
            .as_string()
            .map(|s| self.text(s).to_string())
            .unwrap_or_default();
        let g = self.heap.intern(&format!("get {shown}")).into();
        let g = self.native(g, 0, get, 0);
        let s = match set {
            Some(f) => {
                let n = self.heap.intern(&format!("set {shown}")).into();
                self.native(n, 1, f, 0).into()
            }
            None => Value::UNDEFINED,
        };
        self.put_accessor(o, key, g.into(), s, C);
    }
    pub(crate) fn getters(&mut self, o: Object, list: &[(&str, NativeFn)]) {
        for &(name, f) in list {
            self.accessor(o, name, f, None);
        }
    }
    /// A global constructor tied to its prototype.
    pub(crate) fn constructor(&mut self, name: &str, len: u32, f: NativeFn, proto: Intr) -> Object {
        let c = self.hidden_constructor(name, len, f, proto);
        let g = self.r().global;
        let key = self.key(name);
        self.put_raw(g, key, c.into(), WC);
        c
    }
    pub(crate) fn hidden_constructor(
        &mut self,
        name: &str,
        len: u32,
        f: NativeFn,
        proto: Intr,
    ) -> Object {
        let n = self.heap.intern(name).into();
        let c = self.native(n, len, f, CONSTRUCTOR);
        let p = self.intr(proto);
        self.put_raw(c, PropKey::Str(atom::prototype), p.into(), 0);
        self.put_raw(p, PropKey::Str(atom::constructor), c.into(), WC);
        c
    }
    pub(crate) fn tag(&mut self, o: Object, tag: &str) {
        let v = self.heap.intern(tag).into();
        self.put_raw(o, PropKey::Sym(sym::to_string_tag), v, C);
    }
    /// A global object that is only a place for functions.
    pub(crate) fn namespace(&mut self, name: &str) -> Object {
        let o = self.new_object();
        let g = self.r().global;
        let key = self.key(name);
        self.put_raw(g, key, o.into(), WC);
        self.tag(o, name);
        o
    }
    /// The object that a constructor returns, with the prototype that `new.target` asks for.
    pub(crate) fn create(&mut self, args: &Args, proto: Intr, kind: Kind) -> JsResult<Object> {
        let nt = args.new_target.as_object().unwrap_or(args.callee);
        let p = self.proto_from(nt, proto)?;
        Ok(self.new_kind(Some(p), kind, 0))
    }
    pub(crate) fn need_new(&mut self, args: &Args, name: &str) -> JsResult<()> {
        if args.is_construct() {
            return Ok(());
        }
        Err(self.type_error(format!("Constructor {name} requires 'new'")))
    }
    pub(crate) fn need_function(&mut self, v: Value) -> JsResult<()> {
        if self.is_callable(v) {
            return Ok(());
        }
        let d = self.describe(v);
        Err(self.type_error(format!("{d} is not a function")))
    }
    /// `this` is not of the class of the method.
    #[cold]
    pub(crate) fn wrong_this(&mut self, args: &Args, class: &str) -> Error {
        let f = self.function_name(args.callee);
        let d = self.describe(args.this);
        self.type_error(format!(
            "Method {class}.prototype.{f} called on incompatible receiver {d}"
        ))
    }
    /// The constructor that a method has to use to create objects like `o`.
    pub(crate) fn species(&mut self, o: Object, default: Intr) -> JsResult {
        let c = self.get(o, PropKey::Str(atom::constructor))?;
        let default = self.intr(default).into();
        if c.is_undefined() || c == default && self.plain_species(default) {
            return Ok(default);
        }
        let Some(c) = c.as_object() else {
            return Err(self.type_error("The constructor property is not an object"));
        };
        let s = self.get(c, PropKey::Sym(sym::species))?;
        if s.is_nullish() {
            return Ok(default);
        }
        if !self.is_constructor(s) {
            return Err(self.type_error("Symbol.species is not a constructor"));
        }
        Ok(s)
    }
    /// Whether nobody has touched the `Symbol.species` of a constructor of the language.
    fn plain_species(&mut self, c: Value) -> bool {
        let Some(c) = c.as_object() else { return false };
        let Some((l, a)) = self.find(c, PropKey::Sym(sym::species)) else {
            return false;
        };
        if a & ACC == 0 {
            return false;
        }
        let Some(p) = self.load(c, l).as_pair() else {
            return false;
        };
        matches!(self.kind_of(self.heap.pairs[p].0), Kind::Native(n) if n.f as usize == this_value as *const () as usize)
    }
    pub(crate) fn add_species(&mut self, c: Object) {
        self.accessor(c, "@@species", this_value, None);
    }
}

pub(crate) fn nothing(_: &mut Cx, _: &Args) -> JsResult {
    Ok(Value::UNDEFINED)
}
pub(crate) fn this_value(_: &mut Cx, args: &Args) -> JsResult {
    Ok(args.this)
}
