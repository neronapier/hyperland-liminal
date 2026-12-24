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
    let mut open = || {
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
    turn(3000);
    let before = resident();
    turn(30_000);
    let grown = resident().saturating_sub(before);
    assert!(grown < 16 << 20, "{grown} bytes after 30 000 evaluations");
}
