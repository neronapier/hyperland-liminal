//! What the interface must not do again: it was possible to run orders from the title of a song or a copied address.
use regex::Regex;
use std::{fs, path::Path};

fn files(dir: &Path, f: &mut impl FnMut(&Path)) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { files(&p, f) } else { f(&p) }
    }
}

fn each(dir: &Path, f: &mut impl FnMut(&Path, &str)) {
    files(dir, &mut |p| {
        if p.extension().is_some_and(|x| x == "qml" || x == "js" || x == "lua") {
            f(p, &fs::read_to_string(p).unwrap());
        }
    });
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
                let web = line.contains("curl ") && line.contains("'${");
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

/// The only file that may start an interpreter; the rest use lists of arguments or orders of `liminal`.
const INTERPRETER: &str = "UserOrder.qml";

/// What may be handed to it: what the user has written on purpose, or has read and approved.
const OF_THE_USER: &[(&str, &str)] = &[("Ai.qml", "shellCommand"), ("LauncherSearch.qml", "cleanedCommand")];

/// The first argument of a call, with `text` starting after its parenthesis.
fn first_argument(text: &str) -> &str {
    let mut depth = 0;
    let end = text.char_indices().find(|(_, c)| {
        depth += i32::from("([{".contains(*c)) - i32::from(")]}".contains(*c));
        depth < 0 || (depth == 0 && *c == ',')
    });
    text[..end.map_or(text.len(), |e| e.0)].trim()
}

/// Everything in a file of the interface that ends up in an interpreter and should not.
fn interpreters(name: &str, text: &str) -> Vec<String> {
    let names = "bash|sh|dash|zsh|fish|ksh|python[0-9.]*|perl|ruby|node|lua|awk|gawk|env";
    // Alone in quotes, with its path, or followed by its options.
    let started =
        Regex::new(&format!(r#"["'`](/usr)?(/bin/)?({names})["'`]|\b({names})\s+(-\w+\s+)*-[a-zA-Z]*c\b|\beval\s"#)).unwrap();
    let mut bad = vec![];
    let text = text.lines().map(|l| if l.trim_start().starts_with("//") || l.trim_start().starts_with("--") { "" } else { l });
    let text = text.collect::<Vec<_>>().join("\n");
    for (n, line) in text.lines().enumerate() {
        // The name of a language in a block of code is not an order.
        let language = name == "MessageCodeBlock.qml" && line.contains("property var displayLang");
        let code = line.split(" // ").next().unwrap();
        // The old values that `migrateApps` recognises in order to replace them.
        let replaced = name == "Config.qml" && line.contains("kitty -1 --hold=yes fish -i -c");
        if name != INTERPRETER && !language && !replaced && started.is_match(code) {
            bad.push(format!("{name}:{}: {}", n + 1, line.trim()));
        }
        // Lua: these two go through /bin/sh and stop the compositor.
        if name.ends_with(".lua") && ["os.execute", "io.popen"].iter().any(|f| line.contains(f)) {
            bad.push(format!("{name}:{}: {}", n + 1, line.trim()));
        }
    }
    // Hyprland hands these to /bin/sh: a program and its arguments, nothing that needs its language.
    if name.ends_with(".lua") {
        let variables = Regex::new(r"\$\{?(HOME|qsConfig)\b").unwrap();
        for (at, _) in text.match_indices("exec_cmd(") {
            let order = first_argument(&text[at + "exec_cmd(".len()..]);
            let plain = variables.replace_all(order, "");
            if plain.contains(['|', '&', ';', '`', '$', '>', '<']) {
                bad.push(format!("{name}: exec_cmd({order})"));
            }
        }
    }
    let setting = Regex::new(r"^(Network\.ethernet \? Config\.options\.apps\.\w+ : )?Config\.options\.apps\.\w+$").unwrap();
    for (at, call) in ["UserOrder.run(", "UserOrder.argv(", "UserOrder.inTerminal("].iter().flat_map(|c| text.match_indices(c)) {
        let order = first_argument(&text[at + call.len()..]);
        if !setting.is_match(order) && !OF_THE_USER.contains(&(name, order)) {
            bad.push(format!("{name}: {call}{order})"));
        }
    }
    bad
}

#[test]
fn only_the_orders_of_the_user_reach_an_interpreter() {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config");
    let mut bad = vec![];
    let mut sites = 0;
    for dir in ["quickshell", "hypr", "kitty"] {
        each(&config.join(dir), &mut |p, text| {
            let name = p.file_name().unwrap().to_string_lossy();
            sites += if name == INTERPRETER { text.matches("\"-c\"").count() } else { 0 };
            bad.extend(interpreters(&name, text));
        });
    }
    assert!(bad.is_empty(), "usa una lista de argumentos o una orden de «liminal»:\n{}", bad.join("\n"));
    assert_eq!(sites, 1, "{INTERPRETER} llama al intérprete en un solo sitio");
    // Neither programs of our own in another language.
    let mut scripts = vec![];
    files(&config, &mut |p| {
        let other = p.extension().is_some_and(|x| ["py", "sh", "bash", "pl", "rb"].iter().any(|s| x == *s));
        let shebang = fs::read(p).is_ok_and(|b| b.starts_with(b"#!") && !b.starts_with(b"#!/usr/bin/env -S qs"));
        // The settings of the shell in which the user writes are of that shell.
        let of_the_shell = p.parent().is_some_and(|d| d.ends_with("zshrc.d"));
        if (other || shebang) && !of_the_shell {
            scripts.push(p.display().to_string());
        }
    });
    assert!(scripts.is_empty(), "{}", scripts.join("\n"));
    // The menu to turn off without the interface goes through /bin/sh too.
    let layout = fs::read_to_string(config.join("wlogout/layout")).unwrap();
    let actions: Vec<&str> = layout.lines().filter(|l| l.contains("\"action\"")).collect();
    assert!(actions.len() > 4 && actions.iter().all(|l| !l.contains(['|', ';', '&', '$', '`'])), "{actions:?}");
    // That it does see them.
    for (name, bad) in [
        ("X.qml", r#"command: ["bash", "-c", `echo ${title}`]"#),
        ("X.qml", r#"Quickshell.execDetached(["/usr/bin/sh", "-c", order])"#),
        ("X.qml", r#"Quickshell.execDetached(["kitty", "fish -i -c ls"])"#),
        ("X.qml", r#"command: ["python3", script]"#),
        ("X.qml", "UserOrder.run(title)"),
        ("X.qml", "UserOrder.run(`${Config.options.apps.terminal} ${title}`)"),
        ("X.qml", "UserOrder.run(Config.options.apps.terminal + title, [])"),
        ("x.lua", r#"hl.exec_cmd("pidof qs || true")"#),
        ("x.lua", r#"hl.exec_cmd("cat " .. "$(ls)")"#),
        ("x.lua", r#"os.execute("mkdir x")"#),
    ] {
        assert!(!interpreters(name, bad).is_empty(), "{bad}");
    }
    for (name, good) in [
        ("X.qml", "UserOrder.run(Config.options.apps.terminal, [\"-e\", ...entry.command])"),
        ("x.lua", r#"hl.exec_cmd("qs -c $qsConfig")"#),
    ] {
        assert!(interpreters(name, good).is_empty(), "{good}");
    }
}

/// Each `${…}` of a text, with the letters before and after it.
fn pieces(order: &str) -> Vec<(char, &str, char)> {
    let mut found = vec![];
    for (at, _) in order.match_indices("${") {
        let mut depth = 0;
        let end = order[at + 2..].char_indices().find(|(_, c)| {
            depth += i32::from(*c == '{') - i32::from(*c == '}');
            depth < 0
        });
        let end = at + 2 + end.map_or(order.len() - at - 2, |e| e.0);
        let near = |c: Option<char>| c.unwrap_or(' ');
        found.push((near(order[..at].chars().last()), &order[at + 2..end], near(order[end..].chars().nth(1))));
    }
    found
}

/// Hyprland reads these as Lua: only numbers and the addresses that it gives itself.
#[test]
fn hyprland_only_gets_numbers_and_addresses() {
    let fine =
        ["orkspace", "ddress", "percentageX", "percentageY", "cursorX", "cursorY", "monName", "mon", "2147483647 - ws", "wsId"];
    let reviewed = ["Setup.qml", "AccessibilityPage.qml"];
    let mut bad = vec![];
    each(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config/quickshell"), &mut |p, text| {
        let name = p.file_name().unwrap().to_string_lossy();
        for line in text.lines().filter(|l| l.contains("hl.") && l.contains("${") && !reviewed.contains(&&*name)) {
            let foreign = |what: &str| !fine.iter().any(|f| what == *f || (f.len() > 4 && what.contains(f)));
            bad.extend(pieces(line).iter().filter(|x| foreign(x.1)).map(|x| format!("{name}: ${{{}}}", x.1)));
        }
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn foreign_texts_are_plain() {
    // The ones with format, whose text is ours or has gone through `safeMarkup`, `escapeHtml` or `markdownWithoutImages`.
    const RICH: &[&str] = &[
        "KeysPage.qml",
        "NotificationItem.qml",
        "SidebarRightContent.qml",
        "SearchItem.qml",
        "MessageTextBlock.qml",
        "ScreenTextOverlay.qml",
        "BooruResponse.qml",
        "NightLightDialog.qml",
        "About.qml",
        "DiskPage.qml",
        "FocusFooter.qml",
        "WSingleNotification.qml",
    ];
    let mut bad = vec![];
    each(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config/quickshell"), &mut |p, text| {
        let name = p.file_name().unwrap().to_string_lossy();
        let rich = ["RichText", "StyledText", "MarkdownText", "AutoText"]
            .iter()
            .any(|f| text.contains(&format!("Text.{f}")) || text.contains(&format!("TextEdit.{f}")));
        if rich && !RICH.contains(&&*name) {
            bad.push(name.into_owned());
        }
    });
    assert!(bad.is_empty(), "texto con formato sin revisar: {}", bad.join(", "));
}

/// The search of the settings leads to a place that exists, and finds every option of Personalization.
#[test]
fn the_search_of_the_settings_finds_every_option() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config/quickshell/ii/modules/settings");
    let index = fs::read_to_string(dir.join("SettingsIndex.qml")).unwrap();
    let mut shared = String::new();
    each(&dir, &mut |p, text| {
        if p.to_string_lossy().ends_with("Group.qml") {
            shared += text;
        }
    });
    let page = Regex::new(r#"\{ id: "([a-z]+)"[^{}]*?file: "([^"]+)""#).unwrap();
    let entry = Regex::new(r#"\[Translation\.tr\("([^"]+)"\), "([a-z-]+)"\]"#).unwrap();
    let section = Regex::new(r#"^\s+section: "([a-z-]+)""#).unwrap();
    let option = Regex::new(r#"^ {12}title: Translation\.tr\("([^"]+)"\)$"#).unwrap();
    let starts: Vec<_> =
        page.captures_iter(&index).map(|c| (c.get(0).unwrap().start(), c[1].to_owned(), c[2].to_owned())).collect();
    assert!(starts.len() > 20, "no se reconocen las páginas");
    let (mut bad, mut options) = (vec![], 0);
    for (n, (start, id, file)) in starts.iter().enumerate() {
        let end = starts.get(n + 1).map_or(index.len(), |s| s.0);
        let entries: Vec<_> = entry.captures_iter(&index[*start..end]).map(|c| (c[1].to_owned(), c[2].to_owned())).collect();
        let text = fs::read_to_string(dir.join(file)).unwrap();
        for (name, place) in &entries {
            let mark = format!("section: \"{place}\"");
            if !text.contains(&mark) && !shared.contains(&mark) {
                bad.push(format!("{id}: «{name}» lleva a {place}, que no existe"));
            }
        }
        if file.starts_with("system/") {
            continue;
        }
        let mut here = String::new();
        for line in text.lines() {
            if let Some(c) = section.captures(line) {
                here = c[1].to_owned();
            } else if let Some(c) = option.captures(line) {
                options += 1;
                if !entries.contains(&(c[1].to_owned(), here.clone())) {
                    bad.push(format!("{id}: el buscador no encuentra «{}» en {here}", &c[1]));
                }
            }
        }
    }
    assert!(options > 150, "solo se reconocen {options} opciones");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The voice of the login screen comes out of the loudspeakers: it can only know that there is a password.
#[test]
fn the_login_screen_never_says_the_password() {
    let theme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../packages/liminal-os/raiz/usr/share/sddm/themes/umbra");
    let main = fs::read_to_string(theme.join("Main.qml")).unwrap();
    let uses: Vec<_> = main.lines().map(str::trim).filter(|l| l.contains("password.text")).collect();
    assert_eq!(
        uses,
        ["sddm.login(users[user].login, password.text, session);", "password.text = \"\";", "password.text = \"\";"]
    );
    // Neither from inside of the field, where it is only `text`, or a key
    let said = Regex::new(r"(?:\bsay\(|\bnews\s*=)(.*)").unwrap();
    let inner = Regex::new(r"(?:^|[^.\w])text\b|event").unwrap();
    for line in main.lines().map(str::trim).filter(|l| !l.starts_with("function say(") && !l.contains("voice.item.say(")) {
        if let Some(c) = said.captures(line) {
            assert!(!inner.is_match(&c[1]), "{line}");
        }
    }
}
