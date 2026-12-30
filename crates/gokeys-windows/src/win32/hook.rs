//! The hook thread, the hook procedure, and the liveness probe.
//!
//! One dedicated thread installs `WH_KEYBOARD_LL`, pumps messages, and answers
//! a `WM_TIMER` watchdog every [`TICK_MS`]. The hook procedure runs on that
//! same thread, inside the message pump, and must return in single-digit
//! microseconds (`docs/01-liveness.md` §6 rules 1 and 6):
//!
//! * it allocates nothing;
//! * it never waits: the shared state is behind a `try_lock`, and a key that
//!   arrives while the lock is held is passed through and counted in `dropped`,
//!   never swallowed;
//! * it ignores its own injected events by [`MARKER`], so a `SendInput`
//!   replacement is never fed back into the engine.
//!
//! Windows silently removes a hook that misses its budget, and offers no way to
//! ask (`docs/03-platform-migration.md` §5.2). The watchdog therefore proves
//! liveness with a marked `VK_F24` probe and reinstalls the hook when the probe
//! does not come back; [`crate::liveness`] holds that state machine.

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use gokeys_core::{AppId, Config, Key, Platform};
use gokeys_platform::{Disposition, KeyProcessor, Stats};

use super::ffi;
use super::inject::{key_input, MARKER};
use crate::keymap::{self, RawKey};
use crate::liveness::{target_out_of_reach, Heartbeat, WindowsState};

/// How often the hook thread wakes to run the watchdog.
pub const TICK_MS: u64 = 250;

/// `VK_SHIFT`, `VK_CONTROL`, `VK_MENU`, `VK_CAPITAL`, `VK_LWIN`, `VK_RWIN`:
/// the keys whose state the hook reads for every event.
const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_CAPITAL: i32 = 0x14;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;

/// State the hook procedure and the watchdog share.
pub(crate) struct Shared {
    /// The hot path: processor, liveness, counters. Never locked by the
    /// callback for longer than one key's work.
    pub(crate) inner: Mutex<Inner>,
    /// Keys that passed through because the lock was held.
    pub(crate) dropped: AtomicU64,
    /// Set by the hook procedure when it sees a liveness probe.
    pub(crate) probe_seen: AtomicBool,
    /// `GetTickCount64` at start: the heartbeat's zero.
    pub(crate) origin: AtomicU64,
}

/// The state one lock protects.
pub(crate) struct Inner {
    /// The daemon's hot path; `None` means the transport was started without
    /// one, which passes every key through and is counted.
    pub(crate) processor: Option<Box<dyn KeyProcessor>>,
    pub(crate) live: Heartbeat,
    pub(crate) stats: Stats,
    pub(crate) config: Config,
    pub(crate) last_key: Option<Key>,
}

/// The published shared state, as the hook procedure finds it.
///
/// The pointer is published before the thread starts and cleared after it is
/// joined, so a callback can only ever see a live allocation.
static SHARED: AtomicPtr<Shared> = AtomicPtr::new(std::ptr::null_mut());

/// The installed hook, replaced by the watchdog when it is silently removed.
static HOOK: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

impl Shared {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                processor: None,
                live: Heartbeat::new(),
                stats: Stats::default(),
                config: Config::legacy_defaults(Platform::Windows),
                last_key: None,
            }),
            dropped: AtomicU64::new(0),
            probe_seen: AtomicBool::new(false),
            origin: AtomicU64::new(0),
        }
    }

    /// Milliseconds since the transport started.
    pub(crate) fn uptime_ms(&self) -> u64 {
        // SAFETY: `GetTickCount64` has no preconditions.
        let now = unsafe { ffi::GetTickCount64() };
        now.saturating_sub(self.origin.load(Ordering::Acquire))
    }
}

fn shared() -> Option<&'static Shared> {
    let pointer = SHARED.load(Ordering::Acquire);
    if pointer.is_null() {
        None
    } else {
        // SAFETY: the pointer is only published while the `Arc<Shared>` the
        // transport holds is alive, and cleared after the hook thread is
        // joined, so no callback can outlive it.
        Some(unsafe { &*pointer })
    }
}

fn next(code: i32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: forwarding the values the OS handed us.
    unsafe { ffi::CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// The hook procedure. `code < 0` means "no event, call the next hook".
///
/// SAFETY: `lparam` is a `KBDLLHOOKSTRUCT` for `code == HC_ACTION`, as
/// documented for low-level hooks, and it is only read, never stored.
unsafe extern "system" fn hook_proc(code: i32, wparam: usize, lparam: isize) -> isize {
    if code < ffi::HC_ACTION {
        return next(code, wparam, lparam);
    }
    let keyboard = &*(lparam as *const ffi::KBDLLHOOKSTRUCT);
    if keyboard.dwExtraInfo == MARKER {
        // Our own injection or the liveness probe: never input, never shown to
        // an application.
        if keyboard.vkCode == ffi::VK_F24 {
            if let Some(state) = shared() {
                state.probe_seen.store(true, Ordering::Release);
            }
        }
        return 1;
    }
    if keyboard.flags & ffi::LLKHF_INJECTED != 0 {
        // Somebody else's injection: not typing, leave it alone.
        return next(code, wparam, lparam);
    }
    if wparam != ffi::WM_KEYDOWN && wparam != ffi::WM_SYSKEYDOWN {
        // Key-ups carry no engine work; they always pass through.
        return next(code, wparam, lparam);
    }
    let Some(state) = shared() else {
        return next(code, wparam, lparam);
    };
    let Some(key) = keymap::translate(raw_key(keyboard)) else {
        // A modifier or CapsLock: state, not a keystroke.
        return next(code, wparam, lparam);
    };

    let started = Instant::now();
    let consumed = match state.inner.try_lock() {
        Ok(mut inner) => {
            let now = state.uptime_ms();
            inner.live.note_event(now);
            inner.stats.observe_event(now);
            inner.stats.uptime_ms = now;
            inner.last_key = Some(key);
            let disposition = match inner.processor.as_mut() {
                Some(processor) => processor.process(key),
                None => {
                    // Started without a processor: a wiring bug, so a key is
                    // never swallowed for nobody.
                    inner.stats.dropped = inner.stats.dropped.saturating_add(1);
                    Disposition::PassThrough
                }
            };
            inner
                .stats
                .observe_latency(started.elapsed().as_micros().min(u32::MAX as u128) as u32);
            disposition == Disposition::Consumed
        }
        Err(_) => {
            state.dropped.fetch_add(1, Ordering::Relaxed);
            false
        }
    };
    if consumed {
        1
    } else {
        next(code, wparam, lparam)
    }
}

/// The modifier and CapsLock state of one event. Cheap by design: `GetKeyState`
/// reads the thread's cached keyboard state instead of asking the keyboard.
fn raw_key(keyboard: &ffi::KBDLLHOOKSTRUCT) -> RawKey {
    let down = |vk: i32| {
        // SAFETY: `GetKeyState` has no preconditions.
        unsafe { ffi::GetKeyState(vk) < 0 }
    };
    RawKey {
        vk: keyboard.vkCode,
        scan: keyboard.scanCode,
        shift: down(VK_SHIFT),
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
        win: down(VK_LWIN) || down(VK_RWIN),
        // SAFETY: `GetKeyState` has no preconditions; the low bit of CapsLock is
        // its toggle state (the high bit is only "pressed right now").
        caps: unsafe { ffi::GetKeyState(VK_CAPITAL) & 1 == 1 },
    }
}

fn install() -> ffi::HHOOK {
    // SAFETY: `GetModuleHandleW(NULL)` returns this process's module, which is
    // the `hInstance` a low-level hook wants.
    let module = unsafe { ffi::GetModuleHandleW(std::ptr::null()) };
    // SAFETY: `hook_proc` is a `HOOKPROC`, and a global hook passes a null
    // thread id.
    unsafe { ffi::SetWindowsHookExW(ffi::WH_KEYBOARD_LL, Some(hook_proc), module, 0) }
}

/// Replace the hook, because the watchdog concluded it is gone.
fn reinstall() -> bool {
    let previous = HOOK.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !previous.is_null() {
        // SAFETY: `previous` is a hook this thread installed.
        unsafe { ffi::UnhookWindowsHookEx(previous) };
    }
    let hook = install();
    if hook.is_null() {
        return false;
    }
    HOOK.store(hook, Ordering::Release);
    true
}

/// Send the liveness probe: one marked `VK_F24` press.
fn send_probe() {
    let events = [
        key_input(ffi::VK_F24 as u16, 0, 0),
        key_input(ffi::VK_F24 as u16, 0, ffi::KEYEVENTF_KEYUP),
    ];
    // SAFETY: a live array of `INPUT`s of the documented size.
    unsafe {
        ffi::SendInput(
            events.len() as u32,
            events.as_ptr(),
            std::mem::size_of::<ffi::INPUT>() as i32,
        )
    };
}

/// One watchdog tick: prove the hook, reinstall it when it is gone, and record
/// whether the foreground window is out of the transport's reach.
fn tick(state: &Shared) {
    let now = state.uptime_ms();
    let elevated = !foreground_reachable();
    let probe_seen = state.probe_seen.swap(false, Ordering::AcqRel);
    let Ok(mut inner) = state.inner.try_lock() else {
        // The callback is using the state; the next tick is 250 ms away.
        return;
    };
    inner.stats.uptime_ms = now;
    inner.live.set_elevated_target(elevated);
    if probe_seen {
        inner.live.note_probe_seen();
    } else if inner.live.probe_overdue(now) {
        inner.live.note_probe_lost();
        if reinstall() {
            inner.live.note_reinstall(now);
            inner.stats.observe_recreate(now);
        } else {
            inner.live.note_reinstall_failed();
        }
    }
    if inner.live.needs_probe(now) {
        inner.live.begin_probe(now);
        send_probe();
    }
}

/// The hook thread: install, pump, and answer the watchdog.
fn hook_thread(state: Arc<Shared>, ready: mpsc::Sender<Result<u32, String>>) {
    // Held for the life of the thread: the hook procedure finds the state
    // through `SHARED`, and this keeps the allocation alive until the thread is
    // joined.
    let _alive = state;
    // SAFETY: thread id for `PostThreadMessageW`; no preconditions.
    let thread_id = unsafe { ffi::GetCurrentThreadId() };
    let hook = install();
    if hook.is_null() {
        // SAFETY: `GetLastError` reports the failure the API just returned.
        let error = unsafe { ffi::GetLastError() };
        let _ = ready.send(Err(format!("SetWindowsHookExW failed (error {error})")));
        return;
    }
    HOOK.store(hook, Ordering::Release);
    // SAFETY: a thread timer; a null window handle posts `WM_TIMER` to this
    // thread's queue.
    let timer = unsafe {
        ffi::SetTimer(
            std::ptr::null_mut(),
            0,
            TICK_MS as u32,
            std::ptr::null::<std::ffi::c_void>(),
        )
    };
    if timer == 0 {
        let _ = ready.send(Err(
            "SetTimer failed: no watchdog on the hook thread".to_owned()
        ));
        // SAFETY: this thread installed the hook.
        unsafe { ffi::UnhookWindowsHookEx(hook) };
        return;
    }
    let _ = ready.send(Ok(thread_id));

    let mut message = ffi::MSG::default();
    loop {
        // A low-level hook is delivered while this thread waits in `GetMessage`,
        // which is why the transport owns the thread instead of borrowing one.
        // SAFETY: a live `MSG` and a null window filter.
        let result = unsafe { ffi::GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
        if result <= 0 {
            break;
        }
        if message.message == ffi::WM_TIMER {
            if let Some(state) = shared() {
                tick(state);
            }
        }
    }

    // SAFETY: `KillTimer` on the thread that made the timer; the hook is this
    // thread's own.
    unsafe {
        ffi::KillTimer(std::ptr::null_mut(), 0);
    }
    let hook = HOOK.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !hook.is_null() {
        // SAFETY: hook installed above by this thread.
        unsafe { ffi::UnhookWindowsHookEx(hook) };
    }
}

/// What a running hook thread looks like to the transport.
struct Running {
    thread_id: u32,
    join: JoinHandle<()>,
}

/// The Windows capture backend: one hook thread, published state, watchdog.
pub(crate) struct Hooks {
    pub(crate) shared: Arc<Shared>,
    running: Option<Running>,
    /// The last start failure, so health can say why the hook is not there.
    last_error: Option<String>,
}

impl Hooks {
    pub(crate) fn new() -> Self {
        Self {
            shared: Arc::new(Shared::new()),
            running: None,
            last_error: None,
        }
    }

    /// Start the hook thread, or re-arm the running one.
    ///
    /// Idempotent: starting a running transport re-checks the hook instead of
    /// failing, matching [`gokeys_platform::Transport::start`].
    pub(crate) fn start(&mut self) -> Result<(), gokeys_platform::TransportError> {
        use gokeys_platform::TransportError;
        if self.running.is_some() {
            // Nothing to re-install: the watchdog owns that. Report the state.
            return Ok(());
        }
        // SAFETY: no preconditions; this is the heartbeat's zero.
        let origin = unsafe { ffi::GetTickCount64() };
        self.shared.origin.store(origin, Ordering::Release);
        {
            let mut inner = lock(&self.shared);
            inner.live.start(0);
            inner.stats = Stats::default();
        }
        SHARED.store(Arc::as_ptr(&self.shared).cast_mut(), Ordering::Release);

        let state = Arc::clone(&self.shared);
        let (ready_tx, ready_rx) = mpsc::channel();
        let join = match thread::Builder::new()
            .name("gokeys-hook".to_owned())
            .spawn(move || hook_thread(state, ready_tx))
        {
            Ok(join) => join,
            Err(error) => {
                SHARED.store(std::ptr::null_mut(), Ordering::Release);
                let message = format!("cannot spawn the hook thread: {error}");
                self.fail(message.clone());
                return Err(TransportError::Os(message));
            }
        };
        match ready_rx.recv() {
            Ok(Ok(thread_id)) => {
                self.running = Some(Running { thread_id, join });
                self.last_error = None;
                Ok(())
            }
            Ok(Err(message)) => {
                SHARED.store(std::ptr::null_mut(), Ordering::Release);
                let _ = join.join();
                self.fail(message.clone());
                Err(TransportError::Os(message))
            }
            Err(_) => {
                SHARED.store(std::ptr::null_mut(), Ordering::Release);
                let _ = join.join();
                let message = "the hook thread died before installing".to_owned();
                self.fail(message.clone());
                Err(TransportError::Os(message))
            }
        }
    }

    fn fail(&mut self, message: String) {
        self.last_error = Some(message);
        let mut inner = lock(&self.shared);
        inner.live.stop();
    }

    /// Stop capturing and release the hook.
    pub(crate) fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            // SAFETY: a thread this transport spawned; `WM_QUIT` ends its pump.
            unsafe {
                ffi::PostThreadMessageW(running.thread_id, ffi::WM_QUIT, 0, 0);
            }
            let _ = running.join.join();
            SHARED.store(std::ptr::null_mut(), Ordering::Release);
            let mut inner = lock(&self.shared);
            inner.live.stop();
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn install_processor(&mut self, processor: Box<dyn KeyProcessor>) {
        lock(&self.shared).processor = Some(processor);
    }

    pub(crate) fn set_config(&mut self, config: Config) {
        lock(&self.shared).config = config;
    }

    pub(crate) fn stats(&self) -> Stats {
        let mut stats = lock(&self.shared).stats.clone();
        stats.dropped = stats
            .dropped
            .saturating_add(self.shared.dropped.load(Ordering::Relaxed));
        stats
    }

    pub(crate) fn health(&self) -> gokeys_platform::Health {
        use gokeys_platform::{Dead, Health};
        if self.running.is_none() {
            return if self.last_error.is_some() {
                Health::Dead(Dead::PlatformRefused)
            } else {
                Health::Dead(Dead::NotRunning)
            };
        }
        let now = self.shared.uptime_ms();
        lock(&self.shared).live.health(now)
    }

    pub(crate) fn state(&self) -> WindowsState {
        if self.running.is_none() {
            return WindowsState::Stopped;
        }
        let now = self.shared.uptime_ms();
        lock(&self.shared).live.state(now)
    }

    pub(crate) fn permission(&self) -> gokeys_platform::Permission {
        // Windows asks the user for nothing per application: capture is usable
        // exactly when a normal-integrity hook is installed in an interactive
        // session. Elevated *targets* are a health state, not a permission.
        if self.running.is_some() {
            gokeys_platform::Permission::Granted
        } else {
            gokeys_platform::Permission::Missing
        }
    }

    pub(crate) fn last_key(&self) -> Option<Key> {
        lock(&self.shared).last_key
    }

    pub(crate) fn foreground_app(&self) -> Option<AppId> {
        // Only a running transport can name the window it is capturing for.
        self.running.as_ref()?;
        foreground_exe()
    }

    /// The last start failure, for the log.
    pub(crate) fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }
}

impl Default for Hooks {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Hooks {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Hooks")
            .field("running", &self.is_running())
            .field("state", &self.state())
            .field("last_error", &self.last_error)
            .finish()
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        self.stop();
    }
}

fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Inner> {
    // A panic while holding this lock would poison it; the state is a snapshot
    // of counters, so recovering the data is strictly better than panicking the
    // transport.
    shared
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The executable name of the foreground window's process, as the legacy app
/// keyed its smart switch (`docs/03-platform-migration.md` §5.2).
pub fn foreground_exe() -> Option<AppId> {
    let pid = foreground_pid()?;
    let path = process_image_name(pid)?;
    let name = path.rsplit(['\\', '/']).next()?;
    if name.is_empty() {
        None
    } else {
        Some(AppId::new(name))
    }
}

fn foreground_pid() -> Option<u32> {
    // SAFETY: `GetForegroundWindow` has no preconditions and may return null.
    unsafe {
        let window = ffi::GetForegroundWindow();
        if window.is_null() {
            return None;
        }
        let mut pid = 0_u32;
        ffi::GetWindowThreadProcessId(window, &mut pid);
        (pid != 0).then_some(pid)
    }
}

fn process_image_name(pid: u32) -> Option<String> {
    // SAFETY: handles are checked before use and closed on every path.
    unsafe {
        let process = ffi::OpenProcess(ffi::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0_u16; 512];
        let mut size = buffer.len() as u32;
        let ok = ffi::QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
        ffi::CloseHandle(process);
        if ok == 0 || size == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buffer[..size as usize]))
    }
}

fn process_elevated(pid: u32) -> Option<bool> {
    // SAFETY: every handle is checked and closed before returning.
    unsafe {
        let process = ffi::OpenProcess(ffi::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let elevated = token_elevated(process);
        ffi::CloseHandle(process);
        elevated
    }
}

fn current_process_elevated() -> Option<bool> {
    // SAFETY: the pseudo-handle from `GetCurrentProcess` must not be closed;
    // the token handle is.
    unsafe { token_elevated(ffi::GetCurrentProcess()) }
}

fn token_elevated(process: ffi::HANDLE) -> Option<bool> {
    // SAFETY: `process` is a handle with query rights; the token handle is
    // closed here, the process handle belongs to the caller.
    unsafe {
        let mut token: ffi::HANDLE = std::ptr::null_mut();
        if ffi::OpenProcessToken(process, ffi::TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut elevation = ffi::TOKEN_ELEVATION::default();
        let mut returned = 0_u32;
        let ok = ffi::GetTokenInformation(
            token,
            ffi::TOKEN_ELEVATION_CLASS,
            (&mut elevation as *mut ffi::TOKEN_ELEVATION).cast(),
            std::mem::size_of::<ffi::TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        ffi::CloseHandle(token);
        (ok != 0).then_some(elevation.TokenIsElevated != 0)
    }
}

/// Whether the foreground window can receive this transport's injection.
///
/// A normal-integrity process cannot inject into a higher-integrity one, and
/// Windows does not report the failure: the keys land, the Vietnamese never
/// appears (`docs/03-platform-migration.md` §5.2). That is surfaced as
/// `Degraded(PartialCapture)` instead of being left for the user to discover.
pub fn foreground_reachable() -> bool {
    let own = current_process_elevated();
    let target = foreground_pid().and_then(process_elevated);
    !target_out_of_reach(own, target)
}
