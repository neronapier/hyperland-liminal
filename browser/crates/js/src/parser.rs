//! From tokens to the tree, with the errors that have to come before running anything.
//! Those about names (redeclarations, private names) belong to `analyze`.
use crate::ast::*;
use crate::atoms::atom;
use crate::cx::Cx;
use crate::heap::FxSet;
use crate::lexer::*;
use crate::tree::{Store, Tree};
use crate::value::{Str, Value};
use std::cell::Cell;
use std::rc::Rc;

/// What the code around an `eval` lets it use.
#[derive(Clone, Default, Debug)]
pub struct Outer {
    pub strict: bool,
    pub new_target: bool,
    pub super_prop: bool,
    pub super_call: bool,
    pub no_arguments: bool,
    pub private: Vec<Str>,
}

/// What the function being read allows.
#[derive(Clone, Copy, Default)]
struct Ctx {
    strict: bool,
    /// Inside a function: `return` is fine.
    func: bool,
    is_async: bool,
    generator: bool,
    new_target: bool,
    super_prop: bool,
    super_call: bool,
    /// The value of a field or a static block, where `arguments` is an error.
    no_arguments: bool,
    static_block: bool,
    /// Reading the parameters: neither `yield` nor `await` expressions.
    params: bool,
    in_loop: bool,
    in_switch: bool,
}

pub struct Parser<'a> {
    pub cx: &'a mut Cx,
    pub lx: Lexer,
    nodes: Vec<Node>,
    pos: Vec<u32>,
    funcs: Vec<Func>,
    strings: FxSet<Str>,
    module: ModuleInfo,
    goal: Goal,
    c: Ctx,
    labels: Vec<(Str, bool)>,
    /// The first thing that is only right if it ends up being a pattern.
    cover: Option<(u32, &'static str)>,
    /// The last `yield` or `await` expression, and the last `await` as a name.
    suspend_at: u32,
    await_name_at: u32,
    in_ok: bool,
    /// How many statements there are around, inside this function.
    /// After an error it may not have been put back: nothing is read then, but it is still counted.
    depth: u32,
    /// Array and object literals with a comma after a spread: they cannot be patterns.
    trailing_comma: FxSet<N>,
}

const NONE: u32 = u32::MAX;
/// Each one takes a register.
const MAX_PARAMS: usize = 50_000;
/// The token of a sign, also as a pattern: its bytes as a number.
macro_rules! t {
    ("!") => {
        Tok::P(0x21)
    };
    ("%") => {
        Tok::P(0x25)
    };
    ("&") => {
        Tok::P(0x26)
    };
    ("(") => {
        Tok::P(0x28)
    };
    (")") => {
        Tok::P(0x29)
    };
    ("*") => {
        Tok::P(0x2a)
    };
    ("+") => {
        Tok::P(0x2b)
    };
    (",") => {
        Tok::P(0x2c)
    };
    ("-") => {
        Tok::P(0x2d)
    };
    (".") => {
        Tok::P(0x2e)
    };
    ("/") => {
        Tok::P(0x2f)
    };
    (":") => {
        Tok::P(0x3a)
    };
    (";") => {
        Tok::P(0x3b)
    };
    ("<") => {
        Tok::P(0x3c)
    };
    ("=") => {
        Tok::P(0x3d)
    };
    (">") => {
        Tok::P(0x3e)
    };
    ("?") => {
        Tok::P(0x3f)
    };
    ("[") => {
        Tok::P(0x5b)
    };
    ("]") => {
        Tok::P(0x5d)
    };
    ("^") => {
        Tok::P(0x5e)
    };
    ("{") => {
        Tok::P(0x7b)
    };
    ("|") => {
        Tok::P(0x7c)
    };
    ("}") => {
        Tok::P(0x7d)
    };
    ("~") => {
        Tok::P(0x7e)
    };
    ("!=") => {
        Tok::P(0x213d)
    };
    ("%=") => {
        Tok::P(0x253d)
    };
    ("&&") => {
        Tok::P(0x2626)
    };
    ("&=") => {
        Tok::P(0x263d)
    };
    ("**") => {
        Tok::P(0x2a2a)
    };
    ("*=") => {
        Tok::P(0x2a3d)
    };
    ("++") => {
        Tok::P(0x2b2b)
    };
    ("+=") => {
        Tok::P(0x2b3d)
    };
    ("--") => {
        Tok::P(0x2d2d)
    };
    ("-=") => {
        Tok::P(0x2d3d)
    };
    ("/=") => {
        Tok::P(0x2f3d)
    };
    ("<<") => {
        Tok::P(0x3c3c)
    };
    ("<=") => {
        Tok::P(0x3c3d)
    };
    ("==") => {
        Tok::P(0x3d3d)
    };
    ("=>") => {
        Tok::P(0x3d3e)
    };
    (">=") => {
        Tok::P(0x3e3d)
    };
    (">>") => {
        Tok::P(0x3e3e)
    };
    ("?.") => {
        Tok::P(0x3f2e)
    };
    ("??") => {
        Tok::P(0x3f3f)
    };
    ("^=") => {
        Tok::P(0x5e3d)
    };
    ("|=") => {
        Tok::P(0x7c3d)
    };
    ("||") => {
        Tok::P(0x7c7c)
    };
    ("!==") => {
        Tok::P(0x213d3d)
    };
    ("&&=") => {
        Tok::P(0x26263d)
    };
    ("**=") => {
        Tok::P(0x2a2a3d)
    };
    ("...") => {
        Tok::P(0x2e2e2e)
    };
    ("<<=") => {
        Tok::P(0x3c3c3d)
    };
    ("===") => {
        Tok::P(0x3d3d3d)
    };
    (">>=") => {
        Tok::P(0x3e3e3d)
    };
    (">>>") => {
        Tok::P(0x3e3e3e)
    };
    ("??=") => {
        Tok::P(0x3f3f3d)
    };
    ("||=") => {
        Tok::P(0x7c7c3d)
    };
    (">>>=") => {
        Tok::P(0x3e3e3e3d)
    };
}

impl<'a> Parser<'a> {
    pub fn new(cx: &'a mut Cx, src: Rc<Source>, goal: Goal, outer: &Outer) -> Parser<'a> {
        let c = Ctx {
            strict: goal == Goal::Module || outer.strict,
            is_async: goal == Goal::Module,
            new_target: outer.new_target,
            super_prop: outer.super_prop,
            super_call: outer.super_call,
            no_arguments: outer.no_arguments,
            ..Ctx::default()
        };
        Parser {
            cx,
            lx: Lexer::new(src, goal == Goal::Module),
            nodes: vec![Node::Empty],
            pos: vec![0],
            funcs: vec![],
            strings: FxSet::default(),
            module: ModuleInfo::default(),
            goal,
            c,
            labels: vec![],
            cover: None,
            suspend_at: NONE,
            await_name_at: NONE,
            in_ok: true,
            depth: 0,
            trailing_comma: FxSet::default(),
        }
    }
    /// The whole text. The first function of the tree is its top.
    pub fn parse(mut self) -> P<Ast> {
        self.funcs.push(self.func(FuncKind::Top, 0));
        self.next()?;
        let (body, strict, _) = self.directives(None)?;
        let mut body = body;
        while self.lx.tok != Tok::Eof {
            let s = if self.goal == Goal::Module {
                self.module_item()?
            } else {
                self.item()?
            };
            body.push(s);
        }
        let end = self.lx.src.text.len() as u32;
        let top = &mut self.funcs[0];
        top.body = body;
        top.strict = strict;
        top.end = end;
        top.is_async = self.goal == Goal::Module && self.module.has_await;
        self.finish()
    }
    /// For `new Function`: one function expression whose parameters and body start and end where they should.
    pub fn parse_function(mut self, params_end: u32, body_start: u32) -> P<Ast> {
        self.funcs.push(self.func(FuncKind::Top, 0));
        self.next()?;
        let is_async = self.is_name(atom::async_);
        if is_async {
            self.next()?;
        }
        let start = self.lx.start;
        let e = self.function(if is_async { 0 } else { start }, is_async, true)?;
        let Node::Function(i) = self.nodes[e as usize] else {
            return err(0, "Unexpected token");
        };
        let f = &self.funcs[i as usize];
        if self.lx.tok != Tok::Eof || f.scope != params_end || f.body_scope != body_start {
            return err(params_end, "Unexpected end of parameters or body");
        }
        // It is called `anonymous`, but nobody can say that name inside.
        self.funcs[i as usize].is_expr = false;
        let s = self.add(Node::Expr(e), 0);
        self.funcs[0].body = vec![s];
        self.finish()
    }
    fn finish(mut self) -> P<Ast> {
        self.nodes.shrink_to_fit();
        self.pos.shrink_to_fit();
        self.funcs.shrink_to_fit();
        for i in 0..self.funcs.len() {
            let f = &self.funcs[i];
            let mut n = f.body.first().copied();
            while let Some(Node::Paren(x)) = n.map(|n| &self.nodes[n as usize]) {
                n = Some(*x);
            }
            let anonymous = f.kind == FuncKind::Field
                && match n.map(|n| &self.nodes[n as usize]) {
                    Some(Node::Function(i)) => self.funcs[*i as usize].name.is_none(),
                    Some(Node::Class(c)) => c.name.is_none(),
                    _ => false,
                };
            let constant = match n.map(|n| &self.nodes[n as usize]) {
                Some(Node::Num(x)) => Some(Value::number(*x)),
                Some(Node::Str(s)) => Some((*s).into()),
                Some(Node::Null) => Some(Value::NULL),
                Some(Node::Bool(b)) => Some(Value::bool(*b)),
                Some(Node::Unary(UnOp::Neg, x)) => match self.nodes[*x as usize] {
                    Node::Num(x) => Some(Value::number(-x)),
                    _ => None,
                },
                _ => None,
            };
            let arity = f.params.len() as u32;
            let constant = constant.filter(|_| f.kind == FuncKind::Field && f.concise);
            let f = &mut self.funcs[i];
            (f.anonymous, f.arity, f.constant) = (anonymous, arity, constant);
        }
        Ok(Ast {
            tree: Tree {
                nodes: self.nodes,
                pos: self.pos,
                ..Default::default()
            },
            store: Store::new(Tree::default(), self.strings.into_iter().collect()),
            funcs: self.funcs,
            scopes: vec![],
            source: self.lx.src.clone(),
            goal: self.goal,
            module: self.module,
            mark: Cell::new(0),
        })
    }

    // --- Tools.
    fn add(&mut self, n: Node, pos: u32) -> N {
        self.nodes.push(n);
        self.pos.push(pos);
        self.nodes.len() as u32 - 1
    }
    fn next(&mut self) -> P<()> {
        self.lx.advance(self.cx)?;
        // Counting what comes later: scopes and code.
        if self.nodes.len() > self.cx.memory_limit / 128 {
            return err(self.lx.start, "Script is too large");
        }
        match self.lx.tok {
            Tok::Name(s) | Tok::Private(s) | Tok::Str(s) | Tok::BigInt(s) => {
                self.strings.insert(s);
            }
            Tok::Template(a, b, _) => {
                self.strings.insert(b);
                self.strings.extend(a);
            }
            _ => {}
        }
        Ok(())
    }
    fn is(&self, t: Tok) -> bool {
        self.lx.tok == t
    }
    fn is_kw(&self, k: Kw) -> bool {
        self.lx.tok == Tok::Kw(k) && !self.lx.escaped
    }
    /// A contextual word, written without escapes.
    fn is_name(&self, s: Str) -> bool {
        self.lx.tok == Tok::Name(s) && !self.lx.escaped
    }
    fn eat(&mut self, t: Tok) -> P<bool> {
        let hit = self.lx.tok == t && !self.lx.escaped;
        if hit {
            self.next()?;
        }
        Ok(hit)
    }
    fn expect(&mut self, t: Tok) -> P<()> {
        if !self.eat(t)? {
            self.unexpected()
        } else {
            Ok(())
        }
    }
    fn unexpected<T>(&self) -> P<T> {
        let text = &self.lx.src.text
            [self.lx.start as usize..(self.lx.end as usize).max(self.lx.start as usize)];
        match self.lx.tok {
            Tok::Eof => err(self.lx.start, "Unexpected end of input"),
            Tok::Str(_) => err(self.lx.start, "Unexpected string"),
            Tok::Num(_) => err(self.lx.start, "Unexpected number"),
            Tok::Name(_) => err(
                self.lx.start,
                format!("Unexpected identifier '{}'", String::from_utf8_lossy(text)),
            ),
            _ => err(
                self.lx.start,
                format!("Unexpected token '{}'", String::from_utf8_lossy(text)),
            ),
        }
    }
    fn semicolon(&mut self) -> P<()> {
        if self.eat(t!(";"))? || self.is(t!("}")) || self.is(Tok::Eof) || self.lx.newline {
            return Ok(());
        }
        self.unexpected()
    }
    fn deep(&mut self) -> P<()> {
        if self.cx.stack_ok() {
            return Ok(());
        }
        Err(Box::new(SynErr {
            msg: "Maximum call stack size exceeded".into(),
            pos: self.lx.start,
            range: true,
        }))
    }
    fn legacy_check(&self) -> P<()> {
        match self.lx.legacy {
            Some(m) if self.c.strict => err(self.lx.start, m),
            _ => Ok(()),
        }
    }
    fn look<T>(&mut self, f: impl FnOnce(&mut Self) -> P<T>) -> P<T> {
        let save = self.lx.clone();
        let r = f(self);
        self.lx = save;
        r
    }
    fn func(&self, kind: FuncKind, start: u32) -> Func {
        Func {
            kind,
            name: None,
            is_expr: false,
            params: vec![],
            body: vec![],
            concise: false,
            is_default: false,
            arity: 0,
            anonymous: false,
            constant: None,
            is_async: false,
            generator: false,
            strict: self.c.strict,
            simple_params: true,
            param_exprs: false,
            length: 0,
            start,
            end: 0,
            scope: 0,
            body_scope: 0,
        }
    }

    // --- Names.
    /// Why `s` cannot be the name of a binding or a variable here.
    fn reserved(&self, s: Str) -> Option<&'static str> {
        if s == atom::yield_ && (self.c.strict || self.c.generator) {
            return Some("Unexpected reserved word 'yield'");
        }
        if s == atom::await_
            && (self.goal == Goal::Module || self.c.is_async || self.c.static_block)
        {
            return Some("Unexpected reserved word 'await'");
        }
        let strict_only = [
            atom::let_,
            atom::static_,
            atom::implements,
            atom::interface,
            atom::package,
            atom::private,
            atom::protected,
            atom::public,
        ];
        (self.c.strict && strict_only.contains(&s))
            .then_some("Unexpected strict mode reserved word")
    }
    fn check_binding(&self, s: Str, pos: u32) -> P<()> {
        if let Some(m) = self.reserved(s) {
            return err(pos, m);
        }
        if self.c.strict && (s == atom::eval || s == atom::arguments) {
            return err(pos, "Unexpected eval or arguments in strict mode");
        }
        Ok(())
    }
    fn binding_name(&mut self) -> P<Str> {
        let Tok::Name(s) = self.lx.tok else {
            return self.unexpected();
        };
        self.check_binding(s, self.lx.start)?;
        if s == atom::await_ {
            self.await_name_at = self.lx.start;
        }
        self.next()?;
        Ok(s)
    }
    fn word_atom(&mut self, k: Kw) -> Str {
        let s = intern(self.cx, k.text());
        self.strings.insert(s);
        s
    }

    // --- Statements.
    /// The directives of a body. Also says where there was an octal escape before "use strict".
    fn directives(&mut self, params: Option<&[N]>) -> P<(Vec<N>, bool, bool)> {
        let mut out = vec![];
        let mut octal: Option<(u32, &'static str)> = None;
        let mut found = false;
        while let Tok::Str(_) = self.lx.tok {
            let (start, end) = (self.lx.start, self.lx.end);
            if let Some(m) = self.lx.legacy {
                octal.get_or_insert((start, m));
            }
            let raw = &self.lx.src.text[start as usize + 1..end as usize - 1];
            let strict = raw == b"use strict";
            let ends = self.look(|p| {
                p.next()?;
                Ok(matches!(p.lx.tok, t!(";") | t!("}") | Tok::Eof)
                    || p.lx.newline
                        && !matches!(
                            p.lx.tok,
                            t!("(")
                                | t!("[")
                                | t!(".")
                                | t!(",")
                                | t!("+")
                                | t!("-")
                                | t!("*")
                                | t!("/")
                                | t!("%")
                                | t!("?")
                                | t!("?.")
                                | t!("=")
                                | t!("&&")
                                | t!("||")
                                | t!("??")
                                | t!("&")
                                | t!("|")
                                | t!("^")
                                | t!("==")
                                | t!("===")
                                | t!("!=")
                                | t!("!==")
                                | t!("<")
                                | t!(">")
                                | t!("<=")
                                | t!(">=")
                                | t!("<<")
                                | t!(">>")
                                | t!(">>>")
                                | t!("**")
                                | Tok::Kw(Kw::In | Kw::InstanceOf)
                                | Tok::Template(..)
                        ))
            });
            if strict && ends.unwrap_or(false) {
                if let Some(params) = params
                    && !params
                        .iter()
                        .all(|&n| matches!(self.nodes[n as usize], Node::Ident(_)))
                {
                    return err(
                        start,
                        "Illegal 'use strict' directive in function with non-simple parameter list",
                    );
                }
                self.c.strict = true;
                found = true;
            }
            if let (true, Some((at, m))) = (self.c.strict, octal) {
                return err(at, m);
            }
            out.push(self.statement()?);
        }
        Ok((out, self.c.strict, found))
    }
    fn block_body(&mut self) -> P<Vec<N>> {
        let mut v = vec![];
        while !self.is(t!("}")) {
            if self.is(Tok::Eof) {
                return self.unexpected();
            }
            v.push(self.item()?);
        }
        self.next()?;
        Ok(v)
    }
    fn block(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.expect(t!("{"))?;
        let v = self.block_body()?;
        Ok(self.add(Node::Block(v), pos))
    }
    /// Whether `let` starts a declaration.
    fn let_decl(&mut self) -> P<bool> {
        if !self.is_name(atom::let_) {
            return Ok(false);
        }
        self.look(|p| {
            p.next()?;
            Ok(match p.lx.tok {
                Tok::Name(_) | t!("[") | t!("{") => true,
                Tok::Kw(k) => !matches!(k, Kw::In | Kw::InstanceOf) || p.lx.escaped,
                _ => false,
            })
        })
    }
    /// `using x` or `await using x`.
    fn using_decl(&mut self, in_for: bool) -> P<Option<DeclKind>> {
        let awaits = self.is_name(atom::await_) && (self.c.is_async || self.top_await());
        if !awaits && !self.is_name(atom::using) {
            return Ok(None);
        }
        self.look(|p| {
            if awaits {
                p.next()?;
                if !p.is_name(atom::using) || p.lx.newline {
                    return Ok(None);
                }
            }
            p.next()?;
            let ok = matches!(p.lx.tok, Tok::Name(_)) && !p.lx.newline;
            if ok && in_for && !awaits && p.is_name(atom::of) {
                // `for (using of ...)` is a loop over the values, unless it says `of =`, `of;` or `of :`.
                p.next()?;
                return Ok(
                    matches!(p.lx.tok, t!("=") | t!(";") | t!(",")).then_some(DeclKind::Using)
                );
            }
            Ok(ok.then_some(if awaits {
                DeclKind::AwaitUsing
            } else {
                DeclKind::Using
            }))
        })
    }
    fn top_await(&self) -> bool {
        self.goal == Goal::Module && !self.c.func
    }
    fn is_async_function(&mut self) -> P<bool> {
        if !self.is_name(atom::async_) {
            return Ok(false);
        }
        self.look(|p| {
            p.next()?;
            Ok(p.is_kw(Kw::Function) && !p.lx.newline)
        })
    }
    /// A statement or a declaration.
    fn item(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        if self.is_kw(Kw::Function) {
            return self.function_decl(pos, false);
        }
        if self.is_kw(Kw::Class) {
            let c = self.class(true)?;
            return Ok(self.add(Node::ClassDecl(Box::new(c)), pos));
        }
        if self.is_kw(Kw::Const) {
            let d = self.var_decl(DeclKind::Const, true)?;
            self.semicolon()?;
            return Ok(d);
        }
        if self.let_decl()? {
            let d = self.var_decl(DeclKind::Let, true)?;
            self.semicolon()?;
            return Ok(d);
        }
        if let Some(k) = self.using_decl(false)? {
            if self.goal != Goal::Module
                && !self.c.func
                && self.labels.is_empty()
                && self.at_top_of_script()
            {
                return err(
                    pos,
                    "'using' is not allowed at the top level of a script or of eval",
                );
            }
            if k == DeclKind::AwaitUsing {
                self.note_await(pos)?;
                self.next()?;
            }
            let d = self.var_decl(k, true)?;
            self.semicolon()?;
            return Ok(d);
        }
        if self.is_async_function()? {
            self.next()?;
            return self.function_decl(pos, true);
        }
        self.statement()
    }
    fn at_top_of_script(&self) -> bool {
        self.depth == 0
    }
    fn function_decl(&mut self, pos: u32, is_async: bool) -> P<N> {
        let f = self.function(pos, is_async, false)?;
        let Node::Function(i) = self.nodes[f as usize] else {
            return self.unexpected();
        };
        Ok(self.add(Node::FuncDecl(i), pos))
    }
    fn var_decl(&mut self, kind: DeclKind, full: bool) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        let mut list = vec![];
        loop {
            let at = self.lx.start;
            let lexical = kind != DeclKind::Var;
            if lexical && self.is(Tok::Name(atom::let_)) {
                return err(at, "let is disallowed as a lexically bound name");
            }
            let simple = matches!(self.lx.tok, Tok::Name(_));
            if !simple && matches!(kind, DeclKind::Using | DeclKind::AwaitUsing) {
                return self.unexpected();
            }
            let target = self.binding_target()?;
            let init = if self.eat(t!("="))? {
                Some(self.assign()?)
            } else {
                None
            };
            if init.is_none() && full {
                if !simple {
                    return err(at, "Missing initializer in destructuring declaration");
                }
                if !matches!(kind, DeclKind::Var | DeclKind::Let) {
                    return err(at, "Missing initializer in const declaration");
                }
            }
            list.push((target, init));
            if !self.eat(t!(","))? {
                break;
            }
        }
        Ok(self.add(Node::Var(kind, list), pos))
    }
    fn binding_target(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        match self.lx.tok {
            t!("[") => {
                self.next()?;
                let mut v = vec![];
                loop {
                    let pos = self.lx.start;
                    if self.eat(t!("]"))? {
                        break;
                    }
                    if self.eat(t!(","))? {
                        v.push(self.add(Node::Elision, pos));
                        continue;
                    }
                    if self.eat(t!("..."))? {
                        let r = self.binding_target()?;
                        v.push(self.add(Node::Rest(r), pos));
                        self.expect(t!("]"))?;
                        break;
                    }
                    v.push(self.binding_element()?);
                    if !self.is(t!("]")) {
                        self.expect(t!(","))?;
                    }
                }
                Ok(self.add(Node::ArrayPat(v), pos))
            }
            t!("{") => {
                self.next()?;
                let mut v = vec![];
                while !self.eat(t!("}"))? {
                    let pos = self.lx.start;
                    if self.eat(t!("..."))? {
                        let name = self.binding_name()?;
                        let r = self.add(Node::Ident(name), pos);
                        v.push(self.add(Node::Rest(r), pos));
                        self.expect(t!("}"))?;
                        break;
                    }
                    let word = matches!(self.lx.tok, Tok::Name(_));
                    let tok = self.lx.tok;
                    let (key, computed) = self.prop_key()?;
                    let (kind, mut value) = if self.eat(t!(":"))? {
                        (PropKind::Init, self.binding_element()?)
                    } else {
                        let Tok::Name(s) = tok else {
                            return self.unexpected();
                        };
                        if !word {
                            return self.unexpected();
                        }
                        self.check_binding(s, pos)?;
                        (PropKind::Shorthand, self.add(Node::Ident(s), pos))
                    };
                    if kind == PropKind::Shorthand && self.eat(t!("="))? {
                        let d = self.assign()?;
                        value = self.add(Node::Default(value, d), pos);
                    }
                    v.push(self.add(
                        Node::Prop {
                            kind,
                            computed,
                            key,
                            value,
                        },
                        pos,
                    ));
                    if !self.is(t!("}")) {
                        self.expect(t!(","))?;
                    }
                }
                Ok(self.add(Node::ObjectPat(v), pos))
            }
            _ => {
                let s = self.binding_name()?;
                Ok(self.add(Node::Ident(s), pos))
            }
        }
    }
    fn binding_element(&mut self) -> P<N> {
        let pos = self.lx.start;
        let t = self.binding_target()?;
        if self.eat(t!("="))? {
            let d = self.assign()?;
            return Ok(self.add(Node::Default(t, d), pos));
        }
        Ok(t)
    }
    /// The body of a loop or a conditional: no declarations.
    fn sub_statement(&mut self) -> P<N> {
        if self.is_kw(Kw::Class) || self.is_kw(Kw::Const) || self.is_kw(Kw::Function) {
            return self.unexpected();
        }
        if self.is_name(atom::let_) {
            let bad = self.look(|p| {
                p.next()?;
                Ok(p.is(t!("[")) || !p.lx.newline && matches!(p.lx.tok, Tok::Name(_) | t!("{")))
            })?;
            if bad {
                return err(
                    self.lx.start,
                    "Lexical declaration cannot appear in a single-statement context",
                );
            }
        }
        if self.is_async_function()? {
            return err(
                self.lx.start,
                "Async functions can only be declared at the top level or inside a block.",
            );
        }
        self.depth += 1;
        let s = self.statement();
        self.depth = self.depth.saturating_sub(1);
        s
    }
    fn loop_body(&mut self) -> P<N> {
        let c = self.c;
        self.c.in_loop = true;
        let b = self.sub_statement()?;
        self.c.in_loop = c.in_loop;
        let mut x = b;
        while let Node::Labeled(_, n) = self.nodes[x as usize] {
            x = n;
        }
        if let Node::FuncDecl(_) = self.nodes[x as usize] {
            return err(
                self.pos[x as usize],
                "Labelled function declaration cannot appear as the body of a loop",
            );
        }
        Ok(b)
    }
    /// The arm of an `if`, where sloppy code may declare a function.
    fn arm(&mut self) -> P<N> {
        let pos = self.lx.start;
        if self.is_kw(Kw::Function) && !self.c.strict {
            self.depth += 1;
            let f = self.function_decl(pos, false)?;
            self.depth = self.depth.saturating_sub(1);
            let Node::FuncDecl(i) = self.nodes[f as usize] else {
                return self.unexpected();
            };
            if self.funcs[i as usize].generator {
                return err(
                    pos,
                    "Generators can only be declared at the top level or inside a block",
                );
            }
            return Ok(self.add(Node::Block(vec![f]), pos));
        }
        let b = self.sub_statement()?;
        let mut x = b;
        while let Node::Labeled(_, n) = self.nodes[x as usize] {
            x = n;
        }
        if x != b && matches!(self.nodes[x as usize], Node::FuncDecl(_)) {
            return err(
                self.pos[x as usize],
                "In non-strict mode code, functions can only be declared at top level or inside a block",
            );
        }
        Ok(b)
    }
    fn statement(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        let kw = match self.lx.tok {
            t!("{") => {
                self.depth += 1;
                let b = self.block();
                self.depth = self.depth.saturating_sub(1);
                return b;
            }
            t!(";") => {
                self.next()?;
                return Ok(self.add(Node::Empty, pos));
            }
            Tok::Kw(k) if !self.lx.escaped => k,
            Tok::Name(s) => {
                let labeled = self.look(|p| {
                    p.next()?;
                    Ok(p.is(t!(":")))
                });
                if labeled.unwrap_or(false) {
                    return self.labeled(s);
                }
                return self.expr_statement();
            }
            _ => return self.expr_statement(),
        };
        match kw {
            Kw::Var => {
                let d = self.var_decl(DeclKind::Var, true)?;
                self.semicolon()?;
                Ok(d)
            }
            Kw::If => {
                self.next()?;
                let test = self.paren_expr()?;
                let a = self.arm()?;
                let b = if self.eat(Tok::Kw(Kw::Else))? {
                    Some(self.arm()?)
                } else {
                    None
                };
                Ok(self.add(Node::If(test, a, b), pos))
            }
            Kw::For => self.for_statement(),
            Kw::While => {
                self.next()?;
                let test = self.paren_expr()?;
                let body = self.loop_body()?;
                Ok(self.add(Node::While(test, body), pos))
            }
            Kw::Do => {
                self.next()?;
                let body = self.loop_body()?;
                self.expect(Tok::Kw(Kw::While))?;
                let test = self.paren_expr()?;
                self.eat(t!(";"))?;
                Ok(self.add(Node::DoWhile(body, test), pos))
            }
            Kw::Return => {
                if !self.c.func {
                    return err(pos, "Illegal return statement");
                }
                self.next()?;
                let v =
                    if self.is(t!(";")) || self.is(t!("}")) || self.is(Tok::Eof) || self.lx.newline
                    {
                        None
                    } else {
                        Some(self.expression()?)
                    };
                self.semicolon()?;
                Ok(self.add(Node::Return(v), pos))
            }
            Kw::Break | Kw::Continue => {
                self.next()?;
                let mut label = None;
                if let Tok::Name(s) = self.lx.tok
                    && !self.lx.newline
                {
                    let found = self.labels.iter().rev().find(|l| l.0 == s).copied();
                    match found {
                        None => {
                            let n = self.cx.text(s);
                            return err(self.lx.start, format!("Undefined label '{n}'"));
                        }
                        Some((_, false)) if kw == Kw::Continue => {
                            return err(
                                self.lx.start,
                                "Illegal continue statement: the label is not of a loop",
                            );
                        }
                        _ => {}
                    }
                    label = Some(s);
                    self.next()?;
                } else if !(self.c.in_loop || kw == Kw::Break && self.c.in_switch) {
                    let w = if kw == Kw::Break { "break" } else { "continue" };
                    return err(pos, format!("Illegal {w} statement"));
                }
                self.semicolon()?;
                Ok(self.add(
                    if kw == Kw::Break {
                        Node::Break(label)
                    } else {
                        Node::Continue(label)
                    },
                    pos,
                ))
            }
            Kw::Throw => {
                self.next()?;
                if self.lx.newline {
                    return err(pos, "Illegal newline after throw");
                }
                let v = self.expression()?;
                self.semicolon()?;
                Ok(self.add(Node::Throw(v), pos))
            }
            Kw::Try => {
                self.next()?;
                self.depth += 1;
                let block = self.block()?;
                let (mut param, mut handler, mut finalizer) = (None, None, None);
                if self.eat(Tok::Kw(Kw::Catch))? {
                    if self.eat(t!("("))? {
                        param = Some(self.binding_target()?);
                        self.expect(t!(")"))?;
                    }
                    handler = Some(self.block()?);
                }
                if self.eat(Tok::Kw(Kw::Finally))? {
                    finalizer = Some(self.block()?);
                }
                self.depth = self.depth.saturating_sub(1);
                if handler.is_none() && finalizer.is_none() {
                    return err(self.lx.start, "Missing catch or finally after try");
                }
                Ok(self.add(
                    Node::Try {
                        block,
                        param,
                        handler,
                        finalizer,
                    },
                    pos,
                ))
            }
            Kw::Switch => {
                self.next()?;
                let v = self.paren_expr()?;
                self.expect(t!("{"))?;
                let c = self.c;
                self.c.in_switch = true;
                self.depth += 1;
                let mut cases = vec![];
                let mut default = false;
                while !self.eat(t!("}"))? {
                    let test = if self.eat(Tok::Kw(Kw::Default))? {
                        if default {
                            return err(
                                self.lx.prev_end,
                                "More than one default clause in switch statement",
                            );
                        }
                        default = true;
                        None
                    } else {
                        self.expect(Tok::Kw(Kw::Case))?;
                        Some(self.expression()?)
                    };
                    self.expect(t!(":"))?;
                    let mut body = vec![];
                    while !matches!(self.lx.tok, t!("}") | Tok::Kw(Kw::Case | Kw::Default)) {
                        if self.using_decl(false)?.is_some() {
                            return err(self.lx.start, "'using' is not allowed directly in a case");
                        }
                        body.push(self.item()?);
                    }
                    cases.push((test, body));
                }
                self.depth = self.depth.saturating_sub(1);
                self.c.in_switch = c.in_switch;
                Ok(self.add(Node::Switch(v, cases), pos))
            }
            Kw::With => {
                if self.c.strict {
                    return err(pos, "Strict mode code may not include a with statement");
                }
                self.next()?;
                let o = self.paren_expr()?;
                let b = self.sub_statement()?;
                if self.labeled_function(b) {
                    return err(
                        pos,
                        "Labelled function declaration cannot appear as the body of a with",
                    );
                }
                Ok(self.add(Node::With(o, b), pos))
            }
            Kw::Debugger => {
                self.next()?;
                self.semicolon()?;
                Ok(self.add(Node::Empty, pos))
            }
            Kw::Import => {
                let call = self.look(|p| {
                    p.next()?;
                    Ok(matches!(p.lx.tok, t!("(") | t!(".")))
                })?;
                if !call {
                    return err(pos, "Cannot use import statement outside a module");
                }
                self.expr_statement()
            }
            Kw::Function | Kw::Class | Kw::Const => self.unexpected(),
            _ => self.expr_statement(),
        }
    }
    fn labeled_function(&self, mut x: N) -> bool {
        while let Node::Labeled(_, n) = self.nodes[x as usize] {
            x = n;
        }
        matches!(self.nodes[x as usize], Node::FuncDecl(_))
    }
    fn expr_statement(&mut self) -> P<N> {
        let pos = self.lx.start;
        if self.is_name(atom::let_) {
            let bad = self.look(|p| {
                p.next()?;
                Ok(p.is(t!("[")))
            })?;
            if bad {
                return err(
                    pos,
                    "Lexical declaration cannot appear in a single-statement context",
                );
            }
        }
        let e = self.expression()?;
        self.semicolon()?;
        Ok(self.add(Node::Expr(e), pos))
    }
    fn labeled(&mut self, s: Str) -> P<N> {
        let pos = self.lx.start;
        if let Some(m) = self.reserved(s) {
            return err(pos, m);
        }
        if self.labels.iter().any(|l| l.0 == s) {
            let n = self.cx.text(s);
            return err(pos, format!("Label '{n}' has already been declared"));
        }
        self.next()?;
        self.next()?;
        // It is the label of a loop if one comes after it and maybe other labels.
        let is_loop = self.look(|p| {
            while let Tok::Name(_) = p.lx.tok {
                p.next()?;
                if !p.eat(t!(":"))? {
                    return Ok(false);
                }
            }
            Ok(matches!(p.lx.tok, Tok::Kw(Kw::For | Kw::While | Kw::Do)))
        });
        self.labels.push((s, is_loop.unwrap_or(false)));
        let body = if self.is_kw(Kw::Function) {
            if self.c.strict {
                return err(
                    self.lx.start,
                    "In strict mode code, functions can only be declared at top level or inside a block.",
                );
            }
            let at = self.lx.start;
            let f = self.function_decl(at, false)?;
            if let Node::FuncDecl(i) = self.nodes[f as usize]
                && self.funcs[i as usize].generator
            {
                return err(
                    at,
                    "Generators can only be declared at the top level or inside a block",
                );
            }
            f
        } else {
            self.sub_statement()?
        };
        self.labels.pop();
        Ok(self.add(Node::Labeled(s, body), pos))
    }
    fn paren_expr(&mut self) -> P<N> {
        self.expect(t!("("))?;
        let e = self.expression()?;
        self.expect(t!(")"))?;
        Ok(e)
    }
    fn for_statement(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        let mut is_await = false;
        if self.is_name(atom::await_) {
            if !self.c.is_async {
                return self.unexpected();
            }
            self.note_await(self.lx.start)?;
            self.next()?;
            is_await = true;
        }
        self.expect(t!("("))?;
        self.depth += 1;
        let r = self.for_rest(pos, is_await);
        self.depth = self.depth.saturating_sub(1);
        r
    }
    fn for_rest(&mut self, pos: u32, is_await: bool) -> P<N> {
        let start = self.lx.start;
        let decl = if self.is_kw(Kw::Var) {
            Some(DeclKind::Var)
        } else if self.is_kw(Kw::Const) {
            Some(DeclKind::Const)
        } else if self.is_name(atom::let_) {
            let d = self.look(|p| {
                p.next()?;
                Ok(match p.lx.tok {
                    Tok::Name(_) | t!("[") | t!("{") => true,
                    Tok::Kw(k) => !matches!(k, Kw::In | Kw::InstanceOf),
                    _ => false,
                })
            })?;
            d.then_some(DeclKind::Let)
        } else {
            self.using_decl(true)?
        };
        let mut init = None;
        if let Some(kind) = decl {
            if kind == DeclKind::AwaitUsing {
                self.note_await(start)?;
                self.next()?;
            }
            self.in_ok = false;
            let d = self.var_decl(kind, false);
            self.in_ok = true;
            let d = d?;
            let Node::Var(_, list) = &self.nodes[d as usize] else {
                return self.unexpected();
            };
            let (one, first) = (list.len() == 1, list[0]);
            let of = self.is_name(atom::of);
            if of || self.is_kw(Kw::In) {
                if !one {
                    return err(
                        start,
                        "Invalid left-hand side in for loop: Must have a single binding.",
                    );
                }
                if first.1.is_some() {
                    let ident = matches!(self.nodes[first.0 as usize], Node::Ident(_));
                    if of || self.c.strict || kind != DeclKind::Var || !ident {
                        return err(
                            start,
                            "for loop variable declaration may not have an initializer.",
                        );
                    }
                }
                if !of && matches!(kind, DeclKind::Using | DeclKind::AwaitUsing) {
                    return self.unexpected();
                }
                return self.for_each(pos, d, of, is_await);
            }
            let Node::Var(_, list) = self.nodes[d as usize].clone() else {
                return self.unexpected();
            };
            for (t, i) in list {
                let ident = matches!(self.nodes[t as usize], Node::Ident(_));
                if i.is_none() && (!ident || !matches!(kind, DeclKind::Var | DeclKind::Let)) {
                    return err(self.pos[t as usize], "Missing initializer in declaration");
                }
            }
            init = Some(d);
        } else if !self.is(t!(";")) {
            let let_first = self.is_name(atom::let_);
            let async_first = self.is_name(atom::async_);
            let cover = self.cover.take();
            self.in_ok = false;
            let e = self.expression_cover();
            self.in_ok = true;
            let e = e?;
            let of = self.is_name(atom::of);
            if of || self.is_kw(Kw::In) {
                if of
                    && (let_first
                        || async_first
                            && !is_await
                            && matches!(self.nodes[e as usize], Node::Ident(_))
                            && self.pos[e as usize] == start)
                {
                    return err(
                        start,
                        "The left-hand side of a for-of loop may not be this name",
                    );
                }
                self.cover = cover;
                if !matches!(self.nodes[e as usize], Node::Array(_) | Node::Object(_)) {
                    self.simple_target(e, false)?;
                }
                let left = self.to_pattern(e, false)?;
                return self.for_each(pos, left, of, is_await);
            }
            self.no_cover()?;
            self.cover = cover;
            init = Some(e);
        }
        if is_await {
            return self.unexpected();
        }
        self.expect(t!(";"))?;
        let test = if self.is(t!(";")) {
            None
        } else {
            Some(self.expression()?)
        };
        self.expect(t!(";"))?;
        let update = if self.is(t!(")")) {
            None
        } else {
            Some(self.expression()?)
        };
        self.expect(t!(")"))?;
        let body = self.loop_body()?;
        Ok(self.add(
            Node::For {
                init,
                test,
                update,
                body,
            },
            pos,
        ))
    }
    fn for_each(&mut self, pos: u32, left: N, of: bool, is_await: bool) -> P<N> {
        self.next()?;
        let right = if of {
            self.assign()?
        } else {
            self.expression()?
        };
        self.expect(t!(")"))?;
        let body = self.loop_body()?;
        if of {
            return Ok(self.add(
                Node::ForOf {
                    left,
                    right,
                    body,
                    is_await,
                },
                pos,
            ));
        }
        if is_await {
            return err(pos, "Unexpected token 'in'");
        }
        Ok(self.add(Node::ForIn { left, right, body }, pos))
    }

    // --- Functions.
    /// From the word `function`.
    fn function(&mut self, start: u32, is_async: bool, is_expr: bool) -> P<N> {
        self.deep()?;
        self.next()?;
        let generator = self.eat(t!("*"))?;
        let mut name = None;
        let c = self.c;
        if let Tok::Name(s) = self.lx.tok {
            // An expression names itself inside; a declaration, outside.
            if is_expr {
                self.c.is_async = is_async;
                self.c.generator = generator;
                self.c.static_block = false;
            }
            self.check_binding(s, self.lx.start)?;
            name = Some((s, self.lx.start));
            self.next()?;
            self.c = c;
        } else if !is_expr {
            return self.unexpected();
        }
        let mut f = self.func(FuncKind::Normal, start);
        f.is_expr = is_expr;
        f.is_async = is_async;
        f.generator = generator;
        f.name = name.map(|n| n.0);
        let i = self.function_rest(f)?;
        if let Some((s, at)) = name
            && self.funcs[i as usize].strict
        {
            self.c.strict = true;
            self.c.static_block &= !is_expr;
            self.check_binding(s, at)?;
            self.c = c;
        }
        Ok(self.add(Node::Function(i), start))
    }
    fn enter(&mut self, f: &Func) -> (Ctx, Vec<(Str, bool)>, u32, bool) {
        let c = self.c;
        let method = matches!(
            f.kind,
            FuncKind::Method
                | FuncKind::Getter
                | FuncKind::Setter
                | FuncKind::Ctor
                | FuncKind::DerivedCtor
        );
        self.c = Ctx {
            strict: c.strict,
            func: true,
            is_async: f.is_async,
            generator: f.generator,
            new_target: true,
            super_prop: method,
            super_call: f.kind == FuncKind::DerivedCtor,
            ..Ctx::default()
        };
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        (
            c,
            std::mem::take(&mut self.labels),
            std::mem::replace(&mut self.depth, 0),
            in_ok,
        )
    }
    /// Parameters and body.
    fn function_rest(&mut self, mut f: Func) -> P<u32> {
        let saved = self.enter(&f);
        let cover = self.cover.take();
        let slot = self.funcs.len() as u32;
        self.funcs.push(f.clone());
        self.expect(t!("("))?;
        let from = self.lx.start;
        self.c.params = true;
        while !self.is(t!(")")) {
            let pos = self.lx.start;
            if self.eat(t!("..."))? {
                let r = self.binding_target()?;
                f.params.push(self.add(Node::Rest(r), pos));
                if !self.is(t!(")")) {
                    return err(
                        self.lx.start,
                        "Rest parameter must be last formal parameter",
                    );
                }
                break;
            }
            f.params.push(self.binding_element()?);
            if f.params.len() > MAX_PARAMS {
                return err(pos, "Too many parameters");
            }
            if !self.is(t!(")")) {
                self.expect(t!(","))?;
            }
        }
        self.c.params = false;
        if self.suspend_at != NONE && self.suspend_at >= from {
            return err(
                self.suspend_at,
                "Yield or await expression not allowed in formal parameter",
            );
        }
        // `new Function` checks both places.
        f.scope = self.lx.start;
        self.next()?;
        f.body_scope = self.lx.start;
        match (f.kind, f.params.len()) {
            (FuncKind::Getter, 1..) => {
                return err(from, "Getter must not have any formal parameters.");
            }
            (FuncKind::Setter, n) if n != 1 => {
                return err(from, "Setter must have exactly one formal parameter.");
            }
            (FuncKind::Setter, _) if matches!(self.nodes[f.params[0] as usize], Node::Rest(_)) => {
                return err(
                    from,
                    "Setter function argument must not be a rest parameter",
                );
            }
            _ => {}
        }
        self.expect(t!("{"))?;
        self.body(&mut f)?;
        f.end = self.lx.end;
        self.suspend_at = NONE;
        self.leave(saved);
        self.next()?;
        self.cover = cover;
        self.funcs[slot as usize] = f;
        Ok(slot)
    }
    fn leave(&mut self, s: (Ctx, Vec<(Str, bool)>, u32, bool)) {
        (self.c, self.labels, self.depth, self.in_ok) = s;
    }
    /// Up to the closing brace, that stays as the current token.
    fn body(&mut self, f: &mut Func) -> P<()> {
        let (body, strict, _) = self.directives(Some(&f.params))?;
        f.body = body;
        f.strict = strict;
        while !self.is(t!("}")) {
            if self.is(Tok::Eof) {
                return self.unexpected();
            }
            let s = self.item()?;
            f.body.push(s);
        }
        self.finish_params(f)
    }
    fn finish_params(&mut self, f: &mut Func) -> P<()> {
        f.simple_params = f
            .params
            .iter()
            .all(|&n| matches!(self.nodes[n as usize], Node::Ident(_)));
        f.length = f
            .params
            .iter()
            .take_while(|&&n| !matches!(self.nodes[n as usize], Node::Default(..) | Node::Rest(_)))
            .count() as u32;
        let mut names = vec![];
        for &n in &f.params {
            f.param_exprs |= self.bound_names(n, &mut names);
        }
        let unique = f.strict || !f.simple_params || f.kind != FuncKind::Normal;
        let mut seen = FxSet::default();
        let strict = std::mem::replace(&mut self.c.strict, f.strict);
        for (s, at) in names {
            self.check_binding(s, at)?;
            if !seen.insert(s) && unique {
                return err(at, "Duplicate parameter name not allowed in this context");
            }
        }
        self.c.strict = strict;
        Ok(())
    }
    /// Collects the names of a pattern. True if it has expressions inside.
    fn bound_names(&self, n: N, out: &mut Vec<(Str, u32)>) -> bool {
        let mut exprs = false;
        let mut todo = vec![n];
        while let Some(n) = todo.pop() {
            match &self.nodes[n as usize] {
                Node::Ident(s) => out.push((*s, self.pos[n as usize])),
                Node::ArrayPat(v) | Node::ObjectPat(v) => todo.extend(v),
                Node::Prop {
                    value, computed, ..
                } => {
                    exprs |= computed;
                    todo.push(*value);
                }
                Node::Default(t, _) => {
                    exprs = true;
                    todo.push(*t);
                }
                Node::Rest(t) => todo.push(*t),
                _ => {}
            }
        }
        exprs
    }
    /// An arrow whose parameters have been read as an expression, with `=>` as the current token.
    fn arrow(&mut self, start: u32, params: Vec<N>, is_async: bool) -> P<N> {
        if self.lx.newline {
            return self.unexpected();
        }
        if self.suspend_at != NONE && self.suspend_at >= start {
            return err(
                self.suspend_at,
                "Yield or await expression not allowed in formal parameter",
            );
        }
        if is_async && self.await_name_at != NONE && self.await_name_at >= start {
            return err(self.await_name_at, "Unexpected reserved word 'await'");
        }
        let mut f = self.func(FuncKind::Arrow, start);
        f.is_async = is_async;
        for n in params {
            let p = match self.nodes[n as usize] {
                Node::Spread(x) => {
                    if matches!(self.nodes[x as usize], Node::Assign(..)) {
                        return err(
                            self.pos[x as usize],
                            "Rest parameter may not have a default initializer",
                        );
                    }
                    let x = self.to_pattern(x, true)?;
                    self.add(Node::Rest(x), self.pos[n as usize])
                }
                _ => self.to_pattern(n, true)?,
            };
            f.params.push(p);
            if f.params.len() > MAX_PARAMS {
                return err(self.pos[n as usize], "Too many parameters");
            }
        }
        let slot = self.funcs.len() as u32;
        self.funcs.push(f.clone());
        let c = self.c;
        let in_ok = self.in_ok;
        let labels = std::mem::take(&mut self.labels);
        let depth = std::mem::replace(&mut self.depth, 0);
        self.c = Ctx {
            func: true,
            is_async,
            generator: false,
            params: false,
            in_loop: false,
            in_switch: false,
            static_block: false,
            ..c
        };
        self.next()?;
        if self.is(t!("{")) {
            self.in_ok = true;
            self.next()?;
            self.body(&mut f)?;
            f.end = self.lx.end;
            self.c = c;
            self.in_ok = in_ok;
            self.next()?;
        } else {
            // A concise body may still say `await` in a static block of outside.
            f.concise = true;
            let e = self.assign()?;
            f.body = vec![e];
            self.finish_params(&mut f)?;
            f.end = self.lx.prev_end;
        }
        self.c = c;
        self.in_ok = in_ok;
        self.labels = labels;
        self.depth = depth;
        self.suspend_at = NONE;
        self.funcs[slot as usize] = f;
        Ok(self.add(Node::Function(slot), start))
    }

    // --- Classes.
    fn class(&mut self, decl: bool) -> P<Class> {
        self.deep()?;
        let start = self.lx.start;
        self.next()?;
        let c = self.c;
        self.c.strict = true;
        let mut name = None;
        if let Tok::Name(_) = self.lx.tok {
            name = Some(self.binding_name()?);
        } else if decl {
            return self.unexpected();
        }
        let mut parent = None;
        if self.eat(Tok::Kw(Kw::Extends))? {
            let at = self.lx.start;
            let p = self.lhs()?;
            if self.is_arrow(p) {
                return err(at, "Unexpected token '=>'");
            }
            parent = Some(p);
        }
        self.expect(t!("{"))?;
        let cover = self.cover.take();
        let mut out = Class {
            name,
            parent,
            constructor: None,
            members: vec![],
            split: false,
            start,
            end: 0,
        };
        // Name, whether it is static, and what it is.
        let mut private: Vec<(Str, bool, MemberKind)> = vec![];
        while !self.is(t!("}")) {
            if self.eat(t!(";"))? {
                continue;
            }
            self.member(&mut out, &mut private)?;
        }
        out.end = self.lx.end;
        out.split = !private.is_empty()
            && out
                .parent
                .is_some_and(|p| !matches!(self.nodes[p as usize], Node::Ident(_)));
        // The constructor is the class: its text is the one of the whole.
        let i = match out.constructor.map(|k| &self.nodes[k as usize]) {
            Some(Node::Function(i)) => *i,
            _ => {
                let mut f = self.func(
                    if out.parent.is_some() {
                        FuncKind::DerivedCtor
                    } else {
                        FuncKind::Ctor
                    },
                    start,
                );
                f.is_default = true;
                self.funcs.push(f);
                let i = self.funcs.len() as u32 - 1;
                out.constructor = Some(self.add(Node::Function(i), start));
                i
            }
        };
        self.funcs[i as usize].start = start;
        self.funcs[i as usize].end = out.end;
        self.c = c;
        self.next()?;
        self.cover = cover;
        Ok(out)
    }
    /// Whether the word just read is a modifier: something else follows that can be a name.
    fn modifier(&mut self, newline_ok: bool) -> P<bool> {
        Ok(!matches!(
            self.lx.tok,
            t!("(") | t!("=") | t!(";") | t!("}") | Tok::Eof
        ) && (newline_ok || !self.lx.newline))
    }
    fn member(&mut self, class: &mut Class, private: &mut Vec<(Str, bool, MemberKind)>) -> P<()> {
        let mut start = self.lx.start;
        let mut is_static = false;
        let mut key: Option<(N, bool)> = None;
        // Reads a word that may be a modifier or the very name of the member.
        macro_rules! word {
            ($s:expr, $newline:expr) => {
                if key.is_none() && self.is_name($s) {
                    let at = self.lx.start;
                    self.next()?;
                    // `get` and a line with `*g() {}`: a field and a generator.
                    let field = ($s == atom::get || $s == atom::set) && self.is(t!("*"));
                    if !field && self.modifier($newline)? {
                        true
                    } else {
                        key = Some((self.add(Node::Str($s), at), false));
                        false
                    }
                } else {
                    false
                }
            };
        }
        if word!(atom::static_, true) {
            is_static = true;
            if self.is(t!("{")) {
                let mut f = self.func(FuncKind::Field, start);
                f.strict = true;
                let saved = self.enter(&f);
                self.c.super_prop = true;
                self.c.func = false;
                self.c.no_arguments = true;
                self.c.static_block = true;
                let slot = self.funcs.len() as u32;
                self.funcs.push(f.clone());
                self.next()?;
                while !self.is(t!("}")) {
                    if self.is(Tok::Eof) {
                        return self.unexpected();
                    }
                    let s = self.item()?;
                    f.body.push(s);
                }
                f.end = self.lx.end;
                self.leave(saved);
                self.next()?;
                self.funcs[slot as usize] = f;
                let v = self.add(Node::Function(slot), start);
                class.members.push(Member {
                    kind: MemberKind::StaticBlock,
                    is_static,
                    computed: false,
                    key: 0,
                    value: Some(v),
                });
                return Ok(());
            }
            start = self.lx.start;
        }
        let mut kind = MemberKind::Method;
        let (mut is_async, mut generator) = (false, false);
        if word!(atom::async_, false) {
            is_async = true;
        }
        if key.is_none() && self.eat(t!("*"))? {
            generator = true;
        }
        if !is_async && !generator {
            if word!(atom::get, true) {
                kind = MemberKind::Get;
            } else if word!(atom::set, true) {
                kind = MemberKind::Set;
            } else if word!(atom::accessor, false) {
                kind = MemberKind::Accessor;
            }
        }
        let at = self.lx.start;
        let (key, computed) = match key {
            Some(k) => k,
            None => {
                if let Tok::Private(s) = self.lx.tok {
                    if s == atom::private_constructor {
                        return err(
                            at,
                            "Classes may not have a private field named '#constructor'",
                        );
                    }
                    self.next()?;
                    (self.add(Node::PrivateName(s), at), false)
                } else {
                    self.prop_key()?
                }
            }
        };
        let named =
            |s: Str, p: &Self| !computed && matches!(p.nodes[key as usize], Node::Str(k) if k == s);
        if self.is(t!("(")) && kind != MemberKind::Accessor {
            let is_ctor = !is_static && named(atom::constructor, self);
            if is_ctor {
                if kind != MemberKind::Method || is_async || generator {
                    return err(
                        at,
                        "Class constructor may not be an accessor, a generator or async",
                    );
                }
                if class.constructor.is_some() {
                    return err(at, "A class may only have one constructor");
                }
            }
            if is_static && named(atom::prototype, self) {
                return err(
                    at,
                    "Classes may not have a static property named 'prototype'",
                );
            }
            let fk = match kind {
                MemberKind::Get => FuncKind::Getter,
                MemberKind::Set => FuncKind::Setter,
                _ if is_ctor && class.parent.is_some() => FuncKind::DerivedCtor,
                _ if is_ctor => FuncKind::Ctor,
                _ => FuncKind::Method,
            };
            let mut f = self.func(fk, start);
            f.is_async = is_async;
            f.generator = generator;
            let i = self.function_rest(f)?;
            let v = self.add(Node::Function(i), start);
            if is_ctor {
                class.constructor = Some(v);
                return Ok(());
            }
            self.private_once(private, key, is_static, kind)?;
            class.members.push(Member {
                kind,
                is_static,
                computed,
                key,
                value: Some(v),
            });
            return Ok(());
        }
        if is_async || generator || matches!(kind, MemberKind::Get | MemberKind::Set) {
            return self.unexpected();
        }
        if named(atom::constructor, self) || is_static && named(atom::prototype, self) {
            return err(at, "Classes may not have a field with this name");
        }
        if kind != MemberKind::Accessor {
            kind = MemberKind::Field;
        }
        let mut value = None;
        if self.is(t!("=")) {
            let mut f = self.func(FuncKind::Field, self.lx.end);
            f.strict = true;
            f.concise = true;
            let saved = self.enter(&f);
            self.c.super_prop = true;
            self.c.no_arguments = true;
            let slot = self.funcs.len() as u32;
            self.funcs.push(f.clone());
            self.next()?;
            let e = self.assign()?;
            f.body = vec![e];
            f.end = self.lx.prev_end;
            self.leave(saved);
            self.funcs[slot as usize] = f;
            value = Some(self.add(Node::Function(slot), at));
        }
        self.semicolon()?;
        self.private_once(private, key, is_static, MemberKind::Field)?;
        class.members.push(Member {
            kind,
            is_static,
            computed,
            key,
            value,
        });
        Ok(())
    }
    fn private_once(
        &self,
        all: &mut Vec<(Str, bool, MemberKind)>,
        key: N,
        st: bool,
        kind: MemberKind,
    ) -> P<()> {
        let Node::PrivateName(s) = self.nodes[key as usize] else {
            return Ok(());
        };
        let pair = |k| {
            matches!(
                (k, kind),
                (MemberKind::Get, MemberKind::Set) | (MemberKind::Set, MemberKind::Get)
            )
        };
        if all.iter().any(|x| x.0 == s && (x.1 != st || !pair(x.2)))
            || all.iter().filter(|x| x.0 == s).count() > 1
        {
            return err(
                self.pos[key as usize],
                "Private name has already been declared",
            );
        }
        all.push((s, st, kind));
        Ok(())
    }

    // --- Expressions.
    fn no_cover(&mut self) -> P<()> {
        match self.cover {
            Some((at, m)) => err(at, m),
            None => Ok(()),
        }
    }
    pub fn expression(&mut self) -> P<N> {
        let old = self.cover.take();
        let e = self.expression_cover()?;
        self.no_cover()?;
        self.cover = old;
        Ok(e)
    }
    fn expression_cover(&mut self) -> P<N> {
        let pos = self.lx.start;
        let e = self.assign_cover()?;
        if !self.is(t!(",")) {
            return Ok(e);
        }
        let mut v = vec![e];
        while self.eat(t!(","))? {
            v.push(self.assign_cover()?);
        }
        Ok(self.add(Node::Seq(v), pos))
    }
    fn assign(&mut self) -> P<N> {
        let old = self.cover.take();
        let e = self.assign_cover()?;
        self.no_cover()?;
        self.cover = old;
        Ok(e)
    }
    fn assign_cover(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        if self.c.generator && self.is(Tok::Name(atom::yield_)) {
            return self.yield_expr();
        }
        let old = self.cover.take();
        let e = self.conditional()?;
        if let (t!("=>"), Node::Ident(_)) = (self.lx.tok, &self.nodes[e as usize])
            && self.pos[e as usize] == pos
        {
            self.cover = old;
            return self.arrow(pos, vec![e], false);
        }
        let op = match self.lx.tok {
            t!("=") => AssignOp::Plain,
            t!("+=") => AssignOp::Bin(BinOp::Add),
            t!("-=") => AssignOp::Bin(BinOp::Sub),
            t!("*=") => AssignOp::Bin(BinOp::Mul),
            t!("/=") => AssignOp::Bin(BinOp::Div),
            t!("%=") => AssignOp::Bin(BinOp::Mod),
            t!("**=") => AssignOp::Bin(BinOp::Exp),
            t!("<<=") => AssignOp::Bin(BinOp::Shl),
            t!(">>=") => AssignOp::Bin(BinOp::Shr),
            t!(">>>=") => AssignOp::Bin(BinOp::Ushr),
            t!("&=") => AssignOp::Bin(BinOp::BitAnd),
            t!("|=") => AssignOp::Bin(BinOp::BitOr),
            t!("^=") => AssignOp::Bin(BinOp::BitXor),
            t!("&&=") => AssignOp::Log(LogOp::And),
            t!("||=") => AssignOp::Log(LogOp::Or),
            t!("??=") => AssignOp::Log(LogOp::Nullish),
            _ => {
                self.cover = old.or(self.cover);
                return Ok(e);
            }
        };
        if matches!(self.nodes[e as usize], Node::Function(i) if self.funcs[i as usize].kind == FuncKind::Arrow)
        {
            return self.unexpected();
        }
        let target = if op == AssignOp::Plain
            && matches!(self.nodes[e as usize], Node::Array(_) | Node::Object(_))
        {
            self.cover = None;
            self.to_pattern(e, false)?
        } else {
            self.no_cover()?;
            self.simple_target(e, matches!(op, AssignOp::Log(_)))?;
            e
        };
        let at = self.lx.start;
        self.next()?;
        let v = self.assign()?;
        self.cover = old;
        Ok(self.add(
            Node::Assign(op, target, v),
            if op == AssignOp::Plain { pos } else { at },
        ))
    }
    /// Whether `e` can be assigned to. A call can, in sloppy code, and it fails when it runs: old pages do it.
    fn simple_target(&mut self, e: N, strict_call: bool) -> P<()> {
        let mut x = e;
        while let Node::Paren(n) = self.nodes[x as usize] {
            x = n;
        }
        match &self.nodes[x as usize] {
            Node::Ident(s) => {
                if self.c.strict && (*s == atom::eval || *s == atom::arguments) {
                    return err(
                        self.pos[x as usize],
                        "Unexpected eval or arguments in strict mode",
                    );
                }
                Ok(())
            }
            Node::Member { .. } | Node::Index { .. } | Node::Private { .. } => Ok(()),
            Node::Call { .. } if !self.c.strict && !strict_call => Ok(()),
            _ => err(self.pos[e as usize], "Invalid left-hand side in assignment"),
        }
    }
    /// Turns an expression that has been read into the pattern it was. `binding`: only names, for parameters.
    fn to_pattern(&mut self, n: N, binding: bool) -> P<N> {
        self.deep()?;
        let pos = self.pos[n as usize];
        match self.nodes[n as usize].clone() {
            Node::Ident(s) => {
                if binding {
                    self.check_binding(s, pos)?;
                } else {
                    self.simple_target(n, false)?;
                }
            }
            Node::Member { .. } | Node::Index { .. } | Node::Private { .. } if !binding => {}
            Node::Paren(x)
                if !binding
                    && !matches!(self.nodes[x as usize], Node::Array(_) | Node::Object(_)) =>
            {
                self.simple_target(x, true)?;
                return Ok(x);
            }
            Node::Array(v) => {
                let last = v.len();
                let mut out = vec![];
                for (i, &x) in v.iter().enumerate() {
                    out.push(match self.nodes[x as usize] {
                        Node::Elision => x,
                        Node::Spread(r) => {
                            if i + 1 != last || self.trailing_comma.contains(&n) {
                                return err(pos, "Rest element must be last element");
                            }
                            if matches!(self.nodes[r as usize], Node::Assign(..)) {
                                return err(pos, "Rest element may not have an initializer");
                            }
                            let r = self.to_pattern(r, binding)?;
                            self.add(Node::Rest(r), self.pos[x as usize])
                        }
                        _ => self.to_element(x, binding)?,
                    });
                }
                self.nodes[n as usize] = Node::ArrayPat(out);
            }
            Node::Object(v) => {
                let last = v.len();
                let mut out = vec![];
                for (i, &x) in v.iter().enumerate() {
                    match self.nodes[x as usize].clone() {
                        Node::Spread(r) => {
                            if i + 1 != last || self.trailing_comma.contains(&n) {
                                return err(pos, "Rest element must be last element");
                            }
                            let ok = match self.nodes[r as usize] {
                                Node::Ident(_) => true,
                                Node::Member { .. } | Node::Index { .. } | Node::Private { .. } => {
                                    !binding
                                }
                                Node::Paren(_) => !binding,
                                _ => false,
                            };
                            if !ok {
                                return err(
                                    pos,
                                    "`...` must be followed by an assignable reference",
                                );
                            }
                            let r = self.to_pattern(r, binding)?;
                            out.push(self.add(Node::Rest(r), self.pos[x as usize]));
                        }
                        Node::Prop {
                            kind: kind @ (PropKind::Init | PropKind::Shorthand),
                            computed,
                            key,
                            value,
                        } => {
                            let value = self.to_element(value, binding)?;
                            self.nodes[x as usize] = Node::Prop {
                                kind,
                                computed,
                                key,
                                value,
                            };
                            out.push(x);
                        }
                        _ => {
                            return err(
                                self.pos[x as usize],
                                "Invalid destructuring assignment target",
                            );
                        }
                    }
                }
                self.nodes[n as usize] = Node::ObjectPat(out);
            }
            Node::Assign(AssignOp::Plain, ..) if binding => return self.to_element(n, binding),
            // Already converted, as the left side of an inner assignment.
            Node::ArrayPat(_) | Node::ObjectPat(_) if binding => {
                let mut todo = vec![n];
                while let Some(x) = todo.pop() {
                    match &self.nodes[x as usize] {
                        Node::ArrayPat(v) | Node::ObjectPat(v) => todo.extend(v),
                        Node::Prop { value, .. } => todo.push(*value),
                        Node::Default(t, _) | Node::Rest(t) => todo.push(*t),
                        Node::Ident(s) => self.check_binding(*s, self.pos[x as usize])?,
                        Node::Elision => {}
                        _ => {
                            return err(
                                self.pos[x as usize],
                                "Invalid destructuring assignment target",
                            );
                        }
                    }
                }
            }
            _ => return err(pos, "Invalid destructuring assignment target"),
        }
        Ok(n)
    }
    fn to_element(&mut self, n: N, binding: bool) -> P<N> {
        match self.nodes[n as usize] {
            Node::Assign(AssignOp::Plain, t, d) => {
                let t = self
                    .to_pattern(t, binding)
                    .or_else(|e| match self.nodes[t as usize] {
                        Node::ArrayPat(_) | Node::ObjectPat(_) if !binding => Ok(t),
                        _ => Err(e),
                    })?;
                Ok(self.add(Node::Default(t, d), self.pos[n as usize]))
            }
            Node::CoverInit(t, d) => {
                self.to_pattern(t, binding)?;
                Ok(self.add(Node::Default(t, d), self.pos[n as usize]))
            }
            _ => self.to_pattern(n, binding),
        }
    }
    fn yield_expr(&mut self) -> P<N> {
        let pos = self.lx.start;
        if self.lx.escaped {
            return self.unexpected();
        }
        if self.c.params {
            return err(pos, "Yield expression not allowed in formal parameter");
        }
        self.suspend_at = pos;
        self.next()?;
        let mut star = false;
        let mut arg = None;
        if !self.lx.newline {
            star = self.eat(t!("*"))?;
            let ends = matches!(
                self.lx.tok,
                t!(")")
                    | t!("]")
                    | t!("}")
                    | t!(",")
                    | t!(";")
                    | t!(":")
                    | Tok::Eof
                    | Tok::Kw(Kw::In)
            ) || self.is_name(atom::of) && !self.in_ok;
            if star || !ends {
                arg = Some(self.assign()?);
            }
        }
        self.suspend_at = pos;
        Ok(self.add(Node::Yield(arg, star), pos))
    }
    fn conditional(&mut self) -> P<N> {
        let pos = self.lx.start;
        let e = self.binary(0)?;
        if !self.is(t!("?")) {
            return Ok(e);
        }
        self.no_cover()?;
        self.next()?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let a = self.assign()?;
        self.in_ok = in_ok;
        self.expect(t!(":"))?;
        let b = self.assign()?;
        Ok(self.add(Node::Cond(e, a, b), pos))
    }
    fn binary_op(&self) -> Option<(u8, Result<BinOp, LogOp>)> {
        use BinOp::*;
        Some(match self.lx.tok {
            t!("??") => (1, Err(LogOp::Nullish)),
            t!("||") => (2, Err(LogOp::Or)),
            t!("&&") => (3, Err(LogOp::And)),
            t!("|") => (4, Ok(BitOr)),
            t!("^") => (5, Ok(BitXor)),
            t!("&") => (6, Ok(BitAnd)),
            t!("==") => (7, Ok(Eq)),
            t!("!=") => (7, Ok(Ne)),
            t!("===") => (7, Ok(StrictEq)),
            t!("!==") => (7, Ok(StrictNe)),
            t!("<") => (8, Ok(Lt)),
            t!("<=") => (8, Ok(Le)),
            t!(">") => (8, Ok(Gt)),
            t!(">=") => (8, Ok(Ge)),
            Tok::Kw(Kw::InstanceOf) if !self.lx.escaped => (8, Ok(InstanceOf)),
            Tok::Kw(Kw::In) if self.in_ok && !self.lx.escaped => (8, Ok(In)),
            t!("<<") => (9, Ok(Shl)),
            t!(">>") => (9, Ok(Shr)),
            t!(">>>") => (9, Ok(Ushr)),
            t!("+") => (10, Ok(Add)),
            t!("-") => (10, Ok(Sub)),
            t!("*") => (11, Ok(Mul)),
            t!("/") => (11, Ok(Div)),
            t!("%") => (11, Ok(Mod)),
            t!("**") => (12, Ok(Exp)),
            _ => return None,
        })
    }
    fn is_arrow(&self, n: N) -> bool {
        matches!(self.nodes[n as usize], Node::Function(i) if self.funcs[i as usize].kind == FuncKind::Arrow)
    }
    fn binary(&mut self, min: u8) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        let mut left = if let Tok::Private(s) = self.lx.tok {
            self.next()?;
            if min > 8 || !self.is_kw(Kw::In) || !self.in_ok {
                return self.unexpected();
            }
            self.next()?;
            let r = self.binary(9)?;
            if self.is_arrow(r) {
                return self.unexpected();
            }
            self.add(Node::PrivateIn(s, r), pos)
        } else {
            self.unary()?
        };
        while let Some((prec, op)) = self.binary_op() {
            if prec < min || prec == 0 {
                break;
            }
            self.no_cover()?;
            let at = self.lx.start;
            if self.is_arrow(left) {
                return self.unexpected();
            }
            if prec == 12 && matches!(self.nodes[left as usize], Node::Unary(..) | Node::Await(_)) {
                return err(
                    at,
                    "Unary operator used immediately before exponentiation expression. Parenthesis must be used to disambiguate operator precedence",
                );
            }
            self.next()?;
            let right = self.binary(if prec == 12 { 12 } else { prec + 1 })?;
            if self.is_arrow(right) {
                return self.unexpected();
            }
            self.no_cover()?;
            left = match op {
                Ok(o) => self.add(Node::Binary(o, left, right), at),
                Err(o) => {
                    let mixed = |n: N| match self.nodes[n as usize] {
                        Node::Logical(k, ..) => (k == LogOp::Nullish) != (o == LogOp::Nullish),
                        _ => false,
                    };
                    if mixed(left) || mixed(right) {
                        return err(at, "Cannot mix '??' with '&&' or '||' without parentheses");
                    }
                    self.add(Node::Logical(o, left, right), at)
                }
            };
        }
        Ok(left)
    }
    fn unary(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        let op = match self.lx.tok {
            t!("-") => UnOp::Neg,
            t!("+") => UnOp::Plus,
            t!("!") => UnOp::Not,
            t!("~") => UnOp::BitNot,
            Tok::Kw(Kw::Typeof) if !self.lx.escaped => UnOp::Typeof,
            Tok::Kw(Kw::Void) if !self.lx.escaped => UnOp::Void,
            Tok::Kw(Kw::Delete) if !self.lx.escaped => UnOp::Delete,
            t!("++") | t!("--") => {
                let inc = self.is(t!("++"));
                self.next()?;
                let arg = self.unary()?;
                self.no_cover()?;
                self.simple_target(arg, false)?;
                return Ok(self.add(
                    Node::Update {
                        inc,
                        prefix: true,
                        arg,
                    },
                    pos,
                ));
            }
            Tok::Name(atom::await_) if self.c.is_async => {
                if self.lx.escaped {
                    return self.unexpected();
                }
                self.note_await(pos)?;
                self.next()?;
                let e = self.unary()?;
                self.no_cover()?;
                self.suspend_at = pos;
                return Ok(self.add(Node::Await(e), pos));
            }
            _ => {
                let e = self.lhs()?;
                if matches!(self.lx.tok, t!("++") | t!("--")) && !self.lx.newline {
                    self.no_cover()?;
                    self.simple_target(e, false)?;
                    let inc = self.is(t!("++"));
                    self.next()?;
                    return Ok(self.add(
                        Node::Update {
                            inc,
                            prefix: false,
                            arg: e,
                        },
                        pos,
                    ));
                }
                return Ok(e);
            }
        };
        self.next()?;
        let e = self.unary()?;
        self.no_cover()?;
        if op == UnOp::Delete {
            let mut x = e;
            loop {
                match self.nodes[x as usize] {
                    Node::Paren(n) | Node::Chain(n) => x = n,
                    Node::Ident(_) if self.c.strict => {
                        return err(pos, "Delete of an unqualified identifier in strict mode.");
                    }
                    Node::Private { .. } => return err(pos, "Private fields can not be deleted"),
                    _ => break,
                }
            }
        }
        Ok(self.add(Node::Unary(op, e), pos))
    }
    fn note_await(&mut self, pos: u32) -> P<()> {
        if self.c.params {
            return err(
                pos,
                "Illegal await-expression in formal parameters of async function",
            );
        }
        if self.top_await() {
            self.module.has_await = true;
        }
        self.suspend_at = pos;
        Ok(())
    }
    /// Calls, members, templates.
    fn lhs(&mut self) -> P<N> {
        let pos = self.lx.start;
        let async_word = self.is_name(atom::async_);
        let mut e;
        if self.is_kw(Kw::Super) {
            self.next()?;
            e = self.add(Node::Super, pos);
            let ok = match self.lx.tok {
                t!("(") => self.c.super_call,
                t!(".") | t!("[") => self.c.super_prop,
                _ => false,
            };
            if !ok {
                return err(pos, "'super' keyword unexpected here");
            }
        } else if self.is_kw(Kw::Import) {
            e = self.import_expr()?;
        } else if self.is_kw(Kw::New) {
            e = self.new_expr()?;
        } else {
            e = self.primary()?;
            // An arrow is a whole expression: nothing hangs from it.
            if let Node::Function(i) = self.nodes[e as usize]
                && self.funcs[i as usize].kind == FuncKind::Arrow
                && self.pos[e as usize] == pos
            {
                return Ok(e);
            }
        }
        let mut chain = false;
        loop {
            let at = self.lx.start;
            match self.lx.tok {
                t!("(") => {
                    let maybe_arrow = async_word
                        && !self.lx.newline
                        && matches!(self.nodes[e as usize], Node::Ident(_))
                        && self.pos[e as usize] == pos;
                    if !maybe_arrow {
                        self.no_cover()?;
                        let args = self.args()?;
                        e = self.add(
                            Node::Call {
                                callee: e,
                                args,
                                optional: false,
                            },
                            self.pos[e as usize],
                        );
                        continue;
                    }
                    // `async (...)`: a call, or the parameters of an arrow.
                    let old = self.cover.take();
                    let (suspend, name) = (self.suspend_at, self.await_name_at);
                    self.suspend_at = NONE;
                    self.await_name_at = NONE;
                    self.next()?;
                    let in_ok = std::mem::replace(&mut self.in_ok, true);
                    let mut args = vec![];
                    let mut comma_after_rest = false;
                    while !self.is(t!(")")) {
                        let at = self.lx.start;
                        if self.eat(t!("..."))? {
                            let x = self.assign_cover()?;
                            args.push(self.add(Node::Spread(x), at));
                            comma_after_rest = self.is(t!(","));
                        } else {
                            args.push(self.assign_cover()?);
                        }
                        if !self.is(t!(")")) {
                            self.expect(t!(","))?;
                        }
                    }
                    self.in_ok = in_ok;
                    self.next()?;
                    if self.is(t!("=>")) && !self.lx.newline {
                        if comma_after_rest
                            || args
                                .iter()
                                .rev()
                                .skip(1)
                                .any(|&a| matches!(self.nodes[a as usize], Node::Spread(_)))
                        {
                            return err(at, "Rest parameter must be last formal parameter");
                        }
                        self.cover = old;
                        return self.arrow(pos, args, true);
                    }
                    self.no_cover()?;
                    self.cover = old;
                    if self.suspend_at == NONE {
                        self.suspend_at = suspend;
                    }
                    if self.await_name_at == NONE {
                        self.await_name_at = name;
                    }
                    e = self.add(
                        Node::Call {
                            callee: e,
                            args,
                            optional: false,
                        },
                        pos,
                    );
                }
                t!("?.") => {
                    self.no_cover()?;
                    if matches!(self.nodes[e as usize], Node::Super) {
                        return self.unexpected();
                    }
                    chain = true;
                    self.next()?;
                    let at = self.lx.start;
                    e = match self.lx.tok {
                        t!("(") => {
                            let args = self.args()?;
                            self.add(
                                Node::Call {
                                    callee: e,
                                    args,
                                    optional: true,
                                },
                                self.pos[e as usize],
                            )
                        }
                        t!("[") => {
                            let index = self.index()?;
                            self.add(
                                Node::Index {
                                    obj: e,
                                    index,
                                    optional: true,
                                },
                                at,
                            )
                        }
                        Tok::Template(..) => {
                            return err(at, "Invalid tagged template on optional chain");
                        }
                        _ => self.dot(e, true)?,
                    };
                }
                t!(".") => {
                    self.no_cover()?;
                    self.next()?;
                    e = self.dot(e, false)?;
                }
                t!("[") => {
                    self.no_cover()?;
                    let index = self.index()?;
                    e = self.add(
                        Node::Index {
                            obj: e,
                            index,
                            optional: false,
                        },
                        at,
                    );
                }
                Tok::Template(..) => {
                    if chain {
                        return err(at, "Invalid tagged template on optional chain");
                    }
                    self.no_cover()?;
                    let t = self.template(true)?;
                    e = self.add(Node::Tagged(e, t), pos);
                }
                _ => break,
            }
        }
        if chain {
            e = self.add(Node::Chain(e), pos);
        }
        Ok(e)
    }
    fn index(&mut self) -> P<N> {
        self.next()?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let i = self.expression()?;
        self.in_ok = in_ok;
        self.expect(t!("]"))?;
        Ok(i)
    }
    /// The name after a dot.
    fn dot(&mut self, obj: N, optional: bool) -> P<N> {
        let at = self.lx.start;
        let prop = match self.lx.tok {
            Tok::Name(s) => s,
            Tok::Kw(k) => self.word_atom(k),
            Tok::Private(name) => {
                if matches!(self.nodes[obj as usize], Node::Super) {
                    return err(at, "Unexpected private field");
                }
                self.next()?;
                return Ok(self.add(
                    Node::Private {
                        obj,
                        name,
                        optional,
                    },
                    at,
                ));
            }
            _ => return self.unexpected(),
        };
        self.next()?;
        Ok(self.add(
            Node::Member {
                obj,
                prop,
                optional,
            },
            at,
        ))
    }
    fn args(&mut self) -> P<Vec<N>> {
        self.next()?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let mut v = vec![];
        while !self.is(t!(")")) {
            let at = self.lx.start;
            if self.eat(t!("..."))? {
                let x = self.assign()?;
                v.push(self.add(Node::Spread(x), at));
            } else {
                v.push(self.assign()?);
            }
            if !self.is(t!(")")) {
                if !self.is(t!(",")) {
                    return err(self.lx.start, "missing ) after argument list");
                }
                self.next()?;
            }
        }
        self.in_ok = in_ok;
        self.next()?;
        Ok(v)
    }
    fn new_expr(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        self.next()?;
        if self.eat(t!("."))? {
            if !self.is_name(atom::target) || !self.c.new_target {
                return err(pos, "new.target expression is not allowed here");
            }
            self.next()?;
            return Ok(self.add(Node::NewTarget, pos));
        }
        let at = self.lx.start;
        let mut callee = if self.is_kw(Kw::New) {
            self.new_expr()?
        } else if self.is_kw(Kw::Super) {
            self.next()?;
            if !self.c.super_prop || !matches!(self.lx.tok, t!(".") | t!("[")) {
                return err(at, "'super' keyword unexpected here");
            }
            self.add(Node::Super, at)
        } else if self.is_kw(Kw::Import) {
            let e = self.import_expr()?;
            if !matches!(self.nodes[e as usize], Node::ImportMeta) {
                return err(at, "Cannot use new with import");
            }
            e
        } else {
            self.primary()?
        };
        if matches!(self.nodes[callee as usize], Node::Function(i) if self.funcs[i as usize].kind == FuncKind::Arrow)
        {
            return self.unexpected();
        }
        loop {
            let at = self.lx.start;
            match self.lx.tok {
                t!(".") => {
                    self.next()?;
                    callee = self.dot(callee, false)?;
                }
                t!("[") => {
                    let index = self.index()?;
                    callee = self.add(
                        Node::Index {
                            obj: callee,
                            index,
                            optional: false,
                        },
                        at,
                    );
                }
                Tok::Template(..) => {
                    let t = self.template(true)?;
                    callee = self.add(Node::Tagged(callee, t), at);
                }
                t!("?.") => return err(at, "Invalid optional chain from new expression"),
                _ => break,
            }
        }
        self.no_cover()?;
        let args = if self.is(t!("(")) {
            self.args()?
        } else {
            vec![]
        };
        Ok(self.add(Node::New(callee, args), pos))
    }
    fn import_expr(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        let mut phase = None;
        if self.eat(t!("."))? {
            if self.is_name(atom::meta) {
                if self.goal != Goal::Module {
                    return err(pos, "Cannot use 'import.meta' outside a module");
                }
                self.next()?;
                return Ok(self.add(Node::ImportMeta, pos));
            }
            match self.lx.tok {
                Tok::Name(s) if (s == atom::defer || s == atom::source) && !self.lx.escaped => {
                    phase = Some(s)
                }
                _ => return self.unexpected(),
            }
            self.next()?;
        }
        self.expect(t!("("))?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let spec = self.assign()?;
        let mut options = None;
        if self.eat(t!(","))? && !self.is(t!(")")) && phase.is_none() {
            options = Some(self.assign()?);
            self.eat(t!(","))?;
        }
        self.in_ok = in_ok;
        self.expect(t!(")"))?;
        Ok(self.add(
            Node::ImportCall {
                spec,
                options,
                phase,
            },
            pos,
        ))
    }
    fn template(&mut self, tagged: bool) -> P<N> {
        let pos = self.lx.start;
        let (mut parts, mut exprs) = (vec![], vec![]);
        loop {
            let Tok::Template(cooked, raw, last) = self.lx.tok else {
                return self.unexpected();
            };
            if cooked.is_none() && !tagged {
                return err(self.lx.start, "Invalid escape sequence in template");
            }
            parts.push((cooked, raw));
            self.next()?;
            if last {
                break;
            }
            let in_ok = std::mem::replace(&mut self.in_ok, true);
            exprs.push(self.expression()?);
            self.in_ok = in_ok;
            if !self.is(t!("}")) {
                return self.unexpected();
            }
            self.lx.retoken_template(self.cx)?;
            if let Tok::Template(a, b, _) = self.lx.tok {
                self.strings.insert(b);
                self.strings.extend(a);
            }
        }
        Ok(self.add(Node::Template(Box::new((parts, exprs))), pos))
    }
    fn primary(&mut self) -> P<N> {
        self.deep()?;
        let pos = self.lx.start;
        let tok = self.lx.tok;
        let node = match tok {
            Tok::Num(n) => {
                self.legacy_check()?;
                Node::Num(n)
            }
            Tok::Str(s) => {
                self.legacy_check()?;
                Node::Str(s)
            }
            Tok::BigInt(s) => Node::BigInt(s),
            Tok::Template(..) => return self.template(false),
            Tok::Name(s) => {
                if s == atom::async_ && !self.lx.escaped {
                    if self.is_async_function()? {
                        self.next()?;
                        return self.function(pos, true, true);
                    }
                    // `async x => ...`
                    let arrow = self.look(|p| {
                        p.next()?;
                        if p.lx.newline || !matches!(p.lx.tok, Tok::Name(_)) {
                            return Ok(false);
                        }
                        p.next()?;
                        Ok(p.is(t!("=>")))
                    });
                    if arrow.unwrap_or(false) {
                        self.next()?;
                        let at = self.lx.start;
                        let Tok::Name(s) = self.lx.tok else {
                            return self.unexpected();
                        };
                        if s == atom::await_ {
                            return self.unexpected();
                        }
                        self.check_binding(s, at)?;
                        let p = self.add(Node::Ident(s), at);
                        self.next()?;
                        return self.arrow(pos, vec![p], true);
                    }
                }
                if let Some(m) = self.reserved(s) {
                    return err(pos, m);
                }
                if s == atom::arguments && self.c.no_arguments {
                    return err(
                        pos,
                        "'arguments' is not allowed in class field initializer or static initialization block",
                    );
                }
                if s == atom::await_ {
                    self.await_name_at = pos;
                }
                Node::Ident(s)
            }
            t!("(") => return self.paren(),
            t!("[") => return self.array(),
            t!("{") => return self.object(),
            t!("/") | t!("/=") => {
                let (source, flags) = self.lx.retoken_regex(self.cx)?;
                self.strings.extend([source, flags]);
                let (s, f) = (self.cx.text(source), self.cx.text(flags));
                if let Err(m) = crate::regexp::check(&s, &f) {
                    return err(pos, format!("Invalid regular expression: /{s}/: {m}"));
                }
                Node::Regex(source, flags)
            }
            Tok::Kw(k) if !self.lx.escaped => match k {
                Kw::This => Node::This,
                Kw::Null => Node::Null,
                Kw::True => Node::Bool(true),
                Kw::False => Node::Bool(false),
                Kw::Function => return self.function(pos, false, true),
                Kw::Class => {
                    let c = self.class(false)?;
                    return Ok(self.add(Node::Class(Box::new(c)), pos));
                }
                _ => return self.unexpected(),
            },
            _ => return self.unexpected(),
        };
        self.next()?;
        Ok(self.add(node, pos))
    }
    /// A parenthesis: an expression inside, or the parameters of an arrow.
    fn paren(&mut self) -> P<N> {
        let pos = self.lx.start;
        let old = self.cover.take();
        let (suspend, name) = (self.suspend_at, self.await_name_at);
        self.suspend_at = NONE;
        self.await_name_at = NONE;
        self.next()?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let mut list = vec![];
        // Something that only parameters admit.
        let mut only_arrow = None;
        let first = self.lx.start;
        while !self.is(t!(")")) {
            let at = self.lx.start;
            only_arrow = None;
            if self.eat(t!("..."))? {
                let r = self.binding_target()?;
                list.push(self.add(Node::Spread(r), at));
                only_arrow = Some(at);
                if !self.is(t!(")")) {
                    return err(
                        self.lx.start,
                        "Rest parameter must be last formal parameter",
                    );
                }
                break;
            }
            list.push(self.assign_cover()?);
            if self.is(t!(")")) {
                break;
            }
            only_arrow = Some(self.lx.start);
            self.expect(t!(","))?;
        }
        self.in_ok = in_ok;
        self.next()?;
        if self.is(t!("=>")) && !self.lx.newline {
            self.cover = old;
            let f = self.arrow(pos, list, false)?;
            // What was said before in the parameters of an arrow around still counts.
            if self.suspend_at == NONE {
                self.suspend_at = suspend;
            }
            if name != NONE {
                self.await_name_at = name;
            }
            return Ok(f);
        }
        if list.is_empty() {
            return self.unexpected();
        }
        if let Some(at) = only_arrow {
            return err(at, "Unexpected token");
        }
        self.no_cover()?;
        self.cover = old;
        if self.suspend_at == NONE {
            self.suspend_at = suspend;
        }
        if self.await_name_at == NONE {
            self.await_name_at = name;
        }
        let e = if list.len() == 1 {
            list[0]
        } else {
            self.add(Node::Seq(list), first)
        };
        Ok(self.add(Node::Paren(e), pos))
    }
    fn array(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let mut v = vec![];
        let mut trailing = false;
        while !self.is(t!("]")) {
            let at = self.lx.start;
            if self.eat(t!(","))? {
                v.push(self.add(Node::Elision, at));
                continue;
            }
            let spread = self.eat(t!("..."))?;
            let mut x = self.assign_cover()?;
            if spread {
                x = self.add(Node::Spread(x), at);
            }
            v.push(x);
            if !self.is(t!("]")) {
                self.expect(t!(","))?;
                trailing = spread && self.is(t!("]"));
            }
        }
        self.in_ok = in_ok;
        self.next()?;
        let n = self.add(Node::Array(v), pos);
        if trailing {
            self.trailing_comma.insert(n);
        }
        Ok(n)
    }
    /// The name of a property, and whether it is computed.
    fn prop_key(&mut self) -> P<(N, bool)> {
        let pos = self.lx.start;
        let node = match self.lx.tok {
            Tok::Name(s) => Node::Str(s),
            Tok::Str(s) => {
                self.legacy_check()?;
                Node::Str(s)
            }
            Tok::Kw(k) => Node::Str(self.word_atom(k)),
            Tok::Num(n) => {
                self.legacy_check()?;
                Node::Num(n)
            }
            Tok::BigInt(s) => Node::Str(s),
            t!("[") => {
                self.next()?;
                let in_ok = std::mem::replace(&mut self.in_ok, true);
                let e = self.assign()?;
                self.in_ok = in_ok;
                self.expect(t!("]"))?;
                return Ok((e, true));
            }
            _ => return self.unexpected(),
        };
        self.next()?;
        Ok((self.add(node, pos), false))
    }
    fn object(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        let in_ok = std::mem::replace(&mut self.in_ok, true);
        let mut v = vec![];
        let mut proto = false;
        let mut trailing = false;
        while !self.is(t!("}")) {
            let at = self.lx.start;
            if self.eat(t!("..."))? {
                let x = self.assign_cover()?;
                v.push(self.add(Node::Spread(x), at));
                trailing = self.is(t!(","));
            } else {
                v.push(self.property(&mut proto)?);
            }
            if !self.is(t!("}")) {
                self.expect(t!(","))?;
            }
        }
        self.in_ok = in_ok;
        self.next()?;
        let n = self.add(Node::Object(v), pos);
        if trailing {
            self.trailing_comma.insert(n);
        }
        Ok(n)
    }
    fn property(&mut self, proto: &mut bool) -> P<N> {
        let start = self.lx.start;
        let (mut is_async, mut generator) = (false, false);
        let mut fk = FuncKind::Method;
        let mut kind = PropKind::Method;
        let mut tok = self.lx.tok;
        let mut key = None;
        let ends = |p: &Self| matches!(p.lx.tok, t!("(") | t!(":") | t!(",") | t!("}") | t!("="));
        if self.is_name(atom::async_) {
            self.next()?;
            if ends(self) {
                key = Some((self.add(Node::Str(atom::async_), start), false));
            } else if self.lx.newline {
                return self.unexpected();
            } else {
                is_async = true;
            }
        }
        if key.is_none() && self.eat(t!("*"))? {
            generator = true;
        }
        if key.is_none() && !is_async && !generator {
            for (name, f, k) in [
                (atom::get, FuncKind::Getter, PropKind::Get),
                (atom::set, FuncKind::Setter, PropKind::Set),
            ] {
                if self.is_name(name) {
                    self.next()?;
                    if ends(self) {
                        key = Some((self.add(Node::Str(name), start), false));
                    } else {
                        (fk, kind) = (f, k);
                    }
                    break;
                }
            }
        }
        let key_at = self.lx.start;
        let (key, computed) = match key {
            Some(k) => k,
            None => {
                tok = self.lx.tok;
                self.prop_key()?
            }
        };
        if self.is(t!("(")) || is_async || generator || kind != PropKind::Method {
            let mut f = self.func(fk, start);
            f.is_async = is_async;
            f.generator = generator;
            let i = self.function_rest(f)?;
            let value = self.add(Node::Function(i), start);
            return Ok(self.add(
                Node::Prop {
                    kind,
                    computed,
                    key,
                    value,
                },
                start,
            ));
        }
        if self.eat(t!(":"))? {
            if !computed && matches!(self.nodes[key as usize], Node::Str(s) if s == atom::proto) {
                if *proto && self.cover.is_none() {
                    self.cover = Some((
                        start,
                        "Duplicate __proto__ fields are not allowed in object literals",
                    ));
                }
                *proto = true;
            }
            let value = self.assign_cover()?;
            return Ok(self.add(
                Node::Prop {
                    kind: PropKind::Init,
                    computed,
                    key,
                    value,
                },
                start,
            ));
        }
        // `{a}` or `{a = 1}`.
        let Tok::Name(s) = tok else {
            return self.unexpected();
        };
        if let Some(m) = self.reserved(s) {
            return err(key_at, m);
        }
        if s == atom::arguments && self.c.no_arguments {
            return err(
                key_at,
                "'arguments' is not allowed in class field initializer or static initialization block",
            );
        }
        if s == atom::await_ {
            self.await_name_at = start;
        }
        let mut value = self.add(Node::Ident(s), start);
        if self.is(t!("=")) {
            if self.cover.is_none() {
                self.cover = Some((self.lx.start, "Invalid shorthand property initializer"));
            }
            self.next()?;
            let d = self.assign()?;
            value = self.add(Node::CoverInit(value, d), start);
        }
        Ok(self.add(
            Node::Prop {
                kind: PropKind::Shorthand,
                computed: false,
                key,
                value,
            },
            start,
        ))
    }

    // --- Modules.
    fn module_item(&mut self) -> P<N> {
        if self.is_kw(Kw::Import) {
            let call = self.look(|p| {
                p.next()?;
                Ok(matches!(p.lx.tok, t!("(") | t!(".")))
            })?;
            if !call {
                return self.import_decl();
            }
        }
        if self.is_kw(Kw::Export) {
            return self.export_decl();
        }
        self.item()
    }
    /// `from "x" with {...}`, or only what goes after `from`.
    fn request(&mut self, from: bool) -> P<u32> {
        if from {
            if !self.is_name(atom::from) {
                return self.unexpected();
            }
            self.next()?;
        }
        let Tok::Str(spec) = self.lx.tok else {
            return self.unexpected();
        };
        self.next()?;
        let mut attrs = vec![];
        if self.is_kw(Kw::With) {
            self.next()?;
            self.expect(t!("{"))?;
            while !self.eat(t!("}"))? {
                let at = self.lx.start;
                let k = match self.lx.tok {
                    Tok::Name(s) | Tok::Str(s) => s,
                    Tok::Kw(k) => self.word_atom(k),
                    _ => return self.unexpected(),
                };
                self.next()?;
                self.expect(t!(":"))?;
                let Tok::Str(v) = self.lx.tok else {
                    return self.unexpected();
                };
                self.next()?;
                if attrs.iter().any(|a: &(Str, Str)| a.0 == k) {
                    return err(at, "Import attributes has a duplicate key");
                }
                attrs.push((k, v));
                if !self.is(t!("}")) {
                    self.expect(t!(","))?;
                }
            }
        }
        let r = (spec, attrs);
        let list = &mut self.module.requests;
        let i = list.iter().position(|x| *x == r).unwrap_or_else(|| {
            list.push(r);
            list.len() - 1
        });
        Ok(i as u32)
    }
    /// A name in a list of imports or exports, which may be a string.
    fn module_name(&mut self) -> P<(Str, bool)> {
        let r = match self.lx.tok {
            Tok::Name(s) => (s, self.reserved(s).is_none()),
            Tok::Kw(k) => (self.word_atom(k), false),
            Tok::Str(s) => {
                let t = self.cx.text(s);
                if t.code_points().any(|c| (0xD800..0xE000).contains(&c)) {
                    return err(
                        self.lx.start,
                        "Invalid module export name: contains unpaired surrogate character",
                    );
                }
                (s, false)
            }
            _ => return self.unexpected(),
        };
        self.next()?;
        Ok(r)
    }
    fn import_decl(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        if let Tok::Str(_) = self.lx.tok {
            self.request(false)?;
            self.semicolon()?;
            return Ok(self.add(Node::Empty, pos));
        }
        let mut names: Vec<(Option<Str>, Str, u32)> = vec![];
        if let Tok::Name(_) = self.lx.tok {
            let at = self.lx.start;
            let s = self.binding_name()?;
            names.push((Some(atom::default), s, at));
            if (!self.is_name(atom::from)
                || self.look(|p| {
                    p.next()?;
                    Ok(p.is_name(atom::from))
                })?)
                && !self.is(t!(","))
            {
                return self.unexpected();
            }
            if self.eat(t!(","))? && !matches!(self.lx.tok, t!("*") | t!("{")) {
                return self.unexpected();
            }
        }
        if self.eat(t!("*"))? {
            if !self.is_name(atom::as_) {
                return self.unexpected();
            }
            self.next()?;
            let at = self.lx.start;
            let s = self.binding_name()?;
            names.push((None, s, at));
        } else if self.eat(t!("{"))? {
            while !self.eat(t!("}"))? {
                let at = self.lx.start;
                let (name, ok) = self.module_name()?;
                let mut local = name;
                if self.is_name(atom::as_) {
                    self.next()?;
                    local = self.binding_name()?;
                } else if !ok {
                    return err(at, "Unexpected reserved word or string in import list");
                } else {
                    self.check_binding(local, at)?;
                }
                names.push((Some(name), local, at));
                if !self.is(t!("}")) {
                    self.expect(t!(","))?;
                }
            }
        }
        let r = self.request(true)?;
        self.semicolon()?;
        for (name, local, at) in names {
            self.module.imports.push((r, name, local, at));
        }
        Ok(self.add(Node::Empty, pos))
    }
    fn export_name(&mut self, s: Str, at: u32) -> P<()> {
        let m = &self.module;
        if m.locals.iter().any(|l| l.0 == s) || m.indirect.iter().any(|l| l.0 == s) {
            let n = self.cx.text(s);
            return err(at, format!("Duplicate export of '{n}'"));
        }
        Ok(())
    }
    fn export_decl(&mut self) -> P<N> {
        let pos = self.lx.start;
        self.next()?;
        let at = self.lx.start;
        if self.eat(t!("*"))? {
            if self.is_name(atom::as_) {
                self.next()?;
                let at = self.lx.start;
                let (s, _) = self.module_name()?;
                self.export_name(s, at)?;
                let r = self.request(true)?;
                self.module.indirect.push((s, r, None));
            } else {
                let r = self.request(true)?;
                self.module.stars.push(r);
            }
            self.semicolon()?;
            return Ok(self.add(Node::Empty, pos));
        }
        if self.eat(t!("{"))? {
            let mut names = vec![];
            while !self.eat(t!("}"))? {
                let at = self.lx.start;
                let (local, ok) = self.module_name()?;
                let mut name = local;
                if self.is_name(atom::as_) {
                    self.next()?;
                    name = self.module_name()?.0;
                }
                names.push((name, local, ok, at));
                if !self.is(t!("}")) {
                    self.expect(t!(","))?;
                }
            }
            if self.is_name(atom::from) {
                let r = self.request(true)?;
                for (name, local, _, at) in names {
                    self.export_name(name, at)?;
                    self.module.indirect.push((name, r, Some(local)));
                }
            } else {
                for (name, local, ok, at) in names {
                    if !ok {
                        return err(at, "Unexpected reserved word or string in export list");
                    }
                    self.export_name(name, at)?;
                    self.module.locals.push((name, local));
                }
            }
            self.semicolon()?;
            return Ok(self.add(Node::Empty, pos));
        }
        if self.is_kw(Kw::Default) {
            self.export_name(atom::default, at)?;
            self.next()?;
            let start = self.lx.start;
            let is_async = self.is_async_function()?;
            if is_async || self.is_kw(Kw::Function) {
                if is_async {
                    self.next()?;
                }
                let f = self.function(start, is_async, true)?;
                let Node::Function(i) = self.nodes[f as usize] else {
                    return self.unexpected();
                };
                let f = &mut self.funcs[i as usize];
                f.is_expr = false;
                let local = f.name.unwrap_or(atom::p_default);
                self.module.locals.push((atom::default, local));
                let d = self.add(Node::FuncDecl(i), start);
                return Ok(self.add(Node::Export(d), pos));
            }
            if self.is_kw(Kw::Class) {
                let mut c = self.class(false)?;
                let named = c.name.is_some();
                self.module
                    .locals
                    .push((atom::default, c.name.unwrap_or(atom::p_default)));
                if named {
                    let d = self.add(Node::ClassDecl(Box::new(c)), start);
                    return Ok(self.add(Node::Export(d), pos));
                }
                c.name = None;
                let e = self.add(Node::Class(Box::new(c)), start);
                return Ok(self.add(Node::ExportDefault(e), pos));
            }
            let e = self.assign()?;
            self.semicolon()?;
            self.module.locals.push((atom::default, atom::p_default));
            return Ok(self.add(Node::ExportDefault(e), pos));
        }
        let d = if self.is_kw(Kw::Var) {
            self.statement()?
        } else {
            self.item()?
        };
        let mut names = vec![];
        match &self.nodes[d as usize] {
            Node::Var(k, list) if !matches!(k, DeclKind::Using | DeclKind::AwaitUsing) => {
                for (t, _) in list.clone() {
                    self.bound_names(t, &mut names);
                }
            }
            Node::FuncDecl(i) => names.extend(self.funcs[*i as usize].name.map(|n| (n, at))),
            Node::ClassDecl(c) => names.extend(c.name.map(|n| (n, at))),
            _ => return err(at, "Unexpected token in export"),
        }
        for (s, at) in names {
            self.export_name(s, at)?;
            self.module.locals.push((s, s));
        }
        Ok(self.add(Node::Export(d), pos))
    }
}
