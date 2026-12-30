//! `SendInput`: the Windows text injector.
//!
//! The processor the daemon installs owns a [`WindowsInjector`] and calls
//! [`Injector::apply`] when the engine returns an [`Edit`]; the hook then
//! swallows the original key. Posting happens on the hook thread (the processor
//! runs there), so every post is a bounded, stack-built batch:
//!
//! * a deletion is one `VK_BACK` press;
//! * the replacement is one `KEYEVENTF_UNICODE` press per UTF-16 unit, which
//!   means a surrogate pair posts as two units in order
//!   ([`crate::unicode::text_units`]);
//! * a replay re-presses the triggering key, as a character when it has one and
//!   as a virtual key otherwise.
//!
//! Every event carries [`MARKER`] in `dwExtraInfo`, so the hook can tell this
//! transport's own injections (`docs/01-liveness.md` §6 rule 7) from the user's
//! typing and never feed them back through the engine.

use std::mem::size_of;

use gokeys_core::{Edit, Key};
use gokeys_platform::Injector;

use super::ffi;
use crate::keymap::VK_BACK;
use crate::unicode::{plan, replay_virtual, text_units, PlanError};

/// The private `dwExtraInfo` value stamped on every event this transport posts.
///
/// The legacy Windows app used "any non-zero value" to recognise its own
/// events; a fixed marker also lets the liveness probe prove it is ours.
pub const MARKER: usize = 0x5649_4B45; // "VIKE"

/// Build one keyboard `INPUT` with this transport's marker.
pub(crate) fn key_input(vk: u16, scan: u16, flags: u32) -> ffi::INPUT {
    ffi::INPUT {
        r#type: ffi::INPUT_KEYBOARD,
        Anonymous: ffi::INPUT_0 {
            ki: ffi::KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MARKER,
            },
        },
    }
}

fn press(vk: u16, scan: u16, flags: u32) -> bool {
    let events = [
        key_input(vk, scan, flags),
        key_input(vk, scan, flags | ffi::KEYEVENTF_KEYUP),
    ];
    // SAFETY: `events` is a live, correctly-typed array of `INPUT`s for the
    // duration of the call, and `size_of::<INPUT>()` is the struct size the API
    // expects.
    let sent = unsafe {
        ffi::SendInput(
            events.len() as u32,
            events.as_ptr(),
            size_of::<ffi::INPUT>() as i32,
        )
    };
    sent == events.len() as u32
}

/// Press and release a Unicode code unit.
fn press_unit(unit: u16) -> bool {
    press(0, unit, ffi::KEYEVENTF_UNICODE)
}

/// Press and release a virtual key.
fn press_virtual(key: Key) -> bool {
    match replay_virtual(key) {
        Some(vk) => {
            let flags = if vk.extended {
                ffi::KEYEVENTF_EXTENDEDKEY
            } else {
                0
            };
            press(vk.vk as u16, 0, flags)
        }
        // A character is typed as text, so a replay works on any layout.
        None => match key.text() {
            Some(character) => units_of(character),
            None => false,
        },
    }
}

fn units_of(character: char) -> bool {
    let mut buffer = [0u16; 2];
    for unit in character.encode_utf16(&mut buffer) {
        if !press_unit(*unit) {
            return false;
        }
    }
    true
}

/// The Windows injector: applies an engine [`Edit`] with `SendInput`.
#[derive(Debug, Default)]
pub struct WindowsInjector {
    /// The key the current edit belongs to, for `Replay::Yes*`. The processor
    /// calls [`WindowsInjector::note_key`] as it hands keys to the engine.
    last_key: Option<Key>,
    /// Edits refused because they were out of bounds, or because a post failed.
    refusals: u64,
    /// The last refusal, for the status snapshot.
    last_refusal: Option<PlanError>,
}

impl WindowsInjector {
    /// An injector that has not posted anything.
    pub fn new() -> Self {
        Self::default()
    }

    /// Remember the key being processed, so a replay can re-press it.
    pub fn note_key(&mut self, key: Key) {
        self.last_key = Some(key);
    }

    /// Edits that could not be posted, so the transport let the original key
    /// through. Never silent: the status snapshot shows it.
    pub fn refusals(&self) -> u64 {
        self.refusals
    }

    /// Why the most recent edit was refused, when that is the story.
    pub fn last_refusal(&self) -> Option<PlanError> {
        self.last_refusal
    }

    fn refuse(&mut self, reason: PlanError) -> bool {
        self.refusals = self.refusals.saturating_add(1);
        self.last_refusal = Some(reason);
        false
    }
}

impl Injector for WindowsInjector {
    fn apply(&mut self, edit: &Edit) -> bool {
        let planned = match plan(edit, self.last_key) {
            Ok(Some(planned)) => planned,
            Ok(None) => return false,
            Err(reason) => return self.refuse(reason),
        };
        for _ in 0..planned.deletes {
            if !press(VK_BACK as u16, 0, 0) {
                self.refusals = self.refusals.saturating_add(1);
                return false;
            }
        }
        for unit in text_units(planned.text) {
            if !press_unit(unit) {
                self.refusals = self.refusals.saturating_add(1);
                return false;
            }
        }
        if let Some(key) = planned.replay {
            if !press_virtual(key) {
                self.refusals = self.refusals.saturating_add(1);
                return false;
            }
        }
        true
    }

    fn replay(&mut self, key: Key) -> bool {
        press_virtual(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The layout of `INPUT` decides whether `SendInput` accepts the batch at
    // all: 40 bytes on x64. This is asserted on every host so a mistake in the
    // hand-written declarations fails `cargo test`, not the user's typing.
    #[test]
    fn input_is_the_size_windows_expects() {
        assert_eq!(size_of::<ffi::INPUT>(), 40);
        assert_eq!(size_of::<ffi::KEYBDINPUT>(), 24);
        assert_eq!(size_of::<ffi::KBDLLHOOKSTRUCT>(), 24);
    }

    #[test]
    fn every_injected_event_is_marked_as_ours() {
        let input = key_input(0x41, 0x1E, 0);
        // SAFETY: `INPUT_0` is a union; this reads the variant just written.
        let keyboard = unsafe { input.Anonymous.ki };
        assert_eq!(keyboard.dwExtraInfo, MARKER);
        assert_eq!(input.r#type, ffi::INPUT_KEYBOARD);
        assert_eq!(keyboard.wVk, 0x41);
    }
}
