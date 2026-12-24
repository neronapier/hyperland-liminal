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
