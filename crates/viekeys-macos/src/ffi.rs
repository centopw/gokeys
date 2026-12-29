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
pub const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
pub const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;
pub const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;
pub const K_CG_EVENT_SOURCE_USER_DATA: u32 = 42;
pub const K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT: u64 = 0x0001_0000;
pub const K_CG_EVENT_FLAG_MASK_SHIFT: u64 = 0x0002_0000;
pub const K_CG_EVENT_FLAG_MASK_CONTROL: u64 = 0x0004_0000;
pub const K_CG_EVENT_FLAG_MASK_ALTERNATE: u64 = 0x0008_0000;
pub const K_CG_EVENT_FLAG_MASK_COMMAND: u64 = 0x0010_0000;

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
    pub fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    pub fn CGPreflightPostEventAccess() -> bool;
    pub fn CGRequestPostEventAccess() -> bool;
}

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
    pub fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
    pub fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    pub static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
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
    // through `objc_msgSend` below; no symbols are called directly.
}

/// `objc_msgSend` for a `(id, SEL) -> id` message.
///
/// # Safety
///
/// `object` must be a valid Objective-C object and `selector` a selector it
/// responds to, with the underlying method taking no arguments.
pub unsafe fn msg_send_id(object: ObjcObject, selector: ObjcSel) -> ObjcObject {
    let send: extern "C" fn(ObjcObject, ObjcSel) -> ObjcObject =
        unsafe { std::mem::transmute(objc_msgSend as *const ()) };
    send(object, selector)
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
