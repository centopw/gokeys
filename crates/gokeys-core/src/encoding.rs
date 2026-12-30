//! Output encoding (the legacy `vCodeTable`).

use serde::{Deserialize, Serialize};

/// Character set every emitted character is encoded in: the legacy
/// `vCodeTable` values, 0..=4.
///
/// The names are part of the golden-file format (`code_table` in
/// `docs/harness/golden.json`).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    /// Unicode, legacy 0. The default, and the only one every target can type.
    #[default]
    Unicode,
    /// TCVN3 (ABC), legacy 1: one byte per character.
    #[serde(rename = "tcvn3")]
    Tcvn3,
    /// VNI Windows, legacy 2: one byte per character.
    #[serde(rename = "vni_windows")]
    VniWindows,
    /// Unicode compound (dấu rời), legacy 3: combining marks as separate chars.
    #[serde(rename = "unicode_compound")]
    UnicodeCompound,
    /// CP1258, legacy 4: Windows Vietnamese code page.
    #[serde(rename = "cp1258")]
    Cp1258,
}

impl Encoding {
    /// Every encoding, in legacy id order.
    pub const ALL: [Encoding; 5] = [
        Encoding::Unicode,
        Encoding::Tcvn3,
        Encoding::VniWindows,
        Encoding::UnicodeCompound,
        Encoding::Cp1258,
    ];

    /// The legacy `vCodeTable` value.
    pub const fn legacy_id(self) -> u8 {
        match self {
            Encoding::Unicode => 0,
            Encoding::Tcvn3 => 1,
            Encoding::VniWindows => 2,
            Encoding::UnicodeCompound => 3,
            Encoding::Cp1258 => 4,
        }
    }

    /// Decode a legacy `vCodeTable` value; `None` when out of range.
    pub const fn from_legacy_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Encoding::Unicode),
            1 => Some(Encoding::Tcvn3),
            2 => Some(Encoding::VniWindows),
            3 => Some(Encoding::UnicodeCompound),
            4 => Some(Encoding::Cp1258),
            _ => None,
        }
    }

    /// Human label, as the settings UI shows it.
    pub const fn label(self) -> &'static str {
        match self {
            Encoding::Unicode => "Unicode",
            Encoding::Tcvn3 => "TCVN3 (ABC)",
            Encoding::VniWindows => "VNI Windows",
            Encoding::UnicodeCompound => "Unicode tổ hợp",
            Encoding::Cp1258 => "CP1258",
        }
    }

    /// The one or two characters a transport types for one engine unit: the
    /// inverse of the packing an edit's text uses.
    ///
    /// An edit's `text` has one character per engine cell, i.e. one packed
    /// [`unit`](crate::encode) per character, and `unit as u32` is its packed
    /// code. How many characters that unit puts on screen depends on the
    /// charset: Unicode writes one, Unicode compound (dấu rời) writes a base
    /// letter and then its combining mark, and the legacy one-byte charsets
    /// (TCVN3, VNI Windows, CP1258) write the low byte and then the high byte
    /// only when it carries anything (legacy `HIBYTE(unit) > 32`). Each returned
    /// character of a one-byte charset is that byte, `char::from(byte)`, for the
    /// transport to write as one byte.
    ///
    /// So a unit takes `1 + second.is_some()` characters on screen, and a
    /// transport must post all of them for the field to match the engine. This
    /// is the only place the split lives: the converter reads it back, the
    /// transports post it.
    pub fn typed(self, unit: u32) -> (char, Option<char>) {
        // A packed unit in the UTF-16 surrogate range cannot be a `char`, so an
        // edit's text carries it shifted into the private-use plane
        // (`crate::encode::pack_unit`). Undo that here, or the bytes split from
        // the wrong half and CP1258 drops its tilde column.
        let unit = if (0xFD800..=0xFDFFF).contains(&unit) {
            unit - 0xF0000
        } else {
            unit
        };
        let code = unit;
        match self {
            Encoding::Unicode | Encoding::Tcvn3 => (
                char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER),
                None,
            ),
            Encoding::VniWindows | Encoding::Cp1258 => {
                let low = char::from((code & 0xFF) as u8);
                let high = ((code >> 8) & 0xFF) as u8;
                (low, (high > 32).then(|| char::from(high)))
            }
            Encoding::UnicodeCompound => {
                let base = char::from_u32(code & 0x1FFF).unwrap_or(char::REPLACEMENT_CHARACTER);
                let mark = (code >> 13) as usize;
                let combining = mark
                    .checked_sub(1)
                    .and_then(|i| COMPOUND_MARKS.get(i))
                    .copied()
                    .and_then(char::from_u32);
                (base, combining)
            }
        }
    }
}

/// The five combining marks of Unicode compound output, in code-table order
/// (the legacy `_unicodeCompoundMark`): acute, grave, hook above, tilde, dot
/// below.
pub const COMPOUND_MARKS: [u32; 5] = [0x0301, 0x0300, 0x0309, 0x0303, 0x0323];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_ids_round_trip() {
        for encoding in Encoding::ALL {
            assert_eq!(
                Encoding::from_legacy_id(encoding.legacy_id()),
                Some(encoding)
            );
        }
        assert_eq!(Encoding::from_legacy_id(5), None);
    }

    #[test]
    fn default_is_unicode() {
        assert_eq!(Encoding::default(), Encoding::Unicode);
    }

    #[test]
    fn typed_splits_one_unit_into_the_characters_on_screen() {
        // Golden vectors are the witnesses: `code.vni_windows.as` types `61 f9`
        // for one unit, and the legacy renderer writes 0x61 then 0xF9.
        assert_eq!(Encoding::VniWindows.typed(0xF961), ('a', Some('ù')));
        assert_eq!(Encoding::VniWindows.typed(u32::from('a')), ('a', None));
        // A VNI unit whose high byte is below 33 types one byte, and a unit in
        // the surrogate range is still two bytes, not a character.
        assert_eq!(Encoding::VniWindows.typed(0x0041), ('A', None));
        assert_eq!(Encoding::VniWindows.typed(0xD841), ('A', Some('\u{d8}')));
        assert_eq!(Encoding::Cp1258.typed(0xE161), ('a', Some('á')));
        assert_eq!(Encoding::Unicode.typed(u32::from('á')), ('á', None));
        assert_eq!(Encoding::Tcvn3.typed(0xB5), ('\u{b5}', None));
        // Unicode compound: base letter plus the mark numbered in bits 13+.
        assert_eq!(
            Encoding::UnicodeCompound.typed(0x2041),
            ('A', Some('\u{0301}'))
        );
        assert_eq!(
            Encoding::UnicodeCompound.typed(0xA061),
            ('a', Some('\u{0323}'))
        );
        assert_eq!(Encoding::UnicodeCompound.typed(u32::from('ă')), ('ă', None));
    }

    #[test]
    fn serde_names_match_the_golden_format() {
        for (encoding, name) in [
            (Encoding::Unicode, "\"unicode\""),
            (Encoding::Tcvn3, "\"tcvn3\""),
            (Encoding::VniWindows, "\"vni_windows\""),
            (Encoding::UnicodeCompound, "\"unicode_compound\""),
            (Encoding::Cp1258, "\"cp1258\""),
        ] {
            assert_eq!(serde_json::to_string(&encoding).unwrap(), name);
        }
    }
}
