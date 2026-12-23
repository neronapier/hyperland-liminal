//! The copies in the boot menu, for when the system does not start. Each one starts its own system with its own kernel.
use super::copies::{Copy, FOLDER, KERNEL, KERNELS, separate_boot};
use crate::util::*;
use std::{fs, path::Path};

const BEGIN: &str = "# liminal: copias";
const END: &str = "# liminal: fin de las copias";
const LIMINE: [&str; 4] =
    ["/boot/limine.conf", "/boot/EFI/liminal/limine.conf", "/efi/limine.conf", "/efi/EFI/liminal/limine.conf"];
const ENTRIES: &str = "/boot/loader/entries";
/// `/etc/grub.d/42_liminal_copias` makes GRUB's menu read it.
const GRUB: &str = "/boot/grub/liminal-copias.cfg";

/// What the kernel is told now, with the folder of a copy as its system.
fn options(running: &str, id: &str) -> String {
    let own = |o: &&str| !["BOOT_IMAGE=", "initrd=", "rootflags="].iter().any(|p| o.starts_with(p));
    let kept: Vec<&str> = running.split_whitespace().filter(own).collect();
    format!("{} rootflags=subvol={FOLDER}/{id}/root", kept.join(" "))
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

pub fn write_all(copies: &[Copy]) -> Res {
    let running = fs::read_to_string("/proc/cmdline").map_err(|e| format!("/proc/cmdline: {e}"))?;
    let es = spanish();
    // Without a kernel in its partition, the menu has nothing to start.
    let shown: Vec<&Copy> = copies.iter().rev().filter(|c| !separate_boot() || !c.boot.is_empty()).collect();
    for f in LIMINE.iter().map(Path::new).filter(|f| f.is_file()) {
        let old = fs::read_to_string(f).map_err(|e| fail(f, e))?;
        let new = limine(&old, &shown, &running, es);
        if new != old {
            write(f, new)?;
        }
    }
    if Path::new(ENTRIES).join("liminal.conf").is_file() {
        systemd(&shown, &running, es)?;
    }
    if Path::new("/boot/grub/grub.cfg").is_file() {
        write(Path::new(GRUB), grub(&shown, &running, es)?)?;
        // Someone may have installed GRUB before this existed.
        if !fs::read_to_string("/boot/grub/grub.cfg").is_ok_and(|t| t.contains("liminal-copias.cfg")) {
            super::copies::run("grub-mkconfig", &["-o", "/boot/grub/grub.cfg"])?;
        }
    }
    Ok(())
}

fn heading(es: bool) -> &'static str {
    if es { "Volver a una copia anterior" } else { "Go back to an earlier copy" }
}

fn limine(old: &str, copies: &[&Copy], running: &str, es: bool) -> String {
    let mut s = match (old.find(BEGIN), old.find(END)) {
        (Some(a), Some(b)) if a < b => format!("{}{}", &old[..a], old[b + END.len()..].trim_start_matches('\n')),
        _ => old.to_owned(),
    };
    s.truncate(s.trim_end().len());
    s.push('\n');
    if copies.is_empty() {
        return s;
    }
    s += &format!("\n{BEGIN}\n/{}\n", heading(es));
    for c in copies {
        let at = |f: &str| format!("boot():/{KERNELS}/{}/{f}", c.boot);
        s += &format!(
            "//{}\n    protocol: linux\n    path: {}\n    module_path: {}\n    cmdline: {}\n",
            title(c, es),
            at(KERNEL[0]),
            at(KERNEL[1]),
            options(running, &c.id)
        );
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

fn grub(copies: &[&Copy], running: &str, es: bool) -> Res<String> {
    if copies.is_empty() {
        return Ok(String::new());
    }
    let run = super::copies::run;
    let search =
        |at: &str| run("findmnt", &["-no", "UUID", at]).map(|id| format!("search --no-floppy --fs-uuid --set=root {id}"));
    let (search, own) = if separate_boot() { (search("/boot")?, true) } else { (search("/")?, false) };
    let mut s = format!("submenu \"{}\" --class liminal {{\n", heading(es));
    for c in copies {
        let dir = if own { format!("/{KERNELS}/{}", c.boot) } else { format!("/{FOLDER}/{}/root/boot", c.id) };
        s += &format!(
            "    menuentry \"{}\" --class liminal {{\n        insmod part_gpt\n        insmod fat\n        insmod btrfs\n        {search}\n        linux {dir}/{} {}\n        initrd {dir}/{}\n    }}\n",
            title(c, es),
            KERNEL[0],
            options(running, &c.id),
            KERNEL[1]
        );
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
        let once = limine(base, &[&c], running, true);
        assert!(once.contains("//Antes de actualizar - 22/12 20:10\n"), "{once}");
        assert!(once.contains("    path: boot():/liminal/copias/abc/vmlinuz-linux\n"));
        assert!(once.contains("cmdline: root=UUID=x rw quiet rootflags=subvol=@liminal/20261222-201005/root\n"));
        assert_eq!(limine(&once, &[&c], running, true), once);
        assert_eq!(limine(&once, &[], running, true), base);
    }

    #[test]
    fn titles() {
        assert_eq!(title(&copy(), false), "Before updating - 2026-12-22 20:10");
    }
}
