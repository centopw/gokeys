//! The permission decision, separated from the OS calls that feed it.
//!
//! `docs/01-liveness.md` §6 rule 5 requires naming which grant is missing, and
//! §4.7 plus the scoped-accessibility change on macOS 26/27 make "granted" a
//! richer state than a boolean. The macOS crate collects [`Signals`] from
//! `AXIsProcessTrusted`, `CGPreflightPostEventAccess`, `IOHIDCheckAccess` and a
//! fingerprint of the running executable; [`decide`] is pure, so the state
//! machine that decides "stale entry, not granted" is testable on any host.
//!
//! Why a fingerprint: TCC stores the event-tap entry against the code
//! signature. After an update, re-sign or move, the switch in System Settings
//! still shows ON, the entry no longer matches this binary, and
//! `AXIsProcessTrusted()` stays false. A grant recorded for a different
//! fingerprint is exactly that state; a grant for the same fingerprint that
//! stopped being granted is a revocation.

use crate::Permission;

/// One grant as recorded when it was last observed usable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Fingerprint of the code that the grant was made for.
    pub fingerprint: String,
}

/// The raw observations the platform can make. No OS types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signals {
    /// `AXIsProcessTrusted()`: may this process drive other applications.
    pub accessibility: bool,
    /// `CGPreflightPostEventAccess()`: may this process post input events.
    pub post_events: bool,
    /// Input Monitoring (`IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)`)
    /// where the OS requires it for a listen-only view of the keyboard.
    pub input_monitoring: bool,
    /// The grant recorded the last time every permission was usable.
    pub prior_grant: Option<Grant>,
    /// Fingerprint of the currently running binary.
    pub current_fingerprint: String,
    /// Whether this process had every permission at some point in this run.
    pub was_granted_this_run: bool,
}

impl Signals {
    /// The number of distinct grants that are present.
    pub fn grants_present(&self) -> usize {
        usize::from(self.accessibility)
            + usize::from(self.post_events)
            + usize::from(self.input_monitoring)
    }

    /// True when every grant is present.
    pub fn all_present(&self) -> bool {
        self.accessibility && self.post_events && self.input_monitoring
    }

    /// True when the recorded grant was made for different code.
    pub fn fingerprint_changed(&self) -> bool {
        match &self.prior_grant {
            Some(grant) => grant.fingerprint != self.current_fingerprint,
            None => false,
        }
    }
}

/// Decide the permission state from the observations.
///
/// Order matters. Accessibility is the grant that gates the event tap, so its
/// absence is explained first: a changed fingerprint means the existing entry
/// belongs to someone else's build (stale), a same-fingerprint grant that
/// vanished while running was revoked, and anything else is a first run.
pub fn decide(signals: &Signals) -> Permission {
    if signals.all_present() {
        return Permission::Granted;
    }

    if signals.accessibility {
        // The tap may run; only injection or Input Monitoring is incomplete.
        return Permission::Partial;
    }

    if signals.fingerprint_changed() {
        return Permission::StaleEntry;
    }

    if signals.was_granted_this_run {
        return Permission::RevokedWhileRunning;
    }

    if signals.post_events || signals.input_monitoring {
        return Permission::Partial;
    }

    Permission::Missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signals() -> Signals {
        Signals {
            accessibility: false,
            post_events: false,
            input_monitoring: false,
            prior_grant: None,
            current_fingerprint: "abc".to_owned(),
            was_granted_this_run: false,
        }
    }

    #[test]
    fn every_grant_present_is_granted() {
        let signals = Signals {
            accessibility: true,
            post_events: true,
            input_monitoring: true,
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::Granted);
    }

    #[test]
    fn one_grant_missing_is_partial_not_granted() {
        let signals = Signals {
            accessibility: true,
            post_events: true,
            input_monitoring: false,
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::Partial);
    }

    #[test]
    fn first_run_is_missing() {
        assert_eq!(decide(&signals()), Permission::Missing);
    }

    #[test]
    fn a_grant_for_another_build_is_stale_not_granted() {
        let signals = Signals {
            prior_grant: Some(Grant {
                fingerprint: "old-build".to_owned(),
            }),
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::StaleEntry);
    }

    #[test]
    fn revoked_while_running_is_named_as_such() {
        let signals = Signals {
            prior_grant: Some(Grant {
                fingerprint: "abc".to_owned(),
            }),
            was_granted_this_run: true,
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::RevokedWhileRunning);
    }

    #[test]
    fn a_restart_after_revocation_asks_again() {
        let signals = Signals {
            prior_grant: Some(Grant {
                fingerprint: "abc".to_owned(),
            }),
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::Missing);
    }

    #[test]
    fn input_monitoring_without_accessibility_is_partial() {
        let signals = Signals {
            input_monitoring: true,
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::Partial);
    }
}
