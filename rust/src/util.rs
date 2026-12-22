//! Small helpers: paths, processes, JSON and HTTP.
use serde_json::Value;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

pub type Res<T = ()> = Result<T, String>;

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

fn xdg(var: &str, default: &str) -> PathBuf {
    match env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => home().join(default),
    }
}

pub fn config() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config")
}
pub fn data() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share")
}
pub fn cache() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache")
}
pub fn state() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state")
}
/// Files generated from the wallpaper.
pub fn generated() -> PathBuf {
    state().join("quickshell/user/generated")
}
pub fn shell_dir() -> PathBuf {
    config().join("quickshell/ii")
}
pub fn shell_config() -> PathBuf {
    config().join("illogical-impulse/config.json")
}

pub fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None => PathBuf::from(p),
    }
}

/// Writes through a temporary file, so readers never see half a file.
pub fn write(path: &Path, data: impl AsRef<[u8]>) -> Res {
    let dir = path.parent().unwrap_or(Path::new("."));
    let err = |e: io::Error| format!("{}: {e}", path.display());
    fs::create_dir_all(dir).map_err(err)?;
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut tmp = real.clone().into_os_string();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let done = write_new(Path::new(&tmp), &real, data.as_ref()).and_then(|()| fs::rename(&tmp, &real));
    done.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        err(e)
    })
}

/// Creates `tmp` with the permissions of `like` from the start: a private file is never readable meanwhile.
fn write_new(tmp: &Path, like: &Path, data: &[u8]) -> io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let old = fs::metadata(like).ok().map(|m| m.permissions());
    let mode = if old.is_some() { 0o600 } else { 0o666 };
    let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(tmp)?;
    f.write_all(data)?;
    old.map_or(Ok(()), |p| f.set_permissions(p))
}

fn runtime() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map_or_else(env::temp_dir, PathBuf::from)
}

pub fn runtime_file(name: &str) -> PathBuf {
    runtime().join(format!("liminal-{name}"))
}

/// Makes several liminal processes take turns while the result is alive.
/// Gives up after a while: a hung process must not block the others forever.
pub fn lock(name: &str) -> Option<fs::File> {
    let f = fs::File::create(runtime_file(&format!("{name}.lock"))).ok()?;
    for _ in 0..600 {
        if f.try_lock().is_ok() {
            return Some(f);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

pub fn write_json(path: &Path, v: &Value) -> Res {
    write(path, serde_json::to_string_pretty(v).map_err(|e| e.to_string())? + "\n")
}

/// Shell setting by dotted path, e.g. `background.wallpaperPath`.
pub fn setting(path: &str) -> Option<Value> {
    let v = read_json(&shell_config())?;
    path.split('.').try_fold(&v, |v, k| v.get(k)).filter(|v| !v.is_null()).cloned()
}

pub fn setting_str(path: &str) -> String {
    setting(path).and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

pub fn set_setting(path: &str, value: Value) -> Res {
    let file = shell_config();
    if !file.is_file() {
        return Ok(());
    }
    let _turn = lock("config");
    let mut root = read_json(&file).ok_or_else(|| format!("{} no es JSON válido; no se modifica", file.display()))?;
    let mut at = &mut root;
    for k in path.split('.') {
        if !at.is_object() {
            *at = Value::Object(Default::default());
        }
        at = at.as_object_mut().unwrap().entry(k).or_insert(Value::Null);
    }
    *at = value;
    write_json(&file, &root)
}

/// Runs and returns trimmed stdout, or None if it can't run or fails.
pub fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

pub fn output_json(cmd: &str, args: &[&str]) -> Option<Value> {
    serde_json::from_str(&output(cmd, args)?).ok()
}

pub fn quiet(cmd: &str, args: &[&str]) -> bool {
    Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Starts a program that outlives us.
pub fn detach(cmd: &str, args: &[&str]) -> bool {
    use std::os::unix::process::CommandExt;
    Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .is_ok()
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?).map(|d| d.join(cmd)).find(|p| is_exec(p))
}

pub fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn notify(app: &str, title: &str, body: &str) {
    detach("notify-send", &["-a", app, title, body]);
}

/// (pid, executable name, full argv) of this user's processes.
pub fn processes() -> Vec<(i32, String, Vec<String>)> {
    use std::os::unix::fs::MetadataExt;
    let me = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
    let Ok(dir) = fs::read_dir("/proc") else { return vec![] };
    dir.flatten()
        .filter_map(|e| {
            let pid: i32 = e.file_name().to_str()?.parse().ok()?;
            if e.metadata().ok()?.uid() != me {
                return None;
            }
            let raw = fs::read(e.path().join("cmdline")).ok()?;
            let argv: Vec<String> =
                raw.split(|&b| b == 0).filter(|a| !a.is_empty()).map(|a| String::from_utf8_lossy(a).into_owned()).collect();
            let comm = fs::read_to_string(e.path().join("comm")).ok()?.trim().to_owned();
            Some((pid, comm, argv))
        })
        .collect()
}

pub fn signal(pid: i32, sig: i32) {
    // SAFETY: kill(2) has no memory effects on this process.
    unsafe { libc::kill(pid, sig) };
}

pub fn pids_of(comm: &str) -> Vec<i32> {
    processes().into_iter().filter(|p| p.1 == comm).map(|p| p.0).collect()
}

pub fn http(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .user_agent(concat!("liminal/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn net(e: ureq::Error) -> String {
    format!("red: {e}")
}

pub fn get_json(url: &str, agent: &str) -> Res<Value> {
    let mut r = http(30).get(url);
    if !agent.is_empty() {
        r = r.header("User-Agent", agent);
    }
    r.call().map_err(net)?.body_mut().read_json().map_err(net)
}

pub fn post_json(url: &str, headers: &[(&str, &str)], body: &Value, timeout: u64) -> Res<Value> {
    let mut r = http(timeout).post(url);
    for (k, v) in headers {
        r = r.header(*k, *v);
    }
    r.send_json(body).map_err(net)?.body_mut().with_config().limit(64 << 20).read_json().map_err(net)
}

pub fn download(url: &str, to: &Path, agent: &str) -> Res {
    let mut r = http(1800).get(url);
    if !agent.is_empty() {
        r = r.header("User-Agent", agent);
    }
    let mut res = r.call().map_err(net)?;
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // Two downloads of the same file must not mix.
    let part = PathBuf::from(format!("{}.{}.part", to.display(), std::process::id()));
    let mut f = fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let done = io::copy(&mut res.body_mut().as_reader(), &mut f).and_then(|_| fs::rename(&part, to));
    done.map_err(|e| {
        let _ = fs::remove_file(&part);
        format!("{url}: {e}")
    })
}

pub fn pictures() -> PathBuf {
    output("xdg-user-dir", &["PICTURES"]).filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join("Pictures"))
}

/// Pseudo-random number below `n`, from the kernel.
pub fn random(n: usize) -> usize {
    use std::io::Read;
    let mut b = [0u8; 8];
    let _ = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    (u64::from_le_bytes(b) % n.max(1) as u64) as usize
}

/// Local time through the C library.
pub fn now(fmt: &str) -> String {
    output("date", &[&format!("+{fmt}")]).unwrap_or_default()
}

/// Reads options written as `--name value` or `-n value`.
pub struct Args(pub Vec<String>);
impl Args {
    pub fn flag(&mut self, names: &[&str]) -> bool {
        let before = self.0.len();
        self.0.retain(|a| !names.contains(&a.as_str()));
        self.0.len() != before
    }
    pub fn value(&mut self, names: &[&str]) -> Res<Option<String>> {
        let Some(i) = self.0.iter().position(|a| names.contains(&a.as_str())) else { return Ok(None) };
        let name = self.0.remove(i);
        if i >= self.0.len() {
            return Err(format!("falta el valor de {name}"));
        }
        Ok(Some(self.0.remove(i)))
    }
    pub fn number<T: std::str::FromStr>(&mut self, names: &[&str], default: T) -> Res<T> {
        match self.value(names)? {
            Some(v) => v.parse().map_err(|_| format!("valor no válido para {}: {v}", names[0])),
            None => Ok(default),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn write_keeps_links_and_permissions() {
        let dir = env::temp_dir().join(format!("liminal-write-{}", std::process::id()));
        let (real, link) = (dir.join("a"), dir.join("b"));
        write(&real, "1").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write(&link, "2").unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "2");
        assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}
