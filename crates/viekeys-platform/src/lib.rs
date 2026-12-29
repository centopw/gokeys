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

#![deny(missing_docs)]

use serde::{Deserialize, Serialize};

pub use viekeys_core::{AppId, Encoding, Key, Language, Method};

/// The permission state of the input transport.
///
/// Ordered from unusable to fully usable by [`Permission::severity`] only; the
/// variants are not otherwise ranked.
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
    /// The transport disabled itself and was re-enabled within the last minute.
    ReArmedRecently,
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
    /// No key event arrived within the watchdog window.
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

/// One OS input transport: capture keys, apply edits, report health.
///
/// Implementations own a dedicated tap thread and its run loop (never the UI
/// thread), handle the out-of-band disable events, and re-arm rather than latch
/// (`docs/01-liveness.md` §6 rules 1-3).
pub trait Transport: Send {
    /// Start capturing. Must be idempotent: calling it on a running transport
    /// re-checks permission and re-arms instead of failing.
    fn start(&mut self) -> Result<(), TransportError>;

    /// Stop capturing and release the OS resources.
    fn stop(&mut self);

    /// Observed health right now, not a cached boolean.
    fn health(&self) -> Health;

    /// Current permission state.
    fn permission(&self) -> Permission;

    /// The frontmost application, when the platform can tell.
    fn foreground_app(&self) -> Option<AppId> {
        None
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
        assert!(!Health::Degraded(Degraded::ReArmedRecently).is_healthy());
        assert!(!Health::Dead(Dead::NoEvents).is_healthy());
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
