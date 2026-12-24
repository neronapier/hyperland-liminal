//! The collector works in pieces while scripts change everything: nothing alive may be lost.
use lb_js::*;
use std::time::Duration;

/// `slots` hold objects that go from one to another, and the only way to some of them is through others. The same is
/// written down with numbers, which the collector cannot break.
const START: &str = "
    const N = 64, slots = Array(N).fill(null), ids = new Int32Array(N).fill(-1), nexts = new Int32Array(N).fill(-1);
    const weak = new WeakMap, big = [];
    let made = 0, x = SEED;
    const any = n => { x = Math.imul(x, 1103515245) + 12345 | 0; return (x >>> 8) % n };
    const text = id => 'n' + id + '-'.repeat(id % 40);
    const make = () => { const id = made++;
        const o = id % 3 ? { id, s: text(id), next: null } : Object.assign(Object.create({ id }), { s: text(id), next: null });
        o['p' + id % 50] = [id, { id }]; weak.set(o, { id }); return o };
    const change = () => { const i = any(N), j = any(N); switch (any(7)) {
        case 0: case 1: { const o = make(); slots[i] = o; ids[i] = o.id; nexts[i] = -1; break }
        case 2: { const o = slots[i]; if (o) { o.next = make(); nexts[i] = o.next.id; for (let k = 0; k < N; k++) if (slots[k] === o) nexts[k] = nexts[i] } break }
        case 3: [slots[i], slots[j]] = [slots[j], slots[i]]; [ids[i], ids[j]] = [ids[j], ids[i]]; [nexts[i], nexts[j]] = [nexts[j], nexts[i]]; break;
        case 4: if (slots[i]?.next) { const n = slots[i].next; slots[j] = n; ids[j] = n.id; nexts[j] = -1; if (n.next) nexts[j] = n.next.id } break;
        case 5: slots[i] = null; ids[i] = nexts[i] = -1; break;
        case 6: if (any(4)) big.push({ s: text(any(99)) }); else big.splice(any(big.length + 1), any(400));
    } };
    const right = (o, id) => o.id === id && o.s === text(id) && o['p' + id % 50][1].id === id && weak.get(o).id === id;
    const check = () => { for (let i = 0; i < N; i++) {
        const o = slots[i]; if (!o) { if (ids[i] !== -1) return 'empty ' + i; continue }
        if (!right(o, ids[i])) return 'slot ' + i;
        if (nexts[i] === -1 ? o.next : !right(o.next, nexts[i])) return 'next ' + i;
    } return big.every(b => b.s[0] === 'n') ? 'fine' : 'big' };
";

#[test]
fn nothing_alive_is_lost_between_pieces() {
    for seed in 1..=6 {
        let mut engine = Engine::new(Config::default());
        let realm = engine.new_realm();
        let start = START.replace("SEED", &seed.to_string());
        engine.enter(realm, |cx| {
            assert!(cx.eval_script(&start, "start", 1).is_ok());
        });
        let mut cycles = 0;
        for turn in 0..1500 {
            let said = engine.enter(realm, |cx| {
                let v = cx.eval_script("for (let i = any(60); i--;) change(); check()", "turn", 1);
                v.and_then(|v| cx.to_rust_string(v)).ok()
            });
            assert_eq!(said.as_deref(), Some("fine"), "seed {seed}, turn {turn}");
            for _ in 0..turn % 9 {
                cycles += engine.collect_some_garbage(Duration::ZERO) as u32;
            }
        }
        assert!(cycles > 20, "{cycles} collections");
    }
}

/// What a page has freed goes back, and the report says where the rest is.
#[test]
fn memory_goes_down_when_the_objects_go() {
    let mut engine = Engine::new(Config::default());
    let realm = engine.new_realm();
    let total = |e: &mut Engine| -> usize { e.memory_report().iter().map(|p| p.bytes).sum() };
    let before = total(&mut engine);
    let run = |e: &mut Engine, code: &str| e.enter(realm, |cx| assert!(cx.eval(code).is_ok()));
    run(
        &mut engine,
        "var a = Array.from({ length: 2e5 }, (_, i) => ({ i, s: 'x' + i }))",
    );
    let full = total(&mut engine);
    assert!(full > before + (20 << 20), "{before} {full}");
    run(&mut engine, "a = null");
    let after = total(&mut engine);
    assert!(after < before + (1 << 20), "{before} {full} {after}");
}
