//! Folders of other computers: Windows and NAS (SMB), and those with SSH (SFTP).
//!
//! The list of servers is kept without passwords, which only go to the keyring. gvfs connects, and what has to be
//! decided in front of the user is decided here: which shared folder, and whether the server is who it says it is.
use super::{gvfs, gvfs::Trouble, list::fold, remote, uri};
use crate::util::*;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs,
    io::Write,
    net::{Ipv4Addr, UdpSocket},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Smb,
    Sftp,
}

impl Kind {
    fn name(self) -> &'static str {
        if self == Self::Smb { "smb" } else { "sftp" }
    }

    fn port(self) -> u16 {
        if self == Self::Smb { 445 } else { 22 }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Server {
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub domain: String,
    pub share: String,
    /// Folder to open inside it.
    folder: String,
}

fn decoded(s: &str) -> String {
    String::from_utf8_lossy(&uri::decode(s)).into_owned()
}

impl Server {
    /// Understands `smb://user@nas/fotos`, `\\nas\fotos`, `sftp://nas:2222`, `user@nas:/srv` and a bare name.
    pub fn read(address: &str, kind: Kind, user: &str) -> Res<Self> {
        let text = address.trim().replace('\\', "/");
        let low = text.to_lowercase();
        let (kind, rest) = match () {
            () if low.starts_with("smb://") || low.starts_with("cifs://") => {
                (Kind::Smb, &text[text.find("//").unwrap_or(0) + 2..])
            }
            () if low.starts_with("sftp://") || low.starts_with("ssh://") => {
                (Kind::Sftp, &text[text.find("//").unwrap_or(0) + 2..])
            }
            () if text.starts_with("//") => (Kind::Smb, &text[2..]),
            () if text.contains("://") => {
                return Err("esa dirección es de otro tipo de servidor; aquí valen smb:// y sftp://".into());
            }
            _ => (kind, &*text),
        };
        let (place, path) = rest.split_once('/').map_or((rest, ""), |(a, b)| (a, b));
        let (who, place) = place.rsplit_once('@').map_or(("", place), |(a, b)| (a, b));
        if who.contains(':') {
            return Err("escribe la contraseña en su casilla, no en la dirección".into());
        }
        let (host, port) = match place.strip_prefix('[').and_then(|p| p.split_once(']')) {
            Some((h, p)) => (h, p.strip_prefix(':').unwrap_or(p)),
            // More than one is an address of IPv6.
            None if place.matches(':').count() > 1 => (place, ""),
            None => place.split_once(':').unwrap_or((place, "")),
        };
        if host.is_empty() {
            return Err("escribe la dirección del servidor".into());
        }
        let fine = |c: char| c.is_ascii_alphanumeric() || "._:%-".contains(c);
        if !host.chars().all(fine) || host.starts_with(['-', '.']) {
            return Err(format!("«{host}» no es una dirección válida"));
        }
        let port = match port {
            "" => kind.port(),
            p => p.parse().ok().filter(|p| *p > 0).ok_or("el puerto no es válido")?,
        };
        let typed = if user.trim().is_empty() { decoded(who) } else { user.trim().to_owned() };
        let (domain, user) = match typed.split_once([';', '\\']) {
            Some((d, u)) if kind == Kind::Smb => (d.to_owned(), u.to_owned()),
            _ => (String::new(), typed),
        };
        if user.starts_with('-') || user.chars().any(char::is_control) || kind == Kind::Sftp && user.contains([' ', '\\', '@']) {
            return Err("ese nombre de usuario no es válido".into());
        }
        let path = decoded(path.trim_matches('/'));
        let (share, folder) = match kind {
            Kind::Smb => path.split_once('/').map_or((&*path, ""), |(a, b)| (a, b)),
            Kind::Sftp => ("", &*path),
        };
        if share.chars().any(char::is_control) {
            return Err("esa carpeta no es válida".into());
        }
        Ok(Self { kind, host: host.to_lowercase(), port, user, domain, share: share.into(), folder: folder.into() })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let get = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let kind = if v["kind"] == "sftp" { Kind::Sftp } else { Kind::Smb };
        let host = get("host");
        (!host.is_empty()).then(|| Self {
            port: v["port"].as_u64().and_then(|p| p.try_into().ok()).unwrap_or(kind.port()),
            kind,
            host,
            user: get("user"),
            domain: get("domain"),
            share: get("share"),
            folder: get("folder"),
        })
    }

    fn json(&self) -> Value {
        json!({ "kind": self.kind.name(), "host": self.host, "port": self.port, "user": self.user, "domain": self.domain,
            "share": self.share, "folder": self.folder })
    }

    /// Always the same for the same place, whatever was typed.
    fn id(&self) -> String {
        let user = if self.user.is_empty() { String::new() } else { format!("{}@", uri::encode(self.user.as_bytes())) };
        let port = if self.port == self.kind.port() { String::new() } else { format!(":{}", self.port) };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        format!("{}://{user}{host}{port}/{}", self.kind.name(), uri::encode(self.share.to_lowercase().as_bytes()))
    }

    fn name(&self) -> &str {
        if self.share.is_empty() { &self.host } else { &self.share }
    }

    fn port_text(&self) -> String {
        if self.port == self.kind.port() { String::new() } else { self.port.to_string() }
    }

    fn is(&self, m: &gvfs::Mount) -> bool {
        let same = |k: &str, v: &str| m.field(k).eq_ignore_ascii_case(v);
        let host = |k: &str| m.field(k).trim_start_matches('[').trim_end_matches(']').eq_ignore_ascii_case(&self.host);
        let port = same("port", &self.port_text()) || same("port", &self.port.to_string());
        let user = self.user.is_empty() || same("user", &self.user);
        port && user
            && match self.kind {
                Kind::Smb => m.kind == "smb-share" && host("server") && fold(m.field("share")) == fold(&self.share),
                Kind::Sftp => m.kind == "sftp" && host("host"),
            }
    }

    /// Of something already mounted, perhaps by another program.
    fn of(m: &gvfs::Mount) -> Option<Self> {
        let kind = match &*m.kind {
            "smb-share" => Kind::Smb,
            "sftp" => Kind::Sftp,
            _ => return None,
        };
        let (host, port) = m.server()?;
        let get = |k: &str| m.field(k).to_owned();
        Some(Self { kind, host, port, user: get("user"), domain: get("domain"), share: get("share"), folder: String::new() })
    }
}

fn file() -> PathBuf {
    config().join("illogical-impulse/servidores.json")
}

fn known() -> Vec<Server> {
    items(&read_json(&file()).unwrap_or_default()).filter_map(Server::from_json).collect()
}

fn remember(s: &Server) -> Res {
    let _turn = lock("servers");
    let mut all = known();
    match all.iter_mut().find(|o| o.id() == s.id()) {
        Some(o) if o == s => return Ok(()),
        Some(o) => *o = s.clone(),
        None => all.push(s.clone()),
    }
    write_json(&file(), &all.iter().map(Server::json).collect())
}

/// Servers that are remembered and those that are connected, by whom ever.
pub fn list(mounts: &[gvfs::Mount]) -> Vec<Value> {
    let mut all = known();
    let saved = all.len();
    for m in mounts {
        if let Some(s) = Server::of(m).filter(|_| !all.iter().any(|s| s.is(m))) {
            all.push(s);
        }
    }
    let one = |(i, s): (usize, &Server)| {
        let m = mounts.iter().find(|m| s.is(m));
        json!({
            "id": s.id(), "kind": s.kind.name(), "name": s.name(), "host": s.host, "user": s.user, "saved": i < saved,
            "uri": m.map(|m| uri::of(&m.path)), "start": m.map(|m| uri::of(&start(m, s))),
        })
    };
    let mut out: Vec<Value> = all.iter().enumerate().map(one).collect();
    // Of another kind (WebDAV, FTP…), which other programs may have opened.
    let others = mounts.iter().filter(|m| m.kind != "mtp" && Server::of(m).is_none());
    out.extend(others.map(|m| {
        let u = uri::of(&m.path);
        json!({ "id": u, "kind": m.kind, "name": m.name, "host": "", "user": "", "saved": false, "uri": u, "start": uri::of(&uri::clean(&m.start)) })
    }));
    out
}

fn start(m: &gvfs::Mount, s: &Server) -> PathBuf {
    if s.folder.is_empty() { uri::clean(&m.start) } else { m.path.join(s.folder.trim_start_matches('/')) }
}

fn find(id: &str) -> Res<Server> {
    known().into_iter().find(|s| s.id() == id).ok_or_else(|| "ese servidor ya no está en la lista".into())
}

/// Connects to what the window asks for. The answer has the address of the folder, or `need` with what is missing:
/// `password`, `share` (with the list of shared folders) or `identity` (with the fingerprint).
pub fn connect(v: &Value) -> Res<Value> {
    let get = |k: &str| v[k].as_str().unwrap_or_default();
    let mut server = match get("server") {
        "" => Server::read(get("address"), if get("kind") == "sftp" { Kind::Sftp } else { Kind::Smb }, get("user"))?,
        id => find(id)?,
    };
    if !get("server").is_empty() && !get("user").is_empty() {
        let who = Server::read(&server.id(), server.kind, get("user"))?;
        (server.user, server.domain) = (who.user, who.domain);
    }
    if !get("share").is_empty() {
        server.share = get("share").into();
    }
    let mut login = gvfs::Login::default();
    (login.user, login.domain) = (server.user.clone(), server.domain.clone());
    login.password = get("password").into();
    let c = gvfs::session()?;
    let mounted =
        || gvfs::mounts(&c).into_iter().find(|m| server.is(m) && (server.kind == Kind::Sftp || !server.share.is_empty()));
    if mounted().is_none() {
        let known = server.kind == Kind::Sftp && !known_keys(&server)?.is_empty();
        match server.kind {
            Kind::Sftp if !known => {
                if let Some(question) = introduce(&server, get("trust"))? {
                    return Ok(question);
                }
            }
            _ => remote::reach(&server.host, server.port, Duration::from_secs(5))?,
        }
        if server.kind == Kind::Smb && server.share.is_empty() {
            return shares(&server, &login);
        }
        match gvfs::mount(&spec(&server).iter().map(|(k, v)| (*k, &**v)).collect::<Vec<_>>(), login) {
            Ok(()) if v["save"] == true && !get("password").is_empty() => save(&server, get("password").to_owned()),
            Ok(()) => {}
            Err(Trouble::Password) => return Ok(json!({ "need": "password" })),
            Err(Trouble::Wrong) => return Ok(json!({ "need": "password", "wrong": true })),
            Err(Trouble::Busy(_)) => return Err("el servidor está ocupado".into()),
            Err(Trouble::Other(e)) => {
                if known && let Some(refusal) = changed(&server)? {
                    return Ok(refusal);
                }
                return Err(format!("no se ha podido conectar con «{}»: {e}", server.host));
            }
        }
        remote::clean(super::ops::remove_quietly);
    }
    let m = mounted().ok_or_else(|| format!("«{}» no responde", server.host))?;
    settled(&m.path);
    remember(&server)?;
    Ok(json!({ "uri": uri::of(&m.path), "start": uri::of(&start(&m, &server)) }))
}

/// For a moment after coming back, the folder of gvfs still answers for the connection that is gone.
fn settled(path: &PathBuf) {
    let _flight = remote::enter([path]);
    for _ in 0..50 {
        match fs::metadata(path) {
            Err(e) if e.raw_os_error() == Some(libc::EIO) => std::thread::sleep(Duration::from_millis(100)),
            _ => return,
        }
    }
}

/// How the keyring knows the password of a server, which is also where gvfs looks for it.
fn secret(s: &Server) -> Vec<String> {
    let port = s.port_text();
    let fields = [("protocol", s.kind.name()), ("server", &s.host), ("user", &s.user), ("domain", &s.domain), ("port", &port)];
    fields.into_iter().filter(|f| !f.1.is_empty()).flat_map(|(k, v)| [k.to_owned(), v.to_owned()]).collect()
}

/// Keeps the password in the keyring. If it is closed, it asks for its own password: nobody waits for it.
fn save(s: &Server, password: String) {
    let who = if s.user.is_empty() { s.host.clone() } else { format!("{} · {}", s.host, s.user) };
    let mut args = vec!["store".to_owned(), "--label".into(), who];
    args.extend(secret(s));
    std::thread::spawn(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if let Err(e) = feed(Duration::from_secs(300), "secret-tool", &args, password.as_bytes()) {
            eprintln!("liminal: la contraseña no se ha guardado: {e}");
        }
    });
}

fn spec(s: &Server) -> Vec<(&'static str, String)> {
    let host = if s.host.contains(':') { format!("[{}]", s.host) } else { s.host.clone() };
    let mut v = match s.kind {
        // gvfs compares the names of shared folders in lower case.
        Kind::Smb => {
            vec![("type", "smb-share".into()), ("server", host), ("share", s.share.to_lowercase()), ("domain", s.domain.clone())]
        }
        Kind::Sftp => vec![("type", "sftp".into()), ("host", host)],
    };
    v.extend([("user", s.user.clone()), ("port", s.port_text())]);
    v
}

/// Connects again what was mounted with that name, with the password that the keyring has.
pub fn revive(mount: &OsStr) -> Res {
    if remote::present().contains(mount) {
        return Ok(());
    }
    let text = mount.to_string_lossy();
    if text.starts_with("mtp:") {
        return Err("el móvil ya no está conectado".into());
    }
    let same = |s: &&Server| {
        let fields: Vec<String> =
            spec(s).into_iter().filter(|(k, v)| *k != "type" && !v.is_empty()).map(|(k, v)| format!("{k}={v}")).collect();
        let kind = if s.kind == Kind::Smb { "smb-share:" } else { "sftp:" };
        text.strip_prefix(kind).is_some_and(|t| {
            let has: Vec<String> = t.split(',').map(decoded).collect();
            fields.iter().all(|f| has.contains(f))
        })
    };
    let all = known();
    let lost = || format!("se ha perdido la conexión con «{}»", remote::host_of(&text));
    let r = connect(&json!({ "server": all.iter().find(same).ok_or_else(lost)?.id() }))?;
    if r["uri"].is_string() { Ok(()) } else { Err(lost()) }
}

pub fn disconnect(id: &str, force: bool) -> Result<(), Trouble> {
    let c = gvfs::session().map_err(Trouble::Other)?;
    let server = find(id).ok();
    let fits = |m: &gvfs::Mount| match &server {
        Some(s) => s.is(m),
        None => uri::of(&m.path) == id || Server::of(m).is_some_and(|s| s.id() == id),
    };
    match gvfs::mounts(&c).into_iter().find(fits) {
        // Asking a server that is gone to say goodbye would be waiting for nothing.
        Some(m) => {
            let there = m.server().is_none_or(|(h, p)| remote::reach(&h, p, Duration::from_secs(3)).is_ok());
            if there {
                return m.unmount(force);
            }
            m.kill(&c);
            Ok(())
        }
        None => Ok(()),
    }
}

/// Out of the list, with its password and its identity.
pub fn forget(id: &str) -> Res {
    let server = find(id)?;
    disconnect(id, true).ok();
    {
        let _turn = lock("servers");
        write_json(&file(), &known().iter().filter(|s| s.id() != id).map(Server::json).collect())?;
    }
    let mut others = known();
    others.retain(|s| s.kind == server.kind && s.host == server.host && s.port == server.port);
    // The same password opens the other folders of that server.
    if others.iter().all(|s| s.user != server.user) {
        let fields = secret(&server);
        quiet("secret-tool", &[&["clear"], &fields.iter().map(String::as_str).collect::<Vec<_>>()[..]].concat());
    }
    if server.kind == Kind::Sftp && others.is_empty() {
        quiet("ssh-keygen", &["-R", &known_as(&server.host, server.port), "-f", &trusted().to_string_lossy()]);
    }
    Ok(())
}

// ---------------------------------------------------------------- shared folders

/// What a Windows or a NAS shares, or that it wants a password to say it.
fn shares(s: &Server, login: &gvfs::Login) -> Res<Value> {
    let mut c = Command::new("smbclient");
    c.args(["--grepable", "--timeout=10", "--port", &s.port.to_string()]);
    if login.password.is_empty() {
        c.arg("--no-pass");
        if !s.user.is_empty() {
            c.args(["--user", &s.user]);
        }
        c.stdin(Stdio::null());
    } else {
        // By its standard input: it neither shows in the list of processes nor touches the disk.
        let line =
            |k: &str, v: &str| if v.is_empty() { String::new() } else { format!("{k} = {}\n", v.replace(['\n', '\r'], "")) };
        let text = line("username", &s.user) + &line("password", &login.password) + &line("domain", &s.domain);
        c.args(["--authentication-file", "/dev/stdin"]).stdin(input(text.as_bytes())?);
    }
    c.args(["--list", &format!("//{}", s.host)]).env("LC_ALL", "C.UTF-8").stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = run_for(Duration::from_secs(20), &mut c)?;
    let text = [&out.stdout[..], &out.stderr[..]].concat();
    let text = String::from_utf8_lossy(&text);
    let list = shared(&text);
    if !list.is_empty() {
        return Ok(json!({ "need": "share", "shares": list }));
    }
    let denied = ["ACCESS_DENIED", "LOGON_FAILURE", "WRONG_PASSWORD", "NO_SUCH_USER"].iter().any(|e| text.contains(e));
    match () {
        // Without a password, that there is nothing to see means that one is needed.
        () if denied || login.password.is_empty() => Ok(json!({ "need": "password", "wrong": !login.password.is_empty() })),
        () if out.status.success() => Err(format!("«{}» no comparte ninguna carpeta", s.host)),
        _ => Err(format!("«{}» no ha querido decir qué carpetas comparte", s.host)),
    }
}

/// `Disk|Fotos|Las de casa`. Those that end in `$` are for administrators.
fn shared(text: &str) -> Vec<Value> {
    let one = |l: &str| {
        let mut f = l.strip_prefix("Disk|")?.splitn(2, '|');
        let name = f.next().filter(|n| !n.is_empty() && !n.ends_with('$'))?;
        Some(json!({ "name": name, "about": f.next().unwrap_or_default().trim() }))
    };
    text.lines().filter_map(one).collect()
}

// ---------------------------------------------------------------- identity of the servers with SSH

fn trusted() -> PathBuf {
    home().join(".ssh/known_hosts")
}

/// The name that OpenSSH gives them in its list.
fn known_as(host: &str, port: u16) -> String {
    if port == 22 { host.to_owned() } else { format!("[{host}]:{port}") }
}

/// Type and key of each line of `known_hosts`, whatever comes before.
fn keys(text: &str) -> Vec<(String, String)> {
    let one = |l: &str| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let i = f.iter().position(|w| w.starts_with("ssh-") || w.starts_with("ecdsa-") || w.starts_with("sk-"))?;
        Some((f[i].to_owned(), (*f.get(i + 1)?).to_owned()))
    };
    text.lines().filter(|l| !l.starts_with(['#', '@'])).filter_map(one).collect()
}

/// `SHA256:…`, exactly as OpenSSH writes it, to compare it with what the server says of itself.
fn fingerprint(key: &str) -> Option<String> {
    use base64::prelude::*;
    use sha2::{Digest, Sha256};
    let raw = BASE64_STANDARD.decode(key).ok()?;
    Some(format!("SHA256:{}", BASE64_STANDARD_NO_PAD.encode(Sha256::digest(raw))))
}

#[derive(Debug, PartialEq)]
enum Identity {
    Known,
    New,
    Changed,
}

fn compare(before: &[(String, String)], now: &[(String, String)]) -> Identity {
    if before.is_empty() {
        return Identity::New;
    }
    // One of another type is one more; one of the same type with another value is another server.
    let changed = now.iter().any(|(t, k)| before.iter().any(|b| b.0 == *t) && !before.contains(&(t.clone(), k.clone())));
    let same = now.iter().any(|k| before.contains(k));
    if same && !changed { Identity::Known } else { Identity::Changed }
}

/// Those that this user already trusts for that server.
fn known_keys(s: &Server) -> Res<Vec<(String, String)>> {
    let mut look = Command::new("ssh-keygen");
    look.args(["-F", &known_as(&s.host, s.port), "-f"]).arg(trusted());
    look.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    Ok(keys(&String::from_utf8_lossy(&run_for(Duration::from_secs(10), &mut look)?.stdout)))
}

/// Those that the server shows. One type at a time and the best one first: it takes a dim view of whoever connects many
/// times without coming in, and closes the door for a while.
fn shown_keys(s: &Server, types: &[&str]) -> Res<Vec<(String, String)>> {
    for t in types {
        let mut scan = Command::new("ssh-keyscan");
        scan.args(["-T", "6", "-t", t, "-p", &s.port.to_string(), "--", &s.host]).stdin(Stdio::null());
        let out = run_for(Duration::from_secs(15), scan.stdout(Stdio::piped()).stderr(Stdio::null()))?;
        let now = keys(&String::from_utf8_lossy(&out.stdout));
        if !now.is_empty() {
            return Ok(now);
        }
        // Nobody there: asking for another type would only be waiting again.
        remote::reach(&s.host, s.port, Duration::from_secs(5))?;
    }
    Err(format!("«{}» no contesta como un servidor SFTP", s.host))
}

/// The first time: shows the fingerprint, and once the user has accepted that very one, writes the key down. `ssh`
/// checks it when connecting: if another server answered then, it would refuse.
fn introduce(s: &Server, trust: &str) -> Res<Option<Value>> {
    let now = shown_keys(s, &["ed25519", "ecdsa", "rsa"])?;
    let (kind, key) = &now[0];
    let print = fingerprint(key).ok_or("el servidor ha enviado una clave que no se entiende")?;
    if trust != print {
        let kind = kind.trim_start_matches("ssh-").split('-').next().unwrap_or_default().to_uppercase();
        return Ok(Some(json!({ "need": "identity", "host": s.host, "fingerprint": print, "type": kind })));
    }
    let line = format!("{} {kind} {key}\n", known_as(&s.host, s.port));
    trust_key(&line).map_err(|e| format!("no se ha podido guardar la identidad del servidor: {e}"))?;
    Ok(None)
}

/// After a server that was known has not let us in: whether it is because it is another one.
fn changed(s: &Server) -> Res<Option<Value>> {
    let before = known_keys(s)?;
    let types: Vec<&str> = before
        .iter()
        .map(|k| {
            if k.0.contains("ed25519") {
                "ed25519"
            } else if k.0.contains("ecdsa") {
                "ecdsa"
            } else {
                "rsa"
            }
        })
        .collect();
    // If it no longer has any of that type, any other says who it is.
    let Ok(now) = shown_keys(s, &types).or_else(|_| shown_keys(s, &["ed25519", "ecdsa", "rsa"])) else { return Ok(None) };
    let other = compare(&before, &now) == Identity::Changed;
    Ok(other.then(|| json!({ "need": "changed", "host": s.host, "fingerprint": fingerprint(&now[0].1) })))
}

fn trust_key(line: &str) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    let file = trusted();
    if let Some(d) = file.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(d)?;
    }
    let old = fs::read(&file).unwrap_or_default();
    let mut f = fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&file)?;
    if old.last().is_some_and(|b| *b != b'\n') {
        f.write_all(b"\n")?;
    }
    f.write_all(line.as_bytes())
}

// ---------------------------------------------------------------- what there is in the network

/// The computers that announce that they share files: those of Linux, macOS and most NAS through Avahi, and Windows
/// in its own way.
pub fn discover() -> Vec<Value> {
    let own = fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_lowercase();
    let browse = |kind: &str| {
        let mut c = Command::new("avahi-browse");
        c.args(["-t", "-r", "-p", "-k", kind]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        run_for(Duration::from_secs(12), &mut c).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
    };
    let (smb, sftp, windows) = std::thread::scope(|s| {
        let sftp = s.spawn(|| browse("_sftp-ssh._tcp"));
        let windows = s.spawn(windows);
        (browse("_smb._tcp"), sftp.join().unwrap_or_default(), windows.join().unwrap_or_default())
    });
    let mut out: Vec<(Kind, String, String, u16)> = vec![];
    let mut add = |kind: Kind, name: String, host: String, port: u16| {
        let me = host.trim_end_matches(".local").to_lowercase() == own || host.starts_with("localhost");
        if !me && !out.iter().any(|o| o.0 == kind && (o.2 == host || fold(&o.1) == fold(&name))) {
            out.push((kind, name, host, port));
        }
    };
    for (text, kind) in [(smb, Kind::Smb), (sftp, Kind::Sftp)] {
        for (name, host, port) in text.lines().filter_map(announced) {
            add(kind, name, host, port);
        }
    }
    for (name, at) in windows {
        add(Kind::Smb, name, at, 445);
    }
    out.sort_by_key(|o| (fold(&o.1), o.0 == Kind::Sftp));
    out.into_iter()
        .map(|(k, name, host, port)| {
            let s = Server {
                kind: k,
                host,
                port,
                user: String::new(),
                domain: String::new(),
                share: String::new(),
                folder: String::new(),
            };
            json!({ "id": s.id(), "kind": k.name(), "name": name, "host": s.host })
        })
        .collect()
}

/// `=;eth0;IPv4;Nas\032de\032casa;_smb._tcp;local;nas.local;192.168.1.9;445;…`
fn announced(line: &str) -> Option<(String, String, u16)> {
    let f: Vec<&str> = line.splitn(10, ';').collect();
    let ["=", _, _, name, _, _, host, at, port, ..] = f[..] else { return None };
    // Without a name that can be looked up, its number.
    let host = if host.is_empty() { at } else { host };
    Some((crate::commands::system::avahi_text(name), host.to_lowercase(), port.parse().ok()?))
}

/// Windows no longer answers to its old names: it is asked in the way of its own «Network», WS-Discovery. Returns the
/// name and the address of each one.
fn windows() -> Vec<(String, String)> {
    let mut found: HashMap<String, String> = HashMap::new();
    let mut ask = || -> std::io::Result<()> {
        // From the same port: that is the one the firewall lets the answers in through.
        let socket = shared_socket(3702).or_else(|_| UdpSocket::bind("0.0.0.0:0"))?;
        socket.set_multicast_ttl_v4(1)?;
        let id = format!("{:08x}-0000-4000-8000-{:012x}", random(1 << 32), random(1 << 48));
        let text = PROBE.replace("%1", &id);
        for _ in 0..2 {
            // Through cable and through Wi-Fi: on its own it would only go through the one of the internet.
            let sent: Vec<_> =
                own_addresses().into_iter().filter(|a| send_through(&socket, *a, text.as_bytes()).is_ok()).collect();
            if sent.is_empty() {
                return Ok(());
            }
            let end = Instant::now() + Duration::from_millis(1500);
            let mut buf = vec![0; 65536];
            while let Some(left) = end.checked_duration_since(Instant::now()).filter(|l| !l.is_zero()) {
                socket.set_read_timeout(Some(left))?;
                let Ok((n, from)) = socket.recv_from(&mut buf) else { break };
                if let Some(at) = matched(&String::from_utf8_lossy(&buf[..n])) {
                    found.entry(from.ip().to_string()).or_insert(at);
                }
            }
        }
        Ok(())
    };
    if let Err(e) = ask() {
        eprintln!("liminal: equipos con Windows: {e}");
    }
    std::thread::scope(|s| {
        let all: Vec<_> = found.iter().map(|(ip, at)| s.spawn(move || computer(ip, at).map(|n| (n, ip.clone())))).collect();
        all.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    })
}

fn send_through(socket: &UdpSocket, own: Ipv4Addr, text: &[u8]) -> std::io::Result<usize> {
    use std::os::fd::AsRawFd;
    let at = libc::in_addr { s_addr: u32::from(own).to_be() };
    // SAFETY: the descriptor is open and the structure is given with its real size.
    let r = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_IP,
            libc::IP_MULTICAST_IF,
            (&raw const at).cast(),
            size_of::<libc::in_addr>() as u32,
        )
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    socket.send_to(text, "239.255.255.250:3702")
}

/// The address of this computer in each network it is in.
fn own_addresses() -> Vec<Ipv4Addr> {
    let mut out = vec![];
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: the list is only read between asking for it and giving it back, and each address is read as what its
    // family says it is.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return out;
        }
        let mut at = first;
        while let Some(one) = at.as_ref() {
            let on = |flag: libc::c_int| one.ifa_flags & flag as u32 != 0;
            let usable = on(libc::IFF_UP) && on(libc::IFF_MULTICAST) && !on(libc::IFF_LOOPBACK);
            if usable && one.ifa_addr.as_ref().is_some_and(|a| a.sa_family == libc::AF_INET as u16) {
                let address = one.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                out.push(Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr)));
            }
            at = one.ifa_next;
        }
        libc::freeifaddrs(first);
    }
    out
}

/// Several programs may listen on it at the same time.
fn shared_socket(port: u16) -> std::io::Result<UdpSocket> {
    use std::os::fd::FromRawFd;
    // SAFETY: the descriptor is new and only of this socket; the structures are given with their real size.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let socket = UdpSocket::from_raw_fd(fd);
        let on: libc::c_int = 1;
        libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, (&raw const on).cast(), size_of::<libc::c_int>() as u32);
        let mut at: libc::sockaddr_in = std::mem::zeroed();
        (at.sin_family, at.sin_port) = (libc::AF_INET as u16, port.to_be());
        if libc::bind(fd, (&raw const at).cast(), size_of::<libc::sockaddr_in>() as u32) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(socket)
    }
}

const PROBE: &str = r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:wsd="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:wsdp="http://schemas.xmlsoap.org/ws/2006/02/devprof"><soap:Header><wsa:To>urn:schemas-xmlsoap-org:ws:2005:04:discovery</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</wsa:Action><wsa:MessageID>urn:uuid:%1</wsa:MessageID></soap:Header><soap:Body><wsd:Probe><wsd:Types>wsdp:Device</wsd:Types></wsd:Probe></soap:Body></soap:Envelope>"#;

const GET: &str = r#"<?xml version="1.0" encoding="utf-8"?><soap:Envelope xmlns:soap="http://www.w3.org/2003/05/soap-envelope" xmlns:wsa="http://schemas.xmlsoap.org/ws/2004/08/addressing"><soap:Header><wsa:To>%1</wsa:To><wsa:Action>http://schemas.xmlsoap.org/ws/2004/09/transfer/Get</wsa:Action><wsa:MessageID>urn:uuid:%2</wsa:MessageID><wsa:ReplyTo><wsa:Address>http://schemas.xmlsoap.org/ws/2004/08/addressing/role/anonymous</wsa:Address></wsa:ReplyTo><wsa:From><wsa:Address>urn:uuid:%2</wsa:Address></wsa:From></soap:Header><soap:Body/></soap:Envelope>"#;

fn tag(xml: &str, name: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let text = doc.descendants().find(|n| n.tag_name().name() == name)?.text()?.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Its identifier, if it is an answer to our question.
fn matched(xml: &str) -> Option<String> {
    xml.contains("ProbeMatch").then(|| tag(xml, "Address").filter(|a| a.starts_with("urn:uuid:")))?
}

/// The name of a computer, which it says by itself: `CASA-PC/Workgroup:WORKGROUP`. Printers and cameras also answer to
/// this, and they are not computers.
fn computer(ip: &str, id: &str) -> Option<String> {
    let text = GET.replace("%1", id).replace("%2", &format!("{:08x}-0000-4000-8000-{:012x}", random(1 << 32), random(1 << 48)));
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).build().into();
    let url = format!("http://{ip}:5357/{}", id.trim_start_matches("urn:uuid:"));
    let r = agent.post(url).header("Content-Type", "application/soap+xml").send(text.as_bytes()).ok()?;
    let xml = r.into_body().with_config().limit(1 << 20).read_to_string().ok()?;
    let name = tag(&xml, "Computer")?.split('/').next()?.to_owned();
    (!name.is_empty() && name.len() < 64).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses() {
        let read = |a: &str| Server::read(a, Kind::Smb, "").map(|s| (s.id(), s.folder));
        let ok = |a: &str| read(a).unwrap();
        assert_eq!(ok("smb://Ana@NAS.local/Fotos/2026/a%20b"), ("smb://Ana@nas.local/fotos".into(), "2026/a b".into()));
        assert_eq!(ok(r"\\nas\Mis fotos").0, "smb://nas/mis%20fotos");
        assert_eq!(ok("sftp://ana@nas:2222/srv").0, "sftp://ana@nas:2222/");
        assert_eq!(ok(" 192.168.1.9 ").0, "smb://192.168.1.9/");
        assert_eq!(ok("sftp://[fe80::1]:22").0, "sftp://[fe80::1]/");
        for bad in
            ["", "smb://", "-oProxyCommand=x", "nas:0", "nas:x", "ftp://nas", "ana:clave@nas", "na s", "sftp://-x@nas", "$(id)"]
        {
            assert!(read(bad).is_err(), "{bad}");
        }
        let s = Server::read("nas/x", Kind::Smb, r"CASA\Ana").unwrap();
        assert_eq!((&*s.domain, &*s.user), ("CASA", "Ana"));
        assert_eq!(Server::from_json(&s.json()), Some(s));
    }

    #[test]
    fn who_the_server_is() {
        let key = |k: &str| ("ssh-ed25519".to_owned(), k.to_owned());
        let list = keys("# nas SSH-2.0\nnas ssh-ed25519 AAAA\n|1|x=|y= ecdsa-sha2-nistp256 BBBB nota\n@revoked * ssh-rsa CC\n");
        assert_eq!(list, [key("AAAA"), ("ecdsa-sha2-nistp256".into(), "BBBB".into())]);
        assert_eq!(compare(&[], &list), Identity::New);
        assert_eq!(compare(&[key("AAAA")], &list), Identity::Known);
        assert_eq!(compare(&[key("ZZZZ")], &list), Identity::Changed);
        // It no longer has any of the ones it had: whoever wants to pass for it would do that.
        assert_eq!(compare(&[("ssh-rsa".into(), "Q".into())], &[key("AAAA")]), Identity::Changed);
        let known = "AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        assert_eq!(fingerprint(known).unwrap(), "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU");
        assert_eq!((known_as("nas", 22), known_as("nas", 2222)), ("nas".into(), "[nas]:2222".into()));
    }

    #[test]
    fn what_the_network_says() {
        let line = r"=;eth0;IPv4;Nas\032de\032casa;_smb._tcp;local;NAS.local;192.168.1.9;445;";
        assert_eq!(announced(line), Some(("Nas de casa".into(), "nas.local".into(), 445)));
        assert_eq!(announced("+;eth0;IPv4;x;_smb._tcp;local"), None);
        let list = shared("Disk|Fotos|Las de casa\nDisk|C$|\nIPC|IPC$|x\nDisk|Público|\nSMB1 disabled\n");
        assert_eq!(list, [json!({"name": "Fotos", "about": "Las de casa"}), json!({"name": "Público", "about": ""})]);
        let xml = r#"<s:E xmlns:s="a" xmlns:w="b"><w:ProbeMatches><w:ProbeMatch><w:Address>urn:uuid:1-2</w:Address></w:ProbeMatch></w:ProbeMatches></s:E>"#;
        assert_eq!(matched(xml).as_deref(), Some("urn:uuid:1-2"));
        assert_eq!((matched("<a/>"), matched("no es xml")), (None, None));
    }
}
