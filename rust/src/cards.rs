//! Graphics cards: which ones there are, and the packages and settings that each one needs. Without anything
//! else of this program, because `liminal`, `liminal-admin` and the installer (os/setup) share this file.
//!
//! Everything here reads a folder that is given to it, so any computer can be described in a test.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const DEVICES: &str = "/sys/bus/pci/devices";
pub const NVIDIA: u32 = 0x10de;
/// The open modules, which are the only ones that Arch packages, start at Turing (GTX 16 and RTX 20, 2018).
/// All the identifiers of the list of the driver are above this one, and all those it calls legacy, below.
const TURING: u32 = 0x1e00;
/// From here to Turing (Maxwell, Pascal and Volta: GTX 750, 900 and 1000), the last driver is the 580 series, that Arch no
/// longer has and is in our repository. The list of that driver has no other card in this range, nor any older one.
const MAXWELL: u32 = 0x1340;
const AMPERE: u32 = 0x2200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    /// `0000:01:00.0`
    pub slot: String,
    pub vendor: u32,
    pub device: u32,
    /// The one that shows the image while the computer starts.
    pub main: bool,
    /// What the kernel drives it with now: `nouveau`, `amdgpu`… Empty if nothing does.
    pub module: String,
}

/// The brand and, for NVIDIA, which driver knows the card: the current one, the 580 series or none that still works.
pub fn kind(vendor: u32, device: u32) -> &'static str {
    match vendor {
        NVIDIA if device >= TURING => "nvidia",
        NVIDIA if device >= MAXWELL => "nvidia-580",
        NVIDIA => "nvidia-legacy",
        0x1002 | 0x1022 => "amd",
        0x8086 => "intel",
        _ => "other",
    }
}

impl Card {
    pub fn kind(&self) -> &'static str {
        kind(self.vendor, self.device)
    }
}

pub fn read(devices: &Path) -> Vec<Card> {
    let mut found = vec![];
    for d in fs::read_dir(devices).into_iter().flatten().flatten() {
        let hex = |f: &str| {
            let text = fs::read_to_string(d.path().join(f)).ok()?;
            u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
        };
        let (Some(class), Some(vendor), Some(device)) = (hex("class"), hex("vendor"), hex("device")) else { continue };
        if class >> 16 != 3 {
            continue;
        }
        let module = fs::read_link(d.path().join("driver")).ok();
        let module = module.and_then(|m| Some(m.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
        let slot = d.file_name().to_string_lossy().into_owned();
        found.push(Card { slot, vendor, device, main: hex("boot_vga") == Some(1), module });
    }
    found.sort_by(|a, b| (!a.main, &a.slot).cmp(&(!b.main, &b.slot)));
    // Nobody says it in some virtual machines.
    if let Some(first) = found.first_mut() {
        first.main = true;
    }
    found
}

pub fn has(cards: &[Card], kind: &str) -> bool {
    cards.iter().any(|c| c.kind() == kind)
}

/// Which driver of NVIDIA is for this computer, as in [`kind`]. They cannot be installed together: the newest card wins.
pub fn wanted(cards: &[Card]) -> Option<&'static str> {
    ["nvidia", "nvidia-580"].into_iter().find(|k| has(cards, k))
}

/// The packages with the libraries of each driver, which say whether it is installed.
const UTILS: [(&str, &str); 2] = [("nvidia", "nvidia-utils"), ("nvidia-580", "nvidia-580xx-utils")];

/// The driver of NVIDIA that is installed, as in [`kind`], and its package.
pub fn driver(installed: &[String]) -> Option<(&'static str, &'static str)> {
    UTILS.into_iter().find(|(_, p)| installed.iter().any(|i| i == p))
}

/// Whether a package is part of any of the two drivers.
pub fn of_driver(package: &str) -> bool {
    let p = package.trim_start_matches("lib32-");
    p.starts_with("nvidia-open") || p.starts_with("nvidia-580xx") || ["nvidia-utils", "opencl-nvidia"].contains(&p)
}

/// The screen hangs from another card, and the NVIDIA one only works when a program asks for it.
pub fn hybrid(cards: &[Card]) -> bool {
    wanted(cards).is_some() && !cards.iter().any(|c| c.main && c.vendor == NVIDIA)
}

/// Kernels with modules in the system: `linux`, `linux-lts`…
pub fn kernels(root: &Path) -> Vec<String> {
    let dirs = fs::read_dir(root.join("usr/lib/modules")).into_iter().flatten().flatten();
    let mut v: Vec<String> = dirs
        .filter_map(|d| fs::read_to_string(d.path().join("pkgbase")).ok())
        .map(|t| t.trim().to_owned())
        .filter(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+@".contains(c)))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The driver of NVIDIA. For the kernels of Arch it comes built and is updated with them; for any other it is
/// built here at each update, and so is always the 580 series.
pub fn driver_packages(cards: &[Card], kernels: &[String]) -> Vec<String> {
    let old = wanted(cards) == Some("nvidia-580");
    let headers = kernels.iter().map(|k| format!("{k}-headers"));
    let mut v: Vec<String> = if old {
        headers.chain(["nvidia-580xx-dkms".into()]).collect()
    } else if kernels.iter().all(|k| k == "linux" || k == "linux-lts") {
        let lts = kernels.iter().any(|k| k == "linux-lts");
        let main = !lts || kernels.iter().any(|k| k == "linux");
        [(main, "nvidia-open"), (lts, "nvidia-open-lts")].into_iter().filter(|p| p.0).map(|p| p.1.to_owned()).collect()
    } else {
        headers.chain(["nvidia-open-dkms".into()]).collect()
    };
    let utils = if old { ["nvidia-580xx-utils", "lib32-nvidia-580xx-utils"] } else { ["nvidia-utils", "lib32-nvidia-utils"] };
    v.extend(utils.into_iter().chain(["libva-nvidia-driver"]).map(String::from));
    if hybrid(cards) {
        v.push("nvidia-prime".into());
    }
    v
}

/// What the official repositories have to play. The rules of the controllers come with Steam, and Proton too.
pub const GAMES: [&str; 9] = [
    "steam",
    "gamescope",
    "gamemode",
    "lib32-gamemode",
    "mangohud",
    "lib32-mangohud",
    "ntsync-autoload",
    "lib32-mesa",
    "lib32-vulkan-icd-loader",
];

/// `driver`: whether the one of NVIDIA is or will be there. Steam asks which Vulkan driver to use, and by default
/// takes that one, so here the right ones are always named.
pub fn game_packages(cards: &[Card], driver: bool) -> Vec<String> {
    let mut v: Vec<String> = GAMES.map(String::from).into();
    let free = |c: &Card| match c.kind() {
        "amd" => Some("radeon"),
        "intel" => Some("intel"),
        "nvidia" if driver => None,
        // With the 580 series too: a new kernel may be too much for it, and then nouveau comes back.
        "nvidia" | "nvidia-580" | "nvidia-legacy" => Some("nouveau"),
        _ => Some("swrast"),
    };
    let mut names: Vec<&str> = cards.iter().filter_map(free).collect();
    if names.is_empty() && !(driver && has(cards, "nvidia")) {
        names.push("swrast");
    }
    names.sort_unstable();
    names.dedup();
    for n in names {
        v.extend([format!("vulkan-{n}"), format!("lib32-vulkan-{n}")]);
    }
    v
}

/// Whether some kernel of the system has the driver that is built here. DKMS does not fail when it cannot.
pub fn built(root: &Path) -> bool {
    let dirs = fs::read_dir(root.join("usr/lib/modules")).into_iter().flatten().flatten();
    dirs.map(|d| d.path()).filter(|d| d.join("pkgbase").is_file()).any(|d| {
        let modules = fs::read_dir(d.join("updates/dkms")).into_iter().flatten().flatten();
        modules.filter_map(|m| m.file_name().into_string().ok()).any(|m| m.starts_with("nvidia.ko"))
    })
}

/// Packages installed, as pacman keeps them: a folder `name-version-release` for each one.
pub fn installed(root: &Path) -> Vec<String> {
    let dirs = fs::read_dir(root.join("var/lib/pacman/local")).into_iter().flatten().flatten();
    dirs.filter_map(|d| d.file_name().to_string_lossy().rsplitn(3, '-').nth(2).map(str::to_owned)).collect()
}

const IMAGE: &str = "etc/mkinitcpio.conf.d/zz-liminal-graphics.conf";
const LOAD: &str = "etc/modules-load.d/liminal-graphics.conf";
const SAVING: &str = "etc/modprobe.d/liminal-graphics.conf";
const SAVING_RULES: &str = "etc/udev/rules.d/80-liminal-graphics.rules";
const NOTE: &str = "# Escrito por Liminal OS según las tarjetas gráficas del equipo.\n";

/// The settings that these cards need, as `(path, text)`; without text, the file is not needed. `driver`: the one that is or
/// will be there, as in [`kind`].
fn files(cards: &[Card], driver: Option<&str>, laptop: bool) -> [(&'static str, Option<String>); 4] {
    let nvidia = cards.iter().any(|c| c.vendor == NVIDIA);
    let driver = driver.filter(|d| wanted(cards) == Some(d));
    // «kms» would put nouveau in the start image, with 110 MB of firmware that fill a boot partition shared with
    // Windows, and it would take the card before the driver of NVIDIA. The other card is still ready from the start if it
    // draws the screen. If it does not, as in a desktop computer whose processor has graphics too, it can wait: it has no
    // screen to ask for the password of the disk on.
    let image = nvidia.then(|| {
        let mut modules: Vec<&str> =
            cards.iter().filter(|c| c.main).map(|c| c.module.as_str()).filter(|m| ["amdgpu", "i915", "xe"].contains(m)).collect();
        modules.sort_unstable();
        modules.dedup();
        let more = if modules.is_empty() { String::new() } else { format!("MODULES+=({})\n", modules.join(" ")) };
        format!("{NOTE}HOOKS=(${{HOOKS[@]/kms/}})\n{more}")
    });
    // In its place, before anything draws on the screen: if it arrived later, it would take it from the login.
    // The 580 series is loaded by `liminal-graphics.service`, which puts nouveau in its place if it cannot be.
    let load = (nvidia && driver != Some("nvidia-580"))
        .then(|| format!("{NOTE}{}\n", if driver.is_some() { "nvidia_drm" } else { "nouveau" }));
    // From Ampere on, laptops turn the card off by themselves when nobody uses it. Turing has to be told.
    let turing = |c: &Card| c.vendor == NVIDIA && (TURING..AMPERE).contains(&c.device);
    let saves = driver == Some("nvidia") && laptop && hybrid(cards) && cards.iter().any(turing);
    let saving = saves.then(|| format!("{NOTE}options nvidia NVreg_DynamicPowerManagement=0x02\n"));
    let rules = saves.then(|| {
        let one = |on: &str, class: &str, value: &str| {
            format!(
                "ACTION==\"{on}\", SUBSYSTEM==\"pci\", ATTR{{vendor}}==\"0x10de\", ATTR{{class}}==\"{class}\", TEST==\"power/control\", ATTR{{power/control}}=\"{value}\"\n"
            )
        };
        let all = [("bind", "auto"), ("unbind", "on")];
        let all = all.iter().flat_map(|(on, v)| ["0x030000", "0x030200"].map(|class| one(on, class, v)));
        all.fold(NOTE.to_owned(), |s, l| s + &l)
    });
    [(IMAGE, image), (LOAD, load), (SAVING, saving), (SAVING_RULES, rules)]
}

/// Leaves the settings as the cards of this computer need. To be called before the packages change: the start
/// image is made again with them.
pub fn configure(root: &Path, cards: &[Card], driver: Option<&str>) -> Result<(), String> {
    for (path, text) in files(cards, driver, laptop()) {
        put(&root.join(path), text.as_deref())?;
    }
    Ok(())
}

fn laptop() -> bool {
    let all = fs::read_dir("/sys/class/power_supply").into_iter().flatten().flatten();
    // The battery of a mouse has `scope` Device.
    all.map(|d| d.path()).any(|p| {
        let is = |f: &str, v: &str| fs::read_to_string(p.join(f)).is_ok_and(|t| t.trim() == v);
        is("type", "Battery") && !is("scope", "Device")
    })
}

const STEAM: &str = "usr/share/applications/steam.desktop";
/// Before the previous one for every program that looks for applications.
const OWN_STEAM: &str = "usr/local/share/applications/steam.desktop";

/// With two cards, Steam and its games go to the NVIDIA one: its entry asks for it (PrefersNonDefaultGPU), but
/// only GNOME and Plasma pay attention. To be called after the packages change.
pub fn steam_entry(root: &Path, cards: &[Card], driver: bool) -> Result<(), String> {
    let own = root.join(OWN_STEAM);
    // One that is not ours is left alone.
    if fs::read_to_string(&own).is_ok_and(|t| !t.starts_with(NOTE)) {
        return Ok(());
    }
    let text = fs::read_to_string(root.join(STEAM)).ok().filter(|_| driver && hybrid(cards));
    let text = text.map(|t| format!("{NOTE}{}", t.replace("Exec=/usr/bin/steam", "Exec=/usr/bin/prime-run /usr/bin/steam")));
    put(&own, text.as_deref())
}

fn put(path: &Path, text: Option<&str>) -> Result<(), String> {
    let error = |e: io::Error| format!("{}: {e}", path.display());
    let Some(text) = text else {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(error(e)),
            _ => Ok(()),
        };
    };
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(error)?;
    }
    // Next to it, so that a cut never leaves half a file. No program reads one that ends like this.
    let mut new = PathBuf::from(path).into_os_string();
    new.push(".new");
    fs::write(&new, text).and_then(|()| fs::rename(&new, path)).map_err(error)
}

/// `[multilib]`, where Steam and the 32-bit libraries of the games are.
pub fn with_multilib(conf: &str) -> String {
    if conf.lines().any(|l| l.trim() == "[multilib]") {
        return conf.into();
    }
    let section = "[multilib]\nInclude = /etc/pacman.d/mirrorlist";
    let off = "#[multilib]\n#Include = /etc/pacman.d/mirrorlist";
    if conf.contains(off) { conf.replacen(off, section, 1) } else { format!("{}\n\n{section}\n", conf.trim_end()) }
}

/// The settings of pacman without our repository; None if it is not there.
pub fn without_ours(conf: &str) -> Option<String> {
    let ours = |l: &str| l.trim() == "[liminal]";
    if !conf.lines().any(ours) {
        return None;
    }
    let mut inside = false;
    let rest = conf.lines().filter(|l| {
        if l.trim_start().starts_with('[') {
            inside = ours(l);
        }
        !inside
    });
    Some(rest.flat_map(|l| [l, "\n"]).collect())
}

/// Whether the packages of Liminal OS can be asked for here: the driver of the old cards is only there.
pub fn own_repository(root: &Path) -> bool {
    fs::read_to_string(root.join("etc/pacman.conf")).is_ok_and(|t| without_ours(&t).is_some())
}

/// The part that pacman has done: `( 3/40) installing steam`.
pub fn fraction(line: &str) -> Option<f64> {
    let (n, of) = line.trim().strip_prefix('(')?.split_once(')')?.0.split_once('/')?;
    let (n, of) = (n.trim().parse::<f64>().ok()?, of.trim().parse::<f64>().ok()?);
    (of > 0.0 && n <= of).then_some(n / of)
}

/// `0000:01:00.0 "VGA compatible controller" "NVIDIA Corporation" "TU117M [GeForce GTX 1650 Mobile]" …`, from `lspci -Dmm`.
pub fn name(lspci: &str, slot: &str) -> String {
    let fields: Vec<&str> = lspci.lines().find(|l| l.starts_with(slot)).map(|l| l.split('"').collect()).unwrap_or_default();
    let (vendor, model) = (fields.get(3).copied().unwrap_or_default(), fields.get(5).copied().unwrap_or_default());
    let inside = |s: &str| s.rsplit_once('[').and_then(|(_, r)| r.split(']').next()).map(str::to_owned);
    let vendor = inside(vendor)
        .unwrap_or_else(|| vendor.split(',').next().unwrap_or_default().trim_end_matches(" Corporation").to_owned());
    format!("{} {}", vendor.split('/').next().unwrap_or_default(), inside(model).unwrap_or(model.into())).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn card(vendor: u32, device: u32, main: bool, module: &str) -> Card {
        Card { slot: String::new(), vendor, device, main, module: module.into() }
    }

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("liminal-cards-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn put(&self, path: &str, text: &str) {
            let p = self.0.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn generations() {
        // Of the list of supported products of the driver 620, and of its legacy ones.
        for (id, k) in [
            (0x1e02, "nvidia"),        // TITAN RTX
            (0x1f9d, "nvidia"),        // GTX 1650 Mobile
            (0x2184, "nvidia"),        // GTX 1660
            (0x1f08, "nvidia"),        // RTX 2060
            (0x2204, "nvidia"),        // RTX 3090
            (0x28e0, "nvidia"),        // RTX 4060 Mobile
            (0x2b85, "nvidia"),        // RTX 5090
            (0x1db1, "nvidia-580"),    // Tesla V100
            (0x1b80, "nvidia-580"),    // GTX 1080
            (0x1c8d, "nvidia-580"),    // GTX 1050 Mobile
            (0x13c2, "nvidia-580"),    // GTX 970
            (0x1381, "nvidia-580"),    // GTX 750
            (0x1340, "nvidia-580"),    // 830M
            (0x1290, "nvidia-legacy"), // GT 730M
            (0x0fc6, "nvidia-legacy"), // GTX 650
            (0x0402, "nvidia-legacy"), // 8600 GT
        ] {
            assert_eq!(kind(NVIDIA, id), k, "{id:x}");
        }
        assert_eq!((kind(0x1002, 0x164e), kind(0x8086, 0xa780), kind(0x1af4, 0x1050)), ("amd", "intel", "other"));
    }

    #[test]
    fn computer() {
        let d = Dir::new("sys");
        for (slot, class, vendor, device, boot, module) in [
            ("0000:01:00.0", "0x030000", "0x10de", "0x1f9d", "0", "nouveau"),
            ("0000:01:00.1", "0x040300", "0x10de", "0x10fa", "", "snd_hda_intel"),
            ("0000:05:00.0", "0x030000", "0x1002", "0x1638", "1", "amdgpu"),
        ] {
            for (f, t) in [("class", class), ("vendor", vendor), ("device", device), ("boot_vga", boot)] {
                d.put(&format!("{slot}/{f}"), &format!("{t}\n"));
            }
            symlink(format!("/x/drivers/{module}"), d.0.join(slot).join("driver")).unwrap();
        }
        d.put("raro/class", "no es un número");
        let c = read(&d.0);
        assert_eq!((c.len(), c[0].kind(), c[0].main, c[1].kind(), c[1].main), (2, "amd", true, "nvidia", false));
        assert_eq!((c[0].module.as_str(), c[1].module.as_str(), hybrid(&c)), ("amdgpu", "nouveau", true));
        assert!(read(Path::new("/no/existe")).is_empty() && !hybrid(&[]));
    }

    #[test]
    fn drivers() {
        let one = [card(NVIDIA, 0x2684, true, "nouveau")];
        let of = |k: &[&str]| driver_packages(&one, &k.iter().map(|k| k.to_string()).collect::<Vec<_>>()).join(" ");
        assert_eq!(of(&["linux"]), "nvidia-open nvidia-utils lib32-nvidia-utils libva-nvidia-driver");
        assert!(of(&["linux", "linux-lts"]).starts_with("nvidia-open nvidia-open-lts nvidia-utils"));
        assert!(of(&["linux-lts"]).starts_with("nvidia-open-lts nvidia-utils"));
        assert!(of(&["linux", "linux-zen"]).starts_with("linux-headers linux-zen-headers nvidia-open-dkms nvidia-utils"));
        let two = [card(0x8086, 0xa780, true, "i915"), card(NVIDIA, 0x2684, false, "")];
        assert!(driver_packages(&two, &["linux".into()]).contains(&"nvidia-prime".into()));
        let old = card(NVIDIA, 0x1b80, true, "nouveau");
        assert_eq!(
            driver_packages(std::slice::from_ref(&old), &["linux".into(), "linux-lts".into()]).join(" "),
            "linux-headers linux-lts-headers nvidia-580xx-dkms nvidia-580xx-utils lib32-nvidia-580xx-utils libva-nvidia-driver"
        );
        // With one of each, the driver of the new one.
        assert!(!driver_packages(&[old, one[0].clone()], &["linux".into()]).join(" ").contains("580xx"));
        let there = |p: &str| driver(&["mesa".to_owned(), p.to_owned()]).map(|d| d.0);
        assert_eq!((there("nvidia-580xx-utils"), there("nvidia-utils"), there("x")), (Some("nvidia-580"), Some("nvidia"), None));
        assert!(of_driver("lib32-nvidia-580xx-utils") && of_driver("nvidia-open-lts") && !of_driver("vulkan-nouveau"));
    }

    #[test]
    fn games() {
        let vulkan = |cards: &[Card], driver| {
            let v = game_packages(cards, driver).into_iter();
            v.filter(|p| p.starts_with("lib32-vulkan-") && p != "lib32-vulkan-icd-loader").collect::<Vec<_>>().join(" ")
        };
        let (amd, old, new) = (card(0x1002, 1, true, ""), card(NVIDIA, 0x1b80, true, ""), card(NVIDIA, 0x2684, true, ""));
        assert_eq!(vulkan(&[amd.clone(), new.clone()], true), "lib32-vulkan-radeon");
        assert_eq!(vulkan(&[amd, new.clone()], false), "lib32-vulkan-nouveau lib32-vulkan-radeon");
        assert_eq!(
            (vulkan(std::slice::from_ref(&new), true), vulkan(&[new], false)),
            (String::new(), "lib32-vulkan-nouveau".into())
        );
        assert_eq!((vulkan(&[old], true), vulkan(&[], true)), ("lib32-vulkan-nouveau".into(), "lib32-vulkan-swrast".into()));
    }

    #[test]
    fn settings() {
        let text = |cards: &[Card], driver: bool, laptop| {
            files(cards, wanted(cards).filter(|_| driver), laptop).map(|f| f.1.unwrap_or_default())
        };
        let (intel, turing) = (card(0x8086, 1, true, "i915"), card(NVIDIA, 0x1f9d, false, "nouveau"));
        assert_eq!(text(std::slice::from_ref(&intel), true, true), ["", "", "", ""]);
        let both = [intel, turing];
        let [image, load, saving, rules] = text(&both, true, true);
        assert!(image.ends_with("HOOKS=(${HOOKS[@]/kms/})\nMODULES+=(i915)\n") && load.ends_with("\nnvidia_drm\n"));
        assert!(saving.contains("=0x02") && rules.matches("power/control}=\"auto\"").count() == 2);
        assert!(text(&both, true, false)[2].is_empty() && text(&both, false, true)[2].is_empty());
        // A desktop computer with the screen on the NVIDIA one, and a processor with graphics that nobody uses.
        let desktop = [card(NVIDIA, 0x2b85, true, "nouveau"), card(0x1002, 0x13c0, false, "amdgpu")];
        let [image, load, saving, rules] = text(&desktop, true, false);
        assert!(!hybrid(&desktop) && !image.contains("MODULES") && load.ends_with("\nnvidia_drm\n"));
        assert!(saving.is_empty() && rules.is_empty());
        assert!(!driver_packages(&desktop, &["linux".into()]).contains(&"nvidia-prime".into()));
        // One without a driver keeps nouveau, whatever is installed.
        for (device, driver) in [(0x0fc6, "nvidia"), (0x0fc6, "nvidia-580"), (0x1b80, "nvidia")] {
            let old = files(&[card(NVIDIA, device, true, "nouveau")], Some(driver), true).map(|f| f.1.unwrap_or_default());
            assert!(old[1].ends_with("\nnouveau\n") && !old[0].contains("MODULES") && old[2].is_empty());
        }
        // The 580 series is loaded apart, and nouveau must not be in its way.
        let pascal = [card(0x8086, 1, true, "i915"), card(NVIDIA, 0x1c8d, false, "nouveau")];
        let [image, load, saving, _] = text(&pascal, true, true);
        assert!(image.contains("/kms/") && load.is_empty() && saving.is_empty());
        assert!(text(&pascal, false, true)[1].ends_with("\nnouveau\n"));
    }

    #[test]
    fn written_and_removed() {
        let d = Dir::new("root");
        let cards = [card(0x1002, 1, true, "amdgpu"), card(NVIDIA, 0x2684, false, "nouveau")];
        d.put(STEAM, "[Desktop Entry]\nExec=/usr/bin/steam %U\n\n[Desktop Action Store]\nExec=/usr/bin/steam steam://store\n");
        configure(&d.0, &cards, Some("nvidia")).unwrap();
        steam_entry(&d.0, &cards, true).unwrap();
        let own = fs::read_to_string(d.0.join(OWN_STEAM)).unwrap();
        assert!(
            own.contains("\nExec=/usr/bin/prime-run /usr/bin/steam %U\n")
                && own.contains("prime-run /usr/bin/steam steam://store")
        );
        assert!(d.0.join(IMAGE).is_file() && d.0.join(LOAD).is_file());
        configure(&d.0, &cards[..1], Some("nvidia")).unwrap();
        steam_entry(&d.0, &cards, false).unwrap();
        assert!(!d.0.join(IMAGE).exists() && !d.0.join(LOAD).exists() && !d.0.join(OWN_STEAM).exists());
        d.put(OWN_STEAM, "[Desktop Entry]\nName=Mío\n");
        steam_entry(&d.0, &cards, true).unwrap();
        assert!(fs::read_to_string(d.0.join(OWN_STEAM)).unwrap().contains("Mío"));
    }

    #[test]
    fn system() {
        let d = Dir::new("pacman");
        for p in ["nvidia-utils-620.85.02-1", "lib32-mesa-1:26.3.3-1", "linux-7.3.9.arch1-1"] {
            d.put(&format!("var/lib/pacman/local/{p}/desc"), "");
        }
        d.put("var/lib/pacman/local/ALPM_DB_VERSION", "9");
        d.put("usr/lib/modules/7.3.9-arch1-1/pkgbase", "linux\n");
        d.put("usr/lib/modules/7.0-x/pkgbase", "a b; rm\n");
        let mut all = installed(&d.0);
        all.sort();
        assert!(!built(&d.0));
        d.put("usr/lib/modules/7.3.9-arch1-1/updates/dkms/nvidia.ko.zst", "");
        assert!(built(&d.0));
        assert_eq!((all.join(" ").as_str(), kernels(&d.0)), ("lib32-mesa linux nvidia-utils", vec!["linux".to_owned()]));
    }

    #[test]
    fn repository() {
        let conf = "[core]\nInclude = x\n\n#[multilib]\n#Include = /etc/pacman.d/mirrorlist\n";
        let on = with_multilib(conf);
        assert_eq!(on, "[core]\nInclude = x\n\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n");
        assert_eq!(with_multilib(&on), on);
        assert_eq!(
            without_ours("[options]\nA\n[liminal]\nServer = x\n\n[otro]\nB\n").as_deref(),
            Some("[options]\nA\n[otro]\nB\n")
        );
        assert_eq!(without_ours("[core]\n#[liminal]\n"), None);
        assert!(with_multilib("[core]\n").ends_with("\n\n[multilib]\nInclude = /etc/pacman.d/mirrorlist\n"));
    }

    #[test]
    fn pacman_progress() {
        assert_eq!(fraction("( 2/40) installing steam"), Some(0.05));
        for bad in ["installing", "(a/b) x", "(3/0) x", "(5/4) x", "(1) x"] {
            assert_eq!(fraction(bad), None, "{bad}");
        }
    }

    #[test]
    fn names() {
        let l = "0000:01:00.0 \"VGA compatible controller\" \"NVIDIA Corporation\" \"TU117M [GeForce GTX 1650 Mobile / Max-Q]\" -ra1\n0000:06:00.0 \"VGA compatible controller\" \"Advanced Micro Devices, Inc. [AMD/ATI]\" \"Renoir\" -rc6\n";
        assert_eq!(name(l, "0000:01:00.0"), "NVIDIA GeForce GTX 1650 Mobile / Max-Q");
        assert_eq!(name("00:01.0 \"VGA\" \"Red Hat, Inc.\" \"Virtio GPU\"", "00:01.0"), "Red Hat Virtio GPU");
        assert_eq!(name(l, "0000:06:00.0"), "AMD Renoir");
    }
}
