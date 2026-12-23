//! Programs that are not in the image: drivers, games and the groups the user ticks. Everything here is optional:
//! by the time it runs, the system already starts, and a failure is only a warning.
use crate::{
    Res,
    answers::Answers,
    boot, data,
    install::inside,
    partition::ROOT,
    sys::{Job, check_cancel, write},
    ui::{self, progress, t, warn},
};
use serde_json::{Value, json};
use std::{fs, path::Path, time::Duration};

pub struct Group {
    pub key: &'static str,
    name: (&'static str, &'static str),
    about: (&'static str, &'static str),
    /// Installed, in MiB; approximate.
    size: u64,
    packages: &'static [&'static str],
}

pub const GROUPS: [Group; 6] = [
    Group {
        key: "office",
        name: ("Oficina", "Office"),
        about: (
            "Documentos, hojas de cálculo y presentaciones con LibreOffice",
            "Documents, spreadsheets and slides with LibreOffice",
        ),
        size: 620,
        packages: &["libreoffice-fresh"],
    },
    Group {
        key: "mail",
        name: ("Correo", "Mail"),
        about: ("Correo y calendario con Thunderbird", "Mail and calendar with Thunderbird"),
        size: 250,
        packages: &["thunderbird"],
    },
    Group {
        key: "books",
        name: ("Libros", "Books"),
        about: ("Lectura de libros electrónicos EPUB con Foliate", "Reading of EPUB books with Foliate"),
        size: 190,
        packages: &["foliate"],
    },
    Group {
        key: "images",
        name: ("Imagen", "Images"),
        about: ("Retoque con GIMP y dibujo con Inkscape", "Photo editing with GIMP and drawing with Inkscape"),
        size: 550,
        packages: &["gimp", "inkscape"],
    },
    Group {
        key: "video",
        name: ("Vídeo", "Video"),
        about: ("Montaje con Kdenlive y grabación con OBS", "Editing with Kdenlive and recording with OBS"),
        size: 700,
        packages: &["kdenlive", "obs-studio"],
    },
    Group {
        key: "develop",
        name: ("Programación", "Development"),
        about: ("Compiladores, Git y el editor Kate", "Compilers, Git and the Kate editor"),
        size: 440,
        packages: &["base-devel", "git", "kate"],
    },
];

const NVIDIA: [&str; 4] = ["nvidia-open", "nvidia-utils", "libva-nvidia-driver", "lib32-nvidia-utils"];
const GAMES: [&str; 8] =
    ["steam", "gamescope", "gamemode", "lib32-gamemode", "mangohud", "lib32-mangohud", "lib32-mesa", "lib32-vulkan-icd-loader"];

impl Group {
    pub fn json(&self) -> Value {
        let pick = |p: (&'static str, &'static str)| if ui::english() { p.1 } else { p.0 };
        json!({ "key": self.key, "name": pick(self.name), "about": pick(self.about), "size": self.size << 20, "default": false })
    }
}

pub fn wanted(a: &Answers) -> bool {
    a.nvidia || a.games || !a.packages.is_empty()
}

/// Everything to install, in one go: pacman only downloads and updates the system once.
fn packages(a: &Answers) -> Vec<&'static str> {
    let mut v = vec![];
    if a.nvidia {
        v.extend(NVIDIA);
    }
    if a.games {
        v.extend(GAMES);
        // Steam asks which one to use, and by default takes NVIDIA's.
        let cards = data::drivers();
        for (driver, package) in [("amd", "lib32-vulkan-radeon"), ("intel", "lib32-vulkan-intel")] {
            if cards.iter().any(|c| c == driver) {
                v.push(package);
            }
        }
        if !a.nvidia && !v.iter().any(|p| p.starts_with("lib32-vulkan-") && *p != "lib32-vulkan-icd-loader") {
            v.push("lib32-vulkan-swrast");
        }
    }
    v.extend(GROUPS.iter().filter(|g| a.packages.iter().any(|p| p == g.key)).flat_map(|g| g.packages));
    v
}

pub fn install(a: &Answers) -> Res {
    match download_and_install(a) {
        Ok(()) => Ok(()),
        Err(e) => {
            // Being asked to stop is not a failure of the network.
            check_cancel()?;
            ui::say(json!({ "log": e }));
            if !boot::healthy() {
                inside("mkinitcpio", &["-P"])?;
            }
            warn(t(
                "Liminal OS está instalado, pero no se han podido instalar los programas adicionales. Con conexión, instálalos desde el propio sistema.",
                "Liminal OS is installed, but the additional programs could not be installed. Once online, install them from the system itself.",
            ));
            Ok(())
        }
    }
}

fn pacman(args: &[&str]) -> Vec<String> {
    let all = [&[ROOT, "pacman", "--noconfirm", "--noprogressbar"], args].concat();
    all.into_iter().map(str::to_owned).collect()
}

fn download_and_install(a: &Answers) -> Res {
    if !data::online() {
        return Err(t("No hay conexión a internet.", "There is no internet connection."));
    }
    let packages = packages(a);
    if packages.iter().any(|p| p.starts_with("lib32-") || *p == "steam") {
        multilib()?;
    }
    let slow = Duration::from_secs(3 * 3600);
    Job::new("arch-chroot", &pacman(&["-Sy"])).limit(Duration::from_secs(300)).run()?;
    // The kernel and its modules have to be of the same version, so the whole system is updated.
    let list = Job::new("arch-chroot", &pacman(&[&["-Sup", "--print-format", "%s"], &packages[..]].concat())).run()?;
    let total: u64 = list.lines().filter_map(|l| l.trim().parse::<u64>().ok()).sum();
    room(total)?;
    let cache = Path::new(ROOT).join("var/cache/pacman/pkg");
    let before = size(&cache);
    let mut tick = || {
        if total > 0 {
            progress(0.7 * size(&cache).saturating_sub(before) as f64 / total as f64);
        }
    };
    let get = pacman(&[&["-Suw", "--needed"], &packages[..]].concat());
    Job::new("arch-chroot", &get).limit(slow).on_tick(&mut tick).run()?;
    progress(0.7);
    let mut text = String::new();
    let mut read = |piece: &str| {
        text += piece;
        while let Some((line, rest)) = text.split_once('\n') {
            if let Some(f) = fraction(line) {
                progress(0.7 + 0.3 * f);
            }
            text = rest.to_owned();
        }
    };
    let put = pacman(&[&["-Su", "--needed"], &packages[..]].concat());
    Job::new("arch-chroot", &put).on_text(&mut read).firm().run()?;
    // They have already been used, and take as much as the programs.
    for f in fs::read_dir(&cache).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().contains(".pkg.tar.") {
            let _ = fs::remove_file(f.path());
        }
    }
    Ok(())
}

/// `(3/40) installing steam`
fn fraction(line: &str) -> Option<f64> {
    let (n, of) = line.trim().strip_prefix('(')?.split_once(')')?.0.split_once('/')?;
    let (n, of) = (n.trim().parse::<f64>().ok()?, of.trim().parse::<f64>().ok()?);
    (of > 0.0 && n <= of).then_some(n / of)
}

fn size(dir: &Path) -> u64 {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.map(|f| if f.path().is_dir() { size(&f.path()) } else { f.metadata().map_or(0, |m| m.len()) }).sum()
}

/// The packages, and about three times as much once unpacked.
fn room(download: u64) -> Res {
    let out = Job::new("stat", &["-f", "-c", "%a %S", ROOT]).run()?;
    let mut n = out.split_whitespace().filter_map(|n| n.parse::<u64>().ok());
    let free = n.next().unwrap_or(0).saturating_mul(n.next().unwrap_or(0));
    if free < download.saturating_mul(4) {
        return Err(t("No caben en el disco.", "They don't fit in the disk."));
    }
    Ok(())
}

fn multilib() -> Res {
    let file = Path::new(ROOT).join("etc/pacman.conf");
    let old = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    write(&file, &with_multilib(&old))
}

fn with_multilib(conf: &str) -> String {
    if conf.lines().any(|l| l.trim() == "[multilib]") {
        return conf.into();
    }
    let section = "[multilib]\nInclude = /etc/pacman.d/mirrorlist";
    let off = "#[multilib]\n#Include = /etc/pacman.d/mirrorlist";
    if conf.contains(off) { conf.replacen(off, section, 1) } else { format!("{}\n\n{section}\n", conf.trim_end()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository() {
        let conf = "[core]\nInclude = x\n\n#[multilib]\n#Include = /etc/pacman.d/mirrorlist\n";
        let on = with_multilib(conf);
        assert_eq!(on, "[core]\nInclude = x\n\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n");
        assert_eq!(with_multilib(&on), on);
        assert!(with_multilib("[core]\n").ends_with("\n\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n"));
    }

    #[test]
    fn pacman_progress() {
        assert_eq!(fraction("( 2/40) installing steam"), Some(0.05));
        for bad in ["installing", "(a/b) x", "(3/0) x", "(5/4) x", "(1) x"] {
            assert_eq!(fraction(bad), None, "{bad}");
        }
    }
}
