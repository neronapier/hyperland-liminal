//! What is asked to pacman without permissions: repositories, installed packages and pending updates.
//!
//! pacman is run instead of linking to libalpm: a new version of the library would leave this program unable to start in
//! the middle of the update that brings it, which is when it is most needed.
use super::catalog::Entry;
use crate::util::*;
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, SystemTime},
};

pub const SYSTEM: &str = "/var/lib/pacman";

/// Our copy of the repositories. The one of the system only changes together with the packages: otherwise, whatever was
/// installed afterwards would be a partial upgrade.
pub fn own_database() -> PathBuf {
    cache().join("liminal/apps/db")
}

/// The most recent list of the repositories that there is.
pub fn database() -> PathBuf {
    let own = own_database();
    if own.join("sync/core.db").is_file() { own } else { SYSTEM.into() }
}

/// Names of packages as Arch allows them. Anything else never reaches the command line of pacman.
pub fn valid(name: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"@._+-".contains(&b);
    (1..=128).contains(&name.len()) && name.bytes().all(fits) && !name.starts_with(['-', '.'])
}

/// The settings for when our repository is of no use; None if there is nothing to change. If its list is not there, because the
/// server has not answered yet or what it sent was refused, the repository goes too: pacman does not install anything from any
/// other while one is missing. If the server is `away`, its list may promise what can't be downloaded. In both cases our packages
/// stay as they are: Arch has its own quickshell and sddm, without our fixes.
pub fn without_ours(conf: &str, db: &Path, away: bool) -> Option<String> {
    let there = db.join("sync/liminal.db").exists();
    if there && !away {
        return None;
    }
    let rest = crate::cards::without_ours(conf)?;
    let conf = if there { conf } else { &rest };
    let still = made_by_us(&db.join("local"));
    if still.is_empty() {
        return Some(conf.into());
    }
    Some(conf.replacen("[options]\n", &format!("[options]\nIgnorePkg = {}\n", still.join(" ")), 1))
}

/// The installed packages that packages/build.sh has made. One that Arch has taken over is already of Arch.
pub fn made_by_us(local: &Path) -> Vec<String> {
    let name = |f: fs::DirEntry| {
        let text = fs::read_to_string(f.path().join("desc")).ok()?;
        let field = |k: &str| text.split_once(&format!("%{k}%\n")).and_then(|(_, v)| v.lines().next());
        field("PACKAGER")?.starts_with("Liminal OS").then(|| field("NAME").map(str::to_owned))?
    };
    let mut all: Vec<_> = fs::read_dir(local).into_iter().flatten().flatten().filter_map(name).filter(|n| valid(n)).collect();
    all.sort();
    all
}

pub fn ask(db: &Path, args: &[&str]) -> Res<String> {
    let mut c = Command::new("pacman");
    c.args(["--color", "never", "--dbpath"]).arg(db).env("LC_ALL", "C").stdin(Stdio::null());
    let away = db == own_database() && ours() == "away";
    if let Some(conf) = without_ours(&fs::read_to_string("/etc/pacman.conf").unwrap_or_default(), db, away) {
        let (reader, mut writer) = std::io::pipe().map_err(|e| e.to_string())?;
        // It fits in the pipe: nobody has to be reading yet.
        writer.write_all(conf.as_bytes()).map_err(|e| e.to_string())?;
        c.args(["--config", "/dev/stdin"]).stdin(reader);
    }
    let done = run_for(Duration::from_secs(60), c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped()))?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    let e = String::from_utf8_lossy(&done.stderr);
    Err(e.lines().filter(|l| !l.starts_with("warning:")).collect::<Vec<_>>().join("\n"))
}

/// Records of `pacman -Si` and `-Qi`: `Name : value`, and lines that start with a space continue the previous one.
fn records(text: &str) -> impl Iterator<Item = HashMap<&str, &str>> {
    text.split("\n\n").filter(|r| !r.trim().is_empty()).map(|r| {
        let pair = |l: &'_ str| l.split_once(" : ").map(|(k, _)| k.len());
        r.lines().filter(|l| !l.starts_with(' ')).filter_map(|l| pair(l).map(|n| (l[..n].trim(), l[n + 3..].trim()))).collect()
    })
}

/// `12.34 MiB`
pub fn bytes(s: &str) -> u64 {
    let Some((n, unit)) = s.trim().split_once(' ') else { return 0 };
    let shift = match unit.trim() {
        "KiB" => 10,
        "MiB" => 20,
        "GiB" => 30,
        "TiB" => 40,
        _ => 0,
    };
    n.parse::<f64>().map_or(0, |n| (n.max(0.0) * (1u64 << shift) as f64) as u64)
}

pub fn repositories(db: &Path) -> Res<HashMap<String, Entry>> {
    if files_missing(db) {
        return Ok(HashMap::new());
    }
    let text = ask(db, &["-Si"])?;
    let mut all = HashMap::new();
    for r in records(&text) {
        let get = |k: &str| r.get(k).copied().unwrap_or_default().to_owned();
        let name = get("Name");
        let e = Entry {
            package: name.clone(),
            name: name.clone(),
            summary: get("Description"),
            version: get("Version"),
            repo: get("Repository"),
            download: bytes(&get("Download Size")),
            size: bytes(&get("Installed Size")),
            ..Default::default()
        };
        // The first repository wins, as in pacman.
        all.entry(name).or_insert(e);
    }
    Ok(all)
}

/// Endings of the package with the texts of a program, best first: LibreOffice and Firefox bring theirs apart.
fn endings(locale: &str) -> Vec<String> {
    let locale = locale.split(['.', '@']).next().unwrap_or_default().to_lowercase().replace('_', "-");
    let (lang, country) = locale.split_once('-').unwrap_or((&locale, ""));
    if !(2..=3).contains(&lang.len()) {
        return vec![];
    }
    let mut v = vec![locale.clone()];
    if lang != "en" {
        if lang == "es" && country != "es" {
            v.push("es-mx".into());
        }
        v.extend([format!("{lang}-{lang}"), lang.to_owned()]);
    }
    v.iter().flat_map(|e| [format!("-i18n-{e}"), format!("-{e}")]).collect()
}

fn speaks(summary: &str) -> bool {
    summary.to_lowercase().contains("language pack")
}

/// The packages to install and, for those that have it apart, the one with their texts in this language.
pub fn with_languages(packages: &[String], locale: &str) -> Vec<String> {
    let endings = endings(locale);
    let mut all = packages.to_vec();
    if endings.is_empty() {
        return all;
    }
    // Without the lists, or if they can't be read, what was asked for is still installed.
    let known = repositories(&database()).unwrap_or_default();
    all.extend(languages(packages, &endings, &|n| known.get(n).is_some_and(|e| speaks(&e.summary))));
    all
}

fn languages(packages: &[String], endings: &[String], there: &dyn Fn(&str) -> bool) -> Vec<String> {
    let of = |p: &String| endings.iter().map(|e| format!("{p}{e}")).find(|n| there(n)).filter(|n| !packages.contains(n));
    packages.iter().filter_map(of).collect()
}

/// The packages to remove and their texts, which need them and would not let them go.
pub fn without_languages(packages: &[String]) -> Vec<String> {
    let installed = installed().unwrap_or_default();
    let texts = |n: &String| installed.iter().any(|p| p.name == *n && speaks(&p.summary));
    let mut all = packages.to_vec();
    for p in installed.iter().filter(|p| packages.contains(&p.name)) {
        all.extend(p.required.iter().filter(|r| texts(r) && !packages.contains(r)).cloned());
    }
    all.sort();
    all.dedup();
    all
}

fn files_missing(db: &Path) -> bool {
    fs::read_dir(db.join("sync")).map_or(true, |mut d| d.next().is_none())
}

pub struct Installed {
    pub name: String,
    pub version: String,
    pub summary: String,
    pub size: u64,
    pub explicit: bool,
    pub required: Vec<String>,
}

pub fn installed() -> Res<Vec<Installed>> {
    let text = ask(Path::new(SYSTEM), &["-Qi"])?;
    let one = |r: HashMap<&str, &str>| {
        let get = |k: &str| r.get(k).copied().unwrap_or_default();
        Installed {
            name: get("Name").into(),
            version: get("Version").into(),
            summary: get("Description").into(),
            size: bytes(get("Installed Size")),
            explicit: get("Install Reason").starts_with("Explicitly"),
            required: get("Required By").split_whitespace().filter(|w| *w != "None").map(str::to_owned).collect(),
        }
    };
    Ok(records(&text).map(one).collect())
}

/// Name and version of what is installed, from the names of the folders of its database: a hundredth of a second.
pub fn versions() -> HashMap<String, String> {
    let dir = fs::read_dir(Path::new(SYSTEM).join("local")).into_iter().flatten().flatten();
    let split = |n: String| {
        let release = n.rfind('-')?;
        let version = n[..release].rfind('-')?;
        Some((n[..version].to_owned(), n[version + 1..].to_owned()))
    };
    dir.filter_map(|f| split(f.file_name().to_string_lossy().into_owned())).collect()
}

/// Downloads the lists of the repositories to our copy. It needs no permissions: only this process believes that it is root.
pub fn refresh() -> Res {
    let _turn = lock("apps-db").ok_or("ya se están buscando actualizaciones")?;
    let own = own_database();
    fs::create_dir_all(own.join("sync")).map_err(|e| fail(&own, e))?;
    if !own.join("local").exists() {
        let _ = fs::remove_file(own.join("local"));
        std::os::unix::fs::symlink(Path::new(SYSTEM).join("local"), own.join("local")).map_err(|e| fail(&own, e))?;
    }
    // We have the turn: if it is there, it is from someone who was closed halfway.
    let _ = fs::remove_file(own.join("db.lck"));
    let get = |conf: Option<String>| {
        let mut c = Command::new("unshare");
        c.args(["--map-root-user", "pacman", "-Sy", "--noconfirm", "--noprogressbar", "--disable-sandbox", "--color", "never"]);
        c.args(["--logfile", "/dev/null", "--dbpath"]).arg(&own).env("LC_ALL", "C").stdin(Stdio::null());
        if let Some(conf) = conf {
            let (reader, mut writer) = std::io::pipe().map_err(|e| e.to_string())?;
            writer.write_all(conf.as_bytes()).map_err(|e| e.to_string())?;
            c.args(["--config", "/dev/stdin"]).stdin(reader);
        }
        let done = run_for(Duration::from_secs(180), c.stdout(Stdio::null()).stderr(Stdio::piped()))?;
        Ok::<_, String>((done.status.success(), String::from_utf8_lossy(&done.stderr).into_owned()))
    };
    let (mut ok, mut errors) = get(None)?;
    // Pacman may end well even so: it goes on with the list that it had.
    let ours = trouble(&errors, &own);
    if !ok && ours.is_some() {
        (ok, errors) = get(crate::cards::without_ours(&fs::read_to_string("/etc/pacman.conf").unwrap_or_default()))?;
    }
    if !ok {
        return Err(errors.trim().to_owned());
    }
    write(&own.join("checked"), ours.unwrap_or_default())
}

/// What has happened with our own list: the server does not answer, or what it sends is not signed as it should. A list like that
/// is thrown away, or nothing else could be done with the database. The updates of Arch, security ones included, do not wait for
/// ours: whoever calls asks again without it. The errors do not say if the rest went well, because there is one for each
/// server that fails even if the next one answers.
pub fn trouble(errors: &str, db: &Path) -> Option<&'static str> {
    if errors.contains("error: liminal: ") {
        for f in ["liminal.db", "liminal.db.sig"] {
            let _ = fs::remove_file(db.join("sync").join(f));
        }
        return Some("refused");
    }
    errors.contains("failed retrieving file 'liminal.db").then_some("away")
}

/// What happened the last time with our repository: `away`, `refused` or nothing.
pub fn ours() -> String {
    fs::read_to_string(own_database().join("checked")).unwrap_or_default().trim().to_owned()
}

/// Seconds since the last time the repositories were asked.
pub fn age() -> Option<u64> {
    let t = fs::metadata(own_database().join("checked")).ok()?.modified().ok()?;
    SystemTime::now().duration_since(t).ok().map(|d| d.as_secs())
}

#[derive(Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub version: String,
    pub download: u64,
    pub repo: String,
}

/// What a transaction would bring. `args`: `-S`, `-Su`, and packages.
pub fn targets(db: &Path, operation: &str, packages: &[String]) -> Res<Vec<Target>> {
    let mut args = vec![operation, "--print", "--print-format", "%n\t%v\t%s\t%r", "--"];
    args.extend(packages.iter().map(String::as_str));
    if packages.is_empty() {
        args.pop();
    }
    Ok(ask(db, &args)?.lines().filter_map(target).collect())
}

fn target(line: &str) -> Option<Target> {
    let mut f = line.split('\t');
    let mut next = || f.next().map(str::to_owned);
    Some(Target { name: next()?, version: next()?, download: next()?.parse().ok()?, repo: next()? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_of_a_program() {
        let there = |n: &str| ["a-i18n-es-es", "a-i18n-es-mx", "b-es", "c-pt-br"].contains(&n);
        let of = |p: &str, l: &str| languages(&[p.into()], &endings(l), &there).join(" ");
        assert_eq!(of("a", "es_PE.UTF-8"), "a-i18n-es-mx");
        assert_eq!(of("a", "es_ES.UTF-8"), "a-i18n-es-es");
        assert_eq!(of("b", "es_PE.UTF-8"), "b-es");
        assert_eq!(of("c", "pt_BR"), "c-pt-br");
        assert_eq!(of("a", "en_US.UTF-8") + &of("a", "C.UTF-8") + &of("d", "es_PE") + &of("a", ""), "");
    }

    #[test]
    fn our_server_does_not_stop_the_updates() {
        let line = |f| format!("error: failed retrieving file '{f}' from x.example : Could not resolve host\n");
        let of = |e: &str| trouble(e, Path::new("/nonexistent"));
        // The first server of Arch may fail too, and the second answer.
        assert_eq!(of(&(line("core.db") + &line("liminal.db"))), Some("away"));
        assert_eq!(of("error: GPGME error: No data\nerror: liminal: missing required signature\n"), Some("refused"));
        assert_eq!(of("error: liminal: signature from \"x\" is invalid\n"), Some("refused"));
        assert_eq!((of(&line("core.db")), of("")), (None, None));
    }

    #[test]
    fn ours_stay_as_they_are_without_our_server() {
        let conf = "[options]\nA\n[liminal]\nServer = x\n\n[core]\nServer = y\n";
        let db = std::env::temp_dir().join(format!("liminal-ours-{}", std::process::id()));
        for (name, packager) in [("quickshell", "Liminal OS <https://x.example>"), ("wtype", "Gonzales Alberto <a@x.example>")] {
            let dir = db.join("local").join(format!("{name}-1-1"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("desc"), format!("%NAME%\n{name}\n\n%PACKAGER%\n{packager}\n\n")).unwrap();
        }
        let gone = without_ours(conf, &db, false);
        let arch = without_ours("[options]\n[core]\n#[liminal]\n", &db, true);
        fs::create_dir_all(db.join("sync")).unwrap();
        fs::write(db.join("sync/liminal.db"), "").unwrap();
        let (well, away) = (without_ours(conf, &db, false), without_ours(conf, &db, true));
        fs::remove_dir_all(&db).unwrap();
        assert_eq!(gone.as_deref(), Some("[options]\nIgnorePkg = quickshell\nA\n[core]\nServer = y\n"));
        assert_eq!(away, Some(conf.replace("A\n", "IgnorePkg = quickshell\nA\n")));
        assert_eq!((arch, well), (None, None));
    }

    #[test]
    fn names() {
        for good in ["vlc", "lib32-mesa", "qt6-5compat", "gtk4", "libstdc++5", "r8168-lts", "7zip", "_x", "java@1"] {
            assert!(valid(good), "{good}");
        }
        for bad in
            ["", "-Rdd", "--root=/x", ".oculto", "a b", "a/b", "a;b", "a\nb", "ñ", "$(x)", "'", "extra/vlc", &"a".repeat(200)]
        {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn answers_of_pacman() {
        let t = "Repository      : extra\nName            : a\nDepends On      : x\n                  Name : falso\nInstalled Size  : 1.50 MiB\n\nName            : b\nDescription     : c : d\n\n";
        let r: Vec<_> = records(t).collect();
        assert_eq!((r.len(), r[0]["Name"], bytes(r[0]["Installed Size"]), r[1]["Description"]), (2, "a", 3 << 19, "c : d"));
        assert_eq!((bytes("0.00 B"), bytes("nada"), bytes("2.00 GiB")), (0, 0, 2 << 30));
        assert_eq!(target("vlc\t3.0-1\t10\textra").unwrap().download, 10);
        assert_eq!(target(":: Sincronizando"), None);
    }
}
