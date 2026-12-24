//! `element.animate()` and what it gives: animations that a script starts, stops and moves.
use super::{
    change,
    core::{Call, Data, Obj, Table, class, dom_error, members, option},
    event,
    node::wrap,
    style,
};
use crate::{
    motion::{Clock, Effect, Scripted, Styled},
    world::{Run, World},
};
use lb_css::{
    Keyframe, Keyframes, Pseudo, Timing,
    style::{AnimationDirection, AnimationFill, Easing},
};
use lb_dom::NodeId;
use lb_js::{Cx, Global, JsResult, Object, PropKey, Value};
use std::{cell::RefCell, rc::Rc, time::Instant};

/// Nobody writes more, and one that does it on purpose would not let anything else happen.
const MOST: usize = 10_000;

/// Those given to a script, that has to be told when they finish.
pub struct Given {
    object: Global,
    which: Scripted,
    told: bool,
}

/// `backgroundColor` as it is written in a sheet.
fn dashed(name: &str) -> String {
    match name {
        "cssFloat" => return "float".into(),
        "cssOffset" => return "offset".into(),
        n if n.starts_with("--") => return n.into(),
        _ => {}
    }
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn camel(name: &str) -> String {
    if name.starts_with("--") {
        return name.into();
    }
    if name == "float" {
        return "cssFloat".into();
    }
    let mut up = false;
    let letters = name.chars().filter_map(|c| {
        if c == '-' {
            up = true;
            return None;
        }
        Some(if std::mem::take(&mut up) {
            c.to_ascii_uppercase()
        } else {
            c
        })
    });
    letters.collect()
}

#[derive(Default)]
struct Raw {
    offset: Option<f64>,
    easing: Option<Easing>,
    values: Vec<(String, String)>,
}

impl Call<'_> {
    fn easing(&mut self, v: Value) -> JsResult<Option<Easing>> {
        if v.is_undefined() {
            return Ok(None);
        }
        let t = self.cx.to_rust_string(v)?;
        match Easing::from_text(&t) {
            Some(e) => Ok(Some(e)),
            None => Err(self
                .cx
                .type_error(format!("'{t}' is not a valid value for easing"))),
        }
    }

    fn offset(&mut self, v: Value) -> JsResult<Option<f64>> {
        if v.is_nullish() {
            return Ok(None);
        }
        let n = self.cx.to_number(v)?;
        if !(0.0..=1.0).contains(&n) {
            return Err(self.cx.type_error("Offsets must be between 0 and 1."));
        }
        Ok(Some(n))
    }

    /// In both forms: a list of frames, or an object with a list for each property.
    fn frames(&mut self, v: Value) -> JsResult<(Keyframes, Vec<String>)> {
        let mut all: Vec<Raw> = vec![];
        if let Some(o) = v.as_object() {
            if !self.is_list(v) {
                all = self.frames_by_property(o)?;
            } else {
                for f in self.cx.list_from(v)?.into_iter().take(MOST) {
                    let mut raw = Raw::default();
                    if let Some(f) = f.as_object() {
                        for (k, v) in self.entries_of(f)? {
                            match k.as_str() {
                                "offset" => raw.offset = self.offset(v)?,
                                "easing" => raw.easing = self.easing(v)?,
                                "composite" => {}
                                _ if v.is_undefined() => {}
                                _ => {
                                    let t = self.cx.to_rust_string(v)?;
                                    raw.values.push((dashed(&k), t));
                                }
                            }
                        }
                    }
                    all.push(raw);
                }
            }
        } else if !v.is_nullish() {
            return Err(self.cx.type_error("Keyframes must be an object or a list"));
        }
        let mut last = 0.0;
        for o in all.iter().filter_map(|f| f.offset) {
            if o < last {
                return Err(self.cx.type_error("Offsets must be in order."));
            }
            last = o;
        }
        // Those without a place are spread between the ones that have it.
        let many = all.len();
        if many > 0 {
            let end = &mut all[many - 1];
            end.offset = end.offset.or(Some(1.0));
            if many > 1 {
                all[0].offset = all[0].offset.or(Some(0.0));
            }
        }
        let mut i = 0;
        while i < many {
            let next = (i + 1..many).find(|n| all[*n].offset.is_some());
            let Some(n) = next else { break };
            let (a, b) = (all[i].offset.unwrap_or(0.0), all[n].offset.unwrap_or(1.0));
            for (k, f) in all[i..n].iter_mut().enumerate().skip(1) {
                f.offset = Some(a + (b - a) * k as f64 / (n - i) as f64);
            }
            i = n;
        }
        let mut names: Vec<String> = vec![];
        let mut frames = vec![];
        for f in all {
            let mut text = String::new();
            for (k, v) in &f.values {
                if v.contains([';', '!']) {
                    continue;
                }
                text += &format!("{k}: {v};");
                if !names.contains(k) {
                    names.push(k.clone());
                }
            }
            frames.push(Keyframe::new(
                f.offset.unwrap_or(1.0) as f32,
                &text,
                f.easing,
            ));
        }
        let k = Keyframes {
            name: "".into(),
            frames,
        };
        Ok((k, names))
    }

    fn is_list(&self, v: Value) -> bool {
        (v.as_object()).is_some_and(|o| self.cx.class_name(o) == "Array")
    }

    fn entries_of(&mut self, o: Object) -> JsResult<Vec<(String, Value)>> {
        let mut out = vec![];
        for k in self.cx.own_keys(o)?.into_iter().take(1000) {
            let seen = self.cx.get_own_property(o, k)?;
            if matches!(k, PropKey::Sym(_)) || seen.and_then(|d| d.enumerable) != Some(true) {
                continue;
            }
            let v = self.cx.get(o, k)?;
            let name = self.cx.key_value(k);
            out.push((self.cx.to_rust_string(name)?, v));
        }
        Ok(out)
    }

    fn frames_by_property(&mut self, o: Object) -> JsResult<Vec<Raw>> {
        let mut all: Vec<Raw> = vec![];
        let (mut offsets, mut easings) = (vec![], vec![]);
        for (k, v) in self.entries_of(o)? {
            let list = match self.is_list(v) {
                true => self.cx.list_from(v)?,
                false => vec![v],
            };
            match k.as_str() {
                "offset" => {
                    for v in list {
                        offsets.push(self.offset(v)?);
                    }
                }
                "easing" => {
                    for v in list {
                        easings.push(self.easing(v)?);
                    }
                }
                "composite" => {}
                _ => {
                    let many = list.len().min(MOST);
                    for (i, v) in list.into_iter().take(many).enumerate() {
                        // One alone is where it goes, from what there is.
                        let at = if many == 1 {
                            1.0
                        } else {
                            i as f64 / (many - 1) as f64
                        };
                        let t = self.cx.to_rust_string(v)?;
                        let pair = (dashed(&k), t);
                        match all.iter_mut().find(|r| r.offset == Some(at)) {
                            Some(r) => r.values.push(pair),
                            None => all.push(Raw {
                                offset: Some(at),
                                easing: None,
                                values: vec![pair],
                            }),
                        }
                    }
                }
            }
        }
        all.sort_by(|a, b| {
            a.offset
                .partial_cmp(&b.offset)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for (i, r) in all.iter_mut().enumerate() {
            if let Some(o) = offsets.get(i) {
                r.offset = *o;
            }
            if !easings.is_empty() {
                r.easing = easings[i % easings.len()].clone();
            }
        }
        Ok(all)
    }

    fn timing(&mut self, v: Value, old: Option<Timing>) -> JsResult<Timing> {
        let mut t = old.unwrap_or(Timing {
            delay: 0.0,
            end_delay: 0.0,
            duration: 0.0,
            iterations: 1.0,
            iteration_start: 0.0,
            direction: AnimationDirection::Normal,
            fill: AnimationFill::None,
            easing: Easing::Linear([(0.0, 0.0), (1.0, 1.0)].into()),
        });
        if let Some(n) = v.as_number() {
            t.duration = self.duration(n)?;
            return Ok(t);
        }
        let number = |c: &mut Self, name: &str| -> JsResult<Option<f64>> {
            match option(c.cx, v, name)? {
                v if v.is_undefined() => Ok(None),
                v => c.cx.to_number(v).map(Some),
            }
        };
        if let Some(n) = number(self, "delay")? {
            t.delay = (n / 1000.0) as f32;
        }
        if let Some(n) = number(self, "endDelay")? {
            t.end_delay = (n / 1000.0) as f32;
        }
        if let Some(n) = number(self, "iterationStart")? {
            t.iteration_start = n.max(0.0) as f32;
        }
        if let Some(n) = number(self, "iterations")? {
            if n.is_nan() || n < 0.0 {
                return Err(self.cx.type_error("iterations must not be negative"));
            }
            t.iterations = n as f32;
        }
        let d = option(self.cx, v, "duration")?;
        if let Some(n) = d.as_number() {
            t.duration = self.duration(n)?;
        } else if !d.is_undefined() {
            let s = self.cx.to_rust_string(d)?;
            if s != "auto" {
                return Err(self.cx.type_error("duration must be a number or 'auto'"));
            }
            t.duration = 0.0;
        }
        let e = option(self.cx, v, "easing")?;
        if let Some(e) = self.easing(e)? {
            t.easing = e;
        }
        for name in ["direction", "fill"] {
            let v = option(self.cx, v, name)?;
            if v.is_undefined() {
                continue;
            }
            let s = self.cx.to_rust_string(v)?;
            let known = match (name, s.as_str()) {
                ("direction", s) => AnimationDirection::from_keyword(s).map(|d| t.direction = d),
                (_, "auto") => {
                    t.fill = AnimationFill::None;
                    Some(())
                }
                (_, s) => AnimationFill::from_keyword(s).map(|f| t.fill = f),
            };
            if known.is_none() {
                return Err(self
                    .cx
                    .type_error(format!("'{s}' is not a valid value for {name}")));
            }
        }
        Ok(t)
    }

    fn duration(&mut self, ms: f64) -> JsResult<f32> {
        if ms.is_nan() || ms < 0.0 {
            return Err(self.cx.type_error("duration must not be negative"));
        }
        Ok((ms / 1000.0) as f32)
    }

    fn pseudo_of(&mut self, options: Value) -> JsResult<Option<Pseudo>> {
        let v = option(self.cx, options, "pseudoElement")?;
        if v.is_nullish() {
            return Ok(None);
        }
        let t = self.cx.to_rust_string(v)?;
        match t.trim_start_matches(':') {
            "before" => Ok(Some(Pseudo::Before)),
            "after" => Ok(Some(Pseudo::After)),
            _ => self.fail("SyntaxError", "This pseudo-element cannot be animated"),
        }
    }

    fn effect_from(
        &mut self,
        target: Option<NodeId>,
        frames: Value,
        options: Value,
    ) -> JsResult<Rc<RefCell<Effect>>> {
        let (frames, names) = self.frames(frames)?;
        let timing = self.timing(options, None)?;
        let pseudo = self.pseudo_of(options)?;
        Ok(Rc::new(RefCell::new(Effect {
            target,
            pseudo,
            frames,
            names,
            timing,
        })))
    }

    fn effect(&mut self) -> JsResult<Rc<RefCell<Effect>>> {
        let found = match &self.obj()?.data {
            Data::Effect(e) => Some(e.clone()),
            Data::Animation(a) => Some(a.effect.clone()),
            _ => None,
        };
        found.ok_or_else(|| self.cx.type_error("Illegal invocation"))
    }

    fn animation(&mut self) -> JsResult<Scripted> {
        let found = match &self.obj()?.data {
            Data::Animation(a) => Some(a.clone()),
            _ => None,
        };
        found.ok_or_else(|| self.cx.type_error("Illegal invocation"))
    }

    fn motion_now(&self) -> f64 {
        self.s().motion_clock(Instant::now())
    }

    /// Something of its clock has changed: it is seen at once, and it has to be told later.
    fn moved(&mut self, a: &Scripted) -> JsResult<()> {
        let me = self.me;
        let from_sheet = self.field("from")?.is_undefined();
        let (idle, end) = (
            a.clock.borrow().idle,
            f64::from(a.effect.borrow().timing.end()),
        );
        a.clock.borrow_mut().end = end;
        {
            let mut s = self.s();
            let there = |x: &Scripted| Rc::ptr_eq(&x.clock, &a.clock);
            if from_sheet && !idle && !s.motions.scripted.iter().any(there) {
                if s.motions.scripted.len() >= MOST {
                    return Ok(());
                }
                s.motions.scripted.push(a.clone());
            }
            s.restyle();
            s.move_to(Instant::now());
            // To tell it, although nothing else moves.
            s.motions.next = Some(Instant::now());
        }
        give(self.cx, &self.w.clone(), me, a);
        Ok(())
    }

    /// A promise that is made the first time somebody asks for it.
    fn promise(&mut self, name: &'static str, ready: bool) -> JsResult {
        let old = self.field(name)?;
        if !old.is_undefined() {
            return Ok(old);
        }
        let p = self.cx.new_promise();
        if ready {
            let me = self.me;
            self.cx.resolve_promise(p, me.into());
        } else {
            // It is not a mistake that nobody waits for it.
            self.cx
                .promise_then(p.into(), |_, _| Ok(Value::UNDEFINED))?;
        }
        self.set_field(name, p)?;
        Ok(p.into())
    }

    fn timing_object(&mut self, computed: bool) -> JsResult<Object> {
        let e = self.effect()?;
        let t = e.borrow().timing.clone();
        let o = self.cx.new_object();
        let ms = |v: f32| Value::number((f64::from(v) * 1e6).round() / 1e3);
        let fill = if computed || t.fill != AnimationFill::None {
            t.fill.keyword()
        } else {
            "auto"
        };
        let (fill, direction, easing) = (
            self.cx.string(fill),
            self.cx.string(t.direction.keyword()),
            self.cx.string(&t.easing.text()),
        );
        let mut all: Vec<(&str, Value)> = vec![
            ("delay", ms(t.delay)),
            ("endDelay", ms(t.end_delay)),
            ("fill", fill.into()),
            (
                "iterationStart",
                Value::number(f64::from(t.iteration_start)),
            ),
            ("iterations", Value::number(f64::from(t.iterations))),
            ("duration", ms(t.duration)),
            ("direction", direction.into()),
            ("easing", easing.into()),
        ];
        if computed {
            let now = self.motion_now();
            let clock = {
                let s = self.s();
                (s.motions.scripted.iter())
                    .find(|x| Rc::ptr_eq(&x.effect, &e))
                    .map(|x| x.clock.clone())
            };
            let time = clock.map(|c| c.borrow().time(now) as f32);
            let part = time.and_then(|x| Some((t.phase(x).progress()?, t.turn(x).0)));
            all.extend([
                ("activeDuration", ms(t.active())),
                ("endTime", ms(t.end())),
                ("localTime", time.map_or(Value::NULL, ms)),
                (
                    "progress",
                    part.map_or(Value::NULL, |p| Value::number(f64::from(t.easing.at(p.0)))),
                ),
                (
                    "currentIteration",
                    part.map_or(Value::NULL, |p| Value::number(f64::from(p.1))),
                ),
            ]);
        }
        for (k, v) in all {
            self.cx.set_str(o, k, v)?;
        }
        Ok(o)
    }
}

/// Whoever has it will be told.
fn give(cx: &mut Cx, w: &Rc<World>, me: Object, a: &Scripted) {
    let mut all = w.web.animations.borrow_mut();
    match all
        .iter_mut()
        .find(|g| Rc::ptr_eq(&g.which.clock, &a.clock))
    {
        Some(g) => g.told = false,
        None => all.push(Given {
            object: cx.global_handle(me),
            which: a.clone(),
            told: false,
        }),
    }
}

/// `element.animate()`.
pub fn animate(c: &mut Call) -> JsResult<Object> {
    let n = c.node()?;
    let (frames, options) = (c.arg(0), c.arg(1));
    let effect = c.effect_from(Some(n), frames, options)?;
    let now = c.motion_now();
    let a = Scripted {
        clock: Rc::new(RefCell::new(Clock::new(now))),
        effect,
    };
    let o = c.make("Animation", Data::Animation(a.clone()))?;
    let id = c.option(1, "id")?;
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields.push(("id", id));
    }
    let me = std::mem::replace(&mut c.me, o);
    c.moved(&a)?;
    c.me = me;
    Ok(o)
}

/// Those of an element, or of all that hang from it.
pub fn all_of(c: &mut Call, top: Option<NodeId>, deep: bool) -> JsResult<Vec<Object>> {
    c.s().restyle();
    let wanted = |s: &crate::state::State, n: NodeId| match top {
        None => true,
        Some(t) => n == t || deep && s.doc.ancestors(n).any(|a| a == t),
    };
    let (styled, scripted) = {
        let s = c.s();
        let all: Vec<Scripted> = (s.motions.scripted.iter())
            .filter(|a| a.effect.borrow().target.is_some_and(|n| wanted(&s, n)))
            .cloned()
            .collect();
        let mut styled = s.styled_motions(|n| wanted(&s, n));
        if !deep && top.is_some() {
            styled.retain(|x| x.pseudo.is_none());
        }
        (styled, all)
    };
    let known = |c: &Call, clock: &crate::motion::Shared| {
        let all = c.w.web.animations.borrow();
        let g = all.iter().find(|g| Rc::ptr_eq(&g.which.clock, clock))?;
        g.object.get().as_object()
    };
    let mut out = vec![];
    for x in styled {
        match known(c, &x.clock) {
            Some(o) => out.push(o),
            None => out.push(from_sheet(c, x)?),
        }
    }
    for a in scripted {
        out.push(match known(c, &a.clock) {
            Some(o) => o,
            None => {
                let o = c.make("Animation", Data::Animation(a.clone()))?;
                let w = c.w.clone();
                give(c.cx, &w, o, &a);
                o
            }
        });
    }
    Ok(out)
}

fn from_sheet(c: &mut Call, x: Styled) -> JsResult<Object> {
    let (class, field) = if x.is_transition {
        ("CSSTransition", "transitionProperty")
    } else {
        ("CSSAnimation", "animationName")
    };
    let frames = {
        let s = c.s();
        (s.engine.keyframes_of(&x.name))
            .filter(|_| !x.is_transition)
            .cloned()
    };
    let a = Scripted {
        clock: x.clock,
        effect: Rc::new(RefCell::new(Effect {
            target: Some(x.node),
            pseudo: x.pseudo,
            frames: frames.unwrap_or(Keyframes {
                name: "".into(),
                frames: vec![],
            }),
            names: if x.is_transition {
                vec![x.name.clone()]
            } else {
                vec![]
            },
            timing: x.timing,
        })),
    };
    let o = c.make(class, Data::Animation(a.clone()))?;
    let name: Value = c.cx.string(&x.name).into();
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields = vec![(field, name), ("from", Value::TRUE)];
    }
    let w = c.w.clone();
    give(c.cx, &w, o, &a);
    Ok(o)
}

impl Run<'_> {
    /// Tells those that have finished or have been cancelled.
    pub fn tell_animations(&mut self) {
        if self.w.web.animations.borrow().is_empty() {
            return;
        }
        let Some(cx) = &mut self.cx else { return };
        let mut news = vec![];
        self.w.web.animations.borrow_mut().retain_mut(|g| {
            let c = g.which.clock.borrow();
            if (c.done || c.idle) && !g.told {
                g.told = true;
                news.push((g.object.get(), c.done));
            }
            // While it stays in sight, it is the same one for whoever asks.
            !g.told
                || c.done
                    && g.which
                        .effect
                        .borrow()
                        .timing
                        .phase(c.end as f32)
                        .progress()
                        .is_some()
        });
        let now = self.w.state.borrow().motion_clock(Instant::now()) * 1000.0;
        for (o, done) in news {
            let Some(o) = o.as_object() else { continue };
            let promise = cx.host::<Obj>(o).and_then(|d| d.field("finished"));
            if let Some(p) = promise.and_then(|p| p.as_object()) {
                if done {
                    cx.resolve_promise(p, o.into());
                } else {
                    let e = dom_error(cx, &self.w, "AbortError", "The animation was cancelled");
                    if let lb_js::Error::Throw(e) = e {
                        cx.reject_promise(p, e);
                    }
                    if let Some(d) = cx.host_mut::<Obj>(o) {
                        d.set_field("finished", Value::UNDEFINED);
                    }
                }
            }
            let at = match cx.host::<Obj>(o).map(|d| &d.data) {
                Some(Data::Animation(a)) if done => a.clock.borrow().time(now / 1000.0) * 1000.0,
                _ => 0.0,
            };
            let at = if done { Value::number(at) } else { Value::NULL };
            let name = if done { "finish" } else { "cancel" };
            event::tell(
                cx,
                &self.w,
                o,
                "AnimationPlaybackEvent",
                name,
                vec![("currentTime", at), ("timelineTime", Value::number(now))],
            );
        }
    }
}

pub fn classes(t: &mut Table) {
    class!(t, "AnimationEffect", "", |c| {
        fun "getTiming" 0 { c.timing_object(false)? }
        fun "getComputedTiming" 0 { c.timing_object(true)? }
        fun "updateTiming" 0 {
            let e = c.effect()?;
            let old = e.borrow().timing.clone();
            let v = c.arg(0);
            let t = c.timing(v, Some(old))?;
            e.borrow_mut().timing = t;
            let mut s = c.s();
            s.move_to(Instant::now());
        }
    });
    class!(t, "KeyframeEffect", "AnimationEffect", |c| {
        new 1 {
            let old = match c.arg(0).as_object().and_then(|o| c.cx.host::<Obj>(o)).map(|o| &o.data) {
                Some(Data::Effect(e)) => {
                    let e = e.borrow();
                    Some(Effect { target: e.target, pseudo: e.pseudo, frames: e.frames.clone(), names: e.names.clone(), timing: e.timing.clone() })
                }
                _ => None,
            };
            let e = match old {
                Some(e) => Rc::new(RefCell::new(e)),
                None => {
                    let n = c.opt_node_arg(0)?;
                    let (f, o) = (c.arg(1), c.arg(2));
                    c.effect_from(n, f, o)?
                }
            };
            c.build("KeyframeEffect", Data::Effect(e))?
        }
        rw "target" { c.effect()?.borrow().target } { let n = c.opt_node_arg(0)?; c.effect()?.borrow_mut().target = n; }
        get "pseudoElement" {
            c.effect()?.borrow().pseudo.map(|p| if p == Pseudo::Before { "::before" } else { "::after" })
        }
        get "composite" { "replace" }
        fun "setKeyframes" 1 {
            let v = c.arg(0);
            let (frames, names) = c.frames(v)?;
            let e = c.effect()?;
            let mut e = e.borrow_mut();
            (e.frames, e.names) = (frames, names);
        }
        fun "getKeyframes" 0 {
            let e = c.effect()?;
            let all: Vec<_> = e.borrow().frames.frames.iter().map(|f| {
                let easing = f.easing.as_ref().map_or("linear".into(), Easing::text);
                (f.at, easing, f.declarations.names().map(|n| (n.to_string(), f.declarations.get(n))).collect::<Vec<_>>())
            }).collect();
            let mut out: Vec<Value> = vec![];
            for (at, easing, values) in all {
                let o = c.cx.new_object();
                let at = Value::number((f64::from(at) * 1e6).round() / 1e6);
                let (easing, how) = (c.cx.string(&easing), c.cx.string("auto"));
                for (k, v) in [("offset", at), ("computedOffset", at), ("easing", easing.into()), ("composite", how.into())] {
                    c.cx.set_str(o, k, v)?;
                }
                for (k, v) in values {
                    let v = c.cx.string(&v);
                    c.cx.set_str(o, &camel(&k), v)?;
                }
                out.push(o.into());
            }
            c.cx.new_array(out)
        }
    });
    class!(t, "AnimationTimeline", "", |c| {
        get "currentTime" { let n = c.motion_now(); (n * 1e4).round() / 10.0 }
    });
    class!(t, "DocumentTimeline", "AnimationTimeline", |c| { new 0 { c.build("DocumentTimeline", Data::Plain)? } });
    class!(t, "Animation", "EventTarget", |c| {
        new 0 {
            let e = match c.arg(0).as_object().and_then(|o| c.cx.host::<Obj>(o)).map(|o| &o.data) {
                Some(Data::Effect(e)) => e.clone(),
                _ => {
                    let nothing = Value::NULL;
                    c.effect_from(None, nothing, nothing)?
                }
            };
            let a = Scripted { clock: Rc::new(RefCell::new(Clock::stopped())), effect: e };
            let o = c.build("Animation", Data::Animation(a))?;
            let given = c.arg(0);
            if let Some(d) = c.cx.host_mut::<Obj>(o) && !given.is_nullish() { d.fields.push(("effect", given)); }
            o
        }
        rw "id" { let v = c.field("id")?; if v.is_undefined() { c.cx.string("").into() } else { v } } {
            let t = c.str(0)?;
            let v = c.cx.string(&t);
            c.set_field("id", v)?;
        }
        rw "effect" {
            let old = c.field("effect")?;
            if old.is_undefined() {
                let e = c.effect()?;
                let o = c.make("KeyframeEffect", Data::Effect(e))?;
                c.set_field("effect", o)?;
                o.into()
            } else { old }
        } {
            let v = c.arg(0);
            let e = match v.as_object().and_then(|o| c.cx.host::<Obj>(o)).map(|o| &o.data) {
                Some(Data::Effect(e)) => Some(e.clone()),
                _ => None,
            };
            if let Some(e) = e {
                let a = c.animation()?;
                c.s().motions.scripted.retain(|x| !Rc::ptr_eq(&x.clock, &a.clock));
                let a = Scripted { clock: a.clock, effect: e };
                c.obj()?.data = Data::Animation(a.clone());
                if !a.clock.borrow().idle { c.moved(&a)?; }
            }
            c.set_field("effect", v)?;
        }
        get "timeline" { let n = c.s().doc.root(); let w = c.w.clone(); let d = wrap(c.cx, &w, n)?; c.cx.get_str(d, "timeline")? }
        rw "startTime" { c.animation()?.clock.borrow().start().map(|t| t * 1000.0) } {
            let v = c.arg(0);
            if !v.is_nullish() {
                let t = c.cx.to_number(v)?;
                let a = c.animation()?;
                a.clock.borrow_mut().set_start(t / 1000.0);
                c.moved(&a)?;
            }
        }
        rw "currentTime" {
            let now = c.motion_now();
            let a = c.animation()?;
            let k = a.clock.borrow();
            (!k.idle).then(|| (k.time(now) * 1e6).round() / 1e3)
        } {
            let v = c.arg(0);
            if !v.is_nullish() {
                let t = c.cx.to_number(v)?;
                let (now, a) = (c.motion_now(), c.animation()?);
                {
                    let mut k = a.clock.borrow_mut();
                    let idle = k.idle;
                    k.set(t / 1000.0, now);
                    if idle { k.pause(now); }
                }
                c.moved(&a)?;
            }
        }
        rw "playbackRate" { c.animation()?.clock.borrow().rate } {
            let (r, now, a) = (c.real(0)?, c.motion_now(), c.animation()?);
            a.clock.borrow_mut().set_rate(r, now);
            c.moved(&a)?;
        }
        get "playState" {
            let a = c.animation()?;
            let k = a.clock.borrow();
            let t = k.time(c.motion_now());
            if k.idle { "idle" } else if k.is_paused() { "paused" }
            else if k.done || k.rate > 0.0 && t >= k.end || k.rate < 0.0 && t <= 0.0 { "finished" } else { "running" }
        }
        get "replaceState" { "active" }
        get "pending" { false }
        get "ready" { c.promise("ready", true)? }
        get "finished" { let done = c.animation()?.clock.borrow().done; c.promise("finished", done)? }
        fun "play" 0 {
            let (now, a) = (c.motion_now(), c.animation()?);
            if a.clock.borrow().done { c.set_field("finished", Value::UNDEFINED)?; }
            a.clock.borrow_mut().play(now);
            c.moved(&a)?;
        }
        fun "pause" 0 { let (now, a) = (c.motion_now(), c.animation()?); a.clock.borrow_mut().pause(now); c.moved(&a)?; }
        fun "finish" 0 {
            let (now, a) = (c.motion_now(), c.animation()?);
            let k = a.clock.borrow();
            let never = k.rate == 0.0 || k.rate > 0.0 && k.end.is_infinite() && a.effect.borrow().timing.end().is_infinite();
            drop(k);
            if never { return c.fail("InvalidStateError", "An animation that never ends cannot be finished"); }
            let end = f64::from(a.effect.borrow().timing.end());
            a.clock.borrow_mut().end = end;
            a.clock.borrow_mut().finish(now);
            c.moved(&a)?;
        }
        fun "cancel" 0 {
            let a = c.animation()?;
            if !a.clock.borrow().idle {
                a.clock.borrow_mut().cancel();
                c.moved(&a)?;
            }
        }
        fun "reverse" 0 {
            let (now, a) = (c.motion_now(), c.animation()?);
            {
                let mut k = a.clock.borrow_mut();
                let r = -k.rate;
                k.set_rate(r, now);
                k.play(now);
            }
            c.moved(&a)?;
        }
        fun "updatePlaybackRate" 1 {
            let (r, now, a) = (c.real(0)?, c.motion_now(), c.animation()?);
            a.clock.borrow_mut().set_rate(r, now);
            c.moved(&a)?;
        }
        fun "persist" 0 { }
        fun "commitStyles" 0 {
            let e = c.effect()?;
            let (n, names) = { let e = e.borrow(); (e.target, e.names.clone()) };
            let Some(n) = n else { return Ok(Value::UNDEFINED) };
            let w = c.w.clone();
            for name in names {
                let v = style::computed(&mut c.s(), n, None, &name);
                let old = { let s = c.s(); crate::state::attribute(&s.doc, n, "style").unwrap_or_default().to_string() };
                let mut d = lb_css::Declarations::parse(&old);
                d.set(&name, &v, false);
                change::set_attribute(c.cx, &w, n, "style", Some(&d.text()))?;
            }
            Value::UNDEFINED
        }
        on "finish", "cancel", "remove";
    });
    class!(t, "CSSAnimation", "Animation", |c| { field "animationName"; });
    class!(t, "CSSTransition", "Animation", |c| { field "transitionProperty"; });
}
