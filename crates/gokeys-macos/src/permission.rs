//! Permission preflight: Accessibility, event posting, Input Monitoring, the
//! stale-grant state, and the two recovery actions (deep link, reset).
//!
//! `docs/01-liveness.md` §4.1/§4.7 and §6 rule 5: a missing grant must be a
//! visible, actionable state with the grant named, never a silent `stderr` line
//! or an `exit()`. On macOS 26 a granted entry can also stop matching the app:
//! TCC keys the entry on the code signature, so after an update or a move the
//! System Settings switch stays ON while `AXIsProcessTrusted()` returns false.
//! That is [`Permission::StaleEntry`], detected by recording a fingerprint of
//! the binary the grant was last observed on (reading the TCC database itself
//! needs Full Disk Access, which a keyboard app must not require).
//!
//! What the OS needs from a human: System Settings → Privacy & Security →
//! Accessibility (event tap) and Input Monitoring (listen-only keyboards). This
//! module opens both panes and runs the `tccutil reset` path for stale entries.

use std::ffi::CString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use gokeys_platform::permission::{decide, Grant, Signals};
use gokeys_platform::{Degraded, Health, Permission, SecureInput};

use crate::ffi;

/// Bundle identifier used when the process is not inside an app bundle.
const FALLBACK_BUNDLE_ID: &str = "com.centopw.gokeys";

/// The Secure Input state right now, with the holding app when the OS names it.
///
/// While another process holds Secure Input (a password prompt, `security` in
/// Terminal, a lock screen field) macOS stops delivering key events to every
/// tap: typing appears broken and nothing is wrong with us. This is asked on
/// the watchdog tick and never per key — the call reaches the window server.
///
/// Returns `None` when Secure Input is not held. It clears by itself when the
/// holder releases it; there is nothing to repair and nothing to retry.
pub fn secure_input() -> Option<SecureInput> {
    let active = unsafe { ffi::IsSecureEventInputEnabled() };
    if !active {
        return None;
    }
    let mut owner = SecureInput {
        pid: secure_input_pid(),
        ..SecureInput::default()
    };
    if let Some(pid) = owner.pid {
        owner.app = crate::frontmost::bundle_id_for_pid(pid);
        owner.name = crate::frontmost::app_name_for_pid(pid);
    }
    Some(owner)
}

/// The pid holding Secure Input, from `kCGSSessionSecureInputPID`.
///
/// The key is looked up in the current session dictionary; its value is a
/// 32-bit pid. `None` when the dictionary or the key is unavailable (a locked
/// session, a sandboxed helper), which is why the health state carries it as an
/// option instead of requiring it.
fn secure_input_pid() -> Option<i32> {
    // `kCGSSessionSecureInputPID` is a C string key, not a CFString constant.
    let key = CString::new("kCGSSessionSecureInputPID").ok()?;
    unsafe {
        let dictionary = ffi::CGSessionCopyCurrentDictionary();
        if dictionary.is_null() {
            return None;
        }
        let string = ffi::CFStringCreateWithCString(
            std::ptr::null_mut(),
            key.as_ptr(),
            ffi::K_CF_STRING_ENCODING_UTF8,
        );
        if string.is_null() {
            ffi::CFRelease(dictionary);
            return None;
        }
        let value = ffi::CFDictionaryGetValue(dictionary, string);
        ffi::CFRelease(string);
        if value.is_null() {
            ffi::CFRelease(dictionary);
            return None;
        }
        let mut pid: i32 = 0;
        // `kCFNumberSInt32Type` is 3 in CFNumber (CFNumber.h).
        let read = ffi::CFNumberGetValue(value, 3, (&mut pid as *mut i32).cast());
        ffi::CFRelease(dictionary);
        (read && pid > 0).then_some(pid)
    }
}

/// Whether this session is the one on the console: `kCGSSessionOnConsoleKey`.
///
/// Fast user switching leaves the other user's processes alive with their taps
/// still installed; macOS then delivers nothing to them. `Some(false)` is the
/// only honest answer to "is this session in front", and it is what keeps a
/// paused session from re-enabling its tap and reporting healthy
/// (`docs/01-liveness.md` §6 rule 4). `None` when the session dictionary or the
/// key is unavailable (a locked session gives neither): unknown is treated as
/// "assume yes" by the caller, because refusing to capture on a missing
/// dictionary would break every login.
pub fn session_on_console() -> Option<bool> {
    session_boolean_or_absent("kCGSSessionOnConsoleKey", None)
}

/// Whether the screen is locked right now (`kCGSSessionScreenIsLocked`).
///
/// Apple documents the key as present only while the screen **is** locked: on
/// this Mac an unlocked session has the dictionary with no such key at all.
/// So a present dictionary with the key absent means "unlocked"
/// (`Some(false)`), and `None` only when there is no dictionary or the value is
/// not a Boolean — otherwise a missed unlock notification could never be
/// repaired by a tick (`docs/01-liveness.md` §6 rule 4).
pub fn screen_locked() -> Option<bool> {
    session_boolean_or_absent("kCGSSessionScreenIsLocked", Some(false))
}

/// Whether the display is asleep, asked of the window server.
///
/// `None` when the OS will not answer (no main display). Used for the display's
/// own sleep, which does not suspend the process: no clock gap can reveal it.
pub fn display_asleep() -> Option<bool> {
    unsafe {
        let display = ffi::CGMainDisplayID();
        if display == 0 {
            return None;
        }
        Some(ffi::CGDisplayIsAsleep(display))
    }
}

/// One boolean out of the current session dictionary.
///
/// The dictionary's values are `CFBoolean`; anything else (or a missing key) is
/// `None`, so a changed OS answer cannot be read as `false`.
fn session_boolean_or_absent(key: &str, absent: Option<bool>) -> Option<bool> {
    unsafe {
        let dictionary = ffi::CGSessionCopyCurrentDictionary();
        if dictionary.is_null() {
            return None;
        }
        let Ok(key) = CString::new(key) else {
            ffi::CFRelease(dictionary);
            return None;
        };
        let string = ffi::CFStringCreateWithCString(
            std::ptr::null_mut(),
            key.as_ptr(),
            ffi::K_CF_STRING_ENCODING_UTF8,
        );
        if string.is_null() {
            ffi::CFRelease(dictionary);
            return None;
        }
        let value = ffi::CFDictionaryGetValue(dictionary, string);
        ffi::CFRelease(string);
        let answer = if value.is_null() {
            absent
        } else if ffi::CFGetTypeID(value) == ffi::CFBooleanGetTypeID() {
            Some(ffi::CFBooleanGetValue(value))
        } else {
            None
        };
        ffi::CFRelease(dictionary);
        answer
    }
}

/// The health a Secure Input observation implies.
///
/// `Some(Degraded(SecureInput(..)))` while it is held, `None` once released, so
/// the state machine is testable without asking the OS to lock the keyboard.
pub fn secure_input_health(active: bool, owner: Option<SecureInput>) -> Option<Health> {
    active.then(|| Health::Degraded(Degraded::SecureInput(owner.unwrap_or_default())))
}

/// A System Settings pane the user must open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPane {
    /// Accessibility: control of other applications, event taps.
    Accessibility,
    /// Input Monitoring: listen-only keyboard access.
    InputMonitoring,
}

impl SettingsPane {
    /// The `x-apple.systempreferences` deep link for this pane.
    pub fn url(self) -> &'static str {
        match self {
            SettingsPane::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
            SettingsPane::InputMonitoring => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            }
        }
    }
}

/// The macOS permission probe and its small state file.
///
/// The state file remembers which binary fingerprint every grant was last
/// usable on. It is the only thing that distinguishes "you never granted this"
/// from "you granted this and the entry no longer matches this build".
#[derive(Debug)]
pub struct MacPermission {
    state_dir: PathBuf,
    fingerprint: String,
    remembered: Option<Grant>,
    granted_this_run: bool,
}

impl MacPermission {
    /// A probe that stores its state in the default per-user directory.
    pub fn new() -> Self {
        Self::with_state_dir(default_state_dir())
    }

    /// A probe with an explicit state directory, for tests.
    pub fn with_state_dir(state_dir: PathBuf) -> Self {
        let mut probe = Self {
            state_dir,
            fingerprint: String::new(),
            remembered: None,
            granted_this_run: false,
        };
        probe.fingerprint = executable_fingerprint();
        probe.remembered = probe.load_grant().map(|fingerprint| Grant { fingerprint });
        probe
    }

    /// The current permission state, without prompting.
    pub fn probe(&mut self) -> Permission {
        let signals = self.signals();
        let permission = decide(&signals);
        if permission == Permission::Granted {
            self.granted_this_run = true;
            if signals.prior_grant.as_ref().map(|grant| &grant.fingerprint)
                != Some(&self.fingerprint)
            {
                self.remembered = Some(Grant {
                    fingerprint: self.fingerprint.clone(),
                });
                self.store_grant(&self.fingerprint);
            }
        }
        permission
    }

    /// Ask the OS for every grant, showing its prompts, then probe again.
    ///
    /// The accessibility prompt is the documented `AXIsProcessTrustedWithOptions`
    /// route; Input Monitoring is requested through IOHID; posting events is
    /// requested through Core Graphics. None of these terminate the process.
    pub fn request(&mut self) -> Permission {
        self.request_os();
        self.probe()
    }

    /// Open the System Settings pane that grants `pane`.
    pub fn open_settings(&self, pane: SettingsPane) -> Result<(), String> {
        open_url(pane.url())
    }

    /// Forget every grant for this bundle and delete the remembered fingerprint.
    ///
    /// This is the stale-entry recovery: `tccutil reset` removes the entry that
    /// no longer matches, so the next request can create a fresh one. The caller
    /// should follow it with [`MacPermission::request`].
    pub fn reset(&mut self) -> Result<(), String> {
        let bundle = bundle_id();
        let mut last_error = None;
        for service in ["Accessibility", "ListenEvent", "PostEvent"] {
            match Command::new("/usr/bin/tccutil")
                .args(["reset", service, &bundle])
                .output()
            {
                Ok(output) if output.status.success() => {}
                Ok(output) => {
                    last_error = Some(format!(
                        "tccutil reset {service} failed: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                }
                Err(error) => {
                    last_error = Some(format!("cannot run tccutil: {error}"));
                }
            }
        }
        self.remembered = None;
        self.granted_this_run = false;
        let path = self.state_path();
        if let Err(error) = fs::remove_file(&path) {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(format!("cannot remove {path:?}: {error}"));
            }
        }
        match last_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The raw observations, for logging and for the status snapshot.
    pub fn signals(&self) -> Signals {
        Signals {
            accessibility: accessibility_trusted(),
            post_events: post_event_access(),
            input_monitoring: input_monitoring(),
            prior_grant: self.remembered.clone(),
            current_fingerprint: self.fingerprint.clone(),
            was_granted_this_run: self.granted_this_run,
        }
    }

    /// Fingerprint of the running binary.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// True when the tap and the injector can both work right now.
    pub fn usable(&self) -> bool {
        let signals = self.signals();
        signals.all_present()
    }

    fn request_os(&self) {
        unsafe {
            let keys = [ffi::kAXTrustedCheckOptionPrompt];
            let values = [ffi::kCFBooleanTrue];
            let dictionary = ffi::CFDictionaryCreate(
                std::ptr::null_mut(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                std::ptr::addr_of!(ffi::kCFTypeDictionaryKeyCallBacks).cast(),
                std::ptr::addr_of!(ffi::kCFTypeDictionaryValueCallBacks).cast(),
            );
            if !dictionary.is_null() {
                let _ = ffi::AXIsProcessTrustedWithOptions(dictionary);
                ffi::CFRelease(dictionary);
            }
            let _ = ffi::IOHIDRequestAccess(ffi::K_IOHID_REQUEST_TYPE_LISTEN_EVENT);
            let _ = ffi::CGRequestPostEventAccess();
        }
    }

    fn state_path(&self) -> PathBuf {
        self.state_dir.join("grant-fingerprint")
    }

    fn load_grant(&self) -> Option<String> {
        let text = fs::read_to_string(self.state_path()).ok()?;
        let first = text.lines().next()?;
        let fingerprint = first.trim();
        if fingerprint.is_empty() {
            None
        } else {
            Some(fingerprint.to_owned())
        }
    }

    fn store_grant(&self, fingerprint: &str) -> Option<()> {
        if fs::create_dir_all(&self.state_dir).is_err() {
            return None;
        }
        // Write the new value before removing the old file's contents: a torn
        // read must not look like a grant for some other build.
        fs::write(self.state_path(), format!("{fingerprint}\n")).ok()
    }
}

impl Default for MacPermission {
    fn default() -> Self {
        Self::new()
    }
}

/// `$GOKEYS_STATE_DIR`, else `~/Library/Application Support/gokeys`.
pub fn default_state_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GOKEYS_STATE_DIR") {
        return PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join("Library/Application Support/gokeys")
}

/// Whether the process may drive other applications and install an event tap.
pub fn accessibility_trusted() -> bool {
    unsafe { ffi::AXIsProcessTrusted() }
}

/// Whether the process may post synthetic input events.
pub fn post_event_access() -> bool {
    unsafe { ffi::CGPreflightPostEventAccess() }
}

/// Input Monitoring (`kTCCServiceListenEvent`).
///
/// Uses `IOHIDCheckAccess`, which reports the listen-event grant directly; a
/// keyboard tap needs it to read keys the user typed in other applications.
pub fn input_monitoring() -> bool {
    unsafe {
        ffi::IOHIDCheckAccess(ffi::K_IOHID_REQUEST_TYPE_LISTEN_EVENT)
            == ffi::K_IOHID_ACCESS_TYPE_GRANTED
    }
}

/// The bundle identifier TCC keys the entry on.
pub fn bundle_id() -> String {
    if let Some(bundle) = bundle_id_from_os() {
        return bundle;
    }
    FALLBACK_BUNDLE_ID.to_owned()
}

fn bundle_id_from_os() -> Option<String> {
    unsafe {
        let pool = ffi::objc_autoreleasePoolPush();
        let result = (|| {
            let bundle_class = ffi::lookup_class(c"NSBundle".as_ptr());
            if bundle_class.is_null() {
                return None;
            }
            let main_bundle =
                ffi::msg_send_id(bundle_class, ffi::lookup_selector(c"mainBundle".as_ptr()));
            if main_bundle.is_null() {
                return None;
            }
            let identifier = ffi::msg_send_id(
                main_bundle,
                ffi::lookup_selector(c"bundleIdentifier".as_ptr()),
            );
            ns_string_to_string(identifier)
        })();
        ffi::objc_autoreleasePoolPop(pool);
        result
    }
}

/// Copy an `NSString` into a Rust `String`; null becomes `None`.
///
/// # Safety
///
/// `object` must be a valid `NSString` or null.
pub(crate) unsafe fn ns_string_to_string(object: ffi::ObjcObject) -> Option<String> {
    if object.is_null() {
        return None;
    }
    let utf8 = ffi::msg_send_id(object, ffi::lookup_selector(c"UTF8String".as_ptr()));
    if utf8.is_null() {
        return None;
    }
    let bytes = unsafe { std::ffi::CStr::from_ptr(utf8.cast()) };
    Some(bytes.to_string_lossy().into_owned())
}

/// Open a URL with the Launch Services default handler.
pub fn open_url(url: &str) -> Result<(), String> {
    let c_url = CString::new(url).map_err(|error| error.to_string())?;
    unsafe {
        let string = ffi::CFStringCreateWithCString(
            std::ptr::null_mut(),
            c_url.as_ptr(),
            ffi::K_CF_STRING_ENCODING_UTF8,
        );
        if string.is_null() {
            return Err("cannot create the settings URL".to_owned());
        }
        let url_ref =
            ffi::CFURLCreateWithString(std::ptr::null_mut(), string, std::ptr::null_mut());
        ffi::CFRelease(string);
        if url_ref.is_null() {
            return Err("cannot create the settings URL".to_owned());
        }
        let status = ffi::LSOpenCFURLRef(url_ref, std::ptr::null_mut());
        ffi::CFRelease(url_ref);
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "Launch Services refused the URL (OSStatus {status})"
            ))
        }
    }
}

/// A stable, cheap fingerprint of the running executable.
///
/// FNV-1a over the file contents: TCC keys on the code signature, and any
/// re-sign or rebuild changes these bytes. Hashing once at startup (~a few MB)
/// is affordable; hashing per probe would not be.
pub fn executable_fingerprint() -> String {
    static FINGERPRINT: OnceLock<String> = OnceLock::new();
    FINGERPRINT
        .get_or_init(|| fingerprint_of(&std::env::current_exe().unwrap_or_default()))
        .clone()
}

fn fingerprint_of(path: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Ok(mut file) = fs::File::open(path) {
        let mut buffer = [0u8; 64 * 1024];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    for byte in &buffer[..read] {
                        hash ^= u64::from(*byte);
                        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                    }
                }
                Err(_) => break,
            }
        }
    }
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_state_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gokeys-macos-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Secure Input is another app owning the keyboard, temporarily: the state
    /// must say so, name the holder, and clear without any action from us.
    #[test]
    fn secure_input_is_reported_and_clears() {
        use gokeys_core::AppId;
        use gokeys_platform::{Degraded, Health, SecureInput};

        let owner = SecureInput {
            pid: Some(4_242),
            app: Some(AppId::new("com.apple.SecurityAgent")),
            name: Some("SecurityAgent".to_owned()),
        };

        // Held: degraded, naming the app, so the menu and the window can say
        // which one has the keyboard instead of "typing is broken".
        assert_eq!(
            secure_input_health(true, Some(owner.clone())),
            Some(Health::Degraded(Degraded::SecureInput(owner.clone())))
        );
        assert_eq!(owner.label().as_deref(), Some("SecurityAgent"));

        // The transport carries the whole state through its shared snapshot.
        let shared = crate::shared::Shared::new();
        shared.set_health(Health::Degraded(Degraded::SecureInput(owner.clone())));
        assert_eq!(
            shared.health(),
            Health::Degraded(Degraded::SecureInput(owner.clone()))
        );

        // A holder the session dictionary does not name is still reported.
        let unnamed = secure_input_health(true, None).expect("held, so degraded");
        assert_eq!(
            unnamed,
            Health::Degraded(Degraded::SecureInput(SecureInput::default()))
        );

        // Released: nothing held, nothing to repair, health is ordinary again.
        assert_eq!(secure_input_health(false, None), None);
        shared.set_health(Health::Healthy);
        assert_eq!(shared.health(), Health::Healthy);

        // The real probe is exercised here too, so a broken session-dictionary
        // lookup fails a test instead of crashing the daemon's watchdog tick on
        // someone's desk: the reported state always follows the observation.
        let observed = secure_input();
        assert_eq!(
            secure_input_health(observed.is_some(), observed.clone()).is_some(),
            observed.is_some()
        );
    }

    #[test]
    fn the_fingerprint_is_stable_within_a_process() {
        let first = executable_fingerprint();
        let second = executable_fingerprint();
        assert_eq!(first, second);
        assert!(!first.is_empty());
    }

    #[test]
    fn a_recorded_grant_survives_a_restart() {
        let dir = temp_state_dir("grant");
        let probe = MacPermission::with_state_dir(dir.clone());
        assert_eq!(probe.remembered, None);
        probe.store_grant("build-a").expect("grant is written");

        let reopened = MacPermission::with_state_dir(dir.clone());
        assert_eq!(
            reopened.remembered,
            Some(Grant {
                fingerprint: "build-a".to_owned()
            })
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_grant_for_another_build_is_stale() {
        let dir = temp_state_dir("stale");
        let mut probe = MacPermission::with_state_dir(dir.clone());
        probe.remembered = Some(Grant {
            fingerprint: "other-build".to_owned(),
        });
        let mut signals = probe.signals();
        signals.accessibility = false;
        signals.post_events = false;
        signals.input_monitoring = false;
        assert_eq!(
            gokeys_platform::permission::decide(&signals),
            Permission::StaleEntry
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_panes_have_distinct_deep_links() {
        assert_ne!(
            SettingsPane::Accessibility.url(),
            SettingsPane::InputMonitoring.url()
        );
        assert!(SettingsPane::Accessibility
            .url()
            .contains("Privacy_Accessibility"));
        assert!(SettingsPane::InputMonitoring
            .url()
            .contains("Privacy_ListenEvent"));
    }

    #[test]
    fn the_bundle_id_is_not_empty() {
        assert!(!bundle_id().trim().is_empty());
    }
    /// Live-only: the session dictionary belongs to the OS, not a fake.
    ///
    /// Ignored in the gate because the answer depends on who is logged in and
    /// whether that session is on the console. What it proves is that the
    /// `CFBoolean` signature is right — a wrong one aborts the process here
    /// rather than on a user's wake. Run:
    /// `cargo test -p gokeys-macos --lib the_session_dictionary -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_session_dictionary_answers_on_this_mac() {
        // On an unlocked Mac this must be `Some(false)` even though the key is
        // absent: the dictionary is there, the lock key is not, and that means
        // unlocked (#166 item 1). A `None` here would make a missed unlock
        // unrecoverable.
        let locked = screen_locked();
        println!(
            "kCGSSessionOnConsoleKey -> {:?}, kCGSSessionScreenIsLocked -> {locked:?}, display asleep -> {:?}",
            session_on_console(),
            display_asleep()
        );
        assert!(
            locked.is_some(),
            "an absent lock key in a present dictionary means unlocked, not unknown"
        );
    }
}
