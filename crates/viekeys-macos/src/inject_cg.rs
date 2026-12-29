//! `CGEventTap` posting: the fallback injection path.
//!
//! # Which mechanism, and why
//!
//! `docs/03-platform-migration.md` §5.1 picks a proper input method
//! (`IMKServer` plus `IMKInputController`) for the shipping app: real marked
//! text instead of synthesized Backspaces, works inside sandboxed/Electron
//! clients, needs no Accessibility grant for typing, and survives the 27.3
//! permission split. The cost is a product change — the user selects "VieKeys"
//! as an input source, exactly like the built-in Vietnamese one — and it cannot
//! see keys outside text clients, so macros and global hotkeys still need this
//! tap.
//!
//! This module is therefore the **Global mode** fallback: the tap captures,
//! the engine decides, and the edit is applied by posting synthetic keyboard
//! events marked with [`EVENT_MARKER`] so the tap can tell its own output from
//! the user's and never re-enters the engine.
//!
//! # Limits, stated plainly
//!
//! * No preedit. Replacement is delete-N-then-insert, so a rewrite of a long
//!   word is several events and is visible to the app as such.
//! * Synthetic Unicode events are dropped by some renderers (historically
//!   Chromium/Electron). [`Strategy::StepByStep`] posts one event per character
//!   and [`Strategy::Unicode`] posts the whole string in one event; the setting
//!   `send_key_step_by_step` / `fix_chromium_browser` selects between them. This
//!   is a mitigation, not a guarantee `[INFERENCE — per-app behaviour varies]`.
//! * Secure Input (password prompts, `security` in Terminal) suppresses posted
//!   events. The preflight cannot see it; the edit is dropped and counted.
//! * Posting needs the Accessibility/`PostEvent` grant; without it every edit
//!   fails the preflight and the original key goes through
//!   ([`viekeys_platform::Disposition::PassThrough`]), so nothing is swallowed.

use viekeys_core::{Code, Config, Edit, Key};
use viekeys_platform::Injector;

use crate::ffi;
use crate::inject::plan;

/// User-data tag on every event this injector posts.
///
/// The tap callback compares it with its own source-user-data field and passes
/// its own events straight through: posting from inside a tap callback is the
/// documented way to replace a keystroke, but without this tag the tap would
/// capture its own output and feed it to the engine forever.
pub const EVENT_MARKER: i64 = 0x5649_4b59; // "VIKY"

/// How a replacement string is posted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strategy {
    /// One event carrying the whole string (default).
    #[default]
    Unicode,
    /// One event per character, the legacy `SendKeyStepByStep` workaround.
    StepByStep,
}

/// A gap between posted events.
///
/// Text clients drop a burst of synthetic events posted inside one runloop
/// turn: the Backspaces and the replacement arrive together and NSTextView
/// applies the insert but not the deletes, or neither. Posting with a small
/// stagger costs milliseconds and is the difference between "converted" and
/// "the word stays raw". Kept far below the tap's callback budget.
const PACE: std::time::Duration = std::time::Duration::from_millis(6);


/// How long the poster waits before touching the stream.
///
/// The event this plan replaces only reaches the application *after* the tap
/// callback returns; anything posted from inside the callback can overtake it,
/// so the Delete fires into a field that does not contain the character yet and
/// the word keeps its raw form while the replacement lands after it. Queueing
/// the plan and posting it from another thread, a moment later, lets the
/// original key arrive first.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(12);

/// One queued replacement.
struct Job {
    deletes: u16,
    text: String,
}

fn queue() -> &'static std::sync::mpsc::Sender<Job> {
    use std::sync::OnceLock;
    static QUEUE: OnceLock<std::sync::mpsc::Sender<Job>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("viekeys-poster".to_owned())
            .spawn(move || {
                let injector = CgEventInjector::new();
                while let Ok(job) = rx.recv() {
                    std::thread::sleep(SETTLE);
                    for _ in 0..job.deletes {
                        injector.post_backspace();
                        std::thread::sleep(PACE);
                    }
                    injector.post_text(&job.text);
                }
            })
            .expect("poster thread");
        tx
    })
}

/// The event source every posted event is created from.
///
/// `kCGEventSourceUserData` belongs to the *source*, not to a single event: a
/// value set on the event itself does not survive the trip through the stream,
/// so the tap read 0, treated our own output as a user key and fed it straight
/// back into the engine. One tagged source fixes that at the root.
fn event_source() -> ffi::CGEventSourceRef {
    use std::sync::OnceLock;
    static SOURCE: OnceLock<usize> = OnceLock::new();
    let pointer = *SOURCE.get_or_init(|| unsafe {
        let source = ffi::CGEventSourceCreate(ffi::K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE);
        if !source.is_null() {
            ffi::CGEventSetIntegerValueField(
                source as ffi::CGEventRef,
                ffi::K_CG_EVENT_SOURCE_USER_DATA,
                EVENT_MARKER,
            );
        }
        source as usize
    });
    pointer as ffi::CGEventSourceRef
}

/// Posts an [`Edit`] with `CGEvent`. Implements
/// [`Injector`](viekeys_platform::Injector).
#[derive(Clone, Copy, Debug)]
pub struct CgEventInjector {
    strategy: Strategy,
}

impl Default for CgEventInjector {
    fn default() -> Self {
        Self::new()
    }
}

impl CgEventInjector {
    /// The default injector: whole-string Unicode events.
    pub fn new() -> Self {
        Self {
            strategy: Strategy::Unicode,
        }
    }

    /// The injector that posts one character per event.
    pub fn step_by_step() -> Self {
        Self {
            strategy: Strategy::StepByStep,
        }
    }

    /// Read the two injection workarounds from the host settings.
    pub fn apply_settings(&mut self, config: &Config) {
        self.strategy = if config.send_key_step_by_step || config.fix_chromium_browser {
            Strategy::StepByStep
        } else {
            Strategy::Unicode
        };
    }

    /// The strategy in use.
    pub fn strategy(&self) -> Strategy {
        self.strategy
    }

    /// Whether the OS will let this process post input events right now.
    pub fn can_post(&self) -> bool {
        unsafe { ffi::CGPreflightPostEventAccess() }
    }

    fn post_backspace(&self) -> bool {
        self.post_keycode(ffi::KVK_DELETE)
    }

    fn post_keycode(&self, keycode: u16) -> bool {
        if !self.can_post() {
            return false;
        }
        unsafe {
            let down = ffi::CGEventCreateKeyboardEvent(event_source(), keycode, true);
            let up = ffi::CGEventCreateKeyboardEvent(event_source(), keycode, false);
            if down.is_null() || up.is_null() {
                if !down.is_null() {
                    ffi::CFRelease(down);
                }
                if !up.is_null() {
                    ffi::CFRelease(up);
                }
                return false;
            }
            for event in [down, up] {
                ffi::CGEventSetIntegerValueField(
                    event,
                    ffi::K_CG_EVENT_SOURCE_USER_DATA,
                    EVENT_MARKER,
                );
                ffi::CGEventPost(ffi::K_CG_HID_EVENT_TAP, event);
                ffi::CFRelease(event);
                std::thread::sleep(PACE);
            }
        }
        true
    }

    fn post_text(&self, text: &str) -> bool {
        if text.is_empty() {
            return true;
        }
        if !self.can_post() {
            return false;
        }
        match self.strategy {
            Strategy::Unicode => self.post_unicode_string(&[text]),
            Strategy::StepByStep => {
                let chunks: Vec<String> = text
                    .chars()
                    .map(|character| character.to_string())
                    .collect();
                let refs: Vec<&str> = chunks.iter().map(String::as_str).collect();
                self.post_unicode_string(&refs)
            }
        }
    }

    fn post_unicode_string(&self, chunks: &[&str]) -> bool {
        unsafe {
            for chunk in chunks {
                let utf16: Vec<u16> = chunk.encode_utf16().collect();
                if utf16.is_empty() {
                    continue;
                }
                let down = ffi::CGEventCreateKeyboardEvent(event_source(), 0, true);
                let up = ffi::CGEventCreateKeyboardEvent(event_source(), 0, false);
                if down.is_null() || up.is_null() {
                    if !down.is_null() {
                        ffi::CFRelease(down);
                    }
                    if !up.is_null() {
                        ffi::CFRelease(up);
                    }
                    return false;
                }
                // Only the key-down carries the text. TextKit ignores a string
                // on key-up, but Chromium and Electron insert it again: one
                // conversion arrived as "ââ" because both events carried it.
                ffi::CGEventKeyboardSetUnicodeString(down, utf16.len(), utf16.as_ptr());
                for event in [down, up] {
                    ffi::CGEventSetIntegerValueField(
                        event,
                        ffi::K_CG_EVENT_SOURCE_USER_DATA,
                        EVENT_MARKER,
                    );
                    ffi::CGEventPost(ffi::K_CG_HID_EVENT_TAP, event);
                    ffi::CFRelease(event);
                    std::thread::sleep(PACE);
                }
            }
        }
        true
    }
}

impl Injector for CgEventInjector {
    fn set_config(&mut self, config: &Config) {
        self.apply_settings(config);
    }

    fn apply(&mut self, edit: &Edit) -> bool {
        let Some(plan) = plan(edit) else {
            // Pass-through or a refused batch: nothing to post.
            return matches!(edit, Edit::PassThrough { .. });
        };
        if !self.can_post() {
            return false;
        }
        queue().send(Job {
            deletes: plan.deletes,
            text: plan.text.to_owned(),
        })
        .is_ok()
    }

    fn replay(&mut self, key: Key) -> bool {
        match key.code {
            Code::Char(character) => self.post_text(&character.to_string()),
            Code::Space => self.post_keycode(ffi::KVK_SPACE),
            Code::Backspace => self.post_keycode(ffi::KVK_DELETE),
            Code::Return => self.post_keycode(ffi::KVK_RETURN),
            Code::Tab => self.post_keycode(ffi::KVK_TAB),
            Code::Escape => self.post_keycode(ffi::KVK_ESCAPE),
            Code::Left => self.post_keycode(ffi::KVK_LEFT),
            Code::Right => self.post_keycode(ffi::KVK_RIGHT),
            Code::Up => self.post_keycode(ffi::KVK_UP),
            Code::Down => self.post_keycode(ffi::KVK_DOWN),
            Code::Unknown(_) => false,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viekeys_core::{Ext, Replay};

    #[test]
    fn settings_choose_the_workaround_strategy() {
        let mut injector = CgEventInjector::new();
        assert_eq!(injector.strategy(), Strategy::Unicode);

        let stepped = Config {
            send_key_step_by_step: true,
            ..Config::default()
        };
        injector.apply_settings(&stepped);
        assert_eq!(injector.strategy(), Strategy::StepByStep);

        let chromium = Config {
            fix_chromium_browser: true,
            ..stepped
        };
        injector.apply_settings(&chromium);
        assert_eq!(injector.strategy(), Strategy::StepByStep);

        injector.apply_settings(&Config::default());
        assert_eq!(injector.strategy(), Strategy::Unicode);
    }

    #[test]
    fn a_pass_through_edit_needs_no_posting_and_always_succeeds() {
        let mut injector = CgEventInjector::new();
        assert!(injector.apply(&Edit::PassThrough { ext: Ext::None }));
    }

    #[test]
    fn an_edit_is_refused_before_posting_when_the_budget_is_exceeded() {
        let mut injector = CgEventInjector::new();
        let edit = Edit::Replace {
            back: crate::inject::MAX_DELETES + 1,
            text: "x".to_owned(),
            replay: Replay::No,
            ext: Ext::None,
        };
        assert!(!injector.apply(&edit));
    }
}
