//! The daemon's injector on the evdev path: it writes to the transport's
//! virtual keyboard.
//!
//! It shares one [`VirtualKeyboard`] with the capture thread, because a grabbed
//! physical device is invisible to the compositor: the injector types the
//! engine's replacement and the capture thread forwards every key the engine did
//! not consume, and both must reach the same virtual device so their events stay
//! in one order.
//!
//! Placement: the processor runs on the capture thread, so `apply` here is
//! bounded work on a lock that only this thread takes
//! (`docs/01-liveness.md` §6 rules 6 and 14).

use std::io;
use std::sync::{Arc, Mutex};

use gokeys_core::{Edit, Key};
use gokeys_platform::Injector;

use super::uinput::VirtualKeyboard;
use crate::plan::{self, replay_stroke, strokes, PlanError};

/// The virtual keyboard shared by the capture thread and the daemon.
pub type KeyboardHandle = Arc<Mutex<Option<VirtualKeyboard>>>;

/// A keyboard handle that has no device yet: the transport creates it on
/// `start`, and until then every post fails rather than pretending.
pub fn keyboard_handle() -> KeyboardHandle {
    Arc::new(Mutex::new(None))
}

/// The Linux injector: applies an engine [`Edit`] by pressing keys.
#[derive(Debug)]
pub struct LinuxInjector {
    keyboard: KeyboardHandle,
    last_key: Option<Key>,
    refusals: u64,
    last_refusal: Option<PlanError>,
}

impl LinuxInjector {
    /// An injector writing to `keyboard`.
    pub fn new(keyboard: KeyboardHandle) -> Self {
        Self {
            keyboard,
            last_key: None,
            refusals: 0,
            last_refusal: None,
        }
    }

    /// Remember the key being processed, so a replay can press it.
    pub fn note_key(&mut self, key: Key) {
        self.last_key = Some(key);
    }

    /// Edits refused, because they were out of bounds or untypeable on this
    /// path. Never silent.
    pub fn refusals(&self) -> u64 {
        self.refusals
    }

    /// Why the most recent edit was refused.
    pub fn last_refusal(&self) -> Option<PlanError> {
        self.last_refusal
    }

    /// The keyboard handle this injector writes to, so the caller can tell
    /// whether a device exists yet.
    pub fn keyboard(&self) -> &KeyboardHandle {
        &self.keyboard
    }

    fn refuse(&mut self, reason: PlanError) -> bool {
        self.refusals = self.refusals.saturating_add(1);
        self.last_refusal = Some(reason);
        false
    }

    fn post_failed(&mut self) -> bool {
        self.refusals = self.refusals.saturating_add(1);
        false
    }
}

/// Why a post did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PostError {
    /// `write(2)` to the virtual device failed.
    Io,
    /// The plan asked for something the layout cannot express.
    Plan(PlanError),
}

/// Type one plan on `keyboard`. Pure in shape: it only calls the device.
fn post(keyboard: &VirtualKeyboard, planned: &plan::Plan<'_>) -> Result<(), PostError> {
    keyboard
        .delete(planned.deletes)
        .map_err(|_| PostError::Io)?;
    for character in planned.text.chars() {
        let stroke = strokes(character).ok_or(PostError::Plan(PlanError::Untypeable(character)))?;
        keyboard.type_stroke(stroke).map_err(|_| PostError::Io)?;
    }
    if let Some(key) = planned.replay {
        let stroke = replay_stroke(key).ok_or(PostError::Plan(PlanError::UntypeableReplay))?;
        keyboard.type_stroke(stroke).map_err(|_| PostError::Io)?;
    }
    Ok(())
}

impl Injector for LinuxInjector {
    fn apply(&mut self, edit: &Edit) -> bool {
        let planned = match plan::plan(edit, self.last_key) {
            Ok(Some(planned)) => planned,
            Ok(None) => return false,
            Err(reason) => return self.refuse(reason),
        };
        let posted = {
            let guard = self
                .keyboard
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            // No virtual device means the engine cannot type here; reported
            // instead of silently dropping the replacement.
            guard.as_ref().map(|keyboard| post(keyboard, &planned))
        };
        match posted {
            None => self.post_failed(),
            Some(Ok(())) => true,
            Some(Err(PostError::Io)) => self.post_failed(),
            Some(Err(PostError::Plan(reason))) => self.refuse(reason),
        }
    }

    fn replay(&mut self, key: Key) -> bool {
        let Some(stroke) = replay_stroke(key) else {
            return false;
        };
        let guard = self
            .keyboard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .as_ref()
            .map(|keyboard| keyboard.type_stroke(stroke).is_ok())
            .unwrap_or(false)
    }
}

/// Create the virtual keyboard into `handle`; the error is reported to the
/// caller so `EACCES` becomes a named permission state instead of a mystery.
pub fn attach(handle: &KeyboardHandle) -> io::Result<()> {
    let device = VirtualKeyboard::create()?;
    let mut guard = handle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some(device);
    Ok(())
}

/// Remove the virtual keyboard, if any.
pub fn detach(handle: &KeyboardHandle) {
    let mut guard = handle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = None;
}
