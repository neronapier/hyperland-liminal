//! `remove-user <cuenta> <keep|files>`.
use super::{AUTOLOGIN, accounts, run};
use std::{
    fs,
    os::{
        fd::AsRawFd,
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

type Res<T = ()> = Result<T, String>;

fn read(path: &str) -> Res<String> {
    fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

/// `files`: also its folder. Otherwise it stays, but only for whoever administers the computer: the next account that is created
/// may get the same number, and it would be the owner of everything there is inside.
pub fn remove(name: &str, files: bool) -> Res {
    let account = accounts::person(&read("/etc/passwd")?, name).ok_or("esa cuenta ya no existe")?;
    if std::env::var("PKEXEC_UID").is_ok_and(|id| id == account.id.to_string()) {
        return Err("no puedes borrar la cuenta que estás usando".into());
    }
    if only_admin(&read("/etc/group")?, name) {
        return Err("tiene que quedar al menos un administrador".into());
    }
    if accounts::in_use(account.id) {
        return Err("esa cuenta tiene la sesión abierta: ciérrala antes".into());
    }
    stop(name, account.id)?;
    if fs::read_to_string(AUTOLOGIN).is_ok_and(|t| t.lines().any(|l| l == format!("User={name}"))) {
        super::autologin("-")?;
    }
    // It also forgets its photo and what it knew of it. Whoever asks is root, so there is no other password.
    let id = account.id.to_string();
    let to = ["org.freedesktop.Accounts", "/org/freedesktop/Accounts", "org.freedesktop.Accounts", "DeleteUser"];
    let order = [&["--system", "--quiet", "--timeout=600", "call"], &to[..], &["xb", &id, if files { "true" } else { "false" }]];
    run("/usr/bin/busctl", &order.concat())?;
    if accounts::person(&read("/etc/passwd")?, name).is_some() {
        return Err("el sistema no lo ha permitido".into());
    }
    let login = Path::new(accounts::LOGIN).join(&id);
    if login.exists() {
        fs::remove_dir_all(&login).map_err(|e| format!("{}: {e}", login.display()))?;
    }
    // Another account with the same name would open with the fingers of this one.
    let fingers = Path::new("/var/lib/fprint").join(name);
    if fingers.exists() {
        fs::remove_dir_all(&fingers).map_err(|e| format!("{}: {e}", fingers.display()))?;
    }
    if files { Ok(()) } else { keep(Path::new(&account.home), account.id) }
}

/// Without another member of `wheel`, nobody could give permission for anything.
fn only_admin(groups: &str, name: &str) -> bool {
    let wheel = groups.lines().find_map(|l| l.strip_prefix("wheel:")?.rsplit(':').next()).unwrap_or_default();
    let members: Vec<&str> = wheel.split(',').filter(|m| !m.is_empty()).collect();
    members == [name]
}

/// Ends whatever the account left running, inside a session that did not finish closing or outside of any.
fn stop(name: &str, id: u32) -> Res {
    // It would start its services again.
    let _ = run("/usr/bin/loginctl", &["disable-linger", name]);
    let user = id.to_string();
    let services = [format!("user@{id}.service"), format!("user-runtime-dir@{id}.service")];
    let start = Instant::now();
    let folder = format!("/run/user/{id}");
    while alive(id) || Path::new(&folder).exists() {
        let spent = start.elapsed();
        if spent > Duration::from_secs(20) {
            // The folder alone goes away by itself.
            return if alive(id) { Err("esa cuenta tiene programas que no se pueden cerrar".into()) } else { Ok(()) };
        }
        // First they are asked to end, which gives them time to save.
        let how = if spent < Duration::from_secs(3) { "-TERM" } else { "-KILL" };
        // It fails if there is nobody left.
        let _ = run("/usr/bin/pkill", &[how, "-U", &user]);
        if spent > Duration::from_secs(3) || !alive(id) {
            let _ = run("/usr/bin/systemctl", &["stop", "--no-block", &services[0], &services[1]]);
        }
        sleep(Duration::from_millis(300));
    }
    Ok(())
}

/// What has ended and nobody has collected yet does not count.
fn alive(id: u32) -> bool {
    let all = fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|p| fs::read_to_string(p.path().join("status")).ok()).any(|s| of(&s, id))
}

fn of(status: &str, id: u32) -> bool {
    let line = |k: &str| status.lines().find_map(|l| l.strip_prefix(k)).unwrap_or_default();
    line("Uid:").split_whitespace().next() == Some(&id.to_string()) && !line("State:").trim_start().starts_with(['Z', 'X'])
}

fn keep(home: &Path, id: u32) -> Res {
    let error = |e: std::io::Error| format!("{}: {e}", home.display());
    let folder = match fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(home) {
        Ok(f) => f,
        // It had none.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(error(e)),
    };
    // A folder of the system that somebody chose as its own is not touched.
    if folder.metadata().map_err(error)?.uid() != id {
        return Ok(());
    }
    // SAFETY: both on a descriptor that is open.
    let done = unsafe { libc::fchmod(folder.as_raw_fd(), 0o700) == 0 && libc::fchown(folder.as_raw_fd(), 0, 0) == 0 };
    if done { Ok(()) } else { Err(error(std::io::Error::last_os_error())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_always_an_administrator() {
        assert!(only_admin("root:x:0:\nwheel:x:998:rosa\n", "rosa"));
        assert!(!only_admin("wheel:x:998:alberto,rosa\n", "rosa") && !only_admin("wheel:x:998:alberto\n", "rosa"));
        assert!(!only_admin("wheel:x:998:\n", "rosa") && !only_admin("", "rosa"));
    }

    #[test]
    fn whose_a_program_is() {
        let s = |state: &str| format!("Name:\tsleep\nState:\t{state}\nUid:\t1001\t0\t0\t0\n");
        assert!(of(&s("S (sleeping)"), 1001) && !of(&s("Z (zombie)"), 1001) && !of(&s("S (sleeping)"), 100));
        // SAFETY: it has no conditions.
        assert!(alive(unsafe { libc::getuid() }) && !alive(4_000_000_001));
    }

    #[test]
    fn a_folder_that_is_not_its_own_stays_the_same() {
        let dir = std::env::temp_dir().join(format!("liminal-home-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        assert!(keep(&dir, 4_000_000_001).is_ok() && keep(&dir.join("no"), 0).is_ok() && keep(&link, 0).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
