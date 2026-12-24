//! The window: Wayland spoken directly, with memory that is written like a file.
use crate::{
    app::{App, Effect, Event, Setup},
    downloads,
    keyboard::Keyboard,
    service::Service,
    store,
    theme::{self, Theme},
    ui::Key,
};
use lb_gfx::PixelRect;
use lb_page::protocol::Cursor;
use lb_text::Fonts;
use rustix::{
    event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll},
    fs::{MemfdFlags, inotify, memfd_create},
};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{fd::AsFd, unix::fs::FileExt},
    sync::{
        Arc,
        mpsc::{Receiver, sync_channel},
    },
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::{self, WlBuffer},
        wl_callback::{self, WlCallback},
        wl_compositor::WlCompositor,
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_offer::{self, WlDataOffer},
        wl_data_source::{self, WlDataSource},
        wl_keyboard::{self, KeyState, KeymapFormat, WlKeyboard},
        wl_pointer::{self, Axis, AxisSource, ButtonState, WlPointer},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, Capability, WlSeat},
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
        wl_surface::{self, WlSurface},
    },
};
use wayland_protocols::{
    wp::{
        cursor_shape::v1::client::{
            wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
            wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
        },
        fractional_scale::v1::client::{
            wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
            wp_fractional_scale_v1::{self, WpFractionalScaleV1},
        },
        text_input::zv3::client::{
            zwp_text_input_manager_v3::ZwpTextInputManagerV3,
            zwp_text_input_v3::{self, ZwpTextInputV3},
        },
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    xdg::{
        decoration::zv1::client::{
            zxdg_decoration_manager_v1::ZxdgDecorationManagerV1,
            zxdg_toplevel_decoration_v1::{Mode, ZxdgToplevelDecorationV1},
        },
        shell::client::{
            xdg_surface::{self, XdgSurface},
            xdg_toplevel::{self, XdgToplevel},
            xdg_wm_base::{self, XdgWmBase},
        },
    },
};

const APP: &str = "Liminal Browser";
const NAME: &str = "liminal-browser";
const HTML: &str = "text/html";
const TEXTS: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// Of what is pasted. More than this is not something to write in a page.
const MAX_PASTE: u64 = 16 << 20;
/// What one step of the wheel moves.
const NOTCH: f32 = 100.0;
/// How many events can wait. If they are more, whoever sends them waits.
const EVENTS: usize = 256;
type Failure = Box<dyn std::error::Error>;

struct Buffer {
    wl: WlBuffer,
    /// Where it starts in the memory.
    at: u64,
    free: bool,
    /// What it does not have yet of the last drawings.
    stale: Vec<PixelRect>,
}

#[derive(Default)]
struct Wheel {
    dx: f32,
    dy: f32,
    steps: (f32, f32),
    fingers: bool,
}

struct Window {
    app: App,
    qh: QueueHandle<Self>,
    shm: WlShm,
    surface: WlSurface,
    toplevel: XdgToplevel,
    viewport: Option<WpViewport>,
    seat: Option<WlSeat>,
    pointer: Option<WlPointer>,
    shapes: Option<(WpCursorShapeManagerV1, Option<WpCursorShapeDeviceV1>)>,
    input: Option<(ZwpTextInputManagerV3, Option<ZwpTextInputV3>)>,
    data: Option<(WlDataDeviceManager, Option<WlDataDevice>)>,

    keyboard: Keyboard,
    /// Delay and time between repetitions.
    repeat: Option<(Duration, Duration)>,
    held: Option<(u32, Instant)>,
    /// The last thing the person did: some requests have to say it.
    serial: u32,
    enter: u32,
    cursor: Cursor,
    wheel: Wheel,
    copied: Arc<str>,
    /// The same with its format, if it has any.
    copied_html: Arc<str>,
    offer: Option<(WlDataOffer, Vec<String>)>,
    source: Option<WlDataSource>,
    /// What the input method has said and still has not been confirmed.
    written: String,
    /// What it has for now, and what has been told of it.
    half: String,
    half_told: bool,
    writing: Option<PixelRect>,
    typing_here: bool,

    memory: File,
    pool: Option<WlShmPool>,
    pool_size: (u32, u32),
    buffers: Vec<Buffer>,
    size: (i32, i32),
    asked: (i32, i32),
    scale: f32,
    ready: bool,
    /// The last frame still has not been shown.
    waiting: bool,
    dirty: bool,
    closed: bool,
    post: Arc<dyn Fn(Event) + Send + Sync>,
}

pub fn run(
    service: Arc<Service>,
    target: Option<String>,
    tells: bool,
    apart: bool,
) -> Result<(), Failure> {
    let Some(first) = Instance::take(target.as_deref()) else {
        // The window that was already open takes care of it.
        return Ok(());
    };
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Window>(&connection)?;
    let qh = queue.handle();

    let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
    let (tx, events) = sync_channel::<Event>(EVENTS);
    let bell = wake.clone();
    let post: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |e| {
        // It rings before too: with the queue full, the window has to be awake to make room.
        let _ = rustix::io::write(&*bell, &1u64.to_ne_bytes());
        if tx.send(e).is_ok() {
            let _ = rustix::io::write(&*bell, &1u64.to_ne_bytes());
        }
    });
    first.listen(post.clone());

    let mut app = App::new(Setup {
        service,
        profile: store::profile(),
        fonts: Fonts::system(),
        program: crate::process::program(),
        theme: Theme::plain(true),
        post: post.clone(),
        tells,
        apart,
    });
    app.follow_theme();
    let had = app.restore(target.is_none());
    match &target {
        Some(text) => app.open_text(text, true),
        None if had => {}
        None => {
            app.new_tab(None, true);
        }
    }
    let mut w = Window::new(app, &globals, &qh, post)?;
    w.surface.commit();
    // The colors change in a file that others write: it is told by the system, without looking at it again and again.
    let colors = theme::folder().and_then(|f| {
        let i =
            inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK).ok()?;
        let what = inotify::WatchFlags::MOVED_TO | inotify::WatchFlags::CLOSE_WRITE;
        inotify::add_watch(&i, f, what).ok()?;
        Some(i)
    });

    while !w.closed {
        queue.dispatch_pending(&mut w)?;
        w.receive(&events);
        w.repeat_key();
        let save = w.app.tick();
        w.effects();
        w.tell_writing();
        w.draw()?;
        if w.closed {
            break;
        }
        connection.flush().or_else(|e| match e {
            wayland_client::backend::WaylandError::Io(e)
                if e.kind() == io::ErrorKind::WouldBlock =>
            {
                Ok(())
            }
            e => Err(e),
        })?;
        let Some(guard) = connection.prepare_read() else {
            continue;
        };
        let next = [save, w.held.map(|h| h.1), w.app.next_draw()]
            .into_iter()
            .flatten()
            .min();
        let time = next.map(|n| n.saturating_duration_since(Instant::now()));
        let time = time.and_then(|d| Timespec::try_from(d).ok());
        let server = guard.connection_fd();
        let mut fds = vec![
            PollFd::new(&server, PollFlags::IN),
            PollFd::new(&wake, PollFlags::IN),
        ];
        fds.extend(colors.iter().map(|c| PollFd::new(c, PollFlags::IN)));
        match poll(&mut fds, time.as_ref()) {
            // Time is over: something that depended on it has to be drawn.
            Ok(0) => w.dirty = true,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
        let has = |i: usize| fds.get(i).is_some_and(|f| !f.revents().is_empty());
        let (server, ring, painted) = (has(0), has(1), has(2));
        drop(fds);
        if server {
            match guard.read() {
                Err(wayland_client::backend::WaylandError::Io(e))
                    if e.kind() == io::ErrorKind::WouldBlock => {}
                r => {
                    r?;
                }
            }
        }
        if ring {
            let _ = rustix::io::read(&*wake, &mut [0u8; 8][..]);
        }
        if painted && let Some(c) = &colors {
            let mut data = [0u8; 4096];
            while rustix::io::read(c, &mut data[..]).is_ok_and(|n| n > 0) {}
            w.app.look_at_theme();
            w.dirty = true;
        }
    }
    w.app.close();
    Ok(())
}

impl Window {
    fn new(
        app: App,
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        post: Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Result<Self, Failure> {
        let compositor: WlCompositor = globals.bind(qh, 4..=6, ())?;
        let shm: WlShm = globals.bind(qh, 1..=1, ())?;
        let base: XdgWmBase = globals.bind(qh, 1..=6, ())?;
        let surface = compositor.create_surface(qh, ());
        let toplevel = base.get_xdg_surface(&surface, qh, ()).get_toplevel(qh, ());
        toplevel.set_app_id(NAME.into());
        toplevel.set_title(APP.into());
        toplevel.set_min_size(420, 320);
        // Each one of these is optional.
        if let Ok(d) = globals.bind::<ZxdgDecorationManagerV1, _, _>(qh, 1..=1, ()) {
            d.get_toplevel_decoration(&toplevel, qh, ())
                .set_mode(Mode::ServerSide);
        }
        let viewport = globals
            .bind::<WpViewporter, _, _>(qh, 1..=1, ())
            .ok()
            .map(|v| v.get_viewport(&surface, qh, ()));
        if viewport.is_some()
            && let Ok(f) = globals.bind::<WpFractionalScaleManagerV1, _, _>(qh, 1..=1, ())
        {
            f.get_fractional_scale(&surface, qh, ());
        }
        let mut w = Self {
            app,
            qh: qh.clone(),
            shm,
            surface,
            toplevel,
            viewport,
            seat: None,
            pointer: None,
            shapes: globals.bind(qh, 1..=1, ()).ok().map(|m| (m, None)),
            input: globals.bind(qh, 1..=1, ()).ok().map(|m| (m, None)),
            data: globals.bind(qh, 1..=3, ()).ok().map(|m| (m, None)),
            keyboard: Keyboard::default(),
            repeat: Some((Duration::from_millis(400), Duration::from_millis(33))),
            held: None,
            serial: 0,
            enter: 0,
            cursor: Cursor::Default,
            wheel: Wheel::default(),
            copied: "".into(),
            copied_html: "".into(),
            offer: None,
            source: None,
            written: String::new(),
            half: String::new(),
            half_told: false,
            writing: None,
            typing_here: false,
            memory: File::from(memfd_create(NAME, MemfdFlags::CLOEXEC)?),
            pool: None,
            pool_size: (0, 0),
            buffers: vec![],
            size: (1280, 800),
            asked: (0, 0),
            scale: 1.0,
            ready: false,
            waiting: false,
            dirty: true,
            closed: false,
            post,
        };
        let seat: WlSeat = globals.bind(qh, 5..=8, ())?;
        if let Some((m, d)) = &mut w.data {
            *d = Some(m.get_data_device(&seat, qh, ()));
        }
        if let Some((m, i)) = &mut w.input {
            *i = Some(m.get_text_input(&seat, qh, ()));
        }
        w.seat = Some(seat);
        Ok(w)
    }

    fn receive(&mut self, events: &Receiver<Event>) {
        // With a page that never stops talking, the mouse also has to be attended.
        for e in events.try_iter().take(EVENTS) {
            self.app.event(e);
            self.dirty = true;
        }
    }

    fn key(&mut self, k: Key) {
        self.app.key(k);
        self.dirty = true;
    }

    fn repeat_key(&mut self) {
        let Some((key, at)) = self.held else { return };
        if at > Instant::now() {
            return;
        }
        let every = self.repeat.map_or(Duration::from_millis(33), |r| r.1);
        // If it was busy, the ones that were missed are not written all at once.
        self.held = Some((key, Instant::now() + every));
        let k = self.keyboard.key(key, true, true);
        self.key(k);
    }

    // --- What the application asks for.

    fn effects(&mut self) {
        for e in self.app.effects() {
            self.dirty = true;
            match e {
                Effect::Quit => self.closed = true,
                Effect::Title(name) => {
                    let name: String = name.chars().take(200).collect();
                    let app = APP;
                    self.toplevel.set_title(if name.is_empty() {
                        app.into()
                    } else {
                        format!("{name} — {app}")
                    });
                }
                Effect::Fullscreen(true) => self.toplevel.set_fullscreen(None),
                Effect::Fullscreen(false) => self.toplevel.unset_fullscreen(),
                Effect::Move => {
                    if let Some(s) = &self.seat {
                        self.toplevel._move(s, self.serial);
                    }
                }
                Effect::Cursor(c) => {
                    if c != self.cursor {
                        self.cursor = c;
                        self.show_cursor();
                    }
                }
                Effect::Clipboard(text) => self.copy(text, String::new()),
                Effect::Formatted(text, html) => self.copy(text, html),
                Effect::Paste => self.paste(),
                Effect::OpenFolder(f) => downloads::open_folder(&f),
                Effect::Play(a) => crate::player::open(&a),
                Effect::Pick(n, wanted) => {
                    let post = self.post.clone();
                    // The person takes as long as they want.
                    spawn("elegir", move || {
                        let r = crate::picker::ask(&wanted);
                        if let Err(e) = &r {
                            eprintln!("liminal-browser: {e}");
                        }
                        post(Event::Picked(n, r));
                    });
                }
            }
        }
    }

    fn show_cursor(&self) {
        if self.cursor == Cursor::None {
            if let Some(p) = &self.pointer {
                p.set_cursor(self.enter, None, 0, 0);
            }
        } else if let Some((_, Some(d))) = &self.shapes {
            d.set_shape(self.enter, shape(self.cursor));
        }
    }

    fn copy(&mut self, text: String, html: String) {
        let Some((m, Some(device))) = &self.data else {
            return;
        };
        self.copied = text.into();
        self.copied_html = html.into();
        let source = m.create_data_source(&self.qh, ());
        if !self.copied_html.is_empty() {
            source.offer(HTML.into());
        }
        if !self.copied.is_empty() {
            for t in TEXTS {
                source.offer(t.into());
            }
        }
        device.set_selection(Some(&source), self.serial);
        if let Some(old) = self.source.replace(source) {
            old.destroy();
        }
    }

    fn paste(&mut self) {
        if self.source.is_some() {
            let text = self.copied.clone();
            self.app.paste(&text);
            return;
        }
        let Some((offer, kinds)) = &self.offer else {
            return;
        };
        let Some(kind) = TEXTS.iter().find(|t| kinds.iter().any(|k| k == *t)) else {
            return;
        };
        let Ok((read, write)) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC) else {
            return;
        };
        offer.receive((*kind).into(), write.as_fd());
        let post = self.post.clone();
        // Whoever has it can take its time, or never answer.
        spawn("pegar", move || {
            let mut data = vec![];
            if File::from(read)
                .take(MAX_PASTE)
                .read_to_end(&mut data)
                .is_ok()
            {
                post(Event::Pasted(String::from_utf8_lossy(&data).into_owned()));
            }
        });
    }

    /// Tells the input method where one is writing.
    fn tell_writing(&mut self) {
        let Some((_, Some(input))) = &self.input else {
            return;
        };
        let place = self
            .app
            .caret()
            .filter(|_| self.typing_here)
            .map(|r| PixelRect {
                x: r.x as i32,
                y: r.y as i32,
                width: r.width.max(1.0) as i32,
                height: r.height.max(1.0) as i32,
            });
        if place == self.writing {
            return;
        }
        match place {
            Some(r) => {
                if self.writing.is_none() {
                    input.enable();
                }
                input.set_cursor_rectangle(r.x, r.y, r.width, r.height);
            }
            None => input.disable(),
        }
        input.commit();
        self.writing = place;
    }

    // --- Drawing.

    fn draw(&mut self) -> Result<(), Failure> {
        if !self.ready || self.waiting || !self.dirty {
            return Ok(());
        }
        if !self.buffers.is_empty() && !self.buffers.iter().any(|b| b.free) {
            // Tried again as soon as one is given back.
            return Ok(());
        }
        self.dirty = false;
        let damage = self.app.draw();
        let size = (self.app.pixels().width, self.app.pixels().height);
        if damage.is_empty() && self.pool_size == size {
            self.app.shown();
            return Ok(());
        }
        if self.pool_size != size {
            self.make_buffers(size)?;
        }
        for b in &mut self.buffers {
            add(&mut b.stale, &damage);
        }
        let Some(b) = self.buffers.iter_mut().find(|b| b.free) else {
            return Ok(());
        };
        b.free = false;
        for r in std::mem::take(&mut b.stale) {
            put(&self.memory, b.at, self.app.pixels(), r)?;
        }
        self.surface.attach(Some(&b.wl), 0, 0);
        for r in &damage {
            self.surface.damage_buffer(r.x, r.y, r.width, r.height);
        }
        if let Some(v) = &self.viewport {
            v.set_destination(self.size.0, self.size.1);
        }
        self.surface.frame(&self.qh, ());
        self.surface.commit();
        self.waiting = true;
        Ok(())
    }

    fn make_buffers(&mut self, (w, h): (u32, u32)) -> Result<(), Failure> {
        for b in self.buffers.drain(..) {
            b.wl.destroy();
        }
        if let Some(p) = self.pool.take() {
            p.destroy();
        }
        let one = u64::from(w) * u64::from(h) * 4;
        let (all, stride) = (i32::try_from(one * 2)?, i32::try_from(w * 4)?);
        // Another memory: the last one is still on the screen.
        self.memory = File::from(memfd_create(NAME, MemfdFlags::CLOEXEC)?);
        self.memory.set_len(one * 2)?;
        let pool = self.shm.create_pool(self.memory.as_fd(), all, &self.qh, ());
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: w as i32,
            height: h as i32,
        };
        for i in 0..2 {
            let at = one * i;
            let format = wl_shm::Format::Xrgb8888;
            let wl =
                pool.create_buffer(at as i32, w as i32, h as i32, stride, format, &self.qh, ());
            self.buffers.push(Buffer {
                wl,
                at,
                free: true,
                stale: vec![whole],
            });
        }
        self.pool = Some(pool);
        self.pool_size = (w, h);
        Ok(())
    }

    fn resize(&mut self) {
        self.app
            .resize(self.size.0 as f32, self.size.1 as f32, self.scale);
        self.dirty = true;
    }

    fn turn_wheel(&mut self) {
        let w = std::mem::take(&mut self.wheel);
        let mods = self.keyboard.mods();
        let (dx, dy) = if w.steps != (0.0, 0.0) {
            (w.steps.0 * NOTCH, w.steps.1 * NOTCH)
        } else {
            (w.dx, w.dy)
        };
        if (dx, dy) == (0.0, 0.0) {
            return;
        }
        // What comes in steps is softened; the fingers already move it little by little.
        self.app.wheel(dx, dy, !w.fingers, mods);
        self.dirty = true;
    }
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    let r = std::thread::Builder::new()
        .name(name.into())
        .stack_size(256 << 10)
        .spawn(f);
    if let Err(e) = r {
        eprintln!("liminal-browser: {e}");
    }
}

/// With many pieces, one that has all of them.
fn add(to: &mut Vec<PixelRect>, new: &[PixelRect]) {
    to.extend_from_slice(new);
    if to.len() > 32 {
        let all = to.iter().copied().reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            PixelRect {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        });
        *to = all.into_iter().collect();
    }
}

fn put(memory: &File, at: u64, from: &lb_gfx::Pixmap, r: PixelRect) -> io::Result<()> {
    let w = from.width as usize;
    let (x, y, rw, rh) = (
        r.x as usize,
        r.y as usize,
        r.width as usize,
        r.height as usize,
    );
    let (step, times) = if rw == w {
        (rw * rh, usize::from(rh > 0))
    } else {
        (rw, rh)
    };
    for row in 0..times {
        let start = (y + row) * w + x;
        memory.write_all_at(
            bytemuck::cast_slice(&from.pixels[start..start + step]),
            at + start as u64 * 4,
        )?;
    }
    Ok(())
}

fn shape(c: Cursor) -> Shape {
    match c {
        Cursor::Default | Cursor::None => Shape::Default,
        Cursor::Pointer => Shape::Pointer,
        Cursor::Text => Shape::Text,
        Cursor::Wait => Shape::Wait,
        Cursor::Progress => Shape::Progress,
        Cursor::Help => Shape::Help,
        Cursor::Crosshair => Shape::Crosshair,
        Cursor::Move => Shape::Move,
        Cursor::NotAllowed => Shape::NotAllowed,
        Cursor::Grab => Shape::Grab,
        Cursor::Grabbing => Shape::Grabbing,
        Cursor::ColResize => Shape::ColResize,
        Cursor::RowResize => Shape::RowResize,
        Cursor::EwResize => Shape::EwResize,
        Cursor::NsResize => Shape::NsResize,
        Cursor::NeswResize => Shape::NeswResize,
        Cursor::NwseResize => Shape::NwseResize,
        Cursor::ZoomIn => Shape::ZoomIn,
        Cursor::ZoomOut => Shape::ZoomOut,
    }
}

/// Only one at a time writes the profile. The others give it what they were going to open.
struct Instance(Option<std::os::unix::net::UnixListener>);

impl Instance {
    fn take(target: Option<&str>) -> Option<Self> {
        use std::os::unix::net::{UnixListener, UnixStream};
        let folder = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute());
        let Some(folder) = folder else {
            return Some(Self(None));
        };
        let screen = std::env::var("WAYLAND_DISPLAY")
            .unwrap_or_default()
            .replace('/', "_");
        let path = folder.join(format!("{NAME}-{screen}.sock"));
        if let Ok(mut s) = UnixStream::connect(&path) {
            // A file is relative to where this one was launched.
            let target =
                target.map(|t| crate::address(t).map_or_else(|| t.to_string(), |u| u.to_string()));
            if s.write_all(target.unwrap_or_default().as_bytes()).is_ok() {
                return None;
            }
        }
        let _ = std::fs::remove_file(&path);
        Some(Self(UnixListener::bind(&path).ok()))
    }

    fn listen(self, post: Arc<dyn Fn(Event) + Send + Sync>) {
        let Some(l) = self.0 else { return };
        spawn("otras", move || {
            for s in l.incoming().map_while(Result::ok) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                let mut text = String::new();
                if s.take(64 << 10).read_to_string(&mut text).is_ok() {
                    post(Event::Open(text));
                }
            }
        });
    }
}

// --- What the compositor says.

impl Dispatch<WlRegistry, GlobalListContents> for Window {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

macro_rules! dispatch {
    ($($of:ty, $event:ty => |$w:ident, $proxy:ident, $e:ident| $body:block)*) => { $(
        impl Dispatch<$of, ()> for Window {
            fn event($w: &mut Self, $proxy: &$of, $e: $event, (): &(), _: &Connection, _: &QueueHandle<Self>) $body
        }
    )* };
}

dispatch! {
    XdgWmBase, xdg_wm_base::Event => |_w, base, e| {
        if let xdg_wm_base::Event::Ping { serial } = e {
            base.pong(serial);
        }
    }
    XdgSurface, xdg_surface::Event => |w, surface, e| {
        if let xdg_surface::Event::Configure { serial } = e {
            surface.ack_configure(serial);
            if w.asked.0 > 0 && w.asked.1 > 0 {
                w.size = w.asked;
            }
            w.ready = true;
            w.resize();
        }
    }
    XdgToplevel, xdg_toplevel::Event => |w, _p, e| {
        match e {
            xdg_toplevel::Event::Configure { width, height, states } => {
                w.asked = (width, height);
                let has = |s: xdg_toplevel::State| {
                    states.as_chunks::<4>().0.iter().any(|b| *b == (s as u32).to_ne_bytes())
                };
                w.app.set_visible(!has(xdg_toplevel::State::Suspended));
                w.app.set_fullscreen(has(xdg_toplevel::State::Fullscreen));
            }
            xdg_toplevel::Event::Close => w.closed = true,
            _ => {}
        }
    }
    WpFractionalScaleV1, wp_fractional_scale_v1::Event => |w, _p, e| {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e {
            w.scale = (scale as f32 / 120.0).clamp(0.5, 8.0);
            w.resize();
        }
    }
    WlSurface, wl_surface::Event => |_w, _p, _e| {}
    WlCallback, wl_callback::Event => |w, _p, _e| {
        w.waiting = false;
        w.app.shown();
    }
    WlBuffer, wl_buffer::Event => |w, buffer, _e| {
        if let Some(b) = w.buffers.iter_mut().find(|b| b.wl == *buffer) {
            b.free = true;
        }
    }
    WlSeat, wl_seat::Event => |w, seat, e| {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e {
            if c.contains(Capability::Pointer) && w.pointer.is_none() {
                let p = seat.get_pointer(&w.qh, ());
                if let Some((m, d)) = &mut w.shapes {
                    *d = Some(m.get_pointer(&p, &w.qh, ()));
                }
                w.pointer = Some(p);
            }
            if c.contains(Capability::Keyboard) {
                seat.get_keyboard(&w.qh, ());
            }
        }
    }
    WlPointer, wl_pointer::Event => |w, _p, e| {
        let mods = w.keyboard.mods();
        match e {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                w.enter = serial;
                w.app.pointer_move(surface_x as f32, surface_y as f32, mods);
                w.show_cursor();
            }
            wl_pointer::Event::Leave { .. } => w.app.pointer_leave(),
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                w.app.pointer_move(surface_x as f32, surface_y as f32, mods);
            }
            wl_pointer::Event::Button { serial, button, state, .. } => {
                w.serial = serial;
                // From `linux/input-event-codes.h`: left, right, middle, back and forward.
                let button = match button {
                    0x110 => 0,
                    0x111 => 2,
                    0x112 => 1,
                    0x113 | 0x116 => 3,
                    0x114 | 0x115 => 4,
                    _ => return,
                };
                w.app.pointer_button(button, state == WEnum::Value(ButtonState::Pressed), mods);
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(a), value, .. } => {
                match a {
                    Axis::HorizontalScroll => w.wheel.dx += value as f32,
                    _ => w.wheel.dy += value as f32,
                }
                return;
            }
            wl_pointer::Event::AxisSource { axis_source } => {
                w.wheel.fingers = matches!(axis_source, WEnum::Value(AxisSource::Finger | AxisSource::Continuous));
                return;
            }
            wl_pointer::Event::AxisDiscrete { axis: WEnum::Value(a), discrete } => {
                match a {
                    Axis::HorizontalScroll => w.wheel.steps.0 += discrete as f32,
                    _ => w.wheel.steps.1 += discrete as f32,
                }
                return;
            }
            wl_pointer::Event::AxisValue120 { axis: WEnum::Value(a), value120 } => {
                match a {
                    Axis::HorizontalScroll => w.wheel.steps.0 += value120 as f32 / 120.0,
                    _ => w.wheel.steps.1 += value120 as f32 / 120.0,
                }
                return;
            }
            wl_pointer::Event::Frame => return w.turn_wheel(),
            _ => return,
        }
        w.dirty = true;
    }
    WlKeyboard, wl_keyboard::Event => |w, _p, e| {
        match e {
            wl_keyboard::Event::Keymap { format: WEnum::Value(KeymapFormat::XkbV1), fd, size } => {
                let mut map = vec![0; size.min(4 << 20) as usize];
                if File::from(fd).read_exact_at(&mut map, 0).is_ok() {
                    let end = map.iter().position(|b| *b == 0).unwrap_or(map.len());
                    w.keyboard.set_keymap(&map[..end]);
                }
            }
            wl_keyboard::Event::Enter { serial, .. } => {
                w.serial = serial;
                w.app.set_focused(true);
                w.dirty = true;
            }
            wl_keyboard::Event::Leave { .. } => {
                w.held = None;
                w.app.set_focused(false);
                w.dirty = true;
            }
            wl_keyboard::Event::Key { serial, key, state, .. } => {
                w.serial = serial;
                let down = state == WEnum::Value(KeyState::Pressed);
                if down {
                    let wait = w.repeat.filter(|_| w.keyboard.repeats(key));
                    w.held = wait.map(|r| (key, Instant::now() + r.0));
                } else if w.held.is_some_and(|h| h.0 == key) {
                    w.held = None;
                }
                let k = w.keyboard.key(key, down, false);
                w.key(k);
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                w.keyboard.set_modifiers(mods_depressed, mods_latched, mods_locked, group);
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                w.repeat = (rate > 0).then(|| {
                    (Duration::from_millis(delay.max(1) as u64), Duration::from_secs(1) / rate as u32)
                });
            }
            _ => {}
        }
    }
    ZwpTextInputV3, zwp_text_input_v3::Event => |w, input, e| {
        match e {
            zwp_text_input_v3::Event::Enter { .. } => w.typing_here = true,
            zwp_text_input_v3::Event::Leave { .. } => {
                w.typing_here = false;
                if w.writing.take().is_some() {
                    input.disable();
                    input.commit();
                }
            }
            zwp_text_input_v3::Event::CommitString { text } => w.written = text.unwrap_or_default(),
            zwp_text_input_v3::Event::PreeditString { text, .. } => w.half = text.unwrap_or_default(),
            zwp_text_input_v3::Event::Done { .. } => {
                let text = std::mem::take(&mut w.written);
                let half = std::mem::take(&mut w.half);
                if !text.is_empty() {
                    w.app.compose(&text, true);
                    w.half_told = false;
                    w.dirty = true;
                }
                if !half.is_empty() || w.half_told {
                    w.app.compose(&half, false);
                    w.half_told = !half.is_empty();
                    w.dirty = true;
                }
            }
            _ => {}
        }
    }
    WlDataOffer, wl_data_offer::Event => |w, offer, e| {
        if let wl_data_offer::Event::Offer { mime_type } = e
            && let Some((o, kinds)) = &mut w.offer
            && o == offer
            && kinds.len() < 100
        {
            kinds.push(mime_type);
        }
    }
    WlDataSource, wl_data_source::Event => |w, source, e| {
        match e {
            wl_data_source::Event::Send { fd, mime_type } => {
                let html = mime_type == HTML;
                let text = if html { &w.copied_html } else { &w.copied }.clone();
                spawn("copiar", move || {
                    let _ = File::from(fd).write_all(text.as_bytes());
                });
            }
            wl_data_source::Event::Cancelled => {
                source.destroy();
                if w.source.as_ref() == Some(source) {
                    w.source = None;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Window {
    fn event(
        w: &mut Self,
        _: &WlDataDevice,
        e: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            // It says next what kinds it has, and then whether it is the clipboard.
            wl_data_device::Event::DataOffer { id } => {
                if let Some((old, _)) = w.offer.replace((id, vec![])) {
                    old.destroy();
                }
            }
            wl_data_device::Event::Selection { id: None } => {
                if let Some((old, _)) = w.offer.take() {
                    old.destroy();
                }
            }
            _ => {}
        }
    }
    event_created_child!(Window, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ())]);
}

delegate_noop!(Window: ignore WlShm);
delegate_noop!(Window: ignore ZxdgToplevelDecorationV1);
delegate_noop!(Window: WlCompositor);
delegate_noop!(Window: WlShmPool);
delegate_noop!(Window: WlDataDeviceManager);
delegate_noop!(Window: ZxdgDecorationManagerV1);
delegate_noop!(Window: WpFractionalScaleManagerV1);
delegate_noop!(Window: WpViewporter);
delegate_noop!(Window: WpViewport);
delegate_noop!(Window: WpCursorShapeManagerV1);
delegate_noop!(Window: WpCursorShapeDeviceV1);
delegate_noop!(Window: ZwpTextInputManagerV3);
