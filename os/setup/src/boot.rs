//! What makes the computer start: the kernel in its place, and one of the three boot loaders.
//!
//! A new boot partition starts saying that the installation did not end, and goes on like that until all the rest is written in
//! the disk. In one that is shared with other systems, ours is not in the menu of the firmware until then.
//!
//! The menus only name `vmlinuz-linux` and `initramfs-linux.img`, which pacman replaces when it updates the kernel, so they never change.
use crate::{
    Res,
    answers::Answers,
    cards, data,
    disks::{Disk, Part},
    install::{inside, put},
    layout::Layout,
    partition::{ROOT, Volume, WORK, crypttab, fstab, uuid},
    probe,
    sys::{cmd, log, replace, write},
    ui::{progress, t, warn},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

const LIMINE: &str = "/usr/share/limine/BOOTX64.EFI";
const SYSTEMD: &str = "/usr/lib/systemd/boot/efi/systemd-bootx64.efi";
const GRUB: &str = "/usr/bin/grub-install";
const SHELL: &str = "/usr/share/edk2-shell/x64/Shell_Full.efi";
const WINDOWS: &str = "/EFI/Microsoft/Boot/bootmgfw.efi";
/// Name in the menu of the firmware.
pub const NAME: &str = "Liminal OS";
pub const HOOKS: &str = "etc/pacman.d/hooks";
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

/// In the system, until the installation ends.
pub const UNFINISHED: &str = "etc/liminal-setup.pendiente";
/// The same, in a boot partition that is shared: what has these names is of the installation that was cut.
pub const PENDING: &str = "EFI/liminal/pendiente";
/// First line of the menu that says it.
pub const NOTICE: &str = "# liminal: instalacion sin terminar\n";

/// The boot loaders that the image brings, the default one first.
pub fn available() -> Vec<&'static str> {
    let all = [("limine", LIMINE), ("systemd-boot", SYSTEMD), ("grub", GRUB)];
    all.into_iter().filter(|(_, f)| Path::new(f).is_file()).map(|(k, _)| k).collect()
}

/// The partition where Windows starts, which is never written to.
pub struct Windows {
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

/// The Windows that a menu written again has to go on offering. It looks inside the boot partitions, so none can be in use.
pub fn any_windows(disks: &[Disk]) -> Option<Windows> {
    disks.iter().find_map(|d| {
        let boots = |p: &&Part| p.fs == "fat32" && probe::look(&p.path, &p.fs, p.size).windows_boot;
        let p = d.parts.iter().find(boots)?;
        let partition = d.layout.rows.iter().find(|r| r.path == p.path)?.field("uuid").to_lowercase();
        Some(Windows { path: p.path.clone(), partition, files: uuid(&p.path).ok()? })
    })
}

/// A file of the new system.
fn installed(path: &str) -> Res<Vec<u8>> {
    let file = Path::new(ROOT).join(path.trim_start_matches('/'));
    fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
}

pub fn inside_exists(path: &str) -> bool {
    Path::new(ROOT).join(path).exists()
}

pub fn options(volumes: &[Volume], plymouth: bool) -> Res<String> {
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

pub fn hooks(plymouth: bool, luks: bool) -> String {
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

/// What tells mkinitcpio which images a kernel has.
pub fn preset(package: &str) -> Res {
    let from = format!("{ROOT}/usr/share/mkinitcpio/hook.preset");
    let text = fs::read_to_string(&from).map_err(|e| format!("{from}: {e}"))?;
    put(&format!("etc/mkinitcpio.d/{package}.preset"), &text.replace("%PKGBASE%", package))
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
    preset("linux")?;
    let luks = l.at("/").is_some_and(|(_, u)| u.encrypt);
    put("etc/mkinitcpio.conf.d/liminal.conf", &hooks(inside_exists("usr/bin/plymouth"), luks))?;
    // The driver of NVIDIA is not here yet: it changes this when it is installed.
    cards::configure(Path::new(ROOT), &data::cards(), None)?;
    progress(0.2);
    inside("mkinitcpio", &["-P"])?;
    progress(0.7);
    Ok(())
}

/// A menu that only says what has happened. Without accents: the letters of the menu are few.
pub fn notice(look: &str) -> String {
    let look = if look.is_empty() { PLAIN } else { look };
    let title = t("La instalacion de Liminal OS no termino", "The installation of Liminal OS did not finish");
    let what =
        t("Arranca con el USB de Liminal OS e instalalo otra vez.", "Start from the Liminal OS USB drive and install it again.");
    // There is nothing to start: choosing it shows the menu again.
    format!(
        "{NOTICE}timeout: no\neditor_enabled: no\nterse: yes\n{}\n\n/{title}\n    comment: {what}\n    protocol: efi\n    path: boot():{FALLBACK}\n",
        look.trim_end()
    )
}

/// The look of Limine's menu: its options, and the images it uses go to the partition. `from`: the system that has them.
fn limine_look(from: &Path, esp: &Path) -> Res<String> {
    let mut look = String::new();
    for f in fs::read_dir(from.join(LIMINE_THEME)).into_iter().flatten().flatten().filter(|f| f.path().is_file()) {
        let content = fs::read(f.path()).map_err(|e| format!("{}: {e}", f.path().display()))?;
        if f.file_name() == "limine.conf" {
            look = String::from_utf8_lossy(&content).into_owned();
        } else {
            replace(&esp.join("liminal").join(f.file_name()), &content)?;
        }
    }
    Ok(look)
}

/// Whoever starts a disk with half an installation is told so, whatever boot loader was chosen.
pub fn warn_unfinished(device: &str) -> Res {
    let Ok(limine) = fs::read(LIMINE) else { return Ok(()) };
    let esp = Path::new(WORK);
    cmd("mount", &["--mkdir", "-t", "vfat", device, WORK])?;
    let put = || {
        // The notice first: it is also what tells that nobody needs this partition.
        replace(&esp.join("limine.conf"), notice("").as_bytes())?;
        replace(&esp.join(FALLBACK.trim_start_matches('/')), &limine)?;
        let look = limine_look(Path::new("/"), esp)?;
        replace(&esp.join("limine.conf"), notice(&look).as_bytes())
    };
    let done = put();
    done.and(cmd("umount", &[WORK]).map(drop))
}

/// Everything is mounted and nothing has been copied yet.
pub fn begin(l: &Layout) -> Res {
    write(&Path::new(ROOT).join(UNFINISHED), "")?;
    match l.esp() {
        Some((_, used)) if !used.format => write(&Path::new(ROOT).join(used.mount.trim_start_matches('/')).join(PENDING), ""),
        _ => Ok(()),
    }
}

/// Everything but what makes the computer choose it, which is for `Loader::finish`.
pub fn loader(a: &Answers, l: &Layout, volumes: &[Volume], disks: &[Disk]) -> Res<Loader> {
    let (slot, used) = l.esp().ok_or("ESP")?;
    let windows = windows(l, disks);
    let ours = used.format;
    let plymouth = inside_exists("usr/bin/plymouth");
    let menu = Menu {
        language: a.locale.clone(),
        options: options(volumes, plymouth)?,
        // Without another system there is nothing to choose, but the menu is still needed when something goes wrong.
        timeout: if windows.is_some() { 3 } else { 2 },
        windows,
        esp: used.mount.trim_start_matches('/').to_owned(),
        ours,
        esp_path: slot.path.clone(),
    };
    match a.bootloader.as_str() {
        "limine" => menu.limine()?,
        "systemd-boot" => menu.systemd()?,
        "grub" => menu.grub()?,
        b => return Err(b.to_owned()),
    }
    Ok(Loader { menu, name: a.bootloader.clone(), layout: l.clone() })
}

/// One that is ready but that does not start by itself yet.
pub struct Loader {
    menu: Menu,
    name: String,
    layout: Layout,
}

impl Loader {
    pub fn finish(self) -> Res {
        let esp = Path::new(ROOT).join(&self.menu.esp);
        // Complete in the disk before there is something that starts it.
        cmd::<&str>("sync", &[])?;
        let app = match self.name.as_str() {
            "limine" => self.menu.start_limine()?,
            "systemd-boot" => self.menu.start_systemd()?,
            _ => self.menu.start_grub()?,
        };
        if !esp.join(app.trim_start_matches('/')).is_file() {
            return Err(t("no se ha podido instalar el gestor de arranque", "the boot loader could not be installed"));
        }
        if self.menu.ours && self.name != "limine" {
            // The notice, which nobody reads any more.
            let _ = fs::remove_file(esp.join("limine.conf"));
            let _ = fs::remove_dir_all(esp.join("liminal"));
        }
        cmd::<&str>("sync", &[])?;
        enter(&self.layout, &self.menu, app)?;
        for mark in [Path::new(ROOT).join(UNFINISHED), esp.join(PENDING)] {
            match fs::remove_file(&mark) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", mark.display())),
                _ => {}
            }
        }
        cmd::<&str>("sync", &[]).map(drop)
    }
}

/// In the menu of the firmware. If it does not let itself be written, a disk of ours still starts by its usual place.
fn enter(l: &Layout, menu: &Menu, app: &str) -> Res {
    let left: Vec<String> = l.slots.iter().map(|s| s.uuid().to_lowercase()).collect();
    let gone: Vec<String> =
        l.disk.layout.rows.iter().map(|r| r.field("uuid").to_lowercase()).filter(|id| !left.contains(id)).collect();
    listed(&l.disk.path, &gone, menu, app)
}

/// `gone`: partitions whose entries of ours are no longer good.
pub fn listed(disk: &str, gone: &[String], menu: &Menu, app: &str) -> Res {
    if let Err(e) = register(disk, gone, &menu.esp_path, app) {
        log(&e);
        if menu.ours {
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
    Ok(())
}

pub struct Menu {
    pub language: String,
    pub options: String,
    pub timeout: u8,
    pub windows: Option<Windows>,
    /// Folder of the EFI partition, without the first `/`, and its device.
    pub esp: String,
    pub esp_path: String,
    /// It has just been created. If not, other systems start from it and their files are left alone.
    pub ours: bool,
}

/// Look of Limine's menu when the image has no theme.
const PLAIN: &str = "interface_branding:\ninterface_help_hidden: yes\ninterface_help_colour: 8f918c\nterm_font_scale: 2x2\nterm_palette: 141413;ffb4ab;b9ccb4;c8c8a9;a2ced9;d3bfe6;a2ced9;c6c7c1\nterm_background: 00141413\nterm_foreground: e4e2dd\n";

/// Where `grub-install` leaves its loader.
pub const GRUB_OWN: &str = "/EFI/liminal/grubx64.efi";

/// The place where any firmware looks, even without an entry.
pub const FALLBACK: &str = "/EFI/BOOT/BOOTX64.EFI";

fn hook(name: &str, target: &str, when: &str, exec: &str) -> Res {
    put(
        &format!("{HOOKS}/{name}.hook"),
        &format!(
            "[Trigger]\nOperation = Install\nOperation = Upgrade\n{when}Type = Path\nTarget = {target}\n\n[Action]\nDescription = Updating the boot loader...\nWhen = PostTransaction\nExec = {exec}\n"
        ),
    )
}

/// Where systemd-boot is when it does not start by the usual place.
pub const SYSTEMD_OWN: &str = "/EFI/systemd/systemd-bootx64.efi";

impl Menu {
    /// The boot loader again, over what is left of it, and its path in the partition. `keep`: its menu is right and may have been
    /// changed by someone, so it stays. `signed`: the folder of the menus that are signed; then the loader is only put where there
    /// is none, because the good one is made from it afterwards.
    pub fn mend(&self, loader: &str, keep: bool, signed: Option<&str>) -> Res<&'static str> {
        let app = match loader {
            "limine" => self.limine_places().0,
            "grub" if self.ours => FALLBACK,
            "grub" => GRUB_OWN,
            _ => SYSTEMD_OWN,
        };
        let there = signed.is_some() && self.file(app).is_file();
        match loader {
            "limine" => {
                self.limine()?;
                let look = limine_look(Path::new(ROOT), &Path::new(ROOT).join(&self.esp))?;
                let conf = signed.map_or_else(|| self.at(self.limine_places().1), |dir| format!("{dir}/limine.conf"));
                if !keep {
                    // Before the loader, that without a menu only shows an error.
                    replace(&Path::new(ROOT).join(conf), self.limine_conf(&look).as_bytes())?;
                }
                if !there {
                    replace(&self.file(app), &installed(LIMINE)?)?;
                }
            }
            "grub" => {
                if !keep {
                    self.grub_settings()?;
                }
                self.grub_menu(!there)?;
                if !there {
                    self.start_grub()?;
                }
            }
            _ => {
                if !keep {
                    self.systemd()?;
                }
                if let Some(dir) = signed.filter(|_| !keep) {
                    let entry = "loader/entries/liminal.conf";
                    let text = fs::read(self.file(entry)).map_err(|e| format!("{entry}: {e}"))?;
                    replace(&Path::new(ROOT).join(dir).join("entries/liminal.conf"), &text)?;
                }
                if !there {
                    self.start_systemd()?;
                }
            }
        }
        if self.file(app).is_file() {
            Ok(app)
        } else {
            Err(t("no se ha podido instalar el gestor de arranque", "the boot loader could not be installed"))
        }
    }

    fn at(&self, path: &str) -> String {
        format!("{}/{}", self.esp, path.trim_start_matches('/'))
    }

    /// In the installed system, from the root.
    fn file(&self, path: &str) -> PathBuf {
        Path::new(ROOT).join(self.at(path))
    }

    /// Its loader and its menu.
    fn limine_places(&self) -> (&'static str, &'static str) {
        if self.ours { (FALLBACK, "/limine.conf") } else { ("/EFI/liminal/BOOTX64.EFI", "/EFI/liminal/limine.conf") }
    }

    fn limine(&self) -> Res {
        let app = self.limine_places().0;
        // Through a file next to it: a cut never leaves half a loader.
        let update = format!("/usr/bin/liminal root-kernel loader {LIMINE} /{}", self.at(app));
        hook("90-liminal-limine", LIMINE.trim_start_matches('/'), "", &update)
    }

    fn start_limine(&self) -> Res<&'static str> {
        let (app, conf) = self.limine_places();
        replace(&self.file(app), &installed(LIMINE)?)?;
        let look = limine_look(Path::new(ROOT), &Path::new(ROOT).join(&self.esp))?;
        replace(&self.file(conf), self.limine_conf(&look).as_bytes())?;
        Ok(app)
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

    fn start_systemd(&self) -> Res<&'static str> {
        let own = SYSTEMD_OWN;
        if self.ours {
            cmd("bootctl", &["--esp-path", &format!("{ROOT}/{}", self.esp), "--no-variables", "install"])?;
        } else {
            replace(&self.file(own), &installed(SYSTEMD)?)?;
        }
        Ok(own)
    }

    fn systemd(&self) -> Res {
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
        inside("systemctl", &["enable", "systemd-boot-update"]).map(drop)
    }

    /// `grub-install` writes its loader over the one there is. That one goes where the firmware looks when it is complete, now and
    /// in each update.
    fn start_grub(&self) -> Res<&'static str> {
        if !self.ours {
            return Ok(GRUB_OWN);
        }
        let own = self.file(GRUB_OWN);
        let content = fs::read(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        replace(&self.file(FALLBACK), &content)?;
        let copy = format!("/usr/bin/liminal root-kernel loader /{} /{}", self.at(GRUB_OWN), self.at(FALLBACK));
        hook("92-liminal-grub-loader", "usr/bin/grub-install", "", &copy)?;
        Ok(FALLBACK)
    }

    fn grub(&self) -> Res {
        self.grub_settings()?;
        self.grub_menu(true)
    }

    fn grub_settings(&self) -> Res {
        let folder = format!("/{}", self.esp);
        let install = ["--target=x86_64-efi", "--efi-directory", &folder, "--no-nvram", "--bootloader-id=liminal", "--recheck"];
        let theme = if inside_exists(&format!("{GRUB_THEME}/theme.txt")) {
            "GRUB_THEME=\"/boot/grub/themes/liminal/theme.txt\"\n"
        } else {
            ""
        };
        // The root is added by grub-mkconfig, except what it does not know: the encryption.
        let (luks, rest): (Vec<_>, Vec<_>) = self.options.split(' ').partition(|o| o.starts_with("rd.luks."));
        let own = |o: &&&str| !["root=", "rootflags="].iter().any(|p| o.starts_with(p)) && **o != "rw";
        let rest: Vec<&str> = rest.iter().filter(own).copied().collect();
        // systemd waits for the password without a limit only if the root is the opened volume: by UUID, it gives up in 90 seconds.
        let by_name = if luks.is_empty() { "" } else { "GRUB_DISABLE_LINUX_UUID=true\nGRUB_DISABLE_LINUX_PARTUUID=true\n" };
        put(
            "etc/default/grub",
            &format!(
                "# Tras cambiar algo: grub-mkconfig -o /boot/grub/grub.cfg\nGRUB_DEFAULT=0\nGRUB_TIMEOUT={}\nGRUB_TIMEOUT_STYLE=menu\nGRUB_DISTRIBUTOR=\"{NAME}\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"{}\"\nGRUB_CMDLINE_LINUX=\"{}\"\nGRUB_PRELOAD_MODULES=\"part_gpt part_msdos\"\nGRUB_TERMINAL_INPUT=console\nGRUB_TERMINAL_OUTPUT=gfxterm\nGRUB_GFXMODE=auto\nGRUB_GFXPAYLOAD_LINUX=keep\nGRUB_DISABLE_RECOVERY=true\nGRUB_DISABLE_BOOTNEXT=true\nGRUB_DISABLE_OS_PROBER=true\nGRUB_TOP_LEVEL=/boot/vmlinuz-linux\n{by_name}{theme}",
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
        )
    }

    /// Its menu, and the loader itself if `install`.
    fn grub_menu(&self, install: bool) -> Res {
        // GRUB cannot read an encrypted root, so it uses a copy next to its menu.
        if inside_exists(&format!("{GRUB_THEME}/theme.txt")) {
            inside("mkdir", &["-p", "/boot/grub/themes"])?;
            inside("cp", &["-rT", "--no-preserve=all", &format!("/{GRUB_THEME}"), "/boot/grub/themes/liminal"])?;
        }
        if install {
            let folder = format!("/{}", self.esp);
            inside(
                "grub-install",
                &["--target=x86_64-efi", "--efi-directory", &folder, "--no-nvram", "--bootloader-id=liminal", "--recheck"],
            )?;
        }
        progress(0.85);
        // Its texts come out in the language of whoever runs it. Next to the one in use, which is replaced whole.
        let language = format!("LC_ALL={}", self.language);
        inside("env", &[&language, "grub-mkconfig", "-o", "/boot/grub/grub.cfg.liminal"])?;
        let made = Path::new(ROOT).join("boot/grub/grub.cfg.liminal");
        let text = fs::read(&made).map_err(|e| format!("{}: {e}", made.display()))?;
        let _ = fs::remove_file(&made);
        if !String::from_utf8_lossy(&text).contains("vmlinuz-linux") {
            return Err(t("GRUB no ha encontrado el núcleo", "GRUB did not find the kernel"));
        }
        replace(&Path::new(ROOT).join("boot/grub/grub.cfg"), &text)
    }
}

/// The entry of the firmware, that also puts it first.
fn register(disk: &str, gone: &[String], partition: &str, app: &str) -> Res {
    let number = partition.strip_prefix(disk).unwrap_or_default().trim_start_matches('p');
    for n in stale(&cmd("efibootmgr", &[] as &[&str])?, gone) {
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
            timeout: 3,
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
