//! The event tap: creation, callback, watchdog timer and re-arm.
//!
//! `docs/01-liveness.md` §6 rules 1-3, 6, 10, 13 are implemented here:
//!
//! * the tap, its run loop source and its timer are created and owned by one
//!   dedicated thread (`gokeys-tap`), never the AppKit main loop;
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
//!   thread into atomics the callback only reads; the app a *key* is addressed
//!   to comes from the event itself, so a switch is seen on the key that
//!   reveals it rather than on the next poll;
//! * clicks, drags and modifier changes are part of the tap: they end the word
//!   in flight, and the callback records its proxy so anything posted while it
//!   runs enters the stream at the tap's own position ([`crate::inject_cg`]).

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gokeys_core::{AppId, Code, Key, Modifiers};
use gokeys_platform::stats::LATENCY_BUDGET_US;
use gokeys_platform::watchdog::{ReArm, TapControl, Watchdog, DEFAULT_BACKOFF};
use gokeys_platform::{
    Dead, Degraded, Disposition, Health, KeyProcessor, SecureInput, TransportError,
};

use crate::events::{self, Message, SystemEvent};
use crate::ffi;
use crate::frontmost::{self, AppSwitch};
use crate::inject_cg::{enter_callback, EVENT_MARKER};
use crate::permission::MacPermission;
use crate::shared::Shared;

/// How long the poller waits between snapshots.
const POLL_INTERVAL: Duration = Duration::from_millis(1_000);

/// Every Nth poll re-checks permission (5 s, `docs/01-liveness.md` §6 rule 4).
const PERMISSION_POLL_TICKS: u32 = 5;

/// A tick gap longer than this means the process was suspended: the timer fires
/// once a second, so five seconds of silence is a sleep, not a busy machine.
const SUSPENDED_GAP_MS: u64 = 5_000;

/// `kCGKeyboardEventAutorepeat`: 1 when this key event is a held key repeating.
const K_CG_KEYBOARD_EVENT_AUTOREPEAT: u32 = 8;

/// True when the OS says this key event is a held key repeating.
fn is_autorepeat(event: ffi::CGEventRef) -> bool {
    unsafe { ffi::CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_AUTOREPEAT) != 0 }
}

/// A tick only runs while the process runs, so two consecutive ticks while the
/// sleep reason is set mean the machine is awake — whatever the missing wake
/// notification said. Two, not one: a tick can fire in the same run-loop pass as
/// the sleep notification. This is the answer to a sleep shorter than
/// `SUSPENDED_GAP_MS` whose wake was missed (rule 3: no latch).
const AWAKE_TICKS: u32 = 2;

/// The shipping way to disable the tap for a pause.
fn disable_tap_os(tap: ffi::CGEventTapRef) {
    unsafe { ffi::CGEventTapEnable(tap, false) };
}

/// The shipping way to re-enable the tap after the OS disabled it: ask for the
/// enable and report what the OS answers, never what we asked for.
/// Remove the tap: disabled, then released, then forgotten.
///
/// Called when the permission is gone. Leaving a session tap installed without
/// Accessibility is the state users report as a frozen keyboard and mouse
/// (`GX#94`): the OS routes every key to a tap that cannot answer.
fn drop_tap_os(handle: &mut TapHandle) {
    unsafe {
        if !handle.tap.is_null() {
            ffi::CGEventTapEnable(handle.tap, false);
            ffi::CFRelease(handle.tap);
            handle.tap = std::ptr::null_mut();
        }
        if !handle.source.is_null() {
            if !handle.run_loop.is_null() {
                ffi::CFRunLoopRemoveSource(
                    handle.run_loop,
                    handle.source,
                    ffi::kCFRunLoopDefaultMode,
                );
            }
            ffi::CFRunLoopSourceInvalidate(handle.source);
            ffi::CFRelease(handle.source);
            handle.source = std::ptr::null_mut();
        }
    }
}

fn enable_tap_os(tap: ffi::CGEventTapRef) -> bool {
    unsafe {
        ffi::CGEventTapEnable(tap, true);
        ffi::CGEventTapIsEnabled(tap)
    }
}

/// The shipping probe: Accessibility and posting, plus whether an old Input
/// Monitoring entry is withholding the letters.
fn probe_permission_os(permission: &mut MacPermission) -> Option<gokeys_platform::Permission> {
    Some(permission.probe())
}

/// A state that does not ask: the permission it holds is the truth and nobody
/// re-asks. The shipping `run` uses [`probe_permission_os`]; every test state
/// uses this, since a test drives `shared.set_permission` directly.
#[cfg(test)]
fn no_permission_probe(_permission: &mut MacPermission) -> Option<gokeys_platform::Permission> {
    None
}

/// Milliseconds on the clock that keeps counting while the machine sleeps.
fn sleep_clock_ms() -> u64 {
    (unsafe { ffi::clock_gettime_nsec_np(ffi::CLOCK_MONOTONIC_RAW) }) / 1_000_000
}

/// Why capture is paused. Capture runs only when every reason is gone.
///
/// Three independent reasons, because the events overlap: a screen wake does not
/// mean the lock is off, and a session that comes forward is not necessarily
/// unlocked. One flag could not tell those apart, and one missed "come back"
/// event would then leave typing off for good — a latch, which rule 3 forbids.
/// The tick re-asks the OS for the reasons it can check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pause {
    bits: u8,
}

impl Pause {
    /// The Mac is asleep (or the displays are): only a wake clears this.
    const ASLEEP: u8 = 1;
    /// The screen is locked.
    const LOCKED: u8 = 2;
    /// Another user's session is in front.
    const BEHIND: u8 = 4;
    /// The display went to sleep on its own (`ScreensSleep`). The process is
    /// still running, so no clock gap can reveal this one: the tick asks the
    /// window server instead.
    const DISPLAYS_ASLEEP: u8 = 8;

    fn add(&mut self, reason: u8) {
        self.bits |= reason;
    }

    fn remove(&mut self, reason: u8) {
        self.bits &= !reason;
    }

    fn is_empty(self) -> bool {
        self.bits == 0
    }

    fn clear(&mut self) {
        self.bits = 0;
    }
}

/// Everything the tap callbacks need. Lives in a `Box` for the life of the run
/// loop, so the raw pointer handed to Core Graphics stays valid.
struct TapState {
    shared: Arc<Shared>,
    processor: Mutex<Box<dyn KeyProcessor>>,
    /// The permission record the poller owns: re-probed on every re-arm
    /// (`docs/01-liveness.md` §6 rule 5), off the callback.
    permission: Arc<Mutex<MacPermission>>,
    watchdog: Watchdog,
    handle: TapHandle,
    layout: LayoutCache,
    /// The doorbell the main thread's observers signal, and the source it
    /// signals on this thread. The source is null only when CoreFoundation
    /// refused to build it; the one-second tick drains the doorbell anyway.
    doorbell: Arc<events::Doorbell>,
    door_source: ffi::CFRunLoopSourceRef,
    /// Last foreground generation this callback acted on.
    seen_foreground: u64,
    /// The process the last event was addressed to, so an app switch is seen
    /// on the key that reveals it instead of on the next poll.
    app_switch: AppSwitch,
    /// Modifier flags of the previous `flagsChanged`, for the before/after pair.
    last_flags: u64,
    /// The last key the processor swallowed, so a held chord's auto-repeat is
    /// swallowed too: the press fired once, and a repeat must not fire again.
    chord: Option<Key>,
    /// Why capture is paused, if it is. Capture runs only when this is empty
    /// (`docs/01-liveness.md` §6 rule 4).
    pause: Pause,
    /// Consecutive ticks seen while the sleep reason was set, with no gap.
    awake_ticks: u32,
    /// The last tick's time on the sleep-counting clock, to notice that the
    /// machine was suspended.
    ///
    /// `Instant` is `CLOCK_UPTIME_RAW` on this platform and **stops** during
    /// sleep, so a real sleep never shows as a gap there; `CLOCK_MONOTONIC_RAW`
    /// keeps counting. A field so a test can move the clock.
    clock: fn() -> u64,
    last_tick_ms: u64,
    /// Whether this session is the one on the console. A field so a test can
    /// drive a wake or a user switch without a real console.
    session_probe: fn() -> Option<bool>,
    /// Whether the screen is locked, `None` when the OS will not say.
    screen_probe: fn() -> Option<bool>,
    /// Whether the display is asleep, `None` when the OS will not say.
    display_probe: fn() -> Option<bool>,
    /// Disables the tap for a pause. A field so a test can see that a pause
    /// really disables it, without a real tap to call Core Graphics on.
    disable_tap: fn(ffi::CGEventTapRef),
    /// Re-enables the tap after an OS disable event. A field for the same
    /// reason: the test must see the call without a real tap.
    enable_tap: fn(ffi::CGEventTapRef) -> bool,
    /// Removes the tap from the system entirely (revoked permission). A field so
    /// a test can prove the capture is dropped without creating one.
    drop_tap: fn(&mut TapHandle),
    /// Asks the OS for the permission. A field so a test can revoke and grant it
    /// without touching this Mac's privacy settings.
    /// Asks the OS for the grant; `None` means this build (a test) does not ask
    /// and the shared state the test set is the truth.
    probe_permission_os: fn(&mut MacPermission) -> Option<gokeys_platform::Permission>,
    /// The re-arm step. A function pointer so a test can drive `on_tick` without
    /// creating a real tap (`Watchdog::tick` calls `recreate`, which asks Core
    /// Graphics for one). The shipping value is `Watchdog::tick`.
    rearm: fn(&mut Watchdog, &mut TapHandle, u64) -> ReArm,
    /// How a pid becomes a bundle identifier.
    ///
    /// A field rather than a direct call so a test can drive `on_key` with
    /// fabricated events: the real one is [`frontmost::bundle_id_for_pid`], which
    /// answers `None` for a pid that is not a running application.
    resolve_app: fn(i32) -> Option<AppId>,
    /// True once an event carried a target pid.
    ///
    /// Apple annotates an event with its destination only at the annotated
    /// session tap; this tap sits at the session location, so a pid of 0 is
    /// possible. Until one event names the app, the poller's answer is the best
    /// available; after that the event always wins, because a panel such as
    /// Spotlight is not what `NSWorkspace` calls frontmost, and letting the
    /// poller overwrite it would reset the word mid-typing.
    event_names_app: bool,
    /// Must outlive the timer: CoreFoundation copies `info` out of it.
    timer_context: ffi::CFRunLoopTimerContext,
}

/// What the callback learned about the frontmost app from this event.
enum Switch {
    /// Nothing changed.
    None,
    /// A different process, but no bundle identifier could be resolved (a
    /// helper process, a secure field): the word still ends.
    Unknown,
    /// A different app, named by the event.
    To(AppId),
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
    /// Asks the window server whether the tap is enabled, and whether the port
    /// is still valid. Fields so a test can hold a stand-in handle: the real
    /// calls dereference the port, and a fake pointer in a test is a crash, not
    /// a measurement.
    enabled_probe: fn(ffi::CGEventTapRef) -> bool,
    valid_probe: fn(ffi::CGEventTapRef) -> bool,
}

/// The shipping answers: ask the window server.
fn tap_is_enabled(tap: ffi::CGEventTapRef) -> bool {
    unsafe { ffi::CGEventTapIsEnabled(tap) }
}

fn tap_is_valid(tap: ffi::CGEventTapRef) -> bool {
    unsafe { ffi::CFMachPortIsValid(tap) }
}

impl TapControl for TapHandle {
    fn is_valid(&self) -> bool {
        !self.tap.is_null() && (self.valid_probe)(self.tap)
    }

    fn is_enabled(&self) -> bool {
        !self.tap.is_null() && (self.enabled_probe)(self.tap)
    }

    fn enable(&mut self) -> bool {
        if self.tap.is_null() {
            return false;
        }
        unsafe { ffi::CGEventTapEnable(self.tap, true) };
        true
    }

    fn recreate(&mut self) -> bool {
        // A tap nobody adds to a run loop never runs, and
        // `CFRunLoopAddSource` with a null loop is the crash four reports
        // showed (a test built the handle without a loop). Refuse instead.
        if self.run_loop.is_null() {
            return false;
        }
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

/// The keyboard layout, as bytes owned by the tap thread.
///
/// The bytes are copied on the main thread by [`crate::events`] and handed over
/// as a message ([`crate::events::Message::Input`]); the callback then
/// translates with a plain slice and touches no Text Services, no
/// CoreFoundation object and no lock other threads can hold
/// (`docs/01-liveness.md` §6 rules 4 and 6).
///
/// The old code re-read the layout from the tap thread's timer, which the SDK
/// forbids for a UI application (`TextInputSources.h`: "TextInputSources API is
/// not thread safe … you must call [it] on the main thread").
struct LayoutCache {
    bytes: Vec<u8>,
    kbd_type: u8,
}

impl LayoutCache {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            kbd_type: 0,
        }
    }

    /// Take the layout from a snapshot. Off the callback (startup or a
    /// doorbell message), so the copy is allowed to allocate.
    fn apply(&mut self, snapshot: &crate::events::InputSnapshot) {
        if self.bytes != snapshot.layout {
            self.bytes.clear();
            self.bytes.extend_from_slice(&snapshot.layout);
        }
        self.kbd_type = snapshot.kbd_type;
    }

    /// Translate a virtual keycode with the cached layout, falling back to the
    /// US ANSI table when the layout has no data (the callback's last resort).
    ///
    /// `flags` must carry only Shift (the character follows the layout, never
    /// Option or Command: Option+Z is the letter `z` with Alt held, not `Ω`).
    ///
    /// `layout_compat` is the legacy `vPerformLayoutCompat`: when it is on, the
    /// character is the one the *current* layout types, so Telex letters work
    /// on Dvorak and Colemak; when it is off, the character is the US ANSI
    /// character of the physical key, which is what the legacy engine's own
    /// keycode table assumed (`OpenKey.mm:606`, `ConvertEventToKeyboadLayoutCompatKeyCode`).
    fn translate(&self, keycode: u16, flags: u64, layout_compat: bool) -> Option<char> {
        let shift = flags & ffi::K_CG_EVENT_FLAG_MASK_SHIFT != 0;
        if !layout_compat || self.bytes.is_empty() {
            return us_char(keycode, shift);
        }
        let mut dead_key_state: u32 = 0;
        let mut utf16 = [0u16; 8];
        let mut actual: usize = 0;
        let status = unsafe {
            ffi::UCKeyTranslate(
                self.bytes.as_ptr().cast(),
                keycode,
                ffi::K_UC_KEY_ACTION_DOWN,
                u32::try_from((flags >> 8) & 0xFF).unwrap_or(0),
                u32::from(self.kbd_type),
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

/// Run `body` with panics caught.
///
/// A panic that unwinds out of an `extern "C"` callback aborts the whole
/// process, and a keyboard daemon that dies is a keyboard that stops working
/// with no message. Every callback body is wrapped in this: a panic becomes the
/// fallback (the original event, so the key is typed), one `panics` counter and
/// a health word, and the tap keeps running.
fn guarded<R>(shared: &Shared, fallback: impl FnOnce() -> R, body: impl FnOnce() -> R) -> R {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(_) => {
            shared.note_panic();
            shared.set_error("a callback panicked; the key passed through and the word was reset");
            shared.set_health(Health::Degraded(Degraded::PartialCapture));
            fallback()
        }
    }
}

/// The longest a callback waits for a momentarily busy processor.
///
/// Longer than a settings write and far shorter than the OS's patience with a
/// tap callback: a toggle chord that arrives in the same instant as a status
/// query must still be seen, and the key that would otherwise be dropped is
/// exactly the one the person pressed.
const BUSY_WAIT: Duration = Duration::from_millis(2);

/// Take the processor for one callback, recovering a poisoned lock.
///
/// `None` means the processor stayed busy for [`BUSY_WAIT`]: the callback must
/// not wait for it any longer, or the OS disables the tap. A short retry is the
/// difference between "the chord was missed" and "the chord was seen": the run
/// loop holds this lock for microseconds at a time, so a single failed
/// `try_lock` used to drop a real press. A *poisoned* lock is different — the
/// processor panicked once, and skipping it forever would silence app switches,
/// clicks and modifier changes for the rest of the process — so the guard is
/// taken back with [`PoisonError::into_inner`].
fn lock_processor<'a>(
    processor: &'a Mutex<Box<dyn KeyProcessor>>,
    shared: &Shared,
) -> Option<MutexGuard<'a, Box<dyn KeyProcessor>>> {
    use std::sync::TryLockError;
    let deadline = Instant::now() + BUSY_WAIT;
    loop {
        match processor.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    shared.note_dropped();
                    return None;
                }
                std::thread::yield_now();
            }
        }
    }
}

/// Hand the key to the processor, with the two failure modes the callback must
/// survive: a busy or poisoned lock, and a panic inside `process`.
fn process_guarded(
    processor: &Mutex<Box<dyn KeyProcessor>>,
    shared: &Shared,
    key: Key,
) -> Disposition {
    let Some(mut guard) = lock_processor(processor, shared) else {
        return Disposition::PassThrough;
    };
    match run_guarded(&mut **guard, key) {
        Some(disposition) => disposition,
        None => {
            shared.note_panic();
            shared
                .set_error("the processor panicked; the key passed through and the word was reset");
            Disposition::PassThrough
        }
    }
}

/// One key through the processor, with the panic guard the callback uses.
///
/// `None` means the processor panicked: the word is reset (the state a panic
/// leaves is unknown, and ending the word is the only recovery that cannot type
/// garbage) and the caller must pass the key through, so it still types.
///
/// Public because the daemon's end-to-end typing test replays the callback's
/// failure path: a word that panics the engine must still put the key in the
/// field.
pub fn run_guarded(processor: &mut dyn KeyProcessor, key: Key) -> Option<Disposition> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| processor.process(key))) {
        Ok(disposition) => Some(disposition),
        Err(_) => {
            // Guarded too, or a panicking reset would abort exactly as the
            // first panic would.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                processor.note_foreground();
            }));
            None
        }
    }
}

/// Decide the health one tick reports, from the four independent observations.
///
/// Pure, so the precedence is testable without a tap. In order:
///
/// 1. a **dead** tap — nothing is captured at all, and after a panic or a slow
///    key it must not be masked;
/// 2. **Secure Input** — another app holds the keyboard, which is why no key is
///    arriving; it also explains a stale latency reading, since
///    `last_latency_us` only changes on a key and no key can arrive;
/// 3. a caught **panic** — one keystroke's replacement did not complete;
/// 4. a **slow** callback;
/// 5. a re-armed tap;
/// 6. healthy.
///
/// Only `Dead` outranks Secure Input: both mean "the user is getting nothing",
/// and only `Dead` is a fault on our side.
fn decide_health(
    watched: Health,
    panicked_recently: bool,
    over_budget: bool,
    secure_input: Option<Health>,
) -> Health {
    if matches!(watched, Health::Dead(_)) {
        return watched;
    }
    if let Some(paused) = secure_input {
        return paused;
    }
    if panicked_recently {
        return Health::Degraded(Degraded::PartialCapture);
    }
    if over_budget {
        return Health::Degraded(Degraded::LatencyBudgetExceeded);
    }
    if let Health::Degraded(_) = watched {
        return watched;
    }
    Health::Healthy
}

/// How the frontmost app changed for the key about to be processed.
enum AppChange {
    /// A different app, named.
    Named(AppId),
    /// A different process, no bundle identifier (a helper, a secure field).
    Unnamed,
}

/// Tell the processor that the frontmost app changed, before the key that
/// revealed it is processed: always ending the word in flight, and naming the
/// new app when it is known.
fn notify_switch(processor: &Mutex<Box<dyn KeyProcessor>>, shared: &Shared, change: &AppChange) {
    // The guard is taken *outside* the caught closure: a panic inside it would
    // otherwise leave the lock poisoned, and every later notice would be
    // skipped. The per-notice calls are guarded separately so one panic in
    // `note_app` still leaves the word reset done.
    let Some(mut guard) = lock_processor(processor, shared) else {
        return;
    };
    let reset = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| guard.note_foreground()));
    if reset.is_err() {
        shared.note_panic();
        shared.set_error("note_foreground panicked; the word state is unknown");
        // Not an early return: the app's name still has to reach the injector,
        // or the per-app workarounds stay wrong until the user switches again.
    }
    if let AppChange::Named(app) = change {
        let named = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| guard.note_app(app)));
        if named.is_err() {
            shared.note_panic();
            shared.set_error("note_app panicked; the per-app workarounds may be wrong");
        }
    }
}

/// Which out-of-band disable the tap just received.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisableKind {
    /// `kCGEventTapDisabledByTimeout`: a callback took too long.
    Timeout,
    /// `kCGEventTapDisabledByUserInput`: the OS took the tap away (another
    /// process enabled event taps, or Secure Input engaged).
    UserInput,
}

/// The one-line record a disable event leaves behind.
///
/// Pure, so the wording is testable without a tap. `elapsed_ms` is the time
/// since the last key the tap saw; `None` means no key had arrived yet.
fn disable_note(kind: DisableKind, elapsed_ms: Option<u64>) -> String {
    let kind = match kind {
        DisableKind::Timeout => "by timeout",
        DisableKind::UserInput => "by user input",
    };
    match elapsed_ms {
        Some(ms) => format!("tap disabled {kind} after {ms} ms without a key; re-enabled"),
        None => format!("tap disabled {kind} before the first key; re-enabled"),
    }
}

/// The modifiers a flag word says are held.
fn modifiers_from_flags(flags: u64) -> Modifiers {
    Modifiers {
        ctrl: flags & ffi::K_CG_EVENT_FLAG_MASK_CONTROL != 0,
        alt: flags & ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE != 0,
        shift: flags & ffi::K_CG_EVENT_FLAG_MASK_SHIFT != 0,
        cmd: flags & ffi::K_CG_EVENT_FLAG_MASK_COMMAND != 0,
    }
}

/// Keypad Enter: a Return to every app, a different key on the wire.
const KVK_KEYPAD_ENTER: u16 = 76;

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
/// The events the tap asks for (`docs/01-liveness.md` §6 rule 13).
///
/// Keys, modifier changes and the clicks that end a word. No drags: the legacy
/// tap asked for them (`OpenKey.mm:663`), but rule 13 forbids `mouseDragged` — a
/// drag posts hundreds of events that only ever repeat "the word is over", and
/// each one costs a callback the keys need. Pure, so the mask is a test on its
/// own rather than a literal inside `CGEventTapCreate`.
fn tap_mask() -> u64 {
    (1u64 << ffi::K_CG_EVENT_KEY_DOWN)
        | (1u64 << ffi::K_CG_EVENT_KEY_UP)
        | (1u64 << ffi::K_CG_EVENT_FLAGS_CHANGED)
        | (1u64 << ffi::K_CG_EVENT_LEFT_MOUSE_DOWN)
        | (1u64 << ffi::K_CG_EVENT_RIGHT_MOUSE_DOWN)
}

unsafe fn create_tap(
    callback: ffi::CGEventTapCallBack,
    info: *mut std::ffi::c_void,
) -> ffi::CGEventTapRef {
    let mask = tap_mask();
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
        let mods = modifiers_from_flags(flags);
        // The event is the only thing that knows which physical key this is:
        // a replay has to post Return (36) or keypad Enter (76) as pressed.
        crate::physical::set(keycode);
        let caps = flags & ffi::K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT != 0;
        // The character is the plain one: Shift and CapsLock only. Option+Z is
        // the letter `z` with Alt held, so the processor can match the toggle
        // hotkey on the letter it is bound to.
        let character_flags =
            flags & (ffi::K_CG_EVENT_FLAG_MASK_SHIFT | ffi::K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT);
        let layout_compat = self.shared.layout_compat();
        let code = match keycode {
            ffi::KVK_SPACE => Code::Space,
            ffi::KVK_DELETE => Code::Backspace,
            ffi::KVK_RETURN | KVK_KEYPAD_ENTER => Code::Return,
            ffi::KVK_TAB => Code::Tab,
            ffi::KVK_ESCAPE => Code::Escape,
            ffi::KVK_LEFT => Code::Left,
            ffi::KVK_RIGHT => Code::Right,
            ffi::KVK_UP => Code::Up,
            ffi::KVK_DOWN => Code::Down,
            other => match self.layout.translate(other, character_flags, layout_compat) {
                Some(character) => Code::Char(character),
                None => Code::Unknown(u32::from(other)),
            },
        };
        Key { code, caps, mods }
    }

    /// Which app this event is addressed to, compared with the last one.
    ///
    /// Resolved here, before the key is processed: the one-second poll is a
    /// second too late for the first word after a switch.
    fn observe_app(&mut self, event: ffi::CGEventRef) -> Switch {
        let pid = unsafe {
            ffi::CGEventGetIntegerValueField(event, ffi::K_CG_EVENT_TARGET_UNIX_PROCESS_ID)
        };
        let Ok(pid) = i32::try_from(pid) else {
            return Switch::None;
        };
        if pid != 0 {
            self.event_names_app = true;
        }
        if !self.app_switch.observe(pid) {
            return Switch::None;
        }
        match (self.resolve_app)(pid) {
            Some(app) => {
                // The status surface reports the app the user is typing into,
                // not the one the last poll saw.
                self.shared.set_foreground(Some(app.clone()));
                self.seen_foreground = self.shared.foreground_generation();
                Switch::To(app)
            }
            None => Switch::Unknown,
        }
    }

    /// Return value for a key event: `null` swallows it, `event` lets the OS
    /// type it. Swallowing only ever happens after a successful post.
    fn on_key(&mut self, event: ffi::CGEventRef) -> ffi::CGEventRef {
        if self.is_own_event(event) {
            // Our own synthetic output: never a user key, never re-processed.
            return event;
        }
        if !self.shared.session_active() {
            // Paused (sleep, lock, another user): the tap should be disabled
            // already; this covers the key that was in flight when it happened.
            return event;
        }
        self.shared.observe_event();

        if !self.shared.permission_usable() {
            // Never type into the void and never swallow without permission.
            return event;
        }

        // A word belongs to the field it started in. Without this, the first
        // word typed in the app you just switched to is composed on top of the
        // previous app's leftovers and comes out raw. The pid travels in the
        // event, so this is the key that reveals the switch, not the next poll;
        // the poller only fills in while no event has named the app.
        let switch = self.observe_app(event);
        let polled = self.shared.foreground_generation() != self.seen_foreground;
        if polled {
            self.seen_foreground = self.shared.foreground_generation();
        }
        let change = match switch {
            // An event that names its app wins over the poller: in a panel such
            // as Spotlight `NSWorkspace` still calls the app underneath
            // frontmost, and resetting the word on every poll there would break
            // typing in the panel.
            Switch::To(app) => Some(AppChange::Named(app)),
            Switch::Unknown => Some(AppChange::Unnamed),
            // No pid in the event (possible at the session tap location): the
            // poller is the only source, and it must name the app too, or the
            // per-app posting workarounds stay off for the first word.
            Switch::None => {
                if polled && !self.event_names_app {
                    // The poller saw a change but cannot necessarily name it: an
                    // unnamed app still ends the word, or the first word typed
                    // there is composed on the old app's state.
                    Some(match self.shared.foreground() {
                        Some(app) => AppChange::Named(app),
                        None => AppChange::Unnamed,
                    })
                } else {
                    None
                }
            }
        };
        if let Some(change) = change {
            notify_switch(&self.processor, &self.shared, &change);
        }

        if !self.shared.may_compose() {
            // `vOtherLanguage`: the OS input source is not English, so this is
            // another language's text. Cached on the tick, never queried here.
            return event;
        }

        // Keys held with Command, Control or Option are delivered too: the
        // processor matches the language toggle chord and returns PassThrough
        // for every other shortcut, whose original event then goes through.
        let key = self.key_from_event(event);
        // A chord held down auto-repeats (`kCGKeyboardEventAutorepeat`), and
        // each repeat matched the chord again: one held ⌥Z flipped the mode
        // dozens of times under one finger. The repeat is swallowed exactly
        // like the press that started it, and does nothing else.
        //
        // Only a chord: a plain letter the engine composes is swallowed too, and
        // a held `a` must keep typing `aaaa` — those repeats go to the engine.
        if is_autorepeat(event) && self.chord == Some(key) {
            return std::ptr::null_mut();
        }
        // Any other key ends the repeat window, and the disposition below opens
        // a new one when the processor swallows a shortcut.
        self.chord = None;
        let started = Instant::now();
        let disposition = process_guarded(&self.processor, &self.shared, key);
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
            Disposition::Consumed => {
                // A swallowed chord (always with a modifier) is the one case a
                // repeat must not fire again.
                if key.mods.alt || key.mods.ctrl || key.mods.cmd {
                    self.chord = Some(key);
                }
                std::ptr::null_mut()
            }
            Disposition::PassThrough => event,
        }
    }

    /// A click or a drag: the word in flight ends, and the key goes through.
    fn on_pointer(&mut self, event: ffi::CGEventRef) -> ffi::CGEventRef {
        if self.is_own_event(event) {
            return event;
        }
        self.shared.observe_event();
        if let Some(mut processor) = lock_processor(&self.processor, &self.shared) {
            let noted =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| processor.note_pointer()));
            if noted.is_err() {
                // The word is already over: a click ends it whatever the
                // processor does. Count it and carry on.
                self.shared.note_panic();
                self.shared
                    .set_error("note_pointer panicked; the word in flight is unchanged");
            }
        }
        event
    }

    /// A modifier pressed or released with no character key (the legacy
    /// `flagsChanged`): the processor sees the change and usually passes it on.
    fn on_flags_changed(&mut self, event: ffi::CGEventRef) -> ffi::CGEventRef {
        if self.is_own_event(event) {
            return event;
        }
        let flags = unsafe { ffi::CGEventGetFlags(event) };
        let before = modifiers_from_flags(self.last_flags);
        let after = modifiers_from_flags(flags);
        self.last_flags = flags;
        if before == after {
            return event;
        }
        let Some(mut processor) = lock_processor(&self.processor, &self.shared) else {
            return event;
        };
        let changed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            processor.modifiers_changed(before, after)
        }));
        let disposition = match changed {
            Ok(disposition) => disposition,
            Err(_) => {
                // The OS still handles its own modifier.
                self.shared.note_panic();
                self.shared
                    .set_error("modifiers_changed panicked; the modifier passes through");
                return event;
            }
        };
        match disposition {
            Disposition::Consumed => std::ptr::null_mut(),
            Disposition::PassThrough => event,
        }
    }

    /// The OS disabled the tap and told us in-band.
    ///
    /// The record names which of the two disable events arrived and how long the
    /// tap had been silent before it (`docs/01-liveness.md` §6 rule 2): "the tap
    /// was disabled" alone is what the old app never wrote down.
    ///
    /// While paused it only records: the pause is ours and re-enabling here
    /// would undo it — and `pause` itself disables the tap, which can make macOS
    /// send this very event. A null tap is never handed to Core Graphics
    /// (`CGEventTapEnable(NULL)` is what crashed the verifier's probe).
    fn on_disabled(&mut self, kind: DisableKind) {
        self.watchdog.note_disable_event();
        let elapsed = self
            .shared
            .stats()
            .last_event_ms
            .map(|last| self.shared.now_ms().saturating_sub(last));
        self.shared.set_error(disable_note(kind, elapsed));
        if !self.pause.is_empty() || self.handle.tap.is_null() {
            // Nothing to re-enable, or it is meant to be off.
            return;
        }
        self.shared.note_rearm(false);
        let enabled = (self.enable_tap)(self.handle.tap);
        self.shared.set_tap_enabled(enabled);
        self.shared.set_health(if enabled {
            Health::Degraded(Degraded::TapReinstalled)
        } else {
            Health::Dead(Dead::TapDisabled)
        });
    }

    /// One watchdog tick: doorbell, suspension, permission, pause, re-arm.
    ///
    /// Everything here runs before the single `set_health` at the end: health is
    /// published once per tick, so a status reader can never see the ordinary
    /// value in the gap between two decisions and publish a false change
    /// (Secure Input inside a password prompt would otherwise flicker).
    ///
    /// No Text Services call happens here any more: the layout and the
    /// input-source language arrive from the main thread's observers
    /// (`docs/01-liveness.md` §6 rules 4 and 6).
    fn on_tick(&mut self) {
        let now = self.shared.now_ms();
        // The safety net for every message: a doorbell that could not be
        // created, or a post that raced a stop, must not strand a session event
        // until the next one arrives.
        self.on_messages();
        // Taken after the drain: a message ends the word itself.
        let was_paused = !self.pause.is_empty();
        self.notice_suspension();
        self.expire_sleep_reason();
        // Every tick asks the OS (rule 3 forbids a latch). Asking only while
        // paused was not enough: a lock the OS reports a second late would let
        // capture resume and stay resumed.
        self.recheck();
        if was_paused != !self.pause.is_empty() {
            // A pause or a resume seen only by the tick: the caret and the
            // layout may both have moved while no key was delivered, so the
            // word in flight must not survive it (the event path already does
            // this for every session event).
            self.end_word();
        }

        // The grant is re-asked on EVERY tick, not only after a wake and not
        // only while paused: a person can take Accessibility away while goKeys
        // runs, and a stale "granted" is the state that freezes the keyboard
        // and the mouse (`GX#94`). Probing every tick is cheap next to the two
        // window-server calls this function already makes.
        self.probe_permission();
        let permission = self.shared.permission();
        if !permission.is_usable() {
            // Drop the capture, do not merely stop using it: a session tap that
            // stays installed while the grant is gone routes every key to a
            // process that cannot answer, which is the freeze reported. The tick
            // keeps asking, so the grant coming back rebuilds it by itself.
            if !self.handle.tap.is_null() {
                (self.drop_tap)(&mut self.handle);
                self.shared.note_rearm(true);
            }
            self.shared.set_tap_enabled(false);
            // Capture being ON is `session_active`; a permission loss turns it
            // off, so the "resume" branch below must run once the grant returns
            // (`a_resume_skipped_by_a_missing_permission_is_taken_later`).
            self.shared.set_session_active(false);
            self.shared
                .set_health(Health::Dead(Dead::Permission(permission)));
            return;
        }
        if !self.pause.is_empty() {
            if self.shared.session_active() {
                // A reason appeared while we were capturing: stop cleanly.
                self.apply_pause();
            }
            // Paused on purpose: the tick must not fight it by re-enabling.
            self.shared.set_tap_enabled(self.handle.is_enabled());
            self.shared
                .set_health(Health::Degraded(Degraded::SessionInactive));
            return;
        }
        if !self.shared.session_active() {
            // No reason is left but capture is still off: an earlier tick took
            // an early return (a missing permission) after the reasons cleared.
            // Coming back here is what keeps that from being a latch.
            self.resume(now);
            return;
        }

        self.apply_rearm(now);

        // Secure Input silences the tap entirely: another app holds the
        // keyboard, macOS delivers nothing, and typing looks broken for no
        // reason. Probed here, on the tick, because the probe reaches the
        // window server; the state clears by itself when the holder exits.
        let secure = crate::permission::secure_input();

        self.publish_health(secure, now);
    }

    /// A tick gap longer than the timer's own interval means the process was
    /// suspended: that is a sleep whose notification may never have arrived.
    fn notice_suspension(&mut self) {
        let now = (self.clock)();
        let previous = self.last_tick_ms;
        self.last_tick_ms = now;
        if previous == 0 || now.saturating_sub(previous) <= SUSPENDED_GAP_MS {
            return;
        }
        if self.pause.bits & Pause::ASLEEP != 0 {
            // The machine is running: whatever the missing event said, the sleep
            // is over. The layout is refreshed on the main thread by the menu's
            // tick, which cannot be missed the same way.
            self.pause.remove(Pause::ASLEEP);
        }
    }

    /// A worker that keeps ticking is on an awake Mac, so the sleep reason
    /// cannot outlive a couple of ticks even when no wake notification arrives
    /// and the sleep was shorter than the suspension gap.
    fn expire_sleep_reason(&mut self) {
        if self.pause.bits & Pause::ASLEEP == 0 {
            self.awake_ticks = 0;
            return;
        }
        self.awake_ticks = self.awake_ticks.saturating_add(1);
        if self.awake_ticks >= AWAKE_TICKS {
            self.awake_ticks = 0;
            self.pause.remove(Pause::ASLEEP);
        }
    }

    /// Run the re-arm step and record what it did. Shared by the tick and the
    /// session events, so a wake verifies the tap exactly like the watchdog
    /// does (`docs/01-liveness.md` §6 rules 3 and 4).
    fn apply_rearm(&mut self, now: u64) {
        let action = (self.rearm)(&mut self.watchdog, &mut self.handle, now);
        match action {
            ReArm::Healthy => self.shared.clear_error_unless_panicked(),
            ReArm::ReEnabled => {
                self.shared.note_rearm(false);
                self.shared.clear_error_unless_panicked();
            }
            ReArm::Recreated { generation } => {
                self.shared.note_rearm(true);
                self.shared.set_generation(generation);
                let _ = self.handle.enable();
                self.shared.clear_error_unless_panicked();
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
    }

    /// The tick's one health decision, and its one publication.
    ///
    /// Kept separate from the re-arm work so the precedence can be driven in a
    /// test without creating a real tap. A dead tap wins over every softer
    /// state: after a panic or a slow key it must not be masked.
    fn publish_health(&mut self, secure: Option<SecureInput>, now: u64) {
        let health = decide_health(
            self.watchdog.health(&self.handle, now),
            self.shared.panicked_recently(),
            self.shared.stats().last_latency_us > LATENCY_BUDGET_US,
            crate::permission::secure_input_health(secure.is_some(), secure),
        );
        self.shared.set_health(health);
    }

    /// End the word in flight and drop the injector's bookkeeping.
    ///
    /// `note_foreground` resets the engine and starts a new injector session
    /// (`crates/gokeys-daemon/src/processor.rs`); naming the app again right
    /// after keeps the per-app posting workarounds on the app the user is
    /// actually typing into, since the reset forgets which one it was.
    fn end_word(&mut self) {
        // One notification, not two: `Named` already resets the engine and the
        // injector and then names the app, so the workarounds stay on the app
        // the user is typing into.
        match self.shared.foreground() {
            Some(app) => notify_switch(&self.processor, &self.shared, &AppChange::Named(app)),
            None => notify_switch(&self.processor, &self.shared, &AppChange::Unnamed),
        }
        // The next key re-resolves the app from its own pid: the app may have
        // changed while nothing was delivered.
        self.app_switch = AppSwitch::new();
    }

    /// Take a layout/language snapshot the main thread handed over.
    fn apply_input(&mut self, snapshot: &events::InputSnapshot) {
        self.layout.apply(snapshot);
        self.shared.set_english_input(snapshot.english);
    }

    /// Ask the OS for the permission state again, off the hot path.
    ///
    /// `docs/01-liveness.md` §6 rule 5: trust is re-checked on every re-arm, so
    /// a wake after the grant was revoked cannot report a healthy tap.
    fn probe_permission(&mut self) {
        let asked = {
            let mut permission = lock_permission(&self.permission);
            (self.probe_permission_os)(&mut permission)
        };
        if let Some(state) = asked {
            self.shared.set_permission(state);
        }
    }

    /// One doorbell message from the main thread's observers.
    fn on_message(&mut self, message: Message) {
        match message {
            Message::System(event) => self.on_system(event),
            Message::Input(snapshot) => self.apply_input(&snapshot),
        }
    }

    /// Drain the doorbell. The only caller is the run loop source's callback,
    /// which runs on this thread, never the key callback.
    fn on_messages(&mut self) {
        for message in self.doorbell.drain() {
            self.on_message(message);
        }
    }

    /// A session event: end the word, then add or drop its pause reason.
    ///
    /// This is the re-arm matrix of `docs/01-liveness.md` §6 rule 4. Capture
    /// runs only when no reason is left, and every "come back" path re-asks the
    /// OS before it believes itself — a screen wake with the lock still on stays
    /// paused, and a session that resigns and returns without notifications is
    /// recovered by the tick.
    fn on_system(&mut self, event: SystemEvent) {
        if event == SystemEvent::AppActivated
            && self.seen_foreground == self.shared.foreground_generation()
        {
            // A key already revealed this switch: it travels straight to this
            // thread while the notification goes through the main thread, so it
            // usually arrives after the first word started. Ending the word
            // here would cut that word in half (`a` + `s` staying `as` instead
            // of `á`), which the poll never did.
            return;
        }
        let now = self.shared.now_ms();
        // Every path ends the word: the caret, the layout or the session moved.
        self.end_word();
        match event {
            // The snapshot itself arrives as a separate message. Nothing about
            // the tap changed, so re-arming here would churn it for nothing.
            SystemEvent::InputSourceChanged => {}
            SystemEvent::AppActivated => {
                // The main thread published the new app before posting, so the
                // word above already ended under its name and the next key is
                // composed with its language and per-app workarounds (rule 6).
                // The poll keeps running as the safety net.
                self.seen_foreground = self.shared.foreground_generation();
            }
            SystemEvent::Sleep => {
                self.pause.add(Pause::ASLEEP);
                self.apply_pause();
            }
            SystemEvent::ScreensSleep => {
                // The display sleeps without suspending the process, so this is
                // its own reason and the tick checks it with the window server.
                self.pause.add(Pause::DISPLAYS_ASLEEP);
                self.apply_pause();
            }
            SystemEvent::ScreenLocked => {
                self.pause.add(Pause::LOCKED);
                self.apply_pause();
            }
            SystemEvent::SessionResigned => {
                self.pause.add(Pause::BEHIND);
                self.apply_pause();
            }
            SystemEvent::Wake => {
                self.pause.remove(Pause::ASLEEP);
                self.settle(now);
            }
            SystemEvent::ScreensWake => {
                self.pause.remove(Pause::DISPLAYS_ASLEEP);
                self.settle(now);
            }
            SystemEvent::ScreenUnlocked => {
                self.pause.remove(Pause::LOCKED);
                self.settle(now);
            }
            SystemEvent::SessionBecameActive => {
                self.pause.remove(Pause::BEHIND);
                self.settle(now);
            }
            // The person asked, from the menu: they are looking at this Mac, so
            // start from no reasons and let the OS checks add back any that hold.
            SystemEvent::ManualRearm => {
                self.pause.clear();
                self.settle(now);
            }
        }
    }

    /// Ask the OS which reasons are still true, and drop the ones that are not.
    ///
    /// Only what the OS can answer is asked (the session on the console, the
    /// lock screen, the display). `ASLEEP` is not asked: there is no "is the Mac
    /// asleep" query that is not itself a wake source, so it is cleared by a
    /// wake event, by the tick noticing a suspension gap on the clock that keeps
    /// counting through sleep, or by `expire_sleep_reason` once two ticks prove
    /// the machine is running.
    fn recheck(&mut self) {
        match (self.session_probe)() {
            Some(true) => self.pause.remove(Pause::BEHIND),
            Some(false) => self.pause.add(Pause::BEHIND),
            None => {}
        }
        match (self.screen_probe)() {
            Some(true) => self.pause.add(Pause::LOCKED),
            Some(false) => self.pause.remove(Pause::LOCKED),
            None => {}
        }
        match (self.display_probe)() {
            Some(true) => self.pause.add(Pause::DISPLAYS_ASLEEP),
            Some(false) => self.pause.remove(Pause::DISPLAYS_ASLEEP),
            None => {}
        }
    }

    /// Re-check, then pause or resume for whatever is left.
    fn settle(&mut self, now: u64) {
        self.recheck();
        if self.pause.is_empty() {
            self.resume(now);
        } else {
            self.apply_pause();
        }
    }

    /// Stop capturing cleanly while a reason is set.
    fn apply_pause(&mut self) {
        if !self.handle.tap.is_null() {
            (self.disable_tap)(self.handle.tap);
        }
        self.shared.set_tap_enabled(false);
        self.shared.set_session_active(false);
        // Nothing is broken: a caught panic stays visible, everything else is
        // described by the paused health word.
        self.shared.clear_error_unless_panicked();
        self.shared
            .set_health(Health::Degraded(Degraded::SessionInactive));
    }

    /// Come back: verify what the OS says, verify the tap, and report only what
    /// the OS answered.
    fn resume(&mut self, now: u64) {
        self.recheck();
        if !self.pause.is_empty() {
            // Still paused by a reason the OS confirms (a wake with the lock on).
            self.apply_pause();
            return;
        }
        self.shared.set_session_active(true);
        self.probe_permission();
        let permission = self.shared.permission();
        if !permission.is_usable() {
            self.shared
                .set_health(Health::Dead(Dead::Permission(permission)));
            return;
        }
        self.apply_rearm(now);
        // Only an observed tap counts: `apply_rearm` may have failed, and the
        // health word is the watchdog's answer, never an assumption.
        let secure = crate::permission::secure_input();
        self.publish_health(secure, now);
    }

    fn cleanup(&mut self) {
        // Order matters, and it is the order the verifier proved with a C copy
        // of these calls: the doorbell forgets the source under its lock, then
        // the tap thread removes it from its run loop, invalidates it, and only
        // then releases it. Releasing before the removal is a use-after-free on
        // every normal stop (Quit, SIGTERM, Shutdown), and with `KeepAlive
        // SuccessfulExit=false` a crash there makes launchd restart the daemon.
        let retired = self.doorbell.detach();
        unsafe {
            if let Some(source) = retired {
                if !self.handle.run_loop.is_null() {
                    ffi::CFRunLoopRemoveSource(
                        self.handle.run_loop,
                        source,
                        ffi::kCFRunLoopDefaultMode,
                    );
                }
                ffi::CFRunLoopSourceInvalidate(source);
                ffi::CFRelease(source);
            }
            self.door_source = std::ptr::null_mut();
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
    proxy: ffi::CGEventTapProxy,
    event_type: ffi::CGEventType,
    event: ffi::CGEventRef,
    user_info: *mut std::ffi::c_void,
) -> ffi::CGEventRef {
    if user_info.is_null() {
        return event;
    }
    // Whatever this callback posts goes through this proxy, so it enters the
    // stream here: after the key being handled and before the next real key.
    let _proxy = enter_callback(proxy);
    let state = unsafe { &mut *(user_info as *mut TapState) };
    let shared = Arc::clone(&state.shared);
    // A panic must never unwind into Core Graphics: it aborts the process. The
    // original event is returned, so the keystroke is typed by the OS.
    guarded(
        &shared,
        || event,
        || match event_type {
            ffi::K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT => {
                state.on_disabled(DisableKind::Timeout);
                event
            }
            ffi::K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT => {
                state.on_disabled(DisableKind::UserInput);
                event
            }
            ffi::K_CG_EVENT_KEY_DOWN => state.on_key(event),
            ffi::K_CG_EVENT_FLAGS_CHANGED => state.on_flags_changed(event),
            ffi::K_CG_EVENT_LEFT_MOUSE_DOWN | ffi::K_CG_EVENT_RIGHT_MOUSE_DOWN => {
                state.on_pointer(event)
            }
            _ => event,
        },
    )
}

/// The doorbell fired: the main thread posted at least one session event.
///
/// Runs on the tap thread's run loop, never on the main thread, and never in the
/// key callback. The panic guard is the same one the timer uses: a panicking
/// re-arm must leave the loop alive and the next tick retries the whole thing.
extern "C" fn doorbell_fired(info: *mut std::ffi::c_void) {
    if info.is_null() {
        return;
    }
    let state = unsafe { &mut *(info as *mut TapState) };
    let shared = Arc::clone(&state.shared);
    guarded(&shared, || (), || state.on_messages());
}

extern "C" fn timer_callback(_timer: ffi::CFRunLoopTimerRef, info: *mut std::ffi::c_void) {
    if info.is_null() {
        return;
    }
    let state = unsafe { &mut *(info as *mut TapState) };
    let shared = Arc::clone(&state.shared);
    // Same rule as the tap callback: a panicking tick must leave the timer
    // armed and the process alive. The next tick retries the whole decision.
    guarded(&shared, || (), || state.on_tick());
}

/// Point the app-activation observer at this transport's shared state.
///
/// A named function so a test can prove the sink writes the slot the tap
/// reads; only `run()` can install it for real, because only a running
/// transport has a shared state to write.
fn install_foreground_sink(shared: &Arc<Shared>) {
    let shared = Arc::clone(shared);
    events::observe_frontmost(move |app| shared.set_foreground(app));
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
        permission: Arc::clone(&permission),
        watchdog: Watchdog::new(DEFAULT_BACKOFF),
        layout: LayoutCache::new(),
        doorbell: Arc::clone(events::doorbell()),
        door_source: std::ptr::null_mut(),
        pause: Pause::default(),
        clock: sleep_clock_ms,
        awake_ticks: 0,
        last_tick_ms: 0,
        screen_probe: crate::permission::screen_locked,
        display_probe: crate::permission::display_asleep,
        disable_tap: disable_tap_os,
        enable_tap: enable_tap_os,
        drop_tap: drop_tap_os,
        probe_permission_os,
        seen_foreground: shared.foreground_generation(),
        app_switch: AppSwitch::new(),
        last_flags: 0,
        chord: None,
        session_probe: crate::permission::session_on_console,
        rearm: Watchdog::tick,
        resolve_app: frontmost::bundle_id_for_pid,
        event_names_app: false,
        timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
        handle: TapHandle {
            tap: std::ptr::null_mut(),
            source: std::ptr::null_mut(),
            run_loop: std::ptr::null_mut(),
            info: std::ptr::null_mut(),
            callback: tap_callback,
            enabled_probe: tap_is_enabled,
            valid_probe: tap_is_valid,
        },
    });
    let info: *mut TapState = &mut *state;

    // The layout the first key will be translated with, if the main thread
    // published one (it does, from `Transport::start` and from the observers).
    // Without it the callback falls back to the US ANSI table, which is honest
    // but wrong on a Vietnamese layout — so the transport publishes before it
    // spawns this thread.
    if let Some(snapshot) = events::current_input() {
        state.apply_input(&snapshot);
    }

    let run_loop = unsafe { ffi::CFRunLoopGetCurrent() };
    state.handle.run_loop = run_loop;
    state.handle.info = info.cast();
    state.timer_context = ffi::CFRunLoopTimerContext::with_info(info.cast());

    // The doorbell: a run loop source the main thread signals. If CoreFoundation
    // refuses it, the tap still runs and the one-second tick does the same work
    // one second later — slower, not broken.
    let mut door_context = ffi::CFRunLoopSourceContext::with_info(info.cast(), doorbell_fired);
    let door_source =
        unsafe { ffi::CFRunLoopSourceCreate(std::ptr::null_mut(), 0, &mut door_context) };
    if !door_source.is_null() {
        state.door_source = door_source;
        unsafe {
            ffi::CFRunLoopAddSource(run_loop, door_source, ffi::kCFRunLoopDefaultMode);
        }
    } else {
        shared.set_error("CFRunLoopSourceCreate returned NULL; session events wait for the tick");
    }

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
    // Attached only now: the source must be on the loop before anything can
    // signal it, and the loop must be running before a message is worth
    // draining. Messages raised earlier stay queued for the first fire.
    state.doorbell.attach(run_loop as usize, door_source);
    let _ = ready.send(Ok(()));

    // The app-activation notification feeds the same slot the poll writes
    // (rule 6): the notification is early enough for the first key after a
    // switch, and the poll stays as the safety net when one is missed.
    install_foreground_sink(&shared);
    events::refresh_frontmost();

    let poller_handle = {
        let shared = Arc::clone(&shared);
        let permission = Arc::clone(&permission);
        std::thread::Builder::new()
            .name("gokeys-poller".to_owned())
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

    /// A permission record in a throwaway directory: a re-arm probes it, and a
    /// real one would touch this Mac's TCC state.
    fn fake_permission() -> Arc<Mutex<MacPermission>> {
        // One state directory per process, not one per test: `probe()` stores
        // the grant fingerprint, and a fresh directory for every state left a
        // pile of `gokeys-tap-test-*` in `$TMPDIR` after every run.
        static DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        let dir = DIR.get_or_init(|| {
            std::env::temp_dir().join(format!("gokeys-tap-test-{}", std::process::id()))
        });
        Arc::new(Mutex::new(MacPermission::with_state_dir(dir.clone())))
    }

    /// Counts timer fires; receives the `info` pointer CoreFoundation hands back.
    extern "C" fn count_ticks(_timer: ffi::CFRunLoopTimerRef, info: *mut std::ffi::c_void) {
        if info.is_null() {
            return;
        }
        // Safety: the test passes a live `AtomicU32` as `info`.
        let counter = unsafe { &*info.cast::<AtomicU32>() };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// A handle built without a run loop is what four crash reports showed:
    /// `CFRunLoopAddSource` called with null, which takes the process down.
    /// `recreate` must refuse before it builds anything.
    #[test]
    fn a_tap_with_no_run_loop_is_never_recreated() {
        let mut handle = TapHandle {
            tap: std::ptr::null_mut(),
            source: std::ptr::null_mut(),
            run_loop: std::ptr::null_mut(),
            info: std::ptr::null_mut(),
            callback: tap_callback,
            enabled_probe: tap_is_enabled,
            valid_probe: tap_is_valid,
        };
        assert!(!handle.recreate(), "no run loop, no tap");
        assert!(
            handle.tap.is_null() && handle.source.is_null(),
            "nothing was built"
        );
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

    /// A processor that panics must not take the process with it: the key goes
    /// through, the panic is counted, the word is reset, and the next key is
    /// handled normally (the lock's poison is recovered, not abandoned).
    #[test]
    fn a_panicking_processor_lets_the_key_through() {
        use gokeys_platform::{Disposition, KeyProcessor};

        struct Panicky {
            calls: AtomicU32,
            resets: Arc<AtomicU32>,
        }

        impl KeyProcessor for Panicky {
            fn process(&mut self, _key: Key) -> Disposition {
                if self.calls.fetch_add(1, Ordering::Relaxed) == 0 {
                    panic!("processor panicked on purpose");
                }
                Disposition::Consumed
            }

            fn note_foreground(&mut self) {
                self.resets.fetch_add(1, Ordering::Relaxed);
            }
        }

        let resets = Arc::new(AtomicU32::new(0));
        let processor: Mutex<Box<dyn KeyProcessor>> = Mutex::new(Box::new(Panicky {
            calls: AtomicU32::new(0),
            resets: Arc::clone(&resets),
        }));
        let shared = Shared::new();

        assert_eq!(
            process_guarded(&processor, &shared, Key::new(Code::Char('a'))),
            Disposition::PassThrough,
            "a panicking processor lets the original key through"
        );
        assert_eq!(shared.stats().panics, 1, "the panic is counted");
        assert_eq!(
            resets.load(Ordering::Relaxed),
            1,
            "the word in flight is reset"
        );

        // Poison is recovered: one panic does not silence the input method.
        assert_eq!(
            process_guarded(&processor, &shared, Key::new(Code::Char('r'))),
            Disposition::Consumed
        );
        assert_eq!(shared.stats().panics, 1);
    }

    /// The callback guard itself: whatever panics, the event Core Graphics
    /// handed in is what goes back out.
    #[test]
    fn a_panicking_callback_returns_the_original_event() {
        let shared = Shared::new();
        let event = 0x1234_usize as ffi::CGEventRef;
        let returned = guarded(&shared, || event, || panic!("callback panicked on purpose"));
        assert_eq!(returned as usize, 0x1234);
        assert_eq!(shared.stats().panics, 1);
    }

    /// The app a key is addressed to reaches the processor *before* the key.
    ///
    /// Drives `tap_callback` itself with real `CGEvent`s (a synthetic keyboard
    /// event is a local object; nothing is posted to the desktop), so the order
    /// asserted here is the order the tap really runs in. The keys arrive back
    /// to back with no poll in between, which is exactly the case the
    /// one-second poll misses.
    #[test]
    fn app_switch_is_seen_before_the_first_key() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        struct Recorder {
            log: Arc<StdMutex<Vec<String>>>,
        }

        impl KeyProcessor for Recorder {
            fn process(&mut self, key: Key) -> Disposition {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("key {}", key.text().unwrap_or('?')));
                Disposition::PassThrough
            }

            fn note_foreground(&mut self) {
                self.log.lock().unwrap().push("reset".to_owned());
            }

            fn note_app(&mut self, app: &AppId) {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("app {}", app.as_str()));
            }
        }

        /// Pid -> bundle, without asking the OS.
        fn resolve(pid: i32) -> Option<AppId> {
            match pid {
                100 => Some(AppId::new("com.example.one")),
                200 => Some(AppId::new("com.example.two")),
                _ => None,
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let log = Arc::new(StdMutex::new(Vec::new()));

        let mut state = Box::new(TapState {
            shared: Arc::clone(&shared),
            processor: Mutex::new(Box::new(Recorder {
                log: Arc::clone(&log),
            })),
            permission: fake_permission(),
            watchdog: Watchdog::new(DEFAULT_BACKOFF),
            layout: LayoutCache::new(),
            doorbell: Arc::new(events::Doorbell::new()),
            door_source: std::ptr::null_mut(),
            pause: Pause::default(),
            clock: || 1,
            awake_ticks: 0,
            last_tick_ms: 0,
            seen_foreground: shared.foreground_generation(),
            app_switch: AppSwitch::new(),
            last_flags: 0,
            chord: None,
            session_probe: || Some(true),
            screen_probe: || Some(false),
            display_probe: || Some(false),
            disable_tap: |_tap| {},
            enable_tap: |_tap| true,
            drop_tap: drop_tap_os,
            probe_permission_os: no_permission_probe,
            rearm: Watchdog::tick,
            resolve_app: resolve,
            event_names_app: false,
            timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
            handle: TapHandle {
                tap: std::ptr::null_mut(),
                source: std::ptr::null_mut(),
                run_loop: std::ptr::null_mut(),
                info: std::ptr::null_mut(),
                callback: tap_callback,
                enabled_probe: tap_is_enabled,
                valid_probe: tap_is_valid,
            },
        });
        let info: *mut TapState = &mut *state;

        // a (pid 100), r (pid 100), a (pid 200), b (pid 100).
        for (pid, keycode) in [(100, 0u16), (100, 15), (200, 0), (100, 11)] {
            let event =
                unsafe { ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), keycode, true) };
            assert!(!event.is_null());
            unsafe {
                ffi::CGEventSetIntegerValueField(
                    event,
                    ffi::K_CG_EVENT_TARGET_UNIX_PROCESS_ID,
                    i64::from(pid),
                );
                let result = tap_callback(
                    std::ptr::null_mut(),
                    ffi::K_CG_EVENT_KEY_DOWN,
                    event,
                    info.cast(),
                );
                assert_eq!(result, event, "a pass-through returns the original");
                ffi::CFRelease(event);
            }
        }

        assert_eq!(
            *log.lock().unwrap(),
            [
                "reset",
                "app com.example.one",
                "key a",
                "key r",
                "reset",
                "app com.example.two",
                "key a",
                "reset",
                "app com.example.one",
                "key b",
            ]
        );
    }

    /// When an event names no app, the poller's answer must reach the processor
    /// too — but once an event has named one, the poller never overrides it.
    #[test]
    fn the_poller_fills_in_only_while_events_name_no_app() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        struct Recorder {
            log: Arc<StdMutex<Vec<String>>>,
        }

        impl KeyProcessor for Recorder {
            fn process(&mut self, _key: Key) -> Disposition {
                Disposition::PassThrough
            }

            fn note_app(&mut self, app: &AppId) {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("app {}", app.as_str()));
            }
        }

        fn resolve(_pid: i32) -> Option<AppId> {
            None
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let mut state = Box::new(TapState {
            shared: Arc::clone(&shared),
            processor: Mutex::new(Box::new(Recorder {
                log: Arc::clone(&log),
            })),
            permission: fake_permission(),
            watchdog: Watchdog::new(DEFAULT_BACKOFF),
            layout: LayoutCache::new(),
            doorbell: Arc::new(events::Doorbell::new()),
            door_source: std::ptr::null_mut(),
            pause: Pause::default(),
            clock: || 1,
            awake_ticks: 0,
            last_tick_ms: 0,
            seen_foreground: shared.foreground_generation(),
            app_switch: AppSwitch::new(),
            last_flags: 0,
            chord: None,
            session_probe: || Some(true),
            screen_probe: || Some(false),
            display_probe: || Some(false),
            disable_tap: |_tap| {},
            enable_tap: |_tap| true,
            drop_tap: drop_tap_os,
            probe_permission_os: no_permission_probe,
            rearm: Watchdog::tick,
            resolve_app: resolve,
            event_names_app: false,
            timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
            handle: TapHandle {
                tap: std::ptr::null_mut(),
                source: std::ptr::null_mut(),
                run_loop: std::ptr::null_mut(),
                info: std::ptr::null_mut(),
                callback: tap_callback,
                enabled_probe: tap_is_enabled,
                valid_probe: tap_is_valid,
            },
        });
        let info: *mut TapState = &mut *state;

        // A poll names an app while the events carry no pid: the processor
        // hears it, or the per-app workarounds never switch on.
        shared.set_foreground(Some(AppId::new("com.example.polled")));
        let press = |state_info: *mut TapState, pid: i64| {
            let event = unsafe { ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, true) };
            unsafe {
                ffi::CGEventSetIntegerValueField(
                    event,
                    ffi::K_CG_EVENT_TARGET_UNIX_PROCESS_ID,
                    pid,
                );
                let result = tap_callback(
                    std::ptr::null_mut(),
                    ffi::K_CG_EVENT_KEY_DOWN,
                    event,
                    state_info.cast(),
                );
                assert_eq!(result, event);
                ffi::CFRelease(event);
            }
        };
        press(info, 0);
        assert_eq!(*log.lock().unwrap(), ["app com.example.polled"]);

        // Now an event names its app: the poller's later answer must not
        // overwrite it (Spotlight is frontmost for the tap, not for NSWorkspace).
        press(info, 100);
        let named_by_event = log.lock().unwrap().last().cloned();
        shared.set_foreground(Some(AppId::new("com.example.underneath")));
        press(info, 0);
        assert_eq!(
            log.lock().unwrap().last().cloned(),
            named_by_event,
            "the poller must not override an app the event named"
        );
    }

    /// One panic in a notice must not silence the notices for good.
    ///
    /// The guard used to be taken inside the caught closure, so the panic
    /// poisoned the processor's mutex and every later `try_lock` failed: app
    /// switches, clicks and modifier changes stopped reaching the processor for
    /// the rest of the process.
    #[test]
    fn a_panicking_notice_does_not_silence_the_next_one() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        #[derive(Default)]
        struct Panicky {
            seen: Arc<StdMutex<Vec<&'static str>>>,
            panics: u32,
        }

        impl Panicky {
            /// Panic once, then record: the second call must arrive.
            fn note(&mut self, what: &'static str) {
                if self.panics > 0 {
                    self.panics -= 1;
                    panic!("{what} panicked on purpose");
                }
                self.seen.lock().unwrap().push(what);
            }
        }

        impl KeyProcessor for Panicky {
            fn process(&mut self, _key: Key) -> Disposition {
                Disposition::PassThrough
            }

            fn note_foreground(&mut self) {
                self.note("foreground");
            }

            fn note_app(&mut self, _app: &AppId) {
                self.note("app");
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let processor: Mutex<Box<dyn KeyProcessor>> = Mutex::new(Box::new(Panicky {
            seen: Arc::clone(&seen),
            panics: 1,
        }));

        // First notice panics in note_foreground. With the guard taken inside
        // the caught closure that would poison the mutex and every later notice
        // would be skipped; with an early return here, that switch's note_app
        // would be lost instead.
        notify_switch(
            &processor,
            &shared,
            &AppChange::Named(AppId::new("com.example.one")),
        );
        assert_eq!(shared.stats().panics, 1, "the panic is counted");

        // The next notice must still arrive.
        notify_switch(
            &processor,
            &shared,
            &AppChange::Named(AppId::new("com.example.two")),
        );
        assert_eq!(
            *seen.lock().unwrap(),
            // The panicking switch still delivered its app name, and the next
            // switch delivered both notices: a panic costs one call, not the
            // rest of the process.
            ["app", "foreground", "app"],
            "notices resume after a panic, and the app name is not lost"
        );
    }

    /// And a panicking `note_app` still leaves the word reset done, because the
    /// two notices are guarded separately.
    #[test]
    fn a_panicking_note_app_still_ends_the_word() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        struct ResetOnly {
            resets: Arc<StdMutex<u32>>,
        }

        impl KeyProcessor for ResetOnly {
            fn process(&mut self, _key: Key) -> Disposition {
                Disposition::PassThrough
            }

            fn note_foreground(&mut self) {
                *self.resets.lock().unwrap() += 1;
            }

            fn note_app(&mut self, _app: &AppId) {
                panic!("note_app panicked on purpose");
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let resets = Arc::new(StdMutex::new(0));
        let processor: Mutex<Box<dyn KeyProcessor>> = Mutex::new(Box::new(ResetOnly {
            resets: Arc::clone(&resets),
        }));

        notify_switch(
            &processor,
            &shared,
            &AppChange::Named(AppId::new("com.example.app")),
        );
        assert_eq!(*resets.lock().unwrap(), 1, "the word was reset first");
        assert_eq!(shared.stats().panics, 1);
    }

    /// The same for the pointer and modifier notices, through the real callback.
    #[test]
    fn a_panicking_pointer_or_modifier_notice_recovers() {
        use gokeys_platform::{Disposition, KeyProcessor, Permission};

        struct Panicky {
            pointer_panicked: bool,
            modifier_panicked: bool,
            modifiers_seen: u32,
        }

        impl KeyProcessor for Panicky {
            fn process(&mut self, _key: Key) -> Disposition {
                Disposition::PassThrough
            }

            fn note_pointer(&mut self) {
                if !self.pointer_panicked {
                    self.pointer_panicked = true;
                    panic!("note_pointer panicked on purpose");
                }
            }

            fn modifiers_changed(&mut self, _before: Modifiers, _after: Modifiers) -> Disposition {
                self.modifiers_seen += 1;
                if !self.modifier_panicked {
                    self.modifier_panicked = true;
                    panic!("modifiers_changed panicked on purpose");
                }
                Disposition::Consumed
            }
        }

        fn state_with(shared: &Arc<Shared>, processor: Box<dyn KeyProcessor>) -> Box<TapState> {
            fn resolve(_pid: i32) -> Option<AppId> {
                None
            }
            Box::new(TapState {
                shared: Arc::clone(shared),
                processor: Mutex::new(processor),
                permission: fake_permission(),
                watchdog: Watchdog::new(DEFAULT_BACKOFF),
                layout: LayoutCache::new(),
                doorbell: Arc::new(events::Doorbell::new()),
                door_source: std::ptr::null_mut(),
                pause: Pause::default(),
                clock: || 1,
                awake_ticks: 0,
                last_tick_ms: 0,
                seen_foreground: shared.foreground_generation(),
                app_switch: AppSwitch::new(),
                last_flags: 0,
                chord: None,
                session_probe: || Some(true),
                screen_probe: || Some(false),
                display_probe: || Some(false),
                disable_tap: |_tap| {},
                enable_tap: |_tap| true,
                drop_tap: drop_tap_os,
                probe_permission_os: no_permission_probe,
                rearm: Watchdog::tick,
                resolve_app: resolve,
                event_names_app: false,
                timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
                handle: TapHandle {
                    tap: std::ptr::null_mut(),
                    source: std::ptr::null_mut(),
                    run_loop: std::ptr::null_mut(),
                    info: std::ptr::null_mut(),
                    callback: tap_callback,
                    enabled_probe: tap_is_enabled,
                    valid_probe: tap_is_valid,
                },
            })
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let mut state = state_with(
            &shared,
            Box::new(Panicky {
                pointer_panicked: false,
                modifier_panicked: false,
                modifiers_seen: 0,
            }),
        );
        let info: *mut TapState = &mut *state;
        let proxy: ffi::CGEventTapProxy = std::ptr::null_mut();

        unsafe {
            // Two clicks: the first panics while holding the lock. The second
            // must still reach the processor; without the recovery the lock
            // stays poisoned and it is silently skipped.
            let mouse = ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, true);
            assert!(!mouse.is_null());
            tap_callback(proxy, ffi::K_CG_EVENT_LEFT_MOUSE_DOWN, mouse, info.cast());
            tap_callback(proxy, ffi::K_CG_EVENT_LEFT_MOUSE_DOWN, mouse, info.cast());
            ffi::CFRelease(mouse);
            assert_eq!(
                state.shared.stats().panics,
                1,
                "the pointer panic is counted"
            );

            // Two modifier changes: the first panics, the second is honoured.
            let flags = ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, true);
            assert!(!flags.is_null());
            // Shift down, then Shift up: two real changes, the first one
            // panicking inside the processor.
            ffi::CGEventSetFlags(flags, ffi::K_CG_EVENT_FLAG_MASK_SHIFT);
            let first = tap_callback(proxy, ffi::K_CG_EVENT_FLAGS_CHANGED, flags, info.cast());
            assert_eq!(first, flags, "a panicking change passes through");
            ffi::CGEventSetFlags(flags, 0);
            let second = tap_callback(proxy, ffi::K_CG_EVENT_FLAGS_CHANGED, flags, info.cast());
            assert_eq!(
                second,
                std::ptr::null_mut(),
                "after the panic the processor's Consumed is honoured, not skipped"
            );
            ffi::CFRelease(flags);
        }
        assert_eq!(state.shared.stats().panics, 2);
    }

    /// The precedence of the health decision, which the tick must not get wrong
    /// even when the softer observations are louder.
    #[test]
    fn a_dead_tap_wins_over_a_panic_or_a_slow_key() {
        use gokeys_platform::{Dead, Health, SecureInput};

        // Dead beats everything: nothing is captured, so nothing softer is a
        // true description. This is the state #56 caught being masked for ten
        // seconds after a panic.
        assert_eq!(
            decide_health(
                Health::Dead(Dead::TapDisabled),
                true,
                true,
                Some(Health::Degraded(Degraded::SecureInput(
                    SecureInput::default()
                ))),
            ),
            Health::Dead(Dead::TapDisabled)
        );

        // Secure Input outranks a stale latency reading and a recent panic:
        // while another app holds the keyboard no key arrives, so the last
        // latency sample can never expire on its own, and "paused by <app>" is
        // the only useful message. (#69 item 2)
        assert_eq!(
            decide_health(
                Health::Healthy,
                true,
                true,
                Some(Health::Degraded(Degraded::SecureInput(
                    SecureInput::default()
                )))
            ),
            Health::Degraded(Degraded::SecureInput(SecureInput::default()))
        );

        // A caught panic is visible while nothing is dead or paused.
        assert_eq!(
            decide_health(Health::Healthy, true, false, None),
            Health::Degraded(Degraded::PartialCapture)
        );
        // A slow key is visible too, and a panic outranks it.
        assert_eq!(
            decide_health(Health::Healthy, false, true, None),
            Health::Degraded(Degraded::LatencyBudgetExceeded)
        );
        assert_eq!(
            decide_health(Health::Healthy, true, true, None),
            Health::Degraded(Degraded::PartialCapture)
        );
        // A re-armed tap keeps its own degraded reason.
        assert_eq!(
            decide_health(
                Health::Degraded(Degraded::TapReinstalled),
                false,
                false,
                None
            ),
            Health::Degraded(Degraded::TapReinstalled)
        );
        // Secure Input is reported when nothing worse is going on, and it is the
        // only state that comes from the probe rather than the watchdog.
        assert_eq!(
            decide_health(
                Health::Healthy,
                false,
                false,
                Some(Health::Degraded(Degraded::SecureInput(
                    SecureInput::default()
                )))
            ),
            Health::Degraded(Degraded::SecureInput(SecureInput::default()))
        );
        assert_eq!(
            decide_health(Health::Healthy, false, false, None),
            Health::Healthy
        );
    }

    /// A panic stays visible for a while and then stops: the flag the tick reads
    /// must not be permanently true (it would mask a later dead tap) or
    /// permanently false (a caught panic would vanish on the next tick).
    #[test]
    fn a_panic_is_visible_for_a_while_and_then_clears() {
        let shared = Shared::new();
        assert!(!shared.panicked_recently(), "nothing has happened yet");
        shared.note_panic();
        assert!(shared.panicked_recently(), "a fresh panic is visible");
        assert!(shared.panicked_within(10_000), "for ten seconds");
        // And it expires: a permanent flag would hide every dead tap after the
        // first panic, which is the bug the window exists to avoid.
        assert!(
            !shared.panicked_within(0),
            "the window closes, so the flag cannot be permanent"
        );
        assert!(
            shared.panicked_within(60_000),
            "a wider window still sees it"
        );
        assert_eq!(shared.stats().panics, 1, "the counter is permanent");
    }

    /// One `set_health` per tick, whatever the tick found.
    ///
    /// `on_tick` is driven for real here: the re-arm step is a no-op, so no tap
    /// is created, but everything else — the permission gate, the probes, the
    /// decision, the publication — is the shipping code. A reader between two
    /// publications would see an intermediate value and publish a false
    /// `HealthChanged`; inside a password prompt that is the paused message
    /// flickering every second.
    #[test]
    fn the_tick_publishes_one_state() {
        use gokeys_platform::{Health, NullProcessor, Permission};

        fn no_rearm(_watchdog: &mut Watchdog, _handle: &mut TapHandle, _now: u64) -> ReArm {
            ReArm::Healthy
        }

        fn state_with(shared: &Arc<Shared>) -> Box<TapState> {
            fn resolve(_pid: i32) -> Option<AppId> {
                None
            }
            Box::new(TapState {
                shared: Arc::clone(shared),
                processor: Mutex::new(Box::new(NullProcessor)),
                permission: fake_permission(),
                watchdog: Watchdog::new(DEFAULT_BACKOFF),
                layout: LayoutCache::new(),
                doorbell: Arc::new(events::Doorbell::new()),
                door_source: std::ptr::null_mut(),
                pause: Pause::default(),
                clock: || 1,
                awake_ticks: 0,
                last_tick_ms: 0,
                seen_foreground: shared.foreground_generation(),
                app_switch: AppSwitch::new(),
                last_flags: 0,
                chord: None,
                session_probe: || Some(true),
                screen_probe: || Some(false),
                display_probe: || Some(false),
                disable_tap: |_tap| {},
                enable_tap: |_tap| true,
                drop_tap: drop_tap_os,
                probe_permission_os: no_permission_probe,
                rearm: no_rearm,
                resolve_app: resolve,
                event_names_app: false,
                timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
                handle: TapHandle {
                    tap: std::ptr::null_mut(),
                    source: std::ptr::null_mut(),
                    run_loop: std::ptr::null_mut(),
                    info: std::ptr::null_mut(),
                    callback: tap_callback,
                    enabled_probe: tap_is_enabled,
                    valid_probe: tap_is_valid,
                },
            })
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        shared.note_panic();
        let before = shared.health_writes();
        let mut state = state_with(&shared);
        state.on_tick();
        assert_eq!(
            shared.health_writes() - before,
            1,
            "the tick must publish exactly one health value"
        );

        // The watchdog reports this null port dead, and dead wins over the
        // recent panic instead of being hidden by it (#56 item 2).
        assert_eq!(
            shared.health(),
            Health::Dead(Dead::TapDisabled),
            "a dead tap outranks a recent panic"
        );
    }

    /// Secure Input must beat a stale latency sample, and only a dead tap
    /// outranks it.
    ///
    /// `last_latency_us` only changes when a key arrives, and while another app
    /// holds Secure Input no key arrives: a slow key just before a password
    /// prompt would otherwise keep reporting a latency problem instead of the
    /// paused state that names the holding app. `publish_health` carries the
    /// probe's answer into the decision, so driving it with a real over-budget
    /// sample is the whole path.
    #[test]
    fn secure_input_beats_a_stale_latency_sample() {
        use gokeys_platform::{Health, NullProcessor, Permission, SecureInput};

        fn no_rearm(_watchdog: &mut Watchdog, _handle: &mut TapHandle, _now: u64) -> ReArm {
            ReArm::Healthy
        }

        fn state_with(shared: &Arc<Shared>) -> Box<TapState> {
            fn resolve(_pid: i32) -> Option<AppId> {
                None
            }
            Box::new(TapState {
                shared: Arc::clone(shared),
                processor: Mutex::new(Box::new(NullProcessor)),
                permission: fake_permission(),
                watchdog: Watchdog::new(DEFAULT_BACKOFF),
                layout: LayoutCache::new(),
                doorbell: Arc::new(events::Doorbell::new()),
                door_source: std::ptr::null_mut(),
                pause: Pause::default(),
                clock: || 1,
                awake_ticks: 0,
                last_tick_ms: 0,
                seen_foreground: shared.foreground_generation(),
                app_switch: AppSwitch::new(),
                last_flags: 0,
                chord: None,
                session_probe: || Some(true),
                screen_probe: || Some(false),
                display_probe: || Some(false),
                disable_tap: |_tap| {},
                enable_tap: |_tap| true,
                drop_tap: drop_tap_os,
                probe_permission_os: no_permission_probe,
                rearm: no_rearm,
                resolve_app: resolve,
                event_names_app: false,
                timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
                handle: TapHandle {
                    tap: std::ptr::null_mut(),
                    source: std::ptr::null_mut(),
                    run_loop: std::ptr::null_mut(),
                    info: std::ptr::null_mut(),
                    callback: tap_callback,
                    enabled_probe: tap_is_enabled,
                    valid_probe: tap_is_valid,
                },
            })
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        // A slow last callback, the way the callback records one.
        shared.note_latency(LATENCY_BUDGET_US + 1);
        let mut state = state_with(&shared);

        // No tap in this state, so the watchdog would say Dead. Claim a healthy
        // tap for the duration of the decision by using the pure function with
        // the same inputs, plus the probe's answer.
        assert_eq!(
            decide_health(
                Health::Healthy,
                shared.panicked_recently(),
                shared.stats().last_latency_us > LATENCY_BUDGET_US,
                Some(Health::Degraded(Degraded::SecureInput(
                    SecureInput::default()
                ))),
            ),
            Health::Degraded(Degraded::SecureInput(SecureInput::default())),
            "a paused keyboard is the message, not a latency sample that cannot expire"
        );

        // And through `publish_health`, where a dead tap still wins.
        state.publish_health(Some(SecureInput::default()), shared.now_ms());
        assert_eq!(
            shared.health(),
            Health::Dead(Dead::TapDisabled),
            "dead is still the only state that outranks the paused one"
        );
    }
    /// A `TapState` for the session-event tests: no real tap, a counting re-arm,
    /// and a console probe the test chooses.
    fn session_state(
        shared: &Arc<Shared>,
        processor: Box<dyn KeyProcessor>,
        rearm: fn(&mut Watchdog, &mut TapHandle, u64) -> ReArm,
        session_probe: fn() -> Option<bool>,
    ) -> Box<TapState> {
        session_state_with(shared, processor, rearm, session_probe, || Some(false))
    }

    /// The same, with the screen probe chosen too. Each state gets its own
    /// doorbell, so no test can drain another's messages.
    fn session_state_with(
        shared: &Arc<Shared>,
        processor: Box<dyn KeyProcessor>,
        rearm: fn(&mut Watchdog, &mut TapHandle, u64) -> ReArm,
        session_probe: fn() -> Option<bool>,
        screen_probe: fn() -> Option<bool>,
    ) -> Box<TapState> {
        fn resolve(_pid: i32) -> Option<AppId> {
            None
        }
        Box::new(TapState {
            shared: Arc::clone(shared),
            processor: Mutex::new(processor),
            permission: fake_permission(),
            watchdog: Watchdog::new(DEFAULT_BACKOFF),
            layout: LayoutCache::new(),
            doorbell: Arc::new(events::Doorbell::new()),
            door_source: std::ptr::null_mut(),
            pause: Pause::default(),
            clock: || 1,
            awake_ticks: 0,
            last_tick_ms: 0,
            seen_foreground: shared.foreground_generation(),
            app_switch: AppSwitch::new(),
            last_flags: 0,
            chord: None,
            session_probe,
            screen_probe,
            display_probe: || Some(false),
            disable_tap: |_tap| {},
            enable_tap: |_tap| true,
            drop_tap: drop_tap_os,
            probe_permission_os: no_permission_probe,
            rearm,
            resolve_app: resolve,
            event_names_app: false,
            timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
            handle: TapHandle {
                tap: std::ptr::null_mut(),
                source: std::ptr::null_mut(),
                run_loop: std::ptr::null_mut(),
                info: std::ptr::null_mut(),
                callback: tap_callback,
                enabled_probe: tap_is_enabled,
                valid_probe: tap_is_valid,
            },
        })
    }

    /// Counts processor notifications, so "the word ended" is observable.
    struct Notifier {
        resets: Arc<AtomicU32>,
        apps: Arc<Mutex<Vec<String>>>,
    }

    impl KeyProcessor for Notifier {
        fn process(&mut self, _key: Key) -> Disposition {
            Disposition::PassThrough
        }

        fn note_foreground(&mut self) {
            self.resets.fetch_add(1, Ordering::Relaxed);
        }

        fn note_app(&mut self, app: &AppId) {
            self.apps
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(app.as_str().to_owned());
        }
    }

    static REARMS: AtomicU32 = AtomicU32::new(0);

    /// The re-arm counter is one static, so the tests that read it take this
    /// lock: two of them in parallel would count each other's re-arms.
    fn counting_serial() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        REARMS.store(0, Ordering::Relaxed);
        guard
    }

    fn counting_rearm(watchdog: &mut Watchdog, handle: &mut TapHandle, now: u64) -> ReArm {
        REARMS.fetch_add(1, Ordering::Relaxed);
        Watchdog::tick(watchdog, handle, now)
    }

    /// Never re-arms: used where the point is that nothing was attempted.
    fn no_rearm_at_all(_watchdog: &mut Watchdog, _handle: &mut TapHandle, _now: u64) -> ReArm {
        ReArm::Healthy
    }

    /// A state paused by `event`, with the OS probes the test chooses.
    fn state_paused_by(
        event: SystemEvent,
        session: fn() -> Option<bool>,
        screen: fn() -> Option<bool>,
    ) -> (Arc<Shared>, Box<TapState>) {
        use gokeys_platform::Permission;

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        shared.set_health(Health::Healthy);
        let resets = Arc::new(AtomicU32::new(0));
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets,
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            counting_rearm,
            session,
            screen,
        );
        state.on_system(event);
        (shared, state)
    }

    /// The pause half of rule 4: sleep and a locked screen stop capture, say
    /// "paused" (never "dead"), end the word, and the one-second tick does not
    /// fight the pause by re-enabling the tap.
    #[test]
    fn sleep_and_a_lock_pause_and_the_tick_does_not_fight_them() {
        let _serial = counting_serial();

        for event in [
            SystemEvent::Sleep,
            SystemEvent::ScreensSleep,
            SystemEvent::ScreenLocked,
        ] {
            let (shared, mut state) = state_paused_by(event, || Some(true), || Some(true));

            assert_eq!(
                shared.health(),
                Health::Degraded(Degraded::SessionInactive),
                "{event:?} must report paused"
            );
            assert!(
                shared.health().is_paused() && !shared.health().is_healthy(),
                "{event:?}: paused, not dead and not healthy"
            );
            assert!(!shared.session_active(), "{event:?} stops capture");

            // The tick that follows must not re-enable the tap: that would be
            // the "relatch" failure in the other direction. The OS still says
            // locked, so the pause survives its own re-check.
            state.on_tick();
            assert_eq!(
                REARMS.load(Ordering::Relaxed),
                0,
                "{event:?} tick stays paused"
            );
            assert_eq!(
                shared.health(),
                Health::Degraded(Degraded::SessionInactive),
                "{event:?} stays paused on the tick"
            );
        }
    }

    /// A pause really disables the tap, not just the flag: that call is what
    /// stops macOS delivering keys into a paused session.
    #[test]
    fn a_pause_disables_the_tap() {
        use gokeys_platform::Permission;

        static DISABLES: AtomicU32 = AtomicU32::new(0);
        fn count_disable(_tap: ffi::CGEventTapRef) {
            DISABLES.fetch_add(1, Ordering::Relaxed);
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(false),
            || Some(false),
        );
        // A non-null handle so the seam is reached; the seam does not touch it.
        state.handle.tap = 0x1_usize as ffi::CGEventTapRef;
        state.disable_tap = count_disable;
        DISABLES.store(0, Ordering::Relaxed);

        state.on_system(SystemEvent::SessionResigned);
        assert_eq!(
            DISABLES.load(Ordering::Relaxed),
            1,
            "a pause must call CGEventTapEnable(tap, false)"
        );
        assert!(!shared.session_active());
    }

    /// The resume half: a wake verifies the tap and publishes what the OS says,
    /// never "healthy" on its own. With no tap to verify, the honest answer is
    /// dead — and that is the assertion.
    #[test]
    fn a_wake_reports_what_the_tap_says_never_healthy_on_its_own() {
        use gokeys_platform::Permission;

        let _serial = counting_serial();
        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let resets = Arc::new(AtomicU32::new(0));
        let mut state = session_state(
            &shared,
            Box::new(Notifier {
                resets: Arc::clone(&resets),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            counting_rearm,
            || Some(true),
        );

        state.on_system(SystemEvent::Sleep);
        assert!(!shared.session_active());

        state.on_system(SystemEvent::Wake);
        assert!(shared.session_active(), "a wake resumes capture");
        assert_eq!(REARMS.load(Ordering::Relaxed), 1, "a wake verifies the tap");
        assert_eq!(
            resets.load(Ordering::Relaxed),
            2,
            "the wake also ends the word"
        );
        assert_eq!(
            shared.health(),
            Health::Dead(Dead::TapDisabled),
            "no tap means dead, not healthy"
        );
        assert!(!shared.health().is_healthy());
    }

    /// A display wake is not an unlock: with the screen still locked, capture
    /// stays off (rule 4's "never look healthy while locked").
    #[test]
    fn a_display_wake_while_locked_stays_paused() {
        use std::sync::atomic::AtomicBool;

        static SCREEN: AtomicBool = AtomicBool::new(true);
        fn screen() -> Option<bool> {
            Some(SCREEN.load(Ordering::Relaxed))
        }

        let _serial = counting_serial();
        SCREEN.store(true, Ordering::Relaxed);
        let (shared, mut state) = state_paused_by(SystemEvent::ScreenLocked, || Some(true), screen);

        state.on_system(SystemEvent::ScreensSleep);
        state.on_system(SystemEvent::ScreensWake);

        assert!(
            !shared.session_active(),
            "a locked screen keeps capture paused through a display wake"
        );
        assert_eq!(shared.health(), Health::Degraded(Degraded::SessionInactive));
        assert_eq!(REARMS.load(Ordering::Relaxed), 0, "the tap stayed off");

        // A wake while locked is not a resume.
        assert!(!shared.session_active(), "and a wake is not an unlock");

        // And the unlock is what resumes it.
        SCREEN.store(false, Ordering::Relaxed);
        state.on_system(SystemEvent::ScreenUnlocked);
        assert!(shared.session_active(), "an unlock resumes capture");
    }

    /// Rule 3 forbids a latch: a "come back" the OS contradicts once must not
    /// leave typing off for good. The tick asks again and resumes by itself.
    #[test]
    fn a_missed_resume_is_recovered_by_the_tick() {
        use gokeys_platform::Permission;
        use std::sync::atomic::AtomicBool;

        static CONSOLE: AtomicBool = AtomicBool::new(false);
        fn console() -> Option<bool> {
            Some(CONSOLE.load(Ordering::Relaxed))
        }

        let _serial = counting_serial();
        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        CONSOLE.store(false, Ordering::Relaxed);
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            counting_rearm,
            console,
            || Some(false),
        );

        // Told "another user is in front", and no come-back event ever arrives.
        state.on_system(SystemEvent::SessionResigned);
        assert!(!shared.session_active());

        // The session came forward; only the tick can notice.
        CONSOLE.store(true, Ordering::Relaxed);
        state.on_tick();

        assert!(
            shared.session_active(),
            "the tick must drop a reason the OS no longer confirms"
        );
        assert_eq!(REARMS.load(Ordering::Relaxed), 1, "and re-arm once");
    }

    /// Two users, one Mac: a wake in the background session must stay paused.
    /// Enabling a tap there captures nothing and would report healthy while the
    /// other user types.
    #[test]
    fn a_wake_while_another_user_is_in_front_stays_paused() {
        let _serial = counting_serial();
        let (shared, mut state) =
            state_paused_by(SystemEvent::SessionResigned, || Some(false), || Some(false));

        state.on_system(SystemEvent::SessionBecameActive);
        assert!(!shared.session_active(), "another user is in front");
        assert_eq!(shared.health(), Health::Degraded(Degraded::SessionInactive));
        assert_eq!(REARMS.load(Ordering::Relaxed), 0, "no tap is enabled there");
    }

    /// A sleep whose wake notification never arrived is still a sleep that
    /// ended: the tick notices the suspension by the gap on the clock that keeps
    /// counting while the machine is asleep.
    #[test]
    fn a_sleep_gap_clears_the_sleep_reason() {
        use std::sync::atomic::{AtomicU64, Ordering};

        static CLOCK: AtomicU64 = AtomicU64::new(0);
        fn clock() -> u64 {
            CLOCK.load(Ordering::Relaxed)
        }

        let _serial = counting_serial();
        CLOCK.store(1_000, Ordering::Relaxed);
        let (shared, mut state) =
            state_paused_by(SystemEvent::Sleep, || Some(true), || Some(false));
        state.clock = clock;

        // The first tick has no earlier reading: the pause stands.
        state.on_tick();
        assert!(!shared.session_active(), "no gap seen yet");

        // Ten seconds later on the sleep-counting clock: the machine slept.
        CLOCK.store(11_000, Ordering::Relaxed);
        state.on_tick();
        assert!(
            shared.session_active(),
            "a gap on CLOCK_MONOTONIC_RAW means the sleep is over"
        );
    }

    /// A missed display wake: the process never sleeps for the display, so no
    /// clock can catch it. The tick asks the window server.
    #[test]
    fn a_missed_display_wake_is_recovered_by_the_tick() {
        use std::sync::atomic::AtomicBool;

        static AWAKE: AtomicBool = AtomicBool::new(false);
        fn display() -> Option<bool> {
            Some(!AWAKE.load(Ordering::Relaxed))
        }

        let _serial = counting_serial();
        AWAKE.store(false, Ordering::Relaxed);
        let (shared, mut state) =
            state_paused_by(SystemEvent::ScreensSleep, || Some(true), || Some(false));
        state.display_probe = display;
        assert!(!shared.session_active());

        // The display came back; no notification reached us.
        AWAKE.store(true, Ordering::Relaxed);
        state.on_tick();
        assert!(
            shared.session_active(),
            "the tick asked the window server and the display is awake"
        );
    }

    /// The OS reporting a lock the tick had not seen pauses capture on that
    /// tick, rather than letting it stay on.
    #[test]
    fn a_lock_the_os_reports_pauses_on_the_next_tick() {
        use gokeys_platform::Permission;
        use std::sync::atomic::AtomicBool;

        static LOCKED: AtomicBool = AtomicBool::new(true);
        fn locked() -> Option<bool> {
            Some(LOCKED.load(Ordering::Relaxed))
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
            locked,
        );
        assert!(shared.session_active(), "nothing paused it yet");

        LOCKED.store(true, Ordering::Relaxed);
        state.on_tick();
        assert!(
            shared.health().is_paused(),
            "a lock the OS reports must pause the capture"
        );
        assert!(!shared.session_active());
    }

    /// The verifier's probe: a tick that took the permission early return after
    /// the reasons cleared must not leave capture off once permission returns.
    #[test]
    fn a_resume_skipped_by_a_missing_permission_is_taken_later() {
        use gokeys_platform::Permission;

        let _serial = counting_serial();
        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            counting_rearm,
            || Some(true),
            || Some(false),
        );
        state.on_system(SystemEvent::ScreenLocked);
        assert!(!shared.session_active());

        // Permission disappears, and the reason clears during the same tick.
        shared.set_permission(Permission::Missing);
        state.pause.clear();
        state.on_tick();
        assert_eq!(
            shared.health(),
            Health::Dead(Dead::Permission(Permission::Missing)),
            "the permission is what the status must report"
        );
        assert!(!shared.session_active());

        // Granted again: the next tick must resume by itself.
        shared.set_permission(Permission::Granted);
        state.on_tick();
        assert!(
            shared.session_active(),
            "an empty pause with capture off must be resumed, not latched"
        );
    }

    /// A revoked permission noticed on the next tick must drop the capture,
    /// not merely stop using it — and must come back by itself once granted.
    ///
    /// `GX#94`: a session tap left installed without Accessibility routes every
    /// key to a process that cannot answer, which users report as a frozen
    /// keyboard and mouse. Nothing here touches this Mac's privacy settings: the
    /// probe is injected.
    #[test]
    fn a_revoked_permission_drops_the_capture_and_a_grant_rebuilds_it() {
        use gokeys_platform::Permission;
        use std::sync::atomic::AtomicBool;

        static GRANTED: AtomicBool = AtomicBool::new(true);
        static DROPPED: AtomicU32 = AtomicU32::new(0);

        fn injected(_permission: &mut MacPermission) -> Option<Permission> {
            Some(if GRANTED.load(Ordering::SeqCst) {
                Permission::Granted
            } else {
                Permission::Missing
            })
        }
        fn note_drop(handle: &mut TapHandle) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
            // The real drop forgets the tap; a fake that kept it would drop it
            // again on every tick, which is the state this bug was.
            handle.tap = std::ptr::null_mut();
        }
        fn fake_rearm(watchdog: &mut Watchdog, handle: &mut TapHandle, _now: u64) -> ReArm {
            // The real watchdog creates a fresh tap when it finds none
            // (`rearm` -> `create_tap`). This stand-in does the same thing
            // visibly: a fake that answered ReEnabled while leaving the handle
            // null would prove only the answer, not that the capture came back.
            let _ = watchdog;
            if handle.tap.is_null() {
                handle.tap = 1usize as *mut std::ffi::c_void;
                ReArm::ReEnabled
            } else {
                ReArm::Healthy
            }
        }

        let _serial = counting_serial();
        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        shared.set_session_active(true);
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            fake_rearm,
            || Some(true),
            || Some(false),
        );
        state.probe_permission_os = injected;
        state.drop_tap = note_drop;
        // The tap handle is a stand-in, so nothing may hand it to the real
        // window server: enabling and disabling are recorded, not performed.
        state.enable_tap = |_tap| true;
        state.disable_tap = |_tap| {};
        // A live tap, so the drop is observable without creating a real one.
        state.handle.tap = 1usize as *mut std::ffi::c_void;
        state.handle.enabled_probe = |_tap| true;
        state.handle.valid_probe = |_tap| true;

        // Revoked between ticks: the very next tick must notice, drop the tap and
        // turn capture off.
        GRANTED.store(false, Ordering::SeqCst);
        state.on_tick();
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            1,
            "the capture is dropped, not left installed"
        );
        assert!(!shared.session_active(), "capture is off");
        assert_eq!(
            shared.health(),
            Health::Dead(Dead::Permission(Permission::Missing))
        );

        // The tick keeps asking, so a second tick changes nothing more.
        state.on_tick();
        assert_eq!(
            DROPPED.load(Ordering::SeqCst),
            1,
            "one drop, not one per tick"
        );

        // Granted again: the next tick returns by itself, tap and all.
        assert!(state.handle.tap.is_null(), "the drop really forgot the tap");
        GRANTED.store(true, Ordering::SeqCst);
        state.on_tick();
        assert!(shared.session_active(), "the grant brings capture back");
        assert!(
            !state.handle.tap.is_null(),
            "and with a tap installed again, not merely a flag"
        );
    }

    /// While paused an OS disable event only records: re-enabling there would
    /// undo the pause, and the pause itself is what disabled the tap.
    #[test]
    fn a_disable_event_while_paused_only_records() {
        let (shared, mut state) =
            state_paused_by(SystemEvent::ScreenLocked, || Some(true), || Some(true));
        shared.clear_error();
        let rearms = shared.stats().rearm_count;

        state.on_disabled(DisableKind::UserInput);

        assert_eq!(
            shared.health(),
            Health::Degraded(Degraded::SessionInactive),
            "a disable event must not undo a pause"
        );
        assert!(!shared.session_active(), "still paused");
        assert_eq!(shared.stats().rearm_count, rearms, "no re-arm was counted");
        let note = shared.last_error().unwrap_or_default();
        assert!(
            note.contains("tap disabled by user input"),
            "the disable is recorded, got {note:?}"
        );
    }

    /// With no tap, a disable event records and stops: `CGEventTapEnable(NULL)`
    /// is the crash the verifier hit.
    #[test]
    fn a_disable_event_without_a_tap_only_records() {
        use gokeys_platform::Permission;

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let mut state = session_state(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
        );
        state.on_disabled(DisableKind::Timeout);
        assert!(shared
            .last_error()
            .unwrap_or_default()
            .contains("tap disabled by timeout"));
        assert_ne!(
            shared.health(),
            Health::Healthy,
            "nothing is healthy without a tap"
        );
    }

    /// The layout and the language arrive from the main thread; the callback
    /// reads only the copy. `vOtherLanguage` then decides whether to compose.
    #[test]
    fn a_snapshot_from_the_main_thread_drives_the_layout_and_the_language() {
        use gokeys_core::Config;
        use gokeys_platform::Permission;

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        shared.set_host_flags(&Config {
            other_language: true,
            ..Config::default()
        });
        let mut state = session_state(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
        );

        // Unknown language, layout present: never compose as English.
        state.on_message(Message::Input(Arc::new(events::InputSnapshot::from_parts(
            Some(&[1, 2, 3, 4]),
            40,
            None,
        ))));
        assert_eq!(state.layout.bytes, vec![1, 2, 3, 4]);
        assert_eq!(state.layout.kbd_type, 40);
        assert!(!shared.may_compose(), "unknown is not English");

        state.on_message(Message::Input(Arc::new(events::InputSnapshot::from_parts(
            None,
            41,
            Some("vi"),
        ))));
        assert!(
            state.layout.bytes.is_empty(),
            "a source without data clears it"
        );
        assert!(!shared.may_compose(), "vi is not English either");

        state.on_message(Message::Input(Arc::new(events::InputSnapshot::from_parts(
            None,
            41,
            Some("en-GB"),
        ))));
        assert!(shared.may_compose(), "English may compose");
    }

    /// The four orders a person can type ⌥Z in, through `TapState` with BUILT
    /// events: the tap hands the processor exactly one chord key in each order,
    /// so the switch can only happen once.
    ///
    /// The processor here is a recorder, not the daemon's: `gokeys-macos` cannot
    /// depend on `gokeys-daemon` (the daemon depends on this crate), and the
    /// daemon's own test replays the same orders through the real `Processor`.
    #[test]
    fn every_order_of_the_chord_hands_the_processor_one_chord_key() {
        use gokeys_platform::Permission;

        /// Records what the tap delivered, and swallows Option+Z.
        struct Recorder(Arc<Mutex<Vec<Key>>>);

        impl KeyProcessor for Recorder {
            fn process(&mut self, key: Key) -> Disposition {
                self.0.lock().unwrap().push(key);
                if key.mods.alt && key.code == Code::Char('z') {
                    return Disposition::Consumed;
                }
                Disposition::PassThrough
            }
        }

        for order in [
            &["alt-down", "z-down", "alt-up", "z-up"][..],
            &["alt-down", "z-down", "z-up", "alt-up"][..],
            &["alt-down", "z-down", "z-up"][..],
        ] {
            let shared = Shared::new();
            shared.set_permission(Permission::Granted);
            let seen = Arc::new(Mutex::new(Vec::new()));
            let mut state = session_state(
                &shared,
                Box::new(Recorder(Arc::clone(&seen))),
                no_rearm_at_all,
                || Some(true),
            );
            state.layout.bytes.clear();

            let mut swallowed = 0;
            for step in order {
                let (kind, event) = match *step {
                    "alt-down" => (
                        ffi::K_CG_EVENT_FLAGS_CHANGED,
                        flags_event(ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE),
                    ),
                    "alt-up" => (ffi::K_CG_EVENT_FLAGS_CHANGED, flags_event(0)),
                    "z-down" => (
                        ffi::K_CG_EVENT_KEY_DOWN,
                        with_flags(key_event(6), ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE),
                    ),
                    "z-up" => (
                        ffi::K_CG_EVENT_KEY_UP,
                        with_flags(key_event(6), ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE),
                    ),
                    other => panic!("unknown step {other}"),
                };
                let info: *mut TapState = &mut *state;
                if tap_callback(std::ptr::null_mut(), kind, event, info.cast()).is_null() {
                    swallowed += 1;
                }
                unsafe { ffi::CFRelease(event) };
            }

            let seen = seen.lock().unwrap();
            assert_eq!(
                seen.len(),
                1,
                "{order:?}: exactly one key reaches the processor, not {seen:?}"
            );
            assert!(seen[0].mods.alt, "{order:?}: Option was still held");
            assert_eq!(swallowed, 1, "{order:?}: and it was swallowed once");
        }

        // CapsLock does not change the key the chord matches on: the letter is
        // the letter with Shift applied, and the chord is ⌥Z either way.
        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut state = session_state(
            &shared,
            Box::new(Recorder(Arc::clone(&seen))),
            no_rearm_at_all,
            || Some(true),
        );
        state.layout.bytes.clear();
        for (kind, event) in [
            (
                ffi::K_CG_EVENT_FLAGS_CHANGED,
                flags_event(ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE),
            ),
            (
                ffi::K_CG_EVENT_KEY_DOWN,
                // CapsLock set: the letter is `Z` on screen, the chord is ⌥Z.
                with_flags(
                    key_event(6),
                    ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE | ffi::K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT,
                ),
            ),
        ] {
            let info: *mut TapState = &mut *state;
            let _ = tap_callback(std::ptr::null_mut(), kind, event, info.cast());
            unsafe { ffi::CFRelease(event) };
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "the chord key is delivered once");
        assert_eq!(
            seen[0].code,
            Code::Char('z'),
            "the shortcut is the letter, whatever CapsLock types"
        );
        assert!(seen[0].caps, "the transport reports CapsLock as it is");
    }

    /// A held chord auto-repeats: every repeat is swallowed exactly like the
    /// press, and never fires again. A held LETTER is not a chord, though: the
    /// engine composes it, and its repeats must still type.
    #[test]
    fn a_held_chord_repeat_is_swallowed_but_a_held_letter_still_types() {
        use gokeys_platform::Permission;

        /// Swallows anything with a modifier (the chord), and composes a plain
        /// letter (as the engine does).
        struct Keys {
            chords: Arc<AtomicU32>,
            letters: Arc<AtomicU32>,
        }

        impl KeyProcessor for Keys {
            fn process(&mut self, key: Key) -> Disposition {
                if key.mods.alt || key.mods.ctrl || key.mods.cmd {
                    self.chords.fetch_add(1, Ordering::Relaxed);
                    return Disposition::Consumed;
                }
                if matches!(key.code, Code::Char(_)) {
                    self.letters.fetch_add(1, Ordering::Relaxed);
                    return Disposition::Consumed;
                }
                Disposition::PassThrough
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let chords = Arc::new(AtomicU32::new(0));
        let letters = Arc::new(AtomicU32::new(0));
        let mut state = session_state(
            &shared,
            Box::new(Keys {
                chords: Arc::clone(&chords),
                letters: Arc::clone(&letters),
            }),
            no_rearm_at_all,
            || Some(true),
        );
        state.layout.bytes.clear();
        let info: *mut TapState = &mut *state;

        let press = |keycode: u16, flags: u64, repeat: bool| {
            let event = with_flags(key_event(keycode), flags);
            unsafe {
                if repeat {
                    ffi::CGEventSetIntegerValueField(event, K_CG_KEYBOARD_EVENT_AUTOREPEAT, 1);
                }
                let returned = tap_callback(
                    std::ptr::null_mut(),
                    ffi::K_CG_EVENT_KEY_DOWN,
                    event,
                    info.cast(),
                );
                ffi::CFRelease(event);
                returned.is_null()
            }
        };

        let alt = ffi::K_CG_EVENT_FLAG_MASK_ALTERNATE;
        assert!(press(6, alt, false), "the chord press is swallowed");
        assert_eq!(chords.load(Ordering::Relaxed), 1, "and it fired once");
        for _ in 0..8 {
            assert!(
                press(6, alt, true),
                "a chord repeat is swallowed, never typed"
            );
        }
        assert_eq!(
            chords.load(Ordering::Relaxed),
            1,
            "eight repeats of a held chord must not switch eight times"
        );

        // A held `s`: the engine composes it, and every repeat must reach it.
        let before = letters.load(Ordering::Relaxed);
        assert!(press(1, 0, false), "the letter is composed");
        for _ in 0..8 {
            assert!(
                press(1, 0, true),
                "a letter repeat is composed too, never swallowed by the chord"
            );
        }
        assert_eq!(
            letters.load(Ordering::Relaxed),
            before + 9,
            "a held letter still types its repeats"
        );
    }

    /// A built keyboard event: nothing is posted to the real keyboard.
    fn key_event(keycode: u16) -> ffi::CGEventRef {
        unsafe { ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), keycode, true) }
    }

    /// A built modifier event carrying `flags` (an empty flag word is a release).
    fn flags_event(flags: u64) -> ffi::CGEventRef {
        with_flags(key_event(6), flags)
    }

    fn with_flags(event: ffi::CGEventRef, flags: u64) -> ffi::CGEventRef {
        unsafe { ffi::CGEventSetFlags(event, flags) };
        event
    }

    /// A paused transport lets the key through untouched: it is not ours to
    /// compose while another user (or a locked screen) owns the keyboard.
    #[test]
    fn a_key_arriving_while_paused_passes_through_unprocessed() {
        use gokeys_platform::Permission;

        struct Counter(Arc<AtomicU32>);
        impl KeyProcessor for Counter {
            fn process(&mut self, _key: Key) -> Disposition {
                self.0.fetch_add(1, Ordering::Relaxed);
                Disposition::Consumed
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let processed = Arc::new(AtomicU32::new(0));
        let mut state = session_state(
            &shared,
            Box::new(Counter(Arc::clone(&processed))),
            no_rearm_at_all,
            || Some(true),
        );
        state.on_system(SystemEvent::ScreenLocked);

        let event = unsafe { ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), 0, true) };
        assert!(!event.is_null(), "a local keyboard event");
        let returned = state.on_key(event);
        assert_eq!(
            returned as usize, event as usize,
            "the original event goes through"
        );
        assert_eq!(processed.load(Ordering::Relaxed), 0, "nothing is composed");
        assert_eq!(shared.stats().keys_seen, 0, "the key is not even counted");
        unsafe { ffi::CFRelease(event) };
    }
    /// Rule 2: which disable event arrived, and how long the tap had been
    /// silent, must be on the record — that is the line that turns "it stopped
    /// working" into evidence.
    #[test]
    fn a_disable_event_records_its_kind_and_the_silence_before_it() {
        assert_eq!(
            disable_note(DisableKind::Timeout, Some(4_200)),
            "tap disabled by timeout after 4200 ms without a key; re-enabled"
        );
        assert_eq!(
            disable_note(DisableKind::UserInput, None),
            "tap disabled by user input before the first key; re-enabled"
        );
        // The two kinds must not read alike: confusing them is how a slow
        // callback gets blamed on Secure Input.
        assert_ne!(
            disable_note(DisableKind::Timeout, Some(1)),
            disable_note(DisableKind::UserInput, Some(1))
        );
    }
    /// Rule 13: the mask carries keys, modifier changes and the two clicks, and
    /// no drag. A drag posts hundreds of events that only repeat "the word is
    /// over".
    #[test]
    fn the_mask_taps_keys_and_clicks_but_never_drags() {
        let mask = tap_mask();
        for event in [
            ffi::K_CG_EVENT_KEY_DOWN,
            ffi::K_CG_EVENT_KEY_UP,
            ffi::K_CG_EVENT_FLAGS_CHANGED,
            ffi::K_CG_EVENT_LEFT_MOUSE_DOWN,
            ffi::K_CG_EVENT_RIGHT_MOUSE_DOWN,
        ] {
            assert_ne!(mask & (1u64 << event), 0, "event {event} must be tapped");
        }
        // The two drag events: 6 and 7 in CGEventTypes.h.
        for drag in [6u32, 7u32] {
            assert_eq!(mask & (1u64 << drag), 0, "drag event {drag} must not be");
        }
        // A drag mask bit in the old code would also have brought the drags
        // back, which the constants no longer even name.
        assert_eq!(mask.count_ones(), 5, "exactly five event types");
    }

    /// If the doorbell source was never created (CoreFoundation refused it), the
    /// tick is the safety net: a queued session event must be handled there, not
    /// wait for the next one.
    ///
    /// Observed through `end_word` (every session event ends the word) rather
    /// than through the pause: the tick re-asks the OS in the same pass, and a
    /// test probe that says "unlocked" would clear the queued lock again — which
    /// is the right behaviour, and would hide the drain.
    #[test]
    fn the_tick_drains_a_doorbell_that_could_not_be_built() {
        use gokeys_platform::Permission;

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let resets = Arc::new(AtomicU32::new(0));
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::clone(&resets),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
            || Some(false),
        );
        assert!(state.door_source.is_null(), "no source, as after a refusal");
        assert_eq!(resets.load(Ordering::Relaxed), 0);

        state.doorbell.raise(SystemEvent::ScreenLocked);
        state.on_tick();

        // At least one: the queued event ends the word itself, and the pause it
        // causes is a transition the tick also ends a word for.
        assert!(
            resets.load(Ordering::Relaxed) >= 1,
            "the tick must handle the queued event itself"
        );
    }
    /// `on_disabled` must not re-enable the tap while paused, with a **non-null**
    /// handle so the null guard cannot hide it (#166 item 4).
    #[test]
    fn a_disable_event_while_paused_does_not_enable_the_tap() {
        use std::sync::atomic::AtomicU32;

        static ENABLES: AtomicU32 = AtomicU32::new(0);
        fn count_enable(_tap: ffi::CGEventTapRef) -> bool {
            ENABLES.fetch_add(1, Ordering::Relaxed);
            true
        }

        let _serial = counting_serial();
        let (shared, mut state) =
            state_paused_by(SystemEvent::ScreenLocked, || Some(true), || Some(true));
        state.handle.tap = 0x1_usize as ffi::CGEventTapRef;
        state.enable_tap = count_enable;
        ENABLES.store(0, Ordering::Relaxed);

        state.on_disabled(DisableKind::UserInput);
        assert_eq!(
            ENABLES.load(Ordering::Relaxed),
            0,
            "a pause must survive an OS disable event"
        );
        assert_eq!(shared.health(), Health::Degraded(Degraded::SessionInactive));
    }

    /// The same event while capturing *does* re-enable: with no pause reason and
    /// a live handle, the tap must come back without waiting for the next tick.
    #[test]
    fn a_disable_event_while_active_enables_the_tap() {
        use gokeys_platform::Permission;
        use std::sync::atomic::AtomicU32;

        static ENABLES: AtomicU32 = AtomicU32::new(0);
        fn count_enable(_tap: ffi::CGEventTapRef) -> bool {
            ENABLES.fetch_add(1, Ordering::Relaxed);
            true
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::new(AtomicU32::new(0)),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
            || Some(false),
        );
        state.handle.tap = 0x1_usize as ffi::CGEventTapRef;
        state.enable_tap = count_enable;
        ENABLES.store(0, Ordering::Relaxed);

        state.on_disabled(DisableKind::Timeout);
        assert_eq!(
            ENABLES.load(Ordering::Relaxed),
            1,
            "a live tap is re-enabled on the event itself"
        );
        assert_eq!(
            shared.health(),
            Health::Degraded(Degraded::TapReinstalled),
            "and the recovery is visible"
        );
    }
    /// A short sleep whose wake never arrives and which leaves no suspension gap
    /// (the lid closed and opened within five seconds). Two ticks prove the Mac
    /// runs, so the sleep reason cannot latch — the verifier's 600-tick probe.
    #[test]
    fn a_short_sleep_with_no_wake_event_does_not_latch() {
        use std::sync::atomic::{AtomicU64, Ordering};

        static CLOCK: AtomicU64 = AtomicU64::new(0);
        fn clock() -> u64 {
            CLOCK.load(Ordering::Relaxed)
        }

        let _serial = counting_serial();
        CLOCK.store(0, Ordering::Relaxed);
        let (shared, mut state) =
            state_paused_by(SystemEvent::Sleep, || Some(true), || Some(false));
        state.clock = clock;

        // One tick per second, no jump: a real sleep this short shows no gap.
        for second in 1..=2u64 {
            CLOCK.store(second * 1_000, Ordering::Relaxed);
            state.on_tick();
        }
        assert!(
            shared.session_active(),
            "two ticks prove the Mac is awake, so the sleep reason is gone"
        );
        assert!(REARMS.load(Ordering::Relaxed) >= 1, "and it re-armed");

        // And it stays that way: 600 ticks in all, none of them a latch.
        for second in 3..=600u64 {
            CLOCK.store(second * 1_000, Ordering::Relaxed);
            state.on_tick();
        }
        assert!(shared.session_active(), "still capturing at the end");
    }

    /// The display sleep that only the tick can see: no event at all, and the
    /// window server is the only witness.
    #[test]
    fn a_display_sleep_seen_only_by_the_tick_pauses() {
        use gokeys_platform::Permission;
        use std::sync::atomic::AtomicBool;

        static ASLEEP: AtomicBool = AtomicBool::new(false);
        fn display() -> Option<bool> {
            Some(ASLEEP.load(Ordering::Relaxed))
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let resets = Arc::new(AtomicU32::new(0));
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::clone(&resets),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
            || Some(false),
        );
        state.display_probe = display;

        ASLEEP.store(true, Ordering::Relaxed);
        state.on_tick();

        assert!(
            shared.health().is_paused(),
            "the display's own sleep must pause capture"
        );
        assert!(!shared.session_active());
        assert!(resets.load(Ordering::Relaxed) >= 1, "and end the word");
    }

    /// A pause and a resume seen only by the tick must end the word: the caret
    /// and the layout may both have moved while no key was delivered.
    #[test]
    fn a_tick_observed_pause_and_resume_end_the_word() {
        use gokeys_platform::Permission;
        use std::sync::atomic::AtomicBool;

        static LOCKED: AtomicBool = AtomicBool::new(false);
        fn locked() -> Option<bool> {
            Some(LOCKED.load(Ordering::Relaxed))
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let resets = Arc::new(AtomicU32::new(0));
        let mut state = session_state_with(
            &shared,
            Box::new(Notifier {
                resets: Arc::clone(&resets),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
            locked,
        );
        assert_eq!(resets.load(Ordering::Relaxed), 0);

        // A lock the tick is the first to see.
        LOCKED.store(true, Ordering::Relaxed);
        state.on_tick();
        assert!(!shared.session_active(), "paused by the tick");
        let after_pause = resets.load(Ordering::Relaxed);
        assert!(after_pause >= 1, "the pause ends the word in flight");

        // And the unlock, again with no event.
        LOCKED.store(false, Ordering::Relaxed);
        state.on_tick();
        assert!(shared.session_active(), "resumed by the tick");
        assert!(
            resets.load(Ordering::Relaxed) > after_pause,
            "the resume ends it too"
        );
    }

    /// `sleep_clock_ms` must read `CLOCK_MONOTONIC_RAW`, the only clock that
    /// counts through sleep; `CLOCK_UPTIME_RAW` (what `Instant` reads) does not.
    /// The two differ only on a Mac that has slept since boot, so the test says
    /// which case it ran in.
    #[test]
    fn the_sleep_clock_is_the_one_that_counts_through_sleep() {
        let now_ms = |clock: u32| unsafe { ffi::clock_gettime_nsec_np(clock) } / 1_000_000;
        let monotonic = now_ms(ffi::CLOCK_MONOTONIC_RAW);
        let uptime = now_ms(ffi::CLOCK_UPTIME_RAW);
        let slept_ms = monotonic.abs_diff(uptime);
        let read = sleep_clock_ms();

        assert!(
            read.abs_diff(monotonic) < 2_000,
            "sleep_clock_ms must be CLOCK_MONOTONIC_RAW: read {read} ms, \
             CLOCK_MONOTONIC_RAW {monotonic} ms"
        );
        if slept_ms > 5_000 {
            assert!(
                read.abs_diff(uptime) > 5_000,
                "and not CLOCK_UPTIME_RAW, which is {slept_ms} ms behind after sleep"
            );
        } else {
            println!(
                "this Mac has not slept since boot ({slept_ms} ms apart), so both \
                 clocks agree; the assertion above is all that can be checked"
            );
        }
    }
    /// Rule 6: the app-activation notification reaches the tap thread and the
    /// word ends under the new app's name, so the first key is composed with
    /// that app's language and workarounds. No key event, no poll: only the
    /// notification.
    #[test]
    fn an_app_switch_seen_only_as_a_notification_reaches_the_processor() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        struct Recorder {
            log: Arc<StdMutex<Vec<String>>>,
        }

        impl KeyProcessor for Recorder {
            fn process(&mut self, key: Key) -> Disposition {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("key {}", key.text().unwrap_or('?')));
                Disposition::PassThrough
            }

            fn note_foreground(&mut self) {
                self.log.lock().unwrap().push("reset".to_owned());
            }

            fn note_app(&mut self, app: &AppId) {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("app {}", app.as_str()));
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let mut state = session_state(
            &shared,
            Box::new(Recorder {
                log: Arc::clone(&log),
            }),
            no_rearm_at_all,
            || Some(true),
        );
        // The poll saw the old app; nothing about the tap has changed yet.
        shared.set_foreground(Some(AppId::new("com.example.one")));
        state.seen_foreground = shared.foreground_generation();

        // What the main-thread observer does: publish the new app, then raise
        // the event. The key event never names an app in this test.
        shared.set_foreground(Some(AppId::new("com.example.two")));
        state.on_system(SystemEvent::AppActivated);

        let seen = log.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec!["reset".to_owned(), "app com.example.two".to_owned()],
            "the word ends under the app the notification named"
        );
        assert_eq!(
            state.seen_foreground,
            shared.foreground_generation(),
            "and the tick will not end the word a second time for the same switch"
        );
    }
    /// The sink the notification writes and the tap reads: installing it points
    /// the observer at the transport's shared state. Without the install the
    /// notification publishes nothing (`#204` item 3).
    #[test]
    fn the_foreground_sink_writes_the_shared_state() {
        use gokeys_platform::{AppId, Permission};

        let _serial = events::serialise_global_doorbell();
        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        install_foreground_sink(&shared);

        // What the notification handler does once it has the app.
        events::publish_frontmost(Some(AppId::new("com.example.two")));
        assert_eq!(
            shared.foreground(),
            Some(AppId::new("com.example.two")),
            "the observer's app must land in the state the tap reads"
        );
        events::publish_frontmost(None);
        assert_eq!(shared.foreground(), None);
    }

    /// `#204` item 1: a key can reveal the switch before the notification
    /// arrives. The notification must then not cut the word that key started.
    #[test]
    fn an_activation_that_arrives_after_the_first_key_does_not_cut_the_word() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        struct Recorder {
            log: Arc<StdMutex<Vec<String>>>,
        }

        impl KeyProcessor for Recorder {
            fn process(&mut self, key: Key) -> Disposition {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("key {}", key.text().unwrap_or('?')));
                Disposition::PassThrough
            }

            fn note_foreground(&mut self) {
                self.log.lock().unwrap().push("reset".to_owned());
            }

            fn note_app(&mut self, app: &AppId) {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("app {}", app.as_str()));
            }
        }

        /// Pid -> bundle, without asking the OS.
        fn resolve(pid: i32) -> Option<AppId> {
            match pid {
                100 => Some(AppId::new("com.example.one")),
                200 => Some(AppId::new("com.example.two")),
                _ => None,
            }
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let log = Arc::new(StdMutex::new(Vec::new()));
        let mut state = Box::new(TapState {
            shared: Arc::clone(&shared),
            processor: Mutex::new(Box::new(Recorder {
                log: Arc::clone(&log),
            })),
            permission: fake_permission(),
            watchdog: Watchdog::new(DEFAULT_BACKOFF),
            layout: LayoutCache::new(),
            doorbell: Arc::new(events::Doorbell::new()),
            door_source: std::ptr::null_mut(),
            pause: Pause::default(),
            clock: || 1,
            awake_ticks: 0,
            last_tick_ms: 0,
            seen_foreground: shared.foreground_generation(),
            app_switch: AppSwitch::new(),
            last_flags: 0,
            chord: None,
            session_probe: || Some(true),
            screen_probe: || Some(false),
            display_probe: || Some(false),
            disable_tap: |_tap| {},
            enable_tap: |_tap| true,
            drop_tap: drop_tap_os,
            probe_permission_os: no_permission_probe,
            rearm: Watchdog::tick,
            resolve_app: resolve,
            event_names_app: false,
            timer_context: ffi::CFRunLoopTimerContext::with_info(std::ptr::null_mut()),
            handle: TapHandle {
                tap: std::ptr::null_mut(),
                source: std::ptr::null_mut(),
                run_loop: std::ptr::null_mut(),
                info: std::ptr::null_mut(),
                callback: tap_callback,
                enabled_probe: tap_is_enabled,
                valid_probe: tap_is_valid,
            },
        });
        let info: *mut TapState = &mut *state;

        let press = |pid: i32, keycode: u16| {
            let event =
                unsafe { ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), keycode, true) };
            assert!(!event.is_null());
            unsafe {
                ffi::CGEventSetIntegerValueField(
                    event,
                    ffi::K_CG_EVENT_TARGET_UNIX_PROCESS_ID,
                    i64::from(pid),
                );
                let result = tap_callback(
                    std::ptr::null_mut(),
                    ffi::K_CG_EVENT_KEY_DOWN,
                    event,
                    info.cast(),
                );
                assert_eq!(result, event, "a pass-through returns the original");
                ffi::CFRelease(event);
            }
        };

        // `a` in the old app, then `a` in the new one: the key itself reveals
        // the switch, and the notification for that switch follows late.
        press(100, 0);
        press(200, 0);
        // The notification, exactly as the main thread would deliver it after
        // the key has already been processed.
        shared.set_foreground(Some(AppId::new("com.example.two")));
        state.on_system(SystemEvent::AppActivated);
        // And the word continues in the new app.
        press(200, 1);

        let seen = log.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![
                "reset".to_owned(),
                "app com.example.one".to_owned(),
                "key a".to_owned(),
                "reset".to_owned(),
                "app com.example.two".to_owned(),
                "key a".to_owned(),
                "key s".to_owned(),
            ],
            "the late notification must not cut the word the key started"
        );
    }

    /// A switch that no key revealed still ends the word — there and back with
    /// nothing typed in between, twice, and each one is honoured.
    #[test]
    fn a_notification_only_switch_still_ends_the_word_every_time() {
        let _serial = events::serialise_global_doorbell();
        let shared = Shared::new();
        shared.set_permission(gokeys_platform::Permission::Granted);
        let resets = Arc::new(AtomicU32::new(0));
        let mut state = session_state(
            &shared,
            Box::new(Notifier {
                resets: Arc::clone(&resets),
                apps: Arc::new(Mutex::new(Vec::new())),
            }),
            no_rearm_at_all,
            || Some(true),
        );
        state.seen_foreground = shared.foreground_generation();

        for app in ["com.example.one", "com.example.two", "com.example.one"] {
            shared.set_foreground(Some(gokeys_platform::AppId::new(app)));
            state.on_system(SystemEvent::AppActivated);
        }

        assert_eq!(
            resets.load(Ordering::Relaxed),
            3,
            "each switch the poll has not seen ends the word once"
        );
    }

    /// `#204` item 2: the tap records the physical key of every key it
    /// processes, so keypad Enter (`Code::Return`, keycode 76) replays as 76.
    #[test]
    fn a_keypad_enter_records_its_keycode_before_the_processor_runs() {
        use gokeys_platform::{AppId, Disposition, KeyProcessor, Permission};
        use std::sync::Mutex as StdMutex;

        type Seen = (Code, Option<u16>);

        struct Recorder {
            keys: Arc<StdMutex<Vec<Seen>>>,
        }

        impl KeyProcessor for Recorder {
            fn process(&mut self, key: Key) -> Disposition {
                self.keys
                    .lock()
                    .unwrap()
                    .push((key.code, crate::physical::current()));
                Disposition::PassThrough
            }

            fn note_foreground(&mut self) {}
            fn note_app(&mut self, _app: &AppId) {}
        }

        let shared = Shared::new();
        shared.set_permission(Permission::Granted);
        let keys = Arc::new(StdMutex::new(Vec::new()));
        let mut state = session_state(
            &shared,
            Box::new(Recorder {
                keys: Arc::clone(&keys),
            }),
            no_rearm_at_all,
            || Some(true),
        );
        let info: *mut TapState = &mut *state;

        for keycode in [76u16, ffi::KVK_RETURN] {
            let event =
                unsafe { ffi::CGEventCreateKeyboardEvent(std::ptr::null_mut(), keycode, true) };
            assert!(!event.is_null());
            unsafe {
                let result = tap_callback(
                    std::ptr::null_mut(),
                    ffi::K_CG_EVENT_KEY_DOWN,
                    event,
                    info.cast(),
                );
                assert_eq!(result, event);
                ffi::CFRelease(event);
            }
        }

        let seen = keys.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![(Code::Return, Some(76)), (Code::Return, Some(36))],
            "the processor must see the physical key of the press"
        );
    }
}
