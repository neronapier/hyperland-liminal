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

    fn set(&mut self, selector: &str, name: &str, value: &str) {
        let id = self.find(selector);
        let NodeData::Element(e) = self.document.data_mut(id) else { panic!("not an element") };
        e.attributes.retain(|a| a.name != name);
        e.attributes.push(lb_dom::Attribute { name: name.into(), value: value.into() });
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
                panic!("another style for {:?}", self.document.element(id));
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
