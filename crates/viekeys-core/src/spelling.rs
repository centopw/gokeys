//! The spelling gate: may this word be transformed at all?
//!
//! The legacy `checkSpelling()` (`Engine.cpp:176`), ported as it behaves rather
//! than as a grammarian would write it: the gate accepts a few unspellable words
//! and rejects a few spellable ones, and every one of those quirks is pinned by
//! a golden vector (`docs/02-input-pipeline.md` §6).
//!
//! It sets three things: whether the consonant skeleton is legal
//! (`spelling_ok`), whether the vowel cluster is legal (`spelling_vowel_ok`,
//! only verified when `force` is set — on space and on a word break), and the
//! gate itself (`temp_disable_key`, cleared again by the next `d` after a
//! consonant, or by a failed transform).

use crate::cell::{
    is_consonant, CONSONANT_ALLOW_MASK, END_CONSONANT_MASK, MARK1_MASK, MARK5_MASK, MARK_MASK,
    TONEW_MASK, TONE_MASK,
};
use crate::engine::Engine;
use crate::tables::{
    CONSONANT_TABLE, END_CONSONANT_TABLE, KEY_C, KEY_G, KEY_H, KEY_I, KEY_Q, KEY_RIGHT_BRACKET,
    KEY_T, KEY_U, VOWEL_COMBINE,
};

impl Engine {
    /// The legacy `checkSpelling(forceCheckVowel)`.
    pub(crate) fn check_spelling(&mut self, force: bool) {
        self.spelling_ok = false;
        self.spelling_vowel_ok = true;

        let mut end = self.index;
        if self.index > 0 && self.chr(self.index - 1) == KEY_RIGHT_BRACKET {
            // A `]` closing a standalone `ư` is not part of the word.
            end = self.index - 1;
        }

        if end == 0 {
            self.spelling_ok = true;
            self.temp_disable_key = !(self.spelling_ok && self.spelling_vowel_ok);
            return;
        }

        // The opening consonant: `j` ends up as the number of characters it
        // consumed, which is also where the vowel search starts. It is one
        // shared variable in the legacy loop, so after a full pass it holds the
        // row length and after a mismatch the failing column — ported as such,
        // because the vowel search reads it.
        let mut j = 0usize;
        if is_consonant(self.chr(0)) {
            'rows: for row in CONSONANT_TABLE {
                let mut flag = end < row.len();
                j = 0;
                while j < row.len() {
                    let quick_start = if self.config.quick_start_consonant {
                        END_CONSONANT_MASK
                    } else {
                        0
                    };
                    let zfwj = if self.config.allow_consonant_zfwj {
                        CONSONANT_ALLOW_MASK
                    } else {
                        0
                    };
                    let entry = u32::from(row[j]);
                    if end > j
                        && (entry & !quick_start) != u32::from(self.chr(j))
                        && (entry & !zfwj) != u32::from(self.chr(j))
                    {
                        flag = true;
                        break;
                    }
                    j += 1;
                }
                if flag {
                    continue;
                }
                break 'rows;
            }
        }

        if j == end {
            // `d` alone, and every row that consumed the whole opening.
            self.spelling_ok = true;
        }

        let mut k = j;
        self.vowel_start = k as u8;

        if self.chr(self.vowel_start as usize) == KEY_U
            && k > 0
            && k + 1 < end
            && self.chr(k - 1) == KEY_Q
        {
            // "que't": the `u` after `q` is not a vowel.
            k += 1;
            j = k;
            self.vowel_start = k as u8;
        } else if self.index >= 2
            && self.chr(0) == KEY_G
            && self.chr(1) == KEY_I
            && is_consonant(self.chr(2))
        {
            // "gìn": the `i` in `gi` is part of the consonant.
            self.vowel_start = 1;
            k = 1;
            j = 1;
        }

        for _ in 0..3 {
            if k < end && !is_consonant(self.chr(k)) {
                k += 1;
                self.vowel_end = k as u8;
            }
        }

        if k > j {
            self.spelling_vowel_ok = false;

            if k - j > 1 && force {
                let rows = VOWEL_COMBINE
                    .iter()
                    .find(|(key, _)| u32::from(self.chr(j)) == u32::from(*key))
                    .map_or(&[][..], |(_, rows)| *rows);
                for row in rows {
                    let mut flag = false;
                    let mut ii = 1usize;
                    while ii < row.len() {
                        if j + ii - 1 < end
                            && row[ii]
                                != u32::from(self.chr(j + ii - 1))
                                    | (self.cell(j + ii - 1) & TONEW_MASK)
                                    | (self.cell(j + ii - 1) & TONE_MASK)
                        {
                            flag = true;
                            break;
                        }
                        ii += 1;
                    }
                    let ends_on_vowel = j + ii - 1 < end && !is_consonant(self.chr(j + ii - 1));
                    if flag || (k < end && row[0] == 0) || ends_on_vowel {
                        continue;
                    }
                    self.spelling_vowel_ok = true;
                    break;
                }
            } else if !is_consonant(self.chr(j)) {
                self.spelling_vowel_ok = true;
            }

            // The closing consonant, again through the shared `j`.
            for row in END_CONSONANT_TABLE {
                let mut flag = false;
                j = 0;
                while j < row.len() {
                    let quick_end = if self.config.quick_end_consonant {
                        END_CONSONANT_MASK
                    } else {
                        0
                    };
                    if end > k + j && (u32::from(row[j]) & !quick_end) != u32::from(self.chr(k + j))
                    {
                        flag = true;
                        break;
                    }
                    j += 1;
                }
                if !flag && k + j >= end {
                    self.spelling_ok = true;
                    break;
                }
            }

            // `ch` and `t` cannot carry hỏi, ngã or nặng: the legacy tests both
            // endings and shuts the same gate.
            if self.spelling_ok {
                let ch = self.index >= 3
                    && self.chr(self.index - 1) == KEY_H
                    && self.chr(self.index - 2) == KEY_C
                    && !((self.cell(self.index - 3) & MARK1_MASK != 0)
                        || (self.cell(self.index - 3) & MARK5_MASK != 0)
                        || (self.cell(self.index - 3) & MARK_MASK == 0));
                let t = self.index >= 2
                    && self.chr(self.index - 1) == KEY_T
                    && !((self.cell(self.index - 2) & MARK1_MASK != 0)
                        || (self.cell(self.index - 2) & MARK5_MASK != 0)
                        || (self.cell(self.index - 2) & MARK_MASK == 0));
                if ch || t {
                    self.spelling_ok = false;
                }
            }
        }

        self.temp_disable_key = !(self.spelling_ok && self.spelling_vowel_ok);
    }
}
