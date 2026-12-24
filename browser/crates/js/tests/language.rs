//! The language and its library, with small scripts that say what is wrong.
use lb_js::*;
use std::cell::RefCell;
use std::rc::Rc;

fn run(name: &str, script: &str) -> Vec<String> {
    let mut engine = Engine::new(Config::default());
    let realm = engine.new_realm();
    let said = Rc::new(RefCell::new(vec![]));
    let out = said.clone();
    engine.enter(realm, |cx| {
        let print = cx.new_closure("print", 1, move |cx, args| {
            let line = cx.to_rust_string(args.get(0))?;
            out.borrow_mut().push(line);
            Ok(Value::UNDEFINED)
        });
        let g = cx.global();
        cx.define_value(g, "print", print);
        for (name, text) in [("tools.js", include_str!("suite/tools.js")), (name, script)] {
            if let Err(Error::Throw(e)) = cx.eval_script(text, name, 1) {
                said.borrow_mut().push(cx.exception_info(e).to_string());
            }
        }
        assert!(cx.run_jobs().is_ok());
    });
    said.take()
}
fn check(name: &str, script: &str) {
    let said = run(name, script);
    let good = matches!(said.as_slice(), [one] if one.starts_with("done "));
    assert!(good, "{name}:\n{}", said.join("\n"));
}

#[test]
fn language() {
    check("language.js", include_str!("suite/language.js"));
}
#[test]
fn intl() {
    check("intl.js", include_str!("suite/intl.js"));
}
#[test]
fn temporal() {
    check("temporal.js", include_str!("suite/temporal.js"));
}
