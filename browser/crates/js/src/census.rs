//! What the memory of an engine is spent on.
use crate::heap::{Cell, Elems, ObjCell};
use crate::kinds::Kind;
use std::collections::BTreeMap;

/// Bytes of the programs that are still in use: `Tracer` counts them while it marks.
#[derive(Clone, Copy, Default)]
pub struct Programs {
    pub source: usize,
    pub tree: usize,
    pub code: usize,
    pub compiled: usize,
    pub waiting: usize,
}
impl Programs {
    pub fn total(&self) -> usize {
        self.source + self.tree + self.code
    }
}

/// A part of the memory of an engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryPart {
    pub name: &'static str,
    pub count: usize,
    pub bytes: usize,
}

fn name(c: &ObjCell) -> &'static str {
    match &c.kind {
        Kind::Ordinary => "objects",
        Kind::Array(_) => "arrays",
        Kind::Closure(_) => "functions",
        Kind::Native(_) | Kind::Bound(_) => "native functions",
        Kind::Map(_) | Kind::Set(_) | Kind::WeakMap(_) | Kind::WeakSet(_) => "collections",
        Kind::Buffer(_) | Kind::Typed(_) | Kind::DataView(_) => "buffers",
        Kind::Promise(_) | Kind::Generator(_) => "promises and generators",
        Kind::RegExp(_) => "regular expressions",
        Kind::Host(_) => "objects of the page",
        _ => "other objects",
    }
}

impl crate::api::Engine {
    /// Collects the garbage and says what the rest is, from more to less.
    pub fn memory_report(&mut self) -> Vec<MemoryPart> {
        self.collect_garbage();
        let h = &self.cx.heap;
        let mut all: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
        let mut add = |name, n, bytes| {
            let e = all.entry(name).or_default();
            e.0 += n;
            e.1 += bytes;
        };
        for c in h.objs.all() {
            let elems = match &c.elems {
                Elems::Dense(v) => v.capacity() * 8,
                Elems::Sparse(_) => 0,
            };
            add(name(c), 1, size_of::<ObjCell>() + c.extra() - elems);
            add("elements of arrays", (elems > 0) as usize, elems);
        }
        fn sizes<'a, T: Cell + 'a>(i: impl Iterator<Item = &'a T>) -> (usize, usize) {
            i.fold((0, 0), |(n, b), c| (n + 1, b + size_of::<T>() + c.extra()))
        }
        for (name, (n, bytes)) in [
            ("strings", sizes(h.strs.all())),
            ("shapes", sizes(h.shapes.all())),
            ("names of properties", sizes(h.tables.all())),
            ("scopes", sizes(h.envs.all())),
            ("symbols", sizes(h.syms.all())),
            ("big integers", sizes(h.bigs.all())),
            ("getters and setters", sizes(h.pairs.all())),
            ("free cells", h.spare()),
        ] {
            add(name, n, bytes);
        }
        let p = &h.programs;
        add("source of programs", 0, p.source);
        add("programs as read", p.waiting, p.tree);
        add("programs as code", p.compiled, p.code);
        add("stack", 0, self.cx.stack.capacity() * 8);
        let mut v: Vec<MemoryPart> = all
            .into_iter()
            .map(|(name, (count, bytes))| MemoryPart { name, count, bytes })
            .filter(|p| p.bytes > 0)
            .collect();
        v.sort_by_key(|p| std::cmp::Reverse(p.bytes));
        v
    }
}
