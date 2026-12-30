//! The Linux liveness proof, which is device-shaped rather than probe-shaped.
//!
//! The macOS failure cannot happen here in the same way: a grabbed evdev device
//! is a file descriptor, and the kernel tells the reader when it goes away
//! (`POLLERR` / `ENODEV` on unplug, `EOVERFLOW` on a dropped queue), so
//! "the device is there and I am still its reader" is an *observed* property
//! rather than a probe. What the transport must never do is pretend:
//!
//! * a device that disappears is closed, counted, and the device set rescanned;
//! * if nothing openable is left, health is `Dead` — not "quiet, therefore
//!   fine" — because a user who is not typing and a transport that lost its
//!   keyboards look identical from the key stream alone, and this state machine
//!   refuses to guess;
//! * `EACCES` is reported as missing permission, named, instead of as a generic
//!   failure: it means "add yourself to the `input` group", which the README
//!   says out loud.
//!
//! Silence alone is deliberately *not* a failure state: on this platform there
//! is no honest way to tell "nobody typed for two minutes" from "the reader is
//! wedged", so the liveness signal is the device set (checked every poll
//! timeout) plus the last-event timestamp that the UI displays.

use gokeys_platform::{Dead, Degraded, Health, Permission};

/// After a device is reopened, health stays `Degraded` for this long so the
/// recovery is visible instead of silently absorbed.
pub const REOPEN_DEGRADED_WINDOW_MS: u64 = 60_000;

/// The Linux transport's own states, each mapped onto a platform [`Health`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinuxState {
    /// At least one keyboard device is open and grabbed.
    Running,
    /// A device was reopened after a hotplug inside
    /// [`REOPEN_DEGRADED_WINDOW_MS`]: working, on probation.
    Reopened,
    /// No keyboard device could be opened; there is nothing to capture from.
    NoDevices,
    /// The devices exist but cannot be opened: the user is not in the `input`
    /// group (or the udev rule is missing).
    PermissionDenied,
    /// Never started, or stopped.
    Stopped,
}

impl LinuxState {
    /// The platform health this state reports.
    pub fn health(self) -> Health {
        match self {
            LinuxState::Running => Health::Healthy,
            LinuxState::Reopened => Health::Degraded(Degraded::TapReinstalled),
            LinuxState::NoDevices => Health::Dead(Dead::PlatformRefused),
            LinuxState::PermissionDenied => Health::Dead(Dead::Permission(Permission::Missing)),
            LinuxState::Stopped => Health::Dead(Dead::NotRunning),
        }
    }

    /// Stable identifier for the UI and the log.
    pub fn code(self) -> &'static str {
        match self {
            LinuxState::Running => "running",
            LinuxState::Reopened => "reopened",
            LinuxState::NoDevices => "no-devices",
            LinuxState::PermissionDenied => "permission-denied",
            LinuxState::Stopped => "stopped",
        }
    }
}

/// Observed device state. Times are milliseconds since the transport started.
#[derive(Clone, Debug, Default)]
pub struct Liveness {
    running: bool,
    devices: usize,
    denied: bool,
    last_event_ms: Option<u64>,
    last_reopen_ms: Option<u64>,
    reopened: u32,
}

impl Liveness {
    /// A transport that has not started.
    pub fn new() -> Self {
        Self::default()
    }

    /// The capture thread is running.
    pub fn start(&mut self) {
        self.running = true;
        self.devices = 0;
        self.denied = false;
        self.last_event_ms = None;
        self.last_reopen_ms = None;
        self.reopened = 0;
    }

    /// The capture thread stopped.
    pub fn stop(&mut self) {
        self.running = false;
        self.devices = 0;
    }

    /// True while the capture thread runs.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// The number of devices currently open and grabbed.
    pub fn devices(&self) -> usize {
        self.devices
    }

    /// Record the device set after a scan.
    pub fn note_devices(&mut self, count: usize) {
        self.devices = count;
        if count > 0 {
            // A successful open clears a previous `EACCES`.
            self.denied = false;
        }
    }

    /// Record `EACCES` while opening a device.
    pub fn note_permission_denied(&mut self) {
        self.denied = true;
    }

    /// A key event arrived.
    pub fn note_event(&mut self, now_ms: u64) {
        self.last_event_ms = Some(match self.last_event_ms {
            Some(previous) => previous.max(now_ms),
            None => now_ms,
        });
    }

    /// A device was reopened after a hotplug or a read error.
    pub fn note_reopen(&mut self, now_ms: u64) {
        self.last_reopen_ms = Some(now_ms);
        self.reopened = self.reopened.saturating_add(1);
    }

    /// How many device reopens have happened since start.
    pub fn reopens(&self) -> u32 {
        self.reopened
    }

    /// Last event timestamp, milliseconds since start.
    pub fn last_event_ms(&self) -> Option<u64> {
        self.last_event_ms
    }

    /// The state right now.
    pub fn state(&self, now_ms: u64) -> LinuxState {
        if !self.running {
            return LinuxState::Stopped;
        }
        if self.devices > 0 {
            return match self.last_reopen_ms {
                Some(at) if now_ms.saturating_sub(at) < REOPEN_DEGRADED_WINDOW_MS => {
                    LinuxState::Reopened
                }
                _ => LinuxState::Running,
            };
        }
        if self.denied {
            LinuxState::PermissionDenied
        } else {
            LinuxState::NoDevices
        }
    }

    /// The platform health right now.
    pub fn health(&self, now_ms: u64) -> Health {
        self.state(now_ms).health()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started() -> Liveness {
        let mut liveness = Liveness::new();
        liveness.start();
        liveness
    }

    #[test]
    fn a_transport_that_never_started_is_stopped() {
        let liveness = Liveness::new();
        assert_eq!(liveness.state(0), LinuxState::Stopped);
        assert_eq!(liveness.health(0), Health::Dead(Dead::NotRunning));
    }

    #[test]
    fn a_grabbed_device_is_healthy() {
        let mut liveness = started();
        liveness.note_devices(1);
        assert_eq!(liveness.state(1_000), LinuxState::Running);
        assert_eq!(liveness.health(1_000), Health::Healthy);
        assert_eq!(liveness.devices(), 1);
    }

    #[test]
    fn missing_permission_is_named_not_guessed() {
        let mut liveness = started();
        liveness.note_permission_denied();
        assert_eq!(liveness.state(1_000), LinuxState::PermissionDenied);
        assert_eq!(
            liveness.health(1_000),
            Health::Dead(Dead::Permission(Permission::Missing))
        );
    }

    #[test]
    fn opening_a_device_clears_a_previous_denial() {
        let mut liveness = started();
        liveness.note_permission_denied();
        liveness.note_devices(2);
        assert_eq!(liveness.state(1_000), LinuxState::Running);
    }

    #[test]
    fn no_devices_is_its_own_dead_state() {
        let mut liveness = started();
        liveness.note_devices(0);
        assert_eq!(liveness.state(1_000), LinuxState::NoDevices);
        assert_eq!(liveness.health(1_000), Health::Dead(Dead::PlatformRefused));
    }

    #[test]
    fn a_hotplug_reopen_is_degraded_for_a_minute_then_healthy() {
        let mut liveness = started();
        liveness.note_devices(1);
        let reopened_at = 10_000;
        liveness.note_reopen(reopened_at);
        assert_eq!(liveness.state(reopened_at), LinuxState::Reopened);
        assert_eq!(
            liveness.health(reopened_at),
            Health::Degraded(Degraded::TapReinstalled)
        );
        assert_eq!(liveness.reopens(), 1);
        assert_eq!(
            liveness.state(reopened_at + REOPEN_DEGRADED_WINDOW_MS),
            LinuxState::Running
        );
    }

    #[test]
    fn losing_every_device_outranks_the_reopen_grace() {
        let mut liveness = started();
        liveness.note_devices(1);
        liveness.note_reopen(10_000);
        liveness.note_devices(0);
        assert_eq!(liveness.state(10_001), LinuxState::NoDevices);
    }

    #[test]
    fn not_typing_is_not_a_failure() {
        let mut liveness = started();
        liveness.note_devices(1);
        liveness.note_event(10);
        // Ten minutes later, with no keystroke: still running, because the
        // device set is what proves liveness here.
        assert_eq!(liveness.state(600_000), LinuxState::Running);
    }

    #[test]
    fn stopping_returns_to_stopped() {
        let mut liveness = started();
        liveness.note_devices(3);
        liveness.stop();
        assert_eq!(liveness.state(1_000), LinuxState::Stopped);
        assert_eq!(liveness.devices(), 0);
    }

    #[test]
    fn state_codes_are_stable() {
        assert_eq!(LinuxState::Running.code(), "running");
        assert_eq!(LinuxState::NoDevices.code(), "no-devices");
        assert_eq!(LinuxState::PermissionDenied.code(), "permission-denied");
    }
}
