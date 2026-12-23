//! `launch`: opens the first program available of a list.
use crate::{
    cli::{Args, Command, opt},
    util::*,
};
use std::path::Path;

pub const COMMANDS: &[Command] = &[
    Command {
        name: "launch",
        args: "<orden> [orden...]",
        about: "Abre el primer programa que esté instalado; cada orden va entre comillas",
        options: &[opt(&["--default"], "<para>", "antes, el elegido en los ajustes para browser, files, mail, text, terminal…")],
        notify: true,
        run: launch,
        ..Command::BASE
    },
    Command {
        name: "settings",
        args: "[página]",
        about: "Abre los ajustes, en una página si se indica: time, network, displays, users…",
        needs: &["qs"],
        notify: true,
        run: settings,
        ..Command::BASE
    },
];

fn settings(a: Args) -> Res<i32> {
    window("settings.qml", "settings", "LIMINAL_SETTINGS_PAGE", a.arg(0).unwrap_or_default())
}

/// A single window: if it is open, it changes of page and comes to the front.
pub fn window(file: &str, target: &str, variable: &str, page: &str) -> Res<i32> {
    let file = shell_dir().join(file);
    let file = file.to_string_lossy();
    if quiet("qs", &["-p", &file, "ipc", "call", target, "open", page]) {
        return Ok(0);
    }
    let mut c = std::process::Command::new("qs");
    c.args(["-p", &file]).env(variable, page);
    use std::{os::unix::process::CommandExt, process::Stdio};
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    c.spawn().map_err(|e| format!("qs: {e}"))?;
    Ok(0)
}

/// Starts the first command that is installed. Each one is a command line such as
/// `kitty -1 nvim` or `command -v nvim && kitty -1 nvim`. They are written by the user, so
/// whatever needs a shell (pipes, `;`, builtins…) goes to one.
fn launch(a: Args) -> Res<i32> {
    if let Some(kind) = a.value("--default")
        && let Some((program, args)) = super::system::default_command(kind)?
        && detach(&program, &args.iter().map(String::as_str).collect::<Vec<_>>())
    {
        return Ok(0);
    }
    for line in a.rest.iter().filter(|c| !c.trim().is_empty()) {
        let installed = |c: &String| if c.contains('/') { is_exec(Path::new(c)) } else { which(c).is_some() };
        let steps = parse(line).unwrap_or_default();
        if let Some((last, checks)) = steps.split_last()
            && checks.iter().all(|s| s.len() == 3 && s[0] == "command" && s[1] == "-v")
        {
            if checks.iter().all(|s| installed(&s[2])) && installed(&last[0]) {
                let args: Vec<&str> = last[1..].iter().map(String::as_str).collect();
                detach(&last[0], &args);
                return Ok(0);
            }
            if !checks.is_empty() {
                continue;
            }
        }
        let first = line.split_whitespace().next().unwrap_or_default();
        if quiet("sh", &["-c", "command -v -- \"$1\"", "sh", first]) {
            detach("sh", &["-c", line]);
            return Ok(0);
        }
    }
    Err(crate::util::tr("No program is installed for this. Look for one in Programs."))
}

/// Splits a command line joined with `&&` into words, with quotes, `~`, `$VAR` and `${VAR}`.
/// None if it uses anything else from the shell language.
fn parse(line: &str) -> Option<Vec<Vec<String>>> {
    let mut steps = vec![vec![]];
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\'' | '"' if quote.is_none() => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            _ if quote == Some(c) => quote = None,
            '$' if quote != Some('\'') => {
                let braces = it.next_if_eq(&'{').is_some();
                let mut name = String::new();
                while let Some(n) = it.next_if(|n| n.is_ascii_alphanumeric() || *n == '_') {
                    name.push(n);
                }
                if name.is_empty() || braces && it.next() != Some('}') {
                    return None;
                }
                word.get_or_insert_default().push_str(&std::env::var(name).unwrap_or_default());
            }
            '\\' if quote != Some('\'') => word.get_or_insert_default().push(it.next()?),
            _ if quote.is_some() => word.get_or_insert_default().push(c),
            '~' if word.is_none() && it.peek().is_none_or(|n| *n == '/' || n.is_whitespace()) => {
                word = Some(home().to_string_lossy().into_owned());
            }
            _ if c.is_whitespace() => steps.last_mut()?.extend(word.take()),
            '&' if it.next_if_eq(&'&').is_some() => {
                steps.last_mut()?.extend(word.take());
                steps.push(vec![]);
            }
            '&' | '|' | ';' | '<' | '>' | '(' | ')' | '`' | '*' | '?' | '#' => return None,
            _ => word.get_or_insert_default().push(c),
        }
    }
    steps.last_mut()?.extend(word);
    (quote.is_none() && steps.iter().all(|s| !s.is_empty())).then_some(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines() {
        // SAFETY: no other test reads this variable.
        unsafe { std::env::set_var("LIMINAL_PRUEBA", "a b") };
        let words = |l: &str| parse(l).map(|s| s.iter().map(|w| w.join("|")).collect::<Vec<_>>());
        assert_eq!(words("kitty -1 nvim").unwrap(), ["kitty|-1|nvim"]);
        assert_eq!(words("command -v nvim && kitty -1 'a  b'").unwrap(), ["command|-v|nvim", "kitty|-1|a  b"]);
        assert_eq!(words(r#"x $LIMINAL_PRUEBA/${LIMINAL_PRUEBA} '$X' "" a\ b"#).unwrap(), ["x|a b/a b|$X||a b"]);
        assert_eq!(words("qs -p ~/x a~").unwrap(), [format!("qs|-p|{}/x|a~", home().display())]);
        for bad in ["a | b", "a; b", "a &", "$(x)", "`x`", "a 'b", "&& a", "a > b"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
