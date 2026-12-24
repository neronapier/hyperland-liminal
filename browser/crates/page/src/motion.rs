//! The clock of the animations and transitions of the sheets: `lb-css` says how each one is at a given moment, and here
//! is when it started, when it has to be looked at again and what the page is told about it.
use crate::page::FRAME;
use crate::state::State;
use lb_css::{Changes, ComputedStyle, Moving, Phase, Pseudo, Transition, style};
use lb_dom::NodeId;
use std::{
    collections::HashMap,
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

struct Play {
    name: Arc<str>,
    start: Instant,
    /// The seconds it had when it was paused.
    paused: Option<f32>,
    started: bool,
    ended: bool,
    turn: f32,
}

impl Play {
    fn seconds(&self, now: Instant) -> f32 {
        self.paused
            .unwrap_or_else(|| now.saturating_duration_since(self.start).as_secs_f32())
    }
}

struct Fade {
    what: Transition,
    start: Instant,
    from: Arc<ComputedStyle>,
    to: Arc<ComputedStyle>,
    started: bool,
}

#[derive(Default)]
pub struct Motions {
    playing: HashMap<Of, Vec<Play>>,
    fading: HashMap<Of, Vec<Fade>>,
    pub told: Vec<Told>,
    /// When something will be in another place.
    pub next: Option<Instant>,
    /// What has been spent on computing and drawing since the last time everything was moved.
    pub spent: Duration,
}

impl Motions {
    fn is_empty(&self) -> bool {
        self.playing.is_empty() && self.fading.is_empty()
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
        let list = new.motion.names.iter().enumerate().map(|(n, name)| {
            let name = name.clone().unwrap_or_else(|| "".into());
            let mut p = match old.iter().position(|p| p.name == name) {
                Some(i) => old.swap_remove(i),
                None => Play {
                    name,
                    start: now,
                    paused: None,
                    started: false,
                    ended: false,
                    turn: 0.0,
                },
            };
            let still = states.get(n % states.len().max(1)) == Some(&style::AnimationState::Paused);
            match (still, p.paused) {
                (true, None) => p.paused = Some(p.seconds(now)),
                (false, Some(s)) => {
                    p.paused = None;
                    p.start = now
                        .checked_sub(Duration::try_from_secs_f32(s).unwrap_or_default())
                        .unwrap_or(now);
                }
                _ => {}
            }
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
        list.extend(start.into_iter().map(|what| Fade {
            what,
            start: now,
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
        let mut all: Vec<Of> = m.playing.keys().chain(m.fading.keys()).copied().collect();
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
                if p.name.is_empty() {
                    continue;
                }
                if !self.engine.has_keyframes(&p.name) {
                    // Its sheet can still arrive.
                    p.start = now;
                    continue;
                }
                let seconds = p.seconds(now);
                let phase = base.animation_phase(n, seconds);
                let list = &base.motion;
                let delay = list.delays.get(n % list.delays.len().max(1)).copied();
                let time = seconds - delay.unwrap_or(0.0);
                let long = list.durations.get(n % list.durations.len().max(1));
                let long = long.copied().flatten().unwrap_or(0.0);
                if !matches!(phase, Phase::Before(_)) && !p.started {
                    p.started = true;
                    say("animationstart", &p.name, 0.0);
                }
                match phase {
                    Phase::Before(_) if p.paused.is_none() => wait = wait.min(-time),
                    Phase::Running(_) => {
                        runs |= p.paused.is_none();
                        let turns = list.iterations.get(n % list.iterations.len().max(1));
                        stops &= turns.is_none_or(|t| t.is_finite());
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
                Some(p.seconds(now))
            };
            let mut out = plays.and_then(|_| self.engine.animated(of.0, of.1, parent, &seconds));
            if let Some(fades) = m.fading.get_mut(&of) {
                fades.retain_mut(|f| {
                    let time =
                        now.saturating_duration_since(f.start).as_secs_f32() - f.what.delay;
                    if time >= 0.0 && !f.started {
                        f.started = true;
                        say("transitionstart", f.what.property, 0.0);
                    }
                    if time >= f.what.duration {
                        say("transitionend", f.what.property, f.what.duration);
                        return false;
                    }
                    let part = if time < 0.0 {
                        wait = wait.min(-time);
                        0.0
                    } else {
                        runs = true;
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
