//! What the engine wants done to the focused text field.
//!
//! The legacy engine wrote one global `vKeyHookState` per key; the host then
//! deleted `backspaceCount` characters, inserted `charData` and sometimes
//! replayed the key. [`Edit`] is that same contract as a value, with three
//! important properties carried over from `docs/02-input-pipeline.md` §2:
//!
//! * **In-place rewrite, not append.** `uow` + tone deletes 3 and inserts 3.
//! * **Replay is explicit.** On `vRestore` the key that triggered the rewrite
//!   must be typed literally after the replacement.
//! * **Pass-through is the default.** `vDoNothing` means the OS types the
//!   character; the engine has already recorded it, so the transport must not
//!   swallow the event.

use serde::{Deserialize, Serialize};

/// Host bookkeeping the engine reports but never consumes (the legacy `extCode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ext {
    /// No special bookkeeping (`0`).
    #[default]
    None,
    /// A word break happened: the host resets its "characters I typed" count (`1`).
    WordBreak,
    /// The Delete key was pressed and dropped from the engine's word (`2`).
    DeleteKey,
    /// An ordinary key (`3`).
    NormalKey,
    /// The engine rewrote earlier characters, so the host skips its autocomplete
    /// fix-up (`4`).
    GrammarRewrite,
}

/// Whether the transport must type the triggering key itself after the edit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Replay {
    /// Do not replay: the edit is the whole output (`vWillProcess`).
    #[default]
    No,
    /// Replay the key literally after the edit (`vRestore`).
    Yes,
    /// Replay the key and start a new word (`vRestoreAndStartNewSession`).
    YesAndStartNewSession,
}

/// One action for the transport to apply to the focused field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    /// Let the keystroke through unchanged (`vDoNothing`). The engine has
    /// already recorded the character.
    PassThrough {
        /// Host bookkeeping.
        ext: Ext,
    },
    /// Delete `back` characters before the caret, then insert `text`.
    Replace {
        /// Characters to delete.
        back: u16,
        /// Text to insert at the caret.
        text: String,
        /// Whether to replay the triggering key afterwards.
        replay: Replay,
        /// Host bookkeeping.
        ext: Ext,
    },
    /// Expand a macro (`vReplaceMaro`): delete `back`, insert `text`, then
    /// replay the word-break key that triggered the lookup.
    Macro {
        /// Characters to delete (the trigger length at lookup time).
        back: u16,
        /// Macro expansion.
        text: String,
        /// Replay behavior; the legacy app always replays the trigger key.
        replay: Replay,
        /// Host bookkeeping.
        ext: Ext,
    },
}

impl Edit {
    /// Number of characters to delete before inserting.
    pub fn back(&self) -> u16 {
        match self {
            Edit::PassThrough { .. } => 0,
            Edit::Replace { back, .. } | Edit::Macro { back, .. } => *back,
        }
    }

    /// Text to insert, if this edit inserts any.
    pub fn text(&self) -> Option<&str> {
        match self {
            Edit::PassThrough { .. } => None,
            Edit::Replace { text, .. } | Edit::Macro { text, .. } => Some(text),
        }
    }

    /// True when the transport must swallow the original key event.
    ///
    /// False only for [`Edit::PassThrough`], where the OS types the character.
    pub fn is_consumed(&self) -> bool {
        !matches!(self, Edit::PassThrough { .. })
    }

    /// Host bookkeeping code for this edit.
    pub fn ext(&self) -> Ext {
        match self {
            Edit::PassThrough { ext } | Edit::Replace { ext, .. } | Edit::Macro { ext, .. } => *ext,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pass_through_is_not_consumed() {
        let e = Edit::PassThrough {
            ext: Ext::NormalKey,
        };
        assert!(!e.is_consumed());
        assert_eq!(e.back(), 0);
        assert_eq!(e.text(), None);
        assert_eq!(e.ext(), Ext::NormalKey);
    }

    #[test]
    fn replace_reports_delete_and_insert_counts() {
        // `uow` + tone: delete 3, insert 3.
        let e = Edit::Replace {
            back: 3,
            text: "uố".into(),
            replay: Replay::No,
            ext: Ext::GrammarRewrite,
        };
        assert!(e.is_consumed());
        assert_eq!(e.back(), 3);
        assert_eq!(e.text(), Some("uố"));
        assert_eq!(e.ext(), Ext::GrammarRewrite);
    }

    #[test]
    fn macro_reports_its_expansion() {
        let e = Edit::Macro {
            back: 3,
            text: "by the way".into(),
            replay: Replay::Yes,
            ext: Ext::WordBreak,
        };
        assert!(e.is_consumed());
        assert_eq!(e.back(), 3);
        assert_eq!(e.text(), Some("by the way"));
    }

    #[test]
    fn replay_default_is_no_replay() {
        assert_eq!(Replay::default(), Replay::No);
        assert_eq!(Ext::default(), Ext::None);
    }
}
