//! The intermediate code: instructions of 8 bytes over registers.
//!
//! Register 0 is `this` and the parameters come next, where the caller has put them. A call uses consecutive
//! registers: the function, `this` and the arguments, that become the first registers of the callee.
use crate::ast::*;
use crate::cx::Intr;
use crate::heap::{FxMap, Heap, ScopeInfo, Tracer};
use crate::value::*;
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

pub type R = u16;

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Move {
        to: R,
        from: R,
    },
    Const {
        to: R,
        k: u32,
    },
    Int {
        to: R,
        i: i32,
    },
    Undef {
        to: R,
    },
    Hole {
        to: R,
    },

    Add {
        to: R,
        a: R,
        b: R,
    },
    Sub {
        to: R,
        a: R,
        b: R,
    },
    Mul {
        to: R,
        a: R,
        b: R,
    },
    Div {
        to: R,
        a: R,
        b: R,
    },
    Mod {
        to: R,
        a: R,
        b: R,
    },
    Exp {
        to: R,
        a: R,
        b: R,
    },
    BitAnd {
        to: R,
        a: R,
        b: R,
    },
    BitOr {
        to: R,
        a: R,
        b: R,
    },
    BitXor {
        to: R,
        a: R,
        b: R,
    },
    Shl {
        to: R,
        a: R,
        b: R,
    },
    Shr {
        to: R,
        a: R,
        b: R,
    },
    Ushr {
        to: R,
        a: R,
        b: R,
    },
    AddInt {
        to: R,
        a: R,
        i: i16,
    },
    SubInt {
        to: R,
        a: R,
        i: i16,
    },
    AndInt {
        to: R,
        a: R,
        i: i16,
    },
    Eq {
        to: R,
        a: R,
        b: R,
    },
    Ne {
        to: R,
        a: R,
        b: R,
    },
    StrictEq {
        to: R,
        a: R,
        b: R,
    },
    StrictNe {
        to: R,
        a: R,
        b: R,
    },
    Lt {
        to: R,
        a: R,
        b: R,
    },
    Le {
        to: R,
        a: R,
        b: R,
    },
    Gt {
        to: R,
        a: R,
        b: R,
    },
    Ge {
        to: R,
        a: R,
        b: R,
    },
    In {
        to: R,
        a: R,
        b: R,
    },
    InstanceOf {
        to: R,
        a: R,
        b: R,
    },
    Neg {
        to: R,
        a: R,
    },
    ToNumeric {
        to: R,
        a: R,
    },
    ToNumber {
        to: R,
        a: R,
    },
    /// For templates.
    ToStr {
        to: R,
        a: R,
    },
    /// Evaluates a computed key once.
    ToKey {
        to: R,
        a: R,
    },
    /// The same for what is read and then written: `null[key]` fails before converting the key.
    ToKeyOf {
        key: R,
        obj: R,
    },
    BitNot {
        to: R,
        a: R,
    },
    Not {
        to: R,
        a: R,
    },
    Typeof {
        to: R,
        a: R,
    },
    Inc {
        to: R,
        a: R,
    },
    Dec {
        to: R,
        a: R,
    },

    // Targets are relative to the next instruction.
    Jump {
        to: i32,
    },
    JumpTrue {
        a: R,
        to: i32,
    },
    JumpFalse {
        a: R,
        to: i32,
    },
    JumpNullish {
        a: R,
        to: i32,
    },
    JumpNotNullish {
        a: R,
        to: i32,
    },
    JumpUndef {
        a: R,
        to: i32,
    },
    JumpNotUndef {
        a: R,
        to: i32,
    },
    JumpLt {
        a: R,
        b: R,
        to: i16,
    },
    JumpLe {
        a: R,
        b: R,
        to: i16,
    },
    JumpGt {
        a: R,
        b: R,
        to: i16,
    },
    JumpGe {
        a: R,
        b: R,
        to: i16,
    },
    JumpNotLt {
        a: R,
        b: R,
        to: i16,
    },
    JumpNotLe {
        a: R,
        b: R,
        to: i16,
    },
    JumpNotGt {
        a: R,
        b: R,
        to: i16,
    },
    JumpNotGe {
        a: R,
        b: R,
        to: i16,
    },
    JumpSame {
        a: R,
        b: R,
        to: i16,
    },
    JumpNotSame {
        a: R,
        b: R,
        to: i16,
    },
    /// If `a === consts[k]`, which is a literal.
    JumpIs {
        a: R,
        k: u16,
        to: i16,
    },
    JumpIsNot {
        a: R,
        k: u16,
        to: i16,
    },
    /// If `a == null`.
    JumpNull {
        a: R,
        to: i32,
    },
    JumpNotNull {
        a: R,
        to: i32,
    },
    /// Looks for `a` in a table of literals. Goes on if it is not there.
    Switch {
        a: R,
        table: u32,
    },
    /// If `a` is the integer `i`.
    JumpIf {
        a: R,
        i: i16,
        to: i16,
    },

    // Properties. `ic` names a cache, which also has the key.
    Get {
        to: R,
        obj: R,
        ic: u16,
    },
    GetLen {
        to: R,
        obj: R,
        ic: u16,
    },
    Set {
        obj: R,
        v: R,
        ic: u16,
    },
    /// A property of an object literal.
    Init {
        obj: R,
        v: R,
        ic: u16,
    },
    GetElem {
        to: R,
        obj: R,
        key: R,
    },
    SetElem {
        obj: R,
        key: R,
        v: R,
    },
    InitElem {
        obj: R,
        key: R,
        v: R,
    },
    /// As `InitElem`, not enumerable.
    InitMethod {
        obj: R,
        key: R,
        v: R,
    },
    /// `flags`: 1 for a setter, 2 enumerable.
    InitAccessor {
        obj: R,
        key: R,
        f: R,
        flags: u8,
    },
    InitProto {
        obj: R,
        v: R,
    },
    /// Gives a function the name of a key. `prefix`: 1 get, 2 set.
    SetName {
        f: R,
        key: R,
        prefix: u8,
    },
    SetHome {
        f: R,
        home: R,
    },
    Delete {
        to: R,
        obj: R,
        key: R,
    },
    /// With the receiver in `obj + 1`.
    GetSuper {
        to: R,
        obj: R,
        key: R,
    },
    SetSuper {
        obj: R,
        key: R,
        v: R,
    },
    /// The prototype of the home object.
    SuperBase {
        to: R,
        home: R,
    },
    GetPrivate {
        to: R,
        obj: R,
        name: R,
    },
    SetPrivate {
        obj: R,
        name: R,
        v: R,
    },
    /// `kind`: 0 field, 1 method, 2 getter, 3 setter.
    InitPrivate {
        obj: R,
        name: R,
        v: R,
        kind: u8,
    },
    HasPrivate {
        to: R,
        obj: R,
        name: R,
    },
    NewPrivate {
        to: R,
        k: u32,
    },

    GetGlobal {
        to: R,
        ic: u16,
    },
    /// `undefined` if it does not exist.
    TypeofGlobal {
        to: R,
        ic: u16,
    },
    SetGlobal {
        v: R,
        ic: u16,
    },
    /// `this` at the top of a script, seen from an arrow.
    GlobalThis {
        to: R,
    },
    InitLex {
        v: R,
        k: u32,
    },
    DeleteName {
        to: R,
        k: u32,
    },
    GetEnv {
        to: R,
        up: u16,
        at: u16,
    },
    /// The same, and if it has a value jumps over the next instruction, which is a `CheckInit`.
    GetEnvInit {
        to: R,
        up: u16,
        at: u16,
    },
    SetEnv {
        v: R,
        up: u16,
        at: u16,
    },
    /// The first value of a binding: no check.
    InitEnv {
        v: R,
        up: u16,
        at: u16,
    },
    /// Throws if `a` is not initialised yet.
    CheckInit {
        a: R,
        k: u32,
    },
    ConstAssign,
    GetImport {
        to: R,
        i: u32,
    },
    PushEnv {
        info: u32,
    },
    PopEnv,
    /// A new copy of the innermost environment, for the next turn of a loop.
    CopyEnv,
    PushWith {
        obj: R,
    },
    SaveEnv {
        to: R,
    },
    LoadEnv {
        from: R,
    },
    /// Names under `with` or `eval`: looks for who has them.
    Resolve {
        to: R,
        k: u32,
    },
    GetName {
        to: R,
        base: R,
        k: K16,
    },
    TypeofName {
        to: R,
        k: u32,
    },
    PutName {
        base: R,
        v: R,
        k: K16,
    },
    /// The function to `to` and its `this` to `to + 1`.
    CallName {
        to: R,
        k: u32,
    },

    NewObject {
        to: R,
        /// How many properties are going to be added.
        room: u16,
    },
    NewArray {
        to: R,
        cap: u32,
    },
    Push {
        arr: R,
        v: R,
    },
    PushHole {
        arr: R,
    },
    PushAll {
        arr: R,
        v: R,
    },
    /// Copies own enumerable properties, except the keys in the array `not` (if it is not register 0).
    CopyProps {
        to: R,
        from: R,
        not: R,
    },
    Regex {
        to: R,
        k: u32,
    },
    Template {
        to: R,
        k: u32,
    },
    Closure {
        to: R,
        f: u32,
    },
    /// Constructor in `to`, prototype in `to + 1`; the parent comes in `to` (or a hole) .
    Class {
        to: R,
        f: u32,
    },
    SetFields {
        class: R,
        f: R,
    },
    /// Runs the fields of the class `f` over `obj`.
    InitFields {
        obj: R,
        f: R,
    },

    Call {
        /// `this` is undefined, and nobody has written it.
        plain: bool,
        f: R,
        n: u16,
        to: R,
    },
    /// The arguments in an array at `f + 2`.
    /// `eval(...list)`.
    EvalArray {
        f: R,
        to: R,
    },
    CallArray {
        f: R,
        to: R,
    },
    /// `new.target` is the function itself.
    New {
        f: R,
        n: u16,
        to: R,
    },
    NewSpread {
        f: R,
        to: R,
    },
    /// `super(...)`: `f + 1` has `new.target`, `f + 2` the array of arguments.
    SuperCall {
        f: R,
        to: R,
    },
    /// A call to `eval` by its name.
    Eval {
        f: R,
        n: u16,
        to: R,
    },
    /// The parent constructor of the function in `a`.
    SuperCtor {
        to: R,
        a: R,
    },
    ThisSloppy,
    Callee {
        to: R,
    },
    NewTarget {
        to: R,
    },
    Home {
        to: R,
    },
    /// `mapped`: the parameters live in the environment and follow it.
    Arguments {
        to: R,
        mapped: bool,
    },
    Rest {
        to: R,
        from: u16,
    },
    Return {
        a: R,
    },
    Throw {
        a: R,
    },
    ThrowError {
        type_: u8,
    },
    /// Throws when a value cannot be destructured.
    CheckDestruct {
        a: R,
    },
    /// The result of `return` in a derived constructor.
    CtorReturn {
        a: R,
        this: R,
    },
    /// Binds `this` after `super()`: an error if it already was.
    BindThis {
        this: R,
    },

    /// Iterator in `to` and its `next` in `to + 1`.
    GetIter {
        to: R,
        a: R,
        is_async: bool,
    },
    /// The next value to `to`; jumps when it is over. `it` becomes undefined when finished or failed.
    Next {
        to: R,
        it: R,
        jump: i16,
    },
    /// Calls `next` with a value: the bare result, checked to be an object.
    NextRaw {
        to: R,
        it: R,
        v: R,
    },
    CheckIterResult {
        a: R,
    },
    /// Calls `return`. `quiet`: swallows its errors, as when closing because of an exception.
    CloseIter {
        it: R,
        quiet: bool,
    },
    /// For `for await` and `yield*`: gets `return` or `throw`; undefined if there is none.
    IterMethod {
        to: R,
        it: R,
        k: K16,
    },
    ForIn {
        to: R,
        a: R,
    },
    ForInNext {
        to: R,
        it: R,
        jump: i16,
    },

    /// `mode` tells how it was resumed: 0 next, 1 throw (only with `YieldStar`), 2 return.
    Yield {
        to: R,
        a: R,
        mode: R,
    },
    /// Gives `a`, the result of an inner iterator, as it is.
    YieldStar {
        to: R,
        a: R,
        mode: R,
    },
    Await {
        to: R,
        a: R,
    },
    /// Where a generator stops the first time.
    Start,
    ImportCall {
        to: R,
        a: R,
        opts: R,
    },
    ImportMeta {
        to: R,
    },
    /// `using`: adds `v` to the list in `list`. `is_async` for `await using`.
    Using {
        list: R,
        v: R,
        is_async: bool,
    },
    /// Runs one disposal; jumps when none is left. Keeps the pending error in `err`.
    DisposeNext {
        list: R,
        to: R,
        jump: i16,
    },
    /// Joins an error of a disposal with what was on its way.
    DisposeError {
        kind: R,
        v: R,
        err: R,
    },
}

/// A constant index in two bytes, for instructions with two registers.
#[derive(Clone, Copy, Debug)]
pub struct K16(pub u16);

const _: () = assert!(std::mem::size_of::<Op>() == 8);

/// What an access to a property found the last time.
#[derive(Clone, Copy, Debug)]
pub struct Ic {
    /// An interned string that is not a number.
    pub key: Str,
    pub shape: Option<ShapeId>,
    /// For something found in a prototype: who has it. For an addition: nothing.
    pub holder: Option<Object>,
    /// The shape after adding the property.
    pub next: Option<ShapeId>,
    pub slot: u32,
    pub epoch: u32,
}

pub struct Handler {
    pub start: u32,
    pub end: u32,
    pub target: u32,
    pub to: R,
}

/// Which position of the source each instruction comes from: pairs of an instruction and the position from it on,
/// each as the difference with the one before. It is only read to tell where something has failed.
pub struct Lines(Box<[u8]>);
impl Lines {
    pub fn new(all: &[(u32, u32)]) -> Lines {
        let mut out = vec![];
        let mut last = (0, 0);
        for &(pc, at) in all {
            for (from, to) in [(last.0, pc), (last.1, at)] {
                let d = i64::from(to) - i64::from(from);
                let mut d = (d << 1 ^ d >> 63) as u64;
                while d > 127 {
                    out.push(d as u8 | 128);
                    d >>= 7;
                }
                out.push(d as u8);
            }
            last = (pc, at);
        }
        Lines(out.into())
    }
    pub fn at(&self, pc: u32) -> u32 {
        let mut bytes = self.0.iter();
        let mut next = || {
            let (mut d, mut shift) = (0u64, 0);
            loop {
                let b = *bytes.next()?;
                d |= u64::from(b & 127) << shift;
                shift += 7;
                if b < 128 {
                    return Some((d >> 1) as i64 ^ -((d & 1) as i64));
                }
            }
        };
        let (mut from, mut at) = (0, 0);
        while let (Some(a), Some(b)) = (next(), next()) {
            from += a;
            if from > i64::from(pc) {
                break;
            }
            at += b;
        }
        at as u32
    }
}

pub struct Code {
    /// Not the `FuncProto`, which owns this: the two would never be freed.
    pub func: Rc<FuncInfo>,
    pub mark: Cell<u32>,
    pub ops: Box<[Op]>,
    pub consts: Box<[Value]>,
    pub funcs: Box<[Rc<FuncProto>]>,
    pub infos: Box<[Rc<ScopeInfo>]>,
    pub ics: Box<[Cell<Ic>]>,
    pub handlers: Box<[Handler]>,
    /// Where each case of a `switch` is.
    pub tables: Box<[FxMap<Value, u32>]>,
    /// Source position of the instructions from the given one on.
    pub lines: Lines,
    pub regs: u16,
    /// Registers that hold variables: they start undefined.
    pub vars: u16,
    /// How many of them are parameters: the arguments beyond them are not left in the other variables.
    pub params: u16,
    /// For `arguments` in sloppy code: where in the environment each parameter is.
    pub mapped: Box<[Option<u32>]>,
    /// It reads the arguments beyond its parameters.
    pub keeps_args: bool,
    pub templates: Box<[(Vec<Option<Str>>, Vec<Str>, Cell<Option<Object>>)]>,
    pub module: Option<u32>,
    pub strict: bool,
    pub derived: bool,
    /// A constructor of a class: it cannot be called without `new`.
    pub is_class: bool,
    /// How many properties the last object that it built had, to make room for the next.
    pub made: Cell<u16>,
    /// The last prototype that `new` found here, the first shape of the objects with it, and at which collection.
    pub born: Cell<Option<(Object, ShapeId, u32)>>,
    /// Nothing special to do on entering it, unless it is with `new`.
    pub easy: bool,
}

/// A function of the source. Its code is made the first time it is called.
pub struct FuncProto {
    pub info: Rc<FuncInfo>,
    /// An async function that is not a generator: calling it makes a promise.
    pub is_async: bool,
    pub code: OnceCell<Rc<Code>>,
}
impl std::ops::Deref for FuncProto {
    type Target = FuncInfo;
    fn deref(&self) -> &FuncInfo {
        &self.info
    }
}
/// What is known of a function before compiling it.
pub struct FuncInfo {
    pub ast: Rc<Ast>,
    pub index: u32,
    pub name: Option<Str>,
    pub module: Option<u32>,
    pub mark: Cell<u32>,
}
impl FuncInfo {
    pub fn func(&self) -> &Func {
        &self.ast.funcs[self.index as usize]
    }
    /// Generators have a `prototype` of their own kind.
    pub(crate) fn generator_proto(&self) -> Option<Intr> {
        let f = self.func();
        f.generator.then_some(if f.is_async {
            Intr::AsyncGeneratorProto
        } else {
            Intr::GeneratorProto
        })
    }
    pub fn trace(&self, epoch: u32, t: &mut Tracer) {
        if self.mark.replace(epoch) != epoch {
            self.ast.trace(epoch, t);
            if let Some(n) = self.name {
                t.value(n.into());
            }
        }
    }
}
impl Code {
    pub fn size(&self) -> usize {
        size_of::<Code>()
            + size_of_val(&*self.ops)
            + size_of_val(&*self.ics)
            + size_of_val(&*self.consts)
            + size_of_val(&*self.funcs)
            + size_of_val(&*self.infos)
            + size_of_val(&*self.handlers)
            + self.lines.0.len()
    }
    /// Marks what the code needs. False if it had been done in this collection.
    pub fn trace(&self, epoch: u32, t: &mut Tracer) -> bool {
        if self.mark.replace(epoch) == epoch {
            return false;
        }
        self.func.trace(epoch, t);
        t.programs.code += self.size();
        t.programs.compiled += 1;
        t.values(&self.consts);
        self.funcs.iter().for_each(|f| t.func(f));
        for i in &self.ics {
            t.value(i.get().key.into());
        }
        self.templates
            .iter()
            .for_each(|x| t.value(x.2.get().into()));
        true
    }
    /// After a collection: the numbers of dead shapes will be used again.
    pub fn forget_dead(&self, heap: &Heap) {
        for i in &self.ics {
            let mut ic = i.get();
            let dead = |s: Option<ShapeId>| s.is_some_and(|s| !heap.shape_alive(s));
            if dead(ic.shape) || dead(ic.next) || ic.holder.is_some() {
                ic.shape = None;
                ic.next = None;
                ic.holder = None;
                i.set(ic);
            }
        }
    }
    /// File, line and column of an instruction.
    pub fn position(&self, pc: u32) -> (String, u32, u32) {
        let at = self.lines.at(pc);
        let source = &self.func.ast.source;
        let (l, c) = source.position(at);
        (source.name.clone(), l, c)
    }
}

#[cfg(test)]
mod tests {
    use super::Lines;

    #[test]
    fn lines_say_the_same_as_the_pairs() {
        let mut seed = 7u32;
        let mut any = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        for _ in 0..300 {
            let mut pc = 0;
            let mut all = vec![];
            for _ in 0..any(40) {
                pc += any(300);
                let far = [9, 2000, 1 << 24][any(3) as usize];
                all.push((pc, any(far)));
            }
            let lines = Lines::new(&all);
            for pc in 0..pc + 3 {
                let i = all.partition_point(|l| l.0 <= pc);
                assert_eq!(lines.at(pc), i.checked_sub(1).map_or(0, |i| all[i].1));
            }
        }
    }
}
