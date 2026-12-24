//! The process of a page, seen from the main one.
use crate::{
    child, link,
    service::{Desk, Service},
};
use lb_page::protocol::{ToPage, ToShell, Zone};
use rustix::fs::{MemfdFlags, memfd_create};
use std::{
    fs::File,
    io,
    net::Shutdown,
    os::unix::{fs::FileExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};

/// Larger than any screen: whoever says more is lying.
const MAX_SIDE: u32 = 16_384;
/// After the person has touched the page, how long it can open tabs.
const ACTIVE: Duration = Duration::from_secs(5);

#[allow(clippy::large_enum_variant)]
pub enum FromPage {
    Message(ToShell),
    /// It has ended, by itself or not.
    Gone,
}

pub struct Process {
    child: Child,
    socket: UnixStream,
    out: Sender<ToPage>,
    frames: File,
    pub desk: Desk,
    touched: Option<Instant>,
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
            .stderr(Stdio::inherit());
        // Nothing of the person: not even the name of the user, that is in almost all the others.
        command.env(
            "LANG",
            if crate::texts::language() == "es" {
                "es"
            } else {
                "en"
            },
        );
        let child = command.spawn()?;
        let mut reader = socket.try_clone()?;
        std::thread::Builder::new()
            .name("de-pagina".into())
            .stack_size(256 << 10)
            .spawn(move || {
                let mut incoming = link::Incoming::default();
                'all: while let Ok(true) = incoming.read(&mut reader) {
                    loop {
                        match incoming.take() {
                            Ok(Some(m)) => post(FromPage::Message(m)),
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
        let (out, messages) = channel::<ToPage>();
        let mut writer = socket.try_clone()?;
        std::thread::Builder::new()
            .name("a-pagina".into())
            .stack_size(256 << 10)
            .spawn(move || {
                for m in messages {
                    if link::write(&mut writer, &m).is_err() {
                        break;
                    }
                }
            })?;
        let tx = std::sync::Mutex::new(out.clone());
        let desk = Desk::new(
            service,
            Arc::new(move |m| {
                let _ = crate::service::lock(&tx).send(m);
            }),
        );
        Ok(Self {
            child,
            socket,
            out,
            frames,
            desk,
            touched: None,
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
            use lb_page::protocol::Input;
            if matches!(input, Input::Down { .. } | Input::Key { down: true, .. }) {
                self.touched = Some(Instant::now());
            }
        }
        let _ = self.out.send(m);
    }

    /// Whether the person has just done something in it. It is not asked to the page, that could lie.
    pub fn is_active(&self) -> bool {
        self.touched.is_some_and(|t| t.elapsed() < ACTIVE)
    }

    /// Copies what has changed of a frame. `pixels` ends up with the size that is said, and only if it is reasonable.
    pub fn read_frame(
        &self,
        size: (u32, u32),
        damage: &[Zone],
        pixels: &mut lb_gfx::Pixmap,
    ) -> io::Result<()> {
        let (w, h) = size;
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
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
        let _ = self.socket.shutdown(Shutdown::Both);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
