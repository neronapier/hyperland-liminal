//! The process of a page, seen from the main one.
use crate::{
    child, link, sandbox,
    service::{Desk, Service, lock},
};
use lb_page::protocol::{Input, ToPage, ToShell, Zone};
use rustix::fs::{MemfdFlags, memfd_create};
use std::{
    borrow::Cow,
    collections::{HashMap, VecDeque},
    fs::File,
    io,
    net::Shutdown,
    os::unix::{fs::FileExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

/// Larger than any screen: whoever says more is lying.
const MAX_SIDE: u32 = 16_384;
const MAX_PIXELS: u64 = sandbox::FRAME / 4;
/// With more parts than these, it is quicker to copy it whole.
const MAX_ZONES: usize = 256;
/// Bytes that a page has asked for and does not read. One that does not even read closes.
const MAX_UNREAD: usize = 256 << 20;
/// Files that can come after one touch.
const MAX_FILES: usize = 10;
/// After the person has touched the page, how long it can open tabs.
pub(crate) const ACTIVE: Duration = Duration::from_secs(5);

#[allow(clippy::large_enum_variant)]
pub enum FromPage {
    Message(ToShell),
    /// From one of the pages that it has besides the first.
    Guest(u32, ToShell),
    /// It has ended, by itself or not.
    Gone,
}

pub struct Process {
    child: Child,
    socket: UnixStream,
    out: Arc<Outbox>,
    frames: File,
    pub desk: Desk,
    /// Those of the pages that it has besides the first.
    pub(crate) guests: HashMap<u32, Desk>,
    touched: Option<Instant>,
    pasting: Option<Instant>,
    opened_tab: bool,
    picked: bool,
    files: AtomicUsize,
}

/// What waits to be read by a page. Nobody waits to put something in it, so it has an end.
#[derive(Default)]
struct Outbox {
    inside: Mutex<Unread>,
    more: Condvar,
}

#[derive(Default)]
struct Unread {
    messages: VecDeque<Vec<u8>>,
    bytes: usize,
    closed: bool,
}

impl Outbox {
    /// `false`: the page is no longer worth it.
    fn put(&self, slot: u32, m: &ToPage) -> bool {
        let m = link::packed(slot, m);
        let mut i = lock(&self.inside);
        if i.closed {
            return false;
        }
        i.bytes += m.len();
        if i.bytes > MAX_UNREAD && !i.messages.is_empty() {
            *i = Unread {
                closed: true,
                ..Unread::default()
            };
        } else {
            i.messages.push_back(m);
        }
        self.more.notify_one();
        !i.closed
    }

    fn close(&self) {
        let mut i = lock(&self.inside);
        i.closed = true;
        i.messages.clear();
        self.more.notify_one();
    }

    /// Waits for the next one. `None`: there will not be any more.
    fn take(&self) -> Option<Vec<u8>> {
        let mut i = lock(&self.inside);
        loop {
            if i.closed {
                return None;
            }
            if let Some(m) = i.messages.pop_front() {
                i.bytes -= m.len();
                return Some(m);
            }
            i = self.more.wait(i).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The parts of a frame that have to be copied, without work beyond that of a whole one.
pub fn zones(size: (u32, u32), damage: &[Zone]) -> Cow<'_, [Zone]> {
    let area = |z: &Zone| i64::from(z.1.1.0.max(0)) * i64::from(z.1.1.1.max(0));
    let all = damage.iter().map(area).fold(0, i64::saturating_add);
    if damage.len() > MAX_ZONES || all > 2 * i64::from(size.0) * i64::from(size.1) {
        return vec![(0, (0, (size.0 as i32, size.1 as i32)))].into();
    }
    damage.into()
}

/// What a page process may write in the terminal in its whole life.
const MAX_SAID: usize = 256 << 10;

/// Repeats what a page process says when it fails. It does not have the terminal itself: from it, one could read what the
/// person writes, and what it writes there can be orders for it.
fn repeat(mut from: impl io::Read, mut to: impl io::Write) {
    let (mut left, mut piece) = (MAX_SAID, [0; 4096]);
    while let Ok(n) = from.read(&mut piece) {
        if n == 0 {
            break;
        }
        // Afterwards it is still read, so that the page does not wait.
        let n = n.min(left);
        left -= n;
        let clean: String = String::from_utf8_lossy(&piece[..n])
            .chars()
            .map(|c| if c.is_control() && c != '\n' { '?' } else { c })
            .collect();
        let _ = to.write_all(clean.as_bytes());
    }
}

pub fn program() -> PathBuf {
    // The same program that is running, even if it has just been updated.
    Path::new("/proc/self/exe").into()
}

impl Process {
    /// `post` is called from another thread. If it blocks, the page waits: it cannot fill the memory of this process.
    pub fn start(
        program: &Path,
        service: Arc<Service>,
        post: impl Fn(FromPage) + Send + 'static,
    ) -> io::Result<Self> {
        let (socket, theirs) = UnixStream::pair()?;
        let frames = File::from(memfd_create("liminal-pagina", MemfdFlags::CLOEXEC)?);
        let mut command = Command::new(program);
        command
            .arg(child::OPTION)
            .env_clear()
            .stdin(Stdio::from(std::os::fd::OwnedFd::from(theirs)))
            .stdout(Stdio::from(frames.try_clone()?))
            .stderr(Stdio::piped());
        // Nothing of the person: not even the name of the user, that is in almost all the others.
        command.env(
            "LANG",
            if crate::texts::language() == "es" {
                "es"
            } else {
                "en"
            },
        );
        // Dates are given in the zone that the rest of the programs of the person use.
        if let Some(zone) = std::env::var_os("TZ") {
            command.env("TZ", zone);
        }
        let mut child = command.spawn()?;
        if let Some(said) = child.stderr.take() {
            std::thread::Builder::new()
                .name("avisos".into())
                .stack_size(256 << 10)
                .spawn(move || repeat(said, io::stderr()))?;
        }
        let mut reader = socket.try_clone()?;
        std::thread::Builder::new()
            .name("de-pagina".into())
            .stack_size(256 << 10)
            .spawn(move || {
                let mut incoming = link::Incoming::default();
                'all: while let Ok(true) = incoming.read(&mut reader) {
                    loop {
                        match incoming.take() {
                            Ok(Some((0u32, m))) => post(FromPage::Message(m)),
                            Ok(Some((slot, m))) => post(FromPage::Guest(slot, m)),
                            Ok(None) => break,
                            // It does not speak the protocol: someone else is in there.
                            Err(_) => {
                                eprintln!(
                                    "liminal-browser: una página envió un mensaje que no vale"
                                );
                                break 'all;
                            }
                        }
                    }
                }
                let _ = reader.shutdown(Shutdown::Both);
                post(FromPage::Gone);
            })?;
        let out = Arc::new(Outbox::default());
        let messages = out.clone();
        let mut writer = socket.try_clone()?;
        std::thread::Builder::new()
            .name("a-pagina".into())
            .stack_size(256 << 10)
            .spawn(move || {
                while let Some(m) = messages.take() {
                    if link::write_encoded(&mut writer, &m).is_err() {
                        break;
                    }
                }
                messages.close();
                let _ = writer.shutdown(Shutdown::Both);
            })?;
        let tx = out.clone();
        let desk = Desk::new(
            service,
            Arc::new(move |m| {
                tx.put(0, &m);
            }),
        );
        Ok(Self {
            child,
            socket,
            out,
            frames,
            desk,
            guests: HashMap::new(),
            touched: None,
            pasting: None,
            opened_tab: false,
            picked: false,
            files: AtomicUsize::new(0),
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Why it ended, to say it in the terminal.
    pub fn ending(&mut self) -> String {
        let end = Instant::now() + std::time::Duration::from_millis(50);
        loop {
            match self.child.try_wait() {
                Ok(Some(s)) => return s.to_string(),
                _ if Instant::now() > end => return "seguía en marcha".into(),
                _ => std::thread::sleep(std::time::Duration::from_millis(2)),
            }
        }
    }

    pub fn send(&mut self, m: ToPage) {
        if let ToPage::Input { input } = &m {
            if matches!(input, Input::Down { .. } | Input::Key { down: true, .. }) {
                self.touched = Some(Instant::now());
                self.opened_tab = false;
                self.picked = false;
                self.files.store(0, Ordering::Relaxed);
            }
            if let Input::Key {
                down: true,
                key,
                mods,
                ..
            } = input
                && mods.ctrl
                && key.eq_ignore_ascii_case("v")
            {
                self.pasting = Some(Instant::now());
            }
        }
        self.out.put(0, &m);
    }

    pub(crate) fn send_to(&self, slot: u32, m: &ToPage) {
        self.out.put(slot, m);
    }

    /// Another page in it, still empty.
    pub(crate) fn add_guest(&mut self, slot: u32) -> &mut Desk {
        let tx = self.out.clone();
        let reply = Arc::new(move |m| {
            tx.put(slot, &m);
        });
        let desk = Desk::new(self.desk.service().clone(), reply);
        self.guests.entry(slot).or_insert(desk)
    }

    pub(crate) fn desk_of(&self, slot: u32) -> Option<&Desk> {
        match slot {
            0 => Some(&self.desk),
            n => self.guests.get(&n),
        }
    }

    pub(crate) fn desk_of_mut(&mut self, slot: u32) -> Option<&mut Desk> {
        match slot {
            0 => Some(&mut self.desk),
            n => self.guests.get_mut(&n),
        }
    }

    /// When the person did something in it for the last time.
    pub(crate) fn touched(&self) -> Option<Instant> {
        self.touched
    }

    /// What it has been sent and has not gone out yet.
    pub fn pending(&self) -> usize {
        lock(&self.out.inside).bytes
    }

    /// Whether the person has just done something in it. It is not asked to the page, that could lie.
    pub fn is_active(&self) -> bool {
        self.touched.is_some_and(|t| t.elapsed() < ACTIVE)
    }

    /// One tab for each time that the person touches the page.
    pub fn may_open_tab(&mut self) -> bool {
        self.is_active() && !std::mem::replace(&mut self.opened_tab, true)
    }

    /// One dialog to choose files for each time that the person touches the page.
    pub fn may_pick(&mut self) -> bool {
        self.is_active() && !std::mem::replace(&mut self.picked, true)
    }

    /// Files are not asked for one by one, but they do not come without end either.
    pub fn may_give_file(&self) -> bool {
        self.files.fetch_add(1, Ordering::Relaxed) < MAX_FILES
    }

    /// The clipboard has passwords: a click is not enough, and each time that it is asked for gives it once.
    pub fn may_paste(&mut self) -> bool {
        self.pasting.take().is_some_and(|t| t.elapsed() < ACTIVE)
    }

    /// Copies what has changed of a frame. `pixels` ends up with the size that is said, and only if it is reasonable.
    pub fn read_frame(
        &self,
        size: (u32, u32),
        damage: &[Zone],
        pixels: &mut lb_gfx::Pixmap,
    ) -> io::Result<()> {
        let (w, h) = size;
        let area = u64::from(w) * u64::from(h);
        if area == 0 || w > MAX_SIDE || h > MAX_SIDE || area > MAX_PIXELS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let resized = (pixels.width, pixels.height) != size;
        if resized {
            *pixels = lb_gfx::Pixmap::new(w, h);
        }
        let whole = [(0, (0, (w as i32, h as i32)))];
        for &(x, (y, (dw, dh))) in if resized { &whole } else { damage } {
            let inside = x >= 0 && y >= 0 && dw >= 0 && dh >= 0;
            let ends = (i64::from(x) + i64::from(dw), i64::from(y) + i64::from(dh));
            if !inside || ends.0 > i64::from(w) || ends.1 > i64::from(h) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let (x, y, dw, dh, w) = (x as usize, y as usize, dw as usize, dh as usize, w as usize);
            // Whole rows in one go.
            let (step, times) = if dw == w {
                (w * dh, usize::from(dh > 0))
            } else {
                (dw, dh)
            };
            for row in 0..times {
                let at = (y + row) * w + x;
                let part = &mut pixels.pixels[at..at + step];
                self.frames
                    .read_exact_at(bytemuck::cast_slice_mut(part), (at * 4) as u64)?;
            }
        }
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.out.close();
        let _ = self.socket.shutdown(Shutdown::Both);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_reads_does_not_pile_up() {
        let (out, m) = (
            Outbox::default(),
            ToPage::Internal {
                text: "x".repeat(8 << 20),
            },
        );
        let fit = (0..100).take_while(|_| out.put(0, &m)).count();
        assert!((16..=32).contains(&fit), "{fit}");
        assert!(lock(&out.inside).messages.is_empty() && out.take().is_none());
        // One that reads can receive as much as it wants.
        let out = Outbox::default();
        assert!((0..100).all(|_| out.put(0, &m) && out.take().is_some()));
    }

    #[test]
    fn a_frame_is_not_copied_a_thousand_times() {
        let whole = [(0, (0, (4000, 4000)))];
        assert_eq!(*zones((4000, 4000), &vec![whole[0]; 100_000]), whole);
        assert_eq!(*zones((4000, 4000), &vec![(1, (1, (1, 1))); 1000]), whole);
        let few = [(1, (2, (3, 4))), (5, (6, (7, 8)))];
        assert_eq!(*zones((4000, 4000), &few), few);
    }

    #[test]
    fn what_a_page_says_cannot_give_orders_to_the_terminal() {
        let said = |b: &[u8]| {
            let mut out = vec![];
            repeat(b, &mut out);
            String::from_utf8(out).unwrap()
        };
        assert_eq!(said("falló aquí\n".as_bytes()), "falló aquí\n");
        assert_eq!(
            said("\x1b]52;c;eA==\x07\r\u{9b}2J".as_bytes()),
            "?]52;c;eA==???2J"
        );
        assert_eq!(said(&vec![b'a'; 1 << 20]).len(), MAX_SAID);
    }
}
