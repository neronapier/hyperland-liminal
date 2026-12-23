//! Collects the texts that the program translates, `tr("…")`. An installed system does not have the source code, and
//! without them `liminal i18n` would take their translations for leftovers.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo::rerun-if-changed=src");
    let mut texts = vec![];
    collect(Path::new("src"), &mut texts);
    texts.sort();
    texts.dedup();
    let out = Path::new(&env::var_os("OUT_DIR").expect("OUT_DIR")).join("texts.rs");
    fs::write(out, format!("&[\n{}]\n", texts.concat())).expect("texts.rs");
}

/// They are copied as they are written, quotes and escapes included: the compiler reads them again.
fn collect(dir: &Path, texts: &mut Vec<String>) {
    for path in fs::read_dir(dir).expect("src").map(|e| e.expect("src").path()) {
        if path.is_dir() {
            collect(&path, texts);
        } else if path.extension().is_some_and(|x| x == "rs") {
            let code = fs::read_to_string(&path).expect("src");
            for (at, call) in code.match_indices("tr(") {
                // Not `Translation.tr(`, nor another function that ends the same.
                if code[..at].ends_with(|c: char| c.is_alphanumeric() || "_.".contains(c)) {
                    continue;
                }
                let Some(text) = code[at + call.len()..].trim_start().strip_prefix('"') else { continue };
                let mut escaped = false;
                let end = text.find(|c| {
                    let end = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    end
                });
                texts.extend(end.map(|end| format!("\"{}\",\n", &text[..end])));
            }
        }
    }
}
