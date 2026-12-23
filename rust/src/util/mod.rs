//! What every command shares.
mod bus;
mod dates;
mod errors;
mod hypr;
pub mod ipp;
mod net;
mod paths;
mod process;
mod settings;

pub use bus::*;
pub use dates::*;
pub use errors::readable;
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
    let _turn = zone_turn();
    // SAFETY: `t` and `buf` outlive the calls, and strftime is told the size of `buf`.
    let n = unsafe {
        let when = libc::time(std::ptr::null_mut());
        let mut t: libc::tm = std::mem::zeroed();
        libc::localtime_r(&when, &mut t);
        libc::strftime(buf.as_mut_ptr().cast(), buf.len(), fmt.as_ptr(), &t)
    };
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// What arrives through the standard input, up to 1 MB. Secrets come this way, never as arguments.
pub fn stdin_text() -> Res<String> {
    use std::io::Read;
    let mut text = String::new();
    std::io::stdin().take(1 << 20).read_to_string(&mut text).map_err(|e| format!("entrada: {e}"))?;
    Ok(text)
}

pub fn stdin_json() -> Res<serde_json::Value> {
    serde_json::from_str(&stdin_text()?).map_err(|e| format!("entrada no válida: {e}"))
}

/// Prints the answer for the interface.
pub fn answer(v: &serde_json::Value) -> Res<i32> {
    println!("{v}");
    Ok(0)
}

/// `on` or `off`.
pub fn on_off(text: &str) -> Res<bool> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("se esperaba «on» u «off», no «{text}»")),
    }
}

/// Text of the system translated to the language of the session, from the files other programs install.
pub fn translated(domain: &str, text: &str) -> String {
    unsafe extern "C" {
        fn dgettext(domain: *const libc::c_char, text: *const libc::c_char) -> *const libc::c_char;
    }
    static LOCALE: std::sync::Once = std::sync::Once::new();
    // SAFETY: called once, and this program has no other thread that reads the locale.
    LOCALE.call_once(|| unsafe {
        libc::setlocale(libc::LC_MESSAGES, c"".as_ptr());
        libc::setlocale(libc::LC_CTYPE, c"C.UTF-8".as_ptr());
    });
    let (Ok(d), Ok(t)) = (std::ffi::CString::new(domain), std::ffi::CString::new(text)) else { return text.to_owned() };
    if text.is_empty() {
        return String::new();
    }
    // SAFETY: both are valid C strings, and the answer is one of them or a constant of the library.
    unsafe { std::ffi::CStr::from_ptr(dgettext(d.as_ptr(), t.as_ptr())) }.to_string_lossy().into_owned()
}

/// With its first letter as a capital.
pub fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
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
