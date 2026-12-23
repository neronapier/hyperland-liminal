//! What makes the computer start: the kernel in its place, and one of the three boot loaders.
//!
//! The menus only name `vmlinuz-linux` and `initramfs-linux.img`, which pacman replaces when it updates the kernel, so they never change.
use crate::{
    Res,
    answers::Answers,
    cards, data,
    disks::{Disk, Part},
    install::{inside, put},
    layout::Layout,
    partition::{ROOT, Volume, crypttab, fstab, uuid},
    sys::{cmd, log},
    ui::{progress, t, warn},
};
use std::{fs, path::Path};

const LIMINE: &str = "/usr/share/limine/BOOTX64.EFI";
const SYSTEMD: &str = "/usr/lib/systemd/boot/efi/systemd-bootx64.efi";
const GRUB: &str = "/usr/bin/grub-install";
const SHELL: &str = "/usr/share/edk2-shell/x64/Shell_Full.efi";
const WINDOWS: &str = "/EFI/Microsoft/Boot/bootmgfw.efi";
/// Name in the menu of the firmware.
const NAME: &str = "Liminal OS";
const HOOKS: &str = "etc/pacman.d/hooks";
/// Where the look of each menu comes from, if the image has it. `limine.conf` holds only global options.
const LIMINE_THEME: &str = "usr/share/liminal-os/limine";
const GRUB_THEME: &str = "usr/share/grub/themes/liminal";
const SPANISH: &str = "/usr/share/liminal-os/arranque/es";
/// Changes `Liminal OS Linux` to `Liminal OS`: GRUB adds the word to the name of any distribution.
const GRUB_TITLE: [&str; 2] = [r#"s/^\( *OS="${GRUB_DISTRIBUTOR}\) Linux"/\1"/"#, "/etc/grub.d/10_linux"];
/// «Loading Linux…», in a console between the menu and the animation. The errors are still shown.
const GRUB_CHATTER: [&str; 2] = [r#"/^[[:space:]]*echo[[:space:]].$(echo "$message" | grub_quote)/d"#, "/etc/grub.d/10_linux"];
/// The only text of the menu that GRUB does not translate.
const GRUB_FIRMWARE: [&str; 2] =
    [r#"s/^LABEL="UEFI Firmware Settings"$/LABEL="Configuración del equipo (UEFI)"/"#, "/etc/grub.d/30_uefi-firmware"];

/// The boot loaders that the image brings, the default one first.
pub fn available() -> Vec<&'static str> {
    let all = [("limine", LIMINE), ("systemd-boot", SYSTEMD), ("grub", GRUB)];
    all.into_iter().filter(|(_, f)| Path::new(f).is_file()).map(|(k, _)| k).collect()
}

/// The partition where Windows starts, which is never written to.
struct Windows {
    path: String,
    /// Identifiers of the partition and of its file system.
    partition: String,
    files: String,
}

fn windows(l: &Layout, disks: &[Disk]) -> Option<Windows> {
    let gone = |path: &str| l.deleted.iter().any(|d| d.path == path) || l.slots.iter().any(|s| s.path == path && s.formats());
    let is = |p: &&Part| p.found.os.starts_with("Windows");
    let left = disks.iter().flat_map(|d| &d.parts).filter(is).any(|p| !gone(&p.path));
    if !left && disks.iter().flat_map(|d| &d.parts).any(|p| is(&p)) {
        // The only one there was has just been erased; its boot manager would start nothing.
        return None;
    }
    disks.iter().filter(|d| !(l.fresh && d.path == l.disk.path)).find_map(|d| {
        let p = d.parts.iter().find(|p| p.found.windows_boot && !gone(&p.path))?;
        let partition = d.layout.rows.iter().find(|r| r.path == p.path)?.field("uuid").to_lowercase();
        Some(Windows { path: p.path.clone(), partition, files: uuid(&p.path).ok()? })
    })
}

fn inside_exists(path: &str) -> bool {
    Path::new(ROOT).join(path).exists()
}

fn options(volumes: &[Volume], plymouth: bool) -> Res<String> {
    let root = volumes.first().filter(|v| v.used.mount == "/").ok_or("/")?;
    let mut s = if root.mapper.is_empty() {
        format!("root=UUID={}", uuid(&root.device)?)
    } else {
        // Asks until it is right: at the third failure, systemd would leave a black screen with an emergency console. And it
        // waits for whoever is slow to type: after two minutes, it would give up going back to what was hibernated.
        let wait = "rd.luks.options=tries=0 resumeflags=x-systemd.device-timeout=infinity";
        format!("rd.luks.name={}={} {wait} root={}", uuid(&root.partition)?, root.mapper, root.device)
    };
    if root.used.fs == "btrfs" {
        s += " rootflags=subvol=@";
    }
    s += " rw quiet loglevel=3 systemd.show_status=auto rd.udev.log_level=3 vt.global_cursor_default=0";
    Ok(if plymouth { s + " splash" } else { s })
}

fn hooks(plymouth: bool, luks: bool) -> String {
    let (p, l) = (if plymouth { " plymouth" } else { "" }, if luks { " sd-encrypt" } else { "" });
    // Before «autodetect» it takes the drivers of every keyboard, not only of the one that is plugged in now: with another one,
    // the password of the disk could not be typed.
    let (first, then) = if luks { (" keyboard", "") } else { ("", " keyboard") };
    let hooks =
        format!("HOOKS=(base systemd{first} autodetect microcode modconf kms{p}{then} sd-vconsole block{l} filesystems fsck)\n");
    // The startup does not know the language. The animation asks for the password in Spanish if it finds these images.
    let spanish = format!("case $(sed -n 's/^LANG=//p' /etc/locale.conf) in es*) FILES+=({SPANISH}/*.png) ;; esac\n");
    if plymouth && luks { hooks + &spanish } else { hooks }
}

/// The kernel in `/boot`, and the image that starts it.
pub fn kernel(l: &Layout, volumes: &[Volume]) -> Res {
    put("etc/fstab", &fstab(volumes, uuid)?)?;
    let table = crypttab(volumes, uuid)?;
    if !table.is_empty() {
        put("etc/crypttab", &table)?;
    }
    let modules = format!("{ROOT}/usr/lib/modules");
    let found = fs::read_dir(&modules).map_err(|e| format!("{modules}: {e}"))?;
    let file = found.flatten().map(|d| d.path().join("vmlinuz")).find(|p| p.is_file());
    let file = file.ok_or_else(|| t("la imagen no trae el núcleo", "the image has no kernel"))?;
    // The image comes without it.
    cmd("install", &["-Dm644", &file.to_string_lossy(), &format!("{ROOT}/boot/vmlinuz-linux")])?;
    let preset = format!("{ROOT}/usr/share/mkinitcpio/hook.preset");
    let preset = fs::read_to_string(&preset).map_err(|e| format!("{preset}: {e}"))?;
    put("etc/mkinitcpio.d/linux.preset", &preset.replace("%PKGBASE%", "linux"))?;
    let luks = l.at("/").is_some_and(|(_, u)| u.encrypt);
    put("etc/mkinitcpio.conf.d/liminal.conf", &hooks(inside_exists("usr/bin/plymouth"), luks))?;
    // The driver of NVIDIA is not here yet: it changes this when it is installed.
    cards::configure(Path::new(ROOT), &data::cards(), false)?;
    progress(0.2);
    inside("mkinitcpio", &["-P"])?;
    progress(0.7);
    Ok(())
}

pub fn loader(a: &Answers, l: &Layout, volumes: &[Volume], disks: &[Disk]) -> Res {
    let (slot, used) = l.esp().ok_or("ESP")?;
    let windows = windows(l, disks);
    let ours = used.format;
    let plymouth = inside_exists("usr/bin/plymouth");
    let menu = Menu {
        language: a.locale.clone(),
        options: options(volumes, plymouth)?,
        // Without another system there is nothing to choose, but the menu is still needed when something goes wrong.
        timeout: if windows.is_some() { 5 } else { 2 },
        windows,
        esp: used.mount.trim_start_matches('/').to_owned(),
        ours,
        esp_path: slot.path.clone(),
    };
    let app = match a.bootloader.as_str() {
        "limine" => menu.limine()?,
        "systemd-boot" => menu.systemd()?,
        "grub" => menu.grub()?,
        b => return Err(b.to_owned()),
    };
    if !Path::new(ROOT).join(&menu.esp).join(app.trim_start_matches('/')).is_file() {
        return Err(t("no se ha podido instalar el gestor de arranque", "the boot loader could not be installed"));
    }
    if let Err(e) = register(l, &slot.path, &app) {
        log(&e);
        let disk = &l.disk.path;
        if ours {
            warn(t(
                &format!(
                    "El equipo no ha guardado la entrada de arranque. Si no arranca Liminal OS, elige el disco {disk} en el menú de arranque del equipo."
                ),
                &format!(
                    "The computer did not save the boot entry. If Liminal OS does not start, choose the disk {disk} in the boot menu of the computer."
                ),
            ));
        } else {
            return Err(t(
                &format!("no se ha podido registrar el arranque. {e}"),
                &format!("the boot entry could not be saved. {e}"),
            ));
        }
    }
    cmd("sync", &["-f", ROOT]).map(drop)
}

struct Menu {
    language: String,
    options: String,
    timeout: u8,
    windows: Option<Windows>,
    /// Folder of the EFI partition, without the first `/`, and its device.
    esp: String,
    esp_path: String,
    /// It has just been created. If not, other systems start from it and their files are left alone.
    ours: bool,
}

/// Look of Limine's menu when the image has no theme.
const PLAIN: &str = "interface_branding:\ninterface_help_hidden: yes\ninterface_help_colour: 8f918c\nterm_font_scale: 2x2\nterm_palette: 141413;ffb4ab;b9ccb4;c8c8a9;a2ced9;d3bfe6;a2ced9;c6c7c1\nterm_background: 00141413\nterm_foreground: e4e2dd\n";

/// The place where any firmware looks, even without an entry.
const FALLBACK: &str = "/EFI/BOOT/BOOTX64.EFI";

fn hook(name: &str, target: &str, when: &str, exec: &str) -> Res {
    put(
        &format!("{HOOKS}/{name}.hook"),
        &format!(
            "[Trigger]\nOperation = Install\nOperation = Upgrade\n{when}Type = Path\nTarget = {target}\n\n[Action]\nDescription = Updating the boot loader...\nWhen = PostTransaction\nExec = {exec}\n"
        ),
    )
}

impl Menu {
    fn at(&self, path: &str) -> String {
        format!("{}/{}", self.esp, path.trim_start_matches('/'))
    }

    fn limine(&self) -> Res<String> {
        let (app, conf) =
            if self.ours { (FALLBACK, "/limine.conf") } else { ("/EFI/liminal/BOOTX64.EFI", "/EFI/liminal/limine.conf") };
        let copy = ["-Dm644", LIMINE, &format!("/{}", self.at(app))];
        inside("install", &copy)?;
        // Through a file next to it: a cut never leaves half a loader.
        let update = format!("/usr/bin/liminal root-kernel loader {LIMINE} /{}", self.at(app));
        hook("90-liminal-limine", LIMINE.trim_start_matches('/'), "", &update)?;
        let theme = Path::new(ROOT).join(LIMINE_THEME);
        let mut look = String::new();
        for f in fs::read_dir(&theme).into_iter().flatten().flatten().filter(|f| f.path().is_file()) {
            if f.file_name() == "limine.conf" {
                look = fs::read_to_string(f.path()).map_err(|e| format!("{}: {e}", f.path().display()))?;
            } else {
                let to = format!("{ROOT}/{}", self.at(&format!("/liminal/{}", f.file_name().to_string_lossy())));
                cmd("install", &["-Dm644", &f.path().to_string_lossy(), &to])?;
            }
        }
        put(&self.at(conf), &self.limine_conf(&look))?;
        Ok(app.into())
    }

    fn limine_conf(&self, look: &str) -> String {
        let look = if look.is_empty() { PLAIN } else { look };
        let mut s = format!(
            "timeout: {}\ndefault_entry: 1\neditor_enabled: no\nterse: yes\n{}\n\n/{NAME}\n    protocol: linux\n    path: boot():/vmlinuz-linux\n    module_path: boot():/initramfs-linux.img\n    cmdline: {}\n",
            self.timeout,
            look.trim_end(),
            self.options
        );
        if let Some(w) = &self.windows {
            s += &format!("\n/Windows\n    protocol: efi\n    path: guid({}):{WINDOWS}\n", w.partition);
        }
        s
    }

    fn systemd(&self) -> Res<String> {
        let own = "/EFI/systemd/systemd-bootx64.efi";
        if self.ours {
            cmd("bootctl", &["--esp-path", &format!("{ROOT}/{}", self.esp), "--no-variables", "install"])?;
        } else {
            inside("install", &["-Dm644", SYSTEMD, &format!("/{}", self.at(own))])?;
        }
        // By itself it lists the Windows of a shared partition, even one that has just been erased.
        let auto = if self.windows.is_some() { "" } else { "auto-entries no\n" };
        put(
            &self.at("/loader/loader.conf"),
            &format!("default liminal.conf\ntimeout {}\nconsole-mode keep\neditor no\nauto-firmware no\n{auto}", self.timeout),
        )?;
        put(
            &self.at("/loader/entries/liminal.conf"),
            &format!("title {NAME}\nsort-key 01\nlinux /vmlinuz-linux\ninitrd /initramfs-linux.img\noptions {}\n", self.options),
        )?;
        // systemd-boot only finds the systems of its own partition. The UEFI shell can start one from any other.
        if self.windows.as_ref().is_some_and(|w| w.path != self.esp_path) {
            inside("install", &["-Dm644", SHELL, &format!("/{}", self.at("/EFI/liminal/shell.efi"))])?;
            let windows = WINDOWS.replace('/', "\\");
            put(
                &self.at("/EFI/liminal/startup.nsh"),
                &format!(
                    "@echo -off\r\nfor %a run (0 63)\r\n  if exist fs%a:{windows} then\r\n    fs%a:{windows}\r\n  endif\r\nendfor\r\n"
                ),
            )?;
            put(
                &self.at("/loader/entries/windows.conf"),
                "title Windows\nsort-key 02\nefi /EFI/liminal/shell.efi\noptions -nointerrupt -nomap -noversion -delay 0\n",
            )?;
        }
        inside("systemctl", &["enable", "systemd-boot-update"])?;
        Ok(own.into())
    }

    fn grub(&self) -> Res<String> {
        let folder = format!("/{}", self.esp);
        let mut install = vec!["--target=x86_64-efi", "--efi-directory", &folder, "--no-nvram"];
        // With --removable it goes to the place where any firmware looks.
        install.extend(if self.ours { ["--removable", "--recheck"] } else { ["--bootloader-id=liminal", "--recheck"] });
        // GRUB cannot read an encrypted root, so it uses a copy next to its menu.
        let mut theme = String::new();
        if inside_exists(&format!("{GRUB_THEME}/theme.txt")) {
            inside("mkdir", &["-p", "/boot/grub/themes"])?;
            inside("cp", &["-rT", "--no-preserve=all", &format!("/{GRUB_THEME}"), "/boot/grub/themes/liminal"])?;
            theme = "GRUB_THEME=\"/boot/grub/themes/liminal/theme.txt\"\n".into();
        }
        // The root is added by grub-mkconfig, except what it does not know: the encryption.
        let (luks, rest): (Vec<_>, Vec<_>) = self.options.split(' ').partition(|o| o.starts_with("rd.luks."));
        let own = |o: &&&str| !["root=", "rootflags="].iter().any(|p| o.starts_with(p)) && **o != "rw";
        let rest: Vec<&str> = rest.iter().filter(own).copied().collect();
        put(
            "etc/default/grub",
            &format!(
                "# Tras cambiar algo: grub-mkconfig -o /boot/grub/grub.cfg\nGRUB_DEFAULT=0\nGRUB_TIMEOUT={}\nGRUB_TIMEOUT_STYLE=menu\nGRUB_DISTRIBUTOR=\"{NAME}\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"{}\"\nGRUB_CMDLINE_LINUX=\"{}\"\nGRUB_PRELOAD_MODULES=\"part_gpt part_msdos\"\nGRUB_TERMINAL_INPUT=console\nGRUB_TERMINAL_OUTPUT=gfxterm\nGRUB_GFXMODE=auto\nGRUB_GFXPAYLOAD_LINUX=keep\nGRUB_DISABLE_RECOVERY=true\nGRUB_DISABLE_BOOTNEXT=true\nGRUB_DISABLE_OS_PROBER=true\n{theme}",
                self.timeout,
                rest.join(" "),
                luks.join(" ")
            ),
        )?;
        if let Some(w) = &self.windows {
            let file = "etc/grub.d/15_windows";
            put(
                file,
                &format!(
                    "#!/bin/sh\nexec tail -n +3 $0\nmenuentry \"Windows\" --class windows {{\n    insmod part_gpt\n    insmod fat\n    insmod chain\n    search --no-floppy --fs-uuid --set=root {}\n    chainloader {WINDOWS}\n}}\n",
                    w.files
                ),
            )?;
            cmd("chmod", &["755", &format!("{ROOT}/{file}")])?;
        }
        let mut texts = vec![GRUB_TITLE, GRUB_CHATTER];
        if self.language.starts_with("es") {
            texts.push(GRUB_FIRMWARE);
        }
        for [change, file] in &texts {
            inside("sed", &["-i", change, file])?;
        }
        inside("grub-install", &install)?;
        progress(0.85);
        // Its texts come out in the language of whoever runs it.
        let language = format!("LC_ALL={}", self.language);
        inside("env", &[&language, "grub-mkconfig", "-o", "/boot/grub/grub.cfg"])?;
        let config = Path::new(ROOT).join("boot/grub/grub.cfg");
        if !fs::read_to_string(&config).is_ok_and(|c| c.contains("vmlinuz-linux")) {
            return Err(t("GRUB no ha encontrado el núcleo", "GRUB did not find the kernel"));
        }
        // The loader and its modules must be of the same version; other kernels get their entry.
        hook("91-liminal-grub", "usr/bin/grub-install", "", &format!("/usr/bin/grub-install {}", install.join(" ")))?;
        // A new version of GRUB brings its scripts again. Each change only finds something in its own.
        let changes: String = texts.iter().map(|[change, _]| format!(" -e '{change}'")).collect();
        let mut files: Vec<&str> = texts.iter().map(|[_, file]| *file).collect();
        files.dedup();
        let title = format!("/usr/bin/sed -i{changes} {}", files.join(" "));
        hook("90-liminal-grub-title", GRUB_TITLE[1].trim_start_matches('/'), "", &title)?;
        let remove = "Operation = Remove\n";
        hook(
            "95-liminal-grub-menu",
            "usr/lib/modules/*/vmlinuz",
            remove,
            // Not grub-mkconfig itself, which writes over the menu in use.
            "/usr/bin/liminal root-kernel menu",
        )?;
        Ok(if self.ours { FALLBACK } else { "/EFI/liminal/grubx64.efi" }.into())
    }
}

/// The entry of the firmware, that also puts it first.
fn register(l: &Layout, partition: &str, app: &str) -> Res {
    let disk = l.disk.path.as_str();
    let number = partition.strip_prefix(disk).unwrap_or_default().trim_start_matches('p');
    let left: Vec<String> = l.slots.iter().map(|s| s.uuid().to_lowercase()).collect();
    let gone: Vec<String> =
        l.disk.layout.rows.iter().map(|r| r.field("uuid").to_lowercase()).filter(|id| !left.contains(id)).collect();
    for n in stale(&cmd("efibootmgr", &[] as &[&str])?, &gone) {
        cmd("efibootmgr", &["--quiet", "--bootnum", &n, "--delete-bootnum"])?;
    }
    let app = app.replace('/', "\\");
    cmd("efibootmgr", &["--quiet", "--create", "--disk", disk, "--part", number, "--label", NAME, "--loader", &app]).map(drop)
}

/// Entries of ours whose partition has just been deleted. One that is only missing can be in a disk that is unplugged: `Boot0003* Liminal OS<TAB>HD(1,GPT,57d7…,0x800,0x64000)/…`.
fn stale(entries: &str, gone: &[String]) -> Vec<String> {
    let one = |l: &str| {
        let (head, place) = l.strip_prefix("Boot")?.split_once('\t')?;
        let (number, name) = head.split_at_checked(4)?;
        let id = place.strip_prefix("HD(")?.split(',').nth(2)?.to_lowercase();
        (name.trim_start_matches('*').trim() == NAME && gone.contains(&id)).then(|| number.to_owned())
    };
    entries.lines().filter_map(one).collect()
}

/// Removes from the new system the boot loaders that were not chosen.
pub fn unused(a: &Answers) -> Vec<&'static str> {
    let all = [("limine", "limine"), ("grub", "grub")];
    let mut v: Vec<_> = all.into_iter().filter(|(k, _)| *k != a.bootloader).map(|(_, p)| p).collect();
    if a.bootloader != "systemd-boot" {
        v.push("edk2-shell");
    }
    v
}

/// Whether what starts the computer is whole, after a program has updated the system.
pub fn healthy() -> bool {
    ["vmlinuz-linux", "initramfs-linux.img"]
        .iter()
        .all(|f| fs::metadata(Path::new(ROOT).join("boot").join(f)).is_ok_and(|m| m.len() > 1 << 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus() {
        let mut m = Menu {
            language: "es_PE.UTF-8".into(),
            options: "root=UUID=x rw".into(),
            timeout: 5,
            windows: Some(Windows { path: "/dev/a1".into(), partition: "p-1".into(), files: "F".into() }),
            esp: "boot".into(),
            esp_path: "/dev/b1".into(),
            ours: true,
        };
        let c = m.limine_conf("wallpaper: boot():/liminal/fondo.png\n");
        assert!(c.contains("wallpaper: boot():/liminal/fondo.png\n\n/Liminal OS\n    protocol: linux\n"));
        assert!(c.contains("    cmdline: root=UUID=x rw\n") && c.ends_with("path: guid(p-1):/EFI/Microsoft/Boot/bootmgfw.efi\n"));
        m.windows = None;
        assert!(!m.limine_conf("").contains("Windows"));
        assert_eq!(m.at("/EFI/x"), "boot/EFI/x");
    }

    #[test]
    fn image() {
        assert!(hooks(false, false).contains("kms keyboard sd-vconsole block filesystems"));
        assert!(
            hooks(true, true).contains(SPANISH) && !hooks(true, false).contains("FILES") && !hooks(false, true).contains("FILES")
        );
        assert!(
            hooks(true, true)
                .contains("systemd keyboard autodetect microcode modconf kms plymouth sd-vconsole block sd-encrypt filesystems")
        );
    }

    #[test]
    fn old_entries() {
        let e = "BootCurrent: 0001\nBootOrder: 0001\nBoot0001* Liminal OS\tHD(1,GPT,AAAA-1,0x800,0x200000)/\\EFI\\BOOT\nBoot0002* Liminal OS\tHD(1,GPT,bbbb-2,0x800,0x2)/x\nBoot0003* Windows Boot Manager\tHD(1,GPT,cccc,0x800,0x2)/x\nBoot0004* UEFI PXE\tPciRoot(0x0)\n";
        assert_eq!(stale(e, &["bbbb-2".into(), "cccc".into()]), ["0002"]);
        assert!(stale(e, &[]).is_empty() && stale("", &["bbbb-2".into()]).is_empty());
    }
}
