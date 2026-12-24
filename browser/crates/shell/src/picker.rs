//! Choosing files, with the dialog of the system: that of its portal, that is asked through D-Bus. Only the main process
//! knows where they are; a page gets their names and what is inside.
use lb_net::Url;
use lb_page::protocol::PickedFile;
use lb_page::wire::Blob;
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

/// Of all those chosen at once: they go through the memory of a page, that is not endless.
pub const MAX_PICKED: u64 = 100 << 20;
const MAX_FILES: usize = 500;
/// A message of the bus. Those that are expected are of a few hundred bytes for each file.
const MAX_MESSAGE: usize = 4 << 20;
const DESKTOP: &str = "/org/freedesktop/portal/desktop";

/// What can be chosen, as the dialog has to show it.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wanted {
    pub title: String,
    pub several: bool,
    /// Patterns like `*.[pP][dD][fF]`.
    pub endings: Vec<String>,
    /// Like `image/*`.
    pub kinds: Vec<String>,
}

/// The `accept` of the element. What is not understood does not count: with nothing left, any file is good.
pub fn accept(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut endings, mut kinds) = (vec![], vec![]);
    let text: String = text.chars().take(4000).collect();
    for a in text.split(',').map(str::trim).take(100) {
        if let Some(e) = a.strip_prefix('.') {
            if !e.is_empty() && e.chars().all(|c| c.is_alphanumeric() || "-_+.".contains(c)) {
                let each = |c: char| {
                    if c.is_ascii_alphabetic() {
                        format!("[{}{}]", c.to_ascii_lowercase(), c.to_ascii_uppercase())
                    } else {
                        c.to_string()
                    }
                };
                endings.push(format!("*.{}", e.chars().map(each).collect::<String>()));
            }
        } else if let Some((a, b)) = a.split_once('/') {
            let good = |s: &str| {
                !s.is_empty()
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-+._".contains(&c))
            };
            if good(a) && (b == "*" || good(b)) {
                kinds.push(format!("{a}/{b}").to_ascii_lowercase());
            }
        }
    }
    (endings, kinds)
}

/// What is inside of the files. An error: they are too big, or one cannot be read.
pub fn read(paths: &[PathBuf]) -> io::Result<Vec<PickedFile>> {
    let (mut left, mut all) = (MAX_PICKED, vec![]);
    for p in paths.iter().take(MAX_FILES) {
        let meta = std::fs::metadata(p)?;
        // Neither a pipe nor a device: they would never end.
        if !meta.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut data = vec![];
        std::fs::File::open(p)?
            .take(left + 1)
            .read_to_end(&mut data)?;
        left = left
            .checked_sub(data.len() as u64)
            .ok_or(io::ErrorKind::FileTooLarge)?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |t| t.as_millis() as u64);
        all.push(PickedFile {
            name: p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            kind: kind(p).into(),
            modified,
            data: Blob(data.into()),
        });
    }
    Ok(all)
}

fn kind(p: &Path) -> &'static str {
    lb_net::mime::from_extension(p)
        .map(|k| k.split(';').next().unwrap_or(k))
        .unwrap_or_default()
}

/// Opens the dialog and waits for as long as the person takes. Empty: they did not want any.
pub fn ask(w: &Wanted) -> io::Result<Vec<PathBuf>> {
    let mut bus = Bus::open()?;
    let me = bus.name.trim_start_matches(':').replace('.', "_");
    // Known before asking: the answer can arrive before that of the call.
    let request = format!("{DESKTOP}/request/{me}/liminal");
    let rule = format!(
        "type='signal',sender='org.freedesktop.portal.Desktop',interface='org.freedesktop.portal.Request',member='Response',path='{request}'"
    );
    let mut b = Out::default();
    b.text(&rule);
    bus.call(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "AddMatch",
        "s",
        &b.0,
    )?;
    bus.call(
        "org.freedesktop.portal.Desktop",
        DESKTOP,
        "org.freedesktop.portal.FileChooser",
        "OpenFile",
        "ssa{sv}",
        &question(w),
    )?;
    // From here on it is the person who takes their time.
    bus.socket.set_read_timeout(None)?;
    loop {
        let m = bus.next()?;
        if m.kind == SIGNAL && m.path == request && m.member == "Response" {
            return chosen(&m.body).ok_or_else(|| io::ErrorKind::InvalidData.into());
        }
    }
}

fn question(w: &Wanted) -> Vec<u8> {
    let mut b = Out::default();
    b.text("");
    b.text(&w.title);
    b.array(8, |b| {
        b.align(8);
        b.text("handle_token");
        b.signature("s");
        b.text("liminal");
        b.align(8);
        b.text("multiple");
        b.signature("b");
        b.number(u32::from(w.several));
        if w.endings.is_empty() && w.kinds.is_empty() {
            return;
        }
        b.align(8);
        b.text("filters");
        b.signature("a(sa(us))");
        let filter = |b: &mut Out, name: &str, all: &[(u32, &String)]| {
            b.align(8);
            b.text(name);
            b.array(8, |b| {
                for (what, pattern) in all {
                    b.align(8);
                    b.number(*what);
                    b.text(pattern);
                }
            });
        };
        b.array(8, |b| {
            let all: Vec<_> = (w.endings.iter().map(|e| (0, e)))
                .chain(w.kinds.iter().map(|k| (1, k)))
                .collect();
            let any = "*".to_string();
            filter(b, crate::texts::t(crate::texts::T::FilesAsked), &all);
            // What a page asks for is only advice.
            filter(b, crate::texts::t(crate::texts::T::FilesAny), &[(0, &any)]);
        });
    });
    b.0
}

/// The body of `Response`: `ua{sv}`.
fn chosen(body: &[u8]) -> Option<Vec<PathBuf>> {
    let mut r = In { data: body, at: 0 };
    if r.number()? != 0 {
        return Some(vec![]);
    }
    let end = r.array(8)?;
    let mut out = vec![];
    while r.at < end {
        r.align(8)?;
        let key = r.text()?;
        let what = r.signature()?;
        if key == "uris" && what == "as" {
            let end = r.array(4)?;
            while r.at < end {
                let path = r.text()?.parse::<Url>().ok()?.to_file_path();
                out.extend(path);
            }
        } else {
            r.skip(&mut what.as_bytes(), 0)?;
        }
    }
    Some(out)
}

const CALL: u8 = 1;
const ANSWER: u8 = 2;
const FAILURE: u8 = 3;
const SIGNAL: u8 = 4;

#[derive(Default)]
struct Message {
    kind: u8,
    path: String,
    member: String,
    answers: u32,
    body: Vec<u8>,
}

struct Bus {
    socket: UnixStream,
    serial: u32,
    name: String,
}

impl Bus {
    fn open() -> io::Result<Self> {
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
        let path = address
            .split(';')
            .find_map(|a| a.strip_prefix("unix:path="))
            .map(|a| PathBuf::from(a.split(',').next().unwrap_or(a)))
            .or_else(|| Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("bus")))
            .ok_or(io::ErrorKind::NotFound)?;
        Self::with(UnixStream::connect(path)?)
    }

    fn with(mut socket: UnixStream) -> io::Result<Self> {
        socket.set_read_timeout(Some(Duration::from_secs(30)))?;
        socket.set_write_timeout(Some(Duration::from_secs(30)))?;
        let user: String = rustix::process::getuid()
            .as_raw()
            .to_string()
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect();
        socket.write_all(format!("\0AUTH EXTERNAL {user}\r\n").as_bytes())?;
        let mut line = vec![];
        while !line.ends_with(b"\r\n") {
            let mut b = [0];
            socket.read_exact(&mut b)?;
            line.push(b[0]);
            if line.len() > 1000 {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        if !line.starts_with(b"OK ") {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        socket.write_all(b"BEGIN\r\n")?;
        let mut bus = Self {
            socket,
            serial: 0,
            name: String::new(),
        };
        let hello = bus.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "Hello",
            "",
            &[],
        )?;
        let mut r = In {
            data: &hello,
            at: 0,
        };
        bus.name = r.text().ok_or(io::ErrorKind::InvalidData)?;
        Ok(bus)
    }

    fn call(
        &mut self,
        to: &str,
        path: &str,
        interface: &str,
        member: &str,
        signature: &str,
        body: &[u8],
    ) -> io::Result<Vec<u8>> {
        self.serial += 1;
        let mut m = Out::default();
        m.0.extend([b'l', CALL, 0, 1]);
        m.number(body.len() as u32);
        m.number(self.serial);
        m.array(8, |m| {
            for (code, kind, text) in [
                (1, "o", path),
                (2, "s", interface),
                (3, "s", member),
                (6, "s", to),
            ] {
                m.align(8);
                m.0.push(code);
                m.signature(kind);
                m.text(text);
            }
            if !signature.is_empty() {
                m.align(8);
                m.0.push(8);
                m.signature("g");
                m.signature(signature);
            }
        });
        m.align(8);
        m.0.extend_from_slice(body);
        self.socket.write_all(&m.0)?;
        loop {
            let m = self.next()?;
            if m.answers == self.serial && m.kind == ANSWER {
                return Ok(m.body);
            }
            if m.answers == self.serial && m.kind == FAILURE {
                let mut r = In {
                    data: &m.body,
                    at: 0,
                };
                return Err(io::Error::other(r.text().unwrap_or_default()));
            }
        }
    }

    fn next(&mut self) -> io::Result<Message> {
        let mut head = [0; 16];
        self.socket.read_exact(&mut head)?;
        let bad = || io::Error::from(io::ErrorKind::InvalidData);
        let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| head[at + i])) as usize;
        let (body, fields) = (number(4), number(12));
        if head[0] != b'l' || body > MAX_MESSAGE || fields > MAX_MESSAGE {
            return Err(bad());
        }
        let mut rest = vec![0; fields.next_multiple_of(8) + body];
        self.socket.read_exact(&mut rest)?;
        let mut m = Message {
            kind: head[1],
            body: rest.split_off(fields.next_multiple_of(8)),
            ..Message::default()
        };
        // The header takes 16 bytes, so the places inside are aligned as from its start.
        let mut r = In { data: &rest, at: 0 };
        while r.at < fields {
            r.fields(&mut m).ok_or_else(bad)?;
        }
        Ok(m)
    }
}

/// What is written, with each thing where the format wants it.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn align(&mut self, to: usize) {
        self.0.resize(self.0.len().next_multiple_of(to), 0);
    }
    fn number(&mut self, n: u32) {
        self.align(4);
        self.0.extend(n.to_le_bytes());
    }
    fn text(&mut self, s: &str) {
        // One with a zero would cut the connection.
        let s = s.replace('\0', "");
        self.number(s.len() as u32);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }
    fn signature(&mut self, s: &str) {
        self.0.push(s.len() as u8);
        self.0.extend(s.as_bytes());
        self.0.push(0);
    }
    fn array(&mut self, each: usize, f: impl FnOnce(&mut Self)) {
        self.number(0);
        let place = self.0.len() - 4;
        self.align(each);
        let start = self.0.len();
        f(self);
        let size = (self.0.len() - start) as u32;
        self.0[place..place + 4].copy_from_slice(&size.to_le_bytes());
    }
}

struct In<'a> {
    data: &'a [u8],
    at: usize,
}

impl In<'_> {
    fn align(&mut self, to: usize) -> Option<()> {
        self.at = self.at.next_multiple_of(to);
        (self.at <= self.data.len()).then_some(())
    }
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let b = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }
    fn number(&mut self) -> Option<u32> {
        self.align(4)?;
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }
    fn text(&mut self) -> Option<String> {
        let n = self.number()? as usize;
        let s = String::from_utf8(self.bytes(n)?.to_vec()).ok()?;
        self.bytes(1)?;
        Some(s)
    }
    fn signature(&mut self) -> Option<String> {
        let n = usize::from(self.bytes(1)?[0]);
        let s = String::from_utf8(self.bytes(n)?.to_vec()).ok()?;
        self.bytes(1)?;
        Some(s)
    }
    /// Where it ends.
    fn array(&mut self, each: usize) -> Option<usize> {
        let n = self.number()? as usize;
        self.align(each)?;
        self.at.checked_add(n).filter(|e| *e <= self.data.len())
    }
    fn fields(&mut self, m: &mut Message) -> Option<()> {
        self.align(8)?;
        let code = self.bytes(1)?[0];
        let what = self.signature()?;
        match (code, what.as_str()) {
            (1, "o") => m.path = self.text()?,
            (3, "s") => m.member = self.text()?,
            (5, "u") => m.answers = self.number()?,
            _ => self.skip(&mut what.as_bytes(), 0)?,
        }
        Some(())
    }
    /// Jumps over a value, and takes its type from the signature.
    fn skip(&mut self, what: &mut &[u8], depth: u32) -> Option<()> {
        if depth > 32 {
            return None;
        }
        let (c, rest) = what.split_first()?;
        *what = rest;
        match c {
            b'y' => drop(self.bytes(1)?),
            b'n' | b'q' => {
                self.align(2)?;
                self.bytes(2)?;
            }
            b'b' | b'i' | b'u' | b'h' => drop(self.number()?),
            b'x' | b't' | b'd' => {
                self.align(8)?;
                self.bytes(8)?;
            }
            b's' | b'o' => drop(self.text()?),
            b'g' => drop(self.signature()?),
            b'v' => {
                let s = self.signature()?;
                self.skip(&mut s.as_bytes(), depth + 1)?;
            }
            b'a' => {
                let each = match what.first()? {
                    b'x' | b't' | b'd' | b'(' | b'{' => 8,
                    _ => 1,
                };
                let n = self.number()? as usize;
                self.align(each)?;
                self.bytes(n)?;
                past(what, depth + 1)?;
            }
            b'(' | b'{' => {
                self.align(8)?;
                while !matches!(what.first()?, b')' | b'}') {
                    self.skip(what, depth + 1)?;
                }
                *what = &what[1..];
            }
            _ => return None,
        }
        Some(())
    }
}

/// One whole type of a signature.
fn past(what: &mut &[u8], depth: u32) -> Option<()> {
    if depth > 32 {
        return None;
    }
    let (c, rest) = what.split_first()?;
    *what = rest;
    match c {
        b'a' => past(what, depth + 1)?,
        b'(' | b'{' => {
            while !matches!(what.first()?, b')' | b'}') {
                past(what, depth + 1)?;
            }
            *what = &what[1..];
        }
        _ => {}
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_page_asks_for() {
        assert_eq!(
            accept(" .PDF, image/*,application/x-7z-compressed, .a b, *, /x, .t'"),
            (
                vec!["*.[pP][dD][fF]".to_string()],
                vec![
                    "image/*".to_string(),
                    "application/x-7z-compressed".to_string()
                ]
            )
        );
    }

    fn response(uris: &[&str]) -> Vec<u8> {
        let mut b = Out::default();
        b.number(0);
        b.array(8, |b| {
            b.align(8);
            b.text("choices");
            b.signature("a(ss)");
            b.array(8, |b| {
                b.align(8);
                b.text("a");
                b.text("b");
            });
            b.align(8);
            b.text("uris");
            b.signature("as");
            b.array(4, |b| uris.iter().for_each(|u| b.text(u)));
        });
        b.0
    }

    #[test]
    fn what_the_portal_answers() {
        let all = response(&[
            "file:///x/una%20foto.png",
            "https://example.com/",
            "file:///y",
        ]);
        let paths = chosen(&all).unwrap();
        assert_eq!(paths, ["/x/una foto.png", "/y"].map(PathBuf::from));
        assert_eq!(chosen(&[1, 0, 0, 0]).unwrap(), Vec::<PathBuf>::new());
        // Cut or changed anywhere, it neither breaks nor waits.
        for n in 0..all.len() {
            chosen(&all[..n]);
            for v in [0, 1, 127, 255] {
                let mut other = all.clone();
                other[n] = v;
                chosen(&other);
            }
        }
        let deep = "a".repeat(200);
        assert!(
            In {
                data: &[0; 64],
                at: 0
            }
            .skip(&mut deep.as_bytes(), 0)
            .is_none()
        );
    }

    /// A bus that says what the real one says, up to the answer of the person.
    #[test]
    fn asks_the_portal() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let bus = std::thread::spawn(move || {
            let mut s = theirs;
            let mut line = vec![];
            while !line.ends_with(b"\r\n") {
                let mut b = [0];
                s.read_exact(&mut b).unwrap();
                line.push(b[0]);
            }
            assert!(line.starts_with(b"\0AUTH EXTERNAL 3"));
            s.write_all(b"OK 0123\r\n").unwrap();
            let mut begin = [0; 7];
            s.read_exact(&mut begin).unwrap();
            let mut side = Bus {
                socket: s,
                serial: 0,
                name: String::new(),
            };
            let m = side.next().unwrap();
            assert_eq!((m.kind, m.member.as_str()), (CALL, "Hello"));
            let mut body = Out::default();
            body.text(":1.7");
            let mut out = Out::default();
            out.0.extend([b'l', ANSWER, 0, 1]);
            out.number(body.0.len() as u32);
            out.number(9);
            out.array(8, |m| {
                m.align(8);
                m.0.push(5);
                m.signature("u");
                m.number(1);
            });
            out.align(8);
            out.0.extend(body.0);
            side.socket.write_all(&out.0).unwrap();
        });
        assert_eq!(Bus::with(ours).unwrap().name, ":1.7");
        bus.join().unwrap();
    }

    #[test]
    fn only_files_and_not_too_big() {
        assert!(read(&["/dev/zero".into()]).is_err());
        assert!(read(&["/".into()]).is_err());
        let me = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let all = read(&[me]).unwrap();
        let sent = String::from_utf8_lossy(&lb_page::wire::encode(&all)).into_owned();
        assert!(!sent.contains(env!("CARGO_MANIFEST_DIR")), "va la carpeta");
        let f = &all[0];
        assert_eq!(f.name, "Cargo.toml");
        assert!(f.modified > 0 && !f.data.0.is_empty());
    }
}
