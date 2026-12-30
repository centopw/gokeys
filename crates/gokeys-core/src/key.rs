//! Key identity: what a transport hands to the engine.
//!
//! The engine never sees an OS keycode. The legacy C++ engine embeds macOS
//! virtual keycodes (`engine/platforms/mac.h`: `KEY_A 0` … `KEY_ESC 53`) and
//! `#ifdef`s a per-OS header; here the transport maps its own keycodes to
//! these types instead, so the core stays host-agnostic.

use serde::{Deserialize, Serialize};

/// A key, already resolved to the character it types on this layout.
///
/// Case is resolved by the transport (Shift and CapsLock applied), which is why
/// there is no separate shift modifier on the text-bearing key: `a` with Shift
/// arrives as [`Code::Char`]`('A')`, exactly as the legacy app derived its
/// keycode from the character when `vPerformLayoutCompat` was on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Code {
    /// A printable key carrying a character.
    Char(char),
    /// The space bar (the legacy `KEY_SPACE`, a word break).
    Space,
    /// The Delete/Backspace key: deletes the previous character, word break.
    Backspace,
    /// Return/Enter (`ret` and `enter` in the harness key grammar).
    Return,
    /// Tab, a word break.
    Tab,
    /// Escape, a word break.
    Escape,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// A key the core does not model. The transport keeps the raw platform code
    /// for logging; the engine treats it as a word break.
    Unknown(u32),
}

impl Code {
    /// The character this key types on its own, if it types one.
    pub fn text(self) -> Option<char> {
        match self {
            Code::Char(c) => Some(c),
            Code::Space => Some(' '),
            _ => None,
        }
    }

    /// Whether this key appends a character to the typed word.
    ///
    /// Backspace removes text and is therefore *not* typable; it is a word
    /// break with a delete side effect.
    pub fn is_typable(self) -> bool {
        matches!(self, Code::Char(_) | Code::Space)
    }
}

/// Physical modifiers held with a key.
///
/// Shift is listed for completeness, but a text-bearing key normally arrives
/// with its case already applied; the engine only asks whether a *shortcut*
/// modifier is down (the OS shortcut wins and the key passes through).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Modifiers {
    /// Control is held.
    pub ctrl: bool,
    /// Option/Alt is held.
    pub alt: bool,
    /// Shift is held.
    pub shift: bool,
    /// Command (macOS) / Windows key is held.
    pub cmd: bool,
}

impl Modifiers {
    /// No modifier held.
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    };

    /// Shift only.
    pub const SHIFT: Self = Self {
        ctrl: false,
        alt: false,
        shift: true,
        cmd: false,
    };

    /// Control only.
    pub const CTRL: Self = Self {
        ctrl: true,
        alt: false,
        shift: false,
        cmd: false,
    };

    /// True when no modifier is held.
    pub fn is_empty(self) -> bool {
        !(self.ctrl || self.alt || self.shift || self.cmd)
    }

    /// True when Ctrl, Alt or Command is held — i.e. the OS sees a shortcut.
    pub fn is_shortcut(self) -> bool {
        self.ctrl || self.alt || self.cmd
    }
}

/// One key press, as the transport saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key {
    /// Which key.
    pub code: Code,
    /// CapsLock state at the time of the press (the legacy `capsStatus` bit 2).
    pub caps: bool,
    /// Modifiers held with this key.
    pub mods: Modifiers,
}

impl Key {
    /// A plain unmodified key press with CapsLock off.
    pub const fn new(code: Code) -> Self {
        Self {
            code,
            caps: false,
            mods: Modifiers::NONE,
        }
    }

    /// The same key with CapsLock on.
    pub const fn with_caps(mut self) -> Self {
        self.caps = true;
        self
    }

    /// The same key with modifiers held.
    pub const fn with_mods(mut self, mods: Modifiers) -> Self {
        self.mods = mods;
        self
    }

    /// The character this press types, if it types one.
    pub fn text(self) -> Option<char> {
        self.code.text()
    }

    /// True when Ctrl/Alt/Command is held, so the OS shortcut owns the key and
    /// the engine must pass it through untouched.
    pub fn is_shortcut(self) -> bool {
        self.mods.is_shortcut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_bearing_keys_carry_their_character() {
        assert_eq!(Key::new(Code::Char('a')).text(), Some('a'));
        assert_eq!(Key::new(Code::Char('A')).text(), Some('A'));
        assert_eq!(Key::new(Code::Space).text(), Some(' '));
        assert_eq!(Key::new(Code::Backspace).text(), None);
        assert_eq!(Key::new(Code::Unknown(0x7A)).text(), None);
    }

    #[test]
    fn only_printable_keys_are_typable() {
        assert!(Code::Char('9').is_typable());
        assert!(Code::Space.is_typable());
        assert!(!Code::Backspace.is_typable());
        assert!(!Code::Return.is_typable());
    }

    #[test]
    fn shortcut_modifiers_suppress_conversion() {
        assert!(!Key::new(Code::Char('a')).is_shortcut());
        assert!(!Key::new(Code::Char('a')).with_caps().is_shortcut());
        assert!(Key::new(Code::Char('a'))
            .with_mods(Modifiers::CTRL)
            .is_shortcut());
    }

    #[test]
    fn modifiers_are_empty_only_without_any_flag() {
        assert!(Modifiers::NONE.is_empty());
        assert!(!Modifiers::SHIFT.is_empty());
        assert!(!Modifiers::SHIFT.is_shortcut());
        assert!(Modifiers::CTRL.is_shortcut());
    }
}
