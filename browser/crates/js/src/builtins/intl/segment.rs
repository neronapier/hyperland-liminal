//! `Intl.Segmenter`: characters as people see them, words and sentences.
use super::*;
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

pub(crate) struct Segmenter {
    loc: Loc,
    kind: &'static str,
}
/// Where each piece of a text ends, in units of UTF-16, and whether it is a word.
#[derive(Clone)]
pub(crate) struct Unit {
    ends: Rc<Vec<(u32, bool)>>,
    words: bool,
}
impl Unit {
    fn new(s: &str, kind: &str) -> Unit {
        let mut at = 0;
        let mut ends = vec![];
        let mut push = |p: &str| {
            at += p.encode_utf16().count() as u32;
            ends.push((at, p.chars().any(char::is_alphanumeric)));
        };
        match kind {
            "word" => s.split_word_bounds().for_each(&mut push),
            "sentence" => s.split_sentence_bounds().for_each(&mut push),
            _ => s.graphemes(true).for_each(&mut push),
        }
        Unit {
            ends: Rc::new(ends),
            words: kind == "word",
        }
    }
}
/// The object that describes piece `i`.
fn piece(cx: &mut Cx, input: Value, u: &Unit, i: usize) -> JsResult {
    let Some(&(end, word)) = u.ends.get(i) else {
        return Ok(Value::UNDEFINED);
    };
    let start = if i == 0 { 0 } else { u.ends[i - 1].0 };
    let t = cx.to_text(input)?;
    let s: Value = cx.text_value(t.slice(start as usize, end as usize));
    let word = if u.words {
        word.into()
    } else {
        Value::UNDEFINED
    };
    Ok(cx.intl_object(&[
        ("segment", s),
        ("index", Value::int(start as i32)),
        ("input", input),
        ("isWordLike", word),
    ]))
}
fn segments(cx: &mut Cx, a: &Args) -> JsResult<(Value, Unit)> {
    if let Kind::Intl(d) = cx.kind_of(a.this)
        && let What::Segments(u) = &d.what
    {
        return Ok((d.bound, u.clone()));
    }
    Err(cx.wrong_this(a, "%SegmentsPrototype%"))
}
pub(super) fn init(cx: &mut Cx, intl: Object) {
    cx.intl_class(
        intl,
        "Segmenter",
        0,
        |cx, a| {
            cx.need_new(a, "Intl.Segmenter")?;
            let made = cx.create(a, Intr::SegmenterProto, Kind::Ordinary)?;
            let mut loc = cx.resolve_locale(a.get(0))?;
            loc.keep(&[]);
            let o = cx.options(a.get(1), false)?;
            cx.matcher(o)?;
            let kind = cx.choose(o, "granularity", &["grapheme", "word", "sentence"])?;
            cx.intl_fill(made, What::Segmenter(Box::new(Segmenter { loc, kind })));
            Ok(made.into())
        },
        Intr::SegmenterProto,
    );
    let p = cx.intr(Intr::SegmenterProto);
    cx.methods(
        p,
        &[
            ("segment", 1, |cx, a| {
                let kind = match cx.intl_data(a.this) {
                    Some(What::Segmenter(s)) => s.kind,
                    _ => return Err(cx.wrong_this(a, "Intl.Segmenter")),
                };
                let t = cx.to_text(a.get(0))?;
                cx.reserve(t.len() * 12)?;
                let u = Unit::new(&t.to_string(), kind);
                let text: Value = cx.text_value(t);
                let o = cx.intl_new(Intr::SegmentsProto, What::Segments(u));
                if let Kind::Intl(d) = &mut cx.om(o).kind {
                    d.bound = text;
                }
                Ok(o.into())
            }),
            ("resolvedOptions", 0, |cx, a| {
                let (tag, kind) = match cx.intl_data(a.this) {
                    Some(What::Segmenter(s)) => (s.loc.tag.clone(), s.kind),
                    _ => return Err(cx.wrong_this(a, "Intl.Segmenter")),
                };
                let v = [
                    ("locale", cx.str_value(&tag)),
                    ("granularity", cx.str_value(kind)),
                ];
                Ok(cx.intl_object(&v))
            }),
        ],
    );
    let p = cx.intr(Intr::SegmentsProto);
    cx.methods(
        p,
        &[
            ("containing", 1, |cx, a| {
                let (input, u) = segments(cx, a)?;
                let n = cx.to_integer(a.get(0))?;
                if n < 0.0 || n >= u.ends.last().map_or(0.0, |e| e.0 as f64) {
                    return Ok(Value::UNDEFINED);
                }
                let i = u.ends.partition_point(|e| e.0 as f64 <= n);
                piece(cx, input, &u, i)
            }),
            ("@@iterator", 0, |cx, a| {
                let (input, u) = segments(cx, a)?;
                let o = cx.intl_new(Intr::SegmentIteratorProto, What::SegmentIter(u, 0));
                if let Kind::Intl(d) = &mut cx.om(o).kind {
                    d.bound = input;
                }
                Ok(o.into())
            }),
        ],
    );
    let parent = cx.intr(Intr::IteratorProto);
    let p = cx.new_object_with_proto(Some(parent));
    cx.set_intr(Intr::SegmentIteratorProto, p);
    cx.tag(p, "Segmenter String Iterator");
    cx.method(p, "next", 0, |cx, a| {
        let found = match a.this.as_object().map(|o| &mut cx.om(o).kind) {
            Some(Kind::Intl(d)) => match &mut d.what {
                What::SegmentIter(u, i) => {
                    *i += 1;
                    Some((d.bound, u.clone(), *i - 1))
                }
                _ => None,
            },
            _ => None,
        };
        let Some((input, u, i)) = found else {
            return Err(cx.wrong_this(a, "%SegmentIteratorPrototype%"));
        };
        let v = piece(cx, input, &u, i)?;
        Ok(cx.iter_result(v, v.is_undefined()))
    });
}
