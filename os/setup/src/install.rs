//! The installation: partitions, copy of the live system, and what turns the copy into the user's.
use crate::{
    Res,
    answers::{Answers, Mode},
    data,
    disks::{self, Disk},
    sys::{LOG, cmd, log, with_input, write},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
};

const ROOT: &str = "/run/liminal-setup/root";
const MAPPER: &str = "liminal-root";
const OPTIONS: &str = "noatime,compress=zstd:1";
/// Subvolumes and where they go. The snapshots of `/` then leave out logs and downloaded packages.
const VOLUMES: [(&str, &str); 4] = [("@", ""), ("@home", "home"), ("@log", "var/log"), ("@pkg", "var/cache/pacman/pkg")];
/// Only for the live system.
const LIVE: [&str; 9] = [
    "etc/sudoers.d/live",
    "etc/sddm.conf.d/live.conf",
    "etc/mkinitcpio.conf.d/archiso.conf",
    "etc/mkinitcpio.d/linux.preset",
    "etc/systemd/journald.conf.d/live.conf",
    "etc/systemd/system/pacman-init.service",
    "etc/systemd/system/multi-user.target.wants/pacman-init.service",
    "etc/machine-id",
    "etc/xdg/autostart/liminal-setup.desktop",
];
const LIVE_PACKAGES: [&str; 3] = ["liminal-setup", "mkinitcpio-archiso", "syslinux"];

fn say(v: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{v}").and_then(|()| out.flush());
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

/// What the user must read before accepting.
pub fn plan(a: &Answers) -> Res<Value> {
    let d = a.check()?;
    let lost: Vec<String> = if a.mode == Mode::Erase {
        let name =
            |p: &disks::Part| [&p.label, &p.fs].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(", ");
        d.parts.iter().map(|p| format!("{} · {} · {}", p.path, gib(p.size), name(p))).collect()
    } else {
        vec![]
    };
    let room = if a.mode == Mode::Erase { d.size } else { d.free };
    Ok(
        json!({ "disk": d.path, "model": d.model, "erase": a.mode == Mode::Erase, "lost": lost, "room": room, "encrypted": !a.encrypt.is_empty() }),
    )
}

struct Made {
    esp: String,
    /// The partition, which with encryption is not what gets mounted.
    root: String,
}

pub fn run(a: &Answers) -> Res {
    // SAFETY: geteuid(2) cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        return Err("hay que ejecutarlo como root".into());
    }
    let image = ["/run/archiso/copytoram/airootfs.sfs", "/run/archiso/bootmnt/liminal/x86_64/airootfs.sfs"];
    let image =
        image.into_iter().find(|p| Path::new(p).is_file()).ok_or("esto solo funciona arrancando desde el USB de Liminal OS")?;
    let disk = a.check()?;
    log(&format!("Liminal OS en {} ({}, {}), modo {:?}", disk.path, disk.model, gib(disk.size), a.mode));

    // The desktop would mount the new partitions as they appear.
    let result = steps(a, &disk, image);
    let copied = fs::copy(LOG, format!("{ROOT}/var/log/liminal-setup.log"));
    let closed = close(!a.encrypt.is_empty());
    result?;
    copied.map_err(|e| format!("registro: {e}"))?;
    closed?;
    say(json!({ "done": true }));
    Ok(())
}

fn close(encrypted: bool) -> Res {
    if Path::new(ROOT).is_dir() && cmd("mountpoint", &["-q", ROOT]).is_ok() {
        cmd("umount", &["-R", ROOT])?;
    }
    if encrypted && Path::new("/dev/mapper").join(MAPPER).exists() {
        cmd("cryptsetup", &["close", MAPPER])?;
    }
    Ok(())
}

fn steps(a: &Answers, disk: &Disk, image: &str) -> Res {
    let names =
        ["Preparando el disco", "Copiando el sistema", "Idioma, teclado y hora", "Creando tu usuario", "Preparando el arranque"];
    let step = |i: usize| say(json!({ "step": i, "of": names.len(), "text": names[i] }));
    step(0);
    let made = partition(a, disk)?;
    let device = format_and_mount(a, &made)?;
    step(1);
    copy(image)?;
    step(2);
    system(a)?;
    step(3);
    user(a)?;
    step(4);
    boot(a, &made, &device)
}

fn parts_of(disk: &str) -> Res<Vec<String>> {
    Ok(cmd("lsblk", &["-nrpo", "PATH,TYPE", disk])?.lines().filter_map(|l| l.strip_suffix(" part")).map(str::to_owned).collect())
}

fn partition(a: &Answers, disk: &Disk) -> Res<Made> {
    let d = disk.path.as_str();
    if a.mode == Mode::Erase {
        // Without this, what a previous system left could be found again in the new partitions.
        for p in &disk.parts {
            cmd("wipefs", &["-af", &p.path])?;
        }
        cmd("wipefs", &["-af", d])?;
        // It fails when the old table was damaged, but leaves the disk without it, which is what matters.
        let _ = cmd("sgdisk", &["--zap-all", d]);
    }
    cmd("udevadm", &["settle"])?;
    let before: HashSet<String> = parts_of(d)?.into_iter().collect();
    let esp_size = format!("0:0:+{}M", disks::ESP >> 20);
    // `0:0:0`: next number, in the largest free piece, up to its end.
    cmd("sgdisk", &["-n", &esp_size, "-t", "0:ef00", "-c", "0:Liminal EFI", d])?;
    cmd("sgdisk", &["-n", "0:0:0", "-t", "0:8304", "-c", "0:Liminal OS", d])?;
    cmd("partprobe", &[d])?;
    cmd("udevadm", &["settle"])?;
    let new: Vec<String> = parts_of(d)?.into_iter().filter(|p| !before.contains(p)).collect();
    let size = |p: &str| cmd("blockdev", &["--getsize64", p]).ok().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
    match &new[..] {
        // By size, not by order: the two numbers can come out in any order between others that exist.
        [x, y] => {
            let (esp, root) = if size(x) == disks::ESP { (x, y) } else { (y, x) };
            if size(esp) != disks::ESP || size(root) < disks::MIN - (2 << 30) {
                return Err("las particiones nuevas no tienen el tamaño esperado; no se ha formateado nada".into());
            }
            Ok(Made { esp: esp.clone(), root: root.clone() })
        }
        _ => Err(format!("se esperaban dos particiones nuevas y hay {}; no se ha formateado nada", new.len())),
    }
}

/// Returns the device with the files.
fn format_and_mount(a: &Answers, made: &Made) -> Res<String> {
    let mut device = made.root.clone();
    if !a.encrypt.is_empty() {
        let format = ["luksFormat", "--type", "luks2", "--batch-mode", "--label", "liminal-luks", "--key-file", "-", &device];
        with_input("cryptsetup", &format, Some(&a.encrypt))?;
        // Trims reveal how much space is free, but without them an SSD wears out sooner.
        let open = ["open", "--allow-discards", "--persistent", "--key-file", "-", &device, MAPPER];
        with_input("cryptsetup", &open, Some(&a.encrypt))?;
        device = format!("/dev/mapper/{MAPPER}");
    }
    cmd("mkfs.fat", &["-F", "32", "-n", "LIMINAL", &made.esp])?;
    cmd("mkfs.btrfs", &["-f", "-L", "liminal", &device])?;

    fs::create_dir_all(ROOT).map_err(|e| e.to_string())?;
    cmd("mount", &[&device, ROOT])?;
    for (name, _) in VOLUMES {
        cmd("btrfs", &["subvolume", "create", &format!("{ROOT}/{name}")])?;
    }
    cmd("umount", &[ROOT])?;
    for (name, at) in VOLUMES {
        cmd("mount", &["--mkdir", "-o", &format!("{OPTIONS},subvol={name}"), &device, &format!("{ROOT}/{at}")])?;
    }
    cmd("mount", &["--mkdir", "-o", "umask=0077", &made.esp, &format!("{ROOT}/boot")])?;
    Ok(device)
}

/// Unpacks the image of the live system, without what has been done since it started.
fn copy(image: &str) -> Res {
    log(&format!("$ unsquashfs {image}"));
    let errors = fs::OpenOptions::new().append(true).open(LOG).map_or(Stdio::null(), Stdio::from);
    let mut child = Command::new("unsquashfs")
        .args(["-f", "-percentage", "-d", ROOT, image])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(errors)
        .spawn()
        .map_err(|e| format!("unsquashfs: {e}"))?;
    let (mut number, mut last, mut buffer) = (0u32, None, [0u8; 4096]);
    let mut out = child.stdout.take().ok_or("unsquashfs: sin salida")?;
    while let Ok(n @ 1..) = out.read(&mut buffer) {
        for b in &buffer[..n] {
            if b.is_ascii_digit() {
                number = (number * 10 + u32::from(b - b'0')).min(1000);
            } else {
                if number <= 100 && number > last.unwrap_or(0) {
                    say(json!({ "percent": number }));
                    last = Some(number);
                }
                number = 0;
            }
        }
    }
    let status = child.wait().map_err(|e| format!("unsquashfs: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("no se pudo copiar el sistema; puede que el USB esté dañado (detalles en {LOG})"))
    }
}

fn inside(program: &str, args: &[&str]) -> Res<String> {
    cmd("arch-chroot", &[&[ROOT, program], args].concat())
}

fn put(path: &str, text: &str) -> Res {
    write(&Path::new(ROOT).join(path), text)
}

fn system(a: &Answers) -> Res {
    for f in LIVE {
        match fs::remove_file(Path::new(ROOT).join(f)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{f}: {e}")),
            _ => {}
        }
    }
    cmd("systemd-machine-id-setup", &["--root", ROOT])?;

    put("etc/locale.gen", &locale_gen(&a.locale))?;
    inside("locale-gen", &[])?;
    put("etc/locale.conf", &format!("LANG={}\n", a.locale))?;
    put("etc/vconsole.conf", &format!("KEYMAP={}\n", data::console(&a.layout)))?;
    // The login screen.
    put(
        "etc/X11/xorg.conf.d/00-keyboard.conf",
        &format!(
            "Section \"InputClass\"\n    Identifier \"system-keyboard\"\n    MatchIsKeyboard \"on\"\n    Option \"XkbLayout\" \"{}\"\nEndSection\n",
            a.layout
        ),
    )?;
    inside("ln", &["-sfn", &format!("/usr/share/zoneinfo/{}", a.zone), "/etc/localtime"])?;
    put("etc/hostname", &format!("{}\n", a.hostname))?;
    put("etc/hosts", &format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {}\n", a.hostname))?;
    inside("systemctl", &["enable", "systemd-timesyncd", "systemd-boot-update", "fstrim.timer"])?;

    // The Wi-Fi typed in the live system.
    let from = Path::new("/etc/NetworkManager/system-connections");
    for f in fs::read_dir(from).into_iter().flatten().flatten() {
        let to = format!("{ROOT}/etc/NetworkManager/system-connections/");
        cmd("cp", &["-p", &f.path().to_string_lossy(), &to])?;
    }
    Ok(())
}

fn locale_gen(chosen: &str) -> String {
    let english = "en_US.UTF-8 UTF-8\n";
    if chosen == "en_US.UTF-8" { english.into() } else { format!("{chosen} UTF-8\n{english}") }
}

fn user(a: &Answers) -> Res {
    inside("userdel", &["-r", "liminal"]).or_else(|e| if e.contains("mail spool") { Ok(String::new()) } else { Err(e) })?;
    // The live system's administrator has no password.
    inside("passwd", &["-l", "root"])?;
    inside("useradd", &["-m", "-c", &a.name, "-s", "/usr/bin/fish", "-G", "wheel,video,input,i2c", &a.user])?;
    with_input("arch-chroot", &[ROOT, "chpasswd"], Some(&format!("{}:{}\n", a.user, a.password)))?;
    let sudoers = format!("{ROOT}/etc/sudoers.d/10-wheel");
    put("etc/sudoers.d/10-wheel", "%wheel ALL=(ALL:ALL) ALL\n")?;
    cmd("chmod", &["440", &sudoers])?;

    let home = format!("HOME=/home/{}", a.user);
    let name = format!("USER={}", a.user);
    let lang = format!("LANG={}", a.locale);
    let desktop = [
        "-u",
        &a.user,
        "--",
        "env",
        &home,
        &name,
        &lang,
        "XDG_RUNTIME_DIR=/tmp",
        "dbus-run-session",
        "liminal",
        "install",
        "--force",
    ];
    inside("runuser", &desktop)?;
    if a.layout != "us" {
        let file = Path::new(ROOT).join(format!("home/{}/.config/hypr/custom/general.lua", a.user));
        let old = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        // Written over the same file, which keeps its owner.
        write(&file, &format!("{old}\nhl.config({{ input = {{ kb_layout = \"{}\" }} }})\n", a.layout))?;
    }
    if a.autologin {
        put("etc/sddm.conf.d/autologin.conf", &format!("[Autologin]\nUser={}\nSession=hyprland\n", a.user))?;
    }
    Ok(())
}

fn uuid(device: &str) -> Res<String> {
    let id = cmd("blkid", &["-s", "UUID", "-o", "value", device])?.trim().to_owned();
    if id.is_empty() { Err(format!("{device} no tiene identificador")) } else { Ok(id) }
}

fn fstab(root: &str, esp: &str) -> String {
    let mut s = String::from("# <dispositivo> <carpeta> <tipo> <opciones> <copia> <revisión>\n");
    for (name, at) in VOLUMES {
        s += &format!("UUID={root} /{at} btrfs {OPTIONS},subvol=/{name} 0 0\n");
    }
    s + &format!("UUID={esp} /boot vfat umask=0077 0 2\n")
}

fn kernel_options(root: &str, luks: Option<&str>) -> String {
    match luks {
        Some(id) => format!("rd.luks.name={id}={MAPPER} root=/dev/mapper/{MAPPER} rootflags=subvol=@ rw quiet"),
        None => format!("root=UUID={root} rootflags=subvol=@ rw quiet"),
    }
}

fn boot(a: &Answers, made: &Made, device: &str) -> Res {
    let root = uuid(device)?;
    put("etc/fstab", &fstab(&root, &uuid(&made.esp)?))?;
    let luks = if a.encrypt.is_empty() { None } else { Some(uuid(&made.root)?) };

    let installed: Vec<&str> = LIVE_PACKAGES.into_iter().filter(|p| inside("pacman", &["-Qq", p]).is_ok()).collect();
    if !installed.is_empty() {
        inside("pacman", &[&["-Rn", "--noconfirm"], &installed[..]].concat())?;
    }
    // Each computer creates its own key: one in the image would be known by everybody.
    inside("pacman-key", &["--init"])?;
    inside("pacman-key", &["--populate"])?;

    // The image comes without /boot.
    let modules = format!("{ROOT}/usr/lib/modules");
    let kernel = fs::read_dir(&modules)
        .map_err(|e| format!("{modules}: {e}"))?
        .flatten()
        .map(|d| d.path().join("vmlinuz"))
        .find(|p| p.is_file());
    let kernel = kernel.ok_or("la imagen no trae el núcleo")?;
    cmd("install", &["-m644", &kernel.to_string_lossy(), &format!("{ROOT}/boot/vmlinuz-linux")])?;
    let preset = format!("{ROOT}/usr/share/mkinitcpio/hook.preset");
    let preset = fs::read_to_string(&preset).map_err(|e| format!("{preset}: {e}"))?;
    put("etc/mkinitcpio.d/linux.preset", &preset.replace("%PKGBASE%", "linux"))?;
    if luks.is_some() {
        put(
            "etc/mkinitcpio.conf.d/liminal-luks.conf",
            "HOOKS=(base systemd autodetect microcode modconf kms keyboard sd-vconsole block sd-encrypt filesystems fsck)\n",
        )?;
    }
    inside("mkinitcpio", &["-P"])?;

    cmd("bootctl", &["--esp-path", &format!("{ROOT}/boot"), "install"])?;
    put("boot/loader/loader.conf", "default liminal.conf\ntimeout 3\nconsole-mode keep\neditor no\n")?;
    let options = kernel_options(&root, luks.as_deref());
    put(
        "boot/loader/entries/liminal.conf",
        &format!("title Liminal OS\nlinux /vmlinuz-linux\ninitrd /initramfs-linux.img\noptions {options}\n"),
    )?;
    cmd("sync", &[]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files() {
        let t = fstab("R", "E");
        assert!(t.contains("UUID=R / btrfs noatime,compress=zstd:1,subvol=/@ 0 0\n") && t.contains("UUID=E /boot vfat"));
        assert_eq!(t.lines().count(), 6);
        assert!(kernel_options("R", None).starts_with("root=UUID=R "));
        assert!(kernel_options("R", Some("L")).starts_with("rd.luks.name=L=liminal-root root=/dev/mapper/liminal-root "));
        assert_eq!(locale_gen("en_US.UTF-8"), "en_US.UTF-8 UTF-8\n");
        assert!(locale_gen("es_PE.UTF-8").starts_with("es_PE.UTF-8 UTF-8\n"));
    }
}
