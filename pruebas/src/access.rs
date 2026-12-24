//! What a screen reader is told: every control that the keyboard can stop at has to have a name, and nobody has to hear an icon.
use crate::{stage::Stage, *};
use regex::Regex;
use std::collections::BTreeSet;
use zbus::{
    blocking::{Connection, connection},
    zvariant::{OwnedObjectPath, OwnedValue},
};

type Node = (String, OwnedObjectPath);

// Positions in the set of states of AT-SPI.
const FOCUSABLE: u32 = 11;
const SENSITIVE: u32 = 24;
const SHOWING: u32 = 25;
/// Windows, and containers that take the keyboard only to pass it on.
const NOT_CONTROLS: &[&str] = &[
    "frame",
    "window",
    "dialog",
    "application",
    "filler",
    "panel",
    "layered pane",
    "list",
    "table",
    "scroll pane",
    // It is moved with what it scrolls: the keyboard never stops on it.
    "scroll bar",
    "page tab list",
    "tree",
    // A text that can be selected, while it is empty.
    "label",
];

pub struct Reader {
    bus: Connection,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub role: String,
    pub name: String,
    pub description: String,
    pub focusable: bool,
    /// It is not greyed out.
    pub enabled: bool,
    pub depth: usize,
    /// The names of what it is in, for whoever has to look for it.
    pub inside: String,
    /// Where it is, and how big: left, top, width and height.
    pub place: (i32, i32, i32, i32),
    /// Which of the windows it is in: each one measures from its own corner.
    pub window: usize,
    node: Option<Node>,
}

impl Reader {
    pub fn new(s: &Stage) -> Res<Reader> {
        let fail = |e: zbus::Error| format!("accesibilidad: {e}");
        let session = connection::Builder::address(s.bus().as_str()).and_then(|b| b.build()).map_err(fail)?;
        let answer =
            session.call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &()).map_err(fail)?;
        let address: String = answer.body().deserialize().map_err(fail)?;
        let bus = connection::Builder::address(address.as_str()).and_then(|b| b.build()).map_err(fail)?;
        Ok(Reader { bus })
    }
    fn ask<T: serde::de::DeserializeOwned + zbus::zvariant::Type>(&self, n: &Node, method: &str) -> Option<T> {
        let answer = self.bus.call_method(Some(n.0.as_str()), &n.1, Some("org.a11y.atspi.Accessible"), method, &()).ok()?;
        answer.body().deserialize().ok()
    }
    fn text(&self, n: &Node, property: &str) -> String {
        let body = ("org.a11y.atspi.Accessible", property);
        let answer = self.bus.call_method(Some(n.0.as_str()), &n.1, Some("org.freedesktop.DBus.Properties"), "Get", &body);
        let value = answer.ok().and_then(|a| a.body().deserialize::<OwnedValue>().ok());
        value.and_then(|v| String::try_from(v).ok()).unwrap_or_default()
    }
    /// Presses a button the way a screen reader does.
    pub fn press(&self, i: &Item) -> Option<()> {
        let n = i.node.as_ref()?;
        let answer = self.bus.call_method(Some(n.0.as_str()), &n.1, Some("org.a11y.atspi.Action"), "DoAction", &(0i32,)).ok()?;
        answer.body().deserialize::<bool>().ok().filter(|done| *done).map(|_| ())
    }
    /// Everything that is on the screen now.
    pub fn items(&self) -> Vec<Item> {
        let mut all = vec![];
        let Ok(path) = OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root") else { return all };
        let root = ("org.a11y.atspi.Registry".to_string(), path);
        let mut count = 0;
        for program in self.ask::<Vec<Node>>(&root, "GetChildren").unwrap_or_default() {
            for window in self.ask::<Vec<Node>>(&program, "GetChildren").unwrap_or_default() {
                self.walk(&window, (count, 0), "", &mut all);
                count += 1;
            }
        }
        all
    }
    fn walk(&self, n: &Node, (window, depth): (usize, usize), inside: &str, all: &mut Vec<Item>) {
        let states: Vec<u32> = self.ask(n, "GetState").unwrap_or_default();
        let has = |s: u32| states.get((s / 32) as usize).is_some_and(|w| w & (1 << (s % 32)) != 0);
        if depth > 60 || (depth > 0 && !has(SHOWING)) {
            return;
        }
        let name = self.text(n, "Name");
        let role: String = self.ask(n, "GetRoleName").unwrap_or_default();
        let here = if name.is_empty() { inside.to_owned() } else { name.chars().take(40).collect() };
        let description = self.text(n, "Description");
        let place = self.bus.call_method(Some(n.0.as_str()), &n.1, Some("org.a11y.atspi.Component"), "GetExtents", &(1u32,));
        let place = place.ok().and_then(|a| a.body().deserialize::<((i32, i32, i32, i32),)>().ok()).unwrap_or_default().0;
        all.push(Item {
            role,
            name,
            description,
            focusable: has(FOCUSABLE),
            enabled: has(SENSITIVE),
            depth,
            inside: inside.into(),
            place,
            window,
            node: Some(n.clone()),
        });
        for child in self.ask::<Vec<Node>>(n, "GetChildren").unwrap_or_default() {
            self.walk(&child, (window, depth + 1), &here, all);
        }
    }
}

/// The controls that a screen reader could not say what they are.
pub fn mute(items: &[Item]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let Ok(icon) = Regex::new("^[a-z0-9]+(_[a-z0-9]+)+$") else { return vec![] };
    for i in items {
        let near = format!("dentro de «{}», en {:?}", i.inside, i.place);
        if icon.is_match(i.name.trim()) {
            seen.insert(format!("se leería el nombre del icono «{}» ({}) {near}", i.name, i.role));
        } else if i.role.contains("text") && !i.description.is_empty() {
            // Of a password Qt only gives the description, and that is what is heard
        } else if (i.focusable || i.role == "heading") && i.name.trim().is_empty() && !NOT_CONTROLS.contains(&i.role.as_str()) {
            seen.insert(format!("un control sin nombre ({}) {near}", i.role));
        }
    }
    seen.into_iter().collect()
}

/// The texts of one window that are written one on top of the other. What only touches at the edge is the space between lines.
pub fn piled(items: &[Item]) -> Vec<String> {
    let texts: Vec<_> = items.iter().filter(|i| i.role == "label" && !i.name.trim().is_empty()).collect();
    let over = |a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)| {
        let wide = (a.0 + a.2).min(b.0 + b.2) - a.0.max(b.0);
        let high = (a.1 + a.3).min(b.1 + b.3) - a.1.max(b.1);
        wide > 6 && high > 6
    };
    let short = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect::<String>();
    let mut seen = BTreeSet::new();
    for (n, a) in texts.iter().enumerate() {
        for b in &texts[n + 1..] {
            if a.window == b.window && a.name != b.name && over(a.place, b.place) {
                seen.insert(format!("«{}» y «{}»", short(&a.name), short(&b.name)));
            }
        }
    }
    seen.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_what_would_be_read_wrong() {
        let item = |role: &str, name: &str, focusable, depth| Item {
            role: role.into(),
            name: name.into(),
            description: String::new(),
            focusable,
            enabled: true,
            depth,
            inside: "Red".into(),
            place: (0, 0, 40, 40),
            window: 0,
            node: None,
        };
        let all = [
            item("frame", "", true, 0),
            item("button", "Conectar", true, 1),
            item("button", "", true, 1),
            item("label", "arrow_back", false, 2),
            item("label", "", false, 1),
        ];
        let bad = mute(&all);
        assert_eq!(bad.len(), 2, "{bad:?}");
        assert!(bad.iter().any(|b| b.contains("control sin nombre (button)")));
    }
}
