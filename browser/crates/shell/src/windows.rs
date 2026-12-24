//! Windows that a page has opened with `window.open` and that go on talking with it: those of «Entrar con…».
//! Each one is a tab with a process of its own, so what they say to each other goes through here, where it is known who
//! is who: neither says its own origin nor sees what is not for it.
use crate::{app::App, guests::Place};
use lb_net::{Head, Origin, Request, Url, types::Client};
use lb_page::{
    protocol::{Answer, Question, ToPage, ToShell},
    wire::Blob,
};

/// What a page can have without reading before those of other windows are lost.
const MAX_PENDING: usize = 64 << 20;
/// For a page, whoever opened it.
const OPENER: u64 = 0;

/// That one window has opened another and both know it.
pub(crate) struct Bond {
    pub(crate) opener: u64,
    /// Which of its pages opened it: that of the tab or that of one of its frames.
    pub(crate) place: Place,
    /// The document that opened it. When it goes, so does the bond.
    document: u64,
    /// How that document calls the other one.
    number: u64,
    pub(crate) child: u64,
    /// It has not had a document of its own yet.
    fresh: bool,
}

/// `Cross-Origin-Opener-Policy`: whether a page wants to be alone with those of its origin.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) enum Alone {
    #[default]
    No,
    /// But it keeps those that it opens.
    AllowPopups,
    Yes,
    Always,
}

impl Alone {
    pub(crate) fn of(head: &Head) -> Self {
        if !head.url.origin().is_trustworthy() {
            return Self::No;
        }
        let v = head.headers.joined("cross-origin-opener-policy");
        let v = v.unwrap_or_default();
        match v.split(';').next().unwrap_or_default().trim() {
            "same-origin" | "same-origin-plus-coep" => Self::Yes,
            "same-origin-allow-popups" => Self::AllowPopups,
            "noopener-allow-popups" => Self::Always,
            _ => Self::No,
        }
    }

    /// Whether a page can keep the one that opened it.
    fn together(from: (Self, &Origin), to: (Self, &Origin), fresh: bool) -> bool {
        match (from.0, to.0) {
            (_, Self::Always) => false,
            (Self::No, Self::No) => true,
            (Self::AllowPopups, Self::No) => fresh,
            (a, b) => a == b && from.1 == to.1,
        }
    }
}

impl App {
    /// What a page says to its windows, or asks about them. The rest comes back.
    #[allow(clippy::result_large_err)]
    pub(crate) fn between_windows(
        &mut self,
        i: usize,
        from: Place,
        m: ToShell,
    ) -> Result<(), ToShell> {
        match m {
            ToShell::Ask {
                question:
                    Question::OpenWindow {
                        document,
                        number,
                        url,
                    },
            } => {
                let yes = self.open_window(i, from, document, number, url);
                self.answer_page(i, from, Answer::Yes { yes });
            }
            ToShell::Ask {
                question: Question::Where { document, peer },
            } => {
                let text = self.where_is(i, from, document, peer);
                self.answer_page(i, from, Answer::Text { text });
            }
            ToShell::Post {
                document,
                peer,
                target,
                data,
            } => self.post_to(i, from, document, peer, &target, data),
            ToShell::Steer {
                document,
                peer,
                url,
            } => self.steer(i, from, document, peer, url),
            ToShell::Raise { document, peer } => {
                // Without the person, a page does not take the place of another.
                if let Some(to) = self.peer(i, from, document, peer)
                    && self.active == i
                    && self.tabs[i].acted(from)
                {
                    self.show_tab(to);
                }
            }
            ToShell::Shut { document, peer } => {
                let which = match peer {
                    None if self.top_document(i) == Some(document) && from.1 == 0 => Some(i),
                    // The one that opened it is not its own.
                    None | Some(OPENER) => None,
                    Some(n) => self.peer(i, from, document, n),
                };
                if let Some(x) = which.filter(|x| self.tabs[*x].by_page) {
                    self.close_tab(x);
                }
            }
            m => return Err(m),
        }
        Ok(())
    }

    /// For the tests: as if the process of a tab had been taken.
    #[doc(hidden)]
    pub fn pretend(&mut self, i: usize, m: ToShell) {
        self.message(i, m);
    }
    /// The same with the process of a frame: the number of the frame says which one.
    #[doc(hidden)]
    pub fn pretend_frame(&mut self, i: usize, frame: usize, m: ToShell) {
        let place = self.tabs[i].guests.places().nth(frame);
        if let Some(place) = place {
            self.guest_message(i, place, m);
        }
    }
    #[doc(hidden)]
    pub fn links(&self) -> Vec<u64> {
        self.bonds.iter().map(|b| b.number).collect()
    }

    fn answer_page(&mut self, i: usize, to: Place, answer: Answer) {
        self.tabs[i].send_at(to, ToPage::Answer { answer });
    }

    fn top_document(&self, i: usize) -> Option<u64> {
        self.tabs[i].process()?.desk.document()
    }

    fn client(&self, i: usize, place: Place, document: u64) -> Option<Client> {
        self.tabs[i].desk_at(place)?.client_of(document)
    }

    /// The tab that a document calls so.
    fn peer(&self, i: usize, from: Place, document: u64, peer: u64) -> Option<usize> {
        self.client(i, from, document)?;
        let id = self.tabs[i].id;
        let to = if peer == OPENER {
            let b = self.bonds.iter().find(|b| b.child == id)?;
            (self.top_document(i) == Some(document) && from.1 == 0).then_some(b.opener)?
        } else {
            let mine =
                |b: &&Bond| (b.opener, b.place, b.document, b.number) == (id, from, document, peer);
            self.bonds.iter().find(mine)?.child
        };
        self.find(to)
    }

    fn open_window(&mut self, i: usize, from: Place, document: u64, number: u64, url: Url) -> bool {
        let blank = url.to_string() == "about:blank";
        if !blank && !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let Some(client) = self.client(i, from, document) else {
            return false;
        };
        // From a sandbox, the window would have to be in it too.
        if client.origin.is_opaque() || !client.policies.sandbox_allows("allow-popups") {
            return false;
        }
        let tab = &mut self.tabs[i];
        let id = tab.id;
        let known =
            |b: &Bond| (b.opener, b.place, b.document, b.number) == (id, from, document, number);
        if number == OPENER || tab.site == "liminal:" || self.bonds.iter().any(known) {
            return false;
        }
        let alone = tab.alone;
        if !tab.acted(from) {
            return false;
        }
        let Some(process) = tab.process_mut() else {
            return false;
        };
        let same = process.desk.origin() == Some(&client.origin);
        if !process.may_open_tab() {
            return false;
        }
        let to = self.empty_tab(true);
        let child = self.tabs[to].id;
        self.tabs[to].by_page = true;
        self.tabs[to].alone = alone;
        // A frame of another origin does not keep it if the page wants to be alone.
        if same || alone == Alone::No {
            self.bonds.push(Bond {
                opener: id,
                place: from,
                document,
                number,
                child,
                fresh: true,
            });
        }
        let mut r = Request::navigate(url);
        r.client = Some(client.into());
        self.go(to, r, crate::app::How::New, false);
        true
    }

    /// Only for those of the same origin, as from the address one can learn what the other is doing.
    fn where_is(&self, i: usize, from: Place, document: u64, peer: u64) -> Option<String> {
        let Some(to) = self.peer(i, from, document, peer) else {
            return Some("about:blank".into());
        };
        let from = self.client(i, from, document)?.origin;
        let there = self.tabs[to].process().and_then(|p| p.desk.client());
        let Some(there) = there else {
            // It has not begun: it is still empty.
            return Some("about:blank".into());
        };
        let url = self.tabs[to].url()?.to_string();
        (there.origin == from || url == "about:blank").then_some(url)
    }

    fn post_to(
        &mut self,
        i: usize,
        from: Place,
        document: u64,
        peer: u64,
        target: &str,
        data: Blob,
    ) {
        let id = self.tabs[i].id;
        let Some(to) = self.peer(i, from, document, peer) else {
            return;
        };
        let Some(sender) = self.client(i, from, document) else {
            return;
        };
        // Which of its documents hears it, and how it calls this one.
        let (place, there, name) = if peer == OPENER {
            let Some(b) = self.bonds.iter().find(|b| b.child == id) else {
                return;
            };
            (b.place, b.document, b.number)
        } else {
            let Some(d) = self.top_document(to) else {
                return;
            };
            ((self.tabs[to].process_number(), 0), d, OPENER)
        };
        let Some(client) = self.client(to, place, there) else {
            return;
        };
        let its = &client.origin;
        if target != "*" && (its.is_opaque() || its.to_string() != target) {
            return;
        }
        let full = |p: &crate::process::Process| p.pending() + data.0.len() > MAX_PENDING;
        if self.tabs[to].process().is_none_or(full) {
            return;
        }
        self.tabs[to].send_at(
            place,
            ToPage::Posted {
                document: there,
                peer: name,
                origin: sender.origin.to_string(),
                data,
            },
        );
    }

    fn steer(&mut self, i: usize, from: Place, document: u64, peer: u64, url: Option<Url>) {
        let Some(to) = self.peer(i, from, document, peer) else {
            return;
        };
        let Some(client) = self.client(i, from, document) else {
            return;
        };
        // The one that opened it was already there: another site cannot change it for a false one.
        if peer == OPENER {
            let its = self.tabs[to].process().and_then(|p| p.desk.origin());
            if its != Some(&client.origin) {
                return;
            }
        }
        let Some(url) = url.or_else(|| self.tabs[to].url().cloned()) else {
            return;
        };
        if !matches!(url.scheme(), "http" | "https") {
            return;
        }
        let mut r = Request::navigate(url);
        r.client = Some(client.into());
        self.go(to, r, crate::app::How::New, false);
    }

    /// A tab is about to have another document.
    pub(crate) fn before_document(&mut self, i: usize, head: &Head, failed: bool) {
        let id = self.tabs[i].id;
        let origin = head.url.origin();
        let mut alone = match failed {
            true => Alone::No,
            false => Alone::of(head),
        };
        let before = self.tabs[i].alone;
        let old = self.tabs[i].process().and_then(|p| p.desk.origin());
        if let Some(b) = self.bonds.iter().position(|b| b.child == id) {
            let fresh = std::mem::take(&mut self.bonds[b].fresh);
            if head.url.to_string() == "about:blank" {
                // It is of whoever opened it.
                alone = before;
                self.bonds[b].fresh = fresh;
            } else if !failed {
                let from = self.find(self.bonds[b].opener);
                let from = from.and_then(|t| {
                    let p = self.tabs[t].process()?;
                    Some((self.tabs[t].alone, p.desk.origin()?.clone()))
                });
                let (was, by) = match (fresh, old, from) {
                    (false, Some(o), _) => (before, o.clone()),
                    (_, _, Some(f)) => f,
                    _ => (before, origin.clone()),
                };
                if !Alone::together((was, &by), (alone, &origin), fresh) {
                    self.untie(|b| b.child == id);
                }
            }
        }
        self.tabs[i].alone = alone;
        // Those that the document that goes had opened are left without it.
        self.untie(|b| b.opener == id);
    }

    /// Ends some, and says it to whoever is left.
    pub(crate) fn untie(&mut self, which: impl Fn(&Bond) -> bool) {
        let (gone, left) = std::mem::take(&mut self.bonds)
            .into_iter()
            .partition(|b| which(b));
        self.bonds = left;
        for b in gone {
            let sides = [
                (b.opener, Some((b.place, b.document)), b.number),
                (b.child, None, OPENER),
            ];
            for (tab, document, peer) in sides {
                let Some(i) = self.find(tab) else { continue };
                let first = (self.tabs[i].process_number(), 0);
                let its = document.or_else(|| Some((first, self.top_document(i)?)));
                if let Some((place, document)) = its {
                    self.tabs[i].send_at(place, ToPage::WindowGone { document, peer });
                }
            }
        }
    }

    /// The one that has to be seen when `tab` closes, if another one opened it.
    pub(crate) fn opener_of(&self, tab: u64) -> Option<u64> {
        self.bonds.iter().find(|b| b.child == tab).map(|b| b.opener)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_wants_to_be_alone_is_alone() {
        let o = |t: &str| t.parse::<Url>().unwrap().origin();
        let (a, b) = (o("https://uno.example/"), o("https://dos.example/"));
        let (no, pop, yes, always) = (Alone::No, Alone::AllowPopups, Alone::Yes, Alone::Always);
        for (from, to, fresh, right) in [
            ((no, &a), (no, &b), true, true),
            ((pop, &a), (no, &b), true, true),
            ((pop, &a), (no, &b), false, false),
            ((yes, &a), (no, &b), true, false),
            ((yes, &a), (yes, &a), true, true),
            ((yes, &a), (yes, &b), true, false),
            ((no, &a), (yes, &b), false, false),
            ((no, &a), (pop, &b), true, false),
            ((always, &a), (always, &a), true, false),
        ] {
            assert_eq!(Alone::together(from, to, fresh), right, "{from:?} {to:?}");
        }
    }
}
