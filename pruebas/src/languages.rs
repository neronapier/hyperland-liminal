//! The same windows and panels in the languages that need the most room, or that are read from the other side, on a small screen.
use crate::{
    stage::{Look, SMALL, Stage},
    *,
};
use std::{cell::RefCell, collections::BTreeSet, thread};

const LOOKS: [Look; 4] = [
    Look { family: "ii", colors: "oscuro", language: "he_HE", size: SMALL },
    Look { family: "ii", colors: "claro", language: "de_DE", size: SMALL },
    Look { family: "waffle", colors: "claro", language: "he_HE", size: SMALL },
    Look { family: "waffle", colors: "oscuro", language: "de_DE", size: SMALL },
];

/// Put in the text of each family, in the copy that is tested: only Qt knows if one has fitted. Icons are texts too, but not here.
const PROBE: &str = r#"
    Timer {
        // The system is in Spanish and the interface in another language: its dates are of the interface. «May» is also English.
        readonly property bool foreign: {
            const system = Qt.locale();
            if (system.monthName(0) === Qt.locale("LANGUAGE").monthName(0)) return false;
            const words = [];
            for (const f of [Locale.LongFormat, Locale.ShortFormat]) {
                for (let i = 0; i < 12; i++) words.push(system.monthName(i, f).replace(".", ""));
                for (let i = 0; i < 7; i++) words.push(system.dayName(i, f).replace(".", ""));
            }
            return root.text.toLowerCase().split(/[^a-záéíóú]+/).some(w => w !== "may" && words.includes(w));
        }
        readonly property string fault: root.visible && foreign ? "FOREIGN" : !root.visible || root.width <= 0 || "iconSize" in root || !/[^\d\s%.,:]/.test(root.text) ? ""
            : root.truncated && root.implicitWidth > root.width + 1 ? "cortado"
            : root.contentWidth > root.width + 2 || root.contentHeight > root.height + 4 ? "se sale" : ""
        interval: 600
        running: fault !== ""
        onTriggered: console.info("TEXTO\t" + fault + "\t" + root.text.replace(/<[^>]*>/g, "").replace(/\s+/g, " ").slice(0, 90))
    }
}
"#;

const FOREIGN: &str = "fecha en otro idioma";

/// `ii-claro-es_MX-1600x900`
fn look(name: &str) -> Option<Look> {
    let name: &'static str = String::from(name).leak();
    let part: Vec<&str> = name.split('-').collect();
    let [family, colors, language, size] = part[..] else { return None };
    let (w, h) = size.split_once('x')?;
    Some(Look { family, colors, language, size: [w.parse().ok()?, h.parse().ok()?] })
}

fn stage(look: Look) -> Res<Stage> {
    let mut s = Stage::new(look, true)?;
    s.piled = Some(RefCell::default());
    // As who chooses another language only for the interface.
    if look.language == "he_HE" {
        s.env.iter_mut().filter(|e| e.0 == "LANG").for_each(|e| e.1 = "es_PE.UTF-8".into());
    }
    let probe = PROBE.replace("LANGUAGE", look.language).replace("FOREIGN", FOREIGN);
    let dir = s.home().join(".config/quickshell/ii");
    fs::remove_file(&dir).and_then(|()| consent::copy(&shell(), &dir)).map_err(|e| format!("{}: {e}", dir.display()))?;
    for text in ["modules/common/widgets/StyledText.qml", "modules/waffle/looks/WText.qml"] {
        let place = dir.join(text);
        let real = read(&place)?;
        let end = real.trim_end().strip_suffix('}').ok_or_else(|| format!("{text}: no acaba en una llave"))?;
        write(&place, format!("{end}{probe}"))?;
    }
    Ok(s)
}

/// What is wrong with the texts, with the window where it is, and the other faults.
fn faults(look: Look) -> Res<(BTreeSet<String>, Vec<String>)> {
    let s = stage(look)?;
    let bad = windows::walk(&s, &[])?;
    let name = look.name();
    let mut texts = BTreeSet::new();
    for log in files(&left(""), ".log") {
        let file = log.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Some(window) = file.strip_prefix(&format!("{name}-")) else { continue };
        for line in read(&log)?.lines() {
            texts.extend(line.split_once("TEXTO\t").map(|(_, what)| format!("{name}\t{window}\t{what}")));
        }
    }
    texts.extend(s.piled.iter().flat_map(|p| p.borrow().iter().map(|t| format!("{name}\t{t}")).collect::<Vec<_>>()));
    Ok((texts, bad))
}

pub fn check(accept: bool, only: &[&str]) -> Res<bool> {
    let looks: Vec<Look> = if only.is_empty() {
        LOOKS.into()
    } else {
        only.iter().map(|n| look(n).ok_or_else(|| format!("«{n}» no es una combinación"))).collect::<Res<_>>()?
    };
    let lanes = env::var("UMBRA_A_LA_VEZ").ok().and_then(|n| n.parse().ok()).unwrap_or(2_usize).clamp(1, looks.len());
    let results: Vec<_> = thread::scope(|t| {
        let lane = |n| {
            let mine: Vec<Look> = looks.iter().skip(n).step_by(lanes).copied().collect();
            t.spawn(move || mine.into_iter().map(faults).collect::<Vec<_>>())
        };
        let started: Vec<_> = (0..lanes).map(lane).collect();
        started.into_iter().flat_map(|h| h.join().unwrap_or_else(|_| vec![Err("una prueba se ha roto".into())])).collect()
    });
    let (mut now, mut bad) = (BTreeSet::new(), vec![]);
    for r in results {
        let (texts, others) = r?;
        now.extend(texts);
        bad.extend(others);
    }
    let foreign = format!("\t{FOREIGN}\t");
    bad.extend(now.extract_if(.., |t| t.contains(&foreign)).map(|t| t.replace('\t', ": ")));
    let place = own("base/idiomas.txt");
    if accept {
        let head =
            "# Textos que no caben o quedan encima de otro y se dan por buenos. Se rehace con «pruebas idiomas --aceptar».\n";
        write(&place, format!("{head}{}\n", now.iter().cloned().collect::<Vec<_>>().join("\n")))?;
    } else {
        let known = read(&place).unwrap_or_default();
        let known: BTreeSet<&str> = known.lines().collect();
        bad.extend(now.iter().filter(|l| !known.contains(l.as_str())).map(|l| l.replace('\t', ": ")));
    }
    bad.iter().for_each(|l| println!("{l}"));
    println!("idiomas: {} combinaciones, {} fallos, {} textos anotados", looks.len(), bad.len(), now.len());
    Ok(bad.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    /// Where everything is placed by the pixels of the screen, or that has no side.
    const PHYSICAL: &[&str] = &[
        "RegionSelection.qml",
        "WRegionSelectionPanel.qml",
        "Background.qml",
        "WaffleBackground.qml",
        "ScreenCorners.qml",
        "OnScreenKeyboard.qml",
        "ReloadPopup.qml",
        "example.qml",
        "killDialog.qml",
        // Lo llevan dentro
        "PopupToolTip.qml",
        "Bar.qml",
        "VerticalBar.qml",
        "Overlay.qml",
        "Idle.qml",
        "WaffleTaskView.qml",
    ];

    #[test]
    fn every_window_is_mirrored() -> Res {
        let window = Regex::new(r"(?m)^\s*(\w+: )?(property Component \w+: )?(PanelWindow|PopupWindow|FloatingWindow|ApplicationWindow|WlSessionLockSurface) \{")
            .map_err(|e| e.to_string())?;
        let mut bad = vec![];
        for file in files(&shell(), ".qml") {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let text = read(&file)?;
            let mirrored = text.matches("LayoutMirror {}").count()
                + text.matches("LayoutMirroring.enabled: Translation.rightToLeft").count();
            if window.find_iter(&text).count() > mirrored && !PHYSICAL.contains(&name.as_str()) {
                bad.push(name);
            }
        }
        assert!(bad.is_empty(), "sin `LayoutMirror {{}}`: {bad:?}");
        Ok(())
    }

    /// `Qt.locale()` is that of the system, and the interface may be in another language.
    #[test]
    fn dates_are_of_the_interface() -> Res {
        let date = Regex::new(
            r"Qt\.locale\(\)\.(toString|\w*[dD]ayName|\w*[mM]onthName|firstDayOfWeek|amText|pmText)|toLocale(Date|Time)String\((Qt\.locale\(\)|\))",
        )
        .map_err(|e| e.to_string())?;
        let mut bad = vec![];
        for file in files(&shell(), ".qml") {
            if date.is_match(&read(&file)?) {
                bad.push(file.display().to_string());
            }
        }
        assert!(bad.is_empty(), "con `Qt.locale()` en vez de `Translation.locale`: {bad:?}");
        Ok(())
    }

    /// Without it, the first file that uses Material sometimes gives its style to all the others.
    #[test]
    fn controls_come_first() -> Res {
        let first = Regex::new(r"(?m)^import (\S+)").map_err(|e| e.to_string())?;
        for file in files(&shell(), ".qml") {
            let text = read(&file)?;
            if !text.contains("QT_QUICK_CONTROLS_STYLE=") {
                continue;
            }
            let found = first.captures_iter(&text).map(|c| c[1].to_string()).find(|i| i != "QtQuick");
            assert_eq!(found.as_deref(), Some("QtQuick.Controls"), "{}", file.display());
        }
        Ok(())
    }

    #[test]
    fn it_reads_a_combination() {
        assert_eq!(look("ii-claro-es_MX-1366x768").map(|l| l.name()).as_deref(), Some("ii-claro-es-1366"));
        assert!(look("ii-claro").is_none());
    }
}
