//! State shared between the tap thread and the code that asks about it.
//!
//! Every field the tap callback touches is an atomic: the callback must not take
//! a lock a UI thread can hold (`docs/01-liveness.md` §6 rules 1 and 6). The
//! mutexes that remain are written by the watchdog timer on the tap thread and
//! read by status callers, so a slow reader can delay the timer but never the
//! callback.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use gokeys_core::{AppId, Config};
use gokeys_platform::stats::Stats;
use gokeys_platform::{Dead, Degraded, Health, Permission, SecureInput};

/// Health packed into a byte so the callback can report it without a lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum HealthCode {
    Healthy = 0,
    TapReinstalled = 1,
    LatencyBudgetExceeded = 2,
    PartialCapture = 3,
    NotRunning = 4,
    TapDisabled = 5,
    NoEvents = 6,
    Permission = 7,
    PlatformRefused = 8,
    /// Another process holds Secure Input: degraded, not broken. The holder's
    /// details live beside the byte in `Shared::secure_input`, because they do
    /// not fit in one.
    SecureInput = 9,
    /// Capture is paused because this session is not in front: sleep, screen
    /// lock or fast user switching. Not dead: nothing needs repairing.
    SessionInactive = 10,
}

impl HealthCode {
    fn from_health(health: &Health) -> Self {
        match health {
            Health::Healthy => HealthCode::Healthy,
            Health::Degraded(Degraded::TapReinstalled) => HealthCode::TapReinstalled,
            Health::Degraded(Degraded::LatencyBudgetExceeded) => HealthCode::LatencyBudgetExceeded,
            Health::Degraded(Degraded::PartialCapture) => HealthCode::PartialCapture,
            Health::Degraded(Degraded::SecureInput(_)) => HealthCode::SecureInput,
            Health::Degraded(Degraded::SessionInactive) => HealthCode::SessionInactive,
            Health::Dead(Dead::NotRunning) => HealthCode::NotRunning,
            Health::Dead(Dead::TapDisabled) => HealthCode::TapDisabled,
            Health::Dead(Dead::NoEvents) => HealthCode::NoEvents,
            Health::Dead(Dead::Permission(_)) => HealthCode::Permission,
            Health::Dead(Dead::PlatformRefused) => HealthCode::PlatformRefused,
        }
    }

    fn to_health(self, permission: Permission) -> Health {
        match self {
            HealthCode::Healthy => Health::Healthy,
            HealthCode::TapReinstalled => Health::Degraded(Degraded::TapReinstalled),
            HealthCode::LatencyBudgetExceeded => Health::Degraded(Degraded::LatencyBudgetExceeded),
            HealthCode::PartialCapture => Health::Degraded(Degraded::PartialCapture),
            HealthCode::SecureInput => {
                Health::Degraded(Degraded::SecureInput(SecureInput::default()))
            }
            HealthCode::SessionInactive => Health::Degraded(Degraded::SessionInactive),
            HealthCode::NotRunning => Health::Dead(Dead::NotRunning),
            HealthCode::TapDisabled => Health::Dead(Dead::TapDisabled),
            HealthCode::NoEvents => Health::Dead(Dead::NoEvents),
            HealthCode::Permission => Health::Dead(Dead::Permission(permission)),
            HealthCode::PlatformRefused => Health::Dead(Dead::PlatformRefused),
        }
    }
}

/// Permission packed into a byte (`Permission` has five variants).
pub(crate) fn encode_permission(permission: Permission) -> u8 {
    match permission {
        Permission::Missing => 0,
        Permission::Granted => 1,
        Permission::Partial => 2,
        Permission::StaleEntry => 3,
        Permission::RevokedWhileRunning => 4,
    }
}

pub(crate) fn decode_permission(code: u8) -> Permission {
    match code {
        1 => Permission::Granted,
        2 => Permission::Partial,
        3 => Permission::StaleEntry,
        4 => Permission::RevokedWhileRunning,
        _ => Permission::Missing,
    }
}

/// Sentinel for "no timestamp yet" (`u64::MAX` so `0` stays a real instant).
pub(crate) const NO_INSTANT: u64 = u64::MAX;

/// Shared tap state.
#[derive(Debug)]
pub(crate) struct Shared {
    started: Instant,
    health: AtomicU8,
    permission: AtomicU8,
    keys_seen: AtomicU64,
    dropped: AtomicU64,
    over_budget: AtomicU64,
    panics: AtomicU64,
    last_panic_ms: AtomicU64,
    last_latency_us: AtomicU32,
    max_latency_us: AtomicU32,
    last_event_ms: AtomicU64,
    last_rearm_ms: AtomicU64,
    rearm_count: AtomicU32,
    tap_generation: AtomicU32,
    tap_enabled: AtomicBool,
    /// False between a session pause (sleep, lock, another user in front) and
    /// the resume that re-arms the tap (`docs/01-liveness.md` §6 rule 4).
    session_active: AtomicBool,
    stop: AtomicBool,
    run_loop: AtomicUsize,
    last_error: Mutex<Option<String>>,
    foreground: Mutex<Option<AppId>>,
    foreground_generation: AtomicU64,
    /// `vPerformLayoutCompat`: derive the character from the typed key, not the
    /// physical position (`docs/05-feature-parity.md` §6).
    layout_compat: AtomicBool,
    /// `vOtherLanguage`: compose only while the OS input source is English.
    other_language: AtomicBool,
    /// Whether that input source is English now; refreshed on the tick.
    english_input: AtomicBool,
    /// How many times `set_health` ran (tests: one publication per tick).
    #[cfg(test)]
    health_writes: AtomicU32,
    /// Who holds Secure Input, as of the last tick.
    secure_input: Mutex<Option<SecureInput>>,
}

impl Shared {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            started: Instant::now(),
            health: AtomicU8::new(HealthCode::NotRunning as u8),
            permission: AtomicU8::new(encode_permission(Permission::Missing)),
            keys_seen: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            over_budget: AtomicU64::new(0),
            panics: AtomicU64::new(0),
            last_panic_ms: AtomicU64::new(NO_INSTANT),
            last_latency_us: AtomicU32::new(0),
            max_latency_us: AtomicU32::new(0),
            last_event_ms: AtomicU64::new(NO_INSTANT),
            last_rearm_ms: AtomicU64::new(NO_INSTANT),
            rearm_count: AtomicU32::new(0),
            tap_generation: AtomicU32::new(0),
            tap_enabled: AtomicBool::new(false),
            session_active: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            run_loop: AtomicUsize::new(0),
            last_error: Mutex::new(None),
            foreground: Mutex::new(None),
            foreground_generation: AtomicU64::new(0),
            layout_compat: AtomicBool::new(false),
            other_language: AtomicBool::new(false),
            english_input: AtomicBool::new(true),
            secure_input: Mutex::new(None),
            #[cfg(test)]
            health_writes: AtomicU32::new(0),
        })
    }

    /// How many health publications have happened (tests).
    #[cfg(test)]
    pub(crate) fn health_writes(&self) -> u32 {
        self.health_writes.load(Ordering::Relaxed)
    }

    /// Milliseconds since the transport started.
    pub(crate) fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub(crate) fn set_health(&self, health: Health) {
        #[cfg(test)]
        self.health_writes.fetch_add(1, Ordering::Relaxed);
        if let Health::Degraded(Degraded::SecureInput(owner)) = &health {
            // Written by the watchdog tick only, when it changes; the byte the
            // callback path reads stays the whole decision.
            *self.lock(&self.secure_input) = Some(owner.clone());
        }
        self.health
            .store(HealthCode::from_health(&health) as u8, Ordering::Relaxed);
    }

    pub(crate) fn health(&self) -> Health {
        let permission = self.permission();
        let code = match self.health.load(Ordering::Relaxed) {
            0 => HealthCode::Healthy,
            1 => HealthCode::TapReinstalled,
            2 => HealthCode::LatencyBudgetExceeded,
            3 => HealthCode::PartialCapture,
            5 => HealthCode::TapDisabled,
            6 => HealthCode::NoEvents,
            7 => HealthCode::Permission,
            8 => HealthCode::PlatformRefused,
            9 => HealthCode::SecureInput,
            10 => HealthCode::SessionInactive,
            _ => HealthCode::NotRunning,
        };
        if code == HealthCode::SecureInput {
            return Health::Degraded(Degraded::SecureInput(self.secure_input()));
        }
        code.to_health(permission)
    }

    /// The holder of Secure Input the last tick saw.
    ///
    /// Written on every tick while another app holds the keyboard; read only
    /// when the health byte says `SecureInput`. It is left in place, rather than
    /// cleared, so a status read that races a tick still names the app that was
    /// holding it rather than reporting an empty holder.
    pub(crate) fn secure_input(&self) -> SecureInput {
        self.lock(&self.secure_input).clone().unwrap_or_default()
    }

    pub(crate) fn set_permission(&self, permission: Permission) {
        self.permission
            .store(encode_permission(permission), Ordering::Relaxed);
    }

    pub(crate) fn permission(&self) -> Permission {
        decode_permission(self.permission.load(Ordering::Relaxed))
    }

    /// True when capture may swallow keys; read by the callback every event.
    pub(crate) fn permission_usable(&self) -> bool {
        self.permission() == Permission::Granted
    }

    pub(crate) fn observe_event(&self) {
        self.keys_seen.fetch_add(1, Ordering::Relaxed);
        let now = self.now_ms();
        let mut previous = self.last_event_ms.load(Ordering::Relaxed);
        loop {
            let next = if previous == NO_INSTANT {
                now
            } else {
                previous.max(now)
            };
            match self.last_event_ms.compare_exchange_weak(
                previous,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => previous = actual,
            }
        }
    }

    pub(crate) fn note_dropped(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    /// A callback panicked and was caught: the key passed through and the word
    /// in flight was reset. Never silent, never a process abort.
    pub(crate) fn note_panic(&self) {
        self.panics.fetch_add(1, Ordering::Relaxed);
        self.last_panic_ms.store(self.now_ms(), Ordering::Relaxed);
    }

    /// True when a callback panicked within the last `window_ms`.
    ///
    /// A caught panic must stay visible for a while: the tap keeps working, so
    /// without this the next healthy tick a second later would erase every trace
    /// of it and the only record left would be a counter nobody reads.
    pub(crate) fn panicked_recently(&self) -> bool {
        self.panicked_within(Self::PANIC_VISIBLE_MS)
    }

    /// True when a callback panicked within `window_ms` of now.
    ///
    /// The window is a parameter so a test can watch the flag expire without
    /// sleeping ten seconds.
    pub(crate) fn panicked_within(&self, window_ms: u64) -> bool {
        let last = self.last_panic_ms.load(Ordering::Relaxed);
        last != NO_INSTANT && self.now_ms().saturating_sub(last) < window_ms
    }

    /// How long a caught panic stays visible in health and in the error line.
    const PANIC_VISIBLE_MS: u64 = 10_000;

    /// Clear the last error, unless a caught panic is still being reported: the
    /// panic message must not be replaced by "nothing wrong" a second later.
    pub(crate) fn clear_error_unless_panicked(&self) {
        if !self.panicked_recently() {
            self.clear_error();
        }
    }

    pub(crate) fn note_latency(&self, latency_us: u32) {
        self.last_latency_us.store(latency_us, Ordering::Relaxed);
        let mut previous = self.max_latency_us.load(Ordering::Relaxed);
        while latency_us > previous {
            match self.max_latency_us.compare_exchange_weak(
                previous,
                latency_us,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => previous = actual,
            }
        }
        if latency_us > gokeys_platform::stats::LATENCY_BUDGET_US {
            self.over_budget.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn note_rearm(&self, recreated: bool) {
        let now = self.now_ms();
        self.rearm_count.fetch_add(1, Ordering::Relaxed);
        self.last_rearm_ms.store(now, Ordering::Relaxed);
        if recreated {
            self.tap_generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn set_tap_enabled(&self, enabled: bool) {
        self.tap_enabled.store(enabled, Ordering::Relaxed);
    }

    pub(crate) fn set_session_active(&self, active: bool) {
        self.session_active.store(active, Ordering::Relaxed);
    }

    /// False while capture is paused for a session event. The callback reads it
    /// once per key so a key already in flight is never composed while paused.
    pub(crate) fn session_active(&self) -> bool {
        self.session_active.load(Ordering::Relaxed)
    }

    pub(crate) fn set_generation(&self, generation: u32) {
        self.tap_generation.store(generation, Ordering::Relaxed);
    }

    pub(crate) fn set_error(&self, error: impl Into<String>) {
        *self.lock(&self.last_error) = Some(error.into());
    }

    pub(crate) fn clear_error(&self) {
        *self.lock(&self.last_error) = None;
    }

    pub(crate) fn last_error(&self) -> Option<String> {
        self.lock(&self.last_error).clone()
    }

    pub(crate) fn set_foreground(&self, app: Option<AppId>) {
        let mut current = self.lock(&self.foreground);
        if *current != app {
            *current = app;
            // Cheap for the tap callback to read, and it costs no allocation
            // there: the callback compares one integer per key.
            self.foreground_generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) fn foreground_generation(&self) -> u64 {
        self.foreground_generation.load(Ordering::Relaxed)
    }

    pub(crate) fn foreground(&self) -> Option<AppId> {
        self.lock(&self.foreground).clone()
    }

    /// Apply the host settings the callback reads. Off the hot path.
    pub(crate) fn set_host_flags(&self, config: &Config) {
        self.layout_compat
            .store(config.perform_layout_compat, Ordering::Relaxed);
        self.other_language
            .store(config.other_language, Ordering::Relaxed);
    }

    pub(crate) fn layout_compat(&self) -> bool {
        self.layout_compat.load(Ordering::Relaxed)
    }

    /// True when the engine may compose this key: `vOtherLanguage` is off, or
    /// the input source is English.
    pub(crate) fn may_compose(&self) -> bool {
        !self.other_language.load(Ordering::Relaxed) || self.english_input.load(Ordering::Relaxed)
    }

    pub(crate) fn set_english_input(&self, english: bool) {
        self.english_input.store(english, Ordering::Relaxed);
    }

    pub(crate) fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub(crate) fn set_run_loop(&self, run_loop: usize) {
        self.run_loop.store(run_loop, Ordering::Release);
    }

    pub(crate) fn run_loop(&self) -> usize {
        self.run_loop.load(Ordering::Acquire)
    }

    /// A snapshot built from the atomics; never blocks the callback.
    pub(crate) fn stats(&self) -> Stats {
        let last_event = self.last_event_ms.load(Ordering::Relaxed);
        let last_rearm = self.last_rearm_ms.load(Ordering::Relaxed);
        Stats {
            keys_seen: self.keys_seen.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            last_latency_us: self.last_latency_us.load(Ordering::Relaxed),
            max_latency_us: self.max_latency_us.load(Ordering::Relaxed),
            over_budget: self.over_budget.load(Ordering::Relaxed),
            panics: self.panics.load(Ordering::Relaxed),
            last_event_ms: (last_event != NO_INSTANT).then_some(last_event),
            last_rearm_ms: (last_rearm != NO_INSTANT).then_some(last_rearm),
            rearm_count: self.rearm_count.load(Ordering::Relaxed),
            tap_generation: self.tap_generation.load(Ordering::Relaxed),
            tap_enabled: self.tap_enabled.load(Ordering::Relaxed),
            uptime_ms: self.now_ms(),
            // The engine's counters, not the tap's: 0 here, and the daemon fills
            // them in `status()` from the processor (daemon-host, #101).
            ..Stats::default()
        }
    }

    fn lock<'a, T>(&self, mutex: &'a Mutex<T>) -> MutexGuard<'a, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
