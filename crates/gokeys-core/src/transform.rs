//! The transformation path: what a main key does to the in-flight word.
//!
//! The legacy `handleMainKey()` (`Engine.cpp:1055`) and its helpers, ported as
//! they behave — `docs/02-input-pipeline.md` §7, including the bug catalogue in
//! §7.7, which the golden vectors pin and which must not be "fixed":
//!
//! * `z`, `[`, `]` restore / spell-check before anything else;
//! * `d` closes a `đ`;
//! * a mark key places a tone, with `handleModernMark` vs `handleOldMark`
//!   deciding where it lands on `oa`/`oe`/`uy`;
//! * `a`, `e`, `o`, `w` add vowel modifiers, including double-`w` and the
//!   standalone `ư` a lone `w` produces;
//! * `checkGrammar` re-arranges the word late, and `checkQuickConsonant` /
//!   `vQuickTelex` rewrite doubled consonants.

use crate::cell::{
    is_consonant, CAPS_MASK, END_CONSONANT_MASK, MARK1_MASK, MARK2_MASK, MARK3_MASK, MARK4_MASK,
    MARK5_MASK, MARK_MASK, STANDALONE_MASK, TONEW_MASK, TONE_MASK,
};
use crate::engine::{Engine, HookCode};
use crate::tables::{
    CONSONANT_D, DOUBLE_W_ALLOWED, KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8,
    KEY_9, KEY_A, KEY_C, KEY_D, KEY_E, KEY_F, KEY_G, KEY_H, KEY_I, KEY_J, KEY_LEFT_BRACKET, KEY_M,
    KEY_N, KEY_O, KEY_P, KEY_Q, KEY_R, KEY_RIGHT_BRACKET, KEY_S, KEY_T, KEY_U, KEY_W, KEY_X, KEY_Y,
    KEY_Z, QUICK_END_CONSONANT, QUICK_START_CONSONANT, QUICK_TELEX, STANDALONE_W_BAD, VOWEL,
    VOWEL_COMBINE, VOWEL_FOR_MARK,
};

/// The method's key for each mark, vowel modifier and `đ`: `processing`.
fn processing(method: crate::Method) -> [u16; 11] {
    match method {
        crate::Method::Vni => [
            KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_6, KEY_7, KEY_8, KEY_9, KEY_0,
        ],
        _ => [
            KEY_S, KEY_F, KEY_R, KEY_X, KEY_J, KEY_A, KEY_O, KEY_E, KEY_W, KEY_D, KEY_Z,
        ],
    }
}

/// The key that types this mark in `method` (`s`, `f`, `r`, `x`, `j`; the VNI
/// digits).
pub(crate) fn key_for_mark_mask(method: crate::Method, mark: u32) -> u16 {
    let p = processing(method);
    match mark {
        MARK1_MASK => p[0],
        MARK2_MASK => p[1],
        MARK3_MASK => p[2],
        MARK4_MASK => p[3],
        _ => p[4],
    }
}

impl Engine {
    /// The legacy `IS_SPECIALKEY` handling: the keys that transform text.
    pub(crate) fn handle_main_key(&mut self, data: u16, is_caps: bool) {
        if self.is_key_z(data) {
            self.remove_mark();
            if !self.is_changed {
                self.insert_key(data, is_caps, true);
            }
            return;
        }

        if data == KEY_LEFT_BRACKET {
            self.check_for_standalone_char(data, is_caps, KEY_O);
            return;
        }
        if data == KEY_RIGHT_BRACKET {
            self.check_for_standalone_char(data, is_caps, KEY_U);
            return;
        }

        if self.is_key_d(data) {
            self.is_correct = false;
            self.is_changed = false;
            let mut k = self.index as i32;
            for row in CONSONANT_D {
                if self.index < row.len() {
                    continue;
                }
                self.is_correct = true;
                self.check_correct_vowel(row, &mut k, data);

                // allow `d` after a consonant
                if !self.is_correct
                    && self.index >= 2
                    && self.chr(self.index - 1) == KEY_D
                    && is_consonant(self.chr(self.index - 2))
                {
                    self.is_correct = true;
                }
                if self.is_correct {
                    self.is_changed = true;
                    self.insert_d(data, is_caps);
                    break;
                }
            }

            if !self.is_changed {
                self.insert_key(data, is_caps, true);
            }
            return;
        }

        if self.is_mark_key(data) {
            for charset in VOWEL_FOR_MARK.iter().map(|(_, rows)| *rows) {
                self.is_correct = false;
                self.is_changed = false;
                let mut k = self.index as i32;
                for row in charset {
                    if self.index < row.len() {
                        continue;
                    }
                    self.is_correct = true;
                    self.check_correct_vowel(row, &mut k, data);

                    if self.is_correct {
                        self.is_changed = true;
                        if self.is_key_s(data) {
                            self.insert_mark(MARK1_MASK, true);
                        } else if self.is_key_f(data) {
                            self.insert_mark(MARK2_MASK, true);
                        } else if self.is_key_r(data) {
                            self.insert_mark(MARK3_MASK, true);
                        } else if self.is_key_x(data) {
                            self.insert_mark(MARK4_MASK, true);
                        } else if self.is_key_j(data) {
                            self.insert_mark(MARK5_MASK, true);
                        }
                        break;
                    }
                }
                if self.is_correct {
                    break;
                }
            }

            if !self.is_changed {
                self.insert_key(data, is_caps, true);
            }
            return;
        }

        if self.config.method == crate::Method::Vni {
            // The `6` that makes `â ê ô` needs the last of those vowels.
            for i in (0..self.index).rev() {
                if matches!(self.chr(i), KEY_O | KEY_A | KEY_E) {
                    self.vowel_end = i as u8;
                    break;
                }
            }
        }

        let key_for_aeo = if self.config.method != crate::Method::Vni {
            data
        } else if data == KEY_7 || data == KEY_8 {
            KEY_W
        } else if data == KEY_6 {
            self.chr(self.vowel_end as usize)
        } else {
            data
        };
        self.key_for_aeo = key_for_aeo;

        let charset = VOWEL
            .iter()
            .find(|(key, _)| *key == key_for_aeo)
            .map_or(&[][..], |(_, rows)| *rows);
        self.is_correct = false;
        self.is_changed = false;
        let mut k = self.index as i32;
        for row in charset {
            if self.index < row.len() {
                continue;
            }
            self.is_correct = true;
            self.check_correct_vowel(row, &mut k, data);

            if self.is_correct {
                self.is_changed = true;
                if self.is_key_double(data) {
                    self.insert_aeo(key_for_aeo, is_caps);
                } else if self.is_key_w(data) {
                    if self.config.method == crate::Method::Vni {
                        for j in (0..self.index).rev() {
                            if matches!(self.chr(j), KEY_O | KEY_U | KEY_A | KEY_E) {
                                self.vowel_end = j as u8;
                                break;
                            }
                        }
                        let last = self.chr(self.vowel_end as usize);
                        let before_u =
                            self.vowel_end < 1 || self.chr(self.vowel_end as usize - 1) != KEY_U;
                        if (data == KEY_7 && last == KEY_A && before_u)
                            || (data == KEY_8 && (last == KEY_O || last == KEY_U))
                        {
                            break;
                        }
                    }
                    self.insert_w(key_for_aeo, is_caps);
                }
                break;
            }
        }

        if !self.is_changed {
            if data == KEY_W && self.config.method != crate::Method::SimpleTelex1 {
                self.check_for_standalone_char(data, is_caps, KEY_U);
            } else {
                self.insert_key(data, is_caps, true);
            }
        }
    }

    /// `checkCorrectVowel`: does the word end with one of `row`'s patterns?
    pub(crate) fn check_correct_vowel(&mut self, row: &[u16], k: &mut i32, mark_key: u16) {
        // Ignore the `u` of `qu` — a `q` is always followed by a `u` here.
        if self.index >= 2 && self.chr(self.index - 1) == KEY_U && self.chr(self.index - 2) == KEY_Q
        {
            self.is_correct = false;
            return;
        }

        let mut cursor = self.index as i32 - 1;
        for j in (0..row.len()).rev() {
            let entry = row[j]
                & !(if self.config.quick_end_consonant {
                    END_CONSONANT_MASK as u16
                } else {
                    0
                });
            if entry != self.chr(cursor.max(0) as usize) {
                self.is_correct = false;
                *k = cursor;
                return;
            }
            cursor -= 1;
            if cursor < 0 {
                break;
            }
        }
        *k = cursor;

        // `ch` and `t` cannot carry hỏi, ngã or huyền.
        if self.is_correct
            && row.len() > 1
            && (self.is_key_f(mark_key) || self.is_key_x(mark_key) || self.is_key_r(mark_key))
            && (row[1] == KEY_C || row[1] == KEY_T || (row.len() > 2 && row[2] == KEY_T))
        {
            self.is_correct = false;
        }

        if self.is_correct
            && cursor >= 0
            && self.chr(cursor as usize) == self.chr(cursor as usize + 1)
        {
            self.is_correct = false;
        }
    }

    /// Where the mark goes: the vowel span of the word, and the count back to
    /// it (the legacy `vowelWillSetMark`).
    fn place_mark(&mut self) {
        self.find_and_calculate_vowel(false);
        self.vowel_will_set_mark = 0;
        if self.vowel_count == 1 {
            self.vowel_will_set_mark = self.vowel_end;
            self.hook.back = (self.index - self.vowel_end as usize) as u16;
        } else {
            if self.config.modern_orthography {
                self.handle_modern_mark();
            } else {
                self.handle_old_mark();
            }
            let vei = self.vowel_end as usize;
            if self.cell(vei) & TONE_MASK != 0 || self.cell(vei) & TONEW_MASK != 0 {
                self.vowel_will_set_mark = vei as u8;
            }
        }
    }

    /// The mark a tone key types (`s` is the acute; the VNI digits likewise).
    fn mark_for_key(&self, key: u16) -> u32 {
        let p = self.processing();
        if key == p[0] {
            MARK1_MASK
        } else if key == p[1] {
            MARK2_MASK
        } else if key == p[2] {
            MARK3_MASK
        } else if key == p[3] {
            MARK4_MASK
        } else {
            MARK5_MASK
        }
    }

    /// A third press of the tone key that just took the tone off: a closed
    /// syllable keeps its tone and the two keys stay letters (`dungsss` is
    /// `dúngss`). The key of this press is already a cell of the word; false
    /// when the word is not that shape.
    pub(crate) fn keep_stretched_tone(&mut self, mark_key: u16) -> bool {
        let n = self.index;
        // The syllable is three letters or more: `dúng` is four cells, and a
        // merged `ê` of an English word (`rêc`) is three.
        if n < 6 || self.chr(n - 1) != mark_key || self.chr(n - 2) != mark_key {
            return false;
        }
        let syllable_end = n - 2;
        // The tone key is not a letter of the syllable, and the syllable is a
        // word of three letters or more.
        if (0..syllable_end).any(|i| self.chr(i) == mark_key)
            || !is_consonant(self.chr(syllable_end - 1))
            || !self.spelling_accepts(syllable_end)
        {
            return false;
        }
        self.place_mark();
        let vws = self.vowel_will_set_mark as usize;
        if self.vowel_count == 0 {
            return false;
        }
        let mark = self.mark_for_key(mark_key);
        self.set_cell(vws, self.cell(vws) | mark);
        for i in 0..n {
            self.data[n - 1 - i] = self.get_character_code(self.cell(i));
        }
        self.hook.code = HookCode::WillProcess;
        self.hook.back = n as u16;
        self.hook.new = n as u16;
        self.hook.ext = crate::edit::Ext::NormalKey;
        self.temp_disable_key = true;
        self.tone_stretch = true;
        true
    }

    /// `findAndCalculateVowel`: where the vowel span of the word is.
    pub(crate) fn find_and_calculate_vowel(&mut self, for_grammar: bool) {
        self.vowel_count = 0;
        self.vowel_start = 0;
        self.vowel_end = 0;

        for iii in (0..self.index).rev() {
            if is_consonant(self.chr(iii)) {
                if self.vowel_count > 0 {
                    break;
                }
            } else {
                if self.vowel_count == 0 {
                    self.vowel_end = iii as u8;
                }
                if !for_grammar {
                    // `gi` and `qu` start a consonant, not a vowel.
                    if iii >= 1
                        && ((self.chr(iii) == KEY_I && self.chr(iii - 1) == KEY_G)
                            || (self.chr(iii) == KEY_U && self.chr(iii - 1) == KEY_Q))
                    {
                        break;
                    }
                }
                self.vowel_start = iii as u8;
                self.vowel_count += 1;
            }
        }

        let vsi = self.vowel_start as usize;
        if vsi >= 1 && self.chr(vsi) == KEY_U && self.chr(vsi - 1) == KEY_Q {
            self.vowel_start += 1;
            self.vowel_count -= 1;
        }
    }

    /// `removeMark`: `z` takes the tone off the word.
    pub(crate) fn remove_mark(&mut self) {
        self.find_and_calculate_vowel(true);
        self.is_changed = false;
        if self.index > 0 {
            for i in self.vowel_start as usize..=self.vowel_end as usize {
                if self.cell(i) & MARK_MASK != 0 {
                    self.set_cell(i, self.cell(i) & !MARK_MASK);
                    self.is_changed = true;
                }
            }
        }
        if self.is_changed {
            self.hook.code = HookCode::WillProcess;
            self.hook.back = 0;
            for i in (self.vowel_start as usize..self.index).rev() {
                self.hook.back += 1;
                self.data[self.index - 1 - i] = self.get_character_code(self.cell(i));
            }
            self.hook.new = self.hook.back;
        } else {
            self.hook.code = HookCode::DoNothing;
        }
    }

    /// `canHasEndConsonant`: may a consonant follow this vowel cluster?
    fn can_has_end_consonant(&self) -> bool {
        let rows = VOWEL_COMBINE
            .iter()
            .find(|(key, _)| u32::from(*key) == u32::from(self.chr(self.vowel_start as usize)))
            .map_or(&[][..], |(_, rows)| *rows);
        for row in rows {
            let mut kk = self.vowel_start as usize;
            let mut iii = 1usize;
            while iii < row.len() {
                if kk > self.vowel_end as usize
                    || (u32::from(self.chr(kk))
                        | (self.cell(kk) & TONE_MASK)
                        | (self.cell(kk) & TONEW_MASK))
                        != row[iii]
                {
                    break;
                }
                kk += 1;
                iii += 1;
            }
            if iii >= row.len() {
                return row[0] == 1;
            }
        }
        false
    }

    /// Would the doubled letter make `ư` + `â`? That pair is not Vietnamese,
    /// so a second `a` right after a `ư` at the end of the word is the letter
    /// again and not the modifier (`chưa` + `a`).
    fn circumflex_after_a_horned_u(&self, data: u16) -> bool {
        let last = self.index.wrapping_sub(1);
        data == KEY_A
            && last >= 2
            && self.chr(last) == data
            && self.chr(last - 1) == KEY_U
            && self.cell(last - 1) & TONEW_MASK != 0
    }

    /// `handleModernMark`: `hoá`, and the rules that keep `uy` and `oa` apart.
    fn handle_modern_mark(&mut self) {
        let vsi = self.vowel_start as usize;
        let vei = self.vowel_end as usize;

        self.vowel_will_set_mark = self.vowel_end;
        self.hook.back = (self.index - vei) as u16;

        // rule 2
        if self.vowel_count == 3
            && ((self.chr(vsi) == KEY_O
                && self.chr(vsi + 1) == KEY_A
                && self.chr(vsi + 2) == KEY_I)
                || (self.chr(vsi) == KEY_U
                    && self.chr(vsi + 1) == KEY_Y
                    && self.chr(vsi + 2) == KEY_U)
                || (self.chr(vsi) == KEY_O
                    && self.chr(vsi + 1) == KEY_E
                    && self.chr(vsi + 2) == KEY_O)
                || (self.chr(vsi) == KEY_U
                    && self.chr(vsi + 1) == KEY_Y
                    && self.chr(vsi + 2) == KEY_A))
        {
            self.vowel_will_set_mark = (vsi + 1) as u8;
            self.hook.back = (self.index - vsi - 1) as u16;
        } else if (self.chr(vsi) == KEY_O && self.chr(vsi + 1) == KEY_I)
            || (self.chr(vsi) == KEY_A && self.chr(vsi + 1) == KEY_I)
            || (self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_I)
        {
            self.vowel_will_set_mark = vsi as u8;
            self.hook.back = (self.index - vsi) as u16;
        } else if vei >= 1 && self.chr(vei - 1) == KEY_A && self.chr(vei) == KEY_Y {
            self.vowel_will_set_mark = (vei - 1) as u8;
            self.hook.back = (self.index - vei + 1) as u16;
        } else if self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_O {
            self.vowel_will_set_mark = (vsi + 1) as u8;
            self.hook.back = (self.index - vsi - 1) as u16;
        } else if self.chr(vsi + 1) == KEY_O || self.chr(vsi + 1) == KEY_U {
            self.vowel_will_set_mark = (vei.wrapping_sub(1)) as u8;
            self.hook.back = (self.index - vei + 1) as u16;
        } else if self.chr(vsi) == KEY_O || self.chr(vsi) == KEY_U {
            self.vowel_will_set_mark = vei as u8;
            self.hook.back = (self.index - vei) as u16;
        }

        // rule 3.1
        //
        // The legacy test is `TypingWord[VSI+1] & (KEY_E | TONE_MASK)`, a raw
        // mask over the cell's *macOS virtual keycode*, not over a character:
        // `KEY_E` is 14 (`platforms/mac.h`), so the mask is `0x2000E` and it
        // also matches every keycode with bits 1-3 set — `i` is 34, `o` is 31,
        // `u` is 32 and `y` is 16. Porting the mask as a character test (or
        // against this port's character codes) changes which cells match, which
        // is how `ysa`, `ysi`, `ify` and the `iy*` family lost their tone. The
        // test below applies the legacy mask to the legacy keycode.
        let next = self.cell(vsi + 1);
        let legacy_mask_hit =
            next & TONE_MASK != 0 || mac_keycode(self.chr(vsi + 1)) & mac_keycode(KEY_E) != 0;
        if (self.chr(vsi) == KEY_I && legacy_mask_hit)
            || (self.chr(vsi) == KEY_Y && legacy_mask_hit)
            || (self.chr(vsi) == KEY_U && self.cell(vsi + 1) == (u32::from(KEY_O) | TONE_MASK))
            || (self.cell(vsi) == (u32::from(KEY_U) | TONEW_MASK)
                && self.cell(vsi + 1) == (u32::from(KEY_O) | TONEW_MASK))
        {
            if vsi + 2 < self.index {
                let next = self.chr(vsi + 2);
                if matches!(
                    next,
                    KEY_P | KEY_T | KEY_M | KEY_N | KEY_O | KEY_U | KEY_I | KEY_C
                ) || (vsi + 3 < self.index
                    && self.chr(vsi + 2) == KEY_C
                    && self.chr(vsi + 2) == KEY_H)
                    || (vsi + 3 < self.index
                        && self.chr(vsi + 2) == KEY_N
                        && self.chr(vsi + 2) == KEY_H)
                    || (vsi + 3 < self.index
                        && self.chr(vsi + 2) == KEY_N
                        && self.chr(vsi + 2) == KEY_G)
                {
                    self.vowel_will_set_mark = (vsi + 1) as u8;
                    self.hook.back = (self.index - vsi - 1) as u16;
                } else {
                    self.vowel_will_set_mark = vsi as u8;
                    self.hook.back = (self.index - vsi) as u16;
                }
            } else {
                self.vowel_will_set_mark = vsi as u8;
                self.hook.back = (self.index - vsi) as u16;
            }
        }
        if (self.chr(vsi) == KEY_I && self.chr(vsi) == KEY_A)
            || (self.chr(vsi) == KEY_Y && self.chr(vsi) == KEY_A)
            || (self.chr(vsi) == KEY_U && self.chr(vsi) == KEY_A)
            || (self.chr(vsi) == KEY_U && self.cell(vsi + 1) == (u32::from(KEY_U) | TONEW_MASK))
        {
            self.vowel_will_set_mark = vsi as u8;
            self.hook.back = (self.index - vsi) as u16;
        }

        // rule 4
        if self.vowel_count == 2 {
            if (self.chr(vsi) == KEY_I && self.chr(vsi + 1) == KEY_A)
                || (self.chr(vsi) == KEY_I && self.chr(vsi + 1) == KEY_U)
                || (self.chr(vsi) == KEY_I && self.chr(vsi + 1) == KEY_O)
            {
                // `gia` is one syllable: the tone sits on the `a`.
                if vsi == 0 || self.chr(vsi - 1) != KEY_G {
                    self.vowel_will_set_mark = vsi as u8;
                    self.hook.back = (self.index - vsi) as u16;
                } else {
                    self.vowel_will_set_mark = (vsi + 1) as u8;
                    self.hook.back = (self.index - vsi - 1) as u16;
                }
            } else if self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_A {
                if vsi == 0 || self.chr(vsi - 1) != KEY_Q {
                    if self.vowel_end as usize + 1 >= self.index || !self.can_has_end_consonant() {
                        self.vowel_will_set_mark = vsi as u8;
                        self.hook.back = (self.index - vsi) as u16;
                    }
                } else {
                    self.vowel_will_set_mark = (vsi + 1) as u8;
                    self.hook.back = (self.index - vsi - 1) as u16;
                }
            } else if self.chr(vsi) == KEY_O && self.chr(vsi + 1) == KEY_O {
                // "thoong"
                self.vowel_will_set_mark = vei as u8;
                self.hook.back = (self.index - vei) as u16;
            }
        }
    }

    /// `handleOldMark`: `hòa` instead of `hoà`.
    fn handle_old_mark(&mut self) {
        let vsi = self.vowel_start as usize;
        let vei = self.vowel_end as usize;

        if self.vowel_count == 0 && self.chr(vei) == KEY_I {
            self.vowel_will_set_mark = vei as u8;
        } else {
            self.vowel_will_set_mark = vsi as u8;
        }
        self.hook.back = (self.index - self.vowel_will_set_mark as usize) as u16;

        // rule 2
        if self.vowel_count == 3
            || (vei + 1 < self.index
                && is_consonant(self.chr(vei + 1))
                && self.can_has_end_consonant())
        {
            self.vowel_will_set_mark = (vsi + 1) as u8;
            self.hook.back = (self.index - vsi - 1) as u16;
        }

        // rule 3
        for ii in vsi..=vei {
            if (self.chr(ii) == KEY_E && self.cell(ii) & TONE_MASK != 0)
                || (self.chr(ii) == KEY_O && self.cell(ii) & TONEW_MASK != 0)
            {
                self.vowel_will_set_mark = ii as u8;
                self.hook.back = (self.index - ii) as u16;
                break;
            }
        }

        self.hook.new = self.hook.back;
    }

    /// `insertMark`: put a tone on the word, or take it off again.
    pub(crate) fn insert_mark(&mut self, mark_mask: u32, can_modify_flag: bool) {
        self.vowel_count = 0;
        if can_modify_flag {
            self.hook.code = HookCode::WillProcess;
        }
        self.hook.back = 0;
        self.hook.new = 0;

        self.place_mark();

        let vws = self.vowel_will_set_mark as usize;
        // A second press of the same tone takes it off again.
        if self.cell(vws) & mark_mask != 0 {
            self.set_cell(vws, self.cell(vws) & !MARK_MASK);
            if can_modify_flag {
                self.hook.code = HookCode::Restore;
            }
            for ii in self.vowel_start as usize..self.index {
                self.set_cell(ii, self.cell(ii) & !MARK_MASK);
                self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
            }
            self.temp_disable_key = true;
        } else {
            self.set_cell(vws, self.cell(vws) & !MARK_MASK);
            self.set_cell(vws, self.cell(vws) | mark_mask);
            for ii in self.vowel_start as usize..self.index {
                if ii != vws {
                    self.set_cell(ii, self.cell(ii) & !MARK_MASK);
                }
                self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
            }
            self.hook.back = (self.index - self.vowel_start as usize) as u16;
        }
        self.hook.new = self.hook.back;
    }

    /// `insertD`: `dd` → `đ`.
    fn insert_d(&mut self, data: u16, is_caps: bool) {
        let _ = data;
        self.hook.code = HookCode::WillProcess;
        self.hook.back = 0;
        for ii in (0..self.index).rev() {
            self.hook.back += 1;
            if self.chr(ii) == KEY_D {
                if self.cell(ii) & TONE_MASK != 0 {
                    // A second press takes the bar off.
                    self.hook.code = HookCode::Restore;
                    self.set_cell(ii, self.cell(ii) & !TONE_MASK);
                    self.data[self.index - 1 - ii] = self.cell(ii);
                    self.temp_disable_key = true;
                    break;
                }
                self.set_cell(ii, self.cell(ii) | TONE_MASK);
                self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
                break;
            } else {
                self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
            }
        }
        self.hook.new = self.hook.back;
        let _ = is_caps;
    }

    /// `insertAOE`: a doubled `a`/`e`/`o` (or VNI `6`) adds the `^`/`ơ` modifier.
    fn insert_aeo(&mut self, data: u16, is_caps: bool) {
        self.find_and_calculate_vowel(false);

        // `ư` + `â` is not a cluster: a second `a` after `chưa` is a chat
        // stretch, not a circumflex (`chưaa`, where OpenKey gives the
        // unspellable `chưâ`). Tested before the horn comes off below, which
        // turns every `ưa` into a `ua` that would take the `â`.
        if self.config.method != crate::Method::Vni
            && self.circumflex_after_a_horned_u(data)
            && self.spelling_accepts(self.index)
        {
            self.hook.code = HookCode::DoNothing;
            self.hook.back = 0;
            self.hook.new = 0;
            self.stretch = true;
            self.insert_key(data, is_caps, true);
            return;
        }

        for ii in self.vowel_start as usize..=self.vowel_end as usize {
            self.set_cell(ii, self.cell(ii) & !TONEW_MASK);
        }

        self.hook.code = HookCode::WillProcess;
        self.hook.back = 0;

        for ii in (0..self.index).rev() {
            self.hook.back += 1;
            if self.chr(ii) == data {
                if self.cell(ii) & TONE_MASK != 0 {
                    self.hook.code = HookCode::Restore;
                    self.set_cell(ii, self.cell(ii) & !TONE_MASK);
                    self.data[self.index - 1 - ii] = self.cell(ii);
                    if data != KEY_O {
                        // "thoòng": the `o` keeps its double press
                        self.temp_disable_key = true;
                    }
                    break;
                }
                self.set_cell(ii, self.cell(ii) | TONE_MASK);
                if !self.is_key_d(data) {
                    self.set_cell(ii, self.cell(ii) & !TONEW_MASK);
                }
                self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
                break;
            } else {
                self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
            }
        }
        self.hook.new = self.hook.back;
    }

    /// `insertW`: `w` adds `ă`/`ơ`/`ư`, or is a standalone `ư`.
    fn insert_w(&mut self, _data: u16, _is_caps: bool) {
        self.is_restored_w = false;
        self.find_and_calculate_vowel(false);

        for ii in self.vowel_start as usize..=self.vowel_end as usize {
            self.set_cell(ii, self.cell(ii) & !TONE_MASK);
        }

        let vsi = self.vowel_start as usize;
        if self.vowel_count > 1 {
            self.hook.back = (self.index - vsi) as u16;
            self.hook.new = self.hook.back;

            if (self.cell(vsi) & TONEW_MASK != 0 && self.cell(vsi + 1) & TONEW_MASK != 0)
                || (self.cell(vsi) & TONEW_MASK != 0 && self.chr(vsi + 1) == KEY_I)
                || (self.cell(vsi) & TONEW_MASK != 0 && self.chr(vsi + 1) == KEY_A)
            {
                // A second `w` restores `uo`, `ưi`, `ưa`.
                self.hook.code = HookCode::Restore;
                for ii in vsi..self.index {
                    self.set_cell(ii, self.cell(ii) & !TONEW_MASK);
                    self.data[self.index - 1 - ii] =
                        self.get_character_code(self.cell(ii)) & !STANDALONE_MASK;
                }
                self.is_restored_w = true;
                self.temp_disable_key = true;
            } else {
                self.hook.code = HookCode::WillProcess;

                if self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_O {
                    // `uơ` after an onset that ends in `h` — `huơ`, `khuơ`,
                    // `thuở` — and the `u` of `qu`. `ươ` needs a closing
                    // consonant (`hương`) or a tail (`hươu`); when one arrives,
                    // `check_grammar` adds the `ư` (`huowng` -> `hương`).
                    let h_onset = vsi >= 1 && self.chr(vsi - 1) == KEY_H;
                    let q_onset = vsi >= 1 && self.chr(vsi - 1) == KEY_Q;
                    let closed = vsi + 2 < self.index
                        && matches!(
                            self.chr(vsi + 2),
                            KEY_N | KEY_C | KEY_M | KEY_P | KEY_T | KEY_U
                        );
                    if (h_onset || q_onset) && !closed {
                        self.set_cell(vsi + 1, self.cell(vsi + 1) | TONEW_MASK);
                    } else {
                        self.set_cell(vsi, self.cell(vsi) | TONEW_MASK);
                        self.set_cell(vsi + 1, self.cell(vsi + 1) | TONEW_MASK);
                    }
                } else if (self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_A)
                    || (self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_I)
                    || (self.chr(vsi) == KEY_U && self.chr(vsi + 1) == KEY_U)
                    || (self.chr(vsi) == KEY_O && self.chr(vsi + 1) == KEY_I)
                {
                    self.set_cell(vsi, self.cell(vsi) | TONEW_MASK);
                } else if (self.chr(vsi) == KEY_I && self.chr(vsi + 1) == KEY_O)
                    || (self.chr(vsi) == KEY_O && self.chr(vsi + 1) == KEY_A)
                {
                    self.set_cell(vsi + 1, self.cell(vsi + 1) | TONEW_MASK);
                } else {
                    self.temp_disable_key = true;
                    self.is_changed = false;
                    self.hook.code = HookCode::DoNothing;
                }

                for ii in vsi..self.index {
                    self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
                }
            }

            return;
        }

        self.hook.code = HookCode::WillProcess;
        self.hook.back = 0;

        // One vowel: walk the whole cell span from the last cell down to the
        // first vowel, rewriting each and counting it. The `break`s in the
        // legacy switch leave the loop running, so `anw` rewrites both `n` and
        // `a` (`ăn`), not just the cell next to the key.
        if self.index > 0 {
            for ii in (vsi..self.index).rev() {
                self.hook.back += 1;
                let is_vowel = matches!(self.chr(ii), KEY_A | KEY_U | KEY_O);
                if !is_vowel {
                    self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
                    continue;
                }
                if self.cell(ii) & TONEW_MASK == 0 {
                    self.set_cell(ii, self.cell(ii) | TONEW_MASK);
                    self.set_cell(ii, self.cell(ii) & !TONE_MASK);
                    self.data[self.index - 1 - ii] = self.get_character_code(self.cell(ii));
                    continue;
                }
                if self.cell(ii) & STANDALONE_MASK != 0 {
                    if self.chr(ii) == KEY_U {
                        // A standalone `ư` goes back to being a `w` cell.
                        self.set_cell(ii, u32::from(KEY_W) | (self.cell(ii) & CAPS_MASK));
                    } else if self.chr(ii) == KEY_O {
                        self.hook.code = HookCode::Restore;
                        self.set_cell(ii, u32::from(KEY_O) | (self.cell(ii) & CAPS_MASK));
                        self.is_restored_w = true;
                    }
                    self.data[self.index - 1 - ii] = self.cell(ii);
                } else {
                    self.hook.code = HookCode::Restore;
                    self.set_cell(ii, self.cell(ii) & !TONEW_MASK);
                    self.data[self.index - 1 - ii] = self.cell(ii);
                    self.is_restored_w = true;
                }
                self.temp_disable_key = true;
            }
        }
        self.hook.new = self.hook.back;
    }

    /// `reverseLastStandaloneChar`: `w` → `ư` without adding a second cell.
    fn reverse_last_standalone_char(&mut self, keycode: u16, is_caps: bool) {
        self.hook.code = HookCode::WillProcess;
        self.hook.back = 0;
        self.hook.new = 1;
        self.hook.ext = crate::edit::Ext::GrammarRewrite;
        self.set_cell(
            self.index - 1,
            u32::from(keycode) | TONEW_MASK | STANDALONE_MASK | if is_caps { CAPS_MASK } else { 0 },
        );
        self.data[0] = self.get_character_code(self.cell(self.index - 1));
    }

    /// `checkForStandaloneChar`: `w`, `[`, `]` on their own become `ư`, `ơ`, `ư`.
    fn check_for_standalone_char(&mut self, data: u16, is_caps: bool, key_will_reverse: u16) {
        // The legacy read `TypingWord[_index - 1]` unconditionally, which is one
        // cell before the buffer when the word is empty; that cell is zero in
        // `.bss`, and `chr` reproduces it by reading zero past the end.
        let last = self.index.wrapping_sub(1);
        if self.chr(last) == key_will_reverse && self.cell(last) & TONEW_MASK != 0 {
            self.hook.code = HookCode::WillProcess;
            self.hook.back = 1;
            self.hook.new = 1;
            self.set_cell(
                self.index - 1,
                u32::from(data) | if is_caps { CAPS_MASK } else { 0 },
            );
            self.data[0] = self.get_character_code(self.cell(self.index - 1));
            return;
        }

        // A `u` before an `o` means the key is a second letter, not a `ư`.
        if self.index > 0 && self.chr(self.index - 1) == KEY_U && key_will_reverse == KEY_O {
            self.insert_key(key_will_reverse, is_caps, true);
            self.reverse_last_standalone_char(key_will_reverse, is_caps);
            return;
        }

        if self.index == 0 {
            self.insert_key(data, is_caps, false);
            self.reverse_last_standalone_char(key_will_reverse, is_caps);
            return;
        } else if self.index == 1 {
            for bad in STANDALONE_W_BAD {
                if self.chr(0) == *bad {
                    self.insert_key(data, is_caps, true);
                    return;
                }
            }
            self.insert_key(data, is_caps, false);
            self.reverse_last_standalone_char(key_will_reverse, is_caps);
            return;
        } else if self.index == 2 {
            for row in DOUBLE_W_ALLOWED {
                if self.chr(0) == row[0] && self.chr(1) == row[1] {
                    self.insert_key(data, is_caps, false);
                    self.reverse_last_standalone_char(key_will_reverse, is_caps);
                    return;
                }
            }
            self.insert_key(data, is_caps, true);
            return;
        }

        self.insert_key(data, is_caps, true);
    }

    /// `checkQuickConsonant`: `f` → `ph`, `g` → `ng`, `h` → `nh`, `k` → `ch`.
    pub(crate) fn check_quick_consonant(&mut self) -> bool {
        if self.index <= 1 {
            return false;
        }
        let mut handled = false;

        if self.config.quick_start_consonant {
            if let Some(pair) = QUICK_START_CONSONANT
                .iter()
                .find(|(key, _)| *key == self.chr(0))
                .map(|(_, pair)| *pair)
            {
                self.hook.code = HookCode::Restore;
                self.hook.back = self.index as u16;
                // A word already at `MAX_BUFF` cannot grow, so it gets no extra
                // character: the legacy wrote `_index + 1` and then read one
                // past `hData`, which is out of bounds in C++ too.
                // A word already at `MAX_BUFF` cannot grow, so it gets no extra
                // character: the legacy wrote `_index + 1` and then read one
                // past `hData`, which is out of bounds in C++ too.
                self.hook.new = (self.index + 1).min(crate::cell::MAX_BUFF) as u16;
                if self.index < crate::cell::MAX_BUFF - 1 {
                    self.index += 1;
                }
                for i in (2..self.index).rev() {
                    self.word[i] = self.word[i - 1];
                }
                let both_caps = self.cell(0) & CAPS_MASK != 0 && self.cell(2) & CAPS_MASK != 0;
                self.word[1] = u32::from(pair[1]) | if both_caps { CAPS_MASK } else { 0 };
                self.word[0] = u32::from(pair[0])
                    | if self.cell(0) & CAPS_MASK != 0 {
                        CAPS_MASK
                    } else {
                        0
                    };
                handled = true;
            }
        }

        if self.config.quick_end_consonant
            && self.index >= 2
            && !is_consonant(self.chr(self.index - 2))
        {
            if let Some(pair) = QUICK_END_CONSONANT
                .iter()
                .find(|(key, _)| *key == self.chr(self.index - 1))
                .map(|(_, pair)| *pair)
            {
                self.hook.code = HookCode::Restore;
                if handled {
                    // `+1` for the extra cell, unless the quick-start rewrite
                    // already filled the buffer.
                    self.hook.new += 1;
                } else {
                    self.hook.back = 1;
                    self.hook.new = 2;
                }
                if self.index < crate::cell::MAX_BUFF - 1 {
                    self.index += 1;
                }
                let caps = if self.cell(self.index - 2) & CAPS_MASK != 0 {
                    CAPS_MASK
                } else {
                    0
                };
                self.word[self.index - 1] = u32::from(pair[1]) | caps;
                self.word[self.index - 2] = u32::from(pair[0]) | caps;
                handled = true;
            }
        }

        if handled {
            self.has_handle_quick_consonant = true;
            // The word cannot grow past `MAX_BUFF`, so neither can the count of
            // characters it sends: a word that has filled the buffer gets no
            // extra cell here.
            for i in (0..self.index).rev() {
                self.data[self.index - 1 - i] = self.get_character_code(self.cell(i));
            }
            return true;
        }
        false
    }

    /// `handleQuickTelex`: `cc` → `ch`, and the other doubled pairs.
    pub(crate) fn handle_quick_telex(&mut self, data: u16, is_caps: bool) {
        let Some(pair) = QUICK_TELEX
            .iter()
            .find(|(key, _)| *key == u32::from(data))
            .map(|(_, pair)| *pair)
        else {
            return;
        };
        let caps = if is_caps { CAPS_MASK } else { 0 };
        self.hook.code = HookCode::WillProcess;
        self.hook.back = 1;
        self.hook.new = 2;
        self.data[1] = u32::from(pair[0]) | caps;
        self.data[0] = u32::from(pair[1]) | caps;
        self.insert_key(pair[1], is_caps, false);
    }

    /// `checkRestoreIfWrongSpelling`: put the raw keys back on a word break.
    pub(crate) fn check_restore_if_wrong_spelling(&mut self, handle: HookCode) -> bool {
        // A stretched word is not a misspelt one: `rồiii` is `rồi` plus two
        // `i`, and going back to `roofiii` loses the syllable the person typed.
        // A tone key typed twice after a closed syllable is the same kind of
        // repeat (`dungsss`).
        if self.stretch || self.is_stretched() || self.is_tone_stretch() || self.split_word {
            return false;
        }
        for ii in 0..self.index {
            if !is_consonant(self.chr(ii))
                && (self.cell(ii) & MARK_MASK != 0
                    || self.cell(ii) & TONE_MASK != 0
                    || self.cell(ii) & TONEW_MASK != 0)
            {
                self.hook.code = handle;
                self.hook.back = self.index as u16;
                self.hook.new = self.state_index as u16;
                for i in 0..self.state_index {
                    let cell = self.key_states[i];
                    self.set_cell(i, cell);
                    self.data[self.state_index - 1 - i] = cell;
                }
                self.index = self.state_index;
                return true;
            }
        }
        false
    }

    /// `checkGrammar`: move a tone that landed on the wrong vowel, and insert the
    /// one the word already has when the tail changed.
    pub(crate) fn check_grammar(&mut self, delta_backspace: i32) {
        if self.index <= 1 || self.index >= crate::cell::MAX_BUFF {
            return;
        }

        self.find_and_calculate_vowel(true);
        if self.vowel_count == 0 {
            return;
        }

        self.is_checked_grammar = false;
        let l = self.vowel_start as usize;

        // "thuơn", "ưoi", "ưom", "ưoc": a `u` + `o` pair takes the modifier on
        // both letters once a closing consonant follows.
        if self.index >= 3 {
            for i in (0..self.index).rev() {
                // `u` as well: `hươu`, `khươu`. The `u` of `qu` is the onset's
                // own letter, so it never counts.
                if matches!(
                    self.chr(i),
                    KEY_N | KEY_C | KEY_I | KEY_M | KEY_P | KEY_T | KEY_U
                ) && i >= 2
                    && self.chr(i - 1) == KEY_O
                    && self.chr(i - 2) == KEY_U
                    // A `u` tail needs a consonant onset: `hươu` is a word,
                    // `ưou` and `auơu` are letters the legacy leaves alone.
                    && (!matches!(self.chr(i), KEY_U)
                        || (i >= 3 && self.chr(i - 3) == KEY_H))
                    && !(i >= 3 && self.chr(i - 3) == KEY_Q)
                    && (self.cell(i - 1) & TONEW_MASK != 0) != (self.cell(i - 2) & TONEW_MASK != 0)
                {
                    self.set_cell(i - 2, self.cell(i - 2) | TONEW_MASK);
                    self.set_cell(i - 1, self.cell(i - 1) | TONEW_MASK);
                    self.is_checked_grammar = true;
                    break;
                }
            }
        }

        // Move the existing mark to where it now belongs.
        if self.index >= 2 {
            for i in l..=self.vowel_end as usize {
                if self.cell(i) & MARK_MASK != 0 {
                    let mark = self.cell(i) & MARK_MASK;
                    self.set_cell(i, self.cell(i) & !MARK_MASK);
                    self.insert_mark(mark, false);
                    if i != self.vowel_will_set_mark as usize {
                        self.is_checked_grammar = true;
                    }
                    break;
                }
            }
        }

        if self.is_checked_grammar {
            if self.hook.code == HookCode::DoNothing {
                self.hook.code = HookCode::WillProcess;
            }
            self.hook.back = 0;

            for i in (l..self.index).rev() {
                self.hook.back += 1;
                self.data[self.index - 1 - i] = self.get_character_code(self.cell(i));
            }
            self.hook.new = self.hook.back;
            self.hook.back = (self.hook.back as i32 + delta_backspace).max(0) as u16;
            self.hook.ext = crate::edit::Ext::GrammarRewrite;
        }
    }

    // ---- which key is which, per input method --------------------------

    fn processing(&self) -> [u16; 11] {
        processing(self.config.method)
    }

    fn is_key_s(&self, key: u16) -> bool {
        self.processing()[0] == key
    }
    fn is_key_f(&self, key: u16) -> bool {
        self.processing()[1] == key
    }
    fn is_key_r(&self, key: u16) -> bool {
        self.processing()[2] == key
    }
    fn is_key_x(&self, key: u16) -> bool {
        self.processing()[3] == key
    }
    fn is_key_j(&self, key: u16) -> bool {
        self.processing()[4] == key
    }
    fn is_key_double(&self, key: u16) -> bool {
        let p = self.processing();
        if self.config.method == crate::Method::Vni {
            p[6] == key
        } else {
            p[5] == key || p[6] == key || p[7] == key
        }
    }
    fn is_key_w(&self, key: u16) -> bool {
        let p = self.processing();
        if self.config.method == crate::Method::Vni {
            p[8] == key || p[7] == key
        } else {
            p[8] == key
        }
    }
    pub(crate) fn is_key_d(&self, key: u16) -> bool {
        self.processing()[9] == key
    }
    fn is_key_z(&self, key: u16) -> bool {
        self.processing()[10] == key
    }
    fn is_mark_key(&self, key: u16) -> bool {
        self.is_key_s(key)
            || self.is_key_f(key)
            || self.is_key_r(key)
            || self.is_key_j(key)
            || self.is_key_x(key)
    }
}

/// The macOS virtual keycode of a key, the numbering the legacy C++ engine's
/// tables and masks use (`engine/platforms/mac.h`).
///
/// The port keys its tables by the character a key types, which is right
/// everywhere except where the legacy code did bit arithmetic on the keycode
/// itself; there the original numbering is reproduced, so its masks keep the
/// original meaning. `0` for a key the macOS layout did not name.
fn mac_keycode(key: u16) -> u32 {
    let code: u8 = match key as u8 as char {
        'a' => 0,
        's' => 1,
        'd' => 2,
        'f' => 3,
        'h' => 4,
        'g' => 5,
        'z' => 6,
        'x' => 7,
        'c' => 8,
        'v' => 9,
        'b' => 11,
        'q' => 12,
        'w' => 13,
        'e' => 14,
        'r' => 15,
        'y' => 16,
        't' => 17,
        '1' => 18,
        '2' => 19,
        '3' => 20,
        '4' => 21,
        '6' => 22,
        '5' => 23,
        '=' => 24,
        '9' => 25,
        '7' => 26,
        '-' => 27,
        '8' => 28,
        '0' => 29,
        ']' => 30,
        'o' => 31,
        'u' => 32,
        '[' => 33,
        'i' => 34,
        'p' => 35,
        '\n' => 36,
        'l' => 37,
        'j' => 38,
        '\'' => 39,
        'k' => 40,
        ';' => 41,
        '\\' => 42,
        ',' => 43,
        '/' => 44,
        'n' => 45,
        'm' => 46,
        '.' => 47,
        '\t' => 48,
        ' ' => 49,
        '`' => 50,
        _ => 0,
    };
    code as u32
}
