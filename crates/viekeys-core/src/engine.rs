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
    is_word_break_code, CAPS_MASK, CHAR_CODE_MASK, MAX_BUFF, PURE_CHARACTER_MASK,
};
use crate::config::{Config, Language};
use crate::edit::{Edit, Ext, Replay};
use crate::encode::{character_code, unit_char};
use crate::key::{Code, Key};
use crate::macro_table::MacroTable;
use crate::tables::{
    KEY_A, KEY_C, KEY_D, KEY_DOT, KEY_E, KEY_F, KEY_G, KEY_J, KEY_K, KEY_LEFT_BRACKET, KEY_N,
    KEY_O, KEY_P, KEY_Q, KEY_R, KEY_RIGHT_BRACKET, KEY_S, KEY_SPACE, KEY_T, KEY_W, KEY_X, KEY_Z,
};

/// Keycodes for keys that never reach a table: outside the printable range, so
/// they cannot collide with a key or with a character code.
const KEY_DELETE: u16 = 0x00E0;
const KEY_RETURN: u16 = 0x00E1;
const KEY_TAB: u16 = 0x00E2;
const KEY_ESC: u16 = 0x00E3;
const KEY_LEFT: u16 = 0x00E4;
const KEY_RIGHT: u16 = 0x00E5;
const KEY_UP: u16 = 0x00E6;
const KEY_DOWN: u16 = 0x00E7;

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
    /// `KeyStates`: the raw keys of this word, for restore-if-invalid-word.
    pub(crate) key_states: [u32; MAX_BUFF],
    /// `_stateIndex`.
    pub(crate) state_index: usize,
    /// `_longWordHelper`: cells pushed out of `word` past `MAX_BUFF`.
    pub(crate) long_word: Vec<u32>,
    /// `_typingStates`: finished words, most recent last.
    pub(crate) typing_states: Vec<Vec<u32>>,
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
        self.upper_case_status = 0;
        self.will_temp_off_engine = false;
        self.vowel_count = 0;
        self.vowel_will_set_mark = 0;
        self.hook = Hook::default();
    }

    /// Feed one key press and get the edit the transport must apply.
    pub fn feed(&mut self, key: Key) -> Edit {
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

        if self.config.language == Language::English {
            return self.english_mode(keycode, is_caps, other_control_key);
        }

        self.key_down(keycode, caps_status, is_caps, other_control_key);
        self.emit()
    }

    /// The legacy `vKeyHandleEvent` for one KeyDown, minus the host plumbing.
    fn key_down(&mut self, keycode: u16, caps_status: u8, is_caps: bool, other_control_key: bool) {
        // The legacy `isWordBreak`: the punctuation codes plus Escape, Tab,
        // Return and the arrows — but not Space and not Delete, which have
        // branches of their own.
        let word_break = is_word_break_code(keycode)
            || matches!(
                keycode,
                KEY_ESC | KEY_TAB | KEY_RETURN | KEY_LEFT | KEY_RIGHT | KEY_UP | KEY_DOWN
            );

        if (is_number_key(keycode) && caps_status == 1)
            || other_control_key
            || word_break
            || (self.index == 0 && is_number_key(keycode))
        {
            self.on_word_break(keycode, is_caps);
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
    fn on_word_break(&mut self, keycode: u16, is_caps: bool) {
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
            self.has_handled_macro = true;
        } else if (self.config.quick_start_consonant || self.config.quick_end_consonant)
            && !self.temp_disable_key
            && is_macro_break_code(keycode)
        {
            self.check_quick_consonant();
        } else if self.config.restore_if_wrong_spelling && is_word_break_code(keycode) {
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
            self.special_char.pop();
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

        if !self.config.free_mark && keycode != KEY_D {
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

    /// The English-mode path (`vEnglishMode`): macros still expand on a word
    /// break, nothing is transformed.
    fn english_mode(&mut self, keycode: u16, is_caps: bool, other_control_key: bool) -> Edit {
        self.hook.code = HookCode::DoNothing;
        if other_control_key && !is_caps {
            self.macro_key.clear();
            self.will_temp_off_engine = false;
        } else if keycode == KEY_SPACE {
            if !self.has_handled_macro && self.find_macro() {
                self.hook.code = HookCode::ReplaceMacro;
                self.hook.back = self.macro_key.len() as u16;
            }
            self.macro_key.clear();
            self.will_temp_off_engine = false;
        } else if keycode == KEY_DELETE {
            if self.macro_key.pop().is_none() {
                self.will_temp_off_engine = false;
            }
        } else if is_word_break_code(keycode) && !is_char_key(keycode) {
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
                    return Edit::Macro {
                        back: self.hook.back,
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
                if code == HookCode::RestoreAndStartNewSession {
                    // The host replays the key after the replacement, so the
                    // word it replays into starts empty.
                    self.start_new_session();
                }
                let text = self.render_units();
                Edit::Replace {
                    back: self.hook.back,
                    text,
                    replay,
                    ext: self.hook.ext,
                }
            }
        }
    }

    /// Render `newCharCount` units, left to right, into a fresh string.
    fn render_units(&mut self) -> String {
        let count = self.hook.new as usize;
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

    /// The current word as `(key, flags)` pairs, for tests.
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
            self.typing_states_data.clear();
            for i in 0..self.macro_out.len() {
                if i != 0 && i % MAX_BUFF == 0 {
                    self.typing_states
                        .push(std::mem::take(&mut self.typing_states_data));
                }
                self.typing_states_data.push(self.macro_out[i]);
            }
            self.typing_states
                .push(std::mem::take(&mut self.typing_states_data));
            return;
        }

        if self.index == 0 {
            return;
        }
        if !self.long_word.is_empty() {
            self.typing_states_data.clear();
            for i in 0..self.long_word.len() {
                if i != 0 && i % MAX_BUFF == 0 {
                    self.typing_states
                        .push(std::mem::take(&mut self.typing_states_data));
                }
                self.typing_states_data.push(self.long_word[i]);
            }
            self.typing_states
                .push(std::mem::take(&mut self.typing_states_data));
            self.long_word.clear();
        }

        self.typing_states_data.clear();
        self.typing_states_data
            .extend_from_slice(&self.word[..self.index]);
        self.typing_states
            .push(std::mem::take(&mut self.typing_states_data));
    }

    /// Save a run of spaces as one history entry (`saveWord(KEY_SPACE, n)`).
    fn save_word_spaces(&mut self) {
        self.typing_states_data.clear();
        self.typing_states_data.extend(std::iter::repeat_n(
            u32::from(KEY_SPACE),
            self.space_count.max(0) as usize,
        ));
        self.typing_states
            .push(std::mem::take(&mut self.typing_states_data));
    }

    fn save_special_char(&mut self) {
        self.typing_states_data.clear();
        self.typing_states_data
            .extend_from_slice(&self.special_char);
        self.typing_states
            .push(std::mem::take(&mut self.typing_states_data));
        self.special_char.clear();
    }

    fn restore_last_typing_state(&mut self) {
        let Some(state) = self.typing_states.pop() else {
            return;
        };
        self.typing_states_data = state;
        if self.typing_states_data.is_empty() {
            return;
        }
        let first = self.typing_states_data[0];
        if chr_of(first) == KEY_SPACE && first & 0xFFFF << 16 == 0 {
            self.space_count = self.typing_states_data.len() as i32;
            self.index = 0;
        } else if is_char_key(chr_of(first)) {
            self.index = 0;
            self.special_char = std::mem::take(&mut self.typing_states_data);
            self.check_spelling(false);
        } else {
            let len = self.typing_states_data.len().min(MAX_BUFF);
            for i in 0..len {
                self.word[i] = self.typing_states_data[i];
            }
            self.index = len;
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
            if let Some(c) = unit_char(unit) {
                typed.push(c);
            }
        }

        let Some((entry, matched)) = self.macros.lookup(&typed, self.config.auto_caps_macro) else {
            return false;
        };
        let text = matched.apply_to(&entry.text);
        self.macro_out.clear();
        convert_text(
            &text,
            self.config.encoding.legacy_id() as usize,
            &mut self.macro_out,
        );
        true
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

/// The legacy `convert()` from `Macro.cpp`: macro text to packed cells.
///
/// A plain key types itself; a character the charset can encode becomes that
/// code; anything else (an emoji in an expansion) is marked verbatim.
pub(crate) fn convert_text(text: &str, encoding: usize, out: &mut Vec<u32>) {
    for c in text.chars() {
        if let Some(cell) = char_to_cell(c) {
            out.push(cell);
            continue;
        }
        if let Some((key, column)) = lookup_code(c) {
            out.push(u32::from(code_column(encoding, key, column)) | CHAR_CODE_MASK);
            continue;
        }
        out.push(c as u32 | PURE_CHARACTER_MASK);
    }
}

/// The code-table key and column that encode `c` in Unicode.
fn lookup_code(c: char) -> Option<(u32, usize)> {
    let c = u32::from(c) as u16;
    for (key, row) in crate::tables::CODE_TABLE[0] {
        for (column, unit) in row.iter().enumerate() {
            if *unit == c {
                return Some((*key, column));
            }
        }
    }
    None
}

/// The unit in `encoding`'s table for a key and column, or 0 when the charset
/// has no such character.
fn code_column(encoding: usize, key: u32, column: usize) -> u16 {
    crate::tables::CODE_TABLE[encoding]
        .iter()
        .find(|(candidate, _)| *candidate == key)
        .and_then(|(_, row)| row.get(column))
        .copied()
        .unwrap_or(0)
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
    fn a_passing_key_passes_through() {
        let mut engine = Engine::new(Config::default());
        let edit = engine.feed(Key::new(Code::Char('b')));
        assert!(matches!(edit, Edit::PassThrough { .. }));
    }
}
