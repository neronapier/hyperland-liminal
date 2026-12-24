//! Modules: the graph, its linking and its evaluation. Loading belongs to the host.
use crate::api::*;
use crate::cx::*;
use crate::heap::Tracer;
use crate::value::*;

pub(crate) struct Module {
    pub realm: RealmId,
    pub requests: Vec<ModuleRequest>,
    pub links: Vec<Option<ModuleId>>,
}
impl Module {
    pub fn gone(realm: RealmId) -> Module {
        Module {
            realm,
            requests: vec![],
            links: vec![],
        }
    }
    pub fn trace(&self, _t: &mut Tracer) {}
}

impl Cx {
    /// Parses a module. The host then loads what `module_requests` asks for and ties it with `link_module`.
    pub fn compile_module(&mut self, _source: &str, _name: &str) -> JsResult<ModuleId> {
        Err(self.syntax_error("modules are not ready yet"))
    }
    /// A module whose exports are values of the host: JSON, CSS or one made up.
    pub fn new_value_module(&mut self, _name: &str, _exports: &[(&str, Value)]) -> ModuleId {
        self.modules.push(Module::gone(self.realm));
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
    /// Links the graph if it was not, and evaluates it. Fails when linking does; whatever happens while
    /// evaluating arrives through the promise.
    pub fn evaluate_module(&mut self, _m: ModuleId) -> JsResult<Object> {
        Err(self.syntax_error("modules are not ready yet"))
    }
    pub fn module_namespace(&mut self, _m: ModuleId) -> JsResult<Object> {
        Err(self.syntax_error("modules are not ready yet"))
    }
    pub fn module_name(&self, _m: ModuleId) -> String {
        String::new()
    }
    /// Answers an `import(...)`: with a module whose graph is already tied, or with an error.
    pub fn finish_import(&mut self, import: &DynamicImport, result: JsResult<ModuleId>) {
        let Some(p) = import.promise.get().as_object() else {
            return;
        };
        match result {
            Ok(m) => match self.evaluate_module(m) {
                Ok(done) => {
                    let ns = move |cx: &mut Cx, r: Result<Value, Value>| match r {
                        Ok(_) => cx.module_namespace(m).map(Value::from),
                        Err(e) => Err(Error::Throw(e)),
                    };
                    if let Ok(q) = self.promise_then(done.into(), ns) {
                        self.resolve_promise(p, q.into());
                    }
                }
                Err(e) => self.reject_with(p, e),
            },
            Err(e) => self.reject_with(p, e),
        }
    }
    pub(crate) fn namespace_get(&mut self, _m: u32, _key: PropKey) -> JsResult<Option<Value>> {
        Ok(None)
    }
    pub(crate) fn namespace_keys(&mut self, _m: u32) -> Vec<PropKey> {
        vec![]
    }
}
