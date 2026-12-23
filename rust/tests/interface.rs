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
                let web = line.contains("curl ") && line.contains("'${") && !line.contains("shellSingleQuoteEscape(");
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

/// What goes inside the text of an order without quotes of its own, and why it can: numbers, fixed texts of the
/// shell, and the orders that the user writes in the settings (the AI cannot change those).
const TRUSTED: &[(&str, &[&str])] = &[
    ("Directories.qml", &["coverArt", "booruPreviews", "latexOutput", "cliphistDecode"]),
    ("Session.qml", &["Config.options.apps.changePassword", "Config.options.apps.taskManager"]),
    ("GCloudTranslate.qml", &["GoogleCloud.projectId"]),
    (
        "GCloudVision.qml",
        &["GoogleCloud.projectId", "Directories.screenshotTemp", "niceFilePath", "imageBase64FilePath", "payloadFilePath"],
    ),
    // `tell` only with texts written there.
    (
        "ScreenshotAction.qml",
        &[
            "cropToStdout",
            "cropInPlace",
            "cleanup",
            "annotationCommand",
            "uploadAndGetUrl(screenshotPath)",
            "tell(\"Screenshot copied\", \"Paste it wherever you want with Ctrl + V.\")",
            "tell(\"Screenshot copied and saved\", \"\")",
            "tell(\"Text copied\", \"Paste it wherever you want with Ctrl + V.\")",
        ],
    ),
    ("CliphistImage.qml", &["imageDecodeFilePath", "Cliphist.cliphistBinary"]),
    ("AiChat.qml", &["imageDecodeFilePath", "Cliphist.cliphistBinary"]),
    ("TempScreenshotProcess.qml", &["screenshotProc.compression"]),
    ("SidebarLeft.qml", &["cursorX", "cursorY"]),
    ("BluetoothToggle.qml", &["Config.options.apps.bluetooth"]),
    ("BluetoothDialog.qml", &["Config.options.apps.bluetooth"]),
    ("VolumeDialog.qml", &["Config.options.apps.volumeMixer"]),
    ("NetworkToggle.qml", &["Network.ethernet ? Config.options.apps.networkEthernet : Config.options.apps.network"]),
    ("WifiDialog.qml", &["Network.ethernet ? Config.options.apps.networkEthernet : Config.options.apps.network"]),
    ("Cliphist.qml", &["root.cliphistBinary", "entryNumber", "root.pressPasteCommand", "root.pasteDelay"]),
    ("LauncherSearch.qml", &["Config.options.apps.terminal"]),
    ("FirstRunExperience.qml", &["root.firstRunFileContent", "root.firstRunFilePath"]),
];

/// Orders that are not written there but in a variable, one for each file: `next` and the like.
const VARIABLES: &[(&str, &str)] = &[
    ("Session.qml", "next"),
    ("Lock.qml", "batch"),
    ("FpsLimiterContent.qml", "cmd"),
    ("Ai.qml", "shellCommand"),
    ("Cliphist.qml", "pasteCommands"),
    ("LauncherSearch.qml", "root.query"),
];

/// The first argument after `-c`, and the rest of the text.
fn order(text: &str) -> &str {
    let (mut depth, mut quote, mut inner, mut skip) = (0, None, 0, false);
    for (i, c) in text.char_indices() {
        if std::mem::take(&mut skip) {
            continue;
        }
        match (quote, c) {
            (Some(_), '\\') => skip = true,
            // `${…}` inside a template has its own quotes and braces.
            (Some('`'), '{') if inner > 0 || text[..i].ends_with('$') => inner += 1,
            (Some('`'), '}') if inner > 0 => inner -= 1,
            (Some(q), c) if c == q && inner == 0 => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}') if depth == 0 => return &text[..i],
            (None, ')' | ']' | '}') => depth -= 1,
            (None, ',') if depth == 0 => return &text[..i],
            _ => {}
        }
    }
    text
}

/// What is left without its texts nor comments: variables.
fn outside(order: &str) -> String {
    let (mut out, mut quote, mut skip) = (String::new(), None, false);
    for line in order.lines() {
        for (i, c) in line.char_indices() {
            match (quote, c) {
                _ if std::mem::take(&mut skip) => {}
                (Some(_), '\\') => skip = true,
                (Some(q), c) if c == q => quote = None,
                (None, '"' | '\'' | '`') => quote = Some(c),
                (None, '/') if line[i..].starts_with("//") => break,
                (None, c) => out.push(c),
                _ => {}
            }
        }
    }
    out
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

fn unsafe_orders(name: &str, text: &str) -> Vec<String> {
    let text = &text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    let of = |all: &'static [(&str, &[&str])]| all.iter().find(|t| t.0 == name).map_or(&[][..], |t| t.1);
    let mut bad = vec![];
    for (at, mark) in ["\"-c\"", "'-c'", "\"-lc\"", "\"-ic\""].iter().flat_map(|m| text.match_indices(m)) {
        let before = text[..at].trim_end_matches([' ', ',', '\n', '"', '\'']);
        if !["bash", "sh", "fish", "zsh"].iter().any(|s| before.ends_with(s)) {
            continue;
        }
        let rest = text[at + mark.len()..].trim_start_matches([' ', ',', '/', '\n']);
        let order = order(rest).trim();
        // In the other quotes, `${…}` is of the shell.
        for (left, what, right) in pieces(order).into_iter().filter(|_| order.contains('`')) {
            let escaped = what.contains("shellSingleQuoteEscape(") && left == '\'' && right == '\'';
            if !escaped && !of(TRUSTED).contains(&what) {
                bad.push(format!("{name}: ${{{what}}}"));
            }
        }
        let written = !outside(order).contains(char::is_alphabetic);
        let mine = VARIABLES.iter().any(|v| v.0 == name && order.contains(v.1)) || order.starts_with("Config.options.apps.");
        if !written && !mine {
            bad.push(format!("{name}: {order}"));
        }
    }
    bad
}

#[test]
fn orders_take_what_is_foreign_as_arguments() {
    let mut bad = vec![];
    each(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../dots/.config/quickshell"), &mut |p, text| {
        bad.extend(unsafe_orders(&p.file_name().unwrap().to_string_lossy(), text));
    });
    assert!(bad.is_empty(), "pásalo como argumento («$1») o añádelo a TRUSTED con su motivo:\n{}", bad.join("\n"));
    // That it does see them.
    for bad in [
        r#"["bash", "-c", `echo ${title}`]"#,
        r#"["bash", "-c", `echo "${StringUtils.shellSingleQuoteEscape(title)}"`]"#,
        r#"["sh", "-c", "echo " + title]"#,
        r#"["bash", "-c", title]"#,
    ] {
        assert_eq!(unsafe_orders("X.qml", bad).len(), 1, "{bad}");
    }
    let good = r#"["bash", "-c", `echo '${StringUtils.shellSingleQuoteEscape(title)}' "$1"`, "x", title]"#;
    assert!(unsafe_orders("X.qml", good).is_empty());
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
