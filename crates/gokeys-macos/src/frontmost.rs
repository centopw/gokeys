//! The frontmost application, snapshotted off the tap thread.
//!
//! `docs/01-liveness.md` §6 rule 6 forbids querying `NSWorkspace` inside the tap
//! callback. This module is called from the watchdog timer (once a second) and
//! its result is cached in shared state the callback and the daemon only read.
//!
//! The value is the bundle identifier, matching the legacy smart-switch key
//! format (`docs/03-platform-migration.md` §6.3).

use gokeys_core::AppId;

use crate::ffi;

/// The frontmost application's bundle identifier, or `None`.
pub fn frontmost_bundle_id() -> Option<String> {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let result = frontmost_inner();
        ffi::objc_autoreleasePoolPop(pool);
        result
    }
}

unsafe fn frontmost_inner() -> Option<String> {
    let workspace_class = unsafe { ffi::lookup_class(c"NSWorkspace".as_ptr()) };
    if workspace_class.is_null() {
        return None;
    }
    let workspace = unsafe {
        ffi::msg_send_id(
            workspace_class,
            ffi::lookup_selector(c"sharedWorkspace".as_ptr()),
        )
    };
    if workspace.is_null() {
        return None;
    }
    let application = unsafe {
        ffi::msg_send_id(
            workspace,
            ffi::lookup_selector(c"frontmostApplication".as_ptr()),
        )
    };
    if application.is_null() {
        return None;
    }
    let identifier = unsafe {
        ffi::msg_send_id(
            application,
            ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
        )
    };
    unsafe { crate::permission::ns_string_to_string(identifier) }
}

/// The frontmost application as an [`AppId`].
pub fn frontmost_app() -> Option<AppId> {
    frontmost_bundle_id().map(AppId::new)
}

/// Remembers which process the last key was addressed to.
///
/// The one-second poll is far too slow for the first word after a switch: by
/// the time it notices, that word is already composed on top of the previous
/// app's state. Every tap event names its own target (`kCGEventTargetUnixProcessID`),
/// so the switch is visible on the key that reveals it.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppSwitch {
    pid: i32,
}

impl AppSwitch {
    /// A detector that has seen no event yet.
    pub const fn new() -> Self {
        Self { pid: 0 }
    }

    /// The pid to record when this call reports a switch; `true` means "before
    /// you process this key, tell the processor the app changed".
    ///
    /// A pid of 0 means the field was absent from the event; it is not a
    /// switch and the previous pid stays remembered.
    pub fn observe(&mut self, pid: i32) -> bool {
        if pid == 0 || pid == self.pid {
            return false;
        }
        self.pid = pid;
        true
    }
}

/// The bundle identifier of a running process, cached per pid.
///
/// Called from the tap callback, but only on the key that reveals a switch, so
/// the cache keeps the steady state at no lookup at all: a switch happens when
/// the user moves to another window, not between two keys of one word.
pub fn bundle_id_for_pid(pid: i32) -> Option<AppId> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    /// A desktop has far fewer apps than this; passing it means pids are being
    /// reused faster than they are looked up, so the cache starts over.
    const MAX_ENTRIES: usize = 64;

    static CACHE: OnceLock<Mutex<HashMap<i32, Option<AppId>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&pid)
    {
        return hit.clone();
    }
    let resolved = bundle_id_of_process(pid).map(AppId::new);
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if cache.len() >= MAX_ENTRIES {
        cache.clear();
    }
    cache.insert(pid, resolved.clone());
    resolved
}

fn bundle_id_of_process(pid: i32) -> Option<String> {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let result = bundle_id_of_process_inner(pid);
        ffi::objc_autoreleasePoolPop(pool);
        result
    }
}

unsafe fn bundle_id_of_process_inner(pid: i32) -> Option<String> {
    let class = unsafe { ffi::lookup_class(c"NSRunningApplication".as_ptr()) };
    if class.is_null() {
        return None;
    }
    let application = unsafe {
        ffi::msg_send_id_int(
            class,
            ffi::lookup_selector(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            pid,
        )
    };
    if application.is_null() {
        return None;
    }
    let identifier = unsafe {
        ffi::msg_send_id(
            application,
            ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
        )
    };
    unsafe { crate::permission::ns_string_to_string(identifier) }
}

/// The display name of a running process, for the UI.
///
/// `localizedName` is what the menu shows ("SecurityAgent", "Terminal"); a
/// helper without a bundle identifier still has one.
pub fn app_name_for_pid(pid: i32) -> Option<String> {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let name = app_name_inner(pid);
        ffi::objc_autoreleasePoolPop(pool);
        name
    }
}

unsafe fn app_name_inner(pid: i32) -> Option<String> {
    let class = unsafe { ffi::lookup_class(c"NSRunningApplication".as_ptr()) };
    if class.is_null() {
        return None;
    }
    let application = unsafe {
        ffi::msg_send_id_int(
            class,
            ffi::lookup_selector(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            pid,
        )
    };
    if application.is_null() {
        return None;
    }
    let name =
        unsafe { ffi::msg_send_id(application, ffi::lookup_selector(c"localizedName".as_ptr())) };
    unsafe { crate::permission::ns_string_to_string(name) }
}

/// True when an input-source language tag is English (`en`, `en-US`, `en_US`).
///
/// The legacy `vOtherLanguage` mode compares the same way
/// (`[currentLanguage isLike:@"en"]`, `OpenKey.mm:704`).
pub fn is_english_language(tag: &str) -> bool {
    tag == "en"
        || tag.strip_prefix("en-").is_some_and(|rest| !rest.is_empty())
        || tag.strip_prefix("en_").is_some_and(|rest| !rest.is_empty())
}

/// The decision [`input_source_may_compose`] makes, without the Text Input
/// Sources calls, so the policy is testable.
///
/// `is_keyboard_layout` is `Some(true)` for a keyboard layout, `Some(false)`
/// for an input method and `None` when the type could not be read. Both of the
/// last two leave the language tag to decide, as it always did.
pub fn may_compose_from(
    is_keyboard_layout: Option<bool>,
    ascii_capable: Option<bool>,
) -> Option<bool> {
    match is_keyboard_layout {
        // A layout that can type ASCII types the letters Vietnamese is spelled
        // with, whatever its language: German, French and US International are
        // not `en`, and OpenKey stopped composing on them (XK#16).
        Some(true) => Some(ascii_capable.unwrap_or(false)),
        // An input method is its own thing, and the language tag decides, as it
        // always did: Apple's Vietnamese and a Japanese IME in kana mode pause,
        // and a Romaji IME (`en`), which people type Latin text with, composes.
        Some(false) | None => None,
    }
}

/// May Vietnamese compose with the input source the person is typing in?
///
/// `None` when the source's type cannot be read, so the caller keeps the legacy
/// language-tag answer.
pub fn input_source_may_compose() -> Option<bool> {
    unsafe {
        let source = ffi::TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return None;
        }
        let kind = ffi::TISGetInputSourceProperty(source, ffi::kTISPropertyInputSourceType);
        let layout = if kind.is_null() {
            None
        } else {
            Some(ffi::CFEqual(kind, ffi::kTISTypeKeyboardLayout) != 0)
        };
        let ascii = if layout == Some(true) {
            let value =
                ffi::TISGetInputSourceProperty(source, ffi::kTISPropertyInputSourceIsASCIICapable);
            if value.is_null() || ffi::CFGetTypeID(value) != ffi::CFBooleanGetTypeID() {
                None
            } else {
                Some(ffi::CFBooleanGetValue(value))
            }
        } else {
            None
        };
        ffi::CFRelease(source);
        may_compose_from(layout, ascii)
    }
}

/// The first language tag of the current keyboard input source, if any.
///
/// Expensive (Text Services and a copy): called from the watchdog tick, never
/// from the callback.
pub fn input_source_language() -> Option<String> {
    unsafe {
        let source = ffi::TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return None;
        }
        let languages =
            ffi::TISGetInputSourceProperty(source, ffi::kTISPropertyInputSourceLanguages);
        let mut language = None;
        if !languages.is_null() && ffi::CFArrayGetCount(languages) > 0 {
            let first = ffi::CFArrayGetValueAtIndex(languages, 0);
            language = crate::permission::ns_string_to_string(first.cast_mut());
        }
        ffi::CFRelease(source);
        language
    }
}

/// The current keyboard layout's `kTISPropertyUnicodeKeyLayoutData` bytes.
///
/// A copy, on purpose: the tap thread owns the bytes it translates with, so a
/// layout change on the main thread can never release memory under a key that
/// is being processed. Main thread only — Text Input Sources is not thread safe
/// (`TextInputSources.h`: a UI application must call it on the main thread).
pub fn keyboard_layout_data() -> Option<Vec<u8>> {
    unsafe {
        let source = ffi::TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let data = ffi::TISGetInputSourceProperty(source, ffi::kTISPropertyUnicodeKeyLayoutData);
        let bytes = if data.is_null() {
            None
        } else {
            let ptr = ffi::CFDataGetBytePtr(data);
            let len = usize::try_from(ffi::CFDataGetLength(data)).unwrap_or(0);
            if ptr.is_null() || len == 0 {
                None
            } else {
                Some(std::slice::from_raw_parts(ptr, len).to_vec())
            }
        };
        ffi::CFRelease(source);
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frontmost_app_has_an_identifier_when_there_is_one() {
        // On a headless CI runner this is `None`; in a session it is a bundle
        // id. Either answer is legitimate, but a present answer must be a
        // non-empty bundle id, never a pointer dump or an empty string.
        if let Some(app) = frontmost_app() {
            let id = app.as_str();
            assert!(!id.trim().is_empty());
            assert!(id.contains('.'), "bundle ids contain a dot: {id}");
        }
    }

    /// A6: German, French and US International are keyboard layouts that type
    /// ASCII, so Vietnamese composes on them; an input method leaves the
    /// language tag to decide (Apple's Vietnamese pauses, a Romaji IME on `en`
    /// composes).
    #[test]
    fn every_ascii_layout_may_compose_and_no_input_method_does() {
        assert_eq!(may_compose_from(Some(true), Some(true)), Some(true));
        assert_eq!(may_compose_from(Some(true), Some(false)), Some(false));
        // An input method is left to the language tag: a Romaji IME (`en`)
        // composes, Apple's Vietnamese (`vi`) does not.
        assert_eq!(may_compose_from(Some(false), None), None);
        // The type could not be read: the language tag decides, as before.
        assert_eq!(may_compose_from(None, None), None);
    }

    #[test]
    fn an_english_language_tag_is_recognised() {
        assert!(is_english_language("en"));
        assert!(is_english_language("en-US"));
        assert!(is_english_language("en_GB"));
        assert!(!is_english_language("vi"));
        assert!(!is_english_language("enx"));
        assert!(!is_english_language("fr-FR"));
        assert!(!is_english_language(""));
    }

    #[test]
    fn a_repeated_pid_is_not_a_switch() {
        let mut detector = AppSwitch::new();
        assert!(detector.observe(100));
        assert!(!detector.observe(100));
        assert!(detector.observe(200));
        assert!(!detector.observe(200));
        // A missing field (0) is not a switch and keeps the remembered pid.
        assert!(!detector.observe(0));
        assert!(!detector.observe(200));
        assert_eq!(detector.pid, 200);
    }
}
