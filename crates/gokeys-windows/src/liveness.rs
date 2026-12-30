//! The Windows liveness proof.
//!
//! Microsoft documents the failure exactly (`docs/03-platform-migration.md`
//! §5.2): "on Windows 7 and later, the hook is silently removed without being
//! called. **There is no way for the application to know whether the hook is
//! removed.**" That is the Windows shape of the macOS "tap disabled" bug, and
//! the only honest answer is a probe: send one marked, harmless key through
//! `SendInput` while the hook is idle, and see whether the hook delivers it.
//!
//! * The probe is `VK_F24` tagged with the transport's private `dwExtraInfo`
//!   marker, so a live hook recognises it, counts it and swallows it; no
//!   application sees a keystroke.
//! * If it does not come back inside [`PROBE_TIMEOUT_MS`], the hook is treated
//!   as removed: it is reinstalled immediately, because reinstalling is cheap
//!   and the hook is the transport.
//! * A key the user typed is proof too, which is why probes only run while the
//!   hook has been idle for [`PROBE_INTERVAL_MS`] — a user typing is never
//!   delayed by a probe.
//!
//! The state machine is pure: it takes timestamps and verdicts, so the
//! transitions are asserted in `cargo test` on any OS.

use gokeys_platform::{Dead, Degraded, Health, Permission};

/// How long the hook must be idle before a liveness probe is sent.
pub const PROBE_INTERVAL_MS: u64 = 2_000;

/// How long a probe may take to come back before the hook is declared removed.
pub const PROBE_TIMEOUT_MS: u64 = 500;

/// Window after a reinstall during which health stays `Degraded` instead of
/// `Healthy`, matching [`gokeys_platform::watchdog::REARM_DEGRADED_WINDOW_MS`].
pub const REARM_WINDOW_MS: u64 = 60_000;

/// The Windows transport's own states, each mapped onto a platform [`Health`].
///
/// `Running` / `HookSilent` / `NotPermitted` / `Stopped` are the Windows
/// equivalents of Running / TapDisabled / PermissionMissing / Stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowsState {
    /// The hook is installed, a probe or a keystroke came back recently.
    Running,
    /// The hook was reinstalled inside [`REARM_WINDOW_MS`]: working, on
    /// probation.
    Reinstalled,
    /// Probes stop coming back and reinstalling the hook failed: the process is
    /// alive and deaf, which is the bug this project exists to make visible.
    HookSilent,
    /// The foreground window belongs to a more privileged process, so
    /// `SendInput` cannot reach it and the replacement text will not land.
    ElevatedTarget,
    /// There is no usable interactive session to hook.
    NotPermitted,
    /// Never started, or stopped.
    Stopped,
}

impl WindowsState {
    /// The platform health this state reports.
    pub fn health(self) -> Health {
        match self {
            WindowsState::Running => Health::Healthy,
            WindowsState::Reinstalled => Health::Degraded(Degraded::TapReinstalled),
            WindowsState::ElevatedTarget => Health::Degraded(Degraded::PartialCapture),
            WindowsState::HookSilent => Health::Dead(Dead::TapDisabled),
            WindowsState::NotPermitted => Health::Dead(Dead::Permission(Permission::Missing)),
            WindowsState::Stopped => Health::Dead(Dead::NotRunning),
        }
    }

    /// Stable identifier for the UI and the log.
    pub fn code(self) -> &'static str {
        match self {
            WindowsState::Running => "running",
            WindowsState::Reinstalled => "reinstalled",
            WindowsState::HookSilent => "hook-silent",
            WindowsState::ElevatedTarget => "elevated-target",
            WindowsState::NotPermitted => "not-permitted",
            WindowsState::Stopped => "stopped",
        }
    }
}

/// Whether a foreground window is out of this transport's reach.
///
/// Windows blocks injection from a lower to a higher integrity level and does
/// not report it (`docs/03-platform-migration.md` §5.2): the raw keys land, the
/// replacement text never does. `None` means "could not ask" — a protected
/// process — and is not treated as blocked, because crying wolf is worse than
/// staying quiet about a target we cannot inspect.
pub fn target_out_of_reach(own_elevated: Option<bool>, target_elevated: Option<bool>) -> bool {
    matches!((own_elevated, target_elevated), (Some(false), Some(true)))
}

/// Observed liveness of the hook. Times are milliseconds since the transport
/// started, so no wall clock is involved.
#[derive(Clone, Debug, Default)]
pub struct Heartbeat {
    running: bool,
    permitted: bool,
    alive: bool,
    generation: u32,
    started_ms: u64,
    last_event_ms: Option<u64>,
    last_reinstall_ms: Option<u64>,
    probe_sent_ms: Option<u64>,
    unanswered_probes: u32,
    reinstalls: u32,
    elevated_target: bool,
}

impl Heartbeat {
    /// A heartbeat that has not started.
    pub fn new() -> Self {
        Self::default()
    }

    /// The hook is installed and the transport is running.
    pub fn start(&mut self, now_ms: u64) {
        self.running = true;
        self.permitted = true;
        self.alive = true;
        self.started_ms = now_ms;
        self.last_event_ms = None;
        self.last_reinstall_ms = None;
        self.probe_sent_ms = None;
        self.unanswered_probes = 0;
        self.generation = 0;
        self.reinstalls = 0;
    }

    /// The transport stopped; no state survives except the counters.
    pub fn stop(&mut self) {
        self.running = false;
        self.alive = false;
        self.probe_sent_ms = None;
    }

    /// True while the transport is started.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// A keystroke reached the hook: the strongest liveness evidence there is.
    pub fn note_event(&mut self, now_ms: u64) {
        self.last_event_ms = Some(match self.last_event_ms {
            Some(previous) => previous.max(now_ms),
            None => now_ms,
        });
        self.probe_sent_ms = None;
        self.unanswered_probes = 0;
        self.alive = true;
    }

    /// The probe sent at [`Heartbeat::begin_probe`] reached the hook.
    pub fn note_probe_seen(&mut self) {
        self.probe_sent_ms = None;
        self.unanswered_probes = 0;
        self.alive = true;
    }

    /// The probe did not reach the hook: the OS removed it.
    pub fn note_probe_lost(&mut self) {
        self.probe_sent_ms = None;
        self.unanswered_probes = self.unanswered_probes.saturating_add(1);
        self.alive = false;
    }

    /// The hook was reinstalled and is delivering again.
    pub fn note_reinstall(&mut self, now_ms: u64) {
        self.last_reinstall_ms = Some(now_ms);
        self.generation = self.generation.saturating_add(1);
        self.reinstalls = self.reinstalls.saturating_add(1);
        self.probe_sent_ms = None;
        self.unanswered_probes = 0;
        self.alive = true;
    }

    /// Reinstalling failed (`SetWindowsHookExW` refused): stay visibly dead.
    pub fn note_reinstall_failed(&mut self) {
        self.alive = false;
    }

    /// The hook was refused outright, e.g. there is no interactive session.
    pub fn note_not_permitted(&mut self) {
        self.permitted = false;
        self.alive = false;
    }

    /// Record whether the foreground window is out of the transport's reach.
    pub fn set_elevated_target(&mut self, elevated: bool) {
        self.elevated_target = elevated;
    }

    /// Whether a probe is due: the hook is running, nothing is outstanding and
    /// no keystroke arrived for [`PROBE_INTERVAL_MS`].
    pub fn needs_probe(&self, now_ms: u64) -> bool {
        if !self.running || !self.permitted || self.probe_sent_ms.is_some() {
            return false;
        }
        let baseline = self
            .last_event_ms
            .unwrap_or(self.started_ms)
            .max(self.started_ms);
        now_ms.saturating_sub(baseline) >= PROBE_INTERVAL_MS
    }

    /// Mark a probe as sent at `now_ms`; call after posting it.
    pub fn begin_probe(&mut self, now_ms: u64) {
        self.probe_sent_ms = Some(now_ms);
    }

    /// True when a probe is outstanding and older than [`PROBE_TIMEOUT_MS`].
    pub fn probe_overdue(&self, now_ms: u64) -> bool {
        match self.probe_sent_ms {
            Some(sent) => now_ms.saturating_sub(sent) >= PROBE_TIMEOUT_MS,
            None => false,
        }
    }

    /// Whether a probe is currently outstanding.
    pub fn probe_pending(&self) -> bool {
        self.probe_sent_ms.is_some()
    }

    /// Consecutive probes that never came back; resets on any evidence.
    pub fn unanswered_probes(&self) -> u32 {
        self.unanswered_probes
    }

    /// How many times the hook was reinstalled since it started.
    pub fn reinstalls(&self) -> u32 {
        self.reinstalls
    }

    /// Hook generation: incremented on every reinstall.
    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// The state right now.
    pub fn state(&self, now_ms: u64) -> WindowsState {
        if !self.running {
            return WindowsState::Stopped;
        }
        if !self.permitted {
            return WindowsState::NotPermitted;
        }
        if !self.alive {
            return WindowsState::HookSilent;
        }
        if self.elevated_target {
            return WindowsState::ElevatedTarget;
        }
        match self.last_reinstall_ms {
            Some(at) if now_ms.saturating_sub(at) < REARM_WINDOW_MS => WindowsState::Reinstalled,
            _ => WindowsState::Running,
        }
    }

    /// The platform health right now.
    pub fn health(&self, now_ms: u64) -> Health {
        self.state(now_ms).health()
    }

    /// Whether the foreground window is out of reach. Field kept private above
    /// so the state machine stays the only reader.
    pub fn elevated_target(&self) -> bool {
        self.elevated_target
    }
}

// The heartbeat carries an `elevated_target` flag that `Default` cannot guess
// differently; this keeps the derive honest and documents the default.
impl Heartbeat {
    /// Whether the transport ever saw a keystroke; the status snapshot shows the
    /// timestamp instead, so this is only for tests and logs.
    pub fn saw_event(&self) -> bool {
        self.last_event_ms.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started() -> Heartbeat {
        let mut heartbeat = Heartbeat::new();
        heartbeat.start(1_000);
        heartbeat
    }

    #[test]
    fn a_transport_that_never_started_is_stopped() {
        let heartbeat = Heartbeat::new();
        assert_eq!(heartbeat.state(0), WindowsState::Stopped);
        assert_eq!(heartbeat.health(0), Health::Dead(Dead::NotRunning));
        assert!(!heartbeat.needs_probe(10 * PROBE_INTERVAL_MS));
    }

    #[test]
    fn a_fresh_hook_is_healthy() {
        let heartbeat = started();
        assert_eq!(heartbeat.state(1_000), WindowsState::Running);
        assert_eq!(heartbeat.health(1_000), Health::Healthy);
    }

    #[test]
    fn a_probe_is_due_only_after_the_idle_interval() {
        let heartbeat = started();
        assert!(!heartbeat.needs_probe(1_000 + PROBE_INTERVAL_MS - 1));
        assert!(heartbeat.needs_probe(1_000 + PROBE_INTERVAL_MS));
    }

    #[test]
    fn typing_keeps_the_hook_from_being_probed() {
        let mut heartbeat = started();
        let typed_at = 1_000 + PROBE_INTERVAL_MS;
        heartbeat.note_event(typed_at);
        assert!(!heartbeat.needs_probe(typed_at + PROBE_INTERVAL_MS - 1));
        assert!(heartbeat.needs_probe(typed_at + PROBE_INTERVAL_MS));
    }

    #[test]
    fn a_probe_that_comes_back_proves_the_hook_is_alive() {
        let mut heartbeat = started();
        let sent_at = 1_000 + PROBE_INTERVAL_MS;
        heartbeat.begin_probe(sent_at);
        assert!(heartbeat.probe_pending());
        assert!(!heartbeat.probe_overdue(sent_at + PROBE_TIMEOUT_MS - 1));
        heartbeat.note_probe_seen();
        assert_eq!(
            heartbeat.state(sent_at + PROBE_TIMEOUT_MS),
            WindowsState::Running
        );
        assert_eq!(heartbeat.unanswered_probes(), 0);
    }

    #[test]
    fn a_probe_that_never_returns_is_the_silent_unhook() {
        let mut heartbeat = started();
        let sent_at = 1_000 + PROBE_INTERVAL_MS;
        heartbeat.begin_probe(sent_at);
        assert!(heartbeat.probe_overdue(sent_at + PROBE_TIMEOUT_MS));
        heartbeat.note_probe_lost();
        assert_eq!(heartbeat.state(sent_at), WindowsState::HookSilent);
        assert_eq!(heartbeat.health(sent_at), Health::Dead(Dead::TapDisabled));
        assert_eq!(heartbeat.unanswered_probes(), 1);
    }

    #[test]
    fn reinstalling_revives_the_hook_on_probation() {
        let mut heartbeat = started();
        heartbeat.begin_probe(3_000);
        heartbeat.note_probe_lost();
        let reinstalled_at = 3_100;
        heartbeat.note_reinstall(reinstalled_at);
        assert_eq!(heartbeat.state(reinstalled_at), WindowsState::Reinstalled);
        assert_eq!(
            heartbeat.health(reinstalled_at),
            Health::Degraded(Degraded::TapReinstalled)
        );
        assert_eq!(heartbeat.generation(), 1);
        assert_eq!(heartbeat.reinstalls(), 1);
        assert_eq!(
            heartbeat.state(reinstalled_at + REARM_WINDOW_MS),
            WindowsState::Running
        );
    }

    #[test]
    fn a_failed_reinstall_stays_dead() {
        let mut heartbeat = started();
        heartbeat.begin_probe(3_000);
        heartbeat.note_probe_lost();
        heartbeat.note_reinstall_failed();
        assert_eq!(heartbeat.state(3_000), WindowsState::HookSilent);
    }

    #[test]
    fn an_elevated_foreground_is_partial_capture() {
        let mut heartbeat = started();
        heartbeat.set_elevated_target(true);
        assert_eq!(heartbeat.state(2_000), WindowsState::ElevatedTarget);
        assert_eq!(
            heartbeat.health(2_000),
            Health::Degraded(Degraded::PartialCapture)
        );
        // A dead hook outranks an unreachable target.
        heartbeat.begin_probe(3_000);
        heartbeat.note_probe_lost();
        assert_eq!(heartbeat.state(3_000), WindowsState::HookSilent);
    }

    #[test]
    fn no_interactive_session_is_reported_as_missing_permission() {
        let mut heartbeat = started();
        heartbeat.note_not_permitted();
        assert_eq!(heartbeat.state(2_000), WindowsState::NotPermitted);
        assert_eq!(
            heartbeat.health(2_000),
            Health::Dead(Dead::Permission(Permission::Missing))
        );
        assert!(!heartbeat.needs_probe(10_000));
    }

    #[test]
    fn stopping_returns_to_not_running() {
        let mut heartbeat = started();
        heartbeat.note_event(2_000);
        heartbeat.stop();
        assert_eq!(heartbeat.state(2_000), WindowsState::Stopped);
    }

    #[test]
    fn an_elevated_target_is_out_of_reach_only_for_a_normal_process() {
        assert!(target_out_of_reach(Some(false), Some(true)));
        assert!(!target_out_of_reach(Some(true), Some(true)));
        assert!(!target_out_of_reach(Some(false), Some(false)));
        assert!(!target_out_of_reach(None, Some(true)));
        assert!(!target_out_of_reach(Some(false), None));
    }

    #[test]
    fn state_codes_are_stable() {
        assert_eq!(WindowsState::Running.code(), "running");
        assert_eq!(WindowsState::HookSilent.code(), "hook-silent");
        assert_eq!(WindowsState::Stopped.code(), "stopped");
    }
}
