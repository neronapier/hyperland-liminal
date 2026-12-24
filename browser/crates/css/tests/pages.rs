//! Whole pages: from the HTML and its `<style>` to what each element ends up with.
use lb_css::{ComputedStyle, Engine, Environment, Origin, Pseudo, Selector, State, Stylesheet};
use lb_dom::{Document, NodeData, NodeId};
use std::sync::Arc;

pub struct Page {
    pub document: Document,
    pub engine: Engine,
    pub state: State,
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
            .map(|n| Arc::new(Stylesheet::parse_from(&document.text(n), Origin::Author, None, quirks)));
        engine.set_sheets(sheets.collect());
        let mut page = Self { document, engine, state: State::default() };
        page.update();
        page
    }

    fn update(&mut self) -> lb_css::Changes {
        self.engine.update(&self.document, &self.state)
    }

    fn find(&self, selector: &str) -> NodeId {
        let s = Selector::parse(selector).expect("a selector");
        s.query(&self.document, &self.state, self.document.root()).expect("an element")
    }

    fn style(&self, selector: &str) -> &Arc<ComputedStyle> {
        self.engine.styles().get(self.find(selector)).expect("a style")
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
            .map(|n| Arc::new(Stylesheet::parse_from(&self.document.text(n), Origin::Author, None, quirks)));
        fresh.set_sheets(sheets.collect());
        fresh.update(&self.document, &self.state);
        for id in self.document.subtree(self.document.root()) {
            let (a, b) = (self.engine.styles().get(id), fresh.styles().get(id));
            assert_eq!(a.is_some(), b.is_some(), "{:?}", self.document.element(id));
            if a != b {
                let (Some(a), Some(b)) = (a, b) else { unreachable!() };
                let differ = ComputedStyle::property_names().filter(|n| a.property(n) != b.property(n));
                let differ: Vec<_> = differ.map(|n| (n, a.property(n), b.property(n))).collect();
                panic!("another style for {:?}: {differ:?}", self.document.element(id));
            }
            for p in Pseudo::ALL {
                assert_eq!(self.engine.styles().pseudo(id, *p), fresh.styles().pseudo(id, *p));
                assert_eq!(self.engine.styles().generated(id, *p), fresh.styles().generated(id, *p));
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
    const CSS: &str = "
        .a { color: red } .b .c { width: 5px } .a > .b { font-size: 1.2em } .c + .a { height: 1em } .b ~ i { left: 3px }
        .a ~ .b .c { top: 1px } p:first-child { right: 1px } i:last-child { bottom: 2px } :nth-child(3n+1) b { order: 3 }
        :nth-last-child(2) { z-index: 4 } .a:empty { height: 9px } p:has(.c) { opacity: .5 } .b:has(+ .a) i { opacity: .2 }
        [title] { display: flex } [title=x] b { margin: inherit } .b:not(.a) { padding: 1em } :is(.a, .b) .c:hover { top: 5px }
        p:hover > i { color: blue } .c:focus-within { width: 9px } :checked + i { color: lime } #x .a { --v: 3px } i { width: var(--v, 2px) }
        .a::before { content: counter(q); counter-increment: q } .c::after { content: 'x' } .b { counter-reset: q 5 }
        input:disabled { width: 1px } .c { display: contents } .n { display: none } i:nth-child(2 of .a) { order: 7 } li.a { list-style: upper-roman }
        a:visited { color: green } a:visited .b { background: red } :where(.a .b, .c) > b { left: 8px } b:only-child { order: 9 } * + b { flex-grow: 2 }
        fieldset:disabled .a { top: 7px } :lang(es) .b { bottom: 4px } p:dir(rtl) .a { left: 5px }";
    let tags = ["p", "i", "b", "div", "ul", "li", "a", "input", "table", "td", "fieldset"];
    let classes = ["a", "b", "c", "a b", "b c", "n", "", "a c"];
    for seed in 1..60 {
        let mut dice = Dice(seed * 7919);
        let mut p = Page::new(&format!("<!DOCTYPE html><style>{CSS}</style><body><p class=a>x<i>y</i></p>"));
        let mut nodes = vec![p.find("body"), p.find("p"), p.find("i")];
        for step in 0..60 {
            for _ in 0..=dice.roll(3) {
                let at = nodes[dice.roll(nodes.len())];
                match dice.roll(12) {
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
                    _ => {
                        let (name, value) = match dice.roll(9) {
                            0 => ("title", ["x", "y"][dice.roll(2)]),
                            1 => ("id", ["x", "z"][dice.roll(2)]),
                            2 => ("style", ["top: 1em", "display: flex; color: inherit", "font-size: 2em"][dice.roll(3)]),
                            3 => (["disabled", "href"][dice.roll(2)], ""),
                            4 => ("lang", ["es", "en"][dice.roll(2)]),
                            5 => ("dir", ["rtl", "ltr", "auto"][dice.roll(3)]),
                            6 => ("cellpadding", "4"),
                            _ => ("class", classes[dice.roll(classes.len())]),
                        };
                        let NodeData::Element(e) = p.document.data_mut(at) else { unreachable!() };
                        e.attributes.retain(|a| a.name != name);
                        if dice.roll(5) > 0 {
                            e.attributes.push(lb_dom::Attribute { name: name.into(), value: value.into() });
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
        let pieces = p.engine.styles().generated(p.find(s), which).iter().map(|x| match x {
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
    assert_eq!(a.text_color(), lb_css::Color::rgb8(1, 2, 3).resolve(lb_css::Rgba::BLACK));
    p.is("a", "color", "rgb(0, 0, 238)");
    p.is("a", "width", "auto");
    assert_eq!(p.style("b").text_color(), a.text_color());
    assert_eq!(p.style("b").background_color(), lb_css::Rgba::new(1.0, 0.0, 0.0, 1.0));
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
    let root = p.document.attach_shadow(host, lb_dom::ShadowMode::Open).expect("a tree").root;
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
    let css = ":host { top: 9px; bottom: 2px; color: blue } i { width: 3px } :host > i { height: 4px }
               ::slotted(em) { left: 8px; right: 5px } em { width: 6px }";
    p.engine.set_shadow_sheets(host, vec![Arc::new(Stylesheet::parse(css, Origin::Author))]);
    p.update();
    let of = |id, name| p.engine.styles().get(id).and_then(|s: &Arc<ComputedStyle>| s.property(name)).unwrap_or_default();
    assert_eq!(of(host, "top"), "1px");
    assert_eq!(of(host, "bottom"), "2px");
    assert_eq!(of(i, "color"), "rgb(0, 0, 255)");
    assert_eq!(of(i, "width"), "3px");
    assert_eq!(of(i, "height"), "4px");
    assert_eq!(of(slot, "display"), "contents");
    let em = p.find("em");
    assert_eq!((of(em, "left"), of(em, "right"), of(em, "width")), ("1px".into(), "5px".into(), "auto".into()));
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
        ("margin", "0px"), ("padding", "0px"), ("inset", "auto"), ("width", "auto"), ("min-width", "auto"),
        ("max-width", "none"), ("border-top-width", "0px"), ("border-top-style", "none"), ("outline-width", "0px"),
        ("background-color", "rgba(0, 0, 0, 0)"), ("background-image", "none"), ("background-repeat", "repeat"),
        ("background-position", "0% 0%"), ("background-size", "auto"), ("display", "inline"), ("position", "static"),
        ("flex", "0 1 auto"), ("align-items", "normal"), ("align-self", "auto"), ("gap", "normal"), ("opacity", "1"),
        ("transform", "none"), ("transform-origin", "50% 50%"), ("z-index", "auto"), ("float", "none"),
        ("overflow", "visible"), ("line-height", "normal"), ("letter-spacing", "normal"), ("text-align", "start"),
        ("white-space", "normal"), ("vertical-align", "baseline"), ("visibility", "visible"), ("box-sizing", "content-box"),
        ("fill", "rgb(0, 0, 0)"), ("stroke", "none"), ("stroke-width", "1px"), ("object-fit", "fill"),
        ("object-position", "50% 50%"), ("font-weight", "400"), ("font-size", "16px"), ("order", "0"),
        ("grid-template-columns", "none"), ("grid-auto-rows", "auto"), ("border-spacing", "0px"), ("tab-size", "8"),
        ("scroll-padding-top", "auto"), ("scroll-margin-top", "0px"), ("text-indent", "0px"), ("content", "normal"),
        ("transition-duration", "0s"), ("animation-name", "none"), ("orphans", "2"), ("cx", "0px"), ("rx", "auto"),
        ("stroke-miterlimit", "4"), ("stop-color", "rgb(0, 0, 0)"), ("flood-opacity", "1"), ("pointer-events", "auto"),
        ("lighting-color", "rgb(255, 255, 255)"), ("text-decoration", "none"), ("list-style-type", "disc"),
    ] {
        assert_eq!(s.property(name).as_deref(), Some(value), "{name}");
    }
}
