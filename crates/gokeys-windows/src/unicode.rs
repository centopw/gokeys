//! Turning an engine [`Edit`] into a bounded plan for `SendInput`.
//!
//! The plan is pure so it is testable everywhere; only posting is Windows code
//! (see [`crate::win32::inject`]).
//!
//! `docs/01-liveness.md` §6 rule 14: whatever the settings say, per-event work
//! must be a small, pre-built plan, never an unbounded loop of posts inside the
//! hook callback. So an edit whose deletion batch exceeds [`MAX_DELETES`], or
//! whose replacement text exceeds [`MAX_TEXT_BYTES`], is refused rather than
//! clamped: the key goes through untransformed and the refusal is counted,
//! which is visible in the status snapshot.

use gokeys_core::{Code, Edit, Key, Replay};

use crate::keymap::{VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP};

/// Largest deletion batch this transport will post inside one callback.
///
/// Vietnamese words are short; a larger batch means something other than a
/// keystroke produced the edit, and spending the hook's budget on it is how the
/// old app lost its hook.
pub const MAX_DELETES: u16 = 64;

/// Largest replacement, in UTF-8 bytes, this transport will post for one key.
pub const MAX_TEXT_BYTES: usize = 512;

/// Why a plan was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// The edit wanted to delete more characters than [`MAX_DELETES`].
    TooManyDeletes(u16),
    /// The replacement was longer than [`MAX_TEXT_BYTES`].
    TextTooLong(usize),
}

/// What the injector has to do for one edit. Borrows the edit's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan<'a> {
    /// Characters to delete before the caret.
    pub deletes: u16,
    /// Text to insert at the caret (UTF-8; posted as UTF-16 units).
    pub text: &'a str,
    /// The triggering key to type literally afterwards, when the edit asks for
    /// a replay.
    pub replay: Option<Key>,
}

/// Plan an edit, or `Ok(None)` when there is nothing to post.
///
/// * `PassThrough` posts nothing: the OS types the key.
/// * `Replay::No` drops the replay key; `Replay::Yes*` keeps it, and the caller
///   supplies the key the edit belonged to.
pub fn plan(edit: &Edit, replay_key: Option<Key>) -> Result<Option<Plan<'_>>, PlanError> {
    let (back, text, replay) = match edit {
        Edit::PassThrough { .. } => return Ok(None),
        Edit::Replace {
            back, text, replay, ..
        }
        | Edit::Macro {
            back, text, replay, ..
        } => (*back, text.as_str(), *replay),
    };
    if back > MAX_DELETES {
        return Err(PlanError::TooManyDeletes(back));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(PlanError::TextTooLong(text.len()));
    }
    Ok(Some(Plan {
        deletes: back,
        text,
        replay: match replay {
            Replay::No => None,
            Replay::Yes | Replay::YesAndStartNewSession => replay_key,
        },
    }))
}

/// The UTF-16 units `SendInput` has to post for `text`, in order.
///
/// `KEYEVENTF_UNICODE` takes one UTF-16 code unit per event, so a character
/// outside the BMP (any surrogate pair) posts two events: the high surrogate
/// then the low one. Splitting a pair across two callbacks is what turns an
/// emoji into `U+FFFD` in the target.
pub fn text_units(text: &str) -> impl Iterator<Item = u16> + '_ {
    text.encode_utf16()
}

/// A virtual-key press the injector can post, with the flags it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualKey {
    /// `VK_*` value.
    pub vk: u32,
    /// The key is an "extended" key (arrows, Delete, right-hand modifiers).
    pub extended: bool,
}

/// The virtual key to press to type `key` literally, for a replay.
///
/// Characters are typed as Unicode rather than as a key code, so a replay works
/// on any layout; the named editing keys keep their virtual codes.
pub fn replay_virtual(key: Key) -> Option<VirtualKey> {
    let (vk, extended) = match key.code {
        Code::Backspace => (VK_BACK, false),
        Code::Return => (VK_RETURN, false),
        Code::Tab => (VK_TAB, false),
        Code::Escape => (VK_ESCAPE, false),
        Code::Left => (VK_LEFT, true),
        Code::Right => (VK_RIGHT, true),
        Code::Up => (VK_UP, true),
        Code::Down => (VK_DOWN, true),
        // Characters are typed as text; `Code` is `#[non_exhaustive]`, so any
        // key a future core models is typed by its character when it has one.
        _ => return None,
    };
    Some(VirtualKey { vk, extended })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replace(back: u16, text: &str) -> Edit {
        Edit::Replace {
            back,
            text: text.to_owned(),
            replay: Replay::No,
            ext: gokeys_core::Ext::NormalKey,
        }
    }

    #[test]
    fn pass_through_posts_nothing() {
        let edit = Edit::PassThrough {
            ext: gokeys_core::Ext::NormalKey,
        };
        assert_eq!(plan(&edit, None), Ok(None));
    }

    #[test]
    fn replace_keeps_the_deletion_and_the_text() {
        let edit = replace(3, "uố");
        let planned = plan(&edit, None).unwrap().unwrap();
        assert_eq!(planned.deletes, 3);
        assert_eq!(planned.text, "uố");
        assert_eq!(planned.replay, None);
    }

    #[test]
    fn a_replay_takes_the_key_only_when_asked() {
        let key = Key::new(Code::Char('w'));
        let with_replay = Edit::Replace {
            back: 1,
            text: "ư".to_owned(),
            replay: Replay::Yes,
            ext: gokeys_core::Ext::NormalKey,
        };
        assert_eq!(
            plan(&with_replay, Some(key)).unwrap().unwrap().replay,
            Some(key)
        );

        let macro_without = Edit::Macro {
            back: 2,
            text: "xin chào".to_owned(),
            replay: Replay::No,
            ext: gokeys_core::Ext::NormalKey,
        };
        assert_eq!(
            plan(&macro_without, Some(key)).unwrap().unwrap().replay,
            None
        );
    }

    #[test]
    fn an_oversized_deletion_batch_is_refused_not_clamped() {
        let edit = replace(MAX_DELETES + 1, "a");
        assert_eq!(
            plan(&edit, None),
            Err(PlanError::TooManyDeletes(MAX_DELETES + 1))
        );
    }

    #[test]
    fn oversized_text_is_refused() {
        let text = "a".repeat(MAX_TEXT_BYTES + 1);
        let edit = replace(0, &text);
        assert_eq!(
            plan(&edit, None),
            Err(PlanError::TextTooLong(MAX_TEXT_BYTES + 1))
        );
    }

    #[test]
    fn text_units_keep_surrogate_pairs_together() {
        // U+1F1FB is two UTF-16 units; both must be posted, in order.
        let units: Vec<u16> = text_units("a🇻").collect();
        assert_eq!(units, vec![0x61, 0xD83C, 0xDDFB]);
        assert_eq!(String::from_utf16(&units).unwrap(), "a🇻");
    }

    #[test]
    fn vietnamese_text_is_one_unit_per_character() {
        let units: Vec<u16> = text_units("uố").collect();
        assert_eq!(units, vec![0x0075, 0x1ED1]);
    }

    #[test]
    fn replay_uses_a_virtual_key_only_for_named_keys() {
        assert_eq!(
            replay_virtual(Key::new(Code::Left)),
            Some(VirtualKey {
                vk: VK_LEFT,
                extended: true
            })
        );
        assert_eq!(
            replay_virtual(Key::new(Code::Backspace)),
            Some(VirtualKey {
                vk: VK_BACK,
                extended: false
            })
        );
        assert_eq!(replay_virtual(Key::new(Code::Char('a'))), None);
        assert_eq!(replay_virtual(Key::new(Code::Space)), None);
    }
}
