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

use viekeys_core::AppId;
use viekeys_platform::stats::Stats;
use viekeys_platform::{Dead, Degraded, Health, Permission};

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
}

impl HealthCode {
    fn from_health(health: Health) -> Self {
        match health {
            Health::Healthy => HealthCode::Healthy,
            Health::Degraded(Degraded::TapReinstalled) => HealthCode::TapReinstalled,
            Health::Degraded(Degraded::LatencyBudgetExceeded) => HealthCode::LatencyBudgetExceeded,
            Health::Degraded(Degraded::PartialCapture) => HealthCode::PartialCapture,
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
    last_latency_us: AtomicU32,
    max_latency_us: AtomicU32,
    last_event_ms: AtomicU64,
    last_rearm_ms: AtomicU64,
    rearm_count: AtomicU32,
    tap_generation: AtomicU32,
    tap_enabled: AtomicBool,
    stop: AtomicBool,
    run_loop: AtomicUsize,
    last_error: Mutex<Option<String>>,
    foreground: Mutex<Option<AppId>>,
    foreground_generation: AtomicU64,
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
            last_latency_us: AtomicU32::new(0),
            max_latency_us: AtomicU32::new(0),
            last_event_ms: AtomicU64::new(NO_INSTANT),
            last_rearm_ms: AtomicU64::new(NO_INSTANT),
            rearm_count: AtomicU32::new(0),
            tap_generation: AtomicU32::new(0),
            tap_enabled: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            run_loop: AtomicUsize::new(0),
            last_error: Mutex::new(None),
            foreground: Mutex::new(None),
            foreground_generation: AtomicU64::new(0),
        })
    }

    /// Milliseconds since the transport started.
    pub(crate) fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub(crate) fn set_health(&self, health: Health) {
        self.health
            .store(HealthCode::from_health(health) as u8, Ordering::Relaxed);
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
            _ => HealthCode::NotRunning,
        };
        code.to_health(permission)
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
        if latency_us > viekeys_platform::stats::LATENCY_BUDGET_US {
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
            last_event_ms: (last_event != NO_INSTANT).then_some(last_event),
            last_rearm_ms: (last_rearm != NO_INSTANT).then_some(last_rearm),
            rearm_count: self.rearm_count.load(Ordering::Relaxed),
            tap_generation: self.tap_generation.load(Ordering::Relaxed),
            tap_enabled: self.tap_enabled.load(Ordering::Relaxed),
            uptime_ms: self.now_ms(),
        }
    }

    fn lock<'a, T>(&self, mutex: &'a Mutex<T>) -> MutexGuard<'a, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
