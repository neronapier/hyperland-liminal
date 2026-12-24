//! JavaScript engine of Liminal Browser: ECMAScript, and nothing about pages. See `api` for what a host uses,
//! and `examples/host.rs` for all of it at work.
#![forbid(unsafe_code)]
// `to_…` are the conversions of the standard, which may run code of the page: they need the engine mutable. The
// boxes keep the cells of the heap small.
#![allow(
    clippy::wrong_self_convention,
    clippy::type_complexity,
    clippy::needless_range_loop
)]
#![allow(clippy::box_collection)]

mod analyze;
pub mod api;
mod ast;
mod atoms;
mod bigint;
mod builtins;
mod bytecode;
mod census;
mod compiler;
mod convert;
mod coroutine;
mod cx;
mod gc;
mod heap;
mod kinds;
mod lexer;
mod module;
mod object;
mod parser;
mod regexp;
mod script;
mod small;
mod text;
mod tree;
mod unicode;
mod value;
mod vm;

pub use api::*;
pub use census::MemoryPart;
pub use convert::Hint;
pub use cx::{Args, Cx, RealmId};
pub use kinds::{ElemType, NativeFn, PromiseState};
pub use regexp::fits;
pub use text::Text;
pub use value::{
    BigIntId, Error, Fatal, JsResult, Object, PropDesc, PropKey, Str, Symbol, Value, ValueKind,
};
