//! From the tree of a function to its code.
use crate::analyze::{ScopeKind, VarKind};
use crate::ast::*;
use crate::atoms::atom;
use crate::bytecode::*;
use crate::cx::Cx;
use crate::heap::{FxMap, FxSet, ScopeInfo};
use crate::lexer::{P, SynErr, err};
use crate::tree::*;
use crate::value::*;
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

/// Where a name lives.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Reg(R),
    Env(u16, u16),
    Import(u32),
    Global,
    Dynamic,
}
#[derive(Clone, Copy, Debug)]
struct Found {
    place: Place,
    kind: VarKind,
    tdz: bool,
    assigned: bool,
}

/// Something that can be assigned to, with its pieces already evaluated.
enum Ref {
    Name(Str),
    /// A name under `with` or `eval`, and who has it.
    Dynamic(Str, R),
    Prop(R, Str),
    Elem(R, R),
    Private(R, Str),
    /// The prototype, `this` right after, and the key.
    Super(R, R),
    /// `f() = 1`: an error, but only when it runs.
    Call,
}

type Label = usize;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Exit {
    Break(Label),
    Continue(Label),
    Return(R),
}
/// What there is to leave between here and the target of a jump.
enum Ctl {
    Env,
    Target {
        labels: Vec<Str>,
        brk: Label,
        cont: Option<Label>,
        plain: bool,
    },
    Iter {
        it: R,
        gaps: Vec<(u32, u32)>,
    },
    AsyncIter {
        it: R,
        gaps: Vec<(u32, u32)>,
    },
    Try {
        gaps: Vec<(u32, u32)>,
    },
    Finally {
        kind: R,
        val: R,
        start: Label,
        exits: Vec<Exit>,
        gaps: Vec<(u32, u32)>,
    },
}

struct Compiler<'a> {
    cx: &'a mut Cx,
    ast: Rc<Ast>,
    /// The nodes of this function, and perhaps of the others.
    tree: Rc<Tree>,
    params: Vec<N>,
    body: Vec<N>,
    module: Option<u32>,
    func: &'a Func,
    fi: u32,
    ops: Vec<Op>,
    consts: Vec<Value>,
    const_at: FxMap<Value, u32>,
    funcs: Vec<Rc<FuncProto>>,
    infos: Vec<Rc<ScopeInfo>>,
    ics: Vec<Cell<Ic>>,
    handlers: Vec<Handler>,
    lines: Vec<(u32, u32)>,
    templates: Vec<(Vec<Option<Str>>, Vec<Str>, Cell<Option<Object>>)>,
    pos: u32,
    top: u32,
    max: u32,
    scope: u32,
    regs: FxMap<(u32, u32), R>,
    ctl: Vec<Ctl>,
    /// Position of each label, and the jumps that wait for it.
    labels: Vec<(u32, Vec<u32>)>,
    /// Jumps of 16 bits are not enough for this function.
    wide: bool,
    overflow: bool,
    /// Where the value of a script goes.
    completion: Option<R>,
    pending_labels: Vec<Str>,
    /// The last position with a label: the instruction before it cannot be taken away.
    last_bound: u32,
    /// The registers that hold a variable, or something else that a handler could see half done.
    held: Vec<bool>,
    /// Nobody wants the value of the assignment that comes next.
    unused: bool,
    tables: Vec<Vec<(Value, Label)>>,
}

const UNSET: u32 = u32::MAX;

pub fn compile(cx: &mut Cx, f: &Rc<FuncProto>) -> P<Rc<Code>> {
    let Some((tree, params, body)) = f.ast.store.function(f.index) else {
        return err(f.func().start, "This function is already compiled");
    };
    for wide in [false, true] {
        let mut c = Compiler {
            cx,
            ast: f.ast.clone(),
            tree: tree.clone(),
            params: params.clone(),
            body: body.clone(),
            module: f.module,
            func: &f.ast.funcs[f.index as usize],
            fi: f.index,
            ops: vec![],
            consts: vec![],
            const_at: FxMap::default(),
            funcs: vec![],
            infos: vec![],
            ics: vec![],
            handlers: vec![],
            lines: vec![],
            templates: vec![],
            pos: f.func().start,
            top: 0,
            max: 0,
            scope: f.func().scope,
            regs: FxMap::default(),
            ctl: vec![],
            labels: vec![],
            wide,
            overflow: false,
            completion: None,
            pending_labels: vec![],
            last_bound: 0,
            held: vec![true],
            unused: false,
            tables: vec![],
        };
        let vars = c.function()?;
        if c.overflow && !wide {
            continue;
        }
        if c.max > 60_000 || c.overflow {
            return err(f.func().start, "Function is too large");
        }
        let func = f.func();
        let keeps_args = c
            .ops
            .iter()
            .any(|o| matches!(o, Op::Arguments { .. } | Op::Rest { .. }));
        let labels = &c.labels;
        let place = |t: Vec<(Value, Label)>| t.into_iter().map(|(v, l)| (v, labels[l].0)).collect();
        let tables: Box<[FxMap<Value, u32>]> = c.tables.into_iter().map(place).collect();
        f.ast.store.compiled(f.index);
        let mut mapped = vec![];
        if keeps_args && func.simple_params && !func.strict {
            let scope = &f.ast.scopes[func.scope as usize];
            let mut seen = vec![];
            for &p in params.iter().rev() {
                let name = match tree.nodes[p as usize] {
                    Node::Ident(s) if !seen.contains(&s) => Some(s),
                    _ => None,
                };
                seen.extend(name);
                let var = name.and_then(|s| scope.find(s));
                mapped.push(var.map(|v| scope.vars[v as usize].slot));
            }
            mapped.reverse();
        }
        return Ok(Rc::new(Code {
            tables,
            func: f.info.clone(),
            mark: Default::default(),
            ops: c.ops.into(),
            consts: c.consts.into(),
            funcs: c.funcs.into(),
            infos: c.infos.into(),
            ics: c.ics.into(),
            handlers: c.handlers.into(),
            lines: Lines::new(&c.lines),
            regs: c.max as u16 + 1,
            vars,
            params: func.arity as u16,
            mapped: mapped.into(),
            made: Default::default(),
            born: Default::default(),
            easy: !keeps_args && !matches!(func.kind, FuncKind::Ctor | FuncKind::DerivedCtor),
            keeps_args,
            templates: c.templates.into(),
            module: f.module,
            strict: func.strict,
            derived: func.kind == FuncKind::DerivedCtor,
            is_class: matches!(func.kind, FuncKind::Ctor | FuncKind::DerivedCtor),
        }));
    }
    err(f.func().start, "Function is too large")
}

impl Compiler<'_> {
    // --- Tools.
    fn node(&self, n: N) -> &Node {
        &self.tree.nodes[n as usize]
    }
    fn at(&mut self, n: N) {
        self.pos = self.tree.pos[n as usize];
    }
    fn deep(&mut self) -> P<()> {
        if self.cx.stack_ok() {
            return Ok(());
        }
        Err(Box::new(SynErr {
            msg: "Maximum call stack size exceeded".into(),
            pos: self.pos,
            range: true,
        }))
    }
    fn emit(&mut self, op: Op) {
        if self.lines.last().is_none_or(|l| l.1 != self.pos) {
            self.lines.push((self.ops.len() as u32, self.pos));
        }
        self.ops.push(op);
    }
    fn temp(&mut self) -> R {
        let r = self.top;
        self.top += 1;
        self.max = self.max.max(self.top);
        r.min(65_000) as R
    }
    fn place(&mut self, scope: u32, var: u32, r: R) {
        self.regs.insert((scope, var), r);
        self.hold(r);
    }
    fn hold(&mut self, r: R) {
        let r = r as usize;
        if self.held.len() <= r {
            self.held.resize(r + 1, false);
        }
        self.held[r] = true;
    }
    /// Where to build something bit by bit that has to end up in `to`.
    fn scratch(&mut self, dst: Option<R>, to: R) -> R {
        if dst.is_some_and(|d| self.held.get(d as usize).is_some_and(|h| *h)) {
            self.temp()
        } else {
            to
        }
    }
    fn konst(&mut self, v: Value) -> u32 {
        if let Some(&i) = self.const_at.get(&v) {
            return i;
        }
        let i = self.consts.len() as u32;
        self.consts.push(v);
        self.const_at.insert(v, i);
        i
    }
    fn k16(&mut self, s: Str) -> K16 {
        let k = self.konst(s.into());
        self.overflow |= k > u16::MAX as u32;
        K16(k as u16)
    }
    fn ks(&mut self, s: Str) -> u32 {
        self.konst(s.into())
    }
    fn load(&mut self, v: Value, to: R) {
        match v.as_int() {
            Some(i) => self.emit(Op::Int { to, i }),
            None if v.is_undefined() => self.emit(Op::Undef { to }),
            None => {
                let k = self.konst(v);
                self.emit(Op::Const { to, k });
            }
        }
    }
    fn mov(&mut self, to: R, from: R) {
        if to != from {
            self.emit(Op::Move { to, from });
        }
    }
    fn ic(&mut self, key: Str) -> Option<u16> {
        let PropKey::Str(key) = self.cx.key_of_str(key) else {
            return None;
        };
        if self.ics.len() >= u16::MAX as usize {
            return None;
        }
        self.ics.push(Cell::new(Ic {
            key,
            shape: None,
            holder: None,
            next: None,
            slot: 0,
            epoch: 0,
        }));
        Some(self.ics.len() as u16 - 1)
    }

    // --- Jumps.
    fn label(&mut self) -> Label {
        self.labels.push((UNSET, vec![]));
        self.labels.len() - 1
    }
    fn here(&mut self) -> Label {
        let l = self.label();
        self.bind(l);
        l
    }
    fn bind(&mut self, l: Label) {
        let at = self.ops.len() as u32;
        self.last_bound = at;
        self.labels[l].0 = at;
        for j in std::mem::take(&mut self.labels[l].1) {
            self.patch(j, at);
        }
    }
    fn jump(&mut self, l: Label, op: Op) {
        self.emit(op);
        let j = self.ops.len() as u32 - 1;
        match self.labels[l].0 {
            UNSET => self.labels[l].1.push(j),
            at => self.patch(j, at),
        }
    }
    fn go(&mut self, l: Label) {
        self.jump(l, Op::Jump { to: 0 });
    }
    fn patch(&mut self, j: u32, at: u32) {
        let d = at as i32 - j as i32 - 1;
        match &mut self.ops[j as usize] {
            Op::Jump { to }
            | Op::JumpTrue { to, .. }
            | Op::JumpFalse { to, .. }
            | Op::JumpNullish { to, .. }
            | Op::JumpNotNullish { to, .. }
            | Op::JumpUndef { to, .. }
            | Op::JumpNotUndef { to, .. }
            | Op::JumpNull { to, .. }
            | Op::JumpNotNull { to, .. } => *to = d,
            Op::JumpLt { to, .. }
            | Op::JumpLe { to, .. }
            | Op::JumpGt { to, .. }
            | Op::JumpGe { to, .. }
            | Op::JumpNotLt { to, .. }
            | Op::JumpNotLe { to, .. }
            | Op::JumpNotGt { to, .. }
            | Op::JumpNotGe { to, .. }
            | Op::JumpSame { to, .. }
            | Op::JumpNotSame { to, .. }
            | Op::JumpIf { to, .. }
            | Op::JumpIs { to, .. }
            | Op::JumpIsNot { to, .. }
            | Op::Next { jump: to, .. }
            | Op::ForInNext { jump: to, .. }
            | Op::DisposeNext { jump: to, .. } => {
                self.overflow |= i16::try_from(d).is_err();
                *to = d as i16;
            }
            _ => {}
        }
    }
    /// A jump whose instruction has only 16 bits for it.
    fn near(&mut self, l: Label, op: Op) {
        if !self.wide {
            return self.jump(l, op);
        }
        let (hit, on) = (self.label(), self.label());
        self.jump(hit, op);
        self.go(on);
        self.bind(hit);
        self.go(l);
        self.bind(on);
    }

    // --- Scopes.
    fn find(&self, name: Str) -> Found {
        let mut at = Some(self.scope);
        let (mut up, mut dynamic) = (0u16, false);
        while let Some(i) = at {
            let s = &self.ast.scopes[i as usize];
            if let Some(v) = s.find(name) {
                let var = &s.vars[v as usize];
                let gone = s.kind == ScopeKind::Global
                    || s.kind == ScopeKind::Eval
                        && matches!(var.kind, VarKind::Var | VarKind::Function);
                let place = if gone {
                    if dynamic || s.kind == ScopeKind::Eval {
                        Place::Dynamic
                    } else {
                        Place::Global
                    }
                } else if dynamic {
                    Place::Dynamic
                } else if let VarKind::Import(i) = var.kind {
                    Place::Import(i)
                } else if var.captured {
                    Place::Env(up, var.slot as u16)
                } else {
                    Place::Reg(self.regs.get(&(i, v)).copied().unwrap_or(0))
                };
                return Found {
                    place,
                    kind: var.kind,
                    tdz: var.tdz,
                    assigned: var.assigned,
                };
            }
            up += s.needs_env() as u16;
            dynamic |= s.kind == ScopeKind::With || s.var_object;
            at = s.parent;
        }
        let place = if dynamic || self.ast.goal == Goal::Eval {
            Place::Dynamic
        } else {
            Place::Global
        };
        Found {
            place,
            kind: VarKind::Var,
            tdz: true,
            assigned: true,
        }
    }
    fn info(&mut self, s: u32) -> u32 {
        let params = self.func.scope == s && self.func.body_scope != s;
        let s = &self.ast.scopes[s as usize];
        let mut names = vec![(atom::empty, VarKind::Pseudo); s.slots as usize];
        for v in s
            .vars
            .iter()
            .filter(|v| v.captured && !matches!(v.kind, VarKind::Import(_)))
        {
            names[v.slot as usize] = (v.name, v.kind);
        }
        self.infos.push(Rc::new(ScopeInfo {
            names,
            function: s.var_object,
            params,
        }));
        self.infos.len() as u32 - 1
    }
    /// Enters a scope of a block. Returns what `leave` needs.
    fn enter(&mut self, s: u32) -> (u32, bool) {
        let before = self.scope;
        self.scope = s;
        let env = self.ast.scopes[s as usize].needs_env();
        if env {
            let info = self.info(s);
            self.emit(Op::PushEnv { info });
            self.ctl.push(Ctl::Env);
        }
        self.place_vars(s);
        (before, env)
    }
    /// Gives registers to the variables that are not captured.
    fn place_vars(&mut self, s: u32) {
        let ast = self.ast.clone();
        for (i, v) in ast.scopes[s as usize].vars.iter().enumerate() {
            if v.captured
                || matches!(v.kind, VarKind::Import(_))
                || self.regs.contains_key(&(s, i as u32))
            {
                continue;
            }
            let r = self.temp();
            self.place(s, i as u32, r);
            if v.tdz && (v.kind.is_lexical() || matches!(v.kind, VarKind::Param | VarKind::Catch)) {
                self.emit(Op::Hole { to: r });
            } else if v.kind == VarKind::Pseudo {
                self.emit(Op::Undef { to: r });
            }
        }
    }
    fn leave(&mut self, (before, env): (u32, bool)) {
        if env {
            self.ctl.pop();
            self.emit(Op::PopEnv);
        }
        self.scope = before;
    }
    /// Creates the functions declared in a block, before anything else in it.
    fn hoist(&mut self, body: &[N]) -> P<()> {
        for &n in body {
            let mut x = n;
            while let Node::Export(d) | Node::Labeled(_, d) = *self.node(x) {
                x = d;
            }
            if let Node::FuncDecl(i) = *self.node(x) {
                let name = self.ast.funcs[i as usize].name;
                let m = self.top;
                let r = self.closure(i, name.or(Some(atom::default)));
                self.init_name(name.unwrap_or(atom::p_default), r);
                self.top = m;
            }
        }
        Ok(())
    }
    fn closure(&mut self, i: u32, name: Option<Str>) -> R {
        let to = self.temp();
        self.closure_to(i, name, to);
        to
    }
    fn closure_to(&mut self, i: u32, name: Option<Str>, to: R) {
        let f = self.proto(i, name);
        self.emit(Op::Closure { to, f });
    }
    fn proto(&mut self, i: u32, name: Option<Str>) -> u32 {
        let f = &self.ast.funcs[i as usize];
        let name = f.name.or(name);
        let is_async = f.is_async && !f.generator;
        self.funcs.push(Rc::new(FuncProto {
            is_async,
            code: OnceCell::new(),
            info: Rc::new(FuncInfo {
                ast: self.ast.clone(),
                index: i,
                name,
                module: self.module,
                mark: Cell::new(0),
            }),
        }));
        self.funcs.len() as u32 - 1
    }

    // --- Names.
    fn get_name(&mut self, name: Str, dst: Option<R>) -> R {
        let f = self.find(name);
        if let Place::Reg(r) = f.place {
            if f.tdz {
                let k = self.ks(name);
                self.emit(Op::CheckInit { a: r, k });
            }
            return match dst {
                Some(d) => {
                    self.mov(d, r);
                    d
                }
                None => r,
            };
        }
        let to = dst.unwrap_or_else(|| self.temp());
        match f.place {
            Place::Env(up, at) => {
                if f.kind.is_lexical() && f.tdz
                    || name == atom::p_this
                    || matches!(f.kind, VarKind::Param | VarKind::Catch) && f.tdz
                {
                    self.emit(Op::GetEnvInit { to, up, at });
                    let k = self.ks(name);
                    self.emit(Op::CheckInit { a: to, k });
                } else {
                    self.emit(Op::GetEnv { to, up, at });
                }
            }
            Place::Import(i) => self.emit(Op::GetImport { to, i }),
            Place::Global if name == atom::p_this => self.emit(Op::GlobalThis { to }),
            Place::Global => match self.ic(name) {
                Some(ic) => self.emit(Op::GetGlobal { to, ic }),
                None => {
                    let k = self.k16(name);
                    self.emit(Op::Undef { to });
                    self.emit(Op::GetName { to, base: to, k });
                }
            },
            Place::Dynamic => {
                let k = self.k16(name);
                let kk = self.ks(name);
                self.emit(Op::Resolve { to, k: kk });
                self.emit(Op::GetName { to, base: to, k });
            }
            Place::Reg(_) => {}
        }
        to
    }
    /// The first value of a binding.
    fn init_name(&mut self, name: Str, v: R) {
        let f = self.find(name);
        match f.place {
            Place::Reg(r) => self.mov(r, v),
            Place::Env(up, at) => self.emit(Op::InitEnv { v, up, at }),
            Place::Global if f.kind.is_lexical() => {
                let k = self.ks(name);
                self.emit(Op::InitLex { v, k });
            }
            _ => self.set_name(name, v),
        }
    }
    fn set_name(&mut self, name: Str, v: R) {
        let f = self.find(name);
        if let Place::Dynamic = f.place {
            let base = self.temp();
            let k = self.ks(name);
            self.emit(Op::Resolve { to: base, k });
            self.put_dynamic(name, base, v);
            self.top -= 1;
            return;
        }
        if f.place != Place::Global {
            if f.kind == VarKind::FuncName {
                if self.func.strict {
                    self.emit(Op::ConstAssign);
                }
                return;
            }
            if f.tdz && !matches!(f.place, Place::Import(_)) && name != atom::p_this {
                let a = match f.place {
                    Place::Reg(r) => r,
                    _ => self.temp(),
                };
                if let Place::Env(up, at) = f.place {
                    self.emit(Op::GetEnv { to: a, up, at });
                    self.top -= 1;
                }
                let k = self.ks(name);
                self.emit(Op::CheckInit { a, k });
            }
            if matches!(f.kind, VarKind::Const | VarKind::Import(_)) {
                self.emit(Op::ConstAssign);
                return;
            }
        }
        match f.place {
            Place::Reg(r) => self.mov(r, v),
            Place::Env(up, at) => self.emit(Op::SetEnv { v, up, at }),
            Place::Global => match self.ic(name) {
                Some(ic) => self.emit(Op::SetGlobal { v, ic }),
                None => {
                    let base = self.temp();
                    self.emit(Op::Undef { to: base });
                    self.put_dynamic(name, base, v);
                    self.top -= 1;
                }
            },
            _ => {}
        }
    }
    fn put_dynamic(&mut self, name: Str, base: R, v: R) {
        let k = self.k16(name);
        self.emit(Op::PutName { base, v, k });
    }

    // --- The function.
    fn function(&mut self) -> P<u16> {
        let f = self.func;
        let (params, body) = (self.params.clone(), self.body.clone());
        let (ast, tree) = (self.ast.clone(), self.tree.clone());
        let this = self.temp();
        let simple = f.simple_params;
        for _ in 0..self.params.len() {
            self.temp();
        }
        let scope = &ast.scopes[f.scope as usize];
        let top = self.fi == 0;
        // Registers of this scope: `this` and simple parameters are where the caller left them.
        for (i, v) in scope.vars.iter().enumerate() {
            if v.captured {
                continue;
            }
            if v.name == atom::p_this {
                self.place(f.scope, i as u32, this);
            } else if simple && v.kind == VarKind::Param {
                let at = params.iter().rposition(
                    |&p| matches!(tree.nodes[p as usize], Node::Ident(s) if s == v.name),
                );
                self.place(f.scope, i as u32, at.unwrap_or(0) as R + 1);
            }
        }
        // The other variables come next, so that the call can clear them at once.
        if !matches!(scope.kind, ScopeKind::Global) {
            for (i, v) in scope.vars.iter().enumerate() {
                let own = !v.captured && !matches!(v.kind, VarKind::Import(_));
                if own && !self.regs.contains_key(&(f.scope, i as u32)) {
                    let r = self.temp();
                    self.place(f.scope, i as u32, r);
                }
            }
        }
        let vars = self.top as u16;
        if scope.needs_env() {
            let info = self.info(f.scope);
            self.emit(Op::PushEnv { info });
        }
        for (i, v) in scope.vars.iter().enumerate() {
            let late = v.kind.is_lexical() || f.param_exprs && v.kind == VarKind::Param;
            if v.tdz
                && late
                && let Some(&r) = self.regs.get(&(f.scope, i as u32))
            {
                self.emit(Op::Hole { to: r });
            }
        }
        let has = |n: Str| {
            scope
                .find(n)
                .filter(|&i| scope.vars[i as usize].kind == VarKind::Pseudo)
                .is_some()
        };
        if has(atom::p_this) && f.kind != FuncKind::Top {
            if f.kind == FuncKind::DerivedCtor {
                self.emit(Op::Hole { to: this });
                self.init_name(atom::p_this, this);
            } else {
                if !f.strict {
                    self.emit(Op::ThisSloppy);
                }
                self.init_name(atom::p_this, this);
            }
        } else if has(atom::p_this) && scope.kind == ScopeKind::Module {
            self.init_name(atom::p_this, this);
        } else if f.kind == FuncKind::DerivedCtor {
            self.emit(Op::Hole { to: this });
        }
        for (name, op) in [
            (atom::p_new_target, Op::NewTarget { to: 0 }),
            (atom::p_callee, Op::Callee { to: 0 }),
            (atom::p_home, Op::Home { to: 0 }),
        ] {
            if has(name) {
                let to = self.temp();
                self.emit(match op {
                    Op::NewTarget { .. } => Op::NewTarget { to },
                    Op::Callee { .. } => Op::Callee { to },
                    _ => Op::Home { to },
                });
                self.init_name(name, to);
                self.top -= 1;
            }
        }
        if let Some(n) = f.name
            && f.is_expr
            && scope
                .find(n)
                .is_some_and(|i| scope.vars[i as usize].kind == VarKind::FuncName)
        {
            let to = self.temp();
            self.emit(Op::Callee { to });
            self.init_name(n, to);
            self.top -= 1;
        }
        if simple {
            for (i, &p) in params.iter().enumerate() {
                if let Node::Ident(s) = tree.nodes[p as usize] {
                    let last = params
                        .iter()
                        .rposition(|&q| matches!(tree.nodes[q as usize], Node::Ident(t) if t == s));
                    if last == Some(i) && !matches!(self.find(s).place, Place::Reg(_)) {
                        self.init_name(s, i as R + 1);
                    }
                }
            }
        }
        if has(atom::arguments) {
            let to = self.temp();
            let mapped = !f.strict && simple && f.kind == FuncKind::Normal;
            self.emit(Op::Arguments { to, mapped });
            self.init_name(atom::arguments, to);
            self.top -= 1;
        }
        if !simple {
            for (i, &p) in params.iter().enumerate() {
                self.at(p);
                let m = self.top;
                let raw = i as R + 1;
                if let Node::Rest(t) = tree.nodes[p as usize] {
                    let to = self.temp();
                    self.emit(Op::Rest { to, from: i as u16 });
                    self.bind_pattern(t, to)?;
                } else {
                    self.bind_pattern(p, raw)?;
                }
                self.top = m;
            }
        }
        if f.body_scope != f.scope {
            self.enter(f.body_scope);
            let body = &ast.scopes[f.body_scope as usize];
            for v in body
                .vars
                .iter()
                .filter(|v| matches!(v.kind, VarKind::Var | VarKind::Function))
            {
                let m = self.top;
                let r = if scope.find(v.name).is_some_and(|i| {
                    scope.vars[i as usize].kind == VarKind::Param || v.name == atom::arguments
                }) {
                    self.scope = f.scope;
                    let to = self.temp();
                    let r = self.get_outer(v.name, to, body.needs_env());
                    self.scope = f.body_scope;
                    r
                } else {
                    let to = self.temp();
                    self.emit(Op::Undef { to });
                    to
                };
                self.init_name(v.name, r);
                self.top = m;
            }
        }
        if f.generator {
            self.emit(Op::Start);
        }
        if top && f.kind == FuncKind::Top && self.ast.goal != Goal::Module {
            let r = self.temp();
            self.emit(Op::Undef { to: r });
            self.completion = Some(r);
            self.hold(r);
        }
        if f.is_default {
            if f.kind == FuncKind::DerivedCtor {
                let b = self.temp();
                let (nt, args) = (self.temp(), self.temp());
                self.emit(Op::Callee { to: b });
                self.emit(Op::SuperCtor { to: b, a: b });
                self.emit(Op::NewTarget { to: nt });
                self.emit(Op::Rest { to: args, from: 0 });
                self.emit(Op::SuperCall { f: b, to: this });
                self.emit(Op::Callee { to: b });
                self.emit(Op::InitFields { obj: this, f: b });
            }
            self.emit(Op::Return { a: this });
            return Ok(vars);
        }
        if f.concise {
            let r = self.expr(body[0], None)?;
            self.emit(Op::Return { a: r });
            return Ok(vars);
        }
        self.hoist(&body)?;
        if top && self.ast.goal == Goal::Module {
            // Linking runs up to here; evaluating, the rest.
            self.emit(Op::Start);
        }
        self.with_using(self.scope, |c| body.iter().try_for_each(|&n| c.stmt(n)))?;
        self.pos = f.end.saturating_sub(1);
        match (f.kind, self.completion) {
            (FuncKind::DerivedCtor, _) => {
                let m = self.top;
                let t = self.get_name_or(atom::p_this, this);
                self.emit(Op::Return { a: t });
                self.top = m;
            }
            (_, Some(r)) => self.emit(Op::Return { a: r }),
            _ => {
                let r = self.temp();
                self.emit(Op::Undef { to: r });
                self.emit(Op::Return { a: r });
            }
        }
        Ok(vars)
    }
    /// The value of a parameter, seen from the scope of the body.
    fn get_outer(&mut self, name: Str, to: R, pushed: bool) -> R {
        match self.find(name).place {
            Place::Env(up, at) => {
                self.emit(Op::GetEnv {
                    to,
                    up: up + pushed as u16,
                    at,
                });
                to
            }
            Place::Reg(r) => r,
            _ => {
                self.emit(Op::Undef { to });
                to
            }
        }
    }
    /// `this` in a derived constructor, checked; `raw` if nobody mentions it.
    fn get_name_or(&mut self, name: Str, raw: R) -> R {
        let known = self.ast.scopes[self.func.scope as usize]
            .find(name)
            .is_some();
        if known {
            return self.get_name(name, None);
        }
        let k = self.ks(name);
        self.emit(Op::CheckInit { a: raw, k });
        raw
    }

    // --- Patterns.
    /// Binds the names of a declaration to pieces of `v`.
    fn bind_pattern(&mut self, n: N, v: R) -> P<()> {
        self.pattern(n, v, true)
    }
    fn pattern(&mut self, n: N, v: R, init: bool) -> P<()> {
        self.deep()?;
        self.at(n);
        let m = self.top;
        match self.node(n).clone() {
            Node::Ident(s) if init => self.init_name(s, v),
            Node::Paren(x) => self.pattern(x, v, init)?,
            Node::Default(t, d) => {
                let r = self.temp();
                self.mov(r, v);
                self.default(t, d, r)?;
                self.pattern(t, r, init)?;
            }
            Node::ArrayPat(items) => self.array_pattern(&items, v, init)?,
            Node::ObjectPat(items) => self.object_pattern(&items, v, init)?,
            _ => {
                let r = self.make_ref(n)?;
                self.set_ref(&r, v);
            }
        }
        self.top = m;
        Ok(())
    }
    /// Puts the default value in `r` if it is undefined.
    fn default(&mut self, target: N, d: N, r: R) -> P<()> {
        let skip = self.label();
        self.jump(skip, Op::JumpNotUndef { a: r, to: 0 });
        let name = self.target_name(target);
        self.named(d, name, Some(r))?;
        self.bind(skip);
        Ok(())
    }
    fn target_name(&self, n: N) -> Option<Str> {
        match self.node(n) {
            Node::Ident(s) => Some(*s),
            _ => None,
        }
    }
    fn array_pattern(&mut self, items: &[N], v: R, init: bool) -> P<()> {
        let it = self.temp();
        self.temp();
        let env = self.temp();
        self.emit(Op::SaveEnv { to: env });
        self.emit(Op::GetIter {
            to: it,
            a: v,
            is_async: false,
        });
        let start = self.ops.len() as u32;
        self.ctl.push(Ctl::Iter { it, gaps: vec![] });
        for &x in items {
            let m = self.top;
            self.at(x);
            let (t, rest) = match *self.node(x) {
                Node::Rest(t) => (t, true),
                _ => (x, false),
            };
            let (t, d) = match *self.node(t) {
                Node::Default(t, d) => (t, Some(d)),
                _ => (t, None),
            };
            // What is assigned to is evaluated before taking the value.
            let target = match self.node(t) {
                Node::Elision | Node::ArrayPat(_) | Node::ObjectPat(_) => None,
                Node::Ident(_) if init => None,
                _ => Some(self.make_ref(t)?),
            };
            let r = self.temp();
            if rest {
                self.emit(Op::NewArray { to: r, cap: 0 });
                let e = self.temp();
                let (again, end) = (self.here(), self.label());
                self.near(end, Op::Next { to: e, it, jump: 0 });
                self.emit(Op::Push { arr: r, v: e });
                self.go(again);
                self.bind(end);
            } else {
                self.emit(Op::Next { to: r, it, jump: 0 });
            }
            if let Some(d) = d {
                self.default(t, d, r)?;
            }
            match target {
                Some(target) => self.set_ref(&target, r),
                None if matches!(self.node(t), Node::Elision) => {}
                None => self.pattern(t, r, init)?,
            }
            self.top = m;
        }
        let Some(Ctl::Iter { gaps, .. }) = self.ctl.pop() else {
            return Ok(());
        };
        let end = self.ops.len() as u32;
        self.emit(Op::CloseIter { it, quiet: false });
        let over = self.label();
        self.go(over);
        self.close_on_error(it, env, start, end, gaps);
        self.bind(over);
        Ok(())
    }
    /// The handler that closes an iterator because of an exception and throws it again.
    fn close_on_error(&mut self, it: R, env: R, start: u32, end: u32, gaps: Vec<(u32, u32)>) {
        let e = self.temp();
        self.protect(start, end, &gaps, e);
        self.emit(Op::LoadEnv { from: env });
        self.emit(Op::CloseIter { it, quiet: true });
        self.emit(Op::Throw { a: e });
        self.top -= 1;
    }
    /// The next instruction handles the exceptions of a range, except in its gaps.
    fn protect(&mut self, start: u32, end: u32, gaps: &[(u32, u32)], to: R) {
        let target = self.ops.len() as u32;
        let mut from = start;
        for &(a, b) in gaps {
            if a > from {
                self.handlers.push(Handler {
                    start: from,
                    end: a,
                    target,
                    to,
                });
            }
            from = b;
        }
        if end > from {
            self.handlers.push(Handler {
                start: from,
                end,
                target,
                to,
            });
        }
    }
    fn object_pattern(&mut self, items: &[N], v: R, init: bool) -> P<()> {
        self.emit(Op::CheckDestruct { a: v });
        let has_rest = items.iter().any(|&x| matches!(self.node(x), Node::Rest(_)));
        let not = has_rest.then(|| self.temp());
        if let Some(to) = not {
            self.emit(Op::NewArray {
                to,
                cap: items.len() as u32,
            });
        }
        for &x in items {
            let m = self.top;
            self.at(x);
            match *self.node(x) {
                Node::Rest(t) => {
                    let target = if init { None } else { Some(self.make_ref(t)?) };
                    let r = self.temp();
                    self.emit(Op::NewObject { to: r, room: 0 });
                    self.emit(Op::CopyProps {
                        to: r,
                        from: v,
                        not: not.unwrap_or(0),
                    });
                    match target {
                        Some(t) => self.set_ref(&t, r),
                        None => self.pattern(t, r, init)?,
                    }
                }
                Node::Prop {
                    computed,
                    key,
                    value,
                    ..
                } => {
                    let (t, d) = match *self.node(value) {
                        Node::Default(t, d) => (t, Some(d)),
                        _ => (value, None),
                    };
                    let name = match self.node(key) {
                        Node::Str(s) if !computed && not.is_none() => Some(*s),
                        _ => None,
                    };
                    let k = if name.is_none() {
                        let k = self.temp();
                        self.expr(key, Some(k))?;
                        self.emit(Op::ToKey { to: k, a: k });
                        if let Some(arr) = not {
                            self.emit(Op::Push { arr, v: k });
                        }
                        k
                    } else {
                        0
                    };
                    let target = match self.node(t) {
                        Node::ArrayPat(_) | Node::ObjectPat(_) => None,
                        Node::Ident(_) if init => None,
                        _ => Some(self.make_ref(t)?),
                    };
                    let r = self.temp();
                    match name {
                        Some(s) => self.get_prop(r, v, s),
                        None => self.emit(Op::GetElem {
                            to: r,
                            obj: v,
                            key: k,
                        }),
                    }
                    if let Some(d) = d {
                        self.default(t, d, r)?;
                    }
                    match target {
                        Some(t) => self.set_ref(&t, r),
                        None => self.pattern(t, r, init)?,
                    }
                }
                _ => {}
            }
            self.top = m;
        }
        Ok(())
    }

    // --- References.
    fn get_prop(&mut self, to: R, obj: R, s: Str) {
        match self.ic(s) {
            Some(ic) if s == atom::length => self.emit(Op::GetLen { to, obj, ic }),
            Some(ic) => self.emit(Op::Get { to, obj, ic }),
            None => {
                let k = self.temp();
                self.load(s.into(), k);
                self.emit(Op::GetElem { to, obj, key: k });
                self.top -= 1;
            }
        }
    }
    fn make_ref(&mut self, n: N) -> P<Ref> {
        self.make_ref_for(n, None)
    }
    /// `value`: all that is evaluated between the reference and the assignment to it.
    fn make_ref_for(&mut self, n: N, value: Option<N>) -> P<Ref> {
        self.deep()?;
        self.at(n);
        Ok(match self.node(n).clone() {
            Node::Paren(x) => self.make_ref_for(x, value)?,
            Node::Ident(s) => {
                if self.find(s).place == Place::Dynamic {
                    let r = self.temp();
                    let k = self.ks(s);
                    self.emit(Op::Resolve { to: r, k });
                    Ref::Dynamic(s, r)
                } else {
                    Ref::Name(s)
                }
            }
            Node::Member { obj, prop, .. } => {
                if let Node::Super = self.node(obj) {
                    let b = self.super_base();
                    let k = self.temp();
                    self.load(prop.into(), k);
                    return Ok(Ref::Super(b, k));
                }
                let o = match value {
                    Some(v) => self.operand(obj, v)?,
                    None => {
                        let o = self.temp();
                        self.expr(obj, Some(o))?
                    }
                };
                self.at(n);
                Ref::Prop(o, prop)
            }
            Node::Index { obj, index, .. } => {
                if let Node::Super = self.node(obj) {
                    let k = self.temp();
                    let m = self.top;
                    self.get_name(atom::p_this, None);
                    self.top = m;
                    self.expr(index, Some(k))?;
                    let b = self.super_base();
                    return Ok(Ref::Super(b, k));
                }
                if let Some(v) = value
                    && self.harmless(index)
                {
                    let o = self.operand(obj, v)?;
                    let k = self.operand(index, v)?;
                    self.at(n);
                    return Ok(Ref::Elem(o, k));
                }
                let o = self.temp();
                self.expr(obj, Some(o))?;
                let k = self.temp();
                self.expr(index, Some(k))?;
                self.at(n);
                Ref::Elem(o, k)
            }
            Node::Private { obj, name, .. } => {
                let o = self.temp();
                self.expr(obj, Some(o))?;
                self.at(n);
                Ref::Private(o, name)
            }
            _ => {
                let m = self.top;
                self.expr(n, None)?;
                self.top = m;
                self.emit(Op::ThrowError { type_: 1 });
                Ref::Call
            }
        })
    }
    /// The prototype where `super` looks, and `this` next to it.
    fn super_base(&mut self) -> R {
        let b = self.temp();
        let t = self.temp();
        self.get_name(atom::p_this, Some(t));
        let m = self.top;
        let h = self.get_name(atom::p_home, None);
        self.top = m;
        self.emit(Op::SuperBase { to: b, home: h });
        b
    }
    fn get_ref(&mut self, r: &Ref, to: R) {
        match *r {
            Ref::Name(s) => {
                self.get_name(s, Some(to));
            }
            Ref::Dynamic(s, base) => {
                let k = self.k16(s);
                self.emit(Op::GetName { to, base, k });
            }
            Ref::Prop(obj, s) => self.get_prop(to, obj, s),
            Ref::Elem(obj, key) => {
                self.emit(Op::ToKeyOf { key, obj });
                self.emit(Op::GetElem { to, obj, key });
            }
            Ref::Private(obj, s) => {
                let m = self.top;
                let name = self.get_name(s, None);
                self.top = m;
                self.emit(Op::GetPrivate { to, obj, name });
            }
            Ref::Super(obj, key) => {
                self.emit(Op::ToKey { to: key, a: key });
                self.emit(Op::GetSuper { to, obj, key });
            }
            Ref::Call => {}
        }
    }
    fn set_ref(&mut self, r: &Ref, v: R) {
        match *r {
            Ref::Name(s) => self.set_name(s, v),
            Ref::Dynamic(s, base) => self.put_dynamic(s, base, v),
            Ref::Prop(obj, s) => match self.ic(s) {
                Some(ic) => self.emit(Op::Set { obj, v, ic }),
                None => {
                    let k = self.temp();
                    self.load(s.into(), k);
                    self.emit(Op::SetElem { obj, key: k, v });
                    self.top -= 1;
                }
            },
            Ref::Elem(obj, key) => self.emit(Op::SetElem { obj, key, v }),
            Ref::Private(obj, s) => {
                let m = self.top;
                let name = self.get_name(s, None);
                self.top = m;
                self.emit(Op::SetPrivate { obj, name, v });
            }
            Ref::Super(obj, key) => self.emit(Op::SetSuper { obj, key, v }),
            Ref::Call => {}
        }
    }

    // --- Expressions.
    /// Evaluates `n`. With `dst`, the value ends up there; without it, in some register that the caller must
    /// not change: it may be the one of a variable.
    fn expr(&mut self, n: N, dst: Option<R>) -> P<R> {
        self.deep()?;
        self.at(n);
        let tree = self.tree.clone();
        let node = &tree.nodes[n as usize];
        if let Node::Paren(x) = node {
            return self.expr(*x, dst);
        }
        if let Node::Ident(s) = node {
            return Ok(match (*s, dst) {
                (atom::undefined, _) if self.find(*s).place == Place::Global => {
                    let to = dst.unwrap_or_else(|| self.temp());
                    self.emit(Op::Undef { to });
                    to
                }
                _ => self.get_name(*s, dst),
            });
        }
        if let Node::This = node {
            return Ok(self.get_name(atom::p_this, dst));
        }
        let to = dst.unwrap_or_else(|| self.temp());
        let m = self.top;
        match node {
            Node::Num(f) => self.load(Value::number(*f), to),
            Node::Str(s) => self.load((*s).into(), to),
            Node::Null => self.load(Value::NULL, to),
            Node::Bool(b) => self.load(Value::bool(*b), to),
            Node::BigInt(s) => {
                let t = self.cx.text(*s);
                let b = crate::convert::text_to_bigint(&t).unwrap_or_default();
                let v = self.cx.new_big(b);
                self.load(v, to);
            }
            Node::Regex(a, b) => {
                let k = self.consts.len() as u32;
                self.consts.push((*a).into());
                self.consts.push((*b).into());
                self.emit(Op::Regex { to, k });
            }
            Node::Template(t) => self.template(&t.0, &t.1, to)?,
            Node::Tagged(tag, quasi) => {
                let f = self.temp();
                self.temp();
                if self.callee(*tag, f)? {
                    self.emit(Op::Undef { to: f + 1 });
                }
                let Node::Template(t) = &tree.nodes[*quasi as usize] else {
                    return Ok(to);
                };
                let (parts, exprs) = (t.0.clone(), &t.1);
                let t = self.temp();
                let k = self.templates.len() as u32;
                let (cooked, raw) = parts.into_iter().unzip();
                self.templates.push((cooked, raw, Cell::new(None)));
                self.emit(Op::Template { to: t, k });
                for &e in exprs {
                    let r = self.temp();
                    self.expr(e, Some(r))?;
                }
                self.at(n);
                self.emit(Op::Call {
                    plain: false,
                    f,
                    n: exprs.len() as u16 + 1,
                    to,
                });
            }
            Node::Array(items) => {
                let arr = self.scratch(dst, to);
                self.array(items, arr)?;
                self.mov(to, arr);
            }
            Node::Object(props) => {
                let obj = self.scratch(dst, to);
                self.object(props, obj)?;
                self.mov(to, obj);
            }
            Node::Function(i) => self.closure_to(*i, None, to),
            Node::Class(c) => self.class(n, c, None, to)?,
            Node::Unary(op, x) => self.unary(*op, *x, to)?,
            Node::Update { inc, prefix, arg } => self.update(*inc, *prefix, *arg, to)?,
            Node::Binary(..) => self.binary(n, to)?,
            Node::Logical(op, a, b) => {
                let r = self.scratch(dst, to);
                self.expr(*a, Some(r))?;
                let end = self.label();
                self.jump(
                    end,
                    match op {
                        LogOp::And => Op::JumpFalse { a: r, to: 0 },
                        LogOp::Or => Op::JumpTrue { a: r, to: 0 },
                        LogOp::Nullish => Op::JumpNotNullish { a: r, to: 0 },
                    },
                );
                self.expr(*b, Some(r))?;
                self.bind(end);
                self.mov(to, r);
            }
            Node::Assign(op, target, v) => return self.assign(n, *op, *target, *v, dst, to),
            Node::Cond(c, a, b) => {
                let r = self.scratch(dst, to);
                let (no, end) = (self.label(), self.label());
                self.cond(*c, false, no)?;
                self.expr(*a, Some(r))?;
                self.go(end);
                self.bind(no);
                self.expr(*b, Some(r))?;
                self.bind(end);
                self.mov(to, r);
            }
            Node::Call { .. } | Node::Member { .. } | Node::Index { .. } | Node::Private { .. } => {
                // Outside a `Chain` nothing can short-circuit.
                let l = self.label();
                self.link(n, to, None, l)?;
                self.bind(l);
            }
            Node::Chain(x) => {
                let r = self.scratch(dst, to);
                let (short, end) = (self.label(), self.label());
                self.link(*x, r, None, short)?;
                self.go(end);
                self.bind(short);
                self.emit(Op::Undef { to: r });
                self.bind(end);
                self.mov(to, r);
            }
            Node::New(c, args) => {
                let f = self.temp();
                self.temp();
                self.expr(*c, Some(f))?;
                let count = self.args(args)?;
                self.at(n);
                match count {
                    Some(n) => self.emit(Op::New { f, n, to }),
                    None => self.emit(Op::NewSpread { f, to }),
                }
            }
            Node::Seq(v) => {
                let (last, first) = v.split_last().map_or((0, &v[..]), |(l, f)| (*l, f));
                for &x in first {
                    self.effect(x)?;
                    self.top = m;
                }
                self.expr(last, Some(to))?;
            }
            Node::PrivateIn(s, x) => {
                let obj = self.expr(*x, None)?;
                let name = self.get_name(*s, None);
                self.at(n);
                self.emit(Op::HasPrivate { to, obj, name });
            }
            Node::Await(x) => {
                let a = self.expr(*x, None)?;
                self.at(n);
                self.emit(Op::Await { to, a });
            }
            Node::Yield(x, star) => {
                let a = self.temp();
                match x {
                    Some(x) => {
                        self.expr(*x, Some(a))?;
                    }
                    None => self.emit(Op::Undef { to: a }),
                }
                self.at(n);
                if *star {
                    self.yield_star(a, to)?
                } else {
                    self.yield_(a, to)?
                }
            }
            Node::NewTarget => {
                self.get_name(atom::p_new_target, Some(to));
            }
            Node::ImportMeta => self.emit(Op::ImportMeta { to }),
            Node::ImportCall {
                spec,
                options,
                phase,
            } => {
                let a = self.temp();
                self.expr(*spec, Some(a))?;
                let o = self.temp();
                match options {
                    Some(x) => {
                        self.expr(*x, Some(o))?;
                    }
                    None => self.emit(Op::Undef { to: o }),
                }
                self.at(n);
                if phase.is_some() {
                    self.emit(Op::Hole { to: o });
                }
                self.emit(Op::ImportCall { to, a, opts: o });
            }
            _ => return err(self.pos, "Unexpected token"),
        }
        self.top = m;
        Ok(to)
    }
    /// An expression that takes the name of what it is assigned to, if it has none.
    fn named(&mut self, n: N, name: Option<Str>, dst: Option<R>) -> P<R> {
        let Some(name) = name else {
            return self.expr(n, dst);
        };
        let (ast, tree) = (self.ast.clone(), self.tree.clone());
        match &tree.nodes[n as usize] {
            Node::Function(i) if ast.funcs[*i as usize].name.is_none() => {
                let to = dst.unwrap_or_else(|| self.temp());
                self.at(n);
                self.closure_to(*i, Some(name), to);
                Ok(to)
            }
            Node::Paren(x) if self.is_anonymous(*x) => self.named(*x, Some(name), dst),
            Node::Class(c) if c.name.is_none() => {
                let to = dst.unwrap_or_else(|| self.temp());
                let m = self.top;
                self.class(n, c, Some(name), to)?;
                self.top = m;
                Ok(to)
            }
            _ => self.expr(n, dst),
        }
    }
    fn is_anonymous(&self, n: N) -> bool {
        match self.node(n) {
            Node::Function(i) => self.ast.funcs[*i as usize].name.is_none(),
            Node::Class(c) => c.name.is_none(),
            Node::Paren(x) => self.is_anonymous(*x),
            _ => false,
        }
    }
    /// Whether evaluating `n` can change a local variable: no, when it is this simple.
    fn harmless(&self, n: N) -> bool {
        match self.node(n) {
            Node::Num(_)
            | Node::Str(_)
            | Node::Ident(_)
            | Node::This
            | Node::Null
            | Node::Bool(_) => true,
            Node::Member { obj, .. } => matches!(self.node(*obj), Node::Ident(_) | Node::This),
            _ => false,
        }
    }
    /// An operand that has to keep its value while `next` is evaluated.
    fn operand(&mut self, n: N, next: N) -> P<R> {
        let mut x = n;
        while let Node::Paren(y) = self.node(x) {
            x = *y;
        }
        let safe = match self.node(x) {
            Node::Ident(s) => !self.find(*s).assigned || self.harmless(next),
            Node::This => self.harmless(next) || self.func.kind != FuncKind::DerivedCtor,
            _ => true,
        };
        if safe {
            return self.expr(n, None);
        }
        let r = self.temp();
        self.expr(n, Some(r))
    }
    fn binary(&mut self, n: N, to: R) -> P<()> {
        // The left side of a long sum, without recursion.
        let mut chain = vec![];
        let mut x = n;
        while let Node::Binary(op, a, b) = *self.node(x) {
            chain.push((x, op, a, b));
            x = a;
        }
        let m = self.top;
        let mut left = None;
        while let Some((node, op, a, b)) = chain.pop() {
            let last = chain.is_empty();
            if let Node::Num(f) = *self.node(b)
                && f.trunc() == f
                && f.abs() < 32000.0
                && !(f == 0.0 && f.is_sign_negative())
                && matches!(op, BinOp::Add | BinOp::Sub | BinOp::BitAnd)
            {
                let r = match left {
                    Some(r) => r,
                    None => self.expr(a, None)?,
                };
                self.pos = self.tree.pos[node as usize];
                let i = f as i16;
                let d = if last {
                    to
                } else {
                    self.top = m;
                    self.temp()
                };
                self.emit(match op {
                    BinOp::Add => Op::AddInt { to: d, a: r, i },
                    BinOp::BitAnd => Op::AndInt { to: d, a: r, i },
                    // Not the same for strings: `"5" - 1` is a number.
                    _ => Op::SubInt { to: d, a: r, i },
                });
                left = Some(d);
                continue;
            }
            let r = match left {
                Some(r) => r,
                None => self.operand(a, b)?,
            };
            let s = self.expr(b, None)?;
            self.at(node);
            let d = if last {
                to
            } else {
                self.top = m;
                self.temp()
            };
            self.emit(bin_op(op, d, r, s));
            left = Some(d);
        }
        self.top = m;
        Ok(())
    }
    /// Jumps to `l` if the truth of `n` is `want`.
    fn cond(&mut self, n: N, want: bool, l: Label) -> P<()> {
        self.deep()?;
        let m = self.top;
        if let Node::Binary(op, a, b) = *self.node(n)
            && matches!(
                op,
                BinOp::StrictEq | BinOp::StrictNe | BinOp::Eq | BinOp::Ne
            )
            && !self.wide
            && self.cond_literal(n, op, a, b, want, l)?
        {
            self.top = m;
            return Ok(());
        }
        match *self.node(n) {
            Node::Paren(x) => return self.cond(x, want, l),
            Node::Unary(UnOp::Not, x) => return self.cond(x, !want, l),
            Node::Bool(b) => {
                if b == want {
                    self.go(l);
                }
                return Ok(());
            }
            Node::Logical(op @ (LogOp::And | LogOp::Or), a, b) => {
                let stop = op == LogOp::Or;
                if stop == want {
                    self.cond(a, want, l)?;
                    self.cond(b, want, l)?;
                } else {
                    let skip = self.label();
                    self.cond(a, stop, skip)?;
                    self.cond(b, want, l)?;
                    self.bind(skip);
                }
                return Ok(());
            }
            Node::Binary(
                op @ (BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge
                | BinOp::StrictEq
                | BinOp::StrictNe),
                a,
                b,
            ) if !self.wide => {
                let ra = self.operand(a, b)?;
                let rb = self.expr(b, None)?;
                self.at(n);
                let (a, b, to) = (ra, rb, 0);
                self.jump(
                    l,
                    match (op, want) {
                        (BinOp::Lt, true) => Op::JumpLt { a, b, to },
                        (BinOp::Le, true) => Op::JumpLe { a, b, to },
                        (BinOp::Gt, true) => Op::JumpGt { a, b, to },
                        (BinOp::Ge, true) => Op::JumpGe { a, b, to },
                        (BinOp::Lt, false) => Op::JumpNotLt { a, b, to },
                        (BinOp::Le, false) => Op::JumpNotLe { a, b, to },
                        (BinOp::Gt, false) => Op::JumpNotGt { a, b, to },
                        (BinOp::Ge, false) => Op::JumpNotGe { a, b, to },
                        (BinOp::StrictEq, true) | (BinOp::StrictNe, false) => {
                            Op::JumpSame { a, b, to }
                        }
                        _ => Op::JumpNotSame { a, b, to },
                    },
                );
            }
            _ => {
                let a = self.expr(n, None)?;
                self.jump(
                    l,
                    if want {
                        Op::JumpTrue { a, to: 0 }
                    } else {
                        Op::JumpFalse { a, to: 0 }
                    },
                );
            }
        }
        self.top = m;
        Ok(())
    }
    /// `x === literal`, or `x == null`. False if it is not one of those.
    fn cond_literal(&mut self, n: N, op: BinOp, a: N, b: N, want: bool, l: Label) -> P<bool> {
        let (x, v) = match (self.literal(a), self.literal(b)) {
            (_, Some(v)) => (a, v),
            (Some(v), _) => (b, v),
            _ => return Ok(false),
        };
        let strict = matches!(op, BinOp::StrictEq | BinOp::StrictNe);
        if !strict && !v.is_nullish() {
            return Ok(false);
        }
        // `-0` is the same as `0`.
        let v = v.as_number().map_or(v, |f| Value::number(f + 0.0));
        let k = self.konst(v);
        if k > u16::MAX as u32 {
            return Ok(false);
        }
        let a = self.expr(x, None)?;
        self.at(n);
        let (k, same) = (k as u16, matches!(op, BinOp::StrictEq | BinOp::Eq) == want);
        self.jump(
            l,
            match (strict, same) {
                (true, true) if v.is_undefined() => Op::JumpUndef { a, to: 0 },
                (true, false) if v.is_undefined() => Op::JumpNotUndef { a, to: 0 },
                (true, true) => Op::JumpIs { a, k, to: 0 },
                (true, false) => Op::JumpIsNot { a, k, to: 0 },
                (false, true) => Op::JumpNull { a, to: 0 },
                (false, false) => Op::JumpNotNull { a, to: 0 },
            },
        );
        Ok(true)
    }
    fn template(&mut self, parts: &[(Option<Str>, Str)], exprs: &[N], to: R) -> P<()> {
        let first = parts.first().and_then(|p| p.0).unwrap_or(atom::empty);
        let acc = self.temp();
        self.load(first.into(), acc);
        for (i, &e) in exprs.iter().enumerate() {
            let m = self.top;
            let a = self.expr(e, None)?;
            let s = self.temp();
            self.at(e);
            self.emit(Op::ToStr { to: s, a });
            self.emit(Op::Add {
                to: acc,
                a: acc,
                b: s,
            });
            if let Some((Some(t), _)) = parts.get(i + 1)
                && *t != atom::empty
            {
                self.load((*t).into(), s);
                self.emit(Op::Add {
                    to: acc,
                    a: acc,
                    b: s,
                });
            }
            self.top = m;
        }
        self.mov(to, acc);
        Ok(())
    }
    fn array(&mut self, items: &[N], arr: R) -> P<()> {
        self.emit(Op::NewArray {
            to: arr,
            cap: items.len() as u32,
        });
        for &x in items {
            let m = self.top;
            match *self.node(x) {
                Node::Elision => self.emit(Op::PushHole { arr }),
                Node::Spread(y) => {
                    let v = self.expr(y, None)?;
                    self.at(y);
                    self.emit(Op::PushAll { arr, v });
                }
                _ => {
                    let v = self.expr(x, None)?;
                    self.emit(Op::Push { arr, v });
                }
            }
            self.top = m;
        }
        Ok(())
    }
    /// The arguments in consecutive registers from here, or in one array if there is some spread.
    fn args(&mut self, args: &[N]) -> P<Option<u16>> {
        if args.len() > 5000
            || args
                .iter()
                .any(|&a| matches!(self.node(a), Node::Spread(_)))
        {
            let arr = self.temp();
            self.array(args, arr)?;
            return Ok(None);
        }
        for &a in args {
            let r = self.temp();
            self.expr(a, Some(r))?;
        }
        Ok(Some(args.len() as u16))
    }
    /// The function of a call to `f`, and its `this` to `f + 1`.
    /// True if `this` is undefined, and has not been put there.
    fn callee(&mut self, n: N, f: R) -> P<bool> {
        let mut x = n;
        while let Node::Paren(y) = *self.node(x) {
            x = y;
        }
        match self.node(x).clone() {
            Node::Ident(s) if self.find(s).place == Place::Dynamic => {
                self.at(x);
                let k = self.ks(s);
                self.emit(Op::CallName { to: f, k });
            }
            Node::Chain(y) => {
                let (short, end) = (self.label(), self.label());
                self.link(y, f, Some(f + 1), short)?;
                self.go(end);
                self.bind(short);
                self.emit(Op::Undef { to: f });
                self.emit(Op::Undef { to: f + 1 });
                self.bind(end);
            }
            Node::Member { .. } | Node::Index { .. } | Node::Private { .. } => {
                let l = self.label();
                self.link(x, f, Some(f + 1), l)?;
                self.bind(l);
            }
            _ => {
                self.expr(n, Some(f))?;
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// A link of a chain of members and calls. `this`: where to leave the object, for a call. `short`: where to
    /// go when an optional link finds nothing.
    fn link(&mut self, n: N, to: R, this: Option<R>, short: Label) -> P<()> {
        self.deep()?;
        let m = self.top;
        match self.node(n).clone() {
            Node::Member {
                obj,
                prop,
                optional,
            } => {
                if let Node::Super = self.node(obj) {
                    let r = self.make_ref(n)?;
                    if let (Ref::Super(b, _), Some(t)) = (&r, this) {
                        self.mov(t, b + 1);
                    }
                    self.get_ref(&r, to);
                } else {
                    let o = self.link_object(obj, this, short)?;
                    if optional {
                        self.jump(short, Op::JumpNullish { a: o, to: 0 });
                    }
                    self.at(n);
                    self.get_prop(to, o, prop);
                }
            }
            Node::Index {
                obj,
                index,
                optional,
            } => {
                if let Node::Super = self.node(obj) {
                    let r = self.make_ref(n)?;
                    if let (Ref::Super(b, _), Some(t)) = (&r, this) {
                        self.mov(t, b + 1);
                    }
                    self.get_ref(&r, to);
                } else {
                    let mut o = self.link_object(obj, this, short)?;
                    if optional {
                        self.jump(short, Op::JumpNullish { a: o, to: 0 });
                    }
                    if this.is_none()
                        && !self.harmless(index)
                        && matches!(self.node(obj), Node::Ident(s) if self.find(*s).assigned)
                    {
                        let c = self.temp();
                        self.mov(c, o);
                        o = c;
                    }
                    let key = self.expr(index, None)?;
                    self.at(n);
                    self.emit(Op::GetElem { to, obj: o, key });
                }
            }
            Node::Private {
                obj,
                name,
                optional,
            } => {
                let o = self.link_object(obj, this, short)?;
                if optional {
                    self.jump(short, Op::JumpNullish { a: o, to: 0 });
                }
                let name = self.get_name(name, None);
                self.at(n);
                self.emit(Op::GetPrivate { to, obj: o, name });
            }
            Node::Call {
                callee,
                args,
                optional,
            } => {
                if let Node::Super = self.node(callee) {
                    self.super_call(n, &args, to)?;
                    self.top = m;
                    return Ok(());
                }
                let f = self.temp();
                self.temp();
                let mut no_this = false;
                match self.node(callee) {
                    Node::Call { .. } => {
                        self.link(callee, f, None, short)?;
                        no_this = true;
                    }
                    Node::Member { .. } | Node::Index { .. } | Node::Private { .. } => {
                        self.link(callee, f, Some(f + 1), short)?
                    }
                    _ => no_this = self.callee(callee, f)?,
                }
                if optional {
                    self.jump(short, Op::JumpNullish { a: f, to: 0 });
                }
                let count = self.args(&args)?;
                self.at(callee);
                let mut plain = callee;
                while let Node::Paren(x) = *self.node(plain) {
                    plain = x;
                }
                let eval = matches!(self.node(plain), Node::Ident(atom::eval)) && !optional;
                if no_this && (eval || count.is_none()) {
                    self.emit(Op::Undef { to: f + 1 });
                }
                match count {
                    Some(n) if eval => self.emit(Op::Eval { f, n, to }),
                    Some(n) => self.emit(Op::Call {
                        plain: no_this,
                        f,
                        n,
                        to,
                    }),
                    None if eval => self.emit(Op::EvalArray { f, to }),
                    None => self.emit(Op::CallArray { f, to }),
                }
                if let Some(t) = this {
                    self.emit(Op::Undef { to: t });
                }
            }
            _ => {
                self.expr(n, Some(to))?;
            }
        }
        self.top = m;
        Ok(())
    }
    fn link_object(&mut self, obj: N, this: Option<R>, short: Label) -> P<R> {
        let chained = matches!(
            self.node(obj),
            Node::Member { .. } | Node::Index { .. } | Node::Private { .. } | Node::Call { .. }
        );
        if !chained {
            return self.expr(obj, this);
        }
        let o = this.unwrap_or_else(|| self.temp());
        self.link(obj, o, None, short)?;
        Ok(o)
    }
    fn super_call(&mut self, n: N, args: &[N], to: R) -> P<()> {
        let f = self.temp();
        let (nt, arr) = (self.temp(), self.temp());
        let m = self.top;
        let c = self.get_name(atom::p_callee, None);
        self.emit(Op::SuperCtor { to: f, a: c });
        self.top = m;
        self.get_name(atom::p_new_target, Some(nt));
        self.array(args, arr)?;
        self.at(n);
        let r = self.temp();
        self.emit(Op::SuperCall { f, to: r });
        let f_this = self.find(atom::p_this);
        let old = self.temp();
        match f_this.place {
            Place::Reg(t) => {
                self.emit(Op::BindThis { this: t });
                self.mov(t, r);
            }
            Place::Env(up, at) => {
                self.emit(Op::GetEnv { to: old, up, at });
                self.emit(Op::BindThis { this: old });
                self.emit(Op::InitEnv { v: r, up, at });
            }
            _ => {
                let k = self.k16(atom::p_this);
                let kk = self.ks(atom::p_this);
                self.emit(Op::Resolve { to: old, k: kk });
                self.emit(Op::PutName { base: old, v: r, k });
            }
        }
        let c = self.get_name(atom::p_callee, None);
        self.emit(Op::InitFields { obj: r, f: c });
        self.mov(to, r);
        Ok(())
    }
    fn unary(&mut self, op: UnOp, x: N, to: R) -> P<()> {
        let pos = self.pos;
        match op {
            UnOp::Delete => return self.delete(x, to),
            UnOp::Typeof => {
                let mut y = x;
                while let Node::Paren(z) = *self.node(y) {
                    y = z;
                }
                if let Node::Ident(s) = *self.node(y) {
                    match self.find(s).place {
                        Place::Global => {
                            match self.ic(s) {
                                Some(ic) => self.emit(Op::TypeofGlobal { to, ic }),
                                None => return err(pos, "Function is too large"),
                            }
                            self.emit(Op::Typeof { to, a: to });
                            return Ok(());
                        }
                        Place::Dynamic => {
                            let k = self.ks(s);
                            self.emit(Op::TypeofName { to, k });
                            self.emit(Op::Typeof { to, a: to });
                            return Ok(());
                        }
                        _ => {}
                    }
                }
            }
            UnOp::Neg => {
                if let Node::Num(f) = *self.node(x) {
                    self.load(Value::number(-f), to);
                    return Ok(());
                }
            }
            _ => {}
        }
        let a = self.expr(x, None)?;
        self.pos = pos;
        self.emit(match op {
            UnOp::Neg => Op::Neg { to, a },
            UnOp::Plus => Op::ToNumber { to, a },
            UnOp::Not => Op::Not { to, a },
            UnOp::BitNot => Op::BitNot { to, a },
            UnOp::Typeof => Op::Typeof { to, a },
            _ => Op::Undef { to },
        });
        Ok(())
    }
    fn delete(&mut self, mut x: N, to: R) -> P<()> {
        while let Node::Paren(y) = *self.node(x) {
            x = y;
        }
        let pos = self.tree.pos[x as usize];
        match self.node(x).clone() {
            Node::Ident(s) => match self.find(s).place {
                Place::Global | Place::Dynamic => {
                    let k = self.ks(s);
                    self.emit(Op::DeleteName { to, k });
                }
                _ => self.load(Value::FALSE, to),
            },
            Node::Chain(y) => {
                let (short, end) = (self.label(), self.label());
                self.delete_link(y, to, short)?;
                self.go(end);
                self.bind(short);
                self.load(Value::TRUE, to);
                self.bind(end);
            }
            Node::Member { obj, .. } | Node::Index { obj, .. }
                if matches!(self.node(obj), Node::Super) =>
            {
                self.make_ref(x)?;
                self.pos = pos;
                self.emit(Op::ThrowError { type_: 2 });
            }
            Node::Member { .. } | Node::Index { .. } => {
                let l = self.label();
                self.delete_link(x, to, l)?;
                self.bind(l);
            }
            _ => {
                self.expr(x, None)?;
                self.load(Value::TRUE, to);
            }
        }
        Ok(())
    }
    fn delete_link(&mut self, n: N, to: R, short: Label) -> P<()> {
        let (obj, key, optional) = match *self.node(n) {
            Node::Member {
                obj,
                prop,
                optional,
            } => (obj, Err(prop), optional),
            Node::Index {
                obj,
                index,
                optional,
            } => (obj, Ok(index), optional),
            _ => {
                self.link(n, to, None, short)?;
                self.load(Value::TRUE, to);
                return Ok(());
            }
        };
        let o = self.temp();
        self.link(obj, o, None, short)?;
        if optional {
            self.jump(short, Op::JumpNullish { a: o, to: 0 });
        }
        let k = self.temp();
        match key {
            Ok(i) => {
                self.expr(i, Some(k))?;
            }
            Err(s) => self.load(s.into(), k),
        }
        self.at(n);
        self.emit(Op::Delete { to, obj: o, key: k });
        Ok(())
    }
    fn update(&mut self, inc: bool, prefix: bool, arg: N, to: R) -> P<()> {
        let unused = std::mem::take(&mut self.unused);
        let mut x = arg;
        while let Node::Paren(y) = *self.node(x) {
            x = y;
        }
        let step = |to: R, a: R| {
            if inc {
                Op::Inc { to, a }
            } else {
                Op::Dec { to, a }
            }
        };
        // `i++` on a local variable whose value nobody takes, or `++i`.
        if let Node::Ident(s) = *self.node(x)
            && let f = self.find(s)
            && let Place::Reg(r) = f.place
            && !matches!(f.kind, VarKind::Const | VarKind::FuncName)
        {
            if f.tdz {
                let k = self.ks(s);
                self.emit(Op::CheckInit { a: r, k });
            }
            if prefix {
                self.emit(step(r, r));
                if !unused {
                    self.mov(to, r);
                }
            } else {
                self.emit(Op::ToNumeric { to, a: r });
                // `i = i++` leaves the old value.
                if to != r {
                    self.emit(step(r, to));
                }
            }
            return Ok(());
        }
        let r = self.make_ref(x)?;
        let old = self.temp();
        self.get_ref(&r, old);
        self.at(x);
        self.emit(Op::ToNumeric { to: old, a: old });
        let new = self.temp();
        self.emit(step(new, old));
        self.set_ref(&r, new);
        if !unused {
            self.mov(to, if prefix { new } else { old });
        }
        Ok(())
    }
    /// Its result can go straight to the variable: nothing is written until the end.
    fn writes_last(&self, n: N) -> bool {
        match self.node(n) {
            Node::Paren(x) => self.writes_last(*x),
            Node::Num(_)
            | Node::Str(_)
            | Node::Null
            | Node::Bool(_)
            | Node::Ident(_)
            | Node::Binary(..)
            | Node::Function(_)
            | Node::Call { .. }
            | Node::Member { .. }
            | Node::Index { .. }
            | Node::New(..)
            | Node::Array(_)
            | Node::Object(_)
            | Node::Logical(..)
            | Node::Cond(..) => true,
            Node::Unary(op, _) => !matches!(op, UnOp::Typeof | UnOp::Delete),
            _ => false,
        }
    }
    fn assign(&mut self, n: N, op: AssignOp, target: N, v: N, dst: Option<R>, to: R) -> P<R> {
        let unused = std::mem::take(&mut self.unused);
        let mut t = target;
        while let Node::Paren(y) = *self.node(t) {
            t = y;
        }
        let m = self.top;
        let name = if t == target {
            self.target_name(t)
        } else {
            None
        };
        // To a local variable.
        if let Node::Ident(s) = *self.node(t)
            && let f = self.find(s)
            && let Place::Reg(r) = f.place
            && !f.tdz
            && !matches!(f.kind, VarKind::Const | VarKind::FuncName)
            && !matches!(op, AssignOp::Log(_))
            && r != 0
        {
            match op {
                // Inside a `try`, a half-done write could be seen; these write once, at the end.
                AssignOp::Plain if self.writes_last(v) => {
                    self.named(v, name, Some(r))?;
                }
                AssignOp::Plain => {
                    let x = self.named(v, name, None)?;
                    self.mov(r, x);
                }
                AssignOp::Bin(b) => {
                    if self.harmless(v) {
                        let x = self.expr(v, None)?;
                        self.at(n);
                        self.emit(bin_op(b, r, r, x));
                    } else {
                        let old = self.temp();
                        self.mov(old, r);
                        let x = self.expr(v, None)?;
                        self.at(n);
                        self.emit(bin_op(b, r, old, x));
                    }
                }
                AssignOp::Log(_) => {}
            }
            self.top = m;
            return Ok(match dst {
                _ if unused => to,
                Some(d) => {
                    self.mov(d, r);
                    d
                }
                None => {
                    // The variable may change again before the value is used.
                    self.mov(to, r);
                    to
                }
            });
        }
        if matches!(self.node(t), Node::ArrayPat(_) | Node::ObjectPat(_)) {
            let x = self.temp();
            self.expr(v, Some(x))?;
            self.pattern(t, x, false)?;
            self.mov(to, x);
            self.top = m;
            return Ok(to);
        }
        let plain = op == AssignOp::Plain;
        let r = self.make_ref_for(t, plain.then_some(v))?;
        match op {
            AssignOp::Plain => {
                let x = self.named(v, name, None)?;
                self.at(t);
                self.set_ref(&r, x);
                if !unused {
                    self.mov(to, x);
                }
            }
            AssignOp::Bin(b) => {
                let old = self.temp();
                self.get_ref(&r, old);
                let x = self.expr(v, None)?;
                self.at(n);
                let new = self.temp();
                self.emit(bin_op(b, new, old, x));
                self.at(t);
                self.set_ref(&r, new);
                if !unused {
                    self.mov(to, new);
                }
            }
            AssignOp::Log(l) => {
                let x = self.temp();
                self.get_ref(&r, x);
                let end = self.label();
                self.jump(
                    end,
                    match l {
                        LogOp::And => Op::JumpFalse { a: x, to: 0 },
                        LogOp::Or => Op::JumpTrue { a: x, to: 0 },
                        LogOp::Nullish => Op::JumpNotNullish { a: x, to: 0 },
                    },
                );
                self.named(v, name, Some(x))?;
                self.at(t);
                self.set_ref(&r, x);
                self.bind(end);
                self.mov(to, x);
            }
        }
        self.top = m;
        Ok(to)
    }
    fn object(&mut self, props: &[N], obj: R) -> P<()> {
        let room = props
            .iter()
            .filter(|&&p| matches!(self.node(p), Node::Prop { .. }))
            .count()
            .min(1000) as u16;
        self.emit(Op::NewObject { to: obj, room });
        for &p in props {
            let m = self.top;
            self.at(p);
            match *self.node(p) {
                Node::Spread(x) => {
                    let from = self.expr(x, None)?;
                    self.emit(Op::CopyProps {
                        to: obj,
                        from,
                        not: 0,
                    });
                }
                Node::Prop {
                    kind,
                    computed,
                    key,
                    value,
                } => {
                    let name = match *self.node(key) {
                        Node::Str(s) if !computed => Some(s),
                        _ => None,
                    };
                    if name == Some(atom::proto) && kind == PropKind::Init {
                        let v = self.expr(value, None)?;
                        self.emit(Op::InitProto { obj, v });
                        self.top = m;
                        continue;
                    }
                    let init = matches!(kind, PropKind::Init | PropKind::Shorthand);
                    if let (Some(s), true) = (name, init) {
                        let v = self.named(value, name, None)?;
                        match self.ic(s) {
                            Some(ic) => self.emit(Op::Init { obj, v, ic }),
                            None => {
                                let k = self.temp();
                                self.load(s.into(), k);
                                self.emit(Op::InitElem { obj, key: k, v });
                            }
                        }
                        self.top = m;
                        continue;
                    }
                    let k = self.temp();
                    self.expr(key, Some(k))?;
                    self.emit(Op::ToKey { to: k, a: k });
                    if init {
                        let v = self.temp();
                        self.expr(value, Some(v))?;
                        if self.is_anonymous(value) {
                            self.emit(Op::SetName {
                                f: v,
                                key: k,
                                prefix: 0,
                            });
                        }
                        self.emit(Op::InitElem { obj, key: k, v });
                    } else {
                        let f = self.temp();
                        self.expr(value, Some(f))?;
                        let prefix = match kind {
                            PropKind::Get => 1,
                            PropKind::Set => 2,
                            _ => 0,
                        };
                        self.emit(Op::SetName { f, key: k, prefix });
                        self.emit(Op::SetHome { f, home: obj });
                        match prefix {
                            0 => self.emit(Op::InitElem { obj, key: k, v: f }),
                            _ => self.emit(Op::InitAccessor {
                                obj,
                                key: k,
                                f,
                                flags: (prefix - 1) | 2,
                            }),
                        }
                    }
                }
                _ => {}
            }
            self.top = m;
        }
        Ok(())
    }
    fn class(&mut self, n: N, c: &Class, name: Option<Str>, to: R) -> P<()> {
        let (ast, tree) = (self.ast.clone(), self.tree.clone());
        let scope = tree.scope_of.get(&n).copied().unwrap_or(self.scope);
        let entered = self.enter(scope);
        let ctor = self.temp();
        let proto = self.temp();
        let (mut scope, mut inner) = (scope, None);
        if c.split {
            if let Some(p) = c.parent {
                self.expr(p, Some(ctor))?;
            }
            if let Some(&s) = c.constructor.and_then(|k| tree.scope_of.get(&k)) {
                inner = Some(self.enter(s));
                scope = s;
            }
        }
        for v in ast.scopes[scope as usize]
            .vars
            .iter()
            .filter(|v| v.kind == VarKind::Private)
        {
            let m = self.top;
            let r = self.temp();
            let k = self.ks(v.name);
            self.emit(Op::NewPrivate { to: r, k });
            self.init_name(v.name, r);
            self.top = m;
        }
        match c.parent {
            Some(_) if c.split => {}
            Some(p) => {
                self.expr(p, Some(ctor))?;
            }
            None => self.emit(Op::Hole { to: ctor }),
        }
        let Some(&Node::Function(fi)) = c.constructor.map(|k| self.node(k)) else {
            return err(self.pos, "Unexpected token");
        };
        let f = self.proto(fi, c.name.or(name).or(Some(atom::empty)));
        self.pos = c.start;
        self.emit(Op::Class { to: ctor, f });
        let has_fields = c.members.iter().any(|m| {
            !m.is_static
                && (m.kind == MemberKind::Field
                    || matches!(self.node(m.key), Node::PrivateName(_))
                        && m.kind != MemberKind::StaticBlock)
        });
        let fields = self.temp();
        if has_fields {
            self.emit(Op::NewArray {
                to: fields,
                cap: c.members.len() as u32 * 3,
            });
        }
        // Static fields and blocks wait until all the methods exist; their computed keys do not.
        let mut later = vec![];
        for mem in &c.members {
            let mut m = self.top;
            self.at(mem.key);
            let obj = if mem.is_static { ctor } else { proto };
            let private = match *self.node(mem.key) {
                Node::PrivateName(s) => Some(s),
                _ => None,
            };
            if mem.kind == MemberKind::Accessor {
                return err(self.pos, "Class accessors are not supported");
            }
            if mem.kind == MemberKind::StaticBlock {
                later.push((mem, 0));
                continue;
            }
            let k = self.temp();
            match private {
                Some(s) => {
                    self.get_name(s, Some(k));
                }
                None => {
                    self.expr(mem.key, Some(k))?;
                    self.emit(Op::ToKey { to: k, a: k });
                }
            }
            if mem.kind == MemberKind::Field {
                if mem.is_static {
                    later.push((mem, k));
                    // The key stays.
                    m = self.top;
                } else {
                    self.emit(Op::Push { arr: fields, v: k });
                    let v = self.temp();
                    let mut flags = 0;
                    match mem.value {
                        None => self.emit(Op::Undef { to: v }),
                        Some(f) => {
                            let constant = match *self.node(f) {
                                Node::Function(i) => self.ast.funcs[i as usize].constant,
                                _ => None,
                            };
                            match constant {
                                Some(x) => self.load(x, v),
                                None => {
                                    self.expr(f, Some(v))?;
                                    self.emit(Op::SetHome { f: v, home: obj });
                                    flags = 1 | (self.nameless_field(f) as i32) << 1;
                                }
                            }
                        }
                    }
                    self.emit(Op::Push { arr: fields, v });
                    self.emit(Op::Int { to: v, i: flags });
                    self.emit(Op::Push { arr: fields, v });
                }
                self.top = m;
                continue;
            }
            let f = self.temp();
            self.expr(mem.value.unwrap_or(0), Some(f))?;
            let prefix = match mem.kind {
                MemberKind::Get => 1,
                MemberKind::Set => 2,
                _ => 0,
            };
            self.emit(Op::SetName { f, key: k, prefix });
            self.emit(Op::SetHome { f, home: obj });
            match private {
                Some(_) if mem.is_static => self.emit(Op::InitPrivate {
                    obj,
                    name: k,
                    v: f,
                    kind: prefix + 1,
                }),
                Some(_) => {
                    self.emit(Op::Push { arr: fields, v: k });
                    self.emit(Op::Push { arr: fields, v: f });
                    self.emit(Op::Int {
                        to: f,
                        i: 4 << prefix,
                    });
                    self.emit(Op::Push { arr: fields, v: f });
                }
                None if prefix == 0 => self.emit(Op::InitMethod { obj, key: k, v: f }),
                None => self.emit(Op::InitAccessor {
                    obj,
                    key: k,
                    f,
                    flags: prefix - 1,
                }),
            }
            self.top = m;
        }
        if has_fields {
            self.emit(Op::SetFields {
                class: ctor,
                f: fields,
            });
        }
        if let Some(s) = c.name {
            self.init_name(s, ctor);
        }
        for (mem, k) in later {
            let m = self.top;
            self.at(mem.key);
            let f = self.temp();
            let this = self.temp();
            match mem.value {
                Some(v) => {
                    self.expr(v, Some(f))?;
                    self.emit(Op::SetHome { f, home: ctor });
                    self.mov(this, ctor);
                    self.emit(Op::Call {
                        plain: false,
                        f,
                        n: 0,
                        to: f,
                    });
                    if mem.kind == MemberKind::Field && self.nameless_field(v) {
                        self.emit(Op::SetName {
                            f,
                            key: k,
                            prefix: 0,
                        });
                    }
                }
                None => self.emit(Op::Undef { to: f }),
            }
            if mem.kind == MemberKind::Field {
                match *self.node(mem.key) {
                    Node::PrivateName(_) => self.emit(Op::InitPrivate {
                        obj: ctor,
                        name: k,
                        v: f,
                        kind: 0,
                    }),
                    _ => self.emit(Op::InitElem {
                        obj: ctor,
                        key: k,
                        v: f,
                    }),
                }
            }
            self.top = m;
        }
        if let Some(e) = inner {
            self.leave(e);
        }
        self.leave(entered);
        self.mov(to, ctor);
        Ok(())
    }
    /// The value of a field is a function or a class without a name, which takes that of the field.
    fn nameless_field(&self, f: N) -> bool {
        match self.node(f) {
            Node::Function(i) => self.ast.funcs[*i as usize].anonymous,
            _ => self.is_anonymous(f),
        }
    }
    fn literal(&self, n: N) -> Option<Value> {
        Some(match *self.node(n) {
            Node::Num(f) => Value::number(f),
            Node::Str(s) => s.into(),
            Node::Null => Value::NULL,
            Node::Bool(b) => Value::bool(b),
            Node::Unary(UnOp::Void, x) if matches!(self.node(x), Node::Num(_)) => Value::UNDEFINED,
            Node::Unary(UnOp::Neg, x) => match self.node(x) {
                Node::Num(f) => Value::number(-f),
                _ => return None,
            },
            Node::Ident(s @ atom::undefined) if self.find(s).place == Place::Global => {
                Value::UNDEFINED
            }
            Node::Paren(x) => return self.literal(x),
            _ => return None,
        })
    }

    // --- Generators.
    fn yield_(&mut self, a: R, to: R) -> P<()> {
        let is_async = self.func.is_async;
        if is_async {
            self.emit(Op::Await { to: a, a });
        }
        let mode = self.temp();
        let v = self.temp();
        self.emit(Op::Yield { to: v, a, mode });
        let on = self.label();
        self.near(
            on,
            Op::JumpIf {
                a: mode,
                i: 0,
                to: 0,
            },
        );
        if is_async {
            self.emit(Op::Await { to: v, a: v });
        }
        self.exit(Exit::Return(v));
        self.bind(on);
        self.mov(to, v);
        Ok(())
    }
    fn yield_star(&mut self, a: R, to: R) -> P<()> {
        let is_async = self.func.is_async;
        let it = self.temp();
        self.temp();
        let (got, mode, res) = (self.temp(), self.temp(), self.temp());
        let f = self.temp();
        let (this, arg) = (self.temp(), self.temp());
        self.emit(Op::GetIter {
            to: it,
            a,
            is_async,
        });
        self.emit(Op::Undef { to: got });
        self.emit(Op::Int { to: mode, i: 0 });
        let again = self.here();
        let (throws, returns, check, end) =
            (self.label(), self.label(), self.label(), self.label());
        self.near(
            throws,
            Op::JumpIf {
                a: mode,
                i: 1,
                to: 0,
            },
        );
        self.near(
            returns,
            Op::JumpIf {
                a: mode,
                i: 2,
                to: 0,
            },
        );
        self.emit(Op::NextRaw {
            to: res,
            it,
            v: got,
        });
        if is_async {
            self.emit(Op::Await { to: res, a: res });
        }
        self.bind(check);
        self.emit(Op::CheckIterResult { a: res });
        self.get_prop(f, res, atom::done);
        self.jump(end, Op::JumpTrue { a: f, to: 0 });
        if is_async {
            self.get_prop(res, res, atom::value);
        }
        self.emit(Op::YieldStar {
            to: got,
            a: res,
            mode,
        });
        self.go(again);

        self.bind(throws);
        let k = self.k16(atom::throw);
        self.emit(Op::IterMethod { to: f, it, k });
        let missing = self.label();
        self.jump(missing, Op::JumpUndef { a: f, to: 0 });
        self.mov(this, it);
        self.mov(arg, got);
        self.emit(Op::Call {
            plain: false,
            f,
            n: 1,
            to: res,
        });
        if is_async {
            self.emit(Op::Await { to: res, a: res });
        }
        self.go(check);
        self.bind(missing);
        if is_async {
            self.async_close(it, true);
        } else {
            self.emit(Op::CloseIter { it, quiet: false });
        }
        self.emit(Op::ThrowError { type_: 3 });

        self.bind(returns);
        if is_async {
            // A promise that fails while returning is thrown inside, not returned.
            let start = self.ops.len() as u32;
            self.emit(Op::Await { to: got, a: got });
            let on = self.label();
            self.go(on);
            self.protect(start, start + 1, &[], got);
            self.go(throws);
            self.bind(on);
        }
        let k = self.k16(atom::return_);
        self.emit(Op::IterMethod { to: f, it, k });
        let missing = self.label();
        self.jump(missing, Op::JumpUndef { a: f, to: 0 });
        self.mov(this, it);
        self.mov(arg, got);
        self.emit(Op::Call {
            plain: false,
            f,
            n: 1,
            to: res,
        });
        if is_async {
            self.emit(Op::Await { to: res, a: res });
        }
        self.emit(Op::CheckIterResult { a: res });
        self.get_prop(f, res, atom::done);
        let on = self.label();
        self.jump(on, Op::JumpTrue { a: f, to: 0 });
        if is_async {
            self.get_prop(res, res, atom::value);
        }
        self.emit(Op::YieldStar {
            to: got,
            a: res,
            mode,
        });
        self.go(again);
        self.bind(on);
        self.get_prop(got, res, atom::value);
        self.exit(Exit::Return(got));
        self.bind(missing);
        if is_async {
            self.emit(Op::Await { to: got, a: got });
        }
        self.exit(Exit::Return(got));
        self.bind(end);
        self.get_prop(to, res, atom::value);
        Ok(())
    }
    /// Calls `return` of an async iterator and waits for it.
    fn async_close(&mut self, it: R, check: bool) {
        let m = self.top;
        let f = self.temp();
        let this = self.temp();
        let skip = self.label();
        self.jump(skip, Op::JumpUndef { a: it, to: 0 });
        let k = self.k16(atom::return_);
        self.emit(Op::IterMethod { to: f, it, k });
        self.mov(this, it);
        self.emit(Op::Undef { to: it });
        self.jump(skip, Op::JumpUndef { a: f, to: 0 });
        self.emit(Op::Call {
            plain: false,
            f,
            n: 0,
            to: f,
        });
        self.emit(Op::Await { to: f, a: f });
        if check {
            self.emit(Op::CheckIterResult { a: f });
        }
        self.bind(skip);
        self.top = m;
    }

    // --- Leaving.
    /// Goes to a target outside, doing on the way what each construct asks for.
    fn exit(&mut self, e: Exit) {
        let mut i = self.ctl.len();
        // The constructs already left, where what comes now is not protected by them.
        let mut left: Vec<(usize, u32)> = vec![];
        while i > 0 {
            i -= 1;
            let here = self.ops.len() as u32;
            match &mut self.ctl[i] {
                Ctl::Env => self.emit(Op::PopEnv),
                Ctl::Target { brk, cont, .. } => {
                    if e == Exit::Break(*brk) || cont.is_some_and(|c| e == Exit::Continue(c)) {
                        break;
                    }
                }
                Ctl::Iter { it, .. } => {
                    let it = *it;
                    left.push((i, here));
                    self.emit(Op::CloseIter { it, quiet: false });
                }
                Ctl::AsyncIter { it, .. } => {
                    let it = *it;
                    left.push((i, here));
                    self.async_close(it, true);
                }
                Ctl::Try { .. } => left.push((i, here)),
                Ctl::Finally {
                    kind,
                    val,
                    start,
                    exits,
                    ..
                } => {
                    let (kind, val, start) = (*kind, *val, *start);
                    let carried = if let Exit::Return(r) = e {
                        Some(r)
                    } else {
                        None
                    };
                    let e = if carried.is_some() {
                        Exit::Return(val)
                    } else {
                        e
                    };
                    let k = exits.iter().position(|x| *x == e).unwrap_or_else(|| {
                        exits.push(e);
                        exits.len() - 1
                    });
                    if let Some(r) = carried {
                        self.mov(val, r);
                    }
                    self.emit(Op::Int {
                        to: kind,
                        i: k as i32 + 1,
                    });
                    self.go(start);
                    self.close_gaps(left);
                    return;
                }
            }
        }
        match e {
            Exit::Break(l) | Exit::Continue(l) => self.go(l),
            Exit::Return(r) => {
                if self.func.kind == FuncKind::DerivedCtor {
                    let known = self.find(atom::p_this);
                    let m = self.top;
                    let t = self.temp();
                    match known.place {
                        Place::Env(up, at) => self.emit(Op::GetEnv {
                            to: t,
                            up: up - self.env_depth(),
                            at,
                        }),
                        _ => self.mov(t, 0),
                    }
                    self.emit(Op::CtorReturn { a: r, this: t });
                    self.top = m;
                } else {
                    self.emit(Op::Return { a: r });
                }
            }
        }
        self.close_gaps(left);
    }
    /// How many environments of blocks have been left when returning from here.
    fn env_depth(&self) -> u16 {
        self.ctl.iter().filter(|c| matches!(c, Ctl::Env)).count() as u16
    }
    fn close_gaps(&mut self, left: Vec<(usize, u32)>) {
        let here = self.ops.len() as u32;
        for (i, from) in left {
            if let Ctl::Iter { gaps, .. }
            | Ctl::AsyncIter { gaps, .. }
            | Ctl::Try { gaps }
            | Ctl::Finally { gaps, .. } = &mut self.ctl[i]
            {
                gaps.push((from, here));
            }
        }
    }
    fn target(&self, label: Option<Str>, is_continue: bool) -> Option<Exit> {
        self.ctl.iter().rev().find_map(|c| {
            let Ctl::Target {
                labels,
                brk,
                cont,
                plain,
            } = c
            else {
                return None;
            };
            let hit = match label {
                Some(l) => labels.contains(&l),
                None => *plain && (!is_continue || cont.is_some()),
            };
            // The inner half of a `for of` only knows how to continue.
            if !hit || !is_continue && *brk == usize::MAX {
                return None;
            }
            if is_continue {
                cont.map(Exit::Continue)
            } else {
                Some(Exit::Break(*brk))
            }
        })
    }
    /// `body`, and then `fin` however it ends. `fin` receives the registers with what happened: 0 nothing, -1 an
    /// exception, more a jump.
    fn finally(
        &mut self,
        body: impl FnOnce(&mut Self) -> P<()>,
        fin: impl FnOnce(&mut Self, R, R) -> P<()>,
    ) -> P<()> {
        let (kind, val, env) = (self.temp(), self.temp(), self.temp());
        self.emit(Op::SaveEnv { to: env });
        self.emit(Op::Undef { to: val });
        let start = self.label();
        self.ctl.push(Ctl::Finally {
            kind,
            val,
            start,
            exits: vec![],
            gaps: vec![],
        });
        let from = self.ops.len() as u32;
        body(self)?;
        self.emit(Op::Int { to: kind, i: 0 });
        let end = self.ops.len() as u32;
        let Some(Ctl::Finally { exits, gaps, .. }) = self.ctl.pop() else {
            return Ok(());
        };
        self.go(start);
        self.protect(from, end, &gaps, val);
        self.emit(Op::Int { to: kind, i: -1 });
        self.bind(start);
        self.emit(Op::LoadEnv { from: env });
        let done = self.completion;
        let keep = done.map(|r| {
            let k = self.temp();
            self.mov(k, r);
            k
        });
        fin(self, kind, val)?;
        if let (Some(r), Some(k)) = (done, keep) {
            self.mov(r, k);
        }
        let over = self.label();
        self.near(
            over,
            Op::JumpIf {
                a: kind,
                i: 0,
                to: 0,
            },
        );
        for (i, e) in exits.into_iter().enumerate() {
            let next = self.label();
            let hit = self.label();
            self.near(
                hit,
                Op::JumpIf {
                    a: kind,
                    i: i as i16 + 1,
                    to: 0,
                },
            );
            self.go(next);
            self.bind(hit);
            self.exit(e);
            self.bind(next);
        }
        self.emit(Op::Throw { a: val });
        self.bind(over);
        Ok(())
    }
    /// Runs `body`, and the disposals if the scope declares something with `using`.
    fn with_using(&mut self, scope: u32, body: impl FnOnce(&mut Self) -> P<()>) -> P<()> {
        let ast = self.ast.clone();
        let Some(i) = ast.scopes[scope as usize].find(atom::p_stack) else {
            return body(self);
        };
        let list = self.regs.get(&(scope, i)).copied().unwrap_or(0);
        let is_async = self.func.is_async;
        self.emit(Op::Undef { to: list });
        self.finally(body, |c, kind, v| {
            let (r, e, env) = (c.temp(), c.temp(), c.temp());
            c.emit(Op::SaveEnv { to: env });
            let (again, end) = (c.here(), c.label());
            let from = c.ops.len() as u32;
            c.near(
                end,
                Op::DisposeNext {
                    list,
                    to: r,
                    jump: 0,
                },
            );
            if is_async {
                let on = c.label();
                c.jump(on, Op::JumpUndef { a: r, to: 0 });
                c.emit(Op::Await { to: r, a: r });
                c.bind(on);
            }
            c.go(again);
            let to = c.ops.len() as u32;
            c.protect(from, to, &[], e);
            c.emit(Op::LoadEnv { from: env });
            c.emit(Op::DisposeError { kind, v, err: e });
            c.go(again);
            c.bind(end);
            Ok(())
        })
    }

    // --- Statements.
    fn clear_completion(&mut self) {
        if let Some(to) = self.completion {
            self.emit(Op::Undef { to });
        }
    }
    fn block(&mut self, n: N, body: &[N]) -> P<()> {
        let Some(&s) = self.tree.clone().scope_of.get(&n) else {
            return body.iter().try_for_each(|&x| self.stmt(x));
        };
        let m = self.top;
        let e = self.enter(s);
        self.hoist(body)?;
        self.with_using(s, |c| body.iter().try_for_each(|&x| c.stmt(x)))?;
        self.leave(e);
        self.top = m;
        Ok(())
    }
    fn stmt(&mut self, n: N) -> P<()> {
        self.deep()?;
        self.at(n);
        let m = self.top;
        let labels = std::mem::take(&mut self.pending_labels);
        let tree = self.tree.clone();
        match &tree.nodes[n as usize] {
            Node::Expr(x) => match self.completion {
                Some(r) => {
                    self.expr(*x, Some(r))?;
                }
                None => {
                    self.effect(*x)?;
                }
            },
            Node::Var(kind, list) => self.var(*kind, list)?,
            Node::Block(v) => self.block(n, v)?,
            Node::FuncDecl(i) => {
                if self.tree.hoisted.contains_key(&n)
                    && let Some(name) = self.ast.funcs[*i as usize].name
                {
                    self.copy_out(name);
                }
            }
            Node::ClassDecl(c) => {
                let r = self.temp();
                self.class(n, c, None, r)?;
                if let Some(s) = c.name {
                    self.init_name(s, r);
                }
            }
            Node::Export(d) => self.stmt(*d)?,
            Node::ExportDefault(x) => {
                let r = self.named(*x, Some(atom::default), None)?;
                self.init_name(atom::p_default, r);
            }
            Node::If(c, a, b) => {
                self.clear_completion();
                let (no, end) = (self.label(), self.label());
                self.cond(*c, false, no)?;
                self.stmt(*a)?;
                if let Some(b) = b {
                    self.go(end);
                    self.bind(no);
                    self.stmt(*b)?;
                } else {
                    self.bind(no);
                }
                self.bind(end);
            }
            Node::Labeled(s, x) => {
                let mut all = labels;
                all.push(*s);
                if matches!(
                    tree.nodes[*x as usize],
                    Node::For { .. }
                        | Node::ForIn { .. }
                        | Node::ForOf { .. }
                        | Node::While(..)
                        | Node::DoWhile(..)
                        | Node::Labeled(..)
                ) {
                    self.pending_labels = all;
                    self.stmt(*x)?;
                } else {
                    let end = self.label();
                    self.ctl.push(Ctl::Target {
                        labels: all,
                        brk: end,
                        cont: None,
                        plain: false,
                    });
                    self.stmt(*x)?;
                    self.ctl.pop();
                    self.bind(end);
                }
            }
            Node::While(c, body) => {
                self.clear_completion();
                let (cont, end, top) = (self.label(), self.label(), self.label());
                self.cond(*c, false, end)?;
                self.bind(top);
                self.ctl.push(Ctl::Target {
                    labels,
                    brk: end,
                    cont: Some(cont),
                    plain: true,
                });
                self.stmt(*body)?;
                self.ctl.pop();
                self.bind(cont);
                self.cond(*c, true, top)?;
                self.bind(end);
            }
            Node::DoWhile(body, c) => {
                self.clear_completion();
                let (cont, end) = (self.label(), self.label());
                let top = self.here();
                self.ctl.push(Ctl::Target {
                    labels,
                    brk: end,
                    cont: Some(cont),
                    plain: true,
                });
                self.stmt(*body)?;
                self.ctl.pop();
                self.bind(cont);
                self.cond(*c, true, top)?;
                self.bind(end);
            }
            Node::For {
                init,
                test,
                update,
                body,
            } => {
                self.clear_completion();
                let scope = tree.scope_of.get(&n).copied();
                let entered = scope.map(|s| self.enter(s));
                let run = |c: &mut Self| {
                    c.for_loop(
                        labels,
                        *init,
                        *test,
                        *update,
                        *body,
                        entered.is_some_and(|e| e.1),
                    )
                };
                match scope {
                    Some(s) => self.with_using(s, run)?,
                    None => run(self)?,
                }
                if let Some(e) = entered {
                    self.leave(e);
                }
            }
            Node::ForIn { left, right, body } => {
                self.clear_completion();
                self.for_in(n, labels, *left, *right, *body)?;
            }
            Node::ForOf {
                left,
                right,
                body,
                is_await,
            } => {
                self.clear_completion();
                self.for_of(n, labels, *left, *right, *body, *is_await)?;
            }
            Node::Break(l) => {
                if let Some(e) = self.target(*l, false) {
                    self.exit(e);
                }
            }
            Node::Continue(l) => {
                if let Some(e) = self.target(*l, true) {
                    self.exit(e);
                }
            }
            Node::Return(x) => {
                let simple = |c: &Ctl| matches!(c, Ctl::Target { .. } | Ctl::Env);
                if let Some(x) = x
                    && !(self.func.is_async && self.func.generator)
                    && self.ctl.iter().all(simple)
                {
                    // Nothing runs from here to the end: it can go straight from where it is.
                    let r = self.expr(*x, None)?;
                    self.exit(Exit::Return(r));
                    self.top = m;
                    return Ok(());
                }
                let r = self.temp();
                match x {
                    Some(x) => {
                        self.expr(*x, Some(r))?;
                        if self.func.is_async && self.func.generator {
                            self.at(n);
                            self.emit(Op::Await { to: r, a: r });
                        }
                    }
                    None => self.emit(Op::Undef { to: r }),
                }
                self.exit(Exit::Return(r));
            }
            Node::Throw(x) => {
                let a = self.expr(*x, None)?;
                self.at(n);
                self.emit(Op::Throw { a });
            }
            Node::Try {
                block,
                param,
                handler,
                finalizer,
            } => {
                self.clear_completion();
                match finalizer {
                    None => self.try_catch(*block, *param, *handler)?,
                    Some(f) => self.finally(
                        |c| match handler {
                            Some(_) => c.try_catch(*block, *param, *handler),
                            None => c.stmt(*block),
                        },
                        |c, _, _| {
                            c.clear_completion();
                            c.stmt(*f)
                        },
                    )?,
                }
            }
            Node::Switch(v, cases) => {
                self.clear_completion();
                let x = self.temp();
                self.expr(*v, Some(x))?;
                let entered = tree.scope_of.get(&n).map(|&s| self.enter(s));
                for (_, body) in cases {
                    self.hoist(body)?;
                }
                let end = self.label();
                let at: Vec<Label> = cases.iter().map(|_| self.label()).collect();
                let mut default = end;
                let list: Option<Vec<_>> = cases
                    .iter()
                    .zip(&at)
                    .filter_map(|(c, l)| c.0.map(|t| (t, *l)))
                    .map(|(t, l)| self.literal(t).map(|v| (v, l)))
                    .collect();
                let table = list.filter(|l| l.len() > 2);
                if let Some(list) = &table {
                    let mut seen = FxSet::default();
                    let mut table = vec![];
                    for &(v, l) in list {
                        // So that the text is not collected.
                        self.konst(v);
                        // `-0` is the same as `0`, and the first one of two that are equal is the good one.
                        let v = v.as_number().map_or(v, |f| Value::number(f + 0.0));
                        if seen.insert(v) {
                            table.push((v, l));
                        }
                    }
                    self.emit(Op::Switch {
                        a: x,
                        table: self.tables.len() as u32,
                    });
                    self.tables.push(table);
                }
                for (i, (test, _)) in cases.iter().enumerate() {
                    let m = self.top;
                    match test {
                        None => default = at[i],
                        Some(_) if table.is_some() => {}
                        Some(t) => {
                            let b = self.expr(*t, None)?;
                            self.near(at[i], Op::JumpSame { a: x, b, to: 0 });
                        }
                    }
                    self.top = m;
                }
                self.go(default);
                self.ctl.push(Ctl::Target {
                    labels,
                    brk: end,
                    cont: None,
                    plain: true,
                });
                for (i, (_, body)) in cases.iter().enumerate() {
                    self.bind(at[i]);
                    body.iter().try_for_each(|&s| self.stmt(s))?;
                }
                self.ctl.pop();
                self.bind(end);
                if let Some(e) = entered {
                    self.leave(e);
                }
            }
            Node::With(o, body) => {
                self.clear_completion();
                let obj = self.expr(*o, None)?;
                self.at(*o);
                self.emit(Op::PushWith { obj });
                let before = self.scope;
                self.scope = tree.scope_of.get(&n).copied().unwrap_or(before);
                self.ctl.push(Ctl::Env);
                self.stmt(*body)?;
                self.leave((before, true));
            }
            _ => {}
        }
        self.top = m;
        Ok(())
    }
    /// An expression whose value nobody wants.
    fn effect(&mut self, n: N) -> P<()> {
        self.deep()?;
        match *self.node(n) {
            Node::Paren(x) | Node::Unary(UnOp::Not | UnOp::Void, x) => self.effect(x),
            Node::Update { inc, arg, .. } => {
                self.at(n);
                let to = self.temp();
                self.unused = true;
                self.update(inc, true, arg, to)
            }
            Node::Assign(..) => {
                self.unused = true;
                self.expr(n, None).map(|_| ())
            }
            Node::Logical(op @ (LogOp::And | LogOp::Or), a, b) => {
                let end = self.label();
                self.cond(a, op == LogOp::Or, end)?;
                self.effect(b)?;
                self.bind(end);
                Ok(())
            }
            Node::Cond(c, a, b) => {
                let (no, end) = (self.label(), self.label());
                self.cond(c, false, no)?;
                self.effect(a)?;
                self.go(end);
                self.bind(no);
                self.effect(b)?;
                self.bind(end);
                Ok(())
            }
            _ => self.expr(n, None).map(|_| ()),
        }
    }
    /// Copies a function declared in a block to the variable of the function around.
    fn copy_out(&mut self, name: Str) {
        let m = self.top;
        let r = self.get_name(name, None);
        // From the scope outside of the block that declares it.
        let before = self.scope;
        let mut up = 0;
        while let Some(p) = self.ast.scopes[self.scope as usize].parent {
            let s = &self.ast.scopes[self.scope as usize];
            let here = s
                .find(name)
                .is_some_and(|i| s.vars[i as usize].kind == VarKind::Function);
            up += s.needs_env() as u16;
            self.scope = p;
            if here {
                break;
            }
        }
        // Past the parameter of a `catch` with the same name.
        loop {
            let s = &self.ast.scopes[self.scope as usize];
            let var = matches!(
                s.kind,
                ScopeKind::Function
                    | ScopeKind::Body
                    | ScopeKind::Global
                    | ScopeKind::Eval
                    | ScopeKind::Module
            );
            let Some(p) = s.parent.filter(|_| !var) else {
                break;
            };
            up += s.needs_env() as u16;
            self.scope = p;
        }
        match self.find(name).place {
            Place::Env(u, at) => self.emit(Op::SetEnv {
                v: r,
                up: up + u,
                at,
            }),
            Place::Reg(v) => self.mov(v, r),
            Place::Global => self.set_name(name, r),
            _ => {
                // Of the function where an `eval` runs: skip the environments of the blocks.
                let env = self.temp();
                self.emit(Op::SaveEnv { to: env });
                for _ in 0..up {
                    self.emit(Op::PopEnv);
                }
                let base = self.temp();
                let k = self.ks(name);
                self.emit(Op::Resolve { to: base, k });
                self.put_dynamic(name, base, r);
                self.emit(Op::LoadEnv { from: env });
            }
        }
        self.scope = before;
        self.top = m;
    }
    fn var(&mut self, kind: DeclKind, list: &[(N, Option<N>)]) -> P<()> {
        for &(t, init) in list {
            let m = self.top;
            self.at(t);
            let name = self.target_name(t);
            let Some(i) = init else {
                if kind != DeclKind::Var
                    && let Some(s) = name
                {
                    match self.find(s).place {
                        Place::Reg(to) => self.emit(Op::Undef { to }),
                        _ => {
                            let r = self.temp();
                            self.emit(Op::Undef { to: r });
                            self.init_name(s, r);
                        }
                    }
                }
                self.top = m;
                continue;
            };
            if let Some(s) = name {
                let f = self.find(s);
                if let Place::Reg(r) = f.place
                    && (!f.tdz && self.writes_last(i))
                    && !matches!(kind, DeclKind::Using | DeclKind::AwaitUsing)
                {
                    self.named(i, name, Some(r))?;
                } else if kind == DeclKind::Var && f.place == Place::Dynamic {
                    let r = self.make_ref(t)?;
                    let v = self.named(i, name, None)?;
                    self.at(t);
                    self.set_ref(&r, v);
                } else {
                    let v = self.named(i, name, None)?;
                    self.at(t);
                    if let DeclKind::Using | DeclKind::AwaitUsing = kind {
                        let list = self.get_name(atom::p_stack, None);
                        self.emit(Op::Using {
                            list,
                            v,
                            is_async: kind == DeclKind::AwaitUsing,
                        });
                    }
                    if kind == DeclKind::Var {
                        self.set_name(s, v)
                    } else {
                        self.init_name(s, v)
                    }
                }
            } else {
                let v = self.expr(i, None)?;
                self.pattern(t, v, kind != DeclKind::Var)?;
            }
            self.top = m;
        }
        Ok(())
    }
    fn for_loop(
        &mut self,
        labels: Vec<Str>,
        init: Option<N>,
        test: Option<N>,
        update: Option<N>,
        body: N,
        copies: bool,
    ) -> P<()> {
        let m = self.top;
        if let Some(i) = init {
            match self.node(i).clone() {
                Node::Var(k, list) => self.var(k, &list)?,
                _ => self.effect(i)?,
            }
            self.top = m;
        }
        let (cont, end, top) = (self.label(), self.label(), self.label());
        if copies {
            self.emit(Op::CopyEnv);
        }
        if let Some(t) = test {
            self.cond(t, false, end)?;
        }
        self.bind(top);
        self.ctl.push(Ctl::Target {
            labels,
            brk: end,
            cont: Some(cont),
            plain: true,
        });
        self.stmt(body)?;
        self.ctl.pop();
        self.bind(cont);
        if copies {
            self.emit(Op::CopyEnv);
        }
        if let Some(u) = update {
            self.effect(u)?;
            self.top = m;
        }
        match test {
            Some(t) => self.cond(t, true, top)?,
            None => self.go(top),
        }
        self.bind(end);
        Ok(())
    }
    /// Evaluates what a `for` goes over, with the names of its declaration in sight but without value.
    fn for_right(&mut self, n: N, right: N) -> P<R> {
        let r = self.temp();
        let Some(&s) = self.tree.clone().scope_of.get(&n) else {
            self.expr(right, Some(r))?;
            return Ok(r);
        };
        let e = self.enter(s);
        self.expr(right, Some(r))?;
        self.leave(e);
        // Each turn has its own.
        let vars = self.ast.scopes[s as usize].vars.len() as u32;
        for i in 0..vars {
            self.regs.remove(&(s, i));
        }
        Ok(r)
    }
    /// The body of a `for` over something, with `v` as the value of this turn.
    fn for_turn(&mut self, n: N, left: N, v: R, body: N) -> P<()> {
        let tree = self.tree.clone();
        let scope = tree.scope_of.get(&n).copied();
        let entered = scope.map(|s| self.enter(s));
        let turn = |c: &mut Self| -> P<()> {
            c.at(left);
            match &tree.nodes[left as usize] {
                Node::Var(k, list) => {
                    if let DeclKind::Using | DeclKind::AwaitUsing = k {
                        let list = c.get_name(atom::p_stack, None);
                        c.emit(Op::Using {
                            list,
                            v,
                            is_async: *k == DeclKind::AwaitUsing,
                        });
                    }
                    if *k == DeclKind::Var {
                        c.assign_to(list[0].0, v)?
                    } else {
                        c.pattern(list[0].0, v, true)?
                    }
                }
                _ => c.assign_to(left, v)?,
            }
            c.stmt(body)
        };
        match scope {
            Some(s) => self.with_using(s, turn)?,
            None => turn(self)?,
        }
        if let Some(e) = entered {
            self.leave(e);
        }
        Ok(())
    }
    fn assign_to(&mut self, t: N, v: R) -> P<()> {
        let m = self.top;
        match self.node(t) {
            Node::Ident(s) => {
                let s = *s;
                self.set_name(s, v)
            }
            _ => self.pattern(t, v, false)?,
        }
        self.top = m;
        Ok(())
    }
    fn for_in(&mut self, n: N, labels: Vec<Str>, left: N, right: N, body: N) -> P<()> {
        if let Node::Var(DeclKind::Var, list) = self.node(left).clone()
            && list[0].1.is_some()
        {
            self.var(DeclKind::Var, &list)?;
        }
        let it = self.for_right(n, right)?;
        self.at(right);
        self.emit(Op::ForIn { to: it, a: it });
        let v = self.temp();
        let (cont, end) = (self.here(), self.label());
        self.near(end, Op::ForInNext { to: v, it, jump: 0 });
        self.ctl.push(Ctl::Target {
            labels,
            brk: end,
            cont: Some(cont),
            plain: true,
        });
        self.for_turn(n, left, v, body)?;
        self.ctl.pop();
        self.go(cont);
        self.bind(end);
        Ok(())
    }
    fn for_of(
        &mut self,
        n: N,
        labels: Vec<Str>,
        left: N,
        right: N,
        body: N,
        is_await: bool,
    ) -> P<()> {
        let it = self.temp();
        self.temp();
        let env = self.temp();
        let v = self.temp();
        self.emit(Op::SaveEnv { to: env });
        let m = self.top;
        let r = self.for_right(n, right)?;
        self.at(right);
        self.emit(Op::GetIter {
            to: it,
            a: r,
            is_async: is_await,
        });
        self.top = m;
        let (cont, end) = (self.here(), self.label());
        if is_await {
            let done = self.temp();
            let got = self.temp();
            // Nothing: `next()` is called without arguments.
            self.emit(Op::Hole { to: got });
            self.emit(Op::NextRaw { to: v, it, v: got });
            self.emit(Op::Await { to: v, a: v });
            self.emit(Op::CheckIterResult { a: v });
            self.get_prop(done, v, atom::done);
            self.jump(end, Op::JumpTrue { a: done, to: 0 });
            self.get_prop(v, v, atom::value);
            self.top = m;
        } else {
            self.near(end, Op::Next { to: v, it, jump: 0 });
        }
        let start = self.ops.len() as u32;
        self.ctl.push(Ctl::Target {
            labels,
            brk: end,
            cont: None,
            plain: true,
        });
        self.ctl.push(if is_await {
            Ctl::AsyncIter { it, gaps: vec![] }
        } else {
            Ctl::Iter { it, gaps: vec![] }
        });
        // `continue` stays inside the iterator, `break` leaves it.
        let Some(Ctl::Target { labels, .. }) = self.ctl.get(self.ctl.len() - 2) else {
            return Ok(());
        };
        let labels = labels.clone();
        self.ctl.push(Ctl::Target {
            labels,
            brk: usize::MAX,
            cont: Some(cont),
            plain: true,
        });
        self.for_turn(n, left, v, body)?;
        self.ctl.pop();
        let c = self.ctl.pop();
        self.ctl.pop();
        self.go(cont);
        let stop = self.ops.len() as u32;
        match c {
            Some(Ctl::Iter { gaps, .. }) => self.close_on_error(it, env, start, stop, gaps),
            Some(Ctl::AsyncIter { gaps, .. }) => {
                let e = self.temp();
                self.protect(start, stop, &gaps, e);
                self.emit(Op::LoadEnv { from: env });
                let from = self.ops.len() as u32;
                self.async_close(it, false);
                let to = self.ops.len() as u32;
                self.emit(Op::Throw { a: e });
                let other = self.temp();
                self.protect(from, to, &[], other);
                self.emit(Op::Throw { a: e });
            }
            _ => {}
        }
        self.bind(end);
        Ok(())
    }
    fn try_catch(&mut self, block: N, param: Option<N>, handler: Option<N>) -> P<()> {
        let env = self.temp();
        self.emit(Op::SaveEnv { to: env });
        let from = self.ops.len() as u32;
        self.ctl.push(Ctl::Try { gaps: vec![] });
        self.stmt(block)?;
        let to = self.ops.len() as u32;
        let Some(Ctl::Try { gaps }) = self.ctl.pop() else {
            return Ok(());
        };
        let end = self.label();
        self.go(end);
        let e = self.temp();
        self.protect(from, to, &gaps, e);
        self.emit(Op::LoadEnv { from: env });
        self.clear_completion();
        let h = handler.unwrap_or(0);
        match param {
            Some(p) => {
                let s = self.tree.scope_of.get(&h).copied().unwrap_or(self.scope);
                let entered = self.enter(s);
                self.pattern(p, e, true)?;
                if let Node::Block(v) = self.node(h).clone() {
                    self.block(p, &v)?;
                }
                self.leave(entered);
            }
            None => self.stmt(h)?,
        }
        self.bind(end);
        Ok(())
    }
}

fn bin_op(op: BinOp, to: R, a: R, b: R) -> Op {
    match op {
        BinOp::Add => Op::Add { to, a, b },
        BinOp::Sub => Op::Sub { to, a, b },
        BinOp::Mul => Op::Mul { to, a, b },
        BinOp::Div => Op::Div { to, a, b },
        BinOp::Mod => Op::Mod { to, a, b },
        BinOp::Exp => Op::Exp { to, a, b },
        BinOp::BitAnd => Op::BitAnd { to, a, b },
        BinOp::BitOr => Op::BitOr { to, a, b },
        BinOp::BitXor => Op::BitXor { to, a, b },
        BinOp::Shl => Op::Shl { to, a, b },
        BinOp::Shr => Op::Shr { to, a, b },
        BinOp::Ushr => Op::Ushr { to, a, b },
        BinOp::Eq => Op::Eq { to, a, b },
        BinOp::Ne => Op::Ne { to, a, b },
        BinOp::StrictEq => Op::StrictEq { to, a, b },
        BinOp::StrictNe => Op::StrictNe { to, a, b },
        BinOp::Lt => Op::Lt { to, a, b },
        BinOp::Le => Op::Le { to, a, b },
        BinOp::Gt => Op::Gt { to, a, b },
        BinOp::Ge => Op::Ge { to, a, b },
        BinOp::In => Op::In { to, a, b },
        BinOp::InstanceOf => Op::InstanceOf { to, a, b },
    }
}
