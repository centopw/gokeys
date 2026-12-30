//! Observed transport statistics: the numbers the menu bar and the verifier
//! assert on.
//!
//! `docs/01-liveness.md` §6 rules 7 and 8 require that "healthy" be an observed
//! property. These counters are how it is observed: a monotonic last-event
//! timestamp, the callback latency, and the re-arm history. Every timestamp is
//! milliseconds since the transport started, so the values are comparable
//! without a wall clock and cannot go backwards when the system clock changes.

use serde::{Deserialize, Serialize};

/// Target p50 callback latency from `docs/01-liveness.md` §6 rule 6.
pub const LATENCY_TARGET_US: u32 = 200;

/// Hard latency budget from `docs/01-liveness.md` §6 rule 6: above this the
/// callback is over budget and the watchdog counts it.
pub const LATENCY_BUDGET_US: u32 = 5_000;

/// A transport's observed state. Default is "nothing has happened yet".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    /// Key events handed to the transport's processor.
    pub keys_seen: u64,
    /// Key events that passed through because the processor was busy.
    ///
    /// Never swallowed: a dropped event is a keystroke the OS types, which is
    /// why this is a counter and not a failure.
    pub dropped: u64,
    /// Duration of the most recent callback, microseconds.
    pub last_latency_us: u32,
    /// Worst callback duration since the transport started, microseconds.
    pub max_latency_us: u32,
    /// Callbacks that exceeded [`LATENCY_BUDGET_US`].
    pub over_budget: u64,
    /// Callbacks that panicked and were caught before the panic could unwind
    /// into the OS (which aborts the process). The key passed through and the
    /// word in flight was reset; this counter is how that stops being invisible.
    pub panics: u64,
    /// Last event this transport successfully received, milliseconds since it
    /// started. Monotonic: it never decreases, even if the clock jumps.
    pub last_event_ms: Option<u64>,
    /// Last time the tap had to be re-enabled or recreated.
    pub last_rearm_ms: Option<u64>,
    /// How many times the tap was re-enabled or recreated.
    pub rearm_count: u32,
    /// Tap generation: incremented every time the tap is recreated.
    pub tap_generation: u32,
    /// Whether the tap reported itself enabled at the last watchdog tick.
    pub tap_enabled: bool,
    /// Milliseconds since the transport started.
    pub uptime_ms: u64,
    /// Macros the engine expanded since the daemon started.
    ///
    /// Counted where the expansion really happens — when an `Edit::Macro` is
    /// applied to the field, not when a trigger is merely typed — so the number
    /// the window shows on Tổng quan is the number of rows a user would count.
    /// It holds no text, no file and no history.
    pub macros_expanded: u64,
    /// Vietnamese/English switches since the daemon started.
    ///
    /// Every way the language can change counts once: the toggle chord, a
    /// per-app restore on a switch of focus, the menu, the window and the CLI.
    /// Also just a number.
    pub language_switches: u64,
}

impl Stats {
    /// Record one received key event at `now_ms`.
    ///
    /// The timestamp is clamped to be non-decreasing, because a watchdog or a
    /// status reader must never see time run backwards.
    pub fn observe_event(&mut self, now_ms: u64) {
        self.keys_seen = self.keys_seen.saturating_add(1);
        self.last_event_ms = Some(match self.last_event_ms {
            Some(previous) => previous.max(now_ms),
            None => now_ms,
        });
    }

    /// Record one callback's latency in microseconds.
    pub fn observe_latency(&mut self, latency_us: u32) {
        self.last_latency_us = latency_us;
        self.max_latency_us = self.max_latency_us.max(latency_us);
        if latency_us > LATENCY_BUDGET_US {
            self.over_budget = self.over_budget.saturating_add(1);
        }
    }

    /// Record a re-arm (re-enable or recreation) at `now_ms`.
    pub fn observe_rearm(&mut self, now_ms: u64) {
        self.rearm_count = self.rearm_count.saturating_add(1);
        self.last_rearm_ms = Some(match self.last_rearm_ms {
            Some(previous) => previous.max(now_ms),
            None => now_ms,
        });
        self.tap_enabled = true;
    }

    /// Record a recreated tap.
    pub fn observe_recreate(&mut self, now_ms: u64) {
        self.observe_rearm(now_ms);
        self.tap_generation = self.tap_generation.saturating_add(1);
    }

    /// Record the tap's enabled state at a watchdog tick.
    pub fn observe_tap_state(&mut self, enabled: bool) {
        self.tap_enabled = enabled;
    }

    /// True when the latest callback stayed inside the hard budget.
    pub fn within_budget(&self) -> bool {
        self.last_latency_us <= LATENCY_BUDGET_US
    }

    /// True when the latest callback met the p50 target.
    pub fn within_target(&self) -> bool {
        self.last_latency_us <= LATENCY_TARGET_US
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_event_timestamp_only_advances() {
        let mut stats = Stats::default();
        assert_eq!(stats.last_event_ms, None);

        stats.observe_event(5);
        stats.observe_event(9);
        assert_eq!(stats.keys_seen, 2);
        assert_eq!(stats.last_event_ms, Some(9));

        // A timestamp from an earlier instant never rewinds the snapshot.
        stats.observe_event(3);
        assert_eq!(stats.last_event_ms, Some(9));
        assert_eq!(stats.keys_seen, 3);
    }

    #[test]
    fn rearm_history_advances_and_counts_generations() {
        let mut stats = Stats::default();
        stats.observe_rearm(10);
        stats.observe_rearm(30);
        assert_eq!(stats.rearm_count, 2);
        assert_eq!(stats.last_rearm_ms, Some(30));
        assert_eq!(stats.tap_generation, 0);

        stats.observe_recreate(40);
        assert_eq!(stats.rearm_count, 3);
        assert_eq!(stats.last_rearm_ms, Some(40));
        assert_eq!(stats.tap_generation, 1);
    }

    #[test]
    fn latency_tracks_the_worst_callback_and_the_budget() {
        let mut stats = Stats::default();
        stats.observe_latency(150);
        assert!(stats.within_target());
        stats.observe_latency(900);
        assert_eq!(stats.max_latency_us, 900);
        assert!(!stats.within_target());
        stats.observe_latency(6_001);
        assert_eq!(stats.over_budget, 1);
        assert!(!stats.within_budget());
    }
}
