//! The IBus / Fcitx5 engine adapter — the path that actually types on Wayland.
//!
//! `docs/03-platform-migration.md` §5.3 is blunt about the platform: on Wayland
//! there is no global hook, an evdev grab cannot type into a native Wayland
//! client without `uinput`, and only an input-method engine gets preedit,
//! commit text, and the focused client's identity. This module is that
//! adapter's **skeleton**: the entry points, the modifier decoding, and the
//! component XML the desktop reads, with the D-Bus server left to the next
//! slice. It is deliberately not a stub that pretends to work — [`crate::Backend::Ibus`]
//! fails to start with the reason, and the README says what is missing.
//!
//! # What the D-Bus object must expose
//!
//! IBus loads the engine from [`COMPONENT_XML`] and speaks to the object
//! `org.freedesktop.IBus.Engine` at the panel's private bus:
//!
//! | member | direction | meaning |
//! |---|---|---|
//! | `ProcessKeyEvent(u keyval, u keycode, u state)` → `b` | daemon → engine | one key; `true` means consumed |
//! | `FocusIn(s id, s client)` | daemon → engine | the focused client (the only app identity Wayland gives) |
//! | `FocusOut()` | daemon → engine | no client has focus |
//! | `Reset()` | daemon → engine | forget the current word |
//! | `SetCapabilities(u)` | daemon → engine | preedit / surrounding-text support |
//! | `UpdatePreeditText(s text, u cursor, b visible)` | engine → daemon | the underline preview |
//! | `HidePreeditText()` | engine → daemon | |
//! | `CommitText(av text)` | engine → daemon | the final text, inserted by the client |
//! | `DeleteSurroundingText(i offset, u n_chars)` | engine → daemon | rewrite support |
//!
//! The port's shape: an implementation of [`ImeEngine`] that runs the same
//! `gokeys_core::Engine` the other transports use, with [`ImeHost`] as the
//! only way it is allowed to touch text. That keeps the D-Bus layer mechanical
//! and the engine testable without a bus, which is the whole point of the
//! platform seam.

/// The engine's name, as registered in the component XML.
pub const ENGINE_NAME: &str = "gokeys";

/// The component's D-Bus name.
pub const COMPONENT_NAME: &str = "org.gokeys.IBus";

/// The component XML the desktop's input-method framework reads.
///
/// Shipping it in the binary keeps the registration file and the code that
/// expects the engine name in one place; a packaging step writes it to
/// `/usr/share/ibus/component/gokeys.xml`.
pub const COMPONENT_XML: &str = include_str!("../data/ibus/gokeys.xml");

// `IBusModifierType` bits the adapter decodes.
/// Shift is held.
pub const SHIFT_MASK: u32 = 1 << 0;
/// CapsLock is on.
pub const LOCK_MASK: u32 = 1 << 1;
/// Control is held.
pub const CONTROL_MASK: u32 = 1 << 2;
/// Alt is held.
pub const MOD1_MASK: u32 = 1 << 3;
/// Super is held.
pub const MOD4_MASK: u32 = 1 << 6;
/// This is a key release, not a press.
pub const RELEASE_MASK: u32 = 1 << 30;

/// One key as IBus reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// X11 keysym (`IBusKeymap` resolves the layout already).
    pub keyval: u32,
    /// Hardware key code.
    pub keycode: u32,
    /// `IBusModifierType` bits.
    pub state: u32,
}

impl KeyEvent {
    /// A press with no modifier.
    pub const fn new(keyval: u32, keycode: u32) -> Self {
        Self {
            keyval,
            keycode,
            state: 0,
        }
    }

    /// The same event with modifier bits set.
    pub const fn with_state(mut self, state: u32) -> Self {
        self.state = state;
        self
    }

    /// Shift is held.
    pub const fn shift(&self) -> bool {
        self.state & SHIFT_MASK != 0
    }

    /// Control is held.
    pub const fn control(&self) -> bool {
        self.state & CONTROL_MASK != 0
    }

    /// Alt is held.
    pub const fn alt(&self) -> bool {
        self.state & MOD1_MASK != 0
    }

    /// Super is held.
    pub fn super_key(&self) -> bool {
        self.state & MOD4_MASK != 0
    }

    /// CapsLock is on.
    pub const fn caps_lock(&self) -> bool {
        self.state & LOCK_MASK != 0
    }

    /// A shortcut: the engine must not consume it.
    pub fn is_shortcut(&self) -> bool {
        self.control() || self.alt() || self.super_key()
    }

    /// This is a key release.
    pub const fn is_release(&self) -> bool {
        self.state & RELEASE_MASK != 0
    }
}

/// What IBus calls into. Implemented by the adapter that wraps the engine.
pub trait ImeEngine: Send {
    /// `ProcessKeyEvent`: return `true` when the key was consumed.
    fn process_key_event(&mut self, event: KeyEvent) -> bool;

    /// `FocusIn`: the only application identity Wayland provides.
    fn focus_in(&mut self, client: &str);

    /// `FocusOut`: forget the current word.
    fn focus_out(&mut self);

    /// `Reset`: forget the current word and any preedit.
    fn reset(&mut self);
}

/// What the engine may call on the bus. The only way text reaches a client.
pub trait ImeHost: Send {
    /// `CommitText`: the text is inserted by the client, not typed.
    fn commit_text(&mut self, text: &str);

    /// `UpdatePreeditText`: the underline preview, when the client supports it.
    fn update_preedit_text(&mut self, text: &str, cursor: u32);

    /// `HidePreeditText`.
    fn hide_preedit_text(&mut self);

    /// `DeleteSurroundingText`: remove `count` characters `offset` away.
    fn delete_surrounding_text(&mut self, offset: i32, count: u32);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifier_bits_decode_the_way_ibus_sends_them() {
        let shortcut = KeyEvent::new(0x0076, 55).with_state(CONTROL_MASK | MOD1_MASK);
        assert!(shortcut.control());
        assert!(shortcut.alt());
        assert!(shortcut.is_shortcut());
        assert!(!shortcut.shift());

        let shift = KeyEvent::new(0x0041, 38).with_state(SHIFT_MASK | LOCK_MASK);
        assert!(shift.shift());
        assert!(shift.caps_lock());
        assert!(!shift.is_shortcut());

        let release = KeyEvent::new(0x0061, 38).with_state(RELEASE_MASK);
        assert!(release.is_release());

        let super_key = KeyEvent::new(0x0073, 39).with_state(MOD4_MASK);
        assert!(super_key.super_key());
        assert!(super_key.is_shortcut());
    }

    #[test]
    fn the_component_xml_names_this_engine() {
        // The XML and the constants must not drift: the engine is registered by
        // one and dispatched by the other.
        assert!(COMPONENT_XML.contains("<name>gokeys</name>"));
        assert!(COMPONENT_XML.contains(COMPONENT_NAME));
        assert!(COMPONENT_XML.contains("<language>vi</language>"));
        assert_eq!(ENGINE_NAME, "gokeys");
    }
}
