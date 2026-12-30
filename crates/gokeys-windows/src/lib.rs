//! Windows transport for goKeys: a low-level keyboard hook plus `SendInput`.
//!
//! # What ships and why
//!
//! `docs/03-platform-migration.md` §5.2 picks `WH_KEYBOARD_LL` first and this
//! crate ships it, because it is the only Windows capture path that can both
//! *see* a key and *suppress* it: Raw Input can observe but "cannot suppress
//! events", so it cannot be the transport for a method that rewrites the word
//! before the caret. It would only replace half of what the hook does. The
//! properly integrated alternative — a Text Services Framework engine — needs
//! COM registration and admin rights, and stays a documented later mode; this
//! crate keeps the seam for it ([`WindowsTransport`] is the injector-less
//! capture side only).
//!
//! * **Capture**: one dedicated thread (`gokeys-hook`) installs the hook, owns
//!   the message pump, and runs the watchdog. The hook procedure allocates
//!   nothing, never waits, and swallows a key only after the processor posted
//!   its replacement.
//! * **Injection**: [`WindowsInjector`] types the replacement with
//!   `KEYEVENTF_UNICODE`, one UTF-16 unit per event so a surrogate pair survives
//!   ([`text_units`]), deletes with `VK_BACK`, and stamps every event with a
//!   private marker so the hook never mistakes its own output for typing.
//! * **Liveness**: Windows removes a hook that misses its budget and offers no
//!   way to ask whether it is still there. [`Heartbeat`] proves it instead: a
//!   marked `VK_F24` probe while the hook is idle, a reinstall when the probe
//!   goes unanswered, and [`WindowsState`] — Running / Reinstalled / HookSilent /
//!   ElevatedTarget / NotPermitted / Stopped — mapped onto the platform
//!   [`gokeys_platform::Health`] the UI already renders.
//! * **Elevated targets**: a normal-integrity process cannot inject into an
//!   elevated window and Windows does not say so. [`foreground_reachable`] is
//!   checked on every watchdog tick and reported as
//!   `Degraded(PartialCapture)` — "the keys land, the Vietnamese does not" is a
//!   state, not a mystery ([`target_out_of_reach`]).
//!
//! # Not Windows
//!
//! The crate compiles on every host, because the workspace is built and linted
//! on macOS. Off Windows every OS path is `cfg`-ed out: [`Transport::start`]
//! returns [`TransportError::UnsupportedPlatform`], health is
//! `Dead(NotRunning)` and the mapping/planning/liveness code is still exercised
//! by `cargo test` on the host — that code is pure and is shared with the real
//! path, so the tests cover what ships.

#![deny(missing_docs)]

mod keymap;
mod liveness;
mod unicode;
mod win32;

pub use keymap::{translate, RawKey};
pub use liveness::{
    target_out_of_reach, Heartbeat, WindowsState, PROBE_INTERVAL_MS, PROBE_TIMEOUT_MS,
    REARM_WINDOW_MS,
};
pub use unicode::{
    plan, replay_virtual, text_units, Plan, PlanError, VirtualKey, MAX_DELETES, MAX_TEXT_BYTES,
};

#[cfg(windows)]
pub use win32::{hook::foreground_exe, inject::WindowsInjector};

use gokeys_core::{AppId, Config};
use gokeys_platform::{Health, KeyProcessor, Permission, Stats, Transport, TransportError};

/// The Windows transport: a low-level keyboard hook on its own thread.
///
/// Constructing one does not touch the OS; [`Transport::start`] does. Install
/// the processor with [`Transport::install_processor`] first — starting without
/// one captures nothing and counts every key as dropped.
#[derive(Debug, Default)]
pub struct WindowsTransport {
    #[cfg(windows)]
    hooks: win32::hook::Hooks,
}

impl WindowsTransport {
    /// A transport that has not started.
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            hooks: win32::hook::Hooks::new(),
        }
    }

    /// The Windows state right now, in this crate's own vocabulary.
    #[cfg(windows)]
    pub fn state(&self) -> WindowsState {
        self.hooks.state()
    }

    /// Off Windows there is no hook, so the transport is always stopped.
    #[cfg(not(windows))]
    pub fn state(&self) -> WindowsState {
        WindowsState::Stopped
    }

    /// Why the last `start` failed, for the log.
    #[cfg(windows)]
    pub fn last_error(&self) -> Option<&str> {
        self.hooks.last_error()
    }

    /// Off Windows nothing was ever attempted.
    #[cfg(not(windows))]
    pub fn last_error(&self) -> Option<&str> {
        None
    }

    /// The key the hook saw most recently, which the injector replays when an
    /// edit asks for it.
    #[cfg(windows)]
    pub fn last_key(&self) -> Option<gokeys_core::Key> {
        self.hooks.last_key()
    }

    /// Off Windows no key was ever seen.
    #[cfg(not(windows))]
    pub fn last_key(&self) -> Option<gokeys_core::Key> {
        None
    }
}

#[cfg(windows)]
impl Drop for WindowsTransport {
    fn drop(&mut self) {
        self.hooks.stop();
    }
}

impl Transport for WindowsTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        #[cfg(windows)]
        {
            self.hooks.start()
        }
        #[cfg(not(windows))]
        {
            Err(TransportError::UnsupportedPlatform)
        }
    }

    fn install_processor(&mut self, processor: Box<dyn KeyProcessor>) {
        #[cfg(windows)]
        self.hooks.install_processor(processor);
        #[cfg(not(windows))]
        {
            let _ = processor;
        }
    }

    fn stop(&mut self) {
        #[cfg(windows)]
        self.hooks.stop();
    }

    fn health(&self) -> Health {
        #[cfg(windows)]
        {
            self.hooks.health()
        }
        #[cfg(not(windows))]
        {
            Health::Dead(gokeys_platform::Dead::NotRunning)
        }
    }

    fn permission(&self) -> Permission {
        #[cfg(windows)]
        {
            self.hooks.permission()
        }
        #[cfg(not(windows))]
        {
            Permission::Missing
        }
    }

    fn set_config(&mut self, config: Config) {
        #[cfg(windows)]
        self.hooks.set_config(config);
        #[cfg(not(windows))]
        {
            let _ = config;
        }
    }

    fn stats(&self) -> Stats {
        #[cfg(windows)]
        {
            self.hooks.stats()
        }
        #[cfg(not(windows))]
        {
            Stats::default()
        }
    }

    fn foreground_app(&self) -> Option<AppId> {
        #[cfg(windows)]
        {
            self.hooks.foreground_app()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn request_permission(&mut self) -> Permission {
        // Windows asks the user for nothing: permission is "a hook exists in an
        // interactive session", which `start` establishes.
        self.permission()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn start_is_an_unsupported_platform_off_windows() {
        use gokeys_platform::Dead;

        let mut transport = WindowsTransport::new();
        assert_eq!(transport.start(), Err(TransportError::UnsupportedPlatform));
        assert_eq!(transport.health(), Health::Dead(Dead::NotRunning));
        assert_eq!(transport.permission(), Permission::Missing);
        assert_eq!(transport.state(), WindowsState::Stopped);
        assert_eq!(transport.foreground_app(), None);
        transport.stop();
    }

    #[test]
    fn a_transport_that_never_started_reports_nothing() {
        let transport = WindowsTransport::new();
        assert_eq!(transport.stats(), Stats::default());
        assert_eq!(transport.last_key(), None);
        assert_eq!(transport.last_error(), None);
    }
}
