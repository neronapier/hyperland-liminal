//! What every command shares.
mod hypr;
mod net;
mod paths;
mod process;
mod settings;

pub use hypr::*;
pub use net::*;
pub use paths::*;
pub use process::*;
pub use settings::*;

/// Errors are messages for the user.
pub type Res<T = ()> = Result<T, String>;

/// Pseudo-random number below `n`, from the kernel.
pub fn random(n: usize) -> usize {
    use std::io::Read;
    let mut b = [0u8; 8];
    let _ = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    (u64::from_le_bytes(b) % n.max(1) as u64) as usize
}

/// Local time, in the format of strftime(3).
pub fn now(fmt: &str) -> String {
    let fmt = std::ffi::CString::new(fmt).expect("formato sin nulos");
    let mut buf = [0u8; 128];
    // SAFETY: `t` and `buf` outlive the calls, and strftime is told the size of `buf`.
    let n = unsafe {
        let when = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&when, &mut t);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr(), &t)
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_as_date_prints_it() {
        // Twice, in case the minute changes in between.
        let same = || now("%Y-%m-%d %H.%M %z") == output("date", &["+%Y-%m-%d %H.%M %z"]).unwrap();
        assert!(same() || same());
    }
}
