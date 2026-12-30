//! The libc calls and kernel ioctls this transport uses, declared by hand.
//!
//! Why no bindings crate: a dozen libc functions, five structs and a handful of
//! ioctl numbers. The declarations compile on every host, so `cargo clippy` and
//! `cargo test` on macOS still check them (struct sizes are asserted in
//! `cargo test`), and the crate keeps the workspace dependency-free — the same
//! reason `gokeys-macos/src/ffi.rs` declares CoreGraphics by hand.
//!
//! The ioctl request numbers are the kernel's `_IOC` encoding, computed by
//! [`ioc`] rather than pasted, so a wrong direction or size fails a test instead
//! of a user's keyboard.

#![allow(
    non_camel_case_types,
    non_upper_case_globals,
    clippy::upper_case_acronyms
)]

use std::ffi::{c_char, c_int, c_ulong, c_void};

/// `_IOC_NONE`.
pub const IOC_NONE: c_ulong = 0;
/// `_IOC_WRITE`.
pub const IOC_WRITE: c_ulong = 1;
/// `_IOC_READ`.
pub const IOC_READ: c_ulong = 2;

/// The kernel's ioctl request encoding: `_IOC(dir, type, nr, size)`.
pub const fn ioc(direction: c_ulong, kind: u8, number: u8, size: usize) -> c_ulong {
    (direction << 30) | ((size as c_ulong) << 16) | ((kind as c_ulong) << 8) | (number as c_ulong)
}

/// `EVIOCGNAME(len)`.
pub const fn eviocgname(len: usize) -> c_ulong {
    ioc(IOC_READ, b'E', 0x06, len)
}

/// `EVIOCGBIT(ev, len)`.
pub const fn eviocgbit(ev: u8, len: usize) -> c_ulong {
    ioc(IOC_READ, b'E', 0x20 + ev, len)
}

/// `EVIOCGRAB`: take exclusive ownership of a device.
pub const EVIOCGRAB: c_ulong = ioc(IOC_WRITE, b'E', 0x90, 4);
/// `EVIOCREVOKE`: hand a grabbed device back.
pub const EVIOCREVOKE: c_ulong = ioc(IOC_WRITE, b'E', 0x91, 4);

/// `UI_SET_EVBIT`.
pub const UI_SET_EVBIT: c_ulong = ioc(IOC_WRITE, b'U', 100, 4);
/// `UI_SET_KEYBIT`.
pub const UI_SET_KEYBIT: c_ulong = ioc(IOC_WRITE, b'U', 101, 4);
/// `UI_DEV_SETUP`.
pub const UI_DEV_SETUP: c_ulong = ioc(IOC_WRITE, b'U', 3, std::mem::size_of::<UinputSetup>());
/// `UI_DEV_CREATE`.
pub const UI_DEV_CREATE: c_ulong = ioc(IOC_NONE, b'U', 1, 0);
/// `UI_DEV_DESTROY`.
pub const UI_DEV_DESTROY: c_ulong = ioc(IOC_NONE, b'U', 2, 0);

// `EV_*` types.
/// `EV_SYN`.
pub const EV_SYN: u16 = 0x00;
/// `EV_KEY`.
pub const EV_KEY: u16 = 0x01;
/// `SYN_REPORT`.
pub const SYN_REPORT: u16 = 0x00;

// `open(2)` flags.
/// `O_RDONLY`.
pub const O_RDONLY: c_int = 0;
/// `O_WRONLY`.
pub const O_WRONLY: c_int = 1;
/// `O_NONBLOCK`.
pub const O_NONBLOCK: c_int = 0o4000;
/// `O_CLOEXEC`: never leak the capture handle into a child process.
pub const O_CLOEXEC: c_int = 0o2_000_000;

// `poll(2)` events.
/// `POLLIN`.
pub const POLLIN: i16 = 0x001;
/// `POLLERR`: the device went away.
pub const POLLERR: i16 = 0x008;
/// `POLLHUP`.
pub const POLLHUP: i16 = 0x010;
/// `POLLNVAL`.
pub const POLLNVAL: i16 = 0x020;

// `errno` values this transport distinguishes.
/// `EACCES`: the user may not read `/dev/input/event*`.
pub const EACCES: c_int = 13;
/// `EAGAIN`: nothing to read right now.
pub const EAGAIN: c_int = 11;
/// `EINTR`: a signal interrupted the call.
pub const EINTR: c_int = 4;
/// `ENODEV`: the device is gone.
pub const ENODEV: c_int = 19;
/// `EBUSY`: another process holds the grab.
pub const EBUSY: c_int = 16;
/// `ENOENT`: the device node disappeared between listing and opening.
pub const ENOENT: c_int = 2;

/// `struct timeval` on 64-bit Linux (`time_t` is 64-bit).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TimeVal {
    /// Seconds.
    pub tv_sec: i64,
    /// Microseconds.
    pub tv_usec: i64,
}

/// `struct input_event`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InputEvent {
    /// Kernel timestamp.
    pub time: TimeVal,
    /// `EV_*` type.
    pub type_: u16,
    /// `KEY_*`, `SYN_*` code.
    pub code: u16,
    /// 1 press, 0 release, 2 autorepeat.
    pub value: i32,
}

/// `struct pollfd`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PollFd {
    /// File descriptor.
    pub fd: c_int,
    /// Events asked for.
    pub events: i16,
    /// Events reported.
    pub revents: i16,
}

/// `struct input_id`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InputId {
    /// Bus type.
    pub bustype: u16,
    /// Vendor.
    pub vendor: u16,
    /// Product.
    pub product: u16,
    /// Version.
    pub version: u16,
}

/// `struct uinput_setup`, used by `UI_DEV_SETUP`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct UinputSetup {
    /// Device identity.
    pub id: InputId,
    /// Device name, NUL-terminated, at most 80 bytes.
    pub name: [u8; 80],
    /// Force-feedback effects.
    pub ff_effects_max: u32,
}

impl Default for UinputSetup {
    fn default() -> Self {
        Self {
            id: InputId {
                // BUS_USB, the identity a virtual keyboard usually claims.
                bustype: 0x03,
                vendor: 0x5649,
                product: 0x4B45,
                version: 1,
            },
            name: [0; 80],
            ff_effects_max: 0,
        }
    }
}

extern "C" {
    /// `open(2)`.
    pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;

    /// `close(2)`.
    pub fn close(fd: c_int) -> c_int;

    /// `read(2)`.
    pub fn read(fd: c_int, buffer: *mut c_void, count: usize) -> isize;

    /// `write(2)`.
    pub fn write(fd: c_int, buffer: *const c_void, count: usize) -> isize;

    /// `ioctl(2)`: variadic, as in C.
    pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;

    /// `poll(2)`.
    pub fn poll(fds: *mut PollFd, count: c_ulong, timeout_ms: c_int) -> c_int;

    /// `__errno_location()` — the glibc and musl spelling of `errno` on Linux.
    pub fn __errno_location() -> *mut c_int;
}

/// The current `errno`.
pub fn errno() -> c_int {
    // SAFETY: `__errno_location` always returns a valid pointer on Linux.
    unsafe { *__errno_location() }
}

/// True when `fd` is readable right now.
pub fn would_block() -> bool {
    matches!(errno(), EAGAIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structs_match_the_kernel_layout() {
        assert_eq!(std::mem::size_of::<InputEvent>(), 24);
        assert_eq!(std::mem::size_of::<PollFd>(), 8);
        assert_eq!(std::mem::size_of::<TimeVal>(), 16);
        assert_eq!(std::mem::size_of::<UinputSetup>(), 92);
        assert_eq!(std::mem::size_of::<InputId>(), 8);
    }

    #[test]
    fn ioctl_numbers_are_the_documented_ones() {
        // Values from `linux/input.h` and `linux/uinput.h` as compiled on
        // x86_64: a mismatch means the request would be rejected with ENOTTY.
        assert_eq!(EVIOCGRAB, 0x4004_4590);
        assert_eq!(EVIOCREVOKE, 0x4004_4591);
        assert_eq!(UI_SET_EVBIT, 0x4004_5564);
        assert_eq!(UI_SET_KEYBIT, 0x4004_5565);
        assert_eq!(UI_DEV_CREATE, 0x5501);
        assert_eq!(UI_DEV_DESTROY, 0x5502);
        assert_eq!(UI_DEV_SETUP, 0x405c_5503);
        assert_eq!(eviocgbit(EV_KEY as u8, 8), 0x8008_4521);
        assert_eq!(eviocgname(80), 0x8050_4506);
    }
}
