use super::*;
impl Cx {
    pub(crate) fn init_json(&mut self) {}
}
impl Cx {
    pub fn parse_json(&mut self, _text: &str) -> JsResult { Ok(Value::NULL) }
    pub fn stringify_json(&mut self, _v: Value) -> JsResult<Option<String>> { Ok(None) }
}
