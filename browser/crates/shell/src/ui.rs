//! What is around the page: how it is drawn and what it does with the mouse and the keyboard.
use crate::{
    address,
    app::{App, DialogFor, Effect},
    downloads::Status,
    icons::Icon,
    line::Line,
    pages, player,
    profile::short,
    texts::{self, T, t, with},
};
use lb_gfx::{Color, DisplayList, PixelRect, Pixmap, Point, Rect, Renderer};
use lb_net::Url;
use lb_page::{
    draw::{Align, Canvas, alpha, contains, mix, overlap, rect, rgb},
    protocol::{Cursor, Edit, Input, Mods, ToPage},
};
use lb_text::Fonts;
use std::time::{Duration, Instant};

const TABS: f32 = 44.0;
const BAR: f32 = 46.0;
const NOTICE: f32 = 34.0;
const RADIUS: f32 = 10.0;
const MAX_TAB: f32 = 230.0;
const MIN_TAB: f32 = 46.0;
const FAMILY: &str = "Google Sans Flex";
const DOUBLE: Duration = Duration::from_millis(400);
const TIP: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    Back,
    Forward,
    Reload,
    Address,
    Site,
    ZoomReset,
    Bookmark,
    Downloads,
    Menu,
    Notice,
    Suggestion(usize),
    Item(usize),
    FindField,
    FindPrevious,
    FindNext,
    FindClose,
    DialogField,
    Accept,
    Cancel,
    Retry,
    Folder,
    AllDownloads,
    CancelDownload(u64),
    /// Part of something that is over the page: the press ends here.
    Nothing,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Focus {
    #[default]
    Page,
    Address,
    Find,
    Dialog,
    Button(Action),
}

/// What an option of a menu does.
#[derive(Clone, PartialEq, Debug)]
pub enum Do {
    NewTab,
    Reopen,
    Own(&'static str),
    Find,
    Zoom(i32),
    Clear,
    Quit,
    Back,
    Forward,
    Reload,
    Bookmark,
    OpenTab(Url),
    Search(String),
    Copy(String),
    Save(Url),
    Play(player::Address),
    Page(Edit),
    PastePage,
    Line(Edit),
    PasteLine,
}

struct Item {
    text: String,
    keys: &'static str,
    what: Do,
    on: bool,
    /// A line before it.
    apart: bool,
}

fn item(text: impl Into<String>, keys: &'static str, what: Do) -> Item {
    Item {
        text: text.into(),
        keys,
        what,
        on: true,
        apart: false,
    }
}

impl Item {
    fn only_if(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    fn apart(mut self) -> Self {
        self.apart = true;
        self
    }
}

enum Popup {
    /// `at` is its corner: the right one if `right`.
    Menu {
        items: Vec<Item>,
        at: Point,
        right: bool,
        chosen: Option<usize>,
    },
    Site,
    Downloads,
}

/// A key as in the DOM.
#[derive(Clone, Default, Debug)]
pub struct Key {
    pub down: bool,
    pub key: String,
    pub code: String,
    pub text: String,
    pub repeat: bool,
    pub mods: Mods,
}

pub struct Ui {
    fonts: Fonts,
    renderer: Renderer,
    pub scale: f32,
    pub size: (f32, f32),
    window: Pixmap,
    under: DisplayList,
    over: DisplayList,
    spots: Vec<(Rect, Action)>,
    hover: Option<Action>,
    hover_since: Instant,
    pressed: Option<Action>,
    /// A tab that is being dragged.
    dragging: Option<usize>,
    focus: Focus,
    /// The focus was moved with the keyboard: it has to be seen.
    ring: bool,
    address: Option<Line>,
    suggestions: Vec<(String, String)>,
    chosen: Option<usize>,
    find: Option<Line>,
    pub found: Option<(u32, u32)>,
    popup: Option<Popup>,
    notice: bool,
    pointer: Point,
    pub over_page: bool,
    /// Buttons that were pressed on the page: it goes on receiving the mouse until they are released.
    held: u8,
    last_click: Option<(Instant, Point, u8, u8)>,
    pub ctrl: bool,
    pub page_caret: Option<Rect>,
    /// To know which part of a field is being pressed.
    fields: Vec<(Rect, Action, f32)>,
}

impl Ui {
    pub fn new(fonts: &Fonts) -> Self {
        Self {
            fonts: fonts.clone(),
            renderer: Renderer::new(),
            scale: 1.0,
            size: (1280.0, 800.0),
            window: Pixmap::default(),
            under: DisplayList::default(),
            over: DisplayList::default(),
            spots: vec![],
            hover: None,
            hover_since: Instant::now(),
            pressed: None,
            dragging: None,
            focus: Focus::Page,
            ring: false,
            address: None,
            suggestions: vec![],
            chosen: None,
            find: None,
            found: None,
            popup: None,
            notice: true,
            pointer: Point::default(),
            over_page: false,
            held: 0,
            last_click: None,
            ctrl: false,
            page_caret: None,
            fields: vec![],
        }
    }

    pub fn page_has_focus(&self) -> bool {
        self.focus == Focus::Page
    }
    pub fn focus_page(&mut self) {
        self.focus = Focus::Page;
        self.ring = false;
    }
    pub fn focus_dialog(&mut self) {
        self.focus = Focus::Dialog;
        self.popup = None;
    }
    pub fn show_downloads(&mut self) {
        self.popup = Some(Popup::Downloads);
    }
}

/// Lines that fit in `width`.
fn wrap(c: &Canvas, text: &str, width: f32, size: f32, weight: f32) -> Vec<String> {
    let mut out = vec![];
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let longer = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if c.measure(&longer, size, weight) <= width || line.is_empty() {
                line = longer;
            } else {
                out.push(std::mem::replace(&mut line, word.into()));
            }
        }
        out.push(line);
    }
    out
}

impl App {
    fn top(&self) -> f32 {
        if self.fullscreen {
            0.0
        } else {
            TABS + BAR + if self.ui.notice { NOTICE } else { 0.0 }
        }
    }

    pub fn page_rect(&self) -> Rect {
        let (w, h) = self.ui.size;
        let top = self.top().min(h);
        rect(0.0, top, w, h - top)
    }

    pub fn resize(&mut self, width: f32, height: f32, scale: f32) {
        self.ui.size = (width, height);
        self.ui.scale = scale;
        self.send_views();
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        if focused {
            self.look_at_theme();
        } else {
            self.ui.popup = None;
            self.ui.ctrl = false;
        }
        self.send_views();
    }

    /// The compositor also can take it out of there.
    pub fn set_fullscreen(&mut self, full: bool) {
        if self.fullscreen != full {
            self.fullscreen = full;
            self.send_views();
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
        self.send_views();
    }

    // --- Focus and the address bar.

    pub(crate) fn focus_address(&mut self) {
        let url = self
            .tab()
            .and_then(|t| t.shown_url())
            .filter(|u| u.scheme() != "liminal");
        let mut l = Line::new(&url.map(|u| u.to_string()).unwrap_or_default());
        l.select_all();
        self.ui.address = Some(l);
        self.ui.suggestions.clear();
        self.ui.chosen = None;
        self.ui.popup = None;
        self.set_focus(Focus::Address);
    }

    fn set_focus(&mut self, f: Focus) {
        if f != Focus::Address {
            self.ui.address = None;
            self.ui.suggestions.clear();
        }
        self.ui.focus = f;
        self.send_views();
    }

    /// Keeps what was being written, for when this tab is seen again.
    pub(crate) fn leave_address(&mut self) {
        let line = self.ui.address.take().filter(|l| !l.text.is_empty());
        self.ui.suggestions.clear();
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.draft = line;
        }
        self.ui.popup = None;
    }

    pub(crate) fn enter_tab(&mut self) {
        self.ui.found = None;
        self.ui.page_caret = None;
        let draft = self.tabs.get_mut(self.active).and_then(|t| t.draft.take());
        let f = if self.tab().is_some_and(|t| t.dialog.is_some()) {
            Focus::Dialog
        } else if draft.is_some() {
            Focus::Address
        } else {
            Focus::Page
        };
        self.ui.address = draft;
        self.ui.focus = f;
        self.ui.ring = false;
        if let Some(l) = &self.ui.find {
            let text = l.text.clone();
            self.search(&text, true, false);
        }
        self.send_views();
    }

    pub(crate) fn address_changed(&mut self) {}

    fn suggest(&mut self) {
        let text = self
            .ui
            .address
            .as_ref()
            .map(|l| l.text.trim().to_string())
            .unwrap_or_default();
        self.ui.chosen = None;
        self.ui.suggestions = self.profile.suggest(&text, 6);
    }

    fn accept_address(&mut self, new_tab: bool) {
        let text = match self.ui.chosen.and_then(|i| self.ui.suggestions.get(i)) {
            Some((url, _)) => url.clone(),
            None => self
                .ui
                .address
                .as_ref()
                .map(|l| l.text.clone())
                .unwrap_or_default(),
        };
        if text.trim().is_empty() {
            return;
        }
        self.open_text(&text, new_tab);
        self.set_focus(Focus::Page);
    }

    fn line(&mut self) -> Option<&mut Line> {
        match self.ui.focus {
            Focus::Address => self.ui.address.as_mut(),
            Focus::Find => self.ui.find.as_mut(),
            Focus::Dialog => {
                let i = self.active;
                self.tabs.get_mut(i)?.dialog.as_mut()?.field.as_mut()
            }
            _ => None,
        }
    }

    fn line_changed(&mut self) {
        match self.ui.focus {
            Focus::Address => self.suggest(),
            Focus::Find => {
                let text = self
                    .ui
                    .find
                    .as_ref()
                    .map(|l| l.text.clone())
                    .unwrap_or_default();
                self.search(&text, true, false);
            }
            _ => {}
        }
    }

    pub fn paste(&mut self, text: &str) {
        if self.ui.focus == Focus::Page {
            self.tell_page(ToPage::Input {
                input: Input::Text { text: text.into() },
            });
        } else if let Some(l) = self.line() {
            l.insert(text.trim());
            self.line_changed();
        }
    }

    /// Of an input method: what it has for now or, with `done`, what stays.
    pub fn compose(&mut self, text: &str, done: bool) {
        if self.ui.focus == Focus::Page {
            self.tell_page(ToPage::Input {
                input: Input::Compose {
                    text: text.into(),
                    done,
                },
            });
        } else if done {
            self.paste(text);
        }
    }

    fn edit_line(&mut self, e: Edit) {
        let Some(l) = self.line() else { return };
        let copied = l.selected().to_string();
        match e {
            Edit::Undo => l.undo(true),
            Edit::Redo => l.undo(false),
            Edit::SelectAll => l.select_all(),
            Edit::Delete | Edit::Cut => {
                if !copied.is_empty() {
                    l.delete(true, false);
                }
            }
            Edit::Copy => {}
        }
        if matches!(e, Edit::Copy | Edit::Cut) && !copied.is_empty() {
            self.effects.push(Effect::Clipboard(copied));
        }
        if !matches!(e, Edit::Copy | Edit::SelectAll) {
            self.line_changed();
        }
    }

    // --- Searching in the page.

    fn open_find(&mut self) {
        let mut l = self.ui.find.take().unwrap_or_default();
        l.select_all();
        self.ui.find = Some(l);
        self.ui.popup = None;
        self.set_focus(Focus::Find);
    }

    fn close_find(&mut self) {
        self.ui.find = None;
        self.ui.found = None;
        self.search("", true, false);
        self.set_focus(Focus::Page);
    }

    fn search(&mut self, text: &str, forward: bool, again: bool) {
        self.ui.found = None;
        self.tell_page(ToPage::Find {
            text: text.into(),
            forward,
            again,
        });
    }

    fn search_again(&mut self, forward: bool) {
        match self.ui.find.as_ref().map(|l| l.text.clone()) {
            Some(text) => self.search(&text, forward, true),
            None => self.open_find(),
        }
    }

    // --- Menus.

    fn main_menu(&mut self, keyboard: bool) {
        let zoom = self.tab().map_or(1.0, |t| t.zoom);
        let items = vec![
            item(t(T::NewTab), "Ctrl+T", Do::NewTab),
            item(t(T::ReopenTab), "Ctrl+Mayús+T", Do::Reopen),
            item(t(T::History), "Ctrl+H", Do::Own(pages::HISTORY)).apart(),
            item(t(T::Bookmarks), "Ctrl+Mayús+O", Do::Own(pages::BOOKMARKS)),
            item(t(T::Downloads), "Ctrl+J", Do::Own(pages::DOWNLOADS)),
            item(t(T::FindInPage), "Ctrl+F", Do::Find).apart(),
            item(t(T::ZoomIn), "Ctrl++", Do::Zoom(1)),
            item(t(T::ZoomOut), "Ctrl+-", Do::Zoom(-1)),
            item(
                format!("{}: {:.0} %", t(T::Zoom), zoom * 100.0),
                "Ctrl+0",
                Do::Zoom(0),
            )
            .only_if(zoom != 1.0),
            item(t(T::ClearData), "", Do::Clear).apart(),
            item(t(T::Quit), "Ctrl+Q", Do::Quit),
        ];
        let at = Point {
            x: self.ui.size.0 - 8.0,
            y: TABS + BAR - 2.0,
        };
        self.ui.popup = Some(Popup::Menu {
            items,
            at,
            right: true,
            chosen: keyboard.then_some(0),
        });
    }

    pub fn has_menu(&self) -> bool {
        matches!(self.ui.popup, Some(Popup::Menu { .. }))
    }

    pub(crate) fn page_menu(
        &mut self,
        at: (f32, f32),
        [link, image, media]: [Option<Url>; 3],
        selection: String,
        editable: bool,
    ) {
        let mut items = vec![];
        if let Some(l) = link.filter(|l| matches!(l.scheme(), "http" | "https" | "file")) {
            items.push(item(t(T::OpenLinkTab), "", Do::OpenTab(l.clone())));
            items.push(item(t(T::CopyLink), "", Do::Copy(l.to_string())));
            items.push(item(t(T::SaveLink), "", Do::Save(l)));
        }
        if let Some(i) = image.filter(|l| matches!(l.scheme(), "http" | "https")) {
            let first = items.is_empty();
            let open = item(t(T::OpenImage), "", Do::OpenTab(i.clone()));
            items.push(if first { open } else { open.apart() });
            items.push(item(t(T::CopyImage), "", Do::Copy(i.to_string())));
            items.push(item(t(T::SaveImage), "", Do::Save(i)));
        }
        if let Some(a) = media.as_ref().and_then(player::Address::new) {
            let first = items.is_empty();
            let copy = Do::Copy(a.text().into());
            let open = item(t(T::OpenPlayer), "", Do::Play(a)).only_if(player::is_there());
            items.push(if first { open } else { open.apart() });
            items.push(item(t(T::CopyVideo), "", copy));
        }
        let some = !selection.trim().is_empty();
        if editable {
            items.push(item(t(T::Undo), "Ctrl+Z", Do::Page(Edit::Undo)).apart());
            items.push(item(t(T::Redo), "Ctrl+Mayús+Z", Do::Page(Edit::Redo)));
            items.push(
                item(t(T::Cut), "Ctrl+X", Do::Page(Edit::Cut))
                    .only_if(some)
                    .apart(),
            );
        }
        if editable || some {
            let copy = item(t(T::Copy), "Ctrl+C", Do::Page(Edit::Copy)).only_if(some);
            items.push(if editable { copy } else { copy.apart() });
        }
        if editable {
            items.push(item(t(T::Paste), "Ctrl+V", Do::PastePage));
            items.push(item(t(T::Delete), "", Do::Page(Edit::Delete)).only_if(some));
        }
        if some && !editable {
            let words: String = selection
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(200)
                .collect();
            let short: String = words.chars().take(24).collect();
            let shown = if short == words {
                short
            } else {
                format!("{}…", short.trim_end())
            };
            items.push(item(
                with(T::SearchSelection, &[&shown]),
                "",
                Do::Search(words),
            ));
        }
        if items.is_empty() {
            items.push(item(t(T::Back), "Alt+←", Do::Back).only_if(self.can_go(-1)));
            items.push(item(t(T::Forward), "Alt+→", Do::Forward).only_if(self.can_go(1)));
            items.push(item(t(T::Reload), "Ctrl+R", Do::Reload));
            let url = self
                .tab()
                .and_then(|t| t.url())
                .map(|u| u.to_string())
                .unwrap_or_default();
            let text = if self.profile.is_bookmarked(&url) {
                T::Unbookmark
            } else {
                T::Bookmark
            };
            items.push(item(t(text), "Ctrl+D", Do::Bookmark).only_if(!url.starts_with("liminal:")));
        }
        items.push(item(t(T::SelectAll), "Ctrl+A", Do::Page(Edit::SelectAll)).apart());
        let r = self.page_rect();
        let at = Point {
            x: r.x + at.0,
            y: r.y + at.1,
        };
        self.ui.popup = Some(Popup::Menu {
            items,
            at,
            right: false,
            chosen: None,
        });
    }

    fn line_menu(&mut self) {
        let Some(l) = self.line() else { return };
        let some = !l.selected().is_empty();
        let items = vec![
            item(t(T::Undo), "Ctrl+Z", Do::Line(Edit::Undo)),
            item(t(T::Redo), "Ctrl+Mayús+Z", Do::Line(Edit::Redo)),
            item(t(T::Cut), "Ctrl+X", Do::Line(Edit::Cut))
                .only_if(some)
                .apart(),
            item(t(T::Copy), "Ctrl+C", Do::Line(Edit::Copy)).only_if(some),
            item(t(T::Paste), "Ctrl+V", Do::PasteLine),
            item(t(T::SelectAll), "Ctrl+A", Do::Line(Edit::SelectAll)).apart(),
        ];
        self.ui.popup = Some(Popup::Menu {
            items,
            at: self.ui.pointer,
            right: false,
            chosen: None,
        });
    }

    fn choose(&mut self, i: usize) {
        let Some(Popup::Menu { mut items, .. }) = self.ui.popup.take() else {
            return;
        };
        if i >= items.len() || !items[i].on {
            return;
        }
        self.perform(items.swap_remove(i).what);
    }

    pub fn perform(&mut self, what: Do) {
        match what {
            Do::NewTab => {
                self.new_tab(None, true);
            }
            Do::Reopen => self.reopen_tab(),
            Do::Own(p) => self.open_own(p),
            Do::Find => self.open_find(),
            Do::Zoom(by) => self.zoom(by),
            Do::Clear => self.ask_clear(),
            Do::Quit => self.effects.push(Effect::Quit),
            Do::Back => self.go_steps(self.active, -1),
            Do::Forward => self.go_steps(self.active, 1),
            Do::Reload => self.reload(false),
            Do::Bookmark => self.toggle_bookmark(),
            Do::OpenTab(u) => {
                self.new_tab(Some(u), false);
            }
            Do::Search(text) => {
                if let Some(u) = address::search(&text) {
                    self.new_tab(Some(u), true);
                }
            }
            Do::Copy(text) => self.effects.push(Effect::Clipboard(text)),
            Do::Save(u) => self.download(self.active, u, String::new()),
            Do::Play(a) => self.effects.push(Effect::Play(a)),
            Do::Page(e) => self.tell_page(ToPage::Edit { edit: e }),
            Do::PastePage | Do::PasteLine => self.effects.push(Effect::Paste),
            Do::Line(e) => self.edit_line(e),
        }
    }

    // --- Mouse.

    fn spot(&self, p: Point) -> Option<Action> {
        self.ui
            .spots
            .iter()
            .rev()
            .find(|s| contains(s.0, p))
            .map(|s| s.1)
    }

    fn in_page(&self, p: Point) -> Point {
        let r = self.page_rect();
        Point {
            x: p.x - r.x,
            y: p.y - r.y,
        }
    }

    pub fn pointer_move(&mut self, x: f32, y: f32, mods: Mods) {
        let p = Point { x, y };
        self.ui.pointer = p;
        self.ui.ctrl = mods.ctrl;
        if self.ui.held > 0 {
            let q = self.in_page(p);
            self.tell_page(ToPage::Input {
                input: Input::Move {
                    x: q.x,
                    y: q.y,
                    mods,
                },
            });
            return;
        }
        if let Some(Action::Address | Action::FindField | Action::DialogField) = self.ui.pressed {
            self.place_caret(true);
            return;
        }
        let spot = self.spot(p);
        if let Some(from) = self.ui.dragging
            && let Some(Action::Tab(to) | Action::CloseTab(to)) = spot
            && to != from
        {
            self.move_tab(from, to);
            self.ui.dragging = Some(to);
        }
        if spot != self.ui.hover {
            self.ui.hover = spot;
            self.ui.hover_since = Instant::now();
        }
        if let (Some(Action::Item(i)), Some(Popup::Menu { chosen, items, .. })) =
            (spot, &mut self.ui.popup)
        {
            *chosen = Some(i).filter(|i| items[*i].on);
        }
        if let Some(Action::Suggestion(i)) = spot {
            self.ui.chosen = Some(i);
        }
        let over = spot.is_none() && contains(self.page_rect(), p) && self.ui.popup.is_none();
        let before = std::mem::replace(&mut self.ui.over_page, over);
        if over {
            let q = self.in_page(p);
            self.tell_page(ToPage::Input {
                input: Input::Move {
                    x: q.x,
                    y: q.y,
                    mods,
                },
            });
            if !before {
                let cursor = self.tab().map_or(Cursor::Default, |t| t.cursor);
                self.effects.push(Effect::Cursor(cursor));
            }
        } else {
            if before {
                self.tell_page(ToPage::Input {
                    input: Input::Leave,
                });
            }
            let text = matches!(
                spot,
                Some(Action::Address | Action::FindField | Action::DialogField)
            );
            self.effects.push(Effect::Cursor(if text {
                Cursor::Text
            } else {
                Cursor::Default
            }));
        }
    }

    /// A new page does not know where the mouse is.
    pub(crate) fn point_again(&mut self) {
        if self.ui.over_page {
            let (q, mods) = (
                self.in_page(self.ui.pointer),
                Mods {
                    ctrl: self.ui.ctrl,
                    ..Mods::default()
                },
            );
            self.tell_page(ToPage::Input {
                input: Input::Move {
                    x: q.x,
                    y: q.y,
                    mods,
                },
            });
        }
    }

    pub fn pointer_leave(&mut self) {
        self.ui.hover = None;
        if std::mem::take(&mut self.ui.over_page) {
            self.tell_page(ToPage::Input {
                input: Input::Leave,
            });
        }
    }

    pub fn pointer_button(&mut self, button: u8, down: bool, mods: Mods) {
        let p = self.ui.pointer;
        self.ui.ctrl = mods.ctrl;
        let q = self.in_page(p);
        if !down {
            if self.ui.held & (1 << button) != 0 {
                self.ui.held &= !(1 << button);
                self.tell_page(ToPage::Input {
                    input: Input::Up {
                        x: q.x,
                        y: q.y,
                        button,
                        mods,
                    },
                });
                return;
            }
            self.ui.dragging = None;
            let pressed = self.ui.pressed.take();
            if let Some(a) = pressed.filter(|a| self.spot(p) == Some(*a)) {
                match (button, a) {
                    (0, a) => self.act(a, false),
                    (1, Action::Tab(i) | Action::CloseTab(i)) => self.close_tab(i),
                    (1, Action::Suggestion(i)) => {
                        self.ui.chosen = Some(i);
                        self.accept_address(true);
                    }
                    _ => {}
                }
            }
            return;
        }
        let now = Instant::now();
        let clicks = match self.ui.last_click {
            Some((t, o, b, n))
                if b == button
                    && now - t < DOUBLE
                    && (o.x - p.x).abs() + (o.y - p.y).abs() < 6.0 =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.ui.last_click = Some((now, p, button, clicks));
        match button {
            3 => return self.go_steps(self.active, -1),
            4 => return self.go_steps(self.active, 1),
            _ => {}
        }
        let spot = self.spot(p);
        self.ui.ring = false;
        let menu_part = matches!(
            spot,
            Some(
                Action::Item(_)
                    | Action::Nothing
                    | Action::Folder
                    | Action::AllDownloads
                    | Action::CancelDownload(_)
            )
        );
        if self.ui.popup.is_some() && !menu_part {
            let opener = match self.ui.popup {
                Some(Popup::Menu { right: true, .. }) => Some(Action::Menu),
                Some(Popup::Site) => Some(Action::Site),
                Some(Popup::Downloads) => Some(Action::Downloads),
                _ => None,
            };
            self.ui.popup = None;
            // Pressing what opened it only closes it.
            if spot == opener || spot.is_none() {
                return;
            }
        }
        let Some(a) = spot else {
            if contains(self.page_rect(), p) {
                if self.ui.focus != Focus::Page && self.tab().is_some_and(|t| t.dialog.is_none()) {
                    self.set_focus(Focus::Page);
                }
                self.ui.held |= 1 << button;
                self.tell_page(ToPage::Input {
                    input: Input::Down {
                        x: q.x,
                        y: q.y,
                        button,
                        clicks,
                        mods,
                    },
                });
            } else if p.y < TABS && button == 0 {
                // There is no other bar to take the window from.
                self.effects.push(Effect::Move);
            }
            return;
        };
        self.ui.pressed = Some(a);
        match a {
            Action::Tab(i) if button == 0 => {
                if i != self.active {
                    self.show_tab(i);
                }
                self.ui.dragging = Some(i);
            }
            Action::Address | Action::FindField | Action::DialogField => {
                let first = match a {
                    Action::Address if self.ui.focus != Focus::Address => {
                        // The first press selects all of it: almost always one wants to write another.
                        self.focus_address();
                        true
                    }
                    Action::FindField if self.ui.focus != Focus::Find => {
                        self.set_focus(Focus::Find);
                        false
                    }
                    _ => false,
                };
                if first {
                    self.ui.pressed = None;
                } else if button == 0 {
                    match clicks {
                        1 => self.place_caret(mods.shift),
                        2 => {
                            if let (Some(at), Some(l)) = (self.caret_under(), self.line()) {
                                l.select_word(at);
                            }
                            self.ui.pressed = None;
                        }
                        _ => {
                            self.edit_line(Edit::SelectAll);
                            self.ui.pressed = None;
                        }
                    }
                }
                if button == 2 {
                    self.ui.pressed = None;
                    self.line_menu();
                }
                if button == 1 {
                    self.ui.pressed = None;
                }
            }
            _ => {}
        }
    }

    /// The letter under the mouse in the field that has the focus.
    fn caret_under(&mut self) -> Option<usize> {
        let action = match self.ui.focus {
            Focus::Address => Action::Address,
            Focus::Find => Action::FindField,
            _ => Action::DialogField,
        };
        let (r, _, scroll) = *self.ui.fields.iter().find(|f| f.1 == action)?;
        let x = self.ui.pointer.x - r.x + scroll;
        let c = Canvas::new(&self.ui.fonts, FAMILY);
        let font = c.fonts.select(&c.query(14.0, 400.0));
        let text = self.line()?.text.clone();
        Some(font.shape(&text, false).byte_at(x.max(0.0), &text))
    }

    fn place_caret(&mut self, keep: bool) {
        if let (Some(at), Some(l)) = (self.caret_under(), self.line()) {
            l.move_to(at, keep);
        }
    }

    pub fn wheel(&mut self, dx: f32, dy: f32, smooth: bool, mods: Mods) {
        let p = self.ui.pointer;
        if mods.ctrl {
            if dy != 0.0 {
                self.zoom(if dy < 0.0 { 1 } else { -1 });
            }
            return;
        }
        if self.ui.over_page || self.ui.held > 0 {
            let q = self.in_page(p);
            self.tell_page(ToPage::Input {
                input: Input::Wheel {
                    x: q.x,
                    y: q.y,
                    dx,
                    dy,
                    smooth,
                    mods,
                },
            });
        } else if p.y < TABS && smooth && dy != 0.0 && !self.tabs.is_empty() {
            let n = self.tabs.len();
            self.show_tab(if dy > 0.0 {
                (self.active + 1).min(n - 1)
            } else {
                self.active.saturating_sub(1)
            });
        }
    }

    fn act(&mut self, a: Action, keyboard: bool) {
        match a {
            Action::CloseTab(i) => self.close_tab(i),
            Action::NewTab => {
                self.new_tab(None, true);
            }
            Action::Back => self.go_steps(self.active, -1),
            Action::Forward => self.go_steps(self.active, 1),
            Action::Reload => {
                if self.tab().is_some_and(|t| t.is_loading()) {
                    self.stop();
                } else {
                    self.reload(false);
                }
            }
            Action::Retry => self.reload(false),
            Action::Site => self.ui.popup = Some(Popup::Site),
            Action::ZoomReset => self.zoom(0),
            Action::Bookmark => self.toggle_bookmark(),
            Action::Downloads => self.ui.popup = Some(Popup::Downloads),
            Action::Menu => self.main_menu(keyboard),
            Action::Notice => {
                self.ui.notice = false;
                self.send_views();
            }
            Action::Suggestion(i) => {
                self.ui.chosen = Some(i);
                self.accept_address(false);
            }
            Action::Item(i) => self.choose(i),
            Action::FindPrevious => self.search_again(false),
            Action::FindNext => self.search_again(true),
            Action::FindClose => self.close_find(),
            Action::Accept => self.answer(true),
            Action::Cancel => self.answer(false),
            Action::Folder => {
                if let Some(d) = self
                    .downloads
                    .iter()
                    .rev()
                    .find_map(|d| d.path.as_ref()?.parent())
                {
                    self.effects.push(Effect::OpenFolder(d.into()));
                }
                self.ui.popup = None;
            }
            Action::AllDownloads => {
                self.ui.popup = None;
                self.open_own(pages::DOWNLOADS);
            }
            Action::CancelDownload(id) => {
                if let Some(d) = self.downloads.iter().find(|d| d.id == id) {
                    d.cancel.cancel();
                }
            }
            Action::Address => self.focus_address(),
            Action::Tab(_) | Action::FindField | Action::DialogField | Action::Nothing => {}
        }
    }

    // --- Keyboard.

    pub fn key(&mut self, k: Key) {
        self.ui.ctrl = k.mods.ctrl;
        if k.down && self.popup_key(&k) {
            return;
        }
        if k.down && self.shortcut(&k) {
            return;
        }
        match self.ui.focus {
            Focus::Page => {
                let input = Input::Key {
                    down: k.down,
                    key: k.key,
                    code: k.code,
                    text: k.text,
                    repeat: k.repeat,
                    mods: k.mods,
                };
                self.tell_page(ToPage::Input { input });
            }
            _ if !k.down => {}
            Focus::Button(a) => self.button_key(a, &k),
            Focus::Address | Focus::Find | Focus::Dialog => self.line_key(&k),
        }
    }

    fn popup_key(&mut self, k: &Key) -> bool {
        let Some(p) = &mut self.ui.popup else {
            return false;
        };
        let mut open = None;
        match (p, k.key.as_str()) {
            (_, "Escape") => self.ui.popup = None,
            (Popup::Menu { items, chosen, .. }, "ArrowDown" | "ArrowUp" | "Home" | "End") => {
                let n = items.len();
                let start = match (k.key.as_str(), *chosen) {
                    ("ArrowDown", Some(i)) => i + 1,
                    ("ArrowUp", Some(i)) => i + n - 1,
                    ("ArrowUp" | "End", _) => n - 1,
                    _ => 0,
                };
                let back = matches!(k.key.as_str(), "ArrowUp" | "End");
                *chosen = (0..n)
                    .map(|d| {
                        if back {
                            (start + n - d) % n
                        } else {
                            (start + d) % n
                        }
                    })
                    .find(|i| items[*i].on);
            }
            (Popup::Menu { chosen, .. }, "Enter" | " ") => open = *chosen,
            // Any other closes it and does its thing.
            _ if k.mods.ctrl || k.mods.alt || k.key.starts_with('F') && k.key.len() > 1 => {
                self.ui.popup = None;
                return false;
            }
            _ => {}
        }
        if let Some(i) = open {
            self.choose(i);
        }
        true
    }

    fn shortcut(&mut self, k: &Key) -> bool {
        let m = k.mods;
        if m.logo {
            return false;
        }
        let key = if k.key.chars().count() == 1 {
            k.key.to_lowercase()
        } else {
            k.key.clone()
        };
        let n = self.tabs.len();
        match (m.ctrl, m.alt, m.shift, key.as_str()) {
            (true, false, false, "t") => self.perform(Do::NewTab),
            (true, false, true, "t") => self.reopen_tab(),
            (true, false, false, "w" | "F4") => self.close_tab(self.active),
            (true, false, false, "Tab" | "PageDown") if n > 0 => {
                self.show_tab((self.active + 1) % n)
            }
            (true, false, true, "Tab") | (true, false, false, "PageUp") if n > 0 => {
                self.show_tab((self.active + n - 1) % n)
            }
            (true, false, true, "PageDown") => self.move_tab(self.active, self.active + 1),
            (true, false, true, "PageUp") => {
                self.move_tab(self.active, self.active.wrapping_sub(1))
            }
            (true, false, false, "9") if n > 0 => self.show_tab(n - 1),
            (true, false, false, d @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8")) => {
                self.show_tab(usize::from(d.as_bytes()[0] - b'1'));
            }
            (true, false, false, "l") | (false, true, false, "d") => self.focus_address(),
            (true, false, false, "r") | (false, false, false, "F5") => self.reload(false),
            (true, false, true, "r") | (true, false, false, "F5") => self.reload(true),
            (true, false, false, "f") => self.open_find(),
            (true, false, s, "g") | (false, false, s, "F3") => self.search_again(!s),
            (true, false, false, "d") => self.toggle_bookmark(),
            (true, false, false, "h") => self.open_own(pages::HISTORY),
            (true, false, false, "j") => self.open_own(pages::DOWNLOADS),
            (true, false, true, "o") => self.open_own(pages::BOOKMARKS),
            (true, false, _, "+" | "=") => self.zoom(1),
            (true, false, _, "-" | "_") => self.zoom(-1),
            (true, false, false, "0") => self.zoom(0),
            (true, false, false, "q") => self.effects.push(Effect::Quit),
            (false, true, false, "ArrowLeft") => self.go_steps(self.active, -1),
            (false, true, false, "ArrowRight") => self.go_steps(self.active, 1),
            (false, true, false, "Home") => {
                if let Ok(u) = pages::HOME.parse() {
                    self.open(u);
                }
            }
            (false, false, false, "F6") => {
                if self.ui.focus == Focus::Page {
                    self.focus_address();
                } else {
                    self.set_focus(Focus::Page);
                }
            }
            (false, false, false, "F10") => {
                self.main_menu(true);
            }
            (false, false, false, "F11") => {
                self.fullscreen = !self.fullscreen;
                self.effects.push(Effect::Fullscreen(self.fullscreen));
                self.send_views();
            }
            (false, false, false, "Escape") if self.ui.focus == Focus::Page => {
                if self.tab().is_some_and(|t| t.is_loading()) {
                    self.stop();
                    return true;
                }
                if self.ui.find.is_some() {
                    self.close_find();
                    return true;
                }
                return false;
            }
            _ => return false,
        }
        true
    }

    /// The buttons in the order they are seen.
    fn buttons(&self) -> Vec<Action> {
        let mut out = vec![Action::Tab(self.active), Action::NewTab];
        for a in [Action::Back, Action::Forward] {
            if self.can_go(if a == Action::Back { -1 } else { 1 }) {
                out.push(a);
            }
        }
        out.extend([
            Action::Reload,
            Action::Site,
            Action::Address,
            Action::Bookmark,
            Action::Downloads,
            Action::Menu,
        ]);
        if self.ui.notice {
            out.push(Action::Notice);
        }
        out
    }

    fn step_focus(&mut self, from: Action, back: bool) {
        let all = self.buttons();
        let i = all.iter().position(|a| *a == from).unwrap_or(0);
        let next = if back {
            i.checked_sub(1)
        } else {
            Some(i + 1).filter(|i| *i < all.len())
        };
        self.ui.ring = true;
        match next.map(|i| all[i]) {
            Some(Action::Address) => self.focus_address(),
            Some(a) => self.set_focus(Focus::Button(a)),
            None => self.set_focus(Focus::Page),
        }
    }

    fn button_key(&mut self, a: Action, k: &Key) {
        match k.key.as_str() {
            "Tab" => self.step_focus(a, k.mods.shift),
            "Enter" | " " => self.act(a, true),
            "Escape" => self.set_focus(Focus::Page),
            "ArrowLeft" | "ArrowRight" if matches!(a, Action::Tab(_)) && !self.tabs.is_empty() => {
                let n = self.tabs.len();
                self.show_tab((self.active + if k.key == "ArrowRight" { 1 } else { n - 1 }) % n);
                self.set_focus(Focus::Button(Action::Tab(self.active)));
                self.ui.ring = true;
            }
            "Delete" if matches!(a, Action::Tab(_)) => self.close_tab(self.active),
            _ => {}
        }
    }

    fn line_key(&mut self, k: &Key) {
        let f = self.ui.focus;
        let rows = self.ui.suggestions.len();
        match (f, k.key.as_str()) {
            (Focus::Address, "Enter") => return self.accept_address(k.mods.alt),
            (Focus::Address, "Escape") => {
                if rows > 0 {
                    self.ui.suggestions.clear();
                    self.ui.chosen = None;
                } else {
                    self.set_focus(Focus::Page);
                }
                return;
            }
            (Focus::Address, "ArrowDown") if rows > 0 => {
                self.ui.chosen = match self.ui.chosen {
                    None => Some(0),
                    Some(i) => Some(i + 1).filter(|i| *i < rows),
                };
                return;
            }
            (Focus::Address, "ArrowUp") if rows > 0 => {
                self.ui.chosen = match self.ui.chosen {
                    None => Some(rows - 1),
                    Some(i) => i.checked_sub(1),
                };
                return;
            }
            (Focus::Address, "Tab") => return self.step_focus(Action::Address, k.mods.shift),
            (Focus::Find, "Enter") => return self.search_again(!k.mods.shift),
            (Focus::Find, "Escape") => return self.close_find(),
            (Focus::Dialog, "Enter") => return self.answer(true),
            (Focus::Dialog, "Escape") => return self.answer(false),
            _ => {}
        }
        if k.mods.ctrl && !k.mods.alt {
            match k.key.to_lowercase().as_str() {
                "c" => return self.edit_line(Edit::Copy),
                "x" => return self.edit_line(Edit::Cut),
                "v" => return self.effects.push(Effect::Paste),
                _ => {}
            }
        }
        let Some(l) = self.line() else { return };
        let before = l.text.clone();
        if !l.key(&k.key, k.mods.ctrl, k.mods.shift)
            && !k.text.is_empty()
            && !k.mods.ctrl
            && k.key.chars().count() == 1
        {
            l.insert(&k.text);
        }
        if l.text != before {
            self.line_changed();
        }
    }

    /// Where the caret is, for the input method. `None`: nothing is being written.
    pub fn caret(&self) -> Option<Rect> {
        match self.ui.focus {
            Focus::Page => {
                let (r, p) = (self.ui.page_caret?, self.page_rect());
                Some(r.moved(p.x, p.y))
            }
            Focus::Button(_) => None,
            f => {
                let a = match f {
                    Focus::Address => Action::Address,
                    Focus::Find => Action::FindField,
                    _ => Action::DialogField,
                };
                self.ui.fields.iter().find(|x| x.1 == a).map(|x| x.0)
            }
        }
    }

    /// When it has to be drawn again although nothing happens: a hint is about to come out.
    pub fn next_draw(&self) -> Option<Instant> {
        let at = self.ui.hover_since + TIP;
        (self.ui.hover.and_then(|a| self.tip(a)).is_some() && at > Instant::now()).then_some(at)
    }

    // --- Drawing.

    /// For the tests: the next time all of it is drawn.
    pub fn forget_drawing(&mut self) {
        self.ui.window = Pixmap::default();
    }

    /// What has changed since the last time, in pixels. The result is in `pixels`.
    pub fn draw(&mut self) -> Vec<PixelRect> {
        let scale = self.ui.scale;
        let (w, h) = self.ui.size;
        let size = (
            (w * scale).round().max(1.0) as u32,
            (h * scale).round().max(1.0) as u32,
        );
        let resized = (self.ui.window.width, self.ui.window.height) != size;
        if resized {
            self.ui.window = Pixmap::new(size.0, size.1);
        }
        self.ui.spots.clear();
        self.ui.fields.clear();
        let mut c = Canvas::new(&self.ui.fonts, FAMILY);
        self.draw_under(&mut c);
        let under = std::mem::take(&mut c.list);
        self.draw_over(&mut c);
        let over = c.list;
        let page = self.page_rect();
        let (px, py) = (
            (page.x * scale).round() as i32,
            (page.y * scale).round() as i32,
        );
        let whole = PixelRect {
            x: 0,
            y: 0,
            width: size.0 as i32,
            height: size.1 as i32,
        };
        let mut damage = if resized {
            self.page_damage.clear();
            vec![whole]
        } else {
            let mut d = self.ui.under.damage(&under, scale);
            d.extend(self.ui.over.damage(&over, scale));
            d.extend(self.page_damage.drain(..).map(|r| PixelRect {
                x: r.x + px,
                y: r.y + py,
                ..r
            }));
            d
        };
        damage = damage
            .into_iter()
            .filter_map(|r| overlap(r, whole))
            .collect();
        for zone in &damage {
            self.ui
                .renderer
                .draw(&under, &mut self.ui.window, scale, Some(*zone));
            if let Some(t) = self.tabs.get(self.active)
                && t.drawn
                && !t.crashed
            {
                blit(&t.pixels, &mut self.ui.window, (px, py), *zone);
            }
            self.ui
                .renderer
                .draw(&over, &mut self.ui.window, scale, Some(*zone));
        }
        (self.ui.under, self.ui.over) = (under, over);
        damage
    }

    pub fn pixels(&self) -> &Pixmap {
        &self.ui.window
    }

    fn ring(&self, c: &mut Canvas, r: Rect, a: Action, radius: f32) {
        if self.ui.ring && self.ui.focus == Focus::Button(a) {
            c.stroke(r.grown([2.0; 4]), radius + 2.0, 2.0, self.theme.accent);
        }
    }

    /// A button with only its icon. Without anything to do it is faded and cannot be pressed.
    fn button(&mut self, c: &mut Canvas, r: Rect, icon: Icon, a: Action, on: bool, solid: bool) {
        let th = self.theme;
        if on {
            self.ui.spots.push((r, a));
            if self.ui.pressed == Some(a) && self.ui.hover == Some(a) {
                c.fill(r, 8.0, alpha(th.ink, 0.16));
            } else if self.ui.hover == Some(a) {
                c.fill(r, 8.0, alpha(th.ink, 0.09));
            }
        }
        let side = 20.0;
        let place = rect(
            r.x + (r.width - side) / 2.0,
            r.y + (r.height - side) / 2.0,
            side,
            side,
        );
        let color = if !on {
            alpha(th.ink, 0.32)
        } else if solid {
            th.accent
        } else {
            th.ink
        };
        c.path(icon.path(place, solid), color);
        self.ring(c, r, a, 8.0);
    }

    fn draw_under(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let (w, h) = self.ui.size;
        c.fill(rect(0.0, 0.0, w, h), 0.0, th.bar);
        if !self.fullscreen {
            c.fill(rect(0.0, 0.0, w, TABS), 0.0, th.back);
            self.draw_tabs(c);
            self.draw_bar(c);
            if self.ui.notice {
                let r = rect(0.0, TABS + BAR, w, NOTICE);
                c.fill(r, 0.0, th.notice);
                c.path(
                    Icon::Info.path(rect(14.0, r.y + 7.0, 20.0, 20.0), false),
                    th.on_notice,
                );
                c.text(
                    t(T::Notice),
                    rect(42.0, r.y, w - 42.0 - 48.0, NOTICE),
                    13.5,
                    500.0,
                    th.on_notice,
                    Align::Left,
                );
                self.button(
                    c,
                    rect(w - 38.0, r.y + 3.0, 28.0, 28.0),
                    Icon::Close,
                    Action::Notice,
                    true,
                    false,
                );
            }
        }
        if self.tab().is_some_and(|t| t.crashed) {
            self.draw_crashed(c);
        }
    }

    fn draw_tabs(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let w = self.ui.size.0;
        let n = self.tabs.len().max(1);
        let room = w - 8.0 - 44.0;
        let each = (room / n as f32).clamp(MIN_TAB, MAX_TAB);
        // If not even the smallest ones fit, the one that is seen is always inside.
        let extra = (each * n as f32 - room).max(0.0);
        let scroll = (each * (self.active as f32 + 1.0) - room + each).clamp(0.0, extra);
        c.clip(rect(0.0, 0.0, room + 8.0, TABS), 0.0);
        for i in 0..self.tabs.len() {
            let r = rect(8.0 + i as f32 * each - scroll, 6.0, each - 4.0, 32.0);
            if r.right() < 0.0 || r.x > room + 8.0 {
                continue;
            }
            let shown = i == self.active;
            let close = rect(r.right() - 28.0, r.y + 5.0, 22.0, 22.0);
            let over =
                matches!(self.ui.hover, Some(Action::Tab(j) | Action::CloseTab(j)) if j == i);
            if shown {
                c.fill(r, RADIUS, th.bar);
            } else if over {
                c.fill(r, RADIUS, alpha(th.ink, 0.07));
            }
            self.ui.spots.push((r, Action::Tab(i)));
            let tab = &self.tabs[i];
            let ink = if shown { th.ink } else { th.soft };
            let small = each < 90.0;
            let icon = rect(
                if small && !shown {
                    r.x + (r.width - 16.0) / 2.0
                } else {
                    r.x + 10.0
                },
                r.y + 8.0,
                16.0,
                16.0,
            );
            if !(small && shown) {
                match &tab.icon {
                    Some(image) if !tab.is_loading() || tab.drawn => c.image(icon, image),
                    _ => {
                        let own = tab.shown_url().is_none_or(|u| u.scheme() == "liminal");
                        let i = if tab.crashed {
                            Icon::Warning
                        } else if own {
                            Icon::Star
                        } else if tab.shown_url().is_some_and(|u| u.scheme() == "file") {
                            Icon::File
                        } else {
                            Icon::Globe
                        };
                        c.path(i.path(icon.grown([1.0; 4]), false), ink);
                    }
                }
            }
            if !small {
                let end = if shown || over {
                    close.x - 2.0
                } else {
                    r.right() - 10.0
                };
                let name = tab.name();
                c.text(
                    &name,
                    rect(r.x + 34.0, r.y, end - r.x - 34.0, r.height),
                    13.5,
                    if shown { 500.0 } else { 400.0 },
                    ink,
                    Align::Left,
                );
            }
            if shown || over && !small {
                let place = if small {
                    rect(r.x + (r.width - 22.0) / 2.0, close.y, 22.0, 22.0)
                } else {
                    close
                };
                let a = Action::CloseTab(i);
                self.ui.spots.push((place, a));
                if self.ui.hover == Some(a) {
                    c.fill(place, 7.0, alpha(th.ink, 0.12));
                }
                c.path(Icon::Close.path(place.grown([-2.0; 4]), false), ink);
            }
            self.ring(c, r, Action::Tab(i), RADIUS);
        }
        c.pop();
        let x = (8.0 + each * n as f32).min(room + 8.0) + 2.0;
        self.button(
            c,
            rect(x, 6.0, 32.0, 32.0),
            Icon::Plus,
            Action::NewTab,
            true,
            false,
        );
    }

    fn draw_bar(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let w = self.ui.size.0;
        let y = TABS + 6.0;
        let at = |x: f32| rect(x, y, 34.0, 34.0);
        let (back, forward) = (self.can_go(-1), self.can_go(1));
        self.button(c, at(8.0), Icon::Back, Action::Back, back, false);
        self.button(c, at(44.0), Icon::Forward, Action::Forward, forward, false);
        let loading = self.tab().is_some_and(|t| t.is_loading());
        self.button(
            c,
            at(80.0),
            if loading { Icon::Close } else { Icon::Reload },
            Action::Reload,
            true,
            false,
        );
        self.button(c, at(w - 42.0), Icon::Menu, Action::Menu, true, false);
        let running = self.downloads.iter().any(|d| d.status == Status::Running);
        self.button(
            c,
            at(w - 78.0),
            Icon::Download,
            Action::Downloads,
            true,
            running,
        );

        let r = rect(122.0, y, (w - 78.0 - 8.0 - 122.0).max(60.0), 34.0);
        c.fill(r, RADIUS, th.field);
        self.ui.spots.push((r, Action::Address));
        let editing = self.ui.focus == Focus::Address;
        if editing {
            c.stroke(r, RADIUS, 2.0, th.accent);
        }
        let url = self.tab().and_then(|t| t.shown_url()).cloned();
        let own = url.as_ref().is_none_or(|u| u.scheme() == "liminal");
        let plain = url
            .as_ref()
            .is_some_and(|u| u.scheme() == "http" && !u.origin().is_trustworthy());
        // It did not open, or it is of this same computer.
        let unknown = self.tab().is_some_and(|t| t.security.is_none());
        let icon = match &url {
            _ if editing || own => Icon::Search,
            Some(u) if u.scheme() == "file" => Icon::File,
            _ if plain => Icon::Warning,
            _ if unknown => Icon::Info,
            _ => Icon::Lock,
        };
        let mut left = r.x + 8.0;
        if editing || own {
            c.path(
                icon.path(rect(left + 4.0, r.y + 7.0, 20.0, 20.0), false),
                th.soft,
            );
            left += 32.0;
        } else {
            let label = if plain { t(T::NotSecureShort) } else { "" };
            let width = if plain {
                36.0 + c.measure(label, 13.0, 500.0)
            } else {
                28.0
            };
            let place = rect(left - 3.0, r.y + 3.0, width, 28.0);
            self.ui.spots.push((place, Action::Site));
            if self.ui.hover == Some(Action::Site) {
                c.fill(place, 7.0, alpha(th.ink, 0.09));
            }
            let color = if plain { th.error } else { th.soft };
            c.path(
                icon.path(rect(place.x + 4.0, r.y + 7.0, 20.0, 20.0), false),
                color,
            );
            c.text(
                label,
                rect(place.x + 28.0, r.y, width, r.height),
                13.0,
                500.0,
                color,
                Align::Left,
            );
            self.ring(c, place, Action::Site, 7.0);
            left = place.right() + 6.0;
        }
        let mut right = r.right() - 6.0;
        if !own && !editing {
            let marked = url
                .as_ref()
                .is_some_and(|u| self.profile.is_bookmarked(&u.to_string()));
            right -= 28.0;
            self.button(
                c,
                rect(right, r.y + 3.0, 28.0, 28.0),
                Icon::Star,
                Action::Bookmark,
                true,
                marked,
            );
        }
        let zoom = self.tab().map_or(1.0, |t| t.zoom);
        if zoom != 1.0 && !editing {
            let text = format!("{:.0} %", zoom * 100.0);
            let width = c.measure(&text, 13.0, 500.0) + 14.0;
            right -= width + 2.0;
            let place = rect(right, r.y + 3.0, width, 28.0);
            self.ui.spots.push((place, Action::ZoomReset));
            if self.ui.hover == Some(Action::ZoomReset) {
                c.fill(place, 7.0, alpha(th.ink, 0.09));
            }
            c.text(&text, place, 13.0, 500.0, th.soft, Align::Center);
        }
        let inside = rect(left, r.y, (right - left - 4.0).max(0.0), r.height);
        if editing {
            let line = self.ui.address.clone().unwrap_or_default();
            let inside = rect(
                inside.x,
                inside.y,
                r.right() - inside.x - 12.0,
                inside.height,
            );
            self.draw_line(c, &line, inside, Action::Address, true, t(T::AddressHint));
        } else if own {
            c.text(t(T::AddressHint), inside, 14.0, 400.0, th.soft, Align::Left);
        } else if let Some(u) = &url {
            // The name of the site stands out: it is what says where one is.
            let mut clean = u.clone();
            clean.set_username("");
            clean.set_password("");
            let text = clean.to_string();
            let host = u.host_and_port();
            let shown = short(&text).to_string();
            let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
            c.clip(inside, 0.0);
            if u.scheme() != "file" && shown.starts_with(&host) {
                // The end of a name says whose it is, and the beginning can say anything.
                let wide = c.measure(&host, 14.0, 500.0);
                let hidden = (wide - inside.width).max(0.0);
                let place = rect(
                    inside.x - hidden,
                    inside.y,
                    inside.width + hidden + 1.0,
                    inside.height,
                );
                let used = c.text(&host, place, 14.0, 500.0, th.ink, Align::Left);
                let rest = rect(
                    inside.x + used,
                    inside.y,
                    inside.width - used,
                    inside.height,
                );
                if rest.width > 12.0 {
                    c.text(
                        &shown[host.len()..],
                        rest,
                        14.0,
                        400.0,
                        th.soft,
                        Align::Left,
                    );
                }
            } else {
                c.text(&shown, inside, 14.0, 400.0, th.ink, Align::Left);
            }
            c.pop();
        }
        if loading {
            let done = self.tab().map_or(0.0, |t| t.progress);
            c.fill(rect(0.0, TABS + BAR - 2.0, w * done, 2.0), 0.0, th.accent);
        }
    }

    /// A field: what is written, its selection and the caret, always in sight.
    fn draw_line(
        &mut self,
        c: &mut Canvas,
        l: &Line,
        r: Rect,
        a: Action,
        focused: bool,
        hint: &str,
    ) {
        let th = self.theme;
        let font = c.fonts.select(&c.query(14.0, 400.0));
        let shaped = font.shape(&l.text, false);
        let caret = shaped.advance_to(l.at);
        let scroll = (caret - r.width + 2.0).max(0.0);
        self.ui.fields.push((r, a, scroll));
        if l.text.is_empty() {
            c.text(hint, r, 14.0, 400.0, th.soft, Align::Left);
        }
        c.clip(rect(r.x - 1.0, r.y, r.width + 2.0, r.height), 0.0);
        let sel = l.range();
        if !sel.is_empty() && focused {
            let (x, y) = (shaped.advance_to(sel.start), shaped.advance_to(sel.end));
            c.fill(
                rect(r.x + x - scroll, r.y + 7.0, y - x, r.height - 14.0),
                3.0,
                mix(th.field, th.accent, 0.35),
            );
        }
        let base = r.y + (r.height + font.metrics().cap_height) / 2.0;
        c.glyphs(
            &font,
            &l.text,
            Point {
                x: r.x - scroll,
                y: base.round(),
            },
            14.0,
            th.ink,
        );
        if focused && sel.is_empty() {
            c.fill(
                rect(
                    (r.x + caret - scroll).round(),
                    r.y + 8.0,
                    1.5,
                    r.height - 16.0,
                ),
                0.0,
                th.ink,
            );
        }
        c.pop();
    }

    fn draw_crashed(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let r = self.page_rect();
        let width = (r.width - 48.0).min(480.0);
        let x = r.x + (r.width - width) / 2.0;
        let never = self
            .tab()
            .is_some_and(|t| !t.drawn && t.entries.len() == 1 && t.progress < 0.5);
        let title = if never {
            t(T::CannotStart)
        } else {
            t(T::Crashed)
        };
        let titles = wrap(c, title, width, 24.0, 600.0);
        let texts = if never {
            vec![]
        } else {
            wrap(c, t(T::CrashedHelp), width, 15.0, 400.0)
        };
        let full = titles.len() as f32 * 32.0 + texts.len() as f32 * 23.0 + 70.0;
        let mut y = r.y + ((r.height - full) / 2.0).max(16.0);
        for l in titles {
            c.text(
                &l,
                rect(x, y, width, 32.0),
                24.0,
                600.0,
                th.ink,
                Align::Left,
            );
            y += 32.0;
        }
        y += 6.0;
        for l in texts {
            c.text(
                &l,
                rect(x, y, width, 23.0),
                15.0,
                400.0,
                th.soft,
                Align::Left,
            );
            y += 23.0;
        }
        self.text_button(
            c,
            Point { x, y: y + 16.0 },
            t(T::TryAgain),
            Action::Retry,
            true,
        );
    }

    /// Returns how wide it is. `main` is the one that is expected to be pressed.
    fn text_button(&mut self, c: &mut Canvas, at: Point, text: &str, a: Action, main: bool) -> f32 {
        let th = self.theme;
        let width = c.measure(text, 14.0, 500.0) + 32.0;
        let r = rect(at.x, at.y, width, 36.0);
        self.ui.spots.push((r, a));
        let over = if self.ui.pressed == Some(a) {
            0.18
        } else if self.ui.hover == Some(a) {
            0.1
        } else {
            0.0
        };
        let (paper, ink) = if main {
            (th.accent, th.on_accent)
        } else {
            (th.field, th.ink)
        };
        c.fill(r, RADIUS, mix(paper, ink, over));
        c.text(text, r, 14.0, 500.0, ink, Align::Center);
        self.ring(c, r, a, RADIUS);
        width
    }

    fn panel(&mut self, c: &mut Canvas, r: Rect) {
        let th = self.theme;
        c.shadow(
            r,
            12.0,
            24.0,
            6.0,
            alpha(rgb(0), if th.dark { 0.5 } else { 0.18 }),
        );
        c.fill(r, 12.0, th.menu);
        c.stroke(r, 12.0, 1.0, th.edge);
        self.ui.spots.push((r, Action::Nothing));
    }

    fn draw_over(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let page = self.page_rect();
        let hover = self.tab().map(|t| t.hover.clone()).unwrap_or_default();
        if !hover.is_empty() && self.ui.over_page && self.ui.popup.is_none() {
            let width = (c.measure(&hover, 13.0, 400.0) + 20.0).min(page.width * 0.7);
            let r = rect(6.0, page.bottom() - 32.0, width, 26.0);
            c.fill(r, 8.0, th.menu);
            c.stroke(r, 8.0, 1.0, th.edge);
            c.text(
                &hover,
                rect(r.x + 10.0, r.y, width - 20.0, r.height),
                13.0,
                400.0,
                th.soft,
                Align::Left,
            );
        }
        if self.ui.find.is_some() {
            self.draw_find(c);
        }
        if self.tab().is_some_and(|t| t.dialog.is_some()) {
            self.draw_dialog(c);
        }
        if self.ui.focus == Focus::Address && !self.ui.suggestions.is_empty() {
            self.draw_suggestions(c);
        }
        match &self.ui.popup {
            Some(Popup::Menu { .. }) => self.draw_menu(c),
            Some(Popup::Site) => self.draw_site(c),
            Some(Popup::Downloads) => self.draw_downloads(c),
            None => self.draw_tip(c),
        }
    }

    fn draw_find(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let page = self.page_rect();
        let width = (page.width - 24.0).min(400.0);
        let r = rect(page.right() - width - 16.0, page.y + 10.0, width, 46.0);
        self.panel(c, r);
        let y = r.y + 7.0;
        self.button(
            c,
            rect(r.right() - 39.0, y, 32.0, 32.0),
            Icon::Close,
            Action::FindClose,
            true,
            false,
        );
        let some = self.ui.found.is_some_and(|f| f.1 > 0);
        self.button(
            c,
            rect(r.right() - 73.0, y, 32.0, 32.0),
            Icon::Down,
            Action::FindNext,
            some,
            false,
        );
        self.button(
            c,
            rect(r.right() - 107.0, y, 32.0, 32.0),
            Icon::Up,
            Action::FindPrevious,
            some,
            false,
        );
        let field = rect(r.x + 7.0, y, width - 107.0 - 12.0, 32.0);
        c.fill(field, 8.0, th.field);
        let focused = self.ui.focus == Focus::Find;
        if focused {
            c.stroke(field, 8.0, 2.0, th.accent);
        }
        self.ui.spots.push((field, Action::FindField));
        let line = self.ui.find.clone().unwrap_or_default();
        let (count, color) = match self.ui.found {
            _ if line.text.is_empty() => (String::new(), th.soft),
            Some((_, 0)) => (t(T::NoMatches).into(), th.error),
            Some((i, n)) => (with(T::MatchOf, &[&i.to_string(), &n.to_string()]), th.soft),
            None => (String::new(), th.soft),
        };
        let used = c.measure(&count, 13.0, 400.0);
        c.text(
            &count,
            rect(
                field.right() - used - 10.0,
                field.y,
                used + 1.0,
                field.height,
            ),
            13.0,
            400.0,
            color,
            Align::Left,
        );
        let inside = rect(
            field.x + 10.0,
            field.y,
            field.width - used - 30.0,
            field.height,
        );
        self.draw_line(
            c,
            &line,
            inside,
            Action::FindField,
            focused,
            t(T::FindInPage),
        );
    }

    fn draw_suggestions(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let w = self.ui.size.0;
        let rows = self.ui.suggestions.clone();
        let r = rect(
            122.0,
            TABS + 6.0 + 34.0 + 5.0,
            (w - 208.0).max(60.0),
            rows.len() as f32 * 38.0 + 12.0,
        );
        self.panel(c, r);
        for (i, (url, title)) in rows.iter().enumerate() {
            let row = rect(r.x + 6.0, r.y + 6.0 + i as f32 * 38.0, r.width - 12.0, 38.0);
            self.ui.spots.push((row, Action::Suggestion(i)));
            if self.ui.chosen == Some(i) {
                c.fill(row, 8.0, alpha(th.ink, 0.1));
            }
            let marked = self.profile.is_bookmarked(url);
            c.path(
                (if marked { Icon::Star } else { Icon::Clock })
                    .path(rect(row.x + 6.0, row.y + 9.0, 20.0, 20.0), false),
                th.soft,
            );
            let title = if title.is_empty() { short(url) } else { title };
            let room = row.width - 48.0;
            let used = c.text(
                title,
                rect(row.x + 36.0, row.y, room * 0.6, row.height),
                14.0,
                400.0,
                th.ink,
                Align::Left,
            );
            let x = row.x + 36.0 + used + 14.0;
            c.text(
                short(url),
                rect(x, row.y, row.right() - 12.0 - x, row.height),
                13.0,
                400.0,
                th.soft,
                Align::Left,
            );
        }
    }

    fn draw_menu(&mut self, c: &mut Canvas) {
        const ROW: f32 = 34.0;
        const GAP: f32 = 9.0;
        let th = self.theme;
        let spanish = texts::language() == "es";
        let Some(Popup::Menu {
            items,
            at,
            right,
            chosen,
        }) = &self.ui.popup
        else {
            return;
        };
        let (at, right, chosen) = (*at, *right, *chosen);
        let rows: Vec<(String, String, bool, bool)> = items
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let keys = if spanish {
                    m.keys.to_string()
                } else {
                    m.keys.replace("Mayús", "Shift")
                };
                (m.text.clone(), keys, m.on, m.apart && i > 0)
            })
            .collect();
        type Row = (String, String, bool, bool);
        let of = |f: &dyn Fn(&Row) -> f32| rows.iter().map(f).fold(0.0, f32::max);
        let texts = of(&|r| c.measure(&r.0, 14.0, 400.0));
        let keys = of(&|r| {
            if r.1.is_empty() {
                0.0
            } else {
                c.measure(&r.1, 13.0, 400.0) + 28.0
            }
        });
        let width = (texts + keys + 36.0).max(200.0);
        let height =
            rows.len() as f32 * ROW + rows.iter().filter(|r| r.3).count() as f32 * GAP + 12.0;
        let (w, h) = self.ui.size;
        let x = if right || at.x + width > w - 6.0 {
            at.x - width
        } else {
            at.x
        };
        let y = if at.y + height > h - 6.0 && !right {
            (at.y - height).max(6.0)
        } else {
            at.y
        };
        let r = rect(x.max(6.0), y, width, height);
        self.panel(c, r);
        let mut y = r.y + 6.0;
        for (i, (text, keys, on, apart)) in rows.iter().enumerate() {
            if *apart {
                c.fill(
                    rect(r.x + 12.0, y + (GAP - 1.0) / 2.0, r.width - 24.0, 1.0),
                    0.0,
                    th.edge,
                );
                y += GAP;
            }
            let row = rect(r.x + 6.0, y, r.width - 12.0, ROW);
            self.ui.spots.push((row, Action::Item(i)));
            if chosen == Some(i) && *on {
                c.fill(row, 8.0, alpha(th.ink, 0.1));
            }
            let (ink, soft) = if *on {
                (th.ink, th.soft)
            } else {
                (alpha(th.ink, 0.4), alpha(th.ink, 0.4))
            };
            c.text(
                text,
                rect(row.x + 12.0, y, row.width - 24.0, ROW),
                14.0,
                400.0,
                ink,
                Align::Left,
            );
            c.text(
                keys,
                rect(row.x + 12.0, y, row.width - 24.0, ROW),
                13.0,
                400.0,
                soft,
                Align::Right,
            );
            y += ROW;
        }
    }

    fn draw_site(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let Some(tab) = self.tab() else { return };
        let Some(url) = tab.url().cloned() else {
            return;
        };
        let security = tab.security.clone();
        let host = url.hostname();
        let width = 360.0_f32.min(self.ui.size.0 - 16.0);
        let mut lines = vec![];
        let (icon, title, color) = match (url.scheme(), &security) {
            ("https", Some(s)) => {
                lines.push(with(T::SecureHelp, &[&host]));
                lines.push(with(T::Issuer, &[&s.issuer]));
                lines.push(with(T::ValidUntil, &[&texts::date(s.valid_until)]));
                lines.push(match self.service.fetcher.revoked_until() {
                    Some((day, false)) => with(T::RevokedUntil, &[&texts::date(day)]),
                    Some((day, true)) => with(T::RevokedOld, &[&texts::date(day)]),
                    None => t(T::RevokedNone).into(),
                });
                (Icon::Lock, t(T::Secure), th.ink)
            }
            ("http" | "https", _) if !url.origin().is_trustworthy() || url.scheme() == "https" => {
                lines.push(with(T::NotSecureHelp, &[&host]));
                (Icon::Warning, t(T::NotSecure), th.error)
            }
            _ => {
                lines.push(t(T::LocalHelp).into());
                (Icon::File, t(T::LocalPage), th.ink)
            }
        };
        let inner = width - 36.0;
        let wrapped: Vec<Vec<String>> = lines
            .iter()
            .map(|l| wrap(c, l, inner, 14.0, 400.0))
            .collect();
        let height = 58.0
            + wrapped
                .iter()
                .map(|w| w.len() as f32 * 21.0 + 6.0)
                .sum::<f32>()
            + 8.0;
        let r = rect(
            122.0_f32.min(self.ui.size.0 - width - 8.0),
            TABS + BAR + 1.0,
            width,
            height,
        );
        self.panel(c, r);
        c.path(
            icon.path(rect(r.x + 15.0, r.y + 18.0, 20.0, 20.0), false),
            color,
        );
        c.text(
            title,
            rect(r.x + 44.0, r.y + 12.0, inner - 28.0, 32.0),
            16.0,
            600.0,
            color,
            Align::Left,
        );
        let mut y = r.y + 50.0;
        for (i, part) in wrapped.iter().enumerate() {
            for l in part {
                c.text(
                    l,
                    rect(r.x + 18.0, y, inner, 21.0),
                    14.0,
                    400.0,
                    if i == 0 { th.ink } else { th.soft },
                    Align::Left,
                );
                y += 21.0;
            }
            y += 6.0;
        }
    }

    fn draw_downloads(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let width = 380.0_f32.min(self.ui.size.0 - 16.0);
        let list: Vec<(u64, String, String, Option<f32>)> = self
            .downloads
            .iter()
            .rev()
            .take(5)
            .map(|d| {
                let part = d
                    .total
                    .filter(|t| *t > 0)
                    .map(|t| (d.got as f32 / t as f32).min(1.0));
                let part = (d.status == Status::Running).then(|| part.unwrap_or(0.0));
                (d.id, d.name.clone(), pages::status(d), part)
            })
            .collect();
        let height = if list.is_empty() {
            96.0
        } else {
            44.0 + list.len() as f32 * 56.0 + 60.0
        };
        let r = rect(
            self.ui.size.0 - width - 8.0,
            TABS + BAR + 1.0,
            width,
            height,
        );
        self.panel(c, r);
        c.text(
            t(T::Downloads),
            rect(r.x + 18.0, r.y + 10.0, width - 36.0, 30.0),
            16.0,
            600.0,
            th.ink,
            Align::Left,
        );
        if list.is_empty() {
            c.text(
                t(T::NoDownloads),
                rect(r.x + 18.0, r.y + 46.0, width - 36.0, 30.0),
                14.0,
                400.0,
                th.soft,
                Align::Left,
            );
            return;
        }
        let mut y = r.y + 44.0;
        for (id, name, status, part) in list {
            c.path(
                Icon::File.path(rect(r.x + 16.0, y + 16.0, 22.0, 22.0), false),
                th.soft,
            );
            let inner = width - 50.0 - if part.is_some() { 50.0 } else { 18.0 };
            c.text(
                &name,
                rect(r.x + 50.0, y + 6.0, inner, 22.0),
                14.0,
                500.0,
                th.ink,
                Align::Left,
            );
            c.text(
                &status,
                rect(r.x + 50.0, y + 27.0, inner, 18.0),
                13.0,
                400.0,
                th.soft,
                Align::Left,
            );
            if let Some(p) = part {
                c.fill(rect(r.x + 50.0, y + 49.0, inner, 3.0), 1.5, th.field);
                c.fill(rect(r.x + 50.0, y + 49.0, inner * p, 3.0), 1.5, th.accent);
                self.button(
                    c,
                    rect(r.right() - 42.0, y + 12.0, 30.0, 30.0),
                    Icon::Close,
                    Action::CancelDownload(id),
                    true,
                    false,
                );
            }
            y += 56.0;
        }
        let used = self.text_button(
            c,
            Point {
                x: r.x + 18.0,
                y: y + 10.0,
            },
            t(T::OpenFolder),
            Action::Folder,
            true,
        );
        self.text_button(
            c,
            Point {
                x: r.x + 26.0 + used,
                y: y + 10.0,
            },
            t(T::AllDownloads),
            Action::AllDownloads,
            false,
        );
    }

    fn draw_dialog(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let page = self.page_rect();
        c.fill(page, 0.0, alpha(rgb(0), 0.45));
        self.ui.spots.push((page, Action::Nothing));
        let Some(d) = self.tabs.get(self.active).and_then(|t| t.dialog.as_ref()) else {
            return;
        };
        let (title, text, field, can_cancel, accept, what) = (
            d.title.clone(),
            d.text.clone(),
            d.field.clone(),
            d.can_cancel,
            d.accept,
            d.what,
        );
        let width = (page.width - 32.0).min(440.0);
        let inner = width - 44.0;
        let titles = wrap(c, &title, inner, 17.0, 600.0);
        let mut lines = wrap(c, &text, inner, 14.5, 400.0);
        let room = ((page.height - 220.0) / 22.0).max(2.0) as usize;
        if lines.len() > room {
            lines.truncate(room);
            lines.push("…".into());
        }
        let extra = if field.is_some() { 48.0 } else { 0.0 };
        let height = 20.0
            + titles.len() as f32 * 26.0
            + 8.0
            + lines.len() as f32 * 22.0
            + extra
            + 20.0
            + 36.0
            + 20.0;
        let r = rect(
            page.x + (page.width - width) / 2.0,
            page.y + ((page.height - height) / 3.0).max(8.0),
            width,
            height,
        );
        self.panel(c, r);
        let mut y = r.y + 20.0;
        for l in titles {
            c.text(
                &l,
                rect(r.x + 22.0, y, inner, 26.0),
                17.0,
                600.0,
                th.ink,
                Align::Left,
            );
            y += 26.0;
        }
        y += 8.0;
        for l in lines {
            c.text(
                &l,
                rect(r.x + 22.0, y, inner, 22.0),
                14.5,
                400.0,
                th.soft,
                Align::Left,
            );
            y += 22.0;
        }
        if let Some(l) = field {
            let f = rect(r.x + 22.0, y + 12.0, inner, 36.0);
            c.fill(f, 8.0, th.field);
            c.stroke(f, 8.0, 2.0, th.accent);
            self.ui.spots.push((f, Action::DialogField));
            self.draw_line(
                c,
                &l,
                rect(f.x + 10.0, f.y, f.width - 20.0, f.height),
                Action::DialogField,
                true,
                "",
            );
            y += 48.0;
        }
        y += 20.0;
        // The main one, to the right.
        let main = c.measure(accept, 14.0, 500.0) + 32.0;
        self.text_button(
            c,
            Point {
                x: r.right() - 22.0 - main,
                y,
            },
            accept,
            Action::Accept,
            true,
        );
        if can_cancel {
            let other = c.measure(t(T::Cancel), 14.0, 500.0) + 32.0;
            self.text_button(
                c,
                Point {
                    x: r.right() - 30.0 - main - other,
                    y,
                },
                t(T::Cancel),
                Action::Cancel,
                false,
            );
        }
        debug_assert!(what != DialogFor::Alert || !can_cancel);
    }

    /// The name of a button and its keys.
    fn tip(&self, a: Action) -> Option<(String, &'static str)> {
        let loading = self.tab().is_some_and(|t| t.is_loading());
        let marked = self
            .tab()
            .and_then(|t| t.url())
            .is_some_and(|u| self.profile.is_bookmarked(&u.to_string()));
        let (text, keys) = match a {
            Action::Tab(i) => return Some((self.tabs.get(i)?.name(), "")),
            Action::CloseTab(_) => (T::CloseTab, "Ctrl+W"),
            Action::NewTab => (T::NewTab, "Ctrl+T"),
            Action::Back => (T::Back, "Alt+←"),
            Action::Forward => (T::Forward, "Alt+→"),
            Action::Reload if loading => (T::Stop, "Esc"),
            Action::Reload => (T::Reload, "Ctrl+R"),
            Action::Bookmark if marked => (T::Unbookmark, "Ctrl+D"),
            Action::Bookmark => (T::Bookmark, "Ctrl+D"),
            Action::Downloads => (T::Downloads, "Ctrl+J"),
            Action::Menu => (T::Menu, "F10"),
            Action::FindPrevious => (T::Previous, "Mayús+F3"),
            Action::FindNext => (T::Next, "F3"),
            Action::FindClose | Action::Notice => (T::Close, ""),
            _ => return None,
        };
        Some((t(text).into(), keys))
    }

    fn draw_tip(&mut self, c: &mut Canvas) {
        let th = self.theme;
        let Some(a) = self
            .ui
            .hover
            .filter(|_| self.ui.pressed.is_none() && self.ui.hover_since.elapsed() >= TIP)
        else {
            return;
        };
        let Some((mut text, keys)) = self.tip(a) else {
            return;
        };
        let Some(of) = self.ui.spots.iter().rev().find(|s| s.1 == a).map(|s| s.0) else {
            return;
        };
        if !keys.is_empty() {
            let keys = if texts::language() == "es" {
                keys.into()
            } else {
                keys.replace("Mayús", "Shift")
            };
            text = format!("{text} ({keys})");
        }
        let w = self.ui.size.0;
        let width = (c.measure(&text, 13.0, 400.0) + 20.0)
            .min(420.0)
            .min(w - 12.0);
        let x = (of.x + (of.width - width) / 2.0).clamp(6.0, w - width - 6.0);
        let r = rect(x, of.bottom() + 6.0, width, 28.0);
        c.shadow(r, 8.0, 12.0, 3.0, alpha(rgb(0), 0.25));
        c.fill(r, 8.0, th.ink);
        c.text(
            &text,
            rect(r.x + 10.0, r.y, width - 19.0, r.height),
            13.0,
            400.0,
            th.bar,
            Align::Left,
        );
    }
}

/// Puts the page in its place, only where it has to change.
fn blit(from: &Pixmap, to: &mut Pixmap, at: (i32, i32), zone: PixelRect) {
    let of_page = PixelRect {
        x: at.0,
        y: at.1,
        width: from.width as i32,
        height: from.height as i32,
    };
    let Some(z) = overlap(of_page, zone) else {
        return;
    };
    for y in z.y..z.y + z.height {
        let a = ((y - at.1) as usize) * from.width as usize + (z.x - at.0) as usize;
        let b = y as usize * to.width as usize + z.x as usize;
        let n = z.width as usize;
        to.pixels[b..b + n].copy_from_slice(&from.pixels[a..a + n]);
    }
}

/// The color of the window while it has nothing: the same as its bar.
pub fn ground(app: &App) -> Color {
    app.theme.bar
}
