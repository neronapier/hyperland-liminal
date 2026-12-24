//! JavaScript engine of Liminal Browser: ECMAScript, and nothing about pages. See `api` for what a host uses,
//! and `examples/host.rs` for all of it at work.
#![forbid(unsafe_code)]

mod analyze;
pub mod api;
mod ast;
mod atoms;
mod bigint;
mod builtins;
mod bytecode;
mod convert;
mod cx;
mod heap;
mod kinds;
mod module;
mod object;
mod pending;
mod regexp;
mod text;
mod value;
mod vm;

pub use api::*;
pub use convert::Hint;
pub use cx::{Args, Cx, RealmId};
pub use kinds::{ElemType, NativeFn, PromiseState};
pub use text::Text;
pub use value::{
    BigIntId, Error, Fatal, JsResult, Object, PropDesc, PropKey, Str, Symbol, Value, ValueKind,
};
