//! macOS transport for goKeys: a session `CGEventTap` on its own thread with a
//! watchdog that cannot latch, plus the synthetic-event injector that stands in
//! for a real input method.
//!
//! The failure this crate exists to prevent (`docs/01-liveness.md`): the legacy
//! app installed a `CGEventTap`, never handled `kCGEventTapDisabledByTimeout`,
//! and had no watchdog. After one slow callback macOS disabled the tap; the
//! process stayed alive, the menu bar looked healthy, and every keystroke was
//! ignored until a restart. Here:
//!
//! * [`tap`] handles both out-of-band disable events and re-enables immediately;
//! * [`gokeys_platform::watchdog`] re-enables or recreates the tap on a one
//!   second timer with a capped backoff, and reports
//!   [`Health::Dead(Dead::TapDisabled)`](gokeys_platform::Dead::TapDisabled)
//!   whenever the OS says the tap is not enabled;
//! * [`permission`] distinguishes missing, partial, stale-entry and
//!   revoked-while-running, deep-links the System Settings pane, and offers the
//!   `tccutil reset` recovery;
//! * [`inject_cg`] posts the engine's edit and explains why the shipping app
//!   prefers an IMK input method, with this path as the global-mode fallback.
//!
//! What the OS needs from a human, once: Accessibility for `gokeysd` (or the app
//! bundle that hosts it), which gates the event tap and posting alike. Input
//! Monitoring is not a grant goKeys asks for: an *old* goKeys entry there (from a
//! build signed with another key) withholds every letter from the tap, so the
//! person removes it, and that refusal is the one state reported as `Partial`.
//! Without Accessibility [`Transport::start`] returns [`TransportError::Permission`]
//! and the daemon keeps serving status — it never exits and never types into the
//! void.
//!
//! See `README.md` for the exact commands, including the real-session check.

#![deny(missing_docs)]

pub mod inject;

#[cfg(target_os = "macos")]
mod events;
#[cfg(target_os = "macos")]
#[allow(missing_docs)]
pub mod ffi;
#[cfg(target_os = "macos")]
mod frontmost;
#[cfg(target_os = "macos")]
mod icon;
#[cfg(target_os = "macos")]
mod inject_cg;
#[cfg(target_os = "macos")]
pub mod menu;
#[cfg(target_os = "macos")]
pub mod openkey;
#[cfg(target_os = "macos")]
mod permission;
mod physical;
#[cfg(target_os = "macos")]
mod shared;
#[cfg(target_os = "macos")]
mod tap;

use gokeys_platform::{Dead, Health, Permission, Transport, TransportError};

#[cfg(target_os = "macos")]
use gokeys_core::{AppId, Config};
#[cfg(target_os = "macos")]
use gokeys_platform::stats::Stats;
#[cfg(target_os = "macos")]
use gokeys_platform::KeyProcessor;

#[cfg(target_os = "macos")]
pub use inject_cg::{CgEventInjector, Strategy, EVENT_MARKER};
/// Test-only: drive the real injector and the tap's panic guard with no window
/// server.
///
/// Not part of the crate's contract. `gokeys-daemon/tests/typing.rs` uses it to
/// type random keys through the real processor and read the field.
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub mod probe {
    pub use crate::inject_cg::{
        app_clusters_combining_marks, set_sink, typing, Posted, Sink, Typing,
    };
    pub use crate::tap::run_guarded;
}
#[cfg(target_os = "macos")]
pub use menu::{
    install as install_menu_bar, run_loop as run_menu_loop, switch_sound_name, Capture,
    MenuActions, MenuCommand, MenuState,
};
#[cfg(target_os = "macos")]
pub use permission::{
    accessibility_trusted, bundle_id, default_state_dir, open_url, post_event_access, secure_input,
    MacPermission, SettingsPane,
};

/// Install the main-thread session observers: sleep and wake, the displays,
/// screen lock and unlock, fast user switching, and the selected input source.
///
/// Call it from the **main thread**, once, after the app is up and before the
/// AppKit loop runs — `gokeysd` calls it from `Transport::start` already, so a
/// daemon that never calls it still gets the observers; calling it explicitly
/// only makes the thread unambiguous. Returns `false` when AppKit would not give
/// us the classes or a notification centre, in which case the tap keeps working
/// on the one-second watchdog alone (`docs/01-liveness.md` §6 rule 4).
#[cfg(target_os = "macos")]
pub fn install_system_observers() -> bool {
    events::install_observers()
}

/// Publish the current keyboard layout and input-source language.
///
/// Main thread only (Text Input Sources is not thread safe). The menu-bar tick
/// calls it once a second through the same path, so this is for a caller that
/// wants the first snapshot before the menu exists.
#[cfg(target_os = "macos")]
pub fn refresh_input_snapshot() {
    events::refresh_input();
}

/// The permission states `gokeysd --check` prints.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PermissionReport {
    /// The combined state the transport would act on.
    pub permission: Permission,
    /// `AXIsProcessTrusted()`.
    pub accessibility: bool,
    /// `CGPreflightPostEventAccess()`: posting the replacement text.
    pub post_events: bool,
    /// Input Monitoring holds a refusal, so no letter reaches the tap.
    pub letters_blocked: bool,
    /// A grant exists but belongs to another build of the binary.
    pub stale: bool,
}

#[cfg(target_os = "macos")]
impl PermissionReport {
    /// True when capture and injection can both work now.
    pub fn usable(self) -> bool {
        self.accessibility && self.post_events && !self.letters_blocked
    }
}

/// Probe permission without starting the tap (`gokeysd --check`).
///
/// Probing records a grant fingerprint when everything is usable, which is what
/// makes the next run able to say "stale entry" instead of "missing".
#[cfg(target_os = "macos")]
pub fn check_permissions() -> PermissionReport {
    let mut probe = MacPermission::new();
    let permission = probe.probe();
    let signals = probe.signals();
    PermissionReport {
        permission,
        accessibility: signals.accessibility,
        post_events: signals.post_events,
        letters_blocked: signals.letters_blocked,
        stale: matches!(permission, Permission::StaleEntry),
    }
}

#[cfg(target_os = "macos")]
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(target_os = "macos")]
use std::thread::JoinHandle;
#[cfg(target_os = "macos")]
use std::time::Duration;

/// How long `start` waits for the tap thread to report.
#[cfg(target_os = "macos")]
const START_TIMEOUT: Duration = Duration::from_millis(3_000);

#[cfg(target_os = "macos")]
struct Running {
    handle: JoinHandle<()>,
}

/// The macOS transport: a CGEventTap thread plus its watchdog and poller.
///
/// Constructing one does not touch the OS; [`Transport::start`] does.
#[cfg(target_os = "macos")]
pub struct MacTransport {
    permission: Arc<Mutex<MacPermission>>,
    processor: Option<Box<dyn KeyProcessor>>,
    shared: Option<Arc<shared::Shared>>,
    running: Option<Running>,
    last_permission: Permission,
    config: Option<Config>,
}

#[cfg(target_os = "macos")]
impl MacTransport {
    /// A transport that has not started and has not asked the OS anything.
    pub fn new() -> Self {
        Self::with_state_dir(permission::default_state_dir())
    }

    /// A transport whose permission state lives in `state_dir` (tests).
    pub fn with_state_dir(state_dir: std::path::PathBuf) -> Self {
        Self {
            permission: Arc::new(Mutex::new(MacPermission::with_state_dir(state_dir))),
            processor: None,
            shared: None,
            running: None,
            last_permission: Permission::Missing,
            config: None,
        }
    }

    /// The injector strategy the host settings select.
    pub fn config(&self) -> Option<&Config> {
        self.config.as_ref()
    }

    fn lock_permission(&self) -> MutexGuard<'_, MacPermission> {
        self.permission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn record_permission(&mut self, permission: Permission) {
        self.last_permission = permission;
        if let Some(shared) = &self.shared {
            shared.set_permission(permission);
            if !permission.is_usable() {
                shared.set_health(Health::Dead(Dead::Permission(permission)));
            }
        }
    }
}

#[cfg(target_os = "macos")]
impl Default for MacTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "macos")]
impl std::fmt::Debug for MacTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacTransport")
            .field("running", &self.running.is_some())
            .field("permission", &self.last_permission)
            .field("processor_installed", &self.processor.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(target_os = "macos")]
impl Transport for MacTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        if self.running.is_some() {
            let state = self.lock_permission().probe();
            self.record_permission(state);
            return if state.is_usable() {
                Ok(())
            } else {
                Err(TransportError::Permission(state))
            };
        }

        let Some(processor) = self.processor.take() else {
            return Err(TransportError::Os(
                "no key processor installed; refusing to capture keys with nowhere to put them"
                    .to_owned(),
            ));
        };

        // The session observers and the first layout snapshot live on the main
        // thread; `start` is called from the main thread on the daemon's
        // startup path, and the observers' delivery is on the posting (main)
        // thread either way. Idempotent, so a retry loop's worker call is free.
        let _ = events::install_observers();

        let state = self.lock_permission().probe();
        self.record_permission(state);
        let shared = shared::Shared::new();
        shared.set_permission(state);
        if let Some(config) = &self.config {
            shared.set_host_flags(config);
        }
        if !state.is_usable() {
            shared.set_health(Health::Dead(Dead::Permission(state)));
            self.shared = Some(shared);
            self.processor = Some(processor);
            return Err(TransportError::Permission(state));
        }
        self.shared = Some(Arc::clone(&shared));

        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let permission = Arc::clone(&self.permission);
        let handle = std::thread::Builder::new()
            .name("gokeys-tap".to_owned())
            .spawn(move || tap::run(shared, permission, processor, ready_tx))
            .map_err(|error| TransportError::Os(format!("cannot spawn the tap thread: {error}")))?;

        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => {
                self.running = Some(Running { handle });
                Ok(())
            }
            Ok(Err(error)) => {
                self.processor = None;
                Err(error)
            }
            Err(_) => Err(TransportError::Os(format!(
                "the tap thread did not report within {} ms",
                START_TIMEOUT.as_millis()
            ))),
        }
    }

    fn install_processor(&mut self, processor: Box<dyn KeyProcessor>) {
        if self.running.is_none() {
            self.processor = Some(processor);
        }
    }

    fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            if let Some(shared) = &self.shared {
                shared.set_health(Health::Dead(Dead::NotRunning));
            }
            return;
        };
        if let Some(shared) = &self.shared {
            shared.request_stop();
            let run_loop = shared.run_loop();
            if run_loop != 0 {
                unsafe {
                    ffi::CFRunLoopStop(run_loop as ffi::CFRunLoopRef);
                    ffi::CFRunLoopWakeUp(run_loop as ffi::CFRunLoopRef);
                }
            }
        }
        let _ = running.handle.join();
        if let Some(shared) = &self.shared {
            shared.set_health(Health::Dead(Dead::NotRunning));
        }
    }

    fn health(&self) -> Health {
        let Some(shared) = &self.shared else {
            return Health::Dead(Dead::NotRunning);
        };
        let permission = shared.permission();
        if !permission.is_usable() {
            return Health::Dead(Dead::Permission(permission));
        }
        shared.health()
    }

    fn permission(&self) -> Permission {
        match &self.shared {
            Some(shared) => shared.permission(),
            None => self.last_permission,
        }
    }

    fn set_config(&mut self, config: Config) {
        if let Some(shared) = &self.shared {
            // The callback reads these two as atomics; the rest of the settings
            // are the injector's business.
            shared.set_host_flags(&config);
        }
        self.config = Some(config);
    }

    fn stats(&self) -> Stats {
        match &self.shared {
            Some(shared) => shared.stats(),
            None => Stats::default(),
        }
    }

    fn foreground_app(&self) -> Option<AppId> {
        self.shared.as_ref().and_then(|shared| shared.foreground())
    }

    fn last_error(&self) -> Option<String> {
        self.shared.as_ref().and_then(|shared| shared.last_error())
    }

    fn request_permission(&mut self) -> Permission {
        let state = self.lock_permission().request();
        self.record_permission(state);
        state
    }

    fn rearm(&mut self) {
        // Only a message: the tap thread owns the tap, verifies it and decides
        // what to report (rule 8's Re-arm action must not lie either).
        if self.running.is_some() {
            events::doorbell().raise(events::SystemEvent::ManualRearm);
        }
    }

    fn reset_permission(&mut self) -> Result<Permission, TransportError> {
        self.lock_permission().reset().map_err(TransportError::Os)?;
        let state = self.lock_permission().request();
        self.record_permission(state);
        Ok(state)
    }
}

#[cfg(target_os = "macos")]
impl Drop for MacTransport {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The macOS transport on a platform that is not macOS (CI builds and the
/// workspace's cross-platform checks).
///
/// It exists so `gokeysd` compiles everywhere and reports honestly: there is no
/// tap to start, and the permission is missing because nothing was asked.
#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy, Debug, Default)]
pub struct MacTransport;

#[cfg(not(target_os = "macos"))]
impl Transport for MacTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        Err(TransportError::UnsupportedPlatform)
    }

    fn stop(&mut self) {}

    fn health(&self) -> Health {
        Health::Dead(Dead::NotRunning)
    }

    fn permission(&self) -> Permission {
        Permission::Missing
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// The menu's **Re-arm tap** must reach the tap thread: a re-arm that sends
    /// nothing was a green mutation in the verifier's #143 item 8.
    #[test]
    fn a_manual_rearm_reaches_the_tap_thread() {
        let _serial = events::serialise_global_doorbell();
        let mut transport = MacTransport::new();
        // A pretend tap thread: `rearm` only checks that one is running, and
        // this test is about the message, not about Core Graphics.
        let running = std::thread::spawn(|| {});
        transport.running = Some(Running { handle: running });

        let bell = events::doorbell();
        let _ = bell.drain();
        Transport::rearm(&mut transport);
        let messages = bell.drain();
        assert!(
            messages.iter().any(|message| matches!(
                message,
                events::Message::System(events::SystemEvent::ManualRearm)
            )),
            "the menu action must post a re-arm to the tap thread, got {messages:?}"
        );
    }
}
