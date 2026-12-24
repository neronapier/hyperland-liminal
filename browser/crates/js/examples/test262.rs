//! Runs the public conformance tests of ECMAScript over the engine:
//!
//! ```text
//! cargo run --release -p lb-js --example test262 -- [options] [folder…]
//!   --root DIR    where test262 is (tests/externas/test262)
//!   --jobs N      processes at once (4)
//!   --list FILE   compares with a list of known failures: only what changes is an error
//!   --write FILE  writes that list; a folder where everything fails is one line that ends in `/`
//!   -v            says why each test fails
//! ```
//!
//! Each worker is another process: a test that takes one down only counts as a failure of its own.
use lb_js::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// For each run of a test. The engine enforces both.
const TIME: Duration = Duration::from_secs(10);
const MEMORY: usize = 512 << 20;

fn main() {
    let mut root = PathBuf::from("tests/externas/test262");
    let (mut jobs, mut verbose, mut worker) = (4, false, false);
    let (mut list, mut write) = (None, None);
    let mut folders = vec![];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--root" => root = args.next().unwrap_or_default().into(),
            "--jobs" => jobs = args.next().and_then(|n| n.parse().ok()).unwrap_or(4),
            "--list" => list = args.next(),
            "--write" => write = args.next(),
            "--worker" => worker = true,
            "-v" => verbose = true,
            _ => folders.push(a),
        }
    }
    if worker {
        return work(&root);
    }
    if folders.is_empty() {
        folders = ["annexB", "built-ins", "harness", "language", "staging"]
            .map(String::from)
            .to_vec();
    }
    let mut tests = vec![];
    for f in &folders {
        find(&root.join("test"), Path::new(f), &mut tests);
    }
    tests.sort();
    if tests.is_empty() {
        eprintln!("no tests in {}: see tests/README.md", root.display());
        std::process::exit(2);
    }
    let failures = run_all(&root, &tests, jobs);
    let mut groups: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for t in &tests {
        let mut parts = t.split('/');
        let (a, b) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let b = if parts.next().is_some() { b } else { "" };
        for g in [String::from("total"), a.into(), format!("{a}/{b}")] {
            let g = groups.entry(g).or_default();
            g.0 += !failures.contains_key(t) as usize;
            g.1 += 1;
        }
    }
    if verbose {
        for (t, why) in &failures {
            println!("{t}: {why}");
        }
    }
    for (g, (ok, all)) in &groups {
        println!(
            "{:6.2} % {ok:6} / {all:<6} {g}",
            *ok as f64 * 100.0 / *all as f64
        );
    }
    if let Some(f) = write {
        let good: BTreeSet<&str> = tests
            .iter()
            .filter(|t| !failures.contains_key(*t))
            .flat_map(|t| above(t))
            .collect();
        let lines: BTreeSet<&str> = failures
            .keys()
            .map(|t| above(t).find(|f| !good.contains(f)).unwrap_or(t))
            .collect();
        let text: String = lines.iter().map(|t| format!("{t}\n")).collect();
        if let Err(e) = std::fs::write(&f, text) {
            eprintln!("{f}: {e}");
            std::process::exit(2);
        }
    }
    if let Some(f) = list {
        let known = std::fs::read_to_string(&f).unwrap_or_default();
        let known: BTreeSet<&str> = known.lines().collect();
        let is_known = |t: &str| known.contains(t) || above(t).any(|f| known.contains(f));
        let new: Vec<_> = failures.keys().filter(|t| !is_known(t)).collect();
        let fixed = tests
            .iter()
            .filter(|t| is_known(t) && !failures.contains_key(*t))
            .count();
        println!("{} new failures, {fixed} fixed", new.len());
        for t in &new {
            println!("NEW {t}: {}", failures[*t]);
        }
        if !new.is_empty() {
            std::process::exit(1);
        }
    }
}

/// The folders of a test, from the outermost.
fn above(test: &str) -> impl Iterator<Item = &str> {
    test.match_indices('/').map(|(i, _)| &test[..=i])
}
fn find(base: &Path, rel: &Path, out: &mut Vec<String>) {
    let full = base.join(rel);
    if full.is_dir() {
        for e in std::fs::read_dir(full).into_iter().flatten().flatten() {
            find(base, &rel.join(e.file_name()), out);
        }
        return;
    }
    let s = rel.to_string_lossy();
    if s.ends_with(".js") && !s.contains("_FIXTURE") && full.is_file() {
        out.push(s.into_owned());
    }
}

fn run_all(root: &Path, tests: &[String], jobs: usize) -> BTreeMap<String, String> {
    let queue = Arc::new(Mutex::new(tests.iter().rev().cloned().collect::<Vec<_>>()));
    let failures = Arc::new(Mutex::new(BTreeMap::new()));
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| {
                while !queue.lock().expect("queue").is_empty() {
                    if let Err(e) = feed(root, &queue, &failures) {
                        eprintln!("worker: {e}");
                        return;
                    }
                }
            });
        }
    });
    let failures = failures.lock().expect("failures");
    failures.clone()
}
/// Feeds a worker until there are no tests or it dies.
fn feed(
    root: &Path,
    queue: &Mutex<Vec<String>>,
    failures: &Mutex<BTreeMap<String, String>>,
) -> std::io::Result<()> {
    let mut child = Command::new(std::env::current_exe()?)
        .args(["--worker", "--root"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Ok(());
    };
    let (send, receive) = channel();
    std::thread::spawn(move || {
        for l in BufReader::new(output).lines().map_while(Result::ok) {
            if send.send(l).is_err() {
                break;
            }
        }
    });
    loop {
        let Some(test) = queue.lock().expect("queue").pop() else {
            break;
        };
        let sent = writeln!(input, "{test}").and_then(|_| input.flush());
        let answer = if sent.is_err() {
            Err(RecvTimeoutError::Disconnected)
        } else {
            receive.recv_timeout(TIME * 4)
        };
        let why = match answer {
            Ok(l) if l == "ok" => continue,
            Ok(l) => l,
            Err(RecvTimeoutError::Timeout) => "HANG".into(),
            Err(RecvTimeoutError::Disconnected) => "CRASH".into(),
        };
        let gone = why == "HANG" || why == "CRASH";
        failures.lock().expect("failures").insert(test, why);
        if gone {
            break;
        }
    }
    drop(input);
    let _ = child.kill();
    child.wait().map(|_| ())
}

// --- One worker.
fn work(root: &Path) {
    let mut harness = HashMap::new();
    for t in std::io::stdin().lines().map_while(Result::ok) {
        let r = test(root, &t, &mut harness);
        let line = r.map_or_else(|e| e.replace('\n', " "), |_| "ok".into());
        // What scripts print goes nowhere, so this is the only output.
        println!("{line}");
    }
}

#[derive(Default)]
struct Meta {
    flags: Vec<String>,
    includes: Vec<String>,
    /// Phase and type of the error that has to happen.
    negative: Option<(String, String)>,
}
/// The header is YAML, of which the tests use very little.
fn meta(text: &str) -> Meta {
    let mut m = Meta::default();
    let Some(y) = text
        .split_once("/*---")
        .and_then(|t| t.1.split_once("---*/"))
    else {
        return m;
    };
    let mut key = String::new();
    let (mut phase, mut kind) = (String::new(), String::new());
    for l in y.0.split(['\n', '\r']) {
        let t = l.trim();
        let mut items: Vec<String> = vec![];
        if !l.starts_with([' ', '\t', '-']) && !t.is_empty() {
            let (k, v) = t.split_once(':').unwrap_or((t, ""));
            key = k.into();
            let v = v.trim().trim_start_matches('[').trim_end_matches(']');
            items = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else if let Some(i) = t.strip_prefix("- ") {
            items = vec![i.trim().into()];
        } else if key == "negative" {
            match t.split_once(':') {
                Some(("phase", v)) => phase = v.trim().into(),
                Some(("type", v)) => kind = v.trim().into(),
                _ => {}
            }
        }
        match key.as_str() {
            "flags" => m.flags.extend(items),
            "includes" => m.includes.extend(items),
            _ => {}
        }
    }
    if !kind.is_empty() {
        m.negative = Some((phase, kind));
    }
    m
}

fn test(root: &Path, name: &str, harness: &mut HashMap<String, String>) -> Result<(), String> {
    let path = root.join("test").join(name);
    let text = std::fs::read(&path).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&text).into_owned();
    let m = meta(&text);
    let has = |f: &str| m.flags.iter().any(|x| x == f);
    let mut before = String::new();
    if !has("raw") {
        let mut files = vec!["assert.js", "sta.js"];
        if has("async") {
            files.push("doneprintHandle.js");
        }
        files.extend(m.includes.iter().map(String::as_str));
        for f in files {
            let t = harness.entry(f.into()).or_insert_with(|| {
                std::fs::read_to_string(root.join("harness").join(f)).unwrap_or_default()
            });
            before.push_str(t);
            before.push('\n');
        }
    }
    let run = |strict: bool| {
        let text = if strict {
            format!("\"use strict\";\n{text}")
        } else {
            text.clone()
        };
        let r = one(&path, &before, &text, &m, has("module"), has("async"));
        r.map_err(|e| if strict { format!("(strict) {e}") } else { e })
    };
    if has("onlyStrict") {
        return run(true);
    }
    run(false)?;
    if !(has("noStrict") || has("raw") || has("module")) {
        run(true)?;
    }
    Ok(())
}

type Imports = Rc<RefCell<Vec<DynamicImport>>>;
struct Host(Imports);
impl Hooks for Host {
    fn import_dynamic(&self, _: &mut Cx, import: DynamicImport) {
        self.0.borrow_mut().push(import);
    }
}
thread_local! {
    static PRINTED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

fn one(
    path: &Path,
    before: &str,
    text: &str,
    m: &Meta,
    module: bool,
    wait: bool,
) -> Result<(), String> {
    PRINTED.with(|p| p.borrow_mut().clear());
    let mut engine = Engine::new(Config {
        memory_limit: MEMORY,
        ..Default::default()
    });
    let imports = Imports::default();
    engine.set_hooks(Host(imports.clone()));
    let realm = engine.new_realm();
    engine.set_time_limit(Some(TIME));
    let name = path.to_string_lossy();
    engine.enter(realm, |cx| {
        install(cx);
        if let Err(e) = cx.eval_script(before, "harness", 1) {
            return Err(format!("HARNESS {}", show(cx, e)));
        }
        let mut loaded = HashMap::new();
        let mut phase = "parse";
        let mut r = if module {
            // Its dependencies are part of the resolution.
            cx.compile_module(text, &name).and_then(|id| {
                phase = "resolution";
                loaded.insert((path.to_path_buf(), String::new()), id);
                load_rest(cx, id, &mut loaded)?;
                let p = cx.evaluate_module(id)?;
                phase = "runtime";
                Ok(Some(p))
            })
        } else {
            let r = cx.eval_script(text, &name, 1);
            // Early errors have no frames of the script that failed.
            phase = "";
            r.map(|_| None)
        };
        loop {
            if let Err(f) = cx.run_jobs() {
                return Err(format!("{f:?}"));
            }
            let Some(i) = imports.borrow_mut().pop() else {
                break;
            };
            let from = PathBuf::from(&i.referrer);
            let id = load(cx, &from, &i.request, &mut loaded);
            cx.finish_import(&i, id);
        }
        if let Ok(Some(p)) = r
            && let Some(PromiseState::Rejected(e)) = cx.promise_state(p)
        {
            r = Err(Error::Throw(e));
        }
        match (&m.negative, r) {
            (None, Ok(_)) => {}
            (None, Err(e)) => return Err(show(cx, e)),
            (Some((p, k)), Ok(_)) => return Err(format!("expected {k} ({p})")),
            (Some((p, k)), Err(Error::Throw(e))) => {
                let info = cx.exception_info(e);
                if info.name != *k {
                    return Err(format!("expected {k} ({p}), got {info}"));
                }
                if module && (p == "runtime") != (phase == "runtime") {
                    return Err(format!("{k} in the phase {phase} instead of {p}"));
                }
                return Ok(());
            }
            (Some(_), Err(e)) => return Err(show(cx, e)),
        }
        if wait {
            return PRINTED.with(|p| {
                let p = p.borrow();
                match p.iter().find(|l| l.starts_with("Test262:")) {
                    Some(l) if l == "Test262:AsyncTestComplete" => Ok(()),
                    Some(l) => Err(l.clone()),
                    None => Err("the asynchronous test did not finish".into()),
                }
            });
        }
        Ok(())
    })
}
fn show(cx: &mut Cx, e: Error) -> String {
    match e {
        Error::Throw(e) => cx.exception_info(e).to_string(),
        e => format!("{e:?}"),
    }
}
type Loaded = HashMap<(PathBuf, String), ModuleId>;
fn load(cx: &mut Cx, from: &Path, r: &ModuleRequest, loaded: &mut Loaded) -> JsResult<ModuleId> {
    let path = from
        .parent()
        .unwrap_or(from)
        .join(r.specifier.trim_start_matches("./"));
    let kind = r
        .attributes
        .iter()
        .find(|a| a.0 == "type")
        .map(|a| a.1.clone())
        .unwrap_or_default();
    if let Some(&m) = loaded.get(&(path.clone(), kind.clone())) {
        return Ok(m);
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return Err(cx.type_error(format!("Cannot find module '{}'", r.specifier)));
    };
    let text = String::from_utf8_lossy(&bytes);
    let name = path.to_string_lossy().into_owned();
    let id = match kind.as_str() {
        "" => cx.compile_module(&text, &name)?,
        "json" => {
            let v = cx.parse_json(&text)?;
            cx.new_value_module(&name, &[("default", v)])
        }
        "text" => {
            let v = cx.string(&text).into();
            cx.new_value_module(&name, &[("default", v)])
        }
        _ => return Err(cx.type_error(format!("Unknown type of module '{kind}'"))),
    };
    loaded.insert((path, kind), id);
    load_rest(cx, id, loaded)?;
    Ok(id)
}
fn load_rest(cx: &mut Cx, id: ModuleId, loaded: &mut Loaded) -> JsResult<()> {
    let from = PathBuf::from(cx.module_name(id));
    for (i, r) in cx.module_requests(id).into_iter().enumerate() {
        let to = load(cx, &from, &r, loaded)?;
        cx.link_module(id, i, to);
    }
    Ok(())
}

/// `print` and `$262`. There are no agents: they need threads that share memory, and the engine has none.
fn install(cx: &mut Cx) -> Object {
    let g = cx.global();
    cx.define_function(g, "print", 1, |cx, a| {
        let t = cx.to_rust_string(a.get(0))?;
        PRINTED.with(|p| p.borrow_mut().push(t));
        Ok(Value::UNDEFINED)
    });
    let o = cx.new_object();
    cx.define_value(o, "global", g);
    cx.define_function(o, "createRealm", 0, |cx, _| {
        let r = cx.create_realm();
        Ok(cx.in_realm(r, install).into())
    });
    cx.define_function(o, "evalScript", 1, |cx, a| {
        // The script runs in the realm of its `$262`.
        let t = cx.to_rust_string(a.get(0))?;
        cx.eval_script(&t, "evalScript", 1)
    });
    cx.define_function(o, "detachArrayBuffer", 1, |cx, a| {
        if let Some(b) = a.get(0).as_object() {
            cx.detach_buffer(b);
        }
        Ok(Value::NULL)
    });
    cx.define_function(o, "gc", 0, |cx, _| {
        cx.collect_soon();
        Ok(Value::UNDEFINED)
    });
    let all = cx.define_class(ClassSpec::new("HTMLAllCollection").looks_undefined());
    let all = cx.new_host(all, All);
    cx.define_value(o, "IsHTMLDDA", all);
    cx.define_value(g, "$262", o);
    o
}
struct All;
impl HostData for All {}
