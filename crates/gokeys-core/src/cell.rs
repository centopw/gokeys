//! One packed word cell: the legacy `TypingWord` element.
//!
//! The legacy engine kept the in-flight word as `Uint32` cells, each a keycode
//! in the low 16 bits plus flags above it (`docs/02-input-pipeline.md` §4):
//!
//! ```text
//! bit 16      caps
//! bit 17      tone `^`
//! bit 18      tone `w`
//! bits 19-23  the mark (sắc, huyền, hỏi, ngã, nặng)
//! bit 24      standalone key (`w`, `[`, `]`)
//! bit 25      character code, not a keyboard code
//! ```
//!
//! The legacy engine numbered keys with macOS virtual keycodes because the app
//! shipped that header. Nothing in the engine compares a keycode against
//! anything but another keycode or a table entry, so the port numbers a key by
//! the character it types ([`char_to_cell`]) and keeps the same flags. That is
//! what lets [`crate::tables`] be generated from the legacy tables unchanged:
//! only the numbers behind `KEY_A` … differ, and both sides agree on them.

use crate::tables::{
    KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8, KEY_9, KEY_A, KEY_BACKQUOTE,
    KEY_BACK_SLASH, KEY_COMMA, KEY_DOT, KEY_E, KEY_EQUALS, KEY_I, KEY_LEFT_BRACKET, KEY_MINUS,
    KEY_O, KEY_QUOTE, KEY_RIGHT_BRACKET, KEY_SEMICOLON, KEY_SLASH, KEY_TAB, KEY_U, KEY_Y,
};
/// Longest word the engine keeps in cells (`MAX_BUFF`); longer words spill into
/// the history so a backspace can refill the buffer.
pub const MAX_BUFF: usize = 32;

/// The cell was typed with CapsLock on.
pub const CAPS_MASK: u32 = 0x0001_0000;
/// The cell has the `^` modifier (`â`, `ê`, `ô`).
pub const TONE_MASK: u32 = 0x0002_0000;
/// The cell has the `w` modifier (`ă`, `ư`, `ơ`).
pub const TONEW_MASK: u32 = 0x0004_0000;
/// Sắc.
pub const MARK1_MASK: u32 = 0x0008_0000;
/// Huyền.
pub const MARK2_MASK: u32 = 0x0010_0000;
/// Hỏi.
pub const MARK3_MASK: u32 = 0x0020_0000;
/// Ngã.
pub const MARK4_MASK: u32 = 0x0040_0000;
/// Nặng.
pub const MARK5_MASK: u32 = 0x0080_0000;
/// Any mark.
pub const MARK_MASK: u32 = 0x00F8_0000;
/// The low half: the keycode, or the character code once encoded.
pub const CHAR_MASK: u32 = 0x0000_FFFF;
/// The cell came from a standalone key (`w`, `[`, `]`).
pub const STANDALONE_MASK: u32 = 0x0100_0000;
/// The low half is a code-table character, not a keyboard code.
pub const CHAR_CODE_MASK: u32 = 0x0200_0000;
/// The low half is a character to emit verbatim (macro text outside the tables).
pub const PURE_CHARACTER_MASK: u32 = 0x8000_0000;

/// End-consonant-only row in the vowel tables: the key after the vowel may not
/// be its own consonant, it only closes the syllable (`anh`, `ach`).
pub const END_CONSONANT_MASK: u32 = 0x0000_4000;
/// Consonant allowed only by `vAllowConsonantZFWJ`.
pub const CONSONANT_ALLOW_MASK: u32 = 0x0000_8000;

/// The six vowel letters.
pub const VOWELS: [u16; 6] = [KEY_A, KEY_E, KEY_I, KEY_O, KEY_U, KEY_Y];

/// The legacy `IS_CONSONANT`: everything but the six vowel letters.
pub fn is_consonant(key: u16) -> bool {
    !VOWELS.contains(&key)
}

/// The cell's keycode or character code: the legacy `CHR()`, which casts the
/// cell to `u16` and so drops every flag except the two table-only bits.
pub fn chr_of(cell: u32) -> u16 {
    cell as u16
}

/// The cell a character types: the legacy `_characterMap`.
///
/// `None` for a character no key types, which the legacy harness rejected and
/// the transport should treat as a word break.
pub fn char_to_cell(c: char) -> Option<u32> {
    let cell = match c {
        'a'..='z' => c as u32,
        'A'..='Z' => c.to_ascii_lowercase() as u32 | CAPS_MASK,
        '0'..='9' | ' ' | '`' | '-' | '=' | '[' | ']' | '\\' | ';' | '\'' | ',' | '.' | '/' => {
            c as u32
        }
        '!' => u32::from(KEY_1) | CAPS_MASK,
        '@' => u32::from(KEY_2) | CAPS_MASK,
        '#' => u32::from(KEY_3) | CAPS_MASK,
        '$' => u32::from(KEY_4) | CAPS_MASK,
        '%' => u32::from(KEY_5) | CAPS_MASK,
        '^' => u32::from(KEY_6) | CAPS_MASK,
        '&' => u32::from(KEY_7) | CAPS_MASK,
        '*' => u32::from(KEY_8) | CAPS_MASK,
        '(' => u32::from(KEY_9) | CAPS_MASK,
        ')' => u32::from(KEY_0) | CAPS_MASK,
        '~' => u32::from(KEY_BACKQUOTE) | CAPS_MASK,
        '_' => u32::from(KEY_MINUS) | CAPS_MASK,
        '+' => u32::from(KEY_EQUALS) | CAPS_MASK,
        '{' => u32::from(KEY_LEFT_BRACKET) | CAPS_MASK,
        '}' => u32::from(KEY_RIGHT_BRACKET) | CAPS_MASK,
        '|' => u32::from(KEY_BACK_SLASH) | CAPS_MASK,
        ':' => u32::from(KEY_SEMICOLON) | CAPS_MASK,
        '"' => u32::from(KEY_QUOTE) | CAPS_MASK,
        '<' => u32::from(KEY_COMMA) | CAPS_MASK,
        '>' => u32::from(KEY_DOT) | CAPS_MASK,
        '?' => u32::from(KEY_SLASH) | CAPS_MASK,
        _ => return None,
    };
    Some(cell)
}

/// The character a raw keycode types: the legacy `keyCodeToCharacter`.
///
/// Used for cells that never reached a code table — a plain `q`, a digit, a
/// bracket — which the transport replays as themselves. The legacy function was
/// an exact reverse lookup in `_characterMap`, which held both cases of a letter
/// and the shifted symbol of every other key (`KEY_1|CAPS_MASK` → `!`), so this
/// is the exact inverse of [`char_to_cell`] for the keys it names.
pub fn cell_to_char(cell: u32) -> Option<char> {
    let key = (cell & CHAR_MASK) as u8 as char;
    if cell & CAPS_MASK != 0 {
        return Some(match key {
            'a'..='z' => key.to_ascii_uppercase(),
            '1' => '!',
            '2' => '@',
            '3' => '#',
            '4' => '$',
            '5' => '%',
            '6' => '^',
            '7' => '&',
            '8' => '*',
            '9' => '(',
            '0' => ')',
            '`' => '~',
            '-' => '_',
            '=' => '+',
            '[' => '{',
            ']' => '}',
            '\\' => '|',
            ';' => ':',
            '\'' => '"',
            ',' => '<',
            '.' => '>',
            '/' => '?',
            _ => return None,
        });
    }
    match key {
        'a'..='z'
        | '0'..='9'
        | ' '
        | '`'
        | '-'
        | '='
        | '['
        | ']'
        | '\\'
        | ';'
        | '\''
        | ','
        | '.'
        | '/' => Some(key),
        _ => None,
    }
}

/// True for the legacy `_charKeyCode` set: the punctuation and digit keys that
/// break a word but still type a character. Letters are *not* in it — the
/// engine keeps those as word cells, not as special characters.
pub fn is_char_key(key: u16) -> bool {
    CHAR_KEYS.contains(&key)
}

/// The legacy `_charKeyCode`: punctuation and digits, the break keys whose own
/// character the host types.
const CHAR_KEYS: [u16; 21] = [
    KEY_0,
    KEY_1,
    KEY_2,
    KEY_3,
    KEY_4,
    KEY_5,
    KEY_6,
    KEY_7,
    KEY_8,
    KEY_9,
    KEY_BACKQUOTE,
    KEY_MINUS,
    KEY_EQUALS,
    KEY_LEFT_BRACKET,
    KEY_RIGHT_BRACKET,
    KEY_BACK_SLASH,
    KEY_SEMICOLON,
    KEY_QUOTE,
    KEY_COMMA,
    KEY_DOT,
    KEY_SLASH,
];

/// True for the legacy `_breakCode` set: keys that end the word.
pub fn is_word_break_code(key: u16) -> bool {
    WORD_BREAK_CODES.contains(&key)
}

/// The legacy `_breakCode` punctuation: every break key that types a character.
const WORD_BREAK_CODES: [u16; 9] = [
    crate::tables::KEY_COMMA,
    KEY_DOT,
    KEY_SLASH,
    KEY_SEMICOLON,
    KEY_QUOTE,
    KEY_BACK_SLASH,
    KEY_MINUS,
    KEY_EQUALS,
    KEY_BACKQUOTE,
];

/// True for the legacy `_macroBreakCode` set: keys that may complete a macro.
pub fn is_macro_break_code(key: u16) -> bool {
    MACRO_BREAK_CODES.contains(&key)
}

/// The legacy `_macroBreakCode`: breaks that may complete a macro.
const MACRO_BREAK_CODES: [u16; 9] = [
    crate::tables::KEY_RETURN,
    crate::tables::KEY_COMMA,
    KEY_DOT,
    KEY_SLASH,
    KEY_SEMICOLON,
    KEY_QUOTE,
    KEY_BACK_SLASH,
    KEY_MINUS,
    KEY_EQUALS,
];

/// True for a key that ends a shortcut: the space (which has a branch of its
/// own), Return, Tab, and the punctuation a word ends on — `.` `,` `!` `?` `;`
/// `:` `)` `]` `}` `"` `'` — plus the legacy set OpenKey expanded on (`/` `\`
/// `-` `=` `` ` ``).
///
/// This is a superset of the legacy `_macroBreakCode`: the shifted digits (`!`,
/// `)`) and `]`/`}` were word breaks that never completed a shortcut, and
/// English mode had only Space.
pub fn is_shortcut_end(key: u16, shifted: bool) -> bool {
    if shifted && (key == KEY_1 || key == KEY_0) {
        return true;
    }
    key == KEY_RIGHT_BRACKET || key == KEY_TAB || is_macro_break_code(key)
}

/// True for a key that opens what it types and starts a fresh shortcut behind
/// itself: `(`, `[`, `{`, `"` and `'`.
///
/// These marks are beside the typed text, not part of it, so `(ko)` expands the
/// `ko` and leaves the brackets where they are.
pub fn is_shortcut_opener(key: u16, shifted: bool) -> bool {
    key == KEY_LEFT_BRACKET || key == KEY_QUOTE || (key == KEY_9 && shifted)
}

/// True for `1`…`0`: the VNI keys, and word breaks when Shift is held.
pub fn is_number_key(key: u16) -> bool {
    NUMBER_KEYS.contains(&key)
}

/// The legacy `IS_NUMBER_KEY`.
const NUMBER_KEYS: [u16; 10] = [
    KEY_0, KEY_1, KEY_2, KEY_3, KEY_4, KEY_5, KEY_6, KEY_7, KEY_8, KEY_9,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{KEY_B, KEY_D, KEY_SPACE};

    #[test]
    fn a_key_types_its_character() {
        assert_eq!(char_to_cell('a'), Some(u32::from(KEY_A)));
        assert_eq!(char_to_cell('A'), Some(u32::from(KEY_A) | CAPS_MASK));
        assert_eq!(char_to_cell('!'), Some(u32::from(KEY_1) | CAPS_MASK));
        assert_eq!(char_to_cell(' '), Some(u32::from(KEY_SPACE)));
        assert_eq!(char_to_cell('é'), None);
    }

    #[test]
    fn a_raw_cell_types_its_character_back() {
        assert_eq!(cell_to_char(u32::from(KEY_A)), Some('a'));
        assert_eq!(cell_to_char(u32::from(KEY_A) | CAPS_MASK), Some('A'));
        assert_eq!(cell_to_char(u32::from(KEY_SPACE)), Some(' '));
        assert_eq!(cell_to_char(u32::from(KEY_1) | CAPS_MASK), Some('!'));
        assert_eq!(cell_to_char(0x1EA1), None);
    }

    #[test]
    fn vowels_are_the_six_letters() {
        for v in [KEY_A, KEY_E, KEY_I, KEY_O, KEY_U, KEY_Y] {
            assert!(!is_consonant(v));
        }
        assert!(is_consonant(KEY_B));
        assert!(is_consonant(KEY_D));
    }

    #[test]
    fn word_break_and_macro_break_sets_differ_by_the_dot() {
        assert!(is_word_break_code(KEY_COMMA));
        assert!(is_macro_break_code(KEY_COMMA));
        assert!(!is_word_break_code(KEY_SPACE), "space has its own branch");
        assert!(!is_macro_break_code(KEY_SPACE));
        assert!(!is_char_key(KEY_SPACE));
        assert!(is_char_key(KEY_COMMA));
    }

    #[test]
    fn chr_drops_every_flag() {
        let cell = u32::from(KEY_A) | CAPS_MASK | MARK1_MASK;
        assert_eq!(chr_of(cell), KEY_A);
    }
}
