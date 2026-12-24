//! The keys of the encrypted disk: its password, and a long recovery key for when that is forgotten. Shared by the installer
//! and `liminal-admin`.
//!
//! The rule of every change: what is new is added and tried before what is old goes, and `remove` first checks that a key of
//! another slot opens the disk. So a power cut at any moment leaves, at worst, both of them.
//! Keys only travel through pipes: never as arguments, in the environment, in files or in the log.
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

type Res<T = ()> = Result<T, String>;

/// Same letters and token as `systemd-cryptenroll --recovery-key`: they are in the same place in almost every Latin keyboard.
/// At startup the key is only accepted as it was shown; here capitals and missing dashes are forgiven.
const LETTERS: &[u8; 16] = b"cbdefghijklnrtuv";
const RECOVERY: &str = "systemd-recovery";
/// One that its owner has not confirmed yet. The next change removes it.
const PENDING: &str = "liminal-pending";
pub const WRONG: &str = "wrong-key";

/// 256 bits, as eight groups of eight letters.
pub fn recovery_key() -> Res<String> {
    let mut bytes = [0; 32];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| format!("/dev/urandom: {e}"))?;
    let letters: Vec<u8> = bytes.iter().flat_map(|b| [LETTERS[usize::from(b >> 4)], LETTERS[usize::from(b & 15)]]).collect();
    let groups: Vec<&str> = letters.chunks(8).map(|g| std::str::from_utf8(g).unwrap_or_default()).collect();
    Ok(groups.join("-"))
}

/// A recovery key written in any way, as it was created. Any other text is not changed.
pub fn tidy(key: &str) -> String {
    let plain: String = key.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_ascii_lowercase();
    if plain.len() != 64 || !plain.bytes().all(|b| LETTERS.contains(&b)) {
        return key.to_owned();
    }
    let groups: Vec<&str> = (0..8).map(|i| &plain[i * 8..][..8]).collect();
    groups.join("-")
}

/// Why a password can't be used for the disk.
pub fn refuse(password: &str) -> Option<&'static str> {
    if password.chars().any(char::is_control) || password.len() > 500 {
        return Some("la contraseña del disco tiene caracteres que no se pueden teclear");
    }
    (password.chars().count() < 8).then_some("la contraseña del disco necesita al menos 8 caracteres")
}

struct Done {
    code: Option<i32>,
    out: String,
    err: String,
}

#[cfg(test)]
thread_local!(static FUEL: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) });

/// `input` arrives through the standard input, and `second` through the descriptor 3.
fn cryptsetup(args: &[&str], input: &str, second: Option<&str>) -> Res<Done> {
    #[cfg(test)]
    FUEL.set(FUEL.get().checked_sub(1).ok_or("cortado")?);
    let error = |e: std::io::Error| format!("cryptsetup: {e}");
    // They fit in the pipe: nobody has to be reading yet.
    let pipe = |text: &str| -> std::io::Result<std::io::PipeReader> {
        let (reader, mut writer) = std::io::pipe()?;
        writer.write_all(text.as_bytes())?;
        Ok(reader)
    };
    let mut c = Command::new("/usr/bin/cryptsetup");
    c.args(args).env_clear().env("PATH", "/usr/bin").env("LC_ALL", "C.UTF-8");
    c.stdin(pipe(input).map_err(error)?).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    let extra = second.map(pipe).transpose().map_err(error)?;
    if let Some(fd) = extra.as_ref().map(AsRawFd::as_raw_fd) {
        let ready = move || {
            // SAFETY: only system calls that are allowed between fork and exec, on a descriptor that stays open.
            let r = unsafe { if fd == 3 { libc::fcntl(3, libc::F_SETFD, 0) } else { libc::dup2(fd, 3) } };
            if r < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
        };
        // SAFETY: the closure does not allocate or take locks.
        unsafe { c.pre_exec(ready) };
    }
    let o = c.output().map_err(error)?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_owned();
    Ok(Done { code: o.status.code(), out: text(&o.stdout), err: text(&o.stderr) })
}

fn run(args: &[&str], input: &str, second: Option<&str>) -> Res<String> {
    let done = cryptsetup(args, input, second)?;
    match done.code {
        Some(0) => Ok(done.out),
        _ => Err(format!("cryptsetup {}: {}", args.first().unwrap_or(&""), done.err.lines().last().unwrap_or_default())),
    }
}

#[derive(Debug, PartialEq)]
struct Token {
    id: String,
    kind: String,
    slots: Vec<String>,
    created: u64,
}

/// What the start of the disk says about its keys.
#[derive(Debug, PartialEq)]
pub struct Header {
    slots: Vec<String>,
    tokens: Vec<Token>,
}

impl Header {
    pub fn read(device: &str) -> Res<Self> {
        Self::parse(&run(&["luksDump", "--dump-json-metadata", device], "", None)?)
    }

    fn parse(text: &str) -> Res<Self> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("cabecera del disco: {e}"))?;
        let object = |k: &str| v[k].as_object().into_iter().flatten();
        let slots: Vec<String> = object("keyslots").map(|(id, _)| id.clone()).collect();
        let tokens = object("tokens").map(|(id, t)| Token {
            id: id.clone(),
            kind: t["type"].as_str().unwrap_or_default().to_owned(),
            slots: t["keyslots"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_owned)).collect(),
            created: t["liminal-created"].as_u64().unwrap_or(0),
        });
        Ok(Header { tokens: tokens.collect(), slots })
    }

    fn tokens<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Token> {
        self.tokens.iter().filter(move |t| t.kind == kind)
    }

    /// Whether there is a recovery key, and since when: 0 if that is not known.
    pub fn recovery(&self) -> Option<u64> {
        self.tokens(RECOVERY).filter(|t| t.slots.iter().any(|s| self.slots.contains(s))).map(|t| t.created).max()
    }

    /// Those that are typed by heart: not the ones of a recovery key, a chip or a security key.
    fn passwords(&self) -> Vec<&String> {
        self.slots.iter().filter(|s| !self.tokens.iter().any(|t| t.slots.contains(s))).collect()
    }

    pub fn password_count(&self) -> usize {
        self.passwords().len()
    }
}

/// The slot that a key opens.
fn slot_of(device: &str, key: &str) -> Res<Option<String>> {
    slot_but(device, key, None)
}

fn slot_but(device: &str, key: &str, not: Option<&str>) -> Res<Option<String>> {
    let header = Header::read(device)?;
    // The most likely one first: each one that is tried takes a second or two.
    let mut slots = header.passwords();
    let rest: Vec<&String> = header.slots.iter().filter(|s| !slots.contains(s)).collect();
    if tidy(key).len() == 71 {
        slots.splice(0..0, rest);
    } else {
        slots.extend(rest);
    }
    for s in slots.into_iter().filter(|s| Some(s.as_str()) != not) {
        let done = cryptsetup(&["open", "--test-passphrase", "--key-slot", s, "--key-file", "-", device], key, None)?;
        match done.code {
            Some(0) => return Ok(Some(s.clone())),
            // Not this one; or a slot that was cut while it was being removed.
            Some(1 | 2) => {}
            _ => return Err(format!("cryptsetup: {}", done.err.lines().last().unwrap_or_default())),
        }
    }
    Ok(None)
}

/// Adds a key and tries it. `random`: it can't be guessed, so slowing down whoever tries would only slow down the startup.
fn add(device: &str, key: &str, new: &str, random: bool) -> Res<String> {
    let before = Header::read(device)?.slots;
    let mut args = vec!["luksAddKey", "--batch-mode", "--key-file", "-"];
    if random {
        args.extend(["--pbkdf", "pbkdf2", "--hash", "sha512", "--pbkdf-force-iterations", "1000"]);
    } else if cfg!(test) {
        args.extend(["--pbkdf", "pbkdf2", "--pbkdf-force-iterations", "1000"]);
    }
    args.extend([device, "/dev/fd/3"]);
    run(&args, key, Some(new))?;
    let slot = Header::read(device)?.slots.into_iter().find(|s| !before.contains(s)).ok_or("no se ha guardado la clave nueva")?;
    let opens = cryptsetup(&["open", "--test-passphrase", "--key-slot", &slot, "--key-file", "-", device], new, None)?;
    if opens.code != Some(0) {
        remove(device, &slot, key)?;
        return Err("la clave nueva no abre el disco; se ha quedado como estaba".into());
    }
    Ok(slot)
}

/// `other` is a key of another slot. Without one that opens the disk, nothing is removed: `cryptsetup` does remove the last one
/// when nobody is there to answer its question.
fn remove(device: &str, slot: &str, other: &str) -> Res {
    if slot_but(device, other, Some(slot))?.is_none() {
        return Err("ninguna otra clave abre el disco: no se quita esta".into());
    }
    run(&["luksKillSlot", "--batch-mode", "--key-file", "-", device, slot], other, None).map(drop)
}

fn mark(device: &str, slot: &str, kind: &str) -> Res {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let token = json!({ "type": kind, "keyslots": [slot], "liminal-created": now }).to_string();
    run(&["token", "import", device], &token, None).map(drop)
}

fn unmark(device: &str, id: &str) -> Res {
    run(&["token", "remove", "--token-id", id, device], "", None).map(drop)
}

/// Removes the keys with this mark, except the one in `keep`.
fn sweep(device: &str, kind: &str, keep: Option<&str>, other: &str) -> Res {
    let header = Header::read(device)?;
    for t in header.tokens(kind).filter(|t| !t.slots.iter().any(|s| Some(s.as_str()) == keep)) {
        for s in t.slots.iter().filter(|s| header.slots.contains(s)) {
            remove(device, s, other)?;
        }
        unmark(device, &t.id)?;
    }
    Ok(())
}

/// The recovery key of a disk that has just been encrypted.
pub fn enrol(device: &str, password: &str, recovery: &str) -> Res {
    let slot = add(device, password, recovery, true)?;
    mark(device, &slot, RECOVERY)
}

/// Those that a key opens, and with which slot. The first one is the system, and the key has to be its own.
fn opened(devices: &[String], key: &str) -> Res<Vec<(String, String)>> {
    let mut out = vec![];
    for (i, d) in devices.iter().enumerate() {
        match slot_of(d, key)? {
            Some(slot) => out.push((d.clone(), slot)),
            None if i == 0 => return Err(WRONG.into()),
            None => {}
        }
    }
    Ok(out)
}

/// Changes the password in the system and in whatever else opens with it. `current` can also be the recovery key. If it was cut
/// before, asking for the same again ends it. Returns how many other passwords are left, which somebody added by hand.
pub fn change_password(devices: &[String], current: &str, new: &str) -> Res<usize> {
    if let Some(why) = refuse(new) {
        return Err(why.into());
    }
    let current = &tidy(current);
    if current == new || tidy(new) != new {
        return Err("la contraseña nueva tiene que ser distinta".into());
    }
    let mut old = vec![];
    for (d, own) in opened(devices, current)? {
        let header = Header::read(&d)?;
        let typed: Vec<String> = header.passwords().into_iter().cloned().collect();
        // With the recovery key, the one to be replaced is the forgotten one, if there is no doubt about which it is.
        let gone = if typed.contains(&own) { Some(own.clone()) } else { typed.first().filter(|_| typed.len() == 1).cloned() };
        old.push((d, own, gone));
    }
    let mut change = vec![];
    for (d, own, gone) in old {
        let slot = match slot_but(&d, new, Some(&own))? {
            Some(s) => s,
            None => add(&d, current, new, false)?,
        };
        change.push((d, gone.filter(|g| *g != slot)));
    }
    // The system is the last one: if this is cut, asking for the same again still finds the previous password there.
    for (d, gone) in change.iter().rev() {
        if let Some(slot) = gone {
            remove(d, slot, new)?;
        }
        sweep(d, PENDING, None, new)?;
    }
    let system = change.first().ok_or(WRONG)?;
    Ok(Header::read(&system.0)?.password_count().saturating_sub(1))
}

/// A recovery key that already opens the disk, but does not replace the previous one until its owner says that it is written
/// down.
pub struct Recovery {
    pub key: String,
    current: String,
    slots: Vec<(String, String)>,
}

impl Recovery {
    pub fn begin(devices: &[String], current: &str) -> Res<Self> {
        let current = tidy(current);
        let mut r = Recovery { key: recovery_key()?, current, slots: vec![] };
        for (d, _) in opened(devices, &r.current)? {
            let added = sweep(&d, PENDING, None, &r.current).and_then(|()| add(&d, &r.current, &r.key, true));
            let marked = added.and_then(|slot| {
                r.slots.push((d.clone(), slot.clone()));
                mark(&d, &slot, PENDING)
            });
            if let Err(e) = marked {
                let _ = r.forget();
                return Err(e);
            }
        }
        Ok(r)
    }

    /// It is written down: from now on it is the only one.
    pub fn keep(&self) -> Res {
        for (d, slot) in &self.slots {
            mark(d, slot, RECOVERY)?;
            for t in Header::read(d)?.tokens(PENDING) {
                unmark(d, &t.id)?;
            }
        }
        self.slots.iter().try_for_each(|(d, slot)| sweep(d, RECOVERY, Some(slot), &self.key))
    }

    /// The previous one stays.
    pub fn forget(&self) -> Res {
        for (d, slot) in &self.slots {
            if Header::read(d)?.slots.contains(slot) {
                remove(d, slot, &self.current)?;
            }
            sweep(d, PENDING, None, &self.current)?;
        }
        Ok(())
    }
}

/// The encrypted partition under a device, whatever there is in between (LVM, for example).
fn under(sys: &Path, name: &str) -> Option<String> {
    let dir = sys.join(name);
    let below: Vec<String> =
        fs::read_dir(dir.join("slaves")).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let uuid = fs::read_to_string(dir.join("dm/uuid")).unwrap_or_default();
    if uuid.starts_with("CRYPT-") {
        // Older formats have no place to tell the keys apart.
        return below.first().filter(|_| uuid.starts_with("CRYPT-LUKS2-")).map(|n| format!("/dev/{n}"));
    }
    below.iter().find_map(|n| under(sys, n))
}

/// Device of what is mounted in a folder.
pub fn mounted(at: &str) -> Option<String> {
    let table = fs::read_to_string("/proc/self/mountinfo").ok()?;
    let line = table.lines().rev().find(|l| l.split(' ').nth(4) == Some(at))?;
    line.split_once(" - ")?.1.split(' ').nth(1).map(str::to_owned)
}

fn kernel_name(device: &str) -> Option<String> {
    Some(fs::canonicalize(device).ok()?.file_name()?.to_string_lossy().into_owned())
}

/// The encrypted partition of the system; None if it is not encrypted.
pub fn system() -> Option<String> {
    under(Path::new("/sys/class/block"), &kernel_name(&mounted("/")?)?)
}

/// Whether what is written in the disk of the system can only be read with a key.
pub fn encrypted() -> bool {
    fn any(sys: &Path, name: &str) -> bool {
        let dir = sys.join(name);
        fs::read_to_string(dir.join("dm/uuid")).is_ok_and(|u| u.starts_with("CRYPT-"))
            || fs::read_dir(dir.join("slaves"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| any(sys, &e.file_name().to_string_lossy()))
    }
    mounted("/").and_then(|d| kernel_name(&d)).is_some_and(|n| any(Path::new("/sys/class/block"), &n))
}

/// The one of the system and those that open next to it with a password (the folder of the users, for example).
pub fn volumes() -> Vec<String> {
    let Some(first) = system() else { return vec![] };
    let mut all = vec![first];
    let table = fs::read_to_string("/etc/crypttab").unwrap_or_default();
    for source in typed(&table) {
        let found = kernel_name(&source).map(|n| format!("/dev/{n}"));
        if let Some(d) = found.filter(|d| !all.contains(d) && run(&["isLuks", "--type", "luks2", d], "", None).is_ok()) {
            all.push(d);
        }
    }
    all
}

/// The devices of `crypttab` whose key is typed.
fn typed(crypttab: &str) -> Vec<String> {
    let lines = crypttab.lines().map(str::trim).filter(|l| !l.starts_with('#'));
    let device = |l: &str| {
        let mut f = l.split_whitespace().skip(1);
        let source = f.next()?;
        if !matches!(f.next(), None | Some("none" | "-")) {
            return None;
        }
        Some(source.strip_prefix("UUID=").map_or(source.to_owned(), |id| format!("/dev/disk/by-uuid/{}", id.trim_matches('"'))))
    };
    lines.filter_map(device).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Disk(PathBuf);

    impl Disk {
        /// None where there is no cryptsetup, as in a clean build.
        fn new(name: &str, password: &str) -> Option<Self> {
            let path = std::env::temp_dir().join(format!("liminal-luks-{name}-{}", std::process::id()));
            fs::File::create(&path).and_then(|f| f.set_len(20 << 20)).unwrap();
            let d = Disk(path);
            let format =
                ["luksFormat", "--type", "luks2", "--batch-mode", "--pbkdf", "pbkdf2", "--pbkdf-force-iterations", "1000"];
            let path = d.path();
            let args = [&format[..], &["--key-file", "-", &path]].concat();
            match run(&args, password, None) {
                Ok(_) => Some(d),
                Err(e) => {
                    eprintln!("sin probar: {e}");
                    None
                }
            }
        }
        fn path(&self) -> String {
            self.0.to_string_lossy().into_owned()
        }
        fn opens(&self, key: &str) -> bool {
            slot_of(&self.path(), key).unwrap().is_some()
        }
    }

    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn recovery_keys() {
        let (a, b) = (recovery_key().unwrap(), recovery_key().unwrap());
        assert!(a.len() == 71 && a != b && a.split('-').count() == 8, "{a}");
        assert!(a.split('-').all(|g| g.len() == 8 && g.bytes().all(|b| LETTERS.contains(&b))));
        assert_eq!(tidy(&format!(" {} ", a.to_uppercase().replace('-', " "))), a);
        assert_eq!(tidy("Una Clave-Normal "), "Una Clave-Normal ");
    }

    #[test]
    fn rules() {
        assert!(refuse("ocho o más").is_none());
        assert!(refuse("corta").is_some() && refuse("con\nsalto de línea").is_some());
    }

    #[test]
    fn changing_the_password() {
        let Some(d) = Disk::new("cambio", "la primera ñ $'") else { return };
        let other = Disk::new("otro", "la primera ñ $'").unwrap();
        let alien = Disk::new("ajeno", "no tiene que ver").unwrap();
        let all = [d.path(), other.path(), alien.path()];
        let recovery = recovery_key().unwrap();
        enrol(&d.path(), "la primera ñ $'", &recovery).unwrap();
        assert!(Header::read(&d.path()).unwrap().recovery().is_some_and(|t| t > 0));
        assert_eq!(change_password(&all, "no es esta", "la segunda").unwrap_err(), WRONG);
        assert!(change_password(&all, "la primera ñ $'", "la primera ñ $'").is_err());
        assert!(d.opens("la primera ñ $'"));
        assert_eq!(change_password(&all, "la primera ñ $'", "la segunda"), Ok(0));
        assert!(d.opens("la segunda") && other.opens("la segunda") && alien.opens("no tiene que ver"));
        assert!(!d.opens("la primera ñ $'") && !other.opens("la primera ñ $'") && d.opens(&recovery));
        // Forgotten: with the recovery key, even badly written.
        assert_eq!(change_password(&all[..1], &recovery.to_uppercase().replace('-', ""), "la tercera"), Ok(0));
        assert!(d.opens("la tercera") && !d.opens("la segunda") && d.opens(&recovery));
        // Cut after adding the new one and before removing the old one.
        add(&d.path(), "la tercera", "la cuarta", false).unwrap();
        assert_eq!(change_password(&all[..1], "la tercera", "la cuarta"), Ok(0));
        assert!(d.opens("la cuarta") && !d.opens("la tercera"));
    }

    #[test]
    fn a_new_recovery_key() {
        let Some(d) = Disk::new("nueva", "una contraseña") else { return };
        let all = [d.path()];
        assert_eq!(Recovery::begin(&all, "otra cosa").err().as_deref(), Some(WRONG));
        let first = Recovery::begin(&all, "una contraseña").unwrap();
        assert!(Header::read(&d.path()).unwrap().recovery().is_none());
        first.keep().unwrap();
        // Cancelled: the previous one goes on.
        let second = Recovery::begin(&all, "una contraseña").unwrap();
        assert!(d.opens(&first.key) && d.opens(&second.key));
        second.forget().unwrap();
        assert!(d.opens(&first.key) && !d.opens(&second.key));
        // Cut before confirming: the next one sweeps it away.
        let cut = Recovery::begin(&all, "una contraseña").unwrap();
        let third = Recovery::begin(&all, &first.key).unwrap();
        third.keep().unwrap();
        assert!(d.opens(&third.key) && !d.opens(&first.key) && !d.opens(&cut.key) && d.opens("una contraseña"));
        let h = Header::read(&d.path()).unwrap();
        assert_eq!((h.slots.len(), h.tokens.len(), h.password_count()), (2, 1, 1));
    }

    #[test]
    fn the_last_key_is_never_removed() {
        let Some(d) = Disk::new("ultima", "una contraseña") else { return };
        assert!(remove(&d.path(), "0", "una contraseña").is_err());
        assert!(remove(&d.path(), "0", "otra cosa").is_err());
        assert!(d.opens("una contraseña"));
        add(&d.path(), "una contraseña", "otra cosa", false).unwrap();
        remove(&d.path(), "0", "otra cosa").unwrap();
        assert!(d.opens("otra cosa") && !d.opens("una contraseña"));
    }

    /// Runs `f` as if everything stopped after `steps` orders to cryptsetup. Returns whether it reached the end.
    fn cut<T>(steps: usize, f: impl FnOnce() -> Res<T>) -> bool {
        FUEL.set(steps);
        let ended = f().is_ok();
        FUEL.set(usize::MAX);
        ended
    }

    #[test]
    fn cut_at_any_moment() {
        // It takes a while: once is enough, among the programs that include this file.
        if !module_path!().starts_with("liminal_admin") {
            return;
        }
        let Some(d) = Disk::new("corte", "la de siempre") else { return };
        let other = Disk::new("corte-2", "la de siempre").unwrap();
        let all = [d.path(), other.path()];
        let first = Recovery::begin(&all, "la de siempre").unwrap();
        first.keep().unwrap();
        let start = [&d, &other].map(|d| fs::read(&d.0).unwrap());
        let mut cuts = 0;
        for steps in 0.. {
            [&d, &other].iter().zip(&start).for_each(|(d, b)| fs::write(&d.0, b).unwrap());
            let ended = cut(steps, || change_password(&all, "la de siempre", "la nueva"));
            for d in [&d, &other] {
                assert!(d.opens(&first.key) && (d.opens("la de siempre") || d.opens("la nueva")), "contraseña, paso {steps}");
            }
            if ended {
                break;
            }
            cuts += 1;
            // Asking again ends it.
            if d.opens("la de siempre") {
                change_password(&all, "la de siempre", "la nueva").unwrap();
            }
            for d in [&d, &other] {
                assert!(d.opens("la nueva") && !d.opens("la de siempre"), "repetir, paso {steps}");
            }
        }
        for steps in 0.. {
            [&d, &other].iter().zip(&start).for_each(|(d, b)| fs::write(&d.0, b).unwrap());
            let mut key = String::new();
            let ended = cut(steps, || {
                let new = Recovery::begin(&all, "la de siempre")?;
                key.clone_from(&new.key);
                new.keep()
            });
            for d in [&d, &other] {
                assert!(d.opens("la de siempre") && (d.opens(&first.key) || d.opens(&key)), "recuperación, paso {steps}");
            }
            if ended {
                break;
            }
            cuts += 1;
            Recovery::begin(&all, "la de siempre").unwrap().keep().unwrap();
            assert!(!d.opens(&first.key) && Header::read(&d.path()).unwrap().tokens.len() == 1, "repetir, paso {steps}");
        }
        assert!(cuts > 40, "{cuts}");
    }

    #[test]
    fn where_the_encryption_is() {
        let sys = std::env::temp_dir().join(format!("liminal-sys-{}", std::process::id()));
        for (name, uuid, below) in
            [("dm-1", "LVM-abc", "dm-0"), ("dm-0", "CRYPT-LUKS2-abc", "vda2"), ("dm-2", "CRYPT-LUKS1-x", "vdb1")]
        {
            fs::create_dir_all(sys.join(name).join("slaves").join(below)).unwrap();
            fs::create_dir_all(sys.join(name).join("dm")).unwrap();
            fs::write(sys.join(name).join("dm/uuid"), uuid).unwrap();
        }
        fs::create_dir_all(sys.join("vda2")).unwrap();
        assert_eq!(under(&sys, "dm-1").as_deref(), Some("/dev/vda2"));
        assert_eq!(under(&sys, "dm-0").as_deref(), Some("/dev/vda2"));
        assert_eq!((under(&sys, "dm-2"), under(&sys, "vda2")), (None, None));
        fs::remove_dir_all(&sys).unwrap();
        let table = "# nada\nliminal-home UUID=ab-1 none luks,discard\nswap /dev/sda3 /dev/urandom swap\nx UUID=c\n";
        assert_eq!(typed(table), ["/dev/disk/by-uuid/ab-1", "/dev/disk/by-uuid/c"]);
    }
}
