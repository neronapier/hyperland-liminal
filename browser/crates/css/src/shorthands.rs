//! Properties that set several at once.
use crate::declaration::{Declared, Property};
use crate::images;
use crate::kinds::*;
use crate::parser::Parser;
use crate::properties::{Id, LOGICAL, Value};
use crate::style::*;
use crate::tokens::Token;
use crate::values::Length;
use std::sync::Arc;

/// Where the parts end up. What is not mentioned goes back to its initial value.
pub(crate) type Out = Vec<(Property, Declared)>;

pub(crate) struct Shorthand {
    pub name: &'static str,
    pub parts: &'static [Property],
    pub read: fn(&mut Parser, &'static [Property], &mut Out) -> Option<()>,
    /// How it is written from its parts.
    pub join: Join,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Join {
    /// Four sides, with as few as possible.
    Sides,
    /// Twice the same is written once.
    Pair,
    /// The ones that are not initial, one after the other.
    Words,
    /// The same, layer by layer.
    Layers,
    /// `border`: groups of four that have to be equal.
    Border,
    /// With its own function.
    Special,
}

const fn logical(name: &str) -> Property {
    let mut n = 0;
    while n < LOGICAL.len() {
        let (a, b) = (LOGICAL[n].name.as_bytes(), name.as_bytes());
        if a.len() == b.len() {
            let mut k = 0;
            while k < a.len() && a[k] == b[k] {
                k += 1;
            }
            if k == a.len() {
                return Property::Logical(n as u8);
            }
        }
        n += 1;
    }
    panic!("no such logical property")
}

macro_rules! shorthands {
    ($($name:literal $join:ident $read:expr, [$($part:tt)+];)+) => {
        pub(crate) static SHORTHANDS: &[Shorthand] = &[
            $(Shorthand { name: $name, parts: shorthands!(@ [] $($part)+), read: $read, join: Join::$join }),+
        ];
    };
    (@ [$($done:expr,)*]) => { &[$($done),*] };
    (@ [$($done:expr,)*] $id:ident $($rest:tt)*) => {
        shorthands!(@ [$($done,)* Property::Longhand(Id::$id),] $($rest)*)
    };
    (@ [$($done:expr,)*] $l:literal $($rest:tt)*) => {
        shorthands!(@ [$($done,)* { const P: Property = logical($l); P },] $($rest)*)
    };
}

/// The value of each part, read as if it was alone.
fn one(p: &mut Parser, part: &Property) -> Option<Declared> {
    let id = part.any_id();
    // `read` wants everything there is: the longest piece that it understands.
    p.attempt(|p| {
        p.skip_spaces();
        let start = p.at;
        let mut ends = vec![];
        while p.skip().is_some() {
            ends.push(p.at);
            if ends.len() >= 9 {
                break;
            }
        }
        for end in ends.into_iter().rev() {
            if let Some(v) = id.read(Parser {
                at: start,
                end,
                ..*p
            }) {
                p.at = end;
                return Some(Declared::Value(v));
            }
        }
        None
    })
}

/// One token or function that is good for `part`: enough for almost everything, and it does not take what belongs to
/// the next one.
fn single<'i>(p: &mut Parser<'i>, part: &Property) -> Option<Parser<'i>> {
    p.attempt(|p| {
        p.skip_spaces();
        let start = p.at;
        p.skip()?;
        let piece = Parser {
            at: start,
            end: p.at,
            ..*p
        };
        part.any_id().read(piece).map(|_| piece)
    })
}

/// `piece` as the value of each one of these.
fn same(piece: Parser, parts: &[Property], out: &mut Out) -> Option<()> {
    for part in parts {
        out.push((part.clone(), Declared::Value(part.any_id().read(piece)?)));
    }
    Some(())
}

/// 1, 2, 3 or 4 values for four sides.
fn sides(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    let mut values = vec![single(p, &parts[0])?];
    while values.len() < 4 {
        match single(p, &parts[values.len()]) {
            Some(v) => values.push(v),
            None => break,
        }
    }
    let from = match values.len() {
        1 => [0, 0, 0, 0],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        _ => [0, 1, 2, 3],
    };
    parts
        .iter()
        .zip(from)
        .try_for_each(|(part, n)| same(values[n], std::slice::from_ref(part), out))
}

/// One value for both, or one for each.
fn pair(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    let whole = *p;
    let a = one(p, &parts[0])?;
    let b = if p.at_end() {
        Declared::Value(parts[1].any_id().read(whole)?)
    } else {
        one(p, &parts[1])?
    };
    out.push((parts[0].clone(), a));
    out.push((parts[1].clone(), b));
    Some(())
}

/// In any order, each one at most once.
fn any(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    p.any_order(parts.len(), |p, n| {
        one(p, &parts[n])
            .map(|v| out.push((parts[n].clone(), v)))
            .is_some()
    })
    .then_some(())
}

/// `border`: the same line for all sides. The parts come in groups of width, style and color.
fn line(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    let mut values = [None, None, None];
    let kinds = parts.len() / 3;
    // In `border-top` the parts are one of each; in `border`, four of each.
    p.any_order(3, |p, n| {
        values[n] = single(p, &parts[n * kinds]);
        values[n].is_some()
    })
    .then_some(())?;
    for (n, v) in values.into_iter().enumerate() {
        if let Some(v) = v {
            same(v, &parts[n * kinds..(n + 1) * kinds], out)?;
        }
    }
    Some(())
}

fn border(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    // The last five are the ones of `border-image`, that only go back to nothing.
    line(p, &parts[..12], out)
}

fn put(out: &mut Out, v: Value) {
    out.push((Property::Longhand(v.id()), Declared::Value(v)));
}

fn border_radius(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let r = p.radii()?;
    put(out, Value::BorderTopLeftRadius(r.top_left));
    put(out, Value::BorderTopRightRadius(r.top_right));
    put(out, Value::BorderBottomRightRadius(r.bottom_right));
    put(out, Value::BorderBottomLeftRadius(r.bottom_left));
    Some(())
}

fn border_image(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    p.any_order(3, |p, n| {
        match n {
            0 => p
                .image_or_none()
                .map(|i| put(out, Value::BorderImageSource(i))),
            1 => p.attempt(|p| {
                let s = slice(p)?;
                let mut more = vec![Value::BorderImageSlice(s)];
                if p.delim('/') {
                    let w = p.attempt(border_image_width);
                    let some = w.is_some();
                    more.extend(w.map(Value::BorderImageWidth));
                    if p.delim('/') {
                        more.push(Value::BorderImageOutset(border_image_outset(p)?));
                    } else if !some {
                        return None;
                    }
                }
                more.into_iter().for_each(|v| put(out, v));
                Some(())
            }),
            _ => p
                .attempt(border_image_repeat)
                .map(|r| put(out, Value::BorderImageRepeat(r))),
        }
        .is_some()
    })
    .then_some(())
}

fn mask_border(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    p.any_order(4, |p, n| {
        match n {
            0 => p
                .image_or_none()
                .map(|i| put(out, Value::MaskBorderSource(i))),
            1 => p.attempt(|p| {
                let s = slice(p)?;
                let mut more = vec![Value::MaskBorderSlice(s)];
                if p.delim('/') {
                    let w = p.attempt(border_image_width);
                    let some = w.is_some();
                    more.extend(w.map(Value::MaskBorderWidth));
                    if p.delim('/') {
                        more.push(Value::MaskBorderOutset(border_image_outset(p)?));
                    } else if !some {
                        return None;
                    }
                }
                more.into_iter().for_each(|v| put(out, v));
                Some(())
            }),
            2 => p
                .attempt(border_image_repeat)
                .map(|r| put(out, Value::MaskBorderRepeat(r))),
            _ => p
                .keyword(crate::style::MaskBorderMode::from_keyword)
                .map(|m| put(out, Value::MaskBorderMode(m))),
        }
        .is_some()
    })
    .then_some(())
}

fn background(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let mut b = Background {
        ..Default::default()
    };
    let mut color = None;
    let mut repeat = vec![];
    let lists = (
        &mut b.images,
        &mut b.x,
        &mut b.y,
        &mut b.size,
        &mut b.origin,
        &mut b.clip,
        &mut b.attachment,
    );
    let (images, xs, ys, sizes, origins, clips, attachments) = lists;
    images.clear();
    xs.clear();
    ys.clear();
    sizes.clear();
    origins.clear();
    clips.clear();
    attachments.clear();
    p.list(|p| {
        if color.is_some() {
            return None;
        }
        let (mut image, mut place, mut size) = (Image::None, None, BackgroundSize::default());
        let (mut rep, mut attachment, mut boxes) = (None, Attachment::Scroll, vec![]);
        p.any_order(7, |p, n| match n {
            0 => p.image_or_none().map(|i| image = i).is_some(),
            1 => p
                .attempt(|p| {
                    place = Some(p.position(true)?);
                    if p.delim('/') {
                        size = background_size(p)?;
                    }
                    Some(())
                })
                .is_some(),
            2 => p.attempt(repeat_pair).map(|r| rep = Some(r)).is_some(),
            3 => p
                .keyword(Attachment::from_keyword)
                .map(|a| attachment = a)
                .is_some(),
            4 | 5 => p
                .attempt(|p| area(p, true))
                .map(|a| boxes.push(a))
                .is_some(),
            _ => p.color().map(|c| color = Some(c)).is_some(),
        })
        .then_some(())?;
        images.push(image);
        let place = place.unwrap_or(crate::Position2 {
            x: Length::percent(0.0),
            y: Length::percent(0.0),
        });
        xs.push(place.x);
        ys.push(place.y);
        sizes.push(size);
        repeat.push(rep.unwrap_or(RepeatPair((Repeat::Repeat, Repeat::Repeat))));
        attachments.push(attachment);
        use BackgroundBox::*;
        let (origin, clip) = match boxes[..] {
            [] => (PaddingBox, BorderBox),
            [t @ (Text | BorderArea)] => (PaddingBox, t),
            [b] => (b, b),
            [t @ (Text | BorderArea), b] => (b, t),
            [a, b, ..] => (a, b),
        };
        origins.push(origin);
        clips.push(clip);
        Some(())
    })?;
    put(out, Value::BackgroundImage(b.images));
    put(out, Value::BackgroundPositionX(b.x));
    put(out, Value::BackgroundPositionY(b.y));
    put(out, Value::BackgroundSize(b.size));
    put(out, Value::BackgroundRepeat(repeat));
    put(out, Value::BackgroundOrigin(b.origin));
    put(out, Value::BackgroundClip(b.clip));
    put(out, Value::BackgroundAttachment(b.attachment));
    if let Some(c) = color {
        put(out, Value::BackgroundColor(c));
    }
    Some(())
}

fn background_position(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let (x, y) = p
        .list(|p| p.position(true).map(|p| (p.x, p.y)))?
        .into_iter()
        .unzip();
    put(out, Value::BackgroundPositionX(x));
    put(out, Value::BackgroundPositionY(y));
    Some(())
}
fn mask_position(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let (x, y) = p
        .list(|p| p.position(false).map(|p| (p.x, p.y)))?
        .into_iter()
        .unzip();
    put(out, Value::MaskPositionX(x));
    put(out, Value::MaskPositionY(y));
    Some(())
}

fn mask(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let mut repeat = vec![];
    let mut m = Mask {
        images: vec![],
        x: vec![],
        y: vec![],
        size: vec![],
        origin: vec![],
        clip: vec![],
        mode: vec![],
        composite: vec![],
        ..Default::default()
    };
    p.list(|p| {
        let (mut image, mut place, mut size) = (Image::None, None, BackgroundSize::default());
        let (mut rep, mut mode, mut composite, mut boxes) =
            (None, MaskMode::default(), MaskComposite::default(), vec![]);
        p.any_order(7, |p, n| match n {
            0 => p.image_or_none().map(|i| image = i).is_some(),
            1 => p
                .attempt(|p| {
                    place = Some(p.position(false)?);
                    if p.delim('/') {
                        size = background_size(p)?;
                    }
                    Some(())
                })
                .is_some(),
            2 => p.attempt(repeat_pair).map(|r| rep = Some(r)).is_some(),
            3 => p
                .keyword(MaskMode::from_keyword)
                .map(|a| mode = a)
                .is_some(),
            4 => mask_composite(p).map(|a| composite = a).is_some(),
            _ => p
                .attempt(|p| mask_area(p, true))
                .map(|a| boxes.push(a))
                .is_some(),
        })
        .then_some(())?;
        m.images.push(image);
        let place = place.unwrap_or(crate::Position2 {
            x: Length::percent(0.0),
            y: Length::percent(0.0),
        });
        m.x.push(place.x);
        m.y.push(place.y);
        m.size.push(size);
        repeat.push(rep.unwrap_or(RepeatPair((Repeat::Repeat, Repeat::Repeat))));
        m.mode.push(mode);
        m.composite.push(composite);
        use BackgroundBox::*;
        let (origin, clip) = match boxes[..] {
            [] => (BorderBox, BorderBox),
            [b @ (NoClip | Text)] => (BorderBox, b),
            [b] => (b, b),
            [NoClip, b] => (b, NoClip),
            [a, b, ..] => (a, b),
        };
        m.origin.push(origin);
        m.clip.push(clip);
        Some(())
    })?;
    put(out, Value::MaskImage(m.images));
    put(out, Value::MaskPositionX(m.x));
    put(out, Value::MaskPositionY(m.y));
    put(out, Value::MaskSize(m.size));
    put(out, Value::MaskRepeat(repeat));
    put(out, Value::MaskOrigin(m.origin));
    put(out, Value::MaskClip(m.clip));
    put(out, Value::MaskMode(m.mode));
    put(out, Value::MaskComposite(m.composite));
    Some(())
}

fn font(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    const SYSTEM: [&str; 6] = [
        "caption",
        "icon",
        "menu",
        "message-box",
        "small-caption",
        "status-bar",
    ];
    if p.one_of(&SYSTEM).is_some() {
        put(
            out,
            Value::FontFamily(Arc::new([FontFamily::Generic(GenericFamily::SystemUi)])),
        );
        put(
            out,
            Value::FontSize(FontSize::Length(Length::px(40.0 / 3.0))),
        );
        return Some(());
    }
    let mut done = [false; 4];
    for _ in 0..4 {
        if p.ident("normal") {
            continue;
        }
        let read = (0..4).find(|&n| {
            !done[n]
                && match n {
                    0 => p
                        .attempt(font_style)
                        .map(|v| put(out, Value::FontStyle(v)))
                        .is_some(),
                    1 => {
                        p.ident("small-caps") && {
                            put(out, Value::FontVariantCaps(FontCaps::SmallCaps));
                            true
                        }
                    }
                    2 => p
                        .attempt(font_weight)
                        .map(|v| put(out, Value::FontWeight(v)))
                        .is_some(),
                    _ => p
                        .keyword(stretch_keyword)
                        .map(|v| put(out, Value::FontStretch(v)))
                        .is_some(),
                }
        });
        match read {
            Some(n) => done[n] = true,
            None => break,
        }
    }
    put(out, Value::FontSize(font_size(p)?));
    if p.delim('/') {
        put(out, Value::LineHeight(line_height(p)?));
    }
    put(out, Value::FontFamily(font_families(p)?));
    Some(())
}

fn font_variant(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    if p.ident("normal") {
        return Some(());
    }
    if p.ident("none") {
        put(out, Value::FontVariantLigatures(NO_LIGATURES));
        return Some(());
    }
    any(p, parts, out)
}

fn font_synthesis(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let (mut weight, mut style) = (Synthesis::None, Synthesis::None);
    if !p.ident("none") {
        p.any_order(4, |p, n| {
            let some = p.ident(["weight", "style", "small-caps", "position"][n]);
            match n {
                0 if some => weight = Synthesis::Auto,
                1 if some => style = Synthesis::Auto,
                _ => {}
            }
            some
        })
        .then_some(())?;
    }
    put(out, Value::FontSynthesisWeight(weight));
    put(out, Value::FontSynthesisStyle(style));
    Some(())
}

fn list_style(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let mut nones = 0;
    let (mut kind, mut image) = (None, None);
    let mut position = None;
    while !p.at_end() {
        if p.ident("none") {
            nones += 1;
        } else if let (None, Some(v)) = (&position, p.keyword(ListPosition::from_keyword)) {
            position = Some(v);
        } else if let (None, Some(i)) = (&image, p.image()) {
            image = Some(i);
        } else if kind.is_none() {
            kind = Some(list_style_type(p)?);
        } else {
            return None;
        }
    }
    // Each `none` is for whichever is missing.
    if nones > usize::from(kind.is_none()) + usize::from(image.is_none()) {
        return None;
    }
    if nones > 0 && kind.is_none() {
        kind = Some(ListStyleType::None);
    }
    if let Some(k) = kind {
        put(out, Value::ListStyleType(k));
    }
    if let Some(p) = position {
        put(out, Value::ListStylePosition(p));
    }
    if let Some(i) = image {
        put(out, Value::ListStyleImage(i));
    }
    Some(())
}

fn white_space(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    use WhiteSpaceCollapse::*;
    let all = p.attempt(|p| {
        let r = p.keyword(|k| {
            Some(match k {
                "normal" => (Collapse, TextWrapMode::Wrap),
                "pre" => (Preserve, TextWrapMode::NoWrap),
                "pre-wrap" | "-moz-pre-wrap" => (Preserve, TextWrapMode::Wrap),
                "pre-line" => (PreserveBreaks, TextWrapMode::Wrap),
                _ => return None,
            })
        })?;
        p.at_end().then_some(r)
    });
    if let Some((c, w)) = all {
        put(out, Value::WhiteSpaceCollapse(c));
        put(out, Value::TextWrapMode(w));
        return Some(());
    }
    any(p, parts, out)
}

fn columns(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    let autos = {
        let mut q = *p;
        std::iter::from_fn(|| q.ident("auto").then_some(()))
            .take(3)
            .count()
    };
    if autos > 0 && autos < 3 {
        p.many(|p| p.ident("auto").then_some(()));
        if p.at_end() {
            return Some(());
        }
    }
    any(p, parts, out)?;
    p.ident("auto");
    Some(())
}

fn flex(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let zero = Size::Length(Length::percent(0.0));
    let (grow, shrink, basis) = if p.ident("none") {
        (0.0, 0.0, Size::Auto)
    } else {
        let (mut grow, mut basis) = (None, None);
        p.any_order(2, |p, n| match n {
            0 => match p.number(0.0) {
                Some(g) => {
                    grow = Some((g, p.number(0.0)));
                    true
                }
                None => false,
            },
            _ => {
                // A 0 without unit is not a size here.
                if matches!(p.peek(), Some(Token::Number(..))) {
                    return false;
                }
                basis = p.attempt(flex_basis);
                basis.is_some()
            }
        })
        .then_some(())?;
        // `flex: 1 1 0`.
        if let (Some((_, Some(_))), None) = (&grow, &basis) {
            basis = p.attempt(flex_basis);
        }
        let (g, s) = grow.unwrap_or((1.0, None));
        (g, s.unwrap_or(1.0), basis.unwrap_or(zero))
    };
    put(out, Value::FlexGrow(Positive(grow)));
    put(out, Value::FlexShrink(Positive(shrink)));
    put(out, Value::FlexBasis(basis));
    Some(())
}

fn place_content(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let a = alignment(p, true, false, false)?;
    let j = if p.at_end() {
        // A baseline is not valid in the other axis.
        if matches!(a.at, Align::Baseline | Align::LastBaseline) {
            Alignment::new(Align::Start)
        } else {
            a
        }
    } else {
        alignment(p, true, true, false)?
    };
    put(out, Value::AlignContent(a));
    put(out, Value::JustifyContent(j));
    Some(())
}
fn place_items(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let a = alignment(p, false, false, false)?;
    let j = if p.at_end() { a } else { justify_items(p)? };
    put(out, Value::AlignItems(a));
    put(out, Value::JustifyItems(j));
    Some(())
}
fn place_self(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let a = alignment(p, false, false, true)?;
    let j = if p.at_end() {
        a
    } else {
        alignment(p, false, true, true)?
    };
    put(out, Value::AlignSelf(a));
    put(out, Value::JustifySelf(j));
    Some(())
}

/// A name alone also serves for the line opposite to it.
fn opposite(l: &GridLine) -> GridLine {
    match l {
        GridLine::Name(n) => GridLine::Name(n.clone()),
        _ => GridLine::Auto,
    }
}
fn grid_lines(p: &mut Parser) -> Option<(GridLine, GridLine)> {
    let a = grid_line(p)?;
    let b = if p.delim('/') {
        grid_line(p)?
    } else {
        opposite(&a)
    };
    Some((a, b))
}
fn grid_row(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let (a, b) = grid_lines(p)?;
    put(out, Value::GridRowStart(a));
    put(out, Value::GridRowEnd(b));
    Some(())
}
fn grid_column(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let (a, b) = grid_lines(p)?;
    put(out, Value::GridColumnStart(a));
    put(out, Value::GridColumnEnd(b));
    Some(())
}
fn grid_area(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let row = grid_line(p)?;
    let mut next = |other: &GridLine| {
        if p.delim('/') {
            grid_line(p)
        } else {
            Some(opposite(other))
        }
    };
    let column = next(&row)?;
    let row_end = next(&row)?;
    let column_end = next(&column)?;
    put(out, Value::GridRowStart(row));
    put(out, Value::GridColumnStart(column));
    put(out, Value::GridRowEnd(row_end));
    put(out, Value::GridColumnEnd(column_end));
    Some(())
}

fn grid_template_all(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    if p.attempt(|p| (p.ident("none") && p.at_end()).then_some(()))
        .is_some()
    {
        return Some(());
    }
    let plain = p.attempt(|p| {
        let rows = grid_template(p)?;
        p.delim('/').then_some(())?;
        Some((rows, grid_template(p)?))
    });
    if let Some((rows, columns)) = plain {
        put(out, Value::GridTemplateRows(rows));
        put(out, Value::GridTemplateColumns(columns));
        return Some(());
    }
    // Rows of names, each with its size.
    let (mut names, mut rows) = (vec![], vec![]);
    loop {
        let before = p.attempt(line_names);
        let Some(row) = p.string() else {
            if before.is_some() {
                return None;
            }
            break;
        };
        names.push(row);
        let mut join = |n: Option<Vec<Atom>>| match (n, rows.last_mut()) {
            (Some(n), _) if n.is_empty() => {}
            (Some(n), Some(Track::Names(last))) => last.extend(n),
            (Some(n), _) => rows.push(Track::Names(n)),
            (None, _) => {}
        };
        join(before);
        let size = p
            .attempt(track_size)
            .unwrap_or(TrackSize::Breadth(TrackBreadth::Auto));
        rows.push(Track::Size(size));
        if let Some(n) = p.attempt(line_names).filter(|n| !n.is_empty()) {
            rows.push(Track::Names(n));
        }
    }
    put(
        out,
        Value::GridTemplateAreas(OrNone(Some(areas_from(&names)?))),
    );
    put(
        out,
        Value::GridTemplateRows(GridTemplate::Tracks(rows.into())),
    );
    if p.delim('/') {
        let columns = grid_template(p)?;
        let ok = match &columns {
            GridTemplate::Tracks(t) => t
                .iter()
                .all(|t| matches!(t, Track::Names(_) | Track::Size(_))),
            _ => false,
        };
        ok.then_some(())?;
        put(out, Value::GridTemplateColumns(columns));
    }
    Some(())
}

fn grid(p: &mut Parser, parts: &'static [Property], out: &mut Out) -> Option<()> {
    let flow = |p: &mut Parser| {
        let dense = p.ident("dense");
        p.ident("auto-flow").then_some(())?;
        Some(dense || p.ident("dense"))
    };
    let whole = p.attempt(|p| {
        let mut out = vec![];
        grid_template_all(p, parts, &mut out)?;
        p.at_end().then_some(out)
    });
    if let Some(o) = whole {
        out.extend(o);
        return Some(());
    }
    if let Some(dense) = p.attempt(flow) {
        let rows = p.attempt(auto_tracks);
        p.delim('/').then_some(())?;
        put(
            out,
            Value::GridAutoFlow(GridAutoFlow {
                column: false,
                dense,
            }),
        );
        if let Some(r) = rows {
            put(out, Value::GridAutoRows(r));
        }
        put(out, Value::GridTemplateColumns(grid_template(p)?));
        return Some(());
    }
    let rows = grid_template(p)?;
    p.delim('/').then_some(())?;
    let dense = flow(p)?;
    put(out, Value::GridTemplateRows(rows));
    put(
        out,
        Value::GridAutoFlow(GridAutoFlow {
            column: true,
            dense,
        }),
    );
    if let Some(c) = p.attempt(auto_tracks) {
        put(out, Value::GridAutoColumns(c));
    }
    Some(())
}

fn container(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    put(
        out,
        Value::ContainerName(names(p, &["none", "and", "or", "not"])?),
    );
    if p.delim('/') {
        put(
            out,
            Value::ContainerType(p.keyword(ContainerType::from_keyword)?),
        );
    }
    Some(())
}

fn transition(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let (mut names, mut durations, mut delays, mut easings, mut behaviors) =
        (vec![], vec![], vec![], vec![], vec![]);
    p.list(|p| {
        let (mut name, mut times) = (None, vec![]);
        let (mut easing, mut behavior) = (Easing::EASE, TransitionBehavior::Normal);
        p.any_order(5, |p, n| match n {
            0 => p.time(0.0).map(|t| times.push(t)).is_some(),
            1 => !times.is_empty() && p.time(f32::MIN).map(|t| times.push(t)).is_some(),
            2 => images::easing(p).map(|e| easing = e).is_some(),
            3 => p
                .keyword(TransitionBehavior::from_keyword)
                .map(|b| behavior = b)
                .is_some(),
            _ => p
                .attempt(transition_property)
                .map(|n| name = Some(n))
                .is_some(),
        })
        .then_some(())?;
        names.push(name.unwrap_or(TransitionProperty::All));
        durations.push(Seconds(times.first().copied().unwrap_or(0.0)));
        delays.push(Seconds(times.get(1).copied().unwrap_or(0.0)));
        easings.push(easing);
        behaviors.push(behavior);
        Some(())
    })?;
    if names.len() > 1 && names.contains(&TransitionProperty::None) {
        return None;
    }
    put(out, Value::TransitionProperty(names));
    put(out, Value::TransitionDuration(durations));
    put(out, Value::TransitionDelay(delays));
    put(out, Value::TransitionTimingFunction(easings));
    put(out, Value::TransitionBehavior(behaviors));
    Some(())
}

fn animation(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let mut m = Motion {
        names: vec![],
        durations: vec![],
        easings: vec![],
        directions: vec![],
        fills: vec![],
        states: vec![],
        ..Default::default()
    };
    let (mut delays, mut counts) = (vec![], vec![]);
    p.list(|p| {
        let (mut name, mut times, mut easing) = (None, vec![], Easing::EASE);
        let (mut count, mut direction) = (Iterations(1.0), AnimationDirection::Normal);
        let (mut fill, mut state) = (AnimationFill::None, AnimationState::Running);
        p.any_order(8, |p, n| match n {
            0 => p.time(0.0).map(|t| times.push(t)).is_some(),
            1 => !times.is_empty() && p.time(f32::MIN).map(|t| times.push(t)).is_some(),
            2 => images::easing(p).map(|e| easing = e).is_some(),
            3 => p.attempt(iterations).map(|c| count = c).is_some(),
            4 => p
                .keyword(AnimationDirection::from_keyword)
                .map(|d| direction = d)
                .is_some(),
            5 => p
                .keyword(AnimationFill::from_keyword)
                .map(|f| fill = f)
                .is_some(),
            6 => p
                .keyword(AnimationState::from_keyword)
                .map(|s| state = s)
                .is_some(),
            _ => p.attempt(animation_name).map(|n| name = Some(n)).is_some(),
        })
        .then_some(())?;
        m.names.push(name.flatten());
        m.durations.push(times.first().copied());
        delays.push(Seconds(times.get(1).copied().unwrap_or(0.0)));
        m.easings.push(easing);
        counts.push(count);
        m.directions.push(direction);
        m.fills.push(fill);
        m.states.push(state);
        Some(())
    })?;
    put(out, Value::AnimationName(AnimationNames(m.names)));
    put(out, Value::AnimationDuration(Durations(m.durations)));
    put(out, Value::AnimationDelay(delays));
    put(out, Value::AnimationTimingFunction(m.easings));
    put(out, Value::AnimationIterationCount(counts));
    put(out, Value::AnimationDirection(m.directions));
    put(out, Value::AnimationFillMode(m.fills));
    put(out, Value::AnimationPlayState(m.states));
    Some(())
}

fn marker_all(p: &mut Parser, _: &'static [Property], out: &mut Out) -> Option<()> {
    let m = marker(p)?;
    put(out, Value::MarkerStart(m.clone()));
    put(out, Value::MarkerMid(m.clone()));
    put(out, Value::MarkerEnd(m));
    Some(())
}

shorthands! {
    "margin" Sides sides, [MarginTop MarginRight MarginBottom MarginLeft];
    "padding" Sides sides, [PaddingTop PaddingRight PaddingBottom PaddingLeft];
    "inset" Sides sides, [Top Right Bottom Left];
    "scroll-margin" Sides sides, [ScrollMarginTop ScrollMarginRight ScrollMarginBottom ScrollMarginLeft];
    "scroll-padding" Sides sides, [ScrollPaddingTop ScrollPaddingRight ScrollPaddingBottom ScrollPaddingLeft];
    "border-width" Sides sides, [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
    "border-style" Sides sides, [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
    "border-color" Sides sides, [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
    "border" Border border, [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth BorderTopStyle
        BorderRightStyle BorderBottomStyle BorderLeftStyle BorderTopColor BorderRightColor BorderBottomColor
        BorderLeftColor BorderImageSource BorderImageSlice BorderImageWidth BorderImageOutset BorderImageRepeat];
    "border-top" Words line, [BorderTopWidth BorderTopStyle BorderTopColor];
    "border-right" Words line, [BorderRightWidth BorderRightStyle BorderRightColor];
    "border-bottom" Words line, [BorderBottomWidth BorderBottomStyle BorderBottomColor];
    "border-left" Words line, [BorderLeftWidth BorderLeftStyle BorderLeftColor];
    "border-block" Border line, ["border-block-start-width" "border-block-end-width" "border-block-start-style"
        "border-block-end-style" "border-block-start-color" "border-block-end-color"];
    "border-inline" Border line, ["border-inline-start-width" "border-inline-end-width" "border-inline-start-style"
        "border-inline-end-style" "border-inline-start-color" "border-inline-end-color"];
    "border-block-start" Words line, ["border-block-start-width" "border-block-start-style" "border-block-start-color"];
    "border-block-end" Words line, ["border-block-end-width" "border-block-end-style" "border-block-end-color"];
    "border-inline-start" Words line, ["border-inline-start-width" "border-inline-start-style" "border-inline-start-color"];
    "border-inline-end" Words line, ["border-inline-end-width" "border-inline-end-style" "border-inline-end-color"];
    "border-block-width" Pair pair, ["border-block-start-width" "border-block-end-width"];
    "border-block-style" Pair pair, ["border-block-start-style" "border-block-end-style"];
    "border-block-color" Pair pair, ["border-block-start-color" "border-block-end-color"];
    "border-inline-width" Pair pair, ["border-inline-start-width" "border-inline-end-width"];
    "border-inline-style" Pair pair, ["border-inline-start-style" "border-inline-end-style"];
    "border-inline-color" Pair pair, ["border-inline-start-color" "border-inline-end-color"];
    "margin-block" Pair pair, ["margin-block-start" "margin-block-end"];
    "margin-inline" Pair pair, ["margin-inline-start" "margin-inline-end"];
    "padding-block" Pair pair, ["padding-block-start" "padding-block-end"];
    "padding-inline" Pair pair, ["padding-inline-start" "padding-inline-end"];
    "inset-block" Pair pair, ["inset-block-start" "inset-block-end"];
    "inset-inline" Pair pair, ["inset-inline-start" "inset-inline-end"];
    "scroll-margin-block" Pair pair, ["scroll-margin-block-start" "scroll-margin-block-end"];
    "scroll-margin-inline" Pair pair, ["scroll-margin-inline-start" "scroll-margin-inline-end"];
    "scroll-padding-block" Pair pair, ["scroll-padding-block-start" "scroll-padding-block-end"];
    "scroll-padding-inline" Pair pair, ["scroll-padding-inline-start" "scroll-padding-inline-end"];
    "border-radius" Special border_radius, [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius
        BorderBottomLeftRadius];
    "border-image" Special border_image, [BorderImageSource BorderImageSlice BorderImageWidth BorderImageOutset
        BorderImageRepeat];
    "outline" Words any, [OutlineWidth OutlineStyle OutlineColor];
    "background" Layers background, [BackgroundImage BackgroundPositionX BackgroundPositionY BackgroundSize
        BackgroundRepeat BackgroundAttachment BackgroundOrigin BackgroundClip BackgroundColor];
    "background-position" Special background_position, [BackgroundPositionX BackgroundPositionY];
    "mask" Layers mask, [MaskImage MaskPositionX MaskPositionY MaskSize MaskRepeat MaskOrigin MaskClip MaskComposite
        MaskMode MaskBorderSource MaskBorderSlice MaskBorderWidth MaskBorderOutset MaskBorderRepeat MaskBorderMode];
    "mask-border" Special mask_border, [MaskBorderSource MaskBorderSlice MaskBorderWidth MaskBorderOutset
        MaskBorderRepeat MaskBorderMode];
    "mask-position" Special mask_position, [MaskPositionX MaskPositionY];
    "font" Special font, [FontStyle FontVariantCaps FontWeight FontStretch FontSize LineHeight FontFamily
        FontVariantLigatures FontVariantNumeric FontVariantPosition FontKerning FontFeatureSettings
        FontVariationSettings FontOpticalSizing];
    "font-variant" Words font_variant, [FontVariantLigatures FontVariantCaps FontVariantNumeric FontVariantPosition];
    "font-synthesis" Special font_synthesis, [FontSynthesisWeight FontSynthesisStyle];
    "list-style" Words list_style, [ListStylePosition ListStyleImage ListStyleType];
    "text-decoration" Words any, [TextDecorationLine TextDecorationThickness TextDecorationStyle
        TextDecorationColor];
    "text-emphasis" Words any, [TextEmphasisStyle TextEmphasisColor];
    "text-wrap" Words any, [TextWrapMode TextWrapStyle];
    "white-space" Special white_space, [WhiteSpaceCollapse TextWrapMode];
    "-webkit-text-stroke" Words any, [TextStrokeWidth TextStrokeColor];
    "columns" Words columns, [ColumnWidth ColumnCount];
    "column-rule" Words any, [ColumnRuleWidth ColumnRuleStyle ColumnRuleColor];
    "flex" Special flex, [FlexGrow FlexShrink FlexBasis];
    "flex-flow" Words any, [FlexDirection FlexWrap];
    "gap" Pair pair, [RowGap ColumnGap];
    "place-content" Pair place_content, [AlignContent JustifyContent];
    "place-items" Pair place_items, [AlignItems JustifyItems];
    "place-self" Pair place_self, [AlignSelf JustifySelf];
    "grid-row" Special grid_row, [GridRowStart GridRowEnd];
    "grid-column" Special grid_column, [GridColumnStart GridColumnEnd];
    "grid-area" Special grid_area, [GridRowStart GridColumnStart GridRowEnd GridColumnEnd];
    "grid-template" Special grid_template_all, [GridTemplateRows GridTemplateColumns GridTemplateAreas];
    "grid" Special grid, [GridTemplateRows GridTemplateColumns GridTemplateAreas GridAutoFlow GridAutoRows
        GridAutoColumns];
    "overflow" Pair pair, [OverflowX OverflowY];
    "overscroll-behavior" Pair pair, [OverscrollBehaviorX OverscrollBehaviorY];
    "container" Special container, [ContainerName ContainerType];
    "transition" Layers transition, [TransitionProperty TransitionDuration TransitionTimingFunction TransitionDelay
        TransitionBehavior];
    "animation" Layers animation, [AnimationDuration AnimationTimingFunction AnimationDelay AnimationIterationCount
        AnimationDirection AnimationFillMode AnimationPlayState AnimationName AnimationComposition];
    "marker" Special marker_all, [MarkerStart MarkerMid MarkerEnd];
}

/// Other names of the same property.
pub(crate) const ALIASES: &[(&str, &str)] = &[
    ("word-wrap", "overflow-wrap"),
    ("grid-gap", "gap"),
    ("grid-row-gap", "row-gap"),
    ("grid-column-gap", "column-gap"),
    ("page-break-before", "break-before"),
    ("page-break-after", "break-after"),
    ("page-break-inside", "break-inside"),
    ("font-width", "font-stretch"),
    ("-webkit-mask-box-image", "mask-border"),
    ("-webkit-mask-box-image-source", "mask-border-source"),
    ("-webkit-mask-box-image-slice", "mask-border-slice"),
    ("-webkit-mask-box-image-width", "mask-border-width"),
    ("-webkit-mask-box-image-outset", "mask-border-outset"),
    ("-webkit-mask-box-image-repeat", "mask-border-repeat"),
    ("-moz-osx-font-smoothing", ""),
    ("-webkit-margin-start", "margin-inline-start"),
    ("-webkit-margin-end", "margin-inline-end"),
    ("-webkit-padding-start", "padding-inline-start"),
    ("-webkit-padding-end", "padding-inline-end"),
    ("-moz-margin-start", "margin-inline-start"),
    ("-moz-margin-end", "margin-inline-end"),
    ("-moz-padding-start", "padding-inline-start"),
    ("-moz-padding-end", "padding-inline-end"),
    ("-webkit-column-break-before", "break-before"),
    ("-webkit-column-break-after", "break-after"),
    ("-webkit-column-break-inside", "break-inside"),
    ("-webkit-border-top-left-radius", "border-top-left-radius"),
    ("-webkit-border-top-right-radius", "border-top-right-radius"),
    (
        "-webkit-border-bottom-left-radius",
        "border-bottom-left-radius",
    ),
    (
        "-webkit-border-bottom-right-radius",
        "border-bottom-right-radius",
    ),
];

/// Those that every browser takes with `-webkit-` in front, and some with `-moz-`.
const PREFIXED: &[&str] = &[
    "align-content",
    "align-items",
    "align-self",
    "animation",
    "animation-delay",
    "animation-direction",
    "animation-duration",
    "animation-fill-mode",
    "animation-iteration-count",
    "animation-name",
    "animation-play-state",
    "animation-timing-function",
    "appearance",
    "backdrop-filter",
    "backface-visibility",
    "background-clip",
    "background-origin",
    "background-size",
    "border-radius",
    "box-shadow",
    "box-sizing",
    "clip-path",
    "column-count",
    "column-fill",
    "column-gap",
    "column-rule",
    "column-rule-color",
    "column-rule-style",
    "column-rule-width",
    "column-span",
    "column-width",
    "columns",
    "filter",
    "flex",
    "flex-basis",
    "flex-direction",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-wrap",
    "font-feature-settings",
    "font-kerning",
    "hyphens",
    "justify-content",
    "mask",
    "mask-clip",
    "mask-composite",
    "mask-image",
    "mask-origin",
    "mask-position",
    "mask-position-x",
    "mask-position-y",
    "mask-repeat",
    "mask-size",
    "opacity",
    "order",
    "perspective",
    "perspective-origin",
    "print-color-adjust",
    "shape-margin",
    "text-decoration",
    "text-decoration-color",
    "text-decoration-line",
    "text-decoration-style",
    "text-emphasis",
    "text-emphasis-color",
    "text-emphasis-style",
    "text-orientation",
    "transform",
    "transform-origin",
    "transform-style",
    "transition",
    "transition-delay",
    "transition-duration",
    "transition-property",
    "transition-timing-function",
    "user-select",
    "writing-mode",
];

/// The name that is used here for `name`, already in lower case.
pub(crate) fn canonical(name: &str) -> &str {
    if let Some(a) = ALIASES.iter().find(|a| a.0 == name) {
        return a.1;
    }
    let bare = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-moz-"));
    match bare {
        Some(b) if PREFIXED.contains(&b) => b,
        _ => name,
    }
}
