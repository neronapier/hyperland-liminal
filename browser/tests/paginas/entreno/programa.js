// What pages usually do, to show the compiler which parts of the browser matter (packages/liminal-browser/PKGBUILD).
// Nothing here is random nor depends on the time: it always does the same.
"use strict";
var training = (() => {
  const words = "casa mesa perro lento verde salta come piedra camino agua sol noche libro puerta viento".split(" ");
  let seed = 7;
  const any = n => { seed = Math.imul(seed, 1103515245) + 12345 | 0; return (seed >>> 8) % n; };
  const word = () => words[any(words.length)];

  // A language: text to tokens, tokens to a tree, the tree walked by a table of functions.
  class Token { constructor(type, value, start) { this.type = type; this.value = value; this.start = start; } }
  class Parser {
    constructor(text) { this.text = text; this.pos = 0; this.token = null; this.next(); }
    next() {
      const t = this.text;
      let c = t.charCodeAt(this.pos);
      while (c === 32 || c === 10) c = t.charCodeAt(++this.pos);
      const start = this.pos;
      if (this.pos >= t.length) return this.token = new Token("end", null, start);
      if (c >= 48 && c <= 57) {
        while (c >= 48 && c <= 57) c = t.charCodeAt(++this.pos);
        return this.token = new Token("number", +t.slice(start, this.pos), start);
      }
      if (c >= 97 && c <= 122 || c === 95) {
        while (c >= 97 && c <= 122 || c === 95) c = t.charCodeAt(++this.pos);
        const name = t.slice(start, this.pos);
        return this.token = new Token(name === "let" || name === "if" ? name : "name", name, start);
      }
      this.pos++;
      return this.token = new Token("sign", t[start], start);
    }
    eat(value) { if (this.token.value !== value) return false; this.next(); return true; }
    program() { const body = []; while (this.token.type !== "end") body.push(this.statement()); return { type: "Program", body }; }
    statement() {
      const start = this.token.start;
      if (this.eat("let")) { const id = this.token.value; this.next(); this.eat("="); const init = this.sum(); this.eat(";"); return { type: "Let", start, id, init }; }
      if (this.eat("if")) { const test = this.sum(); return { type: "If", start, test, then: this.statement() }; }
      const value = this.sum(); this.eat(";");
      return { type: "Expression", start, value };
    }
    sum() { let left = this.product(); for (;;) { const op = this.token.value; if (op !== "+" && op !== "-") return left; this.next(); left = { type: "Binary", op, left, right: this.product() }; } }
    product() { let left = this.atom(); while (this.eat("*")) left = { type: "Binary", op: "*", left, right: this.atom() }; return left; }
    atom() {
      const { type, value, start } = this.token;
      if (this.eat("(")) { const e = this.sum(); this.eat(")"); return e; }
      this.next();
      if (type === "number") return { type: "Number", start, value };
      if (type === "name") return { type: "Name", start, value };
      throw new SyntaxError("Unexpected " + value + " at " + start);
    }
  }
  const visit = {
    Program(n, env) { let v; for (const s of n.body) v = visit[s.type](s, env); return v; },
    Let(n, env) { env.set(n.id, visit[n.init.type](n.init, env)); },
    If(n, env) { if (visit[n.test.type](n.test, env)) visit[n.then.type](n.then, env); },
    Expression(n, env) { return visit[n.value.type](n.value, env); },
    Binary(n, env) { const a = visit[n.left.type](n.left, env), b = visit[n.right.type](n.right, env); switch (n.op) { case "+": return a + b | 0; case "-": return a - b | 0; default: return Math.imul(a, b); } },
    Number(n) { return n.value; },
    Name(n, env) { const v = env.get(n.value); return v === undefined ? 0 : v; },
  };
  function language() {
    let text = "", total = 0;
    for (let i = 0; i < 400; i++) text += `let ${word()} = ${any(99)} + ${word()} * (${any(9)} - ${word()});\nif ${word()} ${word()} + ${any(5)};\n`;
    for (let i = 0; i < 6; i++) total += visit.Program(new Parser(text).program(), new Map) | 0;
    try { new Parser("let a = )").program(); } catch (e) { total += e.message.length; }
    return total;
  }

  // Components: trees of small objects compared with those of before.
  const h = (type, props, ...children) => {
    const own = {};
    let key = null;
    for (const k in props) if (k === "key") key = "" + props[k]; else own[k] = props[k];
    if (children.length) own.children = children.length === 1 ? children[0] : children;
    if (type && type.defaults) for (const k in type.defaults) if (own[k] === undefined) own[k] = type.defaults[k];
    return { type, key, props: own };
  };
  function Item(props) { return h("li", { className: props.on ? "on" : "off", onClick: () => props.pick(props.id), key: props.id }, h("span", null, props.text), props.count > 2 && h("b", null, props.count)); }
  Item.defaults = { on: false, count: 0 };
  function List({ items, chosen, pick }) { return h("ul", { id: "list" }, items.map(i => h(Item, { ...i, key: i.id, on: i.id === chosen, pick }))); }
  function fiber(element, old, parent) { return { tag: typeof element.type === "function" ? 0 : 1, type: element.type, key: element.key, props: element.props, before: old, parent, child: null, sibling: null, state: old ? old.state : null, flags: 0, text: null }; }
  function render(element, old, parent, changes) {
    const f = fiber(element, old, parent);
    if (f.tag === 0) { const child = f.type(f.props); f.child = render(child, old && old.child, f, changes); return f; }
    if (!old) { f.flags |= 1; changes.push(f); }
    else for (const k in f.props) if (k !== "children" && !Object.is(f.props[k], old.props[k])) { f.flags |= 2; changes.push(f); break; }
    let kids = f.props.children;
    if (kids === undefined || kids === null || kids === false) return f;
    if (!Array.isArray(kids)) kids = [kids];
    let last = null, was = old ? old.child : null;
    for (let kid of kids.flat()) {
      if (kid === false || kid == null) continue;
      if (typeof kid !== "object") kid = { type: "#text", key: null, props: { value: "" + kid } };
      const same = was && was.type === kid.type && was.key === kid.key ? was : null;
      const next = render(kid, same, f, changes);
      if (last) last.sibling = next; else f.child = next;
      last = next;
      was = was && was.sibling;
    }
    return f;
  }
  const escapes = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
  const escape = s => /[&<>"]/.test(s) ? s.replace(/[&<>"]/g, c => escapes[c]) : s;
  function write(f) {
    if (f.tag === 0) return write(f.child);
    if (f.type === "#text") return escape(f.props.value);
    let out = "<" + f.type;
    for (const [k, v] of Object.entries(f.props)) if (k !== "children" && typeof v !== "function") out += ` ${k === "className" ? "class" : k}="${escape("" + v)}"`;
    out += ">";
    for (let c = f.child; c; c = c.sibling) out += write(c);
    return out + "</" + f.type + ">";
  }
  function components() {
    let items = Array.from({ length: 120 }, (_, id) => ({ id, text: word() + " & " + word(), count: any(5) }));
    let tree = null, chosen = 0, n = 0, html = "";
    const pick = id => { chosen = id; };
    for (let turn = 0; turn < 25; turn++) {
      const changes = [];
      tree = render(h(List, { items, chosen, pick }), tree, null, changes);
      n += changes.length;
      pick(any(120));
      items = turn % 5 ? items.map(i => i.id === chosen ? { ...i, count: i.count + 1 } : i) : [...items.slice(1), items[0]];
      if (turn % 6 === 0) html = write(tree);
    }
    components.html = html;
    return n + html.length;
  }

  // Data: grouping, sorting, copying, text in and out.
  const get = (o, path) => { for (const k of typeof path === "string" ? path.split(".") : path) { if (o == null) return undefined; o = o[k]; } return o; };
  const copy = (v, seen = new Map) => {
    if (typeof v !== "object" || v === null) return v;
    if (seen.has(v)) return seen.get(v);
    const to = Array.isArray(v) ? [] : Object.create(Object.getPrototypeOf(v));
    seen.set(v, to);
    for (const k of Object.keys(v)) to[k] = copy(v[k], seen);
    return to;
  };
  function data() {
    const all = Array.from({ length: 1500 }, (_, id) => ({ id, name: word() + any(50), place: { city: word(), zone: any(9) }, tags: [word(), word()], price: any(9000) / 100 }));
    const by = {};
    for (const o of all) (by[get(o, "place.city")] ||= []).push(o);
    const sums = Object.keys(by).sort().map(k => [k, by[k].filter(o => o.price > 20).map(o => o.price).reduce((a, b) => a + b, 0)]);
    const sorted = all.slice().sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : b.price - a.price);
    const unique = new Set(all.flatMap(o => o.tags));
    const text = JSON.stringify({ sums, all: copy(all).slice(0, 500) });
    const back = JSON.parse(text, (k, v) => typeof v === "number" ? v + 1 : v);
    return Math.round(sums[0][1]) + sorted[3].id + unique.size + text.length + back.all.length;
  }

  // Text with marks to HTML, with expressions of all kinds.
  function text() {
    let from = "";
    for (let i = 0; i < 90; i++) from += `## ${word()} ${i}\n\nUn *${word()}* con **${word()}**, \`${word()}\` y [${word()}](https://example.org/${word()}?q=${i}).\n\n- ${word()}\n- ${word()}\n\n`;
    const block = /^(#{1,6}) +([^\n]+)\n|^((?:- [^\n]*\n)+)|^([^\n]+(?:\n[^\n]+)*)|^\n+/;
    const inline = s => s.replace(/`([^`]+)`/g, "<code>$1</code>").replace(/\*\*(.+?)\*\*/g, "<strong>$1</strong>").replace(/\*(\S[^*]*)\*/g, "<em>$1</em>").replace(/\[([^\]]+)\]\((\S+?)\)/g, (_, t, u) => `<a href="${encodeURI(u)}">${t.toUpperCase()}</a>`);
    const out = [];
    let rest = from, m;
    while (rest && (m = block.exec(rest))) {
      rest = rest.substring(m[0].length);
      if (m[1]) out.push(`<h${m[1].length}>${inline(m[2])}</h${m[1].length}>`);
      else if (m[3]) out.push("<ul>" + m[3].trim().split("\n").map(l => `<li>${inline(l.slice(2))}</li>`).join("") + "</ul>");
      else if (m[4]) out.push(`<p>${inline(m[4])}</p>`);
    }
    text.html = out.join("\n");
    const parts = [...text.html.matchAll(/<(\w+)(?:\s+(\w+)="([^"]*)")?>/g)];
    return text.html.length + parts.length + text.html.split(/\s+/).filter(s => s.includes("href") || s.endsWith(">")).length;
  }

  // Many objects that come and go in a tree, and a big one that stays.
  class Node { constructor(key, value) { this.key = key; this.value = value; this.left = this.right = null; } }
  class Tree {
    #size = 0;
    root = null;
    get size() { return this.#size; }
    add(key, value) {
      if (!this.root) { this.root = new Node(key, value); this.#size++; return; }
      let n = this.root;
      for (;;) {
        if (key === n.key) { n.value = value; return; }
        const side = key < n.key ? "left" : "right";
        if (n[side] === null) { n[side] = new Node(key, value); this.#size++; return; }
        n = n[side];
      }
    }
    *walk(n = this.root) { if (n) { yield* this.walk(n.left); yield n; yield* this.walk(n.right); } }
    smallest() { let n = this.root, up = null; while (n.left) { up = n; n = n.left; } if (up) up.left = n.right; else this.root = n.right; this.#size--; return n; }
  }
  const load = (depth, tag) => depth === 0 ? { array: [0, 1, 2, 3, 4], string: "hoja " + tag } : { left: load(depth - 1, tag), right: load(depth - 1, tag) };
  function objects() {
    const tree = new Tree;
    let sum = 0;
    for (let i = 0; i < 900; i++) tree.add(any(1e6), load(3, i));
    for (let i = 0; i < 1500; i++) { tree.add(any(1e6), load(3, i)); tree.smallest(); }
    let shown = 0;
    for (const n of tree.walk()) { sum = sum + n.key | 0; if (++shown > 300) break; }
    const add = (a, b) => ({ x: a.x + b.x, y: a.y + b.y, z: a.z + b.z }), by = (a, k) => ({ x: a.x * k, y: a.y * k, z: a.z * k });
    let p = { x: 0, y: 0, z: 0 };
    for (let i = 0; i < 6000; i++) p = add(by(p, .5), { x: i % 3, y: Math.sqrt(i), z: Math.sin(i) });
    return sum + tree.size + Math.round(p.y);
  }

  // State that tells who looks at it when it changes, events and promises.
  function reactive() {
    let active = null;
    const watch = f => { const run = () => { active = run; try { f(); } finally { active = null; } }; run(); };
    const make = o => {
      const heard = new Map;
      return new Proxy(o, {
        get(t, k, r) { if (active) { let s = heard.get(k); if (!s) heard.set(k, s = new Set); s.add(active); } const v = Reflect.get(t, k, r); return typeof v === "object" && v ? make(v) : v; },
        set(t, k, v, r) { const ok = Reflect.set(t, k, v, r); [...heard.get(k) ?? []].forEach(f => f()); return ok; },
      });
    };
    const s = make({ n: 0, list: [1, 2, 3], user: { name: "Ana" } });
    let seen = 0;
    watch(() => { seen += s.n + s.list.length + s.user.name.length; });
    for (let i = 0; i < 1200; i++) s.n = i;
    const on = Object.create(null), emit = (e, ...a) => { for (const f of on[e] || []) f.apply(null, a); };
    (on.go ||= []).push((a, b) => { seen += a + b; }, function () { seen += arguments.length; });
    for (let i = 0; i < 3000; i++) emit("go", i, 1);
    return seen;
  }
  async function later() {
    let n = 0;
    const one = async i => { await null; n += i; return i; };
    for (let i = 0; i < 300; i++) await one(i);
    return n + (await Promise.all(words.map(async w => (await one(1), w.length)))).reduce((a, b) => a + b);
  }
  function numbers() {
    const a = new Uint8Array(4096), f = new Float64Array(512);
    let s = 1;
    for (let k = 0; k < 12; k++) for (let i = 0; i < a.length; i++) { s = (s * 31 + i) & 0xffff; a[i] = s ^ a[(i * 7) & 4095]; }
    for (let i = 0; i < f.length; i++) f[i] = a[i] / 3;
    let bits = 0;
    for (let i = 0; i < 20000; i++) bits = (bits << 5) - bits + a[i & 4095] | 0;
    return bits + Math.floor(f.reduce((x, y) => x + y));
  }
  const all = { language, components, data, text, objects, reactive, numbers };
  return { all, later, html: () => components.html + text.html };
})();
