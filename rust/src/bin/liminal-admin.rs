//! What the settings window has to do as root and no service of the system offers. It runs through
//! `pkexec`, with one polkit action for each order (packages/liminal/os.liminal.policy). It takes no
//! paths and no commands: only the values listed here, and it checks them again.
use std::{fs, io::Read, path::Path, process::Command};

const AUTOLOGIN: &str = "/etc/sddm.conf.d/autologin.conf";
const LID: &str = "/etc/systemd/logind.conf.d/60-liminal.conf";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["autologin", user] => autologin(user),
        ["lid", action] => lid(action),
        ["clean-packages"] => clean_packages(),
        ["firewall", "on"] => firewall_on(),
        ["firewall", "off"] => firewall(&["--set-default-zone=trusted"]),
        ["firewall", "allow", what] => firewall_rule("add", what),
        ["firewall", "deny", what] => firewall_rule("remove", what),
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
    let groups = if admin { "wheel,video,input,i2c" } else { "video,input,i2c" };
    run("/usr/bin/useradd", &["-m", "-d", &home, "-c", name, "-s", "/usr/bin/fish", "-G", groups, account])?;
    let ready = run("/usr/bin/usermod", &["-p", hash, account]);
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
fn firewall_rule(verb: &str, what: &str) -> Result<(), String> {
    let kind = if valid_port(what) {
        "port"
    } else if valid_service(what) {
        "service"
    } else {
        return Err("eso no es un servicio ni un puerto".into());
    };
    let rule = format!("--{verb}-{kind}={what}");
    firewall(&["--permanent", &rule])?;
    firewall(&[&rule])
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
    fn only_people() {
        let all = "root:x:0:0::/root:/bin/bash\nsddm:x:968:968::/:/bin/false\nalberto:x:1000:1000:Gonzales Alberto:/home/alberto:/usr/bin/fish\nnobody:x:65534:65534::/:/bin/false";
        assert!(is_person(all, "alberto"));
        for bad in ["root", "sddm", "nobody", "", "alberto\nUser=root", "albert"] {
            assert!(!is_person(all, bad), "{bad}");
        }
    }
}
