//! Compressing and extracting with `bsdtar`, which pacman already needs. It reads and writes zip, 7z and
//! every kind of tar, and also reads rar.
use super::{
    disk, mime,
    ops::{self, Job, R, Stop},
    uri,
};
use crate::util::*;
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::Read,
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

pub const TOOL: &str = "bsdtar";

/// Extensions the window offers for a new archive.
pub const FORMATS: [&str; 5] = ["zip", "7z", "tar.gz", "tar.xz", "tar.zst"];

/// Whether it is an archive that can be opened, not just one compressed file.
pub fn is_archive(name: &str, t: &str) -> bool {
    let low = name.to_lowercase();
    let office = ["office", "opendocument", "epub", "java-archive"].iter().any(|w| t.contains(w));
    mime::kind(t) == "archive"
        && !office
        && (low.contains(".tar.")
            || [".zip", ".7z", ".rar", ".tar", ".tgz", ".tbz2", ".txz", ".tzst", ".cpio", ".iso"]
                .iter()
                .any(|e| low.ends_with(e)))
}

pub fn compress(job: &mut Job, files: &[PathBuf], to: &Path, name: &str, format: &str) -> R {
    if !FORMATS.contains(&format) {
        return Err(Stop::Failed(format!("formato desconocido: {format}")));
    }
    let full = format!("{name}.{format}");
    let at = to.join(disk::check_name(&full).map_err(Stop::Failed)?);
    let base = files.first().and_then(|f| f.parent()).ok_or_else(|| Stop::Failed("no hay nada que comprimir".into()))?;
    if files.iter().any(|f| f.parent() != Some(base)) {
        return Err(Stop::Failed("para comprimir varios archivos tienen que estar en la misma carpeta".into()));
    }
    job.phase("count");
    // These two write such a name without complaining, and later nobody can read it.
    if matches!(format, "zip" | "7z")
        && let Some(odd) = files.iter().find_map(|f| not_text(f))
    {
        let odd = uri::name(&odd);
        return Err(Stop::Failed(format!(
            "«{odd}» tiene letras que el formato {format} no admite: usa tar.zst o cambia el nombre"
        )));
    }
    let total = files.iter().map(|f| size(f, &mut 0)).sum();
    ops::with_temporary(to, |temp| {
        // The extension decides the format, and the temporary doesn't have it.
        let kind: &[&str] = match format {
            "zip" => &["--format=zip"],
            "7z" => &["--format=7zip"],
            "tar.gz" => &["--format=pax", "-z"],
            "tar.xz" => &["--format=pax", "-J"],
            _ => &["--format=pax", "--zstd"],
        };
        let mut c = Command::new(TOOL);
        c.args(["-c", "-f"]).arg(temp).args(kind).arg("-C").arg(base).arg("--");
        for n in files.iter().filter_map(|f| f.file_name()) {
            // `@name` would mean the contents of another archive.
            let mut arg = OsString::from(if n.as_bytes().starts_with(b"@") { "./" } else { "" });
            arg.push(n);
            c.arg(arg);
        }
        job.phase("work");
        run(job, c, &at, total, "", None)?;
        job.publish(temp, at, false)
    })
}

/// The first file whose name is not UTF-8.
fn not_text(p: &Path) -> Option<PathBuf> {
    if p.file_name().is_some_and(|n| n.to_str().is_none()) {
        return Some(p.into());
    }
    fs::symlink_metadata(p).ok().filter(|m| m.is_dir())?;
    fs::read_dir(p).ok()?.flatten().find_map(|e| not_text(&e.path()))
}

/// Whether it is a zip from an old program, with names in the letters of MS-DOS and not in UTF-8.
fn has_dos_names(file: &Path) -> bool {
    let mut magic = [0; 2];
    if fs::File::open(file).and_then(|mut f| f.read_exact(&mut magic)).is_err() || &magic != b"PK" {
        return false;
    }
    let mut c = Command::new(TOOL);
    c.arg("-tf").arg(file).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let Ok(out) = run_for(Duration::from_secs(20), &mut c) else { return false };
    escapes_high_byte(out.stdout.as_ref())
}

/// The list writes what is not text as `\244`, and the backslash as two.
fn escapes_high_byte(list: &[u8]) -> bool {
    let mut i = 0;
    while i + 1 < list.len() {
        match (list[i], list[i + 1]) {
            (b'\\', b'2' | b'3') => return true,
            (b'\\', _) => i += 2,
            _ => i += 1,
        }
    }
    false
}

/// Bytes and number of files.
pub fn size(p: &Path, files: &mut u64) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        return fs::read_dir(p).into_iter().flatten().flatten().map(|e| size(&e.path(), files)).sum();
    }
    *files += 1;
    if m.is_file() { m.len() } else { 0 }
}

/// Extracts in `to`. If the archive has several things at its root, they get their own folder.
pub fn extract(job: &mut Job, file: &Path, to: &Path, password: &str) -> R {
    let total = fs::metadata(file).map_err(|e| Stop::Failed(disk::about(file, &e)))?.len();
    job.phase("work");
    ops::with_temporary(to, |temp| {
        disk::private_dir(temp).map_err(|e| Stop::Failed(format!("no se puede extraer aquí: {}", disk::why(&e))))?;
        let mut c = Command::new(TOOL);
        // Without `-P`, it refuses absolute addresses, `..` and writing through links.
        c.args(["-x", "--no-same-owner", "-f"]).arg(file).arg("-C").arg(temp);
        if has_dos_names(file) {
            c.args(["--options", "hdrcharset=CP850"]);
        }
        run(job, c, file, total, password, Some(temp))?;
        let _ = fs::set_permissions(temp, std::os::unix::fs::PermissionsExt::from_mode(0o755));
        let failed = |e: std::io::Error| Stop::Failed(disk::about(file, &e));
        let inside: Vec<_> = fs::read_dir(temp).map_err(failed)?.flatten().collect();
        if let [one] = &inside[..] {
            let dir = one.file_type().is_ok_and(|t| t.is_dir());
            return job.publish(&one.path(), to.join(one.file_name()), dir);
        }
        if inside.is_empty() {
            return Err(Stop::Failed(format!("«{}»: está vacío", uri::name(file))));
        }
        let (stem, _) = disk::split(file.file_name().unwrap_or_default(), false);
        job.publish(temp, to.join(OsStr::from_bytes(stem)), true)
    })
}

const GIB: u64 = 1 << 30;

/// Why not to go on extracting: a small file can take up the whole disk. Almost nothing real shrinks 500 times.
fn too_much(read: u64, written: u64, space: Option<&disk::Space>) -> Option<&'static str> {
    if written > 4 * GIB && written / read.max(1) > 500 {
        return Some("ocupa muchísimo más de lo que aparenta: parece hecho para llenar el disco, y no se ha extraído");
    }
    // The system needs some room to work. What is small is let through, even if the disk was already like that.
    let spare = space.map_or(0, |s| (s.total / 20).min(GIB / 2));
    (written > spare && space.is_some_and(|s| s.free < spare)).then_some("no cabe: el disco se quedaría lleno")
}

/// Runs the tool until it ends, looking at how much it has read. The password is only given if it asks.
fn run(job: &mut Job, mut c: Command, file: &Path, total: u64, password: &str, into: Option<&Path>) -> R {
    let missing = |e| Stop::Failed(format!("{TOOL}: {e}"));
    // Without a terminal it reads the password from its input.
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).env("LC_ALL", "C.UTF-8");
    // SAFETY: setsid is safe between fork and exec.
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(missing)?;
    if let Some(mut i) = child.stdin.take() {
        let _ = std::io::Write::write_all(&mut i, format!("{password}\n").as_bytes());
    }
    let mut err = child.stderr.take();
    // If the password isn't good it asks again, ten thousand times.
    let asked = Arc::new(AtomicUsize::new(0));
    let most = if password.is_empty() { 0 } else { 1 };
    let count = asked.clone();
    let reader = std::thread::spawn(move || {
        let (mut text, mut part) = (vec![], [0; 4096]);
        while let Some(n) = err.as_mut().and_then(|e| e.read(&mut part).ok()).filter(|n| *n > 0) {
            if text.len() < 1 << 20 {
                text.extend(&part[..n]);
                count.store(String::from_utf8_lossy(&text).matches("Enter passphrase").count(), Relaxed);
            }
        }
        String::from_utf8_lossy(&text).into_owned()
    });
    let io = PathBuf::from(format!("/proc/{}/io", child.id()));
    let mut paused = false;
    let status = loop {
        if let Some(s) = child.try_wait().map_err(missing)? {
            break s;
        }
        if job.control().is_cancelled() {
            stop(&mut child);
            return Err(Stop::Cancelled);
        }
        if asked.load(Relaxed) > most {
            stop(&mut child);
            return Err(Stop::Failed(NEEDS_PASSWORD.into()));
        }
        let want = job.control().is_paused();
        if want != paused {
            signal(child.id() as i32, if want { libc::SIGSTOP } else { libc::SIGCONT });
            paused = want;
        }
        let read = fs::read_to_string(&io).unwrap_or_default();
        let bytes = |of: &str| read.lines().find_map(|l| l.strip_prefix(of)?.parse().ok()).unwrap_or(0);
        let (read, written) = (bytes("rchar: "), bytes("wchar: "));
        if let Some(why) = into.and_then(|d| too_much(total, written, disk::space(d).as_ref())) {
            stop(&mut child);
            return Err(Stop::Failed(format!("«{}»: {why}", uri::name(file))));
        }
        job.set_progress(read, total);
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = reader.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    // What has an impossible name is left out, but the rest is worth it.
    let known = ["unreadable filename", "cannot be converted", "Error exit delayed"];
    if text.contains(known[0]) && text.lines().all(|l| known.iter().any(|k| l.contains(k))) {
        job.skip(file, "algunos archivos de dentro tienen nombres ilegibles y no se han extraído");
        return Ok(());
    }
    Err(Stop::Failed(explain(&text)))
}

fn stop(child: &mut Child) {
    signal(child.id() as i32, libc::SIGCONT);
    let _ = child.kill();
    let _ = child.wait();
}

/// What the window looks for to ask for the password.
pub const NEEDS_PASSWORD: &str = "tiene contraseña";

fn explain(text: &str) -> String {
    let low = text.to_lowercase();
    let has = |w: &str| low.contains(w);
    if has("passphrase") || has("password") || has("encrypted") || has("encryption") {
        return NEEDS_PASSWORD.into();
    }
    if has("no space left") {
        return "no queda espacio en el disco".into();
    }
    if has("unrecognized archive") || has("truncated") || has("damaged") || has("crc") || has("corrupt") {
        return "el archivo está dañado o no es de un tipo conocido".into();
    }
    if has("permission denied") {
        return "no tienes permiso".into();
    }
    let last = text.lines().map(|l| l.trim_start_matches("bsdtar: ")).rfind(|l| !l.starts_with("Error exit"));
    match last.filter(|l| !l.is_empty()) {
        Some(detail) => format!("no se pudo terminar ({detail})"),
        None => "no se pudo terminar".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_would_fill_the_disk_is_stopped() {
        let space = |free| Some(disk::Space { free, total: 100 * GIB });
        let stops = |read, written, free| too_much(read, written, space(free).as_ref()).is_some();
        assert!(stops(GIB / 1024, 5 * GIB, 80 * GIB));
        assert!(!stops(GIB / 10, 20 * GIB, 60 * GIB), "a large one, but real");
        assert!(stops(GIB, 2 * GIB, GIB / 4));
        assert!(!stops(1024, 4096, GIB / 4), "something small, with the disk almost full");
    }
}
