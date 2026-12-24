//! Keeps the translation files in step with the texts used by the interface.
use crate::{
    cli::{Args, Command, Opt, flag, opt},
    util::*,
};
use regex::Regex;
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

type Texts = BTreeSet<String>;
type Table = Map<String, Value>;

/// The ones of this program, which `build.rs` collects.
const OWN: &[&str] = include!(concat!(env!("OUT_DIR"), "/texts.rs"));

struct Job {
    dir: PathBuf,
    source: PathBuf,
    yes: bool,
}

const LANG: Opt = opt(&["-l", "--lang"], "<idioma>", "solo este idioma, por ejemplo zh_CN; si no existe, lo crea");
const DIR: Opt = opt(&["-t", "--trans-dir"], "<carpeta>", "archivos de traducción, en lugar de los de la interfaz");
const SOURCE: Opt = opt(&["-s", "--source-dir"], "<carpeta>", "código donde se buscan los textos");
const YES: Opt = flag(&["-y", "--yes"], "no pregunta nada");

pub const COMMANDS: &[Command] = &[
    Command {
        name: "i18n status",
        about: "Cuántos textos tiene cada traducción",
        options: &[DIR, SOURCE],
        run: |a| Job::new(&a, true)?.status(),
        ..Command::BASE
    },
    Command {
        name: "i18n extract",
        about: "Muestra los textos traducibles del código",
        options: &[SOURCE],
        run: |a| Job::new(&a, true)?.extract(),
        ..Command::BASE
    },
    Command {
        name: "i18n update",
        about: "Añade los textos que faltan y quita los que sobran",
        options: &[LANG, DIR, SOURCE, YES],
        run: |a| Job::new(&a, true)?.update(a.value("--lang").map(str::to_owned)),
        ..Command::BASE
    },
    Command {
        name: "i18n clean",
        about: "Quita los textos que ya no se usan",
        options: &[DIR, SOURCE, YES],
        run: |a| Job::new(&a, true)?.clean(),
        ..Command::BASE
    },
    Command {
        name: "i18n sync",
        about: "Da a todos los idiomas los mismos textos que en_US",
        options: &[DIR, YES],
        run: |a| Job::new(&a, false)?.sync(),
        ..Command::BASE
    },
];

/// The English texts of the interface as JSON: the ones in its file and those it lacks.
pub fn current_texts(shell: &Path) -> Res<String> {
    let job = Job { dir: shell.join("translations"), source: shell.to_owned(), yes: true };
    let mut t = job.load("en_US")?;
    for v in t.values_mut() {
        *v = v.as_str().unwrap_or_default().trim_end_matches("/*keep*/").trim_end().into();
    }
    for k in used(shell) {
        t.entry(k.clone()).or_insert(Value::String(k));
    }
    if t.is_empty() {
        return Err(format!("no hay textos que traducir en {}", shell.display()));
    }
    pretty(&t)
}

impl Job {
    fn new(a: &Args, reads_source: bool) -> Res<Self> {
        // Not every command has every option.
        let has = |name: &str| a.has(name).then(|| a.value(name)).flatten();
        let path =
            |name: &str, default: PathBuf| std::path::absolute(has(name).map_or(default, expand)).map_err(|e| e.to_string());
        let job = Job {
            dir: path("--trans-dir", shell_dir().join("translations"))?,
            source: path("--source-dir", shell_dir())?,
            yes: a.has("--yes") && a.flag("--yes"),
        };
        // Without sources every key would look unused.
        if reads_source && !job.source.is_dir() {
            return Err(format!("no existe la carpeta del código: {}", job.source.display()));
        }
        Ok(job)
    }

    fn file(&self, lang: &str) -> PathBuf {
        self.dir.join(format!("{lang}.json"))
    }

    fn languages(&self) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".json")?.to_owned()))
            .collect();
        v.sort();
        v
    }

    /// Keys built at run time, which the extractor can't see: a value ends in a mark, in any of the languages.
    fn marked(&self) -> Texts {
        let all = self.languages().into_iter().filter_map(|l| self.load(&l).ok()).flatten();
        all.filter(|(_, v)| v.as_str().is_some_and(|s| s.trim().ends_with("/*keep*/"))).map(|(k, _)| k).collect()
    }

    /// A missing file is an empty table; a broken one is an error, so it is never overwritten.
    fn load(&self, lang: &str) -> Res<Table> {
        let file = self.file(lang);
        if !file.exists() {
            return Ok(Table::new());
        }
        let text = fs::read_to_string(&file).map_err(|e| fail(&file, e))?;
        serde_json::from_str(&text).map_err(|e| fail(&file, e))
    }

    fn backup(&self, lang: &str, t: &Table) -> Res {
        let file = self.dir.join(format!("{lang}.json.bak"));
        save(&file, t)?;
        println!("Created backup: {}", file.display());
        Ok(())
    }

    fn confirm(&self, question: &str) -> Res<bool> {
        if self.yes {
            println!("{question} (auto-confirmed by --yes)");
            return Ok(true);
        }
        loop {
            match ask(&format!("{question} (y/n): "))?.to_lowercase().as_str() {
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => println!("Please enter y/yes or n/no"),
            }
        }
    }

    fn header(&self) -> Texts {
        println!("Translation directory: {}", self.dir.display());
        println!("Source code directory: {}", self.source.display());
        println!("\nExtracting translatable texts...");
        let texts = used(&self.source);
        println!("Extracted {} translatable texts", texts.len());
        texts
    }

    fn extract(&self) -> Res<i32> {
        println!("Extracting translatable texts...");
        let t: Table = self.header().into_iter().map(|k| (k.clone(), Value::String(k))).collect();
        println!("\n{}", pretty(&t)?);
        Ok(0)
    }

    fn update(&self, lang: Option<String>) -> Res<i32> {
        println!("Updating translation files...");
        let texts = self.header();
        let langs = match lang {
            Some(l) => vec![l],
            None => match self.choose()? {
                Some(l) => l,
                None => return Ok(0),
            },
        };
        let marked = self.marked();
        for lang in langs {
            let line = "=".repeat(50);
            println!("\n{line}\nProcessing language: {lang}\n{line}");
            let mut t = self.load(&lang)?;
            let missing: Vec<&String> = texts.iter().filter(|k| !t.contains_key(*k)).collect();
            let (kept, extra): (Vec<String>, Vec<String>) =
                t.keys().filter(|k| !texts.contains(*k)).cloned().partition(|k| marked.contains(k));
            if missing.is_empty() && extra.is_empty() && kept.is_empty() {
                println!("Translation file for language {lang} is already up to date");
                continue;
            }
            println!("Analysis results:\n  Missing keys: {}\n  Extra keys: {}", missing.len(), extra.len());
            if !kept.is_empty() {
                println!("  Ignored keys: {} (marked with /*keep*/)", kept.len());
            }
            self.apply(&lang, &mut t, &missing, extra)?;
        }
        Ok(0)
    }

    fn choose(&self) -> Res<Option<Vec<String>>> {
        let langs = self.languages();
        println!("\nAvailable languages: {}", if langs.is_empty() { "None".into() } else { langs.join(", ") });
        if langs.is_empty() {
            if self.yes {
                println!("No existing translation files found, auto-skipping language creation due to --yes");
                return Ok(None);
            }
            let l = ask("Enter language code to create (e.g.: zh_CN): ")?;
            if l.is_empty() {
                println!("No language specified, program finished");
                return Ok(None);
            }
            return Ok(Some(vec![l]));
        }
        println!("Choose language to process:");
        for (i, l) in langs.iter().enumerate() {
            println!("{}. {l}", i + 1);
        }
        println!("a. Process all languages");
        if self.yes {
            println!("Auto-selecting all languages due to --yes");
            return Ok(Some(langs));
        }
        let c = ask("Please choose (enter number, language code, or 'a'): ")?;
        if c.eq_ignore_ascii_case("a") {
            return Ok(Some(langs));
        }
        let by_number = c.parse::<usize>().ok().and_then(|n| langs.get(n.checked_sub(1)?));
        let found = by_number.or_else(|| langs.iter().find(|l| **l == c)).cloned();
        if found.is_none() {
            println!("Invalid choice, program finished");
        }
        Ok(found.map(|l| vec![l]))
    }

    fn apply(&self, lang: &str, t: &mut Table, missing: &[&String], mut extra: Vec<String>) -> Res {
        let original = t.clone();
        let mut backed_up = false;
        if !missing.is_empty() {
            println!("\nFound {} missing translation keys:", missing.len());
            for (i, k) in missing.iter().enumerate() {
                println!("{}. \"{k}\"", i + 1);
            }
            if self.confirm(&format!("\nAdd these {} missing keys?", missing.len()))? {
                self.backup(lang, &original)?;
                backed_up = true;
                for k in missing {
                    t.insert(k.to_string(), Value::String(k.to_string()));
                }
                println!("Added {} keys", missing.len());
            }
        }
        if !extra.is_empty() {
            extra.sort();
            println!("\nFound {} extra translation keys:", extra.len());
            for (i, k) in extra.iter().enumerate() {
                let v = &t[k];
                println!("{}. \"{k}\" -> \"{}\"", i + 1, v.as_str().map_or_else(|| v.to_string(), str::to_owned));
            }
            if self.confirm(&format!("\nDelete these {} extra keys?", extra.len()))? {
                if !backed_up {
                    self.backup(lang, &original)?;
                }
                t.retain(|k, _| extra.binary_search(k).is_err());
                println!("Deleted {} keys", extra.len());
            }
        }
        if *t == original {
            println!("No changes made");
            return Ok(());
        }
        self.store(lang, t)
    }

    fn store(&self, lang: &str, t: &Table) -> Res {
        save(&self.file(lang), t)?;
        println!("Translation file saved: {}", self.file(lang).display());
        Ok(())
    }

    fn clean(&self) -> Res<i32> {
        println!("Cleaning unused translation keys...\nStarting translation file cleanup...");
        println!("Extracting currently used translatable texts...");
        let texts = used(&self.source);
        println!("Extracted {} currently used texts", texts.len());
        let langs = self.languages();
        if langs.is_empty() {
            println!("No translation files found");
            return Ok(0);
        }
        println!("Found language files: {}", langs.join(", "));
        let marked = self.marked();
        let mut total = 0;
        for lang in langs {
            println!("\nProcessing language: {lang}");
            let mut t = self.load(&lang)?;
            let before = t.len();
            let mut unused: Vec<String> = t.keys().filter(|k| !texts.contains(*k) && !marked.contains(*k)).cloned().collect();
            unused.sort();
            let n = unused.len();
            if n == 0 {
                println!("No unused keys found");
            } else {
                println!("Found {n} unused keys:");
                for (i, k) in unused.iter().take(10).enumerate() {
                    let short: String = k.chars().take(50).collect();
                    println!("  {}. \"{short}{}\"", i + 1, if k.chars().count() > 50 { "..." } else { "" });
                }
                if n > 10 {
                    println!("  ... and {} more keys", n - 10);
                }
                if self.confirm_once(&format!("Delete these {n} unused keys?"))? {
                    self.backup(&lang, &t)?;
                    t.retain(|k, _| unused.binary_search(k).is_err());
                    self.store(&lang, &t)?;
                    total += n;
                    println!("Deleted {n} keys");
                } else {
                    println!("Skipped deletion");
                }
            }
            println!("Original key count: {before}, after cleanup: {}", t.len());
        }
        println!("\nCleanup completed! Total deleted {total} unused keys.");
        Ok(0)
    }

    /// Anything but yes means no.
    fn confirm_once(&self, question: &str) -> Res<bool> {
        if self.yes {
            return self.confirm(question);
        }
        Ok(matches!(ask(&format!("{question} (y/n): "))?.to_lowercase().as_str(), "y" | "yes"))
    }

    fn sync(&self) -> Res<i32> {
        const REFERENCE: &str = "en_US";
        println!("Syncing translation keys...\nStarting translation key sync using {REFERENCE} as reference...");
        if !self.file(REFERENCE).exists() {
            return Err(format!("no existe el archivo de referencia: {}", self.file(REFERENCE).display()));
        }
        let source = self.load(REFERENCE)?;
        println!("Source language {REFERENCE} has {} keys", source.len());
        let langs: Vec<String> = self.languages().into_iter().filter(|l| l != REFERENCE).collect();
        if langs.is_empty() {
            println!("No target language files found");
            return Ok(0);
        }
        println!("Target languages: {}", langs.join(", "));
        for lang in langs {
            println!("\nSyncing language: {lang}");
            let mut t = self.load(&lang)?;
            let extra = t.keys().filter(|k| !source.contains_key(*k)).count();
            let missing: Vec<_> = source.iter().filter(|(k, _)| !t.contains_key(*k)).collect();
            println!("  Missing keys: {}\n  Extra keys: {extra}", missing.len());
            if !missing.is_empty() {
                println!("  Added {} missing keys", missing.len());
                t.extend(missing.into_iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            if extra > 0 && self.confirm_once(&format!("  Delete {extra} extra keys?"))? {
                t.retain(|k, _| source.contains_key(k));
                println!("  Deleted {extra} extra keys");
            }
            save(&self.file(&lang), &t)?;
            println!("  Saved: {}", self.file(&lang).display());
        }
        Ok(0)
    }

    fn status(&self) -> Res<i32> {
        println!("Analyzing translation status...\n=== Current Project Status ===");
        println!("Extracted {} translatable texts", used(&self.source).len());
        println!("\n=== Translation File Status ===");
        if !self.dir.is_dir() {
            println!("  Translation directory does not exist: {}", self.dir.display());
        }
        for lang in self.languages() {
            let n = self.load(&lang).map_or("error".into(), |t| t.len().to_string());
            println!("  {lang}: {n} keys");
        }
        Ok(0)
    }
}

fn pretty(t: &Table) -> Res<String> {
    serde_json::to_string_pretty(t).map_err(|e| e.to_string())
}

fn save(file: &Path, t: &Table) -> Res {
    write(file, pretty(t)?)
}

fn ask(question: &str) -> Res<String> {
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    match std::io::stdin().read_line(&mut s) {
        Ok(n) if n > 0 => Ok(s.trim().to_owned()),
        _ => Err("sin respuesta; usa --yes para confirmar todo".into()),
    }
}

/// What the interface in this folder and this program translate.
fn used(dir: &Path) -> Texts {
    let mut texts = extract(dir);
    texts.extend(OWN.iter().map(|t| t.to_string()));
    texts
}

fn extract(dir: &Path) -> Texts {
    let patterns = [
        r#"(?s)Translation\.tr\s*\(\s*(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)')\s*\)"#,
        r"(?s)Translation\.tr\s*\(\s*`([^`]*(?:\\.[^`]*)*?)`\s*\)",
    ]
    .map(|p| Regex::new(p).expect("expresión fija"));
    let mut texts = Texts::new();
    walk(dir, &mut |file| match fs::read_to_string(file) {
        Ok(code) => {
            for c in patterns.iter().flat_map(|p| p.captures_iter(&code)) {
                let raw = c.iter().skip(1).flatten().next().map_or("", |m| m.as_str());
                let text = unescape(raw);
                if !text.trim().is_empty() {
                    texts.insert(text.trim().to_owned());
                }
            }
        }
        Err(e) => println!("Warning: Cannot read file {}: {e}", file.display()),
    });
    texts
}

fn walk(dir: &Path, f: &mut impl FnMut(&Path)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            walk(&path, f);
        } else if path.extension().is_some_and(|x| x == "qml" || x == "js") {
            f(&path);
        }
    }
}

/// Resolves JavaScript string escapes, giving the text the interface looks up at run time.
fn unescape(s: &str) -> String {
    let mut out: Vec<u16> = Vec::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let Some(e) = rest.chars().next().filter(|_| c == '\\') else {
            out.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        };
        rest = &rest[e.len_utf8()..];
        let digits = match e {
            'u' => 4,
            'x' => 2,
            _ => 0,
        };
        if let Some(n) = rest.get(..digits).filter(|_| digits > 0).and_then(|h| u16::from_str_radix(h, 16).ok()) {
            out.push(n);
            rest = &rest[digits..];
            continue;
        }
        let plain = match e {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            'f' => '\u{c}',
            'b' => '\u{8}',
            other => other,
        };
        out.extend(plain.encode_utf16(&mut [0; 2]).iter());
    }
    String::from_utf16_lossy(&out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    #[test]
    fn escapes() {
        assert_eq!(unescape(r#"a\nb \"c\" \\n é"#), "a\nb \"c\" \\n é");
        assert_eq!(unescape(r"ñ \u00e9 \x41 \ud83d\ude00"), "ñ é A 😀");
        assert_eq!(unescape(r"fin \u12"), "fin u12");
    }

    #[test]
    fn nothing_is_missing_or_left_over() {
        let shell = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config/quickshell/ii");
        let job = Job { dir: shell.join("translations"), source: shell.clone(), yes: true };
        let (texts, marked) = (used(&shell), job.marked());
        assert!(texts.contains("Built-in screen"), "only this program uses it");
        for lang in ["es_MX", "en_US"] {
            let t = job.load(lang).unwrap();
            let missing: Vec<_> = texts.iter().filter(|k| !t.contains_key(*k)).collect();
            assert!(missing.is_empty(), "faltan en {lang}: {missing:#?}");
            let extra: Vec<_> = t.keys().filter(|k| !texts.contains(*k) && !marked.contains(*k)).collect();
            assert!(extra.is_empty(), "sobran en {lang} (si se forman en marcha, su valor acaba en /*keep*/): {extra:#?}");
        }
    }

    /// Those whose translation breaks the line on purpose: they go in a narrow place.
    const WRAPPED: [&str; 3] = ["Depends on sidebars", "Depends on workspace", "Max allowed increase"];

    /// What a translation cannot lose nor make up: `%1`, tags, code, bold and links.
    fn marks(text: &str) -> Vec<&str> {
        static MARK: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"%[0-9]+|</?[a-z]+/?>|`[^`]*`|\*\*|https?://[^ )]+").unwrap());
        let mut all: Vec<_> = MARK.find_iter(text).map(|m| m.as_str()).collect();
        all.sort_unstable();
        all
    }

    #[test]
    fn translations_keep_the_marks() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config/quickshell/ii/translations");
        let job = Job { source: dir.clone(), dir, yes: true };
        let mut wrong = vec![];
        for lang in job.languages() {
            for (key, text) in job.load(&lang).unwrap() {
                let text = text.as_str().unwrap_or_default().trim_end_matches("/*keep*/");
                let lines = |t: &str| t.matches('\n').count();
                let same_lines = lines(&key) == lines(text) || WRAPPED.contains(&key.as_str());
                if text.trim().is_empty() || marks(&key) != marks(text) || !same_lines {
                    wrong.push(format!("{lang}: {key:?} → {text:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "estas traducciones pierden o inventan marcadores, etiquetas o saltos: {wrong:#?}");
    }

    #[test]
    fn marks_of_a_text() {
        assert_eq!(
            marks("a %1 <b>b</b> `c d` **e** https://f.g/h)"),
            ["%1", "**", "**", "</b>", "<b>", "`c d`", "https://f.g/h"]
        );
        assert_eq!(marks("%%1 50%"), ["%1"]);
        assert_ne!(marks("%1 %2"), marks("%1 %1"));
    }

    #[test]
    fn finds_every_quote_style() {
        let dir = std::env::temp_dir().join(format!("liminal-i18n-{}", std::process::id()));
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::write(
            dir.join("a/x.qml"),
            r#"Translation.tr("it's") Translation.tr( 'a "b"' ) Translation.tr(`t \` x`) Translation.tr("no" + y) Translation.tr("  ")"#,
        )
        .unwrap();
        fs::write(dir.join("y.txt"), r#"Translation.tr("otro")"#).unwrap();
        let t = extract(&dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(t.into_iter().collect::<Vec<_>>(), ["a \"b\"", "it's", "t ` x"]);
    }
}
