//! The macOS APIs this transport calls, declared by hand.
//!
//! Why no bindings crate: the whole surface is about forty functions and five
//! constants, it is stable C ABI, and the crate must still compile on Linux for
//! CI linting. Hand-written declarations keep the dependency tree and the
//! cross-platform build trivial. Every declaration below is `unsafe` to call;
//! the safe wrappers live in [`crate::permission`], [`crate::tap`],
//! [`crate::inject`] and [`crate::frontmost`].

#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

use std::ffi::{c_char, c_void};

pub type CFAllocatorRef = *mut c_void;
pub type CFStringRef = *const c_void;
pub type CFDictionaryRef = *const c_void;
pub type CFTypeRef = *const c_void;
pub type CFDataRef = *const c_void;
pub type CFURLRef = *mut c_void;
pub type CFMachPortRef = *mut c_void;
pub type CFRunLoopRef = *mut c_void;
pub type CFRunLoopSourceRef = *mut c_void;
pub type CFRunLoopTimerRef = *mut c_void;
pub type CFIndex = isize;
pub type CFOptionFlags = usize;
pub type CFAbsoluteTime = f64;
pub type CFTimeInterval = f64;
pub type CGContextRef = *mut c_void;
pub type CGImageRef = *mut c_void;
pub type CGPathRef = *mut c_void;
pub type CGColorSpaceRef = *mut c_void;
pub type CGEventRef = *mut c_void;
pub type CGEventSourceRef = *mut c_void;
pub type CGEventTapProxy = *mut c_void;
pub type CGEventTapRef = *mut c_void;
pub type CGEventType = u32;
pub type CGEventMask = u64;
pub type CGEventFlags = u64;
pub type CGKeyCode = u16;
pub type ObjcObject = *mut c_void;
pub type ObjcSel = *mut c_void;
pub type OsStatus = i32;
pub type UniChar = u16;
pub type UniCharCount = usize;

/// A CoreGraphics point (and an AppKit `NSPoint`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

/// A CoreGraphics size (and an AppKit `NSSize`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

/// A CoreGraphics rectangle (and an AppKit `NSRect`; they are the same type).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

// CoreGraphics constants (CGEventTypes.h).
pub const K_CG_SESSION_EVENT_TAP: u32 = 1;
pub const K_CG_HID_EVENT_TAP: u32 = 0;
/// `kCGEventSourceStateHIDSystemState`: the state a real keyboard reports to.
pub const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: i32 = 1;
pub const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
pub const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
pub const K_CG_EVENT_KEY_DOWN: u32 = 10;
pub const K_CG_EVENT_KEY_UP: u32 = 11;
pub const K_CG_EVENT_FLAGS_CHANGED: u32 = 12;
/// Mouse: a click ends the word in flight (`OpenKey.mm:664`). Drags are not
/// tapped: `docs/01-liveness.md` §6 rule 13.
pub const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
pub const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
pub const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
pub const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
pub const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
pub const K_CG_EVENT_SOURCE_USER_DATA: u32 = 42;
/// `kCGEventTargetUnixProcessID`: the process the event is addressed to, which
/// is the window's owner and therefore the app the key is about to be typed
/// into.
pub const K_CG_EVENT_TARGET_UNIX_PROCESS_ID: u32 = 40;
pub const K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT: u64 = 0x0001_0000;
pub const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
pub const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
pub const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
pub const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;
/// `kCGEventFlagMaskNonCoalesced`. A burst of posted key events without it is
/// merged by the window server, and Chromium/Electron then apply only the last
/// one — the delete half of a replacement silently disappears.
pub const K_CG_EVENT_FLAG_MASK_NON_COALESCED: u64 = 0x0000_0100;

// Virtual keycodes used for named keys and for synthetic backspace.
pub const KVK_DELETE: CGKeyCode = 51;
pub const KVK_RETURN: CGKeyCode = 36;
pub const KVK_TAB: CGKeyCode = 48;
pub const KVK_SPACE: CGKeyCode = 49;
pub const KVK_ESCAPE: CGKeyCode = 53;
pub const KVK_LEFT: CGKeyCode = 123;
pub const KVK_RIGHT: CGKeyCode = 124;
pub const KVK_DOWN: CGKeyCode = 125;
pub const KVK_UP: CGKeyCode = 126;

// Carbon / Text Services.
pub const K_UC_KEY_ACTION_DOWN: u16 = 0;
pub const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

// IOHID request types and access results (IOKit/hid/IOHIDLib.h).
pub const K_IOHID_REQUEST_TYPE_LISTEN_EVENT: u32 = 1;
pub const K_IOHID_ACCESS_TYPE_GRANTED: u32 = 0;

/// `CFDictionaryKeyCallBacks`: opaque, only its address is ever used.
#[repr(C)]
pub struct CFDictionaryKeyCallBacks {
    _private: [u8; 0],
}

/// `CFDictionaryValueCallBacks`: opaque, only its address is ever used.
#[repr(C)]
pub struct CFDictionaryValueCallBacks {
    _private: [u8; 0],
}

/// The tap callback ABI (`CGEventTapCallBack`).
pub type CGEventTapCallBack = extern "C" fn(
    proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

/// `CFRunLoopTimerContext`: the struct the timer copies `info` out of.
///
/// Declared as a value type on purpose: passing a bare pointer here makes
/// CoreFoundation read the first words of the pointee as this struct, and the
/// timer callback then receives garbage as `info`.
#[repr(C)]
#[derive(Debug)]
pub struct CFRunLoopTimerContext {
    /// `version`, always 0 for the current ABI.
    pub version: CFIndex,
    /// The pointer handed back to the timer callback.
    pub info: *mut c_void,
    /// Optional retain callback; `None` means "do not retain".
    pub retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    /// Optional release callback; `None` means "do not release".
    pub release: Option<extern "C" fn(*const c_void)>,
    /// Optional description callback.
    pub copy_description: Option<extern "C" fn(*const c_void) -> CFStringRef>,
}

impl CFRunLoopTimerContext {
    /// A context that carries `info` and retains nothing.
    pub fn with_info(info: *mut c_void) -> Self {
        Self {
            version: 0,
            info,
            retain: None,
            release: None,
            copy_description: None,
        }
    }
}

/// A run loop timer callback (`CFRunLoopTimerCallBack`).
pub type CFRunLoopTimerCallBack = extern "C" fn(timer: CFRunLoopTimerRef, info: *mut c_void);
/// The run loop source callback (`CFRunLoopSourceContext.perform`).
///
/// Called on the thread that owns the run loop, with the source's `info`.
pub type CFRunLoopSourcePerform = extern "C" fn(info: *mut c_void);

/// `CFRunLoopSourceContext`, version 0.
///
/// The source is how another thread (the main thread's notification observers)
/// wakes the tap thread: `CFRunLoopSourceSignal` plus `CFRunLoopWakeUp` are the
/// documented thread-safe pair, and only this callback runs the work on the tap
/// thread's own loop (`docs/01-liveness.md` §6 rule 4).
#[repr(C)]
pub struct CFRunLoopSourceContext {
    /// `version`, always 0 for the current ABI.
    pub version: CFIndex,
    /// The pointer handed back to `perform`.
    pub info: *mut c_void,
    /// Optional retain callback; `None` means "do not retain".
    pub retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    /// Optional release callback; `None` means "do not release".
    pub release: Option<extern "C" fn(*const c_void)>,
    /// Optional description callback.
    pub copy_description: Option<extern "C" fn(*const c_void) -> CFStringRef>,
    /// Optional equality callback.
    pub equal: Option<extern "C" fn(*const c_void, *const c_void) -> bool>,
    /// Optional hash callback (`CFHashCode` is an `unsigned long`).
    pub hash: Option<extern "C" fn(*const c_void) -> std::os::raw::c_ulong>,
    /// Optional schedule callback.
    pub schedule: Option<extern "C" fn(*mut c_void, CFRunLoopRef, CFStringRef)>,
    /// Optional cancel callback.
    pub cancel: Option<extern "C" fn(*mut c_void, CFRunLoopRef, CFStringRef)>,
    /// The callback itself.
    pub perform: Option<CFRunLoopSourcePerform>,
}

impl CFRunLoopSourceContext {
    /// A context that carries `info`, performs on it and retains nothing.
    pub fn with_info(info: *mut c_void, perform: CFRunLoopSourcePerform) -> Self {
        Self {
            version: 0,
            info,
            retain: None,
            release: None,
            copy_description: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: Some(perform),
        }
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    pub fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: CGEventMask,
        callback: Option<CGEventTapCallBack>,
        user_info: *mut c_void,
    ) -> CGEventTapRef;
    pub fn CGEventTapEnable(tap: CGEventTapRef, enable: bool);
    pub fn CGEventTapIsEnabled(tap: CGEventTapRef) -> bool;
    pub fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    pub fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    pub fn CGEventGetFlags(event: CGEventRef) -> CGEventFlags;
    pub fn CGEventSetFlags(event: CGEventRef, flags: CGEventFlags);
    pub fn CGEventCreateKeyboardEvent(
        source: *mut c_void,
        virtual_key: CGKeyCode,
        key_down: bool,
    ) -> CGEventRef;
    pub fn CGEventKeyboardSetUnicodeString(
        event: CGEventRef,
        length: usize,
        string: *const UniChar,
    );
    pub fn CGEventPost(tap: u32, event: CGEventRef);
    /// Post through the tap that delivered `proxy`: the event enters the stream
    /// at this tap's own position, so it cannot overtake the key still being
    /// handled, nor be overtaken by the next real key.
    pub fn CGEventTapPostEvent(proxy: CGEventTapProxy, event: CGEventRef);
    pub fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    /// How many events of `event_type` the window server has seen since it
    /// started: the system's own count, not ours. Modifier presses count as
    /// `kCGEventFlagsChanged`; auto-repeats are not counted.
    pub fn CGEventSourceCounterForEventType(state_id: i32, event_type: u32) -> u32;
    /// Tag the *source*: every event created from it inherits the user data,
    /// so the tap recognises our output without relying on a per-event field.
    pub fn CGEventSourceSetUserData(source: CGEventSourceRef, user_data: i64);
    /// Reads the source's user data back (tests only).
    #[cfg(test)]
    pub fn CGEventSourceGetUserData(source: CGEventSourceRef) -> i64;
    pub fn CGPreflightPostEventAccess() -> bool;
    /// The display the menu bar is on, for [`CGDisplayIsAsleep`].
    pub fn CGMainDisplayID() -> u32;
    /// Whether that display is asleep (its own sleep, not the Mac's).
    pub fn CGDisplayIsAsleep(display: u32) -> bool;
    pub fn CGRequestPostEventAccess() -> bool;
    /// The session dictionary, which carries `kCGSSessionSecureInputPID`.
    pub fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;

    // Drawing the menu-bar icon. The icon is CoreGraphics content: the shapes
    // are paths filled into a bitmap, and AppKit only wraps the result in an
    // `NSImage` that a status button can show.

    pub static kCGColorSpaceSRGB: CFStringRef;
    pub fn CGColorSpaceCreateWithName(name: CFStringRef) -> CGColorSpaceRef;
    pub fn CGColorSpaceRelease(space: CGColorSpaceRef);
    pub fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
    ) -> CGContextRef;
    pub fn CGBitmapContextCreateImage(context: CGContextRef) -> CGImageRef;
    #[cfg(test)]
    pub fn CGBitmapContextGetData(context: CGContextRef) -> *mut c_void;
    #[cfg(test)]
    pub fn CGBitmapContextGetBytesPerRow(context: CGContextRef) -> usize;
    pub fn CGContextRelease(context: CGContextRef);
    pub fn CGImageRelease(image: CGImageRef);
    pub fn CGPathRelease(path: CGPathRef);
    pub fn CGContextTranslateCTM(context: CGContextRef, tx: f64, ty: f64);
    pub fn CGContextScaleCTM(context: CGContextRef, sx: f64, sy: f64);
    pub fn CGContextSetRGBFillColor(context: CGContextRef, r: f64, g: f64, b: f64, a: f64);
    pub fn CGContextSetRGBStrokeColor(context: CGContextRef, r: f64, g: f64, b: f64, a: f64);
    pub fn CGContextSetLineWidth(context: CGContextRef, width: f64);
    pub fn CGContextSetLineCap(context: CGContextRef, cap: i32);
    pub fn CGContextSetLineJoin(context: CGContextRef, join: i32);
    pub fn CGContextSetBlendMode(context: CGContextRef, mode: i32);
    pub fn CGContextAddPath(context: CGContextRef, path: CGPathRef);
    pub fn CGContextSaveGState(context: CGContextRef);
    pub fn CGContextRestoreGState(context: CGContextRef);
    pub fn CGContextMoveToPoint(context: CGContextRef, x: f64, y: f64);
    pub fn CGContextAddLineToPoint(context: CGContextRef, x: f64, y: f64);
    pub fn CGContextFillPath(context: CGContextRef);
    pub fn CGContextStrokePath(context: CGContextRef);
    pub fn CGPathCreateWithEllipseInRect(rect: CGRect, transform: *const c_void) -> CGPathRef;
    pub fn CGPathCreateWithRoundedRect(
        rect: CGRect,
        corner_width: f64,
        corner_height: f64,
        transform: *const c_void,
    ) -> CGPathRef;
}

/// `kCGImageAlphaPremultipliedLast`.
pub const K_CG_IMAGE_ALPHA_PREMULTIPLIED_LAST: u32 = 1;
/// `kCGBitmapByteOrder32Big`.
pub const K_CG_BITMAP_BYTE_ORDER_32_BIG: u32 = 4 << 12;
/// `kCGBlendModeNormal`.
pub const K_CG_BLEND_MODE_NORMAL: i32 = 0;
/// `kCGBlendModeClear`.
pub const K_CG_BLEND_MODE_CLEAR: i32 = 16;
/// `kCGLineCapRound`.
pub const K_CG_LINE_CAP_ROUND: i32 = 1;
/// `kCGLineJoinRound`.
pub const K_CG_LINE_JOIN_ROUND: i32 = 1;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    pub static kCFRunLoopDefaultMode: CFStringRef;
    pub static kCFRunLoopCommonModes: CFStringRef;
    pub static kCFBooleanTrue: CFTypeRef;
    pub static kCFTypeDictionaryKeyCallBacks: CFDictionaryKeyCallBacks;
    pub static kCFTypeDictionaryValueCallBacks: CFDictionaryValueCallBacks;

    pub fn CFMachPortCreateRunLoopSource(
        allocator: CFAllocatorRef,
        port: CFMachPortRef,
        order: CFIndex,
    ) -> CFRunLoopSourceRef;
    pub fn CFMachPortIsValid(port: CFMachPortRef) -> bool;
    pub fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    pub fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    pub fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    pub fn CFRunLoopRun();
    #[cfg(test)]
    pub fn CFRunLoopRunInMode(
        mode: CFStringRef,
        seconds: CFTimeInterval,
        return_after_source_handled: bool,
    ) -> i32;
    pub fn CFRunLoopStop(rl: CFRunLoopRef);
    pub fn CFRunLoopWakeUp(rl: CFRunLoopRef);
    pub fn CFRunLoopSourceCreate(
        allocator: CFAllocatorRef,
        order: CFIndex,
        context: *mut CFRunLoopSourceContext,
    ) -> CFRunLoopSourceRef;
    pub fn CFRunLoopSourceSignal(source: CFRunLoopSourceRef);
    pub fn CFRunLoopSourceInvalidate(source: CFRunLoopSourceRef);
    pub fn CFRunLoopTimerCreate(
        allocator: CFAllocatorRef,
        fire_date: CFAbsoluteTime,
        interval: CFTimeInterval,
        flags: CFOptionFlags,
        order: CFIndex,
        callout: Option<CFRunLoopTimerCallBack>,
        context: *mut CFRunLoopTimerContext,
    ) -> CFRunLoopTimerRef;
    pub fn CFRunLoopAddTimer(rl: CFRunLoopRef, timer: CFRunLoopTimerRef, mode: CFStringRef);
    pub fn CFRunLoopTimerInvalidate(timer: CFRunLoopTimerRef);
    pub fn CFAbsoluteTimeGetCurrent() -> CFAbsoluteTime;
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFStringCreateWithCString(
        allocator: CFAllocatorRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    pub fn CFURLCreateWithString(
        allocator: CFAllocatorRef,
        string: CFStringRef,
        base: CFURLRef,
    ) -> CFURLRef;
    pub fn CFDictionaryCreate(
        allocator: CFAllocatorRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    pub fn CFDataGetBytePtr(data: CFDataRef) -> *const u8;
    pub fn CFDataGetLength(data: CFDataRef) -> CFIndex;
    pub fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> *const c_void;
    pub fn CFDictionaryGetValue(dictionary: CFDictionaryRef, key: *const c_void) -> *const c_void;
    pub fn CFNumberGetValue(number: CFTypeRef, number_type: CFIndex, value: *mut c_void) -> bool;
    pub fn CFGetTypeID(cf: CFTypeRef) -> usize;
    pub fn CFBooleanGetTypeID() -> usize;
    pub fn CFBooleanGetValue(boolean: CFTypeRef) -> bool;
    /// Two CoreFoundation values are equal (toll-free bridged strings compare
    /// by content).
    pub fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    pub static kAXTrustedCheckOptionPrompt: CFStringRef;
    pub fn AXIsProcessTrusted() -> bool;
    pub fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    pub fn LSOpenCFURLRef(url: CFURLRef, launched: *mut CFURLRef) -> OsStatus;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    pub fn IOHIDCheckAccess(request_type: u32) -> u32;
    pub fn IOHIDRequestAccess(request_type: u32) -> bool;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    /// Whether another process has taken the keyboard for a secure field
    /// (`IsSecureEventInputEnabled`, HIToolbox). While it is on, macOS delivers
    /// no key events to any tap, ours included, and unlocks nothing.
    pub fn IsSecureEventInputEnabled() -> bool;
    pub fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
    pub fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
    pub fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    pub static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
    pub static kTISPropertyInputSourceLanguages: CFStringRef;
    /// What kind of input source this is: `kTISTypeKeyboardLayout` for a
    /// layout, one of the `kTISTypeKeyboardInputMode` values for an input
    /// method (`docs/01-liveness.md`, "the keyboard the person is typing on").
    pub static kTISPropertyInputSourceType: CFStringRef;
    /// `kTISTypeKeyboardLayout`: the source maps keys to characters and does
    /// nothing else.
    pub static kTISTypeKeyboardLayout: CFStringRef;
    /// Whether the source can type ASCII text. A Latin layout can (German,
    /// French, US International); a script layout cannot.
    pub static kTISPropertyInputSourceIsASCIICapable: CFStringRef;
    pub fn UCKeyTranslate(
        key_layout_ptr: *const c_void,
        virtual_key_code: u16,
        key_action: u16,
        modifier_key_state: u32,
        keyboard_type: u32,
        key_translate_options: u32,
        dead_key_state: *mut u32,
        max_string_length: UniCharCount,
        actual_string_length: *mut UniCharCount,
        unicode_string: *mut UniChar,
    ) -> OsStatus;
    pub fn LMGetKbdType() -> u8;
}

// Monotonic clocks. `CLOCK_MONOTONIC_RAW` keeps counting while the machine
// sleeps, unlike `CLOCK_UPTIME_RAW` (what `Instant` reads on this platform):
// that is the only clock that can see a sleep in a tick gap.
#[link(name = "System")]
extern "C" {
    pub fn clock_gettime_nsec_np(clock_id: u32) -> u64;
    /// `dispatch_main_q`: the main queue object.
    ///
    /// `dispatch_get_main_queue()` is a `static inline` in `<dispatch/queue.h>`;
    /// the exported symbol is the object itself, so its address is the queue.
    #[link_name = "_dispatch_main_q"]
    pub static DISPATCH_MAIN_QUEUE: c_void;
    /// Run `work(context)` on `queue`; the work function owns `context`.
    pub fn dispatch_async_f(
        queue: *mut c_void,
        context: *mut c_void,
        work: Option<extern "C" fn(*mut c_void)>,
    );
}

/// `CLOCK_MONOTONIC_RAW`, from `<time.h>`: counts through sleep.
pub const CLOCK_MONOTONIC_RAW: u32 = 4;

/// `CLOCK_UPTIME_RAW` (6), what `Instant` reads on this platform: it **stops**
/// while the machine sleeps. Read by the test that pins the sleep clock.
#[cfg(test)]
pub const CLOCK_UPTIME_RAW: u32 = 6;

#[link(name = "objc")]
extern "C" {
    pub fn objc_getClass(name: *const c_char) -> ObjcObject;
    pub fn sel_registerName(name: *const c_char) -> ObjcSel;
    pub fn objc_msgSend();
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
    pub fn objc_allocateClassPair(
        superclass: ObjcObject,
        name: *const c_char,
        extra_bytes: usize,
    ) -> ObjcObject;
    pub fn objc_registerClassPair(cls: ObjcObject);
    pub fn class_addMethod(
        cls: ObjcObject,
        name: ObjcSel,
        implementation: *const c_void,
        types: *const c_char,
    ) -> bool;
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    // AppKit is linked for the `NSWorkspace`/`NSBundle` classes sent messages
    // through `objc_msgSend` below. These three name the app-launch notices and
    // the application they carry.
    pub static NSWorkspaceDidLaunchApplicationNotification: ObjcObject;
    pub static NSWorkspaceDidTerminateApplicationNotification: ObjcObject;
    pub static NSWorkspaceApplicationKey: ObjcObject;
}

/// `objc_msgSend` for an `(id, SEL, i32) -> id` message, e.g.
/// `runningApplicationWithProcessIdentifier:`.
///
/// # Safety
///
/// `object` must be a class or object that responds to `selector` with an
/// `i32` argument and returns an object.
pub unsafe fn msg_send_id_int(object: ObjcObject, selector: ObjcSel, argument: i32) -> ObjcObject {
    let send: extern "C" fn(ObjcObject, ObjcSel, i32) -> ObjcObject =
        unsafe { std::mem::transmute(ffi_msg_send()) };
    send(object, selector, argument)
}

/// The raw `objc_msgSend` symbol, function-pointer-cast by the callers.
fn ffi_msg_send() -> *const () {
    objc_msgSend as *const ()
}

/// `objc_msgSend` for an `(id, SEL) -> id` message.
///
/// # Safety
///
/// `object` must be a valid Objective-C object and `selector` a selector it
/// responds to with no arguments and an object result.
pub unsafe fn msg_send_id(object: ObjcObject, selector: ObjcSel) -> ObjcObject {
    let send: extern "C" fn(ObjcObject, ObjcSel) -> ObjcObject =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    send(object, selector)
}

/// `objc_msgSend` for an `(id, SEL, *const c_char) -> id` message, e.g.
/// `+[NSString stringWithUTF8String:]`.
///
/// # Safety
///
/// `object` must respond to `selector` with a C string argument.
pub unsafe fn msg_send_id_cstr(
    object: ObjcObject,
    selector: ObjcSel,
    argument: *const std::os::raw::c_char,
) -> ObjcObject {
    let send: extern "C" fn(ObjcObject, ObjcSel, *const std::os::raw::c_char) -> ObjcObject =
        unsafe { std::mem::transmute(ffi_msg_send()) };
    send(object, selector, argument)
}

/// `objc_msgSend` for an `(id, SEL, id, id) -> bool` message, e.g.
/// `-[NSPasteboard setString:forType:]`.
///
/// # Safety
///
/// `object` must respond to `selector` with two object arguments and a `BOOL`
/// result.
pub unsafe fn msg_send_id_id_bool(
    object: ObjcObject,
    selector: ObjcSel,
    first: ObjcObject,
    second: ObjcObject,
) -> bool {
    let send: extern "C" fn(ObjcObject, ObjcSel, ObjcObject, ObjcObject) -> bool =
        unsafe { std::mem::transmute(ffi_msg_send()) };
    send(object, selector, first, second)
}

/// `objc_msgSend` for the `addObserver:selector:name:object:` shape:
/// `(id, SEL, id, SEL, id, id) -> void`.
///
/// # Safety
///
/// `center` must be an `NSNotificationCenter` (local or distributed) and every
/// argument must be a live object or selector.
pub unsafe fn msg_send_add_observer(
    center: ObjcObject,
    add_observer: ObjcSel,
    observer: ObjcObject,
    selector: ObjcSel,
    name: ObjcObject,
    object: ObjcObject,
) {
    let send: extern "C" fn(ObjcObject, ObjcSel, ObjcObject, ObjcSel, ObjcObject, ObjcObject) =
        unsafe { std::mem::transmute(ffi_msg_send()) };
    send(center, add_observer, observer, selector, name, object);
}

/// Look up a class and a selector by name.
///
/// # Safety
///
/// Both strings are NUL-terminated ASCII literals.
pub unsafe fn lookup_class(name: *const c_char) -> ObjcObject {
    unsafe { objc_getClass(name) }
}

/// Register a selector by name.
///
/// # Safety
///
/// `name` must be a NUL-terminated ASCII literal.
pub unsafe fn lookup_selector(name: *const c_char) -> ObjcSel {
    unsafe { sel_registerName(name) }
}
