//! Gives back to the system the memory that a page has freed.
//!
//! The allocator of the C library keeps what is freed between things still in use: after loading a heavy page, tens of
//! megabytes. It only gives them back when asked, and asking takes a few milliseconds: it is for quiet moments.
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(10);
/// Nothing to do for this long: the page is not moving.
const QUIET: Duration = Duration::from_millis(100);
/// Nor has anything arrived for this long: nobody is scrolling or typing.
const ALONE: Duration = Duration::from_secs(2);

pub struct Trim {
    last: Instant,
    arrived: Instant,
    /// Something has been done since the last time.
    busy: bool,
}
impl Default for Trim {
    fn default() -> Trim {
        let now = Instant::now();
        Trim {
            last: now,
            arrived: now,
            busy: true,
        }
    }
}
impl Trim {
    pub fn arrived(&mut self) {
        self.arrived = Instant::now();
        self.busy = true;
    }
    /// `next`: when there is something to do again. Says when to ask once more, if nothing happens before.
    pub fn quiet(&mut self, next: Option<Instant>) -> Option<Instant> {
        let now = Instant::now();
        if !self.busy {
            return next;
        }
        let due = (self.last + EVERY).max(self.arrived + ALONE);
        if now < due {
            return Some(next.map_or(due, |n| n.min(due)));
        }
        if next.is_none_or(|n| n > now + QUIET) {
            lb_gfx::forget_pixels(ALONE);
            give_back();
            self.last = Instant::now();
            self.busy = false;
        }
        next
    }
}

/// With `large_apart`, the only `unsafe` of the program. `malloc_trim` takes a number and touches nothing that is in use: it may be called
/// at any time and from any thread, and there is no safe way to it.
#[cfg(target_env = "gnu")]
#[allow(unsafe_code)]
fn give_back() {
    // SAFETY: it has no conditions; it only looks at what is already free, with the locks of the allocator.
    unsafe {
        libc::malloc_trim(0);
    }
}
#[cfg(not(target_env = "gnu"))]
fn give_back() {}

/// What is large, such as the pixels of a photo, is asked to the system and given back to it at once. The library does it
/// at first, but it raises that size up to 32 MB when it sees large ones go: then they stay among the rest.
#[cfg(target_env = "gnu")]
#[allow(unsafe_code)]
pub fn large_apart() {
    const LARGE: libc::c_int = 256 << 10;
    /// Free at the end before it is given back: with less, it would be asking for it again and again.
    const SPARE: libc::c_int = 8 << 20;
    // SAFETY: two numbers for the allocator, that takes them with its own lock, before there are other threads.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE);
        libc::mallopt(libc::M_TRIM_THRESHOLD, SPARE);
    }
}
#[cfg(not(target_env = "gnu"))]
pub fn large_apart() {}
