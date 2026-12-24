//! The window without Wayland: the tests press and write in it as a person would.
use lb_page::protocol::{Mods, ToShell};
use lb_shell::{
    app::{App, Effect, Event, Setup},
    capture,
    process::FromPage,
    service::Service,
    theme::Theme,
    ui::Key,
};
use lb_text::Fonts;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};

pub const NONE: Mods = Mods {
    ctrl: false,
    shift: false,
    alt: false,
    logo: false,
};
pub const CTRL: Mods = Mods { ctrl: true, ..NONE };
pub const ALT: Mods = Mods { alt: true, ..NONE };

pub struct Window {
    pub app: App,
    events: Receiver<Event>,
    pub effects: Vec<Effect>,
    pub folder: PathBuf,
    /// What pages and their frames write in the console.
    pub said: Vec<String>,
}

impl Window {
    pub fn new(name: &str, dark: bool, size: (f32, f32)) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&folder);
        Self::again(folder, dark, size)
    }

    /// With the profile that another one left.
    #[allow(dead_code)]
    pub fn again(folder: PathBuf, dark: bool, size: (f32, f32)) -> Self {
        let apart = std::env::var_os("MARCOS_JUNTOS").is_none();
        Self::with(folder, dark, size, apart)
    }

    /// Saying whether the frames of other sites have a process of their own.
    pub fn with(folder: PathBuf, dark: bool, size: (f32, f32), apart: bool) -> Self {
        let program = env!("CARGO_BIN_EXE_liminal-browser").into();
        Self::of(program, folder, dark, size, apart)
    }

    /// The same, with another program in the place of the pages.
    pub fn of(
        program: PathBuf,
        folder: PathBuf,
        dark: bool,
        size: (f32, f32),
        apart: bool,
    ) -> Self {
        let (tx, events) = channel();
        let tx = std::sync::Mutex::new(tx);
        let config = lb_net::Config {
            language: "es".into(),
            ..Default::default()
        };
        let mut app = App::new(Setup {
            service: Service::new(config).unwrap(),
            profile: Some(folder.join("perfil")),
            fonts: Fonts::system(),
            program,
            theme: Theme::plain(dark),
            tells: false,
            apart,
            post: Arc::new(move |e| {
                let _ = tx.lock().unwrap().send(e);
            }),
        });
        app.set_downloads_folder(folder.join("descargas"));
        app.resize(size.0, size.1, 1.0);
        Self {
            app,
            events,
            effects: vec![],
            folder,
            said: vec![],
        }
    }

    /// Goes on until something arrives that is like that, and gives it without telling the window.
    /// `None` if there is a second without anything new.
    #[allow(dead_code)]
    pub fn hold(&mut self, mut f: impl FnMut(&Event) -> bool) -> Option<Event> {
        loop {
            let e = self.events.recv_timeout(Duration::from_secs(1)).ok()?;
            if f(&e) {
                return Some(e);
            }
            self.app.event(e);
            self.app.draw();
            self.app.shown();
        }
    }

    pub fn pump(&mut self, time: Duration) {
        let mut next = self.events.recv_timeout(time).ok();
        while let Some(e) = next {
            if let Event::Page {
                what: FromPage::Message(m) | FromPage::Guest(_, m),
                ..
            } = &e
                && let ToShell::Console { text, .. } = m
            {
                self.said.push(text.clone());
            }
            self.app.event(e);
            next = self.events.try_recv().ok();
        }
        self.app.draw();
        self.app.shown();
        self.effects.extend(self.app.effects());
    }

    /// Goes on until it happens.
    pub fn until(&mut self, what: &str, mut f: impl FnMut(&mut App) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !f(&mut self.app) {
            assert!(Instant::now() < end, "no ocurrió: {what}");
            self.pump(Duration::from_millis(20));
        }
    }

    pub fn loaded(&mut self) {
        self.until("terminar de cargar", |a| {
            a.tab()
                .is_some_and(|t| t.progress == 1.0 && t.drawn && !t.is_loading())
        });
        for _ in 0..5 {
            self.pump(Duration::from_millis(20));
        }
    }

    pub fn key(&mut self, key: &str, mods: Mods) {
        for down in [true, false] {
            let text = if key.chars().count() == 1 && !mods.ctrl {
                key.to_string()
            } else {
                String::new()
            };
            self.app.key(Key {
                down,
                key: key.into(),
                code: String::new(),
                text,
                repeat: false,
                mods,
            });
        }
        self.pump(Duration::from_millis(1));
    }

    pub fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.key(&c.to_string(), NONE);
        }
    }

    pub fn press(&mut self, x: f32, y: f32, button: u8) {
        self.app.pointer_move(x, y, NONE);
        self.app.pointer_button(button, true, NONE);
        self.app.pointer_button(button, false, NONE);
        self.pump(Duration::from_millis(1));
    }

    /// A photo of a page that has closed would look fine to whoever only counts photos.
    pub fn photo(&mut self, name: &str) {
        assert!(
            !self.app.tab().unwrap().crashed,
            "se cerró la página: {name}"
        );
        self.photo_anyway(name);
    }

    pub fn photo_anyway(&mut self, name: &str) {
        for _ in 0..3 {
            self.pump(Duration::from_millis(30));
        }
        let by_parts = self.app.pixels().clone();
        self.app.forget_drawing();
        self.app.draw();
        let whole = self.app.pixels();
        let (w, wrong) = (
            whole.width as usize,
            by_parts
                .pixels
                .iter()
                .zip(&whole.pixels)
                .position(|(a, b)| a != b),
        );
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fotos");
        std::fs::create_dir_all(&folder).unwrap();
        capture::save(whole, &folder.join(format!("{name}.png"))).unwrap();
        println!("{name}: {}", self.app.tab().unwrap().url().unwrap());
        assert_eq!(
            wrong.map(|i| (i % w, i / w)),
            None,
            "{name}: quedó algo viejo en la ventana"
        );
    }

    pub fn url(&self) -> String {
        self.app
            .tab()
            .and_then(|t| t.url())
            .map(|u| u.to_string())
            .unwrap_or_default()
    }
}

pub fn page(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/paginas")
        .join(name);
    path.canonicalize().unwrap().display().to_string()
}
