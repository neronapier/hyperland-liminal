//! Fields and forms: what is in them, writing, marking and sending.
use crate::{
    events::{Detail, Event, Target},
    protocol::{Edit, ToShell},
    state::{Field, State, attribute, has_attribute, tag},
    wire::Blob,
    world::Run,
};
use lb_dom::{Document, NodeId};
use lb_layout::TextPosition;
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
        ),
        _ => false,
    }
}

pub fn is_disabled(doc: &Document, n: NodeId) -> bool {
    let control = matches!(
        tag(doc, n),
        "input" | "button" | "select" | "textarea" | "option" | "optgroup" | "fieldset"
    );
    control
        && (has_attribute(doc, n, "disabled")
            || doc
                .ancestors(n)
                .any(|a| tag(doc, a) == "fieldset" && has_attribute(doc, a, "disabled")))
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
            if t.parse::<f64>().is_ok_and(f64::is_finite) {
                t.into()
            } else {
                String::new()
            }
        }
        _ => text.replace(['\r', '\n'], ""),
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
            return f.value.clone();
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
                match attribute(&self.doc, n, "value") {
                    None if matches!(kind.as_str(), "checkbox" | "radio") => "on".into(),
                    None if kind == "range" => "50".into(),
                    v => clean(&kind, v.unwrap_or_default()),
                }
            }
            _ => attribute(&self.doc, n, "value").unwrap_or_default().into(),
        }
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
        let text = clean(&self.kind_of_field(n), value);
        if !self.is_field(n) {
            self.doc.set_attribute(n, "value", value);
            return;
        }
        let f = self.shown.fields.entry(n).or_default();
        if f.value != text || !f.dirty {
            f.selection = (text.len(), text.len());
            f.value = text;
            f.dirty = true;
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
    }

    fn is_field(&self, n: NodeId) -> bool {
        is_text_field(&self.doc, n)
            || matches!(
                input_type(&self.doc, n).as_str(),
                "color" | "range" | "file"
            )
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
                matches!(
                    tag(&self.doc, *n),
                    "input" | "button" | "select" | "textarea" | "fieldset" | "output" | "object"
                ) && self.doc.form_owner(*n) == Some(form)
            })
            .collect()
    }

    /// Name and value of everything that is sent.
    pub fn entries(&self, form: NodeId, submitter: Option<NodeId>) -> Vec<(String, String)> {
        let mut out = vec![];
        for n in self.controls(form) {
            let t = tag(&self.doc, n);
            let kind = input_type(&self.doc, n);
            let name = attribute(&self.doc, n, "name")
                .unwrap_or_default()
                .to_string();
            let button =
                t == "button" || matches!(kind.as_str(), "submit" | "reset" | "button" | "image");
            if is_disabled(&self.doc, n)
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
            if kind == "image" && t == "input" {
                let p = if name.is_empty() {
                    String::new()
                } else {
                    format!("{name}.")
                };
                out.extend([(format!("{p}x"), "0".into()), (format!("{p}y"), "0".into())]);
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
                        .map(|o| (name.clone(), self.option_value(o))),
                );
            } else if name == "_charset_" && kind == "hidden" {
                out.push((name, "UTF-8".into()));
            } else {
                out.push((name, self.value_of(n)));
            }
        }
        out
    }

    pub fn reset_form(&mut self, form: NodeId) {
        for n in self.controls(form) {
            self.shown.fields.remove(&n);
            self.shown.checked.remove(&n);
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

    /// Why a control does not let the form be sent, in the language of the window.
    pub fn problem(&self, n: NodeId) -> Option<&'static str> {
        let doc = &self.doc;
        let t = tag(doc, n);
        let kind = input_type(doc, n);
        if is_disabled(doc, n)
            || !matches!(t, "input" | "select" | "textarea")
            || matches!(
                kind.as_str(),
                "hidden" | "submit" | "button" | "reset" | "image"
            )
        {
            return None;
        }
        let value = self.value_of(n);
        let number = |a: &str| attribute(doc, n, a).and_then(|v| v.parse::<f64>().ok());
        if has_attribute(doc, n, "required") {
            let missing = match kind.as_str() {
                "checkbox" => !self.is_checked(n),
                "radio" => !self.radio_group(n).iter().any(|r| self.is_checked(*r)),
                _ => value.is_empty(),
            };
            if missing {
                return Some("valueMissing");
            }
        }
        if value.is_empty() || matches!(kind.as_str(), "checkbox" | "radio") {
            return None;
        }
        if kind == "email" && !is_email(&value)
            || kind == "url" && value.parse::<lb_net::Url>().is_err()
        {
            return Some("typeMismatch");
        }
        let length = value.encode_utf16().count() as f64;
        let written = self.shown.fields.get(&n).is_some_and(|f| f.dirty);
        if written && number("minlength").is_some_and(|m| length < m) {
            return Some("tooShort");
        }
        if written && number("maxlength").is_some_and(|m| length > m) {
            return Some("tooLong");
        }
        if matches!(kind.as_str(), "number" | "range")
            && let Ok(v) = value.parse::<f64>()
        {
            if number("min").is_some_and(|m| v < m) {
                return Some("rangeUnderflow");
            }
            if number("max").is_some_and(|m| v > m) {
                return Some("rangeOverflow");
            }
        }
        None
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
pub fn encode(kind: &str, entries: &[(String, String)]) -> (String, Vec<u8>) {
    // Each line break, as the standard wants them, no matter how it was written.
    let lines = |s: &str| {
        s.replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', "\r\n")
    };
    match kind {
        "multipart/form-data" => {
            let mark = format!(
                "----LiminalForm{:016x}{:016x}",
                crate::web::random(),
                crate::web::random()
            );
            let mut out = String::new();
            let name = |s: &str| lines(s).replace("\r\n", "%0D%0A").replace('"', "%22");
            for (k, v) in entries {
                out += &format!(
                    "--{mark}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n",
                    name(k),
                    lines(v)
                );
            }
            out += &format!("--{mark}--\r\n");
            (
                format!("multipart/form-data; boundary={mark}"),
                out.into_bytes(),
            )
        }
        "text/plain" => {
            let t: String = entries
                .iter()
                .map(|(k, v)| format!("{}={}\r\n", lines(k), lines(v)))
                .collect();
            ("text/plain".into(), t.into_bytes())
        }
        _ => {
            let clean: Vec<(String, String)> =
                entries.iter().map(|(k, v)| (lines(k), lines(v))).collect();
            let t = form_serialize(clean.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            ("application/x-www-form-urlencoded".into(), t.into_bytes())
        }
    }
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
            let s = self.w.state.borrow();
            s.controls(form)
                .into_iter()
                .filter(|n| s.problem(*n).is_some())
                .collect()
        };
        let mut first = None;
        for n in &bad {
            if self.fire(
                Target::Node(*n),
                Event {
                    bubbles: false,
                    ..Event::cancelable("invalid")
                },
            ) {
                first = first.or(Some(*n));
            }
        }
        {
            let mut s = self.w.state.borrow_mut();
            let all = s.controls(form);
            for n in all {
                s.style_state.invalid.remove(&n);
                s.style_state.user_touched.insert(n);
            }
            s.style_state.invalid.extend(bad.iter().copied());
            s.stale_style = true;
        }
        if show && let Some(n) = first {
            self.focus(Some(n), true);
            self.w.state.borrow_mut().show(n);
        }
        bad.is_empty()
    }

    /// `form.submit()`: without checking or asking.
    pub fn send_form(&mut self, form: NodeId, submitter: Option<NodeId>) {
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
        let entries = s.entries(form, submitter);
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
        let detail = Detail::Input {
            data: (!text.is_empty()).then(|| text.into()),
            kind,
        };
        if !self.fire(
            Target::Node(n),
            Event::cancelable("beforeinput").with(detail.clone()),
        ) {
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
            let at = range.start + text.len();
            f.selection = (at, at);
            s.style_state.user_touched.insert(n);
            s.place_caret(n);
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
        let kind = if forward {
            "deleteContentForward"
        } else {
            "deleteContentBackward"
        };
        self.replace(n, range, "", kind);
    }

    pub fn edit(&mut self, e: Edit) {
        match e {
            Edit::SelectAll => self.w.state.borrow_mut().select_all(),
            Edit::Copy | Edit::Cut => {
                let text = self.w.state.borrow_mut().selected_text();
                let name = if e == Edit::Copy { "copy" } else { "cut" };
                let target = {
                    let s = self.w.state.borrow();
                    s.style_state.focus.or_else(|| s.body())
                };
                let go = target.is_none_or(|t| self.fire(Target::Node(t), Event::cancelable(name)));
                if text.is_empty() || !go {
                    return;
                }
                self.w.state.borrow().host.send(ToShell::Clipboard { text });
                if e == Edit::Cut {
                    self.delete(true, false);
                }
            }
            Edit::Delete => self.delete(true, false),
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
                    Event::bubbling("input").with(Detail::Input { data: None, kind }),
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
