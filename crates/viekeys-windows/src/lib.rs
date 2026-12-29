//! Windows transport. Skeleton: the transport is not implemented yet.
//!
//! # What lands here
//!
//! `docs/03-platform-migration.md` §5.2 picks `WH_KEYBOARD_LL` first, with Raw
//! Input as the fallback when the low-level hook is unavailable or a game
//! swallows it, and a TSF text service as the later, properly-integrated option:
//!
//! * the hook runs `SendInput` for the replacement text and swallows the key;
//!   it must never block (Windows silently unhooks a hook that is too slow);
//! * the daemon runs at the logged-in user's integrity level — no elevation, no
//!   `UIPI` bypass, no `vRunAsAdmin`;
//! * the app identity is the executable name, normalised to
//!   [`viekeys_core::AppId`];
//! * elevated windows (`MMC`, Task Manager, UAC prompts) cannot be reached from
//!   a normal-integrity hook; that is a documented limitation, not a bug to
//!   work around;
//! * the TSF processor is a `cdylib`, so it lives in its own crate when it
//!   lands; this crate keeps a seam for it.

#![deny(missing_docs)]

use viekeys_platform::{Dead, Health, Permission, Transport, TransportError};

/// The Windows transport: a low-level keyboard hook on its own thread.
///
/// Constructing one does not touch the OS; [`Transport::start`] does.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowsTransport;

impl Transport for WindowsTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        todo!("windows transport: WH_KEYBOARD_LL hook + SendInput, docs/03-platform-migration.md §5.2")
    }

    fn stop(&mut self) {
        // TODO(windows-transport): `UnhookWindowsHookEx`, drain the message
        // queue on the hook thread and join it. Nothing is running yet.
    }

    fn health(&self) -> Health {
        Health::Dead(Dead::NotRunning)
    }

    fn permission(&self) -> Permission {
        // Windows has no per-app input permission; the state is either usable
        // or blocked by policy (elevated window, secure desktop).
        Permission::Missing
    }
}
