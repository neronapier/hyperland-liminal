use super::*;
impl Cx {
    pub(crate) fn init_regexp(&mut self) {}
    pub(crate) fn regexp_iter_next(&mut self, _a: &Args) -> JsResult { Ok(Value::UNDEFINED) }
}
