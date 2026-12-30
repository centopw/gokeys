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

use crate::cell::{
    char_to_cell, chr_of, is_char_key, is_consonant, is_macro_break_code, is_number_key,
    is_word_break_code, CAPS_MASK, MAX_BUFF,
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
                // The word the edit's own text leaves on the field.
                let finished =
                    self.screen.saturating_sub(usize::from(*back)) + text.chars().count();
                // A restore finishes the restored word, and the key it replays
                // only ends that word: only `back: 0` punctuation lands after
                // it, and the word after it starts empty.
                let fresh = *replay == Replay::YesAndStartNewSession;
                let body = if fresh { 0 } else { finished };
                self.screen = body;
                if *replay != Replay::No && key_on_field(&mut self.screen, body, key, !fresh) {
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
    }

    /// The legacy BREAK BRANCH: punctuation, digits without numbers, arrows,
    /// modifiers held, and the first digit of a word.
    fn on_word_break(&mut self, keycode: u16, is_caps: bool, shifted_digit: bool) {
        self.hook.code = HookCode::DoNothing;
        self.hook.back = 0;
        self.hook.new = 0;
        self.hook.ext = Ext::WordBreak;

        if self.config.use_macro
            && is_macro_break_code(keycode)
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
            self.special_char.push(u32::from(keycode) | caps(is_caps));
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

        if self.config.use_macro && !self.has_handled_macro && self.find_macro() {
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

        if !self.special_char.is_empty() {
            if self.special_char.pop().is_some() {
                // The host deletes that character, so the key leaves the
                // trigger with it (`/<tks ` must not find `/tks`).
                self.macro_key.pop();
            }
            if self.special_char.is_empty() {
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
        if self.will_temp_off_engine {
            self.hook.code = HookCode::DoNothing;
            self.hook.ext = Ext::NormalKey;
            return;
        }

        if self.space_count > 0 {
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
            if self.config.quick_telex && self.is_quick_telex_key(keycode) {
                self.handle_quick_telex(keycode, is_caps);
                return;
            }
            self.hook.code = HookCode::DoNothing;
            self.hook.back = 0;
            self.hook.new = 0;
            self.hook.ext = Ext::NormalKey;
            self.insert_key(keycode, is_caps, true);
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
            self.hook.ext = Ext::NormalKey;
            self.special_char.push(u32::from(keycode) | caps(is_caps));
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
        } else if keycode == KEY_SPACE {
            if !self.has_handled_macro && self.find_macro() {
                self.hook.code = HookCode::ReplaceMacro;
                self.hook.back = self.macro_key.len() as u16;
                self.macro_back = self.trigger_chars();
            }
            self.macro_key.clear();
            self.will_temp_off_engine = false;
        } else if keycode == KEY_DELETE {
            if self.macro_key.pop().is_none() {
                self.will_temp_off_engine = false;
            }
        } else if is_word_break(keycode) && !is_char_key(keycode) {
            // A line break, a tab or an arrow starts a new context: the keys
            // before it are not the text before the caret, so they cannot be a
            // trigger (`ko`, Tab, `a`, two backspaces and Space must not expand
            // `ko` across the tab).
            self.macro_key.clear();
            self.will_temp_off_engine = false;
        } else if !self.will_temp_off_engine {
            self.macro_key.push(u32::from(keycode) | caps(is_caps));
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
                let back = self.edit_back(self.hook.back);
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
    }

    // ---- history --------------------------------------------------------

    fn save_word(&mut self) {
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
                });
            }
            self.push_history(History {
                cells: self.word[..self.index].to_vec(),
                widths: self.word_widths(),
                // The word's own count, without what the spilled cells hold.
                screen: self.screen.saturating_sub(head),
            });
            self.long_word = spilled;
            return;
        }

        let cells = self.word[..self.index].to_vec();
        self.push_history(History {
            cells,
            widths: self.word_widths(),
            screen: self.screen,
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
        });
    }

    fn restore_last_typing_state(&mut self) {
        let Some(entry) = self.typing_states.pop() else {
            // Nothing comes back: no key of the field is this word's trigger
            // (`an`, Return, `/`, Backspace, `tks` must not find `/tks`).
            self.macro_key.clear();
            return;
        };
        self.restored_history = true;
        let screen = entry.screen;
        let widths = entry.widths;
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
        }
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
        self.index = 0;
        self.hook.back = 0;
        self.hook.new = 0;
        self.temp_disable_key = false;
        self.state_index = 0;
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
    char_to_cell(c).is_none_or(|cell| is_word_break_code(chr_of(cell)))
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
