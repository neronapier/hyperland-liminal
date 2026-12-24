//! Scripts of somebody who wants to bring the browser down: none may crash it, hang it or take all the memory.
//! Each ends with an ordinary exception or is stopped by the host, and the engine goes on working after it.
use lb_js::*;
use std::time::{Duration, Instant};

const MEMORY: usize = 64 << 20;

/// What came out: the name of the exception, `ok` or why the host stopped it.
fn run(script: &str) -> String {
    let mut engine = Engine::new(Config {
        memory_limit: MEMORY,
        ..Config::default()
    });
    let realm = engine.new_realm();
    engine.set_time_limit(Some(Duration::from_secs(3)));
    let start = Instant::now();
    let out = engine.enter(realm, |cx| {
        let r = cx.eval_script(script, "hostile.js", 1);
        let r = r.and_then(|_| cx.run_jobs().map_err(Error::Fatal));
        match r {
            Ok(()) => "ok".to_string(),
            Err(Error::Throw(e)) => {
                let text = cx.to_rust_string(e).unwrap_or_default();
                text.split(':').next().unwrap_or_default().to_string()
            }
            Err(Error::Fatal(f)) => format!("{f:?}"),
        }
    });
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}: {}",
        start.elapsed(),
        &script[..script.len().min(80)]
    );
    let used = engine.memory_usage().bytes;
    assert!(
        used < MEMORY * 2,
        "{used} bytes: {}",
        &script[..script.len().min(80)]
    );
    engine.set_time_limit(None);
    // What a page keeps in its globals stays there; if it has filled everything, there may be no room for more.
    if used < MEMORY / 2 {
        engine.enter(realm, |cx| {
            assert!(cx.eval("[1, 2].map(x => x * 2).join()").is_ok())
        });
    }
    out
}
/// A thread with room for the stack that scripts may use, in builds without optimisations too.
fn all(cases: Vec<(String, &'static [&'static str])>) {
    let t = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            for (script, wanted) in cases {
                let got = run(&script);
                assert!(
                    wanted.contains(&got.as_str()),
                    "{got} instead of {wanted:?}: {}",
                    &script[..script.len().min(120)]
                );
            }
        });
    assert!(t.is_ok_and(|t| t.join().is_ok()));
}
const ANY: &[&str] = &["SyntaxError", "RangeError"];
const LIMIT: &[&str] = &["RangeError", "OutOfMemory", "Interrupted"];

#[test]
fn nested_source() {
    let n = 200_000;
    let mut v = vec![];
    for (open, middle, close) in [
        ("(", "1", ")"),
        ("[", "", "]"),
        ("({a:", "1", "})"),
        ("{", "", "}"),
        ("function f(){", "", "}"),
        ("(()=>{", "", "})"),
        ("x=>", "1", ""),
        ("!", "1", ""),
        ("-+", "1", ""),
        ("1+(", "1", ")"),
        ("`${", "1", "}`"),
        ("if(1)", ";", ""),
        ("a:", ";", ""),
        ("class A extends (", "B", "){}"),
        ("new ", "A", ""),
        ("[", "a", "]=1"),
        ("async()=>await ", "1", ""),
        ("1?", "1", ":1"),
        ("a=", "1", ""),
        ("2**", "1", ""),
        ("for(;;)", ";", ""),
        ("do ", ";", " while(0)"),
        ("try{", "", "}finally{}"),
        ("switch(1){case ", "1", ":}"),
    ] {
        v.push((
            [open.repeat(n), middle.into(), close.repeat(n)].concat(),
            ANY,
        ));
        v.push((open.repeat(n), ANY));
    }
    // The JavaScript is short; what is deep is the regular expression.
    for s in ["(", "(?:", "(?=", "[", "(?<=", "(a|"] {
        v.push((format!("new RegExp('{s}'.repeat(1e5))"), ANY));
    }
    v.push((
        "new RegExp('('.repeat(1e5) + ')'.repeat(1e5)).exec('a')".into(),
        &["SyntaxError", "RangeError", "ok"],
    ));
    v.push(("JSON.parse('['.repeat(1e6))".into(), ANY));
    v.push((
        "JSON.parse('['.repeat(1e6) + ']'.repeat(1e6))".into(),
        &["RangeError", "SyntaxError", "ok"],
    ));
    all(v);
}
#[test]
fn long_source() {
    // Long without being deep: these are proper programs, or say that they are too big.
    let n = 50_000;
    let fine: &[&str] = &["ok", "RangeError", "SyntaxError"];
    all(vec![
        (format!("1{}", "+1".repeat(n)), fine),
        (
            format!("var a={{}}; a{}", ".a".repeat(n)),
            &["TypeError", "RangeError", "SyntaxError"],
        ),
        (format!("var a=1; {}", "a;".repeat(n)), fine),
        (format!("1{}", ",1".repeat(n)), fine),
        (format!("1{}", "&&1".repeat(n)), fine),
        (format!("[{}]", "1,".repeat(n)), fine),
        (
            format!(
                "({{{}}})",
                (0..n).map(|i| format!("a{i}:{i},")).collect::<String>()
            ),
            fine,
        ),
        ((0..n).map(|i| format!("let v{i}={i};")).collect(), fine),
        (
            format!(
                "(function(){{{}}})()",
                (0..n).map(|i| format!("let v{i}={i};")).collect::<String>()
            ),
            fine,
        ),
        (
            format!("f(){}", "()".repeat(n)),
            &["ReferenceError", "RangeError", "SyntaxError"],
        ),
        (format!("if(0);{}", "else if(0);".repeat(n)), fine),
    ]);
}
#[test]
fn recursion() {
    let v = [
        "function f(){ f() } f()",
        "function f(){ return 1 + f() } f()",
        "var f = () => [1].map(f); f()",
        "var o = { get a(){ return this.a } }; o.a",
        "var o = { toString(){ return '' + this } }; '' + o",
        "var p = new Proxy({}, { get(t, k, r){ return r[k] } }); p.a",
        "var p = {}; for (let i = 0; i < 1e5; i++) p = new Proxy(p, {}); p.a; throw RangeError()",
        "class A { constructor(){ new A } } new A",
        "function f(){ new f } f()",
        "function f(){ eval('f()') } f()",
        "function* g(){ yield* g() } g().next()",
        "'a'.replace(/a/, function f(){ return 'a'.replace(/a/, f) })",
        "var a = []; for (let i = 0; i < 1e5; i++) a = [a]; JSON.stringify(a)",
        "var a = []; for (let i = 0; i < 1e5; i++) a = [a]; a.flat(Infinity); String(a)",
        "var f = function(){}; for (let i = 0; i < 1e5; i++) f = f.bind(); f(); throw RangeError()",
        "var s = 'x'; for (let i = 0; i < 3e5; i++) s = 'a' + s + 'b'; s.length; s.charCodeAt(5); throw RangeError()",
        "[3, 2, 1].sort(function f(a, b){ return [2, 1].sort(f) })",
        "var o = { [Symbol.toPrimitive](){ return +this } }; +o",
        "var o = {}; o.then = function(r){ r(o) }; (async () => { await o })(); throw RangeError()",
    ];
    all(v
        .iter()
        .map(|s| (s.to_string(), &["RangeError", "InternalError"][..]))
        .collect());
}
#[test]
fn memory() {
    let v = [
        "var a = []; for (;;) a.push(1)",
        "var a = []; for (;;) a.push({})",
        "var a = []; for (;;) a = [a, a]",
        "var s = 'abc'; for (;;) s += s",
        "var s = 'abc', l = []; for (let i = 0;; i++) l.push(s.repeat(1000) + i)",
        "'x'.repeat(2 ** 29)",
        "'x'.padStart(2 ** 30)",
        "'abc'.replaceAll('', 'x'.repeat(1e6)).replaceAll('x', 'x'.repeat(1e6))",
        "new Array(2 ** 32 - 1).fill(0)",
        "Array(1e9).join('xx')",
        "Array.from({ length: 2 ** 40 })",
        "[].concat(...Array(1000).fill(Array(1e6).fill(1)))",
        "new ArrayBuffer(2 ** 40)",
        "var l = []; for (;;) l.push(new Uint8Array(1e6))",
        "var m = new Map; for (let i = 0;; i++) m.set(i, i)",
        "var o = {}; for (let i = 0;; i++) o['k' + i] = i",
        "var f = () => 1; for (;;) { let g = f; f = () => g }",
        "2n ** (2n ** 40n)",
        "var b = 3n; for (;;) b *= b",
        "1n << (1n << 40n)",
        "JSON.stringify(Array(1e5).fill(Array(1e5).fill(1)))",
        "for (;;) Symbol.for('' + Math.random())",
        "var l = []; for (;;) l.push(Promise.resolve())",
        "(function f(){ Promise.resolve().then(f); Promise.resolve().then(f) })()",
        "String.fromCharCode(...Array(1e8).fill(65))",
        "var a = []; a[4294967294] = 1; a.reverse(); for (;;);",
        "for (let i = 0;; i++) eval('var v' + i + ' = ' + i)",
        "for (let i = 0;; i++) new RegExp('a' + i)",
        "new Intl.NumberFormat('en', { minimumFractionDigits: 100 }).format(1); for (let b = 3n;; b *= b) b.toLocaleString()",
        "for (let s = 'a b';; s += s) new Intl.Segmenter('en', { granularity: 'word' }).segment(s)",
    ];
    all(v.iter().map(|s| (s.to_string(), LIMIT)).collect());
}
#[test]
fn time() {
    let v = [
        "for (;;);",
        "for (;;) { try { throw 1 } catch { continue } finally { continue } }",
        "/^(a+)+$/.test('a'.repeat(40) + '!'); for (;;);",
        "/(x+x+)+y/.test('x'.repeat(60)); for (;;);",
        "/(.*)*\\1b/.test('a'.repeat(5000)); for (;;);",
        "[].indexOf.call({ length: 2 ** 53 - 1 }, 1)",
        "[].includes.call({ length: 2 ** 53 - 1 }, 1)",
        "Array.prototype.sort.call({ length: 2 ** 32, get 0(){ return 1 } }); for (;;);",
        "var a = Array(3e5).fill(0).map((_, i) => i % 7); for (;;) a.sort((x, y) => Math.random() - 0.5)",
        "for (;;) 'a'.repeat(1e6).split('')",
        "var p = Promise.resolve(); (function f(){ p.then(f) })()",
        "(async () => { for (;;) await 0 })()",
        "function* g(){ for (;;) yield 1 } for (const x of g());",
        "function* g(){ for (;;) yield 1 } [...g()]",
        "function* g(){ for (;;) yield 1 } g().filter(x => false).next()",
        "'a'.repeat(3e5).replace(/(?:a|b)*?c/g, ''); for (;;);",
    ];
    all(v.iter().map(|s| (s.to_string(), LIMIT)).collect());
}

/// What a native function does at once has to look at the clock and at the memory as well.
#[test]
fn natives_that_never_end() {
    let v = [
        "Reflect.ownKeys(new Uint8Array(2e8))",
        "for (const k in new Uint8Array(2e8));",
        "new RegExp('(?:[^a]|b)*'.repeat(200) + 'c').test('b'.repeat(1e5))",
        "new RegExp('\\\\p{L}'.repeat(1e6), 'u').test('a')",
        "JSON.parse('['.repeat(3e7))",
        "let m = new Map; for (let i = 0; ; i++) m.set(i, i)",
        "let a = []; a[0] = a; for (;;) a = a.concat(a, [1])",
        "new Array(5e8).concat(new Array(5e8)).length; for (;;);",
        "let s = 'a'.repeat(1e6); for (;;) encodeURIComponent(s)",
        "new Function('a,'.repeat(1e5) + 'b', '')",
    ];
    let bad = &["RangeError", "OutOfMemory", "Interrupted", "SyntaxError"];
    all(v.iter().map(|s| (s.to_string(), &bad[..])).collect());
}
/// Everyday operations whose cost must not grow with the square of the size.
#[test]
fn nothing_is_quadratic() {
    let v = [
        "let a = Array(1e5).fill(1); while (a.length) a.shift();",
        "let a = Array(1e5).fill(1); for (let i = 0; i < 1e5; i++) a.push(a.shift());",
        "let a = Array(1e5).fill(1); for (let i = 0; i < 1e5; i++) a.slice(0, 1);",
        "let m = new Map; for (let i = 0; i < 1e5; i++) m.set(i, i);
         for (let i = 0; i < 1e5; i++) m.delete(m.keys().next().value);",
        "let s = new Set; for (let i = 0; i < 1e5; i++) { s.add(i); s.clear(); }",
        "'a'.repeat(1e6).indexOf('a'.repeat(5e5) + 'b')",
        "JSON.parse('['.repeat(1e5) + ']'.repeat(1e5))",
    ];
    all(v.iter().map(|s| (s.to_string(), &["ok"][..])).collect());
}
/// Found with random code: the error arrives from a function that is inside of other things.
#[test]
fn errors_from_deep_inside() {
    for code in [
        "{ function f(",
        "{ function f() { { ) } }",
        "do function f() { (",
        "if (1) function f(a, a b",
        "{ { class { f() { { ] } } } }",
        "label: { async function* f() { `t${",
    ] {
        assert_eq!(run(code), "SyntaxError", "{code}");
        let made = format!("Function({code:?})");
        assert_eq!(run(&made), "SyntaxError", "{code}");
    }
}
