//! Test doubles: a fake tap and a fake transport.
//!
//! They exist so the failure this project is about — a tap that is disabled but
//! looks fine — can be reproduced and asserted in `cargo test`, with no
//! accessibility grant and no real keyboard.

use std::sync::Arc;

use gokeys_core::{Config, Key};

use crate::watchdog::TapControl;
use crate::{
    AppId, Dead, Disposition, Health, KeyProcessor, Permission, Stats, Transport, TransportError,
};

/// A tap the test controls: it can report enabled, refuse re-enable, refuse
/// recreation, or lose its port.
#[derive(Clone, Copy, Debug)]
pub struct FakeTap {
    valid: bool,
    enabled: bool,
    allow_enable: bool,
    allow_recreate: bool,
    enables: u32,
    recreations: u32,
}

impl FakeTap {
    /// A tap that is enabled and healthy.
    pub fn enabled() -> Self {
        Self {
            valid: true,
            enabled: true,
            allow_enable: true,
            allow_recreate: true,
            enables: 0,
            recreations: 0,
        }
    }

    /// A tap the OS marked disabled but which can be re-enabled.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::enabled()
        }
    }

    /// Make `enable` fail, as a tap whose tap thread never runs again would.
    pub fn refuse_enable(&mut self) {
        self.allow_enable = false;
    }

    /// Make `recreate` fail, as `CGEventTapCreate` returning NULL would.
    pub fn refuse_recreate(&mut self) {
        self.allow_recreate = false;
    }

    /// Lose the underlying port, as happens across sleep/wake.
    pub fn invalidate_port(&mut self) {
        self.valid = false;
        self.enabled = false;
    }

    /// How many times `enable` was called.
    pub fn enables(&self) -> u32 {
        self.enables
    }

    /// How many times `recreate` was called.
    pub fn recreations(&self) -> u32 {
        self.recreations
    }
}

impl TapControl for FakeTap {
    fn is_valid(&self) -> bool {
        self.valid
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn enable(&mut self) -> bool {
        self.enables = self.enables.saturating_add(1);
        if self.allow_enable {
            self.enabled = true;
        }
        self.allow_enable
    }

    fn recreate(&mut self) -> bool {
        self.recreations = self.recreations.saturating_add(1);
        if self.allow_recreate {
            self.valid = true;
            self.enabled = true;
        }
        self.allow_recreate
    }
}

/// A transport with no OS behind it, for daemon and UI tests.
pub struct FakeTransport {
    tap: FakeTap,
    permission: Option<Permission>,
    reset_to: Option<Permission>,
    processor: Option<Box<dyn KeyProcessor>>,
    stats: Stats,
    started: bool,
    config: Option<Config>,
    foreground: Option<AppId>,
    last_error: Option<String>,
    resets: u32,
    requests: u32,
    clock_ms: u64,
}

impl std::fmt::Debug for FakeTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeTransport")
            .field("tap", &self.tap)
            .field("permission", &self.permission)
            .field("started", &self.started)
            .field("resets", &self.resets)
            .finish_non_exhaustive()
    }
}

impl Default for FakeTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeTransport {
    /// A started-able transport with every permission granted.
    pub fn new() -> Self {
        Self {
            tap: FakeTap::enabled(),
            permission: Some(Permission::Granted),
            reset_to: None,
            processor: None,
            stats: Stats::default(),
            started: false,
            config: None,
            foreground: None,
            last_error: None,
            resets: 0,
            requests: 0,
            clock_ms: 0,
        }
    }

    /// A transport that reports `permission`.
    pub fn with_permission(permission: Permission) -> Self {
        let mut transport = Self::new();
        transport.permission = Some(permission);
        transport
    }

    /// The fake tap, for watchdog-driven tests.
    pub fn tap_mut(&mut self) -> &mut FakeTap {
        &mut self.tap
    }

    /// Replace the permission reported and returned by `start`.
    pub fn set_permission(&mut self, permission: Permission) {
        self.permission = Some(permission);
    }

    /// Set what `reset_permission` will report afterwards.
    pub fn set_reset_result(&mut self, permission: Permission) {
        self.reset_to = Some(permission);
    }

    /// How many times `reset_permission` was called.
    pub fn reset_calls(&self) -> u32 {
        self.resets
    }

    /// How many times `request_permission` was called.
    pub fn request_calls(&self) -> u32 {
        self.requests
    }

    /// Deliver one key as the OS would, through the installed processor.
    pub fn press(&mut self, key: Key) -> Option<Disposition> {
        let processor = self.processor.as_mut()?;
        self.clock_ms = self.clock_ms.saturating_add(1);
        self.stats.observe_event(self.clock_ms);
        Some(processor.process(key))
    }

    /// The configuration pushed by `set_config`, if any.
    pub fn applied_config(&self) -> Option<&Config> {
        self.config.as_ref()
    }

    /// Move the fake clock forward, for stats assertions.
    pub fn advance(&mut self, ms: u64) {
        self.clock_ms = self.clock_ms.saturating_add(ms);
    }

    /// Observable stats, mutable so a test can simulate a slow callback.
    pub fn stats_mut(&mut self) -> &mut Stats {
        &mut self.stats
    }
}

impl Transport for FakeTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        let permission = self.permission();
        if !permission.is_usable() {
            return Err(TransportError::Permission(permission));
        }
        self.started = true;
        Ok(())
    }

    fn install_processor(&mut self, processor: Box<dyn KeyProcessor>) {
        self.processor = Some(processor);
    }

    fn stop(&mut self) {
        self.started = false;
        self.processor = None;
    }

    fn health(&self) -> Health {
        let permission = self.permission();
        if !permission.is_usable() {
            return Health::Dead(Dead::Permission(permission));
        }
        if !self.started {
            return Health::Dead(Dead::NotRunning);
        }
        if !self.tap.is_valid() || !self.tap.is_enabled() {
            return Health::Dead(Dead::TapDisabled);
        }
        Health::Healthy
    }

    fn permission(&self) -> Permission {
        self.permission.unwrap_or(Permission::Missing)
    }

    fn set_config(&mut self, config: Config) {
        self.config = Some(config);
    }

    fn stats(&self) -> Stats {
        self.stats.clone()
    }

    fn foreground_app(&self) -> Option<AppId> {
        self.foreground.clone()
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.clone()
    }

    fn request_permission(&mut self) -> Permission {
        self.requests = self.requests.saturating_add(1);
        self.permission()
    }

    fn reset_permission(&mut self) -> Result<Permission, TransportError> {
        self.resets = self.resets.saturating_add(1);
        let permission = self.reset_to.unwrap_or(self.permission());
        self.permission = Some(permission);
        Ok(permission)
    }
}

/// A processor that records what it was given, for wiring tests.
#[derive(Debug, Default)]
pub struct RecordingProcessor {
    /// Keys the transport handed over, in order.
    pub keys: Arc<std::sync::Mutex<Vec<Key>>>,
    /// Permission observations, in order.
    pub permissions: Arc<std::sync::Mutex<Vec<Permission>>>,
}

impl KeyProcessor for RecordingProcessor {
    fn process(&mut self, key: Key) -> Disposition {
        lock(&self.keys).push(key);
        Disposition::PassThrough
    }

    fn note_permission(&mut self, permission: Permission) {
        lock(&self.permissions).push(permission);
    }
}

/// A text field that applies what an injector posted, exactly as an editor
/// does.
///
/// The characters are the ones on screen, so a two-code charset is modelled
/// faithfully: one Backspace removes one code, not one letter. Shared by the
/// injector's own tests and by `gokeys-daemon/tests/typing.rs`, which types
/// random keys through a real processor and checks that nothing committed is
/// ever lost.
#[derive(Clone, Debug, Default)]
pub struct TextField {
    chars: Vec<char>,
    selected: usize,
    clustered: bool,
}

impl TextField {
    /// Model an editor that deletes a whole character at a time: a base letter
    /// and the combining marks on it go together, as TextKit and Chromium do
    /// (`containUnicodeCompoundApp`). Off by default, where one Backspace
    /// removes one code point, as it does for a byte charset's two codes.
    pub fn set_clustered(&mut self, clustered: bool) {
        self.clustered = clustered;
    }
    /// Type `text` at the caret, replacing any selection first.
    pub fn insert(&mut self, text: &str) {
        self.delete_selection();
        self.chars.extend(text.chars());
    }

    /// The Backspace key. A ⌫ with a selection deletes the selection and
    /// nothing else; TextKit, Chromium and every other editor agree on that.
    pub fn backspace(&mut self) {
        if self.selected > 0 {
            self.delete_selection();
            return;
        }
        if self.clustered {
            while self
                .chars
                .last()
                .is_some_and(|last| is_combining_mark(*last))
            {
                self.chars.pop();
            }
        }
        self.chars.pop();
    }

    /// One ⇧←: extend the selection one character left. In a clustered editor
    /// a character is a base letter and its marks, so one press selects both.
    pub fn select_left(&mut self) {
        if self.chars.len() <= self.selected {
            return;
        }
        let mut width = 1;
        if self.clustered {
            let mut before = self.chars.len() - self.selected - 1;
            while before > 0 && is_combining_mark(self.chars[before]) {
                width += 1;
                before -= 1;
            }
        }
        self.selected = (self.selected + width).min(self.chars.len());
    }

    /// What is on screen.
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    fn delete_selection(&mut self) {
        for _ in 0..self.selected {
            self.chars.pop();
        }
        self.selected = 0;
    }
}

/// A Unicode combining mark: the second code of one character in the compound
/// charset.
fn is_combining_mark(character: char) -> bool {
    matches!(character, '\u{0300}'..='\u{036F}')
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watchdog::{ReArm, Watchdog};
    use crate::Degraded;

    #[test]
    fn a_tap_the_fake_marks_disabled_is_visible_and_re_armable() {
        let mut transport = FakeTransport::new();
        transport.start().expect("permission is granted");
        assert_eq!(transport.health(), Health::Healthy);

        transport.tap_mut().invalidate_port();
        assert_eq!(transport.health(), Health::Dead(Dead::TapDisabled));

        // A dead port is recreated, not re-enabled; recovery is reported as
        // degraded for a minute so the UI can show that it happened.
        let mut watchdog = Watchdog::default();
        assert_eq!(
            watchdog.tick(transport.tap_mut(), 0),
            ReArm::Recreated { generation: 1 }
        );
        assert_eq!(transport.health(), Health::Healthy);
        assert_eq!(
            watchdog.health(transport.tap_mut(), 0),
            Health::Degraded(Degraded::TapReinstalled)
        );
        assert_eq!(
            watchdog.health(transport.tap_mut(), 61_000),
            Health::Healthy
        );
    }

    #[test]
    fn a_transport_without_permission_refuses_to_start() {
        let mut transport = FakeTransport::with_permission(Permission::StaleEntry);
        assert_eq!(
            transport.start(),
            Err(TransportError::Permission(Permission::StaleEntry))
        );
        assert_eq!(
            transport.health(),
            Health::Dead(Dead::Permission(Permission::StaleEntry))
        );
    }

    #[test]
    fn keys_reach_an_installed_recording_processor() {
        let mut transport = FakeTransport::new();
        let processor = RecordingProcessor::default();
        let keys = Arc::clone(&processor.keys);
        transport.install_processor(Box::new(processor));
        transport.start().expect("permission is granted");

        assert_eq!(
            transport.press(Key::new(gokeys_core::Code::Char('a'))),
            Some(Disposition::PassThrough)
        );
        assert_eq!(lock(&keys).len(), 1);
        assert_eq!(transport.stats().keys_seen, 1);
        assert_eq!(transport.stats().last_event_ms, Some(1));
    }
}
