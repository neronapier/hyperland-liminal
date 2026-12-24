//! Fields and forms: what is in them, writing, marking and sending.
use crate::{
    events::{Detail, Event, Target},
    protocol::{Edit, PickedFile, ToShell},
    state::{Field, State, attribute, has_attribute, tag},
    web::{
        change,
        event::Copied,
        net::{Entry, lines, multipart},
    },
    wire::Blob,
    world::Run,
};
use lb_dom::{Document, NodeId};
use lb_layout::{TextPosition, dates};
use lb_net::url::form_serialize;
use lb_text::unicode_segmentation::UnicodeSegmentation;

const MAX_UNDO: usize = 200;

/// `type` of an `<input>` or `<button>`, in lower case and with its default value.
pub fn input_type(doc: &Document, n: NodeId) -> String {
    let t = attribute(doc, n, "type")
        .unwrap_or_default()
        .to_ascii_lowercase();
    match tag(doc, n) {
        "button" if !matches!(t.as_str(), "reset" | "button") => "submit".into(),
        "input" if t.is_empty() => "text".into(),
        _ => t,
    }
}

/// Where text can be written.
pub fn is_text_field(doc: &Document, n: NodeId) -> bool {
    match tag(doc, n) {
        "textarea" => true,
        "input" => !matches!(
            input_type(doc, n).as_str(),
            "checkbox"
                | "radio"
                | "button"
                | "submit"
                | "reset"
                | "image"
                | "hidden"
                | "file"
                | "color"
                | "range"
                | "date"
                | "month"
                | "week"
                | "time"
                | "datetime-local"
        ),
        _ => false,
    }
}

pub fn is_disabled(doc: &Document, n: NodeId) -> bool {
    match tag(doc, n) {
        "option" => {
            let group = doc.parent(n).filter(|p| tag(doc, *p) == "optgroup");
            has_attribute(doc, n, "disabled")
                || group.is_some_and(|g| has_attribute(doc, g, "disabled"))
        }
        "optgroup" => has_attribute(doc, n, "disabled"),
        "input" | "button" | "select" | "textarea" | "fieldset" => is_off(doc, n),
        _ => false,
    }
}

/// By its own attribute, or by a group around it, unless it is in the first legend of the group.
fn is_off(doc: &Document, n: NodeId) -> bool {
    if has_attribute(doc, n, "disabled") {
        return true;
    }
    let mut below = n;
    for a in doc.ancestors(n) {
        if tag(doc, a) == "fieldset"
            && has_attribute(doc, a, "disabled")
            && doc.children(a).find(|c| tag(doc, *c) == "legend") != Some(below)
        {
            return true;
        }
        below = a;
    }
    false
}

pub fn is_editable(doc: &Document, n: NodeId) -> bool {
    is_text_field(doc, n) && !is_disabled(doc, n) && !has_attribute(doc, n, "readonly")
}

pub fn options(doc: &Document, select: NodeId) -> Vec<NodeId> {
    doc.subtree(select)
        .filter(|n| tag(doc, *n) == "option")
        .collect()
}

/// As the standard asks, by the kind of field: without line breaks, and with the right format.
fn clean(kind: &str, text: &str) -> String {
    match kind {
        "textarea" => text.replace("\r\n", "\n").replace('\r', "\n"),
        "email" | "url" => text.replace(['\r', '\n'], "").trim().into(),
        "number" => {
            let t = text.trim();
            if dates::read_number(t).is_some() {
                t.into()
            } else {
                String::new()
            }
        }
        "color" => {
            let t = text.trim();
            let good =
                t.len() == 7 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_hexdigit());
            if good {
                t.to_ascii_lowercase()
            } else {
                "#000000".into()
            }
        }
        "datetime-local" => dates::number(kind, text)
            .map(|n| dates::text(kind, n))
            .unwrap_or_default(),
        k if dates::is_date(k) => {
            if dates::number(k, text).is_some() {
                text.into()
            } else {
                String::new()
            }
        }
        _ => text.replace(['\r', '\n'], ""),
    }
}

/// What a script has said of a control: with `setCustomValidity`, or all of it if it is an element of its own.
#[derive(Default)]
pub struct Said {
    /// Its `ElementInternals` has already been given.
    pub attached: bool,
    pub message: String,
    pub flags: Vec<&'static str>,
    /// What it sends. Without a name, that of the element.
    pub value: Vec<(Option<String>, Entry)>,
    /// What its class was told the last time.
    pub form: Option<NodeId>,
    pub off: bool,
}

/// Limits of a field that counts: from, to, each how much and from where. `None`: any amount.
pub struct Limits {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    pub base: f64,
}

impl Limits {
    pub fn allows(&self, v: f64) -> bool {
        self.min.is_none_or(|m| v >= m) && self.max.is_none_or(|m| v <= m) && self.is_step(v)
    }

    pub fn is_step(&self, v: f64) -> bool {
        self.step.is_none_or(|s| {
            let k = (v - self.base) / s;
            (k - k.round()).abs() <= 1e-7 * k.abs().max(1.0)
        })
    }

    /// `n` steps from a value: first to the closest one that is good, on that side.
    pub fn stepped(&self, v: Option<f64>, n: f64) -> Option<f64> {
        let step = self.step.unwrap_or(1.0);
        let from = v.unwrap_or(0.0);
        let k = (from - self.base) / step;
        let to = if self.is_step(from) {
            from + n * step
        } else {
            let near = if n > 0.0 { k.ceil() } else { k.floor() };
            self.base + (near + n - n.signum()) * step
        };
        if let (Some(a), Some(b)) = (self.min, self.max)
            && a > b
        {
            return None;
        }
        let mut to = to;
        if let Some(m) = self.min.filter(|m| to < *m) {
            to = self.base + ((m - self.base) / step - 1e-7).ceil() * step;
        }
        if let Some(m) = self.max.filter(|m| to > *m) {
            to = self.base + ((m - self.base) / step + 1e-7).floor() * step;
        }
        // It never goes to the other side.
        (n * (to - from) >= 0.0 || v.is_none()).then_some(to)
    }

    /// The closest value that it can have.
    pub fn fit(&self, v: f64) -> f64 {
        let v = v.min(self.max.unwrap_or(f64::MAX));
        let v = v.max(self.min.unwrap_or(f64::MIN));
        let Some(step) = self.step else { return v };
        let k = ((v - self.base) / step + 0.5).floor();
        let near = self.base + k * step;
        if self.max.is_some_and(|m| near > m + step * 1e-6) {
            near - step
        } else if self.min.is_some_and(|m| near < m - step * 1e-6) {
            near + step
        } else {
            near
        }
    }
}

impl State {
    fn kind_of_field(&self, n: NodeId) -> String {
        if tag(&self.doc, n) == "textarea" {
            "textarea".into()
        } else {
            input_type(&self.doc, n)
        }
    }

    /// `value` of any control.
    pub fn value_of(&self, n: NodeId) -> String {
        if let Some(f) = self.shown.fields.get(&n).filter(|f| f.dirty) {
            return if input_type(&self.doc, n) == "range" {
                self.clean_range(n, &f.value)
            } else {
                f.value.clone()
            };
        }
        match tag(&self.doc, n) {
            "textarea" => clean("textarea", &self.doc.text(n)),
            "select" => self
                .selected(n)
                .first()
                .map(|o| self.option_value(*o))
                .unwrap_or_default(),
            "input" => {
                let kind = input_type(&self.doc, n);
                if kind == "file" {
                    // Where it is on the disk is not told to anybody.
                    let first = self.files_of(n).1.first().map(|f| f.name.clone());
                    return first.map_or(String::new(), |f| format!("C:\\fakepath\\{f}"));
                }
                match attribute(&self.doc, n, "value") {
                    None if matches!(kind.as_str(), "checkbox" | "radio") => "on".into(),
                    v if kind == "range" => self.clean_range(n, v.unwrap_or_default()),
                    v => clean(&kind, v.unwrap_or_default()),
                }
            }
            _ => attribute(&self.doc, n, "value").unwrap_or_default().into(),
        }
    }

    /// The limits of a field that counts, or `None` if it is of another kind.
    pub fn limits(&self, n: NodeId) -> Option<Limits> {
        let kind = input_type(&self.doc, n);
        let (scale, usual, base) = dates::steps(&kind)?;
        let get = |a: &str| attribute(&self.doc, n, a);
        let number = |a: &str| get(a).and_then(|v| dates::number(&kind, v));
        let range = kind == "range";
        let min = number("min").or(range.then_some(0.0));
        let max = number("max").or(range.then_some(100.0));
        let step = match get("step") {
            Some(s) if s.trim().eq_ignore_ascii_case("any") => None,
            s => Some(
                s.and_then(dates::read_number)
                    .filter(|s| *s > 0.0)
                    .unwrap_or(usual)
                    * scale,
            ),
        };
        Some(Limits {
            max: max.map(|m| if range { m.max(min.unwrap_or(m)) } else { m }),
            step,
            base: number("min").or_else(|| number("value")).unwrap_or(base),
            min,
        })
    }

    fn clean_range(&self, n: NodeId, text: &str) -> String {
        let Some(l) = self.limits(n) else {
            return text.into();
        };
        let (a, b) = (l.min.unwrap_or(0.0), l.max.unwrap_or(100.0));
        let v = dates::read_number(text).unwrap_or(a + (b - a) / 2.0);
        dates::text("range", l.fit(v))
    }

    /// Its value as a number, if it is of those that have one.
    pub fn number_of(&self, n: NodeId) -> Option<f64> {
        dates::number(&input_type(&self.doc, n), &self.value_of(n))
    }

    pub fn option_value(&self, o: NodeId) -> String {
        attribute(&self.doc, o, "value").map_or_else(
            || {
                self.doc
                    .text(o)
                    .split_ascii_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            },
            Into::into,
        )
    }

    pub fn is_checked(&self, n: NodeId) -> bool {
        self.shown.checked.get(&n).copied().unwrap_or_else(|| {
            has_attribute(
                &self.doc,
                n,
                if tag(&self.doc, n) == "option" {
                    "selected"
                } else {
                    "checked"
                },
            )
        })
    }

    /// The chosen options; in a drop-down, the first one if nobody has chosen.
    pub fn selected(&self, select: NodeId) -> Vec<NodeId> {
        let all = options(&self.doc, select);
        let multiple = has_attribute(&self.doc, select, "multiple");
        let mut out: Vec<NodeId> = all
            .iter()
            .copied()
            .filter(|o| self.is_checked(*o))
            .collect();
        if !multiple {
            out = out.split_off(out.len().saturating_sub(1));
            let rows = attribute(&self.doc, select, "size")
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(1);
            if out.is_empty() && rows <= 1 {
                out.extend(all.iter().copied().find(|o| !is_disabled(&self.doc, *o)));
            }
        }
        out
    }

    pub fn select_option(&mut self, select: NodeId, option: Option<NodeId>) {
        for o in options(&self.doc, select) {
            self.shown.checked.insert(o, Some(o) == option);
        }
        self.stale_style = true;
        self.stale_layout = true;
    }

    /// From a script: it does not count as written by the person, and the caret goes to the end.
    pub fn set_value(&mut self, n: NodeId, value: &str) {
        if input_type(&self.doc, n) == "file" {
            // A script can only empty it.
            self.set_files(n, vec![]);
            return;
        }
        let text = clean(&self.kind_of_field(n), value);
        if self.shown.parts.remove(&n).is_some() && self.style_state.focus != Some(n) {
            self.stale_layout = true;
        }
        if !self.is_field(n) {
            self.doc.set_attribute(n, "value", value);
            return;
        }
        let f = self.shown.fields.entry(n).or_default();
        if f.value != text || !f.dirty {
            f.selection = (text.len(), text.len());
            f.value = text;
            f.dirty = true;
            f.written = false;
            f.undo.clear();
            f.redo.clear();
            if self.style_state.focus == Some(n) {
                let at = TextPosition {
                    node: n,
                    offset: self.shown.fields[&n].value.len(),
                };
                self.selection = Some((at, at));
            }
            self.field_changed(n);
        }
        if self.style_state.focus == Some(n) && self.is_date(n) {
            self.open_parts(n);
            self.mark_part(n);
        }
    }

    fn is_field(&self, n: NodeId) -> bool {
        is_text_field(&self.doc, n)
            || self.is_date(n)
            || matches!(input_type(&self.doc, n).as_str(), "color" | "range")
    }

    fn field_changed(&mut self, n: NodeId) {
        let empty = self.shown.fields.get(&n).is_none_or(|f| f.value.is_empty());
        self.style_state.empty_field.insert(n, empty);
        self.stale_style = true;
        self.stale_layout = true;
    }

    /// The field, with its value already inside even if nobody has written yet.
    pub fn field(&mut self, n: NodeId) -> &mut Field {
        let value = self.value_of(n);
        let f = self.shown.fields.entry(n).or_default();
        if !f.dirty {
            f.value = value;
        }
        f
    }

    pub fn set_checked(&mut self, n: NodeId, on: bool) {
        if on && input_type(&self.doc, n) == "radio" {
            for r in self.radio_group(n) {
                self.shown.checked.insert(r, false);
            }
        }
        self.shown.checked.insert(n, on);
        self.style_state.indeterminate.remove(&n);
        self.stale_style = true;
        self.stale_layout = true;
    }

    pub fn radio_group(&self, n: NodeId) -> Vec<NodeId> {
        let name = attribute(&self.doc, n, "name").unwrap_or_default();
        if name.is_empty() {
            return vec![n];
        }
        let form = self.doc.form_owner(n);
        self.doc
            .subtree(self.doc.tree_root(n))
            .filter(|x| {
                tag(&self.doc, *x) == "input"
                    && input_type(&self.doc, *x) == "radio"
                    && attribute(&self.doc, *x, "name") == Some(name)
                    && self.doc.form_owner(*x) == form
            })
            .collect()
    }

    pub fn controls(&self, form: NodeId) -> Vec<NodeId> {
        self.doc
            .subtree(self.doc.tree_root(form))
            .filter(|n| {
                (matches!(
                    tag(&self.doc, *n),
                    "input" | "button" | "select" | "textarea" | "fieldset" | "output" | "object"
                ) || self.style_state.associated.contains(n))
                    && self.doc.form_owner(*n) == Some(form)
            })
            .collect()
    }

    /// Name and value of everything that is sent.
    pub fn entries(&self, form: NodeId, submitter: Option<NodeId>) -> Vec<(String, Entry)> {
        let mut out = vec![];
        for n in self.controls(form) {
            let t = tag(&self.doc, n);
            let kind = input_type(&self.doc, n);
            let name = attribute(&self.doc, n, "name")
                .unwrap_or_default()
                .to_string();
            let button =
                t == "button" || matches!(kind.as_str(), "submit" | "reset" | "button" | "image");
            if self.is_off(n)
                || (button && Some(n) != submitter)
                || (matches!(kind.as_str(), "checkbox" | "radio")
                    && t == "input"
                    && !self.is_checked(n))
                || matches!(t, "fieldset" | "output" | "object")
                || self
                    .doc
                    .ancestors(n)
                    .any(|a| tag(&self.doc, a) == "datalist")
            {
                continue;
            }
            if self.style_state.associated.contains(&n) {
                let own = self.said.get(&n).map_or(&[][..], |s| &s.value);
                out.extend(own.iter().filter_map(|(k, v)| match k {
                    Some(k) => Some((k.clone(), v.clone())),
                    None => (!name.is_empty()).then(|| (name.clone(), v.clone())),
                }));
                continue;
            }
            if kind == "image" && t == "input" {
                let p = if name.is_empty() {
                    String::new()
                } else {
                    format!("{name}.")
                };
                let zero = || Entry::Text("0".into());
                out.extend([(format!("{p}x"), zero()), (format!("{p}y"), zero())]);
                continue;
            }
            if name.is_empty() {
                continue;
            }
            if t == "select" {
                out.extend(
                    self.selected(n)
                        .into_iter()
                        .filter(|o| !is_disabled(&self.doc, *o))
                        .map(|o| (name.clone(), Entry::Text(self.option_value(o)))),
                );
            } else if name == "_charset_" && kind == "hidden" {
                out.push((name, Entry::Text("UTF-8".into())));
            } else if t == "input" && kind == "file" {
                let files = self.files_of(n).1;
                if files.is_empty() {
                    // One that is empty and has no name.
                    out.push((name.clone(), Entry::File(PickedFile::default())));
                }
                out.extend(files.iter().map(|f| (name.clone(), Entry::File(f.clone()))));
            } else {
                out.push((name, Entry::Text(self.value_of(n))));
            }
        }
        out
    }

    pub fn reset_form(&mut self, form: NodeId) {
        for n in self.controls(form) {
            self.shown.fields.remove(&n);
            self.shown.checked.remove(&n);
            self.shown.files.remove(&n);
            self.shown.parts.remove(&n);
            self.style_state.empty_field.remove(&n);
            if tag(&self.doc, n) == "select" {
                for o in options(&self.doc, n) {
                    self.shown.checked.remove(&o);
                }
            }
        }
        self.stale_style = true;
        self.stale_layout = true;
    }

    /// Also those of the elements that a page defines.
    pub fn is_off(&self, n: NodeId) -> bool {
        is_disabled(&self.doc, n)
            || self.style_state.associated.contains(&n) && is_off(&self.doc, n)
    }

    /// Whether anybody looks at what is in it before sending the form.
    pub fn is_validated(&self, n: NodeId) -> bool {
        let doc = &self.doc;
        let own = self.style_state.associated.contains(&n);
        let kind = input_type(doc, n);
        let field = match tag(doc, n) {
            "select" => true,
            "button" => kind == "submit",
            "textarea" => !has_attribute(doc, n, "readonly"),
            "input" => {
                !matches!(kind.as_str(), "hidden" | "button" | "reset")
                    && !(has_attribute(doc, n, "readonly")
                        && (is_text_field(doc, n) || dates::is_date(&kind)))
            }
            _ => own && !has_attribute(doc, n, "readonly"),
        };
        field && !self.is_off(n) && !doc.ancestors(n).any(|a| tag(doc, a) == "datalist")
    }

    /// Why a control does not let the form be sent, as `ValidityState` calls it.
    pub fn problems(&self, n: NodeId) -> Vec<&'static str> {
        let doc = &self.doc;
        let mut out = vec![];
        if let Some(s) = self.said.get(&n) {
            out.extend(&s.flags);
            if !s.message.is_empty() && s.flags.is_empty() {
                out.push("customError");
            }
        }
        let t = tag(doc, n);
        let kind = input_type(doc, n);
        if !matches!(t, "input" | "select" | "textarea")
            || matches!(
                kind.as_str(),
                "hidden" | "submit" | "button" | "reset" | "image"
            )
        {
            return out;
        }
        let value = self.value_of(n);
        if self
            .shown
            .parts
            .get(&n)
            .is_some_and(|p| !p.is_empty() && p.value().is_none())
        {
            out.push("badInput");
        }
        let get = |a: &str| attribute(doc, n, a);
        let is_box = matches!(kind.as_str(), "checkbox" | "radio");
        if has_attribute(doc, n, "required") && !matches!(kind.as_str(), "range" | "color") {
            let missing = match kind.as_str() {
                "checkbox" => !self.is_checked(n),
                "radio" => !self.radio_group(n).iter().any(|r| self.is_checked(*r)),
                _ => value.is_empty(),
            };
            if missing {
                out.push("valueMissing");
            }
        }
        if value.is_empty() || is_box || matches!(t, "select") {
            return out;
        }
        let many = has_attribute(doc, n, "multiple");
        let each: Vec<&str> = if kind == "email" && many {
            value.split(',').map(str::trim).collect()
        } else {
            vec![&value]
        };
        if kind == "email" && !each.iter().all(|e| is_email(e))
            || kind == "url" && value.parse::<lb_net::Url>().is_err()
        {
            out.push("typeMismatch");
        }
        let plain = matches!(
            kind.as_str(),
            "text" | "search" | "url" | "tel" | "email" | "password"
        );
        if (plain || t == "textarea") && self.shown.fields.get(&n).is_some_and(|f| f.written) {
            let length = value.encode_utf16().count();
            let limit = |a: &str| get(a).and_then(|v| v.trim().parse::<usize>().ok());
            if limit("minlength").is_some_and(|m| length < m) {
                out.push("tooShort");
            }
            if limit("maxlength").is_some_and(|m| length > m) {
                out.push("tooLong");
            }
        }
        if plain
            && t == "input"
            && let Some(p) = get("pattern")
            && each.iter().any(|e| lb_js::fits(p, e) == Some(false))
        {
            out.push("patternMismatch");
        }
        if let (Some(l), Some(v)) = (self.limits(n), dates::number(&kind, &value)) {
            // The hours go round: from 22:00 to 6:00.
            let round = kind == "time" && matches!((l.min, l.max), (Some(a), Some(b)) if a > b);
            let (low, high) = (l.min.is_some_and(|m| v < m), l.max.is_some_and(|m| v > m));
            if round && low && high {
                out.extend(["rangeUnderflow", "rangeOverflow"]);
            } else if !round {
                out.extend(low.then_some("rangeUnderflow"));
                out.extend(high.then_some("rangeOverflow"));
            }
            if !l.is_step(v) {
                out.push("stepMismatch");
            }
        }
        out
    }

    /// Those with problems that count, with their forms and groups: what `:invalid` chooses.
    pub fn sync_validity(&mut self) -> bool {
        let doc = &self.doc;
        let (mut bad, mut todo) = (std::collections::HashSet::new(), vec![doc.root()]);
        while let Some(top) = todo.pop() {
            for n in doc.subtree(top) {
                todo.extend(doc.shadow(n).map(|s| s.root));
                let own = self.style_state.associated.contains(&n) || self.said.contains_key(&n);
                if (own || matches!(tag(doc, n), "input" | "select" | "textarea"))
                    && self.is_validated(n)
                    && !self.problems(n).is_empty()
                {
                    bad.insert(n);
                    bad.extend(doc.form_owner(n));
                    bad.extend(doc.ancestors(n).filter(|a| tag(doc, *a) == "fieldset"));
                }
            }
        }
        let changed = bad != self.style_state.invalid;
        self.style_state.invalid = bad;
        self.stale_style |= changed;
        changed
    }

    pub fn complaint(&self, n: NodeId) -> String {
        match self.said.get(&n).filter(|s| !s.message.is_empty()) {
            _ if !self.is_validated(n) => String::new(),
            Some(s) => s.message.clone(),
            None => self
                .problems(n)
                .first()
                .map(|p| problem_text(p))
                .unwrap_or_default()
                .into(),
        }
    }
}

/// What is told to the person about each problem, in the language of the window.
pub fn problem_text(problem: &str) -> &'static str {
    let es = crate::web::window::language() == "es";
    match (problem, es) {
        ("valueMissing", true) => "Completa este campo.",
        ("valueMissing", _) => "Fill out this field.",
        ("typeMismatch", true) => "Escribe un valor con el formato correcto.",
        ("typeMismatch", _) => "Enter a value in the right format.",
        ("tooShort", true) => "El texto es demasiado corto.",
        ("tooShort", _) => "The text is too short.",
        ("tooLong", true) => "El texto es demasiado largo.",
        ("tooLong", _) => "The text is too long.",
        ("rangeUnderflow", true) => "El valor es menor que el mínimo.",
        ("rangeUnderflow", _) => "The value is below the minimum.",
        ("rangeOverflow", true) => "El valor es mayor que el máximo.",
        ("rangeOverflow", _) => "The value is above the maximum.",
        ("patternMismatch", true) => "El valor no tiene el formato que se pide.",
        ("patternMismatch", _) => "The value does not match the requested format.",
        ("badInput", true) => "Completa la fecha o la hora.",
        ("badInput", _) => "Complete the date or time.",
        ("stepMismatch", true) => "El valor no es uno de los permitidos.",
        ("stepMismatch", _) => "The value is not one of those allowed.",
        (_, true) => "El valor no es válido.",
        _ => "The value is not valid.",
    }
}

fn is_email(s: &str) -> bool {
    let Some((a, b)) = s.split_once('@') else {
        return false;
    };
    !a.is_empty()
        && a.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".!#$%&'*+/=?^_`{|}~-".contains(&c))
        && b.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

/// What a form sends, as its `enctype` says.
pub fn encode(kind: &str, entries: &[(String, Entry)]) -> (String, Vec<u8>) {
    if kind == "multipart/form-data" {
        return multipart(entries);
    }
    // Of a file, only its name.
    let all = entries.iter().map(|(k, v)| {
        let v = match v {
            Entry::Text(t) => t,
            Entry::File(f) => &f.name,
        };
        (lines(k), lines(v))
    });
    if kind == "text/plain" {
        let t: String = all.map(|(k, v)| format!("{k}={v}\r\n")).collect();
        return ("text/plain".into(), t.into_bytes());
    }
    let all: Vec<(String, String)> = all.collect();
    let t = form_serialize(all.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    ("application/x-www-form-urlencoded".into(), t.into_bytes())
}

impl Run<'_> {
    /// `requestSubmit`, or pressing a button: checks it, asks the page, and sends it.
    pub fn submit(&mut self, form: NodeId, submitter: Option<NodeId>) {
        let skip = {
            let s = self.w.state.borrow();
            has_attribute(&s.doc, form, "novalidate")
                || submitter.is_some_and(|b| has_attribute(&s.doc, b, "formnovalidate"))
        };
        if !skip && !self.validate(form, true) {
            return;
        }
        let e = Event::cancelable("submit").with(Detail::Submit { submitter });
        if self.fire(Target::Node(form), e) {
            self.send_form(form, submitter);
        }
    }

    pub fn validate(&mut self, form: NodeId, show: bool) -> bool {
        let bad: Vec<NodeId> = {
            let mut s = self.w.state.borrow_mut();
            let all = s.controls(form);
            s.style_state.user_touched.extend(all.iter().copied());
            s.sync_validity();
            s.stale_style = true;
            all.into_iter()
                .filter(|n| s.is_validated(*n) && !s.problems(*n).is_empty())
                .collect()
        };
        let mut first = None;
        for n in &bad {
            if self.complain(*n) {
                first = first.or(Some(*n));
            }
        }
        if show && let Some(n) = first {
            self.focus(Some(n), true);
            self.w.state.borrow_mut().show(n);
        }
        bad.is_empty()
    }

    /// Tells a control that it is not valid. `false`: the page takes care of saying so.
    fn complain(&mut self, n: NodeId) -> bool {
        let e = Event {
            bubbles: false,
            ..Event::cancelable("invalid")
        };
        self.fire(Target::Node(n), e)
    }

    /// `checkValidity` and `reportValidity` of a control.
    pub fn check(&mut self, n: NodeId, show: bool) -> bool {
        let good = {
            let s = self.w.state.borrow();
            !s.is_validated(n) || s.problems(n).is_empty()
        };
        if !good && self.complain(n) && show {
            self.focus(Some(n), true);
            self.w.state.borrow_mut().show(n);
        }
        good
    }

    /// What `form.reset()` does once nobody has stopped it.
    pub fn reset(&mut self, form: NodeId) {
        if !self.fire(Target::Node(form), Event::cancelable("reset")) {
            return;
        }
        let own: Vec<NodeId> = {
            let mut s = self.w.state.borrow_mut();
            s.reset_form(form);
            s.controls(form)
                .into_iter()
                .filter(|n| s.style_state.associated.contains(n))
                .collect()
        };
        if let Some(cx) = &mut self.cx {
            for n in own {
                change::react(cx, &self.w, n, change::RESET, &[]);
            }
        }
    }

    /// `form.submit()`: without checking or asking.
    pub fn send_form(&mut self, form: NodeId, submitter: Option<NodeId>) {
        let entries = self.w.state.borrow().entries(form, submitter);
        let entries = match &mut self.cx {
            Some(cx) => crate::web::net::ask_entries(cx, &self.w, form, entries),
            None => entries,
        };
        let s = self.w.state.borrow();
        if !s.doc.ancestors(form).any(|a| a == s.doc.root()) {
            return;
        }
        let get = |button: &str, own: &str| {
            submitter
                .and_then(|b| attribute(&s.doc, b, button))
                .or_else(|| attribute(&s.doc, form, own))
                .unwrap_or_default()
                .to_string()
        };
        let (action, method) = (
            get("formaction", "action"),
            get("formmethod", "method").to_ascii_lowercase(),
        );
        let kind = get("formenctype", "enctype").to_ascii_lowercase();
        let target = get("formtarget", "target");
        let new_tab = target.trim().eq_ignore_ascii_case("_blank");
        let url = if action.trim().is_empty() {
            Some(s.url.clone())
        } else {
            s.resolve(&action)
        };
        let Some(mut url) = url.filter(|u| s.policies.allows("form-action", u, &s.url, "", false))
        else {
            return;
        };
        if method == "dialog" {
            return;
        }
        let mut m = (String::from("GET"), String::new(), vec![]);
        if method == "post" && matches!(url.scheme(), "http" | "https") {
            let (kind, body) = encode(&kind, &entries);
            m = ("POST".into(), kind, body);
        } else {
            let (_, q) = encode("", &entries);
            let q = String::from_utf8_lossy(&q).into_owned();
            url.set_query(if q.is_empty() { "?" } else { &q });
        }
        drop(s);
        let body = Blob(m.2.into());
        if self.w.send_to(&target, &url, &m.0, &body, &m.1) {
            return;
        }
        let s = self.w.state.borrow();
        s.host.send(ToShell::Navigate {
            document: s.id,
            url,
            method: m.0,
            kind: m.1,
            body,
            replace: false,
            new_tab,
            user: self.w.user_active(),
        });
    }

    /// Puts `text` where the caret is, instead of what is selected.
    pub fn insert_text(&mut self, text: &str, kind: &'static str) {
        let Some(n) = self.editable() else { return };
        let (text, range) = {
            let mut s = self.w.state.borrow_mut();
            let text = if tag(&s.doc, n) == "textarea" {
                clean("textarea", text)
            } else {
                text.replace(['\r', '\n'], "")
            };
            let max = attribute(&s.doc, n, "maxlength").and_then(|m| m.parse::<usize>().ok());
            let f = s.field(n);
            let (a, b) = (
                f.selection.0.min(f.selection.1),
                f.selection.0.max(f.selection.1),
            );
            let range = snap(&f.value, a)..snap(&f.value, b);
            let mut text = text;
            if let Some(m) = max {
                let there =
                    f.value.encode_utf16().count() - f.value[range.clone()].encode_utf16().count();
                let mut left = m.saturating_sub(there);
                let end = text
                    .grapheme_indices(true)
                    .find(|(_, g)| {
                        let n = g.encode_utf16().count();
                        if n > left {
                            return true;
                        }
                        left -= n;
                        false
                    })
                    .map_or(text.len(), |(i, _)| i);
                text.truncate(end);
            }
            (text, range)
        };
        self.replace(n, range, &text, kind);
    }

    fn replace(
        &mut self,
        n: NodeId,
        range: std::ops::Range<usize>,
        text: &str,
        kind: &'static str,
    ) {
        if range.is_empty() && text.is_empty() {
            return;
        }
        let composing = self.w.state.borrow().editing.composing.is_some();
        let detail = Detail::input((!text.is_empty()).then(|| text.into()), kind, composing);
        let e = Event {
            cancelable: kind != "insertCompositionText",
            ..Event::cancelable("beforeinput").with(detail.clone())
        };
        if !self.fire(Target::Node(n), e) {
            return;
        }
        {
            let mut s = self.w.state.borrow_mut();
            let f = s.field(n);
            if range.end > f.value.len()
                || !f.value.is_char_boundary(range.start)
                || !f.value.is_char_boundary(range.end)
            {
                return;
            }
            f.undo.push((f.value.clone(), f.selection.1));
            if f.undo.len() > MAX_UNDO {
                f.undo.remove(0);
            }
            f.redo.clear();
            f.value.replace_range(range.clone(), text);
            f.dirty = true;
            f.written = true;
            let at = range.start + text.len();
            f.selection = (at, at);
            s.style_state.user_touched.insert(n);
            s.place_caret(n);
            s.follow_caret = true;
            s.field_changed(n);
        }
        self.fire(Target::Node(n), Event::bubbling("input").with(detail));
    }

    fn editable(&self) -> Option<NodeId> {
        let s = self.w.state.borrow();
        s.style_state.focus.filter(|n| is_editable(&s.doc, *n))
    }

    /// Deletes what is selected or, if there is nothing, one letter or one word to a side.
    pub fn delete(&mut self, forward: bool, word: bool) {
        if self.w.state.borrow().rich().is_some() {
            self.rich_delete(forward, word, None, true);
            return;
        }
        let Some(n) = self.editable() else { return };
        let range = {
            let mut s = self.w.state.borrow_mut();
            let f = s.field(n);
            let (a, b) = (
                f.selection.0.min(f.selection.1),
                f.selection.0.max(f.selection.1),
            );
            if a == b {
                let to = step(&f.value, a, forward, word);
                a.min(to)..a.max(to)
            } else {
                a..b
            }
        };
        let kind = match (forward, word) {
            (true, false) => "deleteContentForward",
            (false, false) => "deleteContentBackward",
            (true, true) => "deleteWordForward",
            (false, true) => "deleteWordBackward",
        };
        self.replace(n, range, "", kind);
    }

    pub fn edit(&mut self, e: Edit) {
        match e {
            Edit::SelectAll => self.w.state.borrow_mut().select_all(),
            Edit::Copy | Edit::Cut => {
                let name = if e == Edit::Copy { "copy" } else { "cut" };
                let copied = match &mut self.cx {
                    Some(cx) => crate::web::event::copying(&self.w, cx, name),
                    None => {
                        let mut s = self.w.state.borrow_mut();
                        let text = s.selected_text();
                        (!text.is_empty()).then(|| Copied {
                            text,
                            html: s.selected_html().unwrap_or_default(),
                            own: false,
                        })
                    }
                };
                let Some(Copied { text, html, own }) = copied else {
                    return;
                };
                let all = ToShell::Clipboard { text, html };
                self.w.state.borrow().host.send(all);
                if e == Edit::Cut && !own {
                    if self.w.state.borrow().rich().is_some() {
                        self.rich_delete(true, false, Some("deleteByCut"), true);
                    } else {
                        self.delete(true, false);
                    }
                }
            }
            Edit::Delete => self.delete(true, false),
            Edit::Undo | Edit::Redo if self.w.state.borrow().rich().is_some() => {
                self.rich_history(e == Edit::Undo, true);
            }
            Edit::Undo | Edit::Redo => {
                let Some(n) = self.editable() else { return };
                {
                    let mut s = self.w.state.borrow_mut();
                    let f = s.field(n);
                    let now = (f.value.clone(), f.selection.1);
                    let (from, to) = if e == Edit::Undo {
                        (&mut f.undo, &mut f.redo)
                    } else {
                        (&mut f.redo, &mut f.undo)
                    };
                    let Some((value, at)) = from.pop() else {
                        return;
                    };
                    to.push(now);
                    f.value = value;
                    f.selection = (at.min(f.value.len()), at.min(f.value.len()));
                    s.place_caret(n);
                    s.field_changed(n);
                }
                let kind = if e == Edit::Undo {
                    "historyUndo"
                } else {
                    "historyRedo"
                };
                self.fire(
                    Target::Node(n),
                    Event::bubbling("input").with(Detail::input(None, kind, false)),
                );
            }
        }
    }
}

/// The previous place where a letter starts.
pub fn snap(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// One letter as a person sees it, or one word, to one side of `at`.
pub fn step(text: &str, at: usize, forward: bool, word: bool) -> usize {
    let at = snap(text, at);
    let letters = |w: &str| w.chars().any(char::is_alphanumeric);
    if forward {
        let rest = &text[at..];
        if !word {
            return at + rest.graphemes(true).next().map_or(0, str::len);
        }
        let mut seen = false;
        for (i, w) in rest.split_word_bound_indices() {
            if seen && !letters(w) {
                return at + i;
            }
            seen |= letters(w);
        }
        text.len()
    } else {
        let before = &text[..at];
        if !word {
            return at - before.graphemes(true).next_back().map_or(0, str::len);
        }
        before
            .split_word_bound_indices()
            .rev()
            .find(|(_, w)| letters(w))
            .map_or(0, |(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        let t = "hola, señor 👩‍👩‍👧 fin";
        assert_eq!(step(t, 0, true, false), 1);
        assert_eq!(step(t, 0, true, true), 4);
        assert_eq!(step(t, 4, true, true), 12);
        let family = t.find('👩').unwrap();
        assert_eq!(step(t, family, true, false), t.find(" fin").unwrap());
        assert_eq!(step(t, t.len(), false, true), t.len() - 3);
        assert_eq!(step(t, 0, false, true), 0);
        // In the middle of a letter.
        assert_eq!(snap(t, 9), 8);
    }

    #[test]
    fn emails() {
        assert!(is_email("gonzales.alberto2026@gmail.com"));
        assert!(!is_email("gonzales") && !is_email("a@-b.com") && !is_email("a@b..com"));
    }
}
