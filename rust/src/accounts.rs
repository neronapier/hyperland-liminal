//! The accounts of persons, as the files of the system tell them. Shared by `liminal` and `liminal-admin`.
use std::{fs, path::Path};

const SESSIONS: &str = "/run/systemd/sessions";
/// Where each one leaves the wallpaper and the colours of the login screen, in a folder with the number of the account.
pub const LOGIN: &str = "/var/lib/liminal-os/login";

pub struct Account {
    pub id: u32,
    pub home: String,
}

/// An account of a person: neither root nor those of the services.
pub fn person(accounts: &str, name: &str) -> Option<Account> {
    accounts.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        let id = f.get(2)?.parse().ok().filter(|id| (1000..60_000).contains(id))?;
        (f.len() == 7 && f[0] == name).then(|| Account { id, home: f[5].to_owned() })
    })
}

/// Somebody is using the account now. What a program that was left behind keeps open does not count: its session is closing.
pub fn in_use(id: u32) -> bool {
    let all = fs::read_dir(SESSIONS).into_iter().flatten().flatten();
    all.filter_map(|f| fs::read_to_string(f.path()).ok()).any(|s| open(&s, id))
}

fn open(session: &str, id: u32) -> bool {
    let get = |k: &str| session.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
    let person = get("CLASS").is_some_and(|c| c.starts_with("user"));
    get("UID") == Some(&id.to_string()) && person && matches!(get("STATE"), Some("active" | "online" | "opening"))
}

/// Of the folders in [`LOGIN`], those whose number no longer belongs to anyone: whoever got it next would find them.
pub fn orphans(folder: &Path, exists: impl Fn(u32) -> bool) -> Vec<std::path::PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    let lost = |p: &std::path::PathBuf| {
        let id = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.parse().ok());
        id.is_some_and(|id| !exists(id))
    };
    all.filter(lost).collect()
}

/// Whether the number belongs to someone, also in the accounts of a network. In doubt, it does.
pub fn exists(id: u32) -> bool {
    let mut buffer = vec![0; 1 << 16];
    let mut found = std::ptr::null_mut();
    // SAFETY: all the pointers are valid while the call lasts, with the length of the buffer; the answer is only compared.
    let error = unsafe {
        let mut entry: libc::passwd = std::mem::zeroed();
        libc::getpwuid_r(id, &mut entry, buffer.as_mut_ptr().cast(), buffer.len(), &mut found)
    };
    error != 0 || !found.is_null()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_people() {
        let all = "root:x:0:0::/root:/bin/bash\nsddm:x:968:968::/:/bin/false\nalberto:x:1000:1000:Gonzales Alberto:/home/alberto:/usr/bin/fish\nnobody:x:65534:65534::/:/bin/false\nrota:x:1001";
        assert!(person(all, "alberto").is_some_and(|a| a.id == 1000 && a.home == "/home/alberto"));
        for bad in ["root", "sddm", "nobody", "", "alberto\nUser=root", "albert", "rota"] {
            assert!(person(all, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn sessions_that_are_open() {
        let s = |class: &str, state: &str| format!("# x\nUID=1001\nUSER=rosa\nACTIVE=1\nSTATE={state}\nCLASS={class}\n");
        assert!(open(&s("user", "active"), 1001) && open(&s("user-early", "online"), 1001));
        // A program left behind, the services of the user, another account.
        assert!(!open(&s("user", "closing"), 1001) && !open(&s("manager", "active"), 1001) && !open(&s("user", "active"), 100));
    }

    #[test]
    fn what_nobody_owns() {
        let dir = std::env::temp_dir().join(format!("liminal-login-{}", std::process::id()));
        for d in ["1000", "1001", "otra"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        assert_eq!(orphans(&dir, |id| id == 1000), [dir.join("1001")]);
        assert!(exists(0) && !exists(4_000_000_001));
        fs::remove_dir_all(&dir).unwrap();
    }
}
