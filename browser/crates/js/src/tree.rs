//! The nodes of a program, and the small form in which the functions that nobody has called wait.
//!
//! A node takes 36 bytes, and most of the functions of a page are never called. Once the program has run for the first
//! time, what is left of it is written in some four bytes for each node, function by function; the first call reads
//! its function back.
use crate::ast::*;
use crate::heap::{FxMap, FxSet};
use crate::value::Str;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    pub pos: Vec<u32>,
    /// The scope that a node opens.
    pub scope_of: FxMap<N, u32>,
    /// Sloppy functions in blocks that are also a `var` of the function around.
    pub hoisted: FxMap<N, ()>,
    /// Parameters and body of each function.
    pub lists: Vec<(Vec<N>, Vec<N>)>,
}
impl Tree {
    pub fn size(&self) -> usize {
        self.nodes.capacity() * (size_of::<Node>() + 4)
            + self.lists.len() * 64
            + (self.scope_of.capacity() + self.hoisted.capacity()) * 9
    }
}

/// The functions that have not been compiled yet.
#[derive(Default)]
struct Packed {
    bytes: Vec<u8>,
    /// Where each function starts; the next one is its end.
    starts: Vec<u32>,
}
/// Where the nodes of a program are.
pub struct Store {
    fresh: RefCell<Option<Rc<Tree>>>,
    packed: RefCell<Packed>,
    compiled: Vec<Cell<bool>>,
    /// Every string that the nodes name, for the collector.
    pub strings: RefCell<Vec<Str>>,
}
/// Deeper trees are kept as they are: reading them would need too much stack.
const DEEPEST: u32 = 600;

impl Store {
    pub fn new(tree: Tree, strings: Vec<Str>) -> Store {
        let compiled = vec![Cell::new(false); tree.lists.len()];
        Store {
            fresh: RefCell::new(Some(Rc::new(tree))),
            packed: RefCell::default(),
            compiled,
            strings: RefCell::new(strings),
        }
    }
    pub fn size(&self) -> usize {
        let p = self.packed.borrow();
        p.bytes.len()
            + (p.starts.len() + self.strings.borrow().len()) * 4
            + self.compiled.len()
            + self.fresh.borrow().as_ref().map_or(0, |t| t.size())
    }
    /// The nodes of the function `i`, and which are its parameters and its body.
    pub fn function(&self, i: u32) -> Option<(Rc<Tree>, Vec<N>, Vec<N>)> {
        if let Some(t) = &*self.fresh.borrow() {
            let (params, body) = t.lists.get(i as usize)?.clone();
            return Some((t.clone(), params, body));
        }
        let p = self.packed.borrow();
        let (from, to) = (p.starts.get(i as usize)?, p.starts.get(i as usize + 1)?);
        let mut r = Reader {
            b: p.bytes.get(*from as usize..*to as usize)?,
            at: 0,
            pos: 0,
            tree: Tree::default(),
        };
        if r.b.is_empty() {
            return None;
        }
        let (params, body) = (r.nodes(), r.nodes());
        Some((Rc::new(r.tree), params, body))
    }
    pub fn compiled(&self, i: u32) {
        if let Some(c) = self.compiled.get(i as usize) {
            c.set(true);
        }
    }
    /// Writes what has not been compiled in little space. `names`: the strings that the rest of the program needs.
    pub fn pack(&self, names: impl Iterator<Item = Str>) {
        let Some(tree) = self.fresh.borrow().clone() else {
            return;
        };
        let mut w = Writer {
            tree: &tree,
            out: vec![],
            pos: 0,
            depth: 0,
            strings: names.collect(),
        };
        let mut starts = Vec::with_capacity(tree.lists.len() + 1);
        for (l, done) in tree.lists.iter().zip(&self.compiled) {
            starts.push(w.out.len() as u32);
            if !done.get() {
                w.pos = 0;
                w.nodes(&l.0);
                w.nodes(&l.1);
                if w.depth > DEEPEST {
                    return;
                }
            }
        }
        starts.push(w.out.len() as u32);
        w.out.shrink_to_fit();
        *self.strings.borrow_mut() = w.strings.into_iter().collect();
        *self.packed.borrow_mut() = Packed {
            bytes: w.out,
            starts,
        };
        *self.fresh.borrow_mut() = None;
    }
}

struct Writer<'a> {
    tree: &'a Tree,
    out: Vec<u8>,
    pos: u32,
    /// Over `DEEPEST`, once it has been reached, for good.
    depth: u32,
    strings: FxSet<Str>,
}
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
    pos: u32,
    tree: Tree,
}
impl Writer<'_> {
    fn u(&mut self, x: &u32) {
        let mut v = *x;
        while v > 127 {
            self.out.push(v as u8 | 128);
            v >>= 7;
        }
        self.out.push(v as u8);
    }
    fn b(&mut self, x: &bool) {
        self.out.push(*x as u8);
    }
    fn s(&mut self, x: &Str) {
        self.strings.insert(*x);
        self.u(&(x.index() as u32));
    }
    fn os(&mut self, x: &Option<Str>) {
        self.b(&x.is_some());
        if let Some(x) = x {
            self.s(x);
        }
    }
    fn on(&mut self, x: &Option<N>) {
        match x {
            Some(x) => self.n(x),
            None => self.out.push(NOTHING),
        }
    }
    fn nodes(&mut self, v: &[N]) {
        self.u(&(v.len() as u32));
        v.iter().for_each(|n| self.n(n));
    }
    fn ns(&mut self, v: &[N]) {
        self.nodes(v);
    }
    fn f(&mut self, x: &f64) {
        if *x as u8 as f64 == *x && !(*x == 0.0 && x.is_sign_negative()) {
            self.out.extend([1, *x as u8]);
        } else {
            self.out.push(0);
            self.out.extend(x.to_le_bytes());
        }
    }
    fn binary(&mut self, x: &BinOp) {
        self.out.push(*x as u8);
    }
    fn logical(&mut self, x: &LogOp) {
        self.out.push(*x as u8);
    }
    fn unary(&mut self, x: &UnOp) {
        self.out.push(*x as u8);
    }
    fn assign(&mut self, x: &AssignOp) {
        self.out.push(match x {
            AssignOp::Plain => 255,
            AssignOp::Bin(b) => *b as u8,
            AssignOp::Log(l) => 128 + *l as u8,
        });
    }
    fn decl(&mut self, x: &DeclKind) {
        self.out.push(*x as u8);
    }
    fn prop(&mut self, x: &PropKind) {
        self.out.push(*x as u8);
    }
    fn vars(&mut self, v: &[(N, Option<N>)]) {
        self.u(&(v.len() as u32));
        for (a, b) in v {
            self.n(a);
            self.on(b);
        }
    }
    fn cases(&mut self, v: &[(Option<N>, Vec<N>)]) {
        self.u(&(v.len() as u32));
        for (a, b) in v {
            self.on(a);
            self.nodes(b);
        }
    }
    fn template(&mut self, t: &(Vec<(Option<Str>, Str)>, Vec<N>)) {
        self.u(&(t.0.len() as u32));
        for (a, b) in &t.0 {
            self.os(a);
            self.s(b);
        }
        self.nodes(&t.1);
    }
    fn class(&mut self, c: &Class) {
        self.os(&c.name);
        self.on(&c.parent);
        self.on(&c.constructor);
        self.b(&c.split);
        self.u(&c.start);
        self.u(&c.end);
        self.u(&(c.members.len() as u32));
        for m in &c.members {
            self.out
                .push(m.kind as u8 | (m.is_static as u8) << 4 | (m.computed as u8) << 5);
            self.n(&m.key);
            self.on(&m.value);
        }
    }
    fn n(&mut self, n: &N) {
        self.depth += 1;
        if self.depth > DEEPEST {
            return;
        }
        let t = self.tree;
        let (scope, hoisted) = (t.scope_of.get(n), t.hoisted.contains_key(n));
        if let Some(s) = scope {
            self.out.push(SCOPE);
            self.u(s);
        }
        if hoisted {
            self.out.push(HOISTED);
        }
        let pos = t.pos[*n as usize];
        let d = pos.wrapping_sub(self.pos) as i32;
        self.pos = pos;
        self.node(&t.nodes[*n as usize], ((d << 1) ^ (d >> 31)) as u32);
        if self.depth <= DEEPEST {
            self.depth -= 1;
        }
    }
}
impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        self.at += 1;
        self.b[self.at - 1]
    }
    fn u(&mut self) -> u32 {
        let (mut v, mut shift) = (0, 0);
        loop {
            let b = self.byte();
            v |= (b as u32 & 127) << shift;
            if b < 128 {
                return v;
            }
            shift += 7;
        }
    }
    fn b(&mut self) -> bool {
        self.byte() != 0
    }
    fn s(&mut self) -> Str {
        Str::from_index(self.u())
    }
    fn os(&mut self) -> Option<Str> {
        self.b().then(|| self.s())
    }
    fn on(&mut self) -> Option<N> {
        if self.b[self.at] == NOTHING {
            self.at += 1;
            return None;
        }
        Some(self.n())
    }
    fn nodes(&mut self) -> Vec<N> {
        (0..self.u()).map(|_| self.n()).collect()
    }
    fn ns(&mut self) -> Vec<N> {
        self.nodes()
    }
    fn f(&mut self) -> f64 {
        if self.b() {
            return self.byte() as f64;
        }
        f64::from_le_bytes(std::array::from_fn(|_| self.byte()))
    }
    fn binary(&mut self) -> BinOp {
        BINARY[self.byte() as usize]
    }
    fn logical(&mut self) -> LogOp {
        [LogOp::And, LogOp::Or, LogOp::Nullish][self.byte() as usize]
    }
    fn unary(&mut self) -> UnOp {
        use UnOp::*;
        [Neg, Plus, Not, BitNot, Typeof, Void, Delete][self.byte() as usize]
    }
    fn assign(&mut self) -> AssignOp {
        match self.b[self.at] {
            255 => {
                self.at += 1;
                AssignOp::Plain
            }
            128.. => {
                self.at += 1;
                AssignOp::Log(
                    [LogOp::And, LogOp::Or, LogOp::Nullish][self.b[self.at - 1] as usize - 128],
                )
            }
            _ => AssignOp::Bin(self.binary()),
        }
    }
    fn decl(&mut self) -> DeclKind {
        use DeclKind::*;
        [Var, Let, Const, Using, AwaitUsing][self.byte() as usize]
    }
    fn prop(&mut self) -> PropKind {
        use PropKind::*;
        [Init, Shorthand, Method, Get, Set][self.byte() as usize]
    }
    fn vars(&mut self) -> Vec<(N, Option<N>)> {
        (0..self.u()).map(|_| (self.n(), self.on())).collect()
    }
    fn cases(&mut self) -> Vec<(Option<N>, Vec<N>)> {
        (0..self.u()).map(|_| (self.on(), self.nodes())).collect()
    }
    fn template(&mut self) -> Box<(Vec<(Option<Str>, Str)>, Vec<N>)> {
        let texts = (0..self.u()).map(|_| (self.os(), self.s())).collect();
        Box::new((texts, self.nodes()))
    }
    fn class(&mut self) -> Box<Class> {
        Box::new(Class {
            name: self.os(),
            parent: self.on(),
            constructor: self.on(),
            split: self.b(),
            start: self.u(),
            end: self.u(),
            members: (0..self.u())
                .map(|_| {
                    use MemberKind::*;
                    let b = self.byte();
                    Member {
                        kind: [Method, Get, Set, Field, Accessor, StaticBlock][b as usize & 15],
                        is_static: b & 16 != 0,
                        computed: b & 32 != 0,
                        key: self.n(),
                        value: self.on(),
                    }
                })
                .collect(),
        })
    }
    fn n(&mut self) -> N {
        let mut tag = self.byte();
        let mut scope = None;
        if tag == SCOPE {
            scope = Some(self.u());
            tag = self.byte();
        }
        let hoisted = tag == HOISTED;
        if hoisted {
            tag = self.byte();
        }
        let d = self.u();
        let d = (d >> 1) ^ (d & 1).wrapping_neg();
        self.pos = self.pos.wrapping_add(d);
        let pos = self.pos;
        let node = self.node(tag);
        self.tree.nodes.push(node);
        self.tree.pos.push(pos);
        let n = self.tree.nodes.len() as u32 - 1;
        if let Some(s) = scope {
            self.tree.scope_of.insert(n, s);
        }
        if hoisted {
            self.tree.hoisted.insert(n, ());
        }
        n
    }
}
const NOTHING: u8 = 255;
const SCOPE: u8 = 254;
const HOISTED: u8 = 253;
const BINARY: [BinOp; 22] = {
    use BinOp::*;
    [
        Add, Sub, Mul, Div, Mod, Exp, BitAnd, BitOr, BitXor, Shl, Shr, Ushr, Eq, Ne, StrictEq,
        StrictNe, Lt, Le, Gt, Ge, In, InstanceOf,
    ]
};

/// How each node is written and read: its number, and what is in it.
macro_rules! nodes {
    ($($t:literal $name:ident $(($($a:ident $f:ident),*))? $({$($b:ident $g:ident),*})?;)*) => {
        impl Writer<'_> {
            fn node(&mut self, n: &Node, pos: u32) {
                match n {
                    $(Node::$name $(($($a),*))? $({$($b),*})? => {
                        self.out.push($t);
                        self.u(&pos);
                        $($(self.$f($a);)*)?
                        $($(self.$g($b);)*)?
                    })*
                }
            }
        }
        impl Reader<'_> {
            fn node(&mut self, tag: u8) -> Node {
                match tag {
                    $($t => {
                        $($(let $a = self.$f();)*)?
                        $($(let $b = self.$g();)*)?
                        Node::$name $(($($a),*))? $({$($b),*})?
                    })*
                    _ => unreachable!("written by `Writer`"),
                }
            }
        }
    };
}
nodes! {
    0 Num(a f);
    1 Str(a s);
    2 BigInt(a s);
    3 Regex(a s, b s);
    4 Template(a template);
    5 Tagged(a n, b n);
    6 Ident(a s);
    7 PrivateName(a s);
    8 This;
    9 Super;
    10 Null;
    11 Bool(a b);
    12 Array(a ns);
    13 Elision;
    14 Spread(a n);
    15 Object(a ns);
    16 Prop { kind prop, computed b, key n, value n };
    17 CoverInit(a n, b n);
    18 Function(a u);
    19 Class(a class);
    20 Unary(a unary, b n);
    21 Update { inc b, prefix b, arg n };
    22 Binary(a binary, b n, c n);
    23 Logical(a logical, b n, c n);
    24 Assign(a assign, b n, c n);
    25 Cond(a n, b n, c n);
    26 Call { callee n, args ns, optional b };
    27 New(a n, b ns);
    28 Member { obj n, prop s, optional b };
    29 Index { obj n, index n, optional b };
    30 Private { obj n, name s, optional b };
    31 PrivateIn(a s, b n);
    32 Chain(a n);
    33 Seq(a ns);
    34 Yield(a on, b b);
    35 Await(a n);
    36 ImportCall { spec n, options on, phase os };
    37 ImportMeta;
    38 NewTarget;
    39 Paren(a n);
    40 ArrayPat(a ns);
    41 ObjectPat(a ns);
    42 Default(a n, b n);
    43 Rest(a n);
    44 Var(a decl, b vars);
    45 Expr(a n);
    46 Block(a ns);
    47 If(a n, b n, c on);
    48 For { init on, test on, update on, body n };
    49 ForIn { left n, right n, body n };
    50 ForOf { left n, right n, body n, is_await b };
    51 While(a n, b n);
    52 DoWhile(a n, b n);
    53 Return(a on);
    54 Break(a os);
    55 Continue(a os);
    56 Throw(a n);
    57 Try { block n, param on, handler on, finalizer on };
    58 Switch(a n, b cases);
    59 Labeled(a s, b n);
    60 Empty;
    61 With(a n, b n);
    62 FuncDecl(a u);
    63 ClassDecl(a class);
    64 ExportDefault(a n);
    65 Export(a n);
}
