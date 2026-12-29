//! A minimal menu-bar item, so the daemon is visible from the moment it runs.
//!
//! `docs/01-liveness.md` §6 rule 8 and the coordinator's install report: an
//! `LSUIElement` process with no status item is invisible, which looks exactly
//! like the failure this project exists to remove. The item shows `vn` / `en`,
//! or `!` when the transport is not healthy, and its menu carries the two
//! language modes, the three input methods, the two shipping encodings, a live
//! tap-health line and Quit.
//!
//! Text only: no asset pipeline. The status item must be created and driven from
//! the main thread, so [`run`] owns the AppKit run loop and the daemon's capture
//! loop belongs on a worker thread.

use std::ffi::{c_char, c_void, CString};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::OnceLock;

use viekeys_core::{Encoding, Language, Method};

use crate::ffi;

/// What a menu action asks the daemon to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    /// Switch Vietnamese/English.
    Language(Language),
    /// Switch the input method.
    Method(Method),
    /// Switch the output encoding.
    Encoding(Encoding),
    /// Bring the settings window forward.
    Settings,
    /// Stop capture and quit.
    Quit,
}

/// What the menu needs from the daemon, without the menu knowing its type.
pub trait MenuActions: Send + Sync + 'static {
    /// Apply one menu command.
    fn apply(&self, command: MenuCommand);
    /// Stop capture before the process exits.
    fn quit(&self);
    /// Status-item text: `vn`, `en`, or `!` when capture is not healthy.
    fn title(&self) -> String;
    /// One line for the menu: tap health and what it has seen.
    fn health_line(&self) -> String;
}

static ACTIONS: OnceLock<Box<dyn MenuActions>> = OnceLock::new();
static STATUS_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HEALTH_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static APP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// NSApplicationActivationPolicyAccessory: no Dock icon, menu bar only.
const ACTIVATION_POLICY_ACCESSORY: isize = 1;
/// NSVariableStatusItemLength.
const VARIABLE_STATUS_ITEM_LENGTH: f64 = -1.0;

/// Create the status item on this (main) thread.
///
/// Returns `false` when AppKit cannot create a status item (no window server:
/// CI, ssh without a session). The caller then falls back to the plain loop, so
/// capture still works even though nothing is visible.
///
/// Must be called before [`run_loop`] and on the main thread.
pub fn install(actions: Box<dyn MenuActions>) -> bool {
    if ACTIONS.set(actions).is_err() {
        // A second call would fight the first for the same menu; refuse it.
        return false;
    }

    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let app = send0(
            ffi::lookup_class(c"NSApplication".as_ptr()),
            ffi::lookup_selector(c"sharedApplication".as_ptr()),
        );
        if app.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        APP.store(app, Ordering::Relaxed);
        let _ = send1_isize(
            app,
            ffi::lookup_selector(c"setActivationPolicy:".as_ptr()),
            ACTIVATION_POLICY_ACCESSORY,
        );

        let status_bar = send0(
            ffi::lookup_class(c"NSStatusBar".as_ptr()),
            ffi::lookup_selector(c"systemStatusBar".as_ptr()),
        );
        if status_bar.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        let item = send1_f64(
            status_bar,
            ffi::lookup_selector(c"statusItemWithLength:".as_ptr()),
            VARIABLE_STATUS_ITEM_LENGTH,
        );
        if item.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        // `statusItemWithLength:` returns an autoreleased item; the status bar
        // does not promise to keep it alive for us, so take our own reference
        // (never released: the item lives for the process).
        retain(item);
        STATUS_ITEM.store(item, Ordering::Relaxed);

        let button = send0(item, ffi::lookup_selector(c"button".as_ptr()));
        set_title(button, &current_title());

        let menu = new_menu();
        retain(menu);
        let target = make_target();
        if target.is_null() {
            ffi::objc_autoreleasePoolPop(pool);
            return false;
        }
        retain(target);

        add_item(&menu, &target, "Tiếng Việt (Vietnamese)", TAG_LANGUAGE_VI);
        add_item(&menu, &target, "English", TAG_LANGUAGE_EN);
        add_separator(&menu);
        add_item(&menu, &target, "Telex", TAG_METHOD_TELEX);
        add_item(&menu, &target, "VNI", TAG_METHOD_VNI);
        add_separator(&menu);
        add_item(&menu, &target, "Unicode", TAG_ENCODING_UNICODE);
        add_item(&menu, &target, "TCVN3 (ABC)", TAG_ENCODING_TCVN3);
        add_separator(&menu);

        // The health line is a disabled item: information, not an action.
        let health = new_menu_item(&current_health_line(), 0);
        set_enabled(health, false);
        send1_id(menu, ffi::lookup_selector(c"addItem:".as_ptr()), health);
        HEALTH_ITEM.store(health, Ordering::Relaxed);

        add_separator(&menu);
        add_separator(&menu);
        add_item(&menu, &target, "Mở cài đặt…", TAG_SETTINGS);
        add_separator(&menu);
        add_item(&menu, &target, "Quit VieKeys", TAG_QUIT);

        send1_id(item, ffi::lookup_selector(c"setMenu:".as_ptr()), menu);
        refresh();

        // A one-second timer keeps the title and the health line honest.
        let timer = ffi::CFRunLoopTimerCreate(
            std::ptr::null_mut(),
            ffi::CFAbsoluteTimeGetCurrent() + 1.0,
            1.0,
            0,
            0,
            Some(tick),
            std::ptr::null_mut(),
        );
        if !timer.is_null() {
            ffi::CFRunLoopAddTimer(
                ffi::CFRunLoopGetCurrent(),
                timer,
                ffi::kCFRunLoopCommonModes,
            );
        }

        ffi::objc_autoreleasePoolPop(pool);
    }
    true
}

/// Run the application loop on this (main) thread; returns when the menu's Quit
/// terminates it.
pub fn run_loop() {
    let app = APP.load(Ordering::Relaxed);
    if app.is_null() {
        return;
    }
    unsafe { send0_void(app, ffi::lookup_selector(c"run".as_ptr())) };
}

const TAG_LANGUAGE_VI: isize = 1;
const TAG_LANGUAGE_EN: isize = 2;
const TAG_METHOD_TELEX: isize = 3;
const TAG_METHOD_VNI: isize = 4;
const TAG_ENCODING_UNICODE: isize = 5;
const TAG_ENCODING_TCVN3: isize = 6;
const TAG_SETTINGS: isize = 7;
const TAG_QUIT: isize = 99;

unsafe fn current_title() -> String {
    ACTIONS
        .get()
        .map_or_else(|| "!".to_owned(), |actions| actions.title())
}

unsafe fn current_health_line() -> String {
    ACTIONS.get().map_or_else(
        || "daemon starting".to_owned(),
        |actions| actions.health_line(),
    )
}

extern "C" fn tick(_timer: ffi::CFRunLoopTimerRef, _info: *mut c_void) {
    refresh();
}

fn refresh() {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let item = STATUS_ITEM.load(Ordering::Relaxed);
        if !item.is_null() {
            let button = send0(item, ffi::lookup_selector(c"button".as_ptr()));
            set_title(button, &current_title());
        }
        let health = HEALTH_ITEM.load(Ordering::Relaxed);
        if !health.is_null() {
            set_title(health, &current_health_line());
        }
        ffi::objc_autoreleasePoolPop(pool);
    }
}

extern "C" fn menu_action(_self: *mut c_void, _cmd: *mut c_void, sender: *mut c_void) {
    if sender.is_null() {
        return;
    }
    let tag = unsafe { send0_isize(sender, ffi::lookup_selector(c"tag".as_ptr())) };
    let Some(actions) = ACTIONS.get() else {
        return;
    };
    let command = match tag {
        TAG_SETTINGS => Some(MenuCommand::Settings),
        TAG_LANGUAGE_VI => Some(MenuCommand::Language(Language::Vietnamese)),
        TAG_LANGUAGE_EN => Some(MenuCommand::Language(Language::English)),
        TAG_METHOD_TELEX => Some(MenuCommand::Method(Method::Telex)),
        TAG_METHOD_VNI => Some(MenuCommand::Method(Method::Vni)),
        TAG_ENCODING_UNICODE => Some(MenuCommand::Encoding(Encoding::Unicode)),
        TAG_ENCODING_TCVN3 => Some(MenuCommand::Encoding(Encoding::Tcvn3)),
        TAG_QUIT => {
            actions.quit();
            let app = APP.load(Ordering::Relaxed);
            if !app.is_null() {
                unsafe {
                    send1_id(
                        app,
                        ffi::lookup_selector(c"terminate:".as_ptr()),
                        std::ptr::null_mut(),
                    );
                }
            }
            return;
        }
        _ => None,
    };
    if let Some(command) = command {
        actions.apply(command);
        refresh();
    }
}

/// Build the Objective-C target object whose only method dispatches by tag.
unsafe fn make_target() -> ffi::ObjcObject {
    let name = CString::new("VieKeysMenuTarget").expect("static name");
    let superclass = ffi::lookup_class(c"NSObject".as_ptr());
    if superclass.is_null() {
        return std::ptr::null_mut();
    }
    let class = ffi::objc_allocateClassPair(superclass, name.as_ptr(), 0);
    if class.is_null() {
        return std::ptr::null_mut();
    }
    let selector = ffi::lookup_selector(c"viekeysAction:".as_ptr());
    let added = ffi::class_addMethod(
        class,
        selector,
        menu_action as *const () as *const c_void,
        c"v@:@".as_ptr(),
    );
    if !added {
        return std::ptr::null_mut();
    }
    ffi::objc_registerClassPair(class);
    send0(class, ffi::lookup_selector(c"new".as_ptr()))
}

unsafe fn new_menu() -> ffi::ObjcObject {
    let allocated = send0(
        ffi::lookup_class(c"NSMenu".as_ptr()),
        ffi::lookup_selector(c"alloc".as_ptr()),
    );
    send0(allocated, ffi::lookup_selector(c"init".as_ptr()))
}

unsafe fn new_menu_item(title: &str, tag: isize) -> ffi::ObjcObject {
    let title = nsstring(title);
    let action = ffi::lookup_selector(c"viekeysAction:".as_ptr());
    let empty = nsstring("");
    let allocated = send0(
        ffi::lookup_class(c"NSMenuItem".as_ptr()),
        ffi::lookup_selector(c"alloc".as_ptr()),
    );
    let item = send3_id(
        allocated,
        ffi::lookup_selector(c"initWithTitle:action:keyEquivalent:".as_ptr()),
        title,
        action,
        empty,
    );
    send1_isize(item, ffi::lookup_selector(c"setTag:".as_ptr()), tag);
    item
}

unsafe fn add_item(menu: &ffi::ObjcObject, target: &ffi::ObjcObject, title: &str, tag: isize) {
    let item = new_menu_item(title, tag);
    if item.is_null() {
        return;
    }
    send1_id(item, ffi::lookup_selector(c"setTarget:".as_ptr()), *target);
    send1_id(*menu, ffi::lookup_selector(c"addItem:".as_ptr()), item);
}

unsafe fn add_separator(menu: &ffi::ObjcObject) {
    let item = send0(
        ffi::lookup_class(c"NSMenuItem".as_ptr()),
        ffi::lookup_selector(c"separatorItem".as_ptr()),
    );
    if !item.is_null() {
        send1_id(*menu, ffi::lookup_selector(c"addItem:".as_ptr()), item);
    }
}

/// `-retain`, for objects that must outlive the setup autorelease pool.
unsafe fn retain(object: ffi::ObjcObject) {
    if !object.is_null() {
        send0_void(object, ffi::lookup_selector(c"retain".as_ptr()));
    }
}

unsafe fn set_title(object: ffi::ObjcObject, text: &str) {
    if object.is_null() {
        return;
    }
    let value = nsstring(text);
    if !value.is_null() {
        send1_id(object, ffi::lookup_selector(c"setTitle:".as_ptr()), value);
    }
}

unsafe fn set_enabled(object: ffi::ObjcObject, enabled: bool) {
    if object.is_null() {
        return;
    }
    send1_bool(
        object,
        ffi::lookup_selector(c"setEnabled:".as_ptr()),
        enabled,
    );
}

/// `+[NSString stringWithUTF8String:]`; the object is autoreleased.
unsafe fn nsstring(text: &str) -> ffi::ObjcObject {
    let c_text = CString::new(text).unwrap_or_default();
    send1_cstr(
        ffi::lookup_class(c"NSString".as_ptr()),
        ffi::lookup_selector(c"stringWithUTF8String:".as_ptr()),
        c_text.as_ptr(),
    )
}

// `objc_msgSend` with the ABI of each message. Casting one variadic-free
// function pointer per signature is the standard hand-rolled route; every
// signature below matches the Objective-C method it calls.

unsafe fn send0(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send0_isize(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) -> isize {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) -> isize =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector)
}

unsafe fn send0_void(receiver: ffi::ObjcObject, selector: ffi::ObjcSel) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector);
}

unsafe fn send1_id(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: ffi::ObjcObject) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, ffi::ObjcObject) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

unsafe fn send1_isize(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: isize) -> bool {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, isize) -> bool =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send1_bool(receiver: ffi::ObjcObject, selector: ffi::ObjcSel, value: bool) {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, bool) =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value);
}

unsafe fn send1_f64(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: f64,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, f64) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send1_cstr(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    value: *const c_char,
) -> ffi::ObjcObject {
    let send: extern "C" fn(ffi::ObjcObject, ffi::ObjcSel, *const c_char) -> ffi::ObjcObject =
        unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, value)
}

unsafe fn send3_id(
    receiver: ffi::ObjcObject,
    selector: ffi::ObjcSel,
    first: ffi::ObjcObject,
    second: ffi::ObjcSel,
    third: ffi::ObjcObject,
) -> ffi::ObjcObject {
    let send: extern "C" fn(
        ffi::ObjcObject,
        ffi::ObjcSel,
        ffi::ObjcObject,
        ffi::ObjcSel,
        ffi::ObjcObject,
    ) -> ffi::ObjcObject = unsafe { std::mem::transmute(ffi::objc_msgSend as *const ()) };
    send(receiver, selector, first, second, third)
}

/// Compile-time check that the tags stay in one place.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_tags_are_unique() {
        let tags = [
            TAG_LANGUAGE_VI,
            TAG_LANGUAGE_EN,
            TAG_METHOD_TELEX,
            TAG_METHOD_VNI,
            TAG_ENCODING_UNICODE,
            TAG_ENCODING_TCVN3,
            TAG_QUIT,
        ];
        let mut sorted = tags.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), tags.len());
    }
}
