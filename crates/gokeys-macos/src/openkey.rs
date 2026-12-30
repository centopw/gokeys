//! The legacy OpenKey app, watched through `NSWorkspace`.
//!
//! Two typing engines on one keyboard type every letter twice, so the daemon
//! must pause while OpenKey runs — the same pause it already does for the
//! VieKeys engine it replaced. The state is needed at start and whenever the
//! app launches or quits; `NSWorkspace` publishes both notices, so no polling
//! is involved:
//!
//! * [`watch_openkey`] reports the current state immediately and again on each
//!   change. Register it on the main thread with the run loop running: AppKit
//!   posts these notices there.
//! * [`openkey_running`] answers the start value on its own.
//!
//! The bundle identifier is matched without regard to case, and the login
//! helper (`com.tuyenmai.OpenKeyHelper`) is not the app: only the app runs an
//! engine.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Mutex;

use crate::ffi;

/// OpenKey's app bundle, in the spelling the app ships with.
pub const OPENKEY_BUNDLE: &str = "com.tuyenmai.openkey";

/// The observer method the notification center calls.
const NOTICE_SELECTOR: &std::ffi::CStr = c"gokeysOpenKeyNotice:";

/// Whether `bundle` is OpenKey's *app*: case-insensitive, and never the helper.
pub fn is_openkey_bundle(bundle: Option<&str>) -> bool {
    bundle.is_some_and(|id| id.eq_ignore_ascii_case(OPENKEY_BUNDLE))
}

/// Apply one launch/terminate notice.
///
/// Returns the new state only when it changed; a helper, another app or a
/// repeated notice is `None`.
fn notice(running: &mut bool, bundle: Option<&str>, launched: bool) -> Option<bool> {
    if !is_openkey_bundle(bundle) || launched == *running {
        return None;
    }
    *running = launched;
    Some(launched)
}

/// Whether OpenKey is running right now, from `NSWorkspace.runningApplications`.
pub fn openkey_running() -> bool {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let running = running_inner();
        ffi::objc_autoreleasePoolPop(pool);
        running
    }
}

unsafe fn running_inner() -> bool {
    unsafe {
        let workspace = workspace();
        if workspace.is_null() {
            return false;
        }
        for application in running_applications(workspace) {
            let identifier = send0(
                application,
                ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
            );
            let bundle = crate::permission::ns_string_to_string(identifier);
            if is_openkey_bundle(bundle.as_deref()) {
                return true;
            }
        }
        false
    }
}

/// `-[NSRunningApplication terminate]`: polite, never `forceTerminate`.
const QUIT_SELECTOR: &std::ffi::CStr = c"terminate";

/// Ask the running OpenKey app to quit.
///
/// `-[NSRunningApplication terminate]` — the ordinary quit request, so the app
/// saves and closes as if its own Quit were chosen. Never `forceTerminate`, and
/// never the login helper (`com.tuyenmai.OpenKeyHelper`), which must stay for
/// the next login. Returns `true` when the request was sent.
pub fn ask_openkey_to_quit() -> bool {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let sent = quit_running_openkey();
        ffi::objc_autoreleasePoolPop(pool);
        sent
    }
}

unsafe fn quit_running_openkey() -> bool {
    unsafe {
        let workspace = workspace();
        if workspace.is_null() {
            return false;
        }
        let applications = running_applications(workspace);
        quit_among(&applications)
    }
}

/// Every running application, as objects (null ones dropped).
unsafe fn running_applications(workspace: ffi::ObjcObject) -> Vec<ffi::ObjcObject> {
    let list = unsafe {
        send0(
            workspace,
            ffi::lookup_selector(c"runningApplications".as_ptr()),
        )
    };
    if list.is_null() {
        return Vec::new();
    }
    let count = unsafe { send0_usize(list, ffi::lookup_selector(c"count".as_ptr())) };
    let mut applications = Vec::with_capacity(count);
    for index in 0..count {
        let application = unsafe {
            send1_usize_id(
                list,
                ffi::lookup_selector(c"objectAtIndex:".as_ptr()),
                index,
            )
        };
        if !application.is_null() {
            applications.push(application);
        }
    }
    applications
}

/// Quit request over a set of candidates: the first one whose bundle id is
/// OpenKey's app gets `-terminate`, and nothing else is asked.
unsafe fn quit_among(applications: &[ffi::ObjcObject]) -> bool {
    for &application in applications {
        let identifier = unsafe {
            send0(
                application,
                ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
            )
        };
        let bundle = crate::permission::ns_string_to_string(identifier);
        if !is_openkey_bundle(bundle.as_deref()) {
            continue;
        }
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> i8 =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        return unsafe { send(application, ffi::lookup_selector(QUIT_SELECTOR.as_ptr())) } != 0;
    }
    false
}

/// Reports OpenKey's state at start and on every launch or quit.
///
/// Drop the guard to stop watching. One watcher per process is enough for the
/// daemon; a second call returns `None` rather than stacking observers.
pub struct OpenKeyWatch {
    _private: (),
}

impl Drop for OpenKeyWatch {
    fn drop(&mut self) {
        unsafe {
            let observer = OBSERVER.swap(std::ptr::null_mut(), Ordering::SeqCst);
            if !observer.is_null() {
                let workspace = workspace();
                if !workspace.is_null() {
                    let center = send0(
                        workspace,
                        ffi::lookup_selector(c"notificationCenter".as_ptr()),
                    );
                    if !center.is_null() {
                        remove_observer(center, observer);
                    }
                }
                send0_void(observer, ffi::lookup_selector(c"release".as_ptr()));
            }
        }
        if let Ok(mut slot) = TELL.lock() {
            *slot = None;
        }
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// Start watching OpenKey; `tell` is called once with the current state and
/// again whenever the app launches (`true`) or quits (`false`).
///
/// Call from the main thread with a running run loop: `NSWorkspace` posts its
/// notices there. The callback must not block or call [`watch_openkey`] again.
pub fn watch_openkey<F>(tell: F) -> Option<OpenKeyWatch>
where
    F: Fn(bool) + Send + Sync + 'static,
{
    let mut slot = TELL.lock().ok()?;
    if slot.is_some() {
        return None;
    }
    unsafe {
        let observer = make_observer()?;
        let workspace = workspace();
        if workspace.is_null() {
            send0_void(observer, ffi::lookup_selector(c"release".as_ptr()));
            return None;
        }
        let center = send0(
            workspace,
            ffi::lookup_selector(c"notificationCenter".as_ptr()),
        );
        if center.is_null() {
            send0_void(observer, ffi::lookup_selector(c"release".as_ptr()));
            return None;
        }
        for name in [
            ffi::NSWorkspaceDidLaunchApplicationNotification,
            ffi::NSWorkspaceDidTerminateApplicationNotification,
        ] {
            ffi::msg_send_add_observer(
                center,
                ffi::lookup_selector(c"addObserver:selector:name:object:".as_ptr()),
                observer,
                ffi::lookup_selector(NOTICE_SELECTOR.as_ptr()),
                name,
                std::ptr::null_mut(),
            );
        }
        OBSERVER.store(observer, Ordering::SeqCst);
        let running = openkey_running();
        RUNNING.store(running, Ordering::SeqCst);
        *slot = Some(Box::new(tell));
        drop(slot);
        if let Ok(slot) = TELL.lock() {
            if let Some(tell) = slot.as_ref() {
                tell(running);
            }
        }
    }
    Some(OpenKeyWatch { _private: () })
}

/// `-[goKeysOpenKeyObserver gokeysOpenKeyNotice:]`.
extern "C" fn notice_received(_self: *mut c_void, _cmd: *mut c_void, notification: *mut c_void) {
    unsafe {
        let name = send0(notification, ffi::lookup_selector(c"name".as_ptr()));
        if name.is_null() {
            return;
        }
        let launched = equals(name, ffi::NSWorkspaceDidLaunchApplicationNotification);
        let terminated = equals(name, ffi::NSWorkspaceDidTerminateApplicationNotification);
        if !launched && !terminated {
            return;
        }
        let info = send0(notification, ffi::lookup_selector(c"userInfo".as_ptr()));
        let application = if info.is_null() {
            std::ptr::null_mut()
        } else {
            send1_id(
                info,
                ffi::lookup_selector(c"objectForKey:".as_ptr()),
                ffi::NSWorkspaceApplicationKey,
            )
        };
        let identifier = if application.is_null() {
            std::ptr::null_mut()
        } else {
            send0(
                application,
                ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
            )
        };
        let bundle = crate::permission::ns_string_to_string(identifier);

        let mut running = RUNNING.load(Ordering::SeqCst);
        if let Some(state) = notice(&mut running, bundle.as_deref(), launched) {
            RUNNING.store(state, Ordering::SeqCst);
            if let Ok(slot) = TELL.lock() {
                if let Some(tell) = slot.as_ref() {
                    tell(state);
                }
            }
        }
    }
}

/// The one callback the watcher reports to.
type Tell = Box<dyn Fn(bool) + Send + Sync>;

static RUNNING: AtomicBool = AtomicBool::new(false);
static TELL: Mutex<Option<Tell>> = Mutex::new(None);
static OBSERVER: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

unsafe fn workspace() -> ffi::ObjcObject {
    let class = ffi::lookup_class(c"NSWorkspace".as_ptr());
    if class.is_null() {
        return std::ptr::null_mut();
    }
    unsafe { ffi::msg_send_id(class, ffi::lookup_selector(c"sharedWorkspace".as_ptr())) }
}

unsafe fn make_observer() -> Option<ffi::ObjcObject> {
    unsafe {
        let name = c"goKeysOpenKeyObserver";
        let mut class = ffi::lookup_class(name.as_ptr());
        if class.is_null() {
            let superclass = ffi::lookup_class(c"NSObject".as_ptr());
            if superclass.is_null() {
                return None;
            }
            class = ffi::objc_allocateClassPair(superclass, name.as_ptr(), 0);
            if class.is_null() {
                return None;
            }
            if !ffi::class_addMethod(
                class,
                ffi::lookup_selector(NOTICE_SELECTOR.as_ptr()),
                notice_received as *const () as *const c_void,
                c"v@:@".as_ptr(),
            ) {
                return None;
            }
            ffi::objc_registerClassPair(class);
        }
        let observer = send0(class, ffi::lookup_selector(c"new".as_ptr()));
        (!observer.is_null()).then_some(observer)
    }
}

unsafe fn remove_observer(center: ffi::ObjcObject, observer: ffi::ObjcObject) {
    let send: extern "C" fn(
        ffi::ObjcObject,
        ffi::ObjcSel,
        ffi::ObjcObject,
        ffi::ObjcObject,
        ffi::ObjcObject,
    ) = unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(
        center,
        ffi::lookup_selector(c"removeObserver:name:object:".as_ptr()),
        observer,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    );
}

/// `-[NSString isEqualToString:]`.
unsafe fn equals(left: ffi::ObjcObject, right: ffi::ObjcObject) -> bool {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) -> bool =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(
        left,
        ffi::lookup_selector(c"isEqualToString:".as_ptr()),
        right,
    )
}

unsafe fn send0(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send0_void(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector);
}

unsafe fn send0_usize(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> usize {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> usize =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send1_id(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: ffi::ObjcObject,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send1_usize_id(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: usize,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, usize) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_bundle_matches_without_regard_to_case() {
        for id in [
            "com.tuyenmai.openkey",
            "COM.TUYENMAI.OPENKEY",
            "Com.TuyenMai.OpenKey",
        ] {
            assert!(is_openkey_bundle(Some(id)), "{id} is OpenKey");
        }
        assert!(!is_openkey_bundle(None));
        assert!(!is_openkey_bundle(Some("com.centopw.gokeys")));
    }

    #[test]
    fn the_login_helper_alone_does_not_count() {
        for id in [
            "com.tuyenmai.OpenKeyHelper",
            "COM.TUYENMAI.OPENKEYHELPER",
            "com.tuyenmai.openkey.helper",
        ] {
            assert!(!is_openkey_bundle(Some(id)), "{id} is not the app");
        }
        // A launch notice for the helper alone changes nothing.
        let mut running = false;
        assert_eq!(
            notice(&mut running, Some("com.tuyenmai.OpenKeyHelper"), true),
            None
        );
        assert!(!running, "the helper did not start the engine state");
    }

    #[test]
    fn a_notice_reports_the_state_only_when_it_changes() {
        let mut running = false;
        assert_eq!(
            notice(&mut running, Some("com.tuyenmai.openkey"), true),
            Some(true)
        );
        assert_eq!(
            notice(&mut running, Some("COM.TUYENMAI.OPENKEY"), true),
            None,
            "a repeated launch notice is no change"
        );
        assert_eq!(
            notice(&mut running, Some("com.tuyenmai.OpenKeyHelper"), true),
            None
        );
        assert_eq!(
            notice(&mut running, Some("com.tuyenmai.openkey"), false),
            Some(false)
        );
        assert_eq!(
            notice(&mut running, Some("com.tuyenmai.openkey"), false),
            None,
            "a repeated quit notice is no change"
        );
    }

    /// Stand-in applications: `(object address, bundle id string address)`.
    static CANDIDATES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
    /// The addresses `-terminate` was sent to, in order.
    static ASKED: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    /// Both tables outlive a test, and cargo runs tests in parallel: the tests
    /// that use them take this first.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serialise() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    extern "C" fn fake_bundle_identifier(this: *mut c_void, _cmd: *mut c_void) -> *mut c_void {
        let Ok(candidates) = CANDIDATES.lock() else {
            return std::ptr::null_mut();
        };
        candidates
            .iter()
            .find(|(object, _)| *object == this as usize)
            .map_or(std::ptr::null_mut(), |(_, id)| *id as *mut c_void)
    }

    extern "C" fn fake_terminate(this: *mut c_void, _cmd: *mut c_void) -> bool {
        if let Ok(mut asked) = ASKED.lock() {
            asked.push(this as usize);
        }
        true
    }

    /// An application stand-in answering `bundleIdentifier` and `terminate`
    /// (recording the ask).
    unsafe fn stand_in_app(name: &std::ffi::CStr, bundle: &str) -> *mut c_void {
        unsafe {
            let superclass = ffi::lookup_class(c"NSObject".as_ptr());
            if superclass.is_null() {
                return std::ptr::null_mut();
            }
            let class = ffi::objc_allocateClassPair(superclass, name.as_ptr(), 0);
            if class.is_null() {
                return std::ptr::null_mut();
            }
            let added = ffi::class_addMethod(
                class,
                ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
                fake_bundle_identifier as *const () as *const c_void,
                c"@@:".as_ptr(),
            ) && ffi::class_addMethod(
                class,
                ffi::lookup_selector(QUIT_SELECTOR.as_ptr()),
                fake_terminate as *const () as *const c_void,
                c"c@:".as_ptr(),
            );
            if !added {
                return std::ptr::null_mut();
            }
            ffi::objc_registerClassPair(class);
            let app = send0(class, ffi::lookup_selector(c"new".as_ptr()));
            if app.is_null() {
                return app;
            }
            let Ok(c_bundle) = std::ffi::CString::new(bundle) else {
                return app;
            };
            let identifier = ffi::msg_send_id_cstr(
                ffi::lookup_class(c"NSString".as_ptr()),
                ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
                c_bundle.as_ptr(),
            );
            if let Ok(mut candidates) = CANDIDATES.lock() {
                candidates.push((app as usize, identifier as usize));
            }
            app
        }
    }

    #[test]
    fn openkey_is_asked_to_quit_and_nothing_else_is() {
        let _serial = serialise();
        let helper = unsafe { stand_in_app(c"goKeysStandInHelper", "com.tuyenmai.OpenKeyHelper") };
        let other = unsafe { stand_in_app(c"goKeysStandInOther", "com.centopw.gokeys") };
        let openkey = unsafe { stand_in_app(c"goKeysStandInOpenKey", "COM.TUYENMAI.OPENKEY") };
        assert!(!helper.is_null() && !other.is_null() && !openkey.is_null());
        ASKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        // The helper first, then an unrelated app, then OpenKey: the list order
        // reaches the helper first, and only OpenKey is asked.
        assert!(unsafe { quit_among(&[helper, other, openkey]) });
        let asked = ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(
            asked,
            vec![openkey as usize],
            "terminate reaches the app, once"
        );
    }

    #[test]
    fn the_helper_alone_is_never_asked_to_quit() {
        let _serial = serialise();
        let helper = unsafe { stand_in_app(c"goKeysStandInHelper2", "com.tuyenmai.OpenKeyHelper") };
        ASKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
        assert!(
            !unsafe { quit_among(&[helper]) },
            "no OpenKey app means no request"
        );
        assert!(
            ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
            "the helper is left running for the next login"
        );
    }

    #[test]
    fn the_quit_request_is_the_plain_terminate_selector() {
        let class = unsafe { ffi::lookup_class(c"NSRunningApplication".as_ptr()) };
        assert!(!class.is_null(), "NSRunningApplication exists");
        let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcSel) -> bool =
            unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
        let answers = unsafe {
            send(
                class,
                ffi::lookup_selector(c"instancesRespondToSelector:".as_ptr()),
                ffi::lookup_selector(QUIT_SELECTOR.as_ptr()),
            )
        };
        assert!(answers, "-[NSRunningApplication terminate] exists");
        assert_eq!(QUIT_SELECTOR, c"terminate", "never forceTerminate");
    }

    #[test]
    fn the_start_value_comes_from_the_workspace_list() {
        // Whatever the answer on this machine, it is a real query and the
        // watcher's start state must agree with it after registration.
        let expected = openkey_running();
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let recorder = seen.clone();
        let watch = watch_openkey(move |running| {
            recorder
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(running);
        })
        .expect("a watcher");
        assert_eq!(
            seen.lock().unwrap_or_else(|e| e.into_inner()).as_slice(),
            &[expected],
            "the callback gets the current state at start"
        );
        drop(watch);
    }
}
