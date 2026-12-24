//! From the keys of the system to those of the web: their name, what they write, and the dead keys.
use crate::ui::Key;
use kbvm::{
    Components, GroupIndex, Keycode, Keysym, ModifierMask,
    lookup::LookupTable,
    xkb::{
        Context,
        compose::{ComposeTable, FeedResult, State},
        diagnostic::Diagnostic,
    },
};
use lb_page::protocol::Mods;

#[derive(Default)]
pub struct Keyboard {
    table: Option<LookupTable>,
    state: Components,
    compose: Option<(ComposeTable, State)>,
}

impl Keyboard {
    pub fn set_keymap(&mut self, map: &[u8]) {
        let context = Context::default();
        let mut told: Vec<Diagnostic> = vec![];
        match context.keymap_from_bytes(&mut told, None, map) {
            Ok(k) => self.table = Some(k.to_builder().build_lookup_table()),
            Err(e) => eprintln!("liminal-browser: no se entiende el mapa del teclado: {e}"),
        }
        if self.compose.is_none() {
            self.compose = context.compose_table_builder().build(&mut told).map(|t| {
                let s = t.create_state();
                (t, s)
            });
        }
    }

    pub fn set_modifiers(&mut self, pressed: u32, latched: u32, locked: u32, group: u32) {
        self.state.mods_pressed = ModifierMask(pressed);
        self.state.mods_latched = ModifierMask(latched);
        self.state.mods_locked = ModifierMask(locked);
        self.state.group_locked = GroupIndex(group);
        self.state.update_effective();
    }

    pub fn mods(&self) -> Mods {
        let has = |m: ModifierMask| self.state.mods.0 & m.0 != 0;
        Mods {
            ctrl: has(ModifierMask::CONTROL),
            shift: has(ModifierMask::SHIFT),
            alt: has(ModifierMask::ALT),
            logo: has(ModifierMask::SUPER),
        }
    }

    pub fn repeats(&self, evdev: u32) -> bool {
        self.table
            .as_ref()
            .is_some_and(|t| t.repeats(Keycode::from_evdev(evdev)))
    }

    pub fn key(&mut self, evdev: u32, down: bool, repeat: bool) -> Key {
        let mods = self.mods();
        let mut k = Key {
            down,
            code: code(evdev).into(),
            repeat,
            mods,
            ..Key::default()
        };
        let Some(table) = &self.table else { return k };
        let found = table
            .lookup(
                self.state.group,
                self.state.mods,
                Keycode::from_evdev(evdev),
            )
            .with_ctrl_transform(false)
            .into_iter()
            .next();
        let Some(found) = found else { return k };
        let (mut sym, mut text) = (
            found.keysym(),
            found.char().map(String::from).unwrap_or_default(),
        );
        if down
            && !repeat
            && !mods.ctrl
            && let Some((table, state)) = &mut self.compose
        {
            match table.feed(state, sym) {
                Some(FeedResult::Pending) => {
                    k.key = "Dead".into();
                    return k;
                }
                Some(FeedResult::Composed { string, keysym }) => {
                    sym = keysym.unwrap_or(sym);
                    text = string
                        .map(String::from)
                        .or_else(|| sym.char().map(String::from))
                        .unwrap_or_default();
                }
                Some(FeedResult::Aborted) | None => {}
            }
        }
        k.key = name(sym, &text);
        // Control characters are said by their name, not written.
        if !text.chars().any(char::is_control) {
            k.text = text;
        }
        k
    }
}

/// `KeyboardEvent.key`.
fn name(sym: Keysym, text: &str) -> String {
    let n = sym.name().unwrap_or_default();
    let named = match n {
        "Return" | "KP_Enter" => "Enter",
        "Tab" | "ISO_Left_Tab" => "Tab",
        "BackSpace" => "Backspace",
        "Escape" => "Escape",
        "Delete" | "KP_Delete" => "Delete",
        "Insert" | "KP_Insert" => "Insert",
        "Left" | "KP_Left" => "ArrowLeft",
        "Right" | "KP_Right" => "ArrowRight",
        "Up" | "KP_Up" => "ArrowUp",
        "Down" | "KP_Down" => "ArrowDown",
        "Home" | "KP_Home" => "Home",
        "End" | "KP_End" => "End",
        "Prior" | "Page_Up" | "KP_Prior" | "KP_Page_Up" => "PageUp",
        "Next" | "Page_Down" | "KP_Next" | "KP_Page_Down" => "PageDown",
        "Shift_L" | "Shift_R" => "Shift",
        "Control_L" | "Control_R" => "Control",
        "Alt_L" | "Alt_R" | "Meta_L" | "Meta_R" => "Alt",
        "ISO_Level3_Shift" => "AltGraph",
        "Super_L" | "Super_R" => "Meta",
        "Caps_Lock" => "CapsLock",
        "Num_Lock" => "NumLock",
        "Menu" => "ContextMenu",
        "Print" => "PrintScreen",
        _ if n.starts_with("dead_") => "Dead",
        _ if n.len() <= 3 && n.starts_with('F') && n[1..].parse::<u8>().is_ok() => n,
        _ if !text.is_empty() => text,
        _ => "Unidentified",
    };
    named.into()
}

/// `KeyboardEvent.code`: the place of the key, whatever it writes.
fn code(evdev: u32) -> &'static str {
    const ROWS: [(u32, &[&str]); 9] = [
        (
            1,
            &[
                "Escape",
                "Digit1",
                "Digit2",
                "Digit3",
                "Digit4",
                "Digit5",
                "Digit6",
                "Digit7",
                "Digit8",
                "Digit9",
                "Digit0",
                "Minus",
                "Equal",
                "Backspace",
                "Tab",
            ],
        ),
        (
            16,
            &[
                "KeyQ",
                "KeyW",
                "KeyE",
                "KeyR",
                "KeyT",
                "KeyY",
                "KeyU",
                "KeyI",
                "KeyO",
                "KeyP",
                "BracketLeft",
                "BracketRight",
                "Enter",
                "ControlLeft",
            ],
        ),
        (
            30,
            &[
                "KeyA",
                "KeyS",
                "KeyD",
                "KeyF",
                "KeyG",
                "KeyH",
                "KeyJ",
                "KeyK",
                "KeyL",
                "Semicolon",
                "Quote",
                "Backquote",
                "ShiftLeft",
                "Backslash",
            ],
        ),
        (
            44,
            &[
                "KeyZ",
                "KeyX",
                "KeyC",
                "KeyV",
                "KeyB",
                "KeyN",
                "KeyM",
                "Comma",
                "Period",
                "Slash",
                "ShiftRight",
                "NumpadMultiply",
                "AltLeft",
                "Space",
                "CapsLock",
            ],
        ),
        (
            59,
            &[
                "F1",
                "F2",
                "F3",
                "F4",
                "F5",
                "F6",
                "F7",
                "F8",
                "F9",
                "F10",
                "NumLock",
                "ScrollLock",
            ],
        ),
        (
            71,
            &[
                "Numpad7",
                "Numpad8",
                "Numpad9",
                "NumpadSubtract",
                "Numpad4",
                "Numpad5",
                "Numpad6",
                "NumpadAdd",
                "Numpad1",
                "Numpad2",
                "Numpad3",
                "Numpad0",
                "NumpadDecimal",
            ],
        ),
        (86, &["IntlBackslash", "F11", "F12"]),
        (
            96,
            &[
                "NumpadEnter",
                "ControlRight",
                "NumpadDivide",
                "PrintScreen",
                "AltRight",
            ],
        ),
        (
            102,
            &[
                "Home",
                "ArrowUp",
                "PageUp",
                "ArrowLeft",
                "ArrowRight",
                "End",
                "ArrowDown",
                "PageDown",
                "Insert",
                "Delete",
            ],
        ),
    ];
    match evdev {
        125 => "MetaLeft",
        126 => "MetaRight",
        127 => "ContextMenu",
        _ => ROWS
            .iter()
            .find_map(|(from, names)| names.get(evdev.checked_sub(*from)? as usize))
            .copied()
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_of_the_keys() {
        for (n, c) in [
            (1, "Escape"),
            (15, "Tab"),
            (28, "Enter"),
            (57, "Space"),
            (88, "F12"),
            (111, "Delete"),
            (84, ""),
        ] {
            assert_eq!(code(n), c);
        }
    }

    #[test]
    fn names_of_the_keys() {
        for (n, text, key) in [
            ("Return", "\r", "Enter"),
            ("F5", "", "F5"),
            ("ntilde", "ñ", "ñ"),
            ("dead_acute", "", "Dead"),
            ("F", "F", "F"),
        ] {
            assert_eq!(name(Keysym::from_str(n).unwrap(), text), key);
        }
    }
}
