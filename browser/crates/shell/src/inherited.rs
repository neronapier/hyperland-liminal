//! The files that whoever launched the program left open. A terminal, an editor or whatever starts the browser can forget
//! to keep one for itself, and it would go on to all that the browser launches: a page would be born with it in its
//! hands, and no wall takes away what is already open.
use rustix::io::Errno;
use std::io;

/// Input, output and errors: the only ones that a program is given on purpose.
const OWN: u32 = 3;

/// Closes them. It is the first thing that a closed process does, before opening anything of its own.
///
/// If it cannot be done there is no page: it is not known what it would have.
pub fn close() -> io::Result<()> {
    // SAFETY: nothing has been opened yet, so nobody here owns any of these numbers. It touches no memory.
    #[allow(unsafe_code)]
    let done = unsafe { libc::syscall(libc::SYS_close_range, OWN, u32::MAX, 0) };
    if done == 0 {
        return Ok(());
    }
    one_by_one(|n| {
        // SAFETY: the same.
        #[allow(unsafe_code)]
        unsafe {
            libc::close(n)
        }
    })
}

/// Keeps them here: what is launched from now on does not receive them. The main process does not close them, because
/// one can be the way to the screen.
pub fn keep() -> io::Result<()> {
    // SAFETY: it closes nothing now, and touches no memory. Those of Rust are already marked like this.
    #[allow(unsafe_code)]
    let done = unsafe {
        libc::syscall(
            libc::SYS_close_range,
            OWN,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        )
    };
    if done == 0 {
        return Ok(());
    }
    one_by_one(|n| {
        // SAFETY: the same.
        #[allow(unsafe_code)]
        unsafe {
            libc::fcntl(n, libc::F_SETFD, libc::FD_CLOEXEC)
        }
    })
}

/// For kernels older than 5.9, and for those that forbid the call.
fn one_by_one(act: impl Fn(i32) -> i32) -> io::Result<()> {
    let mut all = vec![];
    for f in std::fs::read_dir("/proc/self/fd")? {
        let n = f?.file_name().to_str().and_then(|n| n.parse::<i32>().ok());
        all.extend(n.filter(|n| *n >= OWN as i32));
    }
    for n in all {
        // The one of the folder that has just been read is not there any more.
        if act(n) == -1
            && io::Error::last_os_error().raw_os_error() != Some(Errno::BADF.raw_os_error())
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};
    use std::fs::File;

    #[test]
    fn what_was_left_open_stays_here() {
        let f = File::open("/dev/null").unwrap();
        for old in [false, true] {
            fcntl_setfd(&f, FdFlags::empty()).unwrap();
            if old {
                // SAFETY: as above: it only marks them.
                #[allow(unsafe_code)]
                one_by_one(|n| unsafe { libc::fcntl(n, libc::F_SETFD, libc::FD_CLOEXEC) }).unwrap();
            } else {
                keep().unwrap();
            }
            assert_eq!(fcntl_getfd(&f).unwrap(), FdFlags::CLOEXEC, "{old}");
        }
    }
}
