//! Animations and transitions at a given moment. There is no clock here: who calls says how much time has passed.
use crate::cascade::{Shared, frame};
use crate::context::Context;
use crate::declaration::{Property, parts_of};
use crate::engine::{Engine, Moving, Pseudo};
use crate::properties::Id;
use crate::sheet::Keyframes;
use crate::style::*;
use crate::variables::Budget;
use lb_dom::NodeId;
use std::cell::Cell;
use std::sync::Arc;

impl Easing {
    /// How far it goes when `x` of the time, from 0 to 1, has passed. It can go out of that range.
    pub fn at(&self, x: f32) -> f32 {
        match self {
            Self::Cubic([x1, y1, x2, y2]) => {
                cubic([*x1, *y1, *x2, *y2].map(f64::from), f64::from(x)) as f32
            }
            Self::Steps(n, position) => {
                let n = *n as f32;
                let mut step = (x * n).floor();
                if matches!(position, StepPosition::JumpStart | StepPosition::JumpBoth) {
                    step += 1.0;
                }
                let jumps = match position {
                    StepPosition::JumpNone => (n - 1.0).max(1.0),
                    StepPosition::JumpBoth => n + 1.0,
                    _ => n,
                };
                if x >= 0.0 {
                    step = step.max(0.0);
                }
                if x <= 1.0 {
                    step = step.min(jumps);
                }
                step / jumps
            }
            Self::Linear(points) => {
                let (Some(first), Some(last)) = (points.first(), points.last()) else {
                    return x;
                };
                if points.len() == 1 {
                    return first.1;
                }
                // Beyond the ends the first and the last stretch go on.
                let n = match points.iter().rposition(|p| p.0 <= x) {
                    None => 0,
                    Some(n) if n + 1 == points.len() && x > last.0 => n - 1,
                    Some(n) if n + 1 == points.len() => return last.1,
                    Some(n) => n,
                };
                let ((x0, y0), (x1, y1)) = (points[n], points[n + 1]);
                if x1 == x0 {
                    y1
                } else {
                    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
                }
            }
        }
    }
}

fn cubic([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    let curve = |a: f64, b: f64, t: f64| {
        let s = 1.0 - t;
        3.0 * s * s * t * a + 3.0 * s * t * t * b + t * t * t
    };
    if x <= 0.0 || x >= 1.0 {
        // The tangent of that end.
        let (ax, ay, bx, by) = if x <= 0.0 {
            (x1, y1, x2, y2)
        } else {
            (1.0 - x2, 1.0 - y2, 1.0 - x1, 1.0 - y1)
        };
        let slope = if ax > 0.0 {
            ay / ax
        } else if ay == 0.0 && bx > 0.0 {
            by / bx
        } else {
            0.0
        };
        return if x <= 0.0 {
            x * slope
        } else {
            1.0 + (x - 1.0) * slope
        };
    }
    // The curve never goes back in `x`: halving always finds it.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let middle = (low + high) / 2.0;
        if curve(x1, x2, middle) < x {
            low = middle
        } else {
            high = middle
        }
    }
    curve(y1, y2, (low + high) / 2.0)
}

/// Something that has to go little by little from one style to the next.
#[derive(Clone, PartialEq, Debug)]
pub struct Transition {
    pub property: &'static str,
    /// In seconds, as the delay.
    pub duration: f32,
    pub delay: f32,
    pub easing: Easing,
}

/// Where an animation is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// It has not started. With a value if it can be seen already, as in the others.
    Before(Option<f32>),
    /// The part done of the current turn, from 0 to 1, with its direction but without its easing.
    Running(f32),
    After(Option<f32>),
}

impl Phase {
    pub fn progress(self) -> Option<f32> {
        match self {
            Self::Before(p) | Self::After(p) => p,
            Self::Running(p) => Some(p),
        }
    }
}

/// The lists of an animation can have less elements than names: they start again.
fn nth<T: Clone + Default>(list: &[T], n: usize) -> T {
    if list.is_empty() {
        T::default()
    } else {
        list[n % list.len()].clone()
    }
}
fn nth_easing(list: &[Easing], n: usize) -> Easing {
    if list.is_empty() {
        Easing::EASE
    } else {
        list[n % list.len()].clone()
    }
}

impl ComputedStyle {
    pub(crate) fn has_transitions(&self) -> bool {
        let m = &self.motion;
        (0..m.transition_durations.len().max(m.transition_delays.len())).any(|n| {
            nth(&m.transition_durations, n).max(0.0) + nth(&m.transition_delays, n) > 0.0
        })
    }

    /// The transitions that start when an element that was like this becomes like `after`.
    pub fn transitions_to(&self, after: &Self) -> Vec<Transition> {
        let m = &after.motion;
        let some = |n: usize| {
            nth(&m.transition_durations, n).max(0.0) + nth(&m.transition_delays, n) > 0.0
        };
        if !(0..m.transition_durations.len().max(m.transition_delays.len())).any(some) {
            return vec![];
        }
        let mut out: Vec<Transition> = vec![];
        for (n, name) in m
            .transition_properties
            .iter()
            .enumerate()
            .filter(|(n, _)| some(*n))
        {
            let ids = match name {
                TransitionProperty::None => vec![],
                TransitionProperty::All => Id::ALL.to_vec(),
                TransitionProperty::Name(name) => ids_of(name, after),
            };
            for id in ids {
                if id.group() == "motion" || id.same(self, after) {
                    continue;
                }
                let discrete = nth(&m.transition_behaviors, n) == TransitionBehavior::AllowDiscrete;
                if !discrete && !can_mix(id, self, after) {
                    continue;
                }
                // The last one that names it wins.
                out.retain(|t| t.property != id.name());
                out.push(Transition {
                    property: id.name(),
                    duration: nth(&m.transition_durations, n).max(0.0),
                    delay: nth(&m.transition_delays, n),
                    easing: nth_easing(&m.transition_easings, n),
                });
            }
        }
        // Those with a later and shorter entry that says "no transition".
        out.retain(|t| {
            let last = m
                .transition_properties
                .iter()
                .enumerate()
                .rev()
                .find(|(_, p)| match p {
                    TransitionProperty::None => false,
                    TransitionProperty::All => true,
                    TransitionProperty::Name(n) => {
                        ids_of(n, after).iter().any(|i| i.name() == t.property)
                    }
                });
            last.is_some_and(|(n, _)| some(n))
        });
        out
    }

    /// Puts in this style the value of `property` that is at `t` (0 is `from` and 1 is `to`) between two others.
    /// `t` is the one that comes out of `Easing::at`.
    pub fn put_between(&mut self, property: &str, from: &Self, to: &Self, t: f32) {
        for id in ids_of(property, to) {
            mix(id, from, to, t, self);
        }
    }

    /// The animation `n` of the list when `elapsed` seconds have passed since it started, pauses not included.
    pub fn animation_phase(&self, n: usize, elapsed: f32) -> Phase {
        let m = &self.motion;
        let duration = nth(&m.durations, n).unwrap_or(0.0).max(0.0);
        let count = m
            .iterations
            .get(n % m.iterations.len().max(1))
            .copied()
            .unwrap_or(1.0)
            .max(0.0);
        let fill = nth(&m.fills, n);
        let time = elapsed - nth(&m.delays, n);
        let active = if duration == 0.0 {
            0.0
        } else {
            duration * count
        };
        let turned = |turn: f32, part: f32| {
            let odd = turn % 2.0 == 1.0;
            let back = match nth(&m.directions, n) {
                AnimationDirection::Normal => false,
                AnimationDirection::Reverse => true,
                AnimationDirection::Alternate => odd,
                AnimationDirection::AlternateReverse => !odd,
            };
            if back { 1.0 - part } else { part }
        };
        if time < 0.0 {
            let seen = matches!(fill, AnimationFill::Backwards | AnimationFill::Both);
            return Phase::Before(seen.then(|| turned(0.0, 0.0)));
        }
        if time >= active {
            let seen = matches!(fill, AnimationFill::Forwards | AnimationFill::Both);
            let (turn, part) = match count {
                c if c.is_infinite() => (0.0, 1.0),
                c if c > 0.0 && c.fract() == 0.0 => (c - 1.0, 1.0),
                c => (c.floor(), c.fract()),
            };
            return Phase::After(seen.then(|| turned(turn, part)));
        }
        let whole = time / duration;
        Phase::Running(turned(whole.floor(), whole.fract()))
    }
}

/// Also those of a shorthand. The logical ones, as they are in `s`.
fn ids_of(name: &str, s: &ComputedStyle) -> Vec<Id> {
    let one = |p: Property| match &p {
        Property::Longhand(id) => Some(*id),
        Property::Custom(_) => None,
        p => p
            .logical()
            .map(|l| l.resolve(s.text.writing_mode, s.text.direction)),
    };
    parts_of(name)
        .unwrap_or_default()
        .into_iter()
        .filter_map(one)
        .collect()
}

fn can_mix(id: Id, a: &ComputedStyle, b: &ComputedStyle) -> bool {
    if id == Id::Visibility {
        return true;
    }
    let mut out = b.clone();
    with_context(b, |cx| id.lerp(a, b, 0.5, &mut out, cx))
}

fn with_context<R>(s: &ComputedStyle, f: impl FnOnce(&Context) -> R) -> R {
    // What is mixed is computed already: only the types ask for a context.
    thread_local!(static PLAIN: crate::engine::Environment = crate::engine::Environment::default());
    PLAIN.with(|e| f(&Context::without_element(e, &s.font)))
}

fn mix(id: Id, a: &ComputedStyle, b: &ComputedStyle, t: f32, out: &mut ComputedStyle) {
    // Seen for as long as one of the two is.
    if id == Id::Visibility && a.text.visibility != b.text.visibility {
        let visible = |s: &ComputedStyle| s.text.visibility == Visibility::Visible;
        let from = match t {
            _ if t <= 0.0 => a,
            _ if t >= 1.0 || visible(b) => b,
            _ => a,
        };
        return id.copy(from, out);
    }
    if !with_context(b, |cx| id.lerp(a, b, t, out, cx)) {
        id.copy(if t < 0.5 { a } else { b }, out);
    }
}

impl Engine {
    /// If some sheet says how the animation with this name goes.
    pub fn has_keyframes(&self, name: &Atom) -> bool {
        self.kept.keyframes(name).is_some()
    }

    /// What `Styles::get` answers from now on for some elements.
    pub fn set_moving(&mut self, moving: Moving) {
        self.styles.moving = moving;
    }

    /// The style of an element with its animations at some moment. `elapsed` gives the seconds since each one of its
    /// list started, without the time paused, or `None` if it does not run. `None` if it is as without them.
    ///
    /// Later animations win over earlier ones. `animation-composition` counts as `replace`, and custom properties are
    /// not animated.
    pub fn animated(
        &self,
        element: NodeId,
        pseudo: Option<Pseudo>,
        parent: Option<NodeId>,
        elapsed: &dyn Fn(usize) -> Option<f32>,
    ) -> Option<Arc<ComputedStyle>> {
        let styles = self.styles();
        let base = match pseudo {
            Some(p) => styles.own_pseudo(element, p)?,
            None => styles.own(element)?,
        };
        let parent = if pseudo.is_some() {
            styles.own(element)
        } else {
            parent.and_then(|p| styles.own(p))
        };
        let mut out = None;
        for (n, name) in base.motion.names.iter().enumerate() {
            let Some(frames) = name.as_ref().and_then(|n| self.kept.keyframes(n)) else {
                continue;
            };
            let Some(progress) = elapsed(n).and_then(|e| base.animation_phase(n, e).progress())
            else {
                continue;
            };
            let easing = nth_easing(&base.motion.easings, n);
            let out = out.get_or_insert_with(|| ComputedStyle::clone(base));
            self.play(base, parent.map(|p| &**p), frames, progress, &easing, out);
        }
        out.map(Arc::new)
    }

    fn play(
        &self,
        base: &Arc<ComputedStyle>,
        parent: Option<&ComputedStyle>,
        frames: &Keyframes,
        progress: f32,
        easing: &Easing,
        out: &mut ComputedStyle,
    ) {
        let registered = Default::default();
        let shared = Shared {
            environment: &self.environment,
            registered: &registered,
            budget: Budget(Cell::new(Budget::FULL)),
            parsed: Default::default(),
        };
        let root = self.kept.root_font();
        let steps: Vec<_> = frames
            .frames
            .iter()
            .map(|f| {
                (
                    f.at,
                    f.easing.as_ref(),
                    frame(base, parent, &f.declarations, root, &shared),
                )
            })
            .collect();
        let mut ids: Vec<Id> = steps.iter().flat_map(|s| s.2.1.iter().copied()).collect();
        ids.sort();
        ids.dedup();
        for id in ids.into_iter().filter(|i| i.group() != "motion") {
            let with = || steps.iter().filter(|s| s.2.1.contains(&id));
            // Without a frame at an end, it is there as if there were no animation.
            let before = with()
                .rfind(|s| s.0 <= progress)
                .map(|s| (s.0, s.1, &s.2.0));
            let after = with().find(|s| s.0 > progress).map(|s| (s.0, &s.2.0));
            let (from, own, a) = before.unwrap_or((0.0, None, &**base));
            let (to, b) = match after {
                Some(a) => a,
                None if from >= 1.0 => {
                    id.copy(a, out);
                    continue;
                }
                None => (1.0, &**base),
            };
            let part = if to > from {
                (progress - from) / (to - from)
            } else {
                1.0
            };
            mix(id, a, b, own.unwrap_or(easing).at(part), out);
        }
    }
}
