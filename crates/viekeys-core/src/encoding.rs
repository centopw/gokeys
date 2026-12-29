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
}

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
