//! Form fields: what they say and how they are drawn.
use crate::{Resources, flow::Flow};
use lb_dom::{Document, NodeId};

/// The arrow of a `<select>`, with its space.
pub const ARROW: f32 = 20.0;

pub struct Choice {
    pub text: String,
    pub selected: bool,
    pub group: bool,
    pub disabled: bool,
}

pub fn kind(d: &Document, n: NodeId) -> String {
    d.element(n)
        .and_then(|e| e.attribute("type"))
        .unwrap_or("text")
        .to_ascii_lowercase()
}

/// The text of the `<input>` that are buttons.
pub fn button_label(e: &Flow, n: NodeId) -> Option<String> {
    let own = e.document.element(n)?.attribute("value").map(str::to_owned);
    match kind(e.document, n).as_str() {
        "submit" => Some(own.unwrap_or_else(|| "Enviar".into())),
        "reset" => Some(own.unwrap_or_else(|| "Restablecer".into())),
        "button" => Some(own.unwrap_or_default()),
        _ => None,
    }
}

pub fn options(e: &Flow, select: NodeId) -> Vec<Choice> {
    choices(e.document, e.resources, select)
}

pub fn choices(d: &Document, r: &dyn Resources, select: NodeId) -> Vec<Choice> {
    let mut out: Vec<Choice> = vec![];
    for n in d.subtree(select).skip(1) {
        let Some(e) = d.element(n) else { continue };
        let group = e.name == "optgroup";
        if !group && e.name != "option" {
            continue;
        }
        let inside = d
            .parent(n)
            .and_then(|p| d.element(p))
            .is_some_and(|p| p.name == "optgroup");
        let text = match e.attribute("label") {
            Some(l) if !l.is_empty() || group => l.to_owned(),
            _ if group => String::new(),
            _ => d
                .text(n)
                .split_ascii_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        };
        out.push(Choice {
            text: if inside {
                format!("\u{2003}{text}")
            } else {
                text
            },
            selected: !group
                && r.checked(n)
                    .unwrap_or_else(|| e.attribute("selected").is_some()),
            group,
            disabled: e.attribute("disabled").is_some(),
        });
    }
    out
}

pub fn visible_rows(e: &Flow, n: NodeId) -> usize {
    let Some(el) = e.document.element(n) else {
        return 1;
    };
    let many = el.attribute("multiple").is_some();
    el.attribute("size")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|v| *v > 0)
        .unwrap_or(if many { 4 } else { 1 })
        .min(100)
}

/// What a field shows, already shaped.
pub struct Field {
    pub node: Option<NodeId>,
}

impl Field {
    pub fn draw(
        &self,
        out: &mut Vec<lb_gfx::Item>,
        s: &lb_css::ComputedStyle,
        area: lb_gfx::Rect,
        e: &crate::background::Edged,
        marks: Option<&crate::Marks>,
    ) {
        let _ = (out, s, area, e, marks, self.node);
    }
}

pub fn field(e: &Flow, id: crate::tree::BoxId, kind: crate::tree::Replaced) -> Option<Field> {
    let _ = kind;
    Some(Field {
        node: e.get(id).node,
    })
}
