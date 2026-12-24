//! `--captura`: a page without a window, in an image.
use crate::service::{Desk, Service};
use lb_gfx::Pixmap;
use lb_net::{Cancel, Request, Url};
use lb_page::{
    page::Page,
    protocol::{Answer, Host, Question, ToPage, ToShell, View},
};
use lb_text::Fonts;
use std::{
    cell::RefCell,
    collections::VecDeque,
    io,
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    time::{Duration, Instant},
};

pub struct Options {
    pub width: u32,
    pub height: u32,
    /// The whole page, not only what fits in the window.
    pub whole: bool,
    pub scale: f32,
    pub dark: bool,
    /// As much as it is waited for.
    pub time: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            whole: true,
            scale: 1.0,
            dark: false,
            time: Duration::from_secs(30),
        }
    }
}

/// Higher than this it would not fit in memory.
const MAX_HEIGHT: f32 = 20_000.0;

/// Main process and page at once, in the same thread.
struct Alone {
    desk: RefCell<Desk>,
    inbox: Receiver<ToPage>,
    kept: RefCell<VecDeque<ToPage>>,
    told: RefCell<Vec<ToShell>>,
}

impl Host for Alone {
    fn send(&self, message: ToShell) {
        if let Err(m) = self.desk.borrow_mut().handle(message) {
            self.told.borrow_mut().push(m);
        }
    }
    fn ask(&self, question: Question) -> Answer {
        let shown = self.desk.borrow_mut().handle(ToShell::Ask { question });
        // Nobody can press a button.
        if shown.is_err() {
            return Answer::Text { text: None };
        }
        while let Ok(m) = self.inbox.recv() {
            match m {
                ToPage::Answer { answer } => return answer,
                m => self.kept.borrow_mut().push_back(m),
            }
        }
        Answer::Text { text: None }
    }
}

pub struct Session {
    pub page: Page,
    host: Rc<Alone>,
    view: View,
}

impl Session {
    pub fn new(service: Arc<Service>, fonts: Fonts, o: &Options) -> Self {
        let (tx, inbox): (Sender<ToPage>, _) = channel();
        let tx = std::sync::Mutex::new(tx);
        let reply = Arc::new(move |m| {
            let _ = crate::service::lock(&tx).send(m);
        });
        let host = Rc::new(Alone {
            desk: RefCell::new(Desk::new(service, reply)),
            inbox,
            kept: RefCell::default(),
            told: RefCell::default(),
        });
        let view = View {
            width: o.width as f32,
            height: o.height as f32,
            scale: o.scale,
            zoom: 1.0,
            dark: o.dark,
            reduced_motion: true,
            visible: true,
            focused: true,
        };
        Self {
            page: Page::new(host.clone(), fonts, view),
            host,
            view,
        }
    }

    pub fn open(&mut self, response: lb_net::Response) {
        self.host
            .desk
            .borrow_mut()
            .open(1, response, None, (0.0, 0.0), true);
    }

    /// What the page has told the window since the last time.
    pub fn told(&self) -> Vec<ToShell> {
        self.host.told.take()
    }

    pub fn send(&mut self, m: ToPage) {
        self.page.receive(m);
    }

    /// Until it has loaded and what it does at the start has passed. `false`: it did not finish in time.
    pub fn settle(&mut self, time: Duration) -> bool {
        let end = Instant::now() + time;
        let mut quiet = None;
        loop {
            loop {
                // Not in the `while`: what it does can keep more.
                let m = self.host.kept.borrow_mut().pop_front();
                let Some(m) = m else { break };
                self.page.receive(m);
            }
            while let Ok(m) = self.host.inbox.try_recv() {
                self.page.receive(m);
            }
            let next = self.page.turn(true);
            self.page.paint();
            let now = Instant::now();
            if now >= end {
                return false;
            }
            if self.page.is_complete() {
                // Many pages finish drawing themselves in timers right after loading.
                let until = *quiet.get_or_insert(now + Duration::from_millis(100));
                let busy = self
                    .page
                    .world()
                    .is_some_and(|w| !w.state.borrow().pending.is_empty());
                if now >= until && !busy {
                    return true;
                }
            }
            let wait = next
                .map_or(Duration::from_millis(50), |n| {
                    n.saturating_duration_since(now)
                })
                .min(end - now)
                .min(Duration::from_millis(50));
            match self.host.inbox.recv_timeout(wait) {
                Ok(m) => self.page.receive(m),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Shows the whole page.
    pub fn grow(&mut self) {
        let Some(w) = self.page.world().cloned() else {
            return;
        };
        {
            let mut s = w.state.borrow_mut();
            s.relayout();
            let height = s.layout.page_size().height * s.view.zoom;
            s.show_more(height.ceil().clamp(self.view.height, MAX_HEIGHT));
        }
        self.page.paint();
    }
}

pub fn capture(
    service: Arc<Service>,
    fonts: Fonts,
    url: Url,
    o: &Options,
) -> Result<(Session, bool), lb_net::Error> {
    let response = service
        .fetcher
        .fetch(Request::navigate(url), &Cancel::default())?;
    let mut s = Session::new(service, fonts, o);
    s.open(response);
    let done = s.settle(o.time);
    if o.whole {
        s.grow();
        s.settle(Duration::from_secs(5));
    }
    Ok((s, done))
}

pub fn to_image(p: &Pixmap) -> image::RgbImage {
    let mut out = image::RgbImage::new(p.width, p.height);
    for (to, from) in out.pixels_mut().zip(&p.pixels) {
        let [_, r, g, b] = from.to_be_bytes();
        *to = image::Rgb([r, g, b]);
    }
    out
}

pub fn save(p: &Pixmap, path: &Path) -> io::Result<()> {
    to_image(p)
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(io::Error::other)
}
