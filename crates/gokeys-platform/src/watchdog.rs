//! Watchdog and re-arm policy for a platform key tap.
//!
//! This is the fix for the failure that defines the project: the legacy app
//! installed a `CGEventTap` and never handled `kCGEventTapDisabledByTimeout`,
//! so a slow callback left the process alive, the menu bar healthy, and every
//! keystroke ignored until a restart. "The tap handle exists" and "the tap is
//! enabled" are separate states (`docs/01-liveness.md` §6 rule 3), so the
//! watchdog is a state machine over a [`TapControl`], not a flag.
//!
//! Everything here takes `now_ms` as a parameter and never sleeps: the tap
//! thread supplies a monotonic clock, tests supply a number. That is what makes
//! "the watchdog re-arms a disabled tap, the backoff grows and caps" provable
//! without an accessibility grant.

use crate::{Dead, Degraded, Health};

/// How often the watchdog checks the tap, from `docs/01-liveness.md` §6 rule 3.
pub const WATCHDOG_INTERVAL_MS: u64 = 1_000;

/// How long after a re-arm the transport reports `Degraded` instead of
/// `Healthy`: peer-visible proof that recovery happened recently.
pub const REARM_DEGRADED_WINDOW_MS: u64 = 60_000;

/// Exponential re-arm backoff.
///
/// The delay is `base_ms * 2^attempt`, clamped to `max_ms`. Attempts past
/// `max_attempts` keep retrying at the cap rather than giving up: a latched
/// "gave up" state is the bug this project exists to remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backoff {
    base_ms: u64,
    max_ms: u64,
    max_attempts: u32,
}

/// 100 ms doubling to 2 s, capped after five attempts.
///
/// The cap value is the brief's measured restart delay ceiling; the base is
/// short enough that a transient disable is invisible to the user.
pub const DEFAULT_BACKOFF: Backoff = Backoff {
    base_ms: 100,
    max_ms: 2_000,
    max_attempts: 5,
};

impl Backoff {
    /// Build a policy. Base must be non-zero and `max_ms >= base_ms`.
    pub const fn new(base_ms: u64, max_ms: u64, max_attempts: u32) -> Self {
        Self {
            base_ms,
            max_ms,
            max_attempts,
        }
    }

    /// Delay before the given zero-based attempt.
    pub fn delay_ms(&self, attempt: u32) -> u64 {
        let shift = attempt.min(16);
        let factor = 1u64.checked_shl(shift).unwrap_or(u64::MAX);
        self.base_ms.saturating_mul(factor).min(self.max_ms)
    }

    /// True once attempts have reached the cap: the delay stops growing.
    pub fn is_capped(&self, attempt: u32) -> bool {
        attempt >= self.max_attempts || self.delay_ms(attempt) >= self.max_ms
    }

    /// Attempts before the delay stops growing.
    pub fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    /// Largest delay this policy can return.
    pub fn max_delay_ms(&self) -> u64 {
        self.max_ms
    }
}

/// The operations a watchdog needs from a platform tap.
///
/// Implemented by the real CGEventTap handle and by the test double, so the
/// same state machine drives both.
pub trait TapControl {
    /// Whether the OS handle is still alive (a mach port can die on wake).
    fn is_valid(&self) -> bool;

    /// Whether the tap is currently enabled, asked of the OS, not remembered.
    fn is_enabled(&self) -> bool;

    /// Try to re-enable. Returns whether the call succeeded; callers verify with
    /// [`TapControl::is_enabled`] because the OS can refuse silently.
    fn enable(&mut self) -> bool;

    /// Create a replacement tap. Returns whether a usable tap now exists.
    fn recreate(&mut self) -> bool;
}

/// What one [`Watchdog::tick`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReArm {
    /// The tap is enabled; nothing to do.
    Healthy,
    /// The tap was disabled and `CGEventTapEnable` revived it.
    ReEnabled,
    /// The tap had to be recreated; `generation` is the new tap's generation.
    Recreated {
        /// New generation, starting at 1 for the first replacement.
        generation: u32,
    },
    /// The tap is down and the backoff window has not elapsed.
    Wait {
        /// Milliseconds until the next recreation attempt.
        retry_in_ms: u64,
    },
    /// The tap is down; `retry_in_ms` says when the next attempt is allowed.
    Failed {
        /// Zero-based recreation attempt.
        attempt: u32,
        /// Delay that was scheduled; `0` before the recreate phase started.
        retry_in_ms: u64,
    },
}

/// The watchdog state machine.
#[derive(Clone, Debug)]
pub struct Watchdog {
    backoff: Backoff,
    failures: u32,
    generation: u32,
    next_try_ms: Option<u64>,
    rearmed_at_ms: Option<u64>,
    disable_events: u32,
}

impl Watchdog {
    /// A watchdog that has not seen a failure yet.
    pub const fn new(backoff: Backoff) -> Self {
        Self {
            backoff,
            failures: 0,
            generation: 0,
            next_try_ms: None,
            rearmed_at_ms: None,
            disable_events: 0,
        }
    }

    /// One watchdog tick. Never sleeps and never latches.
    ///
    /// The tap is re-enabled first because that is cheap and usually enough;
    /// only after two failed enables is it recreated, and then only when the
    /// backoff window has elapsed.
    pub fn tick(&mut self, tap: &mut impl TapControl, now_ms: u64) -> ReArm {
        if tap.is_valid() && tap.is_enabled() {
            self.failures = 0;
            self.next_try_ms = None;
            return ReArm::Healthy;
        }

        if !tap.is_valid() {
            // The mach port died (sleep/wake, session switch): `enable` cannot
            // revive it, so go straight to recreation instead of retrying an
            // enable that cannot work.
            self.failures = self.failures.saturating_add(2);
            return self.recreate_step(tap, now_ms);
        }

        if tap.enable() && tap.is_enabled() {
            self.failures = 0;
            self.next_try_ms = None;
            self.rearmed_at_ms = Some(now_ms);
            return ReArm::ReEnabled;
        }

        self.failures = self.failures.saturating_add(1);
        if self.failures < 2 {
            return ReArm::Failed {
                attempt: self.failures,
                retry_in_ms: 0,
            };
        }
        self.recreate_step(tap, now_ms)
    }

    /// Recreate the tap, honouring the backoff window.
    fn recreate_step(&mut self, tap: &mut impl TapControl, now_ms: u64) -> ReArm {
        let attempt = self.failures.saturating_sub(2);
        if let Some(at) = self.next_try_ms {
            if now_ms < at {
                return ReArm::Wait {
                    retry_in_ms: at - now_ms,
                };
            }
        }

        if tap.recreate() && tap.is_valid() && tap.is_enabled() {
            self.generation = self.generation.saturating_add(1);
            self.failures = 0;
            self.next_try_ms = None;
            self.rearmed_at_ms = Some(now_ms);
            return ReArm::Recreated {
                generation: self.generation,
            };
        }

        let delay = self.backoff.delay_ms(attempt);
        self.next_try_ms = Some(now_ms.saturating_add(delay));
        ReArm::Failed {
            attempt,
            retry_in_ms: delay,
        }
    }

    /// The tap callback saw an out-of-band disable event; record it.
    ///
    /// The callback itself re-enables immediately (rule 2); this is the counter
    /// the status surface shows, so a tap that is being disabled repeatedly is
    /// visible instead of silent.
    pub fn note_disable_event(&mut self) {
        self.disable_events = self.disable_events.saturating_add(1);
        self.rearmed_at_ms = None;
    }

    /// Out-of-band disable events observed since start.
    pub fn disable_events(&self) -> u32 {
        self.disable_events
    }

    /// Tap generation: increments on each recreation.
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Consecutive failed re-arm attempts, reset by any working tap.
    pub fn consecutive_failures(&self) -> u32 {
        self.failures
    }

    /// The tap's observed health.
    ///
    /// A disabled or invalid tap is `Dead(TapDisabled)`, never "quiet": the tap
    /// answers for itself, which is the property that kills the old app's
    /// invisible failure. Recent recovery is `Degraded(TapReinstalled)`.
    pub fn health(&self, tap: &impl TapControl, now_ms: u64) -> Health {
        if !tap.is_valid() || !tap.is_enabled() {
            return Health::Dead(Dead::TapDisabled);
        }
        match self.rearmed_at_ms {
            Some(at) if now_ms.saturating_sub(at) < REARM_DEGRADED_WINDOW_MS => {
                Health::Degraded(Degraded::TapReinstalled)
            }
            _ => Health::Healthy,
        }
    }
}

impl Default for Watchdog {
    fn default() -> Self {
        Self::new(DEFAULT_BACKOFF)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::FakeTap;

    #[test]
    fn backoff_grows_then_caps() {
        let backoff = DEFAULT_BACKOFF;
        let delays: Vec<u64> = (0..8).map(|attempt| backoff.delay_ms(attempt)).collect();
        assert_eq!(delays[0], 100);
        assert_eq!(delays[1], 200);
        assert_eq!(delays[2], 400);
        assert!(delays.windows(2).take(4).all(|pair| pair[1] > pair[0]));
        assert_eq!(*delays.last().expect("non-empty"), 2_000);
        assert!(backoff.is_capped(5));
        assert!(!backoff.is_capped(4));
    }

    #[test]
    fn watchdog_re_enables_a_disabled_tap_on_the_first_tick() {
        let mut tap = FakeTap::disabled();
        let mut watchdog = Watchdog::default();

        assert_eq!(watchdog.tick(&mut tap, 0), ReArm::ReEnabled);
        assert!(tap.is_enabled());
        assert_eq!(watchdog.tick(&mut tap, 1_000), ReArm::Healthy);
        assert_eq!(watchdog.disable_events(), 0);
        assert_eq!(
            watchdog.health(&tap, 1_000),
            Health::Degraded(Degraded::TapReinstalled)
        );
    }

    #[test]
    fn a_tap_that_refuses_recovery_is_recreated_after_two_failed_enables() {
        let mut tap = FakeTap::disabled();
        tap.refuse_enable();
        let mut watchdog = Watchdog::default();

        // First failure only tries to enable.
        assert_eq!(
            watchdog.tick(&mut tap, 0),
            ReArm::Failed {
                attempt: 1,
                retry_in_ms: 0
            }
        );
        assert_eq!(tap.recreations(), 0);

        // Second failure escalates to recreation, which succeeds here.
        assert_eq!(
            watchdog.tick(&mut tap, 0),
            ReArm::Recreated { generation: 1 }
        );
        assert_eq!(tap.recreations(), 1);
        assert!(tap.is_enabled());
        assert_eq!(watchdog.consecutive_failures(), 0);
    }

    #[test]
    fn backoff_waits_between_recreate_attempts_and_grows() {
        let mut tap = FakeTap::disabled();
        tap.refuse_enable();
        tap.refuse_recreate();
        let mut watchdog = Watchdog::default();

        assert_eq!(
            watchdog.tick(&mut tap, 0),
            ReArm::Failed {
                attempt: 1,
                retry_in_ms: 0
            }
        );

        let mut now = 0;
        let mut delays = Vec::new();
        while delays.len() < 8 {
            match watchdog.tick(&mut tap, now) {
                ReArm::Failed { retry_in_ms, .. } => {
                    delays.push(retry_in_ms);
                    now += retry_in_ms;
                    // A disabled tap is not allowed to look healthy.
                    assert_eq!(watchdog.health(&tap, now), Health::Dead(Dead::TapDisabled));
                }
                other => panic!("unexpected {other:?}"),
            }
        }

        assert!(
            delays.windows(2).take(5).all(|pair| pair[0] < pair[1]),
            "delays must grow: {delays:?}"
        );
        assert_eq!(
            *delays.last().expect("delays recorded"),
            DEFAULT_BACKOFF.max_delay_ms()
        );
    }

    #[test]
    fn the_backoff_window_holds_off_a_hot_loop() {
        let mut tap = FakeTap::disabled();
        tap.refuse_enable();
        tap.refuse_recreate();
        let mut watchdog = Watchdog::default();

        let _ = watchdog.tick(&mut tap, 0);
        assert_eq!(
            watchdog.tick(&mut tap, 0),
            ReArm::Failed {
                attempt: 0,
                retry_in_ms: 100
            }
        );
        assert_eq!(watchdog.tick(&mut tap, 50), ReArm::Wait { retry_in_ms: 50 });
    }

    #[test]
    fn recreation_recovers_capture_and_reports_the_new_generation() {
        let mut tap = FakeTap::disabled();
        tap.refuse_enable();
        let mut watchdog = Watchdog::default();

        let _ = watchdog.tick(&mut tap, 0);
        assert_eq!(
            watchdog.tick(&mut tap, 0),
            ReArm::Recreated { generation: 1 }
        );
        assert_eq!(watchdog.generation(), 1);
        assert_eq!(
            watchdog.health(&tap, 1_000),
            Health::Degraded(Degraded::TapReinstalled)
        );
        assert_eq!(watchdog.health(&tap, 61_000), Health::Healthy);
    }
}
