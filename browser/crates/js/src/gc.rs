//! The collector: marks and sweeps, a little at a time.
//!
//! A cycle starts when enough has been allocated and goes on in pieces of a couple of milliseconds, each time that some
//! more is allocated or that the host has nothing better to do. Between the pieces the script runs, and what it does to
//! a cell already seen makes the collector look at it again: `Arena::index_mut` takes note. When nothing is left to look
//! at, the roots are looked at once more, together with what has changed, all at once; from then on what is not marked
//! cannot be reached, and its cells are freed in pieces too.
use crate::bytecode::Code;
use crate::cx::{Cx, Job};
use crate::heap::{FxMap, MB, Tracer};
use crate::kinds::{IterKind, Kind, MapData};
use crate::value::*;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default, PartialEq, Clone, Copy)]
enum Phase {
    #[default]
    Rest,
    Mark,
    /// Forgetting the caches of the functions, up to this one.
    Codes(usize),
    Sweep,
}
#[derive(Default)]
pub struct Cycle {
    phase: Phase,
    t: Tracer,
    codes: Vec<Rc<Code>>,
    realms: Vec<bool>,
    /// Times that what had changed has been looked at again, and pieces since the last one.
    rounds: u32,
    pieces: u32,
    took: Duration,
}
/// How long the script stops each time, and how much it may allocate until the next one.
const PIECE: Duration = Duration::from_micros(1500);
const STEP: usize = MB / 4;

impl Cx {
    /// Where the collector may run. Only the interpreter calls it.
    #[inline(always)]
    pub(crate) fn safe_point(&mut self) -> JsResult<()> {
        self.poll()?;
        if self.heap.bytes > self.heap.threshold {
            self.collect_some()?;
        }
        Ok(())
    }
    #[cold]
    fn collect_some(&mut self) -> JsResult<()> {
        if self.heap.bytes <= self.memory_limit {
            self.collect_for(PIECE);
            return Ok(());
        }
        let began = Instant::now();
        let whole = self.collect_or_stop();
        self.heap.longest_pause = self.heap.longest_pause.max(began.elapsed());
        whole?;
        if self.heap.bytes > self.memory_limit {
            // The script may let go of something; if it insists, it is over.
            let last = self.memory_limit + (self.memory_limit >> 2);
            if self.heap.bytes > last {
                return Err(Error::Fatal(Fatal::OutOfMemory));
            }
            self.heap.threshold = last;
            return Err(self.range_error("Out of memory"));
        }
        Ok(())
    }
    /// As `collect`, but with a full memory it may be long: whoever wants the script to stop does not wait for it.
    fn collect_or_stop(&mut self) -> JsResult<()> {
        for from_the_start in [false, true] {
            if from_the_start {
                self.start_cycle();
            }
            while self.cycle.phase != Phase::Rest {
                self.collect_for(PIECE * 4);
                self.stop_if_told()?;
            }
        }
        Ok(())
    }
    /// A whole cycle at once, from the start.
    pub(crate) fn collect(&mut self) {
        while self.cycle.phase != Phase::Rest {
            self.collect_for(Duration::MAX);
        }
        self.start_cycle();
        while self.cycle.phase != Phase::Rest {
            self.collect_for(Duration::MAX);
        }
    }
    /// Goes on with the cycle, or starts one, for about that long. `true`: it has just found out what is dead.
    pub(crate) fn collect_for(&mut self, time: Duration) -> bool {
        let began = Instant::now();
        let mut found = false;
        loop {
            match self.cycle.phase {
                Phase::Rest => self.start_cycle(),
                Phase::Mark => {
                    self.cycle.pieces += 1;
                    if self.mark_some() {
                        // What the script has made or changed meanwhile may be a lot, and the end is all at once: only
                        // when there was little to look at in the last round, unless it never gets shorter.
                        if self.cycle.pieces <= 4 || self.cycle.rounds >= 8 {
                            self.end_mark();
                            found = true;
                        } else {
                            self.cycle.rounds += 1;
                            self.cycle.pieces = 0;
                            self.trace_roots();
                            self.heap.look_again(&mut self.cycle.t);
                        }
                    }
                }
                Phase::Codes(from) => {
                    let codes = std::mem::take(&mut self.cycle.codes);
                    let to = codes.len().min(from + 200);
                    codes[from..to]
                        .iter()
                        .for_each(|c| c.forget_dead(&self.heap));
                    self.cycle.phase = Phase::Codes(to);
                    if to == codes.len() {
                        self.cycle.phase = Phase::Sweep;
                    } else {
                        self.cycle.codes = codes;
                    }
                }
                Phase::Sweep => {
                    if self.heap.sweep() {
                        self.cycle.phase = Phase::Rest;
                        let took = self.cycle.took + began.elapsed();
                        self.heap.rest(took, self.memory_limit);
                    }
                }
            }
            let took = began.elapsed();
            if self.cycle.phase == Phase::Rest || took >= time {
                self.cycle.took += took;
                self.heap.longest_pause = self.heap.longest_pause.max(took);
                break;
            }
        }
        if self.cycle.phase != Phase::Rest {
            self.heap.threshold = (self.heap.bytes + STEP).min(self.memory_limit);
        }
        found
    }
    pub(crate) fn collecting(&self) -> bool {
        self.cycle.phase != Phase::Rest
    }
    fn start_cycle(&mut self) {
        self.gc_epoch += 1;
        self.cycle = Cycle {
            phase: Phase::Mark,
            realms: vec![false; self.realms.len()],
            ..Default::default()
        };
        self.heap.begin_mark();
        self.trace_roots();
    }
    /// A function that has been compiled in the middle of a cycle.
    pub(crate) fn note_code(&mut self, c: &Rc<Code>) {
        if self.cycle.phase == Phase::Mark {
            self.cycle.t.code(c);
        }
    }
    /// Something that a cell already seen may have now, without `index_mut` knowing.
    pub(crate) fn note(&mut self, v: Value) {
        if self.cycle.phase == Phase::Mark {
            self.cycle.t.value(v);
        }
    }
    fn trace_roots(&mut self) {
        let mut t = std::mem::take(&mut self.cycle.t);
        let top = self.stack_top().min(self.stack.len());
        t.values(&self.stack[..top]);
        self.frames.iter().for_each(|f| f.trace(&mut t));
        t.values(&self.tmp);
        t.values(&self.kept);
        t.values(&self.roots.borrow().slots);
        for (s, v) in &self.heap.registry {
            t.value((*s).into());
            t.value((*v).into());
        }
        if let Some((v, tr)) = &self.thrown {
            t.value(*v);
            tr.0.iter().for_each(|f| t.code(&f.0));
        }
        if let Some(s) = &self.syntax_at {
            t.value(s.0);
        }
        for c in &self.classes {
            c.trace(&mut t);
        }
        for j in &self.jobs {
            match j {
                Job::Reaction {
                    reaction, value, ..
                } => {
                    reaction.trace(&mut t);
                    t.value(*value);
                }
                Job::Thenable {
                    promise,
                    thenable,
                    then,
                } => {
                    t.object(*promise);
                    t.values(&[*thenable, *then]);
                }
                Job::Call(f, args) => {
                    t.value(*f);
                    t.values(args);
                }
                Job::Finalize(o) => t.object(*o),
                Job::Native(_) => {}
            }
        }
        for m in &self.modules {
            m.trace(&mut t);
        }
        for (i, r) in self.realms.iter().enumerate() {
            if r.alive {
                t.realms.push(i as u32);
            }
        }
        self.cycle.t = t;
    }
    /// `true`: there is nothing left to look at, for now.
    fn mark_some(&mut self) -> bool {
        let mut t = std::mem::take(&mut self.cycle.t);
        let done = self.mark_from(&mut t, 400);
        self.cycle.t = t;
        done
    }
    fn mark_from(&mut self, t: &mut Tracer, count: usize) -> bool {
        if !self.heap.drain(t, count) {
            return false;
        }
        for _ in 0..count {
            if let Some(c) = t.codes.pop() {
                if c.trace(self.gc_epoch, t) {
                    self.cycle.codes.push(c);
                }
            } else if let Some(f) = t.infos.pop() {
                f.trace(self.gc_epoch, t);
            } else if let Some(i) = t.realms.pop() {
                self.cycle.realms.resize(self.realms.len(), false);
                if !std::mem::replace(&mut self.cycle.realms[i as usize], true) {
                    let r = &self.realms[i as usize];
                    t.object(r.global);
                    t.object(r.global_this);
                    r.intr.iter().for_each(|o| t.object(*o));
                    r.lex.keys().for_each(|s| t.value((*s).into()));
                    r.lex_vals.iter().for_each(|v| t.value(v.0));
                    r.classes.iter().flatten().for_each(|c| {
                        t.object(c.0);
                        t.object(c.1);
                    });
                }
            } else {
                return t.is_empty();
            }
        }
        false
    }
    /// All that is left, with the weak maps.
    fn mark_rest(&mut self, t: &mut Tracer) {
        while !self.mark_from(t, usize::MAX) {}
        // Everything strong is marked. A live key of a weak map keeps its value.
        let mut looked = 0;
        while let Some(&o) = t.weak.get(looked) {
            looked += 1;
            if let Kind::WeakMap(m) = self.kind(o) {
                for (&k, &v) in m.iter().filter(|(_, v)| v.is_cell()) {
                    if self.heap.is_marked(k) {
                        t.value(v);
                    } else {
                        t.waiting.entry(k).or_default().push(v);
                    }
                }
                while !self.mark_from(t, usize::MAX) {}
            }
        }
    }
    /// The end of the marking, all at once.
    fn end_mark(&mut self) {
        self.trace_roots();
        let mut t = std::mem::take(&mut self.cycle.t);
        self.heap.look_again(&mut t);
        self.heap.look_at_hosts(&mut t);
        let seen = std::mem::take(&mut self.cycle.realms);
        t.realms
            .extend((0..).zip(&seen).filter(|r| *r.1).map(|r| r.0));
        self.mark_rest(&mut t);
        // Those that have changed are there twice.
        t.weak.sort_unstable_by_key(|o| o.index());
        t.weak.dedup();
        // What follows takes out what is dead: nothing has to be looked at again.
        self.heap.stop_watching();
        self.sweep_weak(&t.weak);
        for v in &mut self.roots.borrow_mut().weak {
            if !self.heap.is_marked(*v) {
                *v = Value::UNDEFINED;
            }
        }
        // Realm shapes are found by index and must survive an empty realm.
        self.cycle.realms.resize(self.realms.len(), false);
        for (i, r) in self.realms.iter_mut().enumerate() {
            if self.cycle.realms[i] {
                for s in r.shapes {
                    self.heap.shapes.mark(s);
                    let table = self.heap.shapes[s].table;
                    self.heap.tables.mark(table);
                }
            } else {
                r.intr = vec![];
                r.lex_vals = vec![];
                r.lex.clear();
                r.classes = vec![];
                r.last_match = None;
            }
        }
        // What finished calls have left above the top would be found again when the stack grows.
        let top = self.stack_top().min(self.stack.len());
        self.stack[top..].fill(Value::UNDEFINED);
        self.heap.end_mark(t.programs);
        self.tmp.shrink_to(1 << 12);
        self.cycle.phase = Phase::Codes(0);
    }
    fn sweep_weak(&mut self, weak: &[Object]) {
        let mut moved: FxMap<Object, Vec<u32>> = FxMap::default();
        for &o in weak {
            if let Kind::Map(m) | Kind::Set(m) = &mut self.om(o).kind {
                let to = m.compact();
                if !to.is_empty() {
                    moved.insert(o, to);
                }
            }
        }
        for &o in weak {
            let mut kind = std::mem::replace(&mut self.om(o).kind, Kind::Vacant);
            match &mut kind {
                Kind::WeakMap(m) | Kind::WeakSet(m) => m.retain(|k, _| self.heap.is_marked(*k)),
                Kind::WeakRef(v) if !self.heap.is_marked(*v) => *v = Value::UNDEFINED,
                Kind::Finalizer(f) => {
                    let heap = &self.heap;
                    let dead = &mut f.dead;
                    let had = dead.len();
                    f.entries.retain_mut(|e| {
                        if !heap.is_marked(e.2) {
                            e.2 = Value::UNDEFINED;
                        }
                        let alive = heap.is_marked(e.0);
                        if !alive {
                            dead.push(e.1);
                        }
                        alive
                    });
                    if had == 0 && !dead.is_empty() {
                        self.jobs.push_back(Job::Finalize(o));
                    }
                }
                Kind::Iter(i) if matches!(i.kind, IterKind::Map | IterKind::Set) => {
                    if let Some(to) = i.target.as_object().and_then(|m| moved.get(&m))
                        && let Some(&to) = to.get(i.at)
                    {
                        i.at = to as usize;
                    }
                }
                _ => {}
            }
            self.om(o).kind = kind;
        }
    }
}

impl MapData {
    /// Closes the holes. Returns the new position of each entry and of the end, or nothing if it was not worth it.
    pub(crate) fn compact(&mut self) -> Vec<u32> {
        if self.entries.len() < 16 || self.live() * 2 > self.entries.len() {
            return vec![];
        }
        self.first = 0;
        let mut to = Vec::with_capacity(self.entries.len() + 1);
        let mut n = 0;
        for e in &self.entries {
            to.push(n);
            n += !e.0.is_hole() as u32;
        }
        to.push(n);
        self.entries.retain(|e| !e.0.is_hole());
        self.entries.shrink_to_fit();
        self.index.values_mut().for_each(|i| *i = to[*i as usize]);
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, Engine};

    /// With the memory full, what is in use is all looked at before giving up. If the time ends then, it does not wait.
    #[test]
    fn a_full_memory_does_not_delay_the_end() {
        let mut e = Engine::new(Config::default());
        let r = e.new_realm();
        e.enter(r, |cx| {
            let fill = "var e; for (let i = 0; i < 1e6; i++) e = { e }";
            assert!(cx.eval_script(fill, "lleno.js", 1).is_ok());
            cx.collect();
            cx.memory_limit = cx.heap.bytes / 2;
            cx.deadline = Some(Instant::now());
            let out = cx.collect_some();
            assert!(matches!(out, Err(Error::Fatal(Fatal::Interrupted))));
            assert!(cx.collecting(), "ha esperado a mirarlo todo");
            // It goes on where it was, and nothing that is used is lost.
            (cx.deadline, cx.memory_limit) = (None, usize::MAX);
            cx.collect();
            let count = "let n = 0; for (let x = e; x; x = x.e) n++; if (n != 1e6) throw n";
            assert!(cx.eval_script(count, "lleno.js", 1).is_ok());
        });
    }
}
