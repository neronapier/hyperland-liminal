//! Runs scripts from files, with a `print` function: for trying the engine and measuring it.
use lb_js::*;
use std::time::Instant;

fn main() {
    let mut module = false;
    let mut stats = false;
    let mut code = 0;
    let mut engine = Engine::new(Config::default());
    let realm = engine.new_realm();
    engine.enter(realm, |cx| {
        let g = cx.global();
        cx.define_function(g, "print", 1, |cx, args| {
            let mut line = vec![];
            for i in 0..args.len() {
                line.push(cx.to_rust_string(args.get(i))?);
            }
            println!("{}", line.join(" "));
            Ok(Value::UNDEFINED)
        });
    });
    let start = Instant::now();
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "-m" => module = true,
            "-s" => stats = true,
            path => {
                let text = match path.strip_prefix("-e") {
                    Some(t) => t.to_string(),
                    None => match std::fs::read_to_string(path) {
                        Ok(t) => t,
                        Err(e) => {
                            eprintln!("{path}: {e}");
                            std::process::exit(2);
                        }
                    },
                };
                engine.enter(realm, |cx| {
                    let r = if module {
                        cx.compile_module(&text, path)
                            .and_then(|m| cx.evaluate_module(m))
                            .map(Value::from)
                    } else {
                        cx.eval_script(&text, path, 1)
                    };
                    let r = match r {
                        Ok(v) => cx.run_jobs().map(|_| v).map_err(Error::Fatal),
                        Err(e) => Err(e),
                    };
                    let e = match r {
                        Ok(v) => match cx.promise_state(v) {
                            Some(PromiseState::Rejected(e)) if module => e,
                            _ => return,
                        },
                        Err(Error::Throw(e)) => e,
                        Err(e) => {
                            eprintln!("{e:?}");
                            code = 1;
                            return;
                        }
                    };
                    eprintln!("{}", cx.exception_info(e));
                    code = 1;
                });
            }
        }
    }
    if stats {
        let (time, before) = (start.elapsed(), engine.memory_usage());
        engine.collect_garbage();
        let after = engine.memory_usage();
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let rss = status
            .lines()
            .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS"))
            .flat_map(|l| l.split_whitespace().nth(1))
            .map(|n| n.parse::<usize>().unwrap_or(0) / 1024)
            .collect::<Vec<_>>();
        eprintln!(
            "{:.1} ms, {} KB ({} at the end), {} objects, {} strings, {} collections, longest pause {:.1} ms, {} MB of memory at most",
            time.as_secs_f64() * 1e3,
            after.bytes / 1024,
            before.bytes / 1024,
            after.objects,
            after.strings,
            before.collections,
            before.longest_pause.as_secs_f64() * 1e3,
            rss.first().unwrap_or(&0),
        );
    }
    std::process::exit(code);
}
