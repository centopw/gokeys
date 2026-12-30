//! The encoder: packed word to emitted characters.
//!
//! Home of the legacy `getCharacterCode()` (`Engine.cpp:501`), the only place a
//! code table is consulted (`docs/02-input-pipeline.md` §8), plus the reverse
//! step the host used to turn one `charData` unit into typed text.
//!
//! # What one emitted character is
//!
//! A cell can need more than one platform character: `á` is one character in
//! Unicode but two bytes in VNI Windows (`a` + `ù`), and the legacy host wrote
//! a two-byte character low byte first, high byte only when above 32. So the
//! engine emits **one character per unit**, the unit being whatever the code
//! table returned:
//!
//! | encoding | unit (the character [`Engine::unit_char`] returns) |
//! |---|---|
//! | Unicode | the UTF-16 unit, i.e. the character |
//! | Unicode compound | `base \| (mark << 13)`, a packed pair the transport splits |
//! | TCVN3, VNI Windows, CP1258 | the legacy 1–2 bytes, low byte in the low half |
//!
//! A transport applies the inverse of that table — the golden harness does it
//! in `docs/harness/driver.cpp:renderUnit` — which keeps one engine cell one
//! delete unit for the backspace count.

use crate::cell::{
    cell_to_char, CAPS_MASK, CHAR_CODE_MASK, CHAR_MASK, MARK1_MASK, MARK2_MASK, MARK3_MASK,
    MARK4_MASK, MARK5_MASK, MARK_MASK, PURE_CHARACTER_MASK, TONEW_MASK, TONE_MASK,
};
use crate::tables::{CODE_TABLE, KEY_A, KEY_E, KEY_O, KEY_U};

/// Mark → the index of its first code-table column.
fn mark_column(mark: u32) -> i16 {
    match mark {
        MARK1_MASK => 0,
        MARK2_MASK => 2,
        MARK3_MASK => 4,
        MARK4_MASK => 6,
        MARK5_MASK => 8,
        _ => -2,
    }
}

/// One table row for `key`, if this charset encodes it.
fn table_row<'a>(table: &'a [(u32, &'a [u16])], key: u32) -> Option<&'a [u16]> {
    table
        .iter()
        .find(|(candidate, _)| *candidate == key)
        .map(|(_, row)| *row)
}

/// The legacy `getCharacterCode`: the unit to type for one cell.
pub(crate) fn character_code(encoding: usize, data: u32) -> u32 {
    let table = CODE_TABLE[encoding];
    let caps_elem = u32::from(data & CAPS_MASK == 0);
    let mut key = data & CHAR_MASK;

    if data & MARK_MASK != 0 {
        let mut mark_elem = mark_column(data & MARK_MASK);
        mark_elem += caps_elem as i16;
        let plain_vowel = key == u32::from(KEY_A)
            || key == u32::from(KEY_O)
            || key == u32::from(KEY_U)
            || key == u32::from(KEY_E);
        if plain_vowel && data & (TONE_MASK | TONEW_MASK) == 0 {
            // A plain vowel with a mark uses the ten tone columns, not the four
            // modifier columns.
            mark_elem += 4;
        }

        if data & TONE_MASK != 0 {
            key |= TONE_MASK;
        } else if data & TONEW_MASK != 0 {
            key |= TONEW_MASK;
        }

        let Some(row) = table_row(table, key) else {
            return data; // not found: the cell stays a keyboard code
        };
        return match usize::try_from(mark_elem).ok().and_then(|i| row.get(i)) {
            Some(unit) => u32::from(*unit) | CHAR_CODE_MASK,
            None => data,
        };
    }

    let Some(row) = table_row(table, key) else {
        return data;
    };
    if data & TONE_MASK != 0 {
        return row
            .get(caps_elem as usize)
            .map_or(data, |u| u32::from(*u) | CHAR_CODE_MASK);
    }
    if data & TONEW_MASK != 0 {
        return row
            .get(caps_elem as usize + 2)
            .map_or(data, |u| u32::from(*u) | CHAR_CODE_MASK);
    }
    data
}

/// The character one emitted unit types, or `None` if it types nothing.
///
/// An edit's text carries one character per unit and the transport splits it
/// back with [`Encoding::typed`](crate::Encoding::typed). The legacy one-byte
/// charsets pack two bytes into the unit (`0xDE61` is `a` plus the CP1258 tilde
/// byte `0xDE`), and some of those packed values fall in the UTF-16 surrogate
/// range, which no `char` can hold. Such a unit is carried in the private-use
/// plane (`+ 0xF0000`) and [`Encoding::typed`](crate::Encoding::typed) undoes
/// that shift; without it the character was dropped and CP1258 lost every
/// tilde.
pub(crate) fn unit_char(unit: u32) -> Option<char> {
    let code = unit & CHAR_MASK;
    if unit & PURE_CHARACTER_MASK != 0 {
        return char::from_u32(code);
    }
    if unit & CHAR_CODE_MASK == 0 {
        // A raw cell, which the host turns back into a character with an exact
        // `keyCodeToCharacter` lookup. A cell carrying any other flag — a
        // standalone `ư`, a `TONEW` vowel — has no entry there and types
        // nothing, even though its low half looks like a character.
        if unit & !(CHAR_MASK | CAPS_MASK) != 0 {
            return None;
        }
        return cell_to_char(unit);
    }
    char::from_u32(pack_unit(code))
}

/// The private-use offset a surrogate-range packed unit is carried under.
const SURROGATE_CARRY: u32 = 0xF0000;

/// A packed unit as the `char` an edit's text carries for it.
pub(crate) fn pack_unit(code: u32) -> u32 {
    if (0xD800..=0xDFFF).contains(&code) {
        code + SURROGATE_CARRY
    } else {
        code
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{KEY_A, KEY_D};

    #[test]
    fn unicode_encodes_a_marked_vowel() {
        let a = u32::from(KEY_A);
        assert_eq!(
            unit_char(character_code(0, a | MARK1_MASK)),
            Some('á'),
            "sắc on a plain a"
        );
        assert_eq!(
            unit_char(character_code(0, a | TONEW_MASK | MARK1_MASK)),
            Some('ắ')
        );
    }

    #[test]
    fn tcvn3_encodes_a_byte() {
        let unit = character_code(1, u32::from(KEY_A) | MARK1_MASK);
        assert_eq!(unit & CHAR_MASK, 0xB8, "legacy TCVN3 á");
    }

    #[test]
    fn vni_encodes_a_low_byte_then_a_mark_byte() {
        let unit = character_code(2, u32::from(KEY_A) | MARK1_MASK);
        assert_eq!(unit & 0xFF, 0x61, "the base letter stays ASCII");
        assert_eq!((unit >> 8) & 0xFF, 0xF9, "the mark byte rides above it");
    }

    #[test]
    fn a_key_outside_the_table_stays_a_keyboard_code() {
        let unit = character_code(0, u32::from(KEY_D));
        assert_eq!(unit, u32::from(KEY_D));
        assert_eq!(unit_char(unit), Some('d'));
    }
}
