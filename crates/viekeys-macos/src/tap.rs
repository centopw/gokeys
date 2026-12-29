//! The event tap: creation, callback, watchdog timer and re-arm.
//!
//! `docs/01-liveness.md` §6 rules 1-3, 6, 10, 13 are implemented here:
//!
//! * the tap, its run loop source and its timer are created and owned by one
//!   dedicated thread (`viekeys-tap`), never the AppKit main loop;
//! * the callback allocates nothing, takes no lock a UI thread can hold (it
//!   `try_lock`s the processor and passes the key through if the lock is busy),
//!   and does no AppKit/`NSWorkspace`/filesystem work;
//! * `kCGEventTapDisabledByTimeout` and `kCGEventTapDisabledByUserInput` are
//!   handled in the callback: `CGEventTapEnable` immediately, counted, and
//!   verified by the one-second watchdog;
//! * a one-second timer asks the OS whether the tap is enabled and re-enables or
//!   recreates it with capped backoff — "the handle exists" is never treated as
//!   "the tap works";
//! * frontmost application and permission are snapshotted by a separate poller
//!   thread into atomics the callback only reads.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use viekeys_core::{Code, Key, Modifiers};
use viekeys_platform::stats::LATENCY_BUDGET_US;
use viekeys_platform::watchdog::{ReArm, TapControl, Watchdog, DEFAULT_BACKOFF};
use viekeys_platform::{Dead, Degraded, Disposition, Health, KeyProcessor, TransportError};

use crate::ffi;
use crate::frontmost;
use crate::inject_cg::EVENT_MARKER;
use crate::permission::MacPermission;
use crate::shared::Shared;

/// How long the poller waits between snapshots.
const POLL_INTERVAL: Duration = Duration::from_millis(1_000);

/// Every Nth poll re-checks permission (5 s, `docs/01-liveness.md` §6 rule 4).
const PERMISSION_POLL_TICKS: u32 = 5;

/// Everything the tap callbacks need. Lives in a `Box` for the life of the run
/// loop, so the raw pointer handed to Core Graphics stays valid.
struct TapState {
    shared: Arc<Shared>,
    processor: Mutex<Box<dyn KeyProcessor>>,
    watchdog: Watchdog,
    handle: TapHandle,
    layout: LayoutCache,
    /// Last foreground generation this callback acted on.
    seen_foreground: u64,
    /// Must outlive the timer: CoreFoundation copies `info` out of it.
    timer_context: ffi::CFRunLoopTimerContext,
}

/// The CGEventTap handle as the watchdog sees it.
///
/// `recreate` builds a new tap with the same callback and user info, swaps the
/// run loop source, and releases the old port: the documented recovery when
/// `CGEventTapEnable` no longer revives a session tap.
struct TapHandle {
    tap: ffi::CGEventTapRef,
    source: ffi::CFRunLoopSourceRef,
    run_loop: ffi::CFRunLoopRef,
    info: *mut std::ffi::c_void,
    callback: ffi::CGEventTapCallBack,
}

impl TapControl for TapHandle {
    fn is_valid(&self) -> bool {
        !self.tap.is_null() && unsafe { ffi::CFMachPortIsValid(self.tap) }
    }

    fn is_enabled(&self) -> bool {
        !self.tap.is_null() && unsafe { ffi::CGEventTapIsEnabled(self.tap) }
    }

    fn enable(&mut self) -> bool {
        if self.tap.is_null() {
            return false;
        }
        unsafe { ffi::CGEventTapEnable(self.tap, true) };
        true
    }

    fn recreate(&mut self) -> bool {
        let tap = unsafe { create_tap(self.callback, self.info) };
        if tap.is_null() {
            return false;
        }
        let source = unsafe { ffi::CFMachPortCreateRunLoopSource(std::ptr::null_mut(), tap, 0) };
        if source.is_null() {
            unsafe { ffi::CFRelease(tap) };
            return false;
        }
        unsafe {
            if !self.source.is_null() {
                ffi::CFRunLoopRemoveSource(self.run_loop, self.source, ffi::kCFRunLoopDefaultMode);
                ffi::CFRelease(self.source);
            }
            if !self.tap.is_null() {
                ffi::CFRelease(self.tap);
            }
            ffi::CFRunLoopAddSource(self.run_loop, source, ffi::kCFRunLoopDefaultMode);
            ffi::CGEventTapEnable(tap, true);
        }
        self.tap = tap;
        self.source = source;
        true
    }
}

/// The keyboard layout, cached so the callback can translate a keycode without
/// touching Text Services (`docs/01-liveness.md` §6 rule 6).
struct LayoutCache {
    source: ffi::CFTypeRef,
    data: *const std::ffi::c_void,
    len: usize,
}

impl LayoutCache {
    fn new() -> Self {
        Self {
            source: std::ptr::null(),
            data: std::ptr::null(),
            len: 0,
        }
    }

    /// Re-read the current keyboard layout. Called from the watchdog timer on
    /// the tap thread, never from the callback.
    fn refresh(&mut self) {
        unsafe {
            if !self.source.is_null() {
                ffi::CFRelease(self.source);
            }
            self.source = ffi::TISCopyCurrentKeyboardLayoutInputSource();
            if self.source.is_null() {
                self.data = std::ptr::null();
                self.len = 0;
                return;
            }
            let data =
                ffi::TISGetInputSourceProperty(self.source, ffi::kTISPropertyUnicodeKeyLayoutData);
            if data.is_null() {
                self.data = std::ptr::null();
                self.len = 0;
                return;
            }
            self.data = ffi::CFDataGetBytePtr(data).cast();
            self.len = usize::try_from(ffi::CFDataGetLength(data)).unwrap_or(0);
        }
    }

    /// Translate a virtual keycode with the cached layout, falling back to the
    /// US ANSI table when the layout has no data (the callback's last resort).
    fn translate(&self, keycode: u16, flags: u64) -> Option<char> {
        let shift = flags & ffi::K_CG_EVENT_FLAG_MASK_SHIFT != 0;
        if self.data.is_null() || self.len == 0 {
            return us_char(keycode, shift);
        }
        let mut dead_key_state: u32 = 0;
        let mut utf16 = [0u16; 8];
        let mut actual: usize = 0;
        let status = unsafe {
            ffi::UCKeyTranslate(
                self.data,
                keycode,
                ffi::K_UC_KEY_ACTION_DOWN,
                u32::try_from((flags >> 8) & 0xFF).unwrap_or(0),
                u32::from(ffi::LMGetKbdType()),
                0,
                &mut dead_key_state,
                utf16.len(),
                &mut actual,
                utf16.as_mut_ptr(),
            )
        };
        if status == 0 && actual > 0 {
            if let Some(character) = char::from_u32(u32::from(utf16[0])) {
                return Some(character);
            }
        }
        us_char(keycode, shift)
    }
}

impl Drop for LayoutCache {
    fn drop(&mut self) {
        if !self.source.is_null() {
            unsafe { ffi::CFRelease(self.source) };
        }
    }
}

/// US ANSI fallback table: keycode to the character it types.
fn us_char(keycode: u16, shift: bool) -> Option<char> {
    let (plain, shifted) = match keycode {
        0 => ('a', 'A'),
        1 => ('s', 'S'),
        2 => ('d', 'D'),
        3 => ('f', 'F'),
        4 => ('h', 'H'),
        5 => ('g', 'G'),
        6 => ('z', 'Z'),
        7 => ('x', 'X'),
        8 => ('c', 'C'),
        9 => ('v', 'V'),
        11 => ('b', 'B'),
        12 => ('q', 'Q'),
        13 => ('w', 'W'),
        14 => ('e', 'E'),
        15 => ('r', 'R'),
        16 => ('y', 'Y'),
        17 => ('t', 'T'),
        18 => ('1', '!'),
        19 => ('2', '@'),
        20 => ('3', '#'),
        21 => ('4', '$'),
        22 => ('6', '^'),
        23 => ('5', '%'),
        24 => ('=', '+'),
        25 => ('9', '('),
        26 => ('7', '&'),
        27 => ('-', '_'),
        28 => ('8', '*'),
        29 => ('0', ')'),
        30 => (']', '}'),
        31 => ('o', 'O'),
        32 => ('u', 'U'),
        33 => ('[', '{'),
        34 => ('i', 'I'),
        35 => ('p', 'P'),
        37 => ('l', 'L'),
        38 => ('j', 'J'),
        39 => ('\'', '"'),
        40 => ('k', 'K'),
        41 => (';', ':'),
        42 => ('\\', '|'),
        43 => (',', '<'),
        44 => ('/', '?'),
        45 => ('n', 'N'),
        46 => ('m', 'M'),
        47 => ('.', '>'),
        50 => ('`', '~'),
        _ => return None,
    };
    Some(if shift { shifted } else { plain })
}

/// Create a session-level, head-inserted, modifying tap.
unsafe fn create_tap(
    callback: ffi::CGEventTapCallBack,
    info: *mut std::ffi::c_void,
) -> ffi::CGEventTapRef {
    let mask = (1u64 << ffi::K_CG_EVENT_KEY_DOWN)
        | (1u64 << ffi::K_CG_EVENT_KEY_UP)
        | (1u64 << ffi::K_CG_EVENT_FLAGS_CHANGED);
    unsafe {
        ffi::CGEventTapCreate(
            ffi::K_CG_SESSION_EVENT_TAP,
            ffi::K_CG_HEAD_INSERT_EVENT_TAP,
            ffi::K_CG_EVENT_TAP_OPTION_DEFAULT,
            mask,
            Some(callback),
            info,
        )
    }
}

impl TapState {
    /// True when this event was posted by our own injector.
    fn is_own_event(&self, event: ffi::CGEventRef) -> bool {
        unsafe {
            ffi::CGEventGetIntegerValueField(event, ffi::K_CG_EVENT_SOURCE_USER_DATA)
                == EVENT_MARKER
        }
    }

    fn key_from_event(&self, event: ffi::CGEventRef) -> Key {
        let keycode = unsafe {
            ffi::CGEventGetIntegerValueField(event, ffi::K_CG_KEYBOARD_EVENT_KEYCODE)
                .clamp(0, i64::from(u16::MAX)) as u16
        };
        let flags = unsafe { ffi::CGEventGetFlags(event) };
        let mods = Modifiers {
            ctrl: flags & ffi::K_CG_EVENT_FLAG_MASK_CONTROL != 0,
            alt: flags & ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE != 0,
            shift: flags & ffi::K_CG_EVENT_FLAG_MASK_SHIFT != 0,
            cmd: flags & ffi::K_CG_EVENT_FLAG_MASK_COMMAND != 0,
        };
        let caps = flags & ffi::K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT != 0;
        let code = match keycode {
            ffi::KVK_SPACE => Code::Space,
            ffi::KVK_DELETE => Code::Backspace,
            ffi::KVK_RETURN | 76 => Code::Return,
            ffi::KVK_TAB => Code::Tab,
            ffi::KVK_ESCAPE => Code::Escape,
            ffi::KVK_LEFT => Code::Left,
            ffi::KVK_RIGHT => Code::Right,
            ffi::KVK_UP => Code::Up,
            ffi::KVK_DOWN => Code::Down,
            other => match self.layout.translate(other, flags) {
                Some(character) => Code::Char(character),
                None => Code::Unknown(u32::from(other)),
            },
        };
        Key { code, caps, mods }
    }

    /// Return value for a key event: `null` swallows it, `event` lets the OS
    /// type it. Swallowing only ever happens after a successful post.
    fn on_key(&mut self, event: ffi::CGEventRef) -> ffi::CGEventRef {
        if self.is_own_event(event) {
            // Our own synthetic output: never a user key, never re-processed.
            return event;
        }
        self.shared.observe_event();

        if !self.shared.permission_usable() {
            // Never type into the void and never swallow without permission.
            return event;
        }

        let key = self.key_from_event(event);
        if key.mods.is_shortcut() {
            // Command/control/option chords belong to the application. The
            // engine must not see them: they are not text.
            return event;
        }

        // A word belongs to the field it started in. Without this, the first
        // word typed in the app you just switched to is composed on top of the
        // previous app's leftovers and comes out raw.
        let generation = self.shared.foreground_generation();
        if generation != self.seen_foreground {
            self.seen_foreground = generation;
            if let Ok(mut processor) = self.processor.try_lock() {
                processor.note_foreground();
            }
        }

        let started = Instant::now();
        let disposition = match self.processor.try_lock() {
            Ok(mut processor) => processor.process(key),
            Err(_) => {
                // A busy processor must not delay this callback: the OS would
                // disable the tap. Pass the key through and count it.
                self.shared.note_dropped();
                return event;
            }
        };
        let elapsed_us = u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX);
        self.shared.note_latency(elapsed_us);
        if u64::from(elapsed_us) > u64::from(LATENCY_BUDGET_US) {
            // Bounded work is the contract; this counter is how a violation
            // becomes visible instead of silently costing us the tap.
            self.shared.set_error(format!(
                "callback took {elapsed_us} us for one key (budget {LATENCY_BUDGET_US} us)"
            ));
        }

        match disposition {
            Disposition::Consumed => std::ptr::null_mut(),
            Disposition::PassThrough => event,
        }
    }

    /// The OS disabled the tap and told us in-band. Re-enable now; the watchdog
    /// verifies and escalates if this does not stick.
    fn on_disabled(&mut self) {
        self.watchdog.note_disable_event();
        self.shared.note_rearm(false);
        let enabled = {
            unsafe { ffi::CGEventTapEnable(self.handle.tap, true) };
            self.handle.is_enabled()
        };
        self.shared.set_tap_enabled(enabled);
        self.shared.set_health(if enabled {
            Health::Degraded(Degraded::TapReinstalled)
        } else {
            Health::Dead(Dead::TapDisabled)
        });
    }

    /// One watchdog tick: permission gate, re-arm decision, health, snapshot.
    fn on_tick(&mut self) {
        let now = self.shared.now_ms();
        let permission = self.shared.permission();
        if !permission.is_usable() {
            self.shared.set_tap_enabled(self.handle.is_enabled());
            self.shared
                .set_health(Health::Dead(Dead::Permission(permission)));
            return;
        }

        let action = self.watchdog.tick(&mut self.handle, now);
        match action {
            ReArm::Healthy => self.shared.clear_error(),
            ReArm::ReEnabled => {
                self.shared.note_rearm(false);
                self.shared.clear_error();
            }
            ReArm::Recreated { generation } => {
                self.shared.note_rearm(true);
                self.shared.set_generation(generation);
                let _ = self.handle.enable();
                self.shared.clear_error();
            }
            ReArm::Wait { retry_in_ms } => {
                self.shared.set_error(format!(
                    "tap still disabled; next recreate attempt in {retry_in_ms} ms"
                ));
            }
            ReArm::Failed {
                attempt,
                retry_in_ms,
            } => {
                self.shared.set_error(format!(
                    "tap disabled; enable failed, recreate attempt {attempt} in {retry_in_ms} ms"
                ));
            }
        }

        self.shared.set_tap_enabled(self.handle.is_enabled());
        self.shared.set_generation(self.watchdog.generation());

        let degraded_by_latency = self.shared.stats().last_latency_us > LATENCY_BUDGET_US;
        let health = if degraded_by_latency {
            Health::Degraded(Degraded::LatencyBudgetExceeded)
        } else {
            self.watchdog.health(&self.handle, now)
        };
        self.shared.set_health(health);

        self.layout.refresh();
    }

    fn cleanup(&mut self) {
        unsafe {
            if !self.handle.source.is_null() {
                ffi::CFRunLoopRemoveSource(
                    self.handle.run_loop,
                    self.handle.source,
                    ffi::kCFRunLoopDefaultMode,
                );
                ffi::CFRelease(self.handle.source);
                self.handle.source = std::ptr::null_mut();
            }
            if !self.handle.tap.is_null() {
                ffi::CGEventTapEnable(self.handle.tap, false);
                ffi::CFRelease(self.handle.tap);
                self.handle.tap = std::ptr::null_mut();
            }
        }
        self.shared.set_tap_enabled(false);
        self.shared.set_health(Health::Dead(Dead::NotRunning));
    }
}

extern "C" fn tap_callback(
    _proxy: ffi::CGEventTapProxy,
    event_type: ffi::CGEventType,
    event: ffi::CGEventRef,
    user_info: *mut std::ffi::c_void,
) -> ffi::CGEventRef {
    if user_info.is_null() {
        return event;
    }
    let state = unsafe { &mut *(user_info as *mut TapState) };
    match event_type {
        ffi::K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT | ffi::K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT => {
            state.on_disabled();
            event
        }
        ffi::K_CG_EVENT_KEY_DOWN => state.on_key(event),
        _ => event,
    }
}

extern "C" fn timer_callback(_timer: ffi::CFRunLoopTimerRef, info: *mut std::ffi::c_void) {
    if info.is_null() {
        return;
    }
    let state = unsafe { &mut *(info as *mut TapState) };
    state.on_tick();
}

fn lock_permission(permission: &Arc<Mutex<MacPermission>>) -> MutexGuard<'_, MacPermission> {
    permission
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Snapshot frontmost app and permission off the tap thread.
fn poller(shared: Arc<Shared>, permission: Arc<Mutex<MacPermission>>) {
    let mut ticks: u32 = 0;
    while !shared.stop_requested() {
        std::thread::sleep(POLL_INTERVAL);
        if shared.stop_requested() {
            break;
        }
        shared.set_foreground(frontmost::frontmost_app());
        if ticks % PERMISSION_POLL_TICKS == 0 {
            let state = lock_permission(&permission).probe();
            shared.set_permission(state);
        }
        ticks = ticks.wrapping_add(1);
    }
}

/// The tap thread: create everything, run the loop, tear down on stop.
pub(crate) fn run(
    shared: Arc<Shared>,
    permission: Arc<Mutex<MacPermission>>,
    processor: Box<dyn KeyProcessor>,
    ready: Sender<Result<(), TransportError>>,
) {
    let state = lock_permission(&permission).probe();
    shared.set_permission(state);
    if !state.is_usable() {
        shared.set_health(Health::Dead(Dead::Permission(state)));
        let _ = ready.send(Err(TransportError::Permission(state)));
        return;
    }

    let mut state = Box::new(TapState {
        shared: Arc::clone(&shared),
        processor: Mutex::new(processor),
        watchdog: Watchdog::new(DEFAULT_BACKOFF),
        layout: LayoutCache::new(),
        seen_foreground: shared.foreground_generation(),
        timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
        handle: TapHandle {
            tap: std::ptr::null_mut(),
            source: std::ptr::null_mut(),
            run_loop: std::ptr::null_mut(),
            info: std::ptr::null_mut(),
            callback: tap_callback,
        },
    });
    let info: *mut TapState = &mut *state;

    let run_loop = unsafe { ffi::CFRunLoopGetCurrent() };
    state.handle.run_loop = run_loop;
    state.handle.info = info.cast();
    state.timer_context = ffi::CFRunLoopTimerContext::with_info(info.cast());

    let tap = unsafe { create_tap(tap_callback, info.cast()) };
    if tap.is_null() {
        let message = "CGEventTapCreate returned NULL (permission, secure input or no session)";
        shared.set_error(message);
        shared.set_health(Health::Dead(Dead::PlatformRefused));
        let _ = ready.send(Err(TransportError::Os(message.to_owned())));
        return;
    }
    state.handle.tap = tap;

    let source = unsafe { ffi::CFMachPortCreateRunLoopSource(std::ptr::null_mut(), tap, 0) };
    if source.is_null() {
        let message = "CFMachPortCreateRunLoopSource returned NULL";
        unsafe { ffi::CFRelease(tap) };
        shared.set_error(message);
        shared.set_health(Health::Dead(Dead::PlatformRefused));
        let _ = ready.send(Err(TransportError::Os(message.to_owned())));
        return;
    }
    state.handle.source = source;
    unsafe {
        ffi::CFRunLoopAddSource(run_loop, source, ffi::kCFRunLoopDefaultMode);
        ffi::CGEventTapEnable(tap, true);
    }

    let fire_in = 1.0;
    let timer = unsafe {
        ffi::CFRunLoopTimerCreate(
            std::ptr::null_mut(),
            ffi::CFAbsoluteTimeGetCurrent() + fire_in,
            1.0,
            0,
            0,
            Some(timer_callback),
            std::ptr::addr_of_mut!(state.timer_context),
        )
    };
    if !timer.is_null() {
        unsafe { ffi::CFRunLoopAddTimer(run_loop, timer, ffi::kCFRunLoopDefaultMode) };
    } else {
        // No timer means no watchdog: fail loudly instead of capturing without
        // the one guarantee this crate exists to provide.
        state.cleanup();
        shared.set_error("CFRunLoopTimerCreate returned NULL");
        shared.set_health(Health::Dead(Dead::PlatformRefused));
        let _ = ready.send(Err(TransportError::Os(
            "CFRunLoopTimerCreate returned NULL".to_owned(),
        )));
        return;
    }

    shared.set_run_loop(run_loop as usize);
    shared.set_tap_enabled(true);
    shared.set_health(Health::Healthy);
    shared.clear_error();
    let _ = ready.send(Ok(()));

    let poller_handle = {
        let shared = Arc::clone(&shared);
        let permission = Arc::clone(&permission);
        std::thread::Builder::new()
            .name("viekeys-poller".to_owned())
            .spawn(move || poller(shared, permission))
            .ok()
    };

    unsafe { ffi::CFRunLoopRun() };

    shared.set_run_loop(0);
    shared.request_stop();
    state.cleanup();
    if let Some(handle) = poller_handle {
        let _ = handle.join();
    }
    if !timer.is_null() {
        unsafe {
            ffi::CFRunLoopTimerInvalidate(timer);
            ffi::CFRelease(timer);
        }
    }
    drop(state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Counts timer fires; receives the `info` pointer CoreFoundation hands back.
    extern "C" fn count_ticks(_timer: ffi::CFRunLoopTimerRef, info: *mut std::ffi::c_void) {
        if info.is_null() {
            return;
        }
        // Safety: the test passes a live `AtomicU32` as `info`.
        let counter = unsafe { &*info.cast::<AtomicU32>() };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    #[test]
    fn a_timer_context_delivers_the_info_pointer_not_garbage() {
        // Regression for the watchdog crash: `CFRunLoopTimerCreate` takes a
        // `CFRunLoopTimerContext *`, not a bare `void *`. Passing the pointer
        // directly made CoreFoundation read the pointee as a context struct and
        // hand `timer_callback` garbage, which segfaulted about a second into a
        // real session.
        let ticks = AtomicU32::new(0);
        let mut context =
            ffi::CFRunLoopTimerContext::with_info((&ticks as *const AtomicU32).cast_mut().cast());
        unsafe {
            let run_loop = ffi::CFRunLoopGetCurrent();
            let timer = ffi::CFRunLoopTimerCreate(
                std::ptr::null_mut(),
                ffi::CFAbsoluteTimeGetCurrent(),
                0.01,
                0,
                0,
                Some(count_ticks),
                &mut context,
            );
            assert!(!timer.is_null(), "timer creation");
            ffi::CFRunLoopAddTimer(run_loop, timer, ffi::kCFRunLoopDefaultMode);

            let deadline = Instant::now() + Duration::from_secs(2);
            while ticks.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
                ffi::CFRunLoopRunInMode(ffi::kCFRunLoopDefaultMode, 0.05, true);
            }

            ffi::CFRunLoopTimerInvalidate(timer);
            ffi::CFRelease(timer);
        }
        assert!(
            ticks.load(Ordering::Relaxed) >= 1,
            "the timer must deliver the info pointer, not garbage"
        );
    }
}
