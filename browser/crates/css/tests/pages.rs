//! Whole pages: from the HTML and its `<style>` to what each element ends up with.
use lb_css::{ComputedStyle, Engine, Environment, Origin, Pseudo, Selector, State, Stylesheet};
use lb_dom::{Document, NodeData, NodeId};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Page {
    pub document: Document,
    pub engine: Engine,
    pub state: State,
    /// With what is inside of each shadow tree.
    shadows: Vec<(NodeId, Arc<Stylesheet>)>,
    containers: HashMap<NodeId, (f32, f32)>,
}

impl Page {
    fn new(html: &str) -> Self {
        Self::with(html, Environment::default())
    }

    fn with(html: &str, environment: Environment) -> Self {
        let document = lb_html::parse_str(html, &lb_html::Options::default());
        let mut engine = Engine::new(environment);
        let quirks = document.quirks == lb_dom::QuirksMode::Quirks;
        let sheets = document
            .subtree(document.root())
            .filter(|n| document.element(*n).is_some_and(|e| e.name == "style"))
            .map(|n| {
                Arc::new(Stylesheet::parse_from(
                    &document.text(n),
                    Origin::Author,
                    None,
                    quirks,
                ))
            });
        engine.set_sheets(sheets.collect());
        let state = State::default();
        let mut page = Self {
            document,
            engine,
            state,
            shadows: vec![],
            containers: HashMap::new(),
        };
        page.update();
        page
    }

    fn update(&mut self) -> lb_css::Changes {
        self.engine.update(&self.document, &self.state)
    }

    fn find(&self, selector: &str) -> NodeId {
        let s = Selector::parse(selector).expect("a selector");
        s.query(&self.document, &self.state, self.document.root())
            .expect("an element")
    }

    fn style(&self, selector: &str) -> &Arc<ComputedStyle> {
        self.engine
            .styles()
            .get(self.find(selector))
            .expect("a style")
    }

    #[track_caller]
    fn is(&self, selector: &str, property: &str, value: &str) {
        let found = self.style(selector).property(property);
        assert_eq!(found.as_deref(), Some(value), "{property} of {selector}");
    }

    /// What was updated bit by bit has to be the same as what is computed from the beginning.
    #[track_caller]
    fn check(&mut self) {
        self.update();
        let mut fresh = Engine::new(self.engine.environment().clone());
        let quirks = self.document.quirks == lb_dom::QuirksMode::Quirks;
        let sheets = self
            .document
            .subtree(self.document.root())
            .filter(|n| self.document.element(*n).is_some_and(|e| e.name == "style"))
            .map(|n| {
                Arc::new(Stylesheet::parse_from(
                    &self.document.text(n),
                    Origin::Author,
                    None,
                    quirks,
                ))
            });
        fresh.set_sheets(sheets.collect());
        for (host, sheet) in &self.shadows {
            fresh.set_shadow_sheets(*host, vec![sheet.clone()]);
        }
        fresh.set_container_sizes(self.containers.clone());
        fresh.update(&self.document, &self.state);
        let trees = self
            .shadows
            .iter()
            .filter_map(|s| self.document.shadow(s.0))
            .map(|s| s.root);
        for id in std::iter::once(self.document.root())
            .chain(trees)
            .flat_map(|r| self.document.subtree(r))
        {
            let (a, b) = (self.engine.styles().get(id), fresh.styles().get(id));
            assert_eq!(a.is_some(), b.is_some(), "{:?}", self.document.element(id));
            if a != b {
                let (Some(a), Some(b)) = (a, b) else {
                    unreachable!()
                };
                let differ =
                    ComputedStyle::property_names().filter(|n| a.property(n) != b.property(n));
                let differ: Vec<_> = differ.map(|n| (n, a.property(n), b.property(n))).collect();
                panic!(
                    "another style for {:?}: {differ:?}",
                    self.document.element(id)
                );
            }
            for p in Pseudo::ALL {
                assert_eq!(
                    self.engine.styles().pseudo(id, *p),
                    fresh.styles().pseudo(id, *p)
                );
                assert_eq!(
                    self.engine.styles().generated(id, *p),
                    fresh.styles().generated(id, *p)
                );
            }
        }
    }
}

#[test]
fn browser_sheet() {
    let p = Page::new(
        "<!DOCTYPE html><title>x</title><body><h1>a</h1><p>b <b>c</b> <code>d</code></p><ul><li>e<ul><li id=f>g</ul></ul>
         <table><tr><th>h<td>i</table><input><a href=x>j</a><pre>k</pre>",
    );
    p.is("body", "margin", "8px");
    p.is("h1", "font-size", "32px");
    p.is("h1", "margin-top", "21.44px");
    p.is("b", "font-weight", "700");
    p.is("code", "font-size", "13px");
    p.is("code", "font-family", "monospace");
    p.is("li", "display", "list-item");
    p.is("#f", "list-style-type", "circle");
    p.is("th", "text-align", "center");
    p.is("td", "display", "table-cell");
    p.is("input", "font-size", "13.3333px");
    p.is("input", "border-top-width", "1px");
    p.is("a", "color", "rgb(0, 0, 238)");
    p.is("a", "text-decoration", "underline");
    p.is("pre", "white-space", "pre");
    assert!(p.engine.styles().get(p.find("title")).is_none());
}

#[test]
fn cascade_order() {
    let p = Page::new(
        "<!DOCTYPE html><style>
         #a { color: red } .b { color: blue } p { color: green !important }
         @layer uno, dos;
         @layer dos { i { color: blue; top: 1px !important } }
         @layer uno { i { color: red; top: 2px !important } #x { left: 1px } }
         i { left: 2px }
         u { color: red } u { color: revert-layer }
         h1 { font-weight: revert; display: unset }
         </style><p id=a class=b style='color: black'>x<i id=x>y</i><u>z</u></p><h1>t</h1><div id=d width=5 style='width: 3px; width: foo'>",
    );
    p.is("p", "color", "rgb(0, 128, 0)");
    p.is("i", "color", "rgb(0, 0, 255)");
    p.is("i", "top", "2px");
    p.is("i", "left", "2px");
    p.is("u", "color", "rgb(0, 128, 0)");
    p.is("h1", "font-weight", "700");
    p.is("h1", "display", "inline");
    p.is("#d", "width", "3px");
}

#[test]
fn a_picture_gives_the_size_of_its_source() {
    let p = Page::new(
        "<!DOCTYPE html><picture><source media='(max-width: 1px)' srcset=a.png width=1 height=1>
         <source type='image/raro' srcset=a.png width=2 height=2><source srcset=b.png width=500 height=333>
         <img src=c.png width=200 height=200></picture><p><img id=sola src=c.png width=200 height=200></p>",
    );
    p.is("img", "width", "500px");
    p.is("img", "aspect-ratio", "auto 500 / 333");
    p.is("#sola", "width", "200px");
}

#[test]
fn variables() {
    let p = Page::new(
        "<!DOCTYPE html><style>
         :root { --a: 10px; --b: calc(var(--a) * 2); --c: var(--d); --d: var(--c); --e: ; --f: red }
         p { width: var(--b); height: var(--c, 7px); margin: var(--a) var(--no, 3px); color: var(--f) }
         i { width: var(--c); padding: 5px; padding: var(--no); --a: 1px; --b: inherit; height: var(--b) }
         b { --x: 1; line-height: calc(var(--x) + 1); font: italic var(--b)/1.5 serif }
         </style><p>x<i>y</i><b>z</b>",
    );
    p.is("p", "width", "20px");
    p.is("p", "height", "7px");
    p.is("p", "margin", "10px 3px");
    p.is("p", "color", "rgb(255, 0, 0)");
    p.is("i", "width", "auto");
    p.is("i", "padding-top", "0px");
    p.is("i", "height", "20px");
    p.is("b", "font-size", "20px");
    p.is("b", "line-height", "30px");
}

#[test]
fn inheritance_and_units() {
    let p = Page::new(
        "<!DOCTYPE html><style>
         html { font-size: 20px } body { font-size: 1.5em; line-height: 2; color: rgb(1 2 3 / 50%) }
         p { width: 2rem; height: 1em; border-top: 1em solid; margin: 10vw 1lh; border-left-width: 9px; min-width: 50% }
         p span { border: inherit; float: left; font-size: 50% }
         .f { display: flex } .f > * { display: inline } .n { display: contents }
         .o { overflow-x: scroll; position: absolute; float: right; display: inline-flex }
         </style><p>x<span>y</span></p><div class=f><i id=a>1</i><b class=n><i id=b>2</i></b></div><div class=o></div>",
    );
    p.is("p", "width", "40px");
    p.is("p", "height", "30px");
    p.is("p", "border-top-width", "30px");
    p.is("p", "border-left-width", "0px");
    p.is("p", "margin-top", "128px");
    p.is("p", "margin-left", "60px");
    p.is("p", "min-width", "50%");
    p.is("p", "color", "rgba(1, 2, 3, 0.5)");
    p.is("p", "border-top-color", "rgba(1, 2, 3, 0.5)");
    p.is("span", "border-top-width", "30px");
    p.is("span", "font-size", "15px");
    p.is("span", "display", "block");
    p.is("#a", "display", "block");
    p.is("#b", "display", "block");
    p.is(".o", "overflow-y", "auto");
    p.is(".o", "float", "none");
    p.is(".o", "display", "flex");
}

/// Numbers that look random but are always the same.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

#[test]
fn little_by_little_is_the_same_as_at_once() {
    change_at_random(false);
}

/// With shadow trees, slots, `::part()`, containers, scopes and sheets that come and go.
#[test]
fn little_by_little_in_shadow_trees() {
    change_at_random(true);
}

fn change_at_random(shadows: bool) {
    const CSS: &str = "
        .a { color: red } .b .c { width: 5px } .a > .b { font-size: 1.2em } .c + .a { height: 1em } .b ~ i { left: 3px }
        .a ~ .b .c { top: 1px } p:first-child { right: 1px } i:last-child { bottom: 2px } :nth-child(3n+1) b { order: 3 }
        :nth-last-child(2) { z-index: 4 } .a:empty { height: 9px } p:has(.c) { opacity: .5 } .b:has(+ .a) i { opacity: .2 }
        [title] { display: flex } [title=x] b { margin: inherit } .b:not(.a) { padding: 1em } :is(.a, .b) .c:hover { top: 5px }
        p:hover > i { color: blue } .c:focus-within { width: 9px } :checked + i { color: lime } #x .a { --v: 3px } i { width: var(--v, 2px) }
        .a::before { content: counter(q); counter-increment: q } .c::after { content: 'x' } .b { counter-reset: q 5 }
        input:disabled { width: 1px } .c { display: contents } .n { display: none } i:nth-child(2 of .a) { order: 7 } li.a { list-style: upper-roman }
        a:visited { color: green } a:visited .b { background: red } :where(.a .b, .c) > b { left: 8px } b:only-child { order: 9 } * + b { flex-grow: 2 }
        fieldset:disabled .a { top: 7px } :lang(es) .b { bottom: 4px } p:dir(rtl) .a { left: 5px }
        bdi:dir(rtl) { top: 6px } b::after { content: attr(title) open-quote } :placeholder-shown { left: 6px }
        fieldset:has(:dir(rtl)) { opacity: .7 } div:has(.a > .b + i) { top: 2px } b:has(.a:last-child) { top: 3px }
        i:has(~ .c .a) { top: 4px } p:has(:is(.a .b)) { right: 4px } ul:has(:empty) { right: 6px } li:not(:has(.a)) { right: 3px }
        a:has(+ b:has(i)) { right: 8px } a:has(:checked, :focus) p { right: 9px }";
    const MORE: &str = "::part(k) { top: 8px } .a::part(k):hover { width: 8px } .b::part(k)::before { content: 'k' }
        div { container-type: inline-size } @container (width > 150px) { .a { left: 7px } i { width: 10cqw } }
        @scope (.a) to (.b) { p, i { bottom: 8px } } p:has(slot) { top: 6px } .c { all: revert } @layer z { .b { z-index: 3 !important } }";
    const INSIDE: &str = ":host { color: blue } :host(.a) .b { left: 1px } :host(:hover) i { top: 1px } ::slotted(.a) { right: 7px }
        ::slotted(p)::before { content: 's' } .a .b { width: 6px } i:first-child { order: 1 } i + b { order: 2 } :host > .c { color: red }
        slot { display: block } slot[name=s]::slotted(*) { height: 3px } .n { display: none } b { --v: 1px; width: inherit }";
    let tags = [
        "p", "i", "b", "div", "ul", "li", "a", "input", "table", "td", "fieldset", "legend", "bdi",
        "textarea",
    ];
    let classes = ["a", "b", "c", "a b", "b c", "n", "", "a c"];
    let inside = Arc::new(Stylesheet::parse(INSIDE, Origin::Author));
    let more = if shadows { MORE } else { "" };
    // More of them, to look for something: `LIMINAL_SEEDS=2000`.
    let seeds = std::env::var("LIMINAL_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    for seed in 1..seeds {
        let mut dice = Dice(seed * 7919);
        let mut p = Page::new(&format!(
            "<!DOCTYPE html><style>{CSS}{more}</style><body><p class=a>x<i>y</i></p>"
        ));
        let mut nodes = vec![p.find("body"), p.find("p"), p.find("i")];
        for step in 0..60 {
            for _ in 0..=dice.roll(3) {
                let at = nodes[dice.roll(nodes.len())];
                match dice.roll(if shadows { 17 } else { 13 }) {
                    0..=3 => {
                        let new = p.document.create(NodeData::Element(lb_dom::Element {
                            namespace: lb_dom::Namespace::Html,
                            name: tags[dice.roll(tags.len())].into(),
                            attributes: vec![],
                            template: None,
                        }));
                        let children: Vec<_> = p.document.children(at).collect();
                        let before = children.get(dice.roll(children.len() + 1)).copied();
                        p.document.insert_before(at, new, before);
                        nodes.push(new);
                    }
                    4 if at != nodes[0] => p.document.detach(at),
                    5 => {
                        let to = nodes[dice.roll(nodes.len())];
                        if at != nodes[0] {
                            p.document.append(to, at);
                        }
                    }
                    6 => {
                        let n = nodes[dice.roll(nodes.len())];
                        let set = |s: &mut Option<NodeId>| *s = Some(n);
                        match dice.roll(3) {
                            0 => set(&mut p.state.hover),
                            1 => set(&mut p.state.focus),
                            _ => {
                                p.state.visited.insert(n);
                            }
                        }
                    }
                    7 => {
                        let v = dice.roll(2) == 0;
                        p.state.checked.insert(at, v);
                    }
                    8 => {
                        let text = ["x", "א", ""][dice.roll(3)];
                        let new = p.document.create(NodeData::Text(text.into()));
                        let first = p.document.first_child(at);
                        p.document.insert_before(at, new, first);
                    }
                    13 => {
                        let size = (100.0 * dice.roll(3) as f32, 50.0);
                        p.containers.insert(at, size);
                        p.engine.set_container_sizes(p.containers.clone());
                    }
                    14 if p.shadows.len() < 4 && p.document.shadow(at).is_none() => {
                        let Some(shadow) = p.document.attach_shadow(at, lb_dom::ShadowMode::Open)
                        else {
                            continue;
                        };
                        let root = shadow.root;
                        for name in ["slot", "slot", "i", "b"] {
                            let new = p.document.create(NodeData::Element(lb_dom::Element {
                                namespace: lb_dom::Namespace::Html,
                                name: name.into(),
                                attributes: vec![],
                                template: None,
                            }));
                            p.document.append(root, new);
                            nodes.push(new);
                        }
                        p.shadows.push((at, inside.clone()));
                        p.engine.set_shadow_sheets(at, vec![inside.clone()]);
                    }
                    _ => {
                        let (name, value) = match dice.roll(if shadows { 13 } else { 10 }) {
                            9 => ("placeholder", ""),
                            12 => ("part", ["k", "k l"][dice.roll(2)]),
                            10 => ("slot", "s"),
                            11 => ("name", "s"),
                            0 => ("title", ["x", "y"][dice.roll(2)]),
                            1 => ("id", ["x", "z"][dice.roll(2)]),
                            2 => (
                                "style",
                                [
                                    "top: 1em",
                                    "display: flex; color: inherit",
                                    "font-size: 2em",
                                ][dice.roll(3)],
                            ),
                            3 => (["disabled", "href"][dice.roll(2)], ""),
                            4 => ("lang", ["es", "en"][dice.roll(2)]),
                            5 => ("dir", ["rtl", "ltr", "auto"][dice.roll(3)]),
                            6 => ("cellpadding", "4"),
                            _ => ("class", classes[dice.roll(classes.len())]),
                        };
                        let NodeData::Element(e) = p.document.data_mut(at) else {
                            unreachable!()
                        };
                        e.attributes.retain(|a| a.name != name);
                        if dice.roll(5) > 0 {
                            e.attributes.push(lb_dom::Attribute {
                                name: name.into(),
                                value: value.into(),
                            });
                        }
                    }
                }
            }
            let _ = step;
            p.check();
        }
    }
}

#[test]
fn counters_and_markers() {
    let p = Page::new(
        "<!DOCTYPE html><style> body { counter-reset: s }
         h2::before { counter-increment: s; content: 'S' counter(s) ': ' counters(list-item, '.') }
         q { quotes: '<' '>' '(' ')' } .r li::marker { content: counter(list-item, lower-roman) ')' }
         @counter-style dados { system: cyclic; symbols: '⚀' '⚁'; suffix: ' ' } #d { list-style: dados }
         a::after { content: '[' attr(href) ']' url(x.png) }
         </style><h2 id=h1>a</h2><h2 id=h2>b</h2>
         <ol start=3><li id=l3>x<ol><li id=l1>y<li id=l2>z</ol><li id=l4>w<li value=9 id=l9>v</ol>
         <ol reversed><li id=r2>x<li id=r1>y</ol><ul class=r><li id=m>x</ul><p id=q><q id=q1>a <q id=q2>b</q></q>
         <ul><li id=d>x</ul><a href=y>z</a>",
    );
    let text = |s: &str, which| {
        let pieces = p
            .engine
            .styles()
            .generated(p.find(s), which)
            .iter()
            .map(|x| match x {
                lb_css::Piece::Text(t) => t.to_string(),
                lb_css::Piece::Image(_) => "IMG".into(),
            });
        pieces.collect::<Vec<_>>().join("")
    };
    assert_eq!(text("#h1", Pseudo::Before), "S1: 0");
    assert_eq!(text("#h2", Pseudo::Before), "S2: 0");
    assert_eq!(text("#l3", Pseudo::Marker), "3. ");
    assert_eq!(text("#l1", Pseudo::Marker), "1. ");
    assert_eq!(text("#l2", Pseudo::Marker), "2. ");
    assert_eq!(text("#l4", Pseudo::Marker), "4. ");
    assert_eq!(text("#l9", Pseudo::Marker), "9. ");
    assert_eq!(text("#r2", Pseudo::Marker), "2. ");
    assert_eq!(text("#r1", Pseudo::Marker), "1. ");
    assert_eq!(text("#m", Pseudo::Marker), "i)");
    assert_eq!(text("#d", Pseudo::Marker), "⚀ ");
    assert_eq!(text("#q1", Pseudo::Before), "<");
    assert_eq!(text("#q2", Pseudo::Before), "(");
    assert_eq!(text("#q2", Pseudo::After), ")");
    assert_eq!(text("a", Pseudo::After), "[y]IMG");
}

#[test]
fn visited_links_only_change_colors() {
    let mut p = Page::new(
        "<!DOCTYPE html><style>a:visited { color: rgb(1,2,3); width: 7px } a:visited b { background: red }
         b { background: white } </style><a href=x>k<b>l</b></a>",
    );
    p.state.visited.insert(p.find("a"));
    p.check();
    let a = p.style("a");
    assert_eq!(
        a.text_color(),
        lb_css::Color::rgb8(1, 2, 3).resolve(lb_css::Rgba::BLACK)
    );
    p.is("a", "color", "rgb(0, 0, 238)");
    p.is("a", "width", "auto");
    assert_eq!(p.style("b").text_color(), a.text_color());
    assert_eq!(
        p.style("b").background_color(),
        lb_css::Rgba::new(1.0, 0.0, 0.0, 1.0)
    );
    p.is("b", "background-color", "rgb(255, 255, 255)");
}

#[test]
fn scopes_and_containers() {
    let mut p = Page::new(
        "<!DOCTYPE html><style>
         @scope (.card) to (.slot) { :scope { top: 1px } i { left: 2px } }
         .c { container: box / inline-size; }
         @container box (width > 300px) { b { color: red } } b { width: 50cqw }
         @container style(--t: x) { u { top: 5px } }
         .n { color: blue; & > i { right: 4px } &:is(p) { bottom: 6px } @media (width > 10px) { left: 9px } }
         </style><div class=card><i id=in>x</i><div class=slot><i id=out>y</i></div></div>
         <div class=c><b>z</b></div><div style='--t: x'><u>v</u></div><p class=n><i id=n>w</i></p>",
    );
    p.is(".card", "top", "1px");
    p.is("#in", "left", "2px");
    p.is("#out", "left", "auto");
    p.is("u", "top", "5px");
    p.is("#n", "right", "4px");
    p.is("p", "bottom", "6px");
    p.is("p", "left", "9px");
    p.is("b", "color", "rgb(0, 0, 0)");
    let c = p.find(".c");
    assert!(p.engine.set_container_sizes([(c, (400.0, 50.0))].into()));
    p.update();
    p.is("b", "color", "rgb(255, 0, 0)");
    p.is("b", "width", "200px");
}

#[test]
fn shadow_trees() {
    let mut p = Page::new(
        "<!DOCTYPE html><style>i { color: red } #h { top: 1px } em { left: 1px }</style><div id=h><em>x</em></div>",
    );
    let host = p.find("#h");
    let root = p
        .document
        .attach_shadow(host, lb_dom::ShadowMode::Open)
        .expect("a tree")
        .root;
    let mut new = |name: &str, parent| {
        let id = p.document.create(NodeData::Element(lb_dom::Element {
            namespace: lb_dom::Namespace::Html,
            name: name.into(),
            attributes: vec![],
            template: None,
        }));
        p.document.append(parent, id);
        id
    };
    let i = new("i", root);
    let slot = new("slot", root);
    let css =
        ":host { top: 9px; bottom: 2px; color: blue } i { width: 3px } :host > i { height: 4px }
               ::slotted(em) { left: 8px; right: 5px } em { width: 6px }";
    p.engine
        .set_shadow_sheets(host, vec![Arc::new(Stylesheet::parse(css, Origin::Author))]);
    p.update();
    let of = |id, name| {
        p.engine
            .styles()
            .get(id)
            .and_then(|s: &Arc<ComputedStyle>| s.property(name))
            .unwrap_or_default()
    };
    assert_eq!(of(host, "top"), "1px");
    assert_eq!(of(host, "bottom"), "2px");
    assert_eq!(of(i, "color"), "rgb(0, 0, 255)");
    assert_eq!(of(i, "width"), "3px");
    assert_eq!(of(i, "height"), "4px");
    assert_eq!(of(slot, "display"), "contents");
    let em = p.find("em");
    assert_eq!(
        (of(em, "left"), of(em, "right"), of(em, "width")),
        ("1px".into(), "5px".into(), "auto".into())
    );
    assert_eq!(of(em, "color"), "rgb(0, 0, 255)");
}

#[test]
fn old_attributes() {
    let p = Page::new(
        "<body bgcolor=ffeedd text=chucknorris><table border=2 cellpadding=3 width=50% cellspacing=0><tr><td align=center nowrap>x</table>
         <img width=10 height=20 align=left hspace=3><font size=+2 color=#abc face='Arial, serif'>y</font><hr size=1>
         <svg><rect width=10 fill=red stroke-width=3 style='fill: lime'/><path d='M0 0L1 1'/></svg><ol type=A><li>x</ol>",
    );
    p.is("body", "background-color", "rgb(255, 238, 221)");
    p.is("body", "color", "rgb(192, 0, 0)");
    p.is("table", "width", "50%");
    p.is("table", "border-top-width", "2px");
    p.is("td", "padding-top", "3px");
    p.is("td", "border-top-style", "inset");
    p.is("td", "text-align", "-webkit-center");
    p.is("img", "float", "left");
    p.is("img", "aspect-ratio", "auto 10 / 20");
    p.is("img", "margin-left", "3px");
    p.is("font", "font-size", "24px");
    p.is("rect", "width", "10px");
    p.is("rect", "fill", "rgb(0, 255, 0)");
    p.is("rect", "stroke-width", "3px");
    p.is("path", "d", "path(\"M0 0L1 1\")");
    p.is("li", "list-style-type", "upper-alpha");
}

#[test]
fn hidden_drawings_have_styles() {
    let mut p = Page::new(
        "<!DOCTYPE html><svg><defs><linearGradient><stop id=a stop-color=red /></linearGradient></defs></svg>
         <div hidden><svg><symbol><path id=b fill=lime /></symbol></svg></div><p hidden><i>x</i></p>",
    );
    p.is("#a", "stop-color", "rgb(255, 0, 0)");
    p.is("#b", "fill", "rgb(0, 255, 0)");
    assert!(p.engine.styles().get(p.find("i")).is_none());
    p.check();
}

#[test]
fn initial_values() {
    let s = ComputedStyle::initial();
    for (name, value) in [
        ("margin", "0px"),
        ("padding", "0px"),
        ("inset", "auto"),
        ("width", "auto"),
        ("min-width", "auto"),
        ("max-width", "none"),
        ("border-top-width", "0px"),
        ("border-top-style", "none"),
        ("outline-width", "0px"),
        ("background-color", "rgba(0, 0, 0, 0)"),
        ("background-image", "none"),
        ("background-repeat", "repeat"),
        ("background-position", "0% 0%"),
        ("background-size", "auto"),
        ("display", "inline"),
        ("position", "static"),
        ("flex", "0 1 auto"),
        ("align-items", "normal"),
        ("align-self", "auto"),
        ("gap", "normal"),
        ("opacity", "1"),
        ("transform", "none"),
        ("transform-origin", "50% 50%"),
        ("z-index", "auto"),
        ("float", "none"),
        ("overflow", "visible"),
        ("line-height", "normal"),
        ("letter-spacing", "normal"),
        ("text-align", "start"),
        ("white-space", "normal"),
        ("vertical-align", "baseline"),
        ("visibility", "visible"),
        ("box-sizing", "content-box"),
        ("fill", "rgb(0, 0, 0)"),
        ("stroke", "none"),
        ("stroke-width", "1px"),
        ("object-fit", "fill"),
        ("object-position", "50% 50%"),
        ("font-weight", "400"),
        ("font-size", "16px"),
        ("order", "0"),
        ("grid-template-columns", "none"),
        ("grid-auto-rows", "auto"),
        ("border-spacing", "0px"),
        ("tab-size", "8"),
        ("scroll-padding-top", "auto"),
        ("scroll-margin-top", "0px"),
        ("text-indent", "0px"),
        ("content", "normal"),
        ("transition-duration", "0s"),
        ("animation-name", "none"),
        ("orphans", "2"),
        ("cx", "0px"),
        ("rx", "auto"),
        ("stroke-miterlimit", "4"),
        ("stop-color", "rgb(0, 0, 0)"),
        ("flood-opacity", "1"),
        ("pointer-events", "auto"),
        ("lighting-color", "rgb(255, 255, 255)"),
        ("text-decoration", "none"),
        ("list-style-type", "disc"),
    ] {
        assert_eq!(s.property(name).as_deref(), Some(value), "{name}");
    }
}

#[test]
fn parts_of_shadow_trees() {
    let mut p = Page::new(
        "<!DOCTYPE html><style>x-a::part(b) { color: lime !important; width: 3px } .n::part(b) { height: 4px }</style>\
        <x-a></x-a><p part='a b' style='width: 2px'>x</p>",
    );
    let host = p.find("x-a");
    let inside = p.find("p");
    let root = p
        .document
        .attach_shadow(host, lb_dom::ShadowMode::Open)
        .expect("a tree")
        .root;
    p.document.append(root, inside);
    let sheet = "p { color: red; width: 1px } p { min-height: 1px !important }";
    p.engine.set_shadow_sheets(
        host,
        vec![Arc::new(Stylesheet::parse_from(
            sheet,
            Origin::Author,
            None,
            false,
        ))],
    );
    let value = |p: &mut Page, name: &str| {
        p.update();
        p.engine
            .styles()
            .get(inside)
            .and_then(|s| s.property(name))
            .unwrap_or_default()
    };
    assert_eq!(value(&mut p, "color"), "rgb(0, 255, 0)");
    assert_eq!(value(&mut p, "width"), "3px");
    assert_eq!(value(&mut p, "height"), "auto");
    let NodeData::Element(e) = p.document.data_mut(host) else {
        unreachable!()
    };
    e.attributes.push(lb_dom::Attribute {
        name: "class".into(),
        value: "n".into(),
    });
    assert_eq!(value(&mut p, "height"), "4px");
}

#[test]
fn names_obey_the_layers() {
    let p = Page::new("<!DOCTYPE html><style>@layer a, b; @layer b { @property --x { syntax: '<length>'; inherits: false; initial-value: 2px }
        @counter-style k { system: cyclic; symbols: 'B' } } @layer a { @property --x { syntax: '<length>'; inherits: false; initial-value: 1px }
        @counter-style k { system: cyclic; symbols: 'A' } } p { width: var(--x) } li { list-style: k; left: 0; animation: f 1s linear } @keyframes f { to { left: 10px } } @layer b { @keyframes f { to { left: 99px } } }</style><p>x</p><li>y</li>");
    p.is("p", "width", "2px");
    let pieces = p.engine.styles().generated(p.find("li"), Pseudo::Marker);
    assert!(matches!(&pieces[0], lb_css::Piece::Text(t) if t.starts_with('B')));
    let s = p
        .engine
        .animated(p.find("li"), None, None, &|_| Some(0.5))
        .expect("an animation");
    assert_eq!(s.property("left").as_deref(), Some("5px"));
}

#[test]
fn small_things_that_pages_use() {
    let p = Page::new("<!DOCTYPE html><style>.hidden { position: absolute; clip: rect(0 0 0 0) } #f { flex: 1; outline: auto }
        #g { grid: none / 1px 2px } :heading(2, 3) { color: red } #c { color: contrast-color(navy); animation: a, b 1s }
        </style><p class=hidden>x<p id=f>x<p id=g>x<h2>x</h2><h1>x</h1><p id=c>");
    p.is(".hidden", "clip", "rect(0px, 0px, 0px, 0px)");
    p.is("#f", "flex", "1 1 0%");
    p.is("#f", "outline-style", "auto");
    p.is("#g", "grid-template-columns", "1px 2px");
    p.is("h2", "color", "rgb(255, 0, 0)");
    p.is("h1", "color", "rgb(0, 0, 0)");
    p.is("#c", "color", "rgb(255, 255, 255)");
    p.is("#c", "animation", "a, 1s b");
}

#[test]
fn easings() {
    use lb_css::style::{Easing, StepPosition};
    let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} is not {b}");
    for x in [0.0, 0.3, 1.0] {
        near(Easing::Cubic([0.3, 0.3, 0.7, 0.7]).at(x), x);
    }
    near(Easing::EASE.at(0.5), 0.8024);
    near(Easing::Steps(4, StepPosition::JumpEnd).at(0.3), 0.25);
    near(Easing::Steps(4, StepPosition::JumpStart).at(0.3), 0.5);
    near(Easing::Steps(4, StepPosition::JumpNone).at(1.0), 1.0);
    near(Easing::Steps(4, StepPosition::JumpBoth).at(0.0), 0.2);
    near(
        Easing::Linear([(0.0, 0.0), (0.5, 0.8), (1.0, 1.0)].into()).at(0.25),
        0.4,
    );
    near(Easing::Linear([(0.0, 0.0), (1.0, 1.0)].into()).at(1.0), 1.0);
}

#[test]
fn animations_and_transitions() {
    let mut p = Page::new("<!DOCTYPE html><style>
        @keyframes k { 50% { left: 100px; color: rgb(0 0 200); animation-timing-function: steps(1) } to { left: 2em; font-size: 20px } }
        #a { left: 0; font-size: 10px; color: black; animation: k 10s linear 1s 2 alternate both }
        #t { width: 10px; color: red; transition: width 2s ease-in 1s, height 1s, opacity 0s } #t.b { width: 20px; opacity: 0; color: blue }
        #m { transition: all 1s; transform: rotate(0deg) } #m.b { transform: rotate(90deg); display: flex; visibility: hidden }
        </style><p id=a>x<p id=t>x<p id=m>x");
    p.update();
    let a = p.find("#a");
    let at = |p: &Page, time: f32, name: &str| {
        let s = p
            .engine
            .animated(a, None, None, &|_| Some(time))
            .expect("an animation");
        s.property(name).unwrap_or_default()
    };
    assert_eq!(at(&p, 0.0, "left"), "0px");
    assert_eq!(at(&p, 3.5, "left"), "50px");
    assert_eq!(at(&p, 3.5, "color"), "rgb(0, 0, 100)");
    assert_eq!(at(&p, 8.0, "left"), "100px");
    // In this frame `em` is the one of its own `font-size`.
    assert_eq!(at(&p, 11.0, "left"), "40px");
    assert_eq!(at(&p, 17.0, "left"), "80px");
    assert_eq!(at(&p, 99.0, "left"), "0px");
    assert!(p.engine.animated(a, None, None, &|_| None).is_none());

    let before = [p.style("#t").clone(), p.style("#m").clone()];
    for s in ["#t", "#m"] {
        let id = p.find(s);
        let NodeData::Element(e) = p.document.data_mut(id) else {
            unreachable!()
        };
        e.attributes.push(lb_dom::Attribute {
            name: "class".into(),
            value: "b".into(),
        });
    }
    p.update();
    let after = [p.style("#t").clone(), p.style("#m").clone()];
    let t = before[0].transitions_to(&after[0]);
    assert_eq!(t.len(), 1);
    assert_eq!(
        (t[0].property, t[0].duration, t[0].delay),
        ("width", 2.0, 1.0)
    );
    let mut names: Vec<_> = before[1]
        .transitions_to(&after[1])
        .iter()
        .map(|t| t.property)
        .collect();
    names.sort();
    assert_eq!(names, ["transform", "visibility"]);
    let mut s = ComputedStyle::clone(&after[1]);
    s.put_between("transform", &before[1], &after[1], 0.5);
    s.put_between("visibility", &before[1], &after[1], 0.5);
    assert_eq!(s.property("visibility").as_deref(), Some("visible"));
    let m = s.effects.transform[0].matrix(0.0, 0.0);
    assert!((m[0] - 0.5_f32.sqrt()).abs() < 1e-5);
}

/// None of this can break it, nor take long.
#[test]
fn hostile_pages() {
    let start = std::time::Instant::now();
    let many = |s: &str, n: usize| s.repeat(n);
    let bomb: String = (1..60)
        .map(|n| format!("--v{n}: var(--v{0}) var(--v{0});", n - 1))
        .collect();
    let cycle: String = (0..5000)
        .map(|n| format!("--c{n}: var(--c{});", (n + 1) % 5000))
        .collect();
    let chain: String = (0..5000)
        .map(|n| format!("--d{n}: var(--d{});", n + 1))
        .collect();
    let layers = many("@layer a { ", 5000);
    let sheets = [
        many("a { ", 100_000),
        many("}", 100_000),
        many("(", 100_000),
        many("[{(", 100_000) + &many(")}]", 100_000),
        format!("p {{ width: {}1px{} }}", many("calc(", 50_000), many(")", 50_000)),
        format!("p {{ width: calc({}1px) }}", many("1px + ", 100_000)),
        format!("p {{ color: {}red }}", many("color-mix(in srgb, ", 10_000)),
        format!("{} {{ color: red }}", many(":is(", 50_000)),
        format!("{} {{ color: red }}", many(":not(:is(", 50_000)),
        format!("{}p {{ color: red }}", many("* ", 100_000)),
        format!("{}p {{ color: red }}", many("p ~ ", 400)),
        format!("p:has({}b) {{ color: red }}", many("* ", 400)),
        format!("p {{ {bomb} width: var(--v59) }}"),
        format!("p {{ {cycle} {chain} width: var(--c0); height: var(--d0) }}"),
        format!("p {{ grid-template-columns: repeat(1000000000, {}) }}", many("1px ", 1000)),
        format!("@media {} {{ p {{ color: red }} }}", many("(", 50_000)),
        format!("@supports {} {{ p {{ color: red }} }}", many("not (", 50_000)),
        layers,
        many("p:nth-child(2n+1 of :nth-child(2n+1 of ", 10_000),
        "@counter-style a { system: extends b } @counter-style b { system: extends a } li { list-style: a }".into(),
        "@counter-style a { system: additive; additive-symbols: 1 'x' } li { list-style: a; counter-increment: list-item 2147483647 }".into(),
        "\\".into(),
        "p { width: 1e999999px; height: calc(1px / 0); margin: calc(NaN * 1px) } \u{0}/*".into(),
    ];
    let deep = many("<div><p>x<b>y</b></p>", 300) + &many("<p>x<li>y", 300);
    for (n, sheet) in sheets.iter().enumerate() {
        let one = std::time::Instant::now();
        let mut p = Page::new(&format!("<!DOCTYPE html><style>{sheet}</style>{deep}"));
        p.update();
        assert!(
            one.elapsed().as_secs() < 20,
            "the sheet {n} took {:?}",
            one.elapsed()
        );
    }
    // One element inside of another, a hundred thousand times.
    let mut d = lb_html::parse_str(
        "<!DOCTYPE html><style>p p p { color: red } div:has(b) i { top: 0 }</style>",
        &Default::default(),
    );
    let mut at = Selector::parse("body")
        .and_then(|s| s.query(&d, &State::default(), d.root()))
        .expect("a body");
    for _ in 0..100_000 {
        let new = d.create(NodeData::Element(lb_dom::Element {
            namespace: lb_dom::Namespace::Html,
            name: "p".into(),
            attributes: vec![],
            template: None,
        }));
        d.append(at, new);
        at = new;
    }
    let mut e = Engine::new(Environment::default());
    let css = "p p p { color: red } div:has(b) i { top: 0 } p:nth-child(2) ~ p { left: 0 }";
    e.set_sheets(vec![Arc::new(Stylesheet::parse_from(
        css,
        Origin::Author,
        None,
        false,
    ))]);
    e.update(&d, &State::default());
    assert!(start.elapsed().as_secs() < 120, "{:?}", start.elapsed());
}
