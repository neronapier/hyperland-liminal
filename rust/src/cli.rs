//! The command line: every command is a [`Command`] in the table of its module, and everything else
//! (finding it, reading its options, `--help`, what `doctor` checks) comes from there.
use crate::{commands, util::*};
use std::{io::IsTerminal, str::FromStr};

pub struct Command {
    /// As it is typed: `record`, `wallpaper random`.
    pub name: &'static str,
    /// Arguments without a name: `<required> [optional] [several...]`.
    pub args: &'static str,
    pub about: &'static str,
    pub options: &'static [Opt],
    /// Programs it can't work without. `doctor` checks them all.
    pub needs: &'static [&'static str],
    /// Usually started from a key or a button: without a terminal, errors are shown as a notification.
    pub notify: bool,
    pub run: fn(Args) -> Res<i32>,
}

impl Command {
    /// What a command that takes nothing has; the rest is written with `..Command::BASE`.
    pub const BASE: Self = Self { name: "", args: "", about: "", options: &[], needs: &[], notify: false, run: |_| Ok(0) };
}

pub struct Opt {
    pub names: &'static [&'static str],
    /// Its values, `<key> <value>`; empty for a switch. `[value]` may be missing.
    pub value: &'static str,
    pub help: &'static str,
}

pub const fn flag(names: &'static [&'static str], help: &'static str) -> Opt {
    Opt { names, value: "", help }
}

pub const fn opt(names: &'static [&'static str], value: &'static str, help: &'static str) -> Opt {
    Opt { names, value, help }
}

/// Arguments already checked against the table.
pub struct Args {
    options: &'static [Opt],
    given: Vec<(&'static str, Vec<String>)>,
    pub rest: Vec<String>,
}

impl Args {
    /// Values of every time the option was given, in order.
    pub fn all(&self, name: &str) -> impl DoubleEndedIterator<Item = &[String]> {
        let first = self.options.iter().find(|o| o.names.contains(&name)).map(|o| o.names[0]);
        debug_assert!(first.is_some(), "{name} no está en la tabla de la orden");
        self.given.iter().filter(move |g| Some(g.0) == first).map(|g| g.1.as_slice())
    }

    /// Whether the command has this option, for code shared by several commands.
    pub fn has(&self, name: &str) -> bool {
        self.options.iter().any(|o| o.names.contains(&name))
    }

    pub fn flag(&self, name: &str) -> bool {
        self.all(name).next().is_some()
    }

    /// The last one wins, as in most programs.
    pub fn value(&self, name: &str) -> Option<&str> {
        self.all(name).next_back()?.first().map(String::as_str)
    }

    pub fn number<T: FromStr>(&self, name: &str, default: T) -> Res<T> {
        self.value(name).map_or(Ok(default), |v| v.parse().map_err(|_| format!("valor no válido para {name}: {v}")))
    }

    /// Argument without a name; an empty one counts as missing.
    pub fn arg(&self, i: usize) -> Option<&str> {
        self.rest.get(i).map(String::as_str).filter(|a| !a.is_empty())
    }
}

/// Exit code of a command that is written wrong. Never 1, which has a meaning in some commands:
/// for `keyring lookup` it is "no secrets yet", and the shell then starts with an empty keyring.
const MISUSE: i32 = 2;

/// Runs a command line, without the program's name, and returns the exit code.
pub fn run(args: Vec<String>) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        [] | ["help" | "--help" | "-h"] => {
            print!("{}", overview(""));
            return 0;
        }
        ["version" | "--version" | "-V"] => {
            println!("liminal {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        ["help", ..] => return run([&args[1..], &["--help".into()]].concat()),
        _ => {}
    }
    let Some((command, used)) = find(&words) else { return no_command(&words) };
    if words[used..].iter().take_while(|w| **w != "--").any(|w| ["--help", "-h"].contains(w)) {
        print!("{}", help(command));
        return 0;
    }
    let (code, error) = match parse(command, args[used..].to_vec()) {
        Err(e) => (MISUSE, e),
        Ok(a) => match (command.run)(a) {
            Ok(code) => return code,
            Err(e) if e == DENIED => (DENIED_CODE, e),
            Err(e) => (1, e),
        },
    };
    let error = crate::util::readable(&error);
    eprintln!("liminal: {error}");
    if command.notify && !std::io::stderr().is_terminal() {
        notify("Umbra", &crate::util::tr("That did not work"), &crate::util::capital(&error));
    }
    code
}

/// The words are not a command, but they may be a group of them.
fn no_command(words: &[&str]) -> i32 {
    let group = overview(words[0]);
    match words {
        [name, ..] if group.is_empty() => eprintln!("liminal: orden desconocida: {name}\nMira «liminal --help»"),
        [_, "--help" | "-h"] => {
            print!("{group}");
            return 0;
        }
        [_, name, ..] => eprintln!("liminal: orden desconocida: {} {name}\n\n{group}", words[0]),
        _ => eprintln!("liminal: falta la orden\n\n{group}"),
    }
    MISUSE
}

/// The command these words name, and how many of them are its name. The longest name wins.
pub fn find(words: &[&str]) -> Option<(&'static Command, usize)> {
    let fits = |c: &&Command| c.name.split(' ').eq(words.iter().copied().take(c.name.split(' ').count()));
    let command = commands::all().filter(fits).max_by_key(|c| c.name.len())?;
    Some((command, command.name.split(' ').count()))
}

/// Reads the options in any order. Everything after `--` is an argument.
pub fn parse(command: &Command, args: Vec<String>) -> Res<Args> {
    let usage = |what: String| format!("{what}\nuso: {}", usage(command));
    let find = |name: &str| command.options.iter().find(|o| o.names.contains(&name));
    let mut out = Args { options: command.options, given: vec![], rest: vec![] };
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.next() {
        if a == "--" {
            out.rest.extend(it);
            break;
        }
        if !a.starts_with('-') || a == "-" {
            out.rest.push(a);
            continue;
        }
        let (name, attached) = match a.split_once('=') {
            Some((n, v)) if a.starts_with("--") => (n, Some(v.to_owned())),
            _ => (a.as_str(), None),
        };
        let Some(o) = find(name) else { return Err(usage(format!("opción desconocida: {name}"))) };
        let wanted: Vec<&str> = o.value.split_whitespace().collect();
        let mut values = vec![];
        if let Some(v) = attached {
            if wanted.len() != 1 {
                return Err(usage(format!("{name} no admite «=»")));
            }
            values.push(v);
        } else {
            for w in wanted {
                // Another option of this command is not a value.
                match it.next_if(|v| find(v).is_none()) {
                    Some(v) => values.push(v),
                    None if w.starts_with('[') => {}
                    None => return Err(usage(format!("falta el valor de {name}"))),
                }
            }
        }
        out.given.push((o.names[0], values));
    }
    let least = command.args.matches('<').count();
    let most = if command.args.contains("...") { usize::MAX } else { command.args.split_whitespace().count() };
    if out.rest.iter().filter(|a| !a.is_empty()).count() < least {
        return Err(usage("faltan argumentos".into()));
    }
    if let Some(extra) = out.rest.get(most) {
        return Err(usage(format!("argumento de más: {extra}")));
    }
    Ok(out)
}

fn usage(c: &Command) -> String {
    let options = if c.options.is_empty() { "" } else { "[opciones]" };
    ["liminal", c.name, options, c.args].iter().filter(|w| !w.is_empty()).copied().collect::<Vec<_>>().join(" ")
}

pub fn help(c: &Command) -> String {
    let mut out = format!("{}\n\nuso: {}\n", c.about, usage(c));
    let left: Vec<String> =
        c.options.iter().map(|o| format!("{} {}", o.names.join(", "), o.value).trim_end().to_owned()).collect();
    let width = left.iter().map(|l| l.chars().count()).max().unwrap_or(0).min(34);
    if !left.is_empty() {
        out += "\nopciones:\n";
    }
    for (l, o) in left.iter().zip(c.options) {
        out += &format!("  {l:width$}  {}\n", o.help);
    }
    out
}

/// Every command, or only those of a group such as `ai`.
fn overview(group: &str) -> String {
    let inside = |c: &&Command| group.is_empty() || c.name.split(' ').next() == Some(group);
    let lines: String = commands::all().filter(inside).map(|c| format!("  {:24} {}\n", c.name, c.about)).collect();
    if lines.is_empty() {
        return lines;
    }
    let title = if group.is_empty() { "liminal: herramientas de Umbra\n\n" } else { "" };
    format!("{title}{lines}\n«liminal <orden> --help» muestra las opciones de cada una.\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: Command = Command {
        name: "demo",
        args: "<uno> [dos]",
        options: &[
            flag(&["-f", "--fuerte"], ""),
            opt(&["-n", "--numero"], "<n>", ""),
            opt(&["--par"], "<clave> <valor>", ""),
            opt(&["--color"], "[color]", ""),
        ],
        ..Command::BASE
    };

    fn read(line: &[&str]) -> Res<Args> {
        parse(&DEMO, line.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn options_in_any_order() {
        let a = read(&["-n", "-5", "x", "--par", "a", "--b", "--fuerte", "--par", "c", "", "--color"]).unwrap();
        assert!(a.flag("-f") && a.flag("--fuerte") && a.flag("--color") && a.value("--color").is_none());
        assert_eq!((a.number("--numero", 0), a.arg(0), a.arg(1)), (Ok(-5), Some("x"), None));
        assert_eq!(a.all("--par").collect::<Vec<_>>(), [["a", "--b"], ["c", ""]]);
        let a = read(&["--numero=1", "-n", "2", "--", "-f"]).unwrap();
        assert_eq!((a.value("-n"), a.arg(0), a.flag("-f")), (Some("2"), Some("-f"), false));
    }

    #[test]
    fn mistakes_are_reported() {
        for (line, why) in [
            (&["x", "--nada"][..], "opción desconocida: --nada"),
            (&["x", "-n"], "falta el valor de -n"),
            (&["x", "-n", "-f"], "falta el valor de -n"),
            (&["x", "--fuerte=1"], "--fuerte no admite «=»"),
            (&["x", "y", "z"], "argumento de más: z"),
            (&[""], "faltan argumentos"),
        ] {
            let e = read(line).err().expect("tenía que fallar");
            assert!(e.starts_with(why) && e.contains("uso: liminal demo"), "{e}");
        }
        assert!(read(&["x", "-n", "a"]).unwrap().number("-n", 0).is_err());
    }

    #[test]
    fn the_table_is_sound() {
        let mut names = std::collections::HashSet::new();
        for c in commands::all() {
            assert!(names.insert(c.name) && !c.about.is_empty(), "{}", c.name);
            let mut options = std::collections::HashSet::new();
            for n in c.options.iter().flat_map(|o| o.names) {
                assert!(n.starts_with('-') && options.insert(n), "{} {n}", c.name);
            }
            // The parser splits these by spaces.
            for w in c.options.iter().map(|o| o.value).chain([c.args]).flat_map(str::split_whitespace) {
                assert!(w.starts_with('<') && w.ends_with('>') || w.starts_with('[') && w.ends_with(']'), "{} {w}", c.name);
            }
            assert!(help(c).contains(c.name));
        }
        assert_eq!(find(&["wallpaper", "random", "osu"]).unwrap().0.name, "wallpaper random");
        assert_eq!(find(&["wallpaper", "a.jpg"]).unwrap().1, 1);
        assert!(find(&["ai"]).is_none() && find(&[]).is_none());
    }

    /// What follows `liminal` in the files of the desktop: words and quoted strings up to something else.
    fn calls(text: &str) -> Vec<Vec<String>> {
        let list = regex::Regex::new(r#""liminal"((?:\s*(?://[^\n]*\n)?\s*,\s*"[^"\n]*")+)"#).unwrap();
        let line = regex::Regex::new(r#"(?:^|[^-/.\w])liminal((?: +[a-z][a-z0-9-]*)+(?: +--?[a-z][a-z-]*)*)"#).unwrap();
        let word = regex::Regex::new(r#""([^"\n]*)""#).unwrap();
        let lists = list.captures_iter(text).map(|c| word.captures_iter(&c[1]).map(|w| w[1].to_owned()).collect());
        let shell = text.lines().filter(|l| !["//", "#", "--", "*"].iter().any(|c| l.trim_start().starts_with(c)));
        let lines = shell.flat_map(|l| line.captures_iter(l)).map(|c| c[1].split_whitespace().map(str::to_owned).collect());
        lists.chain(lines).collect()
    }

    #[test]
    fn the_desktop_only_calls_what_exists() {
        fn walk(dir: &std::path::Path, f: &mut impl FnMut(&std::path::Path)) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                if e.file_type().unwrap().is_dir() { walk(&e.path(), f) } else { f(&e.path()) }
            }
        }
        let mut seen = 0;
        walk(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../dots")), &mut |file| {
            let Ok(text) = std::fs::read_to_string(file) else { return };
            // Only code: prose also names groups such as `liminal ai`.
            if file.extension().is_some_and(|e| e == "md") {
                return;
            }
            for call in calls(&text) {
                let words: Vec<&str> = call.iter().map(String::as_str).collect();
                let (command, used) = find(&words).unwrap_or_else(|| panic!("{}: liminal {}", file.display(), call.join(" ")));
                for o in words[used..].iter().take_while(|w| **w != "--").filter(|w| w.starts_with('-')) {
                    let known = command.options.iter().any(|k| k.names.contains(o));
                    assert!(known, "{}: liminal {}: {o}", file.display(), call.join(" "));
                }
                seen += 1;
            }
        });
        assert!(seen > 50, "solo se han encontrado {seen} llamadas");
    }
}
