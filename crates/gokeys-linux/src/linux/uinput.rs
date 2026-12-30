//! The virtual keyboard: how the transport types.
//!
//! uinput has no "type this string" call: the transport registers a keyboard
//! with the kernel and writes `input_event`s to it, exactly as a physical
//! device would. Two consequences shape the rest of the crate:
//!
//! * every stroke is a key code, so only characters the layout has can be typed
//!   ([`crate::plan`] refuses the rest instead of dropping it);
//! * a grabbed physical device is invisible to the compositor, so keys the
//!   engine did not consume must be *forwarded* through this same device, or the
//!   user loses them. The capture thread does that; the device is shared through
//!   an [`Arc`] with the daemon's injector so both write to one keyboard and the
//!   order of events stays the order of keystrokes.

use std::ffi::CString;
use std::io;
use std::os::fd::RawFd;

use super::device::VIRTUAL_NAME;
use super::ffi;
use crate::keymap::{
    KEY_0, KEY_1, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL,
    KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHT, KEY_RIGHTALT, KEY_RIGHTCTRL, KEY_RIGHTMETA,
    KEY_RIGHTSHIFT, KEY_TAB, KEY_UP,
};
use crate::plan::Stroke;

/// The name the device reports; the capture scan skips it by this name.
pub const DEVICE_NAME: &str = VIRTUAL_NAME;

/// The key codes the device claims to have.
///
/// Registering exactly what the transport can emit keeps the virtual keyboard
/// honest: a tool asking `EVIOCGBIT` sees the same key set the plan can produce.
const CLAIMED_KEYS: &[u16] = &[
    // Space and control keys.
    KEY_TAB,
    KEY_ENTER,
    KEY_BACKSPACE,
    KEY_ESC,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_UP,
    KEY_DOWN,
    // Modifiers the plan presses.
    KEY_LEFTSHIFT,
    KEY_RIGHTSHIFT,
    KEY_LEFTCTRL,
    KEY_RIGHTCTRL,
    KEY_LEFTALT,
    KEY_RIGHTALT,
    KEY_LEFTMETA,
    KEY_RIGHTMETA,
];

/// A virtual keyboard, removed from the kernel when dropped.
#[derive(Debug)]
pub struct VirtualKeyboard {
    fd: RawFd,
}

impl VirtualKeyboard {
    /// Create the device.
    ///
    /// Fails with `EACCES` when the user may not write `/dev/uinput`, which the
    /// README reports as the missing grant instead of a generic error.
    pub fn create() -> io::Result<Self> {
        let path = CString::new("/dev/uinput")
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
        // SAFETY: a valid path, no variadic arguments.
        let fd = unsafe {
            ffi::open(
                path.as_ptr(),
                ffi::O_WRONLY | ffi::O_NONBLOCK | ffi::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let device = Self { fd };
        device.claim()?;
        Ok(device)
    }

    fn claim(&self) -> io::Result<()> {
        // `UI_SET_EVBIT` and `UI_SET_KEYBIT` take an `int` through the variadic
        // ioctl; each call is checked because a partially configured device
        // would type nothing.
        self.set_bit(ffi::UI_SET_EVBIT, ffi::EV_KEY)?;
        self.set_bit(ffi::UI_SET_EVBIT, ffi::EV_SYN)?;
        for code in CLAIMED_KEYS {
            self.set_bit(ffi::UI_SET_KEYBIT, *code)?;
        }
        // Letters, digits and punctuation the plan can produce: the device
        // claims exactly what the layout table can press.
        for (code, _) in crate::keymap::LETTERS {
            self.set_bit(ffi::UI_SET_KEYBIT, code)?;
        }
        for code in KEY_1..=KEY_0 {
            self.set_bit(ffi::UI_SET_KEYBIT, code)?;
        }
        for code in crate::keymap::PUNCTUATION {
            self.set_bit(ffi::UI_SET_KEYBIT, code)?;
        }

        let mut setup = ffi::UinputSetup::default();
        let name = DEVICE_NAME.as_bytes();
        let length = name.len().min(setup.name.len() - 1);
        setup.name[..length].copy_from_slice(&name[..length]);
        // SAFETY: a live `UinputSetup` matching the request's encoded size.
        let result = unsafe {
            ffi::ioctl(
                self.fd,
                ffi::UI_DEV_SETUP,
                &setup as *const ffi::UinputSetup,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: no arguments.
        if unsafe { ffi::ioctl(self.fd, ffi::UI_DEV_CREATE) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn set_bit(&self, request: std::ffi::c_ulong, bit: u16) -> io::Result<()> {
        // SAFETY: the ioctl takes an `int`; `u16` is widened for clarity.
        let result = unsafe { ffi::ioctl(self.fd, request, i32::from(bit)) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Write one key event, followed by the `SYN_REPORT` that ends a packet.
    pub fn emit(&self, code: u16, value: i32) -> io::Result<()> {
        let events = [
            ffi::InputEvent {
                time: ffi::TimeVal::default(),
                type_: ffi::EV_KEY,
                code,
                value,
            },
            ffi::InputEvent {
                time: ffi::TimeVal::default(),
                type_: ffi::EV_SYN,
                code: ffi::SYN_REPORT,
                value: 0,
            },
        ];
        self.write_events(&events)
    }

    fn write_events(&self, events: &[ffi::InputEvent]) -> io::Result<()> {
        let bytes = std::mem::size_of_val(events);
        // SAFETY: `events` is a live slice of exactly `bytes` bytes.
        let written =
            unsafe { ffi::write(self.fd, events.as_ptr().cast::<std::ffi::c_void>(), bytes) };
        if written < 0 {
            return Err(io::Error::last_os_error());
        }
        if written as usize != bytes {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "uinput accepted only part of the packet",
            ));
        }
        Ok(())
    }

    /// Press and release one key, holding Shift when the stroke needs it.
    pub fn type_stroke(&self, stroke: Stroke) -> io::Result<()> {
        if stroke.shift {
            self.emit(KEY_LEFTSHIFT, 1)?;
        }
        self.emit(stroke.code, 1)?;
        self.emit(stroke.code, 0)?;
        if stroke.shift {
            self.emit(KEY_LEFTSHIFT, 0)?;
        }
        Ok(())
    }

    /// Press and release Delete/Backspace `count` times.
    pub fn delete(&self, count: u16) -> io::Result<()> {
        for _ in 0..count {
            self.emit(KEY_BACKSPACE, 1)?;
            self.emit(KEY_BACKSPACE, 0)?;
        }
        Ok(())
    }

    /// Forward a physical event untouched, exactly as the device reported it.
    pub fn forward(&self, code: u16, value: i32) -> io::Result<()> {
        self.emit(code, value)
    }
}

impl Drop for VirtualKeyboard {
    fn drop(&mut self) {
        // SAFETY: `fd` was opened here; the destroy ioctl on an already-created
        // device is what removes it from the kernel's device list.
        unsafe {
            ffi::ioctl(self.fd, ffi::UI_DEV_DESTROY);
            ffi::close(self.fd);
        }
    }
}
