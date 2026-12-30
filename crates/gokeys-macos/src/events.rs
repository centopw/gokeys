//! System events: sleep and wake, screen lock, fast user switching, and the
//! input-source snapshot — plus the doorbell that carries them to the tap
//! thread (`docs/01-liveness.md` §6 rules 4 and 6).
//!
//! Why this module exists: the tap is re-armed by a one-second watchdog, which
//! covers a tap the OS disabled but not a session that went away. After a wake,
//! a screen unlock or a fast user switch, the mach port may be dead and "the
//! handle exists" says nothing; the rules want an explicit path that ends the
//! word in flight, verifies the tap, rebuilds it when it is gone, and only then
//! reports healthy.
//!
//! Split of work:
//!
//! * the **main thread** observes — `NSWorkspace` notifications for sleep, wake,
//!   screens and session activation, and the distributed notifications for
//!   screen lock/unlock and the selected input source;
//! * the observers only **post a message**; they never touch the tap;
//! * the **tap thread** drains the messages in its own run loop (a
//!   `CFRunLoopSource` signalled from the main thread) and does the work.
//!
//! Text Input Sources is only ever read here, on the main thread: the shipped
//! SDK header is explicit that the API is not thread safe and that a UI
//! application must call it on the main thread (`TextInputSources.h`, "Mac OS X
//! threading"). The old code called it from the tap thread's timer.

use std::ffi::CString;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use gokeys_core::AppId;

use crate::ffi;

/// Something that happened to the session, as far as capture is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemEvent {
    /// The Mac is going to sleep: capture stops until [`SystemEvent::Wake`].
    Sleep,
    /// The Mac woke: the tap may have lost its mach port.
    Wake,
    /// The displays woke (the Mac did not sleep, e.g. the display was off).
    ScreensWake,
    /// The displays went to sleep.
    ScreensSleep,
    /// Another user came to the front (fast user switching): pause.
    SessionResigned,
    /// This user is in front again: re-arm and resume.
    SessionBecameActive,
    /// The screen locked: pause, like a resigned session.
    ScreenLocked,
    /// The screen unlocked: re-arm and resume.
    ScreenUnlocked,
    /// The selected keyboard input source changed: the layout snapshot is stale.
    InputSourceChanged,
    /// Another application came to the front (rule 6). The poll stays as the
    /// safety net; this is the path that is early enough for the first key.
    AppActivated,
    /// A person asked for a re-arm from the menu (rule 8).
    ManualRearm,
}

/// `NSWorkspace` posts its notifications under these names; the screen lock and
/// the input-source change arrive through the distributed centre instead.
const WORKSPACE_SLEEP: &str = "NSWorkspaceWillSleepNotification";
const WORKSPACE_WAKE: &str = "NSWorkspaceDidWakeNotification";
const WORKSPACE_SCREENS_WAKE: &str = "NSWorkspaceScreensDidWakeNotification";
const WORKSPACE_SCREENS_SLEEP: &str = "NSWorkspaceScreensDidSleepNotification";
const WORKSPACE_SESSION_RESIGNED: &str = "NSWorkspaceSessionDidResignActiveNotification";
const WORKSPACE_SESSION_ACTIVE: &str = "NSWorkspaceSessionDidBecomeActiveNotification";
const WORKSPACE_APP_ACTIVATED: &str = "NSWorkspaceDidActivateApplicationNotification";
const DISTRIBUTED_SCREEN_LOCKED: &str = "com.apple.screenIsLocked";
const DISTRIBUTED_SCREEN_UNLOCKED: &str = "com.apple.screenIsUnlocked";
/// `kTISNotifySelectedKeyboardInputSourceChanged`, as the distributed centre
/// names it (the Carbon constant is a CFString with this value).
const DISTRIBUTED_INPUT_SOURCE: &str =
    "com.apple.Carbon.TISNotifySelectedKeyboardInputSourceChanged";

/// What `[NSWorkspace notificationCenter]` posts: the machine and the session.
///
/// A table, not two inline literals, so the test can hold the registration the
/// shipping code actually builds (`ScreenLocked` missing here was a green
/// mutation in the verifier's #143 item 8).
const WORKSPACE_EVENTS: &[SystemEvent] = &[
    SystemEvent::Sleep,
    SystemEvent::Wake,
    SystemEvent::ScreensWake,
    SystemEvent::ScreensSleep,
    SystemEvent::SessionResigned,
    SystemEvent::SessionBecameActive,
    SystemEvent::AppActivated,
];

/// What `[NSDistributedNotificationCenter defaultCenter]` posts: the lock screen
/// and the selected input source.
const DISTRIBUTED_EVENTS: &[SystemEvent] = &[
    SystemEvent::ScreenLocked,
    SystemEvent::ScreenUnlocked,
    SystemEvent::InputSourceChanged,
];

/// The selector every notification calls (one handler for all of them).
const HANDLER_SELECTOR: &str = "notification:";

impl SystemEvent {
    /// The notification name this event is delivered as.
    pub fn notification_name(self) -> &'static str {
        match self {
            SystemEvent::Sleep => WORKSPACE_SLEEP,
            SystemEvent::Wake => WORKSPACE_WAKE,
            SystemEvent::ScreensWake => WORKSPACE_SCREENS_WAKE,
            SystemEvent::ScreensSleep => WORKSPACE_SCREENS_SLEEP,
            SystemEvent::SessionResigned => WORKSPACE_SESSION_RESIGNED,
            SystemEvent::SessionBecameActive => WORKSPACE_SESSION_ACTIVE,
            SystemEvent::AppActivated => WORKSPACE_APP_ACTIVATED,
            SystemEvent::ScreenLocked => DISTRIBUTED_SCREEN_LOCKED,
            SystemEvent::ScreenUnlocked => DISTRIBUTED_SCREEN_UNLOCKED,
            SystemEvent::InputSourceChanged => DISTRIBUTED_INPUT_SOURCE,
            // A menu click, not a notification.
            SystemEvent::ManualRearm => "",
        }
    }

    /// The event a notification name means, or `None` for names we do not
    /// observe. Pure: the tests drive every name through it.
    pub fn from_notification(name: &str) -> Option<Self> {
        [
            SystemEvent::Sleep,
            SystemEvent::Wake,
            SystemEvent::ScreensWake,
            SystemEvent::ScreensSleep,
            SystemEvent::SessionResigned,
            SystemEvent::SessionBecameActive,
            SystemEvent::AppActivated,
            SystemEvent::ScreenLocked,
            SystemEvent::ScreenUnlocked,
            SystemEvent::InputSourceChanged,
        ]
        .into_iter()
        .find(|event| event.notification_name() == name)
    }

    /// True when the keyboard layout must be read again on the main thread.
    ///
    /// The input source itself, and every moment the session could have changed
    /// it for us: a wake, an unlock, a user switch. Reading Text Input Sources
    /// is main-thread-only, so the observer does it before it posts.
    pub fn refreshes_input(self) -> bool {
        matches!(
            self,
            SystemEvent::InputSourceChanged
                | SystemEvent::Wake
                | SystemEvent::ScreensWake
                | SystemEvent::ScreenUnlocked
                | SystemEvent::SessionBecameActive
                | SystemEvent::AppActivated
                | SystemEvent::ManualRearm
        )
    }
}

/// The keyboard layout and input-source language, copied on the main thread.
///
/// Bytes, not a `CFDataRef`: the tap thread owns its copy, so nothing on the
/// hot path touches Text Services, a lock, or a CoreFoundation object another
/// thread could release.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputSnapshot {
    /// The `kTISPropertyUnicodeKeyLayoutData` bytes, or empty when the current
    /// source has none (input methods, a missing source).
    pub layout: Vec<u8>,
    /// `LMGetKbdType()` at snapshot time: part of the layout, and the same
    /// non-thread-safe Carbon family.
    pub kbd_type: u8,
    /// Whether Vietnamese may compose here.
    ///
    /// A Latin keyboard layout says yes: German, French and US International
    /// type the letters Vietnamese is spelled with, and OpenKey composed only
    /// on an `en` language tag (XK#16). An input method says no. When the
    /// interface type cannot be read, the source's first language tag decides,
    /// as it always did.
    pub english: bool,
}

impl InputSnapshot {
    /// Build a snapshot from the raw answers. Pure, so the policy is testable:
    /// a missing source or a missing languages array is **not English** — the
    /// `vOtherLanguage` setting then lets keys through instead of composing
    /// another language's text with Vietnamese rules.
    ///
    /// This is the language-tag answer, the one that decides when the input
    /// source's type cannot be read: [`read_input`] replaces it with
    /// `frontmost::input_source_may_compose` when it can.
    pub fn from_parts(layout: Option<&[u8]>, kbd_type: u8, language: Option<&str>) -> Self {
        Self {
            layout: layout.map(<[u8]>::to_vec).unwrap_or_default(),
            kbd_type,
            english: language.is_some_and(crate::frontmost::is_english_language),
        }
    }
}

/// A message for the tap thread.
#[derive(Clone, Debug)]
pub enum Message {
    /// A session event that needs the tap verified.
    System(SystemEvent),
    /// A fresh input-source snapshot.
    Input(Arc<InputSnapshot>),
}

/// The queue the main thread posts into and the tap thread drains.
///
/// Only the tap thread's doorbell callback takes the lock, never the key
/// callback, and the main thread holds it for one `push`. The tap thread is
/// woken through its own run loop source, which is the thread-safe pair
/// `CFRunLoopSourceSignal` + `CFRunLoopWakeUp`.
pub struct Doorbell {
    queue: Mutex<Vec<Message>>,
    source: AtomicPtr<std::ffi::c_void>,
    run_loop: AtomicUsize,
}

/// Newest messages kept while no tap thread is attached.
///
/// Observers keep firing while the transport is stopped (or before it starts):
/// the queue must not grow with a process's whole lifetime, and the newest
/// events are the ones that matter.
const MAX_PENDING: usize = 64;

impl Doorbell {
    /// A doorbell of its own: one tap thread per transport, and the tests never
    /// share the process-wide one.
    pub(crate) fn new() -> Self {
        Self {
            queue: Mutex::new(Vec::new()),
            source: AtomicPtr::new(std::ptr::null_mut()),
            run_loop: AtomicUsize::new(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Message>> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Queue `message` and wake the tap thread, if one is attached.
    ///
    /// The source is read and signalled under the queue lock on purpose: the tap
    /// thread retires the source in [`Doorbell::detach`] under the same lock, so
    /// a post can never signal a source that `detach` has just released.
    pub fn post(&self, message: Message) {
        let mut queue = self.lock();
        if queue.len() >= MAX_PENDING {
            // Drop the oldest. Observers keep firing while no tap thread is
            // attached, and the newest events are the ones that matter.
            queue.remove(0);
        }
        queue.push(message);
        let source = self.source.load(Ordering::Acquire);
        if !source.is_null() {
            unsafe { ffi::CFRunLoopSourceSignal(source) };
        }
        let run_loop = self.run_loop.load(Ordering::Acquire);
        if run_loop != 0 {
            // Waking without signalling would let the loop sleep again before
            // the callback runs; both halves are required.
            unsafe { ffi::CFRunLoopWakeUp(run_loop as ffi::CFRunLoopRef) };
        }
    }

    /// Queue one session event.
    pub fn raise(&self, event: SystemEvent) {
        self.post(Message::System(event));
    }

    /// The tap thread publishes its run loop and doorbell source here.
    pub fn attach(&self, run_loop: usize, source: ffi::CFRunLoopSourceRef) {
        let _queue = self.lock();
        self.source.store(source, Ordering::Release);
        self.run_loop.store(run_loop, Ordering::Release);
        // Anything raised before the attach must not wait for the next tick.
        if !source.is_null() {
            unsafe { ffi::CFRunLoopSourceSignal(source) };
        }
    }

    /// The tap thread is tearing down: forget the source here, under the queue
    /// lock, so no later post can signal it.
    ///
    /// Returns the source instead of releasing it: CoreFoundation wants it
    /// removed from the run loop **before** it is invalidated and released, and
    /// only the tap thread may touch its own loop. Releasing here and removing
    /// afterwards is the use-after-free the verifier reproduced.
    #[must_use = "remove the source from the run loop, invalidate it, then release it"]
    pub fn detach(&self) -> Option<ffi::CFRunLoopSourceRef> {
        let _queue = self.lock();
        let source = self.source.swap(std::ptr::null_mut(), Ordering::AcqRel);
        self.run_loop.store(0, Ordering::Release);
        (!source.is_null()).then_some(source)
    }

    /// Everything queued, oldest first.
    pub fn drain(&self) -> Vec<Message> {
        std::mem::take(&mut *self.lock())
    }
}

/// The process-wide doorbell.
///
/// One per user session: two people may each run goKeys at the same time
/// (`docs/01-liveness.md` §6 rule 4), and each process has its own doorbell, its
/// own tap and its own state directory, so neither sees the other's events.
pub fn doorbell() -> &'static Arc<Doorbell> {
    static DOORBELL: OnceLock<Arc<Doorbell>> = OnceLock::new();
    DOORBELL.get_or_init(|| Arc::new(Doorbell::new()))
}

/// Where the main thread's app-activation observer reports the new frontmost
/// app. Set once by the tap thread; a process with no transport has none, and
/// the observation is dropped, which is why the poll stays as the safety net.
type FrontmostSink = Box<dyn Fn(Option<AppId>) + Send + Sync>;

static FRONTMOST_SINK: Mutex<Option<FrontmostSink>> = Mutex::new(None);

/// Install the sink the app-activation notification feeds.
pub fn observe_frontmost<F>(sink: F)
where
    F: Fn(Option<AppId>) + Send + Sync + 'static,
{
    *FRONTMOST_SINK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Box::new(sink));
}

/// Publish the frontmost app now. Main thread only (`NSWorkspace`).
///
/// Reading it here, on the notification, is what makes the first key after a
/// switch right: the poll is up to a second late, by which time that word is
/// already composed against the previous app's state.
pub fn refresh_frontmost() {
    publish_frontmost(crate::frontmost::frontmost_app());
}

/// Hand `app` to the sink the tap installed.
///
/// Split from the read so a test can drive the delivery without asking the
/// window server what is frontmost.
pub fn publish_frontmost(app: Option<AppId>) {
    if let Some(sink) = FRONTMOST_SINK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
    {
        sink(app);
    }
}

/// Serialise the tests that use the process-wide doorbell.
///
/// Only tests need this: shipping code has one tap thread and one doorbell per
/// process, and the observers post from the main thread.
#[cfg(test)]
pub(crate) fn serialise_global_doorbell() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The last snapshot, kept so a tap thread that starts later begins with a real
/// layout instead of the US ANSI fallback.
static INPUT: OnceLock<Mutex<Option<Arc<InputSnapshot>>>> = OnceLock::new();

fn input_cell() -> &'static Mutex<Option<Arc<InputSnapshot>>> {
    INPUT.get_or_init(|| Mutex::new(None))
}

/// The last published snapshot, if any.
pub fn current_input() -> Option<Arc<InputSnapshot>> {
    input_cell()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Replace the snapshot and queue it for the tap thread.
///
/// **Main thread only** (Text Input Sources). The observers call it on their
/// notification and after every wake; `Transport::start` calls it once, before
/// the tap thread exists, so the first key already has a layout.
pub fn publish_input(snapshot: InputSnapshot) {
    let snapshot = Arc::new(snapshot);
    *input_cell()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::clone(&snapshot));
    doorbell().post(Message::Input(snapshot));
}

/// Read the current input source and publish it. Main thread only.
pub fn refresh_input() {
    publish_input(read_input());
}

/// Read the input source and publish it only when something changed.
///
/// Called once a second from the menu-bar tick, which runs on the main thread:
/// the "selected input source changed" notification is the primary path (as the
/// rules ask), and this closes the window if the OS ever fails to post it —
/// a layout switch that only reached us by notification would otherwise leave
/// every later key translated with the previous layout.
pub fn refresh_input_if_changed() {
    let snapshot = read_input();
    if current_input().as_deref() != Some(&snapshot) {
        publish_input(snapshot);
    }
}

/// The snapshot as the OS answers right now: layout bytes, keyboard type and
/// language. Main thread only — see the module comment.
pub fn read_input() -> InputSnapshot {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let snapshot = read_input_inner();
        ffi::objc_autoreleasePoolPop(pool);
        snapshot
    }
}

fn read_input_inner() -> InputSnapshot {
    let language = crate::frontmost::input_source_language();
    let layout = crate::frontmost::keyboard_layout_data();
    let mut snapshot = InputSnapshot::from_parts(
        layout.as_deref(),
        unsafe { ffi::LMGetKbdType() },
        language.as_deref(),
    );
    // Every Latin layout may compose, not only the `en` ones; an input method
    // and a layout that cannot type ASCII pause Vietnamese.
    if let Some(may) = crate::frontmost::input_source_may_compose() {
        snapshot.english = may;
    }
    snapshot
}

/// Install the main-thread observers. Idempotent: the first call wins and the
/// later ones report whether the observers are installed.
///
/// Returns `false` when AppKit would not give us a class or a notification
/// centre; the tap then keeps working with only the one-second watchdog, which
/// is exactly the state the audit called "luck", not a crash.
pub fn install_observers() -> bool {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    *INSTALLED.get_or_init(|| unsafe { install_inner() })
}

unsafe fn install_inner() -> bool {
    let pool = unsafe { ffi::objc_autoreleasePoolPush() };
    let installed = unsafe { install_observer_object() };
    ffi::objc_autoreleasePoolPop(pool);
    if installed {
        // "Once at start": the first snapshot is the one the tap thread starts
        // with, taken here on the main thread.
        refresh_input();
    }
    installed
}

unsafe fn install_observer_object() -> bool {
    // One selector for every notification: the handler reads the
    // notification's name and `SystemEvent::from_notification` maps it, so the
    // table of names lives in exactly one place and the test that walks it
    // covers the real wiring.
    let nsobject = unsafe { ffi::lookup_class(c"NSObject".as_ptr()) };
    if nsobject.is_null() {
        return false;
    }
    let class =
        unsafe { ffi::objc_allocateClassPair(nsobject, c"goKeysSessionObserver".as_ptr(), 0) };
    if class.is_null() {
        return false;
    }
    let Ok(selector) = CString::new(HANDLER_SELECTOR) else {
        return false;
    };
    let added = unsafe {
        ffi::class_addMethod(
            class,
            ffi::lookup_selector(selector.as_ptr()),
            on_notification as *const () as *const std::ffi::c_void,
            c"v@:@".as_ptr(),
        )
    };
    if !added {
        return false;
    }
    unsafe { ffi::objc_registerClassPair(class) };

    let observer = unsafe {
        let allocated = ffi::msg_send_id(class, ffi::lookup_selector(c"alloc".as_ptr()));
        if allocated.is_null() {
            return false;
        }
        ffi::msg_send_id(allocated, ffi::lookup_selector(c"init".as_ptr()))
    };
    if observer.is_null() {
        return false;
    }

    // Workspace notifications: sleep and wake, the displays, and the session
    // itself (fast user switching).
    let workspace = unsafe {
        ffi::msg_send_id(
            ffi::lookup_class(c"NSWorkspace".as_ptr()),
            ffi::lookup_selector(c"sharedWorkspace".as_ptr()),
        )
    };
    if workspace.is_null() {
        return false;
    }
    let center = unsafe {
        ffi::msg_send_id(
            workspace,
            ffi::lookup_selector(c"notificationCenter".as_ptr()),
        )
    };
    if center.is_null() {
        return false;
    }
    if !unsafe { register(center, observer, WORKSPACE_EVENTS) } {
        return false;
    }

    // The lock screen and the input source are distributed notifications.
    let distributed = unsafe {
        ffi::msg_send_id(
            ffi::lookup_class(c"NSDistributedNotificationCenter".as_ptr()),
            ffi::lookup_selector(c"defaultCenter".as_ptr()),
        )
    };
    if distributed.is_null() {
        return false;
    }
    unsafe { register(distributed, observer, DISTRIBUTED_EVENTS) }
}

/// `center addObserver:observer selector:handler name:name object:nil` for each
/// event. False when `NSString` could not be built.
unsafe fn register(
    center: ffi::ObjcObject,
    observer: ffi::ObjcObject,
    events: &[SystemEvent],
) -> bool {
    let add_observer =
        unsafe { ffi::lookup_selector(c"addObserver:selector:name:object:".as_ptr()) };
    let Ok(handler_name) = CString::new(HANDLER_SELECTOR) else {
        return false;
    };
    let handler = unsafe { ffi::lookup_selector(handler_name.as_ptr()) };
    let string_class = unsafe { ffi::lookup_class(c"NSString".as_ptr()) };
    let with_utf8 = unsafe { ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()) };
    if string_class.is_null() || handler.is_null() {
        return false;
    }
    for event in events {
        let Ok(c_name) = CString::new(event.notification_name()) else {
            return false;
        };
        let name_object =
            unsafe { ffi::msg_send_id_cstr(string_class, with_utf8, c_name.as_ptr()) };
        if name_object.is_null() {
            return false;
        }
        unsafe {
            ffi::msg_send_add_observer(
                center,
                add_observer,
                observer,
                handler,
                name_object,
                std::ptr::null_mut(),
            );
        }
    }
    true
}

/// The one notification handler: `- (void)notification:(NSNotification *)`.
///
/// Delivered on the thread that posted the notification, which for
/// `NSWorkspace` and the distributed centre is the main thread. It posts a
/// message and nothing else; the input-source case re-reads the layout first,
/// because that is the one read that must happen here (Text Input Sources is
/// not thread safe).
extern "C" fn on_notification(
    _object: *mut std::ffi::c_void,
    _selector: *mut std::ffi::c_void,
    notification: *mut std::ffi::c_void,
) {
    // An AppKit callback must not unwind: a panic across the Objective-C frame
    // takes the process down.
    let _ = std::panic::catch_unwind(|| {
        let Some(event) = notification_event(notification) else {
            return;
        };
        observed(event);
    });
}

/// Act on one observed event: the main-thread reads it must do, then the post.
///
/// Separated from the Objective-C callback so a test can drive it without
/// AppKit posting anything, which is the only way to see that the reads happen
/// on this path at all.
fn observed(event: SystemEvent) {
    if event.refreshes_input() {
        // Main thread, which is why the read happens here and not on the tap
        // thread or the tick.
        refresh_input();
    }
    if event == SystemEvent::AppActivated {
        // The new app is already frontmost when its notification arrives, so
        // the value published here is the one the first key needs.
        refresh_frontmost();
    }
    doorbell().raise(event);
}

/// The event a notification object names, or `None` for an unobserved name.
fn notification_event(notification: *mut std::ffi::c_void) -> Option<SystemEvent> {
    if notification.is_null() {
        return None;
    }
    unsafe {
        let name = ffi::msg_send_id(notification, ffi::lookup_selector(c"name".as_ptr()));
        let name = crate::permission::ns_string_to_string(name)?;
        SystemEvent::from_notification(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name the code registers maps back to exactly one event, and the
    /// reverse holds: a notification the observers do not register is not
    /// silently dropped into the wrong branch.
    #[test]
    fn every_registered_notification_has_exactly_one_event() {
        for event in [
            SystemEvent::Sleep,
            SystemEvent::Wake,
            SystemEvent::ScreensWake,
            SystemEvent::ScreensSleep,
            SystemEvent::SessionResigned,
            SystemEvent::SessionBecameActive,
            SystemEvent::AppActivated,
            SystemEvent::ScreenLocked,
            SystemEvent::ScreenUnlocked,
            SystemEvent::InputSourceChanged,
        ] {
            let name = event.notification_name();
            assert!(!name.is_empty(), "{event:?} must have a notification name");
            assert_eq!(
                SystemEvent::from_notification(name),
                Some(event),
                "{name} must map back to {event:?}"
            );
        }
        assert_eq!(SystemEvent::from_notification("NSWindowDidBecomeKey"), None);
        assert_eq!(SystemEvent::from_notification(""), None);
    }

    #[test]
    fn a_snapshot_without_a_layout_or_a_language_is_not_english() {
        let empty = InputSnapshot::from_parts(None, 40, None);
        assert!(empty.layout.is_empty());
        assert!(!empty.english, "unknown must not compose as English");

        let us = InputSnapshot::from_parts(Some(&[1, 2, 3]), 40, Some("en-US"));
        assert_eq!(us.layout.len(), 3);
        assert!(us.english);
        assert_eq!(us.layout, vec![1, 2, 3]);
        assert_eq!(us.kbd_type, 40);

        let vi = InputSnapshot::from_parts(Some(&[9]), 40, Some("vi"));
        assert!(!vi.english);
    }

    /// The queue the tap thread drains: FIFO, and bounded when no tap thread is
    /// attached (observers keep firing while the transport is stopped).
    #[test]
    fn the_doorbell_queues_in_order_and_stays_bounded() {
        let bell = Doorbell::new();
        bell.raise(SystemEvent::Sleep);
        bell.post(Message::Input(Arc::new(InputSnapshot::default())));
        let drained = bell.drain();
        assert_eq!(drained.len(), 2);
        assert!(matches!(drained[0], Message::System(SystemEvent::Sleep)));
        assert!(matches!(drained[1], Message::Input(_)));
        assert!(bell.drain().is_empty(), "drain empties the queue");

        for _ in 0..(MAX_PENDING + 5) {
            bell.raise(SystemEvent::Wake);
        }
        // The newest survive: every event here is the same, so only the size is
        // observable, and it is capped.
        assert_eq!(bell.drain().len(), MAX_PENDING);
    }

    /// Attaching after messages were queued must not strand them: the tap
    /// thread drains on its first doorbell fire (or its first tick).
    #[test]
    fn an_unattached_doorbell_keeps_messages_for_the_next_tap_thread() {
        let bell = Doorbell::new();
        bell.raise(SystemEvent::SessionResigned);
        bell.attach(0, std::ptr::null_mut());
        assert_eq!(bell.drain().len(), 1, "queued before the attach");
        bell.raise(SystemEvent::Wake);
        let _ = bell.detach();
        assert_eq!(bell.drain().len(), 1, "queued after the detach");
    }

    /// The published snapshot is what a tap thread that starts later begins
    /// with; publishing replaces it and queues one message.
    #[test]
    fn publishing_a_snapshot_replaces_the_stored_one() {
        let first = InputSnapshot::from_parts(Some(&[1, 2]), 40, Some("en"));
        publish_input(first.clone());
        assert_eq!(current_input().as_deref(), Some(&first));

        let second = InputSnapshot::from_parts(Some(&[3]), 42, Some("vi"));
        publish_input(second.clone());
        assert_eq!(current_input().as_deref(), Some(&second));
        // Only the stored snapshot is this test's contract: the doorbell is
        // process-wide, and the run-loop test drains it from its own thread.
    }
    /// Live-only: build the observer class, register every notification and read
    /// the first snapshot, on this Mac.
    ///
    /// Ignored in the gate: it touches AppKit globally for the whole test
    /// process and is about the real centres, not a fake. Delivery itself can
    /// only be seen by sleeping or locking the machine (the crate README lists
    /// the steps); this proves the registration path does not abort and that the
    /// first snapshot carries the current layout.
    /// `cargo test -p gokeys-macos --lib the_observers_install -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_observers_install_and_the_first_snapshot_has_a_layout() {
        assert!(
            install_observers(),
            "AppKit must give us a class and both notification centres"
        );
        let snapshot = current_input().expect("the first snapshot is published");
        println!(
            "layout {} bytes, kbd_type {}, english {}",
            snapshot.layout.len(),
            snapshot.kbd_type,
            snapshot.english
        );
        assert!(
            snapshot.layout.len() > 100,
            "a real keyboard layout is kilobytes, not a few bytes"
        );
        assert!(snapshot.kbd_type > 0, "LMGetKbdType answers in a session");

        // And the app-activation path, on a real session: the sink the tap
        // installs receives the frontmost app, which is the value the first
        // key after a switch is composed with (rule 6).
        let seen: Arc<Mutex<Option<Option<AppId>>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&seen);
        observe_frontmost(move |app| *slot.lock().unwrap() = Some(app));
        refresh_frontmost();
        let app = seen
            .lock()
            .unwrap()
            .clone()
            .expect("refresh_frontmost must reach the sink");
        println!("frontmost -> {app:?}");
        assert!(
            app.is_some(),
            "some app is frontmost in a logged-in session"
        );
    }

    /// The wake path itself, with a real run loop source: a message posted from
    /// another thread signals the source, wakes the loop, and the perform
    /// callback drains it. This is the mechanism the tap thread relies on for
    /// every session event; everything else about the notifications is only
    /// testable by sleeping the machine.
    #[test]
    fn a_message_from_another_thread_wakes_the_run_loop() {
        use std::sync::atomic::{AtomicU32, Ordering};

        static WAKES: AtomicU32 = AtomicU32::new(0);

        extern "C" fn drain_wakes(_info: *mut std::ffi::c_void) {
            for message in doorbell().drain() {
                if matches!(message, Message::System(SystemEvent::Wake)) {
                    WAKES.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let _serial = serialise_global_doorbell();
        let bell = doorbell();
        // The doorbell is process-wide; earlier tests may have left messages.
        let _ = bell.drain();
        WAKES.store(0, Ordering::Relaxed);

        let mut context = ffi::CFRunLoopSourceContext::with_info(std::ptr::null_mut(), drain_wakes);
        unsafe {
            let source = ffi::CFRunLoopSourceCreate(std::ptr::null_mut(), 0, &mut context);
            assert!(!source.is_null(), "the doorbell source");
            let run_loop = ffi::CFRunLoopGetCurrent();
            ffi::CFRunLoopAddSource(run_loop, source, ffi::kCFRunLoopDefaultMode);
            bell.attach(run_loop as usize, source);

            let poster = {
                let bell = Arc::clone(bell);
                std::thread::spawn(move || bell.raise(SystemEvent::Wake))
            };
            assert!(poster.join().is_ok(), "the posting thread");

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while WAKES.load(Ordering::Relaxed) == 0 && std::time::Instant::now() < deadline {
                ffi::CFRunLoopRunInMode(ffi::kCFRunLoopDefaultMode, 0.05, true);
            }
            assert_eq!(
                WAKES.load(Ordering::Relaxed),
                1,
                "the loop must run the perform callback for a posted message"
            );

            ffi::CFRunLoopRemoveSource(run_loop, source, ffi::kCFRunLoopDefaultMode);
            let _ = bell.detach();
        }
    }
    /// The registration table the shipping code installs: every pause and resume
    /// notification is there, and the lock screen is on the distributed centre.
    /// (A missing `ScreenLocked` registration was a green mutation in #143.)
    #[test]
    fn every_notification_is_registered_with_its_centre() {
        for event in [
            SystemEvent::Sleep,
            SystemEvent::Wake,
            SystemEvent::ScreensWake,
            SystemEvent::ScreensSleep,
            SystemEvent::SessionResigned,
            SystemEvent::SessionBecameActive,
            SystemEvent::AppActivated,
        ] {
            assert_eq!(
                WORKSPACE_EVENTS
                    .iter()
                    .filter(|other| **other == event)
                    .count(),
                1,
                "{event:?} must be registered once with the workspace centre"
            );
        }
        for event in [
            SystemEvent::ScreenLocked,
            SystemEvent::ScreenUnlocked,
            SystemEvent::InputSourceChanged,
        ] {
            assert_eq!(
                DISTRIBUTED_EVENTS
                    .iter()
                    .filter(|other| **other == event)
                    .count(),
                1,
                "{event:?} must be registered once with the distributed centre"
            );
        }
        assert!(
            !WORKSPACE_EVENTS.contains(&SystemEvent::ManualRearm)
                && !DISTRIBUTED_EVENTS.contains(&SystemEvent::ManualRearm),
            "a menu click is not a notification"
        );
    }

    /// The layout is read again after anything that could have changed it; the
    /// tap-only events do not touch Text Services.
    #[test]
    fn a_wake_or_an_input_change_asks_for_the_layout_again() {
        for event in [
            SystemEvent::InputSourceChanged,
            SystemEvent::Wake,
            SystemEvent::ScreensWake,
            SystemEvent::ScreenUnlocked,
            SystemEvent::SessionBecameActive,
        ] {
            assert!(event.refreshes_input(), "{event:?} must re-read the layout");
        }
        for event in [
            SystemEvent::Sleep,
            SystemEvent::ScreensSleep,
            SystemEvent::ScreenLocked,
            SystemEvent::SessionResigned,
        ] {
            assert!(
                !event.refreshes_input(),
                "{event:?} must not spend a main-thread TIS round trip"
            );
        }
    }

    /// `detach` hands the source back instead of releasing it: the tap thread
    /// removes it from its loop first, then invalidates and releases. Releasing
    /// here was the use-after-free the verifier reproduced.
    #[test]
    fn detaching_hands_the_source_back_and_stops_signalling() {
        let _serial = serialise_global_doorbell();
        let bell = Doorbell::new();
        extern "C" fn nothing(_info: *mut std::ffi::c_void) {}
        let mut context = ffi::CFRunLoopSourceContext::with_info(std::ptr::null_mut(), nothing);
        let source = unsafe { ffi::CFRunLoopSourceCreate(std::ptr::null_mut(), 0, &mut context) };
        assert!(!source.is_null(), "a real source");
        bell.attach(0, source);
        assert_eq!(
            bell.detach(),
            Some(source),
            "the caller owns the removal and the release"
        );
        assert_eq!(
            bell.detach(),
            None,
            "a second detach has nothing to hand back"
        );
        // No source is attached: a post only queues, and it never touches the
        // pointer the caller is about to free.
        bell.raise(SystemEvent::Wake);
        assert_eq!(bell.drain().len(), 1);
        unsafe {
            ffi::CFRunLoopSourceInvalidate(source);
            ffi::CFRelease(source);
        }
    }

    /// A message posted before the attach must not wait for the next tick: the
    /// attach signals the source it just stored. (That missing signal was the
    /// `attach() not signalling earlier messages` mutation in #143.)
    #[test]
    fn a_message_queued_before_the_attach_still_wakes_the_loop() {
        use std::sync::atomic::{AtomicU32, Ordering};

        static WAKES: AtomicU32 = AtomicU32::new(0);

        extern "C" fn count_wakes(_info: *mut std::ffi::c_void) {
            for message in doorbell().drain() {
                if matches!(message, Message::System(SystemEvent::Wake)) {
                    WAKES.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let _serial = serialise_global_doorbell();
        WAKES.store(0, Ordering::Relaxed);
        let _ = doorbell().drain();
        // Posted while nothing is attached: it must survive and be signalled by
        // the attach itself.
        doorbell().raise(SystemEvent::Wake);

        let mut context = ffi::CFRunLoopSourceContext::with_info(std::ptr::null_mut(), count_wakes);
        unsafe {
            let source = ffi::CFRunLoopSourceCreate(std::ptr::null_mut(), 0, &mut context);
            assert!(!source.is_null());
            let run_loop = ffi::CFRunLoopGetCurrent();
            ffi::CFRunLoopAddSource(run_loop, source, ffi::kCFRunLoopDefaultMode);
            doorbell().attach(run_loop as usize, source);

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while WAKES.load(Ordering::Relaxed) == 0 && std::time::Instant::now() < deadline {
                ffi::CFRunLoopRunInMode(ffi::kCFRunLoopDefaultMode, 0.05, true);
            }
            assert_eq!(
                WAKES.load(Ordering::Relaxed),
                1,
                "the attach must signal what was already queued"
            );

            ffi::CFRunLoopRemoveSource(run_loop, source, ffi::kCFRunLoopDefaultMode);
            if let Some(source) = doorbell().detach() {
                ffi::CFRunLoopSourceInvalidate(source);
                ffi::CFRelease(source);
            }
        }
    }
    /// The app-activation path as the notification drives it: the frontmost app
    /// is published on the main thread *and* the tap thread is woken. Without
    /// the read the first key after a switch would be composed against the old
    /// app until the one-second poll caught up (rule 6).
    #[test]
    fn an_activation_notification_publishes_the_app_and_wakes_the_tap() {
        let _serial = serialise_global_doorbell();
        let bell = doorbell();
        let _ = bell.drain();
        let seen: Arc<Mutex<Option<Option<AppId>>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&seen);
        observe_frontmost(move |app| *slot.lock().unwrap() = Some(app));

        observed(SystemEvent::AppActivated);

        assert!(
            seen.lock().unwrap().is_some(),
            "the frontmost app must be read on this path"
        );
        let messages = bell.drain();
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::System(SystemEvent::AppActivated))),
            "and the tap thread must be told, got {messages:?}"
        );
    }

    /// A sleep notification does not pay for a workspace query: only the
    /// events that can change the app or the layout do.
    #[test]
    fn other_notifications_do_not_read_the_frontmost_app() {
        let _serial = serialise_global_doorbell();
        let bell = doorbell();
        let _ = bell.drain();
        let reads = Arc::new(AtomicUsize::new(0));
        let slot = Arc::clone(&reads);
        observe_frontmost(move |_app| {
            slot.fetch_add(1, Ordering::Relaxed);
        });

        observed(SystemEvent::Sleep);

        assert_eq!(reads.load(Ordering::Relaxed), 0, "no read for a sleep");
        assert!(bell
            .drain()
            .iter()
            .any(|message| matches!(message, Message::System(SystemEvent::Sleep))));
    }
}
