//! The process of a page. Its standard input is the socket with the main process, and its output the memory where it
//! draws: that way nothing else has to be passed to it. One that has the frames of a site has several pages, each one with
//! its number, and what they draw goes through the socket.
use crate::{link, sandbox};
use lb_page::{
    page::Page,
    protocol::{Answer, Host, Question, ToPage, ToShell, View},
    wire::Blob,
};
use lb_text::Fonts;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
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
    kept: RefCell<VecDeque<(u32, ToPage)>>,
    closed: Cell<bool>,
}

impl Link {
    /// Without waiting beyond `until`; `None` waits for as long as it takes.
    fn receive(&self, until: Option<Instant>) -> Option<(u32, ToPage)> {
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

/// One of the pages of the process.
struct Slot {
    link: Rc<Link>,
    number: u32,
}

impl Host for Slot {
    fn send(&self, message: ToShell) {
        let m = link::packed(self.number, &message);
        if link::write_encoded(&mut &self.link.socket, &m).is_err() {
            self.link.closed.set(true);
        }
    }
    fn ask(&self, question: Question) -> Answer {
        self.send(ToShell::Ask { question });
        while let Some((n, m)) = self.link.receive(None) {
            let gone = n == self.number && m == ToPage::Close;
            match m {
                ToPage::Answer { answer } if n == self.number => return answer,
                m => self.link.kept.borrow_mut().push_back((n, m)),
            }
            if gone {
                break;
            }
        }
        Answer::Text { text: None }
    }
}

struct Seen {
    page: Page,
    /// Whether the main process has already taken the last frame.
    free: bool,
}

/// What has changed of a page inside another, in the order of images and without multiplying.
fn picture(p: &lb_gfx::Pixmap, damage: &[lb_gfx::PixelRect]) -> ToShell {
    let mut out = vec![];
    let mut zones = vec![];
    for d in damage {
        let (x, w) = (d.x.max(0) as usize, d.width.max(0) as usize);
        for y in d.y.max(0) as usize..(d.y + d.height).max(0) as usize {
            let at = y * p.width as usize + x;
            for v in &p.pixels[at..at + w] {
                let a = v >> 24;
                let c = |by: u32| match a {
                    255 => (v >> by) as u8,
                    a => ((v >> by & 255) * 255 / a.max(1)).min(255) as u8,
                };
                out.extend([c(16), c(8), c(0), a as u8]);
            }
        }
        zones.push((d.x, (d.y, (d.width, d.height))));
    }
    ToShell::Picture {
        width: p.width,
        height: p.height,
        damage: zones,
        pixels: Blob(out.into()),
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
    let new = |number| {
        let slot = Slot {
            link: link.clone(),
            number,
        };
        Seen {
            page: Page::new(Rc::new(slot), fonts.clone(), view),
            free: true,
        }
    };
    let mut pages = BTreeMap::from([(0, new(0))]);
    let mut size = 0;
    let mut trim = crate::trim::Trim::default();
    while !link.closed.get() {
        let mut next: Option<Instant> = None;
        for (number, s) in &mut pages {
            let when = s.page.turn(s.free);
            next = next.into_iter().chain(when).min();
            if !s.free {
                continue;
            }
            let Some(damage) = s.page.paint() else {
                continue;
            };
            let host = Slot {
                link: link.clone(),
                number: *number,
            };
            let sent = if *number == 0 {
                let sent = s.page.with_pixels(|p| draw(&frames, &mut size, p, &damage));
                let sent = sent.transpose()?;
                let damage = damage
                    .iter()
                    .map(|d| (d.x, (d.y, (d.width, d.height))))
                    .collect();
                sent.map(|(width, height)| ToShell::Frame {
                    width,
                    height,
                    damage,
                })
            } else {
                s.page.with_pixels(|p| picture(p, &damage))
            };
            if let Some(m) = sent {
                host.send(m);
                s.free = false;
            }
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
        while let Some((number, m)) = message {
            match m {
                ToPage::Close if number != 0 => drop(pages.remove(&number)),
                m => {
                    let s = pages.entry(number).or_insert_with(|| new(number));
                    s.free |= m == ToPage::Shown;
                    s.page.receive(m);
                }
            }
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
/// A photo is opened, as those that are about to be seen, by another thread of this closed process.
fn photo_apart() -> Option<bool> {
    const SIDE: u32 = 200;
    let mut file = vec![];
    let all = image::RgbaImage::from_pixel(SIDE, SIDE, image::Rgba([0, 0, 255, 255]));
    all.write_to(&mut io::Cursor::new(&mut file), image::ImageFormat::Png)
        .ok()?;
    let photo = lb_page::images::decode(&file, "image/png", 1.0, &Fonts::default())?;
    let lb_layout::Content::Pixels(photo) = photo.content else {
        return None;
    };
    let (tx, opened) = std::sync::mpsc::channel();
    let watched = lb_gfx::Image::later(SIDE, SIDE, move || {
        let pixels = photo.pixels();
        let _ = tx.send((std::thread::current().id(), pixels.len()));
        Some(pixels.to_vec())
    });
    let whole = lb_gfx::Rect::new(0.0, 0.0, SIDE as f32, SIDE as f32);
    let list = lb_gfx::DisplayList {
        items: vec![lb_gfx::Item::Image {
            rect: whole,
            source: whole,
            image: watched.into(),
            sampling: lb_gfx::Sampling::Smooth,
        }],
    };
    let mut r = lb_gfx::Renderer::new();
    r.prepare(std::slice::from_ref(&list), SIDE, SIDE, 1.0);
    let (who, len) = opened
        .recv_timeout(std::time::Duration::from_secs(10))
        .ok()?;
    let mut out = lb_gfx::Pixmap::new(SIDE, SIDE);
    r.draw(&list, &mut out, 1.0, None);
    let good = out.pixels.iter().all(|p| *p == 0xff00_00ff);
    Some(good && who != std::thread::current().id() && len == (SIDE * SIDE * 4) as usize)
}

fn report(walls: &sandbox::Walls) -> Result<(), Box<dyn std::error::Error>> {
    let yes = |b: bool| if b { "sí" } else { "no" };
    let tries: [(&str, bool); 9] = [
        ("espacios", walls.namespaces),
        ("espacios, con el disco vacío", walls.root),
        (
            "abrir una foto en otro hilo",
            photo_apart().unwrap_or(false),
        ),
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
