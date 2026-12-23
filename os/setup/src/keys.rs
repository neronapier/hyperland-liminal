//! What each key types, for the drawing of the keyboard. libxkbcommon is what Hyprland itself uses to read them.
use crate::Res;
use serde_json::{Map, Value, json};
use std::{
    ffi::{CString, c_char, c_int, c_void},
    fs, ptr,
};

const LAYOUTS: &str = "/usr/share/X11/xkb/rules/base.lst";

#[repr(C)]
struct RuleNames {
    rules: *const c_char,
    model: *const c_char,
    layout: *const c_char,
    variant: *const c_char,
    options: *const c_char,
}

#[link(name = "xkbcommon")]
unsafe extern "C" {
    fn xkb_context_new(flags: c_int) -> *mut c_void;
    fn xkb_context_unref(context: *mut c_void);
    fn xkb_keymap_new_from_names(context: *mut c_void, names: *const RuleNames, flags: c_int) -> *mut c_void;
    fn xkb_keymap_unref(keymap: *mut c_void);
    fn xkb_keymap_key_get_syms_by_level(keymap: *mut c_void, key: u32, layout: u32, level: u32, syms: *mut *const u32) -> c_int;
    fn xkb_keysym_to_utf32(sym: u32) -> u32;
}

/// The keys that change, as xkb calls them, and the code of the first of each run.
const RUNS: [(&str, u32, u32, u32); 7] = [
    ("TLDE", 49, 0, 0),
    ("AE", 10, 1, 12),
    ("AD", 24, 1, 12),
    ("AC", 38, 1, 11),
    ("BKSL", 51, 0, 0),
    ("LSGT", 94, 0, 0),
    ("AB", 52, 1, 10),
];

/// `dead_grave` is 0xfe50 and the rest follow it.
const DEAD: [&str; 20] = ["`", "´", "^", "~", "¯", "˘", "˙", "¨", "°", "˝", "ˇ", "¸", "˛", "ͺ", "゛", "゜", "◌̣", "◌̉", "◌̛", "/"];

fn symbol(sym: u32) -> String {
    if let Some(d) = sym.checked_sub(0xfe50).and_then(|i| DEAD.get(i as usize)) {
        return (*d).into();
    }
    // SAFETY: a pure function of a number.
    let c = char::from_u32(unsafe { xkb_keysym_to_utf32(sym) }).unwrap_or('\0');
    if c.is_control() || c.is_whitespace() || c == '\u{ad}' { String::new() } else { c.into() }
}

/// Whether xkb's list has the pair: with other names it would look for files with them.
fn known(list: &str, layout: &str, variant: &str) -> bool {
    let section = |name: &'static str| {
        list.lines().skip_while(move |l| l.trim_end() != name).skip(1).take_while(|l| !l.starts_with('!')).map(str::trim)
    };
    section("! layout").any(|l| l.split_whitespace().next() == Some(layout))
        && (variant.is_empty()
            || section("! variant").any(|l| {
                let mut words = l.split_whitespace();
                words.next() == Some(variant) && words.next().and_then(|w| w.strip_suffix(':')) == Some(layout)
            }))
}

/// `{"AE01": ["1", "!", "|", "¡"], …}`: alone, with Shift, with AltGr and with both.
pub fn keys(layout: &str, variant: &str) -> Res<Value> {
    let list = fs::read_to_string(LAYOUTS).map_err(|e| format!("{LAYOUTS}: {e}"))?;
    if !known(&list, layout, variant) {
        return Err(format!("teclado desconocido: {layout} {variant}").trim_end().into());
    }
    let (l, v) = (CString::new(layout).map_err(|e| e.to_string())?, CString::new(variant).map_err(|e| e.to_string())?);
    let names =
        RuleNames { rules: ptr::null(), model: ptr::null(), layout: l.as_ptr(), variant: v.as_ptr(), options: ptr::null() };
    let mut out = Map::new();
    // SAFETY: the strings outlive the calls, both objects are checked before use and freed once,
    // and the list of symbols belongs to the keymap and is read while it is alive.
    unsafe {
        let context = xkb_context_new(0);
        if context.is_null() {
            return Err("no se pudo leer la lista de teclados".into());
        }
        let keymap = xkb_keymap_new_from_names(context, &names, 0);
        if !keymap.is_null() {
            for (name, code, first, last) in RUNS {
                for i in first..=last {
                    let levels = (0..4).map(|level| {
                        let mut syms = ptr::null();
                        let n = xkb_keymap_key_get_syms_by_level(keymap, code + i - first, 0, level, &mut syms);
                        if n > 0 && !syms.is_null() { symbol(*syms) } else { String::new() }
                    });
                    let key = if last == 0 { name.to_owned() } else { format!("{name}{i:02}") };
                    out.insert(key, levels.collect::<Vec<_>>().into());
                }
            }
            xkb_keymap_unref(keymap);
        }
        xkb_context_unref(context);
    }
    if out.is_empty() { Err(format!("no se pudo leer el teclado {layout} {variant}")) } else { Ok(json!(out)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list() {
        let list = "! model\n  es  X\n\n! layout\n  es  Spanish\n  us  English\n\n! variant\n  dvorak  es: Spanish (Dvorak)\n! option\n  x:y  z\n";
        assert!(known(list, "es", "") && known(list, "es", "dvorak"));
        for (l, v) in [("", ""), ("X", ""), ("us", "dvorak"), ("es", "Spanish"), ("../es", ""), ("x:y", "")] {
            assert!(!known(list, l, v), "{l} {v}");
        }
    }

    #[test]
    fn symbols() {
        assert_eq!(
            (symbol(0xf1).as_str(), symbol(0xfe51).as_str(), symbol(0xfe03).as_str(), symbol(0x20).as_str()),
            ("ñ", "´", "", "")
        );
    }
}
