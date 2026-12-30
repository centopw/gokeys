//! The virtual keycode of the key being processed on this thread.
//!
//! `Key` says *what* a key means (`Code::Return`), not *which* physical key
//! produced it, and macOS has two Return keys: Return (36) and keypad Enter
//! (76). Both type the same thing to an app, so the engine treats them alike;
//! only a replay has to put back the one the person pressed — posting 36 for a
//! keypad Enter types the wrong key in an app that tells them apart
//! (`#155` item 2).
//!
//! The tap sets it from the event right before it processes that key, on the
//! tap thread, and the injector reads it in the same call: one key at a time,
//! one thread, no lock and no lifetime.

use std::cell::Cell;

thread_local! {
    static CURRENT: Cell<Option<u16>> = const { Cell::new(None) };
}

/// Record the physical key of the key about to be processed.
pub(crate) fn set(keycode: u16) {
    CURRENT.with(|current| current.set(Some(keycode)));
}

/// The physical key of the key being processed, if the tap recorded one.
pub fn current() -> Option<u16> {
    CURRENT.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    /// The cell is per thread; the tests share a process. One lock, so the value
    /// one test sets cannot be read as another's starting state.
    fn serial() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn a_recorded_key_is_visible_on_this_thread_only() {
        let _serial = serial();
        set(76);
        assert_eq!(current(), Some(76));
        let other = std::thread::spawn(current).join().unwrap();
        assert_eq!(other, None, "another thread starts with nothing recorded");
        set(36);
        assert_eq!(current(), Some(36), "and the last key wins");
    }
}
