//! The installation: disk, copy of the live system, and what turns the copy into the user's.
use crate::{
    Res,
    answers::Answers,
    boot, cards, country, data,
    data::Firmware,
    extras,
    layout::Layout,
    luks,
    partition::{self, ROOT, close},
    signing,
    sys::{self, Job, LOG, cmd, log, write},
    ui::{Percent, gib, phase, progress, say, t, warn, warnings},
};
use serde_json::{Value, json};
use std::{fs, io::Seek, io::Write, os::fd::AsRawFd, path::Path, process::Stdio, time::Duration};

const LOCK: &str = "/run/liminal-setup/lock";
/// Only for the live system.
const LIVE: [&str; 10] = [
    "etc/sudoers.d/live",
    "etc/sddm.conf.d/live.conf",
    "etc/initcpio/install/kms-live",
    "etc/mkinitcpio.conf.d/archiso.conf",
    "etc/mkinitcpio.d/linux.preset",
    "etc/systemd/journald.conf.d/live.conf",
    "etc/systemd/system/pacman-init.service",
    "etc/systemd/system/multi-user.target.wants/pacman-init.service",
    "etc/machine-id",
    "etc/xdg/autostart/liminal-setup.desktop",
];
const LIVE_PACKAGES: [&str; 3] = ["liminal-setup", "mkinitcpio-archiso", "syslinux"];

fn need_root() -> Res {
    // SAFETY: geteuid(2) cannot fail.
    if unsafe { libc::geteuid() } == 0 { Ok(()) } else { Err(t("hay que ejecutarlo como root", "it must be run as root")) }
}

/// Before looking inside the disks: what is mounted for that disappears with the program.
pub fn prepare() -> Res {
    need_root()?;
    sys::private_mounts()
}

/// What the user must read before accepting. It changes nothing.
pub fn plan(a: &Answers) -> Res<Value> {
    prepare()?;
    let (l, disks) = a.check(a.only_disk())?;
    let mut steps = l.steps();
    let loader = match a.bootloader.as_str() {
        "limine" => "Limine",
        "grub" => "GRUB",
        _ => "systemd-boot",
    };
    steps.push(t(
        &format!("Copiar Liminal OS y poner {loader} como primer arranque del equipo"),
        &format!("Copy Liminal OS and make {loader} the first thing the computer starts"),
    ));
    if extras::wanted(a) {
        steps.push(t("Descargar e instalar los programas adicionales", "Download and install the additional programs"));
    }
    if a.secure {
        steps.push(t(
            "Crear las claves del arranque seguro, firmar con ellas Liminal OS y guardarlas en la placa",
            "Create the Secure Boot keys, sign Liminal OS with them and save them in the board",
        ));
    }
    let mut warnings = l.warnings(&disks);
    if a.secure {
        warnings.extend(others(&l.others(&disks)));
    }
    if data::firmware() == Firmware::On {
        warnings.insert(
            0,
            t(
                "Este equipo tiene activado el arranque seguro (Secure Boot) con claves de otros, y Liminal OS no arrancará con ellas. Hay dos formas de seguir, las dos en los ajustes de la placa: desactivar Secure Boot, o ponerlo en «Setup Mode» y volver a arrancar el USB para que el instalador guarde las claves de este equipo. Si tienes un Windows con BitLocker, guarda antes su clave de recuperación, porque puede pedírtela.",
                "This computer has Secure Boot turned on with the keys of others, and Liminal OS will not start with them. There are two ways to go on, both in the settings of the board: turn Secure Boot off, or put it in “Setup Mode” and start the USB again, so that the installer saves the keys of this computer. If you have a Windows with BitLocker, save its recovery key first, because it may ask for it.",
            ),
        );
    }
    if extras::wanted(a) && !data::online() {
        warnings.push(t(
            "No hay conexión a internet: los programas adicionales no se instalarán.",
            "There is no internet connection: the additional programs will not be installed.",
        ));
    }
    if data::on_battery() {
        warnings.push(t("El equipo funciona con batería: enchúfalo.", "The computer is running on battery: plug it in."));
    }
    Ok(json!({ "before": l.disk.parts, "after": l.after(), "steps": steps, "warnings": warnings }))
}

/// What the systems that stay will notice.
fn others(names: &[String]) -> Vec<String> {
    let mut v = vec![];
    if names.iter().any(|n| n.starts_with("Windows")) {
        v.push(t(
            "Windows seguirá arrancando, porque también se guardan las claves de Microsoft. Si usa BitLocker, guarda antes su clave de recuperación: puede pedírtela.",
            "Windows will go on starting, because the keys of Microsoft are saved too. If it uses BitLocker, save its recovery key first: it may ask for it.",
        ));
    }
    let rest: Vec<&str> = names.iter().map(String::as_str).filter(|n| !n.starts_with("Windows")).collect();
    if !rest.is_empty() {
        let s = rest.join(", ");
        v.push(t(
            &format!("Con el arranque seguro activado, {s} solo arrancará si está firmado por Microsoft o con las claves de este equipo."),
            &format!("With Secure Boot on, {s} will only start if it is signed by Microsoft or with the keys of this computer."),
        ));
    }
    v
}

/// Taken by an installation while it runs, with its process number inside.
pub fn lock(wait: bool) -> Res<Option<fs::File>> {
    fs::create_dir_all("/run/liminal-setup").map_err(|e| format!("{LOCK}: {e}"))?;
    let f = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(LOCK);
    let f = f.map_err(|e| format!("{LOCK}: {e}"))?;
    loop {
        // SAFETY: flock(2) on a descriptor that is open.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | if wait { 0 } else { libc::LOCK_NB }) } == 0 {
            return Ok(Some(f));
        }
        let e = std::io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::EINTR) => {}
            Some(libc::EWOULDBLOCK) => return Ok(None),
            _ => return Err(format!("{LOCK}: {e}")),
        }
    }
}

/// Writes in the lock who has it, which is who has to be told to stop.
pub fn sign(lock: &mut fs::File) -> Res {
    let mut note = || -> std::io::Result<()> {
        lock.set_len(0)?;
        lock.rewind()?;
        write!(lock, "{}", std::process::id())?;
        lock.flush()
    };
    note().map_err(|e| format!("{LOCK}: {e}"))
}

/// Asks the installation to stop, and waits until it has left the disks closed.
pub fn cancel() -> Res {
    need_root()?;
    if let Some(_free) = lock(false)? {
        // None is running, but one that died could have left something open.
        return close();
    }
    let pid = fs::read_to_string(LOCK).ok().and_then(|p| p.trim().parse::<libc::pid_t>().ok()).filter(|p| *p > 1);
    let pid = pid.ok_or_else(|| t("no se sabe qué instalación hay en marcha", "the running installation is unknown"))?;
    // SAFETY: kill(2) on the process that holds the lock, which is of root.
    unsafe { libc::kill(pid, libc::SIGTERM) };
    lock(true).map(drop)
}

pub fn run(a: &Answers) -> Res {
    prepare()?;
    // Before being findable, so that nobody can stop it without cleaning.
    sys::catch_signals();
    let busy = || t("ya hay una instalación en marcha", "an installation is already running");
    let mut lock = lock(false)?.ok_or_else(busy)?;
    sign(&mut lock)?;
    sys::start_log()?;
    // From here on, a failure leaves details in the log.
    let mut recovery = String::new();
    let done = steps(a, &mut recovery);
    let signed = done.as_ref().is_ok_and(|signed| *signed);
    let done = done.map(drop);
    if done.is_ok() || Path::new(ROOT).join("var/log").is_dir() {
        let _ = fs::copy(LOG, format!("{ROOT}/var/log/liminal-setup.log"));
    }
    // A disk pulled out fails first and disappears a moment later.
    let gone = done.is_err()
        && sys::check_cancel().is_ok()
        && (0..20).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            !Path::new(&a.disk).exists()
        });
    sys::forget_cancel();
    let closed = close();
    if let Err(e) = done.and(closed) {
        let e = if gone {
            t("El disco se ha desconectado a mitad de la instalación", "The disk was disconnected during the installation")
        } else {
            e
        };
        say(json!({ "error": e, "log": LOG }));
        drop(lock);
        std::process::exit(1);
    }
    progress(1.0);
    if !recovery.is_empty() {
        // Only here: `say` does not write in the log, and the window shows it once.
        say(json!({ "recovery": recovery }));
    }
    say(json!({ "done": true, "signed": signed, "warnings": warnings() }));
    Ok(())
}

/// The computer must not go to sleep or turn off halfway. It ends by itself when we do.
pub fn awake(why: &str) -> std::io::Result<std::process::Child> {
    let (why, tail) = (format!("--why={why}"), format!("--pid={}", std::process::id()));
    let what = "--what=shutdown:sleep:idle:handle-lid-switch:handle-power-key";
    let args = [what, "--who=Liminal OS", &why, "tail", &tail, "-f", "/dev/null"];
    let quiet = || Stdio::null();
    std::process::Command::new("systemd-inhibit").args(args).stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn()
}

/// Returns whether the board has the keys of the new system.
fn steps(a: &Answers, recovery: &mut String) -> Res<bool> {
    let image = ["/run/archiso/copytoram/airootfs.sfs", "/run/archiso/bootmnt/liminal/x86_64/airootfs.sfs"];
    let image = image.into_iter().find(|p| Path::new(p).is_file()).ok_or_else(|| {
        t("esto solo funciona arrancando desde el USB de Liminal OS", "this only works when started from the USB of Liminal OS")
    })?;
    let more = extras::wanted(a);
    let mut names = vec![
        t("Preparando el disco", "Preparing the disk"),
        t("Copiando el sistema", "Copying the system"),
        t("Idioma, teclado y hora", "Language, keyboard and time"),
        t("Creando tu usuario", "Creating your user"),
        t("Preparando el arranque", "Preparing the start of the computer"),
    ];
    if more {
        names.push(t("Descargando los programas adicionales", "Downloading the additional programs"));
    }
    if a.secure {
        names.push(t("Firmando el arranque", "Signing the startup"));
    }
    let of = names.len();
    // What each part takes, in percent, measured in a computer with a USB of 3.0.
    let mut names = names.into_iter().enumerate();
    let mut step = |span: f64| {
        if let Some((i, text)) = names.next() {
            say(json!({ "step": i + 1, "of": of, "text": text }));
        }
        phase(if more { span / 2.0 } else { span });
    };

    let (l, disks) = a.check(false)?;
    log(&format!("Liminal OS en {} ({}, {}), modo {:?}", l.disk.path, l.disk.model, gib(l.disk.size), a.mode));
    let _awake = awake("Installing");

    // Each key of an encrypted disk takes seconds on purpose, however fast the disk is.
    let keys = if l.uses().any(|(_, u)| u.encrypt) { 13.0 } else { 0.0 };
    step(5.0 + keys);
    let volumes = disk(a, &l, recovery)?;
    step(57.0 - keys);
    copy(image)?;
    step(4.0);
    system(a)?;
    step(9.0);
    user(a)?;
    let sign = if a.secure { 5.0 } else { 0.0 };
    step(25.0 - sign);
    clean(a)?;
    boot::kernel(&l, &volumes)?;
    let loader = boot::loader(a, &l, &volumes, &disks)?;
    if more {
        step(100.0);
        extras::install(a)?;
    }
    // Until here, the disk says that the installation did not end.
    loader.finish()?;
    if !a.secure {
        return Ok(false);
    }
    // It starts already: being asked to stop comes late.
    sys::forget_cancel();
    step(sign);
    Ok(signing::install())
}

fn disk(a: &Answers, l: &Layout, recovery: &mut String) -> Res<Vec<partition::Volume>> {
    partition::apply(l)?;
    progress(0.1);
    let volumes = partition::format(l, &a.encrypt)?;
    progress(0.7);
    // One for all of them, as with the password: the startup opens the rest with what was typed for the first.
    for v in volumes.iter().filter(|v| !v.mapper.is_empty()) {
        sys::check_cancel()?;
        log(&format!("Clave de recuperación para {}", v.partition));
        let made = if recovery.is_empty() { luks::recovery_key().map(|k| *recovery = k) } else { Ok(()) };
        if let Err(e) = made.and_then(|()| luks::enrol(&v.partition, &a.encrypt, recovery)) {
            // The password works, and the installed system can create it: it is no reason to leave the computer without one.
            log(&e);
            recovery.clear();
            warn(t(
                "No se ha creado la clave de recuperación del disco. Créala en Configuración, Almacenamiento, después de reiniciar.",
                "The recovery key of the disk was not created. Create it in Settings, Storage, after restarting.",
            ));
            break;
        }
    }
    partition::mount(&volumes)?;
    boot::begin(l)?;
    Ok(volumes)
}

/// Unpacks the image of the live system, without what has been done since it started.
fn copy(image: &str) -> Res {
    let mut percent = Percent::default();
    let mut read = |text: &str| percent.feed(text);
    let job = Job::new("unsquashfs", &["-f", "-percentage", "-d", ROOT, image]).unlimited().on_text(&mut read);
    job.run().map(drop).map_err(|e| {
        if let Err(cancelled) = sys::check_cancel() {
            return cancelled;
        }
        if e.contains("No space left on device") {
            return t(
                "el sistema no cabe en las particiones elegidas; hazlas más grandes",
                "the system does not fit in the chosen partitions; make them larger",
            );
        }
        let what = t(
            "no se pudo copiar el sistema; puede que el USB esté dañado o el disco falle",
            "the system could not be copied; the USB may be damaged or the disk failing",
        );
        format!("{what}\n{e}")
    })
}

pub fn inside(program: &str, args: &[&str]) -> Res<String> {
    cmd("arch-chroot", &[&[ROOT, program], args].concat())
}

pub fn put(path: &str, text: &str) -> Res {
    write(&Path::new(ROOT).join(path), text)
}

/// Layout and variant for X and Hyprland. With keyboards without Latin letters, also the English one.
fn keyboard(a: &Answers) -> (String, String, &'static str) {
    if data::needs_latin(&a.layout) {
        (format!("us,{}", a.layout), format!(",{}", a.variant), "grp:alt_shift_toggle")
    } else {
        (a.layout.clone(), a.variant.clone(), "")
    }
}

fn system(a: &Answers) -> Res {
    for f in LIVE {
        match fs::remove_file(Path::new(ROOT).join(f)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{f}: {e}")),
            _ => {}
        }
    }
    cmd("systemd-machine-id-setup", &["--root", ROOT])?;

    let formats = if a.formats.is_empty() { &a.locale } else { &a.formats };
    put("etc/locale.gen", &locale_gen(&[&a.locale, formats]))?;
    inside("locale-gen", &[])?;
    put("etc/locale.conf", &locale_conf(&a.locale, formats))?;

    let model = if a.model.is_empty() { "pc105" } else { &a.model };
    let (layout, variant, options) = keyboard(a);
    let console = data::console(&a.layout, &a.variant);
    let xkb = [("Model", model), ("Layout", &*layout), ("Variant", &*variant), ("Options", options)];
    let xkb = || xkb.into_iter().filter(|(_, v)| !v.is_empty());
    let lines: String = xkb().map(|(k, v)| format!("XKB{}={v}\n", k.to_uppercase())).collect();
    put("etc/vconsole.conf", &format!("KEYMAP={console}\n{lines}"))?;
    // The login screen.
    let lines: String = xkb().map(|(k, v)| format!("    Option \"Xkb{k}\" \"{v}\"\n")).collect();
    let class = "    Identifier \"system-keyboard\"\n    MatchIsKeyboard \"on\"\n";
    put("etc/X11/xorg.conf.d/00-keyboard.conf", &format!("Section \"InputClass\"\n{class}{lines}EndSection\n"))?;
    inside("ln", &["-sfn", &format!("/usr/share/zoneinfo/{}", a.zone), "/etc/localtime"])?;
    let wifi = Path::new(ROOT).join(country::FILE);
    if let (Some(code), Ok(text)) = (country::of_zone(Path::new(ROOT), &a.zone), fs::read_to_string(&wifi)) {
        write(&wifi, &country::with(&text, &code))?;
    }
    put("etc/hostname", &format!("{}\n", a.hostname))?;
    put("etc/hosts", &format!("127.0.0.1 localhost\n::1 localhost\n127.0.1.1 {}\n", a.hostname))?;
    inside("systemctl", &["enable", "systemd-timesyncd", "fstrim.timer"])?;

    // The Wi-Fi typed in the live system.
    let from = Path::new("/etc/NetworkManager/system-connections");
    for f in fs::read_dir(from).into_iter().flatten().flatten() {
        let to = format!("{ROOT}/etc/NetworkManager/system-connections/");
        cmd("cp", &["-p", &f.path().to_string_lossy(), &to])?;
    }
    // pacman can't download anything if all the servers are commented, as the package brings them.
    let mirrors = Path::new(ROOT).join("etc/pacman.d/mirrorlist");
    if !fs::read_to_string(&mirrors).is_ok_and(|t| t.lines().any(|l| l.trim_start().starts_with("Server"))) {
        let server = |host: &str| format!("Server = https://{host}.mirror.pkgbuild.com/$repo/os/$arch\n");
        write(&mirrors, &(server("geo") + &server("fastly")))?;
    }
    Ok(())
}

fn locale_gen(chosen: &[&str]) -> String {
    let mut all: Vec<&str> = chosen.iter().copied().chain(["en_US.UTF-8"]).collect();
    all.sort_unstable();
    all.dedup();
    all.iter().map(|l| format!("{l} UTF-8\n")).collect()
}

fn locale_conf(language: &str, formats: &str) -> String {
    let mut s = format!("LANG={language}\n");
    if formats != language {
        for k in ["TIME", "NUMERIC", "MONETARY", "PAPER", "MEASUREMENT", "NAME", "ADDRESS", "TELEPHONE"] {
            s += &format!("LC_{k}={formats}\n");
        }
    }
    s
}

fn password(user: &str, password: &str) -> Res {
    let line = format!("{user}:{password}\n");
    Job::new("arch-chroot", &[ROOT, "chpasswd"]).input(&line).run().map(drop)
}

fn user(a: &Answers) -> Res {
    inside("userdel", &["-r", "liminal"]).or_else(|e| if e.contains("mail spool") { Ok(String::new()) } else { Err(e) })?;
    // The live system's administrator has no password.
    inside("passwd", &["-l", "root"])?;
    let groups = "wheel,video,i2c";
    inside("useradd", &["-m", "-c", &a.name, "-s", "/usr/bin/fish", "-G", groups, &a.user])?;
    password(&a.user, &a.password)?;
    if !a.root_password.is_empty() {
        password("root", &a.root_password)?;
    }
    let sudoers = format!("{ROOT}/etc/sudoers.d/10-wheel");
    put("etc/sudoers.d/10-wheel", "%wheel ALL=(ALL:ALL) ALL\n")?;
    cmd("chmod", &["440", &sudoers])?;
    progress(0.2);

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
        // The Plasma tool that sets the colours needs a screen, even one that is not there.
        "QT_QPA_PLATFORM=offscreen",
        "dbus-run-session",
        "liminal",
        "install",
        "--force",
    ];
    // It takes the keyboard from vconsole.conf.
    inside("runuser", &desktop)?;
    if a.autologin {
        put("etc/sddm.conf.d/autologin.conf", &format!("[Autologin]\nUser={}\nSession=hyprland\n", a.user))?;
    }
    Ok(())
}

/// What the installed system does not need.
fn clean(a: &Answers) -> Res {
    // Whoever turns it on later downloads it then.
    let signer: &[&str] = if a.secure { &[] } else { &["sbctl"] };
    let extra = [&LIVE_PACKAGES[..], &boot::unused(a)[..], signer].concat();
    let installed: Vec<&str> = extra.into_iter().filter(|p| inside("pacman", &["-Qq", p]).is_ok()).collect();
    if !installed.is_empty() {
        inside("pacman", &[&["-Rn", "--noconfirm"], &installed[..]].concat())?;
    }
    own_repository()?;
    // Each computer creates its own key: one in the image would be known by everybody.
    let keys = Duration::from_secs(300);
    for what in ["--init", "--populate"] {
        if let Err(e) = Job::new("arch-chroot", &[ROOT, "pacman-key", what]).limit(keys).run() {
            sys::check_cancel()?;
            log(&e);
            warn(t(
                "No se han podido crear las claves para actualizar. En el sistema instalado, ejecuta «sudo pacman-key --init» y «sudo pacman-key --populate».",
                "The keys for updating could not be created. In the installed system, run “sudo pacman-key --init” and “sudo pacman-key --populate”.",
            ));
            break;
        }
    }
    progress(0.1);
    Ok(())
}

/// New versions of our packages, if the image brings the key that signs them.
fn own_repository() -> Res {
    let file = Path::new(ROOT).join("etc/pacman.conf");
    if !Path::new(ROOT).join(data::OWN_SERVERS.trim_start_matches('/')).is_file() {
        return Ok(());
    }
    let old = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    put("etc/pacman.conf", &ours_first(&old))
}

/// The settings of pacman with our repository before the others. Of two packages with the same name pacman takes the one of the
/// first repository, even if the other is newer: behind Arch, its next quickshell or sddm would take our fixes away.
fn ours_first(conf: &str) -> String {
    let conf = cards::without_ours(conf).unwrap_or_else(|| conf.into());
    let ours = format!("[liminal]\nSigLevel = Required\nInclude = {}\n", data::OWN_SERVERS);
    let mut at = 0;
    for line in conf.split_inclusive('\n') {
        if line.trim_start().starts_with('[') && line.trim() != "[options]" {
            return format!("{}{ours}\n{}", &conf[..at], &conf[at..]);
        }
        at += line.len();
    }
    format!("{}\n\n{ours}", conf.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_that_stay() {
        let all = |n: &[&str]| others(&n.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(all(&[]).is_empty());
        let v = all(&["Fedora", "Windows 11"]);
        assert!(v.len() == 2 && v[0].contains("BitLocker") && v[1].contains(", Fedora solo arrancará"), "{v:?}");
    }

    #[test]
    fn languages() {
        assert_eq!(locale_gen(&["en_US.UTF-8", "en_US.UTF-8"]), "en_US.UTF-8 UTF-8\n");
        assert_eq!(locale_gen(&["es_PE.UTF-8", "es_ES.UTF-8"]).lines().count(), 3);
        assert_eq!(locale_conf("es_PE.UTF-8", "es_PE.UTF-8"), "LANG=es_PE.UTF-8\n");
        assert!(locale_conf("en_US.UTF-8", "es_PE.UTF-8").contains("LC_TIME=es_PE.UTF-8\n"));
    }
    #[test]
    fn our_repository_wins() {
        let ours = "[liminal]\nSigLevel = Required\nInclude = /etc/pacman.d/liminal-mirrorlist\n";
        let arch = "[options]\nColor\n\n#[core-testing]\n#Include = x\n\n[core]\nInclude = x\n\n[extra]\nInclude = x\n";
        let new = ours_first(arch);
        assert_eq!(new, arch.replace("\n[core]", &format!("\n{ours}\n[core]")));
        assert_eq!(ours_first(&new), new);
        assert_eq!(ours_first(&format!("{arch}\n{ours}")).trim_end(), new.trim_end());
        assert_eq!(ours_first("[options]\n"), format!("[options]\n\n{ours}"));
    }
}
