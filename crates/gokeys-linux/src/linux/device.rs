//! Opening, identifying and grabbing the kernel's keyboard devices.
//!
//! `/dev/input/event*` is the only capture path that works the same on X11 and
//! Wayland, and it is also the only one that hands the transport *physical* key
//! codes — which is why the translator, not the compositor's layout, decides
//! what was typed (see [`crate::keymap`]).
//!
//! Everything here runs at setup time or on a hotplug, never per keystroke:
//! allocation on the path of a key is how a hook loses its budget.

use std::ffi::CString;
use std::fs;
use std::io;
use std::os::fd::RawFd;

use super::ffi;
use crate::keymap::{KEY_A, KEY_SPACE, KEY_Z};

/// Where the kernel exposes input devices.
pub const DEVICE_DIR: &str = "/dev/input";

/// The name the virtual keyboard claims; its own device must never be captured,
/// or every injected keystroke would be processed again.
pub const VIRTUAL_NAME: &str = "goKeys virtual keyboard";

/// Bytes of `KEY_*` bitmap the transport asks for: 768 bits covers `KEY_MAX`.
const KEY_BITMAP_BYTES: usize = 96;

/// One opened `input_event` device.
#[derive(Debug)]
pub struct Device {
    fd: RawFd,
    name: String,
}

impl Device {
    /// Open a device without blocking and without leaking the handle to
    /// children.
    pub fn open(path: &str) -> io::Result<Self> {
        let path_c = CString::new(path)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL byte"))?;
        // SAFETY: a valid NUL-terminated path and no variadic arguments.
        let fd = unsafe {
            ffi::open(
                path_c.as_ptr(),
                ffi::O_RDONLY | ffi::O_NONBLOCK | ffi::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut device = Self {
            fd,
            name: String::new(),
        };
        device.name = device.read_name();
        Ok(device)
    }

    /// The device's kernel name, e.g. `AT Translated Set 2 keyboard`.
    pub fn name(&self) -> &str {
        &self.name
    }

    fn read_name(&self) -> String {
        let mut buffer = [0_u8; 80];
        // SAFETY: the buffer is valid for `buffer.len()` bytes and the request
        // was built with exactly that length.
        let result = unsafe {
            ffi::ioctl(
                self.fd,
                ffi::eviocgname(buffer.len()),
                buffer.as_mut_ptr().cast::<std::ffi::c_void>(),
            )
        };
        if result < 0 {
            return String::new();
        }
        let end = buffer
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(buffer.len());
        String::from_utf8_lossy(&buffer[..end]).into_owned()
    }

    /// Whether this device can type: it reports the letter keys and Space.
    ///
    /// A power button also reports `EV_KEY`; without this test the transport
    /// would happily grab it.
    pub fn is_keyboard(&self) -> bool {
        let mut bitmap = [0_u8; KEY_BITMAP_BYTES];
        // SAFETY: the bitmap is `KEY_BITMAP_BYTES` long, matching the request.
        let result = unsafe {
            ffi::ioctl(
                self.fd,
                ffi::eviocgbit(ffi::EV_KEY as u8, bitmap.len()),
                bitmap.as_mut_ptr().cast::<std::ffi::c_void>(),
            )
        };
        if result < 0 {
            return false;
        }
        has_key(&bitmap, KEY_A) && has_key(&bitmap, KEY_Z) && has_key(&bitmap, KEY_SPACE)
    }

    /// Take exclusive ownership: from here on the compositor does not see this
    /// device, and every key the transport drops is a key the user loses.
    pub fn grab(&self) -> io::Result<()> {
        // SAFETY: `EVIOCGRAB` takes an `int`; any non-zero value grabs.
        let result = unsafe { ffi::ioctl(self.fd, ffi::EVIOCGRAB, 1_i32) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Read whatever is pending, never blocking.
    ///
    /// Returns the number of complete events copied into `buffer`; `Ok(0)` means
    /// "nothing right now" (including `EAGAIN`).
    pub fn read(&self, buffer: &mut [ffi::InputEvent]) -> io::Result<usize> {
        let bytes = std::mem::size_of_val(buffer);
        // SAFETY: the buffer is valid for `bytes` bytes.
        let read = unsafe {
            ffi::read(
                self.fd,
                buffer.as_mut_ptr().cast::<std::ffi::c_void>(),
                bytes,
            )
        };
        if read < 0 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(ffi::EAGAIN) | Some(ffi::EINTR) => Ok(0),
                _ => Err(error),
            };
        }
        let size = std::mem::size_of::<ffi::InputEvent>();
        Ok(read as usize / size)
    }

    /// The raw descriptor, for `poll`.
    pub fn fd(&self) -> RawFd {
        self.fd
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // Closing the descriptor releases the grab, which is also what happens
        // if this process dies: the kernel hands the device back.
        // SAFETY: `fd` was opened here and is closed exactly once.
        unsafe {
            ffi::close(self.fd);
        }
    }
}

fn has_key(bitmap: &[u8], code: u16) -> bool {
    let index = usize::from(code);
    // Shift as `usize` so the bit test cannot overflow on a small byte value.
    match bitmap.get(index / 8) {
        Some(byte) => byte & (1_u8 << (index % 8)) != 0,
        None => false,
    }
}

/// What one scan of `/dev/input` found.
#[derive(Debug, Default)]
pub struct Scan {
    /// Keyboard devices that opened successfully, our own virtual device
    /// excluded.
    pub devices: Vec<Device>,
    /// At least one device existed but `EACCES` was returned: the user is not in
    /// the `input` group.
    pub denied: bool,
    /// Devices that failed for another reason (raced with unplug, mostly).
    pub failed: usize,
}

/// Scan and open every keyboard in `/dev/input`.
pub fn scan() -> Scan {
    let mut scan = Scan::default();
    let Ok(entries) = fs::read_dir(DEVICE_DIR) else {
        return scan;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("event") {
            continue;
        }
        let path = format!("{DEVICE_DIR}/{name}");
        match Device::open(&path) {
            Ok(device) => {
                if device.name() == VIRTUAL_NAME || !device.is_keyboard() {
                    continue;
                }
                if let Err(error) = device.grab() {
                    if error.raw_os_error() == Some(ffi::EACCES) {
                        scan.denied = true;
                    } else {
                        scan.failed += 1;
                    }
                    continue;
                }
                scan.devices.push(device);
            }
            Err(error) => match error.raw_os_error() {
                Some(ffi::EACCES) => scan.denied = true,
                Some(ffi::ENOENT) => {}
                _ => scan.failed += 1,
            },
        }
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bit_test_reads_the_kernel_bitmap_layout() {
        let mut bitmap = [0_u8; 8];
        // KEY_A is 30: byte 3, bit 6.
        bitmap[3] = 1 << 6;
        assert!(has_key(&bitmap, 30));
        assert!(!has_key(&bitmap, 31));
        assert!(!has_key(&bitmap, 2_000));
    }
}
