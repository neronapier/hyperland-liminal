// `indexedDB`, as its standard says. What is kept is in the main process: here is what a page sees, when each thing happens
// and which keys each record has. `native` sends the orders and writes keys and values as bytes.
(native => {
"use strict";
const { send, later, number, key: write, unkey, pack, unpack, Object, Array, Map, Set, WeakMap, JSON, Event, EventTarget,
    DOMException, TypeError, Promise, String, Number, Math } = native;
const no = (name, text) => { throw new DOMException(text, name); };
const secret = {};
const only = k => { if (k !== secret) throw new TypeError("Illegal constructor"); };
const hidden = new WeakMap();
const of = (o, kind) => {
    const s = hidden.get(o);
    if (!s || kind && s.kind !== kind) throw new TypeError("Illegal invocation");
    return s;
};
const TEXTS = {
    __proto__: null,
    ConstraintError: "A mutation operation in the transaction failed because a constraint was not satisfied.",
    QuotaExceededError: "There is no more room for this site.",
    VersionError: "The requested version is less than the existing version.",
    AbortError: "The transaction was aborted.",
    NotFoundError: "It is not there.",
};
const error = name => new DOMException(TEXTS[name] ?? "The operation failed.", name);
const names = all => {
    const v = [...all].sort((a, b) => a < b ? -1 : a > b ? 1 : 0);
    const add = (k, value) => Object.defineProperty(v, k, { value });
    add("contains", x => v.indexOf(String(x)) >= 0);
    add("item", i => v[i] ?? null);
    return v;
};

// --- Keys and paths.

const keyOf = v => write(v) ?? no("DataError", "The parameter is not a valid key.");
const compare = (a, b) => {
    const n = Math.min(a.length, b.length);
    for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
    return a.length === b.length ? 0 : a.length < b.length ? -1 : 1;
};
const NAME = /^(?:[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*(?:\.[$_\p{ID_Start}][$\u200c\u200d\p{ID_Continue}]*)*)?$/u;
const pathOf = v => {
    const p = Array.isArray(v) ? v.map(String) : String(v);
    const all = Array.isArray(p) ? p : [p];
    if (!all.length || !all.every(x => NAME.test(x))) no("SyntaxError", "The keyPath is not valid.");
    return p;
};
const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
const at = (v, path) => {
    if (Array.isArray(path)) {
        const all = path.map(p => at(v, p));
        return all.includes(undefined) ? undefined : all;
    }
    if (path === "") return v;
    for (const k of path.split(".")) {
        if (typeof v === "string" && k === "length") v = v.length;
        else if (typeof v === "object" && v !== null && (own(v, k) || v instanceof native.Blob && ["size", "type", "name", "lastModified"].includes(k))) v = v[k];
        else return undefined;
    }
    return v;
};
const inject = (v, path, key) => {
    const all = path.split("."), last = all.pop();
    for (const k of all) v = own(v, k) ? v[k] : v[k] = {};
    v[last] = key;
};
const canInject = (v, path) => {
    for (const k of path.split(".")) {
        if (typeof v !== "object" || v === null) return false;
        if (!own(v, k)) return true;
        v = v[k];
    }
    return true;
};
// The keys that a record has in an index, written.
const NOTHING = new native.Uint8Array();
const entriesOf = (index, v, store, main) => {
    // The number that it is going to have is not known yet.
    if (main === null && index.path === store.path) return [NOTHING];
    const k = at(v, index.path);
    if (k === undefined) return [];
    if (!index.many || !Array.isArray(k)) return [write(k)].filter(x => x !== null);
    const all = [];
    for (const x of k.map(x => write(x))) if (x !== null && !all.some(y => compare(x, y) === 0)) all.push(x);
    return all;
};

class IDBKeyRange {
    constructor(k, low, high, lowOpen, highOpen) {
        only(k);
        hidden.set(this, { kind: "range", low, high, lowOpen, highOpen });
    }
    get lower() { const { low } = of(this, "range"); return low === null ? undefined : unkey(low); }
    get upper() { const { high } = of(this, "range"); return high === null ? undefined : unkey(high); }
    get lowerOpen() { return of(this, "range").lowOpen; }
    get upperOpen() { return of(this, "range").highOpen; }
    includes(v) {
        const k = keyOf(v), r = of(this, "range");
        const a = r.low === null ? 1 : compare(k, r.low), b = r.high === null ? -1 : compare(k, r.high);
        return (a > 0 || a === 0 && !r.lowOpen) && (b < 0 || b === 0 && !r.highOpen);
    }
    static only(v) { const k = keyOf(v); return new IDBKeyRange(secret, k, k, false, false); }
    static lowerBound(v, open = false) { return new IDBKeyRange(secret, keyOf(v), null, !!open, true); }
    static upperBound(v, open = false) { return new IDBKeyRange(secret, null, keyOf(v), true, !!open); }
    static bound(a, b, aOpen = false, bOpen = false) {
        const low = keyOf(a), high = keyOf(b), c = compare(low, high);
        if (c > 0 || c === 0 && (aOpen || bOpen)) no("DataError", "The lower key is greater than the upper key.");
        return new IDBKeyRange(secret, low, high, !!aOpen, !!bOpen);
    }
}
const ALL = { low: null, high: null, lowOpen: false, highOpen: false };
const rangeOf = (v, must) => {
    if (v === undefined || v === null) return must ? no("DataError", "No key or key range specified.") : ALL;
    const s = hidden.get(v);
    if (s?.kind === "range") return s;
    const k = keyOf(v);
    return { low: k, high: k, lowOpen: false, highOpen: false };
};

// --- Events. One that is of a request also goes through its transaction and its database.

const handlers = (c, list) => {
    for (const name of list) {
        const key = Symbol(name);
        Object.defineProperty(c.prototype, "on" + name, {
            get() { return hidden.get(this)?.[key]?.f ?? null; },
            set(f) {
                const s = of(this);
                f = typeof f === "function" || typeof f === "object" && f !== null ? f : null;
                if (s[key]) { s[key].f = f; return; }
                if (!f) return;
                const h = s[key] = { f };
                this.addEventListener(name, function (e) {
                    if (typeof h.f === "function" && h.f.call(this, e) === false) e.preventDefault();
                });
            },
            enumerable: true, configurable: true,
        });
    }
};
class IDBVersionChangeEvent extends Event {
    #old; #new;
    constructor(type, init = {}) {
        super(type, init);
        this.#old = init.oldVersion ?? 0;
        this.#new = init.newVersion ?? null;
    }
    get oldVersion() { return this.#old; }
    get newVersion() { return this.#new; }
}
// `false`: someone has said that it does not matter.
const fire = (path, e) => {
    if (path.length > 1) Object.defineProperty(e, "target", { value: path[0] });
    for (const o of path) {
        o.dispatchEvent(e);
        if (e.cancelBubble || !e.bubbles) break;
    }
    return !e.defaultPrevented;
};

// --- Requests and transactions.

class IDBRequest extends EventTarget {
    constructor(k, s) {
        only(k);
        super();
        hidden.set(this, Object.assign(s, { kind: "request", me: this, state: "pending", result: undefined, error: null }));
    }
    get result() { const s = of(this, "request"); return s.state === "done" ? s.result : no("InvalidStateError", "The request has not finished."); }
    get error() { const s = of(this, "request"); return s.state === "done" ? s.error : no("InvalidStateError", "The request has not finished."); }
    get source() { return of(this, "request").source ?? null; }
    get transaction() { return of(this, "request").tx?.me ?? null; }
    get readyState() { return of(this, "request").state; }
}
class IDBOpenDBRequest extends IDBRequest {}
handlers(IDBRequest, ["success", "error"]);
handlers(IDBOpenDBRequest, ["blocked", "upgradeneeded"]);

// What waits for the answer to each request, by its number.
const waiting = new Map();
const answered = (r, result, bad) => {
    const tx = r.tx;
    r.state = "done";
    r.result = bad ? undefined : result;
    r.error = bad ?? null;
    if (tx?.state === "done") return;
    if (tx) tx.active = true;
    const path = [r.me, ...tx ? [tx.me, tx.db.me] : []];
    if (!bad) fire(path, new Event("success"));
    else if (fire(path, new Event("error", { bubbles: true, cancelable: true })) && tx) abort(tx, bad);
    if (tx) touched.add(tx);
};
// `later` and whoever calls `hear` call this one afterwards.
// After everything that hangs from an event has run: whoever has not asked for anything else has finished.
const touched = new Set();
const settle = () => {
    for (const tx of touched) {
        touched.delete(tx);
        tx.active = false;
        if (tx.state === "running" && !tx.pending.size && !tx.held.length) {
            tx.state = "ending";
            send(tx.db.conn, "commit", tx.id);
        }
    }
};
const emit = (tx, ...what) => {
    if (tx.filling) tx.held.push(what);
    else send(tx.db.conn, "do", tx.id, ...what);
};
// Asks for something; `done` gets what comes back and gives the result.
const ask = (tx, source, done, ...what) => {
    const r = new IDBRequest(secret, { tx, source });
    again(of(r), done, ...what);
    return r;
};
const again = (r, done, ...what) => {
    const id = number();
    r.state = "pending";
    r.tx.pending.add(r);
    waiting.set(id, (kind, ...news) => {
        waiting.delete(id);
        if (!r.tx.pending.has(r)) return;
        const result = kind === "failed" ? undefined : done(...news);
        if (result === MORE) return;
        r.tx.pending.delete(r);
        answered(r, result, kind === "failed" ? error(news[0]) : null);
    });
    emit(r.tx, id, ...what);
};
const MORE = {};

const begin = (db, list, mode, id = number()) => {
    const tx = new IDBTransaction(secret, { db, list, mode, id, state: "running", active: true, pending: new Set(), held: [], filling: 0, stores: new Map(), error: null });
    const s = of(tx);
    db.running.set(id, s);
    if (mode !== "versionchange") {
        send(db.conn, "begin", id, list, mode === "readwrite");
        later(() => touched.add(s));
    }
    return s;
};
const abort = (tx, why) => {
    if (tx.state === "done") return;
    if (tx.state !== "aborted") send(tx.db.conn, "abort", tx.id);
    tx.state = "done";
    tx.error = why;
    tx.held.length = 0;
    tx.db.running.delete(tx.id);
    // Those without `me` are not of the page.
    const all = [...tx.pending].filter(r => r.me), bad = error("AbortError");
    tx.pending.clear();
    if (tx.mode === "versionchange") {
        tx.db.version = tx.old.version;
        tx.db.stores = tx.old.stores;
        tx.db.closed = true;
    }
    later(() => {
        for (const r of all) {
            Object.assign(r, { state: "done", result: undefined, error: bad });
            fire([r.me, tx.me, tx.db.me], new Event("error", { bubbles: true, cancelable: true }));
        }
        fire([tx.me, tx.db.me], new Event("abort", { bubbles: true }));
        if (tx.request) opened(tx.request, null, bad);
    });
};
const opened = (r, db, bad) => {
    r.tx = undefined;
    Object.assign(r, { state: "done", result: db?.me, error: bad ?? null });
    fire([r.me], bad ? new Event("error", { bubbles: true, cancelable: true }) : new Event("success"));
};

class IDBTransaction extends EventTarget {
    constructor(k, s) { only(k); super(); hidden.set(this, Object.assign(s, { kind: "transaction", me: this })); }
    get db() { return of(this, "transaction").db.me; }
    get mode() { return of(this, "transaction").mode; }
    get durability() { return "default"; }
    get error() { return of(this, "transaction").error; }
    get objectStoreNames() { const s = of(this, "transaction"); return names(s.mode === "versionchange" ? s.db.stores.keys() : s.list); }
    objectStore(name) {
        const tx = of(this, "transaction");
        name = String(name);
        if (tx.state === "done") no("InvalidStateError", "The transaction has finished.");
        const about = tx.db.stores.get(name);
        if (!about || tx.list && !tx.list.includes(name)) no("NotFoundError", `There is no object store '${name}' in this transaction.`);
        return storeOf(tx, about);
    }
    abort() {
        const tx = of(this, "transaction");
        if (tx.state !== "running") no("InvalidStateError", "The transaction has finished.");
        abort(tx, null);
    }
    commit() {
        const tx = of(this, "transaction");
        if (tx.state !== "running" || !tx.active) no("InvalidStateError", "The transaction is not active.");
        tx.active = false;
        // It goes after what has been asked for; what is still to come is heard all the same.
        if (!tx.filling) { tx.state = "ending"; send(tx.db.conn, "commit", tx.id); }
    }
}
handlers(IDBTransaction, ["abort", "complete", "error"]);

const working = (tx, writes) => {
    if (tx.state !== "running" || !tx.active) no("TransactionInactiveError", "The transaction is not active.");
    if (writes && tx.mode === "readonly") no("ReadOnlyError", "The transaction is read-only.");
};
const upgrading = tx => {
    if (tx?.mode !== "versionchange") no("InvalidStateError", "The database is not being upgraded.");
    working(tx, false);
};

// --- Stores and indexes.

const storeOf = (tx, about) => {
    let s = tx.stores.get(about);
    if (!s) tx.stores.set(about, s = new IDBObjectStore(secret, { tx, about }));
    return s;
};
const here = (o, kind) => {
    const s = of(o, kind);
    if (s.about.gone || s.store?.about.gone) no("InvalidStateError", "It has been deleted.");
    return s;
};
// One that numbers its records and has a path does not have the number inside, as it was not known when it was kept.
const whole = (about, main, bytes) => {
    const v = unpack(bytes);
    if (about.numbers && about.path !== null && at(v, about.path) === undefined) inject(v, about.path, unkey(main));
    return v;
};
const save = (o, v, key, add, forced) => {
    const s = here(o, "store"), { tx, about } = s, { path, numbers } = about;
    working(tx, true);
    if (path !== null && key !== undefined) no("DataError", "The object store uses in-line keys and the key parameter was provided.");
    if (path === null && !numbers && key === undefined) no("DataError", "The object store uses out-of-line keys and no key was provided.");
    let main = forced ?? (key === undefined ? null : keyOf(key));
    const bytes = pack(v);
    if (path !== null) {
        const k = at(v, path);
        if (k !== undefined) main = keyOf(k);
        else if (!numbers) no("DataError", "Evaluating the object store's key path did not yield a value.");
        else if (!canInject(v, path)) no("DataError", "A key could not be put into the value.");
    }
    const entries = [];
    for (const i of about.indexes.values()) for (const k of entriesOf(i, v, about, main)) entries.push(i.name, k);
    return ask(tx, o, k => unkey(k), "put", about.name, main, bytes, entries, add);
};
const get = (o, q, back) => {
    const s = here(o), i = s.store ? s.about : null, about = (s.store ?? s).about;
    working(s.tx, false);
    return ask(s.tx, o, rows => {
        if (!rows.length) return undefined;
        const [k, main, v] = rows;
        return back === "key" ? unkey(main ?? k) : whole(about, main ?? k, v);
    }, "scan", about.name, i?.name, rangeOf(q, true), null, null, false, false, 0, 1, back !== "key");
};
const getAll = (o, q, n, back) => {
    const s = here(o), i = s.store ? s.about : null, about = (s.store ?? s).about, range = rangeOf(q, false);
    working(s.tx, false);
    let left = n === undefined ? 0 : Number(n) >>> 0;
    left ||= 0xffffffff;
    const out = [];
    const go = (k, main) => ["scan", about.name, i?.name, range, k, main, false, false, 0, left, back !== "key"];
    const done = (rows, more) => {
        for (let j = 0; j < rows.length; j += 3) {
            const main = rows[j + 1] ?? rows[j];
            out.push(back === "key" ? unkey(main) : whole(about, main, rows[j + 2]));
        }
        left -= rows.length / 3;
        if (!more || !left) return out;
        again(of(r), done, ...go(rows.at(-3), rows.at(-2) ?? rows.at(-3)));
        return MORE;
    };
    const r = ask(s.tx, o, done, ...go(null, null));
    return r;
};
const count = (o, q) => {
    const s = here(o);
    working(s.tx, false);
    return ask(s.tx, o, n => n, "count", (s.store ?? s).about.name, s.store ? s.about.name : undefined, rangeOf(q, false));
};
const reading = c => Object.assign(c.prototype, {
    get(q) { return get(this, q); },
    getKey(q) { return get(this, q, "key"); },
    getAll(q, n) { return getAll(this, q, n); },
    getAllKeys(q, n) { return getAll(this, q, n, "key"); },
    count(q) { return count(this, q); },
    openCursor(q, dir) { return openCursor(this, q, dir, true); },
    openKeyCursor(q, dir) { return openCursor(this, q, dir, false); },
});

class IDBObjectStore {
    constructor(k, s) { only(k); hidden.set(this, Object.assign(s, { kind: "store", indexes: new Map() })); }
    get name() { return of(this, "store").about.name; }
    get keyPath() { return of(this, "store").about.path; }
    get autoIncrement() { return of(this, "store").about.numbers; }
    get transaction() { return of(this, "store").tx.me; }
    get indexNames() { return names(of(this, "store").about.indexes.keys()); }
    put(v, key) { return save(this, v, key, false); }
    add(v, key) { return save(this, v, key, true); }
    delete(q) {
        const { tx, about } = here(this, "store");
        working(tx, true);
        return ask(tx, this, () => undefined, "remove", about.name, rangeOf(q, true));
    }
    clear() {
        const { tx, about } = here(this, "store");
        working(tx, true);
        return ask(tx, this, () => undefined, "remove", about.name, ALL);
    }
    index(name) {
        const s = here(this, "store"), about = s.about.indexes.get(String(name));
        if (s.tx.state === "done") no("InvalidStateError", "The transaction has finished.");
        if (!about) no("NotFoundError", `There is no index '${name}'.`);
        let i = s.indexes.get(about);
        if (!i) s.indexes.set(about, i = new IDBIndex(secret, { tx: s.tx, about, store: s, from: this }));
        return i;
    }
    createIndex(name, path, options) {
        const s = here(this, "store"), { tx, about } = s;
        upgrading(tx);
        name = String(name);
        if (about.indexes.has(name)) no("ConstraintError", `There is already an index '${name}'.`);
        path = pathOf(path);
        const index = { name, path, unique: !!options?.unique, many: !!options?.multiEntry };
        if (index.many && Array.isArray(path)) no("InvalidAccessError", "An index with multiEntry cannot have several paths.");
        about.indexes.set(name, index);
        quiet(tx, "newindex", about.name, name, JSON.stringify(path), index.unique, index.many);
        fill(tx, about, index);
        return this.index(name);
    }
    deleteIndex(name) {
        const { tx, about } = here(this, "store");
        upgrading(tx);
        const index = about.indexes.get(String(name)) ?? no("NotFoundError", `There is no index '${name}'.`);
        index.gone = true;
        about.indexes.delete(index.name);
        quiet(tx, "dropindex", about.name, index.name);
    }
}
class IDBIndex {
    constructor(k, s) { only(k); hidden.set(this, Object.assign(s, { kind: "index" })); }
    get name() { return of(this, "index").about.name; }
    get keyPath() { return of(this, "index").about.path; }
    get unique() { return of(this, "index").about.unique; }
    get multiEntry() { return of(this, "index").about.many; }
    get objectStore() { return of(this, "index").from; }
}
reading(IDBObjectStore);
reading(IDBIndex);

// Something that the page does not wait for. If it fails, so does the transaction.
const quiet = (tx, ...what) => {
    const id = number(), r = {};
    tx.pending.add(r);
    waiting.set(id, (kind, bad) => {
        waiting.delete(id);
        if (tx.pending.delete(r) && kind === "failed") abort(tx, error(bad));
        else touched.add(tx);
    });
    send(tx.db.conn, "do", tx.id, id, ...what);
};
// What there already was goes into the new index before anything else is asked for.
const fill = (tx, about, index) => {
    const r = {};
    tx.pending.add(r);
    tx.filling += 1;
    const end = () => {
        tx.pending.delete(r);
        touched.add(tx);
        if (--tx.filling === 0) for (const what of tx.held.splice(0)) send(tx.db.conn, "do", tx.id, ...what);
    };
    const go = after => {
        const id = number();
        waiting.set(id, (kind, rows, more) => {
            waiting.delete(id);
            if (tx.state === "done") return;
            if (kind === "failed") { end(); abort(tx, error(rows)); return; }
            const all = [];
            for (let i = 0; i < rows.length; i += 3) {
                const main = rows[i];
                for (const k of entriesOf(index, whole(about, main, rows[i + 2]), about, main)) all.push(k, main);
            }
            if (all.length) quiet(tx, "fill", about.name, index.name, all);
            if (more) go(rows.at(-3)); else end();
        });
        send(tx.db.conn, "do", tx.id, id, "scan", about.name, undefined, ALL, after, after, false, false, 0, 0xffffffff, true);
    };
    go(null);
};

// --- Cursors.

const DIRS = ["next", "nextunique", "prev", "prevunique"];
// Of those that only read, some are brought ahead: nobody can change them in the meantime.
const AHEAD = 100;
const openCursor = (o, q, dir = "next", values) => {
    const s = here(o), index = s.store ? s.about : null, about = (s.store ?? s).about;
    dir = String(dir);
    if (!DIRS.includes(dir)) throw new TypeError(`'${dir}' is not a direction of a cursor`);
    const range = rangeOf(q, false);
    working(s.tx, false);
    const c = { from: o, tx: s.tx, about, index, range, back: dir.startsWith("prev"), unique: dir.endsWith("unique") && !!index, dir, values, rows: [], got: false, ended: false };
    c.go = (after, skip) => ["scan", about.name, index?.name, c.range, after?.[0] ?? null, after?.[1] ?? null, c.back, c.unique, skip, c.tx.mode === "readonly" ? AHEAD : 1, values];
    c.done = (rows, more) => {
        c.rows = rows;
        c.ended = !more && rows.length / 3 < (c.tx.mode === "readonly" ? AHEAD : 1);
        return c.take();
    };
    c.take = () => {
        if (!c.rows.length) { c.got = false; return null; }
        const [k, main, v] = c.rows.splice(0, 3);
        c.last = [k, main ?? k];
        c.key = unkey(k);
        c.main = main ? unkey(main) : c.key;
        if (values) c.value = whole(about, c.last[1], v);
        c.got = true;
        return c.me;
    };
    c.me = new (values ? IDBCursorWithValue : IDBCursor)(secret, c);
    const r = ask(s.tx, o, c.done, ...c.go(null, 0));
    c.request = r;
    return r;
};
const move = (c, skip) => {
    working(c.tx, false);
    if ((c.index ?? c.about).gone || c.about.gone) no("InvalidStateError", "It has been deleted.");
    if (!c.got) no("InvalidStateError", "The cursor is being iterated or has iterated past its end.");
    c.got = false;
    const r = of(c.request);
    if (c.rows.length > skip * 3 || c.ended) {
        c.rows.splice(0, skip * 3);
        r.state = "pending";
        c.tx.pending.add(r);
        later(() => {
            if (c.tx.pending.delete(r)) answered(r, c.take(), null);
        });
        return;
    }
    c.rows = [];
    again(r, c.done, ...c.go(c.last, skip));
};
class IDBCursor {
    constructor(k, s) { only(k); s.kind = "cursor"; hidden.set(this, s); }
    get source() { return of(this, "cursor").from; }
    get direction() { return of(this, "cursor").dir; }
    get key() { return of(this, "cursor").key; }
    get primaryKey() { return of(this, "cursor").main; }
    get request() { return of(this, "cursor").request; }
    advance(n) {
        n = Number(n);
        if (!(n >= 1) || n > 0xffffffff) throw new TypeError("The count has to be one or more");
        const c = of(this, "cursor");
        // The ones that are already here may not be enough.
        if (c.rows.length && c.rows.length / 3 < n) { c.rows = []; }
        move(c, Math.floor(n) - 1);
    }
    continue(v) {
        const c = of(this, "cursor");
        if (v !== undefined) {
            working(c.tx, false);
            const k = keyOf(v), side = compare(k, c.last[0]);
            if (c.back ? side >= 0 : side <= 0) no("DataError", "The parameter is not ahead of the cursor's position.");
            if (!c.got) no("InvalidStateError", "The cursor is being iterated or has iterated past its end.");
            const r = c.range;
            c.range = c.back ? { ...r, high: r.high !== null && compare(r.high, k) < 0 ? r.high : k, highOpen: r.high !== null && compare(r.high, k) <= 0 && r.highOpen }
                : { ...r, low: k, lowOpen: r.low !== null && compare(r.low, k) === 0 && r.lowOpen };
            c.rows = [];
            c.ended = false;
        }
        move(c, 0);
    }
    continuePrimaryKey() { no("NotSupportedError", "Liminal Browser does not have continuePrimaryKey"); }
    update(v) {
        const c = of(this, "cursor");
        working(c.tx, true);
        if (!c.got || !c.values) no("InvalidStateError", "There is no record to update.");
        const o = storeOf(c.tx, c.about), { path } = c.about;
        if (path !== null) {
            const k = at(v, path);
            if (k === undefined || compare(keyOf(k), c.last[1]) !== 0) no("DataError", "The key of the record cannot change.");
        }
        return save(o, v, undefined, false, c.last[1]);
    }
    delete() {
        const c = of(this, "cursor");
        working(c.tx, true);
        if (!c.got || !c.values) no("InvalidStateError", "There is no record to delete.");
        return storeOf(c.tx, c.about).delete(new IDBKeyRange(secret, c.last[1], c.last[1], false, false));
    }
}
class IDBCursorWithValue extends IDBCursor {
    get value() { return of(this, "cursor").value; }
}

// --- Databases.

const MODES = ["readonly", "readwrite"];
class IDBDatabase extends EventTarget {
    constructor(k, s) { only(k); super(); hidden.set(this, Object.assign(s, { kind: "database", me: this, running: new Map(), closed: false })); }
    get name() { return of(this, "database").name; }
    get version() { return of(this, "database").version; }
    get objectStoreNames() { return names(of(this, "database").stores.keys()); }
    transaction(list, mode = "readonly") {
        const db = of(this, "database");
        list = [...new Set(typeof list === "object" && list !== null ? Array.from(list, String) : [String(list)])];
        if (db.closed || db.upgrade) no("InvalidStateError", "The database is closing or being upgraded.");
        for (const n of list) if (!db.stores.has(n)) no("NotFoundError", `There is no object store '${n}'.`);
        if (!list.length) no("InvalidAccessError", "The list of object stores is empty.");
        if (!MODES.includes(mode)) throw new TypeError(`'${mode}' is not a mode of a transaction`);
        return begin(db, list, mode).me;
    }
    createObjectStore(name, options) {
        const db = of(this, "database");
        upgrading(db.upgrade);
        name = String(name);
        const path = options?.keyPath === undefined || options.keyPath === null ? null : pathOf(options.keyPath), numbers = !!options?.autoIncrement;
        if (db.stores.has(name)) no("ConstraintError", `There is already an object store '${name}'.`);
        if (numbers && (path === "" || Array.isArray(path))) no("InvalidAccessError", "autoIncrement needs one path that is not empty.");
        const about = { name, path, numbers, indexes: new Map() };
        db.stores.set(name, about);
        quiet(db.upgrade, "newstore", name, JSON.stringify(path), numbers);
        return storeOf(db.upgrade, about);
    }
    deleteObjectStore(name) {
        const db = of(this, "database");
        upgrading(db.upgrade);
        const about = db.stores.get(String(name)) ?? no("NotFoundError", `There is no object store '${name}'.`);
        about.gone = true;
        db.stores.delete(about.name);
        quiet(db.upgrade, "dropstore", about.name);
    }
    close() {
        const db = of(this, "database");
        if (db.closed) return;
        db.closed = true;
        send(db.conn, "close");
    }
}
handlers(IDBDatabase, ["abort", "close", "error", "versionchange"]);

const read = all => new Map(all.map(s => [s.name, { ...s, path: JSON.parse(s.path), indexes: new Map(s.indexes.map(i => [i.name, { ...i, path: JSON.parse(i.path) }])) }]));
const copy = all => new Map([...all].map(([n, s]) => [n, { ...s, indexes: new Map(s.indexes) }]));

// What arrives of each connection.
const connections = new Map();
const connect = (request, name, deletes) => {
    const conn = number();
    let db = null;
    connections.set(conn, (kind, ...news) => {
        const change = (type, [old, now]) => new IDBVersionChangeEvent(type, { oldVersion: old, newVersion: now });
        switch (kind) {
        case "opened": case "upgrade": {
            const [version, stores, old] = news;
            db = of(new IDBDatabase(secret, { conn, name, version, stores: read(stores) }));
            if (kind === "opened") { opened(request, db); break; }
            const tx = db.upgrade = begin(db, null, "versionchange", conn);
            tx.old = { version: old, stores: copy(db.stores) };
            tx.request = request;
            Object.assign(request, { tx, state: "done", result: db.me });
            fire([request.me], change("upgradeneeded", [old, version]));
            touched.add(tx);
            break;
        }
        case "blocked": fire([request.me], change("blocked", news)); break;
        case "wanted":
            if (db && !db.closed) fire([db.me], change("versionchange", news));
            send(conn, "heard");
            break;
        case "deleted":
            connections.delete(conn);
            Object.assign(request, { state: "done", result: undefined });
            fire([request.me], change("success", [news[0], null]));
            break;
        case "lost":
            connections.delete(conn);
            if (!db) { opened(request, null, error("AbortError")); break; }
            for (const tx of [...db.running.values()]) { tx.state = "aborted"; abort(tx, error("AbortError")); }
            db.closed = true;
            fire([db.me], new Event("close"));
            break;
        case "failed":
            // Of the connection, or of a request of it.
            if (news[0] !== conn) { waiting.get(news[0])?.("failed", news[1]); break; }
            connections.delete(conn);
            opened(request, null, error(news[1]));
            break;
        case "finished": {
            const tx = db?.running.get(news[0]);
            if (!tx) break;
            if (news[1]) { tx.state = "aborted"; abort(tx, error(news[1])); break; }
            tx.state = "done";
            db.running.delete(tx.id);
            db.upgrade = undefined;
            fire([tx.me], new Event("complete"));
            if (tx.request) db.closed ? opened(tx.request, null, error("AbortError")) : opened(tx.request, db);
            break;
        }
        default: waiting.get(news[0])?.(kind, ...news.slice(1));
        }
    });
    send(conn, ...deletes ? ["delete", name] : ["open", name, request.version]);
};

class IDBFactory {
    constructor(k) { only(k); }
    open(name, version) {
        name = String(name);
        if (version !== undefined) {
            version = Math.trunc(Number(version));
            if (!(version >= 1 && version <= Number.MAX_SAFE_INTEGER)) throw new TypeError("The version has to be one or more");
        }
        const r = new IDBOpenDBRequest(secret, { version });
        connect(of(r), name, false);
        return r;
    }
    deleteDatabase(name) {
        const r = new IDBOpenDBRequest(secret, {});
        connect(of(r), String(name), true);
        return r;
    }
    databases() {
        return new Promise((good, bad) => {
            const conn = number();
            connections.set(conn, (kind, v, name) => {
                connections.delete(conn);
                kind === "names" ? good(v) : bad(error(name));
            });
            send(conn, "list");
        });
    }
    cmp(a, b) { return compare(keyOf(a), keyOf(b)); }
}

const all = { IDBCursor, IDBCursorWithValue, IDBDatabase, IDBFactory, IDBIndex, IDBKeyRange, IDBObjectStore, IDBOpenDBRequest, IDBRequest, IDBTransaction, IDBVersionChangeEvent };
for (const k of Object.keys(all)) Object.defineProperty(all[k].prototype, Symbol.toStringTag, { value: k, configurable: true });
all.indexedDB = new IDBFactory(secret);
return { all, hear: (conn, ...news) => connections.get(conn)?.(...news), settle };
})
