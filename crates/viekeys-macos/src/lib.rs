//! macOS transport. Skeleton: the transport is not implemented yet.
//!
//! # What lands here
//!
//! `docs/03-platform-migration.md` §5.1 picks the design; `docs/01-liveness.md`
//! §6 lists the rules that are not negotiable (they exist because the legacy app
//! has no event tap at all right now):
//!
//! 1. A **dedicated tap thread** owning its own `CFRunLoop`, never the AppKit
//!    main loop. The tap callback is an `extern "C"` function with no
//!    allocation, no Objective-C and no locks a UI thread can hold.
//! 2. `kCGEventTapDisabledByTimeout` / `kCGEventTapDisabledByUserInput` are
//!    handled in the callback: re-enable immediately, bump a counter, log.
//! 3. A 1 s watchdog on the tap thread checks `CGEventTapIsEnabled`; if the
//!    enable fails twice, recreate the tap with backoff. No `if (inited) return`
//!    short-circuit anywhere.
//! 4. Re-arm on wake, screen wake, fast-user-switch, screen lock and
//!    accessibility-trust changes, and verify health after every path.
//! 5. Both **Accessibility** and **Input Monitoring** are requested, reported by
//!    name, deep-linked, and never a reason to `exit()`.
//! 6. Frontmost app, input source and layout are snapshotted off the tap thread
//!    into atomics the callback only reads.
//! 7. Post, then swallow: if the replacement could not be posted, the original
//!    event goes through and the counters say so.
//!
//! The IMK input-method option (a real input source instead of a fake IME) is
//! the second half of §5.1; it changes what "post an edit" means here, not the
//! engine's contract.

#![deny(missing_docs)]

use viekeys_platform::{Dead, Health, Permission, Transport, TransportError};

/// The macOS transport: a session-level CGEventTap plus its watchdog.
///
/// Constructing one does not touch the OS; [`Transport::start`] does.
#[derive(Clone, Copy, Debug, Default)]
pub struct MacTransport;

impl Transport for MacTransport {
    fn start(&mut self) -> Result<(), TransportError> {
        todo!("macOS transport: CGEventTap thread + watchdog, docs/01-liveness.md §6")
    }

    fn stop(&mut self) {
        // TODO(macos-transport): stop the tap thread, remove the run loop
        // sources and release the taps. Nothing is running yet.
    }

    fn health(&self) -> Health {
        Health::Dead(Dead::NotRunning)
    }

    fn permission(&self) -> Permission {
        Permission::Missing
    }
}
