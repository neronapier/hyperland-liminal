//! Trash can, as https://specifications.freedesktop.org/trash-spec/ says: one in the home folder and
//! one more on each disk, so that throwing something away never copies it.
use super::{disk, uri};
use crate::util::*;
use std::{
    fs,
    io::{self, Write},
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

/// Something in a trash can.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Where it is now: `…/files/nombre`.
    pub file: PathBuf,
    /// Where it was. None if its record is missing or damaged.
    pub from: Option<PathBuf>,
    /// `2026-12-22T18:46:00`, local time.
    pub date: String,
}

impl Item {
    fn info(&self) -> PathBuf {
        info_of(&self.file)
    }
}

fn info_of(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(".trashinfo");
    file.parent().and_then(Path::parent).unwrap_or(Path::new("/")).join("info").join(name)
}

pub fn home_can() -> PathBuf {
    data().join("Trash")
}

/// Cans of a disk, best one first.
fn cans_of(top: &Path) -> [PathBuf; 2] {
    let uid = disk::uid();
    [top.join(".Trash").join(uid.to_string()), top.join(format!(".Trash-{uid}"))]
}

/// A can that others could have prepared to read our files is not used.
fn is_safe(can: &Path) -> bool {
    let shared = can.parent().filter(|p| p.file_name().is_some_and(|n| n == ".Trash"));
    let sticky = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0);
    shared.is_none_or(sticky) && fs::symlink_metadata(can).is_ok_and(|m| m.is_dir() && m.uid() == disk::uid())
}

/// The can for `p`, created if needed, and the folder its addresses are relative to.
fn can_for(p: &Path) -> io::Result<(PathBuf, Option<PathBuf>)> {
    if super::remote::is_remote(p) {
        let place = if super::remote::is_phone(p) { "los móviles" } else { "los servidores" };
        return Err(io::Error::other(format!("{place} no tienen papelera")));
    }
    let dev = fs::symlink_metadata(p.parent().unwrap_or(p))?.dev();
    let home = home_can();
    let ready = |can: &Path| disk::private_dir(&can.join("files")).and_then(|()| disk::private_dir(&can.join("info")));
    if ready(&home).is_ok() && fs::metadata(home.join("files"))?.dev() == dev {
        return Ok((home, None));
    }
    let top = disk::mount_point(p);
    let [shared, own] = cans_of(&top);
    let sticky = shared.parent().and_then(|d| fs::symlink_metadata(d).ok());
    if sticky.is_some_and(|m| m.is_dir() && m.mode() & 0o1000 != 0) && ready(&shared).is_ok() && is_safe(&shared) {
        return Ok((shared, Some(top)));
    }
    ready(&own)?;
    if !is_safe(&own) {
        return Err(io::Error::from_raw_os_error(libc::EACCES));
    }
    // FAT can't keep permissions, and then there is nothing to set.
    let _ = fs::set_permissions(&own, fs::Permissions::from_mode(0o700));
    Ok((own, Some(top)))
}

/// Throws something away. It is a rename: either it works at once or nothing changes.
pub fn put(p: &Path) -> io::Result<Item> {
    let name = p.file_name().ok_or_else(|| io::Error::from_raw_os_error(libc::EBUSY))?;
    fs::symlink_metadata(p)?;
    let real = fs::canonicalize(p.parent().unwrap_or(p))?.join(name);
    let (can, top) = can_for(&real)?;
    let path = top.as_ref().and_then(|t| real.strip_prefix(t).ok()).unwrap_or(&real);
    let date = now("%Y-%m-%dT%H:%M:%S");
    let record = format!("[Trash Info]\nPath={}\nDeletionDate={date}\n", uri::encode(path.as_os_str().as_bytes()));
    let dir = fs::symlink_metadata(&real)?.is_dir();
    let (stem, ext) = disk::split(name, dir);
    for n in 1u32.. {
        let suffix = if n == 1 { String::new() } else { format!(".{n}") };
        let mut room = 255usize.saturating_sub(".trashinfo".len() + suffix.len() + ext.len()).min(stem.len());
        while room > 0 && room < stem.len() && stem[room] & 0xC0 == 0x80 {
            room -= 1;
        }
        let new = std::ffi::OsString::from_vec([&stem[..room], suffix.as_bytes(), ext].concat());
        let file = can.join("files").join(new);
        let info = info_of(&file);
        // Creating the record is what reserves the name.
        let mut f = match fs::OpenOptions::new().write(true).create_new(true).open(&info) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let done = f.write_all(record.as_bytes()).and_then(|()| disk::rename_new(&real, &file));
        match done {
            Ok(()) => return Ok(Item { file, from: Some(real), date }),
            Err(e) => {
                let _ = fs::remove_file(&info);
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(e);
                }
            }
        }
    }
    unreachable!("los números no se acaban")
}

fn cans() -> Vec<(PathBuf, Option<PathBuf>)> {
    let mut v = vec![(home_can(), None)];
    for m in disk::mounts() {
        for can in cans_of(&m) {
            if !v.iter().any(|(c, _)| *c == can) && is_safe(&can) {
                v.push((can, Some(m.clone())));
            }
        }
    }
    v
}

/// Folders to watch to know when the contents change.
pub fn folders() -> Vec<PathBuf> {
    cans().into_iter().map(|(c, _)| c.join("files")).filter(|d| d.is_dir()).collect()
}

/// Whether there is something in it. The disk of one of the cans may be a network one that no longer answers, and then
/// it does not count: the window is waiting for this.
pub fn is_full() -> bool {
    let any = || cans().iter().any(|(c, _)| fs::read_dir(c.join("files")).is_ok_and(|mut d| d.next().is_some()));
    disk::soon(std::time::Duration::from_millis(500), any).unwrap_or(false)
}

pub fn list() -> Vec<Item> {
    let mut v = vec![];
    for (can, top) in cans() {
        for e in fs::read_dir(can.join("files")).into_iter().flatten().flatten() {
            v.push(read(e.path(), top.as_deref()));
        }
    }
    v
}

fn read(file: PathBuf, top: Option<&Path>) -> Item {
    let text = fs::read_to_string(info_of(&file)).unwrap_or_default();
    let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('='));
    let from = field("Path").map(|p| PathBuf::from(std::ffi::OsString::from_vec(uri::decode(p))));
    let from = from.map(|p| top.unwrap_or(Path::new("/")).join(p)).map(|p| uri::clean(&p));
    let date = field("DeletionDate").unwrap_or_default().to_owned();
    // An address that leaves its disk is not to be trusted.
    Item { file, from: from.filter(|f| top.is_none_or(|t| f.starts_with(t))), date }
}

/// The item kept in `file`, only if it is directly in one of the cans.
pub fn item(file: &Path) -> Option<Item> {
    let dir = file.parent()?;
    let (_, top) = cans().into_iter().find(|(c, _)| c.join("files") == dir)?;
    disk::exists(file).then(|| read(file.into(), top.as_deref()))
}

/// Whether it is in a can, at any depth.
pub fn holds(p: &Path) -> bool {
    cans().iter().any(|(c, _)| p.starts_with(c.join("files")))
}

/// Forgets the record of something that is no longer in the can.
pub fn forget(item: &Item) {
    if !disk::exists(&item.file) {
        let _ = fs::remove_file(item.info());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `/tmp` and the home folder may be on the same disk or not: both ways must work.
    #[test]
    fn put_list_and_forget() {
        let d = super::super::tests::dir("papelera");
        let odd = std::ffi::OsString::from_vec(b"raro \xff\n'%41.tar.gz".to_vec());
        let mut items = vec![];
        for _ in 0..2 {
            fs::write(d.join(&odd), "x").unwrap();
            items.push(put(&d.join(&odd)).unwrap());
        }
        assert!(!disk::exists(&d.join(&odd)) && items[0].file != items[1].file);
        let all = list();
        for i in &items {
            assert!(all.contains(i), "{i:?}");
            assert_eq!(i.from.as_deref(), Some(&*fs::canonicalize(&d).unwrap().join(&odd)));
            assert_eq!(item(&i.file).as_ref(), Some(i));
            assert!(holds(&i.file) && i.info().exists());
            fs::remove_file(&i.file).unwrap();
            forget(i);
            assert!(!i.info().exists());
        }
        // A link goes away itself, not what it leads to.
        fs::write(d.join("meta"), "x").unwrap();
        std::os::unix::fs::symlink("meta", d.join("enlace")).unwrap();
        let i = put(&d.join("enlace")).unwrap();
        assert!(i.file.is_symlink() && d.join("meta").exists());
        fs::remove_file(&i.file).unwrap();
        forget(&i);
        // The longest name still fits.
        let long = d.join("ñ".repeat(127));
        fs::create_dir(&long).unwrap();
        let i = put(&long).unwrap();
        assert_eq!(i.from.as_ref().and_then(|p| p.file_name()), long.file_name());
        fs::remove_dir(&i.file).unwrap();
        forget(&i);
        assert!(put(&d.join("nada")).is_err());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_record_can_not_point_outside_its_disk() {
        let d = super::super::tests::dir("registro");
        fs::create_dir_all(d.join("info")).unwrap();
        fs::write(d.join("info/a.trashinfo"), "[Trash Info]\nPath=../../etc/passwd\nDeletionDate=x\n").unwrap();
        assert_eq!(read(d.join("files/a"), Some(&d)).from, None);
        assert_eq!(read(d.join("files/b"), Some(&d)).from, None);
        fs::remove_dir_all(d).unwrap();
    }
}
