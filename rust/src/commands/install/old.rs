//! What is left of older versions in the user's own files.
use super::tree::children;
use crate::util::*;
use std::fs;

/// Scripts that `liminal` replaces, by file name.
pub(super) const REPLACED: [(&str, &str); 38] = [
    ("switchwall.sh", "wallpaper"),
    ("random_konachan_wall.sh", "wallpaper random konachan"),
    ("random_osu_wall.sh", "wallpaper random osu"),
    ("__restore_video_wallpaper.sh", "wallpaper restore"),
    ("generate_colors_material.py", "colors generate"),
    ("scheme_for_image.py", "colors scheme-for"),
    ("applycolor.sh", "colors apply"),
    ("material-code-set-color.sh", "colors apply"),
    ("kde-material-you-colors-wrapper.sh", "kde"),
    ("find-regions-venv.sh", "image regions"),
    ("find_regions.py", "image regions"),
    ("least-busy-region-venv.sh", "image least-busy"),
    ("least_busy_region.py", "image least-busy"),
    ("text-color-venv.sh", "image text-color"),
    ("text_color.py", "image text-color"),
    ("generate-thumbnails-magick.sh", "thumbnails"),
    ("thumbgen-venv.sh", "thumbnails"),
    ("thumbgen.py", "thumbnails"),
    ("hyprconfigurator.py", "hyprconfig"),
    ("gemini-translate.sh", "ai translate"),
    ("gemini-categorize-wallpaper.sh", "ai categorize-wallpaper"),
    ("show-installed-ollama-models.sh", "ai ollama-models"),
    ("show-loaded-ollama-models.sh", "ai loaded-models"),
    ("primary-buffer-query.sh", "ai primary-buffer"),
    ("token-from-key-venv.sh", "screen translate"),
    ("token_from_key.py", "screen translate"),
    ("is_unlocked.sh", "keyring is-unlocked"),
    ("try_lookup.sh", "keyring lookup"),
    ("unlock.sh", "keyring unlock"),
    ("recognize-music.sh", "music recognize"),
    ("record.sh", "record"),
    ("clean-gpu.sh", "gpu clean"),
    ("fuzzel-emoji.sh", "emoji"),
    ("launch_first_available.sh", "launch"),
    ("snip_to_search.sh", "snip-search"),
    ("start_geoclue_agent.sh", "geoclue-agent"),
    ("status.sh", "lock status"),
    ("check-capslock.sh", "lock capslock"),
];

/// Places in the user's own files that run a script of ours that is gone, with what to use instead.
pub(super) fn old_references() -> Vec<String> {
    let mut out = vec![];
    let mut own = vec!["illogical-impulse/config.json".to_owned()];
    for dir in ["hypr", "hypr/custom", "fish/conf.d"] {
        let names = children(&config().join(dir)).unwrap_or_default();
        own.extend(
            names.iter().filter(|n| [".lua", ".conf", ".fish"].iter().any(|e| n.ends_with(e))).map(|n| format!("{dir}/{n}")),
        );
    }
    for rel in own {
        let file = config().join(&rel);
        // Only versions from before the change to Lua read these.
        if let Some(name) = rel.strip_prefix("hypr/custom/").and_then(|n| n.strip_suffix(".conf")) {
            if !file.with_extension("lua").exists() {
                out.push(format!("{}: Hyprland ya no lo lee; pasa su contenido a {name}.lua", file.display()));
            }
            continue;
        }
        let text = fs::read_to_string(&file).unwrap_or_default();
        out.extend(references(&text, |p| config().join(p).exists()).into_iter().filter_map(|(line, name, new)| {
            // The shell translates these by itself.
            let translated = name == "launch_first_available.sh" && (rel.ends_with("/variables.lua") || rel.ends_with(".json"));
            let new = new.map_or("ya no existe y no tiene equivalente".into(), |n| format!("usa «liminal {n}»"));
            (!translated).then(|| format!("{}:{line}: {name}: {new}", file.display()))
        }));
    }
    out
}

/// (line, script, command that replaces it) of the scripts of ours named in a text that do not exist.
pub(super) fn references(text: &str, exists: impl Fn(&str) -> bool) -> Vec<(usize, String, Option<&'static str>)> {
    // By folder too: the user may have scripts with the same names elsewhere.
    let script = regex::Regex::new(concat!(
        r"(?:hypr/hyprland/scripts|hypr/hyprlock|hypr/custom/scripts|matugen/templates/kde",
        r"|quickshell/(?:ii|\$qsConfig|\$\{qsConfig\})/(?:scripts|services/gCloud|translations/tools))",
        r"/[\w./-]*\.(?:sh|py)\b"
    ))
    .expect("expresión fija");
    let mut out = vec![];
    for (i, l) in text.lines().enumerate().filter(|(_, l)| !["#", "--"].iter().any(|c| l.trim_start().starts_with(c))) {
        for path in script.find_iter(l).map(|m| m.as_str()) {
            let name = path.rsplit('/').next().unwrap_or(path);
            // This one is in the user's folder and is still there, but it plays the video of back then.
            let stale = name == "__restore_video_wallpaper.sh";
            if stale || !exists(&path.replace("${qsConfig}", "ii").replace("$qsConfig", "ii")) {
                out.push((i + 1, name.to_owned(), REPLACED.iter().find(|r| r.0 == name).map(|r| r.1)));
            }
        }
    }
    out
}

pub(super) fn advice(old: &[String]) {
    if !old.is_empty() {
        println!("\nATENCIÓN: estos archivos tuyos usan cosas de versiones anteriores que ya no funcionan. Corrígelos a mano:");
        old.iter().for_each(|l| println!("  {l}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacements_exist() {
        for (script, new) in REPLACED {
            let words: Vec<&str> = new.split(' ').collect();
            let (_, used) = crate::cli::find(&words).unwrap_or_else(|| panic!("{script}: {new}"));
            assert!(used == words.len() || new.starts_with("wallpaper random"), "{script}: {new}");
        }
    }

    #[test]
    fn old_scripts_are_found() {
        let text = "\
exec ~/.config/quickshell/$qsConfig/scripts/videos/record.sh --sound
-- exec ~/.config/quickshell/ii/scripts/videos/record.sh
exec ~/bin/record.sh
cmd[update:250] ${XDG_CONFIG_HOME:-$HOME/.config}/hypr/hyprlock/status.sh
a ~/.config/hypr/custom/scripts/__restore_video_wallpaper.sh; ~/.config/hypr/hyprland/scripts/mio.sh
~/.config/hypr/custom/scripts/mio.sh";
        let found = references(text, |p| ["hypr/hyprlock/status.sh", "hypr/custom/scripts/mio.sh"].contains(&p));
        let found: Vec<_> = found.iter().map(|(l, n, c)| (*l, n.as_str(), *c)).collect();
        let restore = (5, "__restore_video_wallpaper.sh", Some("wallpaper restore"));
        assert_eq!(found, [(1, "record.sh", Some("record")), restore, (5, "mio.sh", None)]);
    }
}
