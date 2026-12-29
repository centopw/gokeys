//! Linux transport. Skeleton: the transport is not implemented yet.
//!
//! # What lands here
//!
//! `docs/03-platform-migration.md` §5.3: Linux has no single way to capture keys,
//! so this crate has two backends behind the same [`Transport`]:
//!
//! * **X11**: `x11rb` — XRecord to observe, XTEST to inject. Needs a display
//!   connection and works with every toolkit.
//! * **Wayland**: `wayland-client` + the `input-method-v2` protocol, which only
//!   a compositor with that protocol supports (KWin, Sway, Hyprland, GNOME with
//!   the right extension). Compositors without it cannot be served by a key
//!   injector at all, which is why IBus/Fcitx5 is the integrated option:
//!   a `zbus` engine that reports text to the input method instead of typing it.
//! * `evdev` + `uinput` (reading `/dev/input/event*` directly) is the fallback for
//!   compositors without `input-method-v2`, at the cost of needing the user in
//!   the `input` group.
//!
//! App identity is the focused window's `app_id` / `WM_CLASS` (X11) or IBus
//! client name, normalised to [`viekeys_core::AppId`].

#![deny(missing_docs)]

use viekeys_platform::{Dead, Health, Permission, Transport, TransportError};

/// The Linux transport: X11 XRecord/XTEST, Wayland `input-method-v2`, or evdev.
///
/// Constructing one does not touch the OS; [`Transport::start`] does.
#[derive(Clone, Copy, Debug, Default)]
pub struct LinuxTransport;

impl Transport for LinuxTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        todo!("linux transport: X11 XTEST / input-method-v2, docs/03-platform-migration.md §5.3")
    }

    fn stop(&mut self) {
        // TODO(linux-transport): close the display or compositor connection and
        // stop the observer thread. Nothing is running yet.
    }

    fn health(&self) -> Health {
        Health::Dead(Dead::NotRunning)
    }

    fn permission(&self) -> Permission {
        // Linux has no per-app input permission; the failure modes are a missing
        // display, a compositor without input-method-v2, or no evdev access.
        Permission::Missing
    }
}
