//! The evdev capture thread: open, grab, translate, decide, forward.
//!
//! Shape of one keystroke:
//!
//! 1. `poll(2)` says which grabbed device has events. The timeout is the
//!    liveness scan interval, so a hotplug is noticed without a restart.
//! 2. The event is translated by [`crate::keymap::Translator`] — the same code
//!    `cargo test` drives with [`crate::keymap::RawKey`]s.
//! 3. A key goes to the processor. `Consumed` means the engine posted its
//!    replacement through the injector; the physical event is dropped.
//!    `PassThrough` means the compositor must see it, and since the device is
//!    grabbed the only way to show it is to write it to the virtual keyboard.
//! 4. A device that reports `POLLERR` / `ENODEV` is closed and the set is
//!    rescanned; the reopen is reported as `Degraded`, not hidden.
//!
//! The state the status snapshot reads lives in [`Shared`] and is never locked
//! for longer than one event's work; a keystroke that cannot take the lock is
//! forwarded and counted in `dropped`, never swallowed.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gokeys_core::{Config, Key, Platform};
use gokeys_platform::{Disposition, Health, KeyProcessor, Permission, Stats, TransportError};

use super::device::{self, Device};
use super::ffi;
use super::inject::{keyboard_handle, KeyboardHandle};
use crate::keymap::{Outcome, RawKey, Translator, KEY_TABLE};
use crate::liveness::{LinuxState, Liveness};

/// How long `poll` waits before the device set is re-checked.
pub const SCAN_INTERVAL_MS: u64 = 250;

/// How long the thread sleeps when it holds no device at all.
pub const IDLE_INTERVAL_MS: u64 = 500;

/// State the capture thread and the status readers share.
pub struct Shared {
    /// The hot path.
    pub(crate) inner: Mutex<Inner>,
    /// Keys that passed through because the lock was held or no processor was
    /// installed.
    pub(crate) dropped: AtomicU64,
    /// The virtual keyboard both the capture thread and the injector write to.
    pub(crate) keyboard: KeyboardHandle,
    pub(crate) stop: AtomicBool,
    pub(crate) started: Instant,
}

/// Everything one lock protects.
pub(crate) struct Inner {
    pub(crate) processor: Option<Box<dyn KeyProcessor>>,
    pub(crate) liveness: Liveness,
    pub(crate) stats: Stats,
    pub(crate) config: Config,
    pub(crate) translator: Translator,
    /// Per physical key: was its press consumed by the engine? A release is
    /// forwarded only when its press was.
    pub(crate) swallowed: [bool; KEY_TABLE],
    pub(crate) last_key: Option<Key>,
}

impl Shared {
    fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                processor: None,
                liveness: Liveness::new(),
                stats: Stats::default(),
                config: Config::legacy_defaults(Platform::Linux),
                translator: Translator::new(),
                swallowed: [false; KEY_TABLE],
                last_key: None,
            }),
            dropped: AtomicU64::new(0),
            keyboard: keyboard_handle(),
            stop: AtomicBool::new(false),
            started: Instant::now(),
        }
    }

    /// Milliseconds since the transport started.
    pub(crate) fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }
}

fn lock(shared: &Shared) -> MutexGuard<'_, Inner> {
    shared
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The capture backend: one thread, one device set, one virtual keyboard.
pub(crate) struct Capture {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// Why `start` could not set up the virtual keyboard, if it could not.
    keyboard_error: Option<String>,
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Capture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Capture")
            .field("running", &self.is_running())
            .field("devices", &self.devices())
            .field("keyboard_error", &self.keyboard_error)
            .finish()
    }
}

impl Capture {
    pub(crate) fn new() -> Self {
        Self {
            shared: Arc::new(Shared::new()),
            thread: None,
            keyboard_error: None,
        }
    }

    /// Start capturing. Idempotent, like every [`gokeys_platform::Transport`].
    ///
    /// A missing grant is *not* a start failure: the thread runs, scans, and
    /// reports `PermissionDenied` / `NoDevices`, and picks the device up when
    /// the grant or the keyboard arrives. Only a failure to spawn the thread is
    /// an error.
    pub(crate) fn start(&mut self) -> Result<(), TransportError> {
        if self.thread.is_some() {
            return Ok(());
        }
        let (ready_tx, ready_rx) = mpsc::channel();
        let state = Arc::clone(&self.shared);
        let join = thread::Builder::new()
            .name("gokeys-evdev".to_owned())
            .spawn(move || {
                capture_thread(state, ready_tx);
            })
            .map_err(|error| {
                TransportError::Os(format!("cannot spawn the evdev thread: {error}"))
            })?;

        // Wait until the first scan is done, so a status read right after
        // `start` already knows whether there is a keyboard.
        let _ = ready_rx.recv_timeout(Duration::from_secs(2));

        self.thread = Some(join);
        self.shared.stop.store(false, Ordering::Release);
        {
            let mut inner = lock(&self.shared);
            inner.liveness.start();
            inner.stats = Stats::default();
            inner.translator = Translator::new();
            inner.swallowed = [false; KEY_TABLE];
        }
        match super::inject::attach(&self.shared.keyboard) {
            Ok(()) => self.keyboard_error = None,
            Err(error) => {
                if error.raw_os_error() == Some(ffi::EACCES) {
                    lock(&self.shared).liveness.note_permission_denied();
                }
                self.keyboard_error = Some(format!("cannot create /dev/uinput: {error}"));
            }
        }
        Ok(())
    }

    /// Stop capturing and remove the virtual keyboard.
    pub(crate) fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(join) = self.thread.take() {
            let _ = join.join();
        }
        super::inject::detach(&self.shared.keyboard);
        let mut inner = lock(&self.shared);
        inner.liveness.stop();
    }

    pub(crate) fn is_running(&self) -> bool {
        self.thread.is_some()
    }

    pub(crate) fn state(&self) -> LinuxState {
        if self.thread.is_none() {
            return LinuxState::Stopped;
        }
        let now = self.shared.now_ms();
        lock(&self.shared).liveness.state(now)
    }

    pub(crate) fn health(&self) -> Health {
        if self.thread.is_none() {
            return Health::Dead(gokeys_platform::Dead::NotRunning);
        }
        let now = self.shared.now_ms();
        lock(&self.shared).liveness.health(now)
    }

    pub(crate) fn permission(&self) -> Permission {
        // Linux grants per device, not per application: readable `/dev/input`
        // is the permission the transport needs.
        match self.state() {
            LinuxState::Running | LinuxState::Reopened => Permission::Granted,
            _ => Permission::Missing,
        }
    }

    pub(crate) fn stats(&self) -> Stats {
        let mut stats = lock(&self.shared).stats.clone();
        stats.dropped = stats
            .dropped
            .saturating_add(self.shared.dropped.load(Ordering::Relaxed));
        stats
    }

    pub(crate) fn install_processor(&mut self, processor: Box<dyn KeyProcessor>) {
        lock(&self.shared).processor = Some(processor);
    }

    pub(crate) fn set_config(&mut self, config: Config) {
        lock(&self.shared).config = config;
    }

    pub(crate) fn last_key(&self) -> Option<Key> {
        lock(&self.shared).last_key
    }

    pub(crate) fn devices(&self) -> usize {
        lock(&self.shared).liveness.devices()
    }

    pub(crate) fn last_event_ms(&self) -> Option<u64> {
        lock(&self.shared).liveness.last_event_ms()
    }

    pub(crate) fn reopens(&self) -> u32 {
        lock(&self.shared).liveness.reopens()
    }

    pub(crate) fn keyboard_error(&self) -> Option<&str> {
        self.keyboard_error.as_deref()
    }

    /// A handle the daemon's processor can inject through: the same virtual
    /// keyboard this thread forwards through.
    pub(crate) fn keyboard(&self) -> KeyboardHandle {
        Arc::clone(&self.shared.keyboard)
    }
}

/// Rescan the device set and record the outcome.
fn rescan(shared: &Shared, devices: &mut Vec<Device>) {
    let scan = device::scan();
    let now = shared.now_ms();
    let had_devices = !devices.is_empty();
    *devices = scan.devices;
    let mut inner = lock(shared);
    inner.liveness.note_devices(devices.len());
    if scan.denied {
        inner.liveness.note_permission_denied();
    }
    if had_devices && !devices.is_empty() {
        // A device went away and another one is there: the reopen is visible
        // as `Degraded` for a minute instead of being silently absorbed.
        inner.liveness.note_reopen(now);
    }
    inner.stats.uptime_ms = now;
}

/// Forward one event through the virtual keyboard.
fn forward(shared: &Shared, code: u16, value: i32) {
    let guard = match shared.keyboard.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(keyboard) = guard.as_ref() {
        let _ = keyboard.forward(code, value);
    }
}

/// Answer the engine for one press and decide whether the compositor sees it.
fn handle(shared: &Shared, event: ffi::InputEvent) {
    if event.type_ != ffi::EV_KEY {
        return;
    }
    let code = usize::from(event.code);
    if code >= KEY_TABLE {
        // Outside the table this crate tracks: forward it untouched rather than
        // guess at the key.
        forward(shared, event.code, event.value);
        return;
    }
    let now = shared.now_ms();
    let raw = RawKey {
        code: event.code,
        value: event.value,
    };
    let forwarded: Option<i32> = match shared.inner.try_lock() {
        Ok(mut inner) => match inner.translator.feed(raw) {
            Outcome::Modifier => Some(event.value),
            Outcome::Release => (!inner.swallowed[code]).then_some(0),
            Outcome::Key(key) => {
                inner.liveness.note_event(now);
                inner.stats.observe_event(now);
                inner.stats.uptime_ms = now;
                inner.last_key = Some(key);
                let started = Instant::now();
                let consumed = match inner.processor.as_mut() {
                    Some(processor) => processor.process(key) == Disposition::Consumed,
                    None => {
                        inner.stats.dropped = inner.stats.dropped.saturating_add(1);
                        false
                    }
                };
                inner
                    .stats
                    .observe_latency(started.elapsed().as_micros().min(u128::from(u32::MAX)) as u32);
                inner.swallowed[code] = consumed;
                (!consumed).then_some(event.value)
            }
        },
        Err(_) => {
            // Never wait on the status reader: the key is the user's, so it
            // goes through and the drop is counted.
            shared.dropped.fetch_add(1, Ordering::Relaxed);
            Some(event.value)
        }
    };
    if let Some(value) = forwarded {
        forward(shared, event.code, value);
    }
}

/// The capture thread.
fn capture_thread(shared: Arc<Shared>, ready: mpsc::Sender<()>) {
    let mut devices: Vec<Device> = Vec::new();
    rescan(&shared, &mut devices);
    let _ = ready.send(());
    let mut buffer = [ffi::InputEvent::default(); 64];

    while !shared.stop.load(Ordering::Acquire) {
        let mut pollfds: Vec<ffi::PollFd> = devices
            .iter()
            .map(|device| ffi::PollFd {
                fd: device.fd(),
                events: ffi::POLLIN,
                revents: 0,
            })
            .collect();

        if pollfds.is_empty() {
            // Nothing to read: look again shortly, so a granted permission or a
            // plugged keyboard is picked up without a restart.
            thread::sleep(Duration::from_millis(IDLE_INTERVAL_MS));
            rescan(&shared, &mut devices);
            continue;
        }

        // SAFETY: `pollfds` is a live, correctly-sized array of `pollfd`.
        let count = unsafe {
            ffi::poll(
                pollfds.as_mut_ptr(),
                pollfds.len() as std::ffi::c_ulong,
                SCAN_INTERVAL_MS as std::ffi::c_int,
            )
        };
        if count < 0 {
            if ffi::errno() == ffi::EINTR {
                continue;
            }
            rescan(&shared, &mut devices);
            continue;
        }
        if count == 0 {
            continue;
        }

        let mut broken = false;
        for (index, descriptor) in pollfds.iter().enumerate() {
            if descriptor.revents == 0 {
                continue;
            }
            if descriptor.revents & (ffi::POLLERR | ffi::POLLHUP | ffi::POLLNVAL) != 0 {
                broken = true;
                continue;
            }
            let Some(device) = devices.get(index) else {
                continue;
            };
            match device.read(&mut buffer) {
                Ok(0) => {}
                Ok(read) => {
                    for event in &buffer[..read] {
                        handle(&shared, *event);
                    }
                }
                Err(_) => broken = true,
            }
        }
        if broken {
            rescan(&shared, &mut devices);
        }
    }

    // Dropping the devices releases their grabs; the kernel hands the physical
    // keyboards back even if this process is killed, which is why an evdev
    // backend cannot leave the user without a keyboard.
    devices.clear();
}
