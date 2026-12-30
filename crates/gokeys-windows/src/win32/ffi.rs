//! The Win32 calls this transport makes, declared by hand.
//!
//! Why no bindings crate: the surface is about twenty functions and a dozen
//! structs, it is stable C ABI, and the declarations compile on every host so
//! `cargo clippy` on macOS still checks them. The safe wrappers live in
//! [`crate::win32::hook`] and [`crate::win32::inject`], and none of this module
//! is reachable off Windows.
//!
//! Struct layouts are the documented ones; a wrong `INPUT` size would make
//! `SendInput` fail with `ERROR_INVALID_PARAMETER` rather than type-check, which
//! is why `MOUSEINPUT` is declared too (the union's size is set by its largest
//! member, not by the keyboard branch this crate uses).

// The names are the C ones on purpose: a reader looking up `KBDLLHOOKSTRUCT`
// in MSDN must find the same identifier here.
#![allow(
    non_snake_case,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::upper_case_acronyms
)]

use std::ffi::c_void;

/// `HANDLE`.
pub type HANDLE = *mut c_void;
/// `HWND`.
pub type HWND = *mut c_void;
/// `HHOOK`.
pub type HHOOK = *mut c_void;
/// `HINSTANCE`.
pub type HINSTANCE = *mut c_void;
/// `HMODULE`.
pub type HMODULE = *mut c_void;
/// `LRESULT`.
pub type LRESULT = isize;
/// `WPARAM`.
pub type WPARAM = usize;
/// `LPARAM`.
pub type LPARAM = isize;
/// `BOOL`.
pub type BOOL = i32;
/// `DWORD`.
pub type DWORD = u32;

/// `POINT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct POINT {
    /// X coordinate.
    pub x: i32,
    /// Y coordinate.
    pub y: i32,
}

/// `MSG`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MSG {
    /// Window handle, `NULL` for thread messages.
    pub hwnd: HWND,
    /// Message id.
    pub message: u32,
    /// `wParam`.
    pub wParam: WPARAM,
    /// `lParam`.
    pub lParam: LPARAM,
    /// Post time.
    pub time: u32,
    /// Cursor position.
    pub pt: POINT,
}

impl Default for MSG {
    fn default() -> Self {
        Self {
            hwnd: std::ptr::null_mut(),
            message: 0,
            wParam: 0,
            lParam: 0,
            time: 0,
            pt: POINT::default(),
        }
    }
}

/// `KBDLLHOOKSTRUCT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct KBDLLHOOKSTRUCT {
    /// `VK_*` code.
    pub vkCode: u32,
    /// Scan code.
    pub scanCode: u32,
    /// `LLKHF_*` flags.
    pub flags: u32,
    /// Message time.
    pub time: u32,
    /// `dwExtraInfo`: this transport's own marker on its injected events.
    pub dwExtraInfo: usize,
}

/// `MOUSEINPUT`, declared so the `INPUT` union has the right size.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct MOUSEINPUT {
    /// X movement.
    pub dx: i32,
    /// Y movement.
    pub dy: i32,
    /// Wheel data.
    pub mouseData: u32,
    /// `MOUSEEVENTF_*` flags.
    pub dwFlags: u32,
    /// Message time.
    pub time: u32,
    /// `dwExtraInfo`.
    pub dwExtraInfo: usize,
}

/// `KEYBDINPUT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct KEYBDINPUT {
    /// `VK_*` code, or a UTF-16 code unit with `KEYEVENTF_UNICODE`.
    pub wVk: u16,
    /// Scan code, or the code unit with `KEYEVENTF_UNICODE`.
    pub wScan: u16,
    /// `KEYEVENTF_*` flags.
    pub dwFlags: u32,
    /// Message time.
    pub time: u32,
    /// `dwExtraInfo`, where the transport puts its marker.
    pub dwExtraInfo: usize,
}

/// `HARDWAREINPUT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HARDWAREINPUT {
    /// Hardware message.
    pub uMsg: u32,
    /// Low parameter.
    pub wParamL: u16,
    /// High parameter.
    pub wParamH: u16,
}

/// The `INPUT` union.
#[repr(C)]
#[derive(Clone, Copy)]
pub union INPUT_0 {
    /// Mouse event.
    pub mi: MOUSEINPUT,
    /// Keyboard event.
    pub ki: KEYBDINPUT,
    /// Hardware event.
    pub hi: HARDWAREINPUT,
}

/// `INPUT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct INPUT {
    /// `INPUT_KEYBOARD` for the events this crate sends.
    pub r#type: u32,
    /// The event itself.
    pub Anonymous: INPUT_0,
}

/// `TOKEN_ELEVATION`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TOKEN_ELEVATION {
    /// Non-zero when the token is elevated.
    pub TokenIsElevated: u32,
}

/// `HOOKPROC`.
pub type HOOKPROC =
    Option<unsafe extern "system" fn(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT>;

// Hook kinds and message ids.
/// `WH_KEYBOARD_LL`.
pub const WH_KEYBOARD_LL: i32 = 13;
/// `HC_ACTION`: the hook code that carries a real event.
pub const HC_ACTION: i32 = 0;
/// `WM_KEYDOWN`.
pub const WM_KEYDOWN: usize = 0x0100;
/// `WM_KEYUP`.
pub const WM_KEYUP: usize = 0x0101;
/// `WM_SYSKEYDOWN`.
pub const WM_SYSKEYDOWN: usize = 0x0104;
/// `WM_SYSKEYUP`.
pub const WM_SYSKEYUP: usize = 0x0105;
/// `WM_TIMER`.
pub const WM_TIMER: u32 = 0x0113;
/// `WM_QUIT`.
pub const WM_QUIT: u32 = 0x0012;

// `KBDLLHOOKSTRUCT::flags`.
/// `LLKHF_EXTENDED`.
pub const LLKHF_EXTENDED: u32 = 0x01;
/// `LLKHF_INJECTED`: the event came from `SendInput`, not a keyboard.
pub const LLKHF_INJECTED: u32 = 0x10;

// `INPUT` and `KEYBDINPUT`.
/// `INPUT_KEYBOARD`.
pub const INPUT_KEYBOARD: u32 = 1;
/// `KEYEVENTF_EXTENDEDKEY`.
pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
/// `KEYEVENTF_KEYUP`.
pub const KEYEVENTF_KEYUP: u32 = 0x0002;
/// `KEYEVENTF_UNICODE`.
pub const KEYEVENTF_UNICODE: u32 = 0x0004;

// Virtual keys the transport itself presses.
/// `VK_F24`, the liveness probe.
pub const VK_F24: u32 = 0x87;

// Token access.
/// `PROCESS_QUERY_LIMITED_INFORMATION`.
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
/// `TOKEN_QUERY`.
pub const TOKEN_QUERY: u32 = 0x0008;
/// `TokenElevation`.
pub const TOKEN_ELEVATION_CLASS: i32 = 20;

#[cfg_attr(windows, link(name = "user32"))]
#[cfg_attr(windows, link(name = "advapi32"))]
extern "system" {
    /// `SetWindowsHookExW`.
    pub fn SetWindowsHookExW(
        idhook: i32,
        lpfn: HOOKPROC,
        hmod: HINSTANCE,
        dwthreadid: u32,
    ) -> HHOOK;

    /// `CallNextHookEx`.
    pub fn CallNextHookEx(hhk: HHOOK, ncode: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT;

    /// `UnhookWindowsHookEx`.
    pub fn UnhookWindowsHookEx(hhk: HHOOK) -> BOOL;

    /// `GetMessageW`.
    pub fn GetMessageW(lpmsg: *mut MSG, hwnd: HWND, wmsgfiltermin: u32, wmsgfiltermax: u32)
        -> BOOL;

    /// `PostThreadMessageW`.
    pub fn PostThreadMessageW(idthread: u32, msg: u32, wparam: WPARAM, lparam: LPARAM) -> BOOL;

    /// `PostQuitMessage`.
    pub fn PostQuitMessage(nexitcode: i32);

    /// `SetTimer`: a `NULL` window handle posts `WM_TIMER` to the thread queue.
    pub fn SetTimer(hwnd: HWND, nidevent: usize, uelapse: u32, lptimerfunc: *const c_void)
        -> usize;

    /// `KillTimer`.
    pub fn KillTimer(hwnd: HWND, uidevent: usize) -> BOOL;

    /// `GetKeyState`.
    pub fn GetKeyState(vkey: i32) -> i16;

    /// `GetForegroundWindow`.
    pub fn GetForegroundWindow() -> HWND;

    /// `GetWindowThreadProcessId`.
    pub fn GetWindowThreadProcessId(hwnd: HWND, lpdwprocessid: *mut u32) -> u32;

    /// `SendInput`.
    pub fn SendInput(cinputs: u32, pinputs: *const INPUT, cbsize: i32) -> u32;

    /// `GetTickCount64`: monotonic milliseconds, the heartbeat's clock.
    pub fn GetTickCount64() -> u64;

    /// `GetLastError`: the failure code of the call that just returned.
    pub fn GetLastError() -> u32;

    /// `GetCurrentThreadId`.
    pub fn GetCurrentThreadId() -> u32;

    /// `GetModuleHandleW`.
    pub fn GetModuleHandleW(lpmodulename: *const u16) -> HMODULE;

    /// `OpenProcess`.
    pub fn OpenProcess(dwdesiredaccess: u32, binherithandle: BOOL, dwprocessid: u32) -> HANDLE;

    /// `CloseHandle`.
    pub fn CloseHandle(hobject: HANDLE) -> BOOL;

    /// `GetCurrentProcess`.
    pub fn GetCurrentProcess() -> HANDLE;

    /// `OpenProcessToken`.
    pub fn OpenProcessToken(
        processhandle: HANDLE,
        desiredaccess: u32,
        tokenhandle: *mut HANDLE,
    ) -> BOOL;

    /// `GetTokenInformation`.
    pub fn GetTokenInformation(
        tokenhandle: HANDLE,
        tokeninformationclass: i32,
        tokeninformation: *mut c_void,
        tokeninformationlength: u32,
        returnlength: *mut u32,
    ) -> BOOL;

    /// `QueryFullProcessImageNameW`.
    pub fn QueryFullProcessImageNameW(
        hprocess: HANDLE,
        dwflags: u32,
        lpexename: *mut u16,
        lpdwsize: *mut u32,
    ) -> BOOL;
}
