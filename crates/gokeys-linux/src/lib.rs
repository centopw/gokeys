//! Linux transport for goKeys: `evdev` capture + `uinput` injection by
//! default, and the IBus/Fcitx5 engine as the documented integrated path.
//!
//! # What ships and why
//!
//! The brief for this crate is "one trait, two backends", and the two are not
//! equally good — which is the thing to say out loud:
//!
//! * **`evdev` + `uinput` (default, implemented).** Reads `/dev/input/event*`
//!   with `EVIOCGRAB` and types on a virtual keyboard created through
//!   `/dev/uinput`. It works on X11 *and* Wayland, needs no compositor
//!   support, and sees physical key codes. Its costs are real:
//!   the user must be able to read `/dev/input` (the `input` group) and write
//!   `/dev/uinput`; a grabbed device is invisible to the compositor, so the
//!   capture thread must forward every key the engine does not consume; and
//!   because `uinput` presses *keys*, the replacement text can only contain
//!   characters the layout has — [`plan`] refuses the rest rather than typing a
//!   mangled word. Composed Vietnamese (`ế`, `uố`) therefore needs the engine
//!   path below; on the evdev path this crate ships the transport, not the
//!   promise that every encoding can be typed everywhere.
//! * **IBus / Fcitx5 engine (skeleton).** The only path that works on GNOME and
//!   KDE under Wayland, that has a preedit, that commits text instead of typing
//!   it, and that is *told* the focused client. [`ibus`] carries the entry
//!   points, the modifier decoding and the component XML; the D-Bus server that
//!   binds them is the next slice, so [`Backend::Ibus`] fails `start` with that
//!   reason instead of pretending.
//!
//! Wayland, honestly: an evdev grab cannot type into a client without
//! `uinput` permission, and a compositor without an input-method protocol
//! cannot be served by a key injector at all. The README repeats this, because
//! the user is the one who has to grant the device access.
//!
//! # Liveness
//!
//! A dead reader cannot be faked as healthy: [`LinuxState`] reports whether a
//! device is open and grabbed, whether a device had to be reopened after a
//! hotplug (degraded for a minute), whether `/dev/input` is unreadable
//! (permission, named), or whether there is nothing to read at all. Losing
//! every device is `Dead`, never "quiet, so probably fine"; not typing is
//! *not* a failure, because on this platform there is no honest way to tell the
//! two apart from the key stream alone.

#![deny(missing_docs)]

pub mod ibus;
mod keymap;
mod linux;
mod liveness;
mod plan;

pub use ibus::{ImeEngine, ImeHost, KeyEvent, COMPONENT_NAME, COMPONENT_XML, ENGINE_NAME};
pub use keymap::{code_for, us_symbol, Outcome, RawKey, Translator};
pub use liveness::{LinuxState, Liveness, REOPEN_DEGRADED_WINDOW_MS};
pub use plan::{
    plan, replay_stroke, strokes, Plan, PlanError, Stroke, MAX_DELETES, MAX_TEXT_BYTES,
};

#[cfg(target_os = "linux")]
pub use linux::LinuxInjector;

use gokeys_core::{AppId, Config};
use gokeys_platform::{Health, KeyProcessor, Permission, Stats, Transport, TransportError};

/// Which capture path the transport runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// `/dev/input` + `/dev/uinput`: works on X11 and Wayland, needs device
    /// access. The default, because it is the one path that runs on both.
    #[default]
    Evdev,
    /// An IBus/Fcitx5 engine: the correct input-method path on Wayland.
    /// Skeleton — see [`ibus`].
    Ibus,
}

impl Backend {
    /// Stable identifier for the UI and the log.
    pub fn code(self) -> &'static str {
        match self {
            Backend::Evdev => "evdev",
            Backend::Ibus => "ibus",
        }
    }
}

/// Why the IBus backend cannot start yet, phrased for the user, not the log.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const IBUS_NOT_WIRED: &str =
    "the IBus/Fcitx5 engine backend is a skeleton: its D-Bus server is not built yet, \
     so goKeys cannot register as an input method; use the evdev backend (input group) \
     or your desktop's own Vietnamese input method until it lands";

/// The Linux transport: evdev by default, IBus as the documented integrated
/// path.
///
/// Constructing one does not touch the OS; [`Transport::start`] does. On the
/// evdev backend, take [`LinuxTransport::injector`] and give it to the
/// processor: it writes to the same virtual keyboard the capture thread
/// forwards through.
#[derive(Debug, Default)]
pub struct LinuxTransport {
    backend: Backend,
    #[cfg(target_os = "linux")]
    capture: linux::Capture,
}

impl LinuxTransport {
    /// The evdev transport.
    pub fn new() -> Self {
        Self::default()
    }

    /// The transport for `backend`.
    pub fn with_backend(backend: Backend) -> Self {
        Self {
            backend,
            #[cfg(target_os = "linux")]
            capture: linux::Capture::new(),
        }
    }

    /// Which capture path this transport runs.
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// The Linux state right now, in this crate's own vocabulary.
    #[cfg(target_os = "linux")]
    pub fn state(&self) -> LinuxState {
        self.capture.state()
    }

    /// Off Linux there is no capture backend, so the transport is stopped.
    #[cfg(not(target_os = "linux"))]
    pub fn state(&self) -> LinuxState {
        LinuxState::Stopped
    }

    /// Devices currently open and grabbed.
    #[cfg(target_os = "linux")]
    pub fn devices(&self) -> usize {
        self.capture.devices()
    }

    /// Off Linux nothing is ever open.
    #[cfg(not(target_os = "linux"))]
    pub fn devices(&self) -> usize {
        0
    }

    /// Last key event, milliseconds since the transport started.
    #[cfg(target_os = "linux")]
    pub fn last_event_ms(&self) -> Option<u64> {
        self.capture.last_event_ms()
    }

    /// Off Linux no event was ever seen.
    #[cfg(not(target_os = "linux"))]
    pub fn last_event_ms(&self) -> Option<u64> {
        None
    }

    /// How many device reopens happened since start (hotplug, read errors).
    #[cfg(target_os = "linux")]
    pub fn reopens(&self) -> u32 {
        self.capture.reopens()
    }

    /// Off Linux there is nothing to reopen.
    #[cfg(not(target_os = "linux"))]
    pub fn reopens(&self) -> u32 {
        0
    }

    /// Why the virtual keyboard could not be created, if it could not: the
    /// answer to "the plan is refused, why?" on a machine without `/dev/uinput`
    /// access.
    #[cfg(target_os = "linux")]
    pub fn keyboard_error(&self) -> Option<&str> {
        self.capture.keyboard_error()
    }

    /// Off Linux no virtual keyboard was attempted.
    #[cfg(not(target_os = "linux"))]
    pub fn keyboard_error(&self) -> Option<&str> {
        None
    }

    /// The key the capture thread saw most recently.
    #[cfg(target_os = "linux")]
    pub fn last_key(&self) -> Option<gokeys_core::Key> {
        self.capture.last_key()
    }

    /// Off Linux no key was ever seen.
    #[cfg(not(target_os = "linux"))]
    pub fn last_key(&self) -> Option<gokeys_core::Key> {
        None
    }

    /// An injector writing to this transport's virtual keyboard.
    ///
    /// Construct it after `start` (or before — it attaches to the device when
    /// one exists) and hand it to the daemon's processor.
    #[cfg(target_os = "linux")]
    pub fn injector(&self) -> LinuxInjector {
        LinuxInjector::new(self.capture.keyboard())
    }
}

#[cfg(target_os = "linux")]
impl Drop for LinuxTransport {
    fn drop(&mut self) {
        self.capture.stop();
    }
}

impl Transport for LinuxTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        #[cfg(target_os = "linux")]
        {
            match self.backend {
                Backend::Evdev => self.capture.start(),
                Backend::Ibus => Err(TransportError::Os(IBUS_NOT_WIRED.to_owned())),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Err(TransportError::UnsupportedPlatform)
        }
    }

    fn install_processor(&mut self, processor: Box<dyn KeyProcessor>) {
        #[cfg(target_os = "linux")]
        self.capture.install_processor(processor);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = processor;
        }
    }

    fn stop(&mut self) {
        #[cfg(target_os = "linux")]
        self.capture.stop();
    }

    fn health(&self) -> Health {
        #[cfg(target_os = "linux")]
        {
            self.capture.health()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Health::Dead(gokeys_platform::Dead::NotRunning)
        }
    }

    fn permission(&self) -> Permission {
        #[cfg(target_os = "linux")]
        {
            self.capture.permission()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Permission::Missing
        }
    }

    fn set_config(&mut self, config: Config) {
        #[cfg(target_os = "linux")]
        self.capture.set_config(config);
        #[cfg(not(target_os = "linux"))]
        {
            let _ = config;
        }
    }

    fn stats(&self) -> Stats {
        #[cfg(target_os = "linux")]
        {
            self.capture.stats()
        }
        #[cfg(not(target_os = "linux"))]
        {
            Stats::default()
        }
    }

    fn foreground_app(&self) -> Option<AppId> {
        // Honest refusal: the evdev path reads the kernel's key stream, which
        // carries no focus information, and Wayland has no "frontmost window"
        // API at all. The IBus engine is told the client (`FocusIn`), which is
        // where smart switch gets its identity on this platform.
        None
    }
}

/// The number of `KEY_*` codes the capture thread tracks per physical key.
///
/// Exposed so a status snapshot can say "the kernel reported a code outside the
/// table", which is forwarded untouched.
pub const TRACKED_KEY_CODES: usize = keymap::KEY_TABLE;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_backend_is_evdev() {
        assert_eq!(LinuxTransport::new().backend(), Backend::Evdev);
        assert_eq!(Backend::default().code(), "evdev");
        assert_eq!(Backend::Ibus.code(), "ibus");
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn start_is_an_unsupported_platform_off_linux() {
        use gokeys_platform::Dead;

        let mut transport = LinuxTransport::new();
        assert_eq!(transport.start(), Err(TransportError::UnsupportedPlatform));
        assert_eq!(transport.health(), Health::Dead(Dead::NotRunning));
        assert_eq!(transport.permission(), Permission::Missing);
        assert_eq!(transport.state(), LinuxState::Stopped);
        assert_eq!(transport.devices(), 0);
        assert_eq!(transport.foreground_app(), None);
        transport.stop();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_ibus_backend_says_why_it_cannot_start() {
        let mut transport = LinuxTransport::with_backend(Backend::Ibus);
        match transport.start() {
            Err(TransportError::Os(message)) => assert!(message.contains("skeleton")),
            other => panic!("expected a documented refusal, got {other:?}"),
        }
    }
}
