//! gvfs over D-Bus: what is mounted, mounting and taking out. It is the part of GNOME that turns servers and phones
//! into folders, with a process for each one and nothing running as root.
use crate::util::{Res, processes};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    os::unix::ffi::OsStringExt,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, Proxy, connection::Builder},
    zvariant::{OwnedObjectPath, OwnedValue, Value},
};

const SERVICE: &str = "org.gtk.vfs.Daemon";
const TRACKER: &str = "/org/gtk/vfs/mounttracker";
const TRACKER_FACE: &str = "org.gtk.vfs.MountTracker";
const ASK: &str = "/os/liminal/Archivos";

/// A connection of its own for each task: mounting may take long, and waits for answers to come in through it.
fn connect(limit: Duration) -> zbus::Result<Connection> {
    Builder::session()?.method_timeout(limit).build()
}

pub fn session() -> Res<Connection> {
    connect(Duration::from_secs(5)).map_err(|e| format!("no hay conexión con la sesión (D-Bus): {e}"))
}

type Spec = (Vec<u8>, HashMap<String, OwnedValue>);
#[allow(clippy::type_complexity)] // It is that of gvfs
type Raw = (String, OwnedObjectPath, String, String, String, String, String, String, bool, Vec<u8>, Spec, Vec<u8>);

fn text(mut b: Vec<u8>) -> OsString {
    b.retain(|c| *c != 0);
    OsString::from_vec(b)
}

pub struct Mount {
    owner: String,
    object: OwnedObjectPath,
    pub name: String,
    /// `smb-share`, `sftp`, `mtp`…
    pub kind: String,
    fields: HashMap<String, String>,
    pub path: PathBuf,
    /// Folder of the user inside it.
    pub start: PathBuf,
}

impl Mount {
    fn read(raw: Raw) -> Option<Self> {
        let (owner, object, name, _, _, _, _, _, _, path, (_, fields), start) = raw;
        let fields: HashMap<String, String> = fields
            .into_iter()
            .filter_map(|(k, v)| Some((k, text(Vec::<u8>::try_from(v).ok()?).to_string_lossy().into_owned())))
            .collect();
        let path = PathBuf::from(text(path));
        // Those of trash, recent files, etc. have no folder.
        path.is_absolute().then(|| {
            let start = PathBuf::from(text(start));
            let kind = fields.get("type").cloned().unwrap_or_default();
            Self { owner, object, name, kind, fields, start: path.join(start.strip_prefix("/").unwrap_or(&start)), path }
        })
    }

    pub fn is(&self, name: &OsStr) -> bool {
        self.path.file_name() == Some(name)
    }

    pub fn field(&self, k: &str) -> &str {
        self.fields.get(k).map_or("", String::as_str)
    }

    /// Where to knock to know if it is still there.
    pub fn server(&self) -> Option<(String, u16)> {
        let (host, port) = match &*self.kind {
            "smb-share" | "smb-server" => (self.field("server"), 445),
            "sftp" => (self.field("host"), 22),
            _ => return None,
        };
        let host = host.trim_start_matches('[').trim_end_matches(']').to_owned();
        Some((host, self.field("port").parse().unwrap_or(port)))
    }

    pub fn kill(&self, c: &Connection) {
        let bus = Proxy::new(c, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus");
        let pid = bus.and_then(|p| p.call::<_, _, u32>("GetConnectionUnixProcessID", &(&*self.owner,)));
        let Ok(pid) = pid else { return };
        // Never the service itself, which holds all of them.
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if name.starts_with("gvfsd-") {
            crate::util::signal(pid as i32, libc::SIGKILL);
        }
    }

    /// Who has files of it open, or is copying them. gvfs only knows of the programs that talk to it directly.
    fn users(&self) -> Vec<i32> {
        let inside = |pid: i32| {
            let open = std::fs::read_dir(format!("/proc/{pid}/fd")).into_iter().flatten().flatten();
            open.filter_map(|f| std::fs::read_link(f.path()).ok()).any(|p| p.starts_with(&self.path))
        };
        let path = self.path.to_string_lossy();
        let named =
            |argv: &[String]| argv.first().is_some_and(|a| a.ends_with("gio")) && argv.iter().any(|a| a.starts_with(&*path));
        processes().into_iter().filter(|p| named(&p.2) || inside(p.0)).map(|p| p.0).collect()
    }

    /// Takes it out. `Err(Busy)` if there are files open and `force` is not given.
    pub fn unmount(&self, force: bool) -> Result<(), Trouble> {
        if !force {
            let who = self.users();
            if !who.is_empty() {
                return Err(Trouble::Busy(who));
            }
        }
        let asked = Asked::default();
        let c = serve(Login { asked: asked.clone(), ..Default::default() }, Duration::from_secs(12))?;
        let own = c.unique_name().map(|n| n.to_string()).unwrap_or_default();
        let ask = zbus::zvariant::ObjectPath::try_from(ASK).map_err(|e| Trouble::Other(e.to_string()))?;
        let p = Proxy::new(&c, &*self.owner, &self.object, "org.gtk.vfs.Mount").map_err(|e| Trouble::Other(e.to_string()))?;
        match p.call::<_, _, ()>("Unmount", &(own, ask, u32::from(force))) {
            Ok(()) => Ok(()),
            Err(_) if force => {
                self.kill(&c);
                Ok(())
            }
            Err(e) => Err(asked.trouble().unwrap_or_else(|| Trouble::Other(detail(&e)))),
        }
    }
}

/// Without starting gvfs if nobody uses it yet.
pub fn mounts(c: &Connection) -> Vec<Mount> {
    let bus = Proxy::new(c, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus");
    if !bus.and_then(|p| p.call::<_, _, bool>("NameHasOwner", &(SERVICE,))).unwrap_or(false) {
        return vec![];
    }
    let list = Proxy::new(c, SERVICE, TRACKER, TRACKER_FACE).and_then(|p| p.call::<_, _, Vec<Raw>>("ListMounts2", &(true,)));
    list.unwrap_or_default().into_iter().filter_map(Mount::read).collect()
}

/// Calls `f` whenever something is mounted or taken out.
pub fn watch(f: impl Fn()) -> zbus::Result<()> {
    let c = Connection::session()?;
    let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(TRACKER_FACE)?.path(TRACKER)?.build();
    for _ in MessageIterator::for_match_rule(rule, &c, Some(64))? {
        f();
    }
    Ok(())
}

#[derive(Debug, PartialEq, Clone)]
pub enum Trouble {
    /// It wants a password, or a user, and there is none.
    Password,
    /// The one that was given is not right.
    Wrong,
    /// Programs that are using it.
    Busy(Vec<i32>),
    Other(String),
}

/// What gvfs asked, to know why it ended badly.
#[derive(Clone, Default)]
struct Asked(Arc<Mutex<(u32, Option<Trouble>)>>);

impl Asked {
    fn trouble(&self) -> Option<Trouble> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).1.clone()
    }
}

/// Answers the questions of gvfs: what a file manager would show in a window of its own.
#[derive(Default, Clone)]
pub struct Login {
    pub user: String,
    pub domain: String,
    pub password: String,
    asked: Asked,
}

const ANONYMOUS: u32 = 1 << 4;

#[zbus::interface(name = "org.gtk.vfs.MountOperation")]
impl Login {
    #[allow(clippy::type_complexity)]
    fn ask_password(
        &self,
        _message: String,
        user: String,
        domain: String,
        flags: u32,
    ) -> (bool, bool, String, String, String, bool, u32) {
        let mut asked = self.asked.0.lock().unwrap_or_else(|e| e.into_inner());
        asked.0 += 1;
        let or = |a: &String, b: String| if a.is_empty() { b } else { a.clone() };
        let anonymous = self.user.is_empty() && self.password.is_empty() && flags & ANONYMOUS != 0;
        if asked.0 > 1 || self.password.is_empty() && !anonymous {
            asked.1 = Some(if self.password.is_empty() { Trouble::Password } else { Trouble::Wrong });
            return (true, true, String::new(), String::new(), String::new(), false, 0);
        }
        // The keyring has it until the session ends, to connect again if it is cut. To keep it for longer, the keyring
        // may have to ask something, and here everybody would be waiting for the answer.
        const SESSION: u32 = 1;
        (true, false, self.password.clone(), or(&self.user, user), or(&self.domain, domain), anonymous, SESSION)
    }

    /// The only question there may be is whether to trust an unknown server, and that is never answered here:
    /// [`super::network`] has already checked it, with the key in front of the user.
    fn ask_question(&self, _message: String, _choices: Vec<String>) -> (bool, bool, u32) {
        self.asked.0.lock().unwrap_or_else(|e| e.into_inner()).1 =
            Some(Trouble::Other("no se ha podido comprobar la identidad del servidor".into()));
        (true, true, 0)
    }

    fn show_processes(&self, _message: String, _choices: Vec<String>, pids: Vec<i32>) -> (bool, bool, u32) {
        self.asked.0.lock().unwrap_or_else(|e| e.into_inner()).1 = Some(Trouble::Busy(pids));
        (true, true, 0)
    }

    fn show_unmount_progress(&self, _message: String, _left: i64, _bytes: i64) {}

    fn aborted(&self) -> bool {
        true
    }
}

fn serve(login: Login, limit: Duration) -> Result<Connection, Trouble> {
    let c = Builder::session().and_then(|b| b.method_timeout(limit).serve_at(ASK, login)).and_then(|b| b.build());
    c.map_err(|e| Trouble::Other(format!("no hay conexión con la sesión (D-Bus): {e}")))
}

/// Long enough for a slow server, which has already answered before arriving here.
const PATIENCE: Duration = Duration::from_secs(40);

pub fn mount(spec: &[(&str, &str)], mut login: Login) -> Result<(), Trouble> {
    let asked = Asked::default();
    login.asked = asked.clone();
    let c = serve(login, PATIENCE)?;
    let zero = |s: &str| Value::from([s.as_bytes(), &[0]].concat());
    let fields: HashMap<&str, Value> = spec.iter().filter(|f| !f.1.is_empty()).map(|(k, v)| (*k, zero(v))).collect();
    let ask = zbus::zvariant::ObjectPath::try_from(ASK).map_err(|e| Trouble::Other(e.to_string()))?;
    let own = c.unique_name().map(|n| n.to_string()).unwrap_or_default();
    let p = Proxy::new(&c, SERVICE, TRACKER, TRACKER_FACE).map_err(|e| Trouble::Other(detail(&e)))?;
    match p.call::<_, _, ()>("MountLocation", &((&b"/\0"[..], fields), (own, ask))) {
        Err(e) if !is_mounted(&e) => Err(asked.trouble().unwrap_or_else(|| Trouble::Other(detail(&e)))),
        _ => Ok(()),
    }
}

/// `G_IO_ERROR_ALREADY_MOUNTED`: the text is translated, and the number is not.
fn is_mounted(e: &zbus::Error) -> bool {
    matches!(e, zbus::Error::MethodError(name, _, _) if name.ends_with("io_2derror_2dquark.Code17") || name.ends_with("AlreadyMounted"))
}

fn detail(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, _, _) if name.ends_with("ServiceUnknown") => {
            "falta el programa que conecta con otros equipos (gvfs)".into()
        }
        zbus::Error::MethodError(_, Some(d), _) => d.trim().to_owned(),
        zbus::Error::InputOutput(e) if e.kind() == std::io::ErrorKind::TimedOut => "ha tardado demasiado en contestar".into(),
        _ => e.to_string(),
    }
}
