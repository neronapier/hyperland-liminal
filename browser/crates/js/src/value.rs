//! Values are 8 bytes: a double, or a tag in the unused NaN space plus a 32-bit payload. Heap things are
//! named by index, never by address, so a mistake with the collector can give a wrong value but never touch
//! foreign memory. That is why the engine needs no `unsafe`.
use std::num::NonZeroU32;

macro_rules! ids {
    ($($(#[$m:meta])* $name:ident),*) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
        pub struct $name(pub(crate) NonZeroU32);
        impl $name {
            #[inline(always)]
            pub(crate) fn from_index(i: u32) -> Self {
                Self(NonZeroU32::new(i).unwrap_or(NonZeroU32::MIN))
            }
            #[inline(always)]
            pub(crate) fn index(self) -> usize {
                self.0.get() as usize
            }
        }
    )*};
}
ids!(
    /// An object of the JavaScript heap.
    Object,
    /// A string of the JavaScript heap. Its text is read with `Cx::text`.
    Str,
    Symbol,
    BigIntId,
    ShapeId,
    TableId,
    EnvId,
    PairId
);

const SHIFT: u32 = 48;
const T_INT: u64 = 0xFFF9;
const T_SPECIAL: u64 = 0xFFFA;
const T_OBJECT: u64 = 0xFFFB;
const T_STRING: u64 = 0xFFFC;
const T_SYMBOL: u64 = 0xFFFD;
const T_BIGINT: u64 = 0xFFFE;
const T_INTERNAL: u64 = 0xFFFF;
const PAIR: u64 = 1 << 32;
const ENV: u64 = 2 << 32;

/// Any ECMAScript value. Copying it does not protect it from the collector: see `Cx::enter` and `Global`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Value(pub(crate) u64);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ValueKind {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(Str),
    Symbol(Symbol),
    BigInt(BigIntId),
    Object(Object),
}

impl Value {
    pub const UNDEFINED: Value = Value(T_SPECIAL << SHIFT);
    pub const NULL: Value = Value(T_SPECIAL << SHIFT | 1);
    pub const FALSE: Value = Value(T_SPECIAL << SHIFT | 2);
    pub const TRUE: Value = Value(T_SPECIAL << SHIFT | 3);
    /// Array hole, binding not yet initialised, deleted map entry.
    pub(crate) const HOLE: Value = Value(T_SPECIAL << SHIFT | 4);
    /// The `prototype` of a function that nobody has asked for yet.
    pub(crate) const LAZY: Value = Value(T_SPECIAL << SHIFT | 5);
    pub const NAN: Value = Value(0x7FF8_0000_0000_0000);
    pub const ZERO: Value = Value(T_INT << SHIFT);

    #[inline(always)]
    fn tag(self) -> u64 {
        self.0 >> SHIFT
    }
    #[inline(always)]
    const fn tagged(tag: u64, payload: u32) -> Value {
        Value(tag << SHIFT | payload as u64)
    }
    #[inline(always)]
    pub const fn int(i: i32) -> Value {
        Value::tagged(T_INT, i as u32)
    }
    #[inline(always)]
    pub fn bool(b: bool) -> Value {
        Value(T_SPECIAL << SHIFT | 2 | b as u64)
    }
    /// Keeps the double as it is: for results of arithmetic, where narrowing would cost more than it gains.
    #[inline(always)]
    pub fn double(f: f64) -> Value {
        if f.is_nan() {
            Value::NAN
        } else {
            Value(f.to_bits())
        }
    }
    /// A number, held as an integer when it is one.
    #[inline(always)]
    pub fn number(f: f64) -> Value {
        let i = f as i32;
        if i as f64 == f && (i != 0 || f.is_sign_positive()) {
            Value::int(i)
        } else {
            Value::double(f)
        }
    }
    pub(crate) fn pair(p: PairId) -> Value {
        Value(T_INTERNAL << SHIFT | PAIR | p.0.get() as u64)
    }
    pub(crate) fn env(p: Option<EnvId>) -> Value {
        Value(T_INTERNAL << SHIFT | ENV | p.map_or(0, |p| p.0.get()) as u64)
    }
    #[inline(always)]
    pub(crate) fn as_pair(self) -> Option<PairId> {
        (self.0 >> 32 == (T_INTERNAL << SHIFT | PAIR) >> 32)
            .then(|| PairId::from_index(self.0 as u32))
    }
    pub(crate) fn as_env(self) -> Option<EnvId> {
        if self.0 >> 32 != (T_INTERNAL << SHIFT | ENV) >> 32 {
            return None;
        }
        NonZeroU32::new(self.0 as u32).map(EnvId)
    }
    #[inline(always)]
    pub fn is_int(self) -> bool {
        self.tag() == T_INT
    }
    #[inline(always)]
    pub fn as_int(self) -> Option<i32> {
        if self.is_int() {
            Some(self.0 as u32 as i32)
        } else {
            None
        }
    }
    #[inline(always)]
    pub(crate) fn is_double(self) -> bool {
        self.0 < T_INT << SHIFT
    }
    #[inline(always)]
    pub fn is_number(self) -> bool {
        self.0 < T_SPECIAL << SHIFT
    }
    /// The number, only if it already is one.
    #[inline(always)]
    pub fn as_number(self) -> Option<f64> {
        if self.is_double() {
            Some(f64::from_bits(self.0))
        } else if self.is_int() {
            Some(self.0 as u32 as i32 as f64)
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn as_object(self) -> Option<Object> {
        if self.tag() == T_OBJECT {
            Some(Object::from_index(self.0 as u32))
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn as_string(self) -> Option<Str> {
        if self.tag() == T_STRING {
            Some(Str::from_index(self.0 as u32))
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn as_symbol(self) -> Option<Symbol> {
        if self.tag() == T_SYMBOL {
            Some(Symbol::from_index(self.0 as u32))
        } else {
            None
        }
    }
    #[inline(always)]
    pub fn as_bigint(self) -> Option<BigIntId> {
        if self.tag() == T_BIGINT {
            Some(BigIntId::from_index(self.0 as u32))
        } else {
            None
        }
    }
    pub fn as_bool(self) -> Option<bool> {
        match self {
            Value::TRUE => Some(true),
            Value::FALSE => Some(false),
            _ => None,
        }
    }
    #[inline(always)]
    pub fn is_object(self) -> bool {
        self.tag() == T_OBJECT
    }
    #[inline(always)]
    pub fn is_string(self) -> bool {
        self.tag() == T_STRING
    }
    #[inline(always)]
    pub fn is_undefined(self) -> bool {
        self == Value::UNDEFINED
    }
    #[inline(always)]
    pub fn is_null(self) -> bool {
        self == Value::NULL
    }
    #[inline(always)]
    pub fn is_nullish(self) -> bool {
        self.0 | 1 == Value::NULL.0
    }
    #[inline(always)]
    pub(crate) fn is_hole(self) -> bool {
        self == Value::HOLE
    }
    /// Whether the collector has anything to do with it.
    #[inline(always)]
    pub(crate) fn is_cell(self) -> bool {
        self.0 >= T_OBJECT << SHIFT
    }
    pub fn kind(self) -> ValueKind {
        if let Some(n) = self.as_number() {
            return ValueKind::Number(n);
        }
        match self.tag() {
            T_OBJECT => ValueKind::Object(Object::from_index(self.0 as u32)),
            T_STRING => ValueKind::String(Str::from_index(self.0 as u32)),
            T_SYMBOL => ValueKind::Symbol(Symbol::from_index(self.0 as u32)),
            T_BIGINT => ValueKind::BigInt(BigIntId::from_index(self.0 as u32)),
            _ => match self {
                Value::TRUE => ValueKind::Bool(true),
                Value::FALSE => ValueKind::Bool(false),
                Value::NULL => ValueKind::Null,
                _ => ValueKind::Undefined,
            },
        }
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.kind().fmt(f)
    }
}
impl Default for Value {
    fn default() -> Self {
        Value::UNDEFINED
    }
}
impl From<Object> for Value {
    #[inline(always)]
    fn from(o: Object) -> Value {
        Value::tagged(T_OBJECT, o.0.get())
    }
}
impl From<Str> for Value {
    #[inline(always)]
    fn from(o: Str) -> Value {
        Value::tagged(T_STRING, o.0.get())
    }
}
impl From<Symbol> for Value {
    fn from(o: Symbol) -> Value {
        Value::tagged(T_SYMBOL, o.0.get())
    }
}
impl From<BigIntId> for Value {
    fn from(o: BigIntId) -> Value {
        Value::tagged(T_BIGINT, o.0.get())
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::bool(b)
    }
}
impl From<i32> for Value {
    fn from(i: i32) -> Value {
        Value::int(i)
    }
}
impl From<u32> for Value {
    fn from(i: u32) -> Value {
        Value::number(i as f64)
    }
}
impl From<usize> for Value {
    fn from(i: usize) -> Value {
        Value::number(i as f64)
    }
}
impl From<f64> for Value {
    fn from(f: f64) -> Value {
        Value::number(f)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(o: Option<T>) -> Value {
        o.map_or(Value::UNDEFINED, Into::into)
    }
}

/// A property key. Integer keys up to 2^32-2 are always `Index`, and `Str` is always an interned string, so
/// keys are compared as numbers.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PropKey {
    Str(Str),
    Sym(Symbol),
    Index(u32),
}

impl From<u32> for PropKey {
    fn from(i: u32) -> Self {
        PropKey::Index(i)
    }
}
impl From<Symbol> for PropKey {
    fn from(s: Symbol) -> Self {
        PropKey::Sym(s)
    }
}

pub(crate) const W: u8 = 1;
pub(crate) const E: u8 = 2;
pub(crate) const C: u8 = 4;
pub(crate) const ACC: u8 = 8;
pub(crate) const WEC: u8 = 7;
pub(crate) const WC: u8 = 5;

/// A property descriptor, complete or partial.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PropDesc {
    pub value: Option<Value>,
    pub get: Option<Value>,
    pub set: Option<Value>,
    pub writable: Option<bool>,
    pub enumerable: Option<bool>,
    pub configurable: Option<bool>,
}

impl PropDesc {
    pub fn data(value: Value, writable: bool, enumerable: bool, configurable: bool) -> PropDesc {
        PropDesc {
            value: Some(value),
            writable: Some(writable),
            enumerable: Some(enumerable),
            configurable: Some(configurable),
            ..Default::default()
        }
    }
    pub fn accessor(get: Value, set: Value, enumerable: bool, configurable: bool) -> PropDesc {
        PropDesc {
            get: Some(get),
            set: Some(set),
            enumerable: Some(enumerable),
            configurable: Some(configurable),
            ..Default::default()
        }
    }
    pub(crate) fn attrs(value: Value, a: u8) -> PropDesc {
        PropDesc::data(value, a & W != 0, a & E != 0, a & C != 0)
    }
    pub fn is_accessor(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }
    pub fn is_data(&self) -> bool {
        self.value.is_some() || self.writable.is_some()
    }
    pub(crate) fn flag_bits(&self) -> u8 {
        let on = |o: Option<bool>, b| if o == Some(true) { b } else { 0 };
        on(self.writable, W) | on(self.enumerable, E) | on(self.configurable, C)
    }
}

/// Why a call into the engine did not give a value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    /// A JavaScript exception, which a script can catch.
    Throw(Value),
    /// The script was stopped. No `catch` or `finally` runs.
    Fatal(Fatal),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fatal {
    Interrupted,
    OutOfMemory,
}

pub type JsResult<T = Value> = Result<T, Error>;
