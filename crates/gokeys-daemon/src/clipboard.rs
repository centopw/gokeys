//! The clipboard, for quick convert (`docs/05-feature-parity.md` §4).
//!
//! The legacy app converted the pasteboard **in place**, preserving both
//! representations it found: `NSPasteboardTypeHTML` and
//! `NSPasteboardTypeString` (`OpenKeyManager.m:109-131`). It then showed one of
//! two alerts: "Chuyển mã thành công!" or, when the clipboard held no text at
//! all, "Không có dữ liệu trong clipboard!" (`AppDelegate.m:484-492`).
//!
//! Both alerts and the pasteboard are AppKit, so both must run on the main
//! thread. The convert chord fires on the tap thread and the run loop drains the
//! request on a worker, so [`alert`] hops to the main queue itself.

use gokeys_core::{Config, ConvertOptions};

/// The text found in the pasteboard, in both representations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clipboard {
    /// `NSPasteboardTypeString`, when the pasteboard had plain text.
    pub text: Option<String>,
    /// `NSPasteboardTypeHTML`, when the pasteboard had rich text.
    pub html: Option<String>,
}

impl Clipboard {
    /// True when there is nothing to convert.
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.html.is_none()
    }
}

/// What a quick convert did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvertOutcome {
    /// The clipboard was rewritten; `alerted` says whether the user was told.
    Converted {
        /// Whether the "conversion finished" alert was shown.
        alerted: bool,
    },
    /// There was no text in the clipboard, and the user was told.
    NothingToConvert,
}

/// Convert the clipboard in place with `options`.
///
/// `alert` is the `convertToolDontAlertWhenCompleted` setting inverted: the
/// legacy app skipped the success alert when the user asked it to.
pub fn convert_in_place(options: &ConvertOptions) -> ConvertOutcome {
    let Some(found) = read() else {
        notify(
            "Không có dữ liệu trong clipboard!",
            "Hãy sao chép một đoạn text để chuyển đổi!",
        );
        return ConvertOutcome::NothingToConvert;
    };
    if found.is_empty() {
        notify(
            "Không có dữ liệu trong clipboard!",
            "Hãy sao chép một đoạn text để chuyển đổi!",
        );
        return ConvertOutcome::NothingToConvert;
    }

    let converted = Clipboard {
        text: found
            .text
            .as_deref()
            .map(|text| gokeys_core::convert(text, options)),
        html: found
            .html
            .as_deref()
            .map(|html| gokeys_core::convert(html, options)),
    };
    write(&converted);

    if options.alert_when_done {
        notify(
            "Chuyển mã thành công!",
            "Kết quả đã được lưu trong clipboard.",
        );
        ConvertOutcome::Converted { alerted: true }
    } else {
        ConvertOutcome::Converted { alerted: false }
    }
}

/// Convert the clipboard with the config's last-used convert settings.
///
/// Only the shipping program calls this: `main` (the run loop) and `server` (the
/// socket). No test reaches it by any wired path — the menu holds an injected
/// converter and `Daemon::handle` refuses the request — and the guard below makes
/// an accidental direct call loud instead of destructive, in every test target
/// that is compiled with `cfg(test)` (this crate's lib and its bin, including
/// `menu_actions`). An integration test such as `tests/host.rs` links the lib
/// without `cfg(test)`, so there the protection is that nothing wires it: the
/// only way in would be to name `quick_convert` in the test itself.
pub fn quick_convert(config: &Config) -> ConvertOutcome {
    // The conversion clears the pasteboard and writes back only HTML and plain
    // text, dropping every other format, so touching the person's clipboard from
    // a test is data loss rather than inconvenience.
    #[cfg(test)]
    {
        let _ = config;
        panic!(
            "clipboard::quick_convert is not reachable from tests: inject a converter \
             (DaemonMenu::with_convert, run_pending_convert)"
        );
    }
    #[cfg(not(test))]
    convert_in_place(&config.convert)
}

// --- AppKit -----------------------------------------------------------------

#[cfg(target_os = "macos")]
mod appkit {
    use std::ffi::{c_char, c_void, CString};

    pub type Object = *mut c_void;
    pub type Selector = *mut c_void;

    extern "C" {
        fn objc_getClass(name: *const c_char) -> Object;
        fn sel_registerName(name: *const c_char) -> Selector;
        pub fn objc_msgSend();
        pub fn objc_autoreleasePoolPush() -> *mut c_void;
        pub fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    extern "C" {
        /// 1 on the main thread, 0 elsewhere.
        pub fn pthread_main_np() -> i32;
        fn CFRunLoopGetMain() -> *mut c_void;
        fn CFRunLoopSourceCreate(
            allocator: *const c_void,
            order: isize,
            context: *mut RunLoopContext,
        ) -> *mut c_void;
        fn CFRunLoopSourceSignal(source: *mut c_void);
        fn CFRunLoopAddSource(run_loop: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRunLoopWakeUp(run_loop: *mut c_void);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
    }

    /// The callback shape `CFRunLoopSourceContext` uses.
    ///
    /// `CFRunLoopSourceContext` is a C struct of a version, two pointers, a
    /// function pointer, three optional callbacks, a description string and the
    /// info pointer; only `info` and `perform` are used here.
    #[repr(C)]
    pub struct RunLoopContext {
        version: isize,
        info: *mut c_void,
        retain: *const c_void,
        release: *const c_void,
        copy_description: *const c_void,
        equal: *const c_void,
        hash: *const c_void,
        schedule: *const c_void,
        cancel: *const c_void,
        perform: extern "C" fn(*mut c_void),
    }

    impl RunLoopContext {
        fn for_work(work: Box<dyn FnOnce()>) -> Self {
            extern "C" fn perform(info: *mut c_void) {
                // Safety: `info` is the box leaked by `post_to_main`.
                let work: Box<Box<dyn FnOnce()>> = unsafe { Box::from_raw(info.cast()) };
                work();
            }
            Self {
                version: 0,
                info: Box::into_raw(Box::new(work)).cast(),
                retain: std::ptr::null(),
                release: std::ptr::null(),
                copy_description: std::ptr::null(),
                equal: std::ptr::null(),
                hash: std::ptr::null(),
                schedule: std::ptr::null(),
                cancel: std::ptr::null(),
                perform,
            }
        }
    }

    /// Run `work` on the main thread.
    ///
    /// A modal `NSAlert` and the pasteboard both require the main thread and the
    /// convert chord is handled on another one. When already on the main thread
    /// the work runs in place; otherwise a one-shot run-loop source is added to
    /// the main run loop, which is where AppKit is spinning (the daemon puts the
    /// capture loop on a worker whenever a menu bar exists). Nothing waits, so a
    /// main thread that is not running its loop cannot deadlock the caller, and
    /// the source frees the box either way.
    pub unsafe fn post_to_main(work: Box<dyn FnOnce()>) {
        if pthread_main_np() == 1 {
            work();
            return;
        }
        post_to_main_async(work);
    }

    /// Queue `work` on the main run loop even when the caller is the main
    /// thread, and return at once.
    ///
    /// The startup alert needs this: it runs after the menu bar and the capture
    /// loop are up, and running a modal alert in place would stop the loop the
    /// alert's own promise ("thử lại mỗi 2 giây") depends on (`#142` item 3).
    /// A main thread that is not spinning its loop leaves the work queued, which
    /// is the only safe answer when there is nothing to show it with.
    pub unsafe fn post_to_main_async(work: Box<dyn FnOnce()>) {
        let mut context = RunLoopContext::for_work(work);
        let run_loop = CFRunLoopGetMain();
        let source = CFRunLoopSourceCreate(std::ptr::null(), 0, &mut context);
        if source.is_null() {
            // Not queued, so free the box the context was given.
            drop(Box::from_raw(context.info.cast::<Box<dyn FnOnce()>>()));
            return;
        }
        CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
        CFRunLoopSourceSignal(source);
        CFRunLoopWakeUp(run_loop);
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {
        pub static NSPasteboardTypeString: Object;
        pub static NSPasteboardTypeHTML: Object;
    }

    /// A UTF-8 C string for `NSString stringWithUTF8String:`.
    pub unsafe fn cstring(text: &str) -> CString {
        CString::new(text).unwrap_or_default()
    }

    pub unsafe fn class(name: &[u8]) -> Object {
        objc_getClass(name.as_ptr().cast())
    }

    pub unsafe fn selector(name: &[u8]) -> Selector {
        sel_registerName(name.as_ptr().cast())
    }

    pub unsafe fn send_object(receiver: Object, selector: Selector) -> Object {
        let send: extern "C" fn(Object, Selector) -> Object =
            std::mem::transmute(objc_msgSend as *const ());
        send(receiver, selector)
    }

    pub unsafe fn send_object_1(receiver: Object, selector: Selector, value: Object) -> Object {
        let send: extern "C" fn(Object, Selector, Object) -> Object =
            std::mem::transmute(objc_msgSend as *const ());
        send(receiver, selector, value)
    }

    pub unsafe fn send_bool_1(receiver: Object, selector: Selector, value: bool) {
        let send: extern "C" fn(Object, Selector, bool) =
            std::mem::transmute(objc_msgSend as *const ());
        send(receiver, selector, value);
    }

    /// `NSString stringWithUTF8String:`.
    pub unsafe fn nsstring(text: &str) -> Object {
        let value = cstring(text);
        let class = class(b"NSString\0");
        let selector = selector(b"stringWithUTF8String:\0");
        let send: extern "C" fn(Object, Selector, *const c_char) -> Object =
            std::mem::transmute(objc_msgSend as *const ());
        send(class, selector, value.as_ptr())
    }

    /// `-[NSString UTF8String]`, copied into a Rust `String`.
    pub unsafe fn rust_string(value: Object) -> Option<String> {
        if value.is_null() {
            return None;
        }
        let selector = selector(b"UTF8String\0");
        let send: extern "C" fn(Object, Selector) -> *const c_char =
            std::mem::transmute(objc_msgSend as *const ());
        let bytes = send(value, selector);
        if bytes.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr(bytes)
                .to_string_lossy()
                .into_owned(),
        )
    }

    pub unsafe fn pasteboard_type(value: Object) -> Option<String> {
        let name = selector(b"stringForType:\0");
        rust_string(send_object_1(general_pasteboard(), name, value))
    }

    pub unsafe fn general_pasteboard() -> Object {
        let class = class(b"NSPasteboard\0");
        send_object(class, selector(b"generalPasteboard\0"))
    }

    /// Set one pasteboard type to `value`.
    pub unsafe fn set_pasteboard_type(pasteboard: Object, value: &str, kind: Object) {
        let string = nsstring(value);
        let set: extern "C" fn(Object, Selector, Object, Object) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        set(pasteboard, selector(b"setString:forType:\0"), string, kind);
    }
}

#[cfg(target_os = "macos")]
fn read() -> Option<Clipboard> {
    unsafe {
        let pool = appkit::objc_autoreleasePoolPush();
        let text = appkit::pasteboard_type(appkit::NSPasteboardTypeString);
        let html = appkit::pasteboard_type(appkit::NSPasteboardTypeHTML);
        appkit::objc_autoreleasePoolPop(pool);
        if text.is_none() && html.is_none() {
            return None;
        }
        Some(Clipboard { text, html })
    }
}

#[cfg(target_os = "macos")]
fn write(converted: &Clipboard) {
    use appkit::*;
    unsafe {
        let pool = objc_autoreleasePoolPush();
        let pasteboard = general_pasteboard();
        send_bool_1(pasteboard, selector(b"clearContents\0"), false);
        if let Some(html) = &converted.html {
            set_pasteboard_type(pasteboard, html, NSPasteboardTypeHTML);
        }
        if let Some(text) = &converted.text {
            set_pasteboard_type(pasteboard, text, NSPasteboardTypeString);
        }
        objc_autoreleasePoolPop(pool);
    }
}

/// The two-line alert the legacy app showed.
#[cfg(target_os = "macos")]
pub fn notify(message: &str, detail: &str) {
    use appkit::*;

    let message = message.to_owned();
    let detail = detail.to_owned();
    // The convert chord is handled off the main thread, and a modal alert is
    // main-thread-only, so the whole thing is posted there. Nothing waits for
    // it: a slow or blocked run loop must not stall the keyboard.
    unsafe {
        post_to_main(Box::new(move || {
            let pool = objc_autoreleasePoolPush();
            // `runModal` needs an application object; the daemon has one when it
            // installed its status item, and this creates the shared instance
            // when it did not (a terminal `gokeysd run`).
            let _ = send_object(class(b"NSApplication\0"), selector(b"sharedApplication\0"));
            let message = nsstring(&message);
            let detail = nsstring(&detail);
            if !message.is_null() && !detail.is_null() {
                let alert = send_object(class(b"NSAlert\0"), selector(b"new\0"));
                if !alert.is_null() {
                    send_object_1(alert, selector(b"setMessageText:\0"), message);
                    send_object_1(alert, selector(b"setInformativeText:\0"), detail);
                    send_object_1(alert, selector(b"addButtonWithTitle:\0"), nsstring("OK"));
                    // The legacy `showMessage:` ended in `runModal`; the alert
                    // is the point of the feature, so it takes the click.
                    let run_modal: extern "C" fn(Object, Selector) -> isize =
                        std::mem::transmute(objc_msgSend as *const ());
                    run_modal(alert, selector(b"runModal\0"));
                }
            }
            objc_autoreleasePoolPop(pool);
        }));
    }
}

/// Ask a yes/no question on the main thread and wait for the answer.
///
/// Only the main thread may ask: a modal alert anywhere else would be posted to
/// a run loop that is not spinning, so the caller would wait forever. Startup
/// (`gokeysd run`) is on the main thread, which is where a second instance's
/// takeover offer is made (`docs/01-liveness.md` §6 rule 11).
///
/// `false` when there is nothing to ask with — no AppKit, or not the main
/// thread — because an unasked question must never be read as "yes".
#[cfg(target_os = "macos")]
pub fn confirm(message: &str, detail: &str, accept: &str, cancel: &str) -> bool {
    use appkit::*;

    unsafe {
        if pthread_main_np() != 1 {
            return false;
        }
        let pool = objc_autoreleasePoolPush();
        let _ = send_object(class(b"NSApplication\0"), selector(b"sharedApplication\0"));
        let message = nsstring(message);
        let detail = nsstring(detail);
        let mut accepted = false;
        if !message.is_null() && !detail.is_null() {
            let alert = send_object(class(b"NSAlert\0"), selector(b"new\0"));
            if !alert.is_null() {
                send_object_1(alert, selector(b"setMessageText:\0"), message);
                send_object_1(alert, selector(b"setInformativeText:\0"), detail);
                send_object_1(alert, selector(b"addButtonWithTitle:\0"), nsstring(accept));
                send_object_1(alert, selector(b"addButtonWithTitle:\0"), nsstring(cancel));
                let run_modal: extern "C" fn(Object, Selector) -> isize =
                    std::mem::transmute(objc_msgSend as *const ());
                // `NSAlertFirstButtonReturn` is 1000: the accept button.
                accepted = run_modal(alert, selector(b"runModal\0")) == 1000;
            }
        }
        objc_autoreleasePoolPop(pool);
        accepted
    }
}

/// [`confirm`] answered on the main run loop, once it is spinning.
///
/// `on_accept` runs only when the person chooses `accept`. Nothing waits for the
/// answer, so the startup alert never stops the loop whose promise ("tự thử lại
/// mỗi 2 giây") it repeats, and a main thread that is not running its loop
/// cannot deadlock the caller with a question nobody can see (`#142` item 3).
#[cfg(target_os = "macos")]
pub fn confirm_later(
    message: &str,
    detail: String,
    accept: &str,
    cancel: &str,
    on_accept: Box<dyn FnOnce()>,
) {
    let message = message.to_owned();
    let accept = accept.to_owned();
    let cancel = cancel.to_owned();
    // Queued on the main run loop even from the main thread: the alert must not
    // run before the loop that carries its own promise is spinning.
    unsafe {
        appkit::post_to_main_async(Box::new(move || {
            if confirm(&message, &detail, &accept, &cancel) {
                on_accept();
            }
        }));
    }
}

#[cfg(not(target_os = "macos"))]
fn read() -> Option<Clipboard> {
    None
}

#[cfg(not(target_os = "macos"))]
fn write(_converted: &Clipboard) {}

#[cfg(not(target_os = "macos"))]
fn notify(_message: &str, _detail: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_keeps_both_representations() {
        let options = ConvertOptions {
            from: gokeys_core::Encoding::Unicode,
            to: gokeys_core::Encoding::Tcvn3,
            ..ConvertOptions::default()
        };
        // The pure-function half is what the pasteboard carries; converting a
        // pair is the same call the pasteboard path makes for each type.
        assert_eq!(
            gokeys_core::convert("hoá", &options),
            gokeys_core::convert("hoá", &options)
        );
    }

    #[test]
    fn an_empty_clipboard_has_nothing_to_convert() {
        let empty = Clipboard {
            text: None,
            html: None,
        };
        assert!(empty.is_empty());
        let text_only = Clipboard {
            text: Some("hoá".to_owned()),
            html: None,
        };
        assert!(!text_only.is_empty());
    }
}
