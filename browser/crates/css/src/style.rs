//! The computed style of an element: what layout and painting read.
//!
//! The groups are shared (`Arc`) between the elements that have them equal, so copying a style is cheap. To change one
//! by hand, `Arc::make_mut(&mut style.layout).display = …`. Lengths are CSS pixels; a `Length` can still hold a
//! percentage or a `calc()` with one, which only layout can resolve.
use crate::color::{Color, Rgba};
use crate::keywords::keywords;
use crate::values::{Length, Position2, Url};
use std::sync::{Arc, OnceLock};

/// Names that pages invent: areas, counters, animations.
pub type Atom = Arc<str>;

#[derive(Clone, PartialEq, Debug)]
pub struct ComputedStyle {
    // Inherited.
    pub font: Arc<Font>,
    pub text: Arc<Text>,
    pub svg: Arc<Svg>,
    pub custom: Arc<crate::custom::CustomProperties>,
    // Not inherited.
    pub layout: Arc<Layout>,
    pub flex: Arc<Flex>,
    pub grid: Arc<Grid>,
    pub border: Arc<Border>,
    pub background: Arc<Background>,
    pub effects: Arc<Effects>,
    pub content: Arc<Generated>,
    pub motion: Arc<Motion>,
    pub shape: Arc<Shape>,
    /// The colors of a visited link. They are only for painting (`text_color()` and the like use them): scripts must
    /// not find out what was visited, so `property()` ignores them.
    pub visited: Option<Arc<VisitedColors>>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct VisitedColors {
    pub color: Color,
    pub background: Color,
    pub border: Sides<Color>,
    pub outline: Color,
    pub decoration: Color,
    pub column_rule: Color,
    pub fill: Paint,
    pub stroke: Paint,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Sides<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Clone> Sides<T> {
    pub fn all(v: T) -> Self {
        Self {
            top: v.clone(),
            right: v.clone(),
            bottom: v.clone(),
            left: v,
        }
    }
}

impl<T> Sides<T> {
    pub fn map<U>(&self, mut f: impl FnMut(&T) -> U) -> Sides<U> {
        Sides {
            top: f(&self.top),
            right: f(&self.right),
            bottom: f(&self.bottom),
            left: f(&self.left),
        }
    }
    /// From the top and clockwise.
    pub fn array(&self) -> [&T; 4] {
        [&self.top, &self.right, &self.bottom, &self.left]
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Corners<T> {
    pub top_left: T,
    pub top_right: T,
    pub bottom_right: T,
    pub bottom_left: T,
}

// ---------------------------------------------------------------------------------------------- fonts and text

#[derive(Clone, PartialEq, Debug)]
pub struct Font {
    /// In order of preference. The last resort is up to `lb-text`.
    pub family: Arc<[FontFamily]>,
    pub size: f32,
    /// From 1 to 1000; 400 is normal and 700, bold.
    pub weight: f32,
    /// Width of the letters, 1 is normal.
    pub stretch: f32,
    pub style: FontStyle,
    pub line_height: LineHeight,
    pub letter_spacing: Length,
    pub word_spacing: Length,
    pub caps: FontCaps,
    pub kerning: FontKerning,
    pub ligatures: FontLigatures,
    pub numeric: FontNumeric,
    pub position: FontPosition,
    pub optical_sizing: OpticalSizing,
    /// `font-feature-settings`, over what the other properties ask for.
    pub features: Arc<[FontSetting]>,
    pub variations: Arc<[FontSetting]>,
    /// If a bold or slanted face can be faked when there is none.
    pub synthesis_weight: Synthesis,
    pub synthesis_style: Synthesis,
    /// `font-size` was a keyword or came from one: `monospace` alone changes its size (13px instead of 16).
    pub(crate) size_keyword: Option<f32>,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: Arc::new([FontFamily::Generic(GenericFamily::Serif)]),
            size: 16.0,
            weight: 400.0,
            stretch: 1.0,
            style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            letter_spacing: Length::ZERO,
            word_spacing: Length::ZERO,
            caps: Default::default(),
            kerning: Default::default(),
            ligatures: Default::default(),
            numeric: Default::default(),
            position: Default::default(),
            optical_sizing: Default::default(),
            features: Arc::new([]),
            variations: Arc::new([]),
            synthesis_weight: Default::default(),
            synthesis_style: Default::default(),
            size_keyword: Some(1.0),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FontFamily {
    Name(Atom),
    Generic(GenericFamily),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct FontSetting {
    pub tag: [u8; 4],
    pub value: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum FontStyle {
    #[default]
    Normal,
    Italic,
    /// In degrees; 14 if none was given.
    Oblique(f32),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum LineHeight {
    /// What the font says.
    #[default]
    Normal,
    /// Times the font size of whoever inherits it.
    Number(f32),
    /// Without percentages: they are already pixels.
    Length(Length),
}

/// What `font-variant-ligatures` turns on or off; `None` is up to the font.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FontLigatures {
    pub common: Option<bool>,
    pub discretionary: Option<bool>,
    pub historical: Option<bool>,
    pub contextual: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct FontNumeric {
    pub lining: bool,
    pub old_style: bool,
    pub proportional: bool,
    pub tabular: bool,
    pub diagonal_fractions: bool,
    pub stacked_fractions: bool,
    pub ordinal: bool,
    pub slashed_zero: bool,
}

keywords! {
    GenericFamily {
        Serif = "serif", SansSerif = "sans-serif", Monospace = "monospace", Cursive = "cursive", Fantasy = "fantasy",
        SystemUi = "system-ui" | "-apple-system" | "blinkmacsystemfont", Emoji = "emoji", Math = "math",
        UiSerif = "ui-serif", UiSansSerif = "ui-sans-serif", UiMonospace = "ui-monospace", UiRounded = "ui-rounded",
    }
    FontCaps {
        Normal = "normal", SmallCaps = "small-caps", AllSmallCaps = "all-small-caps", PetiteCaps = "petite-caps",
        AllPetiteCaps = "all-petite-caps", Unicase = "unicase", TitlingCaps = "titling-caps",
    }
    FontKerning { Auto = "auto", Normal = "normal", None = "none" }
    FontPosition { Normal = "normal", Sub = "sub", Super = "super" }
    OpticalSizing { Auto = "auto", None = "none" }
    Synthesis { Auto = "auto", None = "none" }

    TextAlign {
        Start = "start", End = "end", Left = "left", Right = "right", Center = "center", Justify = "justify",
        /// The last line too.
        JustifyAll = "justify-all",
        /// Only in the declaration: computing turns it into one of the others.
        MatchParent = "match-parent" | "-webkit-match-parent",
        /// These three also align the blocks inside, as `<center>` and `align` do.
        LegacyLeft = "-webkit-left" | "-moz-left", LegacyRight = "-webkit-right" | "-moz-right",
        LegacyCenter = "-webkit-center" | "-moz-center",
    }
    TextAlignLast {
        Auto = "auto", Start = "start", End = "end", Left = "left", Right = "right", Center = "center",
        Justify = "justify", MatchParent = "match-parent",
    }
    TextJustify { Auto = "auto", None = "none", InterWord = "inter-word", InterCharacter = "inter-character" | "distribute" }
    TextCase { None = "none", Capitalize = "capitalize", Uppercase = "uppercase", Lowercase = "lowercase" }
    WhiteSpaceCollapse {
        Collapse = "collapse", Preserve = "preserve", PreserveBreaks = "preserve-breaks",
        PreserveSpaces = "preserve-spaces", BreakSpaces = "break-spaces",
    }
    TextWrapMode { Wrap = "wrap", NoWrap = "nowrap" }
    TextWrapStyle { Auto = "auto", Balance = "balance", Stable = "stable", Pretty = "pretty" }
    WordBreak {
        Normal = "normal", BreakAll = "break-all", KeepAll = "keep-all", BreakWord = "break-word",
        AutoPhrase = "auto-phrase", Manual = "manual",
    }
    OverflowWrap { Normal = "normal", BreakWord = "break-word", Anywhere = "anywhere" }
    LineBreak { Auto = "auto", Loose = "loose", Normal = "normal", Strict = "strict", Anywhere = "anywhere" }
    Hyphens { Manual = "manual", None = "none", Auto = "auto" }
    Direction { Ltr = "ltr", Rtl = "rtl" }
    WritingMode {
        HorizontalTb = "horizontal-tb" | "lr" | "lr-tb" | "rl" | "rl-tb", VerticalRl = "vertical-rl" | "tb" | "tb-rl",
        VerticalLr = "vertical-lr" | "tb-lr", SidewaysRl = "sideways-rl", SidewaysLr = "sideways-lr",
    }
    TextOrientation { Mixed = "mixed", Upright = "upright", Sideways = "sideways" | "sideways-right" }
    UnicodeBidi {
        Normal = "normal", Embed = "embed" | "-webkit-embed", Isolate = "isolate" | "-webkit-isolate" | "-moz-isolate",
        BidiOverride = "bidi-override", IsolateOverride = "isolate-override" | "-webkit-isolate-override",
        Plaintext = "plaintext" | "-webkit-plaintext" | "-moz-plaintext",
    }
    Visibility { Visible = "visible", Hidden = "hidden", Collapse = "collapse" }
    PointerEvents {
        Auto = "auto", None = "none", VisiblePainted = "visiblepainted", VisibleFill = "visiblefill",
        VisibleStroke = "visiblestroke", Visible = "visible", Painted = "painted", Fill = "fill", Stroke = "stroke",
        BoundingBox = "bounding-box", All = "all",
    }
    CursorKind {
        Auto = "auto", Default = "default", None = "none", ContextMenu = "context-menu", Help = "help",
        Pointer = "pointer", Progress = "progress", Wait = "wait", Cell = "cell", Crosshair = "crosshair",
        Text = "text", VerticalText = "vertical-text", Alias = "alias", Copy = "copy", Move = "move",
        NoDrop = "no-drop", NotAllowed = "not-allowed", Grab = "grab" | "-webkit-grab" | "-moz-grab",
        Grabbing = "grabbing" | "-webkit-grabbing" | "-moz-grabbing", EResize = "e-resize", NResize = "n-resize",
        NeResize = "ne-resize", NwResize = "nw-resize", SResize = "s-resize", SeResize = "se-resize",
        SwResize = "sw-resize", WResize = "w-resize", EwResize = "ew-resize", NsResize = "ns-resize",
        NeswResize = "nesw-resize", NwseResize = "nwse-resize", ColResize = "col-resize", RowResize = "row-resize",
        AllScroll = "all-scroll", ZoomIn = "zoom-in" | "-webkit-zoom-in", ZoomOut = "zoom-out" | "-webkit-zoom-out",
    }
    ListPosition { Outside = "outside", Inside = "inside" }
    BorderCollapse { Separate = "separate", Collapse = "collapse" }
    CaptionSide { Top = "top", Bottom = "bottom" }
    EmptyCells { Show = "show", Hide = "hide" }
    ImageOrientation { FromImage = "from-image", None = "none" }
    ImageRendering {
        Auto = "auto", Smooth = "smooth", HighQuality = "high-quality" | "optimizequality",
        CrispEdges = "crisp-edges" | "-webkit-optimize-contrast" | "optimizespeed", Pixelated = "pixelated",
    }
    SkipInk { Auto = "auto", None = "none", All = "all" }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Text {
    /// Better `ComputedStyle::text_color()`, which knows about visited links.
    pub color: Color,
    /// The page has asked for its dark version: form controls and scrollbars follow it.
    pub dark: bool,
    pub color_scheme: ColorScheme,
    pub align: TextAlign,
    pub align_last: TextAlignLast,
    pub justify: TextJustify,
    pub indent: TextIndent,
    pub transform: TextTransform,
    pub white_space: WhiteSpaceCollapse,
    pub wrap: TextWrapMode,
    pub wrap_style: TextWrapStyle,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub line_break: LineBreak,
    pub hyphens: Hyphens,
    /// `None` is `auto`: the usual hyphen.
    pub hyphenate_character: Option<Atom>,
    pub tab_size: TabSize,
    pub direction: Direction,
    pub writing_mode: WritingMode,
    pub orientation: TextOrientation,
    pub shadow: Arc<[Shadow]>,
    pub underline_offset: Option<Length>,
    pub underline_position: UnderlinePosition,
    pub skip_ink: SkipInk,
    pub emphasis: TextEmphasis,
    pub emphasis_color: Color,
    /// `-webkit-text-fill-color`: how the letters are filled, if it is not with `color`. Often transparent, over a
    /// background cut by the text.
    pub fill_color: Color,
    /// `-webkit-text-stroke`: a line on the edge of the letters.
    pub stroke_width: Length,
    pub stroke_color: Color,
    pub visibility: Visibility,
    pub pointer_events: PointerEvents,
    pub cursor: Cursor,
    /// `None` is `auto`.
    pub caret_color: Option<Color>,
    pub accent_color: Option<Color>,
    pub list_type: ListStyleType,
    pub list_position: ListPosition,
    pub list_image: Image,
    pub quotes: Quotes,
    pub border_collapse: BorderCollapse,
    /// Horizontal and vertical.
    pub border_spacing: (Length, Length),
    pub caption_side: CaptionSide,
    pub empty_cells: EmptyCells,
    pub orphans: u32,
    pub widows: u32,
    pub image_rendering: ImageRendering,
    pub image_orientation: ImageOrientation,
    /// Thumb and track; `None` is `auto`.
    pub scrollbar_color: Option<Arc<(Color, Color)>>,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            color: Color::BLACK,
            dark: false,
            color_scheme: Default::default(),
            align: Default::default(),
            align_last: Default::default(),
            justify: Default::default(),
            indent: Default::default(),
            transform: Default::default(),
            white_space: Default::default(),
            wrap: Default::default(),
            wrap_style: Default::default(),
            word_break: Default::default(),
            overflow_wrap: Default::default(),
            line_break: Default::default(),
            hyphens: Default::default(),
            hyphenate_character: None,
            tab_size: Default::default(),
            direction: Default::default(),
            writing_mode: Default::default(),
            orientation: Default::default(),
            shadow: Arc::new([]),
            underline_offset: None,
            underline_position: Default::default(),
            skip_ink: Default::default(),
            emphasis: Default::default(),
            emphasis_color: Color::CURRENT,
            fill_color: Color::CURRENT,
            stroke_width: Length::ZERO,
            stroke_color: Color::CURRENT,
            visibility: Default::default(),
            pointer_events: Default::default(),
            cursor: Default::default(),
            caret_color: None,
            accent_color: None,
            list_type: Default::default(),
            list_position: Default::default(),
            list_image: Image::None,
            quotes: Default::default(),
            border_collapse: Default::default(),
            border_spacing: (Length::ZERO, Length::ZERO),
            caption_side: Default::default(),
            empty_cells: Default::default(),
            orphans: 2,
            widows: 2,
            image_rendering: Default::default(),
            image_orientation: Default::default(),
            scrollbar_color: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ColorScheme {
    pub light: bool,
    pub dark: bool,
    pub only: bool,
    /// Names nobody knows yet, kept for scripts.
    pub other: Vec<Atom>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct TextIndent {
    pub length: Length,
    pub hanging: bool,
    pub each_line: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TextTransform {
    pub case: TextCase,
    pub full_width: bool,
    pub full_size_kana: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum TabSize {
    /// Times the width of a space.
    Number(f32),
    Length(Length),
}

impl Default for TabSize {
    fn default() -> Self {
        Self::Number(8.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct UnderlinePosition {
    pub from_font: bool,
    pub under: bool,
    pub left: bool,
    pub right: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum TextEmphasis {
    #[default]
    None,
    Mark(Atom),
}

/// Of a box or of a text (which has neither `spread` nor `inset`). The first one is on top.
#[derive(Clone, PartialEq, Debug)]
pub struct Shadow {
    pub x: Length,
    pub y: Length,
    pub blur: Length,
    pub spread: Length,
    pub color: Color,
    pub inset: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Cursor {
    /// To try in order, with the point that touches.
    pub images: Vec<(Image, Option<(f32, f32)>)>,
    pub kind: CursorKind,
}

#[derive(Clone, PartialEq, Debug)]
pub enum ListStyleType {
    None,
    /// `disc`, `decimal`, `lower-alpha`… or one of `@counter-style`.
    Name(Atom),
    Text(Atom),
    /// `symbols()`.
    Symbols(Arc<[Atom]>),
}

impl Default for ListStyleType {
    fn default() -> Self {
        static DISC: OnceLock<Atom> = OnceLock::new();
        Self::Name(DISC.get_or_init(|| "disc".into()).clone())
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Quotes {
    #[default]
    Auto,
    None,
    /// Opening and closing, by depth.
    Pairs(Arc<[(Atom, Atom)]>),
}

// ---------------------------------------------------------------------------------------------- the box

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Layout {
    /// As it has to be laid out: already a block if it floats, is out of flow, is the root or an item of flex or grid.
    pub display: Display,
    /// It was at inline level before that: the static position of something out of flow depends on it.
    pub inline_before: bool,
    pub position: Position,
    pub float: Float,
    pub clear: Clear,
    pub inset: Sides<LengthOrAuto>,
    pub margin: Sides<LengthOrAuto>,
    pub padding: Sides<Length>,
    pub width: Size,
    pub height: Size,
    pub min_width: Size,
    pub min_height: Size,
    pub max_width: MaxSize,
    pub max_height: MaxSize,
    pub box_sizing: BoxSizing,
    pub aspect_ratio: AspectRatio,
    /// `visible` next to something else is already `auto`.
    pub overflow_x: Overflow,
    /// How far from which box `overflow: clip` cuts.
    pub overflow_clip_margin: OverflowClipMargin,
    pub overflow_y: Overflow,
    pub overflow_anchor: OverflowAnchor,
    pub overscroll_x: Overscroll,
    pub overscroll_y: Overscroll,
    pub scroll_behavior: ScrollBehavior,
    pub scroll_margin: Sides<Length>,
    pub scroll_padding: Sides<LengthOrAuto>,
    pub scroll_snap_type: ScrollSnapType,
    /// In the block and in the inline axis.
    pub scroll_snap_align: (SnapAlign, SnapAlign),
    pub scroll_snap_stop: SnapStop,
    pub scrollbar_width: ScrollbarWidth,
    pub scrollbar_gutter: ScrollbarGutter,
    /// `None` is `auto`.
    pub z_index: Option<i32>,
    pub vertical_align: VerticalAlign,
    pub object_fit: ObjectFit,
    pub object_position: Position2,
    pub table_layout: TableLayout,
    pub contain: Contain,
    pub content_visibility: ContentVisibility,
    pub container_type: ContainerType,
    pub container_name: Vec<Atom>,
    pub columns: Columns,
    pub break_before: Break,
    pub break_after: Break,
    pub break_inside: BreakInside,
    pub text_overflow: TextOverflow,
    /// `-webkit-line-clamp`.
    pub line_clamp: Option<u32>,
    pub max_lines: MaxLines,
    pub unicode_bidi: UnicodeBidi,
    pub resize: Resize,
    pub appearance: Appearance,
    pub user_select: UserSelect,
    pub touch_action: TouchAction,
    pub shape_margin: Length,
    pub field_sizing: FieldSizing,
}

keywords! {
    Display {
        Inline = "inline" | "inline flow", None = "none", Contents = "contents", Block = "block" | "block flow" | "flow",
        FlowRoot = "flow-root" | "block flow-root", InlineBlock = "inline-block" | "inline flow-root",
        Flex = "flex" | "block flex" | "-webkit-flex" | "-webkit-box", InlineFlex = "inline-flex" | "inline flex" | "-webkit-inline-flex" | "-webkit-inline-box",
        Grid = "grid" | "block grid", InlineGrid = "inline-grid" | "inline grid",
        ListItem = "list-item" | "block list-item" | "block flow list-item" | "flow list-item",
        InlineListItem = "inline list-item" | "inline flow list-item",
        FlowRootListItem = "flow-root list-item" | "block flow-root list-item",
        InlineBlockListItem = "inline flow-root list-item",
        Table = "table" | "block table", InlineTable = "inline-table" | "inline table",
        TableRowGroup = "table-row-group", TableHeaderGroup = "table-header-group", TableFooterGroup = "table-footer-group",
        TableRow = "table-row", TableCell = "table-cell", TableColumnGroup = "table-column-group",
        TableColumn = "table-column", TableCaption = "table-caption",
        Ruby = "ruby" | "inline ruby", BlockRuby = "block ruby", RubyBase = "ruby-base", RubyText = "ruby-text",
        RubyBaseContainer = "ruby-base-container", RubyTextContainer = "ruby-text-container",
        Math = "math" | "inline math", BlockMath = "block math",
    }
    Position {
        Static = "static", Relative = "relative", Absolute = "absolute", Fixed = "fixed",
        Sticky = "sticky" | "-webkit-sticky",
    }
    /// The logical ones only exist in the declaration.
    Float { None = "none", Left = "left", Right = "right", InlineStart = "inline-start", InlineEnd = "inline-end" }
    Clear {
        None = "none", Left = "left", Right = "right", Both = "both", InlineStart = "inline-start",
        InlineEnd = "inline-end",
    }
    BoxSizing { ContentBox = "content-box", BorderBox = "border-box" }
    Overflow { Visible = "visible", Hidden = "hidden", Clip = "clip", Scroll = "scroll", Auto = "auto" | "overlay" }
    OverflowAnchor { Auto = "auto", None = "none" }
    Overscroll { Auto = "auto", Contain = "contain", None = "none" }
    ScrollBehavior { Auto = "auto", Smooth = "smooth" }
    SnapAlign { None = "none", Start = "start", End = "end", Center = "center" }
    SnapStop { Normal = "normal", Always = "always" }
    SnapAxis { X = "x", Y = "y", Block = "block", Inline = "inline", Both = "both" }
    ScrollbarWidth { Auto = "auto", Thin = "thin", None = "none" }
    ScrollbarGutter { Auto = "auto", Stable = "stable", BothEdges = "stable both-edges" }
    ObjectFit { Fill = "fill", Contain = "contain", Cover = "cover", None = "none", ScaleDown = "scale-down" }
    TableLayout { Auto = "auto", Fixed = "fixed" }
    ContentVisibility { Visible = "visible", Auto = "auto", Hidden = "hidden" }
    ContainerType { Normal = "normal", Size = "size", InlineSize = "inline-size" }
    Break {
        Auto = "auto", Avoid = "avoid", AvoidPage = "avoid-page", Page = "page", Left = "left", Right = "right",
        Recto = "recto", Verso = "verso", AvoidColumn = "avoid-column", Column = "column",
        AvoidRegion = "avoid-region", Region = "region", Always = "always", All = "all",
    }
    BreakInside {
        Auto = "auto", Avoid = "avoid", AvoidPage = "avoid-page", AvoidColumn = "avoid-column",
        AvoidRegion = "avoid-region",
    }
    ColumnFill { Balance = "balance", Auto = "auto", BalanceAll = "balance-all" }
    ColumnSpan { None = "none", All = "all" }
    Resize {
        None = "none", Both = "both", Horizontal = "horizontal", Vertical = "vertical", Block = "block",
        Inline = "inline",
    }
    /// `Auto` is the native look; every old name of a control means the same.
    Appearance {
        None = "none", Auto = "auto" | "button" | "checkbox" | "listbox" | "menulist" | "meter" | "progress-bar"
            | "push-button" | "radio" | "searchfield" | "slider-horizontal" | "square-button" | "textarea",
        TextField = "textfield", MenulistButton = "menulist-button",
    }
    UserSelect {
        Auto = "auto", Text = "text", None = "none" | "-moz-none", Contain = "contain" | "element", All = "all",
    }
    FieldSizing { Fixed = "fixed", Content = "content" }
}

impl Display {
    /// Its outside is inline: it goes in a line with the text.
    pub fn is_inline(self) -> bool {
        use Display::*;
        matches!(
            self,
            Inline
                | InlineBlock
                | InlineFlex
                | InlineGrid
                | InlineTable
                | InlineListItem
                | InlineBlockListItem
                | Ruby
                | RubyBase
                | RubyText
                | RubyBaseContainer
                | RubyTextContainer
                | Math
        )
    }
    pub fn is_list_item(self) -> bool {
        use Display::*;
        matches!(
            self,
            ListItem | InlineListItem | FlowRootListItem | InlineBlockListItem
        )
    }
    /// Its children are items: neither float nor inline.
    pub fn is_flex_or_grid(self) -> bool {
        use Display::*;
        matches!(self, Flex | InlineFlex | Grid | InlineGrid)
    }
    /// What it becomes when it has to be a block.
    pub fn blockified(self) -> Self {
        use Display::*;
        match self {
            Inline | InlineBlock | RubyBase | RubyText | RubyBaseContainer | RubyTextContainer
            | TableRowGroup | TableHeaderGroup | TableFooterGroup | TableRow | TableCell
            | TableColumnGroup | TableColumn | TableCaption => Block,
            InlineFlex => Flex,
            InlineGrid => Grid,
            InlineTable => Table,
            InlineListItem | InlineBlockListItem => ListItem,
            Ruby => BlockRuby,
            Math => BlockMath,
            other => other,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum LengthOrAuto {
    #[default]
    Auto,
    Length(Length),
}

impl LengthOrAuto {
    /// `None` if it is `auto`.
    pub fn resolve(&self, base: f32) -> Option<f32> {
        match self {
            Self::Auto => None,
            Self::Length(l) => Some(l.resolve(base)),
        }
    }
    pub fn is_auto(&self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// `width`, `min-width`, `flex-basis`…
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Size {
    #[default]
    Auto,
    Length(Length),
    MinContent,
    MaxContent,
    /// `fit-content`, or `fit-content(…)` with its limit.
    FitContent(Option<Length>),
    Stretch,
    /// Only in `flex-basis`.
    Content,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum MaxSize {
    #[default]
    None,
    Length(Length),
    MinContent,
    MaxContent,
    FitContent(Option<Length>),
    Stretch,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct AspectRatio {
    /// Width by height. `None` if there is none, or if it is not usable (`0/1`).
    pub ratio: Option<(f32, f32)>,
    /// The one of an image or a video goes first.
    pub auto: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum VerticalAlign {
    #[default]
    Baseline,
    Sub,
    Super,
    Top,
    TextTop,
    Middle,
    Bottom,
    TextBottom,
    /// Upwards from the baseline. The percentages, of the height of the line.
    Length(Length),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ScrollSnapType {
    /// `None` if it does not snap.
    pub axis: Option<SnapAxis>,
    pub mandatory: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Contain {
    pub size: bool,
    pub inline_size: bool,
    pub layout: bool,
    pub style: bool,
    pub paint: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Columns {
    pub count: Option<u32>,
    pub width: Option<Length>,
    pub fill: ColumnFill,
    pub span: ColumnSpan,
    /// `column-rule`; the width is 0 if there is no line. The gap is `flex.column_gap`.
    pub rule_width: ColumnRuleWidth,
    pub rule_style: BorderStyle,
    pub rule_color: Color,
}

/// Pixels; its initial value is `medium`.
#[derive(Clone, PartialEq, Debug)]
pub struct ColumnRuleWidth(pub Length);

impl Default for ColumnRuleWidth {
    fn default() -> Self {
        Self(Length::px(3.0))
    }
}

/// `line-clamp`: after how many lines it ends, and with what.
#[derive(Clone, PartialEq, Debug)]
pub struct MaxLines {
    pub lines: Option<u32>,
    pub mark: TextOverflow,
}

impl Default for MaxLines {
    fn default() -> Self {
        Self {
            lines: None,
            mark: TextOverflow::Ellipsis,
        }
    }
}

/// What to put where the text is cut.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum TextOverflow {
    #[default]
    Clip,
    Ellipsis,
    Text(Atom),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TouchAction {
    pub pan_x: bool,
    pub pan_y: bool,
    pub pinch_zoom: bool,
    /// The rest: double tap.
    pub other: bool,
}

impl Default for TouchAction {
    fn default() -> Self {
        Self {
            pan_x: true,
            pan_y: true,
            pinch_zoom: true,
            other: true,
        }
    }
}

// ---------------------------------------------------------------------------------------------- flex and grid

/// Flexible boxes, plus the alignment and gaps that grid and the rest share with them.
#[derive(Clone, PartialEq, Debug)]
pub struct Flex {
    pub direction: FlexDirection,
    pub wrap: FlexWrap,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Size,
    pub order: i32,
    pub align_items: Alignment,
    /// `Auto` is what the parent says in `align_items`.
    pub align_self: Alignment,
    pub align_content: Alignment,
    pub justify_items: Alignment,
    pub justify_self: Alignment,
    pub justify_content: Alignment,
    /// `None` is `normal`: 0, or `1em` between columns of text.
    pub row_gap: Option<Length>,
    pub column_gap: Option<Length>,
}

impl Default for Flex {
    fn default() -> Self {
        Self {
            direction: Default::default(),
            wrap: Default::default(),
            grow: 0.0,
            shrink: 1.0,
            basis: Size::Auto,
            order: 0,
            align_items: Alignment::NORMAL,
            align_self: Alignment::AUTO,
            align_content: Alignment::NORMAL,
            justify_items: Alignment::NORMAL,
            justify_self: Alignment::AUTO,
            justify_content: Alignment::NORMAL,
            row_gap: None,
            column_gap: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Alignment {
    pub at: Align,
    pub overflow: AlignOverflow,
    /// `legacy` of `justify-items`.
    pub legacy: bool,
}

impl Alignment {
    pub const NORMAL: Self = Self::new(Align::Normal);
    pub const AUTO: Self = Self::new(Align::Auto);
    pub const fn new(at: Align) -> Self {
        Self {
            at,
            overflow: AlignOverflow::Default,
            legacy: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AlignOverflow {
    #[default]
    Default,
    /// Never out of the container by its start.
    Safe,
    Unsafe,
}

keywords! {
    FlexDirection { Row = "row", RowReverse = "row-reverse", Column = "column", ColumnReverse = "column-reverse" }
    FlexWrap { NoWrap = "nowrap", Wrap = "wrap", WrapReverse = "wrap-reverse" }
    Align {
        Normal = "normal", Auto = "auto", Stretch = "stretch", Start = "start", End = "end", Center = "center",
        FlexStart = "flex-start", FlexEnd = "flex-end", SelfStart = "self-start", SelfEnd = "self-end",
        Left = "left", Right = "right", Baseline = "baseline" | "first baseline", LastBaseline = "last baseline",
        SpaceBetween = "space-between", SpaceAround = "space-around", SpaceEvenly = "space-evenly",
        AnchorCenter = "anchor-center",
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Grid {
    pub columns: GridTemplate,
    pub rows: GridTemplate,
    pub areas: Option<Arc<GridAreas>>,
    /// They repeat for as many implicit tracks as there are. Empty is `auto`.
    pub auto_columns: Vec<TrackSize>,
    pub auto_rows: Vec<TrackSize>,
    pub auto_flow: GridAutoFlow,
    pub column_start: GridLine,
    pub column_end: GridLine,
    pub row_start: GridLine,
    pub row_end: GridLine,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum GridTemplate {
    #[default]
    None,
    Tracks(Arc<[Track]>),
    /// With the names it gives to the lines.
    Subgrid(Arc<[Track]>),
}

/// An element of a list of tracks. `repeat(3, …)` is already unrolled, with a limit of 10 000 tracks.
#[derive(Clone, PartialEq, Debug)]
pub enum Track {
    /// Names of the line that goes between the one before and the one after.
    Names(Vec<Atom>),
    Size(TrackSize),
    /// `repeat(auto-fill, …)`, or `auto-fit`, which folds the empty ones.
    AutoRepeat {
        fit: bool,
        tracks: Vec<Track>,
    },
    /// Only in the declaration.
    Repeat(u32, Vec<Track>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum TrackSize {
    Breadth(TrackBreadth),
    MinMax(TrackBreadth, TrackBreadth),
    FitContent(Length),
}

#[derive(Clone, PartialEq, Debug)]
pub enum TrackBreadth {
    Length(Length),
    Fr(f32),
    Auto,
    MinContent,
    MaxContent,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct GridAreas {
    pub columns: u32,
    /// By rows, `columns` in each; `None` is a cell without a name.
    pub cells: Vec<Option<Atom>>,
    pub areas: Vec<GridArea>,
}

/// Lines from 0; the ends are not included.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GridArea {
    pub name: Atom,
    pub rows: (u32, u32),
    pub columns: (u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GridAutoFlow {
    pub column: bool,
    pub dense: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum GridLine {
    #[default]
    Auto,
    /// Never 0; negative from the end. With a name, the nth line called like that.
    Line(i32, Option<Atom>),
    /// A name alone: the edge of that area, or the first line with it.
    Name(Atom),
    Span(u32, Option<Atom>),
}

// ---------------------------------------------------------------------------------------------- borders and backgrounds

#[derive(Clone, PartialEq, Debug)]
pub struct Border {
    /// 0 where there is no line.
    pub width: Sides<Length>,
    pub style: Sides<BorderStyle>,
    pub color: Sides<Color>,
    /// Horizontal and vertical radius; the percentages, of the width and of the height of the box.
    pub radius: Corners<(Length, Length)>,
    pub image: BorderImage,
    pub outline_width: Length,
    pub outline_style: OutlineStyle,
    /// `None` is `auto`: the text color, or the accent if the style is `auto`.
    pub outline_color: Option<Color>,
    pub outline_offset: Length,
}

impl Default for Border {
    fn default() -> Self {
        let medium = Length::px(3.0);
        Self {
            width: Sides::all(medium.clone()),
            style: Default::default(),
            color: Sides::all(Color::CURRENT),
            radius: Default::default(),
            image: Default::default(),
            outline_width: medium,
            outline_style: Default::default(),
            outline_color: None,
            outline_offset: Length::ZERO,
        }
    }
}

keywords! {
    BorderStyle {
        None = "none", Hidden = "hidden", Dotted = "dotted", Dashed = "dashed", Solid = "solid", Double = "double",
        Groove = "groove", Ridge = "ridge", Inset = "inset", Outset = "outset",
    }
    OutlineStyle {
        None = "none", Auto = "auto", Dotted = "dotted", Dashed = "dashed", Solid = "solid", Double = "double",
        Groove = "groove", Ridge = "ridge", Inset = "inset", Outset = "outset",
    }
    Repeat { Repeat = "repeat", NoRepeat = "no-repeat", Space = "space", Round = "round", Stretch = "stretch" }
    BackgroundBox {
        BorderBox = "border-box", PaddingBox = "padding-box", ContentBox = "content-box",
        /// Only to cut: the background is seen through the letters.
        Text = "text" | "-webkit-text", BorderArea = "border-area",
        /// These, only in masks and `clip-path`.
        MarginBox = "margin-box", FillBox = "fill-box", StrokeBox = "stroke-box", ViewBox = "view-box",
        NoClip = "no-clip",
    }
    Attachment { Scroll = "scroll", Fixed = "fixed", Local = "local" }
    BlendMode {
        Normal = "normal", Multiply = "multiply", Screen = "screen", Overlay = "overlay", Darken = "darken",
        Lighten = "lighten", ColorDodge = "color-dodge", ColorBurn = "color-burn", HardLight = "hard-light",
        SoftLight = "soft-light", Difference = "difference", Exclusion = "exclusion", Hue = "hue",
        Saturation = "saturation", Color = "color", Luminosity = "luminosity", PlusLighter = "plus-lighter",
        PlusDarker = "plus-darker",
    }
    MaskType { Luminance = "luminance", Alpha = "alpha" }
    MaskBorderMode { Alpha = "alpha", Luminance = "luminance" }
    MaskMode { MatchSource = "match-source", Alpha = "alpha", Luminance = "luminance" }
    MaskComposite {
        Add = "add" | "source-over", Subtract = "subtract" | "source-out", Intersect = "intersect" | "source-in",
        Exclude = "exclude" | "xor",
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct BorderImage {
    pub source: Image,
    pub slice: Sides<NumberOrLength>,
    pub fill: bool,
    /// Numbers are times the width of the border; `None` is `auto`.
    pub width: Sides<Option<NumberOrLength>>,
    pub outset: Sides<NumberOrLength>,
    pub repeat: (Repeat, Repeat),
}

impl Default for BorderImage {
    fn default() -> Self {
        Self {
            source: Image::None,
            slice: Sides::all(NumberOrLength::Length(Length::percent(1.0))),
            fill: false,
            width: Sides::all(Some(NumberOrLength::Number(1.0))),
            outset: Sides::all(NumberOrLength::Number(0.0)),
            repeat: (Repeat::Stretch, Repeat::Stretch),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum NumberOrLength {
    Number(f32),
    Length(Length),
}

/// The lists have at least one element, and those shorter than `images` repeat: `layers()` puts them together.
#[derive(Clone, PartialEq, Debug)]
pub struct Background {
    pub color: Color,
    pub images: Vec<Image>,
    pub x: Vec<Length>,
    pub y: Vec<Length>,
    pub size: Vec<BackgroundSize>,
    pub repeat: Vec<(Repeat, Repeat)>,
    pub origin: Vec<BackgroundBox>,
    pub clip: Vec<BackgroundBox>,
    pub attachment: Vec<Attachment>,
    pub blend: Vec<BlendMode>,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            color: Color::TRANSPARENT,
            images: vec![Image::None],
            x: vec![Length::percent(0.0)],
            y: vec![Length::percent(0.0)],
            size: vec![Default::default()],
            repeat: vec![Default::default()],
            origin: vec![BackgroundBox::PaddingBox],
            clip: vec![BackgroundBox::BorderBox],
            attachment: vec![Default::default()],
            blend: vec![Default::default()],
        }
    }
}

/// An image of the background, or of a mask, with all that says how it goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Layer<'a> {
    pub image: &'a Image,
    /// The percentages, of what is left: `resolve(box - image)`.
    pub x: &'a Length,
    pub y: &'a Length,
    pub size: &'a BackgroundSize,
    pub repeat: (Repeat, Repeat),
    pub origin: BackgroundBox,
    pub clip: BackgroundBox,
    pub attachment: Attachment,
    pub blend: BlendMode,
}

fn cycle<T>(list: &[T], n: usize) -> &T {
    &list[n % list.len().max(1)]
}

impl Background {
    /// The ones that have an image, from the top one to the bottom one: they have to be painted backwards.
    pub fn layers(&self) -> impl DoubleEndedIterator<Item = Layer<'_>> {
        self.images
            .iter()
            .enumerate()
            .filter(|(_, i)| **i != Image::None)
            .map(|(n, image)| Layer {
                image,
                x: cycle(&self.x, n),
                y: cycle(&self.y, n),
                size: cycle(&self.size, n),
                repeat: *cycle(&self.repeat, n),
                origin: *cycle(&self.origin, n),
                clip: *cycle(&self.clip, n),
                attachment: *cycle(&self.attachment, n),
                blend: *cycle(&self.blend, n),
            })
    }
    /// How the color is cut: as the bottom layer.
    pub fn color_clip(&self) -> BackgroundBox {
        *cycle(&self.clip, self.images.len().saturating_sub(1))
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum BackgroundSize {
    Cover,
    Contain,
    /// Width and height.
    Size(LengthOrAuto, LengthOrAuto),
}

impl Default for BackgroundSize {
    fn default() -> Self {
        Self::Size(LengthOrAuto::Auto, LengthOrAuto::Auto)
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Image {
    #[default]
    None,
    Url(Url),
    Gradient(Arc<Gradient>),
    /// `image-set()`. Computed there is only one, that of the scale of the screen, and only if it is not 1.
    Set(Arc<[(Image, f32)]>),
    /// `cross-fade()`: how much there is of each one. `None`, only in the declaration, is what the rest leave.
    Fade(Arc<[(Image, Option<f32>)]>),
}

impl Image {
    /// The addresses in it. A `cross-fade()` can only be a few levels deep.
    pub fn urls(&self, f: &mut dyn FnMut(&Url)) {
        match self {
            Self::Url(u) => f(u),
            Self::Fade(all) => all.iter().for_each(|i| i.0.urls(f)),
            Self::Set(all) => all.iter().for_each(|i| i.0.urls(f)),
            _ => {}
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Gradient {
    pub kind: GradientKind,
    pub repeating: bool,
    pub stops: Vec<GradientStop>,
    pub space: crate::color::Interpolation,
}

#[derive(Clone, PartialEq, Debug)]
pub enum GradientKind {
    /// Degrees: 0 goes up and 90, to the right.
    Linear(f32),
    /// `to top right`: the angle depends on the proportions. -1, 0 or 1 to the right and downwards.
    LinearTo(i8, i8),
    Radial {
        circle: bool,
        size: RadialSize,
        center: Position2,
    },
    Conic {
        from: f32,
        center: Position2,
    },
}

#[derive(Clone, PartialEq, Debug)]
pub enum RadialSize {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
    /// Horizontal and vertical; equal in a circle.
    Radii(Length, Length),
}

/// Without a color, it is a hint: where the middle between its neighbours goes.
#[derive(Clone, PartialEq, Debug)]
pub struct GradientStop {
    pub color: Option<Color>,
    /// Of the line of the gradient. In a cone the percentage is of the whole turn, also if degrees were given.
    pub at: Option<Length>,
}

// ---------------------------------------------------------------------------------------------- effects

#[derive(Clone, PartialEq, Debug)]
pub struct Effects {
    pub opacity: f32,
    pub transform: Vec<TransformOp>,
    pub translate: Option<(Length, Length, Length)>,
    /// Axis and degrees.
    pub rotate: Option<([f32; 3], f32)>,
    pub scale: Option<[f32; 3]>,
    pub transform_origin: (Length, Length, Length),
    pub transform_box: TransformBox,
    pub transform_style: TransformStyle,
    pub perspective: Option<Length>,
    pub perspective_origin: Position2,
    pub backface: Backface,
    pub filter: Vec<Filter>,
    pub backdrop_filter: Vec<Filter>,
    pub box_shadow: Vec<Shadow>,
    pub clip_path: ClipPath,
    /// Only for what is `absolute` or `fixed`.
    pub clip: Clip,
    /// As the background, without color.
    pub mask: Mask,
    /// Of a `<mask>`: what of it counts.
    pub mask_type: MaskType,
    pub blend: BlendMode,
    pub isolation: Isolation,
    pub will_change: Vec<Atom>,
}

impl Default for Effects {
    fn default() -> Self {
        let half = Length::percent(0.5);
        Self {
            opacity: 1.0,
            transform: vec![],
            translate: None,
            rotate: None,
            scale: None,
            transform_origin: (half.clone(), half, Length::ZERO),
            transform_box: Default::default(),
            transform_style: Default::default(),
            perspective: None,
            perspective_origin: Position2::CENTER,
            backface: Default::default(),
            filter: vec![],
            backdrop_filter: vec![],
            box_shadow: vec![],
            clip_path: Default::default(),
            clip: Default::default(),
            mask: Default::default(),
            mask_type: Default::default(),
            blend: Default::default(),
            isolation: Default::default(),
            will_change: vec![],
        }
    }
}

keywords! {
    TransformBox {
        ViewBox = "view-box", ContentBox = "content-box", BorderBox = "border-box", FillBox = "fill-box",
        StrokeBox = "stroke-box",
    }
    TransformStyle { Flat = "flat", Preserve3d = "preserve-3d" }
    Backface { Visible = "visible", Hidden = "hidden" }
    Isolation { Auto = "auto", Isolate = "isolate" }
    FillRule { NonZero = "nonzero", EvenOdd = "evenodd" }
}

/// Angles in degrees. The 2D forms are the 3D ones with the third axis at rest.
#[derive(Clone, PartialEq, Debug)]
pub enum TransformOp {
    Translate(Length, Length, Length),
    Scale(f32, f32, f32),
    Rotate([f32; 3], f32),
    Skew(f32, f32),
    Matrix([f32; 6]),
    Matrix3d(Box<[f32; 16]>),
    /// `None` is `perspective(none)`.
    Perspective(Option<Length>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Filter {
    /// Standard deviation.
    Blur(Length),
    Brightness(f32),
    Contrast(f32),
    Grayscale(f32),
    /// Degrees.
    HueRotate(f32),
    Invert(f32),
    Opacity(f32),
    Saturate(f32),
    Sepia(f32),
    DropShadow(Shadow),
    Url(Url),
}

/// `area` can only be one of the three first boxes.
#[derive(Clone, PartialEq, Debug)]
pub struct OverflowClipMargin {
    pub area: BackgroundBox,
    pub away: Length,
}

impl Default for OverflowClipMargin {
    fn default() -> Self {
        Self {
            area: BackgroundBox::PaddingBox,
            away: Length::ZERO,
        }
    }
}

/// `clip: rect(…)`: how far each side is from the top left corner of the box, and `auto` is where it was.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Clip(pub Option<Sides<LengthOrAuto>>);

#[derive(Clone, PartialEq, Debug, Default)]
pub enum ClipPath {
    #[default]
    None,
    Url(Url),
    Box(BackgroundBox),
    Shape(Arc<BasicShape>, BackgroundBox),
}

#[derive(Clone, PartialEq, Debug)]
pub enum BasicShape {
    Inset(Sides<Length>, Corners<(Length, Length)>),
    Circle(ShapeRadius, Option<Position2>),
    Ellipse(ShapeRadius, ShapeRadius, Option<Position2>),
    Polygon(FillRule, Vec<(Length, Length)>),
    /// As the `d` of a `<path>`.
    Path(FillRule, Atom),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum ShapeRadius {
    #[default]
    ClosestSide,
    FarthestSide,
    Length(Length),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mask {
    pub images: Vec<Image>,
    pub x: Vec<Length>,
    pub y: Vec<Length>,
    pub size: Vec<BackgroundSize>,
    pub repeat: Vec<(Repeat, Repeat)>,
    pub origin: Vec<BackgroundBox>,
    pub clip: Vec<BackgroundBox>,
    pub mode: Vec<MaskMode>,
    pub composite: Vec<MaskComposite>,
    /// `mask-border`, that is one more.
    pub border: BorderImage,
    pub border_mode: MaskBorderMode,
}

impl Default for Mask {
    fn default() -> Self {
        Self {
            images: vec![Image::None],
            x: vec![Length::percent(0.0)],
            y: vec![Length::percent(0.0)],
            size: vec![Default::default()],
            repeat: vec![Default::default()],
            origin: vec![BackgroundBox::BorderBox],
            clip: vec![BackgroundBox::BorderBox],
            mode: vec![Default::default()],
            composite: vec![Default::default()],
            border: BorderImage {
                slice: Sides::all(NumberOrLength::Number(0.0)),
                width: Sides::all(None),
                ..Default::default()
            },
            border_mode: Default::default(),
        }
    }
}

impl Mask {
    pub fn layers(&self) -> impl DoubleEndedIterator<Item = (Layer<'_>, MaskMode, MaskComposite)> {
        self.images
            .iter()
            .enumerate()
            .filter(|(_, i)| **i != Image::None)
            .map(|(n, image)| {
                let layer = Layer {
                    image,
                    x: cycle(&self.x, n),
                    y: cycle(&self.y, n),
                    size: cycle(&self.size, n),
                    repeat: *cycle(&self.repeat, n),
                    origin: *cycle(&self.origin, n),
                    clip: *cycle(&self.clip, n),
                    attachment: Attachment::Scroll,
                    blend: BlendMode::Normal,
                };
                (layer, *cycle(&self.mode, n), *cycle(&self.composite, n))
            })
    }
}

// ---------------------------------------------------------------------------------------------- generated content

/// Generated content and the lines over the text.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Generated {
    /// As declared. What has to be drawn, with the counters already as text, is in `Styles::generated`.
    pub content: Content,
    pub counter_increment: Vec<(Atom, i32)>,
    pub counter_reset: Vec<CounterReset>,
    pub counter_set: Vec<(Atom, i32)>,
    /// It is not inherited, but the line crosses also the text of the descendants in flow.
    pub decoration: TextDecoration,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CounterReset {
    pub name: Atom,
    /// `None` in a `reversed()` one without a number: it starts at the number of items.
    pub value: Option<i32>,
    pub reversed: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Content {
    #[default]
    Normal,
    None,
    /// And the alternative text, if there is one.
    Items(Arc<[ContentItem]>, Option<Arc<[ContentItem]>>),
}

#[derive(Clone, PartialEq, Debug)]
pub enum ContentItem {
    Text(Atom),
    Image(Image),
    Attribute(Atom, Option<Atom>),
    Counter(Atom, ListStyleType),
    /// With what goes between levels.
    Counters(Atom, Atom, ListStyleType),
    OpenQuote,
    CloseQuote,
    NoOpenQuote,
    NoCloseQuote,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct TextDecoration {
    pub line: DecorationLine,
    pub style: DecorationStyle,
    pub color: Color,
    pub thickness: DecorationThickness,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct DecorationLine {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
    pub blink: bool,
    pub spelling_error: bool,
    pub grammar_error: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum DecorationThickness {
    #[default]
    Auto,
    FromFont,
    /// The percentages, of `1em`.
    Length(Length),
}

keywords! {
    DecorationStyle { Solid = "solid", Double = "double", Dotted = "dotted", Dashed = "dashed", Wavy = "wavy" }
}

// ---------------------------------------------------------------------------------------------- motion

/// As with the background, the lists shorter than `names` or `properties` repeat. Times in seconds.
#[derive(Clone, PartialEq, Debug)]
pub struct Motion {
    /// `None` is `none`.
    pub names: Vec<Option<Atom>>,
    /// `None` is `auto`.
    pub durations: Vec<Option<f32>>,
    pub delays: Vec<f32>,
    pub easings: Vec<Easing>,
    /// `f32::INFINITY` for `infinite`.
    pub iterations: Vec<f32>,
    pub directions: Vec<AnimationDirection>,
    pub fills: Vec<AnimationFill>,
    pub states: Vec<AnimationState>,
    pub compositions: Vec<AnimationComposition>,
    pub transition_properties: Vec<TransitionProperty>,
    pub transition_durations: Vec<f32>,
    pub transition_delays: Vec<f32>,
    pub transition_easings: Vec<Easing>,
    pub transition_behaviors: Vec<TransitionBehavior>,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            names: vec![None],
            durations: vec![None],
            delays: vec![0.0],
            easings: vec![Easing::EASE],
            iterations: vec![1.0],
            directions: vec![Default::default()],
            fills: vec![Default::default()],
            states: vec![Default::default()],
            compositions: vec![Default::default()],
            transition_properties: vec![TransitionProperty::All],
            transition_durations: vec![0.0],
            transition_delays: vec![0.0],
            transition_easings: vec![Easing::EASE],
            transition_behaviors: vec![Default::default()],
        }
    }
}

keywords! {
    AnimationDirection {
        Normal = "normal", Reverse = "reverse", Alternate = "alternate", AlternateReverse = "alternate-reverse",
    }
    AnimationFill { None = "none", Forwards = "forwards", Backwards = "backwards", Both = "both" }
    AnimationState { Running = "running", Paused = "paused" }
    AnimationComposition { Replace = "replace", Add = "add", Accumulate = "accumulate" }
    TransitionBehavior { Normal = "normal", AllowDiscrete = "allow-discrete" }
}

#[derive(Clone, PartialEq, Debug)]
pub enum TransitionProperty {
    None,
    All,
    /// Of one property (also a shorthand, or `--one`).
    Name(Atom),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Easing {
    Cubic([f32; 4]),
    Steps(u32, StepPosition),
    /// Pairs of input and output of `linear()`; `linear` alone is `[(0, 0), (1, 1)]`.
    Linear(Arc<[(f32, f32)]>),
}

impl Easing {
    pub const EASE: Self = Self::Cubic([0.25, 0.1, 0.25, 1.0]);
}

keywords! {
    StepPosition {
        JumpEnd = "jump-end" | "end", JumpStart = "jump-start" | "start", JumpNone = "jump-none",
        JumpBoth = "jump-both",
    }
}

// ---------------------------------------------------------------------------------------------- SVG

/// What is inherited in drawings.
#[derive(Clone, PartialEq, Debug)]
pub struct Svg {
    pub fill: Paint,
    pub fill_opacity: f32,
    pub fill_rule: FillRule,
    pub clip_rule: FillRule,
    pub stroke: Paint,
    pub stroke_opacity: f32,
    pub stroke_width: Length,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    pub miter_limit: f32,
    /// Empty is `none`.
    pub dash_array: Vec<Length>,
    pub dash_offset: Length,
    pub text_anchor: TextAnchor,
    /// Fill, stroke and markers, in the order they are painted.
    pub paint_order: [PaintStep; 3],
    pub marker_start: Option<Url>,
    pub marker_mid: Option<Url>,
    pub marker_end: Option<Url>,
    pub shape_rendering: ShapeRendering,
}

impl Default for Svg {
    fn default() -> Self {
        Self {
            fill: Paint::Color(Color::BLACK),
            fill_opacity: 1.0,
            fill_rule: Default::default(),
            clip_rule: Default::default(),
            stroke: Paint::None,
            stroke_opacity: 1.0,
            stroke_width: Length::px(1.0),
            line_cap: Default::default(),
            line_join: Default::default(),
            miter_limit: 4.0,
            dash_array: vec![],
            dash_offset: Length::ZERO,
            text_anchor: Default::default(),
            paint_order: [PaintStep::Fill, PaintStep::Stroke, PaintStep::Markers],
            marker_start: None,
            marker_mid: None,
            marker_end: None,
            shape_rendering: Default::default(),
        }
    }
}

keywords! {
    LineCap { Butt = "butt", Round = "round", Square = "square" }
    LineJoin { Miter = "miter" | "miter-clip" | "arcs", Round = "round", Bevel = "bevel" }
    TextAnchor { Start = "start", Middle = "middle", End = "end" }
    PaintStep { Fill = "fill", Stroke = "stroke", Markers = "markers" }
    ShapeRendering {
        Auto = "auto", OptimizeSpeed = "optimizespeed", CrispEdges = "crispedges",
        GeometricPrecision = "geometricprecision",
    }
    VectorEffect { None = "none", NonScalingStroke = "non-scaling-stroke" }
    DominantBaseline {
        Auto = "auto", TextBottom = "text-bottom" | "text-after-edge", Alphabetic = "alphabetic",
        Ideographic = "ideographic", Middle = "middle", Central = "central", Mathematical = "mathematical",
        Hanging = "hanging", TextTop = "text-top" | "text-before-edge",
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Paint {
    #[default]
    None,
    Color(Color),
    /// A gradient or pattern of the document, and what to use if it is not there.
    Url(Url, Option<Color>),
    ContextFill,
    ContextStroke,
}

/// What is not inherited in drawings.
#[derive(Clone, PartialEq, Debug)]
pub struct Shape {
    pub cx: Length,
    pub cy: Length,
    pub r: Length,
    pub rx: LengthOrAuto,
    pub ry: LengthOrAuto,
    pub x: Length,
    pub y: Length,
    /// Of a `<path>`.
    pub d: Option<Atom>,
    pub stop_color: Color,
    pub stop_opacity: f32,
    pub flood_color: Color,
    pub flood_opacity: f32,
    pub lighting_color: Color,
    pub vector_effect: VectorEffect,
    pub dominant_baseline: DominantBaseline,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            cx: Length::ZERO,
            cy: Length::ZERO,
            r: Length::ZERO,
            rx: LengthOrAuto::Auto,
            ry: LengthOrAuto::Auto,
            x: Length::ZERO,
            y: Length::ZERO,
            d: None,
            stop_color: Color::BLACK,
            stop_opacity: 1.0,
            flood_color: Color::BLACK,
            flood_opacity: 1.0,
            lighting_color: Color::WHITE,
            vector_effect: Default::default(),
            dominant_baseline: Default::default(),
        }
    }
}

// ---------------------------------------------------------------------------------------------- the whole

impl Default for ComputedStyle {
    fn default() -> Self {
        Self::initial().clone()
    }
}

impl ComputedStyle {
    /// Every property at its initial value.
    pub fn initial() -> &'static Self {
        static INITIAL: OnceLock<ComputedStyle> = OnceLock::new();
        INITIAL.get_or_init(|| {
            let border = Border {
                width: Sides::all(Length::ZERO),
                outline_width: Length::ZERO,
                ..Default::default()
            };
            let mut layout = Layout::default();
            layout.columns.rule_width = ColumnRuleWidth(Length::ZERO);
            layout.margin = Sides::all(LengthOrAuto::Length(Length::ZERO));
            ComputedStyle {
                font: Default::default(),
                text: Default::default(),
                svg: Default::default(),
                custom: Default::default(),
                layout: Arc::new(layout),
                flex: Default::default(),
                grid: Default::default(),
                border: Arc::new(border),
                background: Default::default(),
                effects: Default::default(),
                content: Default::default(),
                motion: Default::default(),
                shape: Default::default(),
                visited: None,
            }
        })
    }

    /// For a box without an element: what is inherited from `self`, and the rest at its initial value.
    pub fn anonymous(&self, display: Display) -> Self {
        let mut s = Self {
            font: self.font.clone(),
            text: self.text.clone(),
            svg: self.svg.clone(),
            custom: self.custom.clone(),
            ..Self::initial().clone()
        };
        if let Some(v) = &self.visited {
            s.visited = Some(Arc::new(VisitedColors {
                color: v.color.clone(),
                fill: v.fill.clone(),
                stroke: v.stroke.clone(),
                background: Color::TRANSPARENT,
                border: Sides::all(Color::CURRENT),
                outline: Color::CURRENT,
                decoration: Color::CURRENT,
                column_rule: Color::CURRENT,
            }));
        }
        if display != Display::Inline {
            Arc::make_mut(&mut s.layout).display = display;
        }
        s
    }

    /// Any color of this style, with `currentcolor` resolved. For those that change in a visited link there are
    /// methods of their own.
    pub fn color(&self, color: &Color) -> Rgba {
        color.resolve(self.text_color())
    }

    pub fn text_color(&self) -> Rgba {
        let plain = self.text.color.resolve(Rgba::BLACK);
        match &self.visited {
            Some(v) => v.color.resolve(Rgba::BLACK).with_alpha(plain.a),
            None => plain,
        }
    }

    fn painted(&self, plain: &Color, visited: impl Fn(&VisitedColors) -> &Color) -> Rgba {
        let color = plain.resolve(self.text_color());
        match &self.visited {
            // The transparency is always the one of a link not visited: otherwise how long it takes to paint tells.
            Some(v) if color.a > 0.0 => visited(v).resolve(self.text_color()).with_alpha(color.a),
            _ => color,
        }
    }

    pub fn background_color(&self) -> Rgba {
        self.painted(&self.background.color, |v| &v.background)
    }
    pub fn border_colors(&self) -> Sides<Rgba> {
        Sides {
            top: self.painted(&self.border.color.top, |v| &v.border.top),
            right: self.painted(&self.border.color.right, |v| &v.border.right),
            bottom: self.painted(&self.border.color.bottom, |v| &v.border.bottom),
            left: self.painted(&self.border.color.left, |v| &v.border.left),
        }
    }
    pub fn outline_color(&self) -> Rgba {
        self.painted(
            self.border
                .outline_color
                .as_ref()
                .unwrap_or(&Color::CURRENT),
            |v| &v.outline,
        )
    }
    pub fn decoration_color(&self) -> Rgba {
        self.painted(&self.content.decoration.color, |v| &v.decoration)
    }
    pub fn column_rule_color(&self) -> Rgba {
        self.painted(&self.layout.columns.rule_color, |v| &v.column_rule)
    }

    /// If it paints as one piece, with its own order for `z-index`.
    pub fn is_stacking_context(&self, parent_is_flex_or_grid: bool) -> bool {
        let (l, e) = (&*self.layout, &*self.effects);
        let changes = |names: &[&str]| e.will_change.iter().any(|w| names.contains(&&**w));
        matches!(l.position, Position::Fixed | Position::Sticky)
            || (l.z_index.is_some() && (l.position != Position::Static || parent_is_flex_or_grid))
            || e.opacity < 1.0
            || self.is_transformed()
            || e.perspective.is_some()
            || e.transform_style == TransformStyle::Preserve3d
            || !e.filter.is_empty()
            || !e.backdrop_filter.is_empty()
            || e.clip_path != ClipPath::None
            || e.mask.images.iter().any(|i| *i != Image::None)
            || e.blend != BlendMode::Normal
            || e.isolation == Isolation::Isolate
            || l.contain.layout
            || l.contain.paint
            || l.container_type != ContainerType::Normal
            || changes(&[
                "opacity",
                "transform",
                "filter",
                "z-index",
                "translate",
                "rotate",
                "scale",
                "perspective",
            ])
    }

    pub fn is_transformed(&self) -> bool {
        let e = &*self.effects;
        !e.transform.is_empty() || e.translate.is_some() || e.rotate.is_some() || e.scale.is_some()
    }

    pub fn is_positioned(&self) -> bool {
        self.layout.position != Position::Static
    }
}

impl ComputedStyle {
    pub(crate) fn visit_images(&self, f: &mut dyn FnMut(&Url)) {
        let mut image = |i: &Image| {
            i.urls(f);
        };
        self.background.images.iter().for_each(&mut image);
        image(&self.border.image.source);
        self.effects.mask.images.iter().for_each(&mut image);
        image(&self.effects.mask.border.source);
        if self.layout.display.is_list_item() {
            image(&self.text.list_image);
        }
        self.text.cursor.images.iter().for_each(|i| image(&i.0));
        if let Content::Items(items, _) = &self.content.content {
            items.iter().for_each(|i| {
                if let ContentItem::Image(i) = i {
                    image(i);
                }
            });
        }
    }
}
