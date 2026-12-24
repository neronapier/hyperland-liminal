//! Selectors (level 4): how they are read. `matching` says what they choose.
use crate::engine::Pseudo;
use crate::parser::{Options, Parser};
use crate::tokens::{Token, preprocess, tokenize, write_ident, write_string};
use lb_dom::Namespace;
use std::sync::Arc;

/// Of the names that selectors look for, without upper case: in quirks mode classes and ids do not distinguish it.
pub(crate) fn hash(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h = (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(0x0100_0193);
    }
    h
}

/// How one part is related to the one on its left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Operator {
    Exists,
    Equals,
    Includes,
    Dash,
    Prefix,
    Suffix,
    Contains,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Attribute {
    pub name: Box<str>,
    /// For elements that are not of HTML, the name as it was written.
    pub exact: Box<str>,
    pub operator: Operator,
    pub value: Box<str>,
    /// `i` (`true`), `s` (`false`), or what HTML says for that attribute.
    pub ignore_case: Option<bool>,
    /// `[*|name]`: also with a prefix.
    pub any_namespace: bool,
}

/// `An+B` and to what it is applied.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Nth {
    pub step: i32,
    pub offset: i32,
    pub from_end: bool,
    pub of_type: bool,
    pub of: Option<Arc<List>>,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Simple {
    Tag {
        name: Box<str>,
        lower: Box<str>,
        hash: u32,
    },
    Namespace(Option<Namespace>),
    Id(Box<str>, u32),
    Class(Box<str>, u32),
    Attribute(Box<Attribute>),
    Is(Arc<List>),
    Where(Arc<List>),
    Not(Arc<List>),
    /// Each one starts, on its left end, with `Scope`.
    Has(Arc<List>),
    Nth(Box<Nth>),
    State(PseudoClass),
    /// `:state(name)`.
    Custom(Box<str>, u32),
    Lang(Box<[Box<str>]>),
    Dir(bool),
    /// `&`, inside its rule. Outside of any, it is `:scope`.
    Parent(Arc<List>),
    /// `:host`, with what the host has to be.
    Host(Option<Arc<List>>),
    /// `:heading`, or only of some levels.
    Heading(Box<[i32]>),
    /// Valid, but there is nothing here that can be like that: how it was written, and if it was after a
    /// pseudo-element.
    Never(Box<str>, bool),
}

crate::keywords::keywords! {
    PseudoClass {
        Root = "root", Scope = "scope", Empty = "empty", Link = "link", AnyLink = "any-link" | "-webkit-any-link",
        Visited = "visited", Hover = "hover", Active = "active", Focus = "focus", FocusVisible = "focus-visible" | "-moz-focusring",
        FocusWithin = "focus-within", Target = "target", TargetWithin = "target-within", Enabled = "enabled",
        Disabled = "disabled", Checked = "checked", Indeterminate = "indeterminate", Default = "default",
        Required = "required", Optional = "optional", ReadOnly = "read-only" | "-moz-read-only",
        ReadWrite = "read-write" | "-moz-read-write", PlaceholderShown = "placeholder-shown" | "-moz-placeholder-shown",
        Valid = "valid", Invalid = "invalid", UserValid = "user-valid",
        UserInvalid = "user-invalid" | "-moz-ui-invalid", InRange = "in-range", OutOfRange = "out-of-range",
        Open = "open", Closed = "closed", Modal = "modal", PopoverOpen = "popover-open",
        Fullscreen = "fullscreen" | "-webkit-full-screen" | "-moz-full-screen", Defined = "defined",
        Autofill = "autofill" | "-webkit-autofill", PictureInPicture = "picture-in-picture",
        Playing = "playing", Paused = "paused", Muted = "muted", LocalLink = "local-link",
    }
}

/// `::part(…)`: the parts of the selector are those of the host, and this is for what is in its shadow tree.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PartOf {
    pub names: Vec<Box<str>>,
    /// What goes after, as `:hover`.
    pub simples: Vec<Simple>,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Compound {
    pub simples: Vec<Simple>,
    /// With the next one of the list, which is on its left.
    pub combinator: Option<Combinator>,
}

/// One selector, without commas. Its parts go from right to left, which is how they are matched.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Complex {
    pub parts: Vec<Compound>,
    pub pseudo: Option<Pseudo>,
    /// `::slotted(…)`: the parts are those of the slot, and this is for what is inside.
    pub slotted: Option<Arc<List>>,
    pub part: Option<Arc<PartOf>>,
    /// Ids, then classes, then tags, 10 bits each.
    pub specificity: u32,
}

/// A list of selectors: `a, b > c`.
#[derive(Clone, PartialEq, Debug)]
pub struct Selector {
    pub(crate) list: List,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct List(pub Vec<Complex>);

impl List {
    fn specificity(&self) -> u32 {
        self.0.iter().map(|c| c.specificity).max().unwrap_or(0)
    }
}

impl Selector {
    /// `None` if it is not valid: `querySelector` has to throw a `SyntaxError`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = preprocess(text);
        let tokens = tokenize(&text);
        let p = Parser::new(&text, &tokens, Options::default());
        let list = Reader::default().list(p)?;
        Some(Self { list })
    }
}

/// The prefixes that `@namespace` gives, and what the selectors are inside of.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reader {
    pub prefixes: Vec<(Box<str>, Option<Namespace>, bool)>,
    /// The one without prefix, if there is one.
    pub default: Option<Option<Namespace>>,
    /// The selectors of the rule around it.
    pub parent: Option<Arc<List>>,
    depth: u32,
    /// Inside `:has()`, that cannot have another inside.
    in_has: bool,
    /// Inside `:not()` and the like there are no pseudo-elements.
    in_function: bool,
}

const MAX_DEPTH: u32 = 32;
/// Longer lists are cut by nobody who is not looking for trouble.
const MAX_PARTS: usize = 512;

impl Reader {
    /// All of `p`, separated by commas. One that is wrong spoils them all.
    pub fn list(&self, mut p: Parser) -> Option<List> {
        let mut out = vec![];
        loop {
            out.push(self.complex(&mut p, false)?);
            if p.comma() {
                continue;
            }
            return p.at_end().then_some(List(out));
        }
    }

    /// The list of a rule inside another: they can start with a combinator, and `&` is on their left if it is not
    /// anywhere.
    pub fn nested_list(&self, mut p: Parser) -> Option<List> {
        let mut out = vec![];
        loop {
            out.push(self.complex(&mut p, true)?);
            if p.comma() {
                continue;
            }
            return p.at_end().then_some(List(out));
        }
    }

    /// As `:is()`: those that are wrong are left out.
    fn forgiving_list(&self, mut p: Parser) -> List {
        let mut out = vec![];
        while !p.at_end() {
            let start = p.at;
            while p.peek_raw().is_some_and(|t| *t != Token::Comma) {
                p.skip();
            }
            let mut piece = Parser {
                at: start,
                end: p.at,
                ..p
            };
            p.raw();
            if let Some(c) = self.complex(&mut piece, false).filter(|_| piece.at_end()) {
                out.push(c);
            }
        }
        List(out)
    }

    fn inside(&self) -> Option<Self> {
        (self.depth < MAX_DEPTH).then(|| Self {
            depth: self.depth + 1,
            in_function: true,
            ..self.clone()
        })
    }

    fn combinator(p: &mut Parser) -> Option<Combinator> {
        p.attempt(|p| {
            let t = p.next()?;
            Some(match t {
                Token::Delim('>') => Combinator::Child,
                Token::Delim('+') => Combinator::Next,
                Token::Delim('~') => Combinator::Later,
                _ => return None,
            })
        })
    }

    /// Up to a comma or to the end.
    fn complex(&self, p: &mut Parser, nested: bool) -> Option<Complex> {
        // From left to right, each one with the combinator before it.
        let mut parts: Vec<(Option<Combinator>, Vec<Simple>)> = vec![];
        let mut first = None;
        if nested {
            first = Self::combinator(p);
        }
        let mut pseudo = None;
        let mut slotted = None;
        let mut part = None;
        let mut combinator = first;
        loop {
            p.skip_spaces();
            let simples = self.compound(p, &mut pseudo, &mut slotted, &mut part)?;
            parts.push((combinator, simples));
            if parts.len() > MAX_PARTS {
                return None;
            }
            let space = p.peek_raw() == Some(&Token::Space);
            if matches!(p.peek(), None | Some(Token::Comma)) {
                break;
            }
            combinator = Some(match Self::combinator(p) {
                Some(c) => c,
                None if space => Combinator::Descendant,
                None => return None,
            });
            // Nothing goes after a pseudo-element.
            if pseudo.is_some() || slotted.is_some() || part.is_some() {
                return None;
            }
        }
        if nested && let Some(parent) = &self.parent {
            let mentions = parts.iter().any(|p| p.1.iter().any(mentions_parent));
            if first.is_some() || !mentions {
                parts[0].0 = Some(first.unwrap_or(Combinator::Descendant));
                parts.insert(0, (None, vec![Simple::Parent(parent.clone())]));
            }
        }
        Some(finish(parts, pseudo, slotted, part))
    }

    /// Of `:has()`: relative to an element, that is on its left.
    fn relative(&self, p: &mut Parser) -> Option<Complex> {
        let first = Self::combinator(p).unwrap_or(Combinator::Descendant);
        let mut c = self.complex(p, false)?;
        if let Some(last) = c.parts.last_mut() {
            last.combinator = Some(first);
        }
        c.parts.push(Compound {
            simples: vec![Simple::State(PseudoClass::Scope)],
            combinator: None,
        });
        Some(c)
    }

    /// `ns|`, `*|` or `|`, if it is there. `Some(None)` is any.
    fn namespace(&self, p: &mut Parser) -> Option<Result<Option<Namespace>, ()>> {
        let back = *p;
        let which = match p.peek_raw() {
            Some(Token::Delim('|')) => Some(Err(())),
            Some(Token::Delim('*')) => {
                p.raw();
                Some(Ok(None))
            }
            Some(Token::Ident(i)) => {
                p.raw();
                let known = self.prefixes.iter().rev().find(|x| *x.0 == **i);
                Some(match known {
                    Some((_, Some(n), _)) => Ok(Some(*n)),
                    // Of something that is never in a page.
                    Some(_) => Err(()),
                    None => {
                        // It is only an error if there is a bar after it.
                        let bar = p.peek_raw() == Some(&Token::Delim('|'));
                        let equals = bar
                            && matches!(
                                p.tokens.get(p.at + 1).map(|t| &t.token),
                                Some(Token::Delim('='))
                            );
                        *p = back;
                        if bar && !equals {
                            // Left there, nobody will understand it.
                            return None;
                        }
                        return None;
                    }
                })
            }
            _ => None,
        };
        let which = which?;
        if p.peek_raw() != Some(&Token::Delim('|')) {
            *p = back;
            return None;
        }
        p.raw();
        // `|=` is an operator.
        if p.peek_raw() == Some(&Token::Delim('=')) {
            *p = back;
            return None;
        }
        Some(which)
    }

    fn compound(
        &self,
        p: &mut Parser,
        pseudo: &mut Option<Pseudo>,
        slotted: &mut Option<Arc<List>>,
        part: &mut Option<Arc<PartOf>>,
    ) -> Option<Vec<Simple>> {
        let mut out = vec![];
        // What there was before `::part()`, and its names.
        let mut before_part: Option<(Vec<Simple>, Vec<Box<str>>)> = None;
        let start = p.at;
        // The tag goes first.
        let namespace = self.namespace(p);
        match namespace {
            Some(Ok(Some(n))) => out.push(Simple::Namespace(Some(n))),
            Some(Err(())) => out.push(Simple::Never("".into(), false)),
            Some(Ok(None)) | None => {}
        }
        match p.peek_raw() {
            Some(Token::Ident(name)) => {
                p.raw();
                let lower = name.to_ascii_lowercase();
                out.push(Simple::Tag {
                    name: (&**name).into(),
                    hash: hash(&lower),
                    lower: lower.into(),
                });
            }
            Some(Token::Delim('*')) => {
                p.raw();
            }
            _ if namespace.is_some() => return None,
            _ => {}
        }
        let explicit = p.at > start;
        while let Some(t) = p.peek_raw() {
            let only_pseudos = slotted.is_some() || before_part.is_some();
            let from = p.at;
            match t {
                Token::Hash(_, true) | Token::Delim('.' | '&') | Token::Bracket if only_pseudos => {
                    return None;
                }
                Token::Hash(name, true) => {
                    p.raw();
                    out.push(Simple::Id((&**name).into(), hash(name)));
                }
                Token::Delim('.') => {
                    p.raw();
                    match p.raw()? {
                        Token::Ident(name) => out.push(Simple::Class((&**name).into(), hash(name))),
                        _ => return None,
                    }
                }
                Token::Delim('&') => {
                    p.raw();
                    out.push(match &self.parent {
                        Some(parent) => Simple::Parent(parent.clone()),
                        None => Simple::State(PseudoClass::Scope),
                    });
                }
                Token::Bracket => {
                    p.raw();
                    let inner = p.inside();
                    out.push(self.attribute(inner)?);
                }
                Token::Colon => {
                    p.raw();
                    if p.peek_raw() == Some(&Token::Colon) {
                        p.raw();
                        if let Some(names) = self.part(p) {
                            if only_pseudos || pseudo.is_some() || self.in_function {
                                return None;
                            }
                            before_part = Some((std::mem::take(&mut out), names));
                            continue;
                        }
                        self.pseudo_element(p, pseudo, slotted, &mut out)?;
                    } else {
                        if slotted.is_some() {
                            return None;
                        }
                        self.pseudo_class(p, pseudo, &mut out)?;
                    }
                    if let Some(Simple::Never(text, _)) = out.last_mut().filter(|_| from < p.at)
                        && text.is_empty()
                    {
                        *text = p.slice(from, p.at).into();
                    }
                }
                Token::Space | Token::Comma | Token::Delim('>' | '+' | '~') => break,
                _ => return None,
            }
        }
        if p.at == start {
            return None;
        }
        if let Some((before, names)) = before_part {
            *part = Some(Arc::new(PartOf {
                names,
                simples: std::mem::replace(&mut out, before),
            }));
        }
        if let (false, Some(Some(n))) = (explicit && namespace.is_some(), &self.default) {
            // The default namespace also counts for what does not say a tag, but not inside `:is(.a)`.
            if explicit || !self.in_function {
                out.push(Simple::Namespace(Some(*n)));
            }
        }
        Some(out)
    }

    fn attribute(&self, mut p: Parser) -> Option<Simple> {
        p.skip_spaces();
        let namespace = self.namespace(&mut p);
        let name = p.any_ident()?;
        let mut a = Attribute {
            name: name.to_ascii_lowercase().into(),
            exact: name.into(),
            operator: Operator::Exists,
            value: "".into(),
            ignore_case: None,
            any_namespace: matches!(namespace, Some(Ok(_))),
        };
        if p.at_end() {
            return Some(Simple::Attribute(Box::new(a)));
        }
        a.operator = match p.next()? {
            Token::Delim('=') => Operator::Equals,
            Token::Delim(c) => {
                let o = match c {
                    '~' => Operator::Includes,
                    '|' => Operator::Dash,
                    '^' => Operator::Prefix,
                    '$' => Operator::Suffix,
                    '*' => Operator::Contains,
                    _ => return None,
                };
                (*p.raw()? == Token::Delim('=')).then_some(o)?
            }
            _ => return None,
        };
        a.value = p.string().or_else(|| p.any_ident())?.into();
        a.ignore_case = match p.one_of(&["i", "s"]) {
            Some(0) => Some(true),
            Some(_) => Some(false),
            None => None,
        };
        p.at_end().then(|| Simple::Attribute(Box::new(a)))
    }

    /// The names of `part(…)`, if that is what comes.
    fn part(&self, p: &mut Parser) -> Option<Vec<Box<str>>> {
        p.attempt(|p| match p.raw()? {
            Token::Function(name) if name.eq_ignore_ascii_case("part") => {
                let mut inner = p.inside();
                let names = inner.many(|p| p.any_ident().map(Box::from))?;
                inner.at_end().then_some(names)
            }
            _ => None,
        })
    }

    fn pseudo_element(
        &self,
        p: &mut Parser,
        pseudo: &mut Option<Pseudo>,
        slotted: &mut Option<Arc<List>>,
        out: &mut Vec<Simple>,
    ) -> Option<()> {
        if self.in_function || pseudo.is_some() {
            return None;
        }
        match p.raw()? {
            Token::Ident(name) => {
                let name = name.to_ascii_lowercase();
                if let Some(kind) =
                    Pseudo::from_keyword(&name).filter(|_| !name.starts_with("-internal-"))
                {
                    *pseudo = Some(kind);
                    return Some(());
                }
                let known = matches!(
                    &*name,
                    "cue"
                        | "grammar-error"
                        | "spelling-error"
                        | "target-text"
                        | "view-transition"
                        | "-moz-focus-inner"
                        | "-moz-selection"
                        | "-moz-placeholder"
                        | "-ms-expand"
                        | "-ms-clear"
                        | "scroll-marker"
                        | "scroll-marker-group"
                        | "checkmark"
                        | "picker-icon"
                        | "column"
                );
                // Any other of WebKit is valid, as they were never written down.
                (known || name.starts_with("-webkit-"))
                    .then(|| out.push(Simple::Never("".into(), false)))
            }
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                let mut inner = p.inside();
                match &*name {
                    "slotted" => {
                        let reader = self.inside()?;
                        inner.skip_spaces();
                        let c = reader.complex(&mut inner, false)?;
                        if c.parts.len() != 1 || !inner.at_end() {
                            return None;
                        }
                        *slotted = Some(Arc::new(List(vec![c])));
                    }
                    "highlight"
                    | "cue"
                    | "view-transition-group"
                    | "view-transition-image-pair"
                    | "view-transition-old"
                    | "view-transition-new"
                    | "picker"
                    | "scroll-button" => {
                        out.push(Simple::Never("".into(), false));
                    }
                    _ => return None,
                }
                Some(())
            }
            _ => None,
        }
    }

    fn pseudo_class(
        &self,
        p: &mut Parser,
        pseudo: &mut Option<Pseudo>,
        out: &mut Vec<Simple>,
    ) -> Option<()> {
        match p.raw()? {
            Token::Ident(name) => {
                let name = name.to_ascii_lowercase();
                if pseudo.is_some() {
                    // Of a piece of a control: how it is now is not known, so it is as if it never was.
                    let state = PseudoClass::from_keyword(&name).is_some_and(|s| {
                        use PseudoClass::*;
                        matches!(
                            s,
                            Hover
                                | Active
                                | Focus
                                | FocusVisible
                                | FocusWithin
                                | Enabled
                                | Disabled
                        )
                    });
                    let bar = matches!(
                        &*name,
                        "horizontal"
                            | "vertical"
                            | "start"
                            | "end"
                            | "increment"
                            | "decrement"
                            | "single-button"
                            | "double-button"
                            | "no-button"
                            | "corner-present"
                            | "window-inactive"
                    );
                    return (state || bar).then(|| out.push(Simple::Never("".into(), true)));
                }
                let nth = |from_end, of_type| Nth {
                    step: 0,
                    offset: 1,
                    from_end,
                    of_type,
                    of: None,
                };
                match &*name {
                    "before" | "after" | "first-line" | "first-letter" => {
                        if self.in_function {
                            return None;
                        }
                        *pseudo = Pseudo::from_keyword(&name);
                    }
                    "first-child" => out.push(Simple::Nth(Box::new(nth(false, false)))),
                    "last-child" => out.push(Simple::Nth(Box::new(nth(true, false)))),
                    "first-of-type" => out.push(Simple::Nth(Box::new(nth(false, true)))),
                    "last-of-type" => out.push(Simple::Nth(Box::new(nth(true, true)))),
                    "only-child" | "only-of-type" => {
                        let of_type = name.ends_with("type");
                        out.push(Simple::Nth(Box::new(nth(false, of_type))));
                        out.push(Simple::Nth(Box::new(nth(true, of_type))));
                    }
                    "host" => out.push(Simple::Host(None)),
                    "heading" => out.push(Simple::Heading([].into())),
                    _ => out.push(Simple::State(PseudoClass::from_keyword(&name)?)),
                }
                Some(())
            }
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                let mut inner = p.inside();
                if pseudo.is_some() {
                    return None;
                }
                let reader = self.inside()?;
                out.push(match &*name {
                    "is" | "-webkit-any" | "-moz-any" => {
                        Simple::Is(Arc::new(reader.forgiving_list(inner)))
                    }
                    "where" => Simple::Where(Arc::new(reader.forgiving_list(inner))),
                    "not" => Simple::Not(Arc::new(reader.list(inner)?)),
                    "has" => {
                        if self.in_has {
                            return None;
                        }
                        let reader = Self {
                            in_has: true,
                            ..reader
                        };
                        let list = inner.list(|p| reader.relative(p))?;
                        inner.at_end().then(|| Simple::Has(Arc::new(List(list))))?
                    }
                    "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                        let (step, offset) = an_plus_b(&mut inner)?;
                        let of_type = name.ends_with("of-type");
                        let of = if !of_type && inner.ident("of") {
                            Some(Arc::new(reader.list(inner)?))
                        } else {
                            inner.at_end().then_some(())?;
                            None
                        };
                        let from_end = name.starts_with("nth-last");
                        Simple::Nth(Box::new(Nth {
                            step,
                            offset,
                            from_end,
                            of_type,
                            of,
                        }))
                    }
                    "lang" => {
                        let list =
                            inner.list(|p| p.any_ident().or_else(|| p.string()).map(Box::from))?;
                        inner.at_end().then(|| Simple::Lang(list.into()))?
                    }
                    "dir" => {
                        let word = inner.any_ident()?;
                        inner.at_end().then_some(())?;
                        match () {
                            () if word.eq_ignore_ascii_case("ltr") => Simple::Dir(false),
                            () if word.eq_ignore_ascii_case("rtl") => Simple::Dir(true),
                            () => Simple::Never("".into(), false),
                        }
                    }
                    "host" => {
                        inner.skip_spaces();
                        let c = reader.complex(&mut inner, false)?;
                        (c.parts.len() == 1 && inner.at_end())
                            .then(|| Simple::Host(Some(Arc::new(List(vec![c])))))?
                    }
                    "heading" => {
                        let levels = inner.list(|p| {
                            p.skip_spaces();
                            let Token::Number(v, true) = p.raw()? else {
                                return None;
                            };
                            Some(*v as i32)
                        })?;
                        inner.at_end().then(|| Simple::Heading(levels.into()))?
                    }
                    "state" => {
                        let name = inner.any_ident()?;
                        inner
                            .at_end()
                            .then(|| Simple::Custom((&*name).into(), hash(name)))?
                    }
                    "host-context" | "active-view-transition-type" => {
                        Simple::Never("".into(), false)
                    }
                    _ => return None,
                });
                Some(())
            }
            _ => None,
        }
    }
}

fn mentions_parent(s: &Simple) -> bool {
    let inside = |l: &List| {
        l.0.iter().any(|c| {
            c.parts
                .iter()
                .any(|p| p.simples.iter().any(mentions_parent))
        })
    };
    match s {
        Simple::Parent(_) => true,
        Simple::Is(l) | Simple::Where(l) | Simple::Not(l) | Simple::Has(l) => inside(l),
        Simple::Nth(n) => n.of.as_ref().is_some_and(|l| inside(l)),
        _ => false,
    }
}

fn finish(
    parts: Vec<(Option<Combinator>, Vec<Simple>)>,
    pseudo: Option<Pseudo>,
    slotted: Option<Arc<List>>,
    part: Option<Arc<PartOf>>,
) -> Complex {
    let mut parts: Vec<Compound> = parts
        .into_iter()
        .map(|(combinator, simples)| Compound {
            simples,
            combinator,
        })
        .collect();
    parts.reverse();
    let mut count = [0u32; 3];
    let mut add = |s: u32| {
        for (n, c) in count.iter_mut().enumerate() {
            *c += s >> (20 - 10 * n) & 0x3ff;
        }
    };
    for s in parts.iter_mut().flat_map(|p| {
        // The quickest to say no go first.
        p.simples.sort_by_key(cost);
        p.simples.iter()
    }) {
        add(specificity(s));
    }
    if pseudo.is_some() || slotted.is_some() {
        add(1);
    }
    if let Some(p) = &part {
        add(1);
        p.simples.iter().for_each(|s| add(specificity(s)));
    }
    if let Some(l) = &slotted {
        add(l.specificity());
    }
    let [a, b, c] = count.map(|c| c.min(0x3ff));
    Complex {
        parts,
        pseudo,
        slotted,
        part,
        specificity: a << 20 | b << 10 | c,
    }
}

fn cost(s: &Simple) -> u8 {
    match s {
        Simple::Never(..) => 0,
        Simple::Tag { .. } | Simple::Namespace(_) => 1,
        Simple::Id(..) => 2,
        Simple::Class(..) => 3,
        Simple::State(_)
        | Simple::Custom(..)
        | Simple::Dir(_)
        | Simple::Host(_)
        | Simple::Heading(_) => 4,
        Simple::Attribute(_) | Simple::Lang(_) => 5,
        Simple::Nth(_) => 6,
        Simple::Is(_) | Simple::Where(_) | Simple::Not(_) | Simple::Parent(_) => 7,
        Simple::Has(_) => 8,
    }
}

fn specificity(s: &Simple) -> u32 {
    const CLASS: u32 = 1 << 10;
    match s {
        Simple::Tag { .. } => 1,
        Simple::Id(..) => 1 << 20,
        Simple::Namespace(_) | Simple::Where(_) | Simple::Never(..) => 0,
        Simple::Is(l) | Simple::Not(l) | Simple::Has(l) | Simple::Parent(l) => l.specificity(),
        Simple::Nth(n) => CLASS + n.of.as_ref().map_or(0, |l| l.specificity()),
        Simple::Host(l) => CLASS + l.as_ref().map_or(0, |l| l.specificity()),
        Simple::Class(..)
        | Simple::Attribute(_)
        | Simple::State(_)
        | Simple::Custom(..)
        | Simple::Lang(_)
        | Simple::Dir(_)
        | Simple::Heading(_) => CLASS,
    }
}

/// `2n+1`, `odd`, `-n + 3`… The tokens do not fall where one would think.
pub(crate) fn an_plus_b(p: &mut Parser) -> Option<(i32, i32)> {
    // What is left after the `n`: nothing, `+ 1`, `- 1`, `+1` or, if it ended in `-`, only a number without sign.
    fn rest(p: &mut Parser, step: i32, dash: bool) -> Option<(i32, i32)> {
        let unsigned = |p: &mut Parser| {
            p.attempt(|p| {
                p.skip_spaces();
                let first = p.text[p.tokens.get(p.at)?.start as usize..]
                    .chars()
                    .next()?;
                match p.raw()? {
                    Token::Number(v, true) if first.is_ascii_digit() => Some(*v as i32),
                    _ => None,
                }
            })
        };
        if dash {
            return Some((step, -unsigned(p)?));
        }
        if p.delim('+') {
            return Some((step, unsigned(p)?));
        }
        if p.delim('-') {
            return Some((step, -unsigned(p)?));
        }
        // It has to have its sign.
        let signed = p.attempt(|p| {
            p.skip_spaces();
            let first = p.text[p.tokens.get(p.at)?.start as usize..]
                .chars()
                .next()?;
            match p.raw()? {
                Token::Number(v, true) if matches!(first, '+' | '-') => Some(*v as i32),
                _ => None,
            }
        });
        Some((step, signed.unwrap_or(0)))
    }
    // `n`, `n-` or `n-3`.
    fn after_n(p: &mut Parser, step: i32, name: &str) -> Option<(i32, i32)> {
        let tail = name.strip_prefix(['n', 'N'])?;
        if tail.is_empty() {
            return rest(p, step, false);
        }
        if tail == "-" {
            return rest(p, step, true);
        }
        let digits = tail.strip_prefix('-')?;
        digits.bytes().all(|b| b.is_ascii_digit()).then_some(())?;
        Some((step, -digits.parse::<i32>().unwrap_or(i32::MAX)))
    }
    p.skip_spaces();
    match p.raw()? {
        Token::Number(v, true) => Some((0, *v as i32)),
        Token::Dimension(v, true, unit) => after_n(p, *v as i32, unit),
        Token::Ident(i) if i.eq_ignore_ascii_case("odd") => Some((2, 1)),
        Token::Ident(i) if i.eq_ignore_ascii_case("even") => Some((2, 0)),
        Token::Ident(i) => match i.strip_prefix('-') {
            Some(i) => after_n(p, -1, i),
            None => after_n(p, 1, i),
        },
        // `+n`, together.
        Token::Delim('+') => match p.raw()? {
            Token::Ident(i) if !i.starts_with('-') => after_n(p, 1, i),
            _ => None,
        },
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------- writing

impl std::fmt::Display for Selector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = String::new();
        self.list.write(&mut out);
        f.write_str(&out)
    }
}

impl List {
    pub fn write(&self, out: &mut String) {
        for (n, c) in self.0.iter().enumerate() {
            if n > 0 {
                out.push_str(", ");
            }
            c.write(out, false);
        }
    }
}

impl Complex {
    fn write(&self, out: &mut String, relative: bool) {
        let count = self.parts.len();
        for (n, part) in self.parts.iter().enumerate().rev() {
            let implicit = relative && n + 1 == count;
            if !implicit {
                let bare = self.pseudo.is_none() && self.slotted.is_none() && self.part.is_none();
                let alone = part.simples.is_empty() && (n > 0 || bare);
                if alone {
                    out.push('*');
                }
                write_compound(&part.simples, out);
            }
            if n > 0 {
                let combinator = match self.parts[n - 1].combinator {
                    Some(Combinator::Child) => " > ",
                    Some(Combinator::Next) => " + ",
                    Some(Combinator::Later) => " ~ ",
                    _ => " ",
                };
                out.push_str(if implicit {
                    combinator.trim_start()
                } else {
                    combinator
                });
            }
        }
        if let Some(l) = &self.slotted {
            out.push_str("::slotted(");
            l.write(out);
            out.push(')');
        }
        if let Some(p) = &self.part {
            out.push_str("::part(");
            for (n, name) in p.names.iter().enumerate() {
                if n > 0 {
                    out.push(' ');
                }
                write_ident(name, out);
            }
            out.push(')');
            write_compound(&p.simples, out);
        }
        if let Some(p) = self.pseudo {
            out.push_str("::");
            out.push_str(p.keyword());
        }
        for s in self.parts.first().iter().flat_map(|p| &p.simples) {
            if let Simple::Never(text, true) = s {
                out.push_str(text);
            }
        }
    }
}

fn write_compound(simples: &[Simple], out: &mut String) {
    let list = |name: &str, l: &List, out: &mut String| {
        out.push_str(name);
        l.write(out);
        out.push(')');
    };
    for s in simples {
        match s {
            Simple::Tag { name, .. } => write_ident(name, out),
            Simple::Namespace(_) => {}
            Simple::Id(n, _) => {
                out.push('#');
                write_ident(n, out);
            }
            Simple::Class(n, _) => {
                out.push('.');
                write_ident(n, out);
            }
            Simple::Attribute(a) => {
                out.push('[');
                if a.any_namespace {
                    out.push_str("*|");
                }
                write_ident(&a.exact, out);
                if a.operator != Operator::Exists {
                    out.push_str(match a.operator {
                        Operator::Exists | Operator::Equals => "=",
                        Operator::Includes => "~=",
                        Operator::Dash => "|=",
                        Operator::Prefix => "^=",
                        Operator::Suffix => "$=",
                        Operator::Contains => "*=",
                    });
                    write_string(&a.value, out);
                    match a.ignore_case {
                        Some(true) => out.push_str(" i"),
                        Some(false) => out.push_str(" s"),
                        None => {}
                    }
                }
                out.push(']');
            }
            Simple::Is(l) => list(":is(", l, out),
            Simple::Where(l) => list(":where(", l, out),
            Simple::Not(l) => list(":not(", l, out),
            Simple::Has(l) => {
                out.push_str(":has(");
                for (n, c) in l.0.iter().enumerate() {
                    if n > 0 {
                        out.push_str(", ");
                    }
                    c.write(out, true);
                }
                out.push(')');
            }
            Simple::Nth(n) => write_nth(n, out),
            Simple::State(s) => {
                out.push(':');
                out.push_str(s.keyword());
            }
            Simple::Lang(l) => {
                out.push_str(":lang(");
                for (n, l) in l.iter().enumerate() {
                    if n > 0 {
                        out.push_str(", ");
                    }
                    write_ident(l, out);
                }
                out.push(')');
            }
            Simple::Dir(rtl) => out.push_str(if *rtl { ":dir(rtl)" } else { ":dir(ltr)" }),
            Simple::Custom(name, _) => {
                out.push_str(":state(");
                write_ident(name, out);
                out.push(')');
            }
            Simple::Parent(_) => out.push('&'),
            Simple::Host(None) => out.push_str(":host"),
            Simple::Host(Some(l)) => list(":host(", l, out),
            Simple::Heading(levels) => {
                out.push_str(":heading");
                if !levels.is_empty() {
                    let levels: Vec<String> = levels.iter().map(i32::to_string).collect();
                    out.push_str(&format!("({})", levels.join(", ")));
                }
            }
            Simple::Never(_, true) => {}
            Simple::Never(text, _) => out.push_str(if text.is_empty() { ":not(*)" } else { text }),
        }
    }
}

fn write_nth(n: &Nth, out: &mut String) {
    if n.step == 0 && n.offset == 1 && n.of.is_none() {
        out.push_str(match (n.from_end, n.of_type) {
            (false, false) => ":first-child",
            (true, false) => ":last-child",
            (false, true) => ":first-of-type",
            (true, true) => ":last-of-type",
        });
        return;
    }
    out.push_str(match (n.from_end, n.of_type) {
        (false, false) => ":nth-child(",
        (true, false) => ":nth-last-child(",
        (false, true) => ":nth-of-type(",
        (true, true) => ":nth-last-of-type(",
    });
    match n.step {
        0 => {}
        1 => out.push('n'),
        -1 => out.push_str("-n"),
        s => out.push_str(&format!("{s}n")),
    }
    if n.step == 0 {
        out.push_str(&n.offset.to_string());
    } else if n.offset != 0 {
        out.push_str(&format!("{:+}", n.offset));
    }
    if let Some(l) = &n.of {
        out.push_str(" of ");
        l.write(out);
    }
    out.push(')');
}
