//! What the operations need from the system: errors in plain words, mounts and safe renames.
use crate::util::Res;
use std::{
    ffi::{CString, OsStr, OsString},
    fs, io,
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{DirBuilderExt, MetadataExt},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub fn why(e: &io::Error) -> String {
    let text = match e.raw_os_error() {
        Some(libc::EACCES | libc::EPERM) => "no tienes permiso",
        Some(libc::ENOENT) => "no existe",
        Some(libc::ENOSPC | libc::EDQUOT) => "no queda espacio en el disco",
        Some(libc::EROFS) => "el disco es de solo lectura",
        Some(libc::EBUSY | libc::ETXTBSY) => "está en uso",
        Some(libc::EFBIG) => "este disco no admite archivos tan grandes",
        Some(libc::ENAMETOOLONG) => "el nombre es demasiado largo",
        Some(libc::EINVAL | libc::EILSEQ) => "este disco no admite ese nombre o ese tipo de archivo",
        Some(libc::EOPNOTSUPP) => "este disco no admite ese tipo de archivo",
        Some(libc::EIO) => "el disco falla al leer o escribir",
        Some(libc::ENODEV | libc::ENXIO | libc::ENOMEDIUM) => "el disco ya no está conectado",
        Some(libc::ENOTEMPTY | libc::EEXIST) => "ya existe",
        Some(libc::ELOOP) => "es un enlace que no lleva a ninguna parte",
        Some(libc::ENOTDIR) => "no es una carpeta",
        _ => return e.to_string(),
    };
    text.into()
}

pub fn about(p: &Path, e: &io::Error) -> String {
    format!("«{}»: {}", super::uri::name(p), super::remote::why(p, e))
}

pub fn c(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))
}

pub fn exists(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok()
}

/// Renames without ever replacing something: that fails with `AlreadyExists`.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (c(from)?, c(to)?);
    // SAFETY: both strings end in zero and outlive the call.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    // Some file systems (network, FUSE) don't know that flag.
    if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)) {
        return Err(e);
    }
    if exists(to) {
        return Err(io::Error::from_raw_os_error(libc::EEXIST));
    }
    fs::rename(from, to)
}

/// Which disk it is in. All servers and phones share one, so the name of the mount tells them apart.
pub fn volume(p: &Path) -> io::Result<(u64, Option<OsString>)> {
    Ok((fs::symlink_metadata(p)?.dev(), super::remote::mount_name(p)))
}

pub fn is_cross_device(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::EXDEV)
}

/// Longest name that Linux file systems accept, in bytes.
const NAME_MAX: usize = 255;

/// Cuts a name to `max` bytes without breaking a letter.
fn cut(name: &[u8], max: usize) -> &[u8] {
    if name.len() <= max {
        return name;
    }
    let mut end = max;
    while end > 0 && name[end] & 0xC0 == 0x80 {
        end -= 1;
    }
    &name[..end]
}

/// (name, extension with its dot). Knows `.tar.gz`; hidden files and folders have no extension.
pub fn split(name: &OsStr, dir: bool) -> (&[u8], &[u8]) {
    let b = name.as_bytes();
    let dot = b.iter().rposition(|&c| c == b'.').filter(|&i| i > 0 && !dir && b.len() - i <= 12);
    let Some(mut dot) = dot else { return (b, b"") };
    if let Some(i) = b[..dot].iter().rposition(|&c| c == b'.')
        && i > 0
        && b[i..dot].eq_ignore_ascii_case(b".tar")
    {
        dot = i;
    }
    b.split_at(dot)
}

/// First free name: `foto (2).jpg`. With `mark`, `foto (copia).jpg`, `foto (copia 2).jpg`.
pub fn free_name(wanted: &Path, dir: bool, mark: &str) -> PathBuf {
    if !exists(wanted) {
        return wanted.into();
    }
    let parent = wanted.parent().unwrap_or(Path::new("/"));
    let (stem, ext) = split(wanted.file_name().unwrap_or_default(), dir);
    let stem = without_number(stem, mark);
    let numbers = std::iter::once(None).chain((2u64..).map(Some));
    for n in numbers {
        let suffix = match (mark, n) {
            ("", None) => continue,
            ("", Some(n)) => format!(" ({n})"),
            (m, None) => format!(" ({m})"),
            (m, Some(n)) => format!(" ({m} {n})"),
        };
        let room = NAME_MAX.saturating_sub(suffix.len() + ext.len());
        let name = [cut(stem, room), suffix.as_bytes(), ext].concat();
        let path = parent.join(OsString::from_vec(name));
        if !exists(&path) {
            return path;
        }
    }
    unreachable!("los números no se acaban")
}

/// `foto (2)` → `foto`, so copies of copies don't pile up parentheses.
fn without_number<'a>(stem: &'a [u8], mark: &str) -> &'a [u8] {
    let inner = stem.strip_suffix(b")").and_then(|s| Some((s, s.windows(2).rposition(|w| w == b" (")?)));
    let Some((s, open)) = inner.filter(|i| i.1 > 0) else { return stem };
    let digits = |b: &[u8]| !b.is_empty() && b.len() < 4 && b.iter().all(u8::is_ascii_digit);
    let text = &s[open + 2..];
    let ours = match text.strip_prefix(mark.as_bytes()) {
        Some(rest) if !mark.is_empty() => rest.is_empty() || rest.strip_prefix(b" ").is_some_and(digits),
        _ => mark.is_empty() && digits(text),
    };
    if ours { &s[..open] } else { stem }
}

/// Name of what is not finished. It says which process writes it, so the leftovers of one that died
/// can be told apart.
pub fn temporary(dir: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let p = dir.join(format!(".liminal-{}-{n}.part", std::process::id()));
        if !exists(&p) {
            return p;
        }
    }
}

/// Whether it is a [`temporary`] of a process that still runs.
pub fn is_busy_temporary(name: &OsStr) -> bool {
    let pid = |n: &str| Some(n.strip_prefix(".liminal-")?.strip_suffix(".part")?.split_once('-')?.0.parse::<u32>().ok());
    name.to_str().and_then(pid).flatten().is_some_and(|p| Path::new("/proc").join(p.to_string()).exists())
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

pub fn space(p: &Path) -> Option<Space> {
    let p = c(p).ok()?;
    // SAFETY: an all-zero statvfs is valid, and the call only writes to it.
    let s = unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(p.as_ptr(), &mut s) != 0 {
            return None;
        }
        s
    };
    Some(Space { free: s.f_bavail * s.f_frsize, total: s.f_blocks * s.f_frsize })
}

/// Waits until everything written to the disk of `p` is really there. Reports writes that failed late.
pub fn flush(p: &Path) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let f = fs::File::open(p)?;
    // SAFETY: the descriptor is open.
    if unsafe { libc::syncfs(f.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn writable(p: &Path) -> bool {
    // SAFETY: the string ends in zero and outlives the call.
    c(p).is_ok_and(|p| unsafe { libc::faccessat(libc::AT_FDCWD, p.as_ptr(), libc::W_OK, libc::AT_EACCESS) == 0 })
}

pub fn uid() -> u32 {
    // SAFETY: it can't fail.
    unsafe { libc::geteuid() }
}

/// Folder only for this user.
pub fn private_dir(p: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(p)
}

/// Every mount point.
pub fn mounts() -> Vec<PathBuf> {
    let data = fs::read("/proc/self/mountinfo").unwrap_or_default();
    data.split(|&b| b == b'\n').filter_map(mount).collect()
}

/// Those that are not disks of this computer: reading them could take minutes, or never end.
pub fn far_mounts() -> std::collections::HashSet<PathBuf> {
    const FAR: [&[u8]; 9] = [b"nfs", b"nfs4", b"cifs", b"smb3", b"9p", b"ceph", b"afs", b"autofs", b"davfs"];
    let data = fs::read("/proc/self/mountinfo").unwrap_or_default();
    let far = |l: &&[u8]| {
        let kind = l.windows(3).position(|w| w == b" - ").and_then(|at| l[at + 3..].split(|&b| b == b' ').next());
        kind.is_some_and(|k| k.starts_with(b"fuse") || FAR.contains(&k))
    };
    data.split(|&b| b == b'\n').filter(far).filter_map(mount).collect()
}

/// `36 35 98:0 /raíz /punto\040de\040montaje opciones… - tipo origen opciones`
fn mount(line: &[u8]) -> Option<PathBuf> {
    line.split(|&b| b == b' ').nth(4).map(|w| OsString::from_vec(unescape(w)).into())
}

/// `\040` is a space.
fn unescape(w: &[u8]) -> Vec<u8> {
    let (mut out, mut i) = (vec![], 0);
    while i < w.len() {
        let octal = w.get(i + 1..i + 4).filter(|o| w[i] == b'\\' && o.iter().all(|c| (b'0'..=b'7').contains(c)));
        out.push(octal.map_or(w[i], |o| o.iter().fold(0u8, |n, c| n.wrapping_mul(8).wrapping_add(c - b'0'))));
        i += if octal.is_some() { 4 } else { 1 };
    }
    out
}

/// Mount point that holds `p`. Its last component is not followed if it is a link.
pub fn mount_point(p: &Path) -> PathBuf {
    let real = match (p.parent(), p.file_name()) {
        (Some(d), Some(n)) => fs::canonicalize(d).unwrap_or_else(|_| d.into()).join(n),
        _ => p.into(),
    };
    let holds = mounts().into_iter().filter(|m| real.starts_with(m));
    holds.max_by_key(|m| m.as_os_str().len()).unwrap_or_else(|| "/".into())
}

/// What must not be deleted. In the tests it is not the real one: if they failed, nothing would be lost.
pub fn home() -> PathBuf {
    if cfg!(test) { std::env::temp_dir().join(format!("liminal-files-{}/home", std::process::id())) } else { crate::util::home() }
}

/// Things that must never be moved nor deleted, even if someone asks for it.
pub struct Guard {
    home: PathBuf,
    mounts: Vec<PathBuf>,
}

impl Guard {
    pub fn new() -> Self {
        let home = fs::canonicalize(home()).unwrap_or_default();
        Self { home, mounts: mounts() }
    }

    pub fn check(&self, p: &Path) -> Res {
        if fs::symlink_metadata(p).is_ok_and(|m| !m.is_dir()) {
            return Ok(());
        }
        let real = fs::canonicalize(p).unwrap_or_else(|_| p.into());
        if self.home.starts_with(&real) {
            return Err(format!("«{}»: es una carpeta necesaria para el sistema", super::uri::name(p)));
        }
        if let Some(m) = self.mounts.iter().find(|m| m.starts_with(&real)) {
            let (name, disk) = (super::uri::name(p), super::uri::name(m));
            return Err(format!("{name}: contiene un disco en uso («{disk}»); expúlsalo primero"));
        }
        Ok(())
    }
}

/// Whether `p` is `dir` or is inside it, whatever links there are on the way.
pub fn inside(p: &Path, dir: &Path) -> bool {
    let id = |p: &Path| fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    let (Ok(real), Some(target)) = (fs::canonicalize(p), id(dir)) else { return false };
    real.ancestors().any(|a| id(a) == Some(target))
}

/// Errors of a name typed by the user.
pub fn check_name(name: &str) -> Res<&OsStr> {
    match name {
        "" => Err("escribe un nombre".into()),
        "." | ".." => Err(format!("«{name}» no se puede usar como nombre")),
        _ if name.contains('/') => Err("el nombre no puede llevar «/»".into()),
        _ if name.contains('\0') => Err("el nombre lleva un carácter no válido".into()),
        _ if name.len() > NAME_MAX => Err("el nombre es demasiado largo".into()),
        _ => Ok(OsStr::new(name)),
    }
}

/// A network disk that no longer answers holds whoever looks at it. It is looked at apart, and after a while it is left
/// there.
pub fn soon<T: Send + 'static>(limit: std::time::Duration, look: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (say, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || say.send(look()));
    hear.recv_timeout(limit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dead_disk_does_not_hold_it() {
        assert_eq!(soon(std::time::Duration::from_secs(5), || 3), Some(3));
        let since = std::time::Instant::now();
        assert_eq!(soon(std::time::Duration::from_millis(50), || std::thread::sleep(std::time::Duration::from_secs(20))), None);
        assert!(since.elapsed() < std::time::Duration::from_secs(4));
    }

    #[test]
    fn names_of_copies() {
        let d = super::super::tests::dir("nombres");
        let free = |n: &str, dir, mark| free_name(&d.join(n), dir, mark).file_name().unwrap().to_str().unwrap().to_owned();
        assert_eq!(free("a.txt", false, ""), "a.txt");
        for n in ["a.txt", "b.tar.gz", ".oculto", "c (2)", "x.y", "año (copia).txt", "Informe (2026).txt"] {
            fs::write(d.join(n), "").unwrap();
        }
        assert_eq!(free("a.txt", false, ""), "a (2).txt");
        assert_eq!(free("a.txt", false, "copia"), "a (copia).txt");
        assert_eq!(free("b.tar.gz", false, ""), "b (2).tar.gz");
        assert_eq!(free(".oculto", false, ""), ".oculto (2)");
        assert_eq!(free("c (2)", true, ""), "c (3)");
        assert_eq!(free("x.y", true, ""), "x.y (2)");
        assert_eq!(free("año (copia).txt", false, "copia"), "año (copia 2).txt");
        assert_eq!(free("Informe (2026).txt", false, ""), "Informe (2026) (2).txt");
        let long = "ñ".repeat(125) + ".txt";
        fs::write(d.join(&long), "").unwrap();
        let cut = free(&long, false, "copia");
        assert!(cut.len() <= 255 && cut.ends_with("ñ (copia).txt"), "{cut}");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn mount_lines() {
        let m = mount(br"36 35 98:0 / /run/media/a/Mi\040disco rw shared:1 - vfat /dev/sdb1 rw").unwrap();
        assert_eq!(m, Path::new("/run/media/a/Mi disco"));
        assert_eq!(mount_point(Path::new("/proc/self")), Path::new("/proc"));
    }

    #[test]
    fn what_is_never_touched() {
        let no = |p: &Path| Guard::new().check(p).err().unwrap_or_default();
        super::super::tests::dir("guardia");
        let home = home();
        assert!([Path::new("/"), &home, home.parent().unwrap()].iter().all(|p| no(p).contains("necesaria")));
        assert!(no(Path::new("/dev/shm")).contains("disco en uso"));
        assert_eq!(no(&std::env::temp_dir().join("nada")), "");
    }

    #[test]
    fn names_that_are_typed() {
        for bad in ["", ".", "..", "a/b", "a\0b", &"x".repeat(256)] {
            assert!(check_name(bad).is_err());
        }
        assert!(check_name("Año $HOME 'x'\n.txt").is_ok());
        assert!(is_busy_temporary(temporary(Path::new("/tmp")).file_name().unwrap()));
        assert!(!is_busy_temporary(OsStr::new(".liminal-4194999-0.part")));
    }
}
