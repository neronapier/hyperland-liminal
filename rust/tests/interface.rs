//! What the interface must not do again: it was possible to run orders from the title of a song or a copied address.
use std::{fs, path::Path};

fn each(dir: &Path, f: &mut impl FnMut(&Path, &str)) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            each(&p, f);
        } else if p.extension().is_some_and(|x| x == "qml" || x == "js" || x == "lua") {
            f(&p, &fs::read_to_string(&p).unwrap());
        }
    }
}

#[test]
fn nothing_foreign_is_read_as_code() {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config");
    let mut bad = vec![];
    for dir in ["quickshell", "hypr"] {
        each(&config.join(dir), &mut |p, text| {
            for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
                // In /tmp other accounts can read it, or put theirs first.
                let shared = ["\"/tmp/", "`/tmp/", "'/tmp/", " /tmp/"].iter().any(|t| line.contains(t));
                // Addresses always come from outside: as an argument, "$1", never inside the order.
                let web = line.contains("curl ")
                    && line.contains("'${")
                    && !p.ends_with("ScreenshotAction.qml")
                   ;
                if shared || web || line.contains("Qt.createQmlObject(") {
                    bad.push(format!("{}:{}: {}", p.display(), n + 1, line.trim()));
                }
            }
        });
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let text = |f: &str| fs::read_to_string(config.join("quickshell/ii/modules").join(f)).unwrap();
    for f in ["common/widgets/StyledText.qml", "waffle/looks/WText.qml"] {
        assert!(text(f).contains("textFormat: Text.PlainText"), "{f}");
    }
}
