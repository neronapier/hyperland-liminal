//! The clock of the animations and transitions of the sheets: `lb-css` says how each one is at a given moment, and here
//! is when it started, when it has to be looked at again and what the page is told about it.
use crate::page::FRAME;
use crate::state::State;
use lb_css::{Changes, ComputedStyle, Keyframes, Moving, Phase, Pseudo, Timing, Transition, style};
use lb_dom::NodeId;
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The rest of a page that moves more things than these stays still.
const MOST: usize = 2_000;
/// What nobody sees does not need every frame, only to be in its place when it appears.
const UNSEEN: Duration = Duration::from_millis(250);

type Of = (NodeId, Option<Pseudo>);

/// Something that the page has to be told.
pub struct Told {
    pub node: NodeId,
    pub pseudo: Option<Pseudo>,
    pub event: &'static str,
    /// Of the animation, or the property.
    pub name: String,
    pub seconds: f32,
}

/// The time of an animation, in seconds since the document was born. Whoever has it in a script can stop it and move it.
#[derive(Debug, Clone)]
pub struct Clock {
    start: f64,
    /// Where it was stopped.
    held: Option<f64>,
    pub rate: f64,
    /// When it finishes.
    pub end: f64,
    pub done: bool,
    /// It does nothing: it has been cancelled, or never started.
    pub idle: bool,
    /// A script has said if it runs: the sheet no longer does.
    own: bool,
}

pub type Shared = Rc<RefCell<Clock>>;

impl Clock {
    pub fn new(now: f64) -> Self {
        Self {
            start: now,
            held: None,
            rate: 1.0,
            end: f64::INFINITY,
            done: false,
            idle: false,
            own: false,
        }
    }

    pub fn stopped() -> Self {
        Self {
            idle: true,
            ..Self::new(0.0)
        }
    }

    pub fn time(&self, now: f64) -> f64 {
        let t = (self.held).unwrap_or((now - self.start) * self.rate);
        match self.done {
            true if self.rate < 0.0 => t.max(0.0),
            true => t.min(self.end),
            false => t,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.held.is_some() && !self.done
    }

    pub fn set(&mut self, t: f64, now: f64) {
        (self.done, self.idle) = (false, false);
        if self.held.is_some() || self.rate == 0.0 {
            self.held = Some(t);
        } else {
            self.start = now - t / self.rate;
        }
    }

    fn hold(&mut self, now: f64) {
        if self.held.is_none() {
            self.held = Some(self.time(now));
        }
    }

    fn go_on(&mut self, now: f64) {
        if let Some(t) = self.held
            && self.rate != 0.0
        {
            self.held = None;
            self.start = now - t / self.rate;
        }
    }

    pub fn pause(&mut self, now: f64) {
        if self.idle {
            self.set(0.0, now);
        }
        self.hold(now);
        (self.own, self.done) = (true, false);
    }

    /// From the start again if it had finished.
    pub fn play(&mut self, now: f64) {
        let t = if self.idle { 0.0 } else { self.time(now) };
        let over = self.idle || t >= self.end || t < 0.0;
        let back = self.idle || t <= 0.0 || t > self.end;
        let t = match self.rate {
            r if r >= 0.0 && over => 0.0,
            r if r < 0.0 && back => self.end,
            _ => t,
        };
        (self.own, self.done, self.idle, self.held) = (true, false, false, None);
        self.set(t, now);
    }

    pub fn finish(&mut self, now: f64) {
        let t = if self.rate < 0.0 { 0.0 } else { self.end };
        self.held = None;
        self.set(t, now);
        (self.own, self.done) = (true, true);
    }

    pub fn cancel(&mut self) {
        (self.own, self.done, self.idle, self.held) = (true, false, true, None);
    }

    pub fn set_rate(&mut self, rate: f64, now: f64) {
        let t = self.time(now);
        self.rate = rate;
        if !self.idle {
            self.set(t, now);
        }
    }

    pub fn start(&self) -> Option<f64> {
        (!self.idle && self.held.is_none()).then_some(self.start)
    }

    pub fn set_start(&mut self, at: f64) {
        (self.held, self.idle, self.done, self.start) = (None, false, false, at);
    }

    /// If it has just finished, it stays there.
    fn settle(&mut self, now: f64) {
        if self.done || self.idle || self.held.is_some() {
            return;
        }
        let t = self.time(now);
        self.done = if self.rate < 0.0 {
            t <= 0.0
        } else {
            t >= self.end
        };
    }
}

/// One of a script, with what moves.
#[derive(Debug)]
pub struct Effect {
    pub target: Option<NodeId>,
    pub pseudo: Option<Pseudo>,
    pub frames: Keyframes,
    /// What it changes, as it was written.
    pub names: Vec<String>,
    pub timing: Timing,
}

#[derive(Debug, Clone)]
pub struct Scripted {
    pub clock: Shared,
    pub effect: Rc<RefCell<Effect>>,
}

/// One of a sheet, for the scripts.
pub struct Styled {
    pub clock: Shared,
    pub node: NodeId,
    pub pseudo: Option<Pseudo>,
    /// Of the animation, or the property.
    pub name: String,
    pub is_transition: bool,
    pub timing: Timing,
}

struct Play {
    name: Arc<str>,
    clock: Shared,
    started: bool,
    ended: bool,
    turn: f32,
}

struct Fade {
    what: Transition,
    clock: Shared,
    from: Arc<ComputedStyle>,
    to: Arc<ComputedStyle>,
    started: bool,
}

/// Whoever has its clock finds out that it is no longer there.
fn gone(clock: &Shared) {
    let mut c = clock.borrow_mut();
    if !c.done {
        c.idle = true;
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        gone(&self.clock);
    }
}

impl Drop for Fade {
    fn drop(&mut self) {
        gone(&self.clock);
    }
}

#[derive(Default)]
pub struct Motions {
    playing: HashMap<Of, Vec<Play>>,
    fading: HashMap<Of, Vec<Fade>>,
    /// Those of the scripts, in the order in which they started.
    pub scripted: Vec<Scripted>,
    pub told: Vec<Told>,
    /// When something will be in another place.
    pub next: Option<Instant>,
    /// What has been spent on computing and drawing since the last time everything was moved.
    pub spent: Duration,
}

impl Motions {
    fn is_empty(&self) -> bool {
        self.playing.is_empty() && self.fading.is_empty() && self.scripted.is_empty()
    }
}

/// `None` also if it is not shown: then nothing of it moves.
fn own(s: &State, of: Of) -> Option<Arc<ComputedStyle>> {
    let styles = s.engine.styles();
    let found = match of.1 {
        None => styles.own(of.0),
        Some(p) => styles.own_pseudo(of.0, p),
    };
    found
        .filter(|s| s.layout.display != style::Display::None)
        .cloned()
}

impl State {
    /// The time of its animations.
    pub fn motion_clock(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.born).as_secs_f64()
    }

    /// Those of the sheets that something has now.
    pub fn styled_motions(&self, wanted: impl Fn(NodeId) -> bool) -> Vec<Styled> {
        let mut out = vec![];
        for (of, list) in &self.motions.fading {
            for f in list.iter().filter(|_| wanted(of.0)) {
                let timing = Timing {
                    delay: f.what.delay,
                    end_delay: 0.0,
                    duration: f.what.duration,
                    iterations: 1.0,
                    iteration_start: 0.0,
                    direction: Default::default(),
                    fill: style::AnimationFill::Backwards,
                    easing: f.what.easing.clone(),
                };
                out.push(Styled {
                    clock: f.clock.clone(),
                    node: of.0,
                    pseudo: of.1,
                    name: f.what.property.into(),
                    is_transition: true,
                    timing,
                });
            }
        }
        for (of, list) in &self.motions.playing {
            let Some(base) = own(self, *of).filter(|_| wanted(of.0)) else {
                continue;
            };
            for (n, p) in list.iter().enumerate() {
                let timing = base.animation_timing(n);
                let filled = matches!(timing.phase(timing.end()), Phase::After(Some(_)));
                let c = p.clock.borrow();
                if p.name.is_empty() || c.idle || p.ended && !filled {
                    continue;
                }
                out.push(Styled {
                    clock: p.clock.clone(),
                    node: of.0,
                    pseudo: of.1,
                    name: p.name.to_string(),
                    is_transition: false,
                    timing,
                });
            }
        }
        out.sort_by_key(|s| (!s.is_transition, s.node.index()));
        out
    }

    /// After computing the styles: what starts, and what is no longer there.
    pub(crate) fn styles_changed(&mut self, changes: &Changes) {
        let now = Instant::now();
        let mut before: HashMap<Of, &Arc<ComputedStyle>> = HashMap::new();
        if !self.sheets_loading() {
            before.extend(changes.before.iter().map(|(n, p, s)| ((*n, *p), s)));
        }
        for (node, _) in &changes.elements {
            for pseudo in [None, Some(Pseudo::Before), Some(Pseudo::After)] {
                let of = (*node, pseudo);
                let Some(new) = own(self, of) else {
                    self.motions.playing.remove(&of);
                    self.motions.fading.remove(&of);
                    continue;
                };
                self.play(of, &new, now);
                self.fade(of, before.get(&of).copied(), &new, now);
            }
        }
        if !self.motions.is_empty() || !self.engine.styles().moving().is_empty() {
            self.move_to(now);
        }
    }

    fn play(&mut self, of: Of, new: &ComputedStyle, now: Instant) {
        if new.motion.names.iter().all(Option::is_none) {
            self.motions.playing.remove(&of);
            return;
        }
        if self.motions.playing.len() >= MOST && !self.motions.playing.contains_key(&of) {
            return;
        }
        let mut old = self.motions.playing.remove(&of).unwrap_or_default();
        let states = &new.motion.states;
        let now = self.motion_clock(now);
        let list = new.motion.names.iter().enumerate().map(|(n, name)| {
            let name = name.clone().unwrap_or_else(|| "".into());
            let p = match old.iter().position(|p| p.name == name) {
                Some(i) => old.swap_remove(i),
                None => Play {
                    name,
                    clock: Rc::new(RefCell::new(Clock::new(now))),
                    started: false,
                    ended: false,
                    turn: 0.0,
                },
            };
            let still = states.get(n % states.len().max(1)) == Some(&style::AnimationState::Paused);
            let mut c = p.clock.borrow_mut();
            if !c.own && !c.done {
                if still {
                    c.hold(now);
                } else {
                    c.go_on(now);
                }
            }
            drop(c);
            p
        });
        let list = list.collect();
        self.motions.playing.insert(of, list);
    }

    fn fade(
        &mut self,
        of: Of,
        old: Option<&Arc<ComputedStyle>>,
        new: &Arc<ComputedStyle>,
        now: Instant,
    ) {
        let Some(old) = old else {
            // It has changed, and now without transitions.
            self.motions.fading.remove(&of);
            return;
        };
        let start = old.transitions_to(new);
        let mut list = self.motions.fading.remove(&of).unwrap_or_default();
        if start.is_empty() && list.is_empty() || self.motions.fading.len() >= MOST {
            return;
        }
        // It goes on from where it is seen, that can be halfway to another place.
        let seen = self.engine.styles().moving().get(&of);
        let from = seen.unwrap_or(old).clone();
        list.retain(|f| !start.iter().any(|t| t.property == f.what.property));
        for f in &mut list {
            f.to = new.clone();
        }
        let now = self.motion_clock(now);
        list.extend(start.into_iter().map(|what| Fade {
            what,
            clock: Rc::new(RefCell::new(Clock::new(now))),
            from: from.clone(),
            to: new.clone(),
            started: false,
        }));
        if !list.is_empty() {
            self.motions.fading.insert(of, list);
        }
    }

    /// Puts everything where it goes now, and leaves noted when to look again.
    pub(crate) fn move_to(&mut self, now: Instant) {
        let mut m = std::mem::take(&mut self.motions);
        // An expensive page has fewer frames, so that the rest of it still answers; and what never stops, fewer still.
        let cost = std::mem::take(&mut m.spent);
        let clock = self.motion_clock(now);
        for s in &m.scripted {
            let mut c = s.clock.borrow_mut();
            c.end = f64::from(s.effect.borrow().timing.end());
            c.settle(clock);
        }
        // Those that have finished and leave no trace.
        m.scripted.retain(|s| {
            let (c, e) = (s.clock.borrow(), s.effect.borrow());
            let t = c.time(clock) as f32;
            !c.idle && (!c.done || e.timing.phase(t).progress().is_some())
        });
        forget_covered(&mut m.scripted);
        let moved = m.scripted.iter().filter_map(|s| {
            let e = s.effect.borrow();
            Some((e.target?, e.pseudo))
        });
        let mut all: Vec<Of> = m
            .playing
            .keys()
            .chain(m.fading.keys())
            .copied()
            .chain(moved)
            .collect();
        all.sort_unstable_by_key(|(n, p)| (n.index(), p.map(|p| p as u8)));
        all.dedup();
        let mut moving = Moving::new();
        let mut next: Option<Instant> = None;
        for of in all {
            let Some(base) = own(self, of) else {
                m.playing.remove(&of);
                m.fading.remove(&of);
                continue;
            };
            let (mut runs, mut stops) = (false, true);
            let mut wait = f32::INFINITY;
            let mut say = |event, name: &str, seconds| {
                m.told.push(Told {
                    node: of.0,
                    pseudo: of.1,
                    event,
                    name: name.into(),
                    seconds,
                });
            };
            let mut plays = m.playing.get_mut(&of);
            for (n, p) in plays.iter_mut().flat_map(|l| l.iter_mut().enumerate()) {
                if p.name.is_empty() || p.clock.borrow().idle {
                    continue;
                }
                if !self.engine.has_keyframes(&p.name) {
                    // Its sheet can still arrive.
                    p.clock.borrow_mut().start = clock;
                    continue;
                }
                let timing = base.animation_timing(n);
                let mut c = p.clock.borrow_mut();
                c.end = f64::from(timing.end());
                let paused = c.is_paused();
                let seconds = c.time(clock) as f32;
                let phase = timing.phase(seconds);
                let time = seconds - timing.delay;
                let long = timing.duration;
                if matches!(phase, Phase::Before(_) | Phase::Running(_)) && !c.done {
                    p.ended = false;
                } else {
                    c.done = true;
                }
                if !matches!(phase, Phase::Before(_)) && !p.started {
                    p.started = true;
                    say("animationstart", &p.name, 0.0);
                }
                match phase {
                    Phase::Before(_) if !paused => wait = wait.min(-time),
                    Phase::Running(_) => {
                        runs |= !paused;
                        stops &= timing.iterations.is_finite();
                        let turn = (time / long).floor();
                        if turn > p.turn {
                            say("animationiteration", &p.name, turn * long);
                        }
                        p.turn = turn;
                    }
                    Phase::After(_) if !p.ended => {
                        p.ended = true;
                        say("animationend", &p.name, long * (p.turn + 1.0));
                    }
                    _ => {}
                }
            }
            let parent = self.doc.parent(of.0);
            let plays = m.playing.get(&of);
            let seconds = |n: usize| {
                let p = plays?.get(n)?;
                let c = p.clock.borrow();
                (!c.idle).then(|| c.time(clock) as f32)
            };
            let mut out = plays.and_then(|_| self.engine.animated(of.0, of.1, parent, &seconds));
            if let Some(fades) = m.fading.get_mut(&of) {
                fades.retain_mut(|f| {
                    let mut c = f.clock.borrow_mut();
                    c.end = f64::from((f.what.delay + f.what.duration).max(0.0));
                    if c.idle {
                        return false;
                    }
                    let paused = c.is_paused();
                    let time = c.time(clock) as f32 - f.what.delay;
                    if time >= 0.0 && !f.started {
                        f.started = true;
                        say("transitionstart", f.what.property, 0.0);
                    }
                    if time >= f.what.duration {
                        say("transitionend", f.what.property, f.what.duration);
                        c.done = true;
                        return false;
                    }
                    let part = if time < 0.0 {
                        if !paused {
                            wait = wait.min(-time);
                        }
                        0.0
                    } else {
                        runs |= !paused;
                        f.what.easing.at(time / f.what.duration)
                    };
                    let to = f.to.clone();
                    let out = Arc::make_mut(out.get_or_insert_with(|| base.clone()));
                    out.put_between(f.what.property, &f.from, &to, part);
                    true
                });
                if fades.is_empty() {
                    m.fading.remove(&of);
                }
            }
            for x in &m.scripted {
                let (c, e) = (x.clock.borrow(), x.effect.borrow());
                if e.target != Some(of.0) || e.pseudo != of.1 {
                    continue;
                }
                let t = c.time(clock) as f32;
                let phase = e.timing.phase(t);
                if !c.done && !c.is_paused() && c.rate != 0.0 {
                    let (before, over) = (t < e.timing.delay, matches!(phase, Phase::After(_)));
                    let rate = c.rate as f32;
                    match rate > 0.0 {
                        true if before => wait = wait.min((e.timing.delay - t) / rate),
                        true if over => wait = wait.min((e.timing.end() - t) / rate),
                        _ => {
                            runs = true;
                            stops &= e.timing.iterations.is_finite();
                        }
                    }
                }
                if let Some(p) = phase.progress() {
                    let out = out.get_or_insert_with(|| base.clone());
                    let p = e.timing.easing.at(p);
                    self.engine
                        .play_script(of.0, of.1, parent, &e.frames, p, out);
                }
            }
            if let Some(s) = out {
                moving.insert(of, s);
            }
            let mut at = |t: Instant| next = Some(next.map_or(t, |n| n.min(t)));
            if runs {
                let port = self.viewport();
                let seen = self
                    .layout
                    .bounding_rect(&self.scroll, of.0)
                    .is_none_or(|r| {
                        r.x < port.width && r.right() > 0.0 && r.y < port.height && r.bottom() > 0.0
                    });
                let rest = cost * if stops { 2 } else { 12 };
                at(now + rest.clamp(if seen { FRAME } else { UNSEEN }, UNSEEN * 2));
            }
            if let Ok(d) = Duration::try_from_secs_f32(wait) {
                at(now + d);
            }
        }
        // Those that nobody sees also finish.
        for x in &m.scripted {
            let c = x.clock.borrow();
            let e = x.effect.borrow();
            let shown = e.target.is_some_and(|t| own(self, (t, e.pseudo)).is_some());
            if shown || c.done || c.is_paused() || c.rate == 0.0 {
                continue;
            }
            let t = c.time(clock);
            let left = if c.rate > 0.0 { c.end - t } else { t } / c.rate.abs();
            if let Ok(d) = Duration::try_from_secs_f64(left.max(0.0)) {
                let t = now + d.min(Duration::from_secs(3600));
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        }
        m.next = next;
        self.motions = m;
        let old = self.engine.styles().moving();
        let damage = |of: &Of, a: &Arc<ComputedStyle>| {
            let b = moving.get(of).cloned().or_else(|| own(self, *of));
            b.is_none_or(|b| **a != *b)
        };
        let changed = old.iter().any(|(of, a)| damage(of, a))
            || moving.iter().any(|(of, _)| !old.contains_key(of));
        self.stale_layout |= changed;
        self.engine.set_moving(moving);
    }

    /// If something has to move already.
    pub fn motion_step(&mut self, now: Instant) {
        if self.motions.next.is_some_and(|t| t <= now) {
            self.move_to(now);
        }
    }
}

/// One that has finished and stays, under another of the same that covers all that it changes, is no longer needed.
fn forget_covered(all: &mut Vec<Scripted>) {
    if all.len() < 2 {
        return;
    }
    let mut covered: HashMap<Of, Vec<String>> = HashMap::new();
    let mut keep = vec![true; all.len()];
    for (i, s) in all.iter().enumerate().rev() {
        let (c, e) = (s.clock.borrow(), s.effect.borrow());
        let Some(n) = e.target.filter(|_| c.done) else {
            continue;
        };
        let names = covered.entry((n, e.pseudo)).or_default();
        keep[i] = !e.names.iter().all(|x| names.contains(x));
        for x in &e.names {
            if !names.contains(x) {
                names.push(x.clone());
            }
        }
    }
    let mut i = 0;
    all.retain(|_| {
        i += 1;
        keep[i - 1]
    });
}
