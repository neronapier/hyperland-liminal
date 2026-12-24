//! What the settings window has to do as root and no service of the system offers. It runs through
//! `pkexec`, with one polkit action for each order (packages/liminal/os.liminal.policy). It takes no
//! paths and no commands: only the values listed here, and it checks them again.
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt, chown},
    path::Path,
    process::{Command, Stdio},
};

#[path = "../admin/account.rs"]
mod account;
#[path = "../accounts.rs"]
#[allow(dead_code, reason = "part of it is only for `liminal`")]
mod accounts;
#[path = "../cards.rs"]
#[allow(dead_code, reason = "the names of the cards are only for the interface")]
mod cards;
#[path = "../admin/disk.rs"]
mod disk;
#[path = "../admin/games.rs"]
mod games;
#[path = "../admin/hibernation.rs"]
mod hibernation;
#[path = "../luks.rs"]
#[allow(dead_code, reason = "the first keys of the disk are created by the installer")]
mod luks;
#[path = "../hibernation.rs"]
#[allow(dead_code, reason = "part of it is only for the interface")]
mod space;

const AUTOLOGIN: &str = "/etc/sddm.conf.d/autologin.conf";
const LID: &str = "/etc/systemd/logind.conf.d/60-liminal.conf";

fn main() {
    clean_start();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["autologin", user] => autologin(user),
        ["lid", action] => lid(action),
        ["clean-packages"] => clean_packages(),
        ["firewall", "on"] => firewall_on(),
        ["firewall", "off"] => firewall(&["--set-default-zone=trusted"]),
        ["firewall", "allow", ref what @ ..] => firewall_rules("add", what),
        ["firewall", "deny", ref what @ ..] => firewall_rules("remove", what),
        ["disk-status"] => disk::status(),
        ["disk-password"] => disk::password(),
        ["disk-recovery"] => disk::recovery(),
        ["hibernation", "on"] => hibernation::on(),
        ["hibernation", "off"] => hibernation::off(),
        ["hibernation", "after", minutes] => hibernation::after(minutes),
        ["secure-boot", what @ ("prepare" | "enroll" | "off")] => secure_boot(what),
        ["games", ref what @ ..] => games::run(what),
        ["add-user", account, name, kind @ ("admin" | "standard")] => add_user(account, name, kind == "admin"),
        ["remove-user", account, what @ ("keep" | "files")] => account::remove(account, what == "files"),
        ["install-packages", ref rest @ ..] => work("install", rest),
        ["remove-packages", ref rest @ ..] => work("remove", rest),
        ["update-system", ref rest @ ..] => work("update", rest),
        ["repair-system", ref rest @ ..] => work("repair", rest),
        ["restore-copy", ref rest @ ..] => work("restore", rest),
        ["forget-copy", ref rest @ ..] => work("forget", rest),
        _ => Err("orden no válida".into()),
    };
    if let Err(e) = done {
        eprintln!("liminal-admin: {e}");
        std::process::exit(1);
    }
}

/// `pkexec` cleans the environment, but not the rest of what is inherited. Whoever asks could make the files that are written
/// here everybody's, with a mask of zero, or cut them in the middle, with a limit.
fn clean_start() {
    let limits = [libc::RLIMIT_FSIZE, libc::RLIMIT_CPU, libc::RLIMIT_AS, libc::RLIMIT_DATA, libc::RLIMIT_MEMLOCK];
    let none = libc::rlimit { rlim_cur: libc::RLIM_INFINITY, rlim_max: libc::RLIM_INFINITY };
    let files = libc::rlimit { rlim_cur: 1024, rlim_max: 524_288 };
    // Its memory holds passwords.
    let dump = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: there is only one thread, and all the pointers are of variables that live longer than the calls.
    unsafe {
        libc::umask(0o022);
        for l in limits {
            libc::setrlimit(l, &none);
        }
        libc::setrlimit(libc::RLIMIT_NOFILE, &files);
        libc::setrlimit(libc::RLIMIT_CORE, &dump);
        // Rust ignores this one, and counts on it.
        for s in (1..32).filter(|s| *s != libc::SIGPIPE) {
            libc::signal(s, libc::SIG_DFL);
        }
        let mut all: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut all);
        libc::sigprocmask(libc::SIG_SETMASK, &all, std::ptr::null_mut());
    }
}

/// `-` for nobody.
fn autologin(user: &str) -> Result<(), String> {
    if user == "-" {
        return match fs::remove_file(AUTOLOGIN) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("{AUTOLOGIN}: {e}")),
            _ => Ok(()),
        };
    }
    let all = fs::read_to_string("/etc/passwd").map_err(|e| format!("/etc/passwd: {e}"))?;
    if accounts::person(&all, user).is_none() {
        return Err(format!("no existe la cuenta {user}"));
    }
    write(AUTOLOGIN, &format!("[Autologin]\nUser={user}\nSession=hyprland\n"))
}

/// Creates an account with what Umbra needs (groups and shell); its desktop is copied the first time
/// it logs in. The password comes already encrypted through the standard input.
fn add_user(account: &str, name: &str, admin: bool) -> Result<(), String> {
    let mut hash = String::new();
    std::io::stdin().take(1024).read_to_string(&mut hash).map_err(|e| format!("entrada: {e}"))?;
    let hash = hash.trim();
    if !valid_account(account) || !valid_name(name) || !valid_hash(hash) {
        return Err("los datos de la cuenta no son válidos".into());
    }
    let home = format!("/home/{account}");
    if Path::new(&home).exists() {
        return Err(format!("ya existe la carpeta {home}: elige otro nombre de cuenta"));
    }
    // Not `input`: it reads everything that is typed, also in the sessions of others.
    let groups = if admin { "wheel,video,i2c" } else { "video,i2c" };
    run("/usr/bin/useradd", &["-m", "-d", &home, "-c", name, "-s", "/usr/bin/fish", "-G", groups, account])?;
    // Not as an argument: everybody sees those.
    let ready = run_with("/usr/bin/chpasswd", &["-e"], &format!("{account}:{hash}\n"));
    if ready.is_err() {
        let _ = run("/usr/bin/userdel", &["-r", account]);
    }
    ready
}

/// Off is not stopped: it lets everything in, so that printers or containers that talk to it go on working.
fn firewall_on() -> Result<(), String> {
    run("/usr/bin/systemctl", &["enable", "--now", "firewalld.service"])?;
    let own = Path::new("/usr/lib/firewalld/zones/liminal.xml").exists();
    firewall(&[if own { "--set-default-zone=liminal" } else { "--set-default-zone=public" }])
}

fn firewall(args: &[&str]) -> Result<(), String> {
    run("/usr/bin/firewall-cmd", &[&["--quiet"], args].concat())
}

/// Now and for the next time the computer starts, in the zone in use.
fn firewall_rules(verb: &str, what: &[&str]) -> Result<(), String> {
    let rule = |w: &&str| {
        let kind = if valid_port(w) {
            "port"
        } else if valid_service(w) {
            "service"
        } else {
            return Err("eso no es un servicio ni un puerto".to_owned());
        };
        Ok(format!("--{verb}-{kind}={w}"))
    };
    // All of them are looked at before changing anything.
    let rules = what.iter().map(rule).collect::<Result<Vec<_>, _>>()?;
    if rules.is_empty() {
        return Err("falta decir qué servicio o puerto".into());
    }
    let rules: Vec<&str> = rules.iter().map(String::as_str).collect();
    firewall(&[&["--permanent"], &rules[..]].concat())?;
    firewall(&rules)
}

/// `8080/tcp` or `6881-6889/udp`.
fn valid_port(text: &str) -> bool {
    let Some((ports, "tcp" | "udp")) = text.split_once('/') else { return false };
    let number = |t: &str| t.parse::<u16>().ok().filter(|n| *n > 0 && t.bytes().all(|b| b.is_ascii_digit()));
    match ports.split_once('-') {
        Some((a, b)) => number(a).zip(number(b)).is_some_and(|(a, b)| a < b),
        None => number(ports).is_some(),
    }
}

fn valid_service(name: &str) -> bool {
    let fine = name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.len() <= 40;
    fine && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

fn valid_account(name: &str) -> bool {
    let first = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_');
    first && name.len() <= 32 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-".contains(c))
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 80 && !name.contains([':', ',', '=']) && !name.contains(char::is_control)
}

fn valid_hash(hash: &str) -> bool {
    hash.starts_with("$y$") && hash.chars().all(|c| c.is_ascii_alphanumeric() || "$./".contains(c))
}

fn lid(action: &str) -> Result<(), String> {
    if !["suspend", "lock", "ignore"].contains(&action) {
        return Err(format!("valor no válido: {action}"));
    }
    // What is chosen for suspending decides if it ends up hibernating, and if one day it can't, it only suspends.
    let action = if action == "suspend" && space::after().is_some() { "sleep" } else { action };
    // With an external screen the default is still to do nothing.
    write(LID, &format!("[Login]\nHandleLidSwitch={action}\nHandleLidSwitchExternalPower={action}\n"))?;
    run("/usr/bin/systemctl", &["reload", "systemd-logind.service"])
}

/// The keys and the signatures of what starts the computer. `liminal` does it, which is also who signs after each update.
fn secure_boot(what: &str) -> Result<(), String> {
    run("/usr/bin/liminal", &["root-secure", what])
        // What it says before the last line are details, and the window only wants the reason.
        .map_err(|e| e.lines().last().unwrap_or_default().rsplit("liminal: ").next().unwrap_or_default().to_owned())
}

/// Leaves the installed version of each package, to be able to repair it, and removes the rest.
fn clean_packages() -> Result<(), String> {
    run("/usr/bin/paccache", &["-r", "-k", "1"])?;
    run("/usr/bin/paccache", &["-r", "-u", "-k", "0"])
}

/// Folder that `liminal apps` reads (rust/src/commands/apps).
const RUN: &str = "/run/liminal/apps";
const UNIT: &str = "liminal-apps.service";
/// Exit code when there is already another operation.
const RUNNING: i32 = 3;

/// Starts `liminal root-work` as a service and returns at once. It can't be done here: it takes minutes, and it has to go on if
/// the window or the session is closed.
fn work(kind: &str, given: &[&str]) -> Result<(), String> {
    let (options, what) = order(kind, given)?;
    let error = |e: std::io::Error| format!("{RUN}: {e}");
    fs::create_dir_all(RUN).map_err(error)?;
    let turn = private_lock(&format!("{RUN}/lock")).map_err(error)?;
    let state = Command::new("/usr/bin/systemctl").args(["show", "--property=ActiveState", "--value", UNIT]).output();
    let state = state.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned()).unwrap_or_default();
    if turn.try_lock().is_err() || !["inactive", "failed"].contains(&state.as_str()) {
        std::process::exit(RUNNING);
    }
    // Only who asks for it can answer its questions or cancel it.
    let owner = std::env::var("PKEXEC_UID").or_else(|_| std::env::var("SUDO_UID")).ok().and_then(|u| u.parse().ok()).unwrap_or(0);
    let control = format!("{RUN}/control");
    let _ = fs::remove_file(&control);
    run("/usr/bin/mkfifo", &["-m", "600", &control])?;
    chown(&control, Some(owner), None).map_err(error)?;
    // A new file, so that whoever is still reading the previous one does not mix them, and only theirs: what others install is
    // not everybody's business. The names have no quotes to escape.
    let names: Vec<String> = what.iter().map(|p| format!("\"{p}\"")).collect();
    let update = options.contains(&"--update");
    let events = format!("{RUN}/events");
    let new = format!("{events}.new");
    let first = format!("{{\"job\":\"{kind}\",\"packages\":[{}],\"update\":{update}}}\n", names.join(","));
    let _ = fs::remove_file(&new);
    let file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new);
    file.and_then(|mut f| f.write_all(first.as_bytes())).map_err(error)?;
    chown(&new, Some(owner), None).and_then(|()| fs::rename(&new, &events)).map_err(error)?;
    // Turning the computer off waits for it to end, and only it decides when to stop pacman.
    let service = "--quiet --collect --service-type=exec --description=Liminal-OS-packages -p KillMode=mixed -p TimeoutStopSec=1h -p PrivateMounts=yes -p OOMScoreAdjust=-500 --unit";
    let mut args: Vec<&str> = service.split(' ').collect();
    args.extend([UNIT, "--", "/usr/bin/liminal", "root-work"]);
    args.extend(options);
    args.extend(["--", kind]);
    args.extend(what);
    run("/usr/bin/systemd-run", &args)
}

type Order<'a> = (Vec<&'a str>, Vec<&'a str>);

/// Separates the options from the names, and refuses anything else.
fn order<'a>(kind: &str, given: &[&'a str]) -> Result<Order<'a>, String> {
    let split = given.iter().position(|a| *a == "--").unwrap_or(given.iter().take_while(|a| a.starts_with("--")).count());
    let (options, what) = given.split_at(split);
    let what: Vec<&str> = what.iter().copied().skip_while(|a| *a == "--").collect();
    let known: &[&str] = match kind {
        "install" => &["--update", "--multilib", "--no-copy"],
        "restore" | "forget" => &[],
        _ => &["--no-copy"],
    };
    if let Some(bad) = options.iter().find(|o| !known.contains(o)) {
        return Err(format!("opción no válida: {bad:?}"));
    }
    let (least, most) = match kind {
        "install" | "remove" => (1, 200),
        "restore" | "forget" => (1, 1),
        _ => (0, 0),
    };
    if !(least..=most).contains(&what.len()) {
        return Err("número de argumentos no válido".into());
    }
    let valid = if most == 1 { valid_copy } else { valid_package };
    if let Some(bad) = what.iter().find(|w| !valid(w)) {
        return Err(format!("nombre no válido: {bad:?}"));
    }
    Ok((options.to_vec(), what))
}

fn valid_package(name: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"@._+-".contains(&b);
    (1..=128).contains(&name.len()) && name.bytes().all(fits) && !name.starts_with(['-', '.'])
}

/// `20261222-203231`
fn valid_copy(id: &str) -> bool {
    id.len() == 15 && id.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() })
}

/// Whoever can open a file can lock it, and nobody else would be able to install anything.
fn private_lock(path: &str) -> std::io::Result<fs::File> {
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(path)?;
    f.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(f)
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    run_with(program, args, "")
}

fn run_with(program: &str, args: &[&str], input: &str) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8");
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let done = c.spawn().and_then(|mut child| {
        // It closes on being dropped. If the program does not want it, its exit code tells.
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input.as_bytes());
        }
        child.wait_with_output()
    });
    match done {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!("{program}: {}", String::from_utf8_lossy(&o.stderr).trim())),
        Err(e) => Err(format!("{program}: {e}")),
    }
}

fn write(path: &str, text: &str) -> Result<(), String> {
    let path = Path::new(path);
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(error)?;
    }
    let new = path.with_extension("new");
    fs::write(&new, text).and_then(|()| fs::rename(&new, path)).map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_of_a_new_account() {
        assert!(valid_account("perez") && valid_account("_a-1"));
        for bad in ["", "-r", "Perez", "pérez", "a b", "a:b", "../a", "a\nb"] {
            assert!(!valid_account(bad), "{bad}");
        }
        assert!(valid_name("Pérez Ñuñez 'Juan' $x") && !valid_name("a:b") && !valid_name("a\nb") && !valid_name(" "));
        assert!(valid_hash("$y$j9T$abc./$X") && !valid_hash("") && !valid_hash("*") && !valid_hash("$y$a:b"));
    }

    #[test]
    fn locks_are_private() {
        let path = std::env::temp_dir().join(format!("liminal-turno-{}", std::process::id()));
        fs::write(&path, "").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let f = private_lock(path.to_str().unwrap()).unwrap();
        assert_eq!(f.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn secrets_go_through_the_input() {
        assert!(run_with("/usr/bin/grep", &["-qx", "perez:clave"], "perez:clave\n").is_ok());
        assert!(run_with("/usr/bin/grep", &["-qx", "otra"], "perez:clave\n").is_err());
        assert!(run_with("/usr/bin/true", &[], &"x".repeat(1 << 20)).is_ok());
    }

    #[test]
    fn exceptions_of_the_firewall() {
        for good in ["8080/tcp", "6881-6889/udp"] {
            assert!(valid_port(good), "{good}");
        }
        for bad in ["0/tcp", "70000/tcp", "80", "80/icmp", "9-3/tcp", "+5/tcp", "1-2-3/tcp", "80/tcp --panic-on"] {
            assert!(!valid_port(bad) && !valid_service(bad) || bad == "80", "{bad}");
        }
        assert!(
            valid_service("kdeconnect")
                && valid_service("steam-lan-transfer")
                && !valid_service("--panic-on")
                && !valid_service("")
        );
    }

    #[test]
    fn orders_about_packages() {
        assert_eq!(
            order("install", &["--update", "--", "vlc", "qt6-5compat"]),
            Ok((vec!["--update"], vec!["vlc", "qt6-5compat"]))
        );
        assert_eq!(order("update", &["--"]), Ok((vec![], vec![])));
        assert_eq!(order("restore", &["20261222-203231"]).map(|o| o.1.len()), Ok(1));
        let bad: [(&str, &[&str]); 9] = [
            ("install", &[]),
            ("install", &["--root=/x", "vlc"]),
            ("install", &["vlc", "--overwrite"]),
            ("install", &["--", "-Rdd"]),
            ("install", &["a\"b"]),
            ("remove", &["--update", "vlc"]),
            ("update", &["vlc"]),
            ("restore", &["../../etc"]),
            ("restore", &["20261222-203231", "vlc"]),
        ];
        for (kind, given) in bad {
            assert!(order(kind, given).is_err(), "{kind} {given:?}");
        }
    }
}
