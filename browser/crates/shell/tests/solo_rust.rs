//! Everything is Rust and written here: neither engines of others nor libraries of the system get in without this failing.
use std::{path::Path, process::Command};

/// The only one with C and assembly inside: the cryptography of `rustls`.
const ALLOWED: &[&str] = &["ring"];
/// Pieces of other browsers or engines.
const FOREIGN: &[&str] = &[
    "html5ever",
    "markup5ever",
    "xml5ever",
    "cssparser",
    "selectors",
    "stylo",
    "taffy",
    "boa_engine",
    "rquickjs",
    "v8",
    "mozjs",
    "wry",
    "webkit2gtk",
    "webview2",
    "cef",
    "tao",
    "servo",
    "blitz",
    "openssl",
    "native-tls",
    "aws-lc-rs",
    "harfbuzz-sys",
    "freetype-sys",
    "skia-safe",
    "cairo-rs",
];

#[test]
fn no_engine_or_library_of_others() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO"))
            .args(args)
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    let tree = run(&[
        "tree",
        "--offline",
        "-p",
        "lb-shell",
        "-e",
        "normal,build",
        "--prefix",
        "none",
    ]);
    let names: Vec<&str> = tree.lines().filter_map(|l| l.split(' ').next()).collect();
    assert!(names.len() > 50);
    for n in names {
        assert!(!FOREIGN.contains(&n), "{n} es parte del motor de otro");
    }
    // Whoever is compiled with something other than Rust says so with `links` or needs `cc`.
    // What only other systems use has not been downloaded in a clean computer.
    let linux = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let all = run(&[
        "metadata",
        "--offline",
        "--format-version",
        "1",
        "--filter-platform",
        &linux,
    ]);
    for l in all.split("\"links\":\"").skip(1) {
        let name = l.split('"').next().unwrap_or_default();
        assert!(name.starts_with("ring_core"), "se enlaza {name}");
    }
    // That of Wayland only compiles C with this option.
    let own = run(&[
        "tree",
        "--offline",
        "-p",
        "lb-shell",
        "--prefix",
        "none",
        "-i",
        "wayland-backend",
        "--depth",
        "0",
        "-f",
        "{f}",
    ]);
    assert!(!own.trim().split(',').any(|f| f == "log"), "{own}");
    let who = run(&[
        "tree",
        "--offline",
        "-p",
        "lb-shell",
        "-e",
        "normal,build",
        "--prefix",
        "none",
        "-i",
        "cc",
        "--depth",
        "1",
    ]);
    for l in who.lines().skip(1) {
        let name = l.split(' ').next().unwrap_or_default();
        assert!(
            ALLOWED.contains(&name) || name == "wayland-backend",
            "{name} compila C"
        );
    }
}

#[test]
fn only_the_c_library_is_needed() {
    let o = Command::new("ldd")
        .arg(env!("CARGO_BIN_EXE_liminal-browser"))
        .output()
        .unwrap();
    let said = String::from_utf8(o.stdout).unwrap();
    let names: Vec<&str> = said
        .lines()
        .filter_map(|l| l.split_whitespace().next()?.rsplit('/').next())
        .collect();
    assert!(names.iter().any(|n| n.starts_with("libc.so")), "{said}");
    for n in names {
        let good = [
            "linux-vdso",
            "ld-linux",
            "libc.so",
            "libm.so",
            "libgcc_s.so",
        ]
        .iter()
        .any(|g| n.starts_with(g));
        assert!(good, "se enlaza {n}:\n{said}");
    }
}
