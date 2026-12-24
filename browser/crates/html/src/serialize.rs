//! From a node to its HTML.
use lb_dom::{Document, Namespace, NodeData, NodeId, ShadowMode};

#[derive(Clone, Copy, Debug, Default)]
pub struct SerializeOptions<'a> {
    /// With scripts, what is inside `<noscript>` is only text.
    pub scripting: bool,
    /// Also the shadow trees marked as serializable (`getHTML`).
    pub serializable_shadows: bool,
    /// And these ones, by their root.
    pub shadows: &'a [NodeId],
}

/// `innerHTML`: what is inside the node.
pub fn inner_html(doc: &Document, id: NodeId) -> String {
    serialize(doc, id, false, SerializeOptions::default())
}

/// `outerHTML`: the node and what is inside.
pub fn outer_html(doc: &Document, id: NodeId) -> String {
    serialize(doc, id, true, SerializeOptions::default())
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "basefont"
            | "bgsound"
            | "br"
            | "col"
            | "embed"
            | "frame"
            | "hr"
            | "img"
            | "input"
            | "keygen"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// The general form of the other two. `outer`: with the node itself.
pub fn serialize(doc: &Document, id: NodeId, outer: bool, options: SerializeOptions) -> String {
    enum Do {
        Node(NodeId),
        /// The children of the first, in order: this one and the ones after it.
        From(Option<NodeId>),
        /// The end tag of this element, or that of a shadow tree.
        Close(NodeId),
        CloseShadow,
    }
    let mut out = String::new();
    // Without recursion: a page can nest as deep as it wants.
    let mut pending = vec![Do::Node(id)];
    let mut first = !outer;
    while let Some(next) = pending.pop() {
        match next {
            Do::Close(n) => {
                if let Some(e) = doc.element(n) {
                    out.push_str("</");
                    out.push_str(&e.name);
                    out.push('>');
                }
            }
            Do::CloseShadow => out.push_str("</template>"),
            Do::From(None) => {}
            Do::From(Some(n)) => {
                pending.push(Do::From(doc.next_sibling(n)));
                pending.push(Do::Node(n));
            }
            Do::Node(n) => {
                let only_inside = std::mem::take(&mut first);
                let mut inside = n;
                match &doc.node(n).data {
                    NodeData::Element(e) => {
                        if !only_inside {
                            out.push('<');
                            out.push_str(&e.name);
                            for a in &e.attributes {
                                out.push(' ');
                                out.push_str(&a.name);
                                out.push_str("=\"");
                                escape(&a.value, true, &mut out);
                                out.push('"');
                            }
                            out.push('>');
                        }
                        if e.namespace == Namespace::Html && is_void(&e.name) {
                            continue;
                        }
                        if !only_inside {
                            pending.push(Do::Close(n));
                        }
                        inside = e.template.unwrap_or(n);
                    }
                    NodeData::Text(t) if is_raw(doc, n, options.scripting) => out.push_str(t),
                    NodeData::Text(t) => escape(t, false, &mut out),
                    NodeData::Comment(t) => {
                        out.push_str("<!--");
                        out.push_str(t);
                        out.push_str("-->");
                    }
                    NodeData::ProcessingInstruction { target, data } => {
                        out.push_str("<?");
                        out.push_str(target);
                        out.push(' ');
                        out.push_str(data);
                        out.push_str("?>");
                    }
                    NodeData::Doctype { name, .. } => {
                        out.push_str("<!DOCTYPE ");
                        out.push_str(name);
                        out.push('>');
                    }
                    NodeData::Document | NodeData::Fragment => {}
                }
                pending.push(Do::From(doc.first_child(inside)));
                if let Some(s) = doc.shadow(n)
                    && (options.serializable_shadows && s.serializable
                        || options.shadows.contains(&s.root))
                {
                    out.push_str(match s.mode {
                        ShadowMode::Open => "<template shadowrootmode=\"open\"",
                        ShadowMode::Closed => "<template shadowrootmode=\"closed\"",
                    });
                    for (on, name) in [
                        (s.delegates_focus, " shadowrootdelegatesfocus=\"\""),
                        (s.serializable, " shadowrootserializable=\"\""),
                        (s.manual_slots, " shadowrootslotassignment=\"manual\""),
                        (s.clonable, " shadowrootclonable=\"\""),
                    ] {
                        if on {
                            out.push_str(name);
                        }
                    }
                    out.push('>');
                    pending.push(Do::CloseShadow);
                    pending.push(Do::From(doc.first_child(s.root)));
                }
            }
        }
    }
    out
}

/// Whether the text is written as it is, because the parser will read it as it is.
fn is_raw(doc: &Document, text: NodeId, scripting: bool) -> bool {
    let parent = doc.parent(text).and_then(|p| doc.element(p));
    parent.is_some_and(|e| {
        e.namespace == Namespace::Html
            && match e.name.as_str() {
                "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext" => {
                    true
                }
                "noscript" => scripting,
                _ => false,
            }
    })
}

/// As it is written in HTML: between two tags, or as the value of an attribute.
pub fn escape(text: &str, attribute: bool, out: &mut String) {
    let mut done = 0;
    for (at, c) in text.char_indices() {
        let with = match c {
            '&' => "&amp;",
            '\u{A0}' => "&nbsp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' if attribute => "&quot;",
            _ => continue,
        };
        out.push_str(&text[done..at]);
        out.push_str(with);
        done = at + c.len_utf8();
    }
    out.push_str(&text[done..]);
}
