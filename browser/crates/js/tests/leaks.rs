//! What a page leaves behind when it goes: nothing.
use lb_js::*;

fn resident() -> usize {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: usize = s
        .split(' ')
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    pages * 4096
}
const PAGE: &str = "
    class Node { #kids = []; add(n) { this.#kids.push(n); n.parent = this; return this } get size() { return this.#kids.length } }
    const root = new Node;
    for (let i = 0; i < 200; i++) root.add(new Node().add(new Node));
    globalThis.self_ = globalThis;
    function* walk() { for (let i = 0; i < 9; i++) yield i }
    const it = walk(); it.next();
    new Promise(() => {}).then(() => root);
    (async () => { await new Promise(() => {}); root })();
    const o = { toString() { return `${root.size}` } }; `${o}`;
    eval('var f = () => f; f()'); new Function('a', 'return () => a')(1)();
    [3, 1, 2].sort((a, b) => a - b); /(\\w+)\\s\\1/.exec('a a');
    try { null.x } catch (e) { globalThis.kept = e }
";

#[test]
fn engines_and_collected_code_are_freed() {
    let big = format!(
        "{PAGE}{}",
        "function g(a) { if (a) { return [a, a + 1, { a }] } return g }\n".repeat(500)
    );
    let open = || {
        let mut engine = Engine::new(Config::default());
        let realm = engine.new_realm();
        engine.enter(realm, |cx| {
            assert!(cx.eval_script(&big, "page.js", 1).is_ok());
            assert!(cx.run_jobs().is_ok());
        });
    };
    (0..50).for_each(|_| open());
    let before = resident();
    (0..400).for_each(|_| open());
    let grown = resident().saturating_sub(before);
    assert!(grown < 16 << 20, "{grown} bytes after closing 400 pages");

    // The same without closing: code that nobody can reach any more.
    let mut engine = Engine::new(Config::default());
    let realm = engine.new_realm();
    let mut turn = |n: usize| {
        for i in 0..n {
            engine.enter(realm, |cx| {
                let text =
                    format!("(() => {{ function f(a) {{ return a + {i} }} return f(1) }})()");
                assert!(cx.eval(&text).is_ok());
            });
        }
        engine.collect_garbage();
    };
    // The memory of the process goes up in steps until it settles, and where depends on the C library. A leak never settles.
    let sizes: Vec<usize> = (0..7)
        .map(|_| {
            turn(30_000);
            resident()
        })
        .collect();
    let settled = sizes[1..4].iter().max();
    let grown = sizes[4..]
        .iter()
        .min()
        .zip(settled)
        .map(|(end, start)| end.saturating_sub(*start));
    assert!(
        grown.is_some_and(|g| g < 8 << 20),
        "it goes on growing: {sizes:?}"
    );
}

/// What a finished call leaves in the registers above the top of the stack must not be found by a later collection,
/// when another function has its registers there.
#[test]
fn old_registers_are_not_alive() {
    let mut engine = Engine::new(Config::default());
    let realm = engine.new_realm();
    let n = engine.enter(realm, |cx| {
        let g = cx.global();
        cx.define_function(g, "soon", 0, |cx, _| {
            cx.collect_soon();
            Ok(Value::UNDEFINED)
        });
        // `low` collects with a short stack what `fill` has left above; `high` has registers there and does not write
        // most of them.
        let wide: String = (0..60).map(|i| format!("s('a{i}', n), ")).collect();
        let code = format!(
            "function s(a, n) {{ return (a + '-' + n + '-long enough').toUpperCase(); }}
             function fill(n) {{ return [{wide} 0].length; }}
             function spin() {{ for (let i = 0; i < 50; i++) ; }}
             function low() {{ soon(); spin(); }}
             function high(n) {{ if (n < 0) return [{wide} 0]; soon(); for (let i = 0; i < 50; i++) ; return 1; }}
             let t = 0;
             for (let n = 0; n < 200; n++) {{ fill(n); low(); t += high(n); }}
             t"
        );
        let v = cx.eval_script(&code, "t", 1);
        v.ok().and_then(|v| v.as_number())
    });
    assert_eq!(n, Some(200.0));
}
