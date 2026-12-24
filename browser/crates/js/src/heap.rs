//! The heap: one arena per kind of cell, a mark and sweep collector, and interned strings.
//!
//! The collector only runs at the safe points of the interpreter (calls and backward jumps), so code in Rust
//! may hold plain ids between two calls into scripts. What it holds across them must be a root: arguments,
//! new objects and the results of `Cx::get` and `Cx::call` are, until the native function returns.
use crate::atoms::{atom, sym};
use crate::kinds::Kind;
use crate::small::{Items, Slots};
use crate::text::{Builder, Text};
use crate::value::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The hash of rustc: quick on ids. Tables whose keys a page chooses hold ids given by the engine, not by it.
#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64)
    }
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64)
    }
    fn write_isize(&mut self, i: isize) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}
pub type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;
pub type FxSet<K> = HashSet<K, BuildHasherDefault<Fx>>;

pub trait Id: Copy {
    fn at(self) -> usize;
    fn new(i: u32) -> Self;
}
macro_rules! id { ($($t:ident)*) => {$(impl Id for $t {
    #[inline(always)] fn at(self) -> usize { self.index() }
    fn new(i: u32) -> Self { $t::from_index(i) }
})*} }
id!(Object Str Symbol BigIntId ShapeId TableId EnvId PairId);

pub trait Cell {
    fn vacant() -> Self;
    fn is_vacant(&self) -> bool;
    /// Bytes outside the cell itself.
    fn extra(&self) -> usize {
        0
    }
}

/// The cells of a kind, in blocks of 64: one that has nothing left goes back to the system.
pub struct Arena<I, T> {
    blocks: Vec<Option<Box<[T; BLOCK]>>>,
    /// A bit for each cell of the block. Those of the block where cells are being taken from are all set.
    used: Vec<u64>,
    marks: Vec<u64>,
    /// Where cells are being taken from, and which are left there.
    now: usize,
    /// Where to look for the next one.
    from: usize,
    left: u64,
    /// There is no block after `now` with something and room.
    only_empty: bool,
    live: usize,
    /// While the collector looks for what is alive, changing a cell that it has already seen makes it look again:
    /// everything that changes one goes through `IndexMut`.
    marking: bool,
    again: Vec<u32>,
    /// Bytes of the cells seen.
    counted: usize,
    /// While there are dead cells to free: the blocks from the first to the second still have them.
    sweeping: (usize, usize),
    id: PhantomData<I>,
}
const BLOCK: usize = 64;
impl<I: Id, T: Cell> Arena<I, T> {
    fn new() -> Self {
        let mut a = Arena {
            blocks: vec![],
            used: vec![],
            marks: vec![],
            now: 0,
            from: 0,
            left: 0,
            only_empty: true,
            live: 0,
            marking: false,
            again: vec![],
            counted: 0,
            sweeping: (0, 0),
            id: PhantomData,
        };
        // Nothing has the number 0.
        a.alloc(T::vacant());
        a
    }
    /// Those in use.
    pub fn all(&self) -> impl Iterator<Item = &T> {
        let blocks = self.blocks.iter().flatten();
        blocks.flat_map(|b| b.iter()).filter(|c| !c.is_vacant())
    }
    /// The places without anything, and the bytes that they take.
    pub fn spare(&self) -> (usize, usize) {
        let n = self.blocks.iter().flatten().count() * BLOCK - self.live;
        (n, n * size_of::<T>())
    }
    #[inline]
    pub fn alloc(&mut self, cell: T) -> I {
        if self.left == 0 {
            self.next_block();
        }
        let at = self.left.trailing_zeros() as usize;
        self.left &= self.left - 1;
        self.live += 1;
        if let Some(b) = &mut self.blocks[self.now] {
            b[at % BLOCK] = cell;
        }
        I::new((self.now * BLOCK + at) as u32)
    }
    #[cold]
    #[inline(never)]
    fn next_block(&mut self) {
        // First the holes of those that will be there anyway.
        let mut to = None;
        if !self.only_empty {
            to = self.find_block(|u| u != 0 && u != u64::MAX);
            if to.is_none() {
                self.only_empty = true;
                self.from = 0;
            }
        }
        let to = to
            .or_else(|| self.find_block(|u| u == 0))
            .unwrap_or(self.used.len());
        if to == self.used.len() {
            self.used.push(0);
            self.blocks.push(None);
            self.marks.push(0);
        }
        if self.blocks[to].is_none() {
            let b: Box<[T]> = (0..BLOCK).map(|_| T::vacant()).collect();
            self.blocks[to] = b.try_into().ok();
        }
        self.left = !std::mem::replace(&mut self.used[to], u64::MAX);
        self.now = to;
        self.from = to;
    }
    /// The first from `from` on, without those that still have dead cells.
    fn find_block(&self, fine: impl Fn(u64) -> bool) -> Option<usize> {
        let (dirty, clean) = self.sweeping;
        let look = |from: usize, to: usize| {
            let all = self.used.get(from..to).unwrap_or_default();
            all.iter().position(|&u| fine(u)).map(|i| from + i)
        };
        if self.from < dirty {
            look(self.from, dirty).or_else(|| look(clean, self.used.len()))
        } else {
            look(self.from.max(clean), self.used.len())
        }
    }
    pub fn live(&self) -> usize {
        self.live
    }
    /// Whether nobody had marked it yet.
    #[inline]
    pub fn mark(&mut self, id: I) -> bool {
        let (w, bit) = (&mut self.marks[id.at() / BLOCK], 1 << (id.at() % BLOCK));
        if *w & bit != 0 {
            return false;
        }
        *w |= bit;
        self.counted += size_of::<T>() + self[id].extra();
        true
    }
    #[inline]
    pub fn is_marked(&self, id: I) -> bool {
        let w = self.marks.get(id.at() / BLOCK);
        w.is_some_and(|w| w >> (id.at() % BLOCK) & 1 != 0)
    }
    #[cold]
    #[inline(never)]
    fn changing(&mut self, id: I) {
        if self.is_marked(id) {
            self.marks[id.at() / BLOCK] &= !(1 << (id.at() % BLOCK));
            self.again.push(id.at() as u32);
            let was = size_of::<T>() + self[id].extra();
            self.counted = self.counted.saturating_sub(was);
        }
    }
    fn begin(&mut self) {
        self.marks.clear();
        self.marks.resize(self.used.len(), 0);
        self.marks[0] = 1;
        self.counted = 0;
        self.again.clear();
        self.marking = true;
    }
    fn end_mark(&mut self) {
        self.marking = false;
        self.again = vec![];
        if let Some(u) = self.used.get_mut(self.now) {
            *u &= !self.left;
        }
        self.left = 0;
        self.sweeping = (0, self.used.len());
        self.now = 0;
        self.from = 0;
        self.only_empty = false;
    }
    /// Every cell that is marked.
    fn marked(&mut self, mut f: impl FnMut(&mut T)) {
        for (b, &m) in self.blocks.iter_mut().zip(&self.marks) {
            let Some(b) = b else { continue };
            let mut m = m;
            while m != 0 {
                f(&mut b[m.trailing_zeros() as usize % BLOCK]);
                m &= m - 1;
            }
        }
    }
    /// Frees the dead cells of some blocks. `true`: there are no more.
    fn sweep(&mut self, blocks: usize) -> bool {
        let (from, end) = self.sweeping;
        let to = end.min(from + blocks);
        for i in from..to {
            let (m, u) = (self.marks[i], self.used[i]);
            let mut dead = u & !m;
            self.used[i] = m;
            self.live -= dead.count_ones() as usize;
            if m == 0 {
                self.blocks[i] = None;
            } else if let Some(b) = &mut self.blocks[i] {
                while dead != 0 {
                    b[dead.trailing_zeros() as usize % BLOCK] = T::vacant();
                    dead &= dead - 1;
                }
            }
        }
        self.sweeping.0 = to;
        // There may be new holes.
        self.only_empty = false;
        self.from = 0;
        if to < end {
            return false;
        }
        self.sweeping = (0, 0);
        while self.used.last() == Some(&0) {
            self.used.pop();
            self.blocks.pop();
            self.marks.pop();
        }
        if self.now >= self.used.len() {
            (self.now, self.left) = (0, 0);
        }
        true
    }
}
#[cold]
#[inline(never)]
fn no_block() -> ! {
    unreachable!("a cell that has been collected")
}
impl<I: Id, T: Cell> Index<I> for Arena<I, T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: I) -> &T {
        match &self.blocks[i.at() / BLOCK] {
            Some(b) => &b[i.at() % BLOCK],
            None => no_block(),
        }
    }
}
impl<I: Id, T: Cell> IndexMut<I> for Arena<I, T> {
    #[inline(always)]
    fn index_mut(&mut self, i: I) -> &mut T {
        if self.marking {
            self.changing(i);
        }
        match &mut self.blocks[i.at() / BLOCK] {
            Some(b) => &mut b[i.at() % BLOCK],
            None => no_block(),
        }
    }
}

pub enum StrData {
    Flat(Text),
    Rope(Str, Str),
    Vacant,
}
pub struct StrCell {
    pub data: StrData,
    pub len: u32,
    /// Some unit does not fit in a byte.
    pub wide: bool,
    /// The interned string with the same text, once somebody has needed it.
    pub atom: Option<Str>,
}
impl Cell for StrCell {
    fn vacant() -> Self {
        StrCell {
            data: StrData::Vacant,
            len: 0,
            wide: false,
            atom: None,
        }
    }
    fn is_vacant(&self) -> bool {
        matches!(self.data, StrData::Vacant)
    }
    fn extra(&self) -> usize {
        match &self.data {
            StrData::Flat(t) => t.outside(),
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum SymKind {
    Vacant,
    Normal,
    Registered,
    /// A private name of a class: never seen by reflection nor proxies.
    Private,
}
pub struct SymCell {
    pub desc: Option<Str>,
    pub kind: SymKind,
}
impl Cell for SymCell {
    fn vacant() -> Self {
        SymCell {
            desc: None,
            kind: SymKind::Vacant,
        }
    }
    fn is_vacant(&self) -> bool {
        self.kind == SymKind::Vacant
    }
}
impl Cell for Option<Rc<crate::bigint::BigInt>> {
    fn vacant() -> Self {
        None
    }
    fn is_vacant(&self) -> bool {
        self.is_none()
    }
    fn extra(&self) -> usize {
        self.as_ref().map_or(0, |b| b.bytes())
    }
}

pub enum Elems {
    /// Every property is writable, enumerable and configurable; `HOLE` where there is none.
    Dense(Items),
    Sparse(Box<BTreeMap<u32, (Value, u8)>>),
}

pub struct ObjCell {
    pub shape: ShapeId,
    pub flags: u16,
    pub slots: Slots,
    pub elems: Elems,
    pub kind: Kind,
}
pub const EXTENSIBLE: u16 = 1;
/// Some shape has it as prototype: changing its properties invalidates what is cached through it.
pub const IS_PROTO: u16 = 2;
pub const CALLABLE: u16 = 4;
pub const CONSTRUCTOR: u16 = 8;
/// `document.all`.
pub const HTMLDDA: u16 = 16;
/// Its own properties are not just `slots` and `elems`.
pub const EXOTIC: u16 = 32;
pub const LENGTH_RO: u16 = 64;
/// `call` or `apply` of `Function.prototype`: the interpreter goes straight to the function.
pub const FORWARD: u16 = 128;
/// It is `apply` and not `call`.
pub const APPLY: u16 = 256;

impl Cell for ObjCell {
    fn vacant() -> Self {
        ObjCell {
            shape: ShapeId::from_index(1),
            flags: 0,
            slots: Slots::new(),
            elems: Elems::Dense(Items::new()),
            kind: Kind::Vacant,
        }
    }
    fn is_vacant(&self) -> bool {
        matches!(self.kind, Kind::Vacant)
    }
    fn extra(&self) -> usize {
        let elems = match &self.elems {
            Elems::Dense(v) => v.capacity() * 8,
            Elems::Sparse(m) => m.len() * 28,
        };
        self.slots.outside() * 8 + elems + self.kind.heap_size()
    }
}

pub enum Transitions {
    None,
    One(PropKey, u8, ShapeId),
    Many(Box<FxMap<(PropKey, u8), ShapeId>>),
}
/// Which properties an object has and at which slot. Objects built the same way share it.
pub struct Shape {
    pub proto: Option<Object>,
    pub table: TableId,
    pub count: u32,
    pub live: bool,
    /// It belongs to one object, that changes it in place.
    pub unique: bool,
    /// An inline cache may remember it.
    pub cached: bool,
    pub transitions: Transitions,
}
impl Cell for Shape {
    fn vacant() -> Self {
        Shape {
            proto: None,
            table: TableId::from_index(1),
            count: 0,
            live: false,
            unique: false,
            cached: false,
            transitions: Transitions::None,
        }
    }
    fn is_vacant(&self) -> bool {
        !self.live
    }
}

/// The properties of a family of shapes: each one uses the first `count`.
#[derive(Default)]
pub struct PropTable {
    pub props: Vec<(PropKey, u8)>,
    pub map: Option<FxMap<PropKey, u32>>,
    pub live: bool,
}
/// A deleted property of a unique shape: no property can have this key.
pub const TOMB: PropKey = PropKey::Index(u32::MAX);
impl PropTable {
    #[inline]
    pub fn find(&self, key: PropKey, count: u32) -> Option<u32> {
        match &self.map {
            Some(m) => m.get(&key).copied().filter(|&i| i < count),
            None => self
                .props
                .iter()
                .take(count as usize)
                .position(|p| p.0 == key)
                .map(|i| i as u32),
        }
    }
    pub fn push(&mut self, key: PropKey, attrs: u8) {
        let i = self.props.len() as u32;
        self.props.push((key, attrs));
        if let Some(m) = &mut self.map {
            m.insert(key, i);
        } else if i >= 8 {
            self.map = Some(
                self.props
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (p.0, i as u32))
                    .collect(),
            );
        }
    }
}
impl Cell for PropTable {
    fn vacant() -> Self {
        PropTable::default()
    }
    fn is_vacant(&self) -> bool {
        !self.live
    }
    fn extra(&self) -> usize {
        self.props.capacity() * 12 + self.map.as_ref().map_or(0, |m| m.capacity() * 14)
    }
}

/// The names of the bindings of an environment, for `eval` and `with`.
pub struct ScopeInfo {
    pub names: Vec<(Str, crate::analyze::VarKind)>,
    pub function: bool,
    /// The names are the parameters, and the body has its own scope: what `eval` declares here is in one of them.
    pub params: bool,
}
pub struct Env {
    pub parent: Option<EnvId>,
    pub vals: Slots,
    pub info: Option<Rc<ScopeInfo>>,
    /// The object of a `with`, or what `eval` has declared in a function.
    pub obj: Option<Object>,
    pub live: bool,
}
impl Cell for Env {
    fn vacant() -> Self {
        Env {
            parent: None,
            vals: Slots::new(),
            info: None,
            obj: None,
            live: false,
        }
    }
    fn is_vacant(&self) -> bool {
        !self.live
    }
    fn extra(&self) -> usize {
        self.vals.outside() * 8
    }
}
/// Getter and setter.
pub struct Pair(pub Value, pub Value);
impl Cell for Pair {
    fn vacant() -> Self {
        Pair(Value::HOLE, Value::HOLE)
    }
    fn is_vacant(&self) -> bool {
        self.0.is_hole()
    }
}

/// What the collector has found alive so far.
#[derive(Default)]
pub struct Tracer {
    values: Vec<Value>,
    pub(crate) codes: Vec<Rc<crate::bytecode::Code>>,
    /// Bytes of the source and what was read of it, and of the code, that are still in use.
    pub(crate) programs: crate::census::Programs,
    /// Functions that nobody has called yet.
    pub(crate) infos: Vec<Rc<crate::bytecode::FuncInfo>>,
    pub(crate) realms: Vec<u32>,
    /// What the weak maps keep for keys that nobody has reached yet.
    pub(crate) waiting: FxMap<Value, Vec<Value>>,
    done: FxMap<u64, ()>,
    /// Long arrays, and how much of each has been seen: they are not looked at all at once.
    long: Vec<(Object, usize)>,
    /// The objects of the host, which can change without the collector knowing.
    hosts: Vec<Object>,
    pub(crate) weak: Vec<Object>,
}
impl Tracer {
    /// `true` the first time it is asked for `key` in this collection: for a host that marks many objects at once,
    /// such as all those of a tree.
    pub fn once(&mut self, key: u64) -> bool {
        self.done.insert(key, ()).is_none()
    }
    #[inline]
    pub fn value(&mut self, v: Value) {
        if v.is_cell() {
            self.values.push(v);
        }
    }
    pub fn values(&mut self, vs: &[Value]) {
        self.values.extend(vs.iter().filter(|v| v.is_cell()));
    }
    /// A key that is alive keeps its values.
    fn reached(&mut self, key: Value) {
        if !self.waiting.is_empty()
            && let Some(v) = self.waiting.remove(&key)
        {
            self.values.extend(v);
        }
    }
    pub fn object(&mut self, o: Object) {
        self.values.push(o.into());
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.values.is_empty() && self.long.is_empty() && self.codes.is_empty()
    }
    pub(crate) fn code(&mut self, c: &Rc<crate::bytecode::Code>) {
        self.codes.push(c.clone());
    }
    pub(crate) fn func(&mut self, f: &crate::bytecode::FuncProto) {
        match f.code.get() {
            Some(c) => self.codes.push(c.clone()),
            None => {
                self.programs.waiting += 1;
                self.infos.push(f.info.clone());
            }
        }
    }
}

pub struct Heap {
    pub objs: Arena<Object, ObjCell>,
    pub strs: Arena<Str, StrCell>,
    pub syms: Arena<Symbol, SymCell>,
    pub bigs: Arena<BigIntId, Option<Rc<crate::bigint::BigInt>>>,
    pub shapes: Arena<ShapeId, Shape>,
    pub tables: Arena<TableId, PropTable>,
    pub envs: Arena<EnvId, Env>,
    pub pairs: Arena<PairId, Pair>,
    /// Open addressing over the texts of the interned strings.
    atoms: Vec<Option<Str>>,
    atom_count: usize,
    pub roots: FxMap<Option<Object>, ShapeId>,
    pub registry: FxMap<Str, Symbol>,
    pub bytes: usize,
    pub threshold: usize,
    /// Grows whenever something cached through a prototype may have changed.
    pub epoch: u32,
    pub collections: u32,
    pub longest_pause: Duration,
    /// When the last cycle ended, and how much room it left for the next: from 1 to 4.
    rested: Option<Instant>,
    room: usize,
    pub programs: crate::census::Programs,
    /// How much can be done before looking at the time again.
    pub fuel: u32,
}

fn hash_text(t: &Text) -> usize {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ t.len() as u64;
    let mut mix = |c: u64| h = (h.rotate_left(5) ^ c).wrapping_mul(0x517c_c1b7_2722_0a95);
    match t {
        Text::L(s) => s.iter().for_each(|&c| mix(c as u64)),
        Text::U(s) => s.iter().for_each(|&c| mix(c as u64)),
    }
    h.rotate_left(26) as usize
}

pub const MB: usize = 1 << 20;
const FIRST_THRESHOLD: usize = 16 * MB;

impl Heap {
    pub fn new() -> Heap {
        let mut h = Heap {
            objs: Arena::new(),
            strs: Arena::new(),
            syms: Arena::new(),
            bigs: Arena::new(),
            shapes: Arena::new(),
            tables: Arena::new(),
            envs: Arena::new(),
            pairs: Arena::new(),
            atoms: vec![None; 4096],
            atom_count: 0,
            roots: FxMap::default(),
            registry: FxMap::default(),
            bytes: 0,
            threshold: FIRST_THRESHOLD,
            epoch: 1,
            collections: 0,
            programs: Default::default(),
            longest_pause: Duration::ZERO,
            rested: None,
            room: 1,
            fuel: 1024,
        };
        for t in atom::TEXTS {
            h.intern_text((*t).into());
        }
        for c in 0..=255u8 {
            h.alloc_text(Text::L([c].as_slice().into()));
        }
        for c in 0..=255u8 {
            let s = Heap::char_str(c);
            h.atomize(s);
        }
        for t in sym::TEXTS {
            let desc = h.intern(t);
            h.syms.alloc(SymCell {
                desc: Some(desc),
                kind: SymKind::Normal,
            });
        }
        h.root_shape(None);
        h
    }
    /// Strings of one Latin-1 character always exist.
    #[inline]
    pub fn char_str(c: u8) -> Str {
        Str::from_index(atom::TEXTS.len() as u32 + 1 + c as u32)
    }
    pub fn alloc_text(&mut self, t: Text) -> Str {
        let len = t.len() as u32;
        self.bytes += 40 + t.outside();
        self.strs.alloc(StrCell {
            wide: matches!(t, Text::U(_)),
            data: StrData::Flat(t),
            len,
            atom: None,
        })
    }
    pub fn text_str(&mut self, t: Text) -> Str {
        match &t {
            Text::L(s) if s.is_empty() => atom::empty,
            Text::L(s) if s.len() == 1 => Heap::char_str(s[0]),
            _ => self.alloc_text(t),
        }
    }
    pub fn concat(&mut self, a: Str, b: Str) -> Str {
        let (la, lb) = (self.strs[a].len, self.strs[b].len);
        if la == 0 {
            return b;
        }
        if lb == 0 {
            return a;
        }
        if la + lb <= 24
            && let (StrData::Flat(Text::L(x)), StrData::Flat(Text::L(y))) =
                (&self.strs[a].data, &self.strs[b].data)
        {
            let mut buf = [0u8; 24];
            buf[..x.len()].copy_from_slice(x);
            buf[x.len()..x.len() + y.len()].copy_from_slice(y);
            let t = Text::L(buf[..x.len() + y.len()].into());
            return self.alloc_text(t);
        }
        self.bytes += 40;
        self.strs.alloc(StrCell {
            data: StrData::Rope(a, b),
            len: la + lb,
            wide: self.strs[a].wide || self.strs[b].wide,
            atom: None,
        })
    }
    /// Its text in one piece. A rope is flattened once, without recursion however deep it is.
    #[inline]
    pub fn text(&mut self, s: Str) -> &Text {
        if let StrData::Rope(..) = self.strs[s].data {
            self.flatten(s);
        }
        let s = if matches!(self.strs[s].data, StrData::Flat(_)) {
            s
        } else {
            atom::empty
        };
        match &self.strs[s].data {
            StrData::Flat(t) => t,
            _ => unreachable!("the empty string is made with the heap"),
        }
    }
    /// Straight to its place: a rope that shares pieces has many more leaves than nodes.
    /// Discounts the work of going through `n` things.
    #[inline]
    pub fn work(&mut self, n: usize) {
        self.fuel = self.fuel.saturating_sub((n >> 8).min(1 << 20) as u32);
    }
    fn flatten(&mut self, s: Str) {
        self.work(self.strs[s].len as usize);
        let mut out = Builder::with_capacity(self.strs[s].len as usize, self.strs[s].wide);
        let mut todo = vec![s];
        while let Some(x) = todo.pop() {
            match &self.strs[x].data {
                StrData::Rope(a, b) => todo.extend([*b, *a]),
                StrData::Flat(t) => out.text(t),
                StrData::Vacant => {}
            }
        }
        let t = out.finish();
        self.bytes += t.outside();
        self.strs[s].data = StrData::Flat(t);
    }
    pub fn intern(&mut self, s: &str) -> Str {
        self.intern_text(s.into())
    }
    pub fn intern_text(&mut self, t: Text) -> Str {
        if let Text::L(s) = &t
            && s.len() == 1
            && self.strs.live() > atom::TEXTS.len() + 256
        {
            return Heap::char_str(s[0]);
        }
        match self.find_atom(&t) {
            Ok(s) => s,
            Err(slot) => {
                let s = self.alloc_text(t);
                self.add_atom(slot, s);
                s
            }
        }
    }
    fn find_atom(&self, t: &Text) -> Result<Str, usize> {
        let mask = self.atoms.len() - 1;
        let mut i = hash_text(t) & mask;
        while let Some(s) = self.atoms[i] {
            if let StrData::Flat(x) = &self.strs[s].data
                && x == t
            {
                return Ok(s);
            }
            i = (i + 1) & mask;
        }
        Err(i)
    }
    fn add_atom(&mut self, slot: usize, s: Str) {
        self.strs[s].atom = Some(s);
        self.atoms[slot] = Some(s);
        self.atom_count += 1;
        if self.atom_count * 2 > self.atoms.len() {
            self.rebuild_atoms(self.atoms.len() * 2, |_| true);
        }
    }
    fn rebuild_atoms(&mut self, size: usize, keep: impl Fn(Str) -> bool) {
        let old = std::mem::replace(&mut self.atoms, vec![None; size]);
        self.atom_count = 0;
        for s in old.into_iter().flatten().filter(|&s| keep(s)) {
            let StrData::Flat(t) = &self.strs[s].data else {
                continue;
            };
            let mut i = hash_text(t) & (size - 1);
            while self.atoms[i].is_some() {
                i = (i + 1) & (size - 1);
            }
            self.atoms[i] = Some(s);
            self.atom_count += 1;
        }
    }
    /// The interned string with the text of `s`.
    #[inline]
    pub fn atomize(&mut self, s: Str) -> Str {
        if let Some(a) = self.strs[s].atom {
            return a;
        }
        let t = self.text(s).clone();
        let a = match self.find_atom(&t) {
            Ok(a) => a,
            Err(slot) => {
                self.add_atom(slot, s);
                s
            }
        };
        self.strs[s].atom = Some(a);
        a
    }
    pub fn str_eq(&mut self, a: Str, b: Str) -> bool {
        if a == b {
            return true;
        }
        if self.strs[a].len != self.strs[b].len {
            return false;
        }
        if let (Some(x), Some(y)) = (self.strs[a].atom, self.strs[b].atom) {
            return x == y;
        }
        self.text(a);
        self.text(b);
        match (&self.strs[a].data, &self.strs[b].data) {
            (StrData::Flat(x), StrData::Flat(y)) => x == y,
            _ => false,
        }
    }

    pub fn root_shape(&mut self, proto: Option<Object>) -> ShapeId {
        if let Some(&s) = self.roots.get(&proto) {
            return s;
        }
        let table = self.tables.alloc(PropTable {
            live: true,
            ..Default::default()
        });
        let s = self.shapes.alloc(Shape {
            proto,
            table,
            live: true,
            ..Shape::vacant()
        });
        if let Some(p) = proto {
            self.objs[p].flags |= IS_PROTO;
        }
        self.bytes += 160;
        self.roots.insert(proto, s);
        s
    }
    /// The shape of `from` with one more property.
    pub fn extend_shape(&mut self, from: ShapeId, key: PropKey, attrs: u8) -> ShapeId {
        let hit = match &self.shapes[from].transitions {
            Transitions::One(k, a, s) if *k == key && *a == attrs => Some(*s),
            Transitions::Many(m) => m.get(&(key, attrs)).copied(),
            _ => None,
        };
        if let Some(s) = hit {
            return s;
        }
        let (proto, table, count) = {
            let s = &self.shapes[from];
            (s.proto, s.table, s.count)
        };
        let table = if self.tables[table].props.len() == count as usize {
            table
        } else {
            let mut t = PropTable {
                live: true,
                ..Default::default()
            };
            for i in 0..count as usize {
                let (k, a) = self.tables[table].props[i];
                t.push(k, a);
            }
            self.tables.alloc(t)
        };
        self.tables[table].push(key, attrs);
        self.bytes += 100;
        let s = self.shapes.alloc(Shape {
            proto,
            table,
            count: count + 1,
            live: true,
            ..Shape::vacant()
        });
        let t = &mut self.shapes[from].transitions;
        match t {
            Transitions::None => *t = Transitions::One(key, attrs, s),
            Transitions::One(k, a, o) => {
                *t = Transitions::Many(Box::new(
                    [((*k, *a), *o), ((key, attrs), s)].into_iter().collect(),
                ))
            }
            Transitions::Many(m) => {
                m.insert((key, attrs), s);
            }
        }
        s
    }

    // --- Collection. `Cx::collect` marks the roots and then calls these.
    pub fn begin_mark(&mut self) {
        self.objs.begin();
        self.strs.begin();
        self.syms.begin();
        self.bigs.begin();
        self.shapes.begin();
        self.tables.begin();
        self.envs.begin();
        self.pairs.begin();
        for i in 1..=(atom::TEXTS.len() + 256) as u32 {
            self.strs.mark(Str::from_index(i));
        }
        for i in 1..=sym::TEXTS.len() as u32 {
            self.syms.mark(Symbol::from_index(i));
        }
    }
    pub fn is_marked(&self, v: Value) -> bool {
        match v.kind() {
            ValueKind::Object(o) => self.objs.is_marked(o),
            ValueKind::Symbol(s) => self.syms.is_marked(s),
            ValueKind::String(s) => self.strs.is_marked(s),
            ValueKind::BigInt(b) => self.bigs.is_marked(b),
            _ => true,
        }
    }
    fn reach_shape(&mut self, s: ShapeId, t: &mut Tracer) {
        if self.shapes.mark(s) {
            let s = &self.shapes[s];
            if let Some(p) = s.proto {
                t.object(p);
            }
            self.reach_table(s.table, t);
        }
    }
    fn reach_table(&mut self, i: TableId, t: &mut Tracer) {
        if self.tables.mark(i) {
            for (k, _) in &self.tables[i].props {
                match *k {
                    PropKey::Str(s) => t.value(s.into()),
                    PropKey::Sym(s) => t.value(s.into()),
                    PropKey::Index(_) => {}
                }
            }
        }
    }
    /// Marks what can be reached from `t`, as many as `count` at most. `true`: there is nothing left there.
    pub fn drain(&mut self, t: &mut Tracer, count: usize) -> bool {
        const PIECE: usize = 2048;
        for _ in 0..count {
            let Some(v) = t.values.pop() else {
                let Some((o, at)) = t.long.pop() else {
                    return true;
                };
                if let Elems::Dense(v) = &self.objs[o].elems {
                    let to = v.len().min(at + PIECE);
                    t.values(v[..].get(at..to).unwrap_or_default());
                    if to < v.len() {
                        t.long.push((o, to));
                    }
                }
                continue;
            };
            if let Some(o) = v.as_object() {
                if !self.objs.mark(o) {
                    continue;
                }
                t.reached(v);
                let c = &self.objs[o];
                t.values(&c.slots);
                match &c.elems {
                    Elems::Dense(v) if v.len() > PIECE => t.long.push((o, 0)),
                    Elems::Dense(v) => t.values(v),
                    Elems::Sparse(m) => m.values().for_each(|v| t.value(v.0)),
                }
                c.kind.trace(t);
                if c.kind.is_weak() {
                    t.weak.push(o);
                }
                if let Kind::Host(_) = c.kind {
                    t.hosts.push(o);
                }
                self.reach_shape(c.shape, t);
            } else if let Some(s) = v.as_string() {
                if self.strs.mark(s) {
                    let c = &self.strs[s];
                    if let Some(a) = c.atom
                        && a != s
                    {
                        t.values.push(a.into());
                    }
                    if let StrData::Rope(a, b) = c.data {
                        t.values.push(a.into());
                        t.values.push(b.into());
                    }
                }
            } else if let Some(s) = v.as_symbol() {
                if self.syms.mark(s) {
                    t.reached(v);
                    if let Some(d) = self.syms[s].desc {
                        t.values.push(d.into());
                    }
                }
            } else if let Some(b) = v.as_bigint() {
                self.bigs.mark(b);
            } else if let Some(p) = v.as_pair() {
                if self.pairs.mark(p) {
                    t.value(self.pairs[p].0);
                    t.value(self.pairs[p].1);
                }
            } else if let Some(e) = v.as_env()
                && self.envs.mark(e)
            {
                let c = &self.envs[e];
                t.values(&c.vals);
                if let Some(p) = c.parent {
                    t.values.push(Value::env(Some(p)));
                }
                if let Some(o) = c.obj {
                    t.object(o);
                }
                if let Some(i) = &c.info {
                    i.names.iter().for_each(|n| t.value(n.0.into()));
                }
            }
        }
        false
    }
    /// What has changed since it was looked at.
    pub fn look_again(&mut self, t: &mut Tracer) {
        t.done.clear();
        let again = |a: &mut Vec<u32>| std::mem::take(a).into_iter();
        for i in again(&mut self.objs.again) {
            t.values.push(Object::from_index(i).into());
        }
        for i in again(&mut self.strs.again) {
            t.values.push(Str::from_index(i).into());
        }
        for i in again(&mut self.syms.again) {
            t.values.push(Symbol::from_index(i).into());
        }
        for i in again(&mut self.envs.again) {
            t.values.push(Value::env(Some(EnvId::from_index(i))));
        }
        for i in again(&mut self.pairs.again) {
            t.values.push(Value::pair(PairId::from_index(i)));
        }
        for i in again(&mut self.shapes.again) {
            self.reach_shape(ShapeId::from_index(i), t);
        }
        for i in again(&mut self.tables.again) {
            self.reach_table(TableId::from_index(i), t);
        }
    }
    /// They may have changed without anybody saying so.
    pub fn look_at_hosts(&self, t: &mut Tracer) {
        for o in std::mem::take(&mut t.hosts) {
            if self.objs.is_marked(o) {
                self.objs[o].kind.trace(t);
                t.hosts.push(o);
            }
        }
    }
    /// The places without anything in all the arenas.
    pub fn spare(&self) -> (usize, usize) {
        [
            self.objs.spare(),
            self.strs.spare(),
            self.syms.spare(),
            self.bigs.spare(),
            self.shapes.spare(),
            self.tables.spare(),
            self.envs.spare(),
            self.pairs.spare(),
        ]
        .iter()
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))
    }
    /// Everything alive is marked, and `programs` is what is alive outside the arenas. After this nobody can reach
    /// what is dead, although its cells are still there.
    pub fn end_mark(&mut self, programs: crate::census::Programs) {
        let marked =
            |a: &Arena<Object, ObjCell>, o: Option<Object>| o.is_none_or(|o| a.is_marked(o));
        // The empty shape without prototype is what vacant cells point to.
        self.shapes.mark(ShapeId::from_index(1));
        self.tables.mark(TableId::from_index(1));
        let (objs, shapes) = (&self.objs, &self.shapes);
        self.roots
            .retain(|p, s| shapes.is_marked(*s) && marked(objs, *p));
        let mut shapes = std::mem::replace(&mut self.shapes, Arena::new());
        let marks = shapes.marks.clone();
        let marked = |s: ShapeId| marks[s.at() / BLOCK] >> (s.at() % BLOCK) & 1 != 0;
        shapes.marked(|s| match &mut s.transitions {
            Transitions::One(_, _, to) if !marked(*to) => s.transitions = Transitions::None,
            Transitions::Many(m) => m.retain(|_, to| marked(*to)),
            _ => {}
        });
        self.shapes = shapes;
        let strs = &self.strs;
        let dead = |a: &Option<Str>| a.is_some_and(|s| !strs.is_marked(s));
        if self.atoms.iter().any(dead) {
            let marks = std::mem::take(&mut self.strs.marks);
            self.rebuild_atoms(self.atoms.len(), |s| {
                marks[s.index() / BLOCK] >> (s.index() % BLOCK) & 1 != 0
            });
            self.strs.marks = marks;
        }
        self.objs.end_mark();
        self.strs.end_mark();
        self.syms.end_mark();
        self.bigs.end_mark();
        self.shapes.end_mark();
        self.tables.end_mark();
        self.envs.end_mark();
        self.pairs.end_mark();
        self.programs = programs;
        self.bytes = self.objs.counted
            + self.strs.counted
            + self.syms.counted
            + self.bigs.counted
            + self.shapes.counted
            + self.tables.counted
            + self.envs.counted
            + self.pairs.counted
            + programs.total();
        self.epoch += 1;
        self.collections += 1;
    }
    pub fn stop_watching(&mut self) {
        self.objs.marking = false;
        self.strs.marking = false;
        self.syms.marking = false;
        self.bigs.marking = false;
        self.shapes.marking = false;
        self.tables.marking = false;
        self.envs.marking = false;
        self.pairs.marking = false;
    }
    /// The cycle is over, after working for so long: when the next one starts. A script that makes the collector work
    /// a good part of the time gets more room; one that does not, leaves less garbage around.
    pub fn rest(&mut self, took: Duration, limit: usize) {
        let now = Instant::now();
        let since = now.duration_since(self.rested.replace(now).unwrap_or(now));
        if took * 12 > since {
            self.room = (self.room * 2).min(4);
        } else if took * 40 < since {
            self.room = (self.room / 2).max(1);
        }
        let more = (self.bytes / 4 * self.room).max(self.room * (FIRST_THRESHOLD / 2));
        self.threshold = (self.bytes + more.max(FIRST_THRESHOLD)).min(limit);
    }
    /// Frees some of what is dead. `true`: there is nothing left.
    pub fn sweep(&mut self) -> bool {
        const PIECE: usize = 64;
        self.strs.sweep(PIECE)
            && self.objs.sweep(PIECE)
            && self.envs.sweep(PIECE)
            && self.pairs.sweep(PIECE)
            && self.shapes.sweep(PIECE)
            && self.tables.sweep(PIECE)
            && self.syms.sweep(PIECE)
            && self.bigs.sweep(PIECE)
    }
    pub fn shape_alive(&self, s: ShapeId) -> bool {
        // Said after a collection, when some of them are not even there.
        self.shapes.is_marked(s)
    }
}
