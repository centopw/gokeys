//! Which key the evdev device delivered, resolved to the core's [`Key`].
//!
//! The kernel reports `KEY_*` codes (`linux/input-event-codes.h`), not
//! characters: layout resolution belongs to the userspace stack the transport
//! bypasses by reading `/dev/input/event*` directly. [`Translator`] therefore
//! carries the modifier state itself — Shift, CapsLock and the shortcut
//! modifiers — and resolves the character from a US table, the same assumption
//! the Windows transport makes and the legacy app's layout-compat table made.
//!
//! It is pure: the capture loop feeds it `input_event`s, `cargo test` feeds it
//! [`RawKey`]s, and both go through the same code.

// Two constants are only read by the Linux-only capture scan; the module itself
// is host-independent so the mapping is tested everywhere.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use gokeys_core::{Code, Key, Modifiers};

/// `KEY_A`.
pub const KEY_A: u16 = 30;
/// `KEY_Z`.
pub const KEY_Z: u16 = 44;
/// `KEY_1`; digits are contiguous up to `KEY_0`.
pub const KEY_1: u16 = 2;
/// `KEY_0`.
pub const KEY_0: u16 = 11;
/// `KEY_LEFTSHIFT`.
pub const KEY_LEFTSHIFT: u16 = 42;
/// `KEY_RIGHTSHIFT`.
pub const KEY_RIGHTSHIFT: u16 = 54;
/// `KEY_LEFTCTRL`.
pub const KEY_LEFTCTRL: u16 = 29;
/// `KEY_RIGHTCTRL`.
pub const KEY_RIGHTCTRL: u16 = 97;
/// `KEY_LEFTALT`.
pub const KEY_LEFTALT: u16 = 56;
/// `KEY_RIGHTALT` (AltGr).
pub const KEY_RIGHTALT: u16 = 100;
/// `KEY_LEFTMETA`.
pub const KEY_LEFTMETA: u16 = 125;
/// `KEY_RIGHTMETA`.
pub const KEY_RIGHTMETA: u16 = 126;
/// `KEY_CAPSLOCK`.
pub const KEY_CAPSLOCK: u16 = 58;
/// `KEY_SPACE`.
pub const KEY_SPACE: u16 = 57;
/// `KEY_TAB`.
pub const KEY_TAB: u16 = 15;
/// `KEY_ENTER`.
pub const KEY_ENTER: u16 = 28;
/// `KEY_BACKSPACE`.
pub const KEY_BACKSPACE: u16 = 14;
/// `KEY_ESC`.
pub const KEY_ESC: u16 = 1;
/// `KEY_LEFT`.
pub const KEY_LEFT: u16 = 105;
/// `KEY_RIGHT`.
pub const KEY_RIGHT: u16 = 106;
/// `KEY_UP`.
pub const KEY_UP: u16 = 103;
/// `KEY_DOWN`.
pub const KEY_DOWN: u16 = 108;
/// `KEY_MINUS`.
pub const KEY_MINUS: u16 = 12;
/// `KEY_EQUAL`.
pub const KEY_EQUAL: u16 = 13;
/// `KEY_LEFTBRACE`.
pub const KEY_LEFTBRACE: u16 = 26;
/// `KEY_RIGHTBRACE`.
pub const KEY_RIGHTBRACE: u16 = 27;
/// `KEY_SEMICOLON`.
pub const KEY_SEMICOLON: u16 = 39;
/// `KEY_APOSTROPHE`.
pub const KEY_APOSTROPHE: u16 = 40;
/// `KEY_GRAVE`.
pub const KEY_GRAVE: u16 = 41;
/// `KEY_BACKSLASH`.
pub const KEY_BACKSLASH: u16 = 43;
/// `KEY_COMMA`.
pub const KEY_COMMA: u16 = 51;
/// `KEY_DOT`.
pub const KEY_DOT: u16 = 52;
/// `KEY_SLASH`.
pub const KEY_SLASH: u16 = 53;

/// The largest `KEY_*` code this crate tracks per physical key.
pub const KEY_TABLE: usize = 768;

/// One `EV_KEY` event, plus the modifier state the translator has to carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawKey {
    /// `KEY_*` code.
    pub code: u16,
    /// `input_event::value`: 1 press, 0 release, 2 autorepeat.
    pub value: i32,
}

impl RawKey {
    /// A press.
    pub const fn press(code: u16) -> Self {
        Self { code, value: 1 }
    }

    /// A release.
    pub const fn release(code: u16) -> Self {
        Self { code, value: 0 }
    }

    /// An autorepeat.
    pub const fn repeat(code: u16) -> Self {
        Self { code, value: 2 }
    }
}

/// What one raw event means for the capture loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A modifier or CapsLock changed state: forward it, the compositor needs
    /// it, but the engine does not.
    Modifier,
    /// A release. Forward it when the matching press was forwarded.
    Release,
    /// A key the engine sees.
    Key(Key),
}

/// Resolves events into the core's key contract while carrying modifier state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Translator {
    shift: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
    caps: bool,
}

impl Translator {
    /// A translator with no modifier held and CapsLock off.
    pub fn new() -> Self {
        Self::default()
    }

    /// Modifiers the next key will carry.
    pub fn modifiers(&self) -> Modifiers {
        Modifiers {
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            cmd: self.meta,
        }
    }

    /// Whether CapsLock is on.
    pub fn caps(&self) -> bool {
        self.caps
    }

    /// Consume one raw event.
    ///
    /// Modifier and CapsLock events update the state and are forwarded by the
    /// caller; a release is reported as [`Outcome::Release`] so the caller can
    /// decide from its own record of the press.
    pub fn feed(&mut self, raw: RawKey) -> Outcome {
        let pressed = raw.value != 0;
        match raw.code {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => {
                self.shift = pressed;
                Outcome::Modifier
            }
            KEY_LEFTCTRL | KEY_RIGHTCTRL => {
                self.ctrl = pressed;
                Outcome::Modifier
            }
            KEY_LEFTALT | KEY_RIGHTALT => {
                self.alt = pressed;
                Outcome::Modifier
            }
            KEY_LEFTMETA | KEY_RIGHTMETA => {
                self.meta = pressed;
                Outcome::Modifier
            }
            KEY_CAPSLOCK => {
                // The kernel's value is the toggle only on press.
                if raw.value == 1 {
                    self.caps = !self.caps;
                }
                Outcome::Modifier
            }
            _ if raw.value == 0 => Outcome::Release,
            _ => Outcome::Key(self.resolve(raw.code)),
        }
    }

    fn resolve(&self, code: u16) -> Key {
        Key {
            code: self.character(code),
            caps: self.caps,
            mods: self.modifiers(),
        }
    }

    fn character(&self, code: u16) -> Code {
        // CapsLock flips the Shift result on letters only.
        let letter_case = self.shift ^ self.caps;
        if let Some((_, letter)) = LETTERS.iter().find(|(key, _)| *key == code) {
            return Code::Char(if letter_case {
                letter.to_ascii_uppercase()
            } else {
                *letter
            });
        }
        match code {
            KEY_SPACE => Code::Space,
            KEY_TAB => Code::Tab,
            KEY_ENTER => Code::Return,
            KEY_BACKSPACE => Code::Backspace,
            KEY_ESC => Code::Escape,
            KEY_LEFT => Code::Left,
            KEY_RIGHT => Code::Right,
            KEY_UP => Code::Up,
            KEY_DOWN => Code::Down,
            // Digits and punctuation: shift picks the symbol.
            _ => match us_symbol(code) {
                Some((plain, shifted)) => Code::Char(if self.shift { shifted } else { plain }),
                None => Code::Unknown(u32::from(code)),
            },
        }
    }
}

/// The letters with their kernel codes, in the kernel's QWERTY order.
///
/// The codes are *not* contiguous: `A`..`L` are 30..=38 and `Z`..`M` are
/// 44..=50, which is exactly the kind of assumption a table makes explicit.
pub const LETTERS: [(u16, char); 26] = [
    (16, 'q'),
    (17, 'w'),
    (18, 'e'),
    (19, 'r'),
    (20, 't'),
    (21, 'y'),
    (22, 'u'),
    (23, 'i'),
    (24, 'o'),
    (25, 'p'),
    (30, 'a'),
    (31, 's'),
    (32, 'd'),
    (33, 'f'),
    (34, 'g'),
    (35, 'h'),
    (36, 'j'),
    (37, 'k'),
    (38, 'l'),
    (44, 'z'),
    (45, 'x'),
    (46, 'c'),
    (47, 'v'),
    (48, 'b'),
    (49, 'n'),
    (50, 'm'),
];

/// The shifted form of the digit row, in `KEY_1..=KEY_0` order.
const SHIFTED_DIGITS: [char; 10] = ['!', '@', '#', '$', '%', '^', '&', '*', '(', ')'];

/// The US-layout plain and shifted character for a code, when it has one.
pub fn us_symbol(code: u16) -> Option<(char, char)> {
    if (KEY_1..=KEY_0).contains(&code) {
        // The kernel orders the digit row 1..=9 then 0.
        let index = usize::from(code - KEY_1);
        let plain = if code == KEY_0 {
            '0'
        } else {
            char::from(b'1' + index as u8)
        };
        return Some((plain, SHIFTED_DIGITS[index]));
    }
    Some(match code {
        KEY_MINUS => ('-', '_'),
        KEY_EQUAL => ('=', '+'),
        KEY_LEFTBRACE => ('[', '{'),
        KEY_RIGHTBRACE => (']', '}'),
        KEY_SEMICOLON => (';', ':'),
        KEY_APOSTROPHE => ('\'', '"'),
        KEY_GRAVE => ('`', '~'),
        KEY_BACKSLASH => ('\\', '|'),
        KEY_COMMA => (',', '<'),
        KEY_DOT => ('.', '>'),
        KEY_SLASH => ('/', '?'),
        _ => return None,
    })
}

/// The punctuation keys that type a printable character, in table order.
pub(crate) const PUNCTUATION: [u16; 11] = [
    KEY_MINUS,
    KEY_EQUAL,
    KEY_LEFTBRACE,
    KEY_RIGHTBRACE,
    KEY_SEMICOLON,
    KEY_APOSTROPHE,
    KEY_GRAVE,
    KEY_BACKSLASH,
    KEY_COMMA,
    KEY_DOT,
    KEY_SLASH,
];

/// The reverse table: the key code (and whether Shift is needed) that types a
/// character on a US layout, used by the uinput injector.
pub fn code_for(character: char) -> Option<(u16, bool)> {
    if character.is_ascii_alphabetic() {
        let lower = character.to_ascii_lowercase();
        let (code, _) = LETTERS.iter().find(|(_, letter)| *letter == lower)?;
        return Some((*code, character.is_ascii_uppercase()));
    }
    for code in (KEY_1..=KEY_0).chain(PUNCTUATION) {
        let (plain, shifted) = us_symbol(code).expect("every code in the table has a symbol");
        if character == plain {
            return Some((code, false));
        }
        if character == shifted {
            return Some((code, true));
        }
    }
    match character {
        ' ' => Some((KEY_SPACE, false)),
        '\n' => Some((KEY_ENTER, false)),
        '\t' => Some((KEY_TAB, false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_carry_shift_and_caps() {
        let mut translator = Translator::new();
        assert_eq!(
            translator.feed(RawKey::press(KEY_A)),
            Outcome::Key(Key::new(Code::Char('a')))
        );

        translator.feed(RawKey::press(KEY_LEFTSHIFT));
        assert_eq!(
            translator.feed(RawKey::press(KEY_A)),
            Outcome::Key(Key::new(Code::Char('A')).with_mods(Modifiers::SHIFT))
        );
        translator.feed(RawKey::release(KEY_LEFTSHIFT));

        translator.feed(RawKey::press(KEY_CAPSLOCK));
        assert_eq!(
            translator.feed(RawKey::press(KEY_A)),
            Outcome::Key(Key::new(Code::Char('A')).with_caps())
        );
        translator.feed(RawKey::press(KEY_LEFTSHIFT));
        assert_eq!(
            translator.feed(RawKey::press(KEY_A)),
            Outcome::Key(
                Key::new(Code::Char('a'))
                    .with_caps()
                    .with_mods(Modifiers::SHIFT)
            )
        );
    }

    #[test]
    fn modifiers_are_state_not_keystrokes() {
        let mut translator = Translator::new();
        for code in [
            KEY_LEFTSHIFT,
            KEY_RIGHTCTRL,
            KEY_LEFTALT,
            KEY_LEFTMETA,
            KEY_CAPSLOCK,
        ] {
            assert_eq!(translator.feed(RawKey::press(code)), Outcome::Modifier);
        }
        assert!(translator.modifiers().is_shortcut());
        assert!(translator.caps());
    }

    #[test]
    fn releases_are_reported_separately() {
        let mut translator = Translator::new();
        assert_eq!(translator.feed(RawKey::release(KEY_A)), Outcome::Release);
    }

    #[test]
    fn autorepeat_is_a_new_press_for_the_engine() {
        let mut translator = Translator::new();
        assert_eq!(
            translator.feed(RawKey::repeat(KEY_A)),
            Outcome::Key(Key::new(Code::Char('a')))
        );
    }

    #[test]
    fn digits_take_their_shifted_symbol() {
        let mut translator = Translator::new();
        assert_eq!(
            translator.feed(RawKey::press(KEY_1)),
            Outcome::Key(Key::new(Code::Char('1')))
        );
        translator.feed(RawKey::press(KEY_LEFTSHIFT));
        assert_eq!(
            translator.feed(RawKey::press(KEY_1)),
            Outcome::Key(Key::new(Code::Char('!')).with_mods(Modifiers::SHIFT))
        );
    }

    #[test]
    fn named_keys_keep_their_identity() {
        let mut translator = Translator::new();
        assert_eq!(
            translator.feed(RawKey::press(KEY_BACKSPACE)),
            Outcome::Key(Key::new(Code::Backspace))
        );
        assert_eq!(
            translator.feed(RawKey::press(KEY_ENTER)),
            Outcome::Key(Key::new(Code::Return))
        );
        assert_eq!(
            translator.feed(RawKey::press(KEY_LEFT)),
            Outcome::Key(Key::new(Code::Left))
        );
    }

    #[test]
    fn unmapped_keys_are_unknown_word_breaks() {
        let mut translator = Translator::new();
        // KEY_F1 is 59; the engine sees it as a word break.
        assert_eq!(
            translator.feed(RawKey::press(59)),
            Outcome::Key(Key::new(Code::Unknown(59)))
        );
    }

    #[test]
    fn the_injection_table_inverts_the_capture_table() {
        for code in [
            KEY_1,
            KEY_0,
            KEY_MINUS,
            KEY_EQUAL,
            KEY_LEFTBRACE,
            KEY_RIGHTBRACE,
            KEY_SEMICOLON,
            KEY_APOSTROPHE,
            KEY_GRAVE,
            KEY_BACKSLASH,
            KEY_COMMA,
            KEY_DOT,
            KEY_SLASH,
        ] {
            let (plain, shifted) = us_symbol(code).unwrap();
            assert_eq!(code_for(plain), Some((code, false)), "{plain:?}");
            assert_eq!(code_for(shifted), Some((code, true)), "{shifted:?}");
        }
        assert_eq!(code_for('a'), Some((KEY_A, false)));
        assert_eq!(code_for('A'), Some((KEY_A, true)));
        assert_eq!(code_for('z'), Some((KEY_Z, false)));
        assert_eq!(code_for('c'), Some((46, false)));
        assert_eq!(code_for(' '), Some((KEY_SPACE, false)));
        assert_eq!(code_for('\n'), Some((KEY_ENTER, false)));
    }

    #[test]
    fn characters_outside_the_layout_have_no_keystroke() {
        assert_eq!(code_for('ế'), None);
        assert_eq!(code_for('🇻'), None);
    }
}
