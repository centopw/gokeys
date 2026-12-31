//! The two configurable chords: the Vietnamese/English toggle and the quick
//! convert.
//!
//! Both are stored as the legacy bitfield
//! `SwitchKeyStatus`/`convertToolHotKey` (`Engine.h:30-36`):
//!
//! ```text
//! bits 0-7    keycode (legacy macOS virtual keycode; 0xFE = modifiers only)
//! bit  0x100  Control      bit 0x800  Shift
//! bit  0x200  Option       bit 0x8000 beep after firing
//! bit  0x400  Command
//! ```
//!
//! `0xFE0000FE` is the legacy "no chord" value: the key byte names no key, so
//! the chord can never match. The flags are compared exactly, all four of them,
//! as the legacy `checkHotKey` did (`OpenKey.mm:515-529`), which is why `⌥Z`
//! does not fire on `⌥⇧Z`.

use serde::{Deserialize, Serialize};

use gokeys_core::{Code, Modifiers};

/// The legacy "no chord" value.
pub const NONE: u32 = 0xFE_00_00_FE;

const KEY_MASK: u32 = 0xFF;
const SHIFT: u32 = 0x800;
const CMD: u32 = 0x400;
const ALT: u32 = 0x200;
const CTRL: u32 = 0x100;
/// `HAS_BEEP`: play the switch sound when this chord fires.
pub const BEEP: u32 = 0x8000;

/// The key that puts the other reading of the last word back (smart typing):
/// `⌃⌥Z`.
///
/// Fixed rather than a setting: the chord names no legacy feature, and a
/// smart-typing switch without a way back would leave a wrong guess with
/// nothing to undo it. It is only ours while smart typing is doing something
/// in this app (Vietnamese mode, not excluded, no Secure Input); everywhere
/// else it is an ordinary shortcut. The settings window names it beside the
/// `smart_typing` row (`#432`).
pub const SMART_FLIP: Chord = Chord {
    keycode: 6,
    mods: Modifiers {
        ctrl: true,
        alt: true,
        shift: false,
        cmd: false,
    },
    beep: false,
};

/// A chord decoded from the legacy bitfield.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    /// Legacy keycode; [`Chord::NO_KEY`] means "the modifiers alone".
    pub keycode: u8,
    /// Modifiers that must be held.
    pub mods: Modifiers,
    /// Beep when this chord fires (the legacy `HAS_BEEP` bit).
    pub beep: bool,
}

impl Chord {
    /// The key byte of a modifiers-only chord.
    pub const NO_KEY: u8 = 0xFE;

    /// Decode `packed`; `None` when the value is the legacy "no chord".
    ///
    /// A chord that names a key needs Control, Option or Command: Shift alone
    /// (`0x811`, a stored ⇧T) or no modifier at all would fire on ordinary
    /// typing. This is a deliberate divergence from legacy `checkHotKey`
    /// (`OpenKey.mm:515-531`), which compared the flag word exactly and so would
    /// have fired a Shift-only chord on every capital letter; the guard belongs
    /// in this one decode so all three readers — config load, the menu label and
    /// the two hotkeys — agree about what is set.
    pub fn from_packed(packed: u32) -> Option<Self> {
        if packed & !BEEP == NONE {
            return None;
        }
        let chord = Self {
            keycode: (packed & KEY_MASK) as u8,
            mods: Modifiers {
                ctrl: packed & CTRL != 0,
                alt: packed & ALT != 0,
                shift: packed & SHIFT != 0,
                cmd: packed & CMD != 0,
            },
            beep: packed & BEEP != 0,
        };
        if !chord.is_modifier_only() && !(chord.mods.ctrl || chord.mods.alt || chord.mods.cmd) {
            return None;
        }
        Some(chord)
    }

    /// True when this chord is a bare-modifier gesture, fired on release.
    pub fn is_modifier_only(self) -> bool {
        self.keycode == Self::NO_KEY
    }

    /// True when `key` is this chord: same keycode, same four modifiers.
    pub fn matches_key(self, key: &Key) -> bool {
        !self.is_modifier_only()
            && key.mods == self.mods
            && keycode_of(key.code).is_some_and(|code| code == self.keycode)
    }

    /// True when a modifier release from `before` fires this chord.
    ///
    /// Only the modifiers-only form fires here: the legacy `flagsChanged`
    /// branch called `checkHotKey` with the keycode test disabled
    /// (`OpenKey.mm:640`), so a chord that names a key still needs that key.
    pub fn matches_release(self, before: Modifiers) -> bool {
        self.is_modifier_only() && before == self.mods
    }

    /// A menu label: `⌃⌥⇧⌘` then the key. The beep bit is not shown:
    /// a "+B" read as the B key.
    pub fn label(self) -> String {
        let mut label = String::new();
        for (held, symbol) in [
            (self.mods.ctrl, '⌃'),
            (self.mods.alt, '⌥'),
            (self.mods.shift, '⇧'),
            (self.mods.cmd, '⌘'),
        ] {
            if held {
                label.push(symbol);
            }
        }
        if let Some(name) = key_label(self.keycode) {
            label.push_str(name);
        }
        label
    }

    /// How a chord is shown in the menu; "chưa đặt" when nothing is set.
    pub fn menu_label(chord: Option<Self>) -> String {
        match chord {
            Some(chord) => chord.label(),
            None => "chưa đặt".to_owned(),
        }
    }
}

/// Decode a menu label from the packed config value.
pub fn label_of(packed: u32) -> String {
    Chord::menu_label(Chord::from_packed(packed))
}

/// The value to store for a chord field: `packed` unless it decodes to nothing.
///
/// A window that saves ⇧T (or no modifier at all) must not fail; the daemon
/// stores the legacy "no chord" instead, so the file cannot keep a value that
/// never fires and the next reader sees the same empty chord the hotkey uses.
///
/// The sound bit survives: with no chord set it is the only thing the value can
/// say, and it is what makes ticking the sound box with no shortcut stick
/// (`verifier #326` item 1). It plays nothing until a chord fires, so a stored
/// `NONE | BEEP` is honest.
pub fn sanitize(packed: u32) -> u32 {
    let sound = packed & BEEP;
    match Chord::from_packed(packed & !BEEP) {
        Some(_) => packed,
        None => NONE | sound,
    }
}

/// The legacy macOS virtual keycode for a key, when it has one.
///
/// The transport resolves the character with Shift/CapsLock applied, so this
/// maps the plain letter; the published table is the US ANSI one
/// (`Carbon/HIToolbox/Events.h`), which is what a user-authored chord means.
pub fn keycode_of(code: Code) -> Option<u8> {
    let keycode = match code {
        Code::Char(character) => character_keycode(character.to_ascii_lowercase())?,
        Code::Space => 49,
        Code::Backspace => 51,
        Code::Return => 36,
        Code::Tab => 48,
        Code::Escape => 53,
        // The macOS arrows, not the old Apple II//ADB ones: 123..126
        // (`mac.h:18-22`, `ffi.rs:81-84`). The previous 54..57 made a legacy
        // Ctrl+Left chord impossible to fire.
        Code::Left => 123,
        Code::Right => 124,
        Code::Down => 125,
        Code::Up => 126,
        Code::Unknown(raw) => u8::try_from(raw).unwrap_or(u8::MAX),
        _ => return None,
    };
    Some(keycode)
}

/// The key name a legacy keycode stands for, if it is one we name.
pub fn key_label(keycode: u8) -> Option<&'static str> {
    let label = match keycode {
        0 => "A",
        1 => "S",
        2 => "D",
        3 => "F",
        4 => "H",
        5 => "G",
        6 => "Z",
        7 => "X",
        8 => "C",
        9 => "V",
        11 => "B",
        12 => "Q",
        13 => "W",
        14 => "E",
        15 => "R",
        16 => "Y",
        17 => "T",
        18 => "1",
        19 => "2",
        20 => "3",
        21 => "4",
        22 => "6",
        23 => "5",
        24 => "=",
        25 => "9",
        26 => "7",
        27 => "-",
        28 => "8",
        29 => "0",
        30 => "]",
        31 => "O",
        32 => "U",
        33 => "[",
        34 => "I",
        35 => "P",
        36 => "⏎",
        37 => "L",
        38 => "J",
        39 => "'",
        40 => "K",
        41 => ";",
        42 => "\\",
        43 => ",",
        44 => "/",
        45 => "N",
        46 => "M",
        47 => ".",
        48 => "⇥",
        49 => "Space",
        50 => "`",
        51 => "⌫",
        53 => "⎋",
        123 => "←",
        124 => "→",
        125 => "↓",
        126 => "↑",
        _ => return None,
    };
    Some(label)
}

/// A printable key's US ANSI keycode.
///
/// Shift is deliberately folded away: the transport resolves the character with
/// Shift applied, so `!` arrives where a chord may be stored as the `1` key.
fn character_keycode(character: char) -> Option<u8> {
    let character = unshift(character).unwrap_or(character);
    let keycode = match character {
        'a' => 0,
        's' => 1,
        'd' => 2,
        'f' => 3,
        'h' => 4,
        'g' => 5,
        'z' => 6,
        'x' => 7,
        'c' => 8,
        'v' => 9,
        'b' => 11,
        'q' => 12,
        'w' => 13,
        'e' => 14,
        'r' => 15,
        'y' => 16,
        't' => 17,
        '1' => 18,
        '2' => 19,
        '3' => 20,
        '4' => 21,
        '6' => 22,
        '5' => 23,
        '=' => 24,
        '9' => 25,
        '7' => 26,
        '-' => 27,
        '8' => 28,
        '0' => 29,
        ']' => 30,
        'o' => 31,
        'u' => 32,
        '[' => 33,
        'i' => 34,
        'p' => 35,
        'l' => 37,
        'j' => 38,
        '\'' => 39,
        'k' => 40,
        ';' => 41,
        '\\' => 42,
        ',' => 43,
        '/' => 44,
        'n' => 45,
        'm' => 46,
        '.' => 47,
        '`' => 50,
        _ => return None,
    };
    Some(keycode)
}

use gokeys_core::Key;

/// The key a Shift-ed character sits on, in US ANSI.
fn unshift(character: char) -> Option<char> {
    let plain = match character {
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '~' => '`',
        other if other.is_ascii_uppercase() => other.to_ascii_lowercase(),
        _ => return None,
    };
    Some(plain)
}

/// Decoded chords plus the flags that gate their side effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkeys {
    /// The Vietnamese/English toggle.
    pub switch: Option<Chord>,
    /// The quick convert.
    pub convert: Option<Chord>,
}

impl Hotkeys {
    /// Decode both chords from the config values.
    pub fn from_config(config: &gokeys_core::Config) -> Self {
        Self {
            switch: Chord::from_packed(config.switch_key_status),
            convert: Chord::from_packed(config.convert_hotkey),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_legacy_empty_value_is_no_chord() {
        assert_eq!(Chord::from_packed(NONE), None);
        assert_eq!(Chord::from_packed(NONE | BEEP), None);
        assert_eq!(label_of(NONE), "chưa đặt");
    }

    #[test]
    fn the_macos_default_is_option_z_without_beep() {
        let chord = Chord::from_packed(0x7A00_0206).expect("default chord");
        assert_eq!(chord.keycode, 6);
        assert!(chord.mods.alt);
        assert!(!chord.beep);
        assert_eq!(chord.label(), "⌥Z");
        assert!(
            chord.matches_key(&Key::new(Code::Char('z')).with_mods(Modifiers {
                alt: true,
                ..Modifiers::NONE
            }))
        );
        // A different modifier set is a different chord.
        assert!(
            !chord.matches_key(&Key::new(Code::Char('z')).with_mods(Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::NONE
            }))
        );
        assert!(
            !chord.matches_key(&Key::new(Code::Char('y')).with_mods(Modifiers {
                alt: true,
                ..Modifiers::NONE
            }))
        );
    }

    #[test]
    fn a_modifiers_only_chord_fires_on_release_never_on_a_key() {
        let chord = Chord::from_packed(0x0000_00FE | 0x100).expect("ctrl-only chord");
        assert!(chord.is_modifier_only());
        assert!(!chord.matches_key(&Key::new(Code::Char('z'))));
        assert!(chord.matches_release(Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        }));
        assert!(!chord.matches_release(Modifiers::NONE));
        assert_eq!(chord.label(), "⌃");
    }

    #[test]
    fn space_and_arrows_have_keycodes() {
        assert_eq!(keycode_of(Code::Space), Some(49));
        // The macOS virtual keycodes (`mac.h:18-22`), so a legacy chord on an
        // arrow can actually fire.
        assert_eq!(keycode_of(Code::Left), Some(123));
        assert_eq!(keycode_of(Code::Right), Some(124));
        assert_eq!(keycode_of(Code::Down), Some(125));
        assert_eq!(keycode_of(Code::Up), Some(126));
        assert_eq!(key_label(123), Some("←"));
        assert_eq!(keycode_of(Code::Char('A')), Some(0));
        assert_eq!(keycode_of(Code::Unknown(7)), Some(7));
        assert_eq!(keycode_of(Code::Char('ả')), None);
    }

    #[test]
    fn shifted_punctuation_matches_the_key_that_was_pressed() {
        // The transport reports the character the layout typed, so Shift+1
        // arrives as '!'. A chord stored as the keycode for `1` must still fire.
        for (shifted, plain) in [
            ('!', '1'),
            ('@', '2'),
            ('#', '3'),
            ('$', '4'),
            ('%', '5'),
            ('^', '6'),
            ('&', '7'),
            ('*', '8'),
            ('(', '9'),
            (')', '0'),
            ('_', '-'),
            ('+', '='),
            ('{', '['),
            ('}', ']'),
            ('|', '\\'),
            (':', ';'),
            ('"', '\''),
            ('<', ','),
            ('>', '.'),
            ('?', '/'),
            ('~', '`'),
        ] {
            assert_eq!(
                keycode_of(Code::Char(shifted)),
                keycode_of(Code::Char(plain)),
                "Shift+{plain} must match the {plain} chord"
            );
            assert_eq!(
                keycode_of(Code::Char(shifted.to_ascii_uppercase())),
                keycode_of(Code::Char(plain)),
                "a capital letter matches its lower-case chord"
            );
        }
    }

    #[test]
    fn a_beep_is_kept_but_not_shown_as_a_key() {
        let chord = Chord::from_packed(0x7A00_8206).expect("beeping chord");
        assert!(chord.beep);
        assert_eq!(chord.label(), "⌥Z", "the beep is not a key");
    }

    #[test]
    fn a_chord_naming_a_key_needs_control_option_or_command() {
        // `0x811` is a stored ⇧T: Shift alone is how every capital letter is
        // typed, so a chord bound to it fired on ordinary typing and showed the
        // convert alert. Nothing may decode it, and the menu says so too.
        for unsafe_value in [0x811u32, 0x11] {
            assert_eq!(
                Chord::from_packed(unsafe_value),
                None,
                "0x{unsafe_value:X} must not be a chord"
            );
            assert_eq!(label_of(unsafe_value), "chưa đặt");
            // With no sound bit the value is cleared to the legacy "no chord";
            // with it, the bit stays: it is the sound the person chose, and the
            // only thing left to say once the chord is gone (`#326` item 1).
            assert_eq!(sanitize(unsafe_value), NONE, "and it is stored as none");
            assert_eq!(
                sanitize(unsafe_value | BEEP),
                NONE | BEEP,
                "a refused chord keeps the sound choice"
            );
            assert_eq!(
                Chord::from_packed(unsafe_value | BEEP),
                None,
                "the sound bit does not make a bad chord a chord"
            );
        }
        // The three real modifiers still pass, alone or combined, and so does a
        // modifiers-only chord.
        for safe in [
            0x7A00_0206u32,
            0x0000_0907,
            0x0400_0202,
            0x0000_0206,
            0x8100_00FE,
        ] {
            assert!(Chord::from_packed(safe).is_some(), "0x{safe:X} is a chord");
            assert_eq!(sanitize(safe), safe, "and it is stored unchanged");
        }
        assert_eq!(
            Chord::from_packed(0x907).map(|chord| chord.label()),
            Some("⌃⇧X".to_owned()),
            "Control+Shift+X still reads as itself"
        );
    }
}
