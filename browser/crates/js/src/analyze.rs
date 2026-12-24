//! Scopes: which name is which binding, and which ones inner functions capture.
use crate::value::Str;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VarKind {
    Var,
}
pub struct Scope {
    pub vars: Vec<Str>,
}
