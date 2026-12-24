//! What joins the streams (`streams.js`) with the engine: they are read when a page needs them for the first time.
use super::{
    core::{Call, world},
    feed::{self, Broken, Bytes, Next, SharedTap},
};
use crate::world::World;
use flate2::{
    Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status, write::GzDecoder,
    write::GzEncoder,
};
use lb_js::{Cx, ElemType, Error, JsResult, Object, Value};
use std::{cell::RefCell, io::Write, rc::Rc};

/// What a page can replace is taken now: the streams will be read later.
const LAZY: &str = r#"((read, codec) => {
    const native = { codec, Promise, AbortController, AbortSignal, TextDecoder, TextEncoder, queueMicrotask, Reflect, Object };
    let made;
    const load = () => made ??= read()(native);
    const put = (k, value) => Object.defineProperty(globalThis, k, { value, writable: true, configurable: true });
    for (const k of ("ReadableStream ReadableStreamDefaultReader ReadableStreamBYOBReader ReadableStreamDefaultController " +
        "ReadableByteStreamController WritableStream WritableStreamDefaultWriter WritableStreamDefaultController " +
        "TransformStream TransformStreamDefaultController ByteLengthQueuingStrategy CountQueuingStrategy " +
        "TextDecoderStream TextEncoderStream CompressionStream DecompressionStream").split(" "))
        Object.defineProperty(globalThis, k, {
            get() { const v = load().all[k]; put(k, v); return v; },
            set(v) { put(k, v); },
            configurable: true,
        });
    return load;
})"#;

pub fn define(cx: &mut Cx, w: &Rc<World>) -> JsResult<()> {
    let f = cx.eval_script(LAZY, "", 1)?;
    let read = cx.new_closure("", 0, |cx, _| {
        cx.eval_script(include_str!("streams.js"), "", 1)
    });
    let codec = cx.new_closure("", 2, |cx, a| {
        let name = cx.to_rust_string(a.get(0))?;
        let pack = cx.truthy(a.get(1));
        let Some(c) = Codec::new(&name, pack) else {
            return Ok(Value::NULL);
        };
        let c = RefCell::new(c);
        let f = cx.new_closure("", 1, move |cx, a| {
            let v = a.get(0);
            let mut c = c.borrow_mut();
            if v.is_null() {
                c.last = true;
            } else if let Some(b) = cx.bytes(v) {
                c.input = b.to_vec();
                c.at = 0;
            }
            let Some((out, more)) = c.step() else {
                return Err(cx.type_error("The compressed data was not valid."));
            };
            let out = cx.new_typed_array(ElemType::U8, out).into();
            Ok(cx.new_array(vec![out, Value::bool(more)]).into())
        });
        Ok(f.into())
    });
    let load = cx.call(f, Value::UNDEFINED, &[read.into(), codec.into()])?;
    *w.web.streams.borrow_mut() = Some(cx.global_handle(load));
    Ok(())
}

/// One of the functions that `streams.js` gives.
fn helper(cx: &mut Cx, w: &World, name: &str, args: &[Value]) -> JsResult {
    let load = w.web.streams.borrow().as_ref().map(lb_js::Global::get);
    let all = cx.call(load.unwrap_or_default(), Value::UNDEFINED, &[])?;
    let f = super::core::option(cx, all, name)?;
    cx.call(f, all, args)
}

/// `v`, if it is a `ReadableStream`.
pub fn is(c: &mut Call, v: Value) -> JsResult<Option<Object>> {
    // Those of the web have their own data.
    let Some(o) = v
        .as_object()
        .filter(|o| c.cx.host_class(*o).is_none() && c.cx.bytes(*o).is_none())
    else {
        return Ok(None);
    };
    Ok((helper(c.cx, &c.w, "is", &[v])? == Value::TRUE).then_some(o))
}
pub fn disturbed(cx: &mut Cx, w: &World, s: Value) -> JsResult<bool> {
    Ok(helper(cx, w, "disturbed", &[s])? == Value::TRUE)
}
pub fn unusable(cx: &mut Cx, w: &World, s: Value) -> JsResult<bool> {
    Ok(helper(cx, w, "unusable", &[s])? == Value::TRUE)
}
/// Two that give the same.
pub fn tee(cx: &mut Cx, w: &World, s: Value) -> JsResult<(Value, Value)> {
    let v = helper(cx, w, "tee", &[s])?;
    let all = cx.list_from(v)?;
    match all[..] {
        [a, b] => Ok((a, b)),
        _ => Err(cx.type_error("The stream cannot be copied")),
    }
}
/// A promise of all its bytes.
pub fn collect(cx: &mut Cx, w: &World, s: Value) -> JsResult {
    helper(cx, w, "collect", &[s])
}

fn make(
    c: &mut Call,
    next: impl Fn(&mut Cx) -> JsResult + 'static,
    stop: impl Fn(&World) + 'static,
) -> JsResult {
    let next = c.cx.new_closure("", 0, move |cx, _| next(cx));
    let stop = c.cx.new_closure("", 0, move |cx, _| {
        if let Some(w) = world(cx) {
            stop(&w);
        }
        Ok(Value::UNDEFINED)
    });
    helper(c.cx, &c.w, "make", &[next.into(), stop.into()])
}

/// Something that is already whole, in one piece.
pub fn of_bytes(c: &mut Call, bytes: Bytes) -> JsResult {
    let left = RefCell::new(Some(bytes).filter(|b| !b.is_empty()));
    make(
        c,
        move |cx| {
            let b = left.borrow_mut().take();
            Ok(b.map_or(Value::UNDEFINED, |b| {
                cx.new_typed_array(ElemType::U8, b.to_vec()).into()
            }))
        },
        |_| {},
    )
}

/// Something that is still arriving.
pub fn of_tap(c: &mut Call, tap: SharedTap) -> JsResult {
    let same = tap.clone();
    make(c, move |cx| pull(cx, &tap), move |w| feed::stop(w, &same))
}

fn given(cx: &mut Cx, n: Next) -> Result<Value, Value> {
    match n {
        Next::Data(d) => Ok(cx.new_typed_array(ElemType::U8, d.to_vec()).into()),
        Next::End(Err(e)) => Err(e.value(cx)),
        _ => Ok(Value::UNDEFINED),
    }
}

fn pull(cx: &mut Cx, tap: &SharedTap) -> JsResult {
    let Some(w) = world(cx) else {
        return Err(Error::Throw(Broken::Network.value(cx)));
    };
    match feed::next(&w, tap) {
        Next::Wait => {
            let p = cx.new_promise();
            let held = cx.global_handle(p);
            let same = Rc::downgrade(tap);
            feed::wait(tap, move |cx, w| {
                let (Some(p), Some(tap)) = (held.get().as_object(), same.upgrade()) else {
                    return;
                };
                let n = feed::next(w, &tap);
                match given(cx, n) {
                    Ok(v) => cx.resolve_promise(p, v),
                    Err(e) => cx.reject_promise(p, e),
                }
            });
            Ok(p.into())
        }
        n => given(cx, n).map_err(Error::Throw),
    }
}

/// Little is given at a time: a few bytes can hide a thousand times as many.
const INPUT: usize = 4 << 10;
const OUTPUT: usize = 64 << 10;

enum Work {
    Pack(Compress),
    Unpack(Decompress),
    PackGz(GzEncoder<Vec<u8>>),
    UnpackGz(GzDecoder<Vec<u8>>),
}

struct Codec {
    work: Work,
    input: Vec<u8>,
    at: usize,
    last: bool,
    ended: bool,
}

impl Codec {
    fn new(name: &str, pack: bool) -> Option<Self> {
        let level = Compression::default();
        let work = match (name, pack) {
            ("gzip", true) => Work::PackGz(GzEncoder::new(vec![], level)),
            ("gzip", false) => Work::UnpackGz(GzDecoder::new(vec![])),
            ("deflate", true) => Work::Pack(Compress::new(level, true)),
            ("deflate-raw", true) => Work::Pack(Compress::new(level, false)),
            ("deflate", false) => Work::Unpack(Decompress::new(true)),
            ("deflate-raw", false) => Work::Unpack(Decompress::new(false)),
            _ => return None,
        };
        Some(Self {
            work,
            input: vec![],
            at: 0,
            last: false,
            ended: false,
        })
    }

    /// Some of what comes out, and whether there is more. `None`: it is wrong.
    fn step(&mut self) -> Option<(Vec<u8>, bool)> {
        let mut out = Vec::with_capacity(OUTPUT);
        while out.len() < OUTPUT {
            let end = self.input.len().min(self.at + INPUT);
            let piece = &self.input[self.at..end];
            let finishing = self.last && piece.is_empty();
            if piece.is_empty() && !finishing || self.ended {
                // After its end there can be nothing else.
                return (piece.is_empty() || !self.ended).then_some((out, false));
            }
            let used = match &mut self.work {
                Work::Pack(c) => {
                    let (before, flush) = (
                        c.total_in(),
                        if finishing {
                            FlushCompress::Finish
                        } else {
                            FlushCompress::None
                        },
                    );
                    out.reserve(OUTPUT);
                    self.ended = c.compress_vec(piece, &mut out, flush).ok()? == Status::StreamEnd;
                    (c.total_in() - before) as usize
                }
                Work::Unpack(c) => {
                    let (before, made) = (c.total_in(), c.total_out());
                    out.reserve(OUTPUT);
                    let s = c
                        .decompress_vec(piece, &mut out, FlushDecompress::None)
                        .ok()?;
                    self.ended = s == Status::StreamEnd;
                    let used = (c.total_in() - before) as usize;
                    // It has been cut, or it does not go on.
                    if !self.ended && used == 0 && c.total_out() == made {
                        return None;
                    }
                    used
                }
                Work::PackGz(c) => {
                    let n = if finishing {
                        c.try_finish().ok()?;
                        self.ended = true;
                        0
                    } else {
                        c.write(piece).ok()?
                    };
                    out.append(c.get_mut());
                    n
                }
                Work::UnpackGz(c) => {
                    if finishing {
                        c.try_finish().ok()?;
                        self.ended = true;
                        out.append(c.get_mut());
                        continue;
                    }
                    let n = c.write(piece).ok()?;
                    out.append(c.get_mut());
                    if n == 0 {
                        return None;
                    }
                    n
                }
            };
            self.at += used;
        }
        Some((out, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn through(name: &str, pack: bool, data: &[u8], piece: usize) -> Option<Vec<u8>> {
        let mut c = Codec::new(name, pack)?;
        let mut all = vec![];
        let mut run = |c: &mut Codec| loop {
            let (mut out, more) = c.step()?;
            assert!(out.len() < 6 << 20, "de una vez salió demasiado");
            all.append(&mut out);
            if !more {
                return Some(());
            }
        };
        for p in data.chunks(piece) {
            (c.input, c.at) = (p.to_vec(), 0);
            run(&mut c)?;
        }
        c.last = true;
        c.input.clear();
        c.at = 0;
        run(&mut c)?;
        Some(all)
    }

    #[test]
    fn packing_goes_and_comes_back() {
        let text: Vec<u8> = (0..300_000u32)
            .flat_map(|n| (n / 7).to_le_bytes())
            .collect();
        for name in ["gzip", "deflate", "deflate-raw"] {
            for piece in [1000, 70_000] {
                let small = through(name, true, &text, piece).unwrap();
                assert!(small.len() < text.len());
                assert!(
                    through(name, false, &small, piece).as_ref() == Some(&text),
                    "{name}"
                );
                assert!(
                    through(name, false, &small[..small.len() / 2], piece).is_none(),
                    "{name} cortado"
                );
                let more = [&small[..], b"sobra"].concat();
                assert!(
                    through(name, false, &more, piece).is_none(),
                    "{name} con algo detrás"
                );
            }
            assert!(through(name, false, b"esto no es", 100).is_none());
        }
        assert!(Codec::new("br", false).is_none());
    }
}
