//! Which key the hook saw, resolved to the core's [`Key`].
//!
//! The legacy Windows app handed the raw virtual-key code to its engine, which
//! owned a `keyCodeToCharacter` table per platform. The ported core no longer
//! sees OS key codes (`crates/gokeys-core/src/key.rs`), so the resolution
//! happens here, on the hook thread, from a value that is also constructible in
//! a test: [`RawKey`] is everything the mapping reads, and the hook proc builds
//! one from `KBDLLHOOKSTRUCT` plus `GetKeyState`.

use gokeys_core::{Code, Key, Modifiers};

/// A key event as the hook sees it, before it becomes a [`Key`].
///
/// `vk` is the virtual-key code (`KBDLLHOOKSTRUCT::vkCode`), `scan` the scan
/// code; the booleans are the state the hook reads with `GetKeyState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawKey {
    /// Virtual-key code (`VK_*`).
    pub vk: u32,
    /// Scan code, kept for logging and for the [`Code::Unknown`] fallback.
    pub scan: u32,
    /// Shift is held.
    pub shift: bool,
    /// Control is held.
    pub ctrl: bool,
    /// Alt (Menu) is held.
    pub alt: bool,
    /// The Windows key is held.
    pub win: bool,
    /// CapsLock is on.
    pub caps: bool,
}

impl RawKey {
    /// A bare key press: no modifiers, CapsLock off.
    pub const fn new(vk: u32) -> Self {
        Self {
            vk,
            scan: 0,
            shift: false,
            ctrl: false,
            alt: false,
            win: false,
            caps: false,
        }
    }

    /// The same press with Shift held.
    pub const fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    /// The same press with CapsLock on.
    pub const fn with_caps(mut self) -> Self {
        self.caps = true;
        self
    }

    /// The same press with Control held.
    pub const fn with_ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    /// The modifiers the core sees.
    pub const fn modifiers(self) -> Modifiers {
        Modifiers {
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            cmd: self.win,
        }
    }
}

// Virtual-key codes this crate reads. Named after the Win32 constants so a
// grep for the Win32 name lands here; `win32::ffi` declares the same values for
// the hook, and one test asserts they agree.
/// `VK_BACK`.
pub const VK_BACK: u32 = 0x08;
/// `VK_TAB`.
pub const VK_TAB: u32 = 0x09;
/// `VK_RETURN`.
pub const VK_RETURN: u32 = 0x0D;
/// `VK_SHIFT`.
pub const VK_SHIFT: u32 = 0x10;
/// `VK_CONTROL`.
pub const VK_CONTROL: u32 = 0x11;
/// `VK_MENU` (Alt).
pub const VK_MENU: u32 = 0x12;
/// `VK_CAPITAL` (CapsLock).
pub const VK_CAPITAL: u32 = 0x14;
/// `VK_ESCAPE`.
pub const VK_ESCAPE: u32 = 0x1B;
/// `VK_SPACE`.
pub const VK_SPACE: u32 = 0x20;
/// `VK_LEFT`.
pub const VK_LEFT: u32 = 0x25;
/// `VK_UP`.
pub const VK_UP: u32 = 0x26;
/// `VK_RIGHT`.
pub const VK_RIGHT: u32 = 0x27;
/// `VK_DOWN`.
pub const VK_DOWN: u32 = 0x28;
/// `VK_LWIN`.
pub const VK_LWIN: u32 = 0x5B;
/// `VK_RWIN`.
pub const VK_RWIN: u32 = 0x5C;
/// `VK_OEM_1` (`;:` on a US layout).
pub const VK_OEM_1: u32 = 0xBA;
/// `VK_OEM_PLUS` (`=+`).
pub const VK_OEM_PLUS: u32 = 0xBB;
/// `VK_OEM_COMMA` (`,<`).
pub const VK_OEM_COMMA: u32 = 0xBC;
/// `VK_OEM_MINUS` (`-_`).
pub const VK_OEM_MINUS: u32 = 0xBD;
/// `VK_OEM_PERIOD` (`.>`).
pub const VK_OEM_PERIOD: u32 = 0xBE;
/// `VK_OEM_2` (`/?`).
pub const VK_OEM_2: u32 = 0xBF;
/// `VK_OEM_3` (`` `~ ``).
pub const VK_OEM_3: u32 = 0xC0;
/// `VK_OEM_4` (`[{`).
pub const VK_OEM_4: u32 = 0xDB;
/// `VK_OEM_5` (`\|`).
pub const VK_OEM_5: u32 = 0xDC;
/// `VK_OEM_6` (`]}`).
pub const VK_OEM_6: u32 = 0xDD;
/// `VK_OEM_7` (`'"`).
pub const VK_OEM_7: u32 = 0xDE;
/// `VK_OEM_102` (`\|` on a 102-key board).
pub const VK_OEM_102: u32 = 0xE2;

/// The US-layout shifted symbol for a virtual-key code, if it has one.
fn us_symbol(vk: u32) -> Option<(char, char)> {
    Some(match vk {
        0x30 => ('0', ')'),
        0x31 => ('1', '!'),
        0x32 => ('2', '@'),
        0x33 => ('3', '#'),
        0x34 => ('4', '$'),
        0x35 => ('5', '%'),
        0x36 => ('6', '^'),
        0x37 => ('7', '&'),
        0x38 => ('8', '*'),
        0x39 => ('9', '('),
        VK_OEM_1 => (';', ':'),
        VK_OEM_PLUS => ('=', '+'),
        VK_OEM_COMMA => (',', '<'),
        VK_OEM_MINUS => ('-', '_'),
        VK_OEM_PERIOD => ('.', '>'),
        VK_OEM_2 => ('/', '?'),
        VK_OEM_3 => ('`', '~'),
        VK_OEM_4 => ('[', '{'),
        VK_OEM_5 => ('\\', '|'),
        VK_OEM_6 => (']', '}'),
        VK_OEM_7 => ('\'', '"'),
        VK_OEM_102 => ('\\', '|'),
        _ => return None,
    })
}

/// Keys that only carry a modifier: the hook must not hand them to the engine.
fn is_modifier(vk: u32) -> bool {
    matches!(
        vk,
        VK_SHIFT | VK_CONTROL | VK_MENU | VK_CAPITAL | VK_LWIN | VK_RWIN
    )
}

/// Resolve one press to the key the engine sees.
///
/// * modifier presses are `None`: they change state, they are not keystrokes;
/// * letters and US punctuation arrive with Shift and CapsLock already applied,
///   as the core requires (`Key::code` carries its character);
/// * anything else keeps its virtual-key code as [`Code::Unknown`], which the
///   engine treats as a word break, and the processor is free to pass it
///   through.
///
/// Layout: this table is the US layout, which is what the legacy app's
/// `keyCodeToCharacter` assumed for Windows. A non-US layout types its own
/// letters natively but the engine still converts English letters, so
/// conversion keeps working for the keys this table names; a letter outside
/// it arrives as [`Code::Unknown`] and is passed through rather than mangled.
pub fn translate(raw: RawKey) -> Option<Key> {
    let mods = raw.modifiers();
    let code = match raw.vk {
        vk if is_modifier(vk) => return None,
        VK_SPACE => Code::Space,
        VK_BACK => Code::Backspace,
        VK_RETURN => Code::Return,
        VK_TAB => Code::Tab,
        VK_ESCAPE => Code::Escape,
        VK_LEFT => Code::Left,
        VK_RIGHT => Code::Right,
        VK_UP => Code::Up,
        VK_DOWN => Code::Down,
        0x41..=0x5A => {
            // CapsLock flips the Shift result rather than overriding it.
            let upper = raw.shift ^ raw.caps;
            let letter = char::from(b'A' + (raw.vk as u8 - b'A'));
            Code::Char(if upper {
                letter
            } else {
                letter.to_ascii_lowercase()
            })
        }
        vk => match us_symbol(vk) {
            Some((plain, shifted)) => Code::Char(if raw.shift { shifted } else { plain }),
            None => Code::Unknown(raw.vk),
        },
    };
    Some(Key {
        code,
        caps: raw.caps,
        mods,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_carry_their_case() {
        assert_eq!(
            translate(RawKey::new(0x41)).map(|k| k.code),
            Some(Code::Char('a'))
        );
        assert_eq!(
            translate(RawKey::new(0x41).with_shift()).map(|k| k.code),
            Some(Code::Char('A'))
        );
        assert_eq!(
            translate(RawKey::new(0x41).with_caps()).map(|k| k.code),
            Some(Code::Char('A'))
        );
        // CapsLock + Shift is lowercase, as on the keyboard.
        assert_eq!(
            translate(RawKey::new(0x41).with_caps().with_shift()).map(|k| k.code),
            Some(Code::Char('a'))
        );
    }

    #[test]
    fn digits_take_their_shifted_symbol() {
        assert_eq!(
            translate(RawKey::new(0x31)).map(|k| k.code),
            Some(Code::Char('1'))
        );
        assert_eq!(
            translate(RawKey::new(0x31).with_shift()).map(|k| k.code),
            Some(Code::Char('!'))
        );
        assert_eq!(
            translate(RawKey::new(VK_OEM_7).with_shift()).map(|k| k.code),
            Some(Code::Char('"'))
        );
    }

    #[test]
    fn editing_keys_keep_their_identity() {
        assert_eq!(
            translate(RawKey::new(VK_BACK)).map(|k| k.code),
            Some(Code::Backspace)
        );
        assert_eq!(
            translate(RawKey::new(VK_SPACE)).map(|k| k.code),
            Some(Code::Space)
        );
        assert_eq!(
            translate(RawKey::new(VK_RETURN)).map(|k| k.code),
            Some(Code::Return)
        );
    }

    #[test]
    fn modifier_keys_are_not_keystrokes() {
        for vk in [VK_SHIFT, VK_CONTROL, VK_MENU, VK_CAPITAL, VK_LWIN, VK_RWIN] {
            assert_eq!(translate(RawKey::new(vk)), None, "vk {vk:#x}");
        }
    }

    #[test]
    fn unmapped_keys_become_unknown_word_breaks() {
        let key = translate(RawKey::new(0x70)).expect("F1 still reaches the engine");
        assert_eq!(key.code, Code::Unknown(0x70));
        assert!(!key.code.is_typable());
    }

    #[test]
    fn shortcut_modifiers_reach_the_core() {
        let key = translate(RawKey::new(0x41).with_ctrl()).unwrap();
        assert!(key.is_shortcut());
        assert!(key.mods.ctrl);
    }

    #[test]
    fn modifiers_match_the_core_type() {
        let raw = RawKey {
            vk: 0x41,
            scan: 0x1E,
            shift: true,
            ctrl: true,
            alt: true,
            win: true,
            caps: true,
        };
        assert_eq!(
            raw.modifiers(),
            Modifiers {
                ctrl: true,
                alt: true,
                shift: true,
                cmd: true,
            }
        );
    }
}
