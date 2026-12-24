//! What all the kinds of layout share: the fragments that are being made, sizes, and what is asked twice.
use crate::{
    Resources, Size,
    fragment::{Body, FragId, Fragment},
    reuse::{Memo, SPLIT, TALL, Users},
    task::Calls,
    tree::{BoxId, Kind, LayoutBox, Tree},
};
use lb_css::{
    ComputedStyle, Length,
    style::{self, BoxSizing, Direction, Display, LineHeight, MaxSize, Overflow},
};
use lb_gfx::Point;
use lb_text::{Fonts, Selection};
use std::{
    cell::{Cell, Ref, RefCell},
    collections::HashMap,
    sync::Arc,
};

/// Top, right, bottom and left.
pub type Edges = [f32; 4];

pub const TOP: usize = 0;
pub const RIGHT: usize = 1;
pub const BOTTOM: usize = 2;
pub const LEFT: usize = 3;

pub fn across(e: &Edges) -> f32 {
    e[LEFT] + e[RIGHT]
}
pub fn down(e: &Edges) -> f32 {
    e[TOP] + e[BOTTOM]
}

/// What surrounds the content of a box. Automatic margins are 0 here.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub margin: Edges,
    pub border: Edges,
    pub padding: Edges,
}

impl Frame {
    /// Border and padding, side by side.
    pub fn inner(&self) -> Edges {
        [0, 1, 2, 3].map(|i| self.border[i] + self.padding[i])
    }
}

/// What a box is laid out in.
#[derive(Clone, Copy, Debug)]
pub struct Space {
    /// Width of the containing block: the percentages are of it.
    pub base: f32,
    /// Its height, if it is known.
    pub base_height: Option<f32>,
    /// What there is for a box with `width: auto`.
    pub available: f32,
    /// With `width: auto`, as wide as its content and not as wide as there is.
    pub shrink: bool,
    /// Sizes that whoever contains it has decided, with border and padding.
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// The percentages inside can refer to that height.
    pub height_is_definite: bool,
    /// As tall as its content, whatever its style says.
    pub free_height: bool,
    /// Which tracks a subgrid is given, or 0.
    pub lent: u64,
}

impl Space {
    pub fn new(base: f32, base_height: Option<f32>) -> Self {
        Self {
            base,
            base_height,
            available: base,
            shrink: false,
            width: None,
            height: None,
            height_is_definite: true,
            free_height: false,
            lent: 0,
        }
    }
    pub fn shrink(mut self) -> Self {
        self.shrink = true;
        self
    }
    pub fn with_width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
    fn key(&self) -> SpaceKey {
        let o = |v: Option<f32>| v.map(f32::to_bits);
        (
            [self.base.to_bits(), self.available.to_bits()],
            [o(self.base_height), o(self.width), o(self.height)],
            self.shrink,
            self.height_is_definite,
            self.free_height,
            self.lent,
        )
    }
}

pub type SpaceKey = ([u32; 2], [Option<u32>; 3], bool, bool, bool, u64);

/// Something out of flow that waits for the box that places it.
#[derive(Clone, Copy, Debug)]
pub struct Pending {
    pub id: BoxId,
    /// Where it would have gone, from the corner of the fragment that carries it.
    pub at: Point,
    /// Which part of it goes at that point: 0 is its start and 1 its end.
    pub anchor: (f32, f32),
}

/// Margins that touch: the largest one counts, less the most negative one.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Strut {
    pub more: f32,
    pub less: f32,
}

impl Strut {
    pub fn of(margin: f32) -> Self {
        Self {
            more: margin.max(0.0),
            less: margin.min(0.0),
        }
    }
    pub fn and(self, o: Self) -> Self {
        Self {
            more: self.more.max(o.more),
            less: self.less.min(o.less),
        }
    }
    pub fn sum(self) -> f32 {
        self.more + self.less
    }
}

/// A box already laid out.
#[derive(Clone, Debug)]
pub struct Out {
    pub frag: FragId,
    /// With border and padding.
    pub size: Size,
    /// From its top.
    pub first_baseline: Option<f32>,
    pub last_baseline: Option<f32>,
    /// The margins that go on below.
    pub end: Strut,
    pub pending: Vec<Pending>,
}

/// Narrowest and widest that something wants to be.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct MinMax {
    pub min: f32,
    pub max: f32,
}

impl MinMax {
    pub fn plus(self, v: f32) -> Self {
        Self {
            min: self.min + v,
            max: self.max + v,
        }
    }
    pub fn both(v: f32) -> Self {
        Self { min: v, max: v }
    }
    pub fn fit(self, available: f32) -> f32 {
        self.max.min(available.max(self.min))
    }
    pub fn union(self, o: Self) -> Self {
        Self {
            min: self.min.max(o.min),
            max: self.max.max(o.max),
        }
    }
}

pub struct Flow<'a> {
    pub tree: &'a Tree,
    pub fonts: &'a Fonts,
    pub resources: &'a dyn Resources,
    pub document: &'a lb_dom::Document,
    pub styles: &'a lb_css::Styles,
    pub viewport: Size,
    /// How many `<foreignObject>` it is inside of.
    pub depth: u8,
    pub frags: RefCell<Vec<Fragment>>,
    selected: RefCell<HashMap<usize, Arc<Selection>>>,
    /// By box.
    pub(crate) memos: RefCell<Vec<Memo>>,
    /// `TALL` and `SPLIT` of each one.
    pub(crate) traits: Vec<u8>,
    pub(crate) users: Users,
    pub(crate) base: Cell<usize>,
    pub(crate) tables: RefCell<HashMap<BoxId, std::rc::Rc<crate::table::Grid>>>,
    /// What `position: absolute` refers to in a grid, for its own children.
    pub(crate) areas: RefCell<HashMap<BoxId, lb_gfx::Rect>>,
    pub(crate) lent: RefCell<HashMap<BoxId, std::rc::Rc<crate::grid::Lent>>>,
}

impl<'a> Flow<'a> {
    pub fn new(input: &crate::Input<'a>, tree: &'a Tree, depth: u8) -> Self {
        let users = Users::new(tree);
        Self {
            tree,
            fonts: input.fonts,
            resources: input.resources,
            document: input.document,
            styles: input.styles,
            viewport: input.viewport,
            depth,
            frags: RefCell::default(),
            selected: RefCell::default(),
            memos: RefCell::default(),
            traits: crate::reuse::traits(tree, &users),
            users,
            base: Cell::new(0),
            areas: RefCell::default(),
            lent: RefCell::default(),
            tables: RefCell::default(),
        }
    }

    pub fn get(&self, id: BoxId) -> &'a LayoutBox {
        self.tree.get(id)
    }
    pub fn style(&self, id: BoxId) -> &'a ComputedStyle {
        &self.tree.get(id).style
    }

    pub fn memo<T>(&self, id: BoxId, f: impl FnOnce(&mut Memo) -> T) -> T {
        f(&mut self.memos.borrow_mut()[id.index()])
    }

    /// The same for all the spaces that give the same.
    pub fn key(&self, id: BoxId, mut space: Space) -> SpaceKey {
        if id != BoxId::ROOT && self.traits[id.index()] & TALL == 0 {
            space.base_height = None;
        }
        space.key()
    }

    /// If the height of its container matters to it, or to what is inside.
    pub fn is_tall(&self, id: BoxId) -> bool {
        self.traits[id.index()] & TALL != 0
    }

    pub fn is_split(&self, id: BoxId) -> bool {
        self.traits[id.index()] & SPLIT != 0
    }

    pub fn add(&self, f: Fragment) -> FragId {
        let mut all = self.frags.borrow_mut();
        all.push(f);
        FragId(all.len() as u32 - 1)
    }
    pub fn frag(&self, id: FragId) -> Ref<'_, Fragment> {
        Ref::map(self.frags.borrow(), |f| &f[id.index()])
    }
    pub fn change(&self, id: FragId, f: impl FnOnce(&mut Fragment)) {
        f(&mut self.frags.borrow_mut()[id.index()]);
    }

    pub fn font(&self, s: &ComputedStyle) -> Arc<Selection> {
        // The tree keeps the styles alive, so an address is always the same font.
        let key = Arc::as_ptr(&s.font) as usize;
        if let Some(f) = self.selected.borrow().get(&key) {
            return f.clone();
        }
        let f = self.fonts.select(&crate::font::query(&s.font));
        self.selected.borrow_mut().insert(key, f.clone());
        f
    }

    /// Above and below the baseline, with the space between lines shared out.
    pub fn line_box(&self, s: &ComputedStyle) -> (f32, f32) {
        let f = self.font(s);
        let m = f.metrics();
        match line_height(s) {
            None => {
                let half = (m.line_gap / 2.0).floor();
                (m.ascent + half, m.descent + m.line_gap - half)
            }
            Some(h) => {
                let up = m.ascent + ((h - m.ascent - m.descent) / 2.0).floor();
                (up, h - up)
            }
        }
    }

    /// The percentages of margins and padding are always of the width.
    pub fn frame(&self, id: BoxId, base: f32) -> Frame {
        let b = self.get(id);
        let s = &b.style;
        let l = &s.layout;
        let base = if base.is_finite() { base } else { 0.0 };
        let mut f = Frame {
            margin: l.margin.array().map(|m| m.resolve(base).unwrap_or(0.0)),
            border: border_widths(s),
            padding: l.padding.array().map(|p| p.resolve(base).max(0.0)),
        };
        match b.kind {
            Kind::RowGroup | Kind::Row | Kind::Column | Kind::ColumnGroup => {
                f = Frame::default();
            }
            Kind::Cell => f.margin = [0.0; 4],
            Kind::Table if s.text.border_collapse == style::BorderCollapse::Collapse => {
                f.padding = [0.0; 4];
            }
            _ => {}
        }
        if matches!(b.kind, Kind::Table | Kind::Cell)
            && let Some(c) = self.memo(id, |m| m.collapsed)
        {
            f.border = c;
        }
        f
    }

    /// Nothing inside mixes with what is outside: neither floats nor margins.
    pub fn is_independent(&self, id: BoxId) -> bool {
        let b = self.get(id);
        let l = &b.style.layout;
        b.kind != Kind::Block
            || id == BoxId::ROOT
            || !b.is_in_flow()
            || matches!(
                l.display,
                Display::FlowRoot
                    | Display::InlineBlock
                    | Display::FlowRootListItem
                    | Display::InlineBlockListItem
            )
            || scrolls(b)
            || l.contain.layout
            || l.contain.paint
            || l.contain.size
            || clamp_of(&b.style).is_some()
            || b.style.flex.align_content.at != style::Align::Normal
            || l.columns.count.is_some()
            || l.columns.width.is_some()
            || l.container_type != style::ContainerType::Normal
            || b.parent.is_some_and(|p| {
                let p = self.get(p);
                matches!(p.kind, Kind::Flex | Kind::Grid)
            })
            || b.node.is_some_and(|n| {
                self.document
                    .element(n)
                    .is_some_and(|e| matches!(e.name.as_str(), "fieldset" | "button"))
            })
    }

    /// Lays out a box that does not depend on what surrounds it. The same question is answered once.
    pub async fn layout(&'a self, c: Calls<'a>, id: BoxId, space: Space) -> Out {
        let key = self.key(id, space);
        let known = self.memo(id, |m| {
            let found = m.done.iter().find(|(k, _)| *k == key);
            found.map(|(_, o)| o.clone())
        });
        if let Some(o) = known {
            return o;
        }
        let out = match self.get(id).kind {
            Kind::Flex => {
                c.call(crate::flex::layout(self, c.clone(), id, space))
                    .await
            }
            Kind::Grid => {
                c.call(crate::grid::layout(self, c.clone(), id, space))
                    .await
            }
            Kind::Table => {
                c.call(crate::table::layout(self, c.clone(), id, space))
                    .await
            }
            Kind::Replaced(_) => {
                c.call(crate::replaced::layout(self, c.clone(), id, space))
                    .await
            }
            _ => {
                c.call(crate::block::layout_root(self, c.clone(), id, space))
                    .await
            }
        };
        self.memo(id, |m| {
            if m.done.len() >= 8 {
                m.done.remove(0);
            }
            m.done.push((key, out.clone()));
        });
        out
    }

    /// The width with border and padding.
    pub async fn width(&'a self, c: Calls<'a>, id: BoxId, space: Space, f: Frame) -> f32 {
        if let Some(w) = space.width {
            return w;
        }
        let b = self.get(id);
        if b.is_replaced() {
            return crate::replaced::size(self, id, space, f, crate::replaced::Ask::Size).width;
        }
        let l = &b.style.layout;
        let inner = across(&f.inner());
        let free = space.available - across(&f.margin);
        // It is what its keywords mean too.
        let by_ratio = self.ratio(id).and_then(|r| {
            let h = self.height(id, space, f, None)?;
            Some(self.width_from(id, h, r, f))
        });
        let follows =
            by_ratio.is_some() && !matches!(l.width, style::Size::Length(_) | style::Size::Stretch);
        let fill = !space.shrink && b.kind != Kind::Table;
        let not_cut = !scrolls(b);
        let needs = |s: &style::Size| match s {
            style::Size::Auto => !fill,
            style::Size::Length(_) | style::Size::Stretch => false,
            _ => by_ratio.is_none(),
        };
        // What the limits of its height say of its width.
        let (least, limit) = self.through_ratio(id, space, f);
        let floor = follows && l.min_width == style::Size::Auto && not_cut;
        let needs_max = matches!(
            l.max_width,
            MaxSize::MinContent | MaxSize::MaxContent | MaxSize::FitContent(_)
        );
        let sizes = if floor || needs(&l.width) || needs(&l.min_width) || needs_max {
            let tall = self.inner_height(id, space, f);
            c.call(crate::sizes::content(self, c.clone(), id, tall))
                .await
        } else {
            MinMax::default()
        }
        .plus(inner);
        let own = sizes.min;
        let sizes = match by_ratio {
            Some(w) => MinMax::both(w),
            None => MinMax {
                min: sizes.min.min(limit).max(least),
                max: sizes.max.min(limit).max(least),
            },
        };
        let to_border = |v: f32| self.to_border(&b.style, v, inner);
        let one = |s: &style::Size| -> Option<f32> {
            Some(match s {
                style::Size::Auto | style::Size::Content => return None,
                style::Size::Length(v) => to_border(v.resolve(space.base)),
                style::Size::MinContent => sizes.min,
                style::Size::MaxContent => sizes.max,
                style::Size::FitContent(None) => sizes.fit(free),
                style::Size::FitContent(Some(v)) => {
                    sizes.fit(v.resolve(space.base) - across(&f.margin))
                }
                style::Size::Stretch => free,
            })
        };
        let mut w = one(&l.width)
            .or(by_ratio)
            .unwrap_or(if fill { free } else { sizes.fit(free) });
        if l.width == style::Size::Auto {
            w = w.min(limit).max(least);
        }
        if floor {
            w = w.max(own);
        }
        let most = match &l.max_width {
            MaxSize::None => f32::INFINITY,
            MaxSize::Length(v) => to_border(v.resolve(space.base)),
            MaxSize::MinContent => sizes.min,
            MaxSize::MaxContent => sizes.max,
            MaxSize::FitContent(None) => sizes.fit(free),
            MaxSize::FitContent(Some(v)) => sizes.fit(v.resolve(space.base) - across(&f.margin)),
            MaxSize::Stretch => free,
        };
        w = w.min(most);
        if let Some(m) = one(&l.min_width) {
            w = w.max(m);
        }
        w.max(inner)
    }

    fn to_border(&self, s: &ComputedStyle, v: f32, inner: f32) -> f32 {
        if s.layout.box_sizing == BoxSizing::ContentBox {
            v.max(0.0) + inner
        } else {
            v.max(inner)
        }
    }

    /// `aspect-ratio`, for what has no proportion of its own.
    pub fn ratio(&self, id: BoxId) -> Option<f32> {
        let b = self.get(id);
        if matches!(b.kind, Kind::Table | Kind::Inline) {
            return None;
        }
        let r = b.style.layout.aspect_ratio.ratio.map(|(w, h)| w / h);
        r.filter(|r| r.is_finite() && *r > 0.0)
    }

    /// `min-height` and `max-height` taken to the width, for a box with proportion.
    pub fn through_ratio(&self, id: BoxId, space: Space, f: Frame) -> (f32, f32) {
        let s = self.style(id);
        let (Some(r), false) = (self.ratio(id), space.height.is_some()) else {
            return (0.0, f32::INFINITY);
        };
        let of = |v: &Length| {
            if v.has_percent() && space.base_height.is_none() {
                return None;
            }
            let h = v.resolve(space.base_height.unwrap_or(0.0));
            Some(self.width_from(id, self.to_border(s, h, down(&f.inner())), r, f))
        };
        let least = match &s.layout.min_height {
            style::Size::Length(v) if !v.is_zero() => of(v),
            _ => None,
        };
        let most = match &s.layout.max_height {
            MaxSize::Length(v) => of(v),
            _ => None,
        };
        (least.unwrap_or(0.0), most.unwrap_or(f32::INFINITY))
    }

    fn ratio_of_border(&self, id: BoxId) -> bool {
        let l = &self.style(id).layout;
        l.box_sizing == BoxSizing::BorderBox && !l.aspect_ratio.auto
    }

    /// The proportion is that of the box that `box-sizing` says.
    pub fn width_from(&self, id: BoxId, height: f32, ratio: f32, f: Frame) -> f32 {
        let i = f.inner();
        if self.ratio_of_border(id) {
            height * ratio
        } else {
            (height - down(&i)).max(0.0) * ratio + across(&i)
        }
    }
    pub fn height_from(&self, id: BoxId, width: f32, ratio: f32, f: Frame) -> f32 {
        let i = f.inner();
        if self.ratio_of_border(id) {
            width / ratio
        } else {
            (width - across(&i)).max(0.0) / ratio + down(&i)
        }
    }

    /// The height that the percentages of what is inside refer to, if it is known before laying it out.
    pub fn inner_height(&self, id: BoxId, space: Space, f: Frame) -> Option<f32> {
        if space.height.is_some() && !space.height_is_definite {
            return None;
        }
        let known = self.height(id, space, f, None);
        let b = self.get(id);
        let through = self.tree.quirks || (b.node.is_none() && b.pseudo.is_none());
        known.map(|h| (h - down(&f.inner())).max(0.0)).or_else(|| {
            let goes = through && b.is_in_flow() && b.kind == Kind::Block;
            space.base_height.filter(|_| goes)
        })
    }

    /// The height with border and padding, if it does not depend on the content or if the content is given (`auto`,
    /// also with border and padding).
    pub fn height(&self, id: BoxId, space: Space, f: Frame, auto: Option<f32>) -> Option<f32> {
        if space.height.is_some() {
            return space.height;
        }
        let s = self.style(id);
        let l = &s.layout;
        let inner = down(&f.inner());
        if space.free_height {
            return auto.map(|h| h.max(inner));
        }
        let length = |v: &Length| -> Option<f32> {
            if v.has_percent() && space.base_height.is_none() {
                return None;
            }
            Some(self.to_border(s, v.resolve(space.base_height.unwrap_or(0.0)), inner))
        };
        let of = |v: &style::Size| match v {
            style::Size::Length(v) => length(v),
            style::Size::Stretch => space.base_height.map(|h| h - down(&f.margin)),
            style::Size::Auto | style::Size::Content => None,
            _ => auto,
        };
        let mut h = of(&l.height).or(auto)?;
        let most = match &l.max_height {
            MaxSize::Length(v) => length(v),
            MaxSize::None => None,
            MaxSize::Stretch => space.base_height.map(|h| h - down(&f.margin)),
            _ => auto,
        };
        if let Some(m) = most {
            h = h.min(m);
        }
        if let Some(m) = of(&l.min_height) {
            h = h.max(m);
        }
        Some(h.max(inner))
    }

    /// If its height depends on what is inside.
    pub fn height_is_auto(&self, id: BoxId, space: Space) -> bool {
        space.height.is_none()
            && (space.free_height
                || match &self.style(id).layout.height {
                    style::Size::Length(l) => l.has_percent() && space.base_height.is_none(),
                    style::Size::Stretch => space.base_height.is_none(),
                    _ => true,
                })
    }

    /// The fragment of a box, once its content is known, and in its place what was waiting for it.
    pub async fn finish(&'a self, c: Calls<'a>, done: Finished) -> (FragId, Vec<Pending>) {
        let Finished {
            id,
            size,
            frame,
            children,
            pending,
        } = done;
        let mut fragment = Fragment::new(id, Body::Box, size);
        (fragment.border, fragment.padding) = (frame.border, frame.padding);
        fragment.children = children;
        let frag = self.add(fragment);
        let pending = c
            .call(crate::position::place(self, c.clone(), id, frag, pending))
            .await;
        (frag, pending)
    }
}

pub struct Finished {
    pub id: BoxId,
    pub size: Size,
    pub frame: Frame,
    pub children: Vec<(FragId, Point)>,
    pub pending: Vec<Pending>,
}

/// After how many lines it ends, and what is put there.
pub fn clamp_of(s: &ComputedStyle) -> Option<(usize, &style::TextOverflow)> {
    let l = &s.layout;
    match (l.max_lines.lines, l.line_clamp) {
        (Some(n), _) => Some((n as usize, &l.max_lines.mark)),
        (_, Some(n)) => Some((n as usize, &style::TextOverflow::Ellipsis)),
        _ => None,
    }
    .filter(|c| c.0 > 0)
}

pub fn border_widths(s: &ComputedStyle) -> Edges {
    s.border.width.array().map(|w| w.resolve(0.0).max(0.0))
}

/// `None` is the one of the font.
pub fn line_height(s: &ComputedStyle) -> Option<f32> {
    match &s.font.line_height {
        LineHeight::Normal => None,
        LineHeight::Number(n) => Some(n * s.font.size),
        LineHeight::Length(l) => Some(l.resolve(s.font.size)),
    }
}

/// It cuts what sticks out, and that can be scrolled.
pub fn scrolls(b: &LayoutBox) -> bool {
    let l = &b.style.layout;
    b.kind != Kind::Inline
        && (!matches!(l.overflow_x, Overflow::Visible | Overflow::Clip)
            || !matches!(l.overflow_y, Overflow::Visible | Overflow::Clip))
}

pub fn is_rtl(s: &ComputedStyle) -> bool {
    s.text.direction == Direction::Rtl
}

pub fn moved(p: Pending, by: Point) -> Pending {
    Pending {
        at: Point {
            x: p.at.x + by.x,
            y: p.at.y + by.y,
        },
        ..p
    }
}
