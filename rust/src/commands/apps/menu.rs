//! The copies in the boot menu, for when the system does not start. Each one starts its own system with its own kernel.
//! Also the previous kernel, with the usual system.
use super::{
    copies::{Copy, FOLDER, KERNEL, KERNELS, mount_of, separate_boot},
    kernel, secure,
};
use crate::util::*;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const BEGIN: &str = "# liminal: copias";
const END: &str = "# liminal: fin de las copias";
const OLD_BEGIN: &str = "# liminal: nucleo anterior";
const OLD_END: &str = "# liminal: fin del nucleo anterior";
const EXTRA_BEGIN: &str = "# liminal: otros nucleos";
const EXTRA_END: &str = "# liminal: fin de los otros nucleos";
const RESCUE_BEGIN: &str = "# liminal: cambio a medias";
const RESCUE_END: &str = "# liminal: fin del cambio a medias";
/// Before the choice of the user, which comes back when the change ends.
const KEPT: &str = "# liminal: ";
const LIMINE: [&str; 4] =
    ["/boot/limine.conf", "/boot/EFI/liminal/limine.conf", "/efi/limine.conf", "/efi/EFI/liminal/limine.conf"];
const ENTRIES: &str = "/boot/loader/entries";
const LOADER: &str = "/boot/loader/loader.conf";
/// `/etc/grub.d/42_liminal_copias` makes GRUB's menu read it.
const GRUB: &str = "liminal-copias.cfg";
const GRUB_CONFIG: [&str; 2] = ["/boot/grub/grub.cfg", "/boot/grub/liminal-copias.cfg"];

/// Whether there is some menu that is known here.
pub fn any() -> bool {
    let plain = LIMINE.iter().chain(&GRUB_CONFIG).any(|f| Path::new(f).is_file());
    plain || Path::new(ENTRIES).join("liminal.conf").is_file() || secure::active()
}

/// Replaces a file that is read when the computer starts: whole, or as it was.
pub fn put(path: &Path, text: &str) -> Res {
    let dir = path.parent().unwrap_or(Path::new("/"));
    fs::create_dir_all(dir).map_err(|e| fail(dir, e))?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".nuevo");
    let done = fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    done.and_then(|()| fs::rename(&tmp, path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        fail(path, e)
    })
}

/// One that starts something other than the usual.
struct Entry {
    id: String,
    title: String,
    /// Where its kernel is, as the boot loader sees it, and the names of its files.
    dir: String,
    files: [String; 2],
    options: String,
}

impl Entry {
    fn copy(c: &Copy, running: &str, es: bool) -> Self {
        let dir = if separate_boot() { format!("/{KERNELS}/{}", c.boot) } else { format!("/{FOLDER}/{}/root/boot", c.id) };
        Entry {
            id: format!("liminal-copia-{}", c.id),
            title: title(c, es),
            dir,
            files: KERNEL.map(str::to_owned),
            options: options(running, &c.id),
        }
    }

    fn previous(p: &kernel::Previous, es: bool) -> Self {
        let top = if separate_boot() { String::new() } else { mount_of("/").map(|m| m.0).unwrap_or_default() + "/boot" };
        Entry {
            id: "liminal-anterior".into(),
            title: if es { "Liminal OS (nucleo anterior)" } else { "Liminal OS (previous kernel)" }.into(),
            dir: format!("{}/{}", top.replace("//", "/"), kernel::SLOT),
            files: KERNEL.map(str::to_owned),
            options: p.options.clone(),
        }
    }

    /// Another kernel with the usual system.
    fn extra(package: &str, running: &str, es: bool) -> Self {
        let name = match (package, es) {
            ("linux-lts", true) => "nucleo LTS",
            ("linux-lts", false) => "LTS kernel",
            _ => package,
        };
        let dir = match () {
            () if separate_boot() => String::new(),
            () if super::copies::place().is_ok() => "/@/boot".into(),
            () => mount_of("/").map(|m| m.0).unwrap_or_default().trim_end_matches('/').to_owned() + "/boot",
        };
        Entry {
            id: format!("liminal-nucleo-{package}"),
            title: format!("Liminal OS ({name})"),
            dir,
            files: [format!("vmlinuz-{package}"), format!("initramfs-{package}.img")],
            options: extra_options(running),
        }
    }

    fn paths(&self) -> [String; 2] {
        self.files.each_ref().map(|f| format!("{}/{f}", self.dir))
    }
}

/// What the kernel is told now, for another one with the usual system, although what is running is a copy.
fn extra_options(running: &str) -> String {
    let options = previous_options(running).replace(&format!(" {}", kernel::MARK), "");
    let copy = format!("rootflags=subvol={FOLDER}/");
    let usual = |o: &str| if o.starts_with(&copy) { "rootflags=subvol=@".to_owned() } else { o.to_owned() };
    options.split_whitespace().map(usual).collect::<Vec<_>>().join(" ")
}

/// What the kernel is told now, for the entry of the one that is kept.
pub fn previous_options(running: &str) -> String {
    let own = |o: &&str| !["BOOT_IMAGE=", "initrd="].iter().any(|p| o.starts_with(p)) && *o != kernel::MARK;
    let kept: Vec<&str> = running.split_whitespace().filter(own).collect();
    format!("{} {}", clean_start(&kept.join(" ")), kernel::MARK)
}

/// What the kernel is told now, with the folder of a copy as its system.
fn options(running: &str, id: &str) -> String {
    let own = |o: &&str| !["BOOT_IMAGE=", "initrd=", "rootflags="].iter().any(|p| o.starts_with(p)) && *o != kernel::MARK;
    let kept: Vec<&str> = running.split_whitespace().filter(own).collect();
    format!("{} rootflags=subvol={FOLDER}/{id}/root", clean_start(&kept.join(" ")))
}

/// The same options, for an entry that never goes back to the memory of a hibernated computer. It is for all those that are not
/// the usual start: another copy of the system or another kernel.
///
/// The disk would have changed underneath, and neither systemd nor the kernel notice. With `resume=`, systemd forgets that
/// memory before mounting anything, and looks for it at the beginning of the disk of the system, where there is none.
/// `noresume` would forget it later, with the disk already in use.
pub fn clean_start(options: &str) -> String {
    let own = |o: &&str| !["resume=", "resume_offset=", "noresume"].iter().any(|p| o.starts_with(p));
    let mut kept: Vec<String> = options.split_whitespace().filter(own).map(str::to_owned).collect();
    if let Some(disk) = options.split_whitespace().find_map(|o| o.strip_prefix("root=")) {
        kept.push(format!("resume={disk}"));
    }
    kept.join(" ")
}

/// Without accents: the letters of the menus are few.
fn title(c: &Copy, spanish: bool) -> String {
    let what = match (c.reason.as_str(), spanish) {
        ("update", true) => "Antes de actualizar",
        ("update", false) => "Before updating",
        ("install", true) => "Antes de instalar",
        ("install", false) => "Before installing",
        ("remove", true) => "Antes de quitar",
        ("remove", false) => "Before removing",
        (_, true) => "Antes de volver",
        (_, false) => "Before going back",
    };
    let d = &c.id;
    let (y, m, day, h, min) = (&d[..4], &d[4..6], &d[6..8], &d[9..11], &d[11..13]);
    if spanish { format!("{what} - {day}/{m} {h}:{min}") } else { format!("{what} - {y}-{m}-{day} {h}:{min}") }
}

pub fn spanish() -> bool {
    let text = fs::read_to_string("/etc/locale.conf").unwrap_or_default();
    text.lines().any(|l| l.trim_start().starts_with("LANG=es") || l.trim_start().starts_with("LANG=\"es"))
}

/// `rescue`: the copy that starts by itself while the system is being changed. The kernel is not in `/boot` for a good part of an
/// update, so without this a power cut would leave the computer without starting. `system`: the one that starts next time.
pub fn write_all(copies: &[Copy], rescue: Option<&str>, grub_dir: &Path, system: &Path) -> Res {
    let running = fs::read_to_string("/proc/cmdline").map_err(|e| format!("/proc/cmdline: {e}"))?;
    let es = spanish();
    // Without a kernel in its partition, the menu has nothing to start.
    let shown: Vec<&Copy> = copies.iter().rev().filter(|c| !separate_boot() || !c.boot.is_empty()).collect();
    let rescue = shown.iter().position(|c| rescue == Some(&c.id));
    let shown: Vec<Entry> = shown.into_iter().map(|c| Entry::copy(c, &running, es)).collect();
    let boot = if separate_boot() { Path::new("/boot").to_owned() } else { system.join("boot") };
    let extras: Vec<Entry> = kernel::extras(system)
        .iter()
        .filter(|e| kernel::starts(system, &boot, e))
        .map(|e| Entry::extra(&e.package, &running, es))
        .collect();
    let kept = kernel::previous();
    let previous = kept.as_ref().map(|p| Entry::previous(p, es));
    let rescue = rescue.map(|i| &shown[i]).or(previous.as_ref().filter(|_| kept.as_ref().is_some_and(|p| p.changing)));
    // What the boot loader reads is made from these when it has to be signed.
    let signed = secure::source("limine");
    let menus = signed.map_or_else(|| LIMINE.iter().map(PathBuf::from).collect(), |f| vec![f]);
    for f in menus.iter().filter(|f| f.is_file()) {
        let old = fs::read_to_string(f).map_err(|e| fail(f, e))?;
        let new = limine(&old, &shown, &extras, previous.as_ref(), rescue, es);
        if new != old {
            put(f, &new)?;
        }
    }
    let entries = secure::source("systemd-boot").unwrap_or_else(|| ENTRIES.into());
    if entries.join("liminal.conf").is_file() {
        systemd(&entries, &shown, &extras, previous.as_ref(), rescue)?;
    }
    let config = grub_dir.join("grub.cfg");
    if config.is_file() {
        let new = grub(&shown, &extras, previous.as_ref(), rescue, es)?;
        if !fs::read_to_string(grub_dir.join(GRUB)).is_ok_and(|old| old == new) {
            put(&grub_dir.join(GRUB), &new)?;
        }
        // Someone may have installed GRUB before this existed.
        if super::copies::elsewhere().is_none() && !fs::read_to_string(&config).is_ok_and(|t| t.contains(GRUB)) {
            remake_grub(&config)?;
        }
    }
    secure::seal()
}

/// Without this, GRUB puts first, and starts by itself, the one with the longest name: `vmlinuz-linux-lts`.
const USUAL_FIRST: &str = "GRUB_TOP_LEVEL=/boot/vmlinuz-linux";

/// `grub-mkconfig` writes over the menu in use, and a cut there would leave the computer without one.
pub fn remake_grub(config: &Path) -> Res {
    // Its own texts come out in the language of whoever runs it, and here that is nobody.
    let locale = fs::read_to_string("/etc/locale.conf").unwrap_or_default();
    let lang = locale.lines().find_map(|l| l.trim().strip_prefix("LANG=")).unwrap_or("C.UTF-8").trim_matches('"');
    let new = config.with_extension("cfg.liminal");
    let done =
        super::copies::run("env", &[&format!("LC_ALL={lang}"), USUAL_FIRST, "grub-mkconfig", "-o", &new.to_string_lossy()]);
    let text = done.and_then(|_| fs::read_to_string(&new).map_err(|e| fail(&new, e)));
    let _ = fs::remove_file(&new);
    let text = text?;
    if !text.contains("menuentry ") {
        return Err("grub-mkconfig no ha encontrado ningún sistema".into());
    }
    put(config, &text)?;
    super::copies::run("sync", &["-f", &config.to_string_lossy()]).map(drop)
}

fn heading(es: bool) -> &'static str {
    if es { "Volver a una copia anterior" } else { "Go back to an earlier copy" }
}

fn rescue_title(es: bool) -> &'static str {
    if es { "Liminal OS (antes del cambio)" } else { "Liminal OS (before the change)" }
}

/// Without what goes between two marks.
fn without(text: &str, begin: &str, end: &str) -> String {
    match (text.find(begin), text.find(end)) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &text[..a], text[b + end.len()..].trim_start_matches('\n')),
        _ => text.to_owned(),
    }
}

/// Changes an option of a file, keeping what it said in a comment; with None, it goes back to what it was.
fn prefer(text: &str, name: &str, value: Option<&str>, sep: char) -> String {
    let kept = format!("{KEPT}{name}{sep}");
    let own = format!("{name}{sep}");
    let before = text.lines().find_map(|l| l.strip_prefix(&kept).map(str::to_owned));
    let now = text.lines().find_map(|l| l.strip_prefix(&own).map(str::to_owned));
    let mut lines: Vec<String> =
        text.lines().filter(|l| !l.starts_with(&own) && !l.starts_with(&kept)).map(str::to_owned).collect();
    let original = before.or(now);
    let at = text.lines().filter(|l| !l.starts_with(&kept)).position(|l| l.starts_with(&own)).unwrap_or(0).min(lines.len());
    match (value, original) {
        (Some(v), o) => {
            lines.insert(at, format!("{own}{v}"));
            lines.insert(at + 1, format!("{kept}{}", o.unwrap_or_default()));
        }
        (None, Some(o)) if !o.is_empty() => lines.insert(at, format!("{own}{o}")),
        _ => {}
    }
    lines.join("\n") + if text.ends_with('\n') { "\n" } else { "" }
}

fn limine(old: &str, copies: &[Entry], extras: &[Entry], previous: Option<&Entry>, rescue: Option<&Entry>, es: bool) -> String {
    let entry = |e: &Entry, title: &str| {
        let [kernel, image] = e.paths().map(|f| format!("boot():{f}"));
        format!("{title}\n    protocol: linux\n    path: {kernel}\n    module_path: {image}\n    cmdline: {}\n", e.options)
    };
    let marks = [(BEGIN, END), (OLD_BEGIN, OLD_END), (EXTRA_BEGIN, EXTRA_END), (RESCUE_BEGIN, RESCUE_END)];
    let mut s = marks.iter().fold(old.to_owned(), |s, (begin, end)| without(&s, begin, end));
    s.truncate(s.trim_end().len());
    s.push('\n');
    s = prefer(&s, "default_entry", rescue.map(|_| " 1"), ':');
    if let Some(e) = rescue {
        let first = if s.starts_with('/') { 0 } else { s.find("\n/").map_or(s.len(), |i| i + 1) };
        s.insert_str(first, &format!("{RESCUE_BEGIN}\n{}{RESCUE_END}\n\n", entry(e, &format!("/{}", rescue_title(es)))));
    }
    // After the others, whose numbers do not change.
    if !extras.is_empty() {
        let all: Vec<String> = extras.iter().map(|e| entry(e, &format!("/{}", e.title))).collect();
        s += &format!("\n{EXTRA_BEGIN}\n{}{EXTRA_END}\n", all.join("\n"));
    }
    if let Some(e) = previous.filter(|p| rescue.is_none_or(|r| r.id != p.id)) {
        s += &format!("\n{OLD_BEGIN}\n{}{OLD_END}\n", entry(e, &format!("/{}", e.title)));
    }
    if copies.is_empty() {
        return s;
    }
    s += &format!("\n{BEGIN}\n/{}\n", heading(es));
    for e in copies {
        s += &entry(e, &format!("//{}", e.title));
    }
    s + END + "\n"
}

fn systemd(dir: &Path, copies: &[Entry], extras: &[Entry], previous: Option<&Entry>, rescue: Option<&Entry>) -> Res {
    let own = previous.map(|e| ("80".to_owned(), e));
    let extras = extras.iter().map(|e| ("70".to_owned(), e));
    let all: Vec<_> = extras.chain(own).chain(copies.iter().enumerate().map(|(i, e)| (format!("90-{i}"), e))).collect();
    for (key, e) in &all {
        let [kernel, image] = e.paths();
        let text = format!("title {}\nsort-key {key}\nlinux {kernel}\ninitrd {image}\noptions {}\n", e.title, e.options);
        let file = dir.join(format!("{}.conf", e.id));
        if !fs::read_to_string(&file).is_ok_and(|old| old == text) {
            put(&file, &text)?;
        }
    }
    if dir != Path::new(ENTRIES) {
        secure::seal_entries()?;
    }
    let old = fs::read_to_string(LOADER).unwrap_or_default();
    let new = prefer(&old, "default", rescue.map(|e| format!("{}.conf", e.id)).as_deref(), ' ');
    if new != old {
        put(Path::new(LOADER), &new)?;
    }
    // Once the menu does not choose them.
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        let ours = ["liminal-copia-", "liminal-nucleo-", "liminal-anterior."].iter().any(|p| n.starts_with(p));
        if ours && !all.iter().any(|(_, e)| n.strip_suffix(".conf") == Some(&e.id)) {
            let _ = fs::remove_file(f.path());
        }
    }
    Ok(())
}

fn grub(copies: &[Entry], extras: &[Entry], previous: Option<&Entry>, rescue: Option<&Entry>, es: bool) -> Res<String> {
    if copies.is_empty() && extras.is_empty() && previous.is_none() {
        return Ok(String::new());
    }
    let at = if separate_boot() { "/boot" } else { "/" };
    let id = super::copies::run("findmnt", &["-no", "UUID", at])?;
    let kind = mount_of(at).map(|m| m.1).unwrap_or_default();
    Ok(grub_text(copies, extras, previous, rescue, es, &id, &kind))
}

fn grub_text(
    copies: &[Entry],
    extras: &[Entry],
    previous: Option<&Entry>,
    rescue: Option<&Entry>,
    es: bool,
    disk: &str,
    kind: &str,
) -> String {
    let module = match kind {
        "vfat" => "fat",
        "ext4" => "ext2",
        k => k,
    };
    let entry = |e: &Entry, title: &str, id: &str| {
        let [kernel, image] = e.paths();
        format!(
            "menuentry \"{title}\" --class liminal --id {id} {{\n    insmod part_gpt\n    insmod {module}\n    search --no-floppy --fs-uuid --set=root {disk}\n    linux {kernel} {}\n    initrd {image}\n}}\n",
            e.options
        )
    };
    let mut s = String::new();
    if let Some(e) = rescue {
        s += &entry(e, rescue_title(es), "liminal-rescate");
        s += "set default=liminal-rescate\n";
    }
    for e in extras {
        s += &entry(e, &e.title, &e.id);
    }
    if let Some(e) = previous.filter(|p| rescue.is_none_or(|r| r.id != p.id)) {
        s += &entry(e, &e.title, &e.id);
    }
    if copies.is_empty() {
        return s;
    }
    s += &format!("submenu \"{}\" --class liminal {{\n", heading(es));
    for e in copies {
        s += &entry(e, &e.title, &e.id);
    }
    s + "}\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy() -> Copy {
        Copy {
            id: "20261222-201005".into(),
            time: 0,
            reason: "update".into(),
            packages: vec![],
            kernel: String::new(),
            boot: "abc".into(),
            size: 0,
        }
    }

    #[test]
    fn limine_menu_is_rewritten_in_place() {
        let base = "timeout: 2\n\n/Liminal OS\n    protocol: linux\n    cmdline: root=UUID=x rootflags=subvol=@ rw\n";
        let running = "BOOT_IMAGE=/vmlinuz initrd=\\a root=UUID=x rootflags=subvol=@ rw quiet\n";
        let c = Entry { dir: "/liminal/copias/abc".into(), ..Entry::copy(&copy(), running, true) };
        let once = limine(base, std::slice::from_ref(&c), &[], None, None, true);
        assert!(once.contains("//Antes de actualizar - 22/12 20:10\n"), "{once}");
        assert!(once.contains("    path: boot():/liminal/copias/abc/vmlinuz-linux\n"));
        assert!(once.contains("cmdline: root=UUID=x rw quiet resume=UUID=x rootflags=subvol=@liminal/20261222-201005/root\n"));
        assert_eq!(limine(&once, std::slice::from_ref(&c), &[], None, None, true), once);
        assert_eq!(limine(&once, &[], &[], None, None, true), base);
    }

    #[test]
    fn while_changing_a_copy_starts_by_itself() {
        let base = "timeout: 5\ndefault_entry: 2\n\n/Liminal OS\n    protocol: linux\n\n/Windows\n    protocol: efi\n";
        let c = Entry { dir: "/liminal/copias/abc".into(), ..Entry::copy(&copy(), "root=UUID=x", true) };
        let calm = limine(base, std::slice::from_ref(&c), &[], None, None, true);
        let during = limine(&calm, std::slice::from_ref(&c), &[], None, Some(&c), true);
        assert!(during.starts_with("timeout: 5\ndefault_entry: 1\n# liminal: default_entry: 2\n"), "{during}");
        let entries: Vec<&str> = during.lines().filter(|l| l.starts_with('/') && !l.starts_with("//")).collect();
        assert_eq!(entries[..2], ["/Liminal OS (antes del cambio)", "/Liminal OS"]);
        assert_eq!(limine(&during, std::slice::from_ref(&c), &[], None, Some(&c), true), during);
        assert_eq!(limine(&during, std::slice::from_ref(&c), &[], None, None, true), calm);
    }

    #[test]
    fn preferences_come_back() {
        let base = "timeout 5\ndefault liminal.conf\neditor no\n";
        let during = prefer(base, "default", Some("b.conf"), ' ');
        assert_eq!(during, "timeout 5\ndefault b.conf\n# liminal: default liminal.conf\neditor no\n");
        assert_eq!(prefer(&during, "default", Some("b.conf"), ' '), during);
        assert_eq!(prefer(&during, "default", None, ' '), base);
        let none = prefer("timeout 5\n", "default", Some("b.conf"), ' ');
        assert_eq!(prefer(&none, "default", None, ' '), "timeout 5\n");
    }

    #[test]
    fn a_copy_never_uses_the_memory_of_the_system() {
        let first = options("root=/dev/mapper/liminal-root rootflags=subvol=@ rw resume=UUID=y resume_offset=77", "A");
        assert_eq!(first, "root=/dev/mapper/liminal-root rw resume=/dev/mapper/liminal-root rootflags=subvol=@liminal/A/root");
        assert_eq!(options(&first, "A"), first);
    }

    #[test]
    fn the_previous_kernel() {
        let running = "BOOT_IMAGE=/vmlinuz-linux root=UUID=x rw quiet resume=UUID=y resume_offset=7";
        let options = previous_options(running);
        assert_eq!(options, "root=UUID=x rw quiet resume=UUID=x liminal.previous");
        assert_eq!(previous_options(&options), options);
        assert!(!super::options(&options, "A").contains(kernel::MARK));
        let p = kernel::Previous::for_tests(&options);
        let e = Entry { dir: "/liminal/anterior".into(), ..Entry::previous(&p, false) };
        let base = "timeout: 5\ndefault_entry: 1\n\n/Liminal OS\n    protocol: linux\n\n/Windows\n    protocol: efi\n";
        let during = limine(base, &[], &[], Some(&e), Some(&e), false);
        let calm = limine(&during, &[], &[], Some(&e), None, false);
        let entries = |s: &str| s.lines().filter(|l| l.starts_with('/')).map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(entries(&during), ["/Liminal OS (before the change)", "/Liminal OS", "/Windows"]);
        assert_eq!(entries(&calm), ["/Liminal OS", "/Windows", "/Liminal OS (previous kernel)"]);
        assert_eq!(limine(&calm, &[], &[], None, None, false), base);
        let text = grub_text(&[], &[], Some(&e), Some(&e), false, "x", "ext4");
        assert!(text.contains("insmod ext2\n") && text.ends_with("set default=liminal-rescate\n"), "{text}");
        assert!(!grub_text(&[], &[], Some(&e), None, false, "x", "xfs").contains("default"));
    }

    #[test]
    fn another_kernel() {
        let running =
            "BOOT_IMAGE=/vmlinuz-linux root=UUID=x rw quiet rootflags=subvol=@liminal/20261222-201005/root liminal.previous";
        assert_eq!(extra_options(running), "root=UUID=x rw quiet rootflags=subvol=@ resume=UUID=x");
        let e = Entry { dir: String::new(), ..Entry::extra("linux-lts", "root=UUID=x rw", true) };
        let base = "timeout: 5\ndefault_entry: 1\n\n/Liminal OS\n    protocol: linux\n\n/Windows\n    protocol: efi\n";
        let with = limine(base, &[], std::slice::from_ref(&e), None, None, true);
        assert!(with.starts_with(base), "{with}");
        assert!(with.contains("/Liminal OS (nucleo LTS)\n") && with.contains("path: boot():/vmlinuz-linux-lts\n"));
        assert!(with.contains("module_path: boot():/initramfs-linux-lts.img\n"));
        assert_eq!(limine(&with, &[], std::slice::from_ref(&e), None, None, true), with);
        assert_eq!(limine(&with, &[], &[], None, None, true), base);
        let text = grub_text(&[], std::slice::from_ref(&e), None, None, false, "x", "vfat");
        assert!(text.contains("--id liminal-nucleo-linux-lts {") && text.contains("initrd /initramfs-linux-lts.img\n"));
        assert!(!text.contains("default"));
    }

    #[test]
    fn titles() {
        assert_eq!(title(&copy(), false), "Before updating - 2026-12-22 20:10");
    }
}
