//! Stand-ins while the language is on its way.
use crate::api::*;
use crate::ast::Source;
use crate::cx::*;
use crate::kinds::*;
use crate::value::*;
use std::rc::Rc;
impl Cx {
    pub(crate) fn run_script(&mut self, _s: Rc<Source>) -> JsResult {
        Err(self.syntax_error("scripts are not ready yet"))
    }
    pub fn parse_json(&mut self, _text: &str) -> JsResult {
        Err(self.syntax_error("JSON is not ready yet"))
    }
    pub fn stringify_json(&mut self, _v: Value) -> JsResult<Option<String>> {
        Ok(None)
    }
}
