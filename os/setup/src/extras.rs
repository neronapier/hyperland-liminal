//! Programs that are not in the image: drivers, games and the groups the user ticks. Everything here is optional:
//! by the time it runs, the system is complete, and a failure is only a warning.
use crate::{
    Res,
    answers::Answers,
    boot,
    cards::{self, Card},
    data,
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
    /// In MiB, with what the image does not bring of what they need. They change with every version: they are only a guide.
    download: u64,
    /// Once installed.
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
        download: 172,
        size: 600,
        packages: &["libreoffice-fresh"],
    },
    Group {
        key: "mail",
        name: ("Correo", "Mail"),
        about: ("Correo y calendario con Thunderbird", "Mail and calendar with Thunderbird"),
        download: 91,
        size: 334,
        packages: &["thunderbird"],
    },
    Group {
        key: "books",
        name: ("Libros", "Books"),
        about: ("Lectura de libros electrónicos EPUB con Foliate", "Reading of EPUB books with Foliate"),
        download: 58,
        size: 233,
        packages: &["foliate"],
    },
    Group {
        key: "images",
        name: ("Imagen", "Images"),
        about: ("Retoque con GIMP y dibujo con Inkscape", "Photo editing with GIMP and drawing with Inkscape"),
        download: 99,
        size: 664,
        packages: &["gimp", "inkscape"],
    },
    Group {
        key: "video",
        name: ("Vídeo", "Video"),
        about: ("Montaje con Kdenlive y grabación con OBS", "Editing with Kdenlive and recording with OBS"),
        download: 298,
        size: 973,
        packages: &["kdenlive", "obs-studio"],
    },
    Group {
        key: "develop",
        name: ("Programación", "Development"),
        about: ("Compiladores, Git y el editor Kate", "Compilers, Git and the Kate editor"),
        download: 109,
        size: 473,
        packages: &["base-devel", "git", "kate"],
    },
];

impl Group {
    pub fn json(&self) -> Value {
        let pick = |p: (&'static str, &'static str)| if ui::english() { ui::spoken(p.1) } else { p.0.to_owned() };
        let (download, size) = (self.download << 20, self.size << 20);
        json!({ "key": self.key, "name": pick(self.name), "about": pick(self.about), "download": download, "size": size, "default": false })
    }
}

/// The same for what is not in a group.
pub fn sizes() -> Value {
    let one = |download: u64, size: u64| json!({ "download": download << 20, "size": size << 20 });
    json!({ "nvidia": one(558, 1961), "nvidia-580": one(567, 2114), "games": one(166, 609), "letters": one(188, 298) })
}

pub fn wanted(a: &Answers) -> bool {
    a.nvidia || a.games || !a.packages.is_empty() || (east_asian(&a.locale) && data::online())
}

/// The letters in the image are enough to read a website, not to live with them every day.
fn east_asian(locale: &str) -> bool {
    ["ja", "ko", "zh"].iter().any(|l| locale.split(['_', '.']).next() == Some(l))
}

/// The driver of NVIDIA, only if there is a card for it: without one, it would leave the others without theirs.
fn driver(a: &Answers, found: &[Card]) -> Option<&'static str> {
    cards::wanted(found).filter(|_| a.nvidia)
}

/// Everything to install, in one go: pacman only downloads and updates the system once.
fn packages_of(a: &Answers, found: &[Card], driver: Option<&str>) -> Vec<String> {
    let mut v = vec![];
    if driver.is_some() {
        v.extend(cards::driver_packages(found, &cards::kernels(Path::new(ROOT))));
    }
    if a.games {
        v.extend(cards::game_packages(found, driver == Some("nvidia")));
    }
    if east_asian(&a.locale) {
        v.push("noto-fonts-cjk".to_owned());
    }
    let chosen = GROUPS.iter().filter(|g| a.packages.iter().any(|p| p == g.key));
    v.extend(chosen.flat_map(|g| g.packages).map(|p| p.to_string()));
    v
}

pub fn install(a: &Answers) -> Res {
    let found = data::cards();
    let done = download_and_install(a, &found);
    let _ = fs::remove_file(Path::new(ROOT).join(REST));
    match done {
        Ok(()) => Ok(()),
        Err(e) => {
            // Being asked to stop is not a failure of the network.
            check_cancel()?;
            ui::say(json!({ "log": &e }));
            // As the packages have ended up: without the driver, the card needs the free one.
            let root = Path::new(ROOT);
            let there = cards::driver(&cards::installed(root)).map(|d| d.0);
            cards::configure(root, &found, there)?;
            if driver(a, &found).is_some() || !boot::healthy() {
                inside("mkinitcpio", &["-P"])?;
            }
            // New lists with old packages would break the first program that is installed.
            if there.is_none() {
                let _ = fs::remove_dir_all(root.join("var/lib/pacman/sync"));
            }
            // What pacman, which speaks English here, and the system say.
            let full = ["too full", "not enough free disk space", "No space left on device"].iter().any(|s| e.contains(s));
            warn(if full {
                t(
                    "Liminal OS está instalado, pero los programas adicionales no caben en el disco. Libera espacio e instálalos desde el propio sistema.",
                    "Liminal OS is installed, but the additional programs do not fit on the disk. Free some space and install them from the system itself.",
                )
            } else {
                t(
                    "Liminal OS está instalado, pero no se han podido instalar los programas adicionales. Con conexión, instálalos desde el propio sistema.",
                    "Liminal OS is installed, but the additional programs could not be installed. Once online, install them from the system itself.",
                )
            });
            Ok(())
        }
    }
}

/// The settings of pacman without our repository, while its server does not answer. Pacman would not install anything else.
const REST: &str = "etc/pacman.d/.liminal-setup.conf";

fn pacman(args: &[&str], packages: &[String]) -> Vec<String> {
    let rest = format!("/{REST}");
    let conf: &[&str] = if Path::new(ROOT).join(REST).is_file() { &["--config", &rest] } else { &[] };
    let all = [&[ROOT, "pacman", "--noconfirm", "--noprogressbar"], conf, args].concat();
    all.into_iter().map(str::to_owned).chain(packages.iter().cloned()).collect()
}

fn download_and_install(a: &Answers, found: &[Card]) -> Res {
    if !data::online() {
        return Err(t("No hay conexión a internet.", "There is no internet connection."));
    }
    let mut driver = driver(a, found);
    let mut packages = packages_of(a, found, driver);
    if packages.iter().any(|p| p.starts_with("lib32-") || *p == "steam") {
        multilib()?;
    }
    let slow = Duration::from_secs(3 * 3600);
    lists()?;
    if driver == Some("nvidia-580") && !known("nvidia-580xx-dkms") {
        free_one(t(
            "El repositorio de Liminal OS, donde está el controlador de NVIDIA para esta tarjeta, no responde.",
            "The repository of Liminal OS, where the NVIDIA driver for this card is, does not answer.",
        ));
        driver = None;
        packages = packages_of(a, found, None);
    }
    // The kernel and its modules have to be of the same version, so the whole system is updated.
    let list = Job::new("arch-chroot", &pacman(&["-Sup", "--print-format", "%s"], &packages)).run()?;
    let total: u64 = list.lines().filter_map(|l| l.trim().parse::<u64>().ok()).sum();
    room(total)?;
    let cache = Path::new(ROOT).join("var/cache/pacman/pkg");
    let before = size(&cache);
    let mut tick = || {
        if total > 0 {
            progress(0.7 * size(&cache).saturating_sub(before) as f64 / total as f64);
        }
    };
    let get = pacman(&["-Suw", "--needed"], &packages);
    // A server that goes silent for ten seconds is enough for pacman to give up. What has arrived is not downloaded again.
    let mut left = 3;
    while let Err(e) = Job::new("arch-chroot", &get).limit(slow).on_tick(&mut tick).run() {
        check_cancel()?;
        left -= 1;
        if left == 0 || !data::online() {
            return Err(e);
        }
        ui::say(json!({ "log": e }));
    }
    progress(0.7);
    let mut text = String::new();
    let mut read = |piece: &str| {
        text += piece;
        while let Some((line, rest)) = text.split_once('\n') {
            if let Some(f) = cards::fraction(line) {
                progress(0.7 + 0.3 * f);
            }
            text = rest.to_owned();
        }
    };
    // Before, because the packages make the start image again.
    let root = Path::new(ROOT);
    cards::configure(root, found, driver)?;
    let put = pacman(&["-Su", "--needed"], &packages);
    Job::new("arch-chroot", &put).on_text(&mut read).firm().run()?;
    if driver == Some("nvidia-580") && !cards::built(root) {
        free_one(t(
            "El controlador de NVIDIA para esta tarjeta no se ha podido preparar para el núcleo de este sistema.",
            "The NVIDIA driver for this card could not be built for the kernel of this system.",
        ));
        let gone: Vec<String> = cards::installed(root).into_iter().filter(|p| cards::of_driver(p)).collect();
        Job::new("arch-chroot", &pacman(&["-Rs"], &gone)).firm().run()?;
        driver = None;
        cards::configure(root, found, None)?;
        inside("mkinitcpio", &["-P"])?;
    }
    cards::steam_entry(root, found, driver.is_some())?;
    if a.games {
        // It lets the performance be changed while playing, without asking for a password.
        inside("gpasswd", &["-a", &a.user, "gamemode"])?;
    }
    // They have already been used, and take as much as the programs.
    for f in fs::read_dir(&cache).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().contains(".pkg.tar.") {
            let _ = fs::remove_file(f.path());
        }
    }
    Ok(())
}

/// The lists of the repositories. If the one that does not answer is ours, the rest go on without it.
fn lists() -> Res {
    let root = Path::new(ROOT);
    let get = || Job::new("arch-chroot", &pacman(&["-Sy"], &[])).limit(Duration::from_secs(300)).run().map(drop);
    let _ = fs::remove_file(root.join(REST));
    let done = get();
    if done.is_ok() && (!cards::own_repository(root) || root.join("var/lib/pacman/sync/liminal.db").exists()) {
        return Ok(());
    }
    check_cancel()?;
    let conf = fs::read_to_string(root.join("etc/pacman.conf")).unwrap_or_default();
    let Some(rest) = cards::without_ours(&conf) else { return done };
    write(&root.join(REST), &rest)?;
    get()
}

/// Whether a package is in the lists.
fn known(package: &str) -> bool {
    Job::new("arch-chroot", &pacman(&["-Si"], &[package.to_owned()])).run().is_ok()
}

fn free_one(why: String) {
    let rest = t(
        "Se usa el libre, ya incluido. Podrás probar de nuevo en Configuración › Juegos.",
        "The free one, already included, is used. You can try again in Settings › Games.",
    );
    warn(format!("{why} {rest}"));
}

fn size(dir: &Path) -> u64 {
    let files = fs::read_dir(dir).into_iter().flatten().flatten();
    files.map(|f| if f.path().is_dir() { size(&f.path()) } else { f.metadata().map_or(0, |m| m.len()) }).sum()
}

/// The packages, and about four times as much once unpacked.
fn room(download: u64) -> Res {
    let out = Job::new("stat", &["-f", "-c", "%a %S", ROOT]).run()?;
    let mut n = out.split_whitespace().filter_map(|n| n.parse::<u64>().ok());
    let free = n.next().unwrap_or(0).saturating_mul(n.next().unwrap_or(0));
    if free < download.saturating_mul(5) {
        return Err(t("No caben en el disco.", "They don't fit in the disk."));
    }
    Ok(())
}

fn multilib() -> Res {
    let file = Path::new(ROOT).join("etc/pacman.conf");
    let old = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    write(&file, &cards::with_multilib(&old))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters() {
        assert!(["ja_JP.UTF-8", "ko_KR.UTF-8", "zh_CN.UTF-8", "zh_TW.UTF-8"].into_iter().all(east_asian));
        assert!(!["es_PE.UTF-8", "zu_ZA.UTF-8", "jam_JM.UTF-8", ""].into_iter().any(east_asian));
    }
    use crate::answers::tests::sample;

    #[test]
    fn chosen() {
        let card = |vendor, device, module: &str| Card { vendor, device, main: true, module: module.into(), ..Card::default() };
        let all = sample(json!({"nvidia":true,"games":true,"packages":["mail"]}));
        let of = |device, driver| packages_of(&all, &[card(0x10de, device, "nouveau")], driver).join(" ");
        let new = of(0x2684, Some("nvidia"));
        assert!(
            new.contains("nvidia-open")
                && new.contains("steam")
                && new.ends_with("thunderbird")
                && !new.contains("lib32-vulkan-nouveau")
        );
        // The window does not offer it, but an old card must never end up without its driver.
        let old = [card(0x10de, 0x0fc6, "nouveau")];
        assert_eq!(driver(&all, &old), None);
        let old = packages_of(&all, &old, None).join(" ");
        assert!(!old.contains("nvidia") && old.contains("lib32-vulkan-nouveau"));
        assert_eq!(driver(&all, &[card(0x10de, 0x1b80, "nouveau")]), Some("nvidia-580"));
        let pascal = of(0x1b80, Some("nvidia-580"));
        assert!(
            pascal.contains("nvidia-580xx-dkms") && pascal.contains("lib32-vulkan-nouveau") && !pascal.contains("nvidia-open")
        );
    }
}
