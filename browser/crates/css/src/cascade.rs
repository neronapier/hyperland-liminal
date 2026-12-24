//! From the declarations that reach an element to its computed style.
use crate::color::Color;
use crate::context::{Context, Root};
use crate::custom::CustomProperties;
use crate::declaration::{
    Declaration, Declarations, Declared, Property, Unparsed, Wide, find_shorthand, read_parts,
};
use crate::engine::Environment;
use crate::kinds::FontSize;
use crate::parser::{Options, Parser};
use crate::properties::{Id, Value};
use crate::rules::{QuickMap, Traits};
use crate::sheet::Origin;
use crate::style::*;
use crate::tokens::tokenize;
use crate::values::{Length, Repr};
use crate::variables::{Budget, Registered, put_values, resolve_custom};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Where some declarations come from. In this order when they are not important.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Level {
    Browser,
    User,
    /// Attributes such as `width` or `bgcolor`.
    Hints,
    /// What a shadow tree says of its host, or of what is put in its slots.
    Shadow,
    Author,
    /// The `style` attribute.
    Inline,
    /// What is said from outside of a shadow tree of something inside, with `::part()`.
    Part,
}

impl Level {
    pub fn of(origin: Origin) -> Self {
        match origin {
            Origin::Browser => Self::Browser,
            Origin::User => Self::User,
            Origin::Author => Self::Author,
        }
    }
    /// For `revert`: hints and `style` are of the author too.
    fn origin(self) -> u8 {
        match self {
            Self::Browser => 0,
            Self::User => 1,
            _ => 2,
        }
    }
}

/// One rule that matched.
#[derive(Clone, Copy)]
pub(crate) struct Block<'a> {
    pub declarations: &'a Declarations,
    pub traits: Traits,
    pub level: Level,
    pub layer: u32,
}

/// What is shared by all the elements of an update.
pub(crate) struct Shared<'a> {
    pub environment: &'a Environment,
    pub registered: &'a Registered,
    pub budget: Budget,
    /// What was read of the declarations with variables, by themselves and by the values of those.
    pub parsed: RefCell<QuickMap<(usize, usize), Parsed>>,
}

/// With what keeps the key from being used again for something else.
pub(crate) struct Parsed {
    declarations: Arc<Vec<Declaration>>,
    _alive: (Arc<Unparsed>, Arc<CustomProperties>),
}

/// Where the element is.
pub(crate) struct Place<'a> {
    pub parent: Option<&'a ComputedStyle>,
    pub root: Option<Root>,
    /// Of the nearest containers.
    pub container: (Option<f32>, Option<f32>),
    /// Its parent, without counting those with `display: contents`, is a flex or grid container.
    pub blockify: bool,
    /// A `<th>`: it goes in the center if nobody says otherwise.
    pub is_header_cell: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Uses {
    /// It takes from its parent something that is not inherited by itself.
    pub parent: bool,
    pub container: bool,
}

const WORDS: usize = Id::ALL.len().div_ceil(64);

struct Set([u64; WORDS]);
impl Set {
    fn has(&self, id: Id) -> bool {
        self.0[id as usize / 64] >> (id as usize % 64) & 1 == 1
    }
    fn add(&mut self, id: Id) {
        self.0[id as usize / 64] |= 1 << (id as usize % 64);
    }
}

/// The declaration that wins for each property.
struct Winners<'a> {
    by_id: Vec<Option<&'a Declaration>>,
    decided: Set,
    /// Those that said `revert`: only what is weaker than this counts for them.
    reverted: Vec<(Id, Bound)>,
}

/// Exclusive.
#[derive(Clone, Copy, PartialEq)]
enum Bound {
    Origin(u8),
    Layer(Level, u32),
}

impl Bound {
    fn allows(self, b: &Block) -> bool {
        match self {
            Self::Origin(o) => b.level.origin() < o,
            Self::Layer(level, layer) => (b.level, b.layer) < (level, layer),
        }
    }
}

/// From the strongest to the weakest. `blocks` goes from the weakest to the strongest, as normal declarations.
fn strongest_first<'a, 'b>(blocks: &'b [Block<'a>], f: &mut dyn FnMut(&'b Block<'a>, bool)) {
    if blocks.iter().any(|b| b.traits.important) {
        for level in [Level::Browser, Level::User, Level::Shadow] {
            blocks
                .iter()
                .rev()
                .filter(|b| b.level == level && b.traits.important)
                .for_each(|b| f(b, true));
        }
        blocks
            .iter()
            .filter(|b| b.level == Level::Inline && b.traits.important)
            .for_each(|b| f(b, true));
        for level in [Level::Author, Level::Part] {
            // Among layers, the first one is the strongest.
            let mut author: Vec<&Block> = blocks
                .iter()
                .rev()
                .filter(|b| b.level == level && b.traits.important)
                .collect();
            author.sort_by_key(|b| b.layer);
            author.into_iter().for_each(|b| f(b, true));
        }
    }
    blocks
        .iter()
        .rev()
        .filter(|b| b.traits.normal)
        .for_each(|b| f(b, false));
}

fn find_custom(blocks: &[Block]) -> BTreeMap<Arc<str>, (Declared, bool)> {
    let mut out: BTreeMap<Arc<str>, (Declared, bool)> = BTreeMap::new();
    let mut reverted: Vec<(Arc<str>, Bound)> = vec![];
    strongest_first(blocks, &mut |b, important| {
        if !b.traits.custom {
            return;
        }
        for d in b
            .declarations
            .items
            .iter()
            .filter(|d| d.important == important)
        {
            let Property::Custom(name) = &d.property else {
                continue;
            };
            match out.get(name) {
                Some((_, false)) => continue,
                Some(_) if !reverted.iter().any(|r| r.0 == *name && r.1.allows(b)) => continue,
                _ => {}
            }
            let bound = match &d.value {
                Declared::Wide(Wide::Revert) => Some(Bound::Origin(b.level.origin())),
                Declared::Wide(Wide::RevertLayer) => Some(Bound::Layer(b.level, b.layer)),
                _ => None,
            };
            if let Some(bound) = bound {
                reverted.retain(|r| r.0 != *name);
                reverted.push((name.clone(), bound));
            }
            out.insert(name.clone(), (d.value.clone(), bound.is_some()));
        }
    });
    out
}

impl<'a> Winners<'a> {
    fn find(blocks: &[Block<'a>], mode: WritingMode, direction: Direction) -> Self {
        let mut w = Self {
            by_id: vec![None; Id::ALL.len()],
            decided: Set([0; WORDS]),
            reverted: vec![],
        };
        strongest_first(blocks, &mut |b, important| {
            // Inside of a rule the last one wins, and here the first one does.
            for d in b
                .declarations
                .items
                .iter()
                .rev()
                .filter(|d| d.important == important)
            {
                let id = match &d.property {
                    Property::Longhand(id) => *id,
                    Property::Custom(_) => continue,
                    p => match p.logical() {
                        Some(l) => l.resolve(mode, direction),
                        None => continue,
                    },
                };
                if w.decided.has(id) {
                    continue;
                }
                if !w.reverted.is_empty() {
                    let bound = w.reverted.iter().find(|r| r.0 == id);
                    if bound.is_some_and(|r| !r.1.allows(b)) {
                        continue;
                    }
                }
                let bound = match &d.value {
                    Declared::Wide(Wide::Revert) => Bound::Origin(b.level.origin()),
                    Declared::Wide(Wide::RevertLayer) => Bound::Layer(b.level, b.layer),
                    _ => {
                        w.by_id[id as usize] = Some(d);
                        w.decided.add(id);
                        continue;
                    }
                };
                w.reverted.retain(|r| r.0 != id);
                w.reverted.push((id, bound));
            }
        });
        w
    }

    fn get(&self, id: Id) -> Option<&'a Declaration> {
        self.by_id[id as usize]
    }
}

struct Applying<'a, 'b> {
    shared: &'b Shared<'a>,
    parent: &'b ComputedStyle,
    uses: Uses,
}

const RESET_WIDTHS: [(Id, Id); 6] = [
    (Id::BorderTopStyle, Id::BorderTopWidth),
    (Id::BorderRightStyle, Id::BorderRightWidth),
    (Id::BorderBottomStyle, Id::BorderBottomWidth),
    (Id::BorderLeftStyle, Id::BorderLeftWidth),
    (Id::OutlineStyle, Id::OutlineWidth),
    (Id::ColumnRuleStyle, Id::ColumnRuleWidth),
];

impl Applying<'_, '_> {
    fn initial(&self, id: Id, s: &mut ComputedStyle) {
        // `medium`; whether there is a line at all is seen at the end.
        if let Some(width) = medium(id, s) {
            *width = Length::px(3.0);
        } else {
            id.copy(ComputedStyle::initial(), s);
        }
    }

    fn inherit(&mut self, id: Id, s: &mut ComputedStyle) {
        self.uses.parent |= !id.is_inherited();
        id.copy(self.parent, s);
    }

    fn unset(&mut self, id: Id, s: &mut ComputedStyle) {
        if id.is_inherited() {
            self.inherit(id, s)
        } else {
            self.initial(id, s)
        }
    }

    fn apply(&mut self, id: Id, d: &Declaration, cx: &Context, s: &mut ComputedStyle) {
        self.apply_value(id, &d.property, &d.value, cx, s, 0);
    }

    fn apply_value(
        &mut self,
        id: Id,
        property: &Property,
        value: &Declared,
        cx: &Context,
        s: &mut ComputedStyle,
        depth: u32,
    ) {
        match value {
            Declared::Value(v) if v.id() == id => {
                // `currentcolor` in `color` itself is the one of the parent.
                if let Value::Color(c) = v
                    && c.is_current()
                {
                    return self.inherit(id, s);
                }
                if let Value::FontSize(size) = v {
                    return font_size(size, cx, s);
                }
                v.apply(cx, s);
            }
            // The logical properties read the values of the first of those they can be.
            Declared::Value(v) => apply_as(id, v, cx, s),
            Declared::Omitted | Declared::Wide(Wide::Initial) => self.initial(id, s),
            Declared::Wide(Wide::Inherit) => self.inherit(id, s),
            Declared::Wide(_) => self.unset(id, s),
            Declared::Unparsed(u) if depth == 0 => {
                let all = self.read(u, property, cx, &s.custom);
                match all.iter().find(|d| d.property == *property) {
                    Some(d) => self.apply_value(id, property, &d.value, cx, s, 1),
                    None => self.unset(id, s),
                }
            }
            Declared::Unparsed(_) | Declared::Custom(..) => {}
        }
    }

    /// What it says once the variables are known.
    fn read(
        &self,
        u: &Arc<Unparsed>,
        property: &Property,
        cx: &Context,
        custom: &Arc<CustomProperties>,
    ) -> Arc<Vec<Declaration>> {
        let key = (Arc::as_ptr(u) as usize, Arc::as_ptr(custom) as usize);
        if let Some(p) = self.shared.parsed.borrow().get(&key) {
            return p.declarations.clone();
        }
        let mut out = vec![];
        let mut depends = false;
        if let Some(text) = put_values(&u.text, custom, &self.shared.budget) {
            let tokens = tokenize(&text);
            let wanted = Cell::new(false);
            let options = Options {
                quirks: u.quirks,
                base: u.base.as_ref(),
                wanted: Some(&wanted),
                ..Default::default()
            };
            let shorthand = u.shorthand.and_then(find_shorthand);
            let longhand = if shorthand.is_some() {
                None
            } else {
                Some(property)
            };
            let parts: Vec<Property> =
                shorthand.map_or_else(|| vec![property.clone()], |s| s.parts.to_vec());
            let mut p = Parser::new(&text, &tokens, options);
            // A variable can also be `inherit`.
            let wide = p.attempt(|p| Wide::from_name(p.any_ident()?).filter(|_| p.at_end()));
            if let Some(w) = wide {
                // To go back to another origin it is too late.
                out.extend(parts.into_iter().map(|property| Declaration {
                    property,
                    value: Declared::Wide(w),
                    important: false,
                }));
            } else if crate::declaration::scan(p).is_some()
                && !read_parts(longhand, shorthand, p, false, &mut out)
            {
                out.clear();
                if wanted.get() {
                    depends = true;
                    let options = Options {
                        context: Some(cx),
                        wanted: None,
                        ..options
                    };
                    let p = Parser::new(&text, &tokens, options);
                    if !read_parts(longhand, shorthand, p, false, &mut out) {
                        out.clear();
                    }
                }
            }
        }
        let declarations = Arc::new(out);
        // What depends on the font of the element is only good for it.
        if !depends {
            let kept = Parsed {
                declarations: declarations.clone(),
                _alive: (u.clone(), custom.clone()),
            };
            self.shared.parsed.borrow_mut().insert(key, kept);
        }
        declarations
    }
}

fn medium(id: Id, s: &mut ComputedStyle) -> Option<&mut Length> {
    Some(match id {
        Id::BorderTopWidth => &mut Arc::make_mut(&mut s.border).width.top,
        Id::BorderRightWidth => &mut Arc::make_mut(&mut s.border).width.right,
        Id::BorderBottomWidth => &mut Arc::make_mut(&mut s.border).width.bottom,
        Id::BorderLeftWidth => &mut Arc::make_mut(&mut s.border).width.left,
        Id::OutlineWidth => &mut Arc::make_mut(&mut s.border).outline_width,
        Id::ColumnRuleWidth => &mut Arc::make_mut(&mut s.layout).columns.rule_width.0,
        _ => return None,
    })
}

/// A value read for one side, put in another.
fn apply_as(id: Id, v: &Value, cx: &Context, s: &mut ComputedStyle) {
    if let Some(v) = v.renamed(id) {
        v.apply(cx, s);
    }
}

fn is_monospace(f: &Font) -> bool {
    *f.family == [FontFamily::Generic(GenericFamily::Monospace)]
}

fn medium_size(e: &Environment, f: &Font) -> f32 {
    if is_monospace(f) {
        e.monospace_size
    } else {
        e.font_size
    }
}

fn font_size(v: &FontSize, cx: &Context, s: &mut ComputedStyle) {
    let parent = cx.parent_font;
    let base = medium_size(cx.environment, &s.font);
    let relative = |factor: f32| match parent.size_keyword {
        Some(k) => (k * factor * base, Some(k * factor)),
        None => (parent.size * factor, None),
    };
    let (size, keyword) = match v {
        FontSize::Keyword(k) => (k * base, Some(*k)),
        FontSize::Larger => relative(1.2),
        FontSize::Smaller => relative(1.0 / 1.2),
        FontSize::Length(Length(Repr::Percent(p))) => relative(*p),
        FontSize::Length(Length(Repr::Unit(n, crate::calc::Unit::Em))) => relative(*n),
        FontSize::Length(_) => {
            let mut size = 0.0;
            crate::css::Field::set(v, cx, &mut size);
            (size, None)
        }
    };
    let f = Arc::make_mut(&mut s.font);
    f.size = size.clamp(0.0, 10_000.0);
    f.size_keyword = keyword;
}

/// In pixels, for `lh`.
pub(crate) fn line_height(s: &Font, e: &Environment) -> f32 {
    match &s.line_height {
        LineHeight::Number(n) => n * s.size,
        LineHeight::Length(l) => l.resolve(s.size),
        LineHeight::Normal => e.metrics.measure(s).line_height,
    }
}

/// `blocks`, from the weakest to the strongest.
pub(crate) fn compute(blocks: &[Block], place: &Place, shared: &Shared) -> (ComputedStyle, Uses) {
    let e = shared.environment;
    let root_parent;
    let parent = match place.parent {
        Some(p) => p,
        None => {
            let mut p = ComputedStyle::initial().clone();
            if p.font.size != e.font_size {
                Arc::make_mut(&mut p.font).size = e.font_size;
            }
            root_parent = p;
            &root_parent
        }
    };
    let initial = ComputedStyle::initial();
    let mut s = ComputedStyle {
        font: parent.font.clone(),
        text: parent.text.clone(),
        svg: parent.svg.clone(),
        custom: parent.custom.clone(),
        ..initial.clone()
    };
    let mut a = Applying {
        shared,
        parent,
        uses: Uses::default(),
    };
    let parent_font = parent.font.clone();
    let parent_line = Cell::new(None);
    let black = || crate::color::Absolute::BLACK;
    let context = |line: f32, s: &ComputedStyle| ContextParts {
        line,
        vertical: s.text.writing_mode != WritingMode::HorizontalTb,
        dark: s.text.dark,
    };
    // Measuring a font can be slow: only when somebody asks for a line.
    let line_of_parent = || match parent_line.get() {
        Some(l) => l,
        None => {
            let l = line_height(&parent_font, e);
            parent_line.set(Some(l));
            l
        }
    };
    macro_rules! context {
        ($font:expr, $line:expr, $color:expr) => {{
            let c = context($line, &s);
            Context {
                environment: e,
                font: $font,
                parent_font: &parent_font,
                root: place.root,
                line_height: c.line,
                vertical: c.vertical,
                dark: c.dark,
                color: $color,
                container: place.container,
                used_viewport: Cell::new(false),
                used_container: Cell::new(false),
            }
        }};
    }

    // Variables first: all the rest can use them.
    let custom = if blocks.iter().any(|b| b.traits.custom) {
        find_custom(blocks)
    } else {
        BTreeMap::new()
    };
    if !custom.is_empty() || shared.registered.values().any(|r| !r.inherits) {
        let cx = context!(&parent_font, line_of_parent(), black());
        s.custom = resolve_custom(
            &custom,
            &parent.custom,
            shared.registered,
            &cx,
            &shared.budget,
        );
    }
    // Then the direction of the text, that says which side each logical property is.
    let mut winners = Winners::find(blocks, s.text.writing_mode, s.text.direction);
    {
        let cx = context!(&parent_font, 0.0, black());
        for id in [Id::Direction, Id::WritingMode] {
            if let Some(d) = winners.get(id) {
                a.apply(id, d, &cx, &mut s);
            }
        }
    }
    let same = s.text.writing_mode == parent.text.writing_mode
        && s.text.direction == parent.text.direction;
    if !same && blocks.iter().any(|b| b.traits.logical) {
        winners = Winners::find(blocks, s.text.writing_mode, s.text.direction);
    }
    if let Some(d) = winners.get(Id::ColorScheme) {
        let cx = context!(&parent_font, 0.0, black());
        a.apply(Id::ColorScheme, d, &cx, &mut s);
        let scheme = &s.text.color_scheme;
        let dark = scheme.dark && (e.dark || !scheme.light);
        if dark != s.text.dark {
            Arc::make_mut(&mut s.text).dark = dark;
        }
        // Without a color, the root has the one of its scheme: the rest inherit it.
        if dark && place.parent.is_none() {
            Arc::make_mut(&mut s.text).color = Color::text_of_dark();
        }
    }

    // The font: here `em` is the one of the parent.
    {
        let line = if winners.get(Id::FontSize).is_some() {
            line_of_parent()
        } else {
            0.0
        };
        let cx = context!(&parent_font, line, black());
        for n in Id::FontFamily as usize..Id::LineHeight as usize {
            let id = Id::ALL[n];
            if let Some(d) = winners.get(id) {
                a.apply(id, d, &cx, &mut s);
            }
        }
        // The usual size is another in `monospace`, also when it is inherited.
        if winners.get(Id::FontSize).is_none()
            && let Some(k) = s.font.size_keyword
            && is_monospace(&s.font) != is_monospace(&parent_font)
        {
            let size = k * medium_size(e, &s.font);
            Arc::make_mut(&mut s.font).size = size;
        }
        a.uses.container |= cx.used_container.get();
    }
    let mut own_font = s.font.clone();
    if !shared.registered.is_empty() && custom.keys().any(|n| shared.registered.contains_key(n)) {
        // With a type, their `em` is already the one of this element.
        let cx = context!(&own_font, line_height(&own_font, e), black());
        s.custom = resolve_custom(
            &custom,
            &parent.custom,
            shared.registered,
            &cx,
            &shared.budget,
        );
    }
    if let Some(d) = winners.get(Id::LineHeight) {
        let cx = context!(&own_font, line_of_parent(), black());
        a.apply(Id::LineHeight, d, &cx, &mut s);
        own_font = s.font.clone();
    }
    if let Some(d) = winners.get(Id::Color) {
        let parent_color = parent.text.color.absolute(&black(), parent.text.dark);
        let cx = context!(&own_font, 0.0, parent_color);
        a.apply(Id::Color, d, &cx, &mut s);
    }

    // And the rest, in any order.
    let some_left = winners.decided.0.iter().any(|w| *w != 0);
    if some_left {
        let line = line_height(&own_font, e);
        let color = s.text.color.absolute(&black(), s.text.dark);
        let cx = context!(&own_font, line, color);
        // With a line and without a width, it is `medium`.
        for (style, width) in RESET_WIDTHS {
            if winners.get(style).is_some() && winners.get(width).is_none() {
                a.initial(width, &mut s);
            }
        }
        for (n, word) in winners.decided.0.iter().enumerate() {
            let mut word = *word;
            while word != 0 {
                let place = n * 64 + word.trailing_zeros() as usize;
                word &= word - 1;
                if place <= Id::Color as usize {
                    continue;
                }
                if let (Some(d), Some(id)) = (winners.by_id[place], Id::ALL.get(place)) {
                    a.apply(*id, d, &cx, &mut s);
                }
            }
        }
        a.uses.container |= cx.used_container.get();
    }
    adjust(&mut s, parent, place, &winners, e);
    (s, a.uses)
}

/// A style with the declarations of a frame of an animation on top, and which properties they are.
pub(crate) fn frame(
    base: &ComputedStyle,
    parent: Option<&ComputedStyle>,
    declarations: &Declarations,
    root: Option<Root>,
    shared: &Shared,
) -> (ComputedStyle, Vec<Id>) {
    let e = shared.environment;
    let parent = parent.unwrap_or(ComputedStyle::initial());
    let block = Block {
        declarations,
        traits: Traits::of(declarations),
        level: Level::Author,
        layer: u32::MAX,
    };
    let winners = Winners::find(&[block], base.text.writing_mode, base.text.direction);
    let mut a = Applying {
        shared,
        parent,
        uses: Uses::default(),
    };
    let mut s = base.clone();
    let mut ids = vec![];
    // First the font, that the rest depends on.
    for own in [false, true] {
        let font = if own {
            s.font.clone()
        } else {
            parent.font.clone()
        };
        let cx = Context {
            root,
            line_height: line_height(&font, e),
            vertical: s.text.writing_mode != WritingMode::HorizontalTb,
            dark: s.text.dark,
            color: s
                .text
                .color
                .absolute(&crate::color::Absolute::BLACK, s.text.dark),
            parent_font: &parent.font,
            ..Context::without_element(e, &font)
        };
        for id in Id::ALL {
            let is_font =
                (Id::FontFamily as usize..Id::LineHeight as usize).contains(&(*id as usize));
            if is_font != own
                && let Some(d) = winners.get(*id)
            {
                a.apply(*id, d, &cx, &mut s);
                ids.push(*id);
            }
        }
    }
    (s, ids)
}

struct ContextParts {
    line: f32,
    vertical: bool,
    dark: bool,
}

/// What some properties do to others once all of them are known.
fn adjust(
    s: &mut ComputedStyle,
    parent: &ComputedStyle,
    place: &Place,
    winners: &Winners,
    e: &Environment,
) {
    let some = |ids: &[Id]| ids.iter().any(|id| winners.get(*id).is_some());
    // There is no width without a line, and the ones there are fill whole pixels of the screen.
    let snap = |l: &mut Length, none: bool| {
        let v = l.as_px().unwrap_or(0.0) * e.scale;
        let v = if none {
            0.0
        } else if v > 0.0 && v < 1.0 {
            1.0
        } else {
            v.floor()
        };
        *l = Length::px(v / e.scale);
    };
    if RESET_WIDTHS[..5].iter().any(|(a, b)| some(&[*a, *b])) {
        let b = Arc::make_mut(&mut s.border);
        let no = |s: BorderStyle| matches!(s, BorderStyle::None | BorderStyle::Hidden);
        snap(&mut b.width.top, no(b.style.top));
        snap(&mut b.width.right, no(b.style.right));
        snap(&mut b.width.bottom, no(b.style.bottom));
        snap(&mut b.width.left, no(b.style.left));
        snap(&mut b.outline_width, b.outline_style == OutlineStyle::None);
    }
    if some(&[Id::ColumnRuleStyle, Id::ColumnRuleWidth]) {
        let c = &mut Arc::make_mut(&mut s.layout).columns;
        let none = matches!(c.rule_style, BorderStyle::None | BorderStyle::Hidden);
        snap(&mut c.rule_width.0, none);
    }
    let l = &s.layout;
    if l.overflow_x != l.overflow_y {
        let plain = |o: Overflow| matches!(o, Overflow::Visible | Overflow::Clip);
        // `clip` can go with anything.
        if plain(l.overflow_x) != plain(l.overflow_y) {
            let l = Arc::make_mut(&mut s.layout);
            for o in [&mut l.overflow_x, &mut l.overflow_y] {
                *o = match *o {
                    Overflow::Visible => Overflow::Auto,
                    o => o,
                };
            }
        }
    }
    let l = &s.layout;
    let out_of_flow = matches!(l.position, Position::Absolute | Position::Fixed);
    if l.float != Float::None || l.clear != Clear::None {
        let rtl = parent.text.direction == Direction::Rtl;
        let l = Arc::make_mut(&mut s.layout);
        l.float = match l.float {
            _ if out_of_flow => Float::None,
            Float::InlineStart if rtl => Float::Right,
            Float::InlineStart => Float::Left,
            Float::InlineEnd if rtl => Float::Left,
            Float::InlineEnd => Float::Right,
            f => f,
        };
        l.clear = match l.clear {
            Clear::InlineStart if rtl => Clear::Right,
            Clear::InlineStart => Clear::Left,
            Clear::InlineEnd if rtl => Clear::Left,
            Clear::InlineEnd => Clear::Right,
            c => c,
        };
    }
    let l = &s.layout;
    if l.line_clamp.is_some() {
        // Only with `display: -webkit-box`, which here is one more flex; and then it is not one.
        let display = match l.display {
            Display::Flex => Some(Display::FlowRoot),
            Display::InlineFlex => Some(Display::InlineBlock),
            _ => None,
        };
        let l = Arc::make_mut(&mut s.layout);
        match display {
            Some(d) => l.display = d,
            None => l.line_clamp = None,
        }
    }
    let l = &s.layout;
    let blockify =
        out_of_flow || l.float != Float::None || place.parent.is_none() || place.blockify;
    let shown = !matches!(l.display, Display::None | Display::Contents);
    if place.parent.is_none() && l.display == Display::Contents {
        Arc::make_mut(&mut s.layout).display = Display::Block;
    } else if blockify && shown {
        let (before, after) = (l.display, l.display.blockified());
        let was_inline = before.is_inline();
        if before != after || was_inline {
            let l = Arc::make_mut(&mut s.layout);
            l.display = after;
            l.inline_before = was_inline;
        }
    }
    if s.text.align == TextAlign::MatchParent {
        let rtl = parent.text.direction == Direction::Rtl;
        let align = match parent.text.align {
            TextAlign::Start if rtl => TextAlign::Right,
            TextAlign::End if rtl => TextAlign::Left,
            TextAlign::Start => TextAlign::Left,
            TextAlign::End => TextAlign::Right,
            a => a,
        };
        Arc::make_mut(&mut s.text).align = align;
    }
    if place.is_header_cell
        && winners.get(Id::TextAlign).is_none()
        && parent.text.align == TextAlign::Start
    {
        Arc::make_mut(&mut s.text).align = TextAlign::Center;
    }
}

/// The colors of a style computed as if it told visited links apart.
pub(crate) fn visited_colors(s: &ComputedStyle) -> VisitedColors {
    VisitedColors {
        color: s.text.color.clone(),
        background: s.background.color.clone(),
        border: s.border.color.clone(),
        outline: s.border.outline_color.clone().unwrap_or(Color::CURRENT),
        decoration: s.content.decoration.color.clone(),
        column_rule: s.layout.columns.rule_color.clone(),
        fill: s.svg.fill.clone(),
        stroke: s.svg.stroke.clone(),
    }
}

/// What a child of a visited link inherits, for that second time.
pub(crate) fn as_visited(s: &ComputedStyle) -> ComputedStyle {
    let mut out = s.clone();
    if let Some(v) = &s.visited {
        Arc::make_mut(&mut out.text).color = v.color.clone();
        let svg = Arc::make_mut(&mut out.svg);
        svg.fill = v.fill.clone();
        svg.stroke = v.stroke.clone();
        Arc::make_mut(&mut out.background).color = v.background.clone();
        Arc::make_mut(&mut out.border).color = v.border.clone();
    }
    out
}
