//! Self-recovery from a stale Input Monitoring refusal.
//!
//! `IOHIDCheckAccess` answers per process: after the person removes the old
//! goKeys entry from Input Monitoring, a daemon that is already running keeps
//! hearing "denied" until its process ends. Every letter is still withheld from
//! the tap and every status read still says `Permission::Partial`, so typing
//! stays dead with the switch looking right.
//!
//! The cached answer cannot be repaired from inside, so while it says blocked a
//! *fresh* process is asked instead (`gokeysd --letters`): a process that has not
//! cached anything reads the current state. Only a blocked → not blocked answer
//! restarts the daemon, so one stale answer can cost at most one restart per
//! process. A loop *across* processes would need a daemon and its fresh helper to
//! disagree for ever; the daemon a recovery restart produced therefore runs no
//! watch at all ([`restart_suppresses`]), so one person's fix costs at most one
//! restart, and the next start (or the next fix) gets a fresh one.
//!
//! This module is the decision alone — no clock, no process, no OS call — so the
//! orderings that matter (an answer still in flight, a late answer after the
//! block cleared, a restart that failed) are tests with a fake fresh process.

use std::time::{Duration, Instant};

/// How often a fresh process is asked while this one still says blocked.
///
/// Short enough that the person removes the entry and types again inside about
/// five seconds, long enough that a blocked daemon is not starting processes
/// back to back all day.
pub const ASK_INTERVAL: Duration = Duration::from_secs(2);

/// How long a fresh process may take before its silence counts as no answer.
pub const FRESH_TIMEOUT: Duration = Duration::from_secs(2);

/// How old a recovery mark may be and still describe the start it announced.
///
/// The mark is written just before the restart and consumed by the next start.
/// The window only rejects one left behind by a crash between those two moments;
/// a real restart is milliseconds, not minutes.
pub const QUIET_AFTER_RESTART: Duration = Duration::from_secs(60);

/// Ask a fresh process whether Input Monitoring withholds letters from a tap.
pub trait FreshCheck: Send + Sync {
    /// `Some(true)` when the fresh process sees a refusal, `Some(false)` when
    /// letters reach the tap there, `None` when it gave no answer (it could not
    /// be started, it failed, or it ran past [`FRESH_TIMEOUT`]).
    fn letters_blocked(&self) -> Option<bool>;
}

/// What the supervisor does after one observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing now: no block, an ask is in flight, or the interval has not run.
    Idle,
    /// Ask a fresh process now, once, off the key path and off the main thread.
    Ask,
    /// The fresh process says letters flow again: restart this daemon.
    Restart,
}

/// When to ask a fresh process, and when to restart from its answer.
///
/// `Restart` is sticky: the daemon exits or is replaced once it is reached. A
/// restart that could not be made ends the recovery ([`Recovery::gave_up`])
/// rather than retrying: one person's entry removal is the trigger, and a
/// machine that keeps starting daemons from it is worse than one that stays
/// visibly `Partial` until the next launch.
#[derive(Debug, Default)]
pub struct Recovery {
    /// A fresh process was started and its answer has not been recorded yet.
    asking: bool,
    /// When the last ask was made, so the interval is measured from it.
    asked_at: Option<Instant>,
    /// The fresh process said letters flow: the next step is the restart.
    restart: bool,
    /// The restart failed, so nothing more is decided.
    given_up: bool,
}

impl Recovery {
    /// A recovery that has asked nothing and restarts nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Observe this process's cached answer: `blocked` is what its own
    /// `IOHIDCheckAccess` says.
    ///
    /// A `false` observation is the whole answer: nothing is asked and nothing
    /// is restarted when the process can already see the letters flow.
    pub fn tick(&mut self, blocked: bool, now: Instant) -> Step {
        if self.given_up {
            return Step::Idle;
        }
        if self.restart {
            return Step::Restart;
        }
        if !blocked {
            // The process's own answer came good; a fresh process has nothing
            // to add, and an ask still running is no longer wanted.
            self.asking = false;
            self.asked_at = None;
            return Step::Idle;
        }
        if self.asking {
            // One at a time: the previous answer is still owed.
            return Step::Idle;
        }
        let due = match self.asked_at {
            Some(at) => now.saturating_duration_since(at) >= ASK_INTERVAL,
            None => true,
        };
        if due {
            self.asking = true;
            self.asked_at = Some(now);
            Step::Ask
        } else {
            Step::Idle
        }
    }

    /// Record the answer to a [`Step::Ask`]. `None` is "no answer".
    ///
    /// An answer that arrives after [`Recovery::tick`] already retracted the
    /// ask (the process's block cleared meanwhile) is ignored: a restart is
    /// only ever decided from a fresh answer to a live blocked observation.
    pub fn settle(&mut self, answer: Option<bool>) -> Step {
        if self.given_up {
            return Step::Idle;
        }
        if !self.asking {
            return Step::Idle;
        }
        self.asking = false;
        if answer == Some(false) {
            self.restart = true;
            return Step::Restart;
        }
        Step::Idle
    }

    /// The restart could not be made: decide nothing more.
    pub fn gave_up(&mut self) {
        self.given_up = true;
        self.asking = false;
    }
}

/// Whether a start must skip the recovery because the recovery itself started it.
///
/// `mark` is the mark file's content: the epoch second the restart was recorded.
/// The daemon that follows a recovery restart must not restart itself again — a
/// daemon and its fresh helper disagreeing for ever is exactly what would loop.
/// One person's fix, one restart; the mark is consumed by that start, so the next
/// one is a normal start again.
pub fn restart_suppresses(mark: Option<&str>, now_seconds: u64) -> bool {
    let Some(then) = mark.and_then(|text| text.trim().parse::<u64>().ok()) else {
        return false;
    };
    now_seconds.saturating_sub(then) <= QUIET_AFTER_RESTART.as_secs()
}

/// Read a fresh process's `--letters` line: `blocked`, `not blocked`, or
/// nothing this daemon understands.
///
/// Strict on purpose: unknown output is no answer, not a guess, so a changed
/// helper cannot be mistaken for "the letters flow" and restart the daemon.
pub fn parse(text: &str) -> Option<bool> {
    match text.lines().map(str::trim).find(|line| !line.is_empty())? {
        "blocked" => Some(true),
        "not blocked" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// A fresh process that answers from a script and counts what it was asked.
    struct Fake {
        answers: Mutex<VecDeque<Option<bool>>>,
        asked: AtomicUsize,
    }

    impl Fake {
        fn new(answers: impl IntoIterator<Item = Option<bool>>) -> Self {
            Self {
                answers: Mutex::new(answers.into_iter().collect()),
                asked: AtomicUsize::new(0),
            }
        }

        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }
    }

    impl FreshCheck for Fake {
        fn letters_blocked(&self) -> Option<bool> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.answers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pop_front()
                .flatten()
        }
    }

    /// One turn of the loop `gokeysd` runs: ask, then record the answer.
    fn turn(recovery: &mut Recovery, check: &Fake, blocked: bool, now: Instant) -> Step {
        match recovery.tick(blocked, now) {
            Step::Ask => recovery.settle(check.letters_blocked()),
            step => step,
        }
    }

    #[test]
    fn a_blocked_process_asks_at_once_then_once_per_interval() {
        let start = Instant::now();
        let mut recovery = Recovery::new();
        assert_eq!(recovery.tick(true, start), Step::Ask);
        // The answer is still owed: a second ask would run two processes at one
        // time, which is what "one at a time" forbids.
        assert_eq!(
            recovery.tick(true, start + Duration::from_millis(10)),
            Step::Idle
        );
        assert_eq!(recovery.settle(Some(true)), Step::Idle);
        assert_eq!(
            recovery.tick(true, start + ASK_INTERVAL - Duration::from_millis(1)),
            Step::Idle
        );
        assert_eq!(recovery.tick(true, start + ASK_INTERVAL), Step::Ask);
    }

    #[test]
    fn only_a_fresh_answer_of_not_blocked_restarts() {
        let start = Instant::now();
        let mut recovery = Recovery::new();
        assert_eq!(recovery.tick(true, start), Step::Ask);
        assert_eq!(recovery.settle(Some(true)), Step::Idle);
        assert_eq!(recovery.tick(true, start + ASK_INTERVAL), Step::Ask);
        // A timed-out helper is no answer, never a reason to restart.
        assert_eq!(recovery.settle(None), Step::Idle);
        assert_eq!(recovery.tick(true, start + ASK_INTERVAL * 2), Step::Ask);
        assert_eq!(recovery.settle(Some(false)), Step::Restart);
        // Sticky: the decision is made once and does not flip back.
        assert_eq!(recovery.tick(true, start + ASK_INTERVAL * 3), Step::Restart);
        // No ask is owed any more, so a stray answer decides nothing.
        assert_eq!(recovery.settle(Some(true)), Step::Idle);
    }

    #[test]
    fn a_process_that_is_not_blocked_asks_nothing() {
        let start = Instant::now();
        let mut recovery = Recovery::new();
        for step in 0..10 {
            let now = start + ASK_INTERVAL * step;
            assert_eq!(recovery.tick(false, now), Step::Idle);
        }
        // An answer nobody asked for restarts nothing.
        assert_eq!(recovery.settle(Some(false)), Step::Idle);
        assert_eq!(recovery.tick(false, start + ASK_INTERVAL * 11), Step::Idle);
    }

    #[test]
    fn a_late_answer_after_the_block_cleared_restarts_nothing() {
        let start = Instant::now();
        let mut recovery = Recovery::new();
        assert_eq!(recovery.tick(true, start), Step::Ask);
        // The process's own answer came good before the helper answered: the
        // stale helper's "not blocked" no longer decides anything.
        assert_eq!(
            recovery.tick(false, start + Duration::from_millis(10)),
            Step::Idle
        );
        assert_eq!(recovery.settle(Some(false)), Step::Idle);
        assert_eq!(recovery.tick(false, start + ASK_INTERVAL), Step::Idle);
    }

    #[test]
    fn a_failed_restart_ends_the_recovery_instead_of_looping() {
        let start = Instant::now();
        let mut recovery = Recovery::new();
        assert_eq!(recovery.tick(true, start), Step::Ask);
        assert_eq!(recovery.settle(Some(false)), Step::Restart);
        recovery.gave_up();
        // Blocked, due, and still not asked or restarted again.
        assert_eq!(recovery.tick(true, start + ASK_INTERVAL * 5), Step::Idle);
        assert_eq!(recovery.settle(Some(false)), Step::Idle);
    }

    #[test]
    fn a_fake_fresh_process_drives_the_loop_to_a_restart_once() {
        let start = Instant::now();
        let check = Fake::new([Some(true), Some(true), Some(false)]);
        let mut recovery = Recovery::new();
        assert_eq!(turn(&mut recovery, &check, true, start), Step::Idle);
        assert_eq!(
            turn(&mut recovery, &check, true, start + ASK_INTERVAL),
            Step::Idle
        );
        assert_eq!(
            turn(&mut recovery, &check, true, start + ASK_INTERVAL * 2),
            Step::Restart
        );
        assert_eq!(
            turn(&mut recovery, &check, true, start + ASK_INTERVAL * 3),
            Step::Restart
        );
        assert_eq!(check.asked(), 3, "one fresh process per ask, never two");
    }

    #[test]
    fn a_start_the_recovery_made_is_quiet_within_the_minute() {
        let now = 1_800_000_000;
        assert!(!restart_suppresses(None, now));
        assert!(restart_suppresses(Some("1800000000\n"), now));
        assert!(restart_suppresses(Some("1799999995"), now));
        // At the edge, and one second past it.
        assert!(restart_suppresses(
            Some(&(now - QUIET_AFTER_RESTART.as_secs()).to_string()),
            now
        ));
        assert!(!restart_suppresses(
            Some(&(now - QUIET_AFTER_RESTART.as_secs() - 1).to_string()),
            now
        ));
        // Garbage is no mark; a mark from the future is this start (the clock
        // moved between the write and the read, and it must not silence the
        // recovery the restart was for).
        assert!(!restart_suppresses(Some("yesterday"), now));
        assert!(!restart_suppresses(Some(""), now));
        assert!(restart_suppresses(Some(&(now + 100).to_string()), now));
    }

    #[test]
    fn the_answer_line_is_read_strictly() {
        assert_eq!(parse("blocked\n"), Some(true));
        assert_eq!(parse("  not blocked  \n"), Some(false));
        assert_eq!(parse("\nblocked\n"), Some(true));
        assert_eq!(parse(""), None);
        assert_eq!(parse("granted"), None);
        assert_eq!(parse("not blocked yet"), None);
    }
}
