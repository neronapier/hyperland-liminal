//! What feeds the tokenizer: bytes from the network, text from `document.write`, and the stops at each script.
use crate::encoding::{self, PRESCAN};
use crate::tokenizer::Tokenizer;
use crate::tree::{Builder, Tree};
use crate::{Options, ParseError};
use encoding_rs::{Decoder, Encoding, UTF_8, WINDOWS_1252};
use lb_dom::{Document, NodeId};

/// Why the parser gave control back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// All that had arrived is in the document. Call `push` (or `end`) and then `run`.
    NeedInput,
    /// The end tag of this `<script>` has just been read, and nothing after it: the script may change what comes next
    /// with `write`. See `Parser` for what to do.
    Script(NodeId),
    /// The document is complete.
    Finished,
}

/// Parses a page as it arrives. It does not own the document: between two calls script can change anything in it.
///
/// `run` goes as far as it can. When it returns `Step::Script`, the caller either
/// - runs the script and calls `run` again: that is all, if the script does not write; or
/// - finds out that the script has to be fetched, and calls `script_waits`. When it arrives, `script_ready`, runs it,
///   and `run`.
///
/// While a script runs, `document.write` is `write`, which parses that text on the spot and can find scripts in turn:
/// they are run inside it, `script_done` is called, and `write(doc, "")` goes on with the rest. If one of those has to
/// be fetched, `script_waits`, and `document.write` returns: whatever is written until `script_ready` is kept.
pub struct Parser {
    options: Options,
    tokenizer: Tokenizer,
    tree: Tree,
    /// As they came from the network.
    raw: Vec<u8>,
    raw_at: usize,
    /// `None` before the encoding is chosen, and after the last byte.
    decoder: Option<Decoder>,
    started: bool,
    encoding: &'static Encoding,
    certain: bool,
    /// Every byte read so far means the same in all encodings: it is still possible to change without starting again.
    ascii: bool,
    better: Option<&'static Encoding>,
    ended: bool,
    finished: bool,
    network: Text,
    /// From `document.write`. It goes before what remains in `network`.
    written: Text,
    /// The insertion point of each script that is running, the innermost last: how many bytes of `written` go after it.
    points: Vec<usize>,
    /// Made by script (`document.open`): what is written goes at the end.
    open: bool,
    waiting: bool,
}

/// Text with its line breaks already normalized.
#[derive(Default)]
struct Text {
    text: String,
    at: usize,
    /// The last thing was a CR: a LF right after it is the same line break.
    cr: bool,
}

impl Text {
    fn rest(&self) -> usize {
        self.text.len() - self.at
    }
    fn tidy(&mut self) {
        if self.rest() == 0 {
            self.text.clear();
            self.at = 0;
        }
    }
}

/// CR LF and CR become LF.
fn normalize(text: &str, cr: &mut bool, out: &mut String) {
    let mut rest = text;
    if std::mem::take(cr) {
        rest = rest.strip_prefix('\n').unwrap_or(rest);
        if text.is_empty() {
            *cr = true;
        }
    }
    while let Some(at) = memchr::memchr(b'\r', rest.as_bytes()) {
        out.push_str(&rest[..at]);
        out.push('\n');
        rest = &rest[at + 1..];
        if rest.is_empty() {
            *cr = true;
        }
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    out.push_str(rest);
}

impl Parser {
    /// For a page that comes from the network, or from a file. `charset` is that of the `Content-Type` header; an
    /// unknown one is as good as none.
    pub fn new(options: Options, charset: Option<&str>) -> Self {
        let known = charset.and_then(|c| Encoding::for_label(c.as_bytes()));
        Self {
            tokenizer: Tokenizer::new(options.errors),
            tree: Tree::new(&options),
            options,
            raw: vec![],
            raw_at: 0,
            decoder: known.map(Encoding::new_decoder),
            started: known.is_some(),
            encoding: known.unwrap_or(UTF_8),
            certain: known.is_some(),
            ascii: true,
            better: None,
            ended: false,
            finished: false,
            network: Text::default(),
            written: Text::default(),
            points: vec![],
            open: false,
            waiting: false,
        }
    }

    /// For `document.open`: the text comes from `write`, and `end` is `document.close`.
    pub fn from_script(options: Options) -> Self {
        Self {
            open: true,
            ..Self::new(options, Some("utf-8"))
        }
    }

    /// Bytes that have arrived. They are read in the next `run`.
    pub fn push(&mut self, bytes: &[u8]) {
        if !self.ended {
            self.raw.extend_from_slice(bytes);
        }
    }

    /// There will be no more.
    pub fn end(&mut self) {
        self.ended = true;
    }

    /// Stops for good, as `window.stop`: what has not been read is thrown away.
    pub fn abort(&mut self) {
        (self.ended, self.finished) = (true, true);
        (self.raw, self.raw_at) = (vec![], 0);
        (self.network, self.written) = (Text::default(), Text::default());
        self.points.clear();
    }

    /// The standard name of the encoding in use.
    pub fn encoding(&self) -> &'static str {
        self.encoding.name()
    }

    /// The page has said, too late, that it was in another encoding: it should be parsed again from its first byte,
    /// giving `Parser::new` this one. Who cannot do so may go on.
    pub fn better_encoding(&self) -> Option<&'static str> {
        self.better.map(Encoding::name)
    }

    /// With `Options::errors`, those found so far.
    pub fn errors(&self) -> &[ParseError] {
        self.tokenizer.errors()
    }

    /// The nodes the parser still needs: `Document::collect` must know them if it is called before the end.
    pub fn held(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.tree.held()
    }

    /// Parses all that has arrived, up to the next script. Also after running one.
    pub fn run(&mut self, doc: &mut Document) -> Step {
        self.points.clear();
        self.waiting = false;
        self.start(false);
        loop {
            if self.finished {
                return Step::Finished;
            }
            if self.written.rest() > 0 {
                if let Some(script) = self.feed(doc, Source::Written(0)) {
                    return Step::Script(script);
                }
            } else if self.network.rest() > 0 {
                if let Some(script) = self.feed(doc, Source::Network) {
                    return Step::Script(script);
                }
            } else if !self.decode() {
                if !self.ended {
                    self.tree.freeze(doc);
                    return Step::NeedInput;
                }
                self.finished = true;
                self.tokenizer.finish(&mut Builder {
                    doc,
                    tree: &mut self.tree,
                });
            }
        }
    }

    /// Whether `write` has where to put the text. If not, `document.write` has to open the document again.
    pub fn can_write(&self) -> bool {
        !self.finished && (self.open || !self.points.is_empty())
    }

    /// `document.write`: puts the text where the running script is, and parses it.
    pub fn write(&mut self, doc: &mut Document, text: &str) -> Step {
        if !self.can_write() {
            return Step::Finished;
        }
        let after = self.points.last().copied().unwrap_or(0);
        let w = &mut self.written;
        if after == 0 {
            normalize(text, &mut w.cr, &mut w.text);
        } else {
            // Only when a script writes a script that writes: this piece stands alone.
            let mut clean = String::new();
            normalize(text, &mut false, &mut clean);
            w.text.insert_str(w.text.len() - after, &clean);
        }
        while !self.waiting && self.written.rest() > after {
            if let Some(script) = self.feed(doc, Source::Written(after)) {
                return Step::Script(script);
            }
        }
        self.tree.freeze(doc);
        Step::NeedInput
    }

    /// The last script returned has run. Only needed inside `write`; `run` takes it for granted.
    pub fn script_done(&mut self) {
        self.points.pop();
    }

    /// The last script returned cannot run yet.
    pub fn script_waits(&mut self) {
        self.points.pop();
        self.waiting = true;
    }

    /// The script that was waiting is going to run now, and what it writes goes where the parser stopped.
    pub fn script_ready(&mut self) {
        self.waiting = false;
        self.points = vec![self.written.rest()];
    }

    /// Does not wait for the first 1024 bytes to look for the encoding: for when they take too long.
    pub fn hurry(&mut self) {
        self.start(true);
    }

    fn start(&mut self, now: bool) {
        if self.started {
            return;
        }
        let enough = now || self.ended || self.raw.len() >= PRESCAN;
        let found = encoding::sniff(&self.raw);
        if !enough && !matches!(found, Some((_, true))) {
            return;
        }
        (self.encoding, self.certain) = found.unwrap_or_else(|| {
            let named = |n: &str| Encoding::for_label(n.as_bytes());
            let supposed = self.options.fallback_encoding.and_then(named);
            (supposed.unwrap_or_else(|| self.suppose()), false)
        });
        self.decoder = Some(self.encoding.new_decoder());
        self.started = true;
    }

    fn suppose(&self) -> &'static Encoding {
        match std::str::from_utf8(&self.raw) {
            Ok(_) => UTF_8,
            // Cut in the middle of a character.
            Err(e) if e.error_len().is_none() && !self.ended => UTF_8,
            Err(_) => WINDOWS_1252,
        }
    }

    /// Turns more bytes into text. `false` if there are none left.
    fn decode(&mut self) -> bool {
        const PIECE: usize = 64 * 1024;
        self.network.tidy();
        let Some(decoder) = &mut self.decoder else {
            return false;
        };
        while self.network.rest() == 0 {
            let left = &self.raw[self.raw_at..];
            let mut piece = &left[..left.len().min(PIECE)];
            if !self.certain && self.ascii {
                // Up to the first byte whose meaning depends on the encoding: a `<meta>` before it is still in time.
                match Encoding::ascii_valid_up_to(piece) {
                    0 => self.ascii = piece.is_empty(),
                    n => piece = &piece[..n],
                }
            }
            let last = self.ended && piece.len() == left.len();
            if left.is_empty() && !last {
                break;
            }
            let mut text = String::new();
            let size = decoder.max_utf8_buffer_length(piece.len());
            text.reserve(size.unwrap_or(PIECE * 3 + 64));
            let (_, read, _) = decoder.decode_to_string(piece, &mut text, last);
            self.encoding = decoder.encoding();
            self.raw_at += read;
            normalize(&text, &mut self.network.cr, &mut self.network.text);
            if self.raw_at == self.raw.len() {
                self.raw.clear();
                self.raw_at = 0;
            }
            if last {
                // The decoder has said its last word and cannot be asked again.
                self.decoder = None;
                break;
            }
        }
        self.network.rest() > 0
    }

    /// Gives text to the tokenizer until it stops or runs out. Returns the script that has to run.
    fn feed(&mut self, doc: &mut Document, from: Source) -> Option<NodeId> {
        let (text, after) = match from {
            Source::Network => (&mut self.network, 0),
            Source::Written(after) => (&mut self.written, after),
        };
        let piece = &text.text[text.at..text.text.len() - after];
        let read = self.tokenizer.feed(
            piece,
            &mut Builder {
                doc,
                tree: &mut self.tree,
            },
        );
        text.at += read;
        self.tree.earn(read);
        self.written.tidy();
        if let Some(e) = self.tree.take_encoding() {
            self.declared(e);
        }
        let script = self.tree.take_script()?;
        self.tree.freeze(doc);
        self.points.push(self.written.rest());
        Some(script)
    }

    /// The page has a `<meta>` with its encoding.
    fn declared(&mut self, e: &'static Encoding) {
        let e = encoding::from_page(e);
        if self.certain || self.better.is_some() {
            return;
        }
        if self.encoding == encoding_rs::UTF_16LE
            || self.encoding == encoding_rs::UTF_16BE
            || self.encoding == e
        {
            self.certain = true;
        } else if self.ascii && e.is_ascii_compatible() {
            self.encoding = e;
            if self.decoder.is_some() {
                self.decoder = Some(e.new_decoder_without_bom_handling());
            }
            self.certain = true;
        } else {
            self.better = Some(e);
        }
    }
}

enum Source {
    Network,
    /// Except the last bytes, which go after the insertion point.
    Written(usize),
}

/// Parses `html` as if it were inside `context` (`innerHTML`). Returns a loose `Fragment` of the same document. Its
/// scripts are marked as already run, as the standard says.
pub fn parse_fragment(
    doc: &mut Document,
    context: NodeId,
    html: &str,
    options: &Options,
) -> NodeId {
    let mut tokenizer = Tokenizer::new(false);
    let (mut tree, fragment) = Tree::for_fragment(options, doc, context, &mut tokenizer);
    let mut clean = String::new();
    normalize(html, &mut false, &mut clean);
    let mut builder = Builder {
        doc,
        tree: &mut tree,
    };
    builder.tree.earn(clean.len());
    let mut at = 0;
    while at < clean.len() {
        at += tokenizer.feed(&clean[at..], &mut builder);
        builder.tree.take_script();
        builder.tree.take_encoding();
    }
    tokenizer.finish(&mut builder);
    fragment
}
