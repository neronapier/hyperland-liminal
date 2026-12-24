// The streams of the web, as their standard says. It is only read when a page needs them. `native` has what is done in
// Rust: the decoders of text and the compressors. It gives back what the rest of the engine uses.
(native => {
"use strict";
const { Promise, AbortController, AbortSignal, TextDecoder, TextEncoder, queueMicrotask, Reflect, Object } = native;
const none = () => undefined;
const quiet = p => { p.then(none, none); return p; };
const later = () => { const d = {}; d.promise = new Promise((a, b) => { d.resolve = a; d.reject = b; }); return d; };
const done = Promise.resolve();
const failed = e => quiet(Promise.reject(e));
// What a page gives us can throw, or not be a promise.
const attempt = f => { try { return Promise.resolve(f()); } catch (e) { return Promise.reject(e); } };
const method = (o, name) => {
    const f = o?.[name];
    if (f === undefined) return undefined;
    if (typeof f !== "function") throw new TypeError(`${name} is not a function`);
    return (...a) => Reflect.apply(f, o, a);
};
const highWater = (s, normal) => {
    if (s?.highWaterMark === undefined) return normal;
    const n = Number(s.highWaterMark);
    if (Number.isNaN(n) || n < 0) throw new RangeError("Invalid highWaterMark");
    return n;
};
const sizeOf = s => {
    if (s?.size === undefined) return () => 1;
    if (typeof s.size !== "function") throw new TypeError("size is not a function");
    const f = s.size;
    return chunk => {
        const n = Number(f(chunk));
        if (Number.isNaN(n) || n < 0 || n === Infinity) throw new RangeError("Invalid size of a chunk");
        return n;
    };
};
const key = {};
const only = k => { if (k !== key) throw new TypeError("Illegal constructor"); };
const tag = (c, name) => Object.defineProperty(c.prototype, Symbol.toStringTag, { value: name, configurable: true });

// --- Reading.

const newReadable = (hwm, size, bytes) => ({
    state: "readable", error: undefined, reader: null, disturbed: false, bytes, queue: [], total: 0, hwm, size,
    closing: false, started: false, pulling: false, again: false, pull: null, cancel: null, control: null,
});
const settleRequests = (r, f) => { const all = r.reader.requests; r.reader.requests = []; all.forEach(f); };
function rClose(r) {
    if (r.state !== "readable") return;
    r.state = "closed";
    r.pull = r.cancel = null;
    if (!r.reader) return;
    r.reader.closed.resolve();
    settleRequests(r, q => q.close());
}
function rError(r, e) {
    if (r.state !== "readable") return;
    r.state = "errored";
    r.error = e;
    r.queue = [];
    r.total = 0;
    r.pull = r.cancel = null;
    if (!r.reader) return;
    quiet(r.reader.closed.promise);
    r.reader.closed.reject(e);
    settleRequests(r, q => q.error(e));
}
const rDesired = r => r.state === "errored" ? null : r.state === "closed" ? 0 : r.hwm - r.total;
const rOpen = r => r.state === "readable" && !r.closing;
function rPull(r) {
    if (!rOpen(r) || !r.started || !(r.reader?.requests.length > 0 || rDesired(r) > 0)) return;
    if (r.pulling) { r.again = true; return; }
    r.pulling = true;
    attempt(() => r.pull?.(r.control)).then(() => {
        r.pulling = false;
        if (r.again) { r.again = false; rPull(r); }
    }, e => rError(r, e));
}
function rEnqueue(r, chunk) {
    if (!rOpen(r)) throw new TypeError("The stream is not in a state that permits enqueue");
    if (r.reader?.requests.length > 0) r.reader.requests.shift().chunk(chunk);
    else {
        let size;
        try { size = r.bytes ? chunk.byteLength : r.size(chunk); } catch (e) { rError(r, e); throw e; }
        r.queue.push([chunk, size]);
        r.total += size;
    }
    rPull(r);
}
function rEnd(r) {
    if (!rOpen(r)) throw new TypeError("The stream is not in a state that permits close");
    r.closing = true;
    if (r.queue.length === 0) rClose(r);
}
function rCancel(r, why) {
    r.disturbed = true;
    if (r.state === "closed") return done;
    if (r.state === "errored") return failed(r.error);
    const f = r.cancel;
    r.queue = [];
    r.total = 0;
    rClose(r);
    return attempt(() => f?.(why)).then(none);
}
function rRead(r, request) {
    r.disturbed = true;
    if (r.state === "errored") return request.error(r.error);
    if (r.queue.length > 0) {
        const [chunk, size] = r.queue.shift();
        r.total = Math.max(0, r.total - size);
        if (r.closing && r.queue.length === 0) rClose(r); else rPull(r);
        return request.chunk(chunk);
    }
    if (r.state === "closed") return request.close();
    r.reader.requests.push(request);
    rPull(r);
}
function rLock(r) {
    if (r.reader) throw new TypeError("ReadableStream is locked");
    const reader = r.reader = { of: r, requests: [], closed: later() };
    if (r.state === "closed") reader.closed.resolve();
    if (r.state === "errored") { quiet(reader.closed.promise); reader.closed.reject(r.error); }
    return reader;
}
function rRelease(reader) {
    const r = reader.of;
    if (!r) return;
    const e = new TypeError("The reader was released");
    if (r.state === "readable") reader.closed.reject(e);
    else reader.closed = { promise: Promise.reject(e) };
    quiet(reader.closed.promise);
    settleRequests(r, q => q.error(e));
    r.reader = null;
    reader.of = null;
}
/// `begin` gets the controller; what it returns is waited for before asking for more.
function rStart(r, begin) {
    const first = begin?.(r.control);
    Promise.resolve(first).then(() => { r.started = true; rPull(r); }, e => rError(r, e));
}
const readOne = reader => new Promise((resolve, reject) => reader.of
    ? rRead(reader.of, { chunk: value => resolve({ value, done: false }), close: () => resolve({ value: undefined, done: true }), error: reject })
    : reject(new TypeError("The reader was released")));

function tee(r, copies) {
    const reader = rLock(r), end = later(), why = [], gone = [false, false];
    let reading = false, again = false;
    const pull = () => {
        if (reading) { again = true; return; }
        reading = true;
        rRead(r, {
            chunk: v => queueMicrotask(() => {
                again = false;
                if (!gone[0]) rEnqueue(both[0].r, v);
                if (!gone[1]) rEnqueue(both[1].r, copies && ArrayBuffer.isView(v) ? v.slice() : v);
                reading = false;
                if (again) pull();
            }),
            close: () => {
                reading = false;
                both.forEach((b, i) => gone[i] || rEnd(b.r));
                if (!gone[0] || !gone[1]) end.resolve();
            },
            error: () => { reading = false; },
        });
    };
    const both = [0, 1].map(i => make(pull, reason => {
        gone[i] = true;
        why[i] = reason;
        if (gone[0] && gone[1]) end.resolve(rCancel(r, why));
        return end.promise;
    }, 1, false));
    reader.closed.promise.catch(e => {
        both.forEach(b => rError(b.r, e));
        if (!gone[0] || !gone[1]) end.resolve();
    });
    return both.map(b => b.stream);
}

let R, W, T;
class ReadableStream {
    #r;
    static { R = o => o.#r; }
    constructor(source = undefined, strategy = undefined, ready = undefined) {
        if (ready?.key === key) { this.#r = ready.r; return; }
        if (source === undefined) source = {};
        if (source === null || typeof source !== "object" && typeof source !== "function") throw new TypeError("The source is not an object");
        const kind = source.type, bytes = kind !== undefined && String(kind) === "bytes";
        if (kind !== undefined && !bytes) throw new TypeError(`Invalid type of source: '${kind}'`);
        if (bytes && strategy?.size !== undefined) throw new RangeError("A stream of bytes has no size");
        const r = this.#r = newReadable(highWater(strategy, bytes ? 0 : 1), sizeOf(strategy), bytes);
        const begin = method(source, "start");
        r.pull = method(source, "pull");
        r.cancel = method(source, "cancel");
        r.control = new (bytes ? ReadableByteStreamController : ReadableStreamDefaultController)(key, r);
        rStart(r, begin);
    }
    static from(all) {
        const f = all?.[Symbol.asyncIterator] ?? all?.[Symbol.iterator];
        if (typeof f !== "function") throw new TypeError("It cannot be iterated");
        const it = Reflect.apply(f, all, []);
        const made = make(async () => {
            const v = await it.next();
            if (v === null || typeof v !== "object") throw new TypeError("The iterator did not give an object");
            if (v.done) rEnd(made.r); else rEnqueue(made.r, await v.value);
        }, async why => { await it.return?.(why); }, 0, false);
        return made.stream;
    }
    get locked() { return !!this.#r.reader; }
    cancel(why = undefined) {
        return attempt(() => {
            if (this.#r.reader) throw new TypeError("Cannot cancel a locked stream");
            return rCancel(this.#r, why);
        });
    }
    getReader(o = undefined) {
        const mode = o?.mode;
        if (mode === undefined) return new ReadableStreamDefaultReader(this);
        if (String(mode) !== "byob") throw new TypeError(`Invalid mode: '${mode}'`);
        return new ReadableStreamBYOBReader(this);
    }
    pipeThrough(pair, options = undefined) {
        const { readable, writable } = pair;
        if (!isReadable(readable) || !isWritable(writable)) throw new TypeError("It is not a pair of streams");
        if (this.#r.reader || W(writable).writer) throw new TypeError("The stream is locked");
        quiet(pipe(this.#r, W(writable), options));
        return readable;
    }
    pipeTo(to, options = undefined) {
        return attempt(() => {
            if (!isWritable(to)) throw new TypeError("It is not a WritableStream");
            if (this.#r.reader || W(to).writer) throw new TypeError("The stream is locked");
            return pipe(this.#r, W(to), options);
        });
    }
    tee() { return tee(this.#r, false); }
    values(o = undefined) {
        const reader = rLock(this.#r), keep = !!o?.preventCancel;
        let over = false, last = done;
        const step = f => (last = last.then(f, f));
        return Object.setPrototypeOf({
            next: () => step(async () => {
                if (over) return { value: undefined, done: true };
                try {
                    const v = await readOne(reader);
                    if (v.done) { over = true; rRelease(reader); }
                    return v;
                } catch (e) { over = true; rRelease(reader); throw e; }
            }),
            return: value => step(async () => {
                if (!over) {
                    over = true;
                    const end = keep ? done : rCancel(reader.of, value);
                    rRelease(reader);
                    await end;
                }
                return { value, done: true };
            }),
        }, iterators);
    }
}
const iterators = Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype);
Object.defineProperty(ReadableStream.prototype, Symbol.asyncIterator, { value: ReadableStream.prototype.values, writable: true, configurable: true });
const isReadable = o => { try { return !!R(o); } catch { return false; } };

function make(pull, cancel, hwm, bytes) {
    const r = newReadable(hwm, () => 1, bytes);
    r.pull = pull;
    r.cancel = cancel;
    r.control = new (bytes ? ReadableByteStreamController : ReadableStreamDefaultController)(key, r);
    const stream = new ReadableStream(undefined, undefined, { key, r });
    r.started = true;
    return { r, stream };
}

class Controller {
    #r;
    constructor(k, r) { only(k); this.#r = r; }
    get desiredSize() { return rDesired(this.#r); }
    close() { rEnd(this.#r); }
    enqueue(chunk = undefined) { rEnqueue(this.#r, chunk); }
    error(e = undefined) { rError(this.#r, e); }
}
class ReadableStreamDefaultController extends Controller {}
class ReadableByteStreamController extends Controller {
    // The place where the reader wants them is filled later: whoever makes the bytes uses its own.
    get byobRequest() { return null; }
    enqueue(chunk) {
        if (!ArrayBuffer.isView(chunk)) throw new TypeError("The chunk is not a view of a buffer");
        if (chunk.byteLength === 0) throw new TypeError("The chunk is empty");
        super.enqueue(new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength));
    }
}

class Reader {
    #reader;
    constructor(stream, bytes) {
        if (!isReadable(stream)) throw new TypeError("It is not a ReadableStream");
        if (bytes && !R(stream).bytes) throw new TypeError("It is not a stream of bytes");
        this.#reader = rLock(R(stream));
    }
    get closed() { return this.#reader.closed.promise; }
    cancel(why = undefined) {
        return attempt(() => {
            if (!this.#reader.of) throw new TypeError("The reader was released");
            return rCancel(this.#reader.of, why);
        });
    }
    releaseLock() { rRelease(this.#reader); }
    static of(o) { return o.#reader; }
}
const readerOf = Reader.of;
delete Reader.of;
class ReadableStreamDefaultReader extends Reader {
    constructor(stream) { super(stream, false); }
    read() { return attempt(() => readOne(readerOf(this))); }
}
class ReadableStreamBYOBReader extends Reader {
    constructor(stream) { super(stream, true); }
    read(view) {
        return attempt(async () => {
            const reader = readerOf(this);
            if (!ArrayBuffer.isView(view) || view.byteLength === 0) throw new TypeError("There is no room in the view");
            const Kind = view.constructor, each = view.BYTES_PER_ELEMENT ?? 1;
            const to = new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
            let n = 0;
            do {
                const { value, done } = await readOne(reader);
                if (done) return { value: new Kind(view.buffer, view.byteOffset, Math.floor(n / each)), done: n === 0 };
                const fits = Math.min(value.length, to.length - n);
                to.set(value.subarray(0, fits), n);
                n += fits;
                if (fits < value.length) {
                    const r = reader.of, rest = value.subarray(fits);
                    if (r) {
                        r.queue.unshift([rest, rest.length]);
                        r.total += rest.length;
                        // It was the last one, and there is some left.
                        if (r.state === "closed") { r.state = "readable"; r.closing = true; }
                    }
                }
            } while (n % each !== 0);
            return { value: new Kind(view.buffer, view.byteOffset, n / each), done: false };
        });
    }
}

// --- Writing.

const newWritable = (hwm, size) => ({
    state: "writable", error: undefined, writer: null, requests: [], writing: null, closing: null, closingNow: null, abort: null,
    pressure: false, queue: [], total: 0, hwm, size, started: false, write: null, close: null, cancel: null, control: null,
    signal: new AbortController(),
});
const wDesired = w => w.state === "errored" || w.state === "erroring" ? null : w.state === "closed" ? 0 : w.hwm - w.total;
const wEnding = w => !!(w.closing || w.closingNow);
function wPressure(w) {
    const now = w.hwm - w.total <= 0;
    if (w.writer && now !== w.pressure) { if (now) w.writer.ready = later(); else w.writer.ready.resolve(); }
    w.pressure = now;
}
function wSpoil(w, e) {
    if (w.state !== "writable") return;
    w.state = "erroring";
    w.error = e;
    if (w.writer) spoil(w.writer, "ready", e);
    if (!w.writing && !w.closingNow && w.started) wFinishSpoil(w);
}
function spoil(writer, which, e) {
    const d = writer[which];
    if (d.settled) writer[which] = { promise: Promise.reject(e), settled: true };
    else { d.reject(e); d.settled = true; }
    quiet(writer[which].promise);
}
function wFinishSpoil(w) {
    w.state = "errored";
    w.queue = [];
    w.total = 0;
    const all = w.requests, cancel = w.cancel;
    w.requests = [];
    all.forEach(q => q.reject(w.error));
    w.write = w.close = w.cancel = null;
    const a = w.abort;
    w.abort = null;
    if (!a) return wRejectEnd(w);
    if (a.late) { a.reject(w.error); return wRejectEnd(w); }
    attempt(() => cancel?.(a.why)).then(() => { a.resolve(); wRejectEnd(w); }, e => { a.reject(e); wRejectEnd(w); });
}
function wRejectEnd(w) {
    if (w.closing) { w.closing.reject(w.error); w.closing = null; }
    if (w.writer) spoil(w.writer, "closed", w.error);
}
function wFail(w, e) { if (w.state === "writable") wSpoil(w, e); else wFinishSpoil(w); }
function wNext(w) {
    if (!w.started || w.writing || w.closingNow) return;
    if (w.state === "erroring") return wFinishSpoil(w);
    if (w.state !== "writable" || w.queue.length === 0) return;
    const [chunk, , last] = w.queue[0];
    if (last) {
        w.closingNow = w.closing;
        w.closing = null;
        w.queue = [];
        w.total = 0;
        const f = w.close;
        w.write = w.close = w.cancel = null;
        attempt(() => f?.()).then(() => {
            w.closingNow.resolve();
            w.closingNow = null;
            if (w.state === "erroring") { w.error = undefined; if (w.abort) { w.abort.resolve(); w.abort = null; } }
            w.state = "closed";
            if (w.writer) { w.writer.closed.resolve(); w.writer.closed.settled = true; }
        }, e => {
            w.closingNow.reject(e);
            w.closingNow = null;
            if (w.abort) { w.abort.reject(e); w.abort = null; }
            wFail(w, e);
        });
        return;
    }
    w.writing = w.requests.shift();
    attempt(() => w.write?.(chunk, w.control)).then(() => {
        w.writing.resolve();
        w.writing = null;
        const gone = w.queue.shift();
        if (gone) w.total = Math.max(0, w.total - gone[1]);
        if (!wEnding(w) && w.state === "writable") wPressure(w);
        wNext(w);
    }, e => {
        w.writing.reject(e);
        w.writing = null;
        wFail(w, e);
    });
}
function wAbort(w, why) {
    if (w.state === "closed" || w.state === "errored") return done;
    w.signal.abort(why);
    if (w.state === "closed" || w.state === "errored") return done;
    if (w.abort) return w.abort.promise;
    const late = w.state === "erroring";
    w.abort = Object.assign(later(), { why: late ? undefined : why, late });
    const p = w.abort.promise;
    if (!late) wSpoil(w, why);
    return p;
}
function wEnd(w) {
    if (w.state === "closed" || w.state === "errored") return failed(new TypeError("The stream is not in a state that permits close"));
    if (wEnding(w)) return failed(new TypeError("The stream is already closing"));
    w.closing = later();
    if (w.writer && w.pressure && w.state === "writable") w.writer.ready.resolve();
    w.queue.push([undefined, 0, true]);
    const p = w.closing.promise;
    wNext(w);
    return p;
}
function wWrite(writer, chunk) {
    const w = writer.of;
    let size = 1;
    if (w.size && w.state === "writable") try { size = w.size(chunk); } catch (e) { wSpoil(w, e); }
    if (writer.of !== w) return failed(new TypeError("The writer was released"));
    if (w.state === "errored") return failed(w.error);
    if (wEnding(w) || w.state === "closed") return failed(new TypeError("The stream is closing or closed"));
    if (w.state === "erroring") return failed(w.error);
    const q = later();
    w.requests.push(q);
    w.queue.push([chunk, size, false]);
    w.total += size;
    wPressure(w);
    wNext(w);
    return q.promise;
}
function wLock(w) {
    if (w.writer) throw new TypeError("WritableStream is locked");
    const x = w.writer = { of: w, ready: later(), closed: later() };
    if (w.state === "writable") { if (wEnding(w) || !w.pressure) x.ready.resolve(); }
    else if (w.state === "closed") { x.ready.resolve(); x.closed.resolve(); x.closed.settled = true; }
    else { spoil(x, "ready", w.error); if (w.state === "errored") spoil(x, "closed", w.error); }
    return x;
}
function wRelease(x) {
    if (!x.of) return;
    const e = new TypeError("The writer was released");
    for (const k of ["ready", "closed"]) { x[k].reject?.(e); x[k] = { promise: failed(e) }; }
    x.of.writer = null;
    x.of = null;
}
class WritableStream {
    #w;
    static { W = o => o.#w; }
    constructor(sink = undefined, strategy = undefined, ready = undefined) {
        const w = this.#w = ready?.key === key ? ready.w : newWritable(highWater(strategy, 1), sizeOf(strategy));
        w.control = new WritableStreamDefaultController(key, w);
        if (ready?.key !== key) {
            if (sink?.type !== undefined) throw new RangeError("Invalid type of sink");
            const begin = method(sink, "start");
            w.write = method(sink, "write");
            w.close = method(sink, "close");
            w.cancel = method(sink, "abort");
            w.begin = begin;
        }
        wPressure(w);
        Promise.resolve(w.begin?.(w.control)).then(() => { w.started = true; wNext(w); }, e => { w.started = true; wFail(w, e); });
    }
    get locked() { return !!this.#w.writer; }
    abort(why = undefined) {
        return this.#w.writer ? failed(new TypeError("Cannot abort a locked stream")) : wAbort(this.#w, why);
    }
    close() { return this.#w.writer ? failed(new TypeError("Cannot close a locked stream")) : wEnd(this.#w); }
    getWriter() { return new WritableStreamDefaultWriter(this); }
}
const isWritable = o => { try { return !!W(o); } catch { return false; } };
class WritableStreamDefaultController {
    #w;
    constructor(k, w) { only(k); this.#w = w; }
    get signal() { return this.#w.signal.signal; }
    error(e = undefined) { wSpoil(this.#w, e); }
}
class WritableStreamDefaultWriter {
    #x;
    constructor(stream) {
        if (!isWritable(stream)) throw new TypeError("It is not a WritableStream");
        this.#x = wLock(W(stream));
    }
    #of() { if (!this.#x.of) throw new TypeError("The writer was released"); return this.#x.of; }
    get closed() { return this.#x.closed.promise; }
    get ready() { return this.#x.ready.promise; }
    get desiredSize() { return wDesired(this.#of()); }
    abort(why = undefined) { return attempt(() => wAbort(this.#of(), why)); }
    close() { return attempt(() => wEnd(this.#of())); }
    write(chunk = undefined) { return attempt(() => { this.#of(); return wWrite(this.#x, chunk); }); }
    releaseLock() { wRelease(this.#x); }
}

function pipe(r, w, o) {
    const [keepClose, keepAbort, keepCancel] = [!!o?.preventClose, !!o?.preventAbort, !!o?.preventCancel], signal = o?.signal;
    if (signal !== undefined && !(signal instanceof AbortSignal)) throw new TypeError("It is not an AbortSignal");
    const reader = rLock(r), writer = wLock(w), end = later();
    r.disturbed = true;
    let over = false, last = done;
    const finish = (failedToo, e) => {
        wRelease(writer);
        rRelease(reader);
        signal?.removeEventListener("abort", stop);
        if (failedToo) end.reject(e); else end.resolve();
    };
    const shut = (action, bad, e) => {
        if (over) return;
        over = true;
        // What has already been read is written first.
        const wrote = w.state === "writable" && !wEnding(w) ? last.then(none, none) : done;
        wrote.then(() => action ? action().then(() => finish(bad, e), x => finish(true, x)) : finish(bad, e));
    };
    const stop = () => {
        const why = signal.reason, all = [];
        if (!keepAbort) all.push(() => w.state === "writable" ? wAbort(w, why) : done);
        if (!keepCancel) all.push(() => r.state === "readable" ? rCancel(r, why) : done);
        shut(() => Promise.all(all.map(f => f())), true, why);
    };
    if (signal?.aborted) { stop(); return end.promise; }
    signal?.addEventListener("abort", stop);
    const readerBroke = e => keepAbort ? shut(null, true, e) : shut(() => wAbort(w, e), true, e);
    const writerBroke = e => keepCancel ? shut(null, true, e) : shut(() => rCancel(r, e), true, e);
    const ended = () => keepClose ? shut() : shut(() => wEnding(w) || w.state === "closed" ? done : w.state === "errored" ? failed(w.error) : wEnd(w));
    if (r.state === "errored") readerBroke(r.error);
    else reader.closed.promise.catch(readerBroke);
    if (w.state === "errored") writerBroke(w.error);
    else writer.closed.promise.catch(writerBroke);
    if (r.state === "closed") ended();
    if (wEnding(w) || w.state === "closed") {
        const e = new TypeError("The destination is closed");
        if (keepCancel) shut(null, true, e); else shut(() => rCancel(r, e), true, e);
    }
    const step = () => {
        if (over) return;
        writer.ready.promise.then(() => {
            if (over) return;
            rRead(r, {
                chunk: v => { last = quiet(wWrite(writer, v)); queueMicrotask(step); },
                close: ended,
                error: none,
            });
        }, none);
    };
    step();
    return end.promise;
}

// --- One inside the other.

const newTransform = () => ({ r: null, w: null, pressure: undefined, changed: null, transform: null, flush: null, cancel: null, control: null, finish: null });
function tPressure(t, on) {
    t.changed?.resolve();
    t.changed = later();
    t.pressure = on;
}
function tError(t, e) { rError(t.r, e); tSpoil(t, e); }
function tSpoil(t, e) {
    t.transform = t.flush = t.cancel = null;
    wSpoil(t.w, e);
    if (t.pressure) tPressure(t, false);
}
function tEnqueue(t, chunk) {
    if (!rOpen(t.r)) throw new TypeError("The stream is not in a state that permits enqueue");
    try { rEnqueue(t.r, chunk); } catch (e) { tSpoil(t, e); throw t.r.error; }
    const pressure = !(t.r.reader?.requests.length > 0) && rDesired(t.r) <= 0;
    if (pressure !== t.pressure) tPressure(t, true);
}
class TransformStream {
    #t;
    #readable;
    #writable;
    static { T = o => o.#t; }
    constructor(how = undefined, writing = undefined, reading = undefined) {
        if (how?.readableType !== undefined || how?.writableType !== undefined) throw new RangeError("Invalid type of transformer");
        const t = this.#t = newTransform(), begin = method(how, "start"), started = later();
        t.transform = method(how, "transform") ?? (chunk => tEnqueue(t, chunk));
        t.flush = method(how, "flush");
        t.cancel = method(how, "cancel");
        const r = t.r = newReadable(highWater(reading, 0), sizeOf(reading), false);
        const w = t.w = newWritable(highWater(writing, 1), sizeOf(writing));
        t.control = new TransformStreamDefaultController(key, t);
        r.control = new ReadableStreamDefaultController(key, r);
        tPressure(t, true);
        const run = chunk => attempt(() => t.transform?.(chunk, t.control)).catch(e => { tError(t, e); throw t.r.error; });
        w.begin = r.begin = () => started.promise;
        w.write = chunk => t.pressure
            ? t.changed.promise.then(() => { if (w.state === "erroring") throw w.error; return run(chunk); })
            : run(chunk);
        w.cancel = why => t.finish ??= (() => {
            const f = t.cancel;
            t.transform = t.flush = t.cancel = null;
            return attempt(() => f?.(why)).then(() => {
                if (r.state === "errored") throw r.error;
                rError(r, why);
            }, e => { rError(r, e); throw e; });
        })();
        w.close = () => t.finish ??= (() => {
            const f = t.flush;
            return attempt(() => f?.(t.control)).then(() => {
                t.transform = t.flush = t.cancel = null;
                if (r.state === "errored") throw r.error;
                if (rOpen(r)) rEnd(r);
            }, e => { rError(r, e); throw r.error; });
        })();
        r.pull = () => { tPressure(t, false); return t.changed.promise; };
        r.cancel = why => t.finish ??= (() => {
            const f = t.cancel;
            t.transform = t.flush = t.cancel = null;
            return attempt(() => f?.(why)).then(() => {
                if (w.state === "errored") throw w.error;
                wSpoil(w, why);
                if (t.pressure) tPressure(t, false);
            }, e => { wSpoil(w, e); if (t.pressure) tPressure(t, false); throw e; });
        })();
        this.#readable = new ReadableStream(undefined, undefined, { key, r });
        this.#writable = new WritableStream(undefined, undefined, { key, w });
        rStart(r, r.begin);
        started.resolve(begin?.(t.control));
    }
    get readable() { return this.#readable; }
    get writable() { return this.#writable; }
}
class TransformStreamDefaultController {
    #t;
    constructor(k, t) { only(k); this.#t = t; }
    get desiredSize() { return rDesired(this.#t.r); }
    enqueue(chunk = undefined) { tEnqueue(this.#t, chunk); }
    error(e = undefined) { tError(this.#t, e); }
    terminate() {
        if (rOpen(this.#t.r)) rEnd(this.#t.r);
        tSpoil(this.#t, new TypeError("The stream was terminated"));
    }
}

// --- Those that already come made.

class Pair {
    #t;
    constructor(how) { this.#t = new TransformStream(how); }
    get readable() { return this.#t.readable; }
    get writable() { return this.#t.writable; }
}
const bytesOf = v => {
    if (v instanceof ArrayBuffer) return new Uint8Array(v);
    if (ArrayBuffer.isView(v)) return new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    throw new TypeError("The chunk is not made of bytes");
};
class TextDecoderStream extends Pair {
    #d;
    constructor(label = "utf-8", options = undefined) {
        const d = new TextDecoder(label, options);
        super({
            transform(v, c) { const t = d.decode(bytesOf(v), { stream: true }); if (t) c.enqueue(t); },
            flush(c) { const t = d.decode(); if (t) c.enqueue(t); },
        });
        this.#d = d;
    }
    get encoding() { return this.#d.encoding; }
    get fatal() { return this.#d.fatal; }
    get ignoreBOM() { return this.#d.ignoreBOM; }
}
class TextEncoderStream extends Pair {
    constructor() {
        const e = new TextEncoder();
        // Half of a letter can come in each piece.
        let half = "";
        super({
            transform(v, c) {
                let t = half + String(v);
                half = "";
                const last = t.charCodeAt(t.length - 1);
                if (last >= 0xD800 && last < 0xDC00) { half = t[t.length - 1]; t = t.slice(0, -1); }
                if (t) c.enqueue(e.encode(t));
            },
            flush(c) { if (half) c.enqueue(new Uint8Array([0xEF, 0xBF, 0xBD])); },
        });
    }
    get encoding() { return "utf-8"; }
}
const packer = (format, pack) => {
    const f = native.codec(String(format), pack);
    if (!f) throw new TypeError(`Unsupported compression format: '${format}'`);
    const give = (c, v) => { for (let out = v; ;) { const [part, more] = f(out); if (part.length) c.enqueue(part); if (!more) return; out = undefined; } };
    return { transform(v, c) { give(c, bytesOf(v)); }, flush(c) { give(c, null); } };
};
class CompressionStream extends Pair { constructor(format) { super(packer(format, true)); } }
class DecompressionStream extends Pair { constructor(format) { super(packer(format, false)); } }
class ByteLengthQueuingStrategy {
    #n;
    constructor({ highWaterMark }) { this.#n = Number(highWaterMark); }
    get highWaterMark() { return this.#n; }
    get size() { return byteLength; }
}
class CountQueuingStrategy {
    #n;
    constructor({ highWaterMark }) { this.#n = Number(highWaterMark); }
    get highWaterMark() { return this.#n; }
    get size() { return one; }
}
const byteLength = chunk => chunk.byteLength, one = () => 1;

const all = {
    ReadableStream, ReadableStreamDefaultReader, ReadableStreamBYOBReader, ReadableStreamDefaultController, ReadableByteStreamController,
    WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController, TransformStream, TransformStreamDefaultController,
    ByteLengthQueuingStrategy, CountQueuingStrategy, TextDecoderStream, TextEncoderStream, CompressionStream, DecompressionStream,
};
for (const [name, value] of Object.entries(all)) {
    tag(value, name);
}

return {
    all,
    /// A stream of bytes over something of Rust: `next()` promises some, or `undefined` at the end.
    make(next, cancel) {
        const { r, stream } = make(async () => { const v = await next(); if (v === undefined) rEnd(r); else rEnqueue(r, v); }, cancel, 0, true);
        return stream;
    },
    is: isReadable,
    disturbed: s => R(s).disturbed,
    unusable: s => R(s).disturbed || !!R(s).reader,
    tee: s => tee(R(s), true),
    collect(s) {
        const r = R(s), all = [];
        rLock(r);
        let size = 0;
        return new Promise((resolve, reject) => {
            const step = () => rRead(r, {
                chunk: v => {
                    if (!(v instanceof Uint8Array)) { const e = new TypeError("The chunk is not a Uint8Array"); reject(e); quiet(rCancel(r, e)); return; }
                    all.push(v);
                    size += v.length;
                    queueMicrotask(step);
                },
                close: () => {
                    const out = new Uint8Array(size);
                    let at = 0;
                    for (const v of all) { out.set(v, at); at += v.length; }
                    resolve(out);
                },
                error: reject,
            });
            step();
        });
    },
};
})
