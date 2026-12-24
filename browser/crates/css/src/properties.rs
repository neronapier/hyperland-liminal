//! The table of properties: from it comes everything that has to be done with each one.
use crate::color::Color;
use crate::context::Context;
use crate::css::{Css, Field, LENGTH_PERCENT, POSITIVE_PERCENT, Writer};
use crate::images;
use crate::kinds::*;
use crate::parser::Parser;
use crate::style::*;
use crate::values::{Length, Position2, Url};
use std::sync::Arc;

macro_rules! properties {
    ($($id:ident $name:literal $group:ident [$($path:tt)+] $ty:ty = $read:expr;)+) => {
        /// A property that keeps a value by itself: not a shorthand, nor a logical one.
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
        #[repr(u16)]
        pub enum Id { $($id),+ }

        #[derive(Clone, PartialEq, Debug)]
        pub(crate) enum Value { $($id($ty)),+ }

        impl Id {
            pub const ALL: &'static [Self] = &[$(Self::$id),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$id => $name),+ }
            }
            pub fn group(self) -> &'static str {
                match self { $(Self::$id => stringify!($group)),+ }
            }
            /// All of `p` has to be the value.
            pub fn read(self, p: Parser) -> Option<Value> {
                match self {
                    $(Self::$id => {
                        let read: fn(&mut Parser) -> Option<$ty> = $read;
                        p.whole(read).map(Value::$id)
                    })+
                }
            }
            pub fn copy(self, from: &ComputedStyle, to: &mut ComputedStyle) {
                match self {
                    $(Self::$id => {
                        let read = <$ty as Field<_>>::get(&from.$group.$($path)+);
                        if read != <$ty as Field<_>>::get(&to.$group.$($path)+) {
                            Arc::make_mut(&mut to.$group).$($path)+ = from.$group.$($path)+.clone();
                        }
                    })+
                }
            }
            pub fn same(self, a: &ComputedStyle, b: &ComputedStyle) -> bool {
                match self {
                    $(Self::$id => {
                        <$ty as Field<_>>::get(&a.$group.$($path)+) == <$ty as Field<_>>::get(&b.$group.$($path)+)
                    })+
                }
            }
            pub fn write(self, s: &ComputedStyle, w: &mut Writer) {
                match self {
                    $(Self::$id => <$ty as Field<_>>::get(&s.$group.$($path)+).write(w)),+
                }
            }
            /// Leaves in `out` what is between `a` and `b`. `false` if there is nothing in between.
            pub fn lerp(self, a: &ComputedStyle, b: &ComputedStyle, t: f32, out: &mut ComputedStyle, cx: &Context) -> bool {
                match self {
                    $(Self::$id => {
                        let x = <$ty as Field<_>>::get(&a.$group.$($path)+);
                        let y = <$ty as Field<_>>::get(&b.$group.$($path)+);
                        match x.lerp(&y, t) {
                            Some(v) => {
                                Field::set(&v, cx, &mut Arc::make_mut(&mut out.$group).$($path)+);
                                true
                            }
                            None => false,
                        }
                    })+
                }
            }
        }

        impl Value {
            pub fn id(&self) -> Id {
                match self { $(Self::$id(_) => Id::$id),+ }
            }
            pub fn write(&self, w: &mut Writer) {
                match self { $(Self::$id(v) => v.write(w)),+ }
            }
            pub fn apply(&self, cx: &Context, s: &mut ComputedStyle) {
                match self {
                    $(Self::$id(v) => {
                        let slot = &s.$group.$($path)+;
                        let mut new = slot.clone();
                        Field::set(v, cx, &mut new);
                        if new != *slot {
                            Arc::make_mut(&mut s.$group).$($path)+ = new;
                        }
                    })+
                }
            }
        }
    };
}

type Lengths2 = (Length, Length);

fn color(p: &mut Parser) -> Option<Color> {
    p.color()
}
fn keyword<T>(p: &mut Parser, from: fn(&str) -> Option<T>) -> Option<T> {
    p.keyword(from)
}
macro_rules! word {
    ($t:ident) => {
        |p| keyword(p, $t::from_keyword)
    };
}
macro_rules! words {
    ($t:ident) => {
        |p| p.list(|p| keyword(p, $t::from_keyword))
    };
}

pub(crate) fn natural(p: &mut Parser) -> Option<u32> {
    p.integer(1).map(|v| v as u32)
}

#[rustfmt::skip]
properties! {
    // The order matters in the first ones: `cascade` computes them before the rest.
    Direction "direction" text [direction] Direction = word!(Direction);
    WritingMode "writing-mode" text [writing_mode] WritingMode = word!(WritingMode);
    ColorScheme "color-scheme" text [color_scheme] ColorScheme = color_scheme;
    FontFamily "font-family" font [family] Arc<[FontFamily]> = font_families;
    FontSize "font-size" font [size] FontSize = font_size;
    FontWeight "font-weight" font [weight] FontWeight = font_weight;
    FontStretch "font-stretch" font [stretch] Stretch = font_stretch;
    FontStyle "font-style" font [style] FontStyle = font_style;
    FontVariantCaps "font-variant-caps" font [caps] FontCaps = word!(FontCaps);
    FontVariantPosition "font-variant-position" font [position] FontPosition = word!(FontPosition);
    FontVariantLigatures "font-variant-ligatures" font [ligatures] FontLigatures = font_ligatures;
    FontVariantNumeric "font-variant-numeric" font [numeric] FontNumeric = font_numeric;
    FontKerning "font-kerning" font [kerning] FontKerning = word!(FontKerning);
    FontOpticalSizing "font-optical-sizing" font [optical_sizing] OpticalSizing = word!(OpticalSizing);
    FontFeatureSettings "font-feature-settings" font [features] Arc<[FontSetting]> = |p| font_settings(p, true);
    FontVariationSettings "font-variation-settings" font [variations] Arc<[FontSetting]> = |p| font_settings(p, false);
    FontSynthesisWeight "font-synthesis-weight" font [synthesis_weight] Synthesis = word!(Synthesis);
    FontSynthesisStyle "font-synthesis-style" font [synthesis_style] Synthesis = word!(Synthesis);
    LineHeight "line-height" font [line_height] LineHeight = line_height;
    Color "color" text [color] Color = color;
    // From here, in any order.
    LetterSpacing "letter-spacing" font [letter_spacing] Spacing = spacing;
    WordSpacing "word-spacing" font [word_spacing] Spacing = spacing;

    TextAlign "text-align" text [align] TextAlign = word!(TextAlign);
    TextAlignLast "text-align-last" text [align_last] TextAlignLast = word!(TextAlignLast);
    TextJustify "text-justify" text [justify] TextJustify = word!(TextJustify);
    TextIndent "text-indent" text [indent] TextIndent = text_indent;
    TextTransform "text-transform" text [transform] TextTransform = text_transform;
    WhiteSpaceCollapse "white-space-collapse" text [white_space] WhiteSpaceCollapse = word!(WhiteSpaceCollapse);
    TextWrapMode "text-wrap-mode" text [wrap] TextWrapMode = word!(TextWrapMode);
    TextWrapStyle "text-wrap-style" text [wrap_style] TextWrapStyle = word!(TextWrapStyle);
    WordBreak "word-break" text [word_break] WordBreak = word!(WordBreak);
    OverflowWrap "overflow-wrap" text [overflow_wrap] OverflowWrap = word!(OverflowWrap);
    LineBreak "line-break" text [line_break] LineBreak = word!(LineBreak);
    Hyphens "hyphens" text [hyphens] Hyphens = word!(Hyphens);
    HyphenateCharacter "hyphenate-character" text [hyphenate_character] Hyphen = hyphen;
    TabSize "tab-size" text [tab_size] TabSize = tab_size;
    TextOrientation "text-orientation" text [orientation] TextOrientation = word!(TextOrientation);
    TextShadow "text-shadow" text [shadow] TextShadows = TextShadows::read;
    TextUnderlineOffset "text-underline-offset" text [underline_offset] OrAuto<Length> = |p| OrAuto::read(p, |p| p.length(LENGTH_PERCENT));
    TextUnderlinePosition "text-underline-position" text [underline_position] UnderlinePosition = underline_position;
    TextDecorationSkipInk "text-decoration-skip-ink" text [skip_ink] SkipInk = word!(SkipInk);
    TextEmphasisStyle "text-emphasis-style" text [emphasis] TextEmphasis = emphasis;
    TextEmphasisColor "text-emphasis-color" text [emphasis_color] Color = color;
    TextFillColor "-webkit-text-fill-color" text [fill_color] Color = color;
    TextStrokeWidth "-webkit-text-stroke-width" text [stroke_width] LineWidth = line_width;
    TextStrokeColor "-webkit-text-stroke-color" text [stroke_color] Color = color;
    Visibility "visibility" text [visibility] Visibility = word!(Visibility);
    PointerEvents "pointer-events" text [pointer_events] PointerEvents = word!(PointerEvents);
    Cursor "cursor" text [cursor] Box<Cursor> = |p| cursor(p).map(Box::new);
    CaretColor "caret-color" text [caret_color] OrAuto<Color> = |p| OrAuto::read(p, color);
    AccentColor "accent-color" text [accent_color] OrAuto<Color> = |p| OrAuto::read(p, color);
    ListStyleType "list-style-type" text [list_type] ListStyleType = list_style_type;
    ListStylePosition "list-style-position" text [list_position] ListPosition = word!(ListPosition);
    ListStyleImage "list-style-image" text [list_image] Image = |p| p.image_or_none();
    Quotes "quotes" text [quotes] Quotes = quotes;
    BorderCollapse "border-collapse" text [border_collapse] BorderCollapse = word!(BorderCollapse);
    BorderSpacing "border-spacing" text [border_spacing] Lengths2 = |p| {
        let a = positive_length(p)?;
        let b = positive_length(p).unwrap_or_else(|| a.clone());
        Some((a, b))
    };
    CaptionSide "caption-side" text [caption_side] CaptionSide = word!(CaptionSide);
    EmptyCells "empty-cells" text [empty_cells] EmptyCells = word!(EmptyCells);
    Orphans "orphans" text [orphans] u32 = natural;
    Widows "widows" text [widows] u32 = natural;
    ImageOrientation "image-orientation" text [image_orientation] ImageOrientation = word!(ImageOrientation);
    ImageRendering "image-rendering" text [image_rendering] ImageRendering = word!(ImageRendering);
    ScrollbarColor "scrollbar-color" text [scrollbar_color] OrAuto<SharedColors> = |p| OrAuto::read(p, |p| Some(Arc::new((p.color()?, p.color()?))));

    Fill "fill" svg [fill] Paint = paint;
    FillOpacity "fill-opacity" svg [fill_opacity] Unit01 = opacity;
    FillRule "fill-rule" svg [fill_rule] FillRule = word!(FillRule);
    ClipRule "clip-rule" svg [clip_rule] FillRule = word!(FillRule);
    Stroke "stroke" svg [stroke] Paint = paint;
    StrokeOpacity "stroke-opacity" svg [stroke_opacity] Unit01 = opacity;
    StrokeWidth "stroke-width" svg [stroke_width] Length = |p| svg_length(p, POSITIVE_PERCENT);
    StrokeLinecap "stroke-linecap" svg [line_cap] LineCap = word!(LineCap);
    StrokeLinejoin "stroke-linejoin" svg [line_join] LineJoin = word!(LineJoin);
    StrokeMiterlimit "stroke-miterlimit" svg [miter_limit] Positive = positive;
    StrokeDasharray "stroke-dasharray" svg [dash_array] Dashes = dashes;
    StrokeDashoffset "stroke-dashoffset" svg [dash_offset] Length = |p| svg_length(p, LENGTH_PERCENT);
    TextAnchor "text-anchor" svg [text_anchor] TextAnchor = word!(TextAnchor);
    PaintOrder "paint-order" svg [paint_order] PaintOrder = paint_order;
    MarkerStart "marker-start" svg [marker_start] OrNone<Url> = marker;
    MarkerMid "marker-mid" svg [marker_mid] OrNone<Url> = marker;
    MarkerEnd "marker-end" svg [marker_end] OrNone<Url> = marker;
    ShapeRendering "shape-rendering" svg [shape_rendering] ShapeRendering = word!(ShapeRendering);

    Display "display" layout [display] Display = display;
    Position "position" layout [position] Position = word!(Position);
    Float "float" layout [float] Float = word!(Float);
    Clear "clear" layout [clear] Clear = word!(Clear);
    Top "top" layout [inset.top] LengthOrAuto = margin;
    Right "right" layout [inset.right] LengthOrAuto = margin;
    Bottom "bottom" layout [inset.bottom] LengthOrAuto = margin;
    Left "left" layout [inset.left] LengthOrAuto = margin;
    MarginTop "margin-top" layout [margin.top] LengthOrAuto = margin;
    MarginRight "margin-right" layout [margin.right] LengthOrAuto = margin;
    MarginBottom "margin-bottom" layout [margin.bottom] LengthOrAuto = margin;
    MarginLeft "margin-left" layout [margin.left] LengthOrAuto = margin;
    PaddingTop "padding-top" layout [padding.top] Length = padding;
    PaddingRight "padding-right" layout [padding.right] Length = padding;
    PaddingBottom "padding-bottom" layout [padding.bottom] Length = padding;
    PaddingLeft "padding-left" layout [padding.left] Length = padding;
    Width "width" layout [width] Size = Size::read;
    Height "height" layout [height] Size = Size::read;
    MinWidth "min-width" layout [min_width] Size = Size::read;
    MinHeight "min-height" layout [min_height] Size = Size::read;
    MaxWidth "max-width" layout [max_width] MaxSize = MaxSize::read;
    MaxHeight "max-height" layout [max_height] MaxSize = MaxSize::read;
    BoxSizing "box-sizing" layout [box_sizing] BoxSizing = word!(BoxSizing);
    AspectRatio "aspect-ratio" layout [aspect_ratio] AspectRatio = aspect_ratio;
    OverflowClipMargin "overflow-clip-margin" layout [overflow_clip_margin] OverflowClipMargin = overflow_clip_margin;
    OverflowX "overflow-x" layout [overflow_x] Overflow = word!(Overflow);
    OverflowY "overflow-y" layout [overflow_y] Overflow = word!(Overflow);
    OverflowAnchor "overflow-anchor" layout [overflow_anchor] OverflowAnchor = word!(OverflowAnchor);
    OverscrollBehaviorX "overscroll-behavior-x" layout [overscroll_x] Overscroll = word!(Overscroll);
    OverscrollBehaviorY "overscroll-behavior-y" layout [overscroll_y] Overscroll = word!(Overscroll);
    ScrollBehavior "scroll-behavior" layout [scroll_behavior] ScrollBehavior = word!(ScrollBehavior);
    ScrollMarginTop "scroll-margin-top" layout [scroll_margin.top] Length = plain_length;
    ScrollMarginRight "scroll-margin-right" layout [scroll_margin.right] Length = plain_length;
    ScrollMarginBottom "scroll-margin-bottom" layout [scroll_margin.bottom] Length = plain_length;
    ScrollMarginLeft "scroll-margin-left" layout [scroll_margin.left] Length = plain_length;
    ScrollPaddingTop "scroll-padding-top" layout [scroll_padding.top] LengthOrAuto = positive_or_auto;
    ScrollPaddingRight "scroll-padding-right" layout [scroll_padding.right] LengthOrAuto = positive_or_auto;
    ScrollPaddingBottom "scroll-padding-bottom" layout [scroll_padding.bottom] LengthOrAuto = positive_or_auto;
    ScrollPaddingLeft "scroll-padding-left" layout [scroll_padding.left] LengthOrAuto = positive_or_auto;
    ScrollSnapType "scroll-snap-type" layout [scroll_snap_type] ScrollSnapType = snap_type;
    ScrollSnapAlign "scroll-snap-align" layout [scroll_snap_align] (SnapAlign, SnapAlign) = snap_align;
    ScrollSnapStop "scroll-snap-stop" layout [scroll_snap_stop] SnapStop = word!(SnapStop);
    ScrollbarWidth "scrollbar-width" layout [scrollbar_width] ScrollbarWidth = word!(ScrollbarWidth);
    ScrollbarGutter "scrollbar-gutter" layout [scrollbar_gutter] ScrollbarGutter = scrollbar_gutter;
    ZIndex "z-index" layout [z_index] OrAuto<i32> = |p| OrAuto::read(p, |p| p.integer(i32::MIN));
    VerticalAlign "vertical-align" layout [vertical_align] VerticalAlign = vertical_align;
    ObjectFit "object-fit" layout [object_fit] ObjectFit = word!(ObjectFit);
    ObjectPosition "object-position" layout [object_position] Box<Position2> = object_position;
    TableLayout "table-layout" layout [table_layout] TableLayout = word!(TableLayout);
    Contain "contain" layout [contain] Contain = contain;
    ContentVisibility "content-visibility" layout [content_visibility] ContentVisibility = word!(ContentVisibility);
    ContainerType "container-type" layout [container_type] ContainerType = word!(ContainerType);
    ContainerName "container-name" layout [container_name] Names = |p| names(p, &["none", "and", "or", "not"]);
    ColumnCount "column-count" layout [columns.count] OrAuto<u32> = |p| OrAuto::read(p, natural);
    ColumnWidth "column-width" layout [columns.width] OrAuto<Length> = |p| OrAuto::read(p, positive_length);
    ColumnFill "column-fill" layout [columns.fill] ColumnFill = word!(ColumnFill);
    ColumnSpan "column-span" layout [columns.span] ColumnSpan = word!(ColumnSpan);
    ColumnRuleWidth "column-rule-width" layout [columns.rule_width] LineWidth = line_width;
    ColumnRuleStyle "column-rule-style" layout [columns.rule_style] BorderStyle = word!(BorderStyle);
    ColumnRuleColor "column-rule-color" layout [columns.rule_color] Color = color;
    BreakBefore "break-before" layout [break_before] Break = word!(Break);
    BreakAfter "break-after" layout [break_after] Break = word!(Break);
    BreakInside "break-inside" layout [break_inside] BreakInside = word!(BreakInside);
    TextOverflow "text-overflow" layout [text_overflow] TextOverflow = text_overflow;
    MaxLines "line-clamp" layout [max_lines] MaxLines = max_lines;
    LineClamp "-webkit-line-clamp" layout [line_clamp] OrNone<u32> = |p| OrNone::read(p, natural);
    UnicodeBidi "unicode-bidi" layout [unicode_bidi] UnicodeBidi = word!(UnicodeBidi);
    Resize "resize" layout [resize] Resize = word!(Resize);
    Appearance "appearance" layout [appearance] Appearance = word!(Appearance);
    UserSelect "user-select" layout [user_select] UserSelect = word!(UserSelect);
    TouchAction "touch-action" layout [touch_action] TouchAction = touch_action;
    ShapeMargin "shape-margin" layout [shape_margin] Length = padding;
    FieldSizing "field-sizing" layout [field_sizing] FieldSizing = word!(FieldSizing);

    FlexDirection "flex-direction" flex [direction] FlexDirection = word!(FlexDirection);
    FlexWrap "flex-wrap" flex [wrap] FlexWrap = word!(FlexWrap);
    FlexGrow "flex-grow" flex [grow] Positive = positive;
    FlexShrink "flex-shrink" flex [shrink] Positive = positive;
    FlexBasis "flex-basis" flex [basis] Size = flex_basis;
    Order "order" flex [order] i32 = |p| p.integer(i32::MIN);
    AlignItems "align-items" flex [align_items] Alignment = |p| alignment(p, false, false, false);
    AlignSelf "align-self" flex [align_self] Alignment = |p| alignment(p, false, false, true);
    AlignContent "align-content" flex [align_content] Alignment = |p| alignment(p, true, false, false);
    JustifyItems "justify-items" flex [justify_items] Alignment = justify_items;
    JustifySelf "justify-self" flex [justify_self] Alignment = |p| alignment(p, false, true, true);
    JustifyContent "justify-content" flex [justify_content] Alignment = |p| alignment(p, true, true, false);
    RowGap "row-gap" flex [row_gap] OrNormal<Length> = |p| OrNormal::read(p, padding);
    ColumnGap "column-gap" flex [column_gap] OrNormal<Length> = |p| OrNormal::read(p, padding);

    GridTemplateColumns "grid-template-columns" grid [columns] GridTemplate = grid_template;
    GridTemplateRows "grid-template-rows" grid [rows] GridTemplate = grid_template;
    GridTemplateAreas "grid-template-areas" grid [areas] OrNone<SharedAreas> = grid_areas;
    GridAutoColumns "grid-auto-columns" grid [auto_columns] AutoTracks = auto_tracks;
    GridAutoRows "grid-auto-rows" grid [auto_rows] AutoTracks = auto_tracks;
    GridAutoFlow "grid-auto-flow" grid [auto_flow] GridAutoFlow = auto_flow;
    GridColumnStart "grid-column-start" grid [column_start] GridLine = grid_line;
    GridColumnEnd "grid-column-end" grid [column_end] GridLine = grid_line;
    GridRowStart "grid-row-start" grid [row_start] GridLine = grid_line;
    GridRowEnd "grid-row-end" grid [row_end] GridLine = grid_line;

    BorderTopWidth "border-top-width" border [width.top] LineWidth = line_width;
    BorderRightWidth "border-right-width" border [width.right] LineWidth = line_width;
    BorderBottomWidth "border-bottom-width" border [width.bottom] LineWidth = line_width;
    BorderLeftWidth "border-left-width" border [width.left] LineWidth = line_width;
    BorderTopStyle "border-top-style" border [style.top] BorderStyle = word!(BorderStyle);
    BorderRightStyle "border-right-style" border [style.right] BorderStyle = word!(BorderStyle);
    BorderBottomStyle "border-bottom-style" border [style.bottom] BorderStyle = word!(BorderStyle);
    BorderLeftStyle "border-left-style" border [style.left] BorderStyle = word!(BorderStyle);
    BorderTopColor "border-top-color" border [color.top] Color = color;
    BorderRightColor "border-right-color" border [color.right] Color = color;
    BorderBottomColor "border-bottom-color" border [color.bottom] Color = color;
    BorderLeftColor "border-left-color" border [color.left] Color = color;
    BorderTopLeftRadius "border-top-left-radius" border [radius.top_left] Lengths2 = radius;
    BorderTopRightRadius "border-top-right-radius" border [radius.top_right] Lengths2 = radius;
    BorderBottomRightRadius "border-bottom-right-radius" border [radius.bottom_right] Lengths2 = radius;
    BorderBottomLeftRadius "border-bottom-left-radius" border [radius.bottom_left] Lengths2 = radius;
    BorderImageSource "border-image-source" border [image.source] Image = |p| p.image_or_none();
    BorderImageSlice "border-image-slice" border [image] Box<Slice> = slice;
    BorderImageWidth "border-image-width" border [image.width] Box<Sides<Option<NumberOrLength>>> = border_image_width;
    BorderImageOutset "border-image-outset" border [image.outset] Box<Sides<NumberOrLength>> = border_image_outset;
    BorderImageRepeat "border-image-repeat" border [image.repeat] (Repeat, Repeat) = border_image_repeat;
    OutlineWidth "outline-width" border [outline_width] LineWidth = line_width;
    OutlineStyle "outline-style" border [outline_style] OutlineStyle = word!(OutlineStyle);
    OutlineColor "outline-color" border [outline_color] OrAuto<Color> = |p| OrAuto::read(p, color);
    OutlineOffset "outline-offset" border [outline_offset] Length = plain_length;

    BackgroundColor "background-color" background [color] Color = color;
    BackgroundImage "background-image" background [images] Vec<Image> = |p| p.list(|p| p.image_or_none());
    BackgroundPositionX "background-position-x" background [x] Vec<Length> = |p| p.list(|p| position_axis(p, ["left", "right"]));
    BackgroundPositionY "background-position-y" background [y] Vec<Length> = |p| p.list(|p| position_axis(p, ["top", "bottom"]));
    BackgroundSize "background-size" background [size] Vec<BackgroundSize> = |p| p.list(background_size);
    BackgroundRepeat "background-repeat" background [repeat] Vec<RepeatPair> = |p| p.list(repeat_pair);
    BackgroundOrigin "background-origin" background [origin] Vec<BackgroundBox> = |p| p.list(|p| area(p, false));
    BackgroundClip "background-clip" background [clip] Vec<BackgroundBox> = |p| p.list(|p| area(p, true));
    BackgroundAttachment "background-attachment" background [attachment] Vec<Attachment> = words!(Attachment);
    BackgroundBlendMode "background-blend-mode" background [blend] Vec<BlendMode> = words!(BlendMode);

    Opacity "opacity" effects [opacity] Unit01 = opacity;
    Transform "transform" effects [transform] Transforms = images::transform;
    Translate "translate" effects [translate] Box<Translate> = |p| translate(p).map(Box::new);
    Rotate "rotate" effects [rotate] Rotate = rotate;
    Scale "scale" effects [scale] Scale = scale;
    TransformOrigin "transform-origin" effects [transform_origin] Box<(Length, Length, Length)> = transform_origin;
    TransformBox "transform-box" effects [transform_box] TransformBox = word!(TransformBox);
    TransformStyle "transform-style" effects [transform_style] TransformStyle = word!(TransformStyle);
    Perspective "perspective" effects [perspective] OrNone<Length> = |p| OrNone::read(p, |p| positive_length(p).or_else(|| p.old_perspective()));
    PerspectiveOrigin "perspective-origin" effects [perspective_origin] Box<Position2> = object_position;
    BackfaceVisibility "backface-visibility" effects [backface] Backface = word!(Backface);
    Filter "filter" effects [filter] Filters = Filters::read;
    BackdropFilter "backdrop-filter" effects [backdrop_filter] Filters = Filters::read;
    BoxShadow "box-shadow" effects [box_shadow] BoxShadows = BoxShadows::read;
    ClipPath "clip-path" effects [clip_path] ClipPath = images::clip_path;
    Clip "clip" effects [clip] Clip = images::clip;
    MaskImage "mask-image" effects [mask.images] Vec<Image> = |p| p.list(|p| p.image_or_none());
    MaskPositionX "mask-position-x" effects [mask.x] Vec<Length> = |p| p.list(|p| position_axis(p, ["left", "right"]));
    MaskPositionY "mask-position-y" effects [mask.y] Vec<Length> = |p| p.list(|p| position_axis(p, ["top", "bottom"]));
    MaskSize "mask-size" effects [mask.size] Vec<BackgroundSize> = |p| p.list(background_size);
    MaskRepeat "mask-repeat" effects [mask.repeat] Vec<RepeatPair> = |p| p.list(repeat_pair);
    MaskOrigin "mask-origin" effects [mask.origin] Vec<BackgroundBox> = |p| p.list(|p| mask_area(p, false));
    MaskClip "mask-clip" effects [mask.clip] Vec<BackgroundBox> = |p| p.list(|p| mask_area(p, true));
    MaskMode "mask-mode" effects [mask.mode] Vec<MaskMode> = words!(MaskMode);
    MaskComposite "mask-composite" effects [mask.composite] Vec<MaskComposite> = |p| p.list(mask_composite);
    MaskType "mask-type" effects [mask_type] MaskType = word!(MaskType);
    MaskBorderSource "mask-border-source" effects [mask.border.source] Image = |p| p.image_or_none();
    MaskBorderSlice "mask-border-slice" effects [mask.border] Box<Slice> = slice;
    MaskBorderWidth "mask-border-width" effects [mask.border.width] Box<Sides<Option<NumberOrLength>>> = border_image_width;
    MaskBorderOutset "mask-border-outset" effects [mask.border.outset] Box<Sides<NumberOrLength>> = border_image_outset;
    MaskBorderRepeat "mask-border-repeat" effects [mask.border.repeat] (Repeat, Repeat) = border_image_repeat;
    MaskBorderMode "mask-border-mode" effects [mask.border_mode] MaskBorderMode = word!(MaskBorderMode);
    MixBlendMode "mix-blend-mode" effects [blend] BlendMode = word!(BlendMode);
    Isolation "isolation" effects [isolation] Isolation = word!(Isolation);
    WillChange "will-change" effects [will_change] WillChange = will_change;

    Content "content" content [content] Content = content;
    CounterIncrement "counter-increment" content [counter_increment] CounterSteps = |p| counter_steps(p, 1);
    CounterReset "counter-reset" content [counter_reset] CounterResets = counter_reset;
    CounterSet "counter-set" content [counter_set] CounterSteps = |p| counter_steps(p, 0);
    TextDecorationLine "text-decoration-line" content [decoration.line] DecorationLine = decoration_line;
    TextDecorationStyle "text-decoration-style" content [decoration.style] DecorationStyle = word!(DecorationStyle);
    TextDecorationColor "text-decoration-color" content [decoration.color] Color = color;
    TextDecorationThickness "text-decoration-thickness" content [decoration.thickness] DecorationThickness = decoration_thickness;

    AnimationName "animation-name" motion [names] AnimationNames = animation_names;
    AnimationDuration "animation-duration" motion [durations] Durations = durations;
    AnimationDelay "animation-delay" motion [delays] Vec<Seconds> = |p| p.list(|p| p.time(f32::MIN).map(Seconds));
    AnimationTimingFunction "animation-timing-function" motion [easings] Vec<Easing> = |p| p.list(images::easing);
    AnimationIterationCount "animation-iteration-count" motion [iterations] Vec<Iterations> = |p| p.list(iterations);
    AnimationDirection "animation-direction" motion [directions] Vec<AnimationDirection> = words!(AnimationDirection);
    AnimationFillMode "animation-fill-mode" motion [fills] Vec<AnimationFill> = words!(AnimationFill);
    AnimationPlayState "animation-play-state" motion [states] Vec<AnimationState> = words!(AnimationState);
    AnimationComposition "animation-composition" motion [compositions] Vec<AnimationComposition> = words!(AnimationComposition);
    TransitionProperty "transition-property" motion [transition_properties] Vec<TransitionProperty> = transition_properties;
    TransitionDuration "transition-duration" motion [transition_durations] Vec<Seconds> = |p| p.list(|p| p.time(0.0).map(Seconds));
    TransitionDelay "transition-delay" motion [transition_delays] Vec<Seconds> = |p| p.list(|p| p.time(f32::MIN).map(Seconds));
    TransitionTimingFunction "transition-timing-function" motion [transition_easings] Vec<Easing> = |p| p.list(images::easing);
    TransitionBehavior "transition-behavior" motion [transition_behaviors] Vec<TransitionBehavior> = words!(TransitionBehavior);

    Cx "cx" shape [cx] Length = |p| svg_length(p, LENGTH_PERCENT);
    Cy "cy" shape [cy] Length = |p| svg_length(p, LENGTH_PERCENT);
    R "r" shape [r] Length = |p| svg_length(p, POSITIVE_PERCENT);
    Rx "rx" shape [rx] LengthOrAuto = positive_or_auto;
    Ry "ry" shape [ry] LengthOrAuto = positive_or_auto;
    X "x" shape [x] Length = |p| svg_length(p, LENGTH_PERCENT);
    Y "y" shape [y] Length = |p| svg_length(p, LENGTH_PERCENT);
    D "d" shape [d] PathData = path_data;
    StopColor "stop-color" shape [stop_color] Color = color;
    StopOpacity "stop-opacity" shape [stop_opacity] Unit01 = opacity;
    FloodColor "flood-color" shape [flood_color] Color = color;
    FloodOpacity "flood-opacity" shape [flood_opacity] Unit01 = opacity;
    LightingColor "lighting-color" shape [lighting_color] Color = color;
    VectorEffect "vector-effect" shape [vector_effect] VectorEffect = word!(VectorEffect);
    DominantBaseline "dominant-baseline" shape [dominant_baseline] DominantBaseline = word!(DominantBaseline);
}

type Unit01 = crate::kinds::Unit;

macro_rules! families {
    ($($($id:ident)+;)+) => {
        impl Value {
            /// The same value for another side: logical properties are read as if they were the first of theirs.
            pub fn renamed(&self, to: Id) -> Option<Self> {
                match self {
                    $($(Self::$id(v))|+ => match to {
                        $(Id::$id => Some(Self::$id(v.clone())),)+
                        _ => None,
                    },)+
                    _ => None,
                }
            }
        }
    };
}
families! {
    MarginTop MarginRight MarginBottom MarginLeft;
    PaddingTop PaddingRight PaddingBottom PaddingLeft;
    Top Right Bottom Left;
    BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth;
    BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle;
    BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor;
    ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft;
    ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft;
    Width Height;
    MinWidth MinHeight;
    MaxWidth MaxHeight;
    OverflowX OverflowY;
    OverscrollBehaviorX OverscrollBehaviorY;
    BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius;
}

impl Id {
    pub fn is_inherited(self) -> bool {
        matches!(self.group(), "font" | "text" | "svg")
    }

    /// In a document in quirks mode, it takes lengths without unit and colors without `#`.
    pub fn has_quirks(self) -> bool {
        use Id::*;
        matches!(
            self,
            Top | Right
                | Bottom
                | Left
                | MarginTop
                | MarginRight
                | MarginBottom
                | MarginLeft
                | PaddingTop
                | PaddingRight
                | PaddingBottom
                | PaddingLeft
                | Width
                | Height
                | MinWidth
                | MinHeight
                | MaxWidth
                | MaxHeight
                | BorderTopWidth
                | BorderRightWidth
                | BorderBottomWidth
                | BorderLeftWidth
                | BorderSpacing
                | FontSize
                | LetterSpacing
                | WordSpacing
                | TextIndent
                | VerticalAlign
                | BackgroundColor
                | Color
                | BorderTopColor
                | BorderRightColor
                | BorderBottomColor
                | BorderLeftColor
        )
    }
}

/// How a logical property becomes one of these, according to the direction of the text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Flow {
    BlockStart,
    BlockEnd,
    InlineStart,
    InlineEnd,
    /// `[horizontal, vertical]`.
    Block,
    Inline,
    /// Corner by its block and inline side, both at the start (0) or at the end (1).
    Corner(u8, u8),
}

pub(crate) struct Logical {
    pub name: &'static str,
    pub flow: Flow,
    /// From the top and clockwise, or horizontal and vertical.
    pub to: [Id; 4],
}

macro_rules! logical {
    ($($name:literal $flow:ident $(($a:literal, $b:literal))? [$($to:ident),+];)+) => {
        pub(crate) const LOGICAL: &[Logical] = &[
            $(Logical { name: $name, flow: Flow::$flow $(($a, $b))?, to: four(&[$(Id::$to),+]) }),+
        ];
    };
}
const fn four(ids: &[Id]) -> [Id; 4] {
    if ids.len() == 2 {
        [ids[0], ids[1], ids[0], ids[1]]
    } else {
        [ids[0], ids[1], ids[2], ids[3]]
    }
}
logical! {
    "margin-block-start" BlockStart [MarginTop, MarginRight, MarginBottom, MarginLeft];
    "margin-block-end" BlockEnd [MarginTop, MarginRight, MarginBottom, MarginLeft];
    "margin-inline-start" InlineStart [MarginTop, MarginRight, MarginBottom, MarginLeft];
    "margin-inline-end" InlineEnd [MarginTop, MarginRight, MarginBottom, MarginLeft];
    "padding-block-start" BlockStart [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
    "padding-block-end" BlockEnd [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
    "padding-inline-start" InlineStart [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
    "padding-inline-end" InlineEnd [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
    "inset-block-start" BlockStart [Top, Right, Bottom, Left];
    "inset-block-end" BlockEnd [Top, Right, Bottom, Left];
    "inset-inline-start" InlineStart [Top, Right, Bottom, Left];
    "inset-inline-end" InlineEnd [Top, Right, Bottom, Left];
    "border-block-start-width" BlockStart [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth];
    "border-block-end-width" BlockEnd [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth];
    "border-inline-start-width" InlineStart [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth];
    "border-inline-end-width" InlineEnd [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth];
    "border-block-start-style" BlockStart [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle];
    "border-block-end-style" BlockEnd [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle];
    "border-inline-start-style" InlineStart [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle];
    "border-inline-end-style" InlineEnd [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle];
    "border-block-start-color" BlockStart [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor];
    "border-block-end-color" BlockEnd [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor];
    "border-inline-start-color" InlineStart [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor];
    "border-inline-end-color" InlineEnd [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor];
    "scroll-margin-block-start" BlockStart [ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft];
    "scroll-margin-block-end" BlockEnd [ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft];
    "scroll-margin-inline-start" InlineStart [ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft];
    "scroll-margin-inline-end" InlineEnd [ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft];
    "scroll-padding-block-start" BlockStart [ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft];
    "scroll-padding-block-end" BlockEnd [ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft];
    "scroll-padding-inline-start" InlineStart [ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft];
    "scroll-padding-inline-end" InlineEnd [ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft];
    "inline-size" Inline [Width, Height];
    "block-size" Block [Width, Height];
    "min-inline-size" Inline [MinWidth, MinHeight];
    "min-block-size" Block [MinWidth, MinHeight];
    "max-inline-size" Inline [MaxWidth, MaxHeight];
    "max-block-size" Block [MaxWidth, MaxHeight];
    "overflow-inline" Inline [OverflowX, OverflowY];
    "overflow-block" Block [OverflowX, OverflowY];
    "overscroll-behavior-inline" Inline [OverscrollBehaviorX, OverscrollBehaviorY];
    "overscroll-behavior-block" Block [OverscrollBehaviorX, OverscrollBehaviorY];
    "border-start-start-radius" Corner(0, 0) [BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius];
    "border-start-end-radius" Corner(0, 1) [BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius];
    "border-end-start-radius" Corner(1, 0) [BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius];
    "border-end-end-radius" Corner(1, 1) [BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius];
}

impl Logical {
    pub fn resolve(&self, mode: WritingMode, direction: Direction) -> Id {
        use WritingMode::*;
        let rtl = direction == Direction::Rtl;
        // Sides: 0 top, 1 right, 2 bottom, 3 left.
        let block_start = match mode {
            HorizontalTb => 0,
            VerticalRl | SidewaysRl => 1,
            VerticalLr | SidewaysLr => 3,
        };
        let inline_start = match (mode, rtl) {
            (HorizontalTb, false) => 3,
            (HorizontalTb, true) => 1,
            (SidewaysLr, false) => 2,
            (SidewaysLr, true) => 0,
            (_, false) => 0,
            (_, true) => 2,
        };
        let vertical = mode != HorizontalTb;
        let n = match self.flow {
            Flow::BlockStart => block_start,
            Flow::BlockEnd => (block_start + 2) % 4,
            Flow::InlineStart => inline_start,
            Flow::InlineEnd => (inline_start + 2) % 4,
            Flow::Inline => usize::from(vertical),
            Flow::Block => usize::from(!vertical),
            Flow::Corner(b, i) => {
                let block = (block_start + 2 * usize::from(b)) % 4;
                let inline = (inline_start + 2 * usize::from(i)) % 4;
                let has = |side| block == side || inline == side;
                match (has(0), has(3)) {
                    (true, true) => 0,
                    (true, false) => 1,
                    (false, false) => 2,
                    (false, true) => 3,
                }
            }
        };
        self.to[n]
    }
}
