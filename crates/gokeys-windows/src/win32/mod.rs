//! Windows-specific modules: the declared Win32 surface, the hook thread and
//! the injector.
//!
//! [`ffi`] is compiled on every host so `cargo clippy` and `cargo test` check
//! the declarations and their struct sizes where the developer actually runs
//! them; the modules that call into Windows are `cfg(windows)` so the workspace
//! keeps building and linting on macOS.

/// The Win32 functions and structs this crate calls.
///
/// Every item exists to mirror `windows.h`; an unused one is still a
/// declaration, hence the blanket `dead_code` allow.
#[allow(dead_code)]
pub(crate) mod ffi;

#[cfg(windows)]
pub(crate) mod hook;

#[cfg(windows)]
pub(crate) mod inject;
