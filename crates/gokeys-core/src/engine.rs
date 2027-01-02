//! The engine: one keystroke in, one [`Edit`] out.
//!
//! A port of `vKeyHandleEvent` (`Engine.cpp:1314`) and the state it keeps
//! between keys: the in-flight word, the raw keys typed so far (for the
//! restore-if-invalid-word path), the word history (for backspacing into a
//! finished word), and the macro trigger being accumulated.
//!
//! The legacy engine kept all of that in file-scope globals and reported one
//! `vKeyHookState` per key; here it is one `Engine` and one [`Edit`], which is
//! the same contract with the globals made explicit.

use crate::cell::MARK_MASK;
use crate::cell::{
    cell_to_char, char_to_cell, chr_of, is_char_key, is_consonant, is_macro_break_code,
    is_number_key, is_shortcut_end, is_shortcut_opener, is_word_break_code, CAPS_MASK, MAX_BUFF,
    TONEW_MASK,
};
use crate::config::{Config, Language};
use crate::edit::{Edit, Ext, Replay};
use crate::encode::{character_code, unit_char};
use crate::encoding::Encoding;
use crate::key::{Code, Key};
use crate::macro_table::{convert_text, MacroTable};
use crate::tables::{
    KEY_A, KEY_C, KEY_D, KEY_DOT, KEY_E, KEY_F, KEY_G, KEY_J, KEY_K, KEY_LEFT_BRACKET, KEY_N,
    KEY_O, KEY_P, KEY_Q, KEY_R, KEY_RIGHT_BRACKET, KEY_S, KEY_SPACE, KEY_T, KEY_W, KEY_X, KEY_Z,
};

use crate::tables::{
    KEY_DELETE, KEY_DOWN, KEY_ESC, KEY_LEFT, KEY_RETURN, KEY_RIGHT, KEY_TAB, KEY_UP,
};

/// The legacy `HoolCodeState`: what the engine wants the transport to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HookCode {
    /// Let the key through; the OS types it (`vDoNothing`).
    DoNothing,
    /// Replace the last `back` characters (`vWillProcess`).
    WillProcess,
    /// Replace, then replay the key (`vRestore`).
    Restore,
    /// Replace, replay the key, and start a new word (`vRestoreAndStartNewSession`).
    RestoreAndStartNewSession,
    /// Expand a macro (`vReplaceMaro`).
    ReplaceMacro,
}

/// What the engine reports for the key it is holding: the legacy `vKeyHookState`
/// without the parts that stay in the engine.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hook {
    pub(crate) code: HookCode,
    /// `backspaceCount`.
    pub(crate) back: u16,
    /// `newCharCount`.
    pub(crate) new: u16,
    /// `extCode`.
    pub(crate) ext: Ext,
}

impl Default for Hook {
    fn default() -> Self {
        Self {
            code: HookCode::DoNothing,
            back: 0,
            new: 0,
            ext: Ext::None,
        }
    }
}

/// One finished word in the typing history (`_typingStates` entry): its cells
/// and the characters it has on the field.
///
/// The count cannot be read back from the cells — a cell can carry a character
/// and a flag, and a flagged cell types nothing — so it is stored with the word
/// and comes back with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct History {
    cells: Vec<u32>,
    /// Characters each cell puts on the field (0, 1 or 2), so a word taken
    /// back from history knows how wide every cell was.
    widths: Vec<u8>,
    screen: usize,
    /// The keys the word was typed with; empty when unknown (a spilled word, a
    /// shortcut's output). They must be raw keys: the spelling gate puts them
    /// on the field as they are, and a cell with a mark or a tone types nothing.
    keys: Vec<u32>,
}

/// The Vietnamese input engine.
///
/// Deterministic and side-effect free: the same sequence of keys and the same
/// [`Config`] always produce the same [`Edit`]s. The daemon owns one engine per
/// input session; the engine keeps the in-flight word, so it must never be
/// shared across apps without [`Engine::reset`].
#[derive(Clone, Debug)]
pub struct Engine {
    pub(crate) config: Config,
    macros: MacroTable,

    /// `TypingWord`: the word as packed cells. Never cleared, only truncated by
    /// `index`, exactly like the legacy array — a few table lookups read cells
    /// left over from earlier in the word, and the port must see them too.
    pub(crate) word: [u32; MAX_BUFF],
    /// `_index`: cells in the word.
    pub(crate) index: usize,
    /// Characters each cell of the word puts on the field: 0 for a cell whose
    /// character does not exist in the output charset (OpenKey sends U+0000 for
    /// it, this port sends nothing), 1 for a normal cell, 2 where a one-byte
    /// charset packs two characters into one unit. `backspaceCount` counts
    /// cells, the field counts characters, and the two only agree when this is
    /// known per cell.
    widths: [u8; MAX_BUFF],
    /// Cells [`Engine::widths`] is filled for: the word as the field had it
    /// before the current key, which is what `backspaceCount` counts.
    widths_len: usize,
    /// Characters on the field before the word that are not word cells — a
    /// punctuation key or a horn key that broke the word but stayed in the
    /// text. `screen` is their count plus the word's.
    beyond: usize,
    /// Characters of the in-flight word that are on screen right now: the
    /// count of characters the edits so far have put there, kept the way the
    /// host applies them (delete `back`, insert `text`, then the replay). An
    /// edit may delete at most this many, or it eats text before the word — the
    /// legacy bug the clamp in [`Engine::emit`] fixes — and the count is how the
    /// engine knows what is there without owning the text field.
    screen: usize,
    /// [`Engine::screen`] as it was when the current key arrived: what the key's
    /// own edit is allowed to delete.
    screen_before: usize,
    /// Entries in [`Engine::typing_states`] before the current key, and whether
    /// this key took a word back from history.
    history_len: usize,
    restored_history: bool,
    /// The characters the macro trigger found on this key put on the field:
    /// what the expansion replaces. It is not the word's count, which leaves
    /// out the punctuation a trigger may hold (`/tks`).
    macro_back: u16,
    /// `KeyStates`: the raw keys of this word, for restore-if-invalid-word.
    pub(crate) key_states: [u32; MAX_BUFF],
    /// `_stateIndex`.
    pub(crate) state_index: usize,
    /// The keys of this word as pressed. `key_states` loses the key that undoes
    /// a mark (`password` is `pasword` there, as in the legacy); this does not.
    pressed: Vec<u32>,
    /// `_longWordHelper`: cells pushed out of `word` past `MAX_BUFF`.
    pub(crate) long_word: Vec<u32>,
    /// `_typingStates`: finished words, most recent last, each with the number
    /// of characters it has on the field so a word taken back from history
    /// brings its count with it.
    pub(crate) typing_states: Vec<History>,
    /// `_typingStatesData`: the scratch word shared by save and restore.
    pub(crate) typing_states_data: Vec<u32>,
    /// `_specialChar`: punctuation typed since the last word.
    pub(crate) special_char: Vec<u32>,
    /// `_spaceCount`.
    pub(crate) space_count: i32,
    /// `_hasHandledMacro`.
    pub(crate) has_handled_macro: bool,
    /// `_upperCaseStatus`: 1 after `.`, 2 after Return.
    pub(crate) upper_case_status: u8,
    /// `vCheckSpelling`, which the temp-off shortcut flips mid-word.
    pub(crate) spell: bool,
    /// `_useSpellCheckingBefore`: the value to restore.
    pub(crate) spell_before: bool,
    /// `_willTempOffEngine`.
    pub(crate) will_temp_off_engine: bool,
    /// `_hasHandleQuickConsonant`.
    pub(crate) has_handle_quick_consonant: bool,
    /// `hMacroKey`: the keys that may spell a macro trigger.
    pub(crate) macro_key: Vec<u32>,
    /// `hMacroData`: the expansion of the macro that fired.
    pub(crate) macro_out: Vec<u32>,

    /// `tempDisableKey`: the spelling gate is shut for the next transform.
    pub(crate) temp_disable_key: bool,
    /// `_spellingOK`.
    pub(crate) spelling_ok: bool,
    /// `_spellingVowelOK`.
    pub(crate) spelling_vowel_ok: bool,
    /// The keys a word that began with `[` or `{` was typed with, the bracket
    /// first. `key_states` cannot stand in: a transform that consumes a key
    /// takes its state with it, so `[tooi` keeps three states and not four.
    /// Only such a word records its keys.
    pub(crate) bracket_keys: Vec<u32>,
    /// Does the trigger no longer describe the text before the caret? Set when
    /// a backspace takes back text that is not in the trigger (a space, a
    /// previous word), so the next shortcut could fire from the middle of a
    /// word (`5h30`, `/ko`). Cleared by the next key that ends a word.
    pub(crate) macro_blind: bool,
    /// Characters in the last replacement's text that stand *before* the word
    /// on the field. A bracket the split gives back types one, and the word's
    /// count must not include it.
    pub(crate) lead_chars: usize,
    /// Does the word in flight carry a chat stretch? Set when a stretch is
    /// recognised while typing (`dungsss` keeps its tone, `chưaa` keeps its
    /// `a`), so the space does not hand the word back to raw keys, whose
    /// digits and marks are gone by then. Cleared with the word.
    pub(crate) stretch: bool,
    /// The word in flight came from a split bracket word: its reading is the
    /// one the person asked for, and the restore must not throw its keys back
    /// (`[bê]` is not `bee`).
    pub(crate) split_word: bool,
    /// The edit's `back` is already the characters the field has (a bracket
    /// word is replaced by one whose cells do not describe them): `edit_back`
    /// takes it as it is, once.
    exact_back: bool,
    /// The key of the last press and how many times it has been pressed in a
    /// row: a third press of a tone key makes the word a stretch (`dungsss` is
    /// `dúngss`).
    run_key: u16,
    run_len: u8,
    /// A third press of a tone key kept the tone; the word is a stretch only
    /// while the run is still at its end (`necesssary` is not).
    pub(crate) tone_stretch: bool,

    // Scratch the legacy engine kept in globals and reused across the helpers
    // of one key: the vowel span of the current word and the flags the mark
    // helpers report.
    pub(crate) vowel_count: u8,
    pub(crate) vowel_start: u8,
    pub(crate) vowel_end: u8,
    pub(crate) vowel_will_set_mark: u8,
    pub(crate) is_restored_w: bool,
    pub(crate) is_correct: bool,
    pub(crate) is_changed: bool,
    pub(crate) is_checked_grammar: bool,
    pub(crate) key_for_aeo: u16,

    /// `HookState.charData`: character units, `data[0]` rightmost, because the
    /// host pushes them from `newCharCount - 1` down to zero.
    pub(crate) data: [u32; MAX_BUFF],
    pub(crate) hook: Hook,
    /// The history range the last break saved, so a caller that rewrote the
    /// word on the field can drop that entry instead of leaving a restore
    /// behind that no longer describes the text (`forget_last_saved_word`).
    saved: Option<(usize, usize)>,
}

/// The word in flight, for a caller that decides at the word break whether to
/// keep the Vietnamese reading or put the keys back (`gokeys-daemon`'s smart
/// typing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InFlight {
    /// The characters the person pressed for the word, capitals as typed
    /// (`tieengs`, `DDL`).
    pub keys: String,
    /// The characters the field shows for the word right now, in the current
    /// charset (`tiếng`).
    pub composed: String,
    /// Characters the word occupies on the field: what a replacement must
    /// delete. Equal to `composed.chars().count()` unless the count also holds
    /// characters that are not the word's, and a caller that deletes
    /// `on_field` characters must check that first.
    pub on_field: usize,
}

/// The word in flight when `[` or `{` opened it (`[test]`): the field shows the
/// `ơ` that key types in Telex, and the word may be the keys behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BracketWord {
    /// The bracket as typed.
    pub mark: char,
    /// The keys after it, without a closing bracket.
    pub keys: String,
    /// The bracket that closes the word, as typed.
    pub closing: Option<char>,
    /// Characters all of it occupies on the field.
    pub on_field: usize,
}

impl Engine {
    /// A fresh engine with no in-flight word.
    pub fn new(config: Config) -> Self {
        Self {
            spell: config.spell_checking,
            spell_before: config.spell_checking,
            config,
            macros: MacroTable::new(),
            word: [0; MAX_BUFF],
            index: 0,
            widths: [0; MAX_BUFF],
            widths_len: 0,
            beyond: 0,
            screen: 0,
            screen_before: 0,
            history_len: 0,
            restored_history: false,
            macro_back: 0,
            key_states: [0; MAX_BUFF],
            state_index: 0,
            pressed: Vec::new(),
            long_word: Vec::new(),
            typing_states: Vec::new(),
            typing_states_data: Vec::new(),
            special_char: Vec::new(),
            space_count: 0,
            has_handled_macro: false,
            upper_case_status: 0,
            will_temp_off_engine: false,
            has_handle_quick_consonant: false,
            macro_key: Vec::new(),
            macro_out: Vec::new(),
            temp_disable_key: false,
            spelling_ok: false,
            spelling_vowel_ok: false,
            bracket_keys: Vec::new(),
            macro_blind: false,
            lead_chars: 0,
            stretch: false,
            split_word: false,
            exact_back: false,
            run_key: 0,
            run_len: 0,
            tone_stretch: false,
            vowel_count: 0,
            vowel_start: 0,
            vowel_end: 0,
            vowel_will_set_mark: 0,
            is_restored_w: false,
            is_correct: false,
            is_changed: false,
            is_checked_grammar: false,
            key_for_aeo: 0,
            data: [0; MAX_BUFF],
            hook: Hook::default(),
            saved: None,
        }
    }

    /// The active configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Replace the configuration.
    ///
    /// The engine keeps mutable spell-checking state (`vTempOffSpellChecking`
    /// restores the *previous* value on the next session), so the caller should
    /// reset the engine when the method or encoding changes rather than
    /// mid-word.
    pub fn set_config(&mut self, config: Config) {
        self.spell = config.spell_checking;
        self.spell_before = config.spell_checking;
        self.config = config;
    }

    /// The macro table used for word-break expansion.
    pub fn macros(&self) -> &MacroTable {
        &self.macros
    }

    /// Replace the macro table.
    pub fn set_macros(&mut self, macros: MacroTable) {
        self.macros = macros;
    }

    /// Drop the in-flight word. The host calls this on an app or window switch,
    /// on focus loss and after applying a smart-switch language change.
    pub fn reset(&mut self) {
        self.start_new_session();
        self.spell = self.spell_before;
        self.special_char.clear();
        self.typing_states.clear();
        self.typing_states_data.clear();
        self.macro_key.clear();
        self.macro_out.clear();
        self.space_count = 0;
        self.screen = 0;
        self.screen_before = 0;
        self.clear_widths();
        self.history_len = 0;
        self.restored_history = false;
        self.upper_case_status = 0;
        self.will_temp_off_engine = false;
        self.vowel_count = 0;
        self.vowel_will_set_mark = 0;
        self.hook = Hook::default();
    }

    /// Feed one key press and get the edit the transport must apply.
    pub fn feed(&mut self, key: Key) -> Edit {
        self.screen_before = self.screen;
        self.history_len = self.typing_states.len();
        self.restored_history = false;
        let (keycode, caps_status) = match key.code {
            Code::Char(c) => match char_to_cell(c) {
                Some(cell) => (
                    (cell & u32::from(u16::MAX)) as u16,
                    if cell & CAPS_MASK != 0 {
                        1
                    } else if key.caps {
                        2
                    } else {
                        0
                    },
                ),
                // A character no key produces cannot be transformed: it ends the
                // word and the OS types it.
                None => (KEY_ESC, 0),
            },
            Code::Space => (KEY_SPACE, if key.caps { 2 } else { 0 }),
            Code::Backspace => (KEY_DELETE, 0),
            Code::Return => (KEY_RETURN, 0),
            Code::Tab => (KEY_TAB, 0),
            Code::Escape => (KEY_ESC, 0),
            Code::Left => (KEY_LEFT, 0),
            Code::Right => (KEY_RIGHT, 0),
            Code::Up => (KEY_UP, 0),
            Code::Down => (KEY_DOWN, 0),
            Code::Unknown(_) => (KEY_ESC, 0),
        };
        let is_caps = caps_status == 1 || caps_status == 2;
        let other_control_key = key.is_shortcut();

        let edit = if self.config.language == Language::English {
            self.english_mode(keycode, is_caps, other_control_key)
        } else {
            self.key_down(keycode, caps_status, is_caps, other_control_key);
            self.emit()
        };
        self.track_screen(&edit, &key);
        self.track_widths(&edit, &key);
        edit
    }

    /// Keep [`Engine::screen`] equal to what the edit just did to the field.
    ///
    /// The count is the characters the *word being typed* has on the field, so a
    /// key that ends a word puts it back to zero no matter what is on the field:
    /// the separator and the finished word belong to no word, and the next
    /// word's edits must not delete them. Keeping the count running across the
    /// boundary let `b isw` eat the space and give `biứ`.
    ///
    /// A word taken back from history — a backspace over a space, over the
    /// letters after it, over a restored word or a macro, or past the start of a
    /// long word — brings its own count back with it
    /// ([`History::screen`], put back by `restore_last_typing_state`), so
    /// `mus k<<is` edits the word the person sees instead of starting from
    /// zero.
    ///
    /// Every arm ends with the same rule ([`key_on_field`]) for the key the host
    /// types after the edit: a restore or a macro used to leave the finished
    /// word's count for the next word when the key was not a space, so `wz`,
    /// Return and `isw` gave the next word the line break to delete (#288).
    fn track_screen(&mut self, edit: &Edit, key: &Key) {
        // The characters a word that ends with this key has on the field, once
        // the key's own rewrite is applied.
        let mut word_chars: Option<usize> = None;
        match edit {
            // A backspace writes nothing: `restore_last_typing_state` already
            // put the count back when the key took a word from history, and
            // otherwise the host deleted one character of this word.
            //
            // Known case, kept: when the saved count is stale (a bracket ended
            // the word and the entry holds the word before the rewrite), the
            // count is one too high and the next edit can delete a character
            // before the word; `wxaw{<<` is in docs/05 10a. Counting the
            // deleted character instead cured it but left a letter behind when
            // a word came back over `[` or `]` (37 of 200,000 sequences).
            Edit::PassThrough { .. } if matches!(key.code, Code::Backspace) => {
                if !self.restored_history {
                    self.screen = self.screen.saturating_sub(1);
                }
            }
            Edit::PassThrough { .. } => {
                let body = self.screen;
                if key_on_field(&mut self.screen, body, key, true) {
                    word_chars = Some(body);
                }
            }
            Edit::Replace {
                back, text, replay, ..
            } => {
                // The word the edit's own text leaves on the field. A
                // replacement may also type a character that stands before the
                // word — the bracket a split word gives back — and that one is
                // not the word's.
                let lead = std::mem::take(&mut self.lead_chars).min(text.chars().count());
                let finished =
                    self.screen.saturating_sub(usize::from(*back)) + text.chars().count() - lead;
                // A restore finishes the restored word, and the key it replays
                // only ends that word: only `back: 0` punctuation lands after
                // it, and the word after it starts empty.
                let fresh = *replay == Replay::YesAndStartNewSession;
                let body = if fresh { 0 } else { finished };
                self.screen = body;
                // A restore that starts a new session puts the word on the
                // field and ends it there: punctuation is not in the word, so
                // `key_on_field` says no, and the entry would keep the count
                // the restore replaced. The word the comma put back has its own
                // characters (`market`, not the `mảket` it replaced), and the
                // next restore must not delete one more (`mmarkets`).
                let ended =
                    *replay != Replay::No && key_on_field(&mut self.screen, body, key, !fresh);
                if ended || fresh {
                    word_chars = Some(finished);
                }
            }
            Edit::Macro {
                back, text: insert, ..
            } => {
                let body = self.screen.saturating_sub(usize::from(*back)) + insert.chars().count();
                self.screen = body;
                if key_on_field(&mut self.screen, body, key, true) {
                    word_chars = Some(body);
                }
            }
        }

        // `save_word` ran before the key's own rewrite was rendered, so a word
        // it saved with this key gets the count the field has after it. (A word
        // that spilled into several entries keeps the per-entry counts, which
        // add up to the same number.)
        if let Some(chars) = word_chars {
            if self.typing_states.len() == self.history_len + 1 {
                if let Some(entry) = self.typing_states.last_mut() {
                    entry.screen = chars;
                }
            }
        }
    }

    /// Characters one cell puts on the field (0, 1 or 2).
    ///
    /// The field counts characters, not bytes: a one-byte charset writes a
    /// packed unit as two bytes, but the transport makes one character of it, so
    /// a cell is one character there. Only the Unicode compound table puts a
    /// second character on the field (the combining mark).
    fn cell_width(&self, cell: u32) -> u8 {
        let unit = self.get_character_code(cell);
        if unit_char(unit).is_none() {
            return 0;
        }
        if self.config.encoding == Encoding::UnicodeCompound {
            let (_, second) = self.config.encoding.typed(unit);
            if second.is_some() {
                return 2;
            }
        }
        1
    }

    /// Keep [`Engine::widths`] right for a key that types or deletes on its own
    /// (an edit's units are recorded in [`Engine::record_widths`]).
    fn track_widths(&mut self, edit: &Edit, key: &Key) {
        match edit {
            Edit::PassThrough { .. } => match key.code {
                Code::Char(_) => {
                    if self.index > self.widths_len {
                        // The host typed the character and the word grew: one
                        // cell, one character.
                        self.widths[self.index - 1] = 1;
                        self.widths_len = self.index;
                    } else {
                        // A character that stayed out of the word (the host
                        // typed a break key the engine passed through).
                        self.beyond += 1;
                    }
                }
                Code::Backspace => {
                    if !self.restored_history {
                        self.widths_len = self.widths_len.min(self.index);
                    }
                }
                Code::Space => self.clear_widths(),
                _ => self.clear_widths(),
            },
            Edit::Replace { replay, .. } | Edit::Macro { replay, .. } => {
                // `record_widths` ran inside `emit`. A key that ends the word
                // (the replay of the space after a restore, a new session after
                // `RestoreAndStartNewSession`) leaves nothing in flight, so the
                // widths go with the word.
                let ends_word = *replay != Replay::No
                    && matches!(key.code, Code::Space | Code::Return | Code::Tab);
                if ends_word && matches!(key.code, Code::Space) {
                    self.clear_widths();
                } else if ends_word || self.index == 0 {
                    // The edit typed characters that are not a word (a break
                    // key the engine re-sent): they are on the field before the
                    // next word.
                    self.widths_len = 0;
                    self.beyond = self.screen;
                }
            }
        }
    }

    /// Record the widths of the cells an edit rewrote from the characters it
    /// really put on the field: the cells that carry no character come first (a
    /// merge leaves its head cell without one), then one character per cell.
    ///
    /// Counting the edit's own text keeps the sum equal to what is on the field
    /// on every path — the restore path renders raw key cells, whose characters
    /// the table cannot spell, and a cell whose character misses from the
    /// output charset types nothing.
    ///
    /// `replayed` is the cell a `vRestore` edit re-inserted after its units were
    /// built: the host types the key again, so it is the last cell and types one
    /// character, but the edit's own text does not cover it. Counting it in the
    /// span let the `vRestore` cell's width fall on the character before it and
    /// later edits left one letter behind (`WiaarASD` kept `ỉ`).
    fn record_widths(&mut self, chars: usize, replayed: bool) {
        let new = (self.hook.new as usize).min(MAX_BUFF);
        let trailing = usize::from(replayed);
        if new == 0 {
            self.widths_len = self.index;
        } else {
            let start = self.index.saturating_sub(new + trailing);
            let zeros = new.saturating_sub(chars.min(new));
            for j in 0..new {
                self.widths[start + j] = if j < zeros { 0 } else { 1 };
            }
        }
        for j in self.index.saturating_sub(trailing)..self.index {
            self.widths[j] = 1;
        }
        self.widths_len = self.index;
    }

    /// The current word's widths as saved with its history entry: the recorded
    /// ones, and one character for a cell this key added and has not rendered.
    fn word_widths(&self) -> Vec<u8> {
        (0..self.index)
            .map(|i| {
                if i < self.widths_len {
                    self.widths[i]
                } else {
                    1
                }
            })
            .collect()
    }

    /// Drop the widths of a word that is no longer in flight.
    fn clear_widths(&mut self) {
        self.widths_len = 0;
        self.beyond = 0;
    }

    /// Characters the last `back` cells of the word had on the field before the
    /// current key (the current key may already have rewritten the word).
    fn back_chars(&self, back: u16) -> usize {
        if back == 0 {
            return 0;
        }
        let back = back as usize;
        let n = back.min(self.widths_len);
        let inside: usize = (self.widths_len - n..self.widths_len)
            .map(|i| usize::from(self.widths[i]))
            .sum();
        // A key may count characters typed before this word (`[isw`: the
        // bracket the host typed is on the field but is not a word cell); each
        // of those is one character, and there are `beyond` of them.
        inside + (back - n).min(self.beyond)
    }

    /// The characters a run of units puts on the field.
    ///
    /// A unit that types nothing (a flagged cell with no `keyCodeToCharacter`
    /// entry) counts zero; a one-byte charset packs two characters into one
    /// unit, and both are on the field.
    fn field_chars(&self, units: &[u32]) -> usize {
        units
            .iter()
            .map(|unit| usize::from(self.cell_width(*unit)))
            .sum()
    }

    /// The legacy `vKeyHandleEvent` for one KeyDown, minus the host plumbing.
    fn key_down(&mut self, keycode: u16, caps_status: u8, is_caps: bool, other_control_key: bool) {
        let word_break = is_word_break(keycode);
        // A shifted digit types a character (`!`, `)`) and also ends the word;
        // the legacy leaves it out of its break set, which is the one place
        // this port restores a word where OpenKey does not.
        let shifted_digit = is_number_key(keycode) && caps_status == 1;

        if shifted_digit
            || other_control_key
            || word_break
            || (self.index == 0 && is_number_key(keycode))
        {
            self.on_word_break(keycode, is_caps, shifted_digit);
        } else if keycode == KEY_SPACE {
            self.on_space();
        } else if keycode == KEY_DELETE {
            self.on_delete();
        } else {
            self.on_key(keycode, is_caps);
        }

        // A mark that opens what it types is beside the shortcut, not part of
        // it: `(ko` is the trigger `ko`.
        if self.config.use_macro && is_shortcut_opener(keycode, caps_status == 1) {
            self.macro_key.clear();
        }
    }

    /// The legacy BREAK BRANCH: punctuation, digits without numbers, arrows,
    /// modifiers held, and the first digit of a word.
    fn on_word_break(&mut self, keycode: u16, is_caps: bool, shifted_digit: bool) {
        self.hook.code = HookCode::DoNothing;
        self.hook.back = 0;
        self.hook.new = 0;
        self.hook.ext = Ext::WordBreak;

        if self.split_bracket_word(HookCode::RestoreAndStartNewSession) {
            // A bracket before a word that cannot start with `ơ`: the mark and
            // the word are on the field separately now.
        } else if self.config.use_macro
            && is_shortcut_end(keycode, shifted_digit)
            && !self.has_handled_macro
            && self.find_macro()
        {
            self.hook.code = HookCode::ReplaceMacro;
            self.hook.back = self.macro_key.len() as u16;
            self.macro_back = self.trigger_chars();
            self.has_handled_macro = true;
        } else if (self.config.quick_start_consonant || self.config.quick_end_consonant)
            && !self.temp_disable_key
            && is_macro_break_code(keycode)
        {
            self.check_quick_consonant();
        } else if self.config.restore_if_wrong_spelling && (is_word_break(keycode) || shifted_digit)
        {
            if !self.temp_disable_key && self.spell {
                self.check_spelling(true);
            }
            if self.temp_disable_key
                && !self.check_restore_if_wrong_spelling(HookCode::RestoreAndStartNewSession)
            {
                self.hook.code = HookCode::DoNothing;
            }
        }

        if !is_char_key(keycode) {
            // Not a character key: the word history belongs to the text field.
            self.special_char.clear();
            self.typing_states.clear();
        } else {
            if self.space_count > 0 {
                self.save_word_spaces();
                self.space_count = 0;
            } else {
                self.save_word();
            }
            // Caps Lock makes no mark of a digit.
            let shifted = shifted_digit || (is_caps && !is_number_key(keycode));
            self.special_char.push(u32::from(keycode) | caps(shifted));
            self.hook.ext = Ext::NormalKey;
        }

        if self.hook.code == HookCode::DoNothing {
            self.start_new_session();
            self.spell = self.spell_before;
            self.will_temp_off_engine = false;
        } else if self.hook.code == HookCode::ReplaceMacro || self.has_handle_quick_consonant {
            self.index = 0;
        }

        if self.config.use_macro {
            if is_char_key(keycode) {
                self.macro_key.push(u32::from(keycode) | caps(is_caps));
            } else {
                self.macro_key.clear();
            }
        }

        if self.config.upper_case_first_char {
            self.upper_case_status = if keycode == KEY_DOT {
                1
            } else if keycode == KEY_RETURN {
                2
            } else {
                0
            };
        }
    }

    /// The SPACE branch: the word ends, a macro may fire, and the word is saved.
    fn on_space(&mut self) {
        if !self.temp_disable_key && self.spell {
            self.check_spelling(true);
        }

        if self.split_bracket_word(HookCode::Restore) {
            self.space_count += 1;
        } else if self.config.use_macro && !self.has_handled_macro && self.find_macro() {
            self.hook.code = HookCode::ReplaceMacro;
            self.hook.back = self.macro_key.len() as u16;
            self.macro_back = self.trigger_chars();
            self.space_count += 1;
            self.has_handled_macro = true;
        } else if (self.config.quick_start_consonant || self.config.quick_end_consonant)
            && !self.temp_disable_key
            && self.check_quick_consonant()
        {
            self.space_count += 1;
        } else if self.config.restore_if_wrong_spelling
            && self.temp_disable_key
            && !self.has_handled_macro
        {
            if !self.check_restore_if_wrong_spelling(HookCode::Restore) {
                self.hook.code = HookCode::DoNothing;
            }
            self.space_count += 1;
        } else {
            self.hook.code = HookCode::DoNothing;
            self.space_count += 1;
        }

        if self.config.use_macro {
            self.macro_key.clear();
        }
        if self.config.upper_case_first_char && self.upper_case_status == 1 {
            self.upper_case_status = 2;
        }
        if self.space_count == 1 {
            if self.special_char.is_empty() {
                self.save_word();
            } else {
                self.save_special_char();
            }
        }
        self.spell = self.spell_before;
        self.will_temp_off_engine = false;
    }

    /// The DELETE branch: backspace inside the engine's own word history.
    fn on_delete(&mut self) {
        self.hook.code = HookCode::DoNothing;
        self.hook.ext = Ext::DeleteKey;
        // The keys a bracket word was typed with no longer describe the word
        // on the field once a backspace has eaten one of them.
        self.bracket_keys.clear();

        if !self.special_char.is_empty() {
            if self.special_char.pop().is_some() {
                // The host deletes that character, so the key leaves the
                // trigger with it (`/<tks ` must not find `/tks`).
                self.macro_key.pop();
            }
            // A word still in flight is not taken back: only a word that this
            // `]`/`}` followed was saved, and only that one comes back. Behind
            // a bracket the word in flight is the split's own (`[bee]`), and
            // taking it back would type the raw keys beside the field again.
            if self.special_char.is_empty() && self.index == 0 {
                self.restore_last_typing_state();
            }
        } else if self.space_count > 0 {
            self.space_count -= 1;
            if self.space_count == 0 {
                self.restore_last_typing_state();
            }
        } else {
            if self.state_index > 0 {
                self.state_index -= 1;
            }
            self.pressed.pop();
            if self.index > 0 {
                self.index -= 1;
                if !self.long_word.is_empty() {
                    // Refill the front of the buffer from the spilled word.
                    for i in (1..MAX_BUFF).rev() {
                        self.word[i] = self.word[i - 1];
                    }
                    self.word[0] = self.long_word.pop().unwrap_or(0);
                    self.index += 1;
                }
                if self.spell {
                    self.check_spelling(false);
                }
            }
            if self.config.use_macro && !self.macro_key.is_empty() {
                self.macro_key.pop();
            }

            self.hook.back = 0;
            self.hook.new = 0;
            self.hook.ext = Ext::DeleteKey;
            if self.index == 0 {
                self.start_new_session();
                self.special_char.clear();
                self.restore_last_typing_state();
            } else {
                self.check_grammar(1);
            }
        }
    }

    /// START AND CHECK KEY: every ordinary character key.
    fn on_key(&mut self, keycode: u16, is_caps: bool) {
        if keycode == self.run_key {
            self.run_len = self.run_len.saturating_add(1);
        } else {
            self.run_key = keycode;
            self.run_len = 1;
        }
        if self.index == 0 {
            // A new word: it is the person's own typing again.
            self.split_word = false;
        }
        if self.special_char.is_empty() {
            // Nothing is beside the word any more — the bracket beside a split
            // word was taken back, or no slot was made for one — so the word
            // now in flight is the person's own typing too, and its spelling is
            // checked like any other word's (`[note <s` is `[notes`).
            self.split_word = false;
        }
        if self.will_temp_off_engine {
            self.hook.code = HookCode::DoNothing;
            self.hook.ext = Ext::NormalKey;
            return;
        }

        // Does the word start at the caret? Characters typed before it that end
        // a word (`.` `,` `) sit between a separator and the caret, so the
        // bracket is the first character of a word; one that does not (`1[a`)
        // is a character beside the word, and the bracket is left alone.
        // Does the word start at the caret? A space or a punctuation that just
        // ended a word is already set aside (`space_count`, `special_char`),
        // and so is any word still in flight: what is left is a bracket after
        // one word, which starts a word of its own (`a [ko` is `a [không`).
        // A space ends the word but leaves its cells in `index` until this key
        // clears them, so the space counts as the start of a word too.
        // A space ends the word at the caret without clearing its cells; the
        // word this key starts is still the first of the field's run (`a [ko`).
        let starts_after_a_space = self.space_count > 0;
        let word_was_empty = self.index == 0 || starts_after_a_space;
        let field_starts_here = self.word_starts_here() || starts_after_a_space;

        if starts_after_a_space {
            self.hook.back = 0;
            self.hook.new = 0;
            self.hook.ext = Ext::None;
            self.start_new_session();
            self.save_word_spaces();
            self.space_count = 0;
        } else if !self.special_char.is_empty() {
            self.save_special_char();
        }

        self.insert_state(keycode, is_caps);

        if !self.is_special_key(keycode) || self.temp_disable_key {
            // A third press of the same key in a row, after the second took
            // the tone off, is a stretch (`dungsss` is `dúngss`).
            if self.temp_disable_key && self.run_len == 3 && self.run_key == keycode {
                self.hook.code = HookCode::DoNothing;
                self.hook.back = 0;
                self.hook.new = 0;
                self.hook.ext = Ext::NormalKey;
                self.insert_key(keycode, is_caps, true);
                // The early return skips the bracket bookkeeping at the end of
                // this function, and a bracket word is re-typed from those
                // keys: without this one the split loses a letter (`[www.a`).
                if !self.bracket_keys.is_empty() && self.bracket_keys.len() < MAX_BUFF {
                    self.bracket_keys.push(u32::from(keycode) | caps(is_caps));
                }
                self.keep_stretched_tone(keycode);
                return;
            }
            if self.config.quick_telex && self.is_quick_telex_key(keycode) {
                self.handle_quick_telex(keycode, is_caps);
                return;
            }
            self.hook.code = HookCode::DoNothing;
            self.hook.back = 0;
            self.hook.new = 0;
            self.hook.ext = Ext::NormalKey;
            self.insert_key(keycode, is_caps, true);
        } else if self.config.use_macro
            && is_shortcut_end(keycode, false)
            && !self.has_handled_macro
            && self.find_macro()
        {
            // `]` and `}` are the `ư` key and a shortcut end at once: a trigger
            // that ends there expands (`ko]` is `không]`), and one that does not
            // still types the word.
            self.hook.code = HookCode::ReplaceMacro;
            self.hook.back = self.macro_key.len() as u16;
            self.macro_back = self.trigger_chars();
            self.has_handled_macro = true;
        } else {
            self.hook.code = HookCode::DoNothing;
            self.hook.ext = Ext::NormalKey;
            self.handle_main_key(keycode, is_caps);
        }

        // `!IS_KEY_D(data)`: the *method's* `d` key, which in VNI is the digit
        // `9`, not the letter. Testing the letter skipped the grammar pass on a
        // plain `d` in VNI, so `o1ad` kept the tone on the `o`.
        if !self.config.free_mark && !self.is_key_d(keycode) {
            if self.hook.code == HookCode::DoNothing {
                self.check_grammar(-1);
            } else {
                self.check_grammar(0);
            }
        }

        if self.hook.code == HookCode::Restore {
            self.insert_key(keycode, is_caps, true);
            self.state_index = self.state_index.saturating_sub(1);
        }

        if self.config.use_macro {
            if self.hook.code == HookCode::DoNothing {
                self.macro_key.push(u32::from(keycode) | caps(is_caps));
            } else if matches!(self.hook.code, HookCode::WillProcess | HookCode::Restore) {
                for _ in 0..self.hook.back {
                    self.macro_key.pop();
                }
                let start = self.index.saturating_sub(self.hook.back as usize);
                for i in start..start + self.hook.new as usize {
                    if let Some(cell) = self.word.get(i) {
                        self.macro_key.push(*cell);
                    }
                }
                if self.hook.back == 0 && self.hook.new == 0 {
                    // The hook rewrote nothing and the key only joined the
                    // word (`dúng` + `s` of a stretch): it is on the field as
                    // typed, so it is part of the trigger too.
                    self.macro_key.push(u32::from(keycode) | caps(is_caps));
                }
            }
        }

        if self.config.upper_case_first_char {
            if self.index == 1 && self.upper_case_status == 2 {
                self.upper_case_first_character();
            }
            self.upper_case_status = 0;
        }

        if is_bracket_key(keycode)
            && (is_bracket_key(chr_of(self.data[0]))
                || matches!(
                    self.config.method,
                    crate::Method::SimpleTelex1 | crate::Method::SimpleTelex2
                ))
        {
            let replaced = if self.hook.code == HookCode::WillProcess {
                self.hook.back as usize
            } else {
                0
            };
            if self.index > replaced {
                self.index -= 1;
                self.save_word();
            }
            self.index = 0;
            self.temp_disable_key = false;
            self.state_index = 0;
            self.pressed.clear();
            self.hook.ext = Ext::NormalKey;
            self.special_char.push(u32::from(keycode) | caps(is_caps));
        }

        // A word the `ơ` key opens is typed twice: the keys are kept as they
        // are, so the word behind the bracket can be typed again (`[tooi`).
        // Only when the `ơ` key really typed a `ơ`: Simple Telex keeps `[` as
        // a bracket, and typing it again would give `[[a`.
        if keycode == KEY_LEFT_BRACKET {
            // Telex turns the key into a standalone `ơ`; VNI keeps the bracket
            // as a cell of the word (`[d9a6y` is `[đây`); Simple Telex passes
            // it through, and then there is nothing to split.
            let in_the_word =
                (self.index == 1 && self.chr(0) == KEY_O && self.cell(0) & TONEW_MASK != 0)
                    || (self.index >= 1 && chr_of(self.cell(0)) == KEY_LEFT_BRACKET);
            self.bracket_keys.clear();
            // The cells of a word a space just ended are still `word` until
            // this key clears them, so the space counts as the start of the
            // word this bracket opens (`a [ko` is `a [không`).
            if field_starts_here && word_was_empty && in_the_word {
                self.bracket_keys.push(u32::from(keycode) | caps(is_caps));
            }
        } else if !self.bracket_keys.is_empty() && self.bracket_keys.len() < MAX_BUFF {
            self.bracket_keys.push(u32::from(keycode) | caps(is_caps));
        }
    }

    /// The English-mode path (`vEnglishMode`): macros may expand on a word
    /// break, nothing is transformed.
    ///
    /// The legacy host called the matcher only when `vUseMacro` *and*
    /// `vUseMacroInEnglishMode` were both on (`mac:OpenKey.mm:673`,
    /// `win:OpenKey.cpp:566`); with either off, English mode is a plain
    /// pass-through and no trigger is accumulated.
    fn english_mode(&mut self, keycode: u16, is_caps: bool, other_control_key: bool) -> Edit {
        self.hook.code = HookCode::DoNothing;
        if !(self.config.use_macro && self.config.use_macro_in_english_mode) {
            self.macro_key.clear();
            self.will_temp_off_engine = false;
            return self.emit();
        }
        if other_control_key && !is_caps {
            self.macro_key.clear();
            self.will_temp_off_engine = false;
        } else if keycode == KEY_SPACE || is_shortcut_end(keycode, is_caps) {
            // The same ends as Vietnamese mode: a shortcut completes on the
            // space, on Return, on Tab and on the punctuation a word ends on,
            // and the end key is typed after the expansion.
            // A space fires as it always did; the ends this port added (Return,
            // Tab, the punctuation) only fire when the trigger starts at a
            // boundary the engine knows, or `s`, Space, Backspace, `1k` would
            // expand from the middle of `s1k`.
            let trusted = !self.macro_blind || keycode == KEY_SPACE;
            if trusted && !self.has_handled_macro && self.find_macro() {
                self.hook.code = HookCode::ReplaceMacro;
                self.hook.back = self.macro_key.len() as u16;
                self.macro_back = self.trigger_chars();
            }
            if !trusted {
                // The keys began inside a word a backspace had already joined
                // the caret to; they cannot be a trigger, and the keys after
                // this end start a new one.
                self.macro_key.clear();
            }
            // Punctuation stays on the field beside the shortcut, so it is
            // still part of the text before the caret: `/tks` is a trigger and
            // `/h` is not the trigger `h`. A line break or a tab is not a
            // character and starts a new context.
            if is_char_key(keycode) {
                self.macro_key.push(u32::from(keycode) | caps(is_caps));
            } else {
                self.macro_key.clear();
            }
            self.macro_blind = false;
            self.will_temp_off_engine = false;
        } else if keycode == KEY_DELETE {
            if self.macro_key.pop().is_none() {
                self.will_temp_off_engine = false;
                // The key deleted a character that was not in the trigger (a
                // space, a word typed before it), so the trigger no longer
                // describes the text before the caret.
                self.macro_blind = true;
            }
        } else if is_word_break(keycode) && !is_char_key(keycode) {
            // An arrow starts a new context: the keys before it are not the
            // text before the caret, so they cannot be a trigger (`ko`, Tab,
            // `a`, two backspaces and Space must not expand `ko` across the
            // tab).
            self.macro_key.clear();
            self.will_temp_off_engine = false;
        } else if !self.will_temp_off_engine {
            self.macro_key.push(u32::from(keycode) | caps(is_caps));
        }
        if is_shortcut_opener(keycode, is_caps) {
            self.macro_key.clear();
        }
        self.emit()
    }

    /// Turn the hook into the edit the transport applies.
    fn emit(&mut self) -> Edit {
        match self.hook.code {
            HookCode::DoNothing => Edit::PassThrough { ext: self.hook.ext },
            code => {
                if code == HookCode::ReplaceMacro {
                    let text = self.render(self.macro_out.clone().iter().copied());
                    // The trigger is on the field exactly as it was typed, so
                    // its own characters are deleted — not the word's count,
                    // which leaves out a trigger's punctuation and a digit that
                    // starts a line.
                    let back = self.macro_back;
                    // The expansion replaces the trigger, so the trigger is no
                    // longer on the field and must not fire again: keys typed
                    // before it (`ko` then `p p`) made the next break expand
                    // `ko` a second time and delete the `-` (`khôngkhông`). The
                    // break key that ended the trigger is still on the field and
                    // stays.
                    let trigger = usize::from(self.hook.back).min(self.macro_key.len());
                    self.macro_key.drain(..trigger);
                    // The shortcut was handled for this key; the word after the
                    // break starts empty, so the next one may expand too (`ko`,
                    // Return, `ko`, Space is a list, not every other line).
                    self.has_handled_macro = false;
                    return Edit::Macro {
                        back,
                        text,
                        replay: Replay::Yes,
                        ext: self.hook.ext,
                    };
                }
                let replay = if code == HookCode::Restore {
                    Replay::Yes
                } else if code == HookCode::RestoreAndStartNewSession {
                    Replay::YesAndStartNewSession
                } else {
                    Replay::No
                };
                // `start_new_session` zeroes the hook, so the edit has to be
                // built first: doing it the other way round sent
                // `back: 0, text: ""` and left the misspelt word on screen
                // (`work.` stayed `ửok.` instead of becoming `work.`).
                let text = self.render_units();
                let exact = std::mem::take(&mut self.exact_back);
                let back = if exact {
                    self.hook.back
                } else {
                    self.edit_back(self.hook.back)
                };
                let ext = self.hook.ext;
                self.record_widths(text.chars().count(), code == HookCode::Restore);
                if code == HookCode::RestoreAndStartNewSession {
                    // The host replays the key after the replacement, so the
                    // word it replays into starts empty.
                    self.start_new_session();
                }
                Edit::Replace {
                    // Never delete past the start of the word: a bare horn key
                    // (`}`, `[`, `w`) on a one-letter word counts the cell it is
                    // about to type, and the legacy app then ate the character
                    // before the word. The word itself is unaffected.
                    back,
                    text,
                    replay,
                    ext,
                }
            }
        }
    }

    /// The `backspaceCount` an edit gets: the characters the cells it deletes
    /// really have on the field, and never more than the word has there.
    ///
    /// The legacy counts cells, and the two differ exactly where a cell puts no
    /// character on the field: `vweer` leaves the `ư` cell with no character in
    /// the output charset, OpenKey sends a U+0000 for it (OpenKey.mm:448) so its
    /// later count of two matches the field, and this port sends nothing — so
    /// the count has to come from the widths or the next key deletes a letter
    /// of the word before it (`twofor` gave `ổ` for `tổ`).
    fn edit_back(&self, back: u16) -> u16 {
        if self.exact_back {
            return back;
        }
        self.back_chars(back).min(self.screen_before) as u16
    }

    /// Render `newCharCount` units, left to right, into a fresh string.
    ///
    /// The count comes from `data`, which holds `MAX_BUFF` cells; a caller that
    /// counted one character too many (a word filled to the brim taking a
    /// quick-consonant rewrite) would read past it, so the loop is bounded here
    /// as well as at every place the count is computed.
    fn render_units(&mut self) -> String {
        let count = (self.hook.new as usize).min(MAX_BUFF);
        let mut text = String::with_capacity(count + 1);
        for i in (0..count).rev() {
            if let Some(c) = unit_char(self.data[i]) {
                text.push(c);
            }
        }
        text
    }

    fn render(&mut self, units: impl Iterator<Item = u32>) -> String {
        units.filter_map(unit_char).collect()
    }

    // ---- word buffer ----------------------------------------------------

    pub(crate) fn cell(&self, i: usize) -> u32 {
        // The legacy arrays were read past `_index` (stale cells) and, on a few
        // wrapped index expressions, past their end (zeros in `.bss`). Reading
        // zero out of range reproduces the second case without unsafe code.
        self.word.get(i).copied().unwrap_or(0)
    }

    pub(crate) fn chr(&self, i: usize) -> u16 {
        chr_of(self.cell(i))
    }

    pub(crate) fn set_cell(&mut self, i: usize, cell: u32) {
        if let Some(slot) = self.word.get_mut(i) {
            *slot = cell;
        }
    }

    #[doc(hidden)]
    /// Cells in the current word, for tests.
    #[doc(hidden)]
    pub fn debug_index(&self) -> usize {
        self.index
    }

    fn set_key_data(&mut self, index: usize, keycode: u16, is_caps: bool) {
        if index < MAX_BUFF {
            self.word[index] = u32::from(keycode) | caps(is_caps);
        }
    }

    /// `insertKey`: append a key cell, spilling the front of the word when the
    /// buffer is full, then re-run the spelling gate.
    pub(crate) fn insert_key(&mut self, keycode: u16, is_caps: bool, check: bool) {
        if self.index >= MAX_BUFF {
            self.long_word.push(self.word[0]);
            for i in 0..MAX_BUFF - 1 {
                self.word[i] = self.word[i + 1];
            }
            self.set_key_data(self.index - 1, keycode, is_caps);
        } else {
            self.set_key_data(self.index, keycode, is_caps);
            self.index += 1;
        }

        if self.spell && check {
            self.check_spelling(false);
        }

        // `d` is allowed after a consonant; the legacy read past the buffer here
        // and saw zeros, which the consonant test accepts.
        if keycode == KEY_D && self.index >= 2 && is_consonant(chr_of(self.cell(self.index - 2))) {
            self.temp_disable_key = false;
        }
    }

    fn insert_state(&mut self, keycode: u16, is_caps: bool) {
        let cell = u32::from(keycode) | caps(is_caps);
        if self.state_index >= MAX_BUFF {
            for i in 0..MAX_BUFF - 1 {
                self.key_states[i] = self.key_states[i + 1];
            }
            self.key_states[self.state_index - 1] = cell;
        } else {
            self.key_states[self.state_index] = cell;
            self.state_index += 1;
        }
        if self.pressed.len() >= MAX_BUFF {
            self.pressed.remove(0);
        }
        self.pressed.push(cell);
    }

    // ---- history --------------------------------------------------------

    fn save_word(&mut self) {
        let from = self.typing_states.len();
        self.save_word_entries();
        self.saved = Some((from, self.typing_states.len()));
    }

    /// The word in flight, for a caller that decides at the word break whether
    /// to keep the Vietnamese reading or put the keys back.
    ///
    /// `None` when nothing is in flight, when the word was just expanded as a
    /// shortcut (its keys are gone and the field holds the expansion), and when
    /// its keys are not fully known: a bracket word keeps them in
    /// `bracket_keys`, and this does not guess at them.
    ///
    /// Reads only; the caller puts its answer on the field itself. Allocates
    /// the two strings, and only when there is a word.
    pub fn in_flight(&mut self) -> Option<InFlight> {
        if self.index == 0
            || !self.bracket_keys.is_empty()
            || self.hook.code == HookCode::ReplaceMacro
        {
            return None;
        }
        let keys: String = self
            .pressed
            .iter()
            .filter_map(|cell| cell_to_char(*cell))
            .collect();
        let cells: Vec<u32> = (0..self.index)
            .map(|i| self.get_character_code(self.word[i]))
            .collect();
        Some(InFlight {
            keys,
            composed: self.render(cells.into_iter()),
            on_field: self.screen,
        })
    }

    /// The word in flight, when a bracket opened it and it is not a word that
    /// starts with `ơ` (`[n` is `ơn`). [`Engine::in_flight`] does not give these.
    ///
    /// `closes` says that the next key closes the bracket: then it was one, whatever
    /// the letters in it spell (`[fix]`).
    pub fn bracket_word(&mut self, closes: bool) -> Option<BracketWord> {
        let bracket_keys = self.bracket_keys.clone();
        let (first, rest) = bracket_keys.split_first()?;
        let mark = cell_to_char(*first).filter(|mark| matches!(mark, '[' | '{'))?;
        let mut keys: String = rest.iter().filter_map(|cell| cell_to_char(*cell)).collect();
        let closing = keys.chars().last().filter(|c| matches!(c, ']' | '}'));
        if closing.is_some() {
            keys.pop();
        }
        // The closing bracket is a cell too, the `ư` it types.
        let cells = self.index - usize::from(closing.is_some()).min(self.index);
        // `[owr`: the word has an `ơ` of its own, so the bracket did not type it.
        let own_horn = keys
            .get(..2)
            .is_some_and(|start| start.eq_ignore_ascii_case("ow"));
        if cells == 0 || (!closes && !keys.is_empty() && !own_horn && self.is_horned_word(cells)) {
            return None;
        }
        Some(BracketWord {
            mark,
            keys,
            closing,
            on_field: self.screen,
        })
    }

    /// Is the `ơ` an opening bracket typed still the word's first cell, and the
    /// first `cells` cells a word? `ơi` and `ơm` stretched (`[iii`, `[fmmm`) are such words too, and
    /// the shortest of them is two cells.
    fn is_horned_word(&mut self, cells: usize) -> bool {
        chr_of(self.cell(0)) == KEY_O
            && self.cell(0) & TONEW_MASK != 0
            && (self.spelling_accepts(cells) || self.is_stretched_over(2, 2, false))
    }

    /// Drop every word the engine could restore: the caller has put other text
    /// on the field in place of the word the last break saved.
    ///
    /// The saved word's count no longer describes the field, and the word still
    /// in the buffer would compose on top of text it does not describe (a mark
    /// typed after a Backspace over the separator appended instead of
    /// rewriting). Dropping only that one entry is not enough: the Backspaces
    /// that follow then bring back the *previous* word with a count written for
    /// a caret the rewritten word is standing on, and the edit after them
    /// deletes text from the word before it (`ticket test`, Backspaces, `st`
    /// gave `tickst`; `verifier #438` item 1). So the whole restore chain goes:
    /// after a correction, typing Backspace into an earlier word no longer
    /// restores that word for editing until new words are typed.
    ///
    /// The separator stays: it is still on the field, so the Backspace over it
    /// is the person's key, and it deletes one character and nothing else.
    pub fn forget_last_saved_word(&mut self) {
        let Some((_, to)) = self.saved.take() else {
            return;
        };
        if to != self.typing_states.len() {
            // A newer save is the field's; nothing of this one can come back.
            return;
        }
        self.typing_states.clear();
        self.typing_states_data.clear();
        self.index = 0;
        self.state_index = 0;
        self.pressed.clear();
        self.screen = 0;
        self.screen_before = 0;
        self.long_word.clear();
        self.bracket_keys.clear();
    }

    fn save_word_entries(&mut self) {
        if self.hook.code == HookCode::ReplaceMacro {
            // The macro output is what the field will show, so its characters
            // are the count; the typed keys are replaced by it.
            let cells = self.macro_out.clone();
            self.push_history_chunks(&cells);
            return;
        }

        if self.index == 0 {
            return;
        }
        if !self.long_word.is_empty() {
            let spilled = std::mem::take(&mut self.long_word);
            let mut head = 0;
            for chunk in spilled.chunks(MAX_BUFF) {
                let widths = self.widths_of(chunk);
                head += self.field_chars(chunk);
                self.push_history(History {
                    cells: chunk.to_vec(),
                    widths,
                    screen: self.field_chars(chunk),
                    keys: Vec::new(),
                });
            }
            self.push_history(History {
                cells: self.word[..self.index].to_vec(),
                widths: self.word_widths(),
                // The word's own count, without what the spilled cells hold.
                screen: self.screen.saturating_sub(head),
                keys: Vec::new(),
            });
            self.long_word = spilled;
            return;
        }

        let cells = self.word[..self.index].to_vec();
        self.push_history(History {
            cells,
            widths: self.word_widths(),
            screen: self.screen,
            keys: self.key_states[..self.state_index.min(MAX_BUFF)].to_vec(),
        });
    }

    /// Push one history entry.
    fn push_history(&mut self, entry: History) {
        self.typing_states.push(entry);
    }

    /// Push a run of units as history entries, one per `MAX_BUFF`, each with
    /// the characters of its own units.
    fn push_history_chunks(&mut self, units: &[u32]) {
        for chunk in units.chunks(MAX_BUFF) {
            let widths = self.widths_of(chunk);
            self.push_history(History {
                cells: chunk.to_vec(),
                widths,
                screen: self.field_chars(chunk),
                keys: Vec::new(),
            });
        }
    }

    /// Characters each unit of `units` puts on the field.
    fn widths_of(&self, units: &[u32]) -> Vec<u8> {
        units.iter().map(|u| self.cell_width(*u)).collect()
    }

    /// Save a run of spaces as one history entry (`saveWord(KEY_SPACE, n)`).
    ///
    /// The spaces are what the field shows; the word before them is not on
    /// screen as the current word until they are deleted, so its count is the
    /// entry before this one.
    fn save_word_spaces(&mut self) {
        let count = self.space_count.max(0) as usize;
        self.typing_states_data.clear();
        self.typing_states_data
            .extend(std::iter::repeat_n(u32::from(KEY_SPACE), count));
        let cells = std::mem::take(&mut self.typing_states_data);
        let widths = vec![1u8; cells.len()];
        self.push_history(History {
            cells,
            widths,
            screen: count,
            keys: Vec::new(),
        });
    }

    fn save_special_char(&mut self) {
        let cells = std::mem::take(&mut self.special_char);
        let screen = self.field_chars(&cells);
        let widths = self.widths_of(&cells);
        self.push_history(History {
            cells,
            widths,
            screen,
            keys: Vec::new(),
        });
    }

    fn restore_last_typing_state(&mut self) {
        // The word that comes back was typed with other keys than the record
        // holds (or was a bracket word already split once).
        self.bracket_keys.clear();
        let Some(entry) = self.typing_states.pop() else {
            // Nothing comes back: no key of the field is this word's trigger
            // (`an`, Return, `/`, Backspace, `tks` must not find `/tks`).
            self.macro_key.clear();
            return;
        };
        self.restored_history = true;
        let screen = entry.screen;
        let widths = entry.widths;
        let keys = entry.keys;
        self.typing_states_data = entry.cells;
        if self.typing_states_data.is_empty() {
            self.macro_key.clear();
            self.screen = 0;
            self.clear_widths();
            return;
        }
        let first = self.typing_states_data[0];
        if chr_of(first) == KEY_SPACE && first & 0xFFFF << 16 == 0 {
            self.space_count = self.typing_states_data.len() as i32;
            self.index = 0;
            let n = widths.len().min(MAX_BUFF);
            self.widths[..n].copy_from_slice(&widths[..n]);
            self.widths_len = 0;
            // The spaces are on the field; the word before them is not the
            // current word until they are gone, and it is not next to the caret
            // either, so its keys are not the trigger: `ko` Space `]` Backspace
            // Space must not expand `ko` over the space.
            self.macro_key.clear();
            self.screen = 0;
        } else if is_char_key(chr_of(first)) {
            self.index = 0;
            // The punctuation is beside the word it ended: the keys of that
            // word are still on the field, so `c-y<t ` finds `c-t`.
            let mut keys = self.keys_before();
            keys.extend_from_slice(&self.typing_states_data);
            self.macro_key = keys;
            // Punctuation: the count of what it types (`[oo` showed that a
            // flagged cell types nothing).
            self.screen = screen;
            let n = widths.len().min(MAX_BUFF);
            for (i, w) in widths.iter().take(n).enumerate() {
                self.widths[i] = *w;
            }
            self.widths_len = n;
            self.special_char = std::mem::take(&mut self.typing_states_data);
            self.check_spelling(false);
        } else {
            let len = self.typing_states_data.len().min(MAX_BUFF);
            for i in 0..len {
                self.word[i] = self.typing_states_data[i];
            }
            self.index = len;
            for (i, w) in widths.iter().take(len).enumerate() {
                self.widths[i] = *w;
            }
            self.widths_len = len;
            self.screen = screen;
            // The word is on the field again, so its keys are the trigger.
            self.macro_key = self.typing_states_data[..len].to_vec();
            // A backspace can bring the word back with no key of its own
            // recorded (the entry was saved before the key that composed it).
            // With `state_index` at 0 the next key is the only key the word
            // has, and the spelling gate then puts that one key on the field in
            // place of the word (`note, <<s` was `s`). The word's cells stand
            // in for the keys it was typed with, as the legacy's buffer does.
            if self.state_index == 0 {
                let keys = if keys.is_empty() {
                    &self.typing_states_data[..len]
                } else {
                    &keys[..]
                };
                self.state_index = keys.len();
                self.key_states[..keys.len()].copy_from_slice(keys);
                self.pressed = keys.to_vec();
            }
        }
    }

    /// Does the word start at the caret? A space ends the word there
    /// (`space_count`), and so does punctuation: it is set aside as it types
    /// (`special_char`). What stands in `special_char` when a bracket arrives
    /// is text beside the word — `1[a` is a `1` and a bracket, not a bracket
    /// word — so the last of them must be a character that ends a word (`1,[a`).
    fn word_starts_here(&self) -> bool {
        self.index == 0
            && self
                .special_char
                .last()
                .is_none_or(|cell| is_word_break(chr_of(*cell)) || is_shifted_digit(*cell))
    }

    /// The keys of the text still before the caret when a backspace takes the
    /// last entry back: the word under the punctuation or the spaces, when the
    /// next entry is one. A space or a punctuation run types no word keys.
    fn keys_before(&self) -> Vec<u32> {
        match self.typing_states.last() {
            Some(entry)
                if entry.cells.first().is_some_and(|cell| {
                    let code = chr_of(*cell);
                    code != KEY_SPACE && !is_char_key(code)
                }) =>
            {
                entry.cells.clone()
            }
            _ => Vec::new(),
        }
    }

    fn start_new_session(&mut self) {
        self.split_word = false;
        self.index = 0;
        self.hook.back = 0;
        self.hook.new = 0;
        self.temp_disable_key = false;
        self.stretch = false;
        self.tone_stretch = false;
        self.lead_chars = 0;
        self.bracket_keys.clear();
        self.state_index = 0;
        self.pressed.clear();
        self.has_handled_macro = false;
        self.has_handle_quick_consonant = false;
        self.long_word.clear();
    }

    // ---- lookup helpers --------------------------------------------------

    fn is_special_key(&self, keycode: u16) -> bool {
        match self.config.method {
            crate::Method::Telex => matches!(
                keycode,
                KEY_W
                    | KEY_E
                    | KEY_R
                    | KEY_O
                    | KEY_A
                    | KEY_S
                    | KEY_D
                    | KEY_F
                    | KEY_J
                    | KEY_Z
                    | KEY_X
                    | KEY_LEFT_BRACKET
                    | KEY_RIGHT_BRACKET
            ),
            crate::Method::Vni => is_number_key(keycode),
            crate::Method::SimpleTelex1 | crate::Method::SimpleTelex2 => matches!(
                keycode,
                KEY_W
                    | KEY_E
                    | KEY_R
                    | KEY_O
                    | KEY_A
                    | KEY_S
                    | KEY_D
                    | KEY_F
                    | KEY_J
                    | KEY_Z
                    | KEY_X
            ),
        }
    }

    fn is_quick_telex_key(&self, keycode: u16) -> bool {
        self.index > 0
            && matches!(
                keycode,
                KEY_C | KEY_G | KEY_K | KEY_N | KEY_Q | KEY_P | KEY_T
            )
            && chr_of(self.cell(self.index - 1)) == keycode
    }

    /// `getCharacterCode` in the configured charset.
    pub(crate) fn get_character_code(&self, cell: u32) -> u32 {
        character_code(self.config.encoding.legacy_id() as usize, cell)
    }

    /// Look the accumulated keys up in the macro table, the legacy `findMacro`.
    ///
    /// The legacy compared *encoded* keys, and with `vAutoCapsMacro` retried a
    /// lower-cased trigger and upper-cased the expansion. The table here is
    /// text-keyed, so the same comparison runs on text: the typed cells decode
    /// to the trigger, and the applied casing follows the legacy rule (all
    /// upper-cased trigger → upper-cased expansion, otherwise just the first
    /// letter).
    fn find_macro(&mut self) -> bool {
        // A bracket word keeps its own mark, so a shortcut is not looked up in
        // it: the legacy types the keys as they are (`[ko]` is `[ko]`, not
        // `[không]`), and expanding behind the mark would leave the `ơ` it
        // typed on the field.
        if !self.bracket_keys.is_empty() {
            return false;
        }
        // The trigger must be the whole word in flight: a cell before it (the
        // `ơ` a refused `[` typed) would survive the edit and be left in front
        // of the expansion (`([ko` gave `(ơkhông`).
        if self.index > self.macro_key.len() {
            return false;
        }
        let mut typed = String::with_capacity(self.macro_key.len() + 1);
        for cell in &self.macro_key {
            let unit = self.get_character_code(*cell);
            let Some(c) = unit_char(unit) else {
                // A key that types nothing on the field stands between the keys
                // before it and the caret (English mode pushed a Tab or a
                // Return), so those keys are not the text the expansion would
                // replace: `ko`, Tab and Space must not expand `ko`.
                return false;
            };
            typed.push(c);
        }

        let Some((entry, matched)) = self.macros.lookup(&typed, self.config.auto_caps_macro) else {
            return false;
        };
        let text = matched.apply_to(&entry.value);
        self.macro_out.clear();
        convert_text(
            &text,
            self.config.encoding.legacy_id() as usize,
            &mut self.macro_out,
        );
        true
    }

    /// `find_macro` for the keys typed after a bracket: the trigger the bracket
    /// stands in front of is what the shortcut table holds (`[ko` is `ko`).
    /// The characters a replayed word's cells type, with no conversion: what
    /// the field would show for them.
    fn word_text(engine: &mut Engine) -> String {
        let cells: Vec<u32> = (0..engine.index)
            .map(|i| engine.get_character_code(engine.word[i]))
            .collect();
        engine.render(cells.into_iter())
    }

    /// The characters the accumulated trigger put on the field: every key that
    /// types a character, punctuation and the digit that starts a line included
    /// (`/tks`, `2fa`). The word's own count leaves those out, so the expansion
    /// replaces exactly the trigger.
    fn trigger_chars(&self) -> u16 {
        let chars: usize = self
            .macro_key
            .iter()
            .map(|cell| usize::from(self.cell_width(*cell)))
            .sum();
        chars.min(usize::from(u16::MAX)) as u16
    }

    /// `upperCaseFirstCharacter`: capitalise the first cell of the word.
    fn upper_case_first_character(&mut self) {
        if self.cell(0) & CAPS_MASK == 0 {
            self.hook.code = HookCode::WillProcess;
            self.hook.back = 0;
            self.hook.new = 1;
            self.set_cell(0, self.cell(0) | CAPS_MASK);
            self.data[0] = self.get_character_code(self.cell(0));
            self.upper_case_status = 0;
            if self.config.use_macro && !self.macro_key.is_empty() {
                self.macro_key[0] |= CAPS_MASK;
            }
        }
    }

    /// Does the spelling gate accept the word up to `end` cells as a whole
    /// word? The gate is read here, not run for its side effects, so the
    /// values it holds for the word in flight stay as they were.
    pub(crate) fn spelling_accepts(&mut self, end: usize) -> bool {
        let saved_index = self.index;
        let saved = (
            self.spelling_ok,
            self.spelling_vowel_ok,
            self.temp_disable_key,
        );
        self.index = end;
        self.check_spelling(true);
        let accepted = self.spelling_ok && self.spelling_vowel_ok;
        self.spelling_ok = saved.0;
        self.spelling_vowel_ok = saved.1;
        self.temp_disable_key = saved.2;
        self.index = saved_index;
        accepted
    }

    /// Does the word end with the tone key typed twice, on a closed syllable of
    /// three letters or more with the tone on it? `dúngss`, not `necesssary`.
    pub(crate) fn is_tone_stretch(&mut self) -> bool {
        let n = self.index;
        if !self.tone_stretch || n < 6 || !is_consonant(chr_of(self.cell(n - 3))) {
            return false;
        }
        let mut mark = 0;
        for i in 0..n - 2 {
            if self.cell(i) & MARK_MASK != 0 {
                mark = self.cell(i) & MARK_MASK;
                break;
            }
        }
        if mark == 0 {
            return false;
        }
        let key = crate::transform::key_for_mark_mask(self.config.method, mark);
        key == chr_of(self.cell(n - 1))
            && chr_of(self.cell(n - 1)) == chr_of(self.cell(n - 2))
            && self.spelling_accepts(n - 2)
    }

    /// A chat stretch: the word is a syllable the gate accepts followed by a
    /// run of three or more of its last letter (`rồiii`, `vânggg`, `quáaaa`).
    ///
    /// These are kept instead of thrown back to raw keys, which is what
    /// OpenKey does at the space: the words people stretch are rarely in any
    /// spelling table, but the syllable they stretch is. Two repeats are not
    /// enough to tell a stretch from an English word the gate happens to like
    /// (`will`, `detest`), so the shorter ones are caught as they are typed
    /// and flagged in `stretch`, and not here.
    pub(crate) fn is_stretched(&mut self) -> bool {
        self.is_stretched_over(3, 3, true)
    }

    /// The same, with the shortest syllable the person may have stretched: the
    /// bracket before a word reads a two-cell `ơi` or `ơm` (`[ii`, `[fmmm`).
    fn is_stretched_over(
        &mut self,
        shortest: usize,
        shortest_run: usize,
        run_le_prefix: bool,
    ) -> bool {
        let last = self.index;
        if last < shortest + 1 {
            return false;
        }
        // The run is of the same letter, flags and all: a horned `ư` is not
        // the plain `u` it repeats (`swuu` is the legacy undo, not `sưuu`).
        let repeated = self.cell(last - 1);
        // The run may start inside the syllable it repeats (`vânggg` is `vâng`
        // and two `g`), so try each prefix that ends in one copy of it.
        let mut start = last - 1;
        while start > 0 && self.cell(start - 1) == repeated {
            start -= 1;
        }
        if last - start < shortest_run {
            return false;
        }
        // A one- or two-letter prefix (`ư` in `wiii`, `ưi`, `ưuu`) is not a
        // syllable a person stretches: the legacy leaves those keys as typed.
        // The syllable is a word of three letters or more (`quá`, `dúng`,
        // `chưa`), and the run is not longer than it, or `sư` before a run of
        // `u` would count as one.
        (start..last)
            .filter(|end| *end >= shortest && (!run_le_prefix || last - end <= *end))
            .any(|end| self.spelling_accepts(end))
    }

    /// Type raw key cells into a fresh engine, end the word with a space, and
    /// return the word the field shows (the space dropped), with the engine
    /// that typed it.
    ///
    /// The keys are the only record of what the person typed when a transform
    /// has already eaten a cell, so re-typing them is the honest way to get the
    /// word back. The space is typed too: it is the word end that restores a
    /// misspelt word, and a word behind a bracket wants the same answer the
    /// same keys would get at the end of a line.
    fn replay(keys: &[u32], config: &Config) -> (String, Engine) {
        // No macros: a bracket word keeps its own mark, and expanding a
        // shortcut behind it would leave the `ơ` the mark typed on the field
        // (`[ko]` is `[ko]`, as the legacy types it).
        let mut engine = Engine::new(config.clone());
        let mut text = String::new();
        let chars: Vec<Option<char>> = keys.iter().map(|state| cell_to_char(*state)).collect();
        for c in chars.into_iter().flatten().chain(std::iter::once(' ')) {
            let code = if c == ' ' { Code::Space } else { Code::Char(c) };
            match engine.feed(Key::new(code)) {
                Edit::PassThrough { .. } => text.push(c),
                Edit::Replace {
                    back,
                    text: insert,
                    replay,
                    ..
                }
                | Edit::Macro {
                    back,
                    text: insert,
                    replay,
                    ..
                } => {
                    for _ in 0..back {
                        text.pop();
                    }
                    text.push_str(&insert);
                    if replay != Replay::No {
                        text.push(c);
                    }
                }
            }
        }
        // The space was the last thing typed; the word ends before it.
        text.pop();
        (text, engine)
    }

    /// `[` and `{` type `ơ` at the start of a word. When what follows cannot be
    /// a word starting with `ơ`, the bracket is a bracket: the keys after it are
    /// typed again as a word of their own, behind the mark.
    ///
    /// `[tooi` gave `toi` — the bracket was gone and the tone with it — and
    /// `[nhaf` gave the raw `[nhaf`. This port gives `[tôi` and `[nhà`, and the
    /// words that do start with `ơ` (`ơn`, `ơi`, `ớt`) are left alone.
    fn split_bracket_word(&mut self, handle: HookCode) -> bool {
        if self.bracket_keys.len() < 2 {
            return false;
        }
        let Some(mark @ ('[' | '{')) = cell_to_char(self.bracket_keys[0]) else {
            return false;
        };
        // `ơn` is not a bracket followed by `n`.
        if self.is_horned_word(self.index) {
            return false;
        }

        // The keys are typed again as a word of their own, and only that word
        // is replaced: a key that ended it (`[tooi,`) is beside the word and the
        // host replays it. `]` and `}` are letters as much as ends (`[a}` is
        // `aƯ`), so a last key that is one stays in the word; any other last
        // key is dropped when the word does not account for it.
        let mut keys: Vec<u32> = self.bracket_keys[1..].to_vec();
        // A closing bracket is punctuation, not the `ư` key: `[x]` is a
        // Markdown checkbox, and `[a}` is not a `ư` word either. It is typed
        // after the word as the character it is, and the word is the keys
        // before it.
        let mut trailing = None;
        if keys.len() > 1
            && keys
                .last()
                .is_some_and(|cell| chr_of(*cell) == KEY_RIGHT_BRACKET)
        // A closing bracket is the word's punctuation, not the `ư` key:
        // the legacy keeps it as typed after any bracket word (`[x]`,
        // `[a}`, `[asa]`), and turning it into `ư` loses a character the
        // person typed and garbles the word with it.
        {
            // The closing bracket is typed after the word, except where the
            // digit before it is the word's own note (`[a7` is `[a7`: the `7`
            // marks the `a`), and then the bracket is the word's letter.
            let before = keys.get(keys.len() - 2).map(|cell| chr_of(*cell));
            let digit_then_close = matches!(
                self.config.method,
                crate::Method::Vni | crate::Method::SimpleTelex1 | crate::Method::SimpleTelex2
            ) && before.is_some_and(is_number_key);
            if !digit_then_close {
                // The key as it was typed: `[d}` is `[d}`, not `[d]`.
                trailing = keys.pop().and_then(cell_to_char);
            }
        }
        let (mut text, mut inner) = Engine::replay(&keys, &self.config);
        let mut word_text = Engine::word_text(&mut inner.clone());
        // A key that ended the word (`[tooi,`) is beside it, and the word is
        // the keys before that one.
        if word_text != text && keys.len() > 1 {
            let mut shorter = keys.clone();
            shorter.pop();
            let (_, bare) = Engine::replay(&shorter, &self.config);
            // The last key added no letter to the word (a VNI digit that marks
            // what is already marked, `[a7`): the keys stay as typed, which is
            // what the legacy types.
            if bare.word[..bare.index] == inner.word[..inner.index] {
                return false;
            }
            // The key dropped here is the word's own closing bracket, which no
            // vowel word can use as a letter (`[here]` is `[here]`): it is
            // punctuation beside the word, and is typed after it. Dropping it
            // with the key is losing a character the person typed.
            if trailing.is_none() {
                if let Some(cell) = keys.last() {
                    if chr_of(*cell) == KEY_RIGHT_BRACKET {
                        // The key as it was typed: `[d}` is `[d}`, not `[d]`.
                        trailing = cell_to_char(*cell);
                    }
                }
            }
            keys = shorter;
            (text, inner) = Engine::replay(&keys, &self.config);
            word_text = Engine::word_text(&mut inner.clone());
        }
        if word_text != text {
            return false;
        }
        self.commit_split(mark, handle, text, &inner, &keys, trailing)
    }

    /// Build the finished word's units and the edit that puts them on the
    /// field: the mark, then the word's own cells (or, for a shortcut, the
    /// expansion), and the history entry for the mark.
    #[allow(clippy::too_many_arguments)]
    fn commit_split(
        &mut self,
        mark: char,
        handle: HookCode,
        text: String,
        inner: &Engine,
        keys: &[u32],
        trailing: Option<char>,
    ) -> bool {
        let inner_word: Vec<u32> = (0..inner.index)
            .map(|i| self.get_character_code(inner.word[i]))
            .collect();
        let inner = inner.clone();
        // The mark, then the word's own cells: those are already in the target
        // charset, and converting the replayed text again would encode it
        // twice (`[aacs` in TCVN3 gave `a3 63` instead of `ca 63`).
        let mut units = Vec::with_capacity(text.len() + 1);
        convert_text(
            &mark.to_string(),
            self.config.encoding.legacy_id() as usize,
            &mut units,
        );
        units.extend(inner_word);
        if let Some(c) = trailing {
            convert_text(
                &c.to_string(),
                self.config.encoding.legacy_id() as usize,
                &mut units,
            );
        }
        units.truncate(MAX_BUFF);

        // The hook replays the key, so the space or the punctuation that ended
        // the word is typed after the replacement; a break key also starts a
        // new word there, as it does after any other restore.
        self.hook.code = handle;
        // The characters the word has on the field: `screen`, not the cells —
        // a bracket whose `ơ` was rewritten counts one character there and no
        // cell, and a `ê` the keys merged counts two and one cell. The cells
        // behind them are the edit's as well, so `back_chars` reads the new
        // word's widths, not the `ơ` word's.
        // The characters the word has on the field now (`screen`), and the
        // ones the edit deletes, which is what the word had before this key
        // (`screen_before`): a key that merged two of them leaves fewer.
        // The characters the word has on the field: `screen` (the `ơ` a
        // bracket typed is one of them, with no cell of its own), and never
        // more than the field had before this key — a key that merged two
        // characters into one leaves fewer, and the count must not reach the
        // letter before the word (`{ofo` after `Ồ` became `o`). The cells
        // behind the count are this edit's, so `back_chars` takes it as it is,
        // and punctuation and spaces beside the word are not in it.
        self.hook.back = self.screen.min(self.screen_before) as u16;
        self.exact_back = true;
        self.hook.new = units.len() as u16;
        self.hook.ext = Ext::NormalKey;
        // The mark is on the field between the word before and this one, so it
        // is an entry of its own: a backspace over it takes it back, and the
        // counts of the words around it stay right.
        let mark_cell = u32::from(KEY_LEFT_BRACKET) | caps(mark == '{');
        self.push_history(History {
            cells: vec![mark_cell],
            widths: vec![1],
            screen: 1,
            keys: Vec::new(),
        });
        self.lead_chars = 1;
        for (i, unit) in units.iter().rev().enumerate() {
            self.data[i] = *unit;
        }

        // A closing bracket is a character typed after the word, and the state
        // the next key reads must be the one those keys leave without the
        // mark: a Backspace over the bracket takes it back and the word comes
        // back in flight (`[hoaif]` Backspace Backspace is `[hoài`, as
        // `hoaif]` is). So the trailing key is fed to the re-typed word and
        // the state it leaves is the one adopted. Its macro table is empty (the
        // replay carries none), so feeding it cannot expand anything.
        let after = inner;

        // The word in flight is the one behind the bracket: the next key edits
        // `tôi`, not the cells the `ơ` grew into. Its widths are the widths of
        // the cells it now has — the old word's described the `ơ` cells, and
        // the history entry saved after this point takes them from here.
        self.index = after.index;
        self.word[..after.index].copy_from_slice(&after.word[..after.index]);
        self.key_states[..after.state_index.min(MAX_BUFF)]
            .copy_from_slice(&after.key_states[..after.state_index.min(MAX_BUFF)]);
        self.state_index = after.state_index;
        self.pressed.clone_from(&after.pressed);
        for i in 0..after.index {
            self.widths[i] = self.cell_width(after.word[i]);
        }
        self.widths_len = after.index;
        // The history entry saved after this point takes its count from
        // `screen`: it is the re-typed word's characters, not the `ơ` ones.
        // The replayed engine is built cell by cell and never tracks a field,
        // so its own `screen` is 0; the word's characters are its widths.
        self.screen = self.field_chars(&after.word[..after.index]);
        self.beyond = after.beyond;
        // The split word is the reading the person asked for; it is not a
        // misspelt word to throw back at the next break (`[bê]s` stays).
        self.temp_disable_key = false;
        // The closing bracket is on the field after the word, a character the
        // word's cells do not cover: it is set aside like any character typed
        // beside a word, so a backspace takes it back and counts it (`[am]`
        // Backspace Backspace is `[am`, not `[aư`).
        if let Some(c) = trailing {
            self.special_char.push(match c {
                '}' => u32::from(KEY_RIGHT_BRACKET) | caps(true),
                _ => u32::from(KEY_RIGHT_BRACKET),
            });
            self.screen += 1;
            self.beyond += 1;
        }
        self.macro_key.clear();
        self.macro_key.extend_from_slice(keys);
        // The word in flight is the re-typed one now; its keys are those, not
        // the bracket's.
        self.bracket_keys.clear();
        self.split_word = true;
        true
    }

    /// `vTempOffSpellChecking`: flip the gate, remembering the configured value.
    pub fn temp_off_spell_checking(&mut self) {
        if self.spell_before {
            self.spell = !self.spell;
        }
    }

    /// `vSetCheckSpelling`: remember the configured value to restore later.
    pub fn set_check_spelling(&mut self) {
        self.spell_before = self.spell;
    }

    /// `vTempOffEngine`: suspend transformation until the next word.
    pub fn temp_off_engine(&mut self, off: bool) {
        self.will_temp_off_engine = off;
    }
}

/// The legacy `CAPS_MASK` for an inserted cell.
fn caps(is_caps: bool) -> u32 {
    if is_caps {
        CAPS_MASK
    } else {
        0
    }
}

fn is_bracket_key(keycode: u16) -> bool {
    keycode == KEY_LEFT_BRACKET || keycode == KEY_RIGHT_BRACKET
}

/// The legacy `isWordBreak`: the punctuation codes plus Escape, Tab, Return
/// and the arrows — but not Space and not Delete, which have branches of their
/// own.
fn is_word_break(keycode: u16) -> bool {
    is_word_break_code(keycode)
        || matches!(
            keycode,
            KEY_ESC | KEY_TAB | KEY_RETURN | KEY_LEFT | KEY_RIGHT | KEY_UP | KEY_DOWN
        )
}

/// Put the key the host types *after* an edit through that edit's text, and say
/// whether the key ends the word.
///
/// `body` is what the edit's own text leaves of the word on the field. A
/// character key types one more character of it when the word still takes it
/// (`in_word`, false after a restore, whose key only ends the finished word); a
/// space ends the word with `body` characters there (true, so the count goes to
/// the history); and any other key — a line break, a tab, an arrow, or
/// punctuation, which types its character beside the word rather than into it —
/// ends it with nothing on the field (false). The engine drops the word from its
/// history for those, so a backspace does not bring it back.
fn key_on_field(screen: &mut usize, body: usize, key: &Key, in_word: bool) -> bool {
    match key.code {
        Code::Char(c) if in_word && !ends_word_char(c) => {
            *screen = body + 1;
            false
        }
        Code::Space => {
            *screen = 0;
            true
        }
        _ => {
            *screen = 0;
            false
        }
    }
}

/// True for a character key that ends the word: the legacy `_breakCode`
/// punctuation types its character beside the word, so the word's count must
/// not include it (`,isw` gave `iứ`). Brackets and digits type cells of the
/// word — `[` is a vowel key (`[isw` is `iớ`) — and a character no key produces
/// ends the word like Escape.
fn ends_word_char(c: char) -> bool {
    char_to_cell(c).is_none_or(|cell| is_word_break_code(chr_of(cell)) || is_shifted_digit(cell))
}

/// `!`, `(` and the other marks Shift types on the digit keys: punctuation beside
/// the word, where the digit itself is text.
fn is_shifted_digit(cell: u32) -> bool {
    cell & CAPS_MASK != 0 && is_number_key(chr_of(cell))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Platform;

    #[test]
    fn new_engine_uses_the_given_config() {
        let config = Config::legacy_defaults(Platform::Windows);
        let engine = Engine::new(config.clone());
        assert_eq!(engine.config(), &config);
        assert!(engine.macros().is_empty());
    }

    /// Type `keys`, one character per key, and return the engine.
    fn typed(keys: &str) -> Engine {
        let mut engine = Engine::new(Config::default());
        for c in keys.chars() {
            engine.feed(Key::new(Code::Char(c)));
        }
        engine
    }

    #[test]
    fn the_word_in_flight_is_the_keys_typed_and_the_text_composed() {
        let mut engine = typed("tieengs");
        let word = engine.in_flight().expect("a word");
        assert_eq!(word.keys, "tieengs");
        assert_eq!(word.composed, "tiếng");
        assert_eq!(word.on_field, 5, "the word's characters on the field");
        // Nothing in flight: a fresh engine, and one whose word was ended.
        assert_eq!(Engine::new(Config::default()).in_flight(), None);
        engine.feed(Key::new(Code::Space));
        assert_eq!(
            engine.in_flight().map(|word| word.on_field),
            Some(0),
            "the ended word is kept for a Backspace restore, off the field"
        );
    }

    #[test]
    fn no_word_is_reported_while_a_shortcut_holds_it_or_the_keys_are_unknown() {
        // An expanded shortcut: the field holds the expansion, not the keys.
        let mut engine = Engine::new(Config::default());
        engine.set_macros(MacroTable::from_entries([crate::Macro::new(
            "btw",
            "by the way",
        )]));
        for c in "btw".chars() {
            engine.feed(Key::new(Code::Char(c)));
        }
        assert!(engine.in_flight().is_some(), "the trigger is a word");

        // A bracket word: its keys live in `bracket_keys`, so the ones this
        // could report are not the person's.
        let mut bracketed = typed("[tooi");
        assert_eq!(
            bracketed.in_flight(),
            None,
            "keys that are not fully known are not reported"
        );
    }

    #[test]
    fn a_shortcut_break_leaves_no_word_after_it() {
        let mut engine = Engine::new(Config::default());
        engine.set_macros(MacroTable::from_entries([crate::Macro::new(
            "btw",
            "by the way",
        )]));
        for c in "btw".chars() {
            engine.feed(Key::new(Code::Char(c)));
        }
        let edit = engine.feed(Key::new(Code::Space));
        assert!(matches!(edit, Edit::Macro { .. }), "{edit:?}");
        assert_eq!(
            engine.in_flight(),
            None,
            "the word became the expansion, so there is nothing to decide"
        );
    }

    #[test]
    fn a_backspace_over_the_separator_after_a_correction_deletes_one_character() {
        // Kept, the word comes back into the engine with the count it had on
        // the field: that is the legacy Backspace restore.
        let mut kept = typed("is");
        kept.feed(Key::new(Code::Space));
        assert!(matches!(
            kept.feed(Key::new(Code::Backspace)),
            Edit::PassThrough { .. }
        ));
        assert_eq!(
            kept.in_flight().map(|word| word.on_field),
            Some(1),
            "the word is back in the engine, one character on the field (`í`)"
        );

        // Forgotten (what smart typing does after it rewrote the word): the
        // Backspace is the OS's, one character, nothing restored, and the next
        // keys start a word that edits only itself.
        let mut forgotten = typed("is");
        forgotten.feed(Key::new(Code::Space));
        forgotten.forget_last_saved_word();
        assert!(matches!(
            forgotten.feed(Key::new(Code::Backspace)),
            Edit::PassThrough {
                ext: Ext::DeleteKey
            }
        ));
        assert_eq!(
            forgotten.in_flight(),
            None,
            "nothing of the rewritten word may compose again"
        );
        assert!(matches!(
            forgotten.feed(Key::new(Code::Char('a'))),
            Edit::PassThrough { .. }
        ));
        // A mark over the fresh word rewrites that word's one character, not
        // the text before it.
        match forgotten.feed(Key::new(Code::Char('s'))) {
            Edit::Replace { back, text, .. } => {
                assert_eq!(back, 1, "the new word only: {text:?}");
            }
            other => panic!("a mark on the new word: {other:?}"),
        }
    }

    #[test]
    fn config_and_macros_are_replaceable() {
        let mut engine = Engine::new(Config::default());
        let vni = Config {
            method: crate::Method::Vni,
            ..Config::default()
        };
        engine.set_config(vni.clone());
        assert_eq!(engine.config().method, crate::Method::Vni);

        engine.set_macros(MacroTable::from_entries([crate::Macro::new(
            "btw",
            "by the way",
        )]));
        assert_eq!(engine.macros().len(), 1);
        engine.reset();
        assert_eq!(engine.macros().len(), 1, "reset keeps configuration");
    }

    #[test]
    fn english_mode_macros_need_their_setting() {
        // The legacy host only ran the English-mode matcher with both switches
        // on (`mac:OpenKey.mm:673`): `vUseMacro` alone is not enough.
        let macros = MacroTable::from_entries([crate::Macro::new("btw", "by the way")]);
        for (use_macro, in_english_mode, expands) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
            (false, false, false),
        ] {
            let mut engine = Engine::new(Config {
                language: Language::English,
                use_macro,
                use_macro_in_english_mode: in_english_mode,
                ..Config::default()
            });
            engine.set_macros(macros.clone());
            for c in "btw".chars() {
                assert!(matches!(
                    engine.feed(Key::new(Code::Char(c))),
                    Edit::PassThrough { .. }
                ));
            }
            let edit = engine.feed(Key::new(Code::Space));
            let expected = if expands { "by the way" } else { "" };
            match edit {
                Edit::Macro { text, .. } => {
                    assert_eq!(text, expected, "{use_macro}/{in_english_mode}")
                }
                Edit::PassThrough { .. } => {
                    assert!(
                        !expands,
                        "no expansion expected with {use_macro}/{in_english_mode}"
                    )
                }
                other => panic!("unexpected edit {other:?}"),
            }
        }
    }

    #[test]
    fn a_passing_key_passes_through() {
        let mut engine = Engine::new(Config::default());
        let edit = engine.feed(Key::new(Code::Char('b')));
        assert!(matches!(edit, Edit::PassThrough { .. }));
    }
}
