//! What is not in this computer: servers and phones, which gvfs shows as folders in `/run/user/…/gvfs`.
//!
//! A server that stops answering leaves whoever reads from it waiting, for minutes and with no way to give up:
//! not even closing the file helps. That is why everything that touches one is written down here while it lasts, and
//! somebody looks at the clock. When a server does not even accept connections, its helper of gvfs is closed, which
//! is one process for each server: whatever was waiting fails at once, and the rest does not notice.
use super::{disk, gvfs, uri};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    sync::{Condvar, LazyLock, Mutex, MutexGuard, mpsc},
    time::{Duration, Instant},
};

/// Where gvfs mounts everything.
pub fn base() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| format!("/run/user/{}", disk::uid()).into(), PathBuf::from).join("gvfs")
}

/// Name of the mount that holds `p`. Only looks at the text: asking the disk is what must be avoided.
pub fn mount_name(p: &Path) -> Option<OsString> {
    static BASE: LazyLock<PathBuf> = LazyLock::new(base);
    p.strip_prefix(&*BASE).ok()?.components().next().map(|c| c.as_os_str().to_owned())
}

pub fn is_remote(p: &Path) -> bool {
    mount_name(p).is_some()
}

pub fn is_phone(p: &Path) -> bool {
    mount_name(p).is_some_and(|n| is_phone_mount(&n))
}

fn is_phone_mount(name: &OsString) -> bool {
    name.to_string_lossy().starts_with("mtp:")
}

/// The mounts there are now. gvfs answers this by itself, without asking any server.
pub fn present() -> HashSet<OsString> {
    fs::read_dir(base()).into_iter().flatten().flatten().map(|e| e.file_name()).collect()
}

/// Whether the connection it was in no longer exists.
pub fn is_lost(p: &Path) -> bool {
    mount_name(p).is_some_and(|n| !present().contains(&n))
}

/// `sftp:host=nas.local,user=ana` → `nas.local`.
pub fn host_of(mount: &str) -> String {
    let field = |k: &str| mount.split([':', ',']).find_map(|f| f.strip_prefix(k)?.strip_prefix('='));
    let host = field("server").or(field("host")).unwrap_or(mount);
    String::from_utf8_lossy(&uri::decode(host)).into_owned()
}

/// How a mount is written in an address: `nas.local/fotos`.
pub fn shown(mount: &str) -> String {
    let share = mount.split([':', ',']).find_map(|f| f.strip_prefix("share="));
    let share = share.map(|s| format!("/{}", String::from_utf8_lossy(&uri::decode(s)))).unwrap_or_default();
    format!("{}{share}", host_of(mount))
}

/// Why something failed with `p`, in words that make sense for a server or a phone.
pub fn why(p: &Path, e: &io::Error) -> String {
    let Some(mount) = mount_name(p) else { return disk::why(e) };
    let phone = is_phone_mount(&mount);
    if is_lost(p) {
        return match phone {
            true => "el móvil ya no está conectado".into(),
            false => format!("se ha perdido la conexión con «{}»", host_of(&mount.to_string_lossy())),
        };
    }
    match e.raw_os_error() {
        Some(libc::EIO | libc::ETIMEDOUT | libc::ENOTCONN | libc::ECONNABORTED | libc::EHOSTUNREACH) if phone => {
            "el móvil no responde: desbloquéalo y comprueba que permite pasar archivos".into()
        }
        Some(libc::EIO | libc::ETIMEDOUT | libc::ENOTCONN | libc::ECONNABORTED | libc::EHOSTUNREACH) => {
            format!("«{}» no responde", host_of(&mount.to_string_lossy()))
        }
        Some(libc::EACCES | libc::EPERM) if !phone => "el servidor no te da permiso".into(),
        Some(libc::EINVAL | libc::EILSEQ) => {
            let who = if phone { "el móvil" } else { "el servidor" };
            format!("{who} no admite ese nombre")
        }
        Some(libc::EOPNOTSUPP | libc::EXDEV) if phone => "el móvil no lo permite".into(),
        Some(libc::EOPNOTSUPP) => "el servidor no lo permite".into(),
        _ => disk::why(e),
    }
}

/// Something under way that touches servers. It is no longer looked after when dropped.
pub struct Flight(Vec<u64>);

struct Entry {
    mount: OsString,
    since: Instant,
    /// Waits for the user, not for the server.
    resting: bool,
    /// The user no longer wants it: there is less patience.
    unwanted: bool,
}

#[derive(Default)]
struct Watch {
    list: Mutex<(u64, HashMap<u64, Entry>)>,
    wake: Condvar,
}

static WATCH: LazyLock<Watch> = LazyLock::new(Watch::default);

fn entries() -> MutexGuard<'static, (u64, HashMap<u64, Entry>)> {
    WATCH.list.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn enter<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> Flight {
    let mounts: HashSet<OsString> = paths.into_iter().filter_map(|p| mount_name(p)).filter(|m| !is_phone_mount(m)).collect();
    if mounts.is_empty() {
        return Flight(vec![]);
    }
    let mut list = entries();
    let mut ids = vec![];
    for mount in mounts {
        list.0 += 1;
        let id = list.0;
        list.1.insert(id, Entry { mount, since: Instant::now(), resting: false, unwanted: false });
        ids.push(id);
    }
    WATCH.wake.notify_all();
    Flight(ids)
}

impl Flight {
    fn change(&self, f: impl Fn(&mut Entry)) {
        if !self.0.is_empty() {
            let mut list = entries();
            self.0.iter().for_each(|id| {
                if let Some(e) = list.1.get_mut(id) {
                    f(e);
                }
            });
        }
    }

    /// It goes on: the server is alive.
    pub fn alive(&self) {
        self.change(|e| e.since = Instant::now());
    }

    pub fn rest(&self, on: bool) {
        self.change(|e| (e.resting, e.since) = (on, Instant::now()));
    }

    pub fn unwanted(&self) {
        self.change(|e| e.unwanted = true);
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            let mut list = entries();
            self.0.iter().for_each(|id| drop(list.1.remove(id)));
        }
    }
}

/// With less than this without news there is nothing to suspect: a disk that was asleep takes several seconds.
const QUIET: Duration = Duration::from_secs(4);
const CONNECT: Duration = Duration::from_secs(2);
const STEP: Duration = Duration::from_secs(1);
/// How many times in a row it has to refuse.
const TIMES: u32 = 3;

/// Looks after what is under way. `tell` is called with the name of each mount that is closed.
pub fn watch(tell: impl Fn(&OsString)) {
    let mut failures: HashMap<OsString, u32> = HashMap::new();
    loop {
        let mut list = entries();
        while list.1.is_empty() {
            failures.clear();
            list = WATCH.wake.wait(list).unwrap_or_else(|e| e.into_inner());
        }
        let quiet = |e: &&Entry| !e.resting && e.since.elapsed() > QUIET;
        let mut stuck: HashMap<OsString, bool> = HashMap::new();
        for e in list.1.values().filter(quiet) {
            *stuck.entry(e.mount.clone()).or_default() |= e.unwanted;
        }
        drop(list);
        failures.retain(|m, _| stuck.contains_key(m));
        // At the same time, or one that is gone would delay the news of the others.
        let checked: Vec<(OsString, bool, bool)> = std::thread::scope(|s| {
            let ask = |(m, unwanted): (OsString, bool)| s.spawn(move || (answers(&m), m, unwanted));
            let all: Vec<_> = stuck.into_iter().map(ask).collect();
            all.into_iter().filter_map(|t| t.join().ok()).map(|(ok, m, u)| (m, ok, u)).collect()
        });
        for (mount, ok, unwanted) in checked {
            if ok {
                failures.remove(&mount);
                // It is only slow: it will be asked again in a while.
                entries().1.values_mut().filter(|e| e.mount == mount).for_each(|e| e.since = Instant::now());
                continue;
            }
            let n = failures.entry(mount.clone()).or_default();
            *n += 1;
            if *n >= if unwanted { 1 } else { TIMES } {
                failures.remove(&mount);
                close(&mount);
                tell(&mount);
            }
        }
        std::thread::sleep(STEP);
    }
}

/// Whether the server still accepts connections. When in doubt, yes.
fn answers(mount: &OsString) -> bool {
    let Some(m) = gvfs::session().ok().and_then(|c| gvfs::mounts(&c).into_iter().find(|m| m.is(mount))) else { return true };
    let Some((host, port)) = m.server() else { return true };
    reach(&host, port, CONNECT).is_ok()
}

/// Ends the helper of a mount. Whoever was waiting for it gets an error at once.
pub fn close(mount: &OsString) {
    let Ok(c) = gvfs::session() else { return };
    if let Some(m) = gvfs::mounts(&c).into_iter().find(|m| m.is(mount)) {
        m.kill(&c);
    }
}

/// Connects and hangs up. Looking for the name can also take long, so all of it has a limit.
pub fn reach(host: &str, port: u16, limit: Duration) -> Result<(), String> {
    use std::net::{TcpStream, ToSocketAddrs};
    let (tx, rx) = mpsc::channel();
    let at = (host.to_owned(), port);
    std::thread::spawn(move || {
        let Ok(found) = at.to_socket_addrs() else {
            let _ = tx.send(Err("no se encuentra en la red"));
            return;
        };
        let mut last = "no se encuentra en la red";
        for a in found {
            match TcpStream::connect_timeout(&a, limit) {
                Ok(_) => {
                    let _ = tx.send(Ok(()));
                    return;
                }
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => last = "está encendido, pero no comparte archivos así",
                Err(_) => last = "no responde",
            }
        }
        let _ = tx.send(Err(last));
    });
    let answer = rx.recv_timeout(limit + Duration::from_secs(1)).unwrap_or(Err("no responde"));
    answer.map_err(|e| format!("«{host}» {e}"))
}

/// Halves of files that could not be removed because the server was gone.
static LEFT: Mutex<Vec<PathBuf>> = Mutex::new(vec![]);

pub fn leave(p: &Path) {
    if is_remote(p) {
        LEFT.lock().unwrap_or_else(|e| e.into_inner()).push(p.into());
    }
}

/// When a server comes back, takes out of it what was left there. The server keeps those files open until it realises
/// that whoever was writing them has gone, so it may take several tries.
pub fn clean(remove: impl Fn(&Path) + Send + 'static) {
    std::thread::spawn(move || {
        for wait in [0, 2, 10, 30, 90] {
            std::thread::sleep(Duration::from_secs(wait));
            clean_now(&remove);
            if LEFT.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                break;
            }
        }
    });
}

fn clean_now(remove: impl Fn(&Path)) {
    let list = std::mem::take(&mut *LEFT.lock().unwrap_or_else(|e| e.into_inner()));
    let now = present();
    for p in list {
        if mount_name(&p).is_some_and(|m| now.contains(&m)) {
            remove(&p);
        }
        if !std::fs::symlink_metadata(&p).is_err_and(|e| e.kind() == io::ErrorKind::NotFound && !is_lost(&p)) {
            leave(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_errors() {
        let at = |s: &str| base().join(s);
        let smb = at("smb-share:server=nas.local,share=fotos,user=ana/a/b");
        assert_eq!(mount_name(&smb).unwrap(), "smb-share:server=nas.local,share=fotos,user=ana");
        assert!(is_remote(&smb) && !is_phone(&smb) && is_phone(&at("mtp:host=X/Interno")));
        assert!(!is_remote(&base()) && !is_remote(Path::new("/home/x")));
        assert_eq!(host_of("smb-share:server=nas.local,share=fotos"), "nas.local");
        assert_eq!(shown("smb-share:server=nas.local,share=mis%20fotos"), "nas.local/mis fotos");
        assert_eq!(host_of("sftp:host=%5Bfe80%3A%3A1%5D,user=ana"), "[fe80::1]");
        let e = io::Error::from_raw_os_error(libc::EIO);
        assert_eq!(why(&smb, &e), "se ha perdido la conexión con «nas.local»");
        assert_eq!(why(Path::new("/x"), &e), disk::why(&e));
    }

    #[test]
    fn only_servers_are_watched() {
        let flight = enter(&[base().join("mtp:host=X/a"), "/home/x".into()]);
        assert!(flight.0.is_empty());
        let flight = enter(&[base().join("sftp:host=x/a"), base().join("sftp:host=x/b")]);
        assert_eq!(flight.0.len(), 1);
        let id = flight.0[0];
        drop(flight);
        assert!(!entries().1.contains_key(&id));
    }

    #[test]
    fn nobody_there() {
        // Only root can listen on this one: a port that has just been released can be taken by another test.
        assert!(reach("127.0.0.1", 1, CONNECT).unwrap_err().contains("no comparte"));
        let open = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(reach("127.0.0.1", open.local_addr().unwrap().port(), CONNECT).is_ok());
    }
}
