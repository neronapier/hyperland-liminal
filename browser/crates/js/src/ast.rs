//! The syntax tree. Nodes live in one vector and name each other by index: freeing a tree never recurses.
use crate::analyze::{Scope, Var};
use crate::heap::Tracer;
use crate::tree::{Store, Tree};
use crate::value::{Str, Value};
use std::cell::Cell;
use std::rc::Rc;

pub type N = u32;

pub struct Source {
    pub name: String,
    /// UTF-8, with lone surrogates kept in three bytes.
    pub text: Vec<u8>,
    /// Where the text starts inside its file, for a script inside a page.
    pub first_line: u32,
    /// For what `eval` compiles: the file of whoever asked, which is where its imports start from.
    pub base: Option<String>,
}
impl Source {
    /// Line and column, from 1. The column counts UTF-16 units.
    pub fn position(&self, at: u32) -> (u32, u32) {
        let before = &self.text[..(at as usize).min(self.text.len())];
        let line = before.iter().filter(|&&c| c == b'\n').count() as u32;
        let start = before
            .iter()
            .rposition(|&c| c == b'\n')
            .map_or(0, |i| i + 1);
        let col: u32 = before[start..]
            .iter()
            .map(|&c| {
                if c >= 0xF0 {
                    2
                } else {
                    (c & 0xC0 != 0x80) as u32
                }
            })
            .sum();
        (self.first_line + line, col + 1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Exp,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Ushr,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    InstanceOf,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogOp {
    And,
    Or,
    Nullish,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnOp {
    Neg,
    Plus,
    Not,
    BitNot,
    Typeof,
    Void,
    Delete,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AssignOp {
    Plain,
    Bin(BinOp),
    Log(LogOp),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeclKind {
    Var,
    Let,
    Const,
    Using,
    AwaitUsing,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PropKind {
    Init,
    Shorthand,
    Method,
    Get,
    Set,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemberKind {
    Method,
    Get,
    Set,
    Field,
    Accessor,
    StaticBlock,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub kind: MemberKind,
    pub is_static: bool,
    pub computed: bool,
    /// `Str`, `Num`, `PrivateName`, `BigInt` or any expression when computed.
    pub key: N,
    /// The function; for a field, a function that computes its value.
    pub value: Option<N>,
}
#[derive(Clone, Debug)]
pub struct Class {
    pub name: Option<Str>,
    pub parent: Option<N>,
    pub constructor: Option<N>,
    pub members: Vec<Member>,
    /// What it extends is not a plain name: it is evaluated out of the scope of the private names.
    pub split: bool,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug)]
pub enum Node {
    Num(f64),
    Str(Str),
    BigInt(Str),
    Regex(Str, Str),
    /// Cooked (absent when the escape is wrong) and raw texts.
    Template(Box<(Vec<(Option<Str>, Str)>, Vec<N>)>),
    Tagged(N, N),
    Ident(Str),
    PrivateName(Str),
    This,
    Super,
    Null,
    Bool(bool),
    Array(Vec<N>),
    Elision,
    Spread(N),
    Object(Vec<N>),
    Prop {
        kind: PropKind,
        computed: bool,
        key: N,
        value: N,
    },
    /// `{a = 1}`, only valid if it ends up as a pattern.
    CoverInit(N, N),
    Function(u32),
    Class(Box<Class>),
    Unary(UnOp, N),
    Update {
        inc: bool,
        prefix: bool,
        arg: N,
    },
    Binary(BinOp, N, N),
    Logical(LogOp, N, N),
    Assign(AssignOp, N, N),
    Cond(N, N, N),
    Call {
        callee: N,
        args: Vec<N>,
        optional: bool,
    },
    New(N, Vec<N>),
    Member {
        obj: N,
        prop: Str,
        optional: bool,
    },
    Index {
        obj: N,
        index: N,
        optional: bool,
    },
    Private {
        obj: N,
        name: Str,
        optional: bool,
    },
    PrivateIn(Str, N),
    /// The whole of an optional chain: where a short circuit ends.
    Chain(N),
    Seq(Vec<N>),
    Yield(Option<N>, bool),
    Await(N),
    ImportCall {
        spec: N,
        options: Option<N>,
        phase: Option<Str>,
    },
    ImportMeta,
    NewTarget,
    Paren(N),
    // Patterns.
    ArrayPat(Vec<N>),
    ObjectPat(Vec<N>),
    Default(N, N),
    Rest(N),
    // Statements.
    Var(DeclKind, Vec<(N, Option<N>)>),
    Expr(N),
    Block(Vec<N>),
    If(N, N, Option<N>),
    For {
        init: Option<N>,
        test: Option<N>,
        update: Option<N>,
        body: N,
    },
    ForIn {
        left: N,
        right: N,
        body: N,
    },
    ForOf {
        left: N,
        right: N,
        body: N,
        is_await: bool,
    },
    While(N, N),
    DoWhile(N, N),
    Return(Option<N>),
    Break(Option<Str>),
    Continue(Option<Str>),
    Throw(N),
    Try {
        block: N,
        param: Option<N>,
        handler: Option<N>,
        finalizer: Option<N>,
    },
    Switch(N, Vec<(Option<N>, Vec<N>)>),
    Labeled(Str, N),
    Empty,
    With(N, N),
    FuncDecl(u32),
    ClassDecl(Box<Class>),
    /// `export default` of something without a name of its own.
    ExportDefault(N),
    /// A declaration inside `export`.
    Export(N),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FuncKind {
    /// The top of a script, a module or an `eval`.
    Top,
    Normal,
    Arrow,
    Method,
    Getter,
    Setter,
    Ctor,
    DerivedCtor,
    /// The value of a class field, or a static block.
    Field,
}

#[derive(Clone, Debug)]
pub struct Func {
    pub kind: FuncKind,
    pub name: Option<Str>,
    /// Its name is a binding of its own body.
    pub is_expr: bool,
    pub params: Vec<N>,
    pub body: Vec<N>,
    /// How many parameters it has: the lists above end up in `Tree`.
    pub arity: u32,
    /// The value of a field is a function or a class without a name.
    pub anonymous: bool,
    /// The value of a field is written there: it needs no function.
    pub constant: Option<Value>,
    /// The body of an arrow without braces.
    pub concise: bool,
    /// A constructor that nobody wrote.
    pub is_default: bool,
    pub is_async: bool,
    pub generator: bool,
    pub strict: bool,
    pub simple_params: bool,
    /// Its parameters contain expressions, so that they have a scope apart from the body.
    pub param_exprs: bool,
    pub length: u32,
    pub start: u32,
    pub end: u32,
    pub scope: u32,
    pub body_scope: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goal {
    Script,
    Module,
    /// An `eval`: strict or not, and what the code around allows.
    Eval,
    /// The pieces of `new Function`.
    Function,
}

#[derive(Clone, Debug, Default)]
pub struct ModuleInfo {
    pub requests: Vec<(Str, Vec<(Str, Str)>)>,
    /// Request, imported name (absent for the namespace) and local name.
    pub imports: Vec<(u32, Option<Str>, Str, u32)>,
    /// Exported name and local name.
    pub locals: Vec<(Str, Str)>,
    /// Exported name, request, and name there (absent for `* as x`).
    pub indirect: Vec<(Str, u32, Option<Str>)>,
    pub stars: Vec<u32>,
    pub has_await: bool,
}

pub struct Ast {
    /// While it is being read and studied. `settle` moves it to `store`.
    pub tree: Tree,
    pub store: Store,
    pub funcs: Vec<Func>,
    pub scopes: Vec<Scope>,
    pub source: Rc<Source>,
    pub goal: Goal,
    pub module: ModuleInfo,
    pub mark: Cell<u32>,
}
impl Ast {
    /// Nothing is going to change any more.
    pub fn settle(mut self, strings: Vec<Str>) -> Ast {
        let mut tree = std::mem::take(&mut self.tree);
        let lists = self.funcs.iter_mut();
        tree.lists = lists
            .map(|f| (std::mem::take(&mut f.params), std::mem::take(&mut f.body)))
            .collect();
        for v in &mut self.scopes {
            v.vars.shrink_to_fit();
        }
        self.scopes.shrink_to_fit();
        self.store = Store::new(tree, strings);
        self
    }
    /// After running for the first time: the functions not called yet take less room.
    pub fn pack(&self) {
        // The strings of the clauses of a module are not in its nodes.
        let module = (self.goal == Goal::Module).then(|| self.store.strings.borrow().clone());
        let vars = self
            .scopes
            .iter()
            .flat_map(|s| s.vars.iter().map(|v| v.name));
        let constants = self.funcs.iter().filter_map(|f| f.constant?.as_string());
        let names = self.funcs.iter().filter_map(|f| f.name).chain(constants);
        self.store
            .pack(vars.chain(names).chain(module.into_iter().flatten()));
    }
    pub fn trace(&self, epoch: u32, t: &mut Tracer) {
        if self.mark.replace(epoch) != epoch {
            t.programs.tree += self.size();
            t.programs.source += self.source.text.len();
            for s in &*self.store.strings.borrow() {
                t.value((*s).into());
            }
        }
    }
    /// About how many bytes it takes, without its source.
    pub fn size(&self) -> usize {
        let vars: usize = self.scopes.iter().map(|s| s.vars.capacity()).sum();
        512 + self.store.size()
            + self.funcs.len() * size_of::<Func>()
            + self.scopes.len() * size_of::<Scope>()
            + vars * size_of::<Var>()
    }
}
const _: () = assert!(std::mem::size_of::<Node>() <= 32);
