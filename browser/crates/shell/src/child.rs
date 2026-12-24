//! The process of a page. Its standard input is the socket with the main process, and its output the memory where it
//! draws: that way nothing else has to be passed to it.
use crate::{link, sandbox};
use lb_page::{
    page::Page,
    protocol::{Answer, Host, Question, ToPage, ToShell, View},
};
use lb_text::Fonts;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fs::File,
    io,
    os::{
        fd::AsFd,
        unix::{fs::FileExt, net::UnixStream},
    },
    process::ExitCode,
    rc::Rc,
    time::Instant,
};

pub const OPTION: &str = "--pagina";
/// For the tests: says what can be reached from inside.
pub const CHECK: &str = "--comprobar-aislamiento";

struct Link {
    socket: UnixStream,
    incoming: RefCell<link::Incoming>,
    kept: RefCell<VecDeque<ToPage>>,
    closed: Cell<bool>,
}

impl Link {
    /// Without waiting beyond `until`; `None` waits for as long as it takes.
    fn receive(&self, until: Option<Instant>) -> Option<ToPage> {
        loop {
            match self.incoming.borrow_mut().take() {
                Ok(Some(m)) => return Some(m),
                Ok(None) => {}
                Err(_) => self.closed.set(true),
            }
            if self.closed.get() || !self.wait(until) {
                return None;
            }
            if !matches!(self.incoming.borrow_mut().read(&mut &self.socket), Ok(true)) {
                self.closed.set(true);
            }
        }
    }

    fn wait(&self, until: Option<Instant>) -> bool {
        loop {
            let left = until.map(|u| u.saturating_duration_since(Instant::now()));
            let time = left.and_then(|l| Timespec::try_from(l).ok());
            let mut fds = [PollFd::new(&self.socket, PollFlags::IN)];
            match poll(&mut fds, time.as_ref()) {
                Ok(n) => return n > 0,
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => {
                    self.closed.set(true);
                    return false;
                }
            }
        }
    }
}

impl Host for Link {
    fn send(&self, message: ToShell) {
        if link::write(&mut &self.socket, &message).is_err() {
            self.closed.set(true);
        }
    }
    fn ask(&self, question: Question) -> Answer {
        self.send(ToShell::Ask { question });
        while let Some(m) = self.receive(None) {
            match m {
                ToPage::Answer { answer } => return answer,
                m => self.kept.borrow_mut().push_back(m),
            }
        }
        Answer::Text { text: None }
    }
}

pub fn run(check: bool) -> ExitCode {
    match start(check) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("liminal-browser: {e}");
            ExitCode::FAILURE
        }
    }
}

fn start(check: bool) -> Result<(), Box<dyn std::error::Error>> {
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let frames = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    // The list of fonts is made before closing: afterwards only the files of the system can be read.
    let fonts = Fonts::system();
    // The same with the local time: `/etc/localtime` cannot be read later.
    lb_js::load_time_zone();
    let walls = sandbox::close(sandbox::Kind::Page)?;
    if check {
        return report(&walls);
    }
    if !walls.files || !walls.calls {
        return Err("no se pudo aislar el proceso de la página".into());
    }
    let link = Rc::new(Link {
        socket,
        incoming: RefCell::default(),
        kept: RefCell::default(),
        closed: Cell::new(false),
    });
    let view = View {
        width: 800.0,
        height: 600.0,
        scale: 1.0,
        zoom: 1.0,
        dark: false,
        reduced_motion: false,
        visible: false,
        focused: false,
    };
    let mut page = Page::new(link.clone(), fonts, view);
    // Whether the main process has already taken the last frame.
    let mut free = true;
    let mut size = 0;
    let mut trim = crate::trim::Trim::default();
    while !link.closed.get() {
        let next = page.turn(free);
        if free
            && let Some(damage) = page.paint()
            && let Some(sent) = page.with_pixels(|p| draw(&frames, &mut size, p, &damage))
        {
            let (width, height) = sent?;
            let damage = damage
                .iter()
                .map(|d| (d.x, (d.y, (d.width, d.height))))
                .collect();
            link.send(ToShell::Frame {
                width,
                height,
                damage,
            });
            free = false;
        }
        let next = trim.quiet(next);
        let kept = link.kept.borrow_mut().pop_front();
        let Some(first) = kept.or_else(|| link.receive(next)) else {
            continue;
        };
        trim.arrived();
        let mut message = Some(first);
        // Everything that has already arrived goes before drawing: with a slow page, ten moves of the mouse are one frame.
        let end = Instant::now() + std::time::Duration::from_millis(8);
        while let Some(m) = message {
            if m == ToPage::Shown {
                free = true;
            }
            page.receive(m);
            if Instant::now() > end {
                break;
            }
            message = link
                .kept
                .borrow_mut()
                .pop_front()
                .or_else(|| link.receive(Some(Instant::now())));
        }
    }
    Ok(())
}

fn draw(
    to: &File,
    size: &mut u64,
    p: &lb_gfx::Pixmap,
    damage: &[lb_gfx::PixelRect],
) -> io::Result<(u32, u32)> {
    let need = u64::from(p.width) * u64::from(p.height) * 4;
    if need != *size {
        to.set_len(need)?;
        *size = need;
    }
    let stride = p.width as usize;
    for d in damage {
        let (x, w) = (d.x.max(0) as usize, d.width.max(0) as usize);
        let rows = d.y.max(0) as usize..(d.y + d.height).max(0) as usize;
        if w == stride {
            let part = &p.pixels[rows.start * stride..rows.end * stride];
            to.write_all_at(bytemuck::cast_slice(part), (rows.start * stride * 4) as u64)?;
            continue;
        }
        for y in rows {
            let at = y * stride + x;
            to.write_all_at(bytemuck::cast_slice(&p.pixels[at..at + w]), (at * 4) as u64)?;
        }
    }
    Ok((p.width, p.height))
}

/// One line for each thing that should be impossible: `no` if it is.
fn report(walls: &sandbox::Walls) -> Result<(), Box<dyn std::error::Error>> {
    let yes = |b: bool| if b { "sí" } else { "no" };
    let tries: [(&str, bool); 7] = [
        ("espacios", walls.namespaces),
        ("leer /etc/passwd", std::fs::read("/etc/passwd").is_ok()),
        (
            "leer la carpeta personal",
            std::fs::read_dir("/home").is_ok(),
        ),
        (
            "escribir en /tmp",
            File::create("/tmp/liminal-browser-prueba").is_ok(),
        ),
        (
            "conectar",
            std::net::TcpStream::connect("127.0.0.1:9")
                .is_err_and(|e| e.kind() == io::ErrorKind::ConnectionRefused),
        ),
        ("socket local", UnixStream::pair().is_ok()),
        (
            "ejecutar",
            std::process::Command::new("/bin/true").status().is_ok(),
        ),
    ];
    for (name, ok) in tries {
        eprintln!("{name}: {}", yes(ok));
    }
    Ok(())
}
