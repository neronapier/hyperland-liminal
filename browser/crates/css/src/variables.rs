//! `var()` and `env()`: from the custom properties an element declares to their values, and from there to the rest.
use crate::context::Context;
use crate::custom::{CustomProperties, PropertyRule};
use crate::declaration::{Declared, Wide};
use crate::parser::{Options, Parser};
use crate::style::Atom;
use crate::tokens::{Token, tokenize};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Of one value, once its variables are in place. A handful of lines can ask for more than all the memory there is.
const MAX_VALUE: usize = 1 << 20;
/// Of variables that use others.
const MAX_DEPTH: u32 = 100;

/// How much text can still be made in this update.
pub(crate) struct Budget(pub Cell<usize>);

impl Budget {
    pub const FULL: usize = 64 << 20;
    fn spend(&self, n: usize) -> Option<()> {
        let left = self.0.get().checked_sub(n);
        self.0.set(left.unwrap_or(0));
        left.map(|_| ())
    }
}

pub(crate) type Registered = HashMap<Atom, Arc<PropertyRule>>;

enum State {
    Resolving,
    Done(Option<Arc<str>>),
}

struct Resolver<'a> {
    declared: &'a BTreeMap<Arc<str>, (Declared, bool)>,
    parent: &'a CustomProperties,
    registered: &'a Registered,
    cx: &'a Context<'a>,
    budget: &'a Budget,
    states: HashMap<Arc<str>, State>,
    /// Those that are being resolved now, and which of them are part of a circle.
    stack: Vec<(Arc<str>, bool)>,
}

/// The value of all the custom properties of an element. In `declared`, with whether it has been reverted until there
/// was nothing left.
pub(crate) fn resolve_custom(
    declared: &BTreeMap<Arc<str>, (Declared, bool)>,
    parent: &Arc<CustomProperties>,
    registered: &Registered,
    cx: &Context,
    budget: &Budget,
) -> Arc<CustomProperties> {
    let mut r = Resolver {
        declared,
        parent,
        registered,
        cx,
        budget,
        states: HashMap::new(),
        stack: vec![],
    };
    for name in declared.keys() {
        r.get(name, 0);
    }
    let mut changes = vec![];
    for (name, state) in r.states {
        if let State::Done(v) = state
            && declared.contains_key(&name)
            && parent.get(&name) != v.as_deref()
        {
            changes.push((name, v));
        }
    }
    // What is registered as not inherited does not come from the parent.
    for (name, rule) in registered {
        if !rule.inherits
            && !declared.contains_key(name)
            && parent.get(name) != rule.initial.as_deref()
        {
            changes.push((name.clone(), rule.initial.clone()));
        }
    }
    if changes.is_empty() {
        return parent.clone();
    }
    let mut out = CustomProperties::clone(parent);
    for (name, v) in changes {
        match v {
            Some(v) => out.values.insert(name, v),
            None => out.values.remove(&name),
        };
    }
    Arc::new(out)
}

impl Resolver<'_> {
    fn get(&mut self, name: &str, depth: u32) -> Option<Arc<str>> {
        match self.states.get(name) {
            Some(State::Done(v)) => return v.clone(),
            Some(State::Resolving) => {
                // All those from there to here need each other.
                for (n, circle) in self.stack.iter_mut().rev() {
                    *circle = true;
                    if **n == *name {
                        break;
                    }
                }
                return None;
            }
            None => {}
        }
        let rule = self.registered.get(name).cloned();
        let initial = || rule.as_ref().and_then(|r| r.initial.clone());
        let inherits = rule.as_ref().is_none_or(|r| r.inherits);
        let inherited = || {
            if inherits {
                self.parent.values.get(name).cloned().or_else(initial)
            } else {
                initial()
            }
        };
        let Some((key, (declared, _))) = self.declared.get_key_value(name) else {
            return inherited();
        };
        let value = match declared {
            Declared::Wide(Wide::Initial) => initial(),
            Declared::Wide(Wide::Inherit) => self.parent.values.get(name).cloned().or_else(initial),
            Declared::Wide(_) => inherited(),
            Declared::Custom(text, false) => self
                .check(rule.as_deref(), text.clone())
                .or_else(inherited_or(&rule, self.parent, name)),
            Declared::Custom(text, true) => {
                if depth > MAX_DEPTH {
                    return None;
                }
                self.states.insert(key.clone(), State::Resolving);
                self.stack.push((key.clone(), false));
                let mut out = String::new();
                let ok = self.substitute(text, &mut out, depth + 1);
                let circle = self.stack.pop().is_some_and(|s| s.1);
                if ok.is_some() && !circle {
                    self.check(rule.as_deref(), out.trim().into())
                        .or_else(inherited_or(&rule, self.parent, name))
                } else if rule.is_some() {
                    inherited()
                } else {
                    None
                }
            }
            _ => None,
        };
        self.states.insert(key.clone(), State::Done(value.clone()));
        value
    }

    fn check(&self, rule: Option<&PropertyRule>, text: Arc<str>) -> Option<Arc<str>> {
        match rule.and_then(|r| r.syntax.as_ref()) {
            Some(s) => s.check(&text, Some(self.cx)).map(Arc::from),
            None => Some(text),
        }
    }

    fn substitute(&mut self, text: &str, out: &mut String, depth: u32) -> Option<()> {
        let budget = self.budget;
        substitute(text, out, budget, depth, &mut |name, depth| {
            self.get(name, depth)
        })
    }
}

/// What a registered one is worth when what was written does not fit in its syntax.
fn inherited_or<'a>(
    rule: &'a Option<Arc<PropertyRule>>,
    parent: &'a CustomProperties,
    name: &'a str,
) -> impl FnOnce() -> Option<Arc<str>> + 'a {
    move || {
        let rule = rule.as_ref()?;
        let from_parent = if rule.inherits {
            parent.values.get(name).cloned()
        } else {
            None
        };
        from_parent.or_else(|| rule.initial.clone())
    }
}

/// Copies `text` to `out` with its `var()` and `env()` in place. `None` if some of them has no value.
fn substitute(
    text: &str,
    out: &mut String,
    budget: &Budget,
    depth: u32,
    get: &mut dyn FnMut(&str, u32) -> Option<Arc<str>>,
) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    let tokens = tokenize(text);
    let mut p = Parser::new(text, &tokens, Options::default());
    let start = |n: usize| tokens.get(n).map_or(text.len(), |t| t.start as usize);
    let mut copied = 0;
    // What goes next to what was put cannot stick to it and make another token.
    let glue = |out: &mut String, next: &str| {
        let sticks = |c: char| {
            c.is_alphanumeric()
                || matches!(
                    c,
                    '-' | '_' | '%' | '#' | '@' | '.' | '+' | '\\' | '/' | '*' | '('
                )
        };
        if out.ends_with(sticks) && next.starts_with(|c| sticks(c) || !c.is_ascii()) {
            out.push_str("/**/");
        }
    };
    while let Some(t) = p.raw() {
        let Token::Function(name) = t else { continue };
        let is_var = name.eq_ignore_ascii_case("var");
        if !is_var && !name.eq_ignore_ascii_case("env") {
            continue;
        }
        let before = &text[copied..start(p.at - 1)];
        budget.spend(before.len() + 16)?;
        glue(out, before);
        out.push_str(before);
        let mut inner = p.inside();
        copied = start(p.at);
        let name = if is_var && inner.peek() == Some(&Token::Brace) {
            inner.next();
            let mut block = inner.inside();
            block.any_ident().filter(|_| block.at_end())?
        } else {
            inner.any_ident()?
        };
        if !(inner.at_end() || !is_var || inner.peek() == Some(&Token::Comma)) {
            return None;
        }
        while inner.integer(0).is_some() {}
        let value = if is_var {
            get(name, depth)
        } else {
            // There is nothing that covers the corners of the window.
            let safe = [
                "safe-area-inset-top",
                "safe-area-inset-right",
                "safe-area-inset-bottom",
                "safe-area-inset-left",
            ];
            safe.contains(&name).then(|| "0px".into())
        };
        match value {
            Some(v) => {
                budget.spend(v.len())?;
                glue(out, &v);
                out.push_str(&v);
            }
            None => {
                inner.comma().then_some(())?;
                let fallback = without_braces(inner.rest());
                let mut value = String::new();
                substitute(fallback, &mut value, budget, depth + 1, get)?;
                glue(out, &value);
                out.push_str(&value);
            }
        }
        if out.len() > MAX_VALUE {
            return None;
        }
    }
    let rest = &text[copied..];
    budget.spend(rest.len())?;
    glue(out, rest);
    out.push_str(rest);
    Some(())
}

/// `{a, b}` is `a, b`.
fn without_braces(text: &str) -> &str {
    let t = text.trim();
    let Some(inside) = t.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
        return text;
    };
    // Only if they are the two ends of the same block.
    let tokens = tokenize(t);
    let mut p = Parser::new(t, &tokens, Options::default());
    p.skip();
    if p.at_end() { inside } else { text }
}

/// For the other properties: all the custom ones have their value already.
pub(crate) fn put_values(text: &str, custom: &CustomProperties, budget: &Budget) -> Option<String> {
    let mut out = String::new();
    substitute(text, &mut out, budget, 0, &mut |name, _| {
        custom.values.get(name).cloned()
    })?;
    Some(out)
}
