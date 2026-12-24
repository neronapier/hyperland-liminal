//! Attributes that say how something looks, from before there were styles (HTML, section 15).
use crate::declaration::{Declaration, Declarations, declare};
use crate::engine::Environment;
use crate::media::picture_source;
use crate::parser::{Options, Parser};
use crate::tokens::{preprocess, tokenize, write_string};
use lb_dom::{Document, Element, Namespace, NodeId};
use std::fmt::Write;

/// The attributes of a drawing that are also properties.
const DRAWING: &[&str] = &[
    "alignment-baseline",
    "baseline-shift",
    "clip-path",
    "clip-rule",
    "color",
    "color-interpolation",
    "cursor",
    "cx",
    "cy",
    "d",
    "direction",
    "display",
    "dominant-baseline",
    "fill",
    "fill-opacity",
    "fill-rule",
    "filter",
    "flood-color",
    "flood-opacity",
    "font-family",
    "font-size",
    "font-size-adjust",
    "font-stretch",
    "font-style",
    "font-variant",
    "font-weight",
    "height",
    "image-rendering",
    "letter-spacing",
    "lighting-color",
    "marker-end",
    "marker-mid",
    "marker-start",
    "mask",
    "mask-type",
    "opacity",
    "overflow",
    "paint-order",
    "pointer-events",
    "r",
    "rx",
    "ry",
    "shape-rendering",
    "stop-color",
    "stop-opacity",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
    "text-anchor",
    "text-decoration",
    "text-overflow",
    "text-rendering",
    "transform",
    "transform-origin",
    "unicode-bidi",
    "vector-effect",
    "visibility",
    "white-space",
    "width",
    "word-spacing",
    "writing-mode",
    "x",
    "y",
];

/// What the attributes of an element mean, as text that can be compared: many elements have the same.
pub(crate) fn text(
    document: &Document,
    id: NodeId,
    e: &Element,
    environment: &Environment,
) -> String {
    let mut out = String::new();
    match e.namespace {
        Namespace::Html => html(document, id, e, environment, &mut out),
        Namespace::Svg => {
            for a in &e.attributes {
                let name = a.name.to_ascii_lowercase();
                let geometry = matches!(
                    &*name,
                    "x" | "y" | "width" | "height" | "cx" | "cy" | "r" | "rx" | "ry" | "d"
                );
                let fits = match &*name {
                    "x" | "y" | "width" | "height" => {
                        matches!(
                            &*e.name,
                            "svg" | "rect" | "image" | "foreignObject" | "use" | "symbol"
                        )
                    }
                    "cx" | "cy" | "r" => matches!(&*e.name, "circle" | "ellipse"),
                    "rx" | "ry" => matches!(&*e.name, "rect" | "ellipse"),
                    "d" => e.name == "path",
                    _ => true,
                };
                if fits && DRAWING.contains(&&*name) && (!geometry || !a.value.is_empty()) {
                    // These two never appear inside of an attribute read from a page.
                    let _ = write!(out, "{name}\u{1}{}\u{2}", a.value);
                }
            }
        }
        Namespace::MathMl => {}
    }
    out
}

pub(crate) fn read(text: &str, quirks: bool) -> Declarations {
    if !text.contains('\u{2}') {
        return Declarations::parse_with(text, quirks);
    }
    let mut read: Vec<Declaration> = vec![];
    for one in text.split_terminator('\u{2}') {
        let Some((name, value)) = one.split_once('\u{1}') else {
            continue;
        };
        let is_path = name == "d";
        let mut quoted = String::new();
        if is_path {
            quoted.push_str("path(");
            write_string(value, &mut quoted);
            quoted.push(')');
        }
        let value = preprocess(if is_path { &quoted } else { value });
        let tokens = tokenize(&value);
        let p = Parser::new(
            &value,
            &tokens,
            Options {
                svg: true,
                ..Default::default()
            },
        );
        declare(name, p, false, &mut read);
    }
    let mut out = Declarations::default();
    out.extend(read);
    out
}

/// A number, or a percentage, as HTML reads them: whatever goes after is ignored.
fn dimension(text: &str) -> Option<String> {
    let t = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0c']);
    let t = t.strip_prefix('+').unwrap_or(t);
    let mut end = 0;
    let mut dot = false;
    for c in t.chars() {
        match c {
            '0'..='9' => {}
            '.' if !dot && end > 0 => dot = true,
            _ => break,
        }
        end += 1;
    }
    let v: f32 = t[..end].parse().ok()?;
    let unit = if t[end..].starts_with('%') { "%" } else { "px" };
    Some(format!("{v}{unit}"))
}

fn positive_dimension(text: &str) -> Option<String> {
    dimension(text).filter(|d| {
        d.trim_end_matches(['%', 'p', 'x'])
            .parse::<f32>()
            .is_ok_and(|v| v > 0.0)
    })
}

fn integer(text: &str) -> Option<i32> {
    let t = text.trim_start();
    let (sign, t) = match t.strip_prefix('-') {
        Some(t) => (-1, t),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let end = t.bytes().take_while(u8::is_ascii_digit).count();
    t[..end].parse::<i32>().ok().map(|v| v * sign)
}

/// `bgcolor` and the like accept anything.
fn color(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if t.bytes().all(|b| b.is_ascii_alphabetic())
        && let Some([r, g, b]) = crate::color_syntax::named(&t.to_ascii_lowercase())
    {
        return Some(format!("#{r:02x}{g:02x}{b:02x}"));
    }
    let hex = |c: char| c.is_ascii_hexdigit();
    if let Some(h) = t.strip_prefix('#')
        && h.len() == 3
        && h.chars().all(hex)
    {
        return Some(format!("#{h}"));
    }
    // Beyond the basic plane each one counts as two.
    let mut all: Vec<char> = t
        .chars()
        .take(128)
        .flat_map(|c| [c].repeat(c.len_utf16()))
        .take(128)
        .collect();
    if all[0] == '#' {
        all.remove(0);
    }
    for c in &mut all {
        if !hex(*c) {
            *c = '0';
        }
    }
    while all.is_empty() || !all.len().is_multiple_of(3) {
        all.push('0');
    }
    let third = all.len() / 3;
    let mut parts: Vec<&[char]> = all.chunks(third).collect();
    if third > 8 {
        parts.iter_mut().for_each(|p| *p = &p[third - 8..]);
    }
    while parts[0].len() > 2 && parts.iter().all(|p| p[0] == '0') {
        parts.iter_mut().for_each(|p| *p = &p[1..]);
    }
    let two = |p: &[char]| {
        let s: String = p.iter().take(2).collect();
        if s.len() == 1 { format!("0{s}") } else { s }
    };
    Some(format!(
        "#{}{}{}",
        two(parts[0]),
        two(parts[1]),
        two(parts[2])
    ))
}

fn html(d: &Document, id: NodeId, e: &Element, environment: &Environment, out: &mut String) {
    // Most elements have nothing of this, and there are many.
    let tag = e.name.as_str();
    // These ones, for what their table says.
    let cell = matches!(tag, "td" | "th" | "thead" | "tbody" | "tfoot" | "colgroup");
    if e.attributes.is_empty() && !cell && tag != "li" {
        return;
    }
    let get = |a: &str| e.attribute(a);
    let is = |a: &str, v: &str| get(a).is_some_and(|x| x.trim().eq_ignore_ascii_case(v));
    let mut put = |name: &str, value: &str| {
        let _ = write!(out, "{name}:{value};");
    };
    // The size of an image is that of the source its `<picture>` has chosen, if it says it.
    let source = (tag == "img")
        .then(|| picture_source(d, id, environment))
        .flatten()
        .and_then(|s| d.element(s))
        .filter(|s| s.attribute("width").is_some() || s.attribute("height").is_some());
    let sizes = source.unwrap_or(e);
    let measure = |a: &str| {
        if matches!(a, "width" | "height") {
            sizes
        } else {
            e
        }
        .attribute(a)
    };
    let mut size = |a: &str, name: &str, positive: bool| {
        if let Some(v) = measure(a).and_then(|v| {
            if positive {
                positive_dimension(v)
            } else {
                dimension(v)
            }
        }) {
            put(name, &v);
        }
    };
    match tag {
        "table" => {
            size("width", "width", true);
            size("height", "height", false);
            size("cellspacing", "border-spacing", false);
        }
        "td" | "th" => {
            size("width", "width", true);
            size("height", "height", true);
        }
        "tr" | "thead" | "tbody" | "tfoot" => size("height", "height", false),
        "col" | "colgroup" => size("width", "width", false),
        "img" | "iframe" | "video" | "embed" | "object" | "marquee" | "canvas" | "input" => {
            let sized = match tag {
                "canvas" => false,
                "input" => is("type", "image"),
                _ => true,
            };
            if sized {
                size("width", "width", false);
                size("height", "height", false);
            }
            if sized && tag != "video" && tag != "iframe" {
                size("hspace", "margin-inline", false);
                size("vspace", "margin-block", false);
            }
        }
        "hr" => size("width", "width", false),
        _ => {}
    }
    let number = |a: &str| get(a).and_then(integer);
    let align = get("align").map(|a| a.trim().to_ascii_lowercase());
    let align = align.as_deref().unwrap_or("");
    let ratio = |put: &mut dyn FnMut(&str, &str)| {
        let of = |a: &str| {
            measure(a)
                .and_then(dimension)
                .and_then(|v| v.strip_suffix("px")?.parse::<f32>().ok())
        };
        if let (Some(w), Some(h)) = (of("width"), of("height"))
            && w > 0.0
            && h > 0.0
        {
            put("aspect-ratio", &format!("auto {w} / {h}"));
        }
    };
    let text_align = |put: &mut dyn FnMut(&str, &str)| match align {
        "left" => put("text-align", "-webkit-left"),
        "right" => put("text-align", "-webkit-right"),
        "center" | "middle" => put("text-align", "-webkit-center"),
        "justify" => put("text-align", "justify"),
        _ => {}
    };
    match tag {
        "body" => {
            for (a, name) in [
                ("marginheight", "margin-block"),
                ("topmargin", "margin-block-start"),
                ("bottommargin", "margin-block-end"),
                ("marginwidth", "margin-inline"),
                ("leftmargin", "margin-inline-start"),
                ("rightmargin", "margin-inline-end"),
            ] {
                if let Some(v) = number(a).filter(|v| *v >= 0) {
                    put(name, &format!("{v}px"));
                }
            }
            if let Some(c) = get("text").and_then(color) {
                put("color", &c);
            }
        }
        "table" => {
            match align {
                "left" | "right" => put("float", align),
                "center" => put("margin-inline", "auto"),
                _ => {}
            }
            if get("rules").is_some() {
                put("border-collapse", "collapse");
                put("border-style", "hidden");
            }
            if get("frame").is_some() {
                put("border-width", "1px");
            }
            if let Some(b) = get("border") {
                let v = integer(b).unwrap_or(1).max(0);
                put("border-width", &format!("{v}px"));
                if v > 0 {
                    put("border-style", "outset");
                    put("border-color", "gray");
                }
            }
            if let Some(c) = get("bordercolor").and_then(color) {
                put("border-color", &c);
            }
            match get("frame").map(str::to_ascii_lowercase).as_deref() {
                Some("void") => put("border-style", "hidden"),
                Some("above") => put("border-style", "outset hidden hidden"),
                Some("below") => put("border-style", "hidden hidden outset"),
                Some("hsides") => put("border-style", "outset hidden"),
                Some("vsides") => put("border-style", "hidden outset"),
                Some("lhs") => put("border-style", "hidden hidden hidden outset"),
                Some("rhs") => put("border-style", "hidden outset hidden hidden"),
                Some("box" | "border") => put("border-style", "outset"),
                _ => {}
            }
        }
        "thead" | "tbody" | "tfoot" | "colgroup" => {
            let table = d.parent(id).and_then(|p| d.element(p));
            let groups = table
                .filter(|t| t.name == "table")
                .and_then(|t| t.attribute("rules"))
                .is_some_and(|r| r.eq_ignore_ascii_case("groups"));
            if groups && tag == "colgroup" {
                put("border-inline", "1px solid");
            } else if groups {
                put("border-block", "1px solid");
            }
        }
        "td" | "th" => {
            // The table says things about its cells.
            let table = d
                .ancestors(id)
                .take(4)
                .find_map(|a| d.element(a).filter(|e| e.name == "table"));
            if let Some(t) = table {
                if let Some(v) = t.attribute("cellpadding").and_then(dimension) {
                    put("padding", &v);
                }
                let rules = t.attribute("rules").map(str::to_ascii_lowercase);
                match rules.as_deref() {
                    Some("rows") => put("border-block", "1px solid"),
                    Some("cols") => put("border-inline", "1px solid"),
                    Some("all") => put("border", "1px solid"),
                    Some("none" | "groups") => {}
                    _ if t.attribute("border").is_some_and(|b| integer(b) != Some(0)) => {
                        put("border", "1px inset gray");
                    }
                    _ => {}
                }
            }
            if get("nowrap").is_some() {
                put("text-wrap-mode", "nowrap");
            }
        }
        "img" | "iframe" | "embed" | "object" | "input" | "video" | "canvas" => {
            match align {
                "left" | "right" => put("float", align),
                "top" | "middle" | "bottom" | "baseline" if tag != "video" => {
                    put(
                        "vertical-align",
                        if align == "bottom" { "baseline" } else { align },
                    );
                }
                "center" | "absmiddle" => put("vertical-align", "middle"),
                "texttop" => put("vertical-align", "text-top"),
                "absbottom" => put("vertical-align", "bottom"),
                _ => {}
            }
            if let ("img" | "object" | "input", Some(b)) =
                (tag, number("border").filter(|b| *b > 0))
            {
                put("border", &format!("{b}px solid"));
            }
            if tag == "iframe" && get("frameborder").is_some_and(|f| integer(f).unwrap_or(0) == 0) {
                put("border-width", "0");
            }
            if matches!(tag, "img" | "video" | "canvas") || (tag == "input" && is("type", "image"))
            {
                ratio(&mut put);
            }
        }
        "hr" => {
            match align {
                "left" => put("margin-inline", "0 auto"),
                "right" => put("margin-inline", "auto 0"),
                "center" => put("margin-inline", "auto"),
                _ => {}
            }
            if get("color").is_some() || get("noshade").is_some() {
                put("border-style", "solid");
            }
            if let Some(c) = get("color").and_then(color) {
                put("color", &c);
            }
            match number("size") {
                Some(n @ ..=1) if n >= 0 => put("border-bottom-width", "0"),
                Some(n) if n > 1 && (get("color").is_some() || get("noshade").is_some()) => {
                    put("border-width", &format!("{}px", n as f32 / 2.0));
                }
                Some(n) if n > 1 => put("height", &format!("{}px", n - 2)),
                _ => {}
            }
        }
        "font" => {
            if let Some(c) = get("color").and_then(color) {
                put("color", &c);
            }
            if let Some(f) = get("face") {
                // As it is: if it is not a list of families, it does not count.
                let clean: String = f
                    .chars()
                    .filter(|c| !matches!(c, ';' | '{' | '}' | '!' | '\\'))
                    .collect();
                put("font-family", &clean);
            }
            if let Some(s) = get("size") {
                let s = s.trim();
                let n = integer(s).map(|n| {
                    if s.starts_with(['+', '-']) {
                        n.saturating_add(3)
                    } else {
                        n
                    }
                });
                if let Some(n) = n {
                    let names = [
                        "x-small",
                        "small",
                        "medium",
                        "large",
                        "x-large",
                        "xx-large",
                        "xxx-large",
                    ];
                    put("font-size", names[(n.clamp(1, 7) - 1) as usize]);
                }
            }
        }
        "br" => match get("clear").map(str::to_ascii_lowercase).as_deref() {
            Some(c @ ("left" | "right")) => put("clear", c),
            Some("all" | "both") => put("clear", "both"),
            _ => {}
        },
        "caption" if align == "bottom" => put("caption-side", "bottom"),
        "ol" | "ul" | "li" => {
            // Here upper and lower case are not the same.
            let kind = match get("type").unwrap_or("") {
                "1" => "decimal",
                "a" => "lower-alpha",
                "A" => "upper-alpha",
                "i" => "lower-roman",
                "I" => "upper-roman",
                t if tag != "ol" && t.eq_ignore_ascii_case("disc") => "disc",
                t if tag != "ol" && t.eq_ignore_ascii_case("circle") => "circle",
                t if tag != "ol" && t.eq_ignore_ascii_case("square") => "square",
                t if tag != "ol" && t.eq_ignore_ascii_case("none") => "none",
                _ => "",
            };
            if !kind.is_empty() {
                put("list-style-type", kind);
            }
            if tag == "ol" {
                let start = number("start");
                if get("reversed").is_some() {
                    match start {
                        Some(n) => put(
                            "counter-reset",
                            &format!("reversed(list-item) {}", n.saturating_add(1)),
                        ),
                        None => put("counter-reset", "reversed(list-item)"),
                    }
                } else if let Some(n) = start {
                    put(
                        "counter-reset",
                        &format!("list-item {}", n.saturating_sub(1)),
                    );
                }
            }
            if let ("li", Some(n)) = (tag, number("value")) {
                put("counter-set", &format!("list-item {n}"));
            }
        }
        "pre" if get("wrap").is_some() => put("white-space", "pre-wrap"),
        "textarea" if is("wrap", "off") => put("white-space", "pre"),
        "div" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => text_align(&mut put),
        _ => {}
    }
    if matches!(
        tag,
        "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "col" | "colgroup"
    ) {
        text_align(&mut put);
        if let Some(v @ ("top" | "middle" | "bottom" | "baseline")) =
            get("valign").map(str::to_ascii_lowercase).as_deref()
        {
            put("vertical-align", v)
        }
    }
    if matches!(
        tag,
        "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "marquee"
    ) {
        if let Some(c) = get("bgcolor").and_then(color) {
            put("background-color", &c);
        }
        if let Some(b) = get("background").filter(|b| !b.trim().is_empty() && tag != "marquee") {
            let mut url = String::from("url(");
            write_string(b.trim(), &mut url);
            url.push(')');
            put("background-image", &url);
        }
    }
}
