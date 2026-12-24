//! What the main process and that of a page tell each other. The page has no network and no disk: it asks.
use crate::data::{News, Order};
use crate::wire;
use crate::wire::Blob;
use lb_net::{
    CacheMode, Credentials, Destination, Error, Head, Headers, Mode, Redirect, ReferrerPolicy, Url,
};

/// A piece of the window, in pixels: left, top, width and height, in the only kind of group that travels.
pub type Zone = (i32, (i32, (i32, i32)));

wire! {
    /// How the window is.
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct View {
        /// In CSS pixels, at 100 %.
        pub width: f32,
        pub height: f32,
        /// Of the screen: pixels for each one of CSS, without the zoom.
        pub scale: f32,
        /// 1 is 100 %.
        pub zoom: f32,
        pub dark: bool,
        pub reduced_motion: bool,
        pub visible: bool,
        pub focused: bool,
    }
}

wire! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub struct Mods {
        pub ctrl: bool,
        pub shift: bool,
        pub alt: bool,
        pub logo: bool,
    }
}

wire! {
    /// Points are CSS pixels of the window at 100 %: whoever sends them knows nothing of the zoom.
    #[derive(Clone, PartialEq, Debug)]
    pub enum Input {
        Move { x: f32, y: f32, mods: Mods },
        Leave,
        /// `button` as in the DOM: 0 left, 1 middle, 2 right. `clicks`: 2 is a double one.
        Down { x: f32, y: f32, button: u8, clicks: u8, mods: Mods },
        Up { x: f32, y: f32, button: u8, mods: Mods },
        /// In CSS pixels. `smooth`: a wheel with steps, that is better seen if it glides.
        Wheel { x: f32, y: f32, dx: f32, dy: f32, smooth: bool, mods: Mods },
        /// `key` and `code` as in the DOM. `text`: what it writes, if anything.
        Key { down: bool, key: String, code: String, text: String, repeat: bool, mods: Mods },
        /// Pasted.
        Text { text: String },
        /// From an input method: what it has for now or, with `done`, what stays.
        Compose { text: String, done: bool },
    }
}

wire! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Edit {
        Undo,
        Redo,
        Cut,
        Copy,
        Delete,
        SelectAll,
    }
}

wire! {
    /// A file that the person has chosen. Where it is, the page does not need to know.
    #[derive(Clone, Default, PartialEq, Debug)]
    pub struct PickedFile {
        pub name: String,
        /// Empty if it is not known.
        pub kind: String,
        /// In milliseconds since 1970.
        pub modified: u64,
        pub data: Blob,
    }
}

/// Frames that are in another process, among the numbers of windows. From here on, no page makes them.
pub const FRAMES: u64 = 1 << 40;
/// For a page in a frame of another process: the window it is in, and that of the tab.
pub const PARENT: u64 = u64::MAX;
pub const TOP: u64 = u64::MAX - 1;

wire! {
    /// Where a page that is in a frame of another process is.
    #[derive(Clone, PartialEq, Debug)]
    pub struct Within {
        /// The origin of the page around.
        pub origin: String,
        pub depth: u8,
        /// It cannot take the whole tab somewhere else.
        pub boxed: bool,
    }
}

wire! {
    /// How the page around sees a frame. The rest of its `View` is not its business.
    #[derive(Clone, Copy, PartialEq, Debug, Default)]
    pub struct Hole {
        pub width: f32,
        pub height: f32,
        pub visible: bool,
        pub focused: bool,
    }
}

wire! {
    /// What a page asks of a frame that is in another process.
    #[derive(Clone, PartialEq, Debug)]
    pub enum ToFrame {
        Hole { hole: Hole },
        Input { input: Input },
        Edit { edit: Edit },
        /// What it drew has been put in its place: there can be more.
        Shown,
        /// Its element is not there any more.
        Leave,
    }
}

wire! {
    /// What is known of one of those frames in the page around.
    #[derive(Clone, PartialEq, Debug)]
    pub enum FromFrame {
        Picture { width: u32, height: u32, damage: Vec<Zone>, pixels: Blob },
        /// It goes to another place.
        Loading,
        Loaded,
        /// The wheel, that is of no use to it.
        Unused { input: Input },
        /// It has gone to the site of the page around, so it is of its process.
        Here { document: u64, head: Head, body: Blob },
        Failed { error: Error },
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub enum ToPage {
        /// The document that comes next is in a frame of another process.
        Within { within: Within },
        /// To the `Fetch` of a frame: it is in another process, that is called so. It waits for `Settle`.
        Elsewhere { id: u64, frame: u64 },
        Frame { frame: u64, news: FromFrame },
        /// Nothing else comes for this page.
        Close,
        /// A new document. `state` and `scroll` are those it had, when coming back to it.
        Open { document: u64, head: Head, body: Blob, state: Option<String>, scroll: (f32, f32), scripts: bool },
        /// The document that comes next was opened by another window, that is still there.
        Opened,
        /// Another window says something to a document of this process. `peer` is its number: 0 is the one that opened it.
        Posted { document: u64, peer: u64, origin: String, data: Blob },
        WindowGone { document: u64, peer: u64 },
        /// Of a database, for the connection that has that number.
        Data { conn: u64, news: News },
        /// To what `Fetch` asked for.
        Reply { id: u64, result: Result<(Head, Blob), Error> },
        /// The beginning of an answer that comes in pieces.
        Head { id: u64, head: Head },
        /// No more come than those that have been read, plus some: see `Taken`.
        Piece { id: u64, data: Blob },
        End { id: u64, error: Option<Error> },
        /// To `Socket`, if it could be.
        Connected { id: u64, protocol: String },
        /// No more come than those that have been read, plus some: see `Taken`.
        Message { id: u64, text: bool, data: Blob },
        /// So much of what was said has gone out.
        Sent { id: u64, bytes: u32 },
        /// Nothing else will come from it. `error`: it did not get to connect.
        Closed { id: u64, code: u16, reason: String, clean: bool, error: Option<Error> },
        View { view: View },
        Input { input: Input },
        Edit { edit: Edit },
        /// Another entry of the history that is this same document.
        Traverse { url: Url, state: Option<String>, scroll: (f32, f32) },
        /// Empty: it is over.
        Find { text: String, forward: bool, again: bool },
        Stop,
        /// The last frame has been seen: there can be another one.
        Shown,
        /// What was drawn before is no longer kept: everything has to be drawn again.
        Redraw,
        /// To say in the console what the memory of its programs goes in.
        Memory,
        Answer { answer: Answer },
        /// Another document of the same site has changed its `localStorage`.
        StorageChanged { key: Option<String>, old: Option<String>, new: Option<String>, url: String },
        /// To `PickFiles`. Empty: the person did not choose any, or they could not be read.
        Files { id: u64, files: Vec<PickedFile> },
        /// What an element of the internal pages asked for.
        Internal { text: String },
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub struct Fetch {
        pub url: Url,
        pub method: String,
        pub headers: Headers,
        pub body: Blob,
        pub destination: Destination,
        pub mode: Mode,
        pub credentials: Credentials,
        pub redirect: Redirect,
        pub cache: CacheMode,
        pub referrer: Option<ReferrerPolicy>,
        pub nonce: String,
        /// For what an `<iframe>` will show: the document that sends it there, if it is not the one it is in.
        pub by: Option<u64>,
    }
}

wire! {
    #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
    pub enum Cursor {
        #[default]
        Default,
        Pointer,
        Text,
        Wait,
        Progress,
        Help,
        Crosshair,
        Move,
        NotAllowed,
        Grab,
        Grabbing,
        ColResize,
        RowResize,
        EwResize,
        NsResize,
        NeswResize,
        NwseResize,
        ZoomIn,
        ZoomOut,
        None,
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub enum ToShell {
        /// What the element of a frame of another process lets it do. `document` is the one that has it.
        Settle { frame: u64, document: u64, scripts: bool, sandbox: Option<String>, hole: Hole },
        Order { frame: u64, order: ToFrame },
        /// What a page in a frame draws: the parts that have changed, one after the other, as those of an `Image`.
        Picture { width: u32, height: u32, damage: Vec<Zone>, pixels: Blob },
        Unused { input: Input },
        /// Takes a frame, or what is around, to another place, in the name of `document`.
        Send { document: u64, peer: u64, url: Url, method: String, body: Blob, kind: String },
        Fetch { id: u64, document: u64, fetch: Fetch },
        /// The same, for what is wanted as it arrives. It is answered with `Head`, `Piece` and `End`; or with `Reply`, if it
        /// fails before or it cannot be seen in pieces.
        Flow { id: u64, document: u64, fetch: Fetch },
        Cancel { id: u64 },
        /// Bytes of an answer that have been read: as many can come.
        Taken { id: u64, bytes: u32 },
        /// A `WebSocket`. It is answered with `Connected` and always, in the end, with `Closed`. `Cancel` cuts it.
        Socket { id: u64, document: u64, url: Url, protocols: Vec<String> },
        Say { id: u64, text: bool, data: Blob },
        /// Says goodbye.
        Hang { id: u64, code: Option<u16>, reason: String },
        /// To the databases of the origin of `document`.
        Data { document: u64, conn: u64, order: Order },
        /// To a window that this document has opened, or to the one that opened it (0). It only arrives if its document is of the
        /// origin `target`, or that is `*`.
        Post { document: u64, peer: u64, target: String, data: Blob },
        /// Takes it to another place. Without `url`, it loads again.
        Steer { document: u64, peer: u64, url: Option<Url> },
        Raise { document: u64, peer: u64 },
        /// Closes it. Without `peer`, its own.
        Shut { document: u64, peer: Option<u64> },
        /// `replace`: without leaving the current one in the history.
        /// `document` is the one that asks for it, that may be inside of the one that goes away.
        Navigate { document: u64, url: Url, method: String, body: Blob, kind: String, replace: bool, new_tab: bool, user: bool },
        Reload,
        /// Steps in the history, forward or back.
        Go { steps: i32 },
        /// `history.pushState` and changes of the fragment.
        Entry { url: Url, state: Option<String>, replace: bool },
        ScrollAt { x: f32, y: f32 },
        /// More rules from a `<meta>`: they can only take permissions away.
        Policy { document: u64, text: String },
        Referrer { document: u64, policy: ReferrerPolicy },
        Title { title: String },
        /// 32 by 32, with the colors multiplied by their alpha. Empty: it has none.
        Icon { pixels: Blob },
        /// From 0 to 1; 1 is everything.
        Progress { value: f32 },
        /// There is a frame in the shared memory: its size and what has changed. It is not touched again until `Shown`.
        Frame { width: u32, height: u32, damage: Vec<Zone> },
        Cursor { cursor: Cursor },
        /// The link under the mouse; empty if there is none.
        Hover { url: String },
        /// `html` is empty if it has no format.
        Clipboard { text: String, html: String },
        /// Asks for what is in the clipboard, that arrives as `Input::Text`.
        Paste,
        Menu { x: f32, y: f32, link: Option<Url>, image: Option<Url>, media: Option<Url>, selection: String, editable: bool },
        Found { current: u32, total: u32 },
        Download { url: Url, name: String },
        /// The dialog to choose files. It always has an answer, `Files`, even if it is not opened. `accept` as in the element.
        PickFiles { id: u64, document: u64, accept: String, several: bool },
        /// `document` is part of `of`, but with no rights of its own: an `<iframe sandbox srcdoc>`, or the one of an
        /// answer that has to lose them (`of` is then the same).
        Apart { document: u64, of: u64 },
        /// The one of an `<iframe>` that is not there any more.
        Gone { document: u64 },
        SetCookie { document: u64, text: String },
        /// Without `value` it is deleted, and without `key` everything is.
        Store { document: u64, key: Option<String>, value: Option<String> },
        Console { level: u8, text: String },
        /// The next one waits for an `Answer`.
        Ask { question: Question },
        /// Something was written in a field, or it was left: for the input method. Without place, there is no field.
        Caret { rect: Option<(f32, (f32, (f32, f32)))> },
        /// An action of an internal page.
        Internal { text: String },
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub enum Question {
        Cookies { document: u64 },
        Storage { document: u64 },
        Alert { text: String },
        Confirm { text: String },
        Prompt { text: String, value: String },
        /// `XMLHttpRequest` without `async`.
        Fetch { document: u64, fetch: Fetch },
        /// A window that this document will know by `number`.
        OpenWindow { document: u64, number: u64, url: Url },
        /// The address of a window, if it is of the same origin.
        Where { document: u64, peer: u64 },
    }
}

wire! {
    #[derive(Clone, PartialEq, Debug)]
    pub enum Answer {
        Text { text: Option<String> },
        Yes { yes: bool },
        Items { items: Vec<(String, String)> },
        Fetched { result: Result<(Head, Blob), Error> },
    }
}

/// Whoever is on the other side: the main process, or a test.
pub trait Host {
    fn send(&self, message: ToShell);
    /// Waits for the answer. What arrives in the meantime is kept for later.
    fn ask(&self, question: Question) -> Answer;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode};

    #[test]
    fn there_and_back() {
        let url: Url = "https://example.com/ñ?a#b".parse().unwrap();
        let m = ToPage::Open {
            document: 7,
            head: Head {
                url: url.clone(),
                status: 200,
                status_text: "OK".into(),
                headers: Headers(vec![("a".into(), "b".into())]),
                tainting: lb_net::Tainting::Cors,
                redirected: true,
                from_cache: false,
                security: None,
            },
            body: Blob(std::sync::Arc::new(vec![1, 2, 3])),
            state: Some("{}".into()),
            scroll: (0.0, 5.5),
            scripts: true,
        };
        let data = encode(&m);
        // `Head` cannot be compared: what comes back has to give the same bytes.
        assert_eq!(encode(&decode::<ToPage>(&data).unwrap()), data);
        for n in 0..data.len() {
            assert!(decode::<ToPage>(&data[..n]).is_none());
        }
        let m = ToShell::Ask {
            question: Question::Prompt {
                text: "¿?".into(),
                value: String::new(),
            },
        };
        assert_eq!(decode::<ToShell>(&encode(&m)), Some(m));
        for e in [Error::Offline, Error::Blocked(lb_net::Blocked::Csp)] {
            assert_eq!(decode::<Error>(&encode(&e)), Some(e));
        }
        // It says that four thousand million texts come next.
        assert!(decode::<Vec<String>>(&[255; 40]).is_none());
        assert!(decode::<ToShell>(&[200, 0, 0]).is_none());
    }
}
