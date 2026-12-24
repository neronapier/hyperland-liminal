//! What is wrong with a system that is mounted in `ROOT`. It only reads, so it also says whether a repair has gone well.
use super::{BOOTS, Copy, Open, SIGNED, at, hibernated, short, text};
use crate::{
    boot::{FALLBACK, GRUB_OWN, HOOKS, NAME, SYSTEMD_OWN},
    data,
    disks::MIB,
    hibernation,
    partition::ROOT,
    probe, signing,
    sys::ask,
    ui::t,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// Without the files of these there is no startup, no desktop or no way of repairing it from inside.
const VITAL: [&str; 24] = [
    "glibc",
    "bash",
    "coreutils",
    "util-linux",
    "util-linux-libs",
    "systemd",
    "systemd-libs",
    "systemd-sysvcompat",
    "kmod",
    "pam",
    "dbus-broker",
    "linux",
    "mkinitcpio",
    "mkinitcpio-busybox",
    "btrfs-progs",
    "cryptsetup",
    "networkmanager",
    "sddm",
    "hyprland",
    "quickshell",
    "liminal",
    "liminal-os",
    "limine",
    "grub",
];

#[derive(PartialEq, Clone, Copy)]
enum Level {
    /// The computer does not start, or not well, because of it.
    Fault,
    /// It is not what stops it, or the repair cannot do anything about it.
    Note,
    /// Continuing can make it worse.
    Danger,
}

/// The files that are wrong, by the package that brings them.
pub type Damaged = BTreeMap<String, BTreeSet<String>>;

struct Problem {
    key: &'static str,
    level: Level,
    text: String,
}

pub struct Report {
    problems: Vec<Problem>,
    pub loader: String,
    pub menu_good: bool,
    /// Lines of fstab whose disk is not there, by what they say.
    pub absent: Vec<String>,
    pub damaged: Damaged,
    pub full: bool,
    /// The copy from before a change that was cut.
    cut: Option<String>,
}

impl Report {
    fn add(&mut self, key: &'static str, level: Level, text: String) {
        self.problems.push(Problem { key, level, text });
    }

    fn has(&self, key: &str) -> bool {
        self.problems.iter().any(|p| p.key == key)
    }

    pub fn faults(&self) -> impl Iterator<Item = &str> {
        self.problems.iter().filter(|p| p.level == Level::Fault).map(|p| p.text.as_str())
    }

    /// What has to be known after repairing it.
    pub fn notes(&self) -> impl Iterator<Item = &str> {
        self.problems.iter().filter(|p| p.level != Level::Fault && p.key != "other").map(|p| p.text.as_str())
    }

    pub fn names(&self) -> String {
        self.damaged.keys().map(String::as_str).collect::<Vec<_>>().join(", ")
    }

    fn steps(&self, o: &Open) -> Vec<String> {
        let mut s = vec![];
        if self.has("hibernated") {
            s.push(t(
                "Descartar lo que quedó abierto al hibernar, para poder escribir en el disco",
                "Discard what was left open when hibernating, so that the disk can be written to",
            ));
        }
        if o.table.is_empty() {
            s.push(t("Escribir de nuevo la lista de discos del sistema", "Write the list of disks of the system again"));
        } else if o.adopted {
            s.push(t("Usar la partición de arranque que hay ahora", "Use the boot partition that there is now"));
        }
        if !self.absent.is_empty() {
            s.push(t("No esperar al encender a los discos que faltan", "Not wait at startup for the disks that are missing"));
        }
        if self.full {
            s.push(t(
                "Vaciar las descargas de programas ya instalados, para hacer sitio",
                "Empty the downloads of programs already installed, to make room",
            ));
        }
        if !self.damaged.is_empty() {
            let names = self.names();
            s.push(t(
                &format!("Recuperar los archivos perdidos o dañados de: {names}"),
                &format!("Recover the missing or damaged files of: {names}"),
            ));
        }
        s.push(t(
            "Rehacer el núcleo y su imagen de inicio para este equipo",
            "Make the kernel and its startup image again for this computer",
        ));
        let loader = name(&self.loader);
        s.push(t(
            &format!("Poner otra vez el gestor de arranque, {loader}"),
            &format!("Install the boot loader, {loader}, again"),
        ));
        if signing::signed() {
            s.push(t("Firmarlo todo con las claves de tu equipo", "Sign everything with the keys of your computer"));
        }
        s.push(t("Poner Liminal OS el primero en el arranque del equipo", "Put Liminal OS first in the startup of the computer"));
        s
    }

    pub fn json(&self, o: &Open, copies: &[Copy]) -> Value {
        let level = |l| match l {
            Level::Fault => "fault",
            Level::Note => "note",
            Level::Danger => "danger",
        };
        let problems: Vec<Value> =
            self.problems.iter().map(|p| json!({ "key": p.key, "level": level(p.level), "text": p.text })).collect();
        let shown = |c: &Copy| {
            let packages: Vec<&str> = c.info["packages"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            json!({ "id": c.id, "time": c.info["time"], "reason": c.info["reason"], "packages": packages })
        };
        // The one from before what was cut. If only some files are missing, the newest one.
        let cut = self.cut.as_ref().filter(|id| copies.iter().any(|c| c.id == **id)).cloned();
        let newest = || copies.first().filter(|_| !self.damaged.is_empty() || usual().is_none()).map(|c| c.id.clone());
        json!({
            "computer": short(&text("etc/hostname")),
            "loader": name(&self.loader),
            "signed": signing::signed(),
            "problems": problems,
            "steps": self.steps(o),
            "copies": copies.iter().map(shown).collect::<Vec<_>>(),
            "suggested": cut.or_else(newest).unwrap_or_default(),
            // Without a boot partition there is nowhere to write.
            "possible": o.esp.is_some() && o.esp_error.is_empty(),
        })
    }
}

fn name(loader: &str) -> &str {
    match loader {
        "limine" => "Limine",
        "grub" => "GRUB",
        l => l,
    }
}

pub fn no_boot(o: &Open) -> String {
    if o.esp.is_some() {
        return t(
            "La partición de arranque está dañada y no se puede leer. La reparación no formatea nada, así que no puede seguir: copia tus archivos a otro disco, desde Archivos, e instala Liminal OS otra vez.",
            "The boot partition is damaged and cannot be read. The repair does not format anything, so it cannot go on: copy your files to another disk, from Files, and install Liminal OS again.",
        );
    }
    t(
        "El disco ya no tiene una partición de arranque que se pueda usar. La reparación no crea ni formatea particiones, así que no puede seguir: copia tus archivos a otro disco, desde Archivos, e instala Liminal OS otra vez.",
        "The disk no longer has a boot partition that can be used. The repair neither creates nor formats partitions, so it cannot go on: copy your files to another disk, from Files, and install Liminal OS again.",
    )
}

pub struct Kernel {
    pub package: String,
    pub version: String,
}

impl Kernel {
    /// The one that its package brings.
    pub fn file(&self) -> PathBuf {
        at("usr/lib/modules").join(&self.version).join("vmlinuz")
    }
}

/// Those that some package has put there. A cut can leave others.
pub fn kernels() -> Vec<Kernel> {
    let one = |f: fs::DirEntry| {
        let version = f.file_name().into_string().ok()?;
        let package = probe::small_text(&f.path().join("pkgbase"))?.trim().to_owned();
        let plain = !package.is_empty() && package.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.+@".contains(&b));
        let whole =
            plain && !package.starts_with(['-', '.']) && fs::metadata(f.path().join("vmlinuz")).is_ok_and(|m| m.len() > MIB);
        (whole && hibernation::installed(Path::new(ROOT), &version)).then_some(Kernel { package, version })
    };
    let mut all: Vec<Kernel> = fs::read_dir(at("usr/lib/modules")).into_iter().flatten().flatten().filter_map(one).collect();
    all.sort_by(|a, b| a.package.cmp(&b.package));
    all
}

/// The one that the menus start by themselves.
pub fn usual() -> Option<Kernel> {
    kernels().into_iter().find(|k| k.package == "linux")
}

/// The last word of the order of a hook that the installer wrote.
fn hook(name: &str) -> Option<String> {
    let all = text(&format!("{HOOKS}/{name}.hook"));
    let order = all.lines().find_map(|l| l.strip_prefix("Exec = "))?.to_owned();
    order.split_whitespace().last().map(str::to_owned)
}

fn has_package(name: &str) -> bool {
    let all = fs::read_dir(at("var/lib/pacman/local")).into_iter().flatten().flatten();
    // `limine-1.0-1`, and not `limine-tools-1.0-1`.
    all.filter_map(|f| f.file_name().into_string().ok())
        .any(|f| f.strip_prefix(name).and_then(|r| r.strip_prefix('-')).is_some_and(|r| r.matches('-').count() == 1))
}

/// Which one the system uses, known without `/boot`, that can be empty.
pub fn loader() -> String {
    let by_hook = [("90-liminal-limine", "limine"), ("91-liminal-grub", "grub")];
    let found = by_hook.into_iter().find(|(h, _)| hook(h).is_some()).map(|(_, l)| l);
    let menus = || at("boot/loader/entries/liminal.conf").is_file().then_some("systemd-boot");
    let package = || ["limine", "grub"].into_iter().find(|p| has_package(p));
    found.or_else(menus).or_else(package).unwrap_or("systemd-boot").into()
}

/// Whether its boot partition is only for this system. If not, the files of the others are left alone.
pub fn alone(loader: &str, folder: &str) -> bool {
    let others = || {
        let all = fs::read_dir(at(folder).join("EFI")).into_iter().flatten().flatten();
        let known = ["boot", "liminal", "systemd", "linux"];
        all.filter(|f| f.path().is_dir()).any(|f| {
            let name = f.file_name().to_string_lossy().to_lowercase();
            !known.contains(&name.trim_end_matches(".nuevo"))
        })
    };
    match loader {
        "limine" => hook("90-liminal-limine").map_or_else(|| !others(), |app| app.ends_with(FALLBACK)),
        "grub" if hook("91-liminal-grub").is_some() => hook("92-liminal-grub-loader").is_some(),
        _ => !others(),
    }
}

/// What the firmware starts, in the boot partition.
fn app(loader: &str, alone: bool) -> &'static str {
    match (loader, alone) {
        ("limine" | "grub", true) => FALLBACK,
        ("limine", false) => "/EFI/liminal/BOOTX64.EFI",
        ("grub", false) => GRUB_OWN,
        _ => SYSTEMD_OWN,
    }
}

/// What the usual entry of the menu tells the kernel, if it is there and it is of this system. The ones that are signed are made
/// from others, that are looked at first.
pub fn options(o: &Open, loader: &str) -> Option<String> {
    let folder = o.esp.as_ref().map_or("boot", |(_, at)| at.trim_start_matches('/')).to_owned();
    let signed = signing::signed();
    let menu = match loader {
        "limine" => {
            let own = if alone(loader, &folder) { "limine.conf" } else { "EFI/liminal/limine.conf" };
            limine_options(&text(&if signed { format!("{SIGNED}/limine.conf") } else { format!("{folder}/{own}") }))
        }
        "grub" => {
            let file = fs::read(at("boot/grub/grub.cfg")).unwrap_or_default();
            grub_options(&String::from_utf8_lossy(&file)).filter(|_| at("etc/default/grub").is_file())
        }
        _ => {
            let dir = if signed { format!("{SIGNED}/entries") } else { format!("{folder}/loader/entries") };
            let all = text(&format!("{dir}/liminal.conf"));
            let kernel = all.lines().any(|l| l.trim() == "linux /vmlinuz-linux");
            all.lines().find_map(|l| l.strip_prefix("options ")).filter(|_| kernel).map(|l| l.trim().to_owned())
        }
    };
    menu.filter(|m| starts(m, &o.id, if o.luks() { &o.part.uuid } else { "" }))
}

/// `luks`: identifier of its encrypted partition, or empty.
fn starts(options: &str, id: &str, luks: &str) -> bool {
    let find = |key: &str| options.split_whitespace().find_map(|w| w.strip_prefix(key));
    let opened = find("rd.luks.name=").or_else(|| find("rd.luks.uuid="));
    match (opened, luks) {
        (Some(o), l) if !l.is_empty() => {
            o.split('=').next().is_some_and(|o| o.eq_ignore_ascii_case(l)) && find("root=").is_some()
        }
        (Some(_), _) => false,
        (None, l) if !l.is_empty() => false,
        // Written by hand in another way: whoever did it knew why.
        _ => find("root=").is_some_and(|r| r.strip_prefix("UUID=").is_none_or(|r| r.eq_ignore_ascii_case(id))),
    }
}

/// Of the first entry that starts the usual kernel, and not one of a copy.
fn limine_options(menu: &str) -> Option<String> {
    let mut entry = false;
    for l in menu.lines() {
        if l.starts_with('/') {
            entry = false;
        }
        let Some((key, value)) = l.trim().split_once(':') else { continue };
        match key.trim() {
            "path" | "kernel_path" => entry = value.trim().split('#').next() == Some("boot():/vmlinuz-linux"),
            "cmdline" if entry => return Some(value.trim().to_owned()),
            _ => {}
        }
    }
    None
}

fn grub_options(menu: &str) -> Option<String> {
    menu.lines().find_map(|l| {
        let (path, options) = l.trim().strip_prefix("linux")?.trim().split_once(char::is_whitespace)?;
        path.ends_with("/vmlinuz-linux").then(|| options.split_whitespace().collect::<Vec<_>>().join(" "))
    })
}

/// The menu of the firmware.
pub fn entries() -> String {
    ask("efibootmgr", &[] as &[&str]).unwrap_or_default()
}

struct Listed {
    number: String,
    name: String,
    on: bool,
    place: String,
}

/// `Boot0003* Liminal OS<TAB>HD(1,GPT,57d7…,0x800,0x64000)/\EFI\BOOT\BOOTX64.EFI`, in the order in which they are tried.
fn listed(entries: &str) -> Vec<Listed> {
    let one = |l: &str| {
        let (head, place) = l.strip_prefix("Boot")?.split_once('\t')?;
        let (number, name) = head.split_at_checked(4)?;
        number.bytes().all(|b| b.is_ascii_hexdigit()).then(|| Listed {
            number: number.into(),
            name: name.trim_start_matches('*').trim().into(),
            on: name.starts_with('*'),
            place: place.replace('\\', "/").to_lowercase(),
        })
    };
    let all: Vec<Listed> = entries.lines().filter_map(one).collect();
    let order = entries.lines().find_map(|l| l.strip_prefix("BootOrder: ")).unwrap_or_default();
    let mut all: Vec<(usize, Listed)> =
        all.into_iter().filter_map(|e| Some((order.split(',').position(|n| n.trim() == e.number)?, e))).collect();
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, e)| e).collect()
}

fn leads(e: &Listed, partition: &str, app: &str) -> bool {
    e.on && e.name == NAME && !partition.is_empty() && e.place.contains(partition) && e.place.contains(&app.to_lowercase())
}

pub fn listed_first(entries: &str, partition: &str, app: &str) -> bool {
    listed(entries).first().is_some_and(|e| leads(e, partition, app))
}

/// The kernel has complained of a disk since the computer started, or the disk itself says it.
pub fn failing(disk: &str) -> bool {
    if data::disk_healthy(disk) == Some(false) {
        return true;
    }
    let all = ask("dmesg", &["--level=err,crit,alert,emerg,warn", "--notime"]).unwrap_or_default();
    complains(&all, disk.trim_start_matches("/dev/"))
}

fn complains(log: &str, disk: &str) -> bool {
    log.lines().any(|l| {
        let l = l.to_lowercase();
        let about = l.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == disk);
        about && ["i/o error, dev", "critical medium error", "critical target error"].iter().any(|k| l.contains(k))
    })
}

/// The drivers without which this disk is not seen: those of all that there is between it and the processor.
fn drivers(disk: &str) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    let Ok(place) = fs::canonicalize(Path::new("/sys/class/block").join(disk.trim_start_matches("/dev/"))) else { return all };
    if place.to_string_lossy().contains("/nvme-subsystem/") {
        // Seen like this, it does not say where it is connected.
        all.insert("nvme".into());
    }
    for up in place.ancestors() {
        for link in ["driver/module", "device/driver/module"] {
            if let Some(name) =
                fs::canonicalize(up.join(link)).ok().and_then(|m| Some(m.file_name()?.to_string_lossy().into_owned()))
            {
                all.insert(name);
            }
        }
    }
    all
}

/// The name of the driver of `kernel/drivers/block/virtio_blk.ko.zst`, with the only dash that the kernel uses.
fn module(path: &str) -> Option<String> {
    let (name, _) = path.rsplit('/').next()?.split_once(".ko")?;
    Some(name.replace('-', "_"))
}

/// What is wrong with the image of the usual kernel.
pub fn image(o: &Open) -> Option<String> {
    let kernel = usual()?;
    let file = at("boot/initramfs-linux.img");
    let missing = || {
        t(
            "Falta la imagen de inicio, que es lo primero que carga el núcleo.",
            "The startup image is missing, which is the first thing that the kernel loads.",
        )
    };
    let Ok(size) = fs::metadata(&file).map(|m| m.len()) else { return Some(missing()) };
    let broken = || Some(t("La imagen de inicio está a medias o dañada.", "The startup image is incomplete or damaged."));
    if size < MIB {
        return broken();
    }
    let Ok(list) = ask("lsinitcpio", &[&*file.to_string_lossy()]) else { return broken() };
    if !list.lines().any(|l| l.starts_with("init") || l.ends_with("/systemd")) {
        return broken();
    }
    if !list.contains(&format!("usr/lib/modules/{}/", kernel.version)) {
        return Some(t(
            "La imagen de inicio es de otra versión del núcleo.",
            "The startup image is of another version of the kernel.",
        ));
    }
    if o.luks() && !list.contains("systemd-cryptsetup") {
        return Some(t(
            "La imagen de inicio no sabe abrir el disco cifrado.",
            "The startup image does not know how to open the encrypted disk.",
        ));
    }
    let there: BTreeSet<String> = list.lines().filter_map(module).collect();
    let built = fs::read_to_string(at("usr/lib/modules").join(&kernel.version).join("modules.builtin")).unwrap_or_default();
    let built: BTreeSet<String> = built.lines().filter_map(module).collect();
    let mut needed = drivers(&o.disk().path);
    needed.retain(|d| !there.contains(d) && !built.contains(d));
    (!needed.is_empty()).then(|| {
        let names = needed.into_iter().collect::<Vec<_>>().join(", ");
        t(
            &format!("La imagen de inicio es de otro equipo o de otra placa: no trae el controlador de este disco ({names})."),
            &format!(
                "The startup image is of another computer or another board: it does not have the driver of this disk ({names})."
            ),
        )
    })
}

/// Files of the packages that everything needs that are missing or are not as the package brought them, as a power cut leaves
/// them. What can be missing on purpose, such as manuals and translations, does not count.
fn damaged() -> Damaged {
    let names: Vec<&str> = VITAL.into_iter().filter(|n| has_package(n)).collect();
    if names.is_empty() {
        return Damaged::new();
    }
    let db = at("var/lib/pacman").to_string_lossy().into_owned();
    let args = [&["-r", ROOT, "-b", &db, "-Qkk"], &names[..]].concat();
    // What it says goes to both outputs, and it ends with an error if there is anything.
    let out = std::process::Command::new("pacman").args(args).env("LC_ALL", "C.UTF-8").output();
    out.map(|o| altered(&String::from_utf8_lossy(&o.stderr))).unwrap_or_default()
}

/// `warning: bash: /run/liminal-setup/root/usr/bin/bash (Size mismatch)`
fn altered(out: &str) -> Damaged {
    let mut all = Damaged::new();
    for l in out.lines() {
        let Some((package, rest)) = l.strip_prefix("warning: ").and_then(|l| l.split_once(": ")) else { continue };
        let Some((file, why)) = rest.rsplit_once(" (") else { continue };
        let file = file.strip_prefix(ROOT).unwrap_or(file).trim_start_matches('/');
        let bad = ["No such file", "Size mismatch", "SHA256 checksum mismatch", "File type mismatch", "Symlink path mismatch"];
        if ["usr/bin/", "usr/lib/"].iter().any(|d| file.starts_with(d)) && bad.iter().any(|b| why.starts_with(b)) {
            all.entry(package.to_owned()).or_default().insert(file.to_owned());
        }
    }
    all
}

fn boot_loader(o: &Open, r: &mut Report) {
    let Some((part, folder)) = &o.esp else { return };
    let alone = alone(&r.loader, folder);
    let app = app(&r.loader, alone);
    let file = at(folder).join(app.trim_start_matches('/'));
    let loader = name(&r.loader).to_owned();
    let broken = |what: &str| {
        (
            t(&format!("El gestor de arranque, {loader}, {what}."), ""),
            match what {
                "falta" => format!("The boot loader, {loader}, is missing."),
                _ => format!("The boot loader, {loader}, is damaged."),
            },
        )
    };
    let size = fs::metadata(&file).map_or(0, |m| m.len());
    let source = match &*r.loader {
        "limine" => "usr/share/limine/BOOTX64.EFI",
        "grub" => "",
        _ => "usr/lib/systemd/boot/efi/systemd-bootx64.efi",
    };
    let modules = r.loader != "grub" || signing::signed() || at("boot/grub/x86_64-efi/normal.mod").is_file();
    // systemd-boot is updated apart, and an older one is also good.
    let own = |p: &Path| fs::read(p).ok();
    let same = r.loader != "limine" || signing::signed() || own(&file) == own(&at(source));
    let bad = if size == 0 {
        Some("falta")
    } else if size < 32 * 1024 || !modules || !same {
        Some("está dañado")
    } else {
        None
    };
    if let Some(what) = bad {
        let (es, en) = broken(what);
        r.add("loader", Level::Fault, t(&es, &en));
    }
    if !r.menu_good {
        r.add(
            "menu",
            Level::Fault,
            t(
                "El menú de arranque falta, o no lleva a este sistema.",
                "The boot menu is missing, or it does not lead to this system.",
            ),
        );
    }
    if bad.is_none() && r.menu_good && signing::signed() && !sealed(app) {
        r.add(
            "signature",
            Level::Fault,
            t(
                "El arranque ha cambiado desde que se firmó, y el equipo se niega a usarlo.",
                "The startup has changed since it was signed, and the computer refuses to use it.",
            ),
        );
    }
    let entries = entries();
    let all = listed(&entries);
    let id = o.partition_id(&part.path);
    match all.iter().position(|e| leads(e, &id, app)) {
        None => r.add(
            "entry",
            Level::Fault,
            t("Liminal OS no está en la lista de arranque del equipo.", "Liminal OS is not in the startup list of the computer."),
        ),
        Some(0) => {}
        Some(_) => {
            let first = all.first().map(|e| short(&e.name)).unwrap_or_default();
            r.add(
                "other",
                Level::Note,
                t(
                    &format!("El equipo arranca antes otra cosa: «{first}»."),
                    &format!("The computer starts something else first: “{first}”."),
                ),
            );
        }
    }
}

/// Whether what starts by itself is as it was left when signing it.
fn sealed(app: &str) -> bool {
    let read = |f: &str| {
        let bytes = fs::read(at(SIGNED).join(f)).unwrap_or_default();
        serde_json::from_slice::<Value>(&bytes).unwrap_or_default()
    };
    let notes = read("notes.json");
    let mut files: Vec<String> =
        notes["main"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    let own = read("info.json")["app"].as_str().map(str::to_owned).unwrap_or_else(|| app.into());
    files.push(own);
    files.iter().all(|f| {
        let now = ask("b2sum", &["--", &*at(f).to_string_lossy()]).unwrap_or_default();
        notes["files"][f].as_str().is_some_and(|h| !h.is_empty() && now.starts_with(h))
    })
}

pub fn look(o: &Open) -> Report {
    let loader = loader();
    let menu_good = options(o, &loader).is_some();
    let mut r = Report { problems: vec![], loader, menu_good, absent: vec![], damaged: Damaged::new(), full: false, cut: None };
    let disk = &o.disk().path;
    if hibernated(&o.id) {
        r.add(
            "hibernated",
            Level::Danger,
            t(
                "El equipo está hibernado. Al repararlo se pierde lo que quedó abierto sin guardar.",
                "The computer is hibernated. Repairing it loses what was left open without saving.",
            ),
        );
    }

    let kernel = usual();
    match &kernel {
        None => r.add(
            "modules",
            Level::Fault,
            t("Falta el núcleo del sistema y sus controladores.", "The kernel of the system and its drivers are missing."),
        ),
        Some(_) if o.esp.is_none() || !o.esp_error.is_empty() => {}
        Some(k) => {
            let file = at("boot/vmlinuz-linux");
            if !file.is_file() {
                r.add(
                    "kernel",
                    Level::Fault,
                    t("Falta el núcleo en la partición de arranque.", "The kernel is missing from the boot partition."),
                );
            } else if fs::read(&file).ok() != fs::read(k.file()).ok() {
                r.add(
                    "kernel",
                    Level::Fault,
                    t(
                        "El núcleo de la partición de arranque está dañado o es de otra versión.",
                        "The kernel in the boot partition is damaged or of another version.",
                    ),
                );
            }
            if let Some(text) = image(o) {
                r.add("image", Level::Fault, text);
            }
        }
    }
    if o.esp.is_none() || !o.esp_error.is_empty() {
        r.add("boot", Level::Fault, no_boot(o));
    } else {
        boot_loader(o, &mut r);
    }

    if o.table.is_empty() {
        r.add(
            "table",
            Level::Fault,
            t("Falta la lista de discos del sistema (fstab).", "The list of disks of the system (fstab) is missing."),
        );
    } else if o.adopted {
        r.add(
            "table",
            Level::Fault,
            t(
                "La partición de arranque que busca el sistema ya no existe: hay otra en su lugar.",
                "The boot partition that the system looks for no longer exists: there is another one in its place.",
            ),
        );
    }
    let crypttab = text("etc/crypttab");
    for e in &o.table {
        let optional = e.options.split(',').any(|w| ["nofail", "noauto"].contains(&w));
        let named = ["UUID=", "LABEL=", "PARTUUID="].iter().any(|k| e.spec.starts_with(k));
        let own = e.at == "/" || BOOTS.contains(&e.at.as_str()) || e.spec.eq_ignore_ascii_case(&format!("UUID={}", o.id));
        // An encrypted one is not seen until it is opened; its line in the other table says where it is.
        let name = format!("liminal{}", if e.fs == "swap" { "-swap".into() } else { e.at.replace('/', "-") });
        let locked = crypttab.lines().filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next()? == name).then(|| w.next()).flatten()
        });
        let closed = locked.into_iter().any(|spec| o.part_of(spec).is_some());
        if !optional && named && !own && !closed && o.part_of(&e.spec).is_none() {
            let what = if e.fs == "swap" { t("la memoria de intercambio", "the swap space") } else { short(&e.at) };
            r.add(
                "absent",
                Level::Fault,
                t(
                    &format!("No está conectado el disco de {what}, y el sistema se queda esperándolo."),
                    &format!("The disk of {what} is not connected, and the system goes on waiting for it."),
                ),
            );
            r.absent.push(e.spec.clone());
        }
    }

    r.damaged = damaged();
    if !r.damaged.is_empty() {
        let names = r.names();
        r.add(
            "files",
            Level::Fault,
            t(
                &format!("Hay archivos de programas del sistema que faltan o están dañados: {names}."),
                &format!("Files of system programs are missing or damaged: {names}."),
            ),
        );
    }
    let pending: Value = serde_json::from_str(&text("var/lib/liminal/pending.json")).unwrap_or_default();
    if pending.is_object() {
        r.cut = pending["copy"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
        r.add(
            "cut",
            Level::Note,
            t(
                "Una actualización se cortó a medias. Lo más seguro es volver a la copia de antes; si no, termínala en Programas cuando arranque.",
                "An update was cut halfway. The safest is to go back to the copy from before; if not, finish it in Programs when it starts.",
            ),
        );
    }
    if probe::free_space(Path::new(ROOT)) < 256 * MIB {
        r.full = true;
        r.add(
            "full",
            Level::Note,
            t(
                "El disco está lleno, y así el escritorio puede no abrirse. Borra algo desde Archivos: la reparación no quita nada tuyo.",
                "The disk is full, and the desktop may not open like this. Delete something from Files: the repair takes away nothing of yours.",
            ),
        );
    }
    if data::firmware() == data::Firmware::On && !signing::signed() {
        r.add(
            "secure",
            Level::Note,
            t(
                "Secure Boot está activado y este sistema no está firmado: desactívalo en los ajustes de la placa.",
                "Secure Boot is on and this system is not signed: turn it off in the settings of the board.",
            ),
        );
    }
    // Reading all that is what shows it. It is the first thing to know.
    if failing(disk) {
        r.add(
            "failing",
            Level::Danger,
            t(
                "El disco está fallando. Copia antes tus archivos a otro disco, desde Archivos: repararlo puede ser lo último que haga.",
                "The disk is failing. Copy your files to another disk first, from Files: repairing it may be the last thing it does.",
            ),
        );
        r.problems.rotate_right(1);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRIES: &str = "BootCurrent: 0001\nTimeout: 0 seconds\nBootOrder: 0002,0001,0004\nBoot0001* Liminal OS\tHD(1,GPT,AAAA-1,0x800,0x200000)/\\EFI\\BOOT\\BOOTX64.EFI\nBoot0002* Windows Boot Manager\tHD(1,GPT,cccc,0x800,0x2)/\\EFI\\Microsoft\\Boot\\bootmgfw.efi\nBoot0003* Liminal OS\tHD(1,GPT,bbbb-2,0x800,0x2)/\\EFI\\BOOT\\BOOTX64.EFI\nBoot0004  Liminal OS\tHD(1,GPT,dddd,0x800,0x2)/\\EFI\\BOOT\\BOOTX64.EFI\n";

    #[test]
    fn what_the_firmware_starts() {
        let all = listed(ENTRIES);
        assert_eq!(all.iter().map(|e| e.number.as_str()).collect::<Vec<_>>(), ["0002", "0001", "0004"]);
        assert!(leads(&all[1], "aaaa-1", FALLBACK) && !leads(&all[1], "aaaa-1", GRUB_OWN) && !leads(&all[1], "", FALLBACK));
        // Turned off, and out of the order.
        assert!(!leads(&all[2], "dddd", FALLBACK) && !all.iter().any(|e| leads(e, "bbbb-2", FALLBACK)));
        assert!(!listed_first(ENTRIES, "aaaa-1", FALLBACK));
        assert!(listed_first(&ENTRIES.replace("0002,0001", "0001,0002"), "aaaa-1", FALLBACK));
        assert!(!listed_first("", "aaaa-1", FALLBACK));
    }

    #[test]
    fn menus_of_this_system() {
        let conf = "timeout: 2\n\n/Liminal OS (antes del cambio)\n    path: boot():/liminal/copias/a/vmlinuz-linux\n    cmdline: root=UUID=z\n\n/Liminal OS\n    protocol: linux\n    path: boot():/vmlinuz-linux#00ff\n    cmdline: root=UUID=X rw quiet\n";
        assert_eq!(limine_options(conf).as_deref(), Some("root=UUID=X rw quiet"));
        assert_eq!(limine_options("timeout: 2\n"), None);
        let grub = "menuentry 'Liminal OS' {\n\tlinux\t/vmlinuz-linux root=UUID=x rw  quiet\n\tinitrd /initramfs-linux.img\n}\n";
        assert_eq!(grub_options(grub).as_deref(), Some("root=UUID=x rw quiet"));
        assert_eq!(grub_options("set timeout=2\n"), None);
        assert!(starts("root=UUID=X rw", "x", "") && !starts("root=UUID=y rw", "x", "") && !starts("rw", "x", ""));
        assert!(starts("root=/dev/nvme0n1p2 rw", "x", ""));
        let luks = "rd.luks.name=L-1=liminal-root root=/dev/mapper/liminal-root rw";
        assert!(starts(luks, "x", "l-1") && !starts(luks, "x", "l-2") && !starts(luks, "x", ""));
        assert!(!starts("root=UUID=x rw", "x", "l-1"));
    }

    #[test]
    fn disks_that_complain() {
        let log = "I/O error, dev vda, sector 5 op 0x0:(READ)\ncritical medium error, dev sdb, sector 1\n";
        assert!(complains(log, "vda") && complains(log, "sdb") && !complains(log, "sda") && !complains(log, "vd"));
        assert!(!complains("vda: detected capacity change", "vda"));
    }

    #[test]
    fn lists_of_files() {
        assert_eq!(module("usr/lib/modules/7/kernel/drivers/block/virtio-blk.ko.zst").as_deref(), Some("virtio_blk"));
        assert_eq!(module("usr/lib/libc.so.6"), None);
        let out = format!(
            "warning: glibc: {ROOT}/usr/lib/libm.so.6 (No such file or directory)\nwarning: bash: {ROOT}/usr/bin/bash (Modification time mismatch)\nwarning: bash: {ROOT}/usr/bin/bash (Size mismatch)\nwarning: bash: {ROOT}/usr/share/man/x (Size mismatch)\nwarning: systemd: {ROOT}/usr/lib/x (Permissions mismatch)\nbackup file: pam: {ROOT}/etc/pam.conf (Size mismatch)\n"
        );
        let all = altered(&out);
        assert_eq!(all.keys().collect::<Vec<_>>(), ["bash", "glibc"]);
        assert!(all["glibc"].contains("usr/lib/libm.so.6") && all["bash"].len() == 1);
    }
}
