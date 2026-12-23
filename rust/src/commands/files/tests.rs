//! Losing something of the user is the worst that can happen here: these tests are about that.
use super::{
    disk,
    ops::{Answer, Choice, Control, Job, Question, R, Step, Stop},
    trash,
};
use std::{
    fs,
    os::unix::{
        ffi::OsStringExt,
        fs::{MetadataExt, PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    sync::Once,
};

/// New empty folder. The trash can and the rest of the user's data are not the real ones.
pub fn dir(name: &str) -> PathBuf {
    static ONCE: Once = Once::new();
    let base = std::env::temp_dir().join(format!("liminal-files-{}", std::process::id()));
    ONCE.call_once(|| {
        // SAFETY: once, and the standard library protects its own reads.
        unsafe { std::env::set_var("XDG_DATA_HOME", base.join("data")) };
        fs::create_dir_all(disk::home()).unwrap();
        // What previous runs left
        for e in fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
            let name = e.file_name();
            let pid = name.to_str().and_then(|n| n.strip_prefix("liminal-files-")).filter(|p| p.parse::<u32>().is_ok());
            if pid.is_some_and(|p| !Path::new("/proc").join(p).exists()) {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    });
    let d = base.join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Another disk, if there is one: moving there is copying and deleting.
fn other_disk(name: &str) -> Option<PathBuf> {
    let d = Path::new("/dev/shm").join(format!("liminal-files-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).ok()?;
    if fs::metadata(&d).ok()?.dev() == fs::metadata(std::env::temp_dir()).ok()?.dev() {
        eprintln!("no hay otro disco: se omite {name}");
        return None;
    }
    Some(d)
}

struct Done {
    result: R,
    steps: Vec<Step>,
    results: Vec<PathBuf>,
    notes: Vec<String>,
    asked: Vec<String>,
}

/// Runs a task answering every question with `choice`.
fn run(choice: Choice, all: bool, f: impl FnOnce(&mut Job) -> R) -> Done {
    let mut asked = vec![];
    let mut ask = |q: Question| {
        asked.push(format!("{q:?}"));
        assert!(asked.len() < 50, "pregunta sin parar: {q:?}");
        Answer { choice, all }
    };
    let (ctl, mut report) = (Control::default(), |_: &_| {});
    let mut j = Job::new(&ctl, &mut ask, &mut report);
    let result = f(&mut j);
    let (steps, results, notes) = (j.steps, j.results, j.notes);
    Done { result, steps, results, notes, asked }
}

fn ok(f: impl FnOnce(&mut Job) -> R) -> Done {
    let d = run(Choice::Cancel, false, f);
    assert_eq!(d.result, Ok(()));
    assert!(d.asked.is_empty(), "{:?}", d.asked);
    d
}

fn put(p: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    p.into()
}

fn get(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p.as_ref()).unwrap_or_else(|e| format!("<{e}>"))
}

/// Everything inside a folder: name, and contents, target or type.
fn tree(d: &Path) -> Vec<String> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<String>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let (p, m) = (e.path(), e.metadata().unwrap());
            let what = match () {
                () if m.is_dir() => "/".into(),
                () if m.is_symlink() => format!(" -> {:?}", fs::read_link(&p).unwrap()),
                () => format!(" {:?} {:o} {}", fs::read(&p).unwrap(), m.mode() & 0o7777, m.mtime()),
            };
            out.push(format!("{:?}{what}", p.strip_prefix(root).unwrap()));
            if m.is_dir() {
                walk(root, &p, out);
            }
        }
    }
    let mut out = vec![];
    walk(d, d, &mut out);
    out.sort();
    out
}

fn one(p: &PathBuf) -> &[PathBuf] {
    std::slice::from_ref(p)
}

fn no_leftovers(d: &Path) {
    assert!(!tree(d).iter().any(|l| l.contains(".liminal-")), "{:?}", tree(d));
}

/// A folder with everything that usually breaks.
fn odd(d: &Path) -> PathBuf {
    let o = d.join("rara");
    put(&o.join("con espacio/ñandú 'comillas' $HOME.txt"), "a");
    put(&o.join(PathBuf::from(std::ffi::OsString::from_vec(b"no-utf8-\xff\xfe".to_vec()))), "b");
    put(&o.join("salto\nde línea"), "c");
    fs::set_permissions(put(&o.join("secreto"), "d"), fs::Permissions::from_mode(0o400)).unwrap();
    fs::set_permissions(put(&o.join("programa"), "e"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("no existe", o.join("enlace roto")).unwrap();
    symlink("..", o.join("enlace arriba")).unwrap();
    symlink("/etc/passwd", o.join("enlace fuera")).unwrap();
    fs::create_dir(o.join("vacía")).unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::open(o.join("programa")).unwrap().set_modified(old).unwrap();
    o
}

#[test]
fn copies_are_identical() {
    let d = dir("copiar");
    let from = odd(&d);
    let to = d.join("destino");
    fs::create_dir(&to).unwrap();
    let r = ok(|j| j.transfer(one(&from), &to, false));
    assert_eq!(tree(&from), tree(&to.join("rara")));
    assert_eq!((r.results, r.steps), (vec![to.join("rara")], vec![Step::Created(to.join("rara"))]));
    no_leftovers(&to);
    if let Some(o) = other_disk("copiar") {
        ok(|j| j.transfer(one(&from), &o, false));
        assert_eq!(tree(&from), tree(&o.join("rara")));
        fs::remove_dir_all(o).unwrap();
    }
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn moves_and_comes_back() {
    let d = dir("mover");
    let from = odd(&d);
    let before = tree(&from);
    let near = d.join("destino");
    fs::create_dir(&near).unwrap();
    for to in [Some(near), other_disk("mover")].into_iter().flatten() {
        let r = ok(|j| j.transfer(one(&from), &to, true));
        assert_eq!((tree(&to.join("rara")), disk::exists(&from)), (before.clone(), false));
        ok(|j| j.undo(&r.steps));
        assert_eq!((tree(&from), fs::read_dir(&to).unwrap().count()), (before.clone(), 0));
        fs::remove_dir_all(to).unwrap();
    }
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_folder_never_goes_inside_itself() {
    let d = dir("dentro");
    put(&d.join("a/b/c"), "x");
    symlink(d.join("a/b"), d.join("atajo")).unwrap();
    for to in ["a", "a/b", "atajo"] {
        for mv in [false, true] {
            let r = run(Choice::Replace, true, |j| j.transfer(&[d.join("a")], &d.join(to), mv));
            assert!(matches!(&r.result, Err(Stop::Failed(e)) if e.contains("dentro de sí misma")), "{to} {:?}", r.result);
        }
    }
    // Bringing up something called like its folder: replacing the folder would delete it.
    put(&d.join("x/x/f"), "1");
    for choice in [Choice::Replace, Choice::Merge] {
        let r = run(choice, false, |j| j.transfer(&[d.join("x/x")], &d, true));
        assert!(matches!(r.result, Err(Stop::Failed(_))));
        assert_eq!(get(d.join("x/x/f")), "1");
    }
    run(Choice::Both, false, |j| j.transfer(&[d.join("x/x")], &d, true)).result.unwrap();
    assert_eq!(get(d.join("x (2)/f")), "1");
    // Moving something to where it already is does nothing.
    ok(|j| j.transfer(&[d.join("a")], &d, true));
    assert_eq!(get(d.join("a/b/c")), "x");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn conflicts_with_files() {
    let d = dir("conflictos");
    let to = d.join("destino");
    let reset = || {
        let _ = fs::remove_dir_all(&to);
        put(&d.join("a.txt"), "nuevo");
        put(&to.join("a.txt"), "viejo");
    };
    for mv in [false, true] {
        let go = |c| run(c, false, |j| j.transfer(&[d.join("a.txt")], &to, mv));
        reset();
        assert_eq!(go(Choice::Skip).asked.len(), 1);
        assert_eq!((get(to.join("a.txt")), get(d.join("a.txt"))), ("viejo".into(), "nuevo".into()));
        assert_eq!(go(Choice::Cancel).result, Err(Stop::Cancelled));
        assert_eq!((get(to.join("a.txt")), get(d.join("a.txt"))), ("viejo".into(), "nuevo".into()));
        let r = go(Choice::Both);
        assert_eq!((get(to.join("a.txt")), get(to.join("a (2).txt"))), ("viejo".into(), "nuevo".into()));
        assert_eq!((r.results, d.join("a.txt").exists()), (vec![to.join("a (2).txt")], !mv));
        reset();
        // What is replaced is not lost: it comes back when undoing.
        let r = go(Choice::Replace);
        assert_eq!((get(to.join("a.txt")), d.join("a.txt").exists()), ("nuevo".into(), !mv));
        ok(|j| j.undo(&r.steps));
        assert_eq!((get(to.join("a.txt")), get(d.join("a.txt"))), ("viejo".into(), "nuevo".into()));
        no_leftovers(&to);
    }
    // Copying in the same place never asks.
    let r = ok(|j| j.transfer(&[d.join("a.txt")], &d, false));
    assert_eq!(r.results, [d.join("a (copia).txt")]);
    // The same file by another name is not a different one.
    fs::hard_link(d.join("a.txt"), to.join("otro")).unwrap();
    fs::remove_file(to.join("a.txt")).unwrap();
    fs::rename(to.join("otro"), to.join("a.txt")).unwrap();
    run(Choice::Replace, true, |j| j.transfer(&[d.join("a.txt")], &to, true));
    assert_eq!(get(to.join("a.txt")), "nuevo");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn merging_folders() {
    let d = dir("combinar");
    let far = other_disk("combinar");
    for (n, root) in [Some(d.join("cerca")), far.clone()].into_iter().flatten().enumerate() {
        let from = d.join(format!("origen{n}/f"));
        for (p, t) in [("solo-aqui", "1"), ("comun", "nuevo"), ("sub/x", "2"), ("sub/comun", "nuevo")] {
            put(&from.join(p), t);
        }
        for (p, t) in [("solo-alli", "3"), ("comun", "viejo"), ("sub/comun", "viejo")] {
            put(&root.join("f").join(p), t);
        }
        let (before, target) = (tree(&from), tree(&root));
        // The first answer is about the folder, and the rest about the files.
        let mut asked = 0;
        let mut ask = |q: Question| {
            asked += 1;
            let merge = matches!(q, Question::Exists { merge: true, .. });
            Answer { choice: if merge { Choice::Merge } else { Choice::Replace }, all: true }
        };
        let (ctl, mut report) = (Control::default(), |_: &_| {});
        let mut j = Job::new(&ctl, &mut ask, &mut report);
        assert_eq!(j.transfer(one(&from), &root, true), Ok(()));
        let steps = j.steps;
        assert_eq!(asked, 2);
        assert!(!from.exists());
        for (p, t) in [("solo-aqui", "1"), ("comun", "nuevo"), ("sub/x", "2"), ("sub/comun", "nuevo"), ("solo-alli", "3")] {
            assert_eq!(get(root.join("f").join(p)), t, "{p}");
        }
        ok(|j| j.undo(&steps));
        assert_eq!((tree(&from), tree(&root)), (before, target));
        // Leaving out what is repeated keeps it in its place.
        let r = run(Choice::Merge, true, |j| j.transfer(one(&from), &root, true));
        assert_eq!(r.result, Ok(()));
        assert_eq!(
            (get(from.join("comun")), get(root.join("f/comun")), from.join("solo-aqui").exists()),
            ("nuevo".into(), "viejo".into(), false)
        );
    }
    far.into_iter().for_each(|f| fs::remove_dir_all(f).unwrap());
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_file_and_a_folder_with_the_same_name() {
    let d = dir("mezcla");
    put(&d.join("x"), "archivo");
    put(&d.join("destino/x/dentro"), "carpeta");
    let r = run(Choice::Merge, false, |j| j.transfer(&[d.join("x")], &d.join("destino"), true));
    assert_eq!((r.result, get(d.join("x")), get(d.join("destino/x/dentro"))), (Ok(()), "archivo".into(), "carpeta".into()));
    let r = run(Choice::Replace, false, |j| j.transfer(&[d.join("x")], &d.join("destino"), true));
    assert_eq!(get(d.join("destino/x")), "archivo");
    ok(|j| j.undo(&r.steps));
    assert_eq!((get(d.join("x")), get(d.join("destino/x/dentro"))), ("archivo".into(), "carpeta".into()));
    fs::remove_dir_all(d).unwrap();
}

/// Cancels when `n` bytes have been copied.
fn cancelled(from: &Path, to: &Path, mv: bool, n: u64) -> R {
    let ctl = Control::default();
    let mut ask = |q: Question| panic!("{q:?}");
    let mut report = |p: &super::ops::Progress| {
        if p.phase == "work" && p.bytes >= n {
            ctl.cancel();
        }
    };
    let mut j = Job::new(&ctl, &mut ask, &mut report);
    j.report_each = std::time::Duration::ZERO;
    j.transfer(&[from.into()], to, mv)
}

#[test]
fn cancelling_leaves_nothing_half_done() {
    let Some(o) = other_disk("cancelar") else { return };
    let d = dir("cancelar");
    for i in 0..4 {
        fs::write(put(&d.join(format!("f/{i}")), ""), vec![i as u8; 5 << 20]).unwrap();
    }
    let before = tree(&d);
    for (from, mv) in [("f", false), ("f", true), ("f/0", false), ("f/0", true)] {
        // At the beginning, halfway through a file and between two of them.
        for n in [0, 3 << 20, 8 << 20].into_iter().filter(|n| from == "f" || *n < 5 << 20) {
            assert_eq!(cancelled(&d.join(from), &o, mv, n), Err(Stop::Cancelled), "{from} {n}");
            assert_eq!(fs::read_dir(&o).unwrap().count(), 0, "{:?}", tree(&o).len());
            assert!(tree(&d) == before);
        }
    }
    fs::remove_dir_all(o).unwrap();
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn what_changes_while_moving_is_kept() {
    let Some(o) = other_disk("cambia") else { return };
    let d = dir("cambia");
    put(&d.join("f/a"), "1");
    put(&d.join("f/b"), "2");
    let mut ask = |q: Question| panic!("{q:?}");
    // Between the copy and the end, one file changes and another appears.
    let mut report = |p: &super::ops::Progress| {
        if p.phase == "flush" {
            put(&d.join("f/a"), "cambiado");
            put(&d.join("f/nuevo"), "3");
        }
    };
    let ctl = Control::default();
    let mut j = Job::new(&ctl, &mut ask, &mut report);
    assert_eq!(j.transfer(&[d.join("f")], &o, true), Ok(()));
    assert_eq!(j.notes.len(), 1, "{:?}", j.notes);
    assert_eq!((get(d.join("f/a")), get(d.join("f/nuevo")), d.join("f/b").exists()), ("cambiado".into(), "3".into(), false));
    assert_eq!((get(o.join("f/a")), get(o.join("f/b"))), ("1".into(), "2".into()));
    fs::remove_dir_all(o).unwrap();
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn what_can_not_be_read_stays() {
    // The administrator can read everything.
    if disk::uid() == 0 {
        return;
    }
    let Some(o) = other_disk("permisos") else { return };
    let d = dir("permisos");
    put(&d.join("f/bien"), "1");
    fs::set_permissions(put(&d.join("f/cerrado"), "2"), fs::Permissions::from_mode(0o000)).unwrap();
    let r = run(Choice::Skip, true, |j| j.transfer(&[d.join("f")], &o, true));
    assert_eq!((r.result, r.asked.len()), (Ok(()), 1));
    assert!(r.asked[0].contains("no tienes permiso"));
    assert!(r.notes.iter().any(|n| n.contains("se conserva")), "{:?}", r.notes);
    assert!(d.join("f/bien").exists() && d.join("f/cerrado").exists());
    assert_eq!(tree(&o).len(), 2);
    // Without permission to write in the destination.
    fs::create_dir(d.join("fijo")).unwrap();
    fs::set_permissions(d.join("fijo"), fs::Permissions::from_mode(0o500)).unwrap();
    for mv in [false, true] {
        let r = run(Choice::Cancel, false, |j| j.transfer(&[d.join("f/bien")], &d.join("fijo"), mv));
        assert_eq!((r.result, get(d.join("f/bien"))), (Err(Stop::Cancelled), "1".into()));
    }
    fs::remove_dir_all(o).unwrap();
    fs::remove_dir_all(d).unwrap();
}

/// Runs one of the ignored tests inside a small disk of its own, without being the administrator.
#[test]
fn full_disk() {
    let d = dir("lleno");
    let me = std::env::current_exe().unwrap();
    let script = "mount -t tmpfs -o size=3m prueba \"$1\" && exec \"$2\" --exact commands::files::tests::in_a_small_disk --ignored --nocapture";
    let out = std::process::Command::new("unshare")
        .args(["-rm", "sh", "-c", script, "sh"])
        .args([&d, &me])
        .env("LIMINAL_SMALL_DISK", &d)
        .output();
    let Ok(out) = out else { return eprintln!("falta unshare: se omite") };
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    if !text.contains("running 1 test") {
        return eprintln!("no se puede montar un disco pequeño: se omite ({text})");
    }
    assert!(out.status.success(), "{text}");
    fs::remove_dir_all(d).unwrap();
}

#[test]
#[ignore = "la llama full_disk"]
fn in_a_small_disk() {
    let small = PathBuf::from(std::env::var_os("LIMINAL_SMALL_DISK").expect("solo la llama full_disk"));
    let d = dir("grande");
    fs::write(put(&d.join("f/grande"), ""), vec![7; 5 << 20]).unwrap();
    put(&d.join("f/a"), "1");
    let before = tree(&d);
    for mv in [false, true] {
        // It warns before starting, and if the user insists it fails without leaving anything.
        let r = run(Choice::Cancel, false, |j| j.transfer(&[d.join("f")], &small, mv));
        assert!(r.asked[0].contains("NoSpace") && r.result == Err(Stop::Cancelled));
        for what in ["f", "f/grande"] {
            let mut asked = 0;
            let mut ask = |q: Question| {
                asked += 1;
                match q {
                    Question::NoSpace { .. } => Answer { choice: Choice::Go, all: false },
                    Question::Failed { error, .. } if error.contains("no queda espacio") => {
                        Answer { choice: Choice::Cancel, all: false }
                    }
                    q => panic!("{q:?}"),
                }
            };
            let (ctl, mut report) = (Control::default(), |_: &_| {});
            let r = Job::new(&ctl, &mut ask, &mut report).transfer(&[d.join(what)], &small, mv);
            assert_eq!((r, asked), (Err(Stop::Cancelled), 2));
            assert_eq!(fs::read_dir(&small).unwrap().count(), 0);
            assert!(tree(&d) == before);
        }
    }
    // Replacing something that then doesn't fit leaves the old one.
    put(&small.join("grande"), "viejo");
    let r = run(Choice::Replace, false, |j| {
        j.transfer_to(&[(d.join("f/a"), small.join("a"))], true, "")?;
        j.transfer_to(&[(small.join("a"), d.join("f/a"))], true, "")
    });
    assert_eq!((r.result, get(d.join("f/a"))), (Ok(()), "1".into()));
    let mut ask = |q: Question| match q {
        Question::NoSpace { .. } => Answer { choice: Choice::Go, all: false },
        Question::Exists { .. } => Answer { choice: Choice::Replace, all: false },
        _ => Answer { choice: Choice::Cancel, all: false },
    };
    let (ctl, mut report) = (Control::default(), |_: &_| {});
    let r = Job::new(&ctl, &mut ask, &mut report).transfer(&[d.join("f/grande")], &small, true);
    assert_eq!((r, get(small.join("grande"))), (Err(Stop::Cancelled), "viejo".into()));
    assert!(tree(&d) == before);
}

#[test]
fn trash_and_restore() {
    let d = dir("tirar");
    let from = odd(&d);
    let before = tree(&from);
    let r = ok(|j| j.trash(one(&from)));
    assert!(!from.exists());
    let Step::Trashed(item) = &r.steps[0] else { panic!() };
    // Its place is taken: it asks, and doesn't replace on its own.
    put(&from, "otra cosa");
    let r = run(Choice::Skip, false, |j| j.restore(one(&item.file)));
    assert_eq!((r.result, get(&from), trash::item(&item.file).is_some()), (Ok(()), "otra cosa".into(), true));
    fs::remove_file(&from).unwrap();
    let r = ok(|j| j.restore(one(&item.file)));
    assert_eq!((tree(&from), trash::item(&item.file)), (before.clone(), None));
    // Undoing it throws it away again, and undoing that brings it back.
    let r = ok(|j| j.undo(&r.steps));
    assert!(!from.exists());
    let r = ok(|j| j.undo(&r.steps));
    assert_eq!(tree(&from), before);
    ok(|j| j.undo(&r.steps));
    // Even if its folder is gone.
    put(&d.join("ida/a"), "1");
    let r = ok(|j| j.trash(&[d.join("ida/a")]));
    fs::remove_dir(d.join("ida")).unwrap();
    ok(|j| j.undo(&r.steps));
    assert_eq!(get(d.join("ida/a")), "1");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn the_can_of_another_disk() {
    let Some(o) = other_disk("papelera") else { return };
    put(&o.join("a"), "1");
    let r = run(Choice::Cancel, false, |j| j.trash(&[o.join("a")]));
    if r.result.is_ok() {
        let Step::Trashed(i) = &r.steps[0] else { panic!() };
        assert!(i.file.starts_with("/dev/shm"), "{i:?}");
        ok(|j| j.undo(&r.steps));
        let can = i.file.parent().unwrap().parent().unwrap();
        for d in [can.join("files"), can.join("info"), can.into()] {
            // Only if they are empty: they could be someone's.
            let _ = fs::remove_dir(d);
        }
    }
    assert_eq!(get(o.join("a")), "1");
    fs::remove_dir_all(o).unwrap();
}

#[test]
fn deleting_does_not_follow_links() {
    let d = dir("borrar");
    put(&d.join("fuera/importante"), "1");
    let from = odd(&d);
    symlink(d.join("fuera"), from.join("a fuera")).unwrap();
    put(&from.join("cerrada/x"), "1");
    fs::set_permissions(from.join("cerrada"), fs::Permissions::from_mode(0o500)).unwrap();
    symlink(d.join("fuera"), d.join("suelto")).unwrap();
    ok(|j| j.delete(&[from.clone(), d.join("suelto")]));
    assert_eq!(tree(&d).len(), 2);
    assert_eq!(get(d.join("fuera/importante")), "1");
    // The home folder of the tests is not the real one: if this failed, nothing would be lost.
    let home = disk::home();
    assert!(home.starts_with(std::env::temp_dir()));
    put(&home.join("x"), "1");
    assert!(matches!(run(Choice::Go, true, |j| j.delete(one(&home))).result, Err(Stop::Failed(_))));
    assert!(matches!(run(Choice::Go, true, |j| j.trash(one(&home))).result, Err(Stop::Failed(_))));
    assert_eq!(get(home.join("x")), "1");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn renaming() {
    let d = dir("renombrar");
    for n in ["a", "b", "c"] {
        put(&d.join(n), n);
    }
    let go = |pairs: &[(&str, &str)]| {
        let pairs: Vec<_> = pairs.iter().map(|(a, b)| (d.join(a), b.to_string())).collect();
        run(Choice::Cancel, false, |j| j.rename(&pairs))
    };
    // Swapping names, and back.
    let r = go(&[("a", "b"), ("b", "a")]);
    assert_eq!((r.result, get(d.join("a")), get(d.join("b"))), (Ok(()), "b".into(), "a".into()));
    ok(|j| j.undo(&r.steps));
    assert_eq!((get(d.join("a")), get(d.join("b"))), ("a".into(), "b".into()));
    for bad in [&[("a", "c")][..], &[("a", "x"), ("b", "x")], &[("a", "x/y")], &[("a", "")], &[("a", "..")], &[("nada", "x")]] {
        assert!(matches!(go(bad).result, Err(Stop::Failed(_))), "{bad:?}");
    }
    assert_eq!(tree(&d).len(), 3);
    assert_eq!(go(&[("a", "a")]).result, Ok(()));
    assert_eq!(go(&[("a", "A")]).result, Ok(()));
    assert_eq!(get(d.join("A")), "a");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn creating_and_permissions() {
    let d = dir("crear");
    let r = ok(|j| {
        j.create(&d.join("Carpeta"), None, true)?;
        j.create(&d.join("Carpeta"), None, true)?;
        j.create(&d.join("a.txt"), None, false)
    });
    assert_eq!(r.results, [d.join("Carpeta"), d.join("Carpeta (2)"), d.join("a.txt")]);
    put(&d.join("Carpeta/x"), "1");
    symlink("/etc/passwd", d.join("Carpeta/enlace")).unwrap();
    let mode = |p: &str| fs::metadata(d.join(p)).unwrap().mode() & 0o777;
    let before = (mode("Carpeta"), mode("Carpeta/x"));
    let r = ok(|j| j.chmod(&[d.join("Carpeta")], 0, 0o077, true));
    assert_eq!((mode("Carpeta"), mode("Carpeta/x")), (0o700, 0o600));
    ok(|j| j.undo(&r.steps));
    assert_eq!((mode("Carpeta"), mode("Carpeta/x")), before);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn holes_stay_as_holes() {
    use std::io::{Seek, Write};
    let d = dir("huecos");
    let mut f = fs::File::create(d.join("disco")).unwrap();
    f.write_all(b"inicio").unwrap();
    f.seek(std::io::SeekFrom::Start(50 << 20)).unwrap();
    f.write_all(b"medio").unwrap();
    f.set_len(200 << 20).unwrap();
    drop(f);
    fs::create_dir(d.join("a")).unwrap();
    ok(|j| j.transfer(&[d.join("disco")], &d.join("a"), false));
    assert!(fs::read(d.join("disco")).unwrap() == fs::read(d.join("a/disco")).unwrap());
    let blocks = |p: &str| fs::metadata(d.join(p)).unwrap().blocks();
    assert!(blocks("a/disco") <= blocks("disco") + 64);
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn archives() {
    if crate::util::which("bsdtar").is_none() {
        return eprintln!("falta bsdtar: se omite");
    }
    use super::archive::{FORMATS, compress, extract};
    let d = dir("comprimir");
    put(&d.join("a/uno.txt"), "1");
    put(&d.join("a/sub/dos ñ.txt"), "2");
    put(&d.join("@raro"), "3");
    put(&d.join("-x"), "4");
    let files = [d.join("a"), d.join("@raro"), d.join("-x")];
    for f in FORMATS {
        let r = ok(|j| compress(j, &files, &d, "todo", f));
        assert_eq!(r.results, [d.join(format!("todo.{f}"))]);
        fs::create_dir(d.join("fuera")).unwrap();
        // Several things: in a folder with the name of the archive.
        let r = ok(|j| extract(j, &d.join(format!("todo.{f}")), &d.join("fuera"), ""));
        assert_eq!(r.results, [d.join("fuera/todo")]);
        for (p, t) in [("a/uno.txt", "1"), ("a/sub/dos ñ.txt", "2"), ("@raro", "3"), ("-x", "4")] {
            assert_eq!(get(d.join("fuera/todo").join(p)), t, "{f} {p}");
        }
        no_leftovers(&d);
        fs::remove_dir_all(d.join("fuera")).unwrap();
    }
    // Only one thing: as it is, without replacing the one that is there.
    ok(|j| compress(j, &files[..1], &d, "solo", "zip"));
    let r = ok(|j| extract(j, &d.join("solo.zip"), &d, ""));
    assert_eq!(r.results, [d.join("a (2)")]);
    put(&d.join("malo.zip"), "esto no es un zip");
    // With password: it is asked for at once, also when it is wrong.
    put(&d.join("s.txt"), "secreto");
    let mut c = std::process::Command::new("bsdtar");
    c.args(["-c", "--format=zip", "--options", "zip:encryption=aes256", "--passphrase", "clave", "-f"]);
    assert!(c.arg(d.join("s.zip")).arg("-C").arg(&d).arg("s.txt").status().unwrap().success());
    fs::remove_file(d.join("s.txt")).unwrap();
    for p in ["", "mala"] {
        let r = run(Choice::Cancel, false, |j| extract(j, &d.join("s.zip"), &d, p));
        assert!(matches!(&r.result, Err(Stop::Failed(e)) if e == super::archive::NEEDS_PASSWORD), "{:?}", r.result);
    }
    let r = ok(|j| extract(j, &d.join("s.zip"), &d, "clave"));
    assert_eq!(fs::read_to_string(&r.results[0]).unwrap(), "secreto");
    // A zip from an old Windows, with the ñ of MS-DOS.
    put(&d.join("canon.txt"), "5");
    ok(|j| compress(j, &[d.join("canon.txt")], &d, "viejo", "zip"));
    let old = fs::read(d.join("viejo.zip")).unwrap();
    let mut new = old.clone();
    for i in 0..old.len() - 9 {
        if &old[i..i + 9] == b"canon.txt" {
            new[i + 2] = 0xa4;
        }
    }
    fs::write(d.join("viejo.zip"), new).unwrap();
    let r = ok(|j| extract(j, &d.join("viejo.zip"), &d, ""));
    assert_eq!(r.results, [d.join("cañon.txt")]);
    // Names that these formats would lose.
    let odd = d.join(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"latin\xf1"));
    fs::write(&odd, "6").unwrap();
    for f in ["zip", "7z"] {
        assert!(run(Choice::Cancel, false, |j| compress(j, std::slice::from_ref(&odd), &d, "raro", f)).result.is_err());
    }
    ok(|j| compress(j, std::slice::from_ref(&odd), &d, "raro", "tar.zst"));
    let r = run(Choice::Cancel, false, |j| extract(j, &d.join("malo.zip"), &d, ""));
    assert!(matches!(&r.result, Err(Stop::Failed(e)) if e.contains("dañado")), "{:?}", r.result);
    no_leftovers(&d);
    fs::remove_dir_all(d).unwrap();
}
