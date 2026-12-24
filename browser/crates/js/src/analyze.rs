//! Scopes: which name is which binding, and which ones inner functions capture.
//!
//! One pass over the tree, in the order of evaluation. Each scope gathers the names that are used and not found
//! in it; on closing, those that it declares are settled and the rest go to the scope around.
use crate::ast::*;
use crate::atoms::atom;
use crate::cx::Cx;
use crate::heap::{FxMap, FxSet};
use crate::lexer::{P, SynErr, err};
use crate::parser::Outer;
use crate::value::Str;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarKind {
    Var,
    Let,
    Const,
    Class,
    Function,
    Param,
    /// The only name of a `catch`, which a `var` may repeat.
    Catch,
    /// The name of a function expression inside itself: assigning to it does nothing in sloppy code.
    FuncName,
    /// The index in the imports of the module.
    Import(u32),
    Private,
    /// `this`, `arguments` and the like.
    Pseudo,
}
impl VarKind {
    pub fn is_lexical(self) -> bool {
        matches!(
            self,
            VarKind::Let | VarKind::Const | VarKind::Class | VarKind::Import(_)
        )
    }
}

#[derive(Clone, Debug)]
pub struct Var {
    pub name: Str,
    pub kind: VarKind,
    /// It lives in the environment, at `slot`.
    pub captured: bool,
    pub slot: u32,
    /// Somebody may look before it has a value.
    pub tdz: bool,
    pub assigned: bool,
    /// The moment from which it has a value.
    live: u32,
    /// A plain function of a block, which another one may replace in sloppy code.
    plain: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopeKind {
    /// Its variables are properties of the global object.
    Global,
    Module,
    /// The top of a sloppy `eval`: its `var` go to the function around.
    Eval,
    Function,
    /// The body of a function whose parameters have expressions.
    Body,
    Block,
    Switch,
    Catch,
    Class,
    With,
}

#[derive(Clone, Copy, Debug)]
struct Use {
    time: u32,
    pos: u32,
    crossed: bool,
    dynamic: bool,
    assigned: bool,
}

pub struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<u32>,
    pub func: u32,
    pub vars: Vec<Var>,
    index: Option<Box<FxMap<Str, u32>>>,
    pub slots: u32,
    /// There is a direct `eval` inside: everything has to be found by name.
    pub eval: bool,
    /// A sloppy `eval` may add variables here.
    pub var_object: bool,
}
/// What a scope needs only until it is closed.
#[derive(Default)]
struct Pending {
    uses: FxMap<Str, Use>,
    /// Names of the `var` that have passed through.
    var_names: FxSet<Str>,
}
impl Scope {
    pub fn find(&self, s: Str) -> Option<u32> {
        match &self.index {
            Some(x) => x.get(&s).copied(),
            None => self.vars.iter().position(|v| v.name == s).map(|i| i as u32),
        }
    }
    pub fn needs_env(&self) -> bool {
        self.slots > 0 || self.var_object || self.kind == ScopeKind::With
    }
    fn add(&mut self, v: Var) -> u32 {
        let i = self.vars.len() as u32;
        if let Some(x) = &mut self.index {
            x.insert(v.name, i);
        } else if i == 8 {
            let all = self.vars.iter().chain([&v]).enumerate();
            let x = all.map(|(i, v)| (v.name, i as u32)).collect();
            self.index = Some(Box::new(x));
        }
        self.vars.push(v);
        i
    }
}

struct Candidate {
    node: N,
    name: Str,
    scope: u32,
}

pub struct Analyzer<'a> {
    cx: &'a mut Cx,
    ast: Ast,
    /// One for each scope.
    pending: Vec<Pending>,
    cur: u32,
    time: u32,
    outer: &'a Outer,
    candidates: Vec<Candidate>,
    /// What comes now is the block of a `catch` with a parameter.
    catch_block: bool,
}

pub fn analyze(cx: &mut Cx, ast: Ast, outer: &Outer) -> P<Ast> {
    let mut a = Analyzer {
        cx,
        ast,
        pending: vec![],
        cur: 0,
        time: 1,
        outer,
        candidates: vec![],
        catch_block: false,
    };
    a.top()?;
    Ok(a.ast)
}

impl Analyzer<'_> {
    fn s(&mut self) -> &mut Scope {
        &mut self.ast.scopes[self.cur as usize]
    }
    fn open(&mut self, kind: ScopeKind, func: u32) -> u32 {
        let parent = (!self.ast.scopes.is_empty()).then_some(self.cur);
        self.pending.push(Pending::default());
        self.ast.scopes.push(Scope {
            kind,
            parent,
            func,
            vars: vec![],
            index: None,
            slots: 0,
            eval: false,
            var_object: false,
        });
        self.cur = self.ast.scopes.len() as u32 - 1;
        self.cur
    }
    fn tick(&mut self) -> u32 {
        self.time += 1;
        self.time
    }
    fn redeclared<T>(&mut self, name: Str, pos: u32) -> P<T> {
        let n = self.cx.text(name);
        err(pos, format!("Identifier '{n}' has already been declared"))
    }

    fn top(&mut self) -> P<()> {
        let kind = match self.ast.goal {
            Goal::Module => ScopeKind::Module,
            Goal::Eval if self.ast.funcs[0].strict => ScopeKind::Function,
            Goal::Eval => ScopeKind::Eval,
            _ => ScopeKind::Global,
        };
        let s = self.open(kind, 0);
        self.ast.funcs[0].scope = s;
        self.ast.funcs[0].body_scope = s;
        for i in 0..self.ast.module.imports.len() {
            let (_, _, local, pos) = self.ast.module.imports[i];
            if self.s().find(local).is_some() {
                return self.redeclared(local, pos);
            }
            self.declare(local, VarKind::Import(i as u32), pos)?;
        }
        let body = self.ast.funcs[0].body.clone();
        self.hoist_items(&body)?;
        self.list(&body)?;
        for (_, local) in self.ast.module.locals.clone() {
            if self.s().find(local).is_none() {
                let n = self.cx.text(local);
                return err(0, format!("Export '{n}' is not defined in module"));
            }
        }
        self.close_function(0)
    }

    // --- Declarations.
    fn declare(&mut self, name: Str, kind: VarKind, pos: u32) -> P<u32> {
        let live = if kind.is_lexical() { u32::MAX } else { 0 };
        let var = Var {
            name,
            kind,
            captured: false,
            slot: 0,
            tdz: false,
            assigned: false,
            live,
            plain: false,
        };
        if matches!(kind, VarKind::Var) {
            // A `var` crosses the blocks up to its function.
            let mut at = self.cur;
            loop {
                let s = &mut self.ast.scopes[at as usize];
                let var_scope = !matches!(
                    s.kind,
                    ScopeKind::Block | ScopeKind::Switch | ScopeKind::Catch | ScopeKind::With
                );
                let hit = s.find(name).map(|i| s.vars[i as usize].kind);
                match hit {
                    Some(k) if k.is_lexical() => return self.redeclared(name, pos),
                    Some(VarKind::Function) if !var_scope || s.kind == ScopeKind::Module => {
                        return self.redeclared(name, pos);
                    }
                    Some(VarKind::Param) if s.kind == ScopeKind::Catch => {
                        return self.redeclared(name, pos);
                    }
                    Some(_) if var_scope => return Ok(at),
                    _ => {}
                }
                if var_scope {
                    s.add(var);
                    return Ok(at);
                }
                let up = s.parent.unwrap_or(0);
                self.pending[at as usize].var_names.insert(name);
                at = up;
            }
        }
        let func = self.s().func;
        let strict = self.ast.funcs[func as usize].strict;
        let s = &mut self.ast.scopes[self.cur as usize];
        let block = !matches!(
            s.kind,
            ScopeKind::Global
                | ScopeKind::Module
                | ScopeKind::Eval
                | ScopeKind::Function
                | ScopeKind::Body
        );
        if kind == VarKind::Function && !block {
            let lexical = s
                .find(name)
                .is_some_and(|i| s.vars[i as usize].kind.is_lexical());
            if lexical || s.kind == ScopeKind::Module && s.find(name).is_some() {
                return self.redeclared(name, pos);
            }
            if let Some(i) = s.find(name) {
                if s.vars[i as usize].kind == VarKind::Var {
                    s.vars[i as usize].kind = VarKind::Function;
                }
                return Ok(self.cur);
            }
            s.add(var);
            return Ok(self.cur);
        }
        if let Some(i) = s.find(name) {
            let old = &s.vars[i as usize];
            if kind == VarKind::Function && old.kind == VarKind::Function && old.plain && !strict {
                return Ok(self.cur);
            }
            if matches!(kind, VarKind::Param | VarKind::Catch) && s.kind == ScopeKind::Function {
                return Ok(self.cur);
            }
            return self.redeclared(name, pos);
        }
        if self.pending[self.cur as usize].var_names.contains(&name) {
            return self.redeclared(name, pos);
        }
        // The names of a `catch` and the parameters are taken for the block of the body.
        if (kind.is_lexical() || kind == VarKind::Function)
            && let Some(p) = s.parent
            && (self.catch_block && self.ast.scopes[p as usize].kind == ScopeKind::Catch
                || self.ast.scopes[self.cur as usize].kind == ScopeKind::Body)
            && let Some(i) = self.ast.scopes[p as usize].find(name)
            && matches!(
                self.ast.scopes[p as usize].vars[i as usize].kind,
                VarKind::Param | VarKind::Catch
            )
        {
            return self.redeclared(name, pos);
        }
        self.s().add(var);
        Ok(self.cur)
    }
    /// Declares every name of a pattern.
    fn declare_pattern(&mut self, n: N, kind: VarKind) -> P<()> {
        let mut todo = vec![n];
        while let Some(n) = todo.pop() {
            match &self.ast.tree.nodes[n as usize] {
                Node::Ident(s) => {
                    let s = *s;
                    self.declare(s, kind, self.ast.tree.pos[n as usize])?;
                }
                Node::ArrayPat(v) | Node::ObjectPat(v) => todo.extend(v.iter().rev()),
                Node::Prop { value, .. } => todo.push(*value),
                Node::Default(t, _) | Node::Rest(t) => todo.push(*t),
                _ => {}
            }
        }
        Ok(())
    }
    /// From now on the names of a pattern have a value.
    fn enliven(&mut self, n: N) {
        let t = self.tick();
        let mut todo = vec![n];
        while let Some(n) = todo.pop() {
            match &self.ast.tree.nodes[n as usize] {
                Node::Ident(s) => {
                    let s = *s;
                    self.enliven_name(s, t);
                }
                Node::ArrayPat(v) | Node::ObjectPat(v) => todo.extend(v),
                Node::Prop { value, .. } => todo.push(*value),
                Node::Default(t, _) | Node::Rest(t) => todo.push(*t),
                _ => {}
            }
        }
    }
    fn enliven_name(&mut self, name: Str, t: u32) {
        let s = self.s();
        if let Some(i) = s.find(name) {
            let v = &mut s.vars[i as usize];
            v.live = v.live.min(t);
        }
    }
    /// The declarations at the top of a block, which exist from its start.
    fn hoist_items(&mut self, body: &[N]) -> P<()> {
        for &n in body {
            let mut x = n;
            while let Node::Export(d) | Node::Labeled(_, d) = &self.ast.tree.nodes[x as usize] {
                x = *d;
            }
            let pos = self.ast.tree.pos[x as usize];
            match &self.ast.tree.nodes[x as usize] {
                Node::Var(k, list) if *k != DeclKind::Var => {
                    let (k, list) = (*k, list.clone());
                    let kind = if k == DeclKind::Let {
                        VarKind::Let
                    } else {
                        VarKind::Const
                    };
                    if matches!(k, DeclKind::Using | DeclKind::AwaitUsing)
                        && self.s().find(atom::p_stack).is_none()
                    {
                        self.declare(atom::p_stack, VarKind::Pseudo, pos)?;
                    }
                    for (t, _) in list {
                        self.declare_pattern(t, kind)?;
                    }
                }
                Node::ClassDecl(c) => {
                    let name = c.name;
                    if let Some(name) = name {
                        self.declare(name, VarKind::Class, pos)?;
                    }
                }
                Node::ExportDefault(_) => {
                    self.declare(atom::p_default, VarKind::Let, pos)?;
                }
                Node::FuncDecl(i) => {
                    let i = *i;
                    let f = &self.ast.funcs[i as usize];
                    let name = f.name.unwrap_or(atom::p_default);
                    let plain = !f.is_async && !f.generator;
                    let block = matches!(self.s().kind, ScopeKind::Block | ScopeKind::Switch);
                    if !plain && block && self.s().find(name).is_some() {
                        return self.redeclared(name, pos).map(|_: u32| ());
                    }
                    self.declare(name, VarKind::Function, pos)?;
                    let func = self.s().func;
                    let sloppy = !self.ast.funcs[func as usize].strict;
                    if plain && block {
                        let s = self.s();
                        if let Some(i) = s.find(name) {
                            s.vars[i as usize].plain = true;
                        }
                        if sloppy {
                            self.candidates.push(Candidate {
                                node: x,
                                name,
                                scope: self.cur,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    // --- Uses.
    fn used(&mut self, name: Str, pos: u32, assigned: bool) {
        let time = self.tick();
        self.merge(
            name,
            Use {
                time,
                pos,
                crossed: false,
                dynamic: false,
                assigned,
            },
        );
    }
    fn merge(&mut self, name: Str, u: Use) {
        self.pending[self.cur as usize]
            .uses
            .entry(name)
            .and_modify(|o| {
                o.time = o.time.min(u.time);
                o.pos = o.pos.min(u.pos);
                o.crossed |= u.crossed;
                o.dynamic |= u.dynamic;
                o.assigned |= u.assigned;
            })
            .or_insert(u);
    }
    /// Settles the names of the scope and passes on the others.
    fn close(&mut self) -> P<()> {
        let at = self.cur as usize;
        let uses = std::mem::take(&mut self.pending[at].uses);
        let (kind, eval, func, parent) = {
            let s = &self.ast.scopes[at];
            (s.kind, s.eval, s.func, s.parent)
        };
        let boundary = self.ast.funcs[func as usize].scope == at as u32;
        let hoisted = self.is_declaration(func);
        let var_object = self.ast.scopes[at].var_object;
        self.cur = parent.unwrap_or(0);
        for (name, mut u) in uses {
            let s = &mut self.ast.scopes[at];
            if let Some(i) = s.find(name) {
                let v = &mut s.vars[i as usize];
                v.captured |= u.crossed || u.dynamic;
                v.assigned |= u.assigned;
                v.tdz |= u.time < v.live || kind == ScopeKind::Switch;
                continue;
            }
            u.dynamic |= kind == ScopeKind::With || var_object;
            if boundary {
                u.crossed = true;
                if hoisted {
                    u.time = 0;
                }
            }
            if parent.is_some() {
                self.merge(name, u);
            } else if self.cx.text(name).at(0) == b'#' as u16 && !self.outer.private.contains(&name)
            {
                let n = self.cx.text(name);
                return err(
                    u.pos,
                    format!("Private field '{n}' must be declared in an enclosing class"),
                );
            }
        }
        if eval && let Some(p) = parent {
            self.ast.scopes[p as usize].eval = true;
        }
        let s = &mut self.ast.scopes[at];
        self.pending[at].var_names = FxSet::default();
        s.vars.shrink_to_fit();
        let all = eval || kind == ScopeKind::Module;
        let global = kind == ScopeKind::Global;
        for v in &mut s.vars {
            if global
                || kind == ScopeKind::Eval && matches!(v.kind, VarKind::Var | VarKind::Function)
            {
                v.captured = false;
                continue;
            }
            v.captured |= all && v.name != atom::p_stack;
            v.tdz |= all && v.kind.is_lexical();
            if v.captured && !matches!(v.kind, VarKind::Import(_)) {
                v.slot = s.slots;
                s.slots += 1;
            }
        }
        Ok(())
    }
    fn is_declaration(&self, func: u32) -> bool {
        let f = &self.ast.funcs[func as usize];
        f.kind == FuncKind::Normal && !f.is_expr
    }
    /// Closes the scope of the variables of a function: blocks may still give it some.
    fn settle_candidates(&mut self) {
        let here = self.cur;
        let mine: Vec<Candidate> = {
            let (a, b) = std::mem::take(&mut self.candidates)
                .into_iter()
                .partition(|c| {
                    let mut s = c.scope;
                    loop {
                        if s == here {
                            return true;
                        }
                        let x = &self.ast.scopes[s as usize];
                        match x.parent {
                            Some(p) if !matches!(x.kind, ScopeKind::Function | ScopeKind::Body) => {
                                s = p
                            }
                            _ => return false,
                        }
                    }
                });
            self.candidates = b;
            a
        };
        for c in mine {
            let mut s = self.ast.scopes[c.scope as usize].parent.unwrap_or(0);
            let mut ok = true;
            while s != here {
                let x = &self.ast.scopes[s as usize];
                if let Some(i) = x.find(c.name) {
                    ok &= x.vars[i as usize].kind == VarKind::Catch;
                }
                s = x.parent.unwrap_or(0);
            }
            let x = &self.ast.scopes[here as usize];
            let clash = |i: u32| {
                let k = x.vars[i as usize].kind;
                k.is_lexical() || k == VarKind::Param
            };
            ok &= !x.find(c.name).is_some_and(clash);
            if x.kind == ScopeKind::Body
                && let Some(p) = x.parent
            {
                ok &= self.ast.scopes[p as usize].find(c.name).is_none();
            }
            if ok && self.declare(c.name, VarKind::Var, 0).is_ok() {
                self.ast.tree.hoisted.insert(c.node, ());
            }
        }
    }
    fn close_function(&mut self, f: u32) -> P<()> {
        self.settle_candidates();
        let func = &self.ast.funcs[f as usize];
        let (kind, name, is_expr, separate) = (
            func.kind,
            func.name,
            func.is_expr,
            func.scope != func.body_scope,
        );
        let takes = !matches!(kind, FuncKind::Arrow | FuncKind::Field | FuncKind::Top);
        if separate {
            if takes && self.s().find(atom::arguments).is_some() {
                let t = self.tick();
                let up = self.s().parent.unwrap_or(0);
                let u = Use {
                    time: t,
                    pos: 0,
                    crossed: false,
                    dynamic: false,
                    assigned: false,
                };
                self.pending[up as usize]
                    .uses
                    .entry(atom::arguments)
                    .or_insert(u);
            }
            self.close()?;
            self.settle_candidates();
        }
        if kind != FuncKind::Arrow && (self.ast.goal != Goal::Eval || f != 0) {
            let eval = self.s().eval;
            let mut names = vec![atom::p_this];
            if kind != FuncKind::Top {
                names.extend([atom::p_new_target, atom::p_callee, atom::p_home]);
                if kind != FuncKind::Field {
                    names.push(atom::arguments);
                }
            }
            // `var arguments` is the same variable, with its value.
            if takes
                && let Some(i) = self.s().find(atom::arguments)
                && let v = &mut self.s().vars[i as usize]
                && v.kind == VarKind::Var
            {
                v.kind = VarKind::Pseudo;
            }
            for n in names {
                if (eval || self.pending[self.cur as usize].uses.contains_key(&n))
                    && self.s().find(n).is_none()
                {
                    let live = if n == atom::p_this && kind == FuncKind::DerivedCtor {
                        u32::MAX
                    } else {
                        0
                    };
                    let v = Var {
                        name: n,
                        kind: VarKind::Pseudo,
                        captured: false,
                        slot: 0,
                        tdz: false,
                        assigned: false,
                        live,
                        plain: false,
                    };
                    self.s().add(v);
                }
            }
        }
        if is_expr
            && let Some(n) = name
            && self.s().find(n).is_none()
        {
            self.declare(n, VarKind::FuncName, 0)?;
        }
        // Mapped arguments and parameters share their values through the environment.
        let func = &self.ast.funcs[f as usize];
        if !func.strict && func.simple_params && kind == FuncKind::Normal {
            let s = &self.ast.scopes[self.cur as usize];
            let mapped = s
                .find(atom::arguments)
                .is_some_and(|i| s.vars[i as usize].kind == VarKind::Pseudo);
            if mapped {
                for v in &mut self.s().vars {
                    v.captured |= v.kind == VarKind::Param;
                }
            }
        }
        self.close()
    }

    // --- The walk.
    fn deep(&mut self, n: N) -> P<()> {
        if self.cx.stack_ok() {
            return Ok(());
        }
        let pos = self.ast.tree.pos[n as usize];
        Err(Box::new(SynErr {
            msg: "Maximum call stack size exceeded".into(),
            pos,
            range: true,
        }))
    }
    fn list(&mut self, v: &[N]) -> P<()> {
        v.iter().try_for_each(|&n| self.visit(n))
    }
    fn function(&mut self, i: u32) -> P<()> {
        // Taken out while it is visited: nobody else looks at them.
        let f = &mut self.ast.funcs[i as usize];
        let (params, body) = (std::mem::take(&mut f.params), std::mem::take(&mut f.body));
        let r = self.function_parts(i, &params, &body);
        let f = &mut self.ast.funcs[i as usize];
        (f.params, f.body) = (params, body);
        r
    }
    fn function_parts(&mut self, i: u32, params: &[N], body: &[N]) -> P<()> {
        let f = &self.ast.funcs[i as usize];
        let (param_exprs, concise) = (f.param_exprs, f.concise);
        let s = self.open(ScopeKind::Function, i);
        self.ast.funcs[i as usize].scope = s;
        self.ast.funcs[i as usize].body_scope = s;
        for &p in params {
            self.declare_pattern(p, VarKind::Param)?;
        }
        if param_exprs {
            // A parameter seen before its turn has no value yet.
            for v in &mut self.s().vars {
                v.live = u32::MAX;
            }
            for &p in params {
                self.pattern_exprs(p)?;
                self.enliven(p);
            }
            let b = self.open(ScopeKind::Body, i);
            self.ast.funcs[i as usize].body_scope = b;
        }
        if !concise {
            self.hoist_items(body)?;
        }
        self.list(body)?;
        self.close_function(i)
    }
    /// The expressions inside a pattern of a declaration: defaults and computed keys.
    fn pattern_exprs(&mut self, n: N) -> P<()> {
        self.deep(n)?;
        match self.ast.tree.nodes[n as usize].clone() {
            Node::ArrayPat(v) | Node::ObjectPat(v) => {
                v.iter().try_for_each(|&x| self.pattern_exprs(x))
            }
            Node::Prop {
                computed,
                key,
                value,
                ..
            } => {
                if computed {
                    self.visit(key)?;
                }
                self.pattern_exprs(value)
            }
            Node::Default(t, d) => {
                self.visit(d)?;
                self.pattern_exprs(t)
            }
            Node::Rest(t) => self.pattern_exprs(t),
            _ => Ok(()),
        }
    }
    /// The left side of an assignment.
    fn target(&mut self, n: N) -> P<()> {
        self.deep(n)?;
        let pos = self.ast.tree.pos[n as usize];
        match self.ast.tree.nodes[n as usize].clone() {
            Node::Ident(s) => {
                self.used(s, pos, true);
                Ok(())
            }
            Node::Paren(x) | Node::Rest(x) => self.target(x),
            Node::ArrayPat(v) | Node::ObjectPat(v) => v.iter().try_for_each(|&x| self.target(x)),
            Node::Prop {
                computed,
                key,
                value,
                ..
            } => {
                if computed {
                    self.visit(key)?;
                }
                self.target(value)
            }
            Node::Default(t, d) => {
                self.target(t)?;
                self.visit(d)
            }
            Node::Elision => Ok(()),
            _ => self.visit(n),
        }
    }
    fn has_lexical(&self, body: &[N]) -> bool {
        body.iter().any(|&n| {
            let mut x = n;
            while let Node::Labeled(_, d) = &self.ast.tree.nodes[x as usize] {
                x = *d;
            }
            match &self.ast.tree.nodes[x as usize] {
                Node::Var(k, _) => *k != DeclKind::Var,
                Node::FuncDecl(_) | Node::ClassDecl(_) => true,
                _ => false,
            }
        })
    }
    fn block(&mut self, n: N, body: &[N]) -> P<()> {
        let catch = std::mem::take(&mut self.catch_block);
        if !self.has_lexical(body) {
            return self.list(body);
        }
        let func = self.s().func;
        let s = self.open(ScopeKind::Block, func);
        self.ast.tree.scope_of.insert(n, s);
        self.catch_block = catch;
        self.hoist_items(body)?;
        self.catch_block = false;
        self.list(body)?;
        self.close()
    }
    fn class(&mut self, n: N, c: &Class) -> P<()> {
        let func = self.s().func;
        let s = self.open(ScopeKind::Class, func);
        self.ast.tree.scope_of.insert(n, s);
        if let Some(name) = c.name {
            self.declare(name, VarKind::Const, c.start)?;
        }
        // What a class extends does not see its private names: they get a scope of their own.
        let inner = c.constructor.filter(|_| c.split);
        if let Some(k) = inner {
            if let Some(p) = c.parent {
                self.visit(p)?;
            }
            let s = self.open(ScopeKind::Class, func);
            self.ast.tree.scope_of.insert(k, s);
        }
        for m in &c.members {
            if let Node::PrivateName(s) = self.ast.tree.nodes[m.key as usize]
                && m.kind != MemberKind::StaticBlock
                && self.s().find(s).is_none()
            {
                self.declare(s, VarKind::Private, c.start)?;
            }
        }
        if let Some(p) = c.parent.filter(|_| inner.is_none()) {
            self.visit(p)?;
        }
        if let Some(k) = c.constructor {
            self.visit(k)?;
        }
        for m in &c.members {
            if m.computed {
                self.visit(m.key)?;
            }
            if !m.is_static
                && let Some(v) = m.value
            {
                self.visit(v)?;
            }
        }
        if let Some(name) = c.name {
            let t = self.tick();
            if inner.is_some() {
                let up = self.s().parent.unwrap_or(0);
                let at = std::mem::replace(&mut self.cur, up);
                self.enliven_name(name, t);
                self.cur = at;
            } else {
                self.enliven_name(name, t);
            }
        }
        for m in c.members.iter().filter(|m| m.is_static) {
            if let Some(v) = m.value {
                self.visit(v)?;
            }
        }
        if inner.is_some() {
            self.close()?;
        }
        self.close()
    }
    fn visit_list(&mut self, n: N, pos: u32, list: &[N]) -> P<()> {
        if let Node::Call { callee: c, .. } | Node::New(c, _) = self.ast.tree.nodes[n as usize] {
            if let Node::Super = self.ast.tree.nodes[c as usize] {
                self.used(atom::p_this, pos, true);
                self.used(atom::p_new_target, pos, false);
                self.used(atom::p_callee, pos, false);
            } else {
                self.visit(c)?;
            }
        }
        self.list(list)?;
        if let Node::Call { mut callee, .. } = self.ast.tree.nodes[n as usize] {
            while let Node::Paren(x) = self.ast.tree.nodes[callee as usize] {
                callee = x;
            }
            if let Node::Ident(atom::eval) = self.ast.tree.nodes[callee as usize] {
                self.direct_eval();
            }
        }
        Ok(())
    }
    fn visit(&mut self, n: N) -> P<()> {
        self.deep(n)?;
        let pos = self.ast.tree.pos[n as usize];
        fn list_of(n: &mut Node) -> Option<&mut Vec<N>> {
            match n {
                Node::Template(t) => Some(&mut t.1),
                Node::Array(v) | Node::Object(v) | Node::Seq(v) => Some(v),
                Node::Call { args, .. } | Node::New(_, args) => Some(args),
                _ => None,
            }
        }
        // The lists are taken out instead of copied.
        if let Some(v) = list_of(&mut self.ast.tree.nodes[n as usize]) {
            let v = std::mem::take(v);
            let r = self.visit_list(n, pos, &v);
            if let Some(x) = list_of(&mut self.ast.tree.nodes[n as usize]) {
                *x = v;
            }
            return r;
        }
        match self.ast.tree.nodes[n as usize].clone() {
            Node::Ident(s) => self.used(s, pos, false),
            Node::This => self.used(atom::p_this, pos, false),
            Node::NewTarget => self.used(atom::p_new_target, pos, false),
            Node::Super => {
                self.used(atom::p_this, pos, false);
                self.used(atom::p_home, pos, false);
            }
            Node::Function(i) => {
                self.function(i)?;
            }
            Node::FuncDecl(i) => {
                self.function(i)?;
            }
            Node::Class(c) => self.class(n, &c)?,
            Node::ClassDecl(c) => {
                self.class(n, &c)?;
                if let Some(name) = c.name {
                    let t = self.tick();
                    self.enliven_name(name, t);
                }
            }
            Node::Tagged(a, b) => {
                self.visit(a)?;
                self.visit(b)?;
            }
            Node::Binary(_, a, b) | Node::Logical(_, a, b) => {
                // Long sums lean to the left: go down without recursion.
                let mut right = vec![b];
                let mut left = a;
                while let Node::Binary(_, a, b) | Node::Logical(_, a, b) =
                    self.ast.tree.nodes[left as usize]
                {
                    right.push(b);
                    left = a;
                }
                self.visit(left)?;
                while let Some(r) = right.pop() {
                    self.visit(r)?;
                }
            }
            Node::PrivateIn(s, x) => {
                self.used(s, pos, false);
                self.visit(x)?;
            }
            Node::Private { obj, name, .. } => {
                self.visit(obj)?;
                self.used(name, pos, false);
            }
            Node::Spread(x)
            | Node::Unary(_, x)
            | Node::Member { obj: x, .. }
            | Node::Chain(x)
            | Node::Paren(x)
            | Node::Expr(x)
            | Node::Throw(x)
            | Node::Labeled(_, x)
            | Node::Export(x)
            | Node::Await(x) => self.visit(x)?,
            Node::ExportDefault(x) => {
                self.visit(x)?;
                let t = self.tick();
                self.enliven_name(atom::p_default, t);
            }
            Node::Prop {
                computed,
                key,
                value,
                ..
            } => {
                if computed {
                    self.visit(key)?;
                }
                self.visit(value)?;
            }
            Node::CoverInit(a, b) => {
                self.visit(a)?;
                self.visit(b)?;
            }
            Node::Update { arg, .. } => {
                self.visit(arg)?;
                self.target(arg)?;
            }
            Node::Assign(op, t, v) => {
                if op != AssignOp::Plain {
                    self.visit(t)?;
                }
                self.target(t)?;
                self.visit(v)?;
            }
            Node::Cond(a, b, c) => {
                self.visit(a)?;
                self.visit(b)?;
                self.visit(c)?;
            }
            Node::Index { obj, index, .. } => {
                self.visit(obj)?;
                self.visit(index)?;
            }
            Node::Yield(x, _) | Node::Return(x) => {
                if let Some(x) = x {
                    self.visit(x)?;
                }
            }
            Node::ImportCall { spec, options, .. } => {
                self.visit(spec)?;
                if let Some(o) = options {
                    self.visit(o)?;
                }
            }
            Node::Var(kind, list) => {
                for (t, init) in list {
                    if kind == DeclKind::Var {
                        self.declare_pattern(t, VarKind::Var)?;
                    }
                    if let Some(i) = init {
                        self.visit(i)?;
                    }
                    if kind == DeclKind::Var {
                        if init.is_some() {
                            self.target(t)?;
                        } else {
                            self.pattern_exprs(t)?;
                        }
                    } else {
                        self.pattern_exprs(t)?;
                        self.enliven(t);
                    }
                }
            }
            Node::Block(v) => self.block(n, &v)?,
            Node::If(a, b, c) => {
                self.visit(a)?;
                self.visit(b)?;
                if let Some(c) = c {
                    self.visit(c)?;
                }
            }
            Node::For {
                init,
                test,
                update,
                body,
            } => {
                let lexical = init.is_some_and(|i| matches!(&self.ast.tree.nodes[i as usize], Node::Var(k, _) if *k != DeclKind::Var));
                if lexical {
                    let func = self.s().func;
                    let s = self.open(ScopeKind::Block, func);
                    self.ast.tree.scope_of.insert(n, s);
                    self.hoist_items(&[init.unwrap_or(0)])?;
                }
                for x in [init, test, update, Some(body)].into_iter().flatten() {
                    self.visit(x)?;
                }
                if lexical {
                    self.close()?;
                }
            }
            Node::ForIn { left, right, body }
            | Node::ForOf {
                left, right, body, ..
            } => match self.ast.tree.nodes[left as usize].clone() {
                Node::Var(DeclKind::Var, list) => {
                    let (t, init) = list[0];
                    self.declare_pattern(t, VarKind::Var)?;
                    if let Some(i) = init {
                        self.visit(i)?;
                    }
                    self.visit(right)?;
                    self.target(t)?;
                    self.visit(body)?;
                }
                Node::Var(_, list) => {
                    let func = self.s().func;
                    let s = self.open(ScopeKind::Block, func);
                    self.ast.tree.scope_of.insert(n, s);
                    self.hoist_items(&[left])?;
                    self.visit(right)?;
                    self.pattern_exprs(list[0].0)?;
                    self.enliven(list[0].0);
                    self.visit(body)?;
                    self.close()?;
                }
                _ => {
                    self.visit(right)?;
                    self.target(left)?;
                    self.visit(body)?;
                }
            },
            Node::While(a, b) | Node::DoWhile(a, b) => {
                self.visit(a)?;
                self.visit(b)?;
            }
            Node::Try {
                block,
                param,
                handler,
                finalizer,
            } => {
                self.visit(block)?;
                if let Some(h) = handler {
                    match param {
                        Some(p) => {
                            let func = self.s().func;
                            let s = self.open(ScopeKind::Catch, func);
                            self.ast.tree.scope_of.insert(h, s);
                            let simple = matches!(self.ast.tree.nodes[p as usize], Node::Ident(_));
                            self.declare_pattern(
                                p,
                                if simple {
                                    VarKind::Catch
                                } else {
                                    VarKind::Param
                                },
                            )?;
                            for v in &mut self.s().vars {
                                v.live = u32::MAX;
                            }
                            self.pattern_exprs(p)?;
                            self.enliven(p);
                            if let Node::Block(v) = self.ast.tree.nodes[h as usize].clone() {
                                // The block has a scope of its own, kept under the node of the parameter.
                                self.catch_block = true;
                                self.block(p, &v)?;
                            }
                            self.close()?;
                        }
                        None => self.visit(h)?,
                    }
                }
                if let Some(f) = finalizer {
                    self.visit(f)?;
                }
            }
            Node::Switch(v, cases) => {
                self.visit(v)?;
                let all: Vec<N> = cases.iter().flat_map(|c| c.1.iter().copied()).collect();
                let lexical = self.has_lexical(&all);
                if lexical {
                    let func = self.s().func;
                    let s = self.open(ScopeKind::Switch, func);
                    self.ast.tree.scope_of.insert(n, s);
                    self.hoist_items(&all)?;
                }
                for (test, body) in &cases {
                    if let Some(t) = test {
                        self.visit(*t)?;
                    }
                    self.list(body)?;
                }
                if lexical {
                    self.close()?;
                }
            }
            Node::With(o, b) => {
                self.visit(o)?;
                let func = self.s().func;
                let s = self.open(ScopeKind::With, func);
                self.ast.tree.scope_of.insert(n, s);
                self.visit(b)?;
                self.close()?;
            }
            _ => {}
        }
        Ok(())
    }
    /// An `eval` can name anything around it.
    fn direct_eval(&mut self) {
        let func = self.s().func;
        let strict = self.ast.funcs[func as usize].strict;
        self.s().eval = true;
        // What it may say of the function, such as `this`, is declared by `close_function`.
        if strict {
            return;
        }
        let mut at = self.cur;
        loop {
            let s = &mut self.ast.scopes[at as usize];
            match s.kind {
                ScopeKind::Function | ScopeKind::Body => {
                    s.var_object = true;
                    return;
                }
                ScopeKind::Global | ScopeKind::Eval | ScopeKind::Module => return,
                _ => at = s.parent.unwrap_or(0),
            }
        }
    }
}
