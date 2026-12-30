//! Turning an engine [`Edit`] into a bounded key plan for the uinput device.
//!
//! `uinput` presses kernel key codes; it has no "type this string" call and no
//! Unicode channel. So the plan is only buildable when every character of the
//! replacement exists on the layout the target expects ([`code_for`]), and it is
//! validated *before* anything is posted: an edit that cannot be typed in full
//! is refused, the original key passes through untouched, and the refusal is
//! counted. Half-typed Vietnamese would be worse than none.
//!
//! This is the honest consequence of the evdev backend (see the crate docs and
//! the README): `/dev/input` + `uinput` can capture anything and type the
//! layout, and the integrated input-method path (IBus/Fcitx5) is what types
//! Vietnamese. The plan makes that boundary a value instead of a surprise.

use gokeys_core::{Code, Edit, Key, Replay};

use crate::keymap::{
    code_for, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_RIGHT, KEY_TAB, KEY_UP,
};

/// Largest deletion batch this transport will press inside one key.
pub const MAX_DELETES: u16 = 64;

/// Largest replacement, in UTF-8 bytes, this transport will press for one key.
pub const MAX_TEXT_BYTES: usize = 512;

/// Why a plan was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// The edit wanted to delete more characters than [`MAX_DELETES`].
    TooManyDeletes(u16),
    /// The replacement was longer than [`MAX_TEXT_BYTES`].
    TextTooLong(usize),
    /// The layout has no key for this character: uinput cannot type it.
    Untypeable(char),
    /// The replay key has no stroke: uinput cannot press it.
    UntypeableReplay,
}

/// One key press the virtual device has to emit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    /// `KEY_*` code.
    pub code: u16,
    /// Shift has to be held for this stroke.
    pub shift: bool,
}

/// What the injector has to do for one edit. Borrows the edit's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan<'a> {
    /// Characters to delete before the caret.
    pub deletes: u16,
    /// Text to type at the caret, one stroke per character.
    pub text: &'a str,
    /// The triggering key to press literally afterwards.
    pub replay: Option<Key>,
}

/// The strokes that type `character`, or `None` when the layout lacks it.
pub fn strokes(character: char) -> Option<Stroke> {
    code_for(character).map(|(code, shift)| Stroke { code, shift })
}

/// The stroke that presses `key` literally, for a replay.
pub fn replay_stroke(key: Key) -> Option<Stroke> {
    let (code, shift) = match key.code {
        // A character is re-pressed from the layout, which is why the evdev
        // path can only replay what it can type.
        Code::Char(character) => {
            let (code, shift) = code_for(character)?;
            return Some(Stroke { code, shift });
        }
        Code::Space => return strokes(' '),
        Code::Backspace => (KEY_BACKSPACE, false),
        Code::Return => (KEY_ENTER, false),
        Code::Tab => (KEY_TAB, false),
        Code::Escape => (KEY_ESC, false),
        Code::Left => (KEY_LEFT, false),
        Code::Right => (KEY_RIGHT, false),
        Code::Up => (KEY_UP, false),
        Code::Down => (KEY_DOWN, false),
        // A character is typed from the layout; `Code` is `#[non_exhaustive]`,
        // so anything the core adds later is refused rather than guessed.
        _ => return None,
    };
    Some(Stroke { code, shift })
}

/// Plan an edit, or `Ok(None)` when there is nothing to post.
///
/// The text is validated against the layout before the plan is returned, so a
/// caller that applies a plan never deletes a word and then fails to type it.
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
    if let Some(untypeable) = text.chars().find(|character| strokes(*character).is_none()) {
        return Err(PlanError::Untypeable(untypeable));
    }
    let replay = match replay {
        Replay::No => None,
        Replay::Yes | Replay::YesAndStartNewSession => replay_key,
    };
    if let Some(key) = replay {
        if replay_stroke(key).is_none() {
            return Err(PlanError::UntypeableReplay);
        }
    }
    Ok(Some(Plan {
        deletes: back,
        text,
        replay,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::Ext;

    fn replace(back: u16, text: &str, replay: Replay) -> Edit {
        Edit::Replace {
            back,
            text: text.to_owned(),
            replay,
            ext: Ext::NormalKey,
        }
    }

    #[test]
    fn pass_through_posts_nothing() {
        assert_eq!(plan(&Edit::PassThrough { ext: Ext::None }, None), Ok(None));
    }

    #[test]
    fn ascii_text_becomes_one_stroke_per_character() {
        let edit = replace(3, "uoc", Replay::No);
        let planned = plan(&edit, None).unwrap().unwrap();
        assert_eq!(planned.deletes, 3);
        assert_eq!(planned.text, "uoc");
        assert_eq!(planned.replay, None);
        let codes: Vec<Stroke> = planned.text.chars().filter_map(strokes).collect();
        assert_eq!(
            codes,
            vec![
                Stroke {
                    code: 22,
                    shift: false
                }, // KEY_U
                Stroke {
                    code: 24,
                    shift: false
                }, // KEY_O
                Stroke {
                    code: 46,
                    shift: false
                }, // KEY_C
            ]
        );
    }

    #[test]
    fn vietnamese_output_is_refused_before_anything_is_deleted() {
        // This is the documented limit of the evdev path: uinput presses keys,
        // it does not type text. Refusing keeps the word intact.
        let edit = replace(3, "uố", Replay::No);
        assert_eq!(plan(&edit, None), Err(PlanError::Untypeable('ố')));
    }

    #[test]
    fn characters_outside_the_bmp_are_refused_too() {
        let edit = replace(1, "🇻", Replay::No);
        assert_eq!(plan(&edit, None), Err(PlanError::Untypeable('🇻')));
    }

    #[test]
    fn an_oversized_deletion_batch_is_refused_not_clamped() {
        let edit = replace(MAX_DELETES + 1, "a", Replay::No);
        assert_eq!(
            plan(&edit, None),
            Err(PlanError::TooManyDeletes(MAX_DELETES + 1))
        );
    }

    #[test]
    fn oversized_text_is_refused() {
        let text = "a".repeat(MAX_TEXT_BYTES + 1);
        let edit = replace(0, &text, Replay::No);
        assert_eq!(
            plan(&edit, None),
            Err(PlanError::TextTooLong(MAX_TEXT_BYTES + 1))
        );
    }

    #[test]
    fn a_replay_of_a_character_is_a_layout_stroke() {
        let key = Key::new(Code::Char('w'));
        let edit = replace(1, "u", Replay::Yes);
        let planned = plan(&edit, Some(key)).unwrap().unwrap();
        assert_eq!(planned.replay, Some(key));
        assert_eq!(
            replay_stroke(key),
            Some(Stroke {
                code: 17, // KEY_W
                shift: false
            })
        );
    }

    #[test]
    fn a_replay_of_a_named_key_keeps_it() {
        let key = Key::new(Code::Left);
        let edit = replace(1, "a", Replay::YesAndStartNewSession);
        assert_eq!(plan(&edit, Some(key)).unwrap().unwrap().replay, Some(key));
        assert_eq!(
            replay_stroke(key),
            Some(Stroke {
                code: KEY_LEFT,
                shift: false
            })
        );
    }

    #[test]
    fn an_untypeable_replay_is_refused() {
        let key = Key::new(Code::Unknown(59));
        let edit = replace(1, "a", Replay::Yes);
        assert_eq!(plan(&edit, Some(key)), Err(PlanError::UntypeableReplay));
    }
}
