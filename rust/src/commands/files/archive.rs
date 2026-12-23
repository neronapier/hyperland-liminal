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
        run(job, c, total, "")?;
        job.publish(temp, at, false)
    })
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
        run(job, c, total, password)?;
        let _ = fs::set_permissions(temp, std::os::unix::fs::PermissionsExt::from_mode(0o755));
        let failed = |e: std::io::Error| Stop::Failed(disk::about(file, &e));
        let inside: Vec<_> = fs::read_dir(temp).map_err(failed)?.flatten().collect();
        if let [one] = &inside[..] {
            let dir = one.file_type().is_ok_and(|t| t.is_dir());
            return job.publish(&one.path(), to.join(one.file_name()), dir);
        }
        if inside.is_empty() {
            return Err(Stop::Failed(format!("{}: está vacío", uri::name(file))));
        }
        let (stem, _) = disk::split(file.file_name().unwrap_or_default(), false);
        job.publish(temp, to.join(OsStr::from_bytes(stem)), true)
    })
}

/// Runs the tool until it ends, looking at how much it has read. The password is only given if it asks.
fn run(job: &mut Job, mut c: Command, total: u64, password: &str) -> R {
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
    let err = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut text = vec![];
        if let Some(mut e) = err {
            let _ = e.by_ref().take(1 << 20).read_to_end(&mut text);
            let _ = std::io::copy(&mut e, &mut std::io::sink());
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
        let want = job.control().is_paused();
        if want != paused {
            signal(child.id() as i32, if want { libc::SIGSTOP } else { libc::SIGCONT });
            paused = want;
        }
        let read = fs::read_to_string(&io).unwrap_or_default();
        let read = read.lines().find_map(|l| l.strip_prefix("rchar: ")?.parse().ok()).unwrap_or(0);
        job.set_progress(read, total);
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = reader.join().unwrap_or_default();
    if status.success() {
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
    last.filter(|l| !l.is_empty()).unwrap_or("no se pudo terminar").to_owned()
}
