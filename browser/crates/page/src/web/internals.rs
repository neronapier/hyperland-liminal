//! What a custom element has of a control: `ElementInternals`, `ValidityState` and `CustomStateSet`.
use super::{
    change,
    core::{Call, Data, Js, Table, class, members, node_of, option},
    lists::Kind,
    net::Entry,
};
use crate::{
    protocol::PickedFile,
    state::{attribute, tag},
};
use lb_dom::NodeId;
use lb_js::{JsResult, Object, Value};

pub const FLAGS: [&str; 10] = [
    "valueMissing",
    "typeMismatch",
    "patternMismatch",
    "tooLong",
    "tooShort",
    "rangeUnderflow",
    "rangeOverflow",
    "stepMismatch",
    "badInput",
    "customError",
];

impl Call<'_> {
    /// The element that an object like these is of.
    fn owner(&mut self) -> JsResult<NodeId> {
        let v = self.field("of")?;
        node_of(self.cx, v).ok_or_else(|| self.cx.type_error("Illegal invocation"))
    }

    /// The same, if it takes part in forms.
    fn control(&mut self) -> JsResult<NodeId> {
        let n = self.owner()?;
        let own = self.s().style_state.associated.contains(&n);
        if own {
            return Ok(n);
        }
        self.fail(
            "NotSupportedError",
            "The target element is not a form-associated custom element.",
        )
    }

    /// An object that is of an element, always the same one.
    pub fn of_element(
        &mut self,
        name: &'static str,
        class: &str,
        of: impl Into<Value>,
    ) -> JsResult<Object> {
        if let Some(o) = self.field(name)?.as_object() {
            return Ok(o);
        }
        let o = self.make(class, Data::Plain)?;
        if let Some(d) = self.cx.host_mut::<super::core::Obj>(o) {
            d.set_field("of", of.into());
        }
        self.set_field(name, o)?;
        Ok(o)
    }

    pub fn labels(&mut self, n: NodeId) -> JsResult<Object> {
        let all: Vec<NodeId> = {
            let s = self.s();
            let top = s.doc.tree_root(n);
            s.doc
                .subtree(top)
                .filter(|l| tag(&s.doc, *l) == "label" && s.labelled(*l) == Some(n))
                .collect()
        };
        self.list("NodeList", Kind::Fixed(all.into()))
    }

    /// What `setFormValue` or `FormData.append` is given.
    fn set_form_value(&mut self) -> JsResult<()> {
        let n = self.control()?;
        let v = self.arg(0);
        let value = if v.is_nullish() {
            vec![]
        } else if let Some(super::net::Net::Form(f)) = super::net::net(self.cx, v) {
            f.iter()
                .map(|(k, e)| (Some(k.clone()), e.clone()))
                .collect()
        } else {
            // The second argument is the state, not a name.
            let own = self.form_entry(0);
            let e = match own? {
                Entry::File(f) if f.name.is_empty() => Entry::File(PickedFile {
                    name: "blob".into(),
                    ..f
                }),
                e => e,
            };
            vec![(None, e)]
        };
        self.s().said.entry(n).or_default().value = value;
        Ok(())
    }

    fn set_validity(&mut self) -> JsResult<()> {
        let n = self.control()?;
        let mut flags = vec![];
        for f in FLAGS {
            let v = option(self.cx, self.arg(0), f)?;
            if self.cx.truthy(v) {
                flags.push(f);
            }
        }
        let message = self.opt_str(1)?.unwrap_or_default();
        if !flags.is_empty() && message.is_empty() {
            return Err(self.cx.type_error(
                "The second argument should not be empty if one or more flags are true.",
            ));
        }
        let mut s = self.s();
        let said = s.said.entry(n).or_default();
        said.message = if flags.is_empty() {
            String::new()
        } else {
            message
        };
        said.flags = flags;
        s.stale_style = true;
        Ok(())
    }

    /// `attachInternals()`.
    pub fn attach_internals(&mut self) -> JsResult<Object> {
        let n = self.node()?;
        let allowed = {
            let s = self.s();
            let name = tag(&s.doc, n).to_string();
            let defined = self
                .w
                .web
                .custom
                .borrow()
                .get(&name)
                .is_some_and(|d| d.extends.is_none() && d.internals);
            defined
                && self.w.web.upgraded.borrow().contains(&n)
                && !s.said.get(&n).is_some_and(|s| s.attached)
        };
        if !allowed {
            return self.fail(
                "NotSupportedError",
                "Unable to attach ElementInternals to this element.",
            );
        }
        self.s().said.entry(n).or_default().attached = true;
        let o = self.make("ElementInternals", Data::Plain)?;
        let me = self.me;
        if let Some(d) = self.cx.host_mut::<super::core::Obj>(o) {
            d.set_field("of", me.into());
        }
        Ok(o)
    }

    fn states(&mut self) -> JsResult<Vec<Value>> {
        let n = self.owner()?;
        let all = self.s().style_state.custom.get(&n).cloned();
        let w = self.w.clone();
        all.unwrap_or_default()
            .iter()
            .map(|t| t.js(self.cx, &w))
            .collect()
    }

    fn walk_states(&mut self, how: &str) -> JsResult {
        let mut all = self.states()?;
        if how == "entries" {
            all = all
                .into_iter()
                .map(|v| self.cx.new_array(vec![v, v]).into())
                .collect();
        }
        let a = self.cx.new_array(all);
        let f = self.cx.get_str(a, "values")?;
        self.cx.call(f, a.into(), &[])
    }

    /// `null` for a script is that it is not there.
    fn aria(&mut self, name: &str) -> JsResult {
        let v = self.field(name)?;
        Ok(if v.is_undefined() { Value::NULL } else { v })
    }

    fn set_aria(&mut self, name: &'static str) -> JsResult<()> {
        let v = match self.arg(0) {
            v if v.is_nullish() => Value::NULL,
            _ => self.str(0)?.js(self.cx, &self.w)?,
        };
        self.set_field(name, v)
    }
}

/// Roles and the like that an element has without saying it with attributes.
macro_rules! aria {
    ($s:ident $c:ident) => {
        aria!($s "role", "ariaActiveDescendant", "ariaAtomic", "ariaAutoComplete", "ariaBrailleLabel",
            "ariaBrailleRoleDescription", "ariaBusy", "ariaChecked", "ariaColCount", "ariaColIndex",
            "ariaColIndexText", "ariaColSpan", "ariaCurrent", "ariaDescription", "ariaDisabled", "ariaExpanded",
            "ariaHasPopup", "ariaHidden", "ariaInvalid", "ariaKeyShortcuts", "ariaLabel", "ariaLevel", "ariaLive",
            "ariaModal", "ariaMultiLine", "ariaMultiSelectable", "ariaOrientation", "ariaPlaceholder",
            "ariaPosInSet", "ariaPressed", "ariaReadOnly", "ariaRelevant", "ariaRequired", "ariaRoleDescription",
            "ariaRowCount", "ariaRowIndex", "ariaRowIndexText", "ariaRowSpan", "ariaSelected", "ariaSetSize",
            "ariaSort", "ariaValueMax", "ariaValueMin", "ariaValueNow", "ariaValueText");
    };
    ($s:ident $($n:literal),*) => {
        $( $s = $s.accessor($n,
            |cx, a| super::core::run(cx, a, |c| c.aria($n)),
            |cx, a| super::core::run(cx, a, |c| c.set_aria($n))); )*
    };
}

macro_rules! validity {
    ($s:ident $c:ident) => {
        validity!($s "valueMissing", "typeMismatch", "patternMismatch", "tooLong", "tooShort", "rangeUnderflow",
            "rangeOverflow", "stepMismatch", "badInput", "customError");
    };
    ($s:ident $($n:literal),*) => {
        $( $s = $s.getter($n, |cx, a| super::core::run(cx, a, |c| {
            let n = c.owner()?;
            Ok(c.s().problems(n).contains(&$n))
        })); )*
    };
}

pub fn classes(t: &mut Table) {
    class!(t, "ValidityState", "", |c| {
        get "valid" { let n = c.owner()?; c.s().problems(n).is_empty() }
    } + validity);
    class!(t, "ElementInternals", "", |c| {
        get "shadowRoot" { let n = c.owner()?; c.s().doc.shadow(n).map(|x| x.root) }
        get "form" { let n = c.control()?; c.s().doc.form_owner(n) }
        get "labels" { let n = c.control()?; c.labels(n)? }
        get "willValidate" { let n = c.control()?; c.s().is_validated(n) }
        get "validity" { c.control()?; let of = c.field("of")?; c.of_element("validity", "ValidityState", of)? }
        get "validationMessage" { let n = c.control()?; c.s().complaint(n) }
        get "states" { let of = c.field("of")?; c.of_element("states", "CustomStateSet", of)? }
        fun "setFormValue" 1 { c.set_form_value()?; }
        fun "setValidity" 0 { c.set_validity()?; }
        fun "checkValidity" 0 { let n = c.control()?; c.page().check(n, false) }
        fun "reportValidity" 0 { let n = c.control()?; c.page().check(n, true) }
    } + aria);
    class!(t, "CustomStateSet", "", |c| {
        get "size" { c.states()?.len() }
        iter { c.walk_states("values")? }
        fun "values" 0 { c.walk_states("values")? }
        fun "keys" 0 { c.walk_states("values")? }
        fun "entries" 0 { c.walk_states("entries")? }
        fun "forEach" 1 {
            let (f, me) = (c.arg(0), c.me);
            for v in c.states()? { let to = c.arg(1); c.cx.call(f, to, &[v, v, me.into()])?; }
        }
        fun "has" 1 {
            let (n, k) = (c.owner()?, c.str(0)?);
            c.s().style_state.custom.get(&n).is_some_and(|l| l.iter().any(|x| **x == *k))
        }
        fun "add" 1 {
            let (n, k) = (c.owner()?, c.str(0)?);
            let mut s = c.s();
            let l = s.style_state.custom.entry(n).or_default();
            if !l.iter().any(|x| **x == *k) { l.push(k.into()); }
            s.stale_style = true;
            drop(s);
            c.me
        }
        fun "delete" 1 {
            let (n, k) = (c.owner()?, c.str(0)?);
            let mut s = c.s();
            let l = s.style_state.custom.entry(n).or_default();
            let old = l.len();
            l.retain(|x| **x != *k);
            let gone = l.len() < old;
            s.stale_style |= gone;
            gone
        }
        fun "clear" 0 { let n = c.owner()?; let mut s = c.s(); s.style_state.custom.remove(&n); s.stale_style = true; }
    });
}

/// Tells the class of a control what has changed around it: its form, and whether it is disabled.
pub fn look_around(cx: &mut lb_js::Cx, w: &std::rc::Rc<crate::world::World>, n: NodeId) {
    let (form, off) = {
        let mut s = w.state.borrow_mut();
        if !s.style_state.associated.contains(&n) {
            return;
        }
        let (form, off) = (s.doc.form_owner(n), s.is_off(n));
        let said = s.said.entry(n).or_default();
        let old = (
            std::mem::replace(&mut said.form, form),
            std::mem::replace(&mut said.off, off),
        );
        (
            (old.0 != form).then_some(form),
            (old.1 != off).then_some(off),
        )
    };
    if let Some(f) = form
        && let Ok(v) = f.js(cx, w)
    {
        change::react(cx, w, n, change::FORM, &[v]);
    }
    if let Some(off) = off {
        change::react(cx, w, n, change::DISABLED, &[Value::bool(off)]);
    }
}

/// After an attribute that can matter to controls.
pub fn attribute_set(
    cx: &mut lb_js::Cx,
    w: &std::rc::Rc<crate::world::World>,
    n: NodeId,
    name: &str,
) {
    if !matches!(name, "disabled" | "form") {
        return;
    }
    let below: Vec<NodeId> = {
        let s = w.state.borrow();
        if s.style_state.associated.is_empty() {
            return;
        }
        s.doc
            .subtree(n)
            .filter(|x| s.style_state.associated.contains(x))
            .collect()
    };
    below.into_iter().for_each(|x| look_around(cx, w, x));
}

/// How a person who does not see it is told what a control is for.
pub fn name_of(s: &crate::state::State, n: NodeId) -> String {
    let own = |n: NodeId, a: &str| {
        attribute(&s.doc, n, a)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    let words = |n: NodeId| {
        let t = s.doc.text(n);
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    if let Some(ids) = own(n, "aria-labelledby") {
        let all: Vec<String> = ids
            .split_whitespace()
            .filter_map(|i| s.doc.by_id(i))
            .map(|l| own(l, "aria-label").unwrap_or_else(|| words(l)))
            .filter(|t| !t.is_empty())
            .collect();
        if !all.is_empty() {
            return all.join(" ");
        }
    }
    if let Some(t) = own(n, "aria-label") {
        return t;
    }
    let top = s.doc.tree_root(n);
    let labels: Vec<String> = s
        .doc
        .subtree(top)
        .filter(|l| tag(&s.doc, *l) == "label" && s.labelled(*l) == Some(n))
        .map(words)
        .filter(|t| !t.is_empty())
        .collect();
    if !labels.is_empty() {
        return labels.join(" ");
    }
    own(n, "title")
        .or_else(|| own(n, "placeholder"))
        .unwrap_or_default()
}
