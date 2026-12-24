//! Regular expressions.
use crate::value::Str;
pub struct Program {
    names: Vec<(Str, u32)>,
}
impl Program {
    pub fn names(&self) -> &[(Str, u32)] {
        &self.names
    }
}
/// Whether a pattern and its flags are right.
pub fn check(_pattern: &crate::text::Text, _flags: &crate::text::Text) -> Result<(), String> {
    Ok(())
}
impl crate::cx::Cx {
    pub(crate) fn new_regexp(&mut self, _s: crate::value::Value, _f: crate::value::Value) -> crate::value::JsResult<crate::value::Object> {
        Err(self.type_error("no regexp"))
    }
}
