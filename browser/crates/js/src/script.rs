//! Running text: scripts, `eval` and `new Function`.
use crate::analyze::{ScopeKind, VarKind, analyze};
use crate::ast::*;
use crate::atoms::atom;
use crate::bytecode::{FuncInfo, FuncProto};
use crate::cx::*;
use crate::kinds::*;
use crate::lexer::SynErr;
use crate::object::Loc;
use crate::parser::{Outer, Parser};
use crate::value::*;
use crate::vm::Flow;
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

impl Cx {
    pub(crate) fn parse(
        &mut self,
        src: &Rc<Source>,
        goal: Goal,
        outer: &Outer,
    ) -> JsResult<Rc<FuncProto>> {
        let ast = Parser::new(self, src.clone(), goal, outer)
            .parse()
            .and_then(|a| analyze(self, a, outer));
        self.top_function(ast, src, None)
    }
    pub(crate) fn top_function(
        &mut self,
        ast: Result<Ast, Box<SynErr>>,
        src: &Source,
        module: Option<u32>,
    ) -> JsResult<Rc<FuncProto>> {
        let ast = ast.map_err(|e| self.syntax_throw(&e, src))?;
        let strings = ast.store.strings.take();
        let ast = Rc::new(ast.settle(strings));
        self.fresh.push(Rc::downgrade(&ast));
        self.heap.bytes += ast.size() + ast.source.text.len();
        Ok(Rc::new(FuncProto {
            is_async: false,
            code: OnceCell::new(),
            info: Rc::new(FuncInfo {
                ast,
                index: 0,
                name: None,
                module,
                mark: Cell::new(0),
            }),
        }))
    }
    pub(crate) fn run_script(&mut self, src: Rc<Source>) -> JsResult {
        let f = self.parse(&src, Goal::Script, &Outer::default())?;
        self.declare_globals(&f.ast)?;
        self.run_code(f, None)
    }
    /// Runs the code of a top.
    pub(crate) fn run_code(&mut self, f: Rc<FuncProto>, env: Option<EnvId>) -> JsResult {
        match self.run_top(f, env)? {
            Flow::Return(v) => {
                self.root(v);
                Ok(v)
            }
            _ => Ok(Value::UNDEFINED),
        }
    }

    /// GlobalDeclarationInstantiation.
    fn declare_globals(&mut self, ast: &Ast) -> JsResult<()> {
        let vars = &ast.scopes[0].vars;
        let g = self.r().global;
        let clash = |cx: &mut Cx, n: Str| {
            let n = cx.text(n);
            Err(cx.syntax_error(format!("Identifier '{n}' has already been declared")))
        };
        for v in vars {
            let known = self.r().lex.contains_key(&v.name);
            if v.kind == VarKind::Pseudo {
                continue;
            }
            if known {
                return clash(self, v.name);
            }
            if v.kind.is_lexical() {
                let key = self.key_of_str(v.name);
                if self
                    .get_own_property(g, key)?
                    .is_some_and(|d| d.configurable == Some(false))
                {
                    return clash(self, v.name);
                }
            }
        }
        for v in vars.iter().filter(|v| v.kind == VarKind::Function) {
            self.can_declare_function(g, v.name)?;
        }
        for v in vars.iter().filter(|v| v.kind == VarKind::Var) {
            self.can_declare_var(g, v.name)?;
        }
        for v in vars {
            match v.kind {
                VarKind::Function => self.create_global_function(g, v.name, false)?,
                VarKind::Var => self.create_global_var(g, v.name, false)?,
                k if k.is_lexical() => {
                    self.heap.epoch += 1;
                    let r = self.r_mut();
                    let at = r.lex_vals.len() as u32;
                    r.lex.insert(v.name, at);
                    r.lex_vals.push((Value::HOLE, k == VarKind::Const));
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn can_declare_function(&mut self, g: Object, n: Str) -> JsResult<()> {
        let key = self.key_of_str(n);
        let ok = match self.get_own_property(g, key)? {
            None => self.is_extensible(g)?,
            Some(d) => {
                d.configurable == Some(true)
                    || d.is_data() && d.writable == Some(true) && d.enumerable == Some(true)
            }
        };
        if ok {
            return Ok(());
        }
        let n = self.text(n);
        Err(self.type_error(format!("Cannot declare global function '{n}'")))
    }
    fn can_declare_var(&mut self, g: Object, n: Str) -> JsResult<()> {
        let key = self.key_of_str(n);
        if self.get_own_property(g, key)?.is_some() || self.is_extensible(g)? {
            return Ok(());
        }
        let n = self.text(n);
        Err(self.type_error(format!("Cannot declare global variable '{n}'")))
    }
    /// The value comes later, from the first instructions of the code.
    fn create_global_function(&mut self, g: Object, n: Str, deletable: bool) -> JsResult<()> {
        let key = self.key_of_str(n);
        let own = self.get_own_property(g, key)?;
        let fresh = own.is_none_or(|d| d.configurable == Some(true));
        let d = if fresh {
            PropDesc::data(Value::UNDEFINED, true, true, deletable)
        } else {
            PropDesc {
                value: Some(Value::UNDEFINED),
                ..Default::default()
            }
        };
        self.define_or_throw(g, key, d)
    }
    fn create_global_var(&mut self, g: Object, n: Str, deletable: bool) -> JsResult<()> {
        let key = self.key_of_str(n);
        if self.get_own_property(g, key)?.is_none() {
            self.define_or_throw(
                g,
                key,
                PropDesc::data(Value::UNDEFINED, true, true, deletable),
            )?;
        }
        Ok(())
    }

    // --- `eval`.
    fn eval_base(&self) -> Option<String> {
        let s = &self.frames.last()?.code.func.ast.source;
        Some(s.base.as_ref().unwrap_or(&s.name).clone())
    }
    fn eval_source(&mut self, v: Value) -> JsResult<Rc<Source>> {
        let text = self.to_text(v)?;
        if !self.hooks.clone().allow_eval(self, &text.to_string()) {
            return Err(self.error(
                Intr::EvalErrorProto,
                "Code generation from strings disallowed for this context",
            ));
        }
        self.sources += 1;
        Ok(Rc::new(Source {
            name: format!("eval{}", self.sources),
            text: text.to_wtf8(),
            first_line: 1,
            base: self.eval_base(),
        }))
    }
    pub(crate) fn indirect_eval(&mut self, v: Value) -> JsResult {
        if !v.is_string() {
            return Ok(v);
        }
        let src = self.eval_source(v)?;
        let f = self.parse(&src, Goal::Eval, &Outer::default())?;
        self.declare_eval(&f.ast, None)?;
        self.run_code(f, None)
    }
    /// A call to `eval` by its name: it sees what the code around does.
    pub(crate) fn direct_eval(&mut self, v: Value, strict: bool) -> JsResult {
        if !v.is_string() {
            return Ok(v);
        }
        let src = self.eval_source(v)?;
        let env = self.frames.last().and_then(|f| f.env);
        let mut outer = Outer {
            strict,
            ..Default::default()
        };
        let mut e = env;
        let mut inner = true;
        while let Some(x) = e {
            let c = &self.heap.envs[x];
            e = c.parent;
            let Some(info) = &c.info else { continue };
            for (i, &(n, kind)) in info.names.iter().enumerate() {
                let v = c.vals[i];
                match n {
                    _ if kind == VarKind::Private => outer.private.push(n),
                    atom::p_new_target => outer.new_target = true,
                    atom::p_home if inner => outer.super_prop = v.is_object(),
                    atom::p_callee if inner => {
                        outer.super_call = matches!(self.kind_of(v), Kind::Closure(c)
                            if c.func.func().kind == FuncKind::DerivedCtor)
                    }
                    _ => {}
                }
            }
            let has = |n: Str| info.names.iter().any(|x| x.0 == n);
            if inner && has(atom::p_this) {
                outer.no_arguments = has(atom::p_home) && !has(atom::arguments);
                inner = false;
            }
        }
        let f = self.parse(&src, Goal::Eval, &outer)?;
        if !f.func().strict {
            self.declare_eval(&f.ast, env)?;
        }
        self.run_code(f, env)
    }
    /// EvalDeclarationInstantiation, for the names that go to the function around.
    fn declare_eval(&mut self, ast: &Ast, env: Option<EnvId>) -> JsResult<()> {
        let scope = &ast.scopes[0];
        if scope.kind != ScopeKind::Eval {
            return Ok(());
        }
        let names: Vec<(Str, VarKind)> = scope
            .vars
            .iter()
            .filter(|v| matches!(v.kind, VarKind::Var | VarKind::Function))
            .map(|v| (v.name, v.kind))
            .collect();
        let clash = |cx: &mut Cx, n: Str| {
            let n = cx.text(n);
            Err(cx.syntax_error(format!("Identifier '{n}' has already been declared")))
        };
        let mut e = env;
        let mut target = None;
        while let Some(x) = e {
            let c = &self.heap.envs[x];
            if let Some(info) = c.info.clone() {
                let function = info.function;
                for &(n, _) in &names {
                    let hit = info.names.iter().any(|&(m, k)| {
                        m == n
                            && (k.is_lexical()
                                || k == VarKind::Function && !function
                                || info.params)
                    });
                    if hit {
                        return clash(self, n);
                    }
                }
                if function {
                    target = Some(x);
                    break;
                }
            }
            e = self.heap.envs[x].parent;
        }
        if let Some(x) = target {
            for (n, _) in names {
                let info = self.heap.envs[x].info.clone();
                if info.is_some_and(|i| i.names.iter().any(|m| m.0 == n)) {
                    continue;
                }
                let o = match self.heap.envs[x].obj {
                    Some(o) => o,
                    None => {
                        let o = self.new_object_with_proto(None);
                        self.heap.envs[x].obj = Some(o);
                        o
                    }
                };
                let key = self.key_of_str(n);
                if self.find(o, key).is_none() {
                    self.put_raw(o, key, Value::UNDEFINED, WEC);
                }
            }
            return Ok(());
        }
        let g = self.r().global;
        for &(n, _) in &names {
            if self.r().lex.contains_key(&n) {
                return clash(self, n);
            }
        }
        for &(n, _) in names.iter().filter(|n| n.1 == VarKind::Function) {
            self.can_declare_function(g, n)?;
        }
        for &(n, _) in names.iter().filter(|n| n.1 == VarKind::Var) {
            self.can_declare_var(g, n)?;
        }
        for (n, k) in names {
            if k == VarKind::Function {
                self.create_global_function(g, n, true)?;
            } else {
                self.create_global_var(g, n, true)?;
            }
        }
        Ok(())
    }

    /// `new Function(...)` and its relatives. `prefix`: `function`, `async function*`...
    pub(crate) fn dynamic_function(
        &mut self,
        args: &Args,
        prefix: &str,
        default: Intr,
    ) -> JsResult {
        let mut params = vec![];
        let n = args.len();
        for i in 0..n.saturating_sub(1) {
            let t = self.to_text(args.get(i))?;
            if i > 0 {
                params.push(b',');
            }
            params.extend(t.to_wtf8());
        }
        let body = if n > 0 {
            self.to_text(args.get(n - 1))?.to_wtf8()
        } else {
            vec![]
        };
        let mut text = format!("{prefix} anonymous(").into_bytes();
        text.extend(params);
        text.push(b'\n');
        let params_end = text.len() as u32;
        text.extend(b") ");
        let body_start = text.len() as u32;
        text.extend(b"{\n");
        text.extend(body);
        text.extend(b"\n}");
        let shown = String::from_utf8_lossy(&text).into_owned();
        if !self.hooks.clone().allow_eval(self, &shown) {
            return Err(self.error(
                Intr::EvalErrorProto,
                "Code generation from strings disallowed for this context",
            ));
        }
        self.sources += 1;
        let src = Rc::new(Source {
            name: format!("eval{}", self.sources),
            text,
            first_line: 1,
            base: self.eval_base(),
        });
        let outer = Outer::default();
        let ast = Parser::new(self, src.clone(), Goal::Function, &outer)
            .parse_function(params_end, body_start)
            .and_then(|a| analyze(self, a, &outer));
        let f = self.top_function(ast, &src, None)?;
        let f = self.run_code(f, None)?;
        if let (Some(f), Some(nt)) = (f.as_object(), args.new_target.as_object())
            && nt != args.callee
        {
            let p = self.proto_from(nt, default)?;
            self.change_proto(f, Some(p));
        }
        if let Some(o) = f.as_object()
            && let Some((l @ Loc::Slot(_), _)) = self.find(o, PropKey::Str(atom::name))
        {
            self.store(o, l, atom::anonymous.into());
        }
        Ok(f)
    }
}
