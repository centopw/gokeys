//! VieKeys platform seam: what every OS transport must provide, and what it
//! must be able to tell the UI.
//!
//! This crate has no OS code and no dependencies beyond the core types. Each
//! per-OS crate (`viekeys-macos`, `viekeys-windows`, `viekeys-linux`) implements
//! [`Transport`]; the daemon wires one transport to the engine; the UI only ever
//! sees [`Event`]s and [`Permission`] / [`Health`] values.
//!
//! Permission handling is not a boolean. On macOS 26 `AXIsProcessTrusted()`
//! no longer implies control over every app (scoped accessibility), a stale
//! code signature invalidates an existing grant, and a granted permission can be
//! revoked while the daemon is running. `docs/01-liveness.md` §6 requires the
//! app to keep a visible, actionable state instead of exiting or typing into the
//! void, which is what [`Permission`] encodes.
//!
//! # Health, as the brief names it
//!
//! The brief asks for eight distinguishable states. They map onto the tri-state
//! health model `docs/01-liveness.md` §6 rule 8 requires like this:
//!
//! | brief state | this crate |
//! |---|---|
//! | Running | [`Health::Healthy`] |
//! | TapDisabled | [`Health::Dead`] + [`Dead::TapDisabled`] |
//! | TapReinstalled | [`Health::Degraded`] + [`Degraded::TapReinstalled`] |
//! | PermissionMissing / Partial / Stale | [`Health::Dead`] + [`Dead::Permission`], and [`Transport::permission`] names which |
//! | Stopped | [`Health::Dead`] + [`Dead::NotRunning`] |
//!
//! The extra [`Permission`] values ([`Permission::Partial`],
//! [`Permission::StaleEntry`], [`Permission::RevokedWhileRunning`]) are what the
//! UI needs to say *which* grant is wrong; `Health` stays tri-state so the menu
//! bar has one icon and one accent.
//!
//! # The pieces
//!
//! * [`Transport`] captures keys and reports what it observes.
//! * [`KeyProcessor`] is what the transport hands each [`Key`] to; the daemon
//!   installs one that owns the engine.
//! * [`Injector`] applies an [`Edit`] to the focused field; kept separate so the
//!   IMK path and the CGEventTap path can coexist.
//! * [`watchdog`] is the re-arm state machine, [`permission::decide`] the
//!   permission state machine, [`Stats`] the observed health numbers and
//!   [`bus::EventBus`] the channel the UI subscribes to.
//!
//! None of these depend on an OS API, which is why the failure mode that killed
//! the old app is reproducible in `cargo test` with a fake tap.

#![deny(missing_docs)]

pub mod bus;
pub mod permission;
pub mod stats;
pub mod testing;
pub mod watchdog;

use serde::{Deserialize, Serialize};

pub use stats::Stats;
pub use viekeys_core::{AppId, Config, Edit, Encoding, Key, Language, Method};

/// The permission state of the input transport.
///
/// All values are usable or not by [`Permission::is_usable`]; they are not
/// otherwise ranked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// Not granted, and not requested yet this run: show the first-run flow.
    Missing,
    /// Accessibility granted, Input Monitoring (or the platform equivalent)
    /// granted, transport may start.
    Granted,
    /// Some of the required grants are in place, others are not: name the
    /// missing one instead of failing silently.
    Partial,
    /// A grant exists but belongs to a previous build: the code signature
    /// changed (app updated, re-signed, moved), so the system ignores the entry
    /// until the user removes and re-adds it.
    StaleEntry,
    /// Was granted, stopped being granted while the daemon was running: the
    /// transport must re-arm, never type into the void.
    RevokedWhileRunning,
}

impl Permission {
    /// True when the transport may capture and post keys now.
    pub fn is_usable(self) -> bool {
        matches!(self, Permission::Granted)
    }

    /// True when the user has to act before the daemon can work.
    pub fn needs_user_action(self) -> bool {
        matches!(
            self,
            Permission::Missing | Permission::Partial | Permission::StaleEntry
        )
    }

    /// Stable identifier for the UI (i18n key suffix and log field).
    pub fn code(self) -> &'static str {
        match self {
            Permission::Missing => "missing",
            Permission::Granted => "granted",
            Permission::Partial => "partial",
            Permission::StaleEntry => "stale-entry",
            Permission::RevokedWhileRunning => "revoked-while-running",
        }
    }
}

/// Transport health, tri-state, as `docs/01-liveness.md` §6 rule 8 requires.
///
/// Never a boolean set once at startup: "healthy" must be an observed property,
/// which is why the degraded and dead states carry the reason the UI shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Health {
    /// Events are being received and edits are being posted.
    Healthy,
    /// Working, but something is off: recently re-armed, over the latency
    /// budget, or the fallback path is in use.
    Degraded(Degraded),
    /// Not working: no transport, no events, or no permission.
    Dead(Dead),
}

/// Why the transport reports [`Health::Degraded`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Degraded {
    /// The tap was disabled and had to be re-enabled or recreated within the
    /// last minute. Healthy again, but on probation: the UI shows the recovery.
    TapReinstalled,
    /// A callback exceeded the 5 ms budget (`docs/01-liveness.md` §6 rule 6).
    LatencyBudgetExceeded,
    /// Edits are being applied, but the replacement path is partial.
    PartialCapture,
}

/// Why the transport reports [`Health::Dead`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Dead {
    /// The transport was never started, or was stopped.
    NotRunning,
    /// The tap exists in memory but the OS reports it disabled or its port
    /// invalid: the explicit "alive but deaf" state the old app never exposed.
    TapDisabled,
    /// No key event arrived within the watchdog window. Used only by transports
    /// that cannot ask the tap for its state; the macOS tap asks, so it reports
    /// [`Dead::TapDisabled`] instead of guessing from silence.
    NoEvents,
    /// The permission state prevents capture.
    Permission(Permission),
    /// The OS refused the transport (e.g. a secure input field owns the keyboard).
    PlatformRefused,
}

impl Health {
    /// True only for [`Health::Healthy`]; the daemon surfaces everything else.
    pub fn is_healthy(self) -> bool {
        matches!(self, Health::Healthy)
    }

    /// Stable identifier for the UI.
    pub fn code(self) -> &'static str {
        match self {
            Health::Healthy => "healthy",
            Health::Degraded(_) => "degraded",
            Health::Dead(_) => "dead",
        }
    }
}

/// What a transport did with one key it captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyOutcome {
    /// The key was swallowed and the edit applied.
    Handled,
    /// The key passed through untouched.
    PassedThrough,
    /// The edit could not be posted, so the original event was re-posted
    /// (`docs/01-liveness.md` §6 rule 7).
    PostedOriginal,
}

/// Something the daemon tells the UI (and keeps as its own state snapshot).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    /// Permission state changed; carries the new state.
    PermissionChanged(Permission),
    /// Health changed; carries the new state.
    HealthChanged(Health),
    /// Vietnamese/English mode changed.
    LanguageChanged(Language),
    /// Input method changed.
    MethodChanged(Method),
    /// Output encoding changed.
    EncodingChanged(Encoding),
    /// The frontmost application changed and smart switch may have applied a
    /// per-app preference.
    ForegroundAppChanged {
        /// The application the user switched to.
        app: AppId,
        /// Language applied for it, when smart switch remembered one.
        language: Option<Language>,
    },
    /// One keystroke went through the engine; for the live conversion trace.
    Keystroke {
        /// The key that arrived.
        key: Key,
        /// What the transport did with it.
        outcome: KeyOutcome,
    },
    /// The daemon is shutting down.
    Shutdown,
}

/// A transport failure that stops capture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportError {
    /// This build has no transport for the current OS.
    UnsupportedPlatform,
    /// Capture is not permitted; the UI must show the permission flow.
    Permission(Permission),
    /// The OS refused an API call. The string is for the log, not the UI.
    Os(String),
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransportError::UnsupportedPlatform => {
                f.write_str("no key transport for this platform")
            }
            TransportError::Permission(state) => {
                write!(f, "input permission {}", state.code())
            }
            TransportError::Os(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for TransportError {}

/// What the transport must do with the key it just captured.
///
/// Returned by [`KeyProcessor::process`]; the transport never swallows a key on
/// its own (`docs/01-liveness.md` §6 rule 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Disposition {
    /// The processor posted the replacement; swallow the original event.
    Consumed,
    /// Let the OS type the key untouched.
    PassThrough,
}

/// The daemon's hot path: one captured key in, one disposition out.
///
/// Implementations are installed with [`Transport::install_processor`] and run
/// on the tap thread, inside the tap callback. They must therefore be bounded:
/// pure engine work plus a fixed number of posted events, no blocking, no
/// unbound loops, no waiting on a lock a UI thread can hold
/// (`docs/01-liveness.md` §6 rules 1, 6, 14). A processor that cannot do the
/// work in time must return [`Disposition::PassThrough`] rather than delay the
/// callback.
pub trait KeyProcessor: Send {
    /// Handle one key press.
    fn process(&mut self, key: Key) -> Disposition;

    /// A permission observation from the transport, off the hot path.
    fn note_permission(&mut self, _permission: Permission) {}

    /// The frontmost application changed: the word in flight belongs to the
    /// window that lost focus, not to the one being typed into.
    fn note_foreground(&mut self) {}
}

/// Applies the engine's [`Edit`] to the focused field.
///
/// Kept out of the transport because the mechanism is a product decision: the
/// shipping app prefers a real input method (IMK) with this synthetic-event
/// injector as the "Global mode" fallback (`docs/03-platform-migration.md`
/// §5.1). Both implement this trait, so the daemon wires either without
/// touching the engine.
pub trait Injector: Send {
    /// Delete and insert per the edit. Returns whether the replacement reached
    /// the OS; `false` makes the transport let the original key through.
    fn apply(&mut self, edit: &Edit) -> bool;

    /// Type one key literally, for the engine's explicit replay.
    fn replay(&mut self, key: Key) -> bool;

    /// Apply host settings that change how text is posted (the step-by-step
    /// workaround, for example). Called off the hot path.
    fn set_config(&mut self, _config: &Config) {}
}

/// A processor that does nothing: every key passes through.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullProcessor;

impl KeyProcessor for NullProcessor {
    fn process(&mut self, _key: Key) -> Disposition {
        Disposition::PassThrough
    }
}

/// An injector that posts nothing; used by the settings UI and by tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullInjector;

impl Injector for NullInjector {
    fn apply(&mut self, _edit: &Edit) -> bool {
        false
    }

    fn replay(&mut self, _key: Key) -> bool {
        false
    }
}

/// One OS input transport: capture keys, apply edits, report health.
///
/// Implementations own a dedicated tap thread and its run loop (never the UI
/// thread), handle the out-of-band disable events, and re-arm rather than latch
/// (`docs/01-liveness.md` §6 rules 1-3).
pub trait Transport: Send {
    /// Start capturing. Must be idempotent: calling it on a running transport
    /// re-checks permission and re-arms instead of failing.
    fn start(&mut self) -> Result<(), TransportError>;

    /// Install the hot-path processor. Called once before [`Transport::start`];
    /// a transport that captures without one is a bug, so implementations must
    /// say so instead of swallowing keys.
    ///
    /// A default no-op keeps transports that do not capture (the settings UI's
    /// stand-in, the stubs for the OSes not yet implemented) honest.
    fn install_processor(&mut self, _processor: Box<dyn KeyProcessor>) {}

    /// Stop capturing and release the OS resources.
    fn stop(&mut self);

    /// Observed health right now, not a cached boolean.
    fn health(&self) -> Health;

    /// Current permission state.
    fn permission(&self) -> Permission;

    /// Push host settings that change capture or injection (for example the
    /// step-by-step injection workaround). Safe to call while running.
    fn set_config(&mut self, _config: Config) {}

    /// Observed counters. The default is "nothing happened", which is the truth
    /// for a transport that does not capture.
    fn stats(&self) -> Stats {
        Stats::default()
    }

    /// The frontmost application, when the platform can tell.
    fn foreground_app(&self) -> Option<AppId> {
        None
    }

    /// The last transport-level failure, for the status snapshot. `None` means
    /// every observed path is currently working.
    fn last_error(&self) -> Option<String> {
        None
    }

    /// Ask the OS for every grant this transport needs, showing the prompts.
    /// Returns the state right after asking.
    fn request_permission(&mut self) -> Permission {
        self.permission()
    }

    /// Forget the current grants so the user can grant everything again (the
    /// stale-TCC-entry recovery). Returns the state afterwards.
    fn reset_permission(&mut self) -> Result<Permission, TransportError> {
        Err(TransportError::UnsupportedPlatform)
    }
}

/// A transport that does nothing, for tests and for the settings UI.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullTransport;

impl Transport for NullTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        Ok(())
    }

    fn stop(&mut self) {}

    fn health(&self) -> Health {
        Health::Dead(Dead::NotRunning)
    }

    fn permission(&self) -> Permission {
        Permission::Missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_granted_is_usable() {
        assert!(Permission::Granted.is_usable());
        for other in [
            Permission::Missing,
            Permission::Partial,
            Permission::StaleEntry,
            Permission::RevokedWhileRunning,
        ] {
            assert!(!other.is_usable(), "{other:?} must not be usable");
        }
    }

    #[test]
    fn user_action_is_required_for_the_actionable_states() {
        assert!(Permission::Missing.needs_user_action());
        assert!(Permission::Partial.needs_user_action());
        assert!(Permission::StaleEntry.needs_user_action());
        assert!(!Permission::Granted.needs_user_action());
        // A revocation mid-run is a bug to log and re-arm, not a prompt.
        assert!(!Permission::RevokedWhileRunning.needs_user_action());
    }

    #[test]
    fn permission_codes_are_unique() {
        let codes = [
            Permission::Missing,
            Permission::Granted,
            Permission::Partial,
            Permission::StaleEntry,
            Permission::RevokedWhileRunning,
        ]
        .map(Permission::code);
        let mut sorted = codes.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), codes.len());
    }

    #[test]
    fn health_is_only_healthy_when_it_says_so() {
        assert!(Health::Healthy.is_healthy());
        assert!(!Health::Degraded(Degraded::TapReinstalled).is_healthy());
        assert!(!Health::Dead(Dead::NoEvents).is_healthy());
        assert!(!Health::Dead(Dead::TapDisabled).is_healthy());
        assert_eq!(Health::Dead(Dead::NoEvents).code(), "dead");
        assert_eq!(
            Health::Dead(Dead::Permission(Permission::RevokedWhileRunning)).code(),
            "dead"
        );
    }

    #[test]
    fn null_transport_never_claims_to_work() {
        let mut transport = NullTransport;
        assert_eq!(transport.start(), Ok(()));
        assert_eq!(transport.permission(), Permission::Missing);
        assert!(!transport.health().is_healthy());
        assert_eq!(transport.foreground_app(), None);
    }

    #[test]
    fn the_null_types_never_claim_to_do_anything() {
        let mut processor = NullProcessor;
        assert_eq!(
            processor.process(Key::new(viekeys_core::Code::Char('a'))),
            Disposition::PassThrough
        );
        let mut injector = NullInjector;
        assert!(!injector.apply(&Edit::PassThrough {
            ext: viekeys_core::Ext::None
        }));
        assert!(!injector.replay(Key::new(viekeys_core::Code::Char('a'))));
    }

    #[test]
    fn transport_errors_describe_themselves() {
        assert_eq!(
            TransportError::Permission(Permission::StaleEntry).to_string(),
            "input permission stale-entry"
        );
        assert_eq!(
            TransportError::UnsupportedPlatform.to_string(),
            "no key transport for this platform"
        );
    }
}
