//! Linux-specific modules: the declared libc surface, evdev, uinput and the
//! capture thread.
//!
//! [`ffi`] compiles on every host so its declarations and struct sizes are
//! checked where the developer actually runs `cargo test`; the modules that
//! touch `/dev` are `cfg(target_os = "linux")` so the workspace keeps building
//! and linting on macOS and Windows (cross-platform CI runs `cargo test` on all
//! three).

/// The libc and ioctl surface this crate uses.
///
/// Every item mirrors a C or kernel declaration; unused ones are still
/// declarations, hence the blanket `dead_code` allow.
#[allow(dead_code)]
pub(crate) mod ffi;

#[cfg(target_os = "linux")]
pub(crate) mod device;

#[cfg(target_os = "linux")]
pub mod inject;

#[cfg(target_os = "linux")]
pub(crate) mod thread;

#[cfg(target_os = "linux")]
pub(crate) mod uinput;

#[cfg(target_os = "linux")]
pub use inject::LinuxInjector;

#[cfg(target_os = "linux")]
pub(crate) use thread::Capture;
