// `crypto.subtle`: which algorithm, which key and what for. What has to do with numbers is done by `run`, in Rust.
(native => {
"use strict";
const { run, Object, Promise, JSON, Uint8Array, ArrayBuffer, DOMException, TypeError, Array, String, Number } = native;
const no = (name, text) => { throw new DOMException(text, name); };
const some = (v, name, text) => v ?? no(name, text);
// The bytes of a page, copied: it can go on writing in them.
const need = (v, what) => {
    const b = run("copy", v);
    if (b === null) throw new TypeError(`${what} is not of type 'BufferSource'`);
    return b;
};
const buffer = b => some(b, "OperationError", "The operation failed.").buffer;

// `name`: [what each kind of key is good for, how it looks].
const HASHES = { __proto__: null, "SHA-1": 20, "SHA-256": 32, "SHA-384": 48, "SHA-512": 64 };
const CURVES = {
    __proto__: null,
    "P-256": { size: 32, hash: "SHA-256", spki: "3059301306072a8648ce3d020106082a8648ce3d030107034200",
        head: "308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b0201010420", middle: "a144034200" },
    "P-384": { size: 48, hash: "SHA-384", spki: "3076301006072a8648ce3d020106052b81040022036200",
        head: "3081b6020100301006072a8648ce3d020106052b8104002204819e30819b0201010430", middle: "a164036200" },
};
const WRAP = ["wrapKey", "unwrapKey"];
const USES = {
    __proto__: null,
    "AES-GCM": { secret: ["encrypt", "decrypt", ...WRAP] },
    HMAC: { secret: ["sign", "verify"] },
    ECDSA: { private: ["sign"], public: ["verify"] },
    "RSASSA-PKCS1-v1_5": { public: ["verify"] },
    "RSA-PSS": { public: ["verify"] },
    HKDF: { secret: ["deriveKey", "deriveBits"] },
    PBKDF2: { secret: ["deriveKey", "deriveBits"] },
};
const NAMES = Object.keys(USES).concat(Object.keys(HASHES));
const ALL = ["encrypt", "decrypt", "sign", "verify", "deriveKey", "deriveBits", ...WRAP];

const algorithm = v => {
    const o = typeof v === "object" && v !== null ? v : { name: v };
    if (o.name === undefined) throw new TypeError("The algorithm has no name");
    const asked = String(o.name).toUpperCase();
    const name = NAMES.find(n => n.toUpperCase() === asked);
    // Better this than another that looks like it.
    return [name ?? no("NotSupportedError", `Liminal Browser does not have the algorithm '${o.name}'`), o];
};
const hashOf = v => {
    if (v === undefined) throw new TypeError("hash is missing");
    const [name] = algorithm(v);
    return name in HASHES ? name : no("NotSupportedError", `'${name}' is not a digest`);
};
const uses = (list, name, kind) => {
    const all = Array.from(list, String);
    for (const u of all) if (!ALL.includes(u)) throw new TypeError(`'${u}' is not a key usage`);
    const good = USES[name][kind] ?? no("NotSupportedError", `Liminal Browser cannot use ${kind} keys of ${name}`);
    if (all.some(u => !good.includes(u))) no("SyntaxError", `A ${kind} key of ${name} is not for that`);
    if (!all.length && kind !== "public") no("SyntaxError", "The key would be good for nothing");
    return ALL.filter(u => all.includes(u));
};

const secret = {};
class CryptoKey {
    #data; #type; #extractable; #algorithm; #usages;
    constructor(key, data, type, extractable, algorithm, usages) {
        if (key !== secret) throw new TypeError("Illegal constructor");
        this.#data = data;
        this.#type = type;
        this.#extractable = type === "public" || !!extractable;
        this.#algorithm = algorithm;
        this.#usages = usages;
    }
    get type() { return this.#type; }
    get extractable() { return this.#extractable; }
    get algorithm() { return this.#algorithm; }
    get usages() { return this.#usages; }
    // What the page changes in `algorithm` or `usages` does not count.
    static take(key, k) {
        if (key !== secret) return undefined;
        if (typeof k !== "object" || k === null || !(#data in k)) throw new TypeError("parameter is not of type 'CryptoKey'");
        return k.#data;
    }
}
const take = CryptoKey.take;
delete CryptoKey.take;
const tag = (c, name) => Object.defineProperty(c.prototype, Symbol.toStringTag, { value: name, configurable: true });
tag(CryptoKey, "CryptoKey");

const make = (data, type, extractable, usages) => {
    const { name, hash, curve, raw, n, e } = data;
    const a = { name };
    if (name === "AES-GCM") a.length = raw.length * 8;
    if (name === "HMAC") a.length = data.length;
    if (curve) a.namedCurve = curve;
    if (n) { a.modulusLength = run("bits", n); a.publicExponent = e.slice(); }
    if (hash) a.hash = { name: hash };
    return new CryptoKey(secret, { ...data, type, extractable: type === "public" || !!extractable, usages }, type, extractable, a, [...usages]);
};
// The key, if it is good for that with that algorithm.
const good = (k, use, name) => {
    const d = take(secret, k);
    if (d.name !== name) no("InvalidAccessError", `The key is of ${d.name}, not of ${name}`);
    if (!d.usages.includes(use)) no("InvalidAccessError", `The key is not for ${use}`);
    return d;
};

const random = n => some(run("random", n), "OperationError", "There are no random numbers.");
const curveOf = o => {
    if (o.namedCurve === undefined) throw new TypeError("namedCurve is missing");
    return String(o.namedCurve) in CURVES ? String(o.namedCurve)
        : no("NotSupportedError", `Liminal Browser does not have the curve '${o.namedCurve}'`);
};
const aesLength = n => {
    n = Number(n);
    if (n === 192) no("NotSupportedError", "Liminal Browser does not have AES of 192 bits");
    return n === 128 || n === 256 ? n : no("OperationError", "AES keys have 128 or 256 bits");
};
const BLOCK = { __proto__: null, "SHA-1": 512, "SHA-256": 512, "SHA-384": 1024, "SHA-512": 1024 };
const hmacLength = (o, hash) => {
    if (o.length === undefined) return BLOCK[hash];
    const n = Number(o.length);
    return n > 0 && n % 8 === 0 && n <= 1 << 20 ? n : no("OperationError", "Not a length for a key");
};

const generate = (a, extractable, list) => {
    const [name, o] = algorithm(a);
    if (name === "AES-GCM") return make({ name, raw: random(aesLength(o.length) / 8) }, "secret", extractable, uses(list, name, "secret"));
    if (name === "HMAC") {
        const hash = hashOf(o.hash), length = hmacLength(o, hash);
        return make({ name, hash, length, raw: random(length / 8) }, "secret", extractable, uses(list, name, "secret"));
    }
    if (name !== "ECDSA") no("NotSupportedError", `Liminal Browser cannot make keys of ${name}`);
    const curve = curveOf(o), all = Array.from(list, String);
    const inside = kind => uses(all.filter(u => USES.ECDSA[kind].includes(u)), name, kind);
    if (all.some(u => u !== "sign" && u !== "verify")) no("SyntaxError", "A key of ECDSA is not for that");
    const usages = inside("private"), [d, raw] = some(run("pair", curve), "OperationError", "The key could not be made.");
    return {
        publicKey: make({ name, curve, raw }, "public", true, inside("public")),
        privateKey: make({ name, curve, raw, d }, "private", extractable, usages),
    };
};

const hex = t => Uint8Array.from(t.match(/../g), x => parseInt(x, 16));
const join = (...parts) => {
    const all = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
    let at = 0;
    for (const p of parts) { all.set(p, at); at += p.length; }
    return all;
};
const starts = (b, head, at = 0) => head.every((x, i) => b[at + i] === x);
const un64 = (v, what) => some(typeof v === "string" && !/[^\w-]/.test(v) ? run("un64", v) : null, "DataError", `'${what}' is missing or wrong`);

const point = (curve, raw) => raw.length === CURVES[curve].size * 2 + 1 && raw[0] === 4 ? raw : no("DataError", "Not a point of the curve");
const pair = (curve, d, raw) => {
    if (!run("fits", curve, d, raw)) no("DataError", "The two halves of the key do not go together");
    return { curve, d, raw };
};

// What a key has, from how it was written.
const read = (format, v, name, o, extractable, list) => {
    if (format === "jwk") {
        if (typeof v !== "object" || v === null || run("copy", v) !== null) throw new TypeError("The key is not a JsonWebKey");
        if (v.ext === false && extractable) no("DataError", "The key says that it cannot be extracted");
        if (v.key_ops !== undefined && Array.from(list).some(u => !v.key_ops.includes(u))) no("DataError", "The key says that it is not for that");
        const kind = t => { if (v.kty !== t) no("DataError", `The key is not '${t}'`); };
        if (name === "AES-GCM" || name === "HMAC") { kind("oct"); return ["secret", { raw: un64(v.k, "k") }]; }
        if (name === "ECDSA") {
            kind("EC");
            const curve = curveOf(o);
            if (v.crv !== curve) no("DataError", "The key is of another curve");
            const raw = point(curve, join([4], un64(v.x, "x"), un64(v.y, "y")));
            return v.d === undefined ? ["public", { curve, raw }] : ["private", pair(curve, un64(v.d, "d"), raw)];
        }
        if (name.startsWith("RSA")) {
            kind("RSA");
            if (v.d !== undefined) no("NotSupportedError", "Liminal Browser does not sign with RSA");
            return ["public", { n: un64(v.n, "n"), e: un64(v.e, "e") }];
        }
        no("NotSupportedError", `Keys of ${name} are not written like that`);
    }
    const b = need(v, "The key");
    if (format === "raw") {
        if (name === "ECDSA") { const curve = curveOf(o); return ["public", { curve, raw: point(curve, b) }]; }
        if (!name.startsWith("RSA")) return ["secret", { raw: b }];
    }
    if (format === "spki" && name === "ECDSA") {
        const curve = curveOf(o), head = hex(CURVES[curve].spki);
        return ["public", { curve, raw: point(curve, starts(b, head) ? b.slice(head.length) : new Uint8Array()) }];
    }
    if (format === "spki" && name.startsWith("RSA")) {
        const [n, e] = some(run("rsa", b), "DataError", "Not a public key of RSA");
        return ["public", { n, e }];
    }
    if (format === "pkcs8" && name === "ECDSA") {
        const curve = curveOf(o), { size, head, middle } = CURVES[curve], h = hex(head), m = hex(middle), end = h.length + size;
        if (!starts(b, h) || !starts(b, m, end) || b.length !== end + m.length + 2 * size + 1) no("DataError", "The key is not written as expected");
        return ["private", pair(curve, b.slice(h.length, end), point(curve, b.slice(end + m.length)))];
    }
    if (!["raw", "spki", "pkcs8"].includes(format)) throw new TypeError(`'${format}' is not a format of keys`);
    no("NotSupportedError", `Liminal Browser does not read keys of ${name} in '${format}'`);
};

const importing = (format, v, a, extractable, list) => {
    const [name, o] = algorithm(a);
    if (!(name in USES)) no("NotSupportedError", `'${name}' has no keys`);
    const [kind, data] = read(String(format), v, name, o, extractable, list);
    const usages = uses(list, name, kind);
    if (name === "AES-GCM") {
        if (data.raw.length === 24) aesLength(192);
        if (data.raw.length !== 16 && data.raw.length !== 32) no("DataError", "AES keys have 128 or 256 bits");
    }
    if (name === "HMAC") {
        if (!data.raw.length) no("DataError", "The key is empty");
        data.length = data.raw.length * 8;
        if (o.length !== undefined && Number(o.length) !== data.length) no("DataError", "The key has another length");
    }
    if (name === "HMAC" || name.startsWith("RSA")) data.hash = hashOf(o.hash);
    if (data.n && !(run("bits", data.n) >= 1024 && run("bits", data.n) <= 8192)) no("DataError", "Not a size for a key of RSA");
    if ((name === "HKDF" || name === "PBKDF2") && extractable) no("SyntaxError", `A key of ${name} cannot be extractable`);
    return make({ ...data, name }, kind, extractable, usages);
};

const exporting = (format, k) => {
    const d = take(secret, k);
    if (d.name === "HKDF" || d.name === "PBKDF2") no("NotSupportedError", `Keys of ${d.name} cannot be exported`);
    if (!d.extractable) no("InvalidAccessError", "The key is not extractable");
    const { size, spki, head, middle } = CURVES[d.curve] ?? {}, to64 = b => run("to64", b);
    switch (String(format)) {
    case "raw":
        if (d.type === "private" || d.n) no("InvalidAccessError", "Only secret keys and points are written like that");
        return d.raw.slice().buffer;
    case "spki":
        if (d.type !== "public") no("InvalidAccessError", "The key is not public");
        return d.n ? run("spki", d.n, d.e).buffer : join(hex(spki), d.raw).buffer;
    case "pkcs8":
        if (d.type !== "private") no("InvalidAccessError", "The key is not private");
        return join(hex(head), d.d, hex(middle), d.raw).buffer;
    case "jwk": {
        const j = { key_ops: [...d.usages], ext: d.extractable }, bits = d.hash?.slice(4);
        if (d.curve) {
            Object.assign(j, { kty: "EC", crv: d.curve, x: to64(d.raw.slice(1, 1 + size)), y: to64(d.raw.slice(1 + size)) });
            if (d.d) j.d = to64(d.d);
        } else if (d.n) Object.assign(j, { kty: "RSA", n: to64(d.n), e: to64(d.e), alg: (d.name === "RSA-PSS" ? "PS" : "RS") + bits });
        else Object.assign(j, { kty: "oct", k: to64(d.raw), alg: d.name === "HMAC" ? "HS" + bits : `A${d.raw.length * 8}GCM` });
        return j;
    }
    default: throw new TypeError(`'${format}' is not a format of keys`);
    }
};

const cipher = (seal, use, a, k, v) => {
    const [name, o] = algorithm(a);
    if (name !== "AES-GCM") no("NotSupportedError", `'${name}' does not encrypt`);
    const iv = need(o.iv, "iv"), more = o.additionalData === undefined ? new Uint8Array() : need(o.additionalData, "additionalData");
    const data = need(v, "The data"), d = good(k, use, name);
    if (iv.length !== 12) no("NotSupportedError", "Liminal Browser needs an 'iv' of 12 bytes");
    if (o.tagLength !== undefined && Number(o.tagLength) !== 128) no("NotSupportedError", "Liminal Browser needs a 'tagLength' of 128");
    return buffer(run(seal ? "seal" : "open", d.raw, iv, more, data));
};

const ecHash = (d, o) => {
    const hash = hashOf(o.hash);
    return hash === CURVES[d.curve].hash ? hash
        : no("NotSupportedError", `Liminal Browser uses ${d.curve} only with ${CURVES[d.curve].hash}`);
};
const signing = (a, k, v) => {
    const data = need(v, "The data"), [name, o] = algorithm(a), d = good(k, "sign", name);
    if (name === "HMAC") return buffer(run("hmac", d.hash, d.raw, data));
    ecHash(d, o);
    return buffer(run("sign", d.curve, d.d, d.raw, data));
};
const verifying = (a, k, s, v) => {
    const sign = need(s, "The signature"), data = need(v, "The data"), [name, o] = algorithm(a), d = good(k, "verify", name);
    if (name === "HMAC") return run("hmac", d.hash, d.raw, data, sign);
    if (name === "ECDSA") { ecHash(d, o); return run("verify", d.curve, d.raw, data, sign); }
    if (name === "RSA-PSS" && Number(o.saltLength) !== HASHES[d.hash]) no("NotSupportedError", "Liminal Browser needs a salt as long as the digest");
    if (d.hash === "SHA-1" && name === "RSA-PSS") no("NotSupportedError", "Liminal Browser does not have RSA-PSS with SHA-1");
    return run("verify", name + d.hash, d.n, data, sign, d.e);
};

const derive = (a, k, bits, use) => {
    const [name, o] = algorithm(a), d = good(k, use, name);
    if (name !== "HKDF" && name !== "PBKDF2") no("NotSupportedError", `'${name}' does not derive`);
    const hash = hashOf(o.hash), salt = need(o.salt, "salt"), n = Number(bits);
    if (bits === null || !(n >= 0) || n % 8 || n > 1 << 24) no("OperationError", "Not a length");
    if (name === "HKDF") {
        const info = need(o.info, "info");
        if (n / 8 > 255 * HASHES[hash]) no("OperationError", "Too long");
        return some(run("hkdf", hash, d.raw, salt, info, n / 8), "OperationError", "The operation failed.");
    }
    const times = Number(o.iterations);
    if (!(times >= 1)) no("OperationError", "'iterations' has to be one or more");
    // The page is stopped in the meantime.
    if (Math.ceil(n / 8 / HASHES[hash]) * times > 2e7) no("OperationError", "It would take too long");
    return run("pbkdf2", hash, d.raw, salt, n / 8, times);
};
const deriving = (a, k, to, extractable, list) => {
    const [name, o] = algorithm(to);
    const bits = name === "AES-GCM" ? aesLength(o.length) : name === "HMAC" ? hmacLength(o, hashOf(o.hash))
        : no("NotSupportedError", `Liminal Browser cannot derive keys of ${name}`);
    return importing("raw", derive(a, k, bits, "deriveKey"), to, extractable, list);
};

// All of it is done at once: what the page changes afterwards does not matter.
class SubtleCrypto {
    constructor(key) { if (key !== secret) throw new TypeError("Illegal constructor"); }
    async digest(a, v) { const data = need(v, "The data"); return buffer(run("digest", hashOf(a), data)); }
    async generateKey(a, extractable, list) { return generate(a, extractable, list); }
    async importKey(format, v, a, extractable, list) { return importing(format, v, a, extractable, list); }
    async exportKey(format, k) { return exporting(format, k); }
    async encrypt(a, k, v) { return cipher(true, "encrypt", a, k, v); }
    async decrypt(a, k, v) { return cipher(false, "decrypt", a, k, v); }
    async sign(a, k, v) { return signing(a, k, v); }
    async verify(a, k, s, v) { return verifying(a, k, s, v); }
    async deriveBits(a, k, n = null) { return derive(a, k, n, "deriveBits").buffer; }
    async deriveKey(a, k, to, extractable, list) { return deriving(a, k, to, extractable, list); }
    async wrapKey(format, k, by, a) {
        const v = exporting(format, k);
        return cipher(true, "wrapKey", a, by, v instanceof ArrayBuffer ? v : new TextEncoder().encode(JSON.stringify(v)));
    }
    async unwrapKey(format, v, by, a, to, extractable, list) {
        const b = cipher(false, "unwrapKey", a, by, v);
        let k = b;
        if (format === "jwk") try { k = JSON.parse(new TextDecoder().decode(b)); } catch { no("DataError", "What was inside is not a key"); }
        return importing(format, k, to, extractable, list);
    }
}
tag(SubtleCrypto, "SubtleCrypto");
return { CryptoKey, SubtleCrypto, subtle: new SubtleCrypto(secret) };
})
