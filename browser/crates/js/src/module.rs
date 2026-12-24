//! Modules: the graph, its linking and its evaluation. Loading belongs to the host.
use crate::analyze::analyze;
use crate::api::*;
use crate::ast::*;
use crate::atoms::atom;
use crate::bytecode::{Code, FuncProto};
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::parser::{Outer, Parser};
use crate::value::*;
use crate::vm::Flow;
use std::rc::Rc;

/// Where the value of an import or export is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Binding {
    /// Module and place in its environment.
    Slot(u32, u32),
    Value(u32, u32),
    Namespace(u32),
}
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Status {
    New,
    Linked,
    Evaluating,
    /// Waiting for an `await` of its own or of one it needs.
    EvaluatingAsync,
    Evaluated,
}
enum Resolved {
    Found(Binding),
    Missing,
    Ambiguous,
}

pub(crate) struct Module {
    pub realm: RealmId,
    pub requests: Vec<ModuleRequest>,
    pub links: Vec<Option<ModuleId>>,
    name: String,
    func: Option<Rc<FuncProto>>,
    values: Vec<(Str, Value)>,
    status: Status,
    /// Its body, stopped after creating its functions.
    body: Option<Object>,
    env: Option<EnvId>,
    imports: Vec<Binding>,
    exports: Vec<(Str, Binding)>,
    namespace: Option<Object>,
    meta: Option<Object>,
    promise: Option<Object>,
    error: Option<Value>,
    index: u32,
    low: u32,
    root: u32,
    /// Modules that it needs and are not ready, and those that wait for it.
    pending: u32,
    parents: Vec<u32>,
    order: Option<u64>,
}
impl Module {
    pub fn gone(realm: RealmId) -> Module {
        Module {
            realm,
            requests: vec![],
            links: vec![],
            name: String::new(),
            func: None,
            values: vec![],
            status: Status::New,
            body: None,
            env: None,
            imports: vec![],
            exports: vec![],
            namespace: None,
            meta: None,
            promise: None,
            error: None,
            index: 0,
            low: 0,
            root: 0,
            pending: 0,
            parents: vec![],
            order: None,
        }
    }
    pub fn trace(&self, t: &mut Tracer) {
        if let Some(f) = &self.func {
            t.code(f);
        }
        for (n, v) in &self.values {
            t.values(&[(*n).into(), *v]);
        }
        self.exports.iter().for_each(|e| t.value(e.0.into()));
        t.values(&[
            self.body.into(),
            Value::env(self.env),
            self.namespace.into(),
            self.meta.into(),
            self.promise.into(),
            self.error.unwrap_or_default(),
        ]);
    }
    fn info(&self) -> Option<&ModuleInfo> {
        self.func.as_ref().map(|f| &f.ast.module)
    }
    fn waits(&self) -> bool {
        self.info().is_some_and(|i| i.has_await)
    }
}

impl Cx {
    fn m(&mut self, m: u32) -> &mut Module {
        &mut self.modules[m as usize]
    }
    /// Parses a module. The host then loads what `module_requests` asks for and ties it with `link_module`.
    pub fn compile_module(&mut self, source: &str, name: &str) -> JsResult<ModuleId> {
        let src = Rc::new(Source {
            name: name.into(),
            text: source.into(),
            first_line: 1,
            base: None,
        });
        let outer = Outer::default();
        let id = self.modules.len() as u32;
        let ast = Parser::new(self, src.clone(), Goal::Module, &outer)
            .parse()
            .and_then(|a| analyze(self, a, &outer));
        let f = self.top_function(ast, &src, Some(id))?;
        let mut requests = vec![];
        for (spec, attrs) in &f.ast.module.requests {
            let mut attributes = vec![];
            for (k, v) in attrs {
                attributes.push((self.text(*k).to_string(), self.text(*v).to_string()));
            }
            requests.push(ModuleRequest {
                specifier: self.text(*spec).to_string(),
                attributes,
            });
        }
        let links = vec![None; requests.len()];
        let gone = Module::gone(self.realm);
        self.modules.push(Module {
            requests,
            links,
            name: name.into(),
            func: Some(f),
            ..gone
        });
        Ok(ModuleId(id))
    }
    /// A module whose exports are values of the host: JSON, CSS or one made up.
    pub fn new_value_module(&mut self, name: &str, exports: &[(&str, Value)]) -> ModuleId {
        let values = exports
            .iter()
            .map(|(n, v)| (self.heap.intern(n), *v))
            .collect();
        let gone = Module::gone(self.realm);
        self.modules.push(Module {
            name: name.into(),
            values,
            status: Status::Evaluated,
            ..gone
        });
        ModuleId(self.modules.len() as u32 - 1)
    }
    pub fn module_requests(&self, m: ModuleId) -> Vec<ModuleRequest> {
        self.modules[m.0 as usize].requests.clone()
    }
    /// The module that answers the request number `i` of `m`.
    pub fn link_module(&mut self, m: ModuleId, i: usize, target: ModuleId) {
        if let Some(l) = self.modules[m.0 as usize].links.get_mut(i) {
            *l = Some(target);
        }
    }
    pub fn module_name(&self, m: ModuleId) -> String {
        self.modules[m.0 as usize].name.clone()
    }

    // --- Linking.
    fn linked(&self, m: u32, request: u32) -> Option<u32> {
        self.modules[m as usize]
            .links
            .get(request as usize)
            .copied()
            .flatten()
            .map(|m| m.0)
    }
    fn resolve_export(
        &mut self,
        m: u32,
        name: Str,
        seen: &mut Vec<(u32, Str)>,
    ) -> JsResult<Resolved> {
        self.check_stack()?;
        if seen.contains(&(m, name)) {
            return Ok(Resolved::Missing);
        }
        seen.push((m, name));
        let md = &self.modules[m as usize];
        if let Some(i) = md.values.iter().position(|v| v.0 == name) {
            return Ok(Resolved::Found(Binding::Value(m, i as u32)));
        }
        let Some(f) = md.func.clone() else {
            return Ok(Resolved::Missing);
        };
        let info = &f.ast.module;
        if let Some((_, local)) = info.locals.iter().find(|l| l.0 == name) {
            let scope = &f.ast.scopes[0];
            let Some(v) = scope.find(*local) else {
                return Ok(Resolved::Missing);
            };
            let v = &scope.vars[v as usize];
            if let crate::analyze::VarKind::Import(i) = v.kind {
                // `import {a} from "x"; export {a}`.
                let (r, n, _, _) = info.imports[i as usize];
                return self.resolve_import(m, r, n, seen);
            }
            return Ok(Resolved::Found(Binding::Slot(m, v.slot)));
        }
        if let Some(&(_, r, n)) = info.indirect.iter().find(|l| l.0 == name) {
            return self.resolve_import(m, r, n, seen);
        }
        if name == atom::default {
            return Ok(Resolved::Missing);
        }
        let mut found: Option<Binding> = None;
        for &r in &info.stars {
            let Some(t) = self.linked(m, r) else { continue };
            match self.resolve_export(t, name, seen)? {
                Resolved::Ambiguous => return Ok(Resolved::Ambiguous),
                Resolved::Found(b) if found.is_some_and(|f| f != b) => {
                    return Ok(Resolved::Ambiguous);
                }
                Resolved::Found(b) => found = Some(b),
                Resolved::Missing => {}
            }
        }
        Ok(found.map_or(Resolved::Missing, Resolved::Found))
    }
    fn resolve_import(
        &mut self,
        m: u32,
        r: u32,
        n: Option<Str>,
        seen: &mut Vec<(u32, Str)>,
    ) -> JsResult<Resolved> {
        let Some(t) = self.linked(m, r) else {
            return Ok(Resolved::Missing);
        };
        match n {
            None => Ok(Resolved::Found(Binding::Namespace(t))),
            Some(n) => self.resolve_export(t, n, seen),
        }
    }
    fn must_resolve(&mut self, m: u32, r: u32, n: Option<Str>) -> JsResult<Binding> {
        let what = match self.resolve_import(m, r, n, &mut vec![])? {
            Resolved::Found(b) => return Ok(b),
            Resolved::Missing => "does not provide an export named",
            Resolved::Ambiguous => "contains conflicting star exports for the name",
        };
        let n = n.map(|n| self.text(n).to_string()).unwrap_or_default();
        let s = self.modules[m as usize].requests[r as usize]
            .specifier
            .clone();
        Err(self.syntax_error(format!("The requested module '{s}' {what} '{n}'")))
    }
    /// Ties every import of the graph with its export and creates its environments.
    fn link(&mut self, m: u32) -> JsResult<()> {
        let mut graph = vec![];
        let mut seen = FxSet::default();
        // In the order in which they would be linked: first what each one needs.
        let mut todo = vec![(m, 0u32)];
        seen.insert(m);
        while let Some((m, i)) = todo.pop() {
            if self.modules[m as usize].status != Status::New {
                continue;
            }
            if i as usize == self.modules[m as usize].links.len() {
                graph.push(m);
                continue;
            }
            todo.push((m, i + 1));
            let Some(t) = self.linked(m, i) else {
                let s = self.modules[m as usize].requests[i as usize]
                    .specifier
                    .clone();
                return Err(self.type_error(format!("Module '{s}' has not been loaded")));
            };
            if seen.insert(t) {
                todo.push((t, 0));
            }
        }
        let mut all = vec![];
        for &m in &graph {
            let Some(f) = self.modules[m as usize].func.clone() else {
                continue;
            };
            for &(_, r, n) in &f.ast.module.indirect {
                self.must_resolve(m, r, n)?;
            }
            let mut found = vec![];
            for &(r, n, _, _) in &f.ast.module.imports {
                found.push(self.must_resolve(m, r, n)?);
            }
            all.push((m, f, found));
        }
        for (m, f, found) in all {
            let realm = self.modules[m as usize].realm;
            let before = std::mem::replace(&mut self.realm, realm);
            let r = self.run_top(f, None);
            self.realm = before;
            let body = match r? {
                Flow::Return(v) => v.as_object(),
                _ => None,
            };
            let env = match body.map(|b| self.kind(b)) {
                Some(Kind::Generator(g)) => g.saved.as_ref().and_then(|s| s.0.env),
                _ => None,
            };
            let md = self.m(m);
            md.body = body;
            md.env = env;
            md.imports = found;
            md.status = Status::Linked;
        }
        Ok(())
    }

    // --- Evaluation.
    /// Links the graph if it was not, and evaluates it. Fails when linking does; whatever happens while
    /// evaluating arrives through the promise.
    pub fn evaluate_module(&mut self, m: ModuleId) -> JsResult<Object> {
        let mut m = m.0;
        if self.modules[m as usize].status == Status::New {
            self.link(m)?;
        }
        if self.modules[m as usize].status >= Status::EvaluatingAsync
            && self.modules[m as usize].func.is_some()
        {
            m = self.modules[m as usize].root;
        }
        if let Some(p) = self.modules[m as usize].promise {
            return Ok(p);
        }
        let p = self.new_promise();
        self.m(m).promise = Some(p);
        if self.modules[m as usize].func.is_none() {
            self.resolve_promise(p, Value::UNDEFINED);
            return Ok(p);
        }
        let mut stack = vec![];
        match self.evaluate(m, &mut stack, &mut 0) {
            Ok(()) => {
                let md = &self.modules[m as usize];
                if md.order.is_none() || md.status == Status::Evaluated {
                    self.resolve_promise(p, Value::UNDEFINED);
                }
            }
            Err(Error::Throw(e)) => {
                for x in stack {
                    let md = self.m(x);
                    md.status = Status::Evaluated;
                    md.error = Some(e);
                    md.root = x;
                }
                self.reject_promise(p, e);
            }
            Err(e) => return Err(e),
        }
        Ok(p)
    }
    fn evaluate(&mut self, m: u32, stack: &mut Vec<u32>, index: &mut u32) -> JsResult<()> {
        self.check_stack()?;
        let md = &self.modules[m as usize];
        match md.status {
            Status::EvaluatingAsync | Status::Evaluated => {
                return md.error.map_or(Ok(()), |e| Err(Error::Throw(e)));
            }
            Status::Evaluating => return Ok(()),
            _ => {}
        }
        let links: Vec<u32> = md.links.iter().flatten().map(|l| l.0).collect();
        let at = *index;
        *index += 1;
        let md = self.m(m);
        md.status = Status::Evaluating;
        md.index = at;
        md.low = at;
        stack.push(m);
        for mut t in links {
            self.evaluate(t, stack, index)?;
            if self.modules[t as usize].func.is_none() {
                continue;
            }
            if self.modules[t as usize].status == Status::Evaluating {
                let low = self.modules[t as usize].low;
                let md = self.m(m);
                md.low = md.low.min(low);
            } else {
                t = self.modules[t as usize].root;
                if let Some(e) = self.modules[t as usize].error {
                    return Err(Error::Throw(e));
                }
            }
            if self.modules[t as usize].order.is_some()
                && self.modules[t as usize].status != Status::Evaluated
            {
                self.m(m).pending += 1;
                self.m(t).parents.push(m);
            }
        }
        let waits = self.modules[m as usize].waits();
        if self.modules[m as usize].pending > 0 || waits {
            self.async_order += 1;
            let order = self.async_order;
            self.m(m).order = Some(order);
            if self.modules[m as usize].pending == 0 {
                self.start_module(m)?;
            }
        } else {
            self.execute_module(m)?;
        }
        if self.modules[m as usize].low == self.modules[m as usize].index {
            while let Some(x) = stack.pop() {
                let md = self.m(x);
                if md.status == Status::Evaluating {
                    md.status = if md.order.is_some() {
                        Status::EvaluatingAsync
                    } else {
                        Status::Evaluated
                    };
                }
                md.root = m;
                if x == m {
                    break;
                }
            }
        }
        Ok(())
    }
    /// Runs a body without `await`.
    fn execute_module(&mut self, m: u32) -> JsResult<()> {
        let Some(b) = self.m(m).body.take() else {
            return Ok(());
        };
        self.root(b);
        self.resume(b, Resume::Next, Value::UNDEFINED).map(|_| ())
    }
    fn start_module(&mut self, m: u32) -> JsResult<()> {
        let Some(b) = self.m(m).body.take() else {
            return Ok(());
        };
        self.root(b);
        self.resume_async(b, true, Value::UNDEFINED)
    }
    /// The body of a module with `await` has ended.
    pub(crate) fn module_finished(&mut self, m: u32, r: JsResult<()>) -> JsResult<()> {
        match r {
            Ok(()) => self.module_ready(m),
            Err(Error::Throw(e)) => {
                self.module_failed(m, e);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
    fn module_ready(&mut self, m: u32) -> JsResult<()> {
        if self.modules[m as usize].error.is_some() {
            return Ok(());
        }
        self.m(m).status = Status::Evaluated;
        if let Some(p) = self.modules[m as usize].promise {
            self.resolve_promise(p, Value::UNDEFINED);
        }
        let mut ready = vec![];
        let mut todo = vec![m];
        while let Some(x) = todo.pop() {
            for p in self.modules[x as usize].parents.clone() {
                let root = self.modules[p as usize].root;
                if ready.contains(&p) || self.modules[root as usize].error.is_some() {
                    continue;
                }
                let md = self.m(p);
                md.pending = md.pending.saturating_sub(1);
                if md.pending == 0 {
                    ready.push(p);
                    if !md.waits() {
                        todo.push(p);
                    }
                }
            }
        }
        ready.sort_by_key(|&m| self.modules[m as usize].order);
        for x in ready {
            if self.modules[x as usize].status == Status::Evaluated {
                continue;
            }
            if self.modules[x as usize].waits() {
                self.start_module(x)?;
                continue;
            }
            match self.execute_module(x) {
                Ok(()) => {
                    self.m(x).status = Status::Evaluated;
                    if let Some(p) = self.modules[x as usize].promise {
                        self.resolve_promise(p, Value::UNDEFINED);
                    }
                }
                Err(Error::Throw(e)) => self.module_failed(x, e),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
    fn module_failed(&mut self, m: u32, e: Value) {
        let mut todo = vec![m];
        while let Some(m) = todo.pop() {
            let md = self.m(m);
            if md.status == Status::Evaluated {
                continue;
            }
            md.status = Status::Evaluated;
            md.error = Some(e);
            todo.extend(md.parents.iter().rev());
            if let Some(p) = md.promise {
                self.reject_promise(p, e);
            }
        }
    }

    // --- Values.
    fn binding_value(&mut self, b: Binding) -> JsResult {
        match b {
            Binding::Slot(m, at) => {
                let v = self.modules[m as usize]
                    .env
                    .map_or(Value::HOLE, |e| self.heap.envs[e].vals[at as usize]);
                if v.is_hole() {
                    let env = self.modules[m as usize].env;
                    let n = env.and_then(|e| {
                        self.heap.envs[e]
                            .info
                            .as_ref()
                            .map(|i| i.names[at as usize].0)
                    });
                    let n = n.map(|n| self.text(n).to_string()).unwrap_or_default();
                    return Err(
                        self.reference_error(format!("Cannot access '{n}' before initialization"))
                    );
                }
                Ok(v)
            }
            Binding::Value(m, i) => Ok(self.modules[m as usize].values[i as usize].1),
            Binding::Namespace(m) => self.module_namespace(ModuleId(m)).map(Into::into),
        }
    }
    #[inline]
    pub(crate) fn get_import(&mut self, m: Option<u32>, i: u32) -> JsResult {
        let md = &self.modules[m.unwrap_or(0) as usize];
        let Some(&b) = md.imports.get(i as usize) else {
            return Err(self.reference_error("Cannot access an import before linking"));
        };
        if let Binding::Slot(t, at) = b
            && let Some(e) = self.modules[t as usize].env
        {
            let v = self.heap.envs[e].vals[at as usize];
            if !v.is_hole() {
                return Ok(v);
            }
        }
        self.binding_value(b)
    }
    fn export_names(&mut self, m: u32, seen: &mut Vec<u32>, out: &mut Vec<Str>) -> JsResult<()> {
        self.check_stack()?;
        if seen.contains(&m) {
            return Ok(());
        }
        seen.push(m);
        let first = seen.len() == 1;
        let md = &self.modules[m as usize];
        let mut own: Vec<Str> = md.values.iter().map(|v| v.0).collect();
        let mut stars = vec![];
        if let Some(i) = md.info() {
            own.extend(i.locals.iter().map(|l| l.0));
            own.extend(i.indirect.iter().map(|l| l.0));
            stars = i.stars.clone();
        }
        out.extend(own.into_iter().filter(|&n| first || n != atom::default));
        for r in stars {
            if let Some(t) = self.linked(m, r) {
                self.export_names(t, seen, out)?;
            }
        }
        Ok(())
    }
    pub fn module_namespace(&mut self, m: ModuleId) -> JsResult<Object> {
        if let Some(n) = self.modules[m.0 as usize].namespace {
            return Ok(n);
        }
        let mut names = vec![];
        self.export_names(m.0, &mut vec![], &mut names)?;
        let mut exports = vec![];
        let mut seen = FxSet::default();
        for n in names {
            if seen.insert(n)
                && let Resolved::Found(b) = self.resolve_export(m.0, n, &mut vec![])?
            {
                exports.push((self.text(n), n, b));
            }
        }
        exports.sort_by(|a, b| a.0.cmp(&b.0));
        let o = self.new_kind(None, Kind::Namespace(m.0), EXOTIC);
        let tag = self.str_value("Module");
        self.put_raw(o, PropKey::Sym(crate::atoms::sym::to_string_tag), tag, 0);
        self.om(o).flags &= !EXTENSIBLE;
        let md = self.m(m.0);
        md.exports = exports.into_iter().map(|e| (e.1, e.2)).collect();
        md.namespace = Some(o);
        Ok(o)
    }
    pub(crate) fn namespace_find(&mut self, m: u32, key: PropKey) -> Option<Binding> {
        let k = self.key_value(key).as_string()?;
        let k = self.heap.atomize(k);
        self.modules[m as usize]
            .exports
            .iter()
            .find(|e| e.0 == k)
            .map(|e| e.1)
    }
    pub(crate) fn namespace_get(&mut self, m: u32, key: PropKey) -> JsResult<Option<Value>> {
        match self.namespace_find(m, key) {
            Some(b) => self.binding_value(b).map(Some),
            None => Ok(None),
        }
    }
    pub(crate) fn namespace_keys(&mut self, m: u32) -> Vec<PropKey> {
        let names: Vec<Str> = self.modules[m as usize]
            .exports
            .iter()
            .map(|e| e.0)
            .collect();
        names.into_iter().map(|n| self.key_of_str(n)).collect()
    }

    // --- `import(...)` and `import.meta`.
    pub(crate) fn import_call(&mut self, code: &Code, spec: Value, opts: Value) -> JsResult {
        let p = self.new_promise();
        match self.import_request(spec, opts) {
            Ok(request) => {
                let promise = self.global_handle(p);
                let source = &code.func.ast.source;
                let referrer = source.base.as_ref().unwrap_or(&source.name).clone();
                self.hooks.clone().import_dynamic(
                    self,
                    DynamicImport {
                        referrer,
                        request,
                        promise,
                    },
                );
            }
            Err(e @ Error::Fatal(_)) => return Err(e),
            Err(e) => self.reject_with(p, e),
        }
        Ok(p.into())
    }
    fn import_request(&mut self, spec: Value, opts: Value) -> JsResult<ModuleRequest> {
        let specifier = self.to_rust_string(spec)?;
        let mut attributes = vec![];
        if opts.is_hole() {
            return Err(self.syntax_error("Import phases are not supported"));
        }
        if !opts.is_undefined() {
            let Some(o) = opts.as_object() else {
                return Err(self.type_error("The second argument of import() must be an object"));
            };
            let with = self.get(o, PropKey::Str(atom::with))?;
            if !with.is_undefined() {
                let Some(w) = with.as_object() else {
                    return Err(self.type_error("The 'with' option of import() must be an object"));
                };
                for k in self.own_keys(w)? {
                    if matches!(k, PropKey::Sym(_))
                        || self
                            .get_own_property(w, k)?
                            .is_none_or(|d| d.enumerable != Some(true))
                    {
                        continue;
                    }
                    let v = self.get(w, k)?;
                    if !v.is_string() {
                        return Err(
                            self.type_error("The value of an import attribute must be a string")
                        );
                    }
                    attributes.push((self.key_text(k), self.to_rust_string(v)?));
                }
            }
        }
        Ok(ModuleRequest {
            specifier,
            attributes,
        })
    }
    pub(crate) fn import_meta(&mut self, m: Option<u32>) -> JsResult {
        let m = m.unwrap_or(0);
        if let Some(o) = self.modules[m as usize].meta {
            return Ok(o.into());
        }
        let o = self.new_object_with_proto(None);
        self.m(m).meta = Some(o);
        self.hooks.clone().import_meta(self, ModuleId(m), o);
        Ok(o.into())
    }
    /// Answers an `import(...)`: with a module whose graph is already tied, or with an error.
    pub fn finish_import(&mut self, import: &DynamicImport, result: JsResult<ModuleId>) {
        let Some(p) = import.promise.get().as_object() else {
            return;
        };
        match result.and_then(|m| Ok((m, self.evaluate_module(m)?))) {
            Ok((m, done)) => {
                let ns = move |cx: &mut Cx, r: Result<Value, Value>| match r {
                    Ok(_) => cx.module_namespace(m).map(Value::from),
                    Err(e) => Err(Error::Throw(e)),
                };
                if let Ok(q) = self.promise_then(done.into(), ns) {
                    self.resolve_promise(p, q.into());
                }
            }
            Err(e) => self.reject_with(p, e),
        }
    }
}
