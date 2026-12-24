//! What is selected, as HTML for other programs: only what is seen, without scripts nor anything else of the page.
use crate::state::{State, attribute, tag};
use lb_css::ComputedStyle;
use lb_dom::{NodeData, NodeId};
use lb_html::escape;
use std::collections::HashMap;

/// Beyond this it is copied as plain text.
const MAX: usize = 8 << 20;
/// Those that mean the same anywhere. The rest are only a box or a piece of a line.
const KNOWN: &str = "a abbr address article aside b bdi bdo big blockquote br caption cite code col colgroup dd del \
    details dfn div dl dt em figcaption figure footer h1 h2 h3 h4 h5 h6 header hr i img ins kbd li main mark nav ol p \
    pre q rp rt ruby s samp section small span strike strong sub summary sup table tbody td tfoot th thead time tr tt \
    u ul var wbr";
const DROPPED: &str = "audio button canvas datalist embed frame frameset head iframe input link meta meter noscript \
    object option progress script select style svg template textarea title video";
const EMPTY: &str = "br col hr img wbr";
const TABLES: &str = "table thead tbody tfoot tr colgroup ul ol";
/// What the pieces of a line take from those they are in.
const LINE: &str = "a abbr b big cite code del dfn em font i ins kbd mark s samp small span strike strong sub sup tt u var";
/// What is written of each style, when it is not that of the element around.
const STYLES: [&str; 8] = [
    "color",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "text-align",
    "text-transform",
    "white-space",
];
/// These are not inherited.
const OWN: [(&str, &str); 2] = [
    ("background-color", "rgba(0, 0, 0, 0)"),
    ("text-decoration-line", "none"),
];

fn among(all: &str, name: &str) -> bool {
    all.split_ascii_whitespace().any(|x| x == name)
}

/// If the element already says it by itself.
fn implied(name: &str, style: &str) -> bool {
    match style {
        "font-weight" => among("b strong th h1 h2 h3 h4 h5 h6", name),
        "font-size" => among("h1 h2 h3 h4 h5 h6 small big sub sup", name),
        "font-style" => among("i em cite var dfn address", name),
        "font-family" => among("code pre kbd samp tt", name),
        "white-space" => name == "pre",
        "color" => name == "a",
        "text-decoration-line" => among("a u s del ins strike", name),
        "background-color" => name == "mark",
        "text-align" => name == "th",
        _ => false,
    }
}

struct Open {
    /// Where the subtree ends, in document order.
    until: usize,
    /// Where it starts to be written, and where its content does.
    at: usize,
    inside: usize,
    /// Nothing, if only its content is written.
    name: String,
    values: [String; STYLES.len()],
}

fn values(style: Option<&ComputedStyle>) -> [String; STYLES.len()] {
    STYLES.map(|p| style.and_then(|s| s.property(p)).unwrap_or_default())
}

impl State {
    /// `None` if there is nothing, or if it is only text, as in a field.
    pub fn selected_html(&mut self) -> Option<String> {
        self.relayout();
        let (a, b) = self.shown_selection()?;
        let seen = self.layout.selected_nodes(a, b);
        if seen.is_empty() {
            return None;
        }
        let d = &self.doc;
        let (a, b) = self.sorted_selection()?;
        let up = |n: NodeId| std::iter::once(n).chain(d.ancestors(n));
        let others: Vec<NodeId> = up(b.node).collect();
        let mut top = up(a.node).find(|n| others.contains(n))?;
        // Pieces of a table or of a list are nothing without it.
        while d.element(top).is_none() || among(TABLES, tag(d, top)) || among(LINE, tag(d, top)) {
            top = match d.parent(top) {
                Some(p) if d.element(p).is_some() => p,
                _ => break,
            };
        }
        let all: Vec<NodeId> = d.subtree(top).collect();
        let place: HashMap<NodeId, usize> = all.iter().enumerate().map(|(i, n)| (*n, i)).collect();
        // Where each subtree ends: that of the last child, from the end to the start.
        let mut ends: Vec<usize> = (1..=all.len()).collect();
        for i in (0..all.len()).rev() {
            if let Some(c) = d.last_child(all[i]).and_then(|c| place.get(&c)) {
                ends[i] = ends[*c];
            }
        }
        let order = |p: lb_layout::TextPosition| -> Option<usize> {
            let i = *place.get(&p.node)?;
            if matches!(d.node(p.node).data, NodeData::Text(_)) {
                return Some(i);
            }
            let child = d.children(p.node).nth(p.offset);
            Some(
                child
                    .and_then(|c| place.get(&c).copied())
                    .unwrap_or(ends[i]),
            )
        };
        let (from, mut to) = (order(a)?, order(b)?);
        if matches!(d.node(b.node).data, NodeData::Text(_)) {
            to += 1;
        }

        let styles = self.engine.styles();
        let base = values(self.body().and_then(|n| styles.get(n)).map(|s| &**s));
        let mut out = String::from("<meta charset=\"utf-8\">");
        let mut open: Vec<Open> = vec![];
        let mut i = 0;
        while i <= all.len() {
            while let Some(o) = open.pop_if(|o| i >= o.until || i >= to) {
                // What has nothing inside, because it was not selected, is not left empty.
                if out.len() == o.inside && !among("td th", &o.name) {
                    out.truncate(o.at);
                } else if !o.name.is_empty() {
                    out.push_str(&format!("</{}>", o.name));
                }
            }
            if i >= to.min(all.len()) || out.len() > MAX {
                break;
            }
            let (n, until) = (all[i], ends[i]);
            if until <= from {
                i = until;
                continue;
            }
            i += 1;
            let name = tag(d, n);
            if let NodeData::Text(t) = &d.node(n).data {
                let start = if n == a.node { a.offset } else { 0 };
                let end = if n == b.node { b.offset } else { t.len() };
                let blank = t.trim_ascii().is_empty();
                if seen.contains(&n) {
                    escape(t.get(start..end)?, false, &mut out);
                } else if blank
                    && start < end
                    && !d.parent(n).is_some_and(|p| among(TABLES, tag(d, p)))
                {
                    out.push(' ');
                }
                continue;
            }
            if d.element(n).is_none() {
                continue;
            }
            let style = styles.get(n).map(|s| &**s);
            let display = style
                .and_then(|s| s.property("display"))
                .unwrap_or("none".into());
            if among(DROPPED, name) || display == "none" {
                i = until;
                continue;
            }
            let line = display.starts_with("inline") || display == "contents";
            let around = open.last().map_or(&base, |o| &o.values);
            let mut mine = values(style);
            let mut css = String::new();
            for (k, p) in STYLES.iter().enumerate() {
                if mine[k] != around[k] && !(line && *p == "text-align") {
                    if !implied(name, p) {
                        css.push_str(&format!("{p}: {}; ", mine[k]));
                    }
                } else {
                    mine[k].clone_from(&around[k]);
                }
            }
            // On a color of its own, a letter needs its own too.
            let painted = style
                .and_then(|s| s.property(OWN[0].0))
                .is_some_and(|v| v != OWN[0].1);
            if painted && n != top && !css.starts_with("color") {
                css.insert_str(0, &format!("color: {}; ", mine[0]));
            }
            for (p, none) in OWN {
                if let Some(v) = style.and_then(|s| s.property(p))
                    && v != none
                    && !implied(name, p)
                    && n != top
                {
                    let p = p.trim_end_matches("-line");
                    css.push_str(&format!("{p}: {v}; "));
                }
            }
            let known = among(KNOWN, name);
            let write = match (known, line) {
                _ if n == top && css.is_empty() && !among(TABLES, name) && !among(LINE, name) => "",
                // The one that has it all is not selected: only what it gives to the letters.
                _ if n == top && !among(TABLES, name) && !among(LINE, name) => "div",
                (true, _) if name != "span" || !css.is_empty() => name,
                (_, true) if css.is_empty() => "",
                (_, true) => "span",
                _ => "div",
            };
            let at = out.len();
            if !write.is_empty() {
                out.push('<');
                out.push_str(write);
                let mut put = |k: &str, v: &str| {
                    out.push_str(&format!(" {k}=\""));
                    escape(v, true, &mut out);
                    out.push('"');
                };
                if write == name {
                    let shown = match name {
                        "a" => &["href"][..],
                        "img" => &["src", "alt", "width", "height"],
                        "td" | "th" => &["colspan", "rowspan"],
                        "ol" => &["start", "type", "reversed"],
                        "li" => &["value"],
                        _ => &[],
                    };
                    for k in shown.iter().chain(&["dir", "lang", "title"]) {
                        let Some(v) = attribute(d, n, k) else {
                            continue;
                        };
                        if matches!(*k, "href" | "src") {
                            let good: &[&str] = if name == "a" {
                                &["http", "https", "mailto", "tel"]
                            } else {
                                &["http", "https"]
                            };
                            if let Some(u) = self.resolve(v).filter(|u| good.contains(&u.scheme()))
                            {
                                put(k, &u.to_string());
                            }
                        } else {
                            put(k, v);
                        }
                    }
                }
                if !css.is_empty() {
                    put("style", css.trim_end_matches("; "));
                }
                out.push('>');
            }
            if among(EMPTY, name) {
                i = until;
                continue;
            }
            open.push(Open {
                until,
                at,
                inside: out.len(),
                name: write.into(),
                values: mine,
            });
        }
        (out.len() <= MAX).then_some(out)
    }
}
