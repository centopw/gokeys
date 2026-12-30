//! Turning an engine [`Edit`] into a bounded plan for the OS.
//!
//! The plan is pure so it is testable everywhere; only posting is macOS code
//! (see [`crate::inject_cg`]).
//!
//! `docs/01-liveness.md` §6 rule 14: whatever the settings say, per-event work
//! must be a small, pre-built plan, never an unbounded loop of posts inside the
//! tap callback. So an edit whose deletion count exceeds [`MAX_DELETES`] is
//! refused, not clamped: the key goes through untransformed and the refusal is
//! counted, which is visible in the status snapshot.

use gokeys_core::{Edit, Ext, Replay};

/// Largest deletion batch this transport will post inside one callback.
///
/// Vietnamese words are short; a batch larger than this means something other
/// than a keystroke produced the edit, and spending the tap's budget on it is
/// how the old app lost its tap.
pub const MAX_DELETES: u16 = 64;

/// What the injector has to do for one edit. Borrows the edit's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan<'a> {
    /// Characters to delete before the caret.
    pub deletes: u16,
    /// Text to insert at the caret.
    pub text: &'a str,
    /// Whether the triggering key must be typed literally afterwards.
    pub replay: bool,
    /// The engine's bookkeeping code; `GrammarRewrite` opts out of the
    /// autocomplete workaround (`OpenKey.mm:742`).
    pub ext: Ext,
}

/// Plan an edit, or `None` when there is nothing safe or necessary to post.
///
/// * `PassThrough` posts nothing: the OS types the key.
/// * A deletion batch beyond [`MAX_DELETES`] is refused so the callback stays
///   bounded.
pub fn plan(edit: &Edit) -> Option<Plan<'_>> {
    match edit {
        Edit::PassThrough { .. } => None,
        Edit::Replace {
            back,
            text,
            replay,
            ext,
        }
        | Edit::Macro {
            back,
            text,
            replay,
            ext,
        } => {
            if *back > MAX_DELETES {
                return None;
            }
            Some(Plan {
                deletes: *back,
                text,
                replay: !matches!(replay, Replay::No),
                ext: *ext,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::Ext;

    #[test]
    fn pass_through_posts_nothing() {
        assert_eq!(
            plan(&Edit::PassThrough {
                ext: Ext::NormalKey
            }),
            None
        );
    }

    #[test]
    fn a_replace_plan_carries_the_deletion_batch_and_text() {
        let edit = Edit::Replace {
            back: 3,
            text: "ế".to_owned(),
            replay: Replay::No,
            ext: Ext::GrammarRewrite,
        };
        assert_eq!(
            plan(&edit),
            Some(Plan {
                deletes: 3,
                text: "ế",
                replay: false,
                ext: Ext::GrammarRewrite,
            })
        );
    }

    #[test]
    fn a_macro_plan_replays_the_trigger_key() {
        let edit = Edit::Macro {
            back: 2,
            text: "đường".to_owned(),
            replay: Replay::YesAndStartNewSession,
            ext: Ext::NormalKey,
        };
        assert_eq!(
            plan(&edit),
            Some(Plan {
                deletes: 2,
                text: "đường",
                replay: true,
                ext: Ext::NormalKey,
            })
        );
    }

    #[test]
    fn an_absurd_deletion_batch_is_refused_instead_of_looping() {
        let edit = Edit::Replace {
            back: MAX_DELETES + 1,
            text: "x".to_owned(),
            replay: Replay::No,
            ext: Ext::None,
        };
        assert_eq!(plan(&edit), None);
    }
}
