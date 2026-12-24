//! The video player of the system, that opens a video this engine does not play. It runs outside of the sandbox, as
//! any other program: all it gets from the page is one address, and only after the person chooses it in a menu of the
//! browser.
use lb_net::Url;
use std::process::{Command, Stdio};

const PLAYER: &str = "mpv";
/// Always these. Without `ytdl`, that would run another program with the address, nor playlists that point to files.
const OPTIONS: [&str; 6] = [
    "--no-terminal",
    "--force-window=immediate",
    "--ytdl=no",
    "--load-unsafe-playlists=no",
    // What comes after is an address, even if it looks like an option.
    "--",
    // Where the address goes.
    "",
];
const LONGEST: usize = 8 << 10;

/// Of the web, and nothing else: there is no way to make one that is not.
#[derive(Clone, Debug, PartialEq)]
pub struct Address(String);

impl Address {
    pub fn new(url: &Url) -> Option<Self> {
        let text = url.without_fragment().to_string();
        let web = text.starts_with("http://") || text.starts_with("https://");
        let plain = text.bytes().all(|b| b.is_ascii_graphic());
        (web && plain && text.len() <= LONGEST).then_some(Self(text))
    }

    pub fn text(&self) -> &str {
        &self.0
    }

    fn arguments(&self) -> [&str; 6] {
        let mut a = OPTIONS;
        a[5] = &self.0;
        a
    }
}

/// Whether it is installed.
pub fn is_there() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(PLAYER).is_file()))
}

pub fn open(address: &Address) {
    let child = Command::new(PLAYER)
        .args(address.arguments())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
        }
        Err(e) => eprintln!("liminal-browser: {PLAYER}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_the_web() {
        let a = |s: &str| s.parse::<Url>().ok().and_then(|u| Address::new(&u));
        for bad in [
            "file:///etc/passwd",
            "data:video/mp4,x",
            "blob:https://example.com/1",
            "liminal:inicio",
            "javascript:1",
            "edl://a",
            "--script=/tmp/x.lua",
        ] {
            assert_eq!(a(bad), None, "{bad}");
        }
        assert_eq!(
            a(&format!("https://example.com/{}", "a".repeat(9000))),
            None
        );
        // Spaces, quotes and new lines arrive escaped, and it is always the last argument, after `--`.
        let v = a("https://example.com/a b\n\"--script=x.mp4?--ytdl=yes#t=3").unwrap();
        let all = v.arguments();
        assert_eq!(all[4], "--");
        assert!(
            all[5].starts_with("https://example.com/a%20b"),
            "{}",
            all[5]
        );
        assert!(!all[5].contains([' ', '\n', '"', '#']), "{}", all[5]);
        assert_eq!(all[..5], OPTIONS[..5]);
    }
}
