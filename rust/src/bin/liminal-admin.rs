//! What the settings window has to do as root and no service of the system offers. It runs through
//! `pkexec`, with one polkit action for each order (packages/liminal/os.liminal.policy). It takes no
//! paths and no commands: only the values listed here, and it checks them again.
use std::{fs, io::Read, path::Path, process::Command};

#[path = "../cards.rs"]
#[allow(dead_code, reason = "the names of the cards are only for the interface")]
mod cards;
#[path = "../admin/games.rs"]
mod games;

const AUTOLOGIN: &str = "/etc/sddm.conf.d/autologin.conf";
const LID: &str = "/etc/systemd/logind.conf.d/60-liminal.conf";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["autologin", user] => autologin(user),
        ["lid", action] => lid(action),
        ["clean-packages"] => clean_packages(),
        ["games", ref what @ ..] => games::run(what),
        ["games-cancel"] => games::cancel(),
        ["add-user", account, name, kind @ ("admin" | "standard")] => add_user(account, name, kind == "admin"),
        _ => Err("orden no válida".into()),
    };
    if let Err(e) = done {
        eprintln!("liminal-admin: {e}");
        std::process::exit(1);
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
    let accounts = fs::read_to_string("/etc/passwd").map_err(|e| format!("/etc/passwd: {e}"))?;
    if !is_person(&accounts, user) {
        return Err(format!("no existe la cuenta {user}"));
    }
    write(AUTOLOGIN, &format!("[Autologin]\nUser={user}\nSession=hyprland\n"))
}

/// Creates an account with its desktop ready, as the installer does with the first one. The password
/// comes already encrypted through the standard input, and is set last: until then nobody can enter.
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
    let groups = if admin { "wheel,video,input,i2c" } else { "video,input,i2c" };
    run("/usr/bin/useradd", &["-m", "-d", &home, "-c", name, "-s", "/usr/bin/fish", "-G", groups, account])?;
    let ready = desktop(account, &home).and_then(|()| run("/usr/bin/usermod", &["-p", hash, account]));
    if ready.is_err() {
        let _ = run("/usr/bin/userdel", &["-r", "-f", account]);
    }
    ready
}

fn desktop(account: &str, home: &str) -> Result<(), String> {
    let locale = fs::read_to_string("/etc/locale.conf").unwrap_or_default();
    let lang = locale.lines().find(|l| l.starts_with("LANG=")).unwrap_or("LANG=C.UTF-8");
    let runtime = format!("{home}/.cache/first-run");
    let (home_is, user_is, runtime_is) =
        (format!("HOME={home}"), format!("USER={account}"), format!("XDG_RUNTIME_DIR={runtime}"));
    let as_user = |order: &[&str]| {
        let who = ["-u", account, "--", "/usr/bin/env", &home_is, &user_is, lang, &runtime_is];
        run("/usr/bin/runuser", &[&who, order].concat())
    };
    as_user(&["/usr/bin/mkdir", "-p", "-m", "700", &runtime])?;
    // What it changes in the system is already done: the first account was born with it.
    as_user(&["/usr/bin/liminal", "install", "--force", "--skip-allsetups"]).map_err(|e| {
        let why = e.lines().rev().find_map(|l| l.strip_prefix("liminal: ")).unwrap_or("mira el registro del sistema");
        eprintln!("{e}");
        format!("no se ha podido preparar el escritorio de la cuenta: {why}")
    })?;
    for (key, value) in [("font-name", "Google Sans Flex Medium 11 @opsz=11,wght=500"), ("color-scheme", "prefer-dark")] {
        as_user(&["/usr/bin/dbus-run-session", "/usr/bin/gsettings", "set", "org.gnome.desktop.interface", key, value])?;
    }
    let _ = as_user(&["/usr/bin/rm", "-rf", &runtime]);
    let keyboard = fs::read_to_string("/etc/X11/xorg.conf.d/00-keyboard.conf").unwrap_or_default();
    let Some(layout) = layout(&keyboard) else { return Ok(()) };
    // Nobody else has touched this folder yet: the account still has no password.
    let file = format!("{home}/.config/hypr/custom/general.lua");
    let old = fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
    let text = format!("{old}\nhl.config({{ input = {{ kb_layout = \"{layout}\" }} }})\n");
    // Over the same file, which keeps its owner.
    fs::write(&file, text).map_err(|e| format!("{file}: {e}"))
}

/// The layouts of the login screen.
fn layout(config: &str) -> Option<&str> {
    let line = config.lines().map(str::trim).find(|l| l.starts_with("Option \"XkbLayout\""))?;
    let value = line.split('"').nth(3)?;
    let fits = |c: char| c.is_ascii_alphanumeric() || "_-,".contains(c);
    (!value.is_empty() && value.chars().all(fits)).then_some(value)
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

/// An account of a person: neither root nor those of the services.
fn is_person(accounts: &str, user: &str) -> bool {
    accounts.lines().any(|l| {
        let f: Vec<&str> = l.split(':').collect();
        f.len() == 7 && f[0] == user && f[2].parse().is_ok_and(|id: u32| (1000..60_000).contains(&id))
    })
}

fn lid(action: &str) -> Result<(), String> {
    if !["suspend", "lock", "ignore"].contains(&action) {
        return Err(format!("valor no válido: {action}"));
    }
    // With an external screen the default is still to do nothing.
    write(LID, &format!("[Login]\nHandleLidSwitch={action}\nHandleLidSwitchExternalPower={action}\n"))?;
    run("/usr/bin/systemctl", &["reload", "systemd-logind.service"])
}

/// Leaves the installed version of each package, to be able to repair it, and removes the rest.
fn clean_packages() -> Result<(), String> {
    run("/usr/bin/paccache", &["-r", "-k", "1"])?;
    run("/usr/bin/paccache", &["-r", "-u", "-k", "0"])
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8");
    match c.output() {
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
        let of = |v: &str| layout(&format!("Section \"InputClass\"\n    Option \"XkbLayout\" \"{v}\"\n")).map(str::to_owned);
        assert_eq!((of("latam,us"), of("a\\"), of("")), (Some("latam,us".into()), None, None));
    }

    #[test]
    fn only_people() {
        let all = "root:x:0:0::/root:/bin/bash\nsddm:x:968:968::/:/bin/false\nalberto:x:1000:1000:Gonzales Alberto:/home/alberto:/usr/bin/fish\nnobody:x:65534:65534::/:/bin/false";
        assert!(is_person(all, "alberto"));
        for bad in ["root", "sddm", "nobody", "", "alberto\nUser=root", "albert"] {
            assert!(!is_person(all, bad), "{bad}");
        }
    }
}
