//! The copies in the boot menu, for when the system does not start. Each one starts its own system with its own kernel.
use super::copies::{Copy, FOLDER, KERNEL, KERNELS, separate_boot};
use crate::util::*;
use std::{fs, path::Path};

const BEGIN: &str = "# liminal: copias";
const END: &str = "# liminal: fin de las copias";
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

/// What the kernel is told now, with the folder of a copy as its system.
fn options(running: &str, id: &str) -> String {
    let own = |o: &&str| !["BOOT_IMAGE=", "initrd=", "rootflags="].iter().any(|p| o.starts_with(p));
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

fn spanish() -> bool {
    let text = fs::read_to_string("/etc/locale.conf").unwrap_or_default();
    text.lines().any(|l| l.trim_start().starts_with("LANG=es") || l.trim_start().starts_with("LANG=\"es"))
}

/// `rescue`: the copy that starts by itself while the system is being changed. The kernel is not in `/boot` for a good part of an
/// update, so without this a power cut would leave the computer without starting.
pub fn write_all(copies: &[Copy], rescue: Option<&str>, grub_dir: &Path) -> Res {
    let running = fs::read_to_string("/proc/cmdline").map_err(|e| format!("/proc/cmdline: {e}"))?;
    let es = spanish();
    // Without a kernel in its partition, the menu has nothing to start.
    let shown: Vec<&Copy> = copies.iter().rev().filter(|c| !separate_boot() || !c.boot.is_empty()).collect();
    let rescue = shown.iter().find(|c| rescue == Some(&c.id)).copied();
    for f in LIMINE.iter().map(Path::new).filter(|f| f.is_file()) {
        let old = fs::read_to_string(f).map_err(|e| fail(f, e))?;
        let new = limine(&old, &shown, rescue, &running, es);
        if new != old {
            write(f, new)?;
        }
    }
    if Path::new(ENTRIES).join("liminal.conf").is_file() {
        systemd(&shown, &running, es)?;
        let old = fs::read_to_string(LOADER).unwrap_or_default();
        let new = prefer(&old, "default", rescue.map(|c| format!("liminal-copia-{}.conf", c.id)).as_deref(), ' ');
        if new != old {
            write(Path::new(LOADER), new)?;
        }
    }
    let config = grub_dir.join("grub.cfg");
    if config.is_file() {
        write(&grub_dir.join(GRUB), grub(&shown, rescue, &running, es)?)?;
        // Someone may have installed GRUB before this existed.
        if super::copies::elsewhere().is_none() && !fs::read_to_string(&config).is_ok_and(|t| t.contains(GRUB)) {
            // Its own texts come out in the language of whoever runs it, and here that is nobody.
            let locale = fs::read_to_string("/etc/locale.conf").unwrap_or_default();
            let lang = locale.lines().find_map(|l| l.trim().strip_prefix("LANG=")).unwrap_or("C.UTF-8").trim_matches('"');
            let lang = format!("LC_ALL={lang}");
            super::copies::run("env", &[&lang, "grub-mkconfig", "-o", &config.to_string_lossy()])?;
        }
    }
    Ok(())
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

fn limine(old: &str, copies: &[&Copy], rescue: Option<&Copy>, running: &str, es: bool) -> String {
    let entry = |c: &Copy, title: &str| {
        let at = |f: &str| format!("boot():/{KERNELS}/{}/{f}", c.boot);
        format!(
            "{title}\n    protocol: linux\n    path: {}\n    module_path: {}\n    cmdline: {}\n",
            at(KERNEL[0]),
            at(KERNEL[1]),
            options(running, &c.id)
        )
    };
    let mut s = without(&without(old, BEGIN, END), RESCUE_BEGIN, RESCUE_END);
    s.truncate(s.trim_end().len());
    s.push('\n');
    s = prefer(&s, "default_entry", rescue.map(|_| " 1"), ':');
    if let Some(c) = rescue {
        let first = if s.starts_with('/') { 0 } else { s.find("\n/").map_or(s.len(), |i| i + 1) };
        s.insert_str(first, &format!("{RESCUE_BEGIN}\n{}{RESCUE_END}\n\n", entry(c, &format!("/{}", rescue_title(es)))));
    }
    if copies.is_empty() {
        return s;
    }
    s += &format!("\n{BEGIN}\n/{}\n", heading(es));
    for c in copies {
        s += &entry(c, &format!("//{}", title(c, es)));
    }
    s + END + "\n"
}

fn systemd(copies: &[&Copy], running: &str, es: bool) -> Res {
    let name = |c: &Copy| format!("liminal-copia-{}.conf", c.id);
    for f in fs::read_dir(ENTRIES).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().into_owned();
        if n.starts_with("liminal-copia-") && !copies.iter().any(|c| name(c) == n) {
            let _ = fs::remove_file(f.path());
        }
    }
    for (i, c) in copies.iter().enumerate() {
        let text = format!(
            "title {}\nsort-key 90-{i}\nlinux /{KERNELS}/{b}/{}\ninitrd /{KERNELS}/{b}/{}\noptions {}\n",
            title(c, es),
            KERNEL[0],
            KERNEL[1],
            options(running, &c.id),
            b = c.boot
        );
        write(&Path::new(ENTRIES).join(name(c)), text)?;
    }
    Ok(())
}

fn grub(copies: &[&Copy], rescue: Option<&Copy>, running: &str, es: bool) -> Res<String> {
    if copies.is_empty() {
        return Ok(String::new());
    }
    let run = super::copies::run;
    let search =
        |at: &str| run("findmnt", &["-no", "UUID", at]).map(|id| format!("search --no-floppy --fs-uuid --set=root {id}"));
    let (search, own) = if separate_boot() { (search("/boot")?, true) } else { (search("/")?, false) };
    let entry = |c: &Copy, title: &str, id: &str| {
        let dir = if own { format!("/{KERNELS}/{}", c.boot) } else { format!("/{FOLDER}/{}/root/boot", c.id) };
        format!(
            "menuentry \"{title}\" --class liminal --id {id} {{\n    insmod part_gpt\n    insmod fat\n    insmod btrfs\n    {search}\n    linux {dir}/{} {}\n    initrd {dir}/{}\n}}\n",
            KERNEL[0],
            options(running, &c.id),
            KERNEL[1]
        )
    };
    let mut s = String::new();
    if let Some(c) = rescue {
        s += &entry(c, rescue_title(es), "liminal-rescate");
        s += "set default=liminal-rescate\n";
    }
    s += &format!("submenu \"{}\" --class liminal {{\n", heading(es));
    for c in copies {
        s += &entry(c, &title(c, es), &format!("liminal-copia-{}", c.id));
    }
    Ok(s + "}\n")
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
        let c = copy();
        let once = limine(base, &[&c], None, running, true);
        assert!(once.contains("//Antes de actualizar - 22/12 20:10\n"), "{once}");
        assert!(once.contains("    path: boot():/liminal/copias/abc/vmlinuz-linux\n"));
        assert!(once.contains("cmdline: root=UUID=x rw quiet resume=UUID=x rootflags=subvol=@liminal/20261222-201005/root\n"));
        assert_eq!(limine(&once, &[&c], None, running, true), once);
        assert_eq!(limine(&once, &[], None, running, true), base);
    }

    #[test]
    fn while_changing_a_copy_starts_by_itself() {
        let base = "timeout: 5\ndefault_entry: 2\n\n/Liminal OS\n    protocol: linux\n\n/Windows\n    protocol: efi\n";
        let c = copy();
        let calm = limine(base, &[&c], None, "root=UUID=x", true);
        let during = limine(&calm, &[&c], Some(&c), "root=UUID=x", true);
        assert!(during.starts_with("timeout: 5\ndefault_entry: 1\n# liminal: default_entry: 2\n"), "{during}");
        let entries: Vec<&str> = during.lines().filter(|l| l.starts_with('/') && !l.starts_with("//")).collect();
        assert_eq!(entries[..2], ["/Liminal OS (antes del cambio)", "/Liminal OS"]);
        assert_eq!(limine(&during, &[&c], Some(&c), "root=UUID=x", true), during);
        assert_eq!(limine(&during, &[&c], None, "root=UUID=x", true), calm);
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
    fn titles() {
        assert_eq!(title(&copy(), false), "Before updating - 2026-12-22 20:10");
    }
}
