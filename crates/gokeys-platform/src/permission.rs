//! The permission decision, separated from the OS calls that feed it.
//!
//! `docs/01-liveness.md` §6 rule 5 requires naming which grant is missing, and
//! §4.7 plus the scoped-accessibility change on macOS 26/27 make "granted" a
//! richer state than a boolean. The macOS crate collects [`Signals`] from
//! `AXIsProcessTrusted`, `CGPreflightPostEventAccess` and a
//! fingerprint of the running executable; [`decide`] is pure, so the state
//! machine that decides "stale entry, not granted" is testable on any host.
//!
//! Input Monitoring is not asked for: a modifying tap is gated by Accessibility.
//! But an entry macOS counts as a refusal still withholds every letter from that
//! tap, while clicks and modifiers keep arriving, so it looks healthy and types
//! nothing. An entry left by a build with another signing key is such a refusal
//! even though its switch shows ON.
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
    /// Input Monitoring holds a refusal for this app
    /// (`IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)` says denied, not unknown).
    pub letters_blocked: bool,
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
        usize::from(self.accessibility) + usize::from(self.post_events)
    }

    /// True when every grant is present.
    pub fn all_present(&self) -> bool {
        self.accessibility && self.post_events && !self.letters_blocked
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
///
/// With Accessibility in place, a refused posting is `Missing` too (it is the
/// same entry in the same pane), so `Partial` means exactly one thing: an old
/// goKeys entry in Input Monitoring is withholding the letters. A state that
/// means two things cannot give the person one action.
pub fn decide(signals: &Signals) -> Permission {
    if signals.all_present() {
        return Permission::Granted;
    }

    if !signals.accessibility {
        if signals.fingerprint_changed() {
            return Permission::StaleEntry;
        }

        if signals.was_granted_this_run {
            return Permission::RevokedWhileRunning;
        }

        return Permission::Missing;
    }

    if !signals.post_events {
        // The tap may run, but the edit cannot be posted: the Accessibility
        // entry is there and its posting half is not, and that is the pane the
        // person has to open — the same `Missing` as an absent grant.
        return Permission::Missing;
    }

    // Accessibility and posting are both in place, so `all_present` was false
    // for one reason only.
    Permission::Partial
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signals() -> Signals {
        Signals {
            accessibility: false,
            post_events: false,
            letters_blocked: false,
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
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::Granted);
    }

    #[test]
    fn posting_refused_is_missing_not_partial() {
        // `Partial` gives the person one instruction — remove the old Input
        // Monitoring entry. Refused posting lives in Accessibility, so it must
        // not wear that instruction, even when the letters are blocked as well.
        let no_posting = Signals {
            accessibility: true,
            post_events: false,
            ..signals()
        };
        assert_eq!(decide(&no_posting), Permission::Missing);
        let both = Signals {
            accessibility: true,
            post_events: false,
            letters_blocked: true,
            ..signals()
        };
        assert_eq!(decide(&both), Permission::Missing);
    }

    #[test]
    fn partial_is_only_a_blocked_letter_stream() {
        // The state gives the person exactly one instruction — remove the old
        // Input Monitoring entry — so no other combination may produce it.
        for accessibility in [false, true] {
            for post_events in [false, true] {
                for letters_blocked in [false, true] {
                    let signals = Signals {
                        accessibility,
                        post_events,
                        letters_blocked,
                        ..signals()
                    };
                    assert_eq!(
                        decide(&signals) == Permission::Partial,
                        accessibility && post_events && letters_blocked,
                        "accessibility {accessibility}, posting {post_events}, letters blocked {letters_blocked}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_refused_input_monitoring_entry_is_not_granted() {
        let signals = Signals {
            accessibility: true,
            post_events: true,
            letters_blocked: true,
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
    fn posting_without_accessibility_still_asks_for_accessibility() {
        let signals = Signals {
            post_events: true,
            ..signals()
        };
        assert_eq!(decide(&signals), Permission::Missing);
    }
}
