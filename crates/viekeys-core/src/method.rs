//! Input method (the legacy `vInputType`).

use serde::{Deserialize, Serialize};

/// How keystrokes are read: the legacy `vInputType` values, 0..=3.
///
/// The names are part of the golden-file format (`input_type` in
/// `docs/harness/golden.json`), so do not rename the serde representations.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Telex, legacy 0: `as` → `á`. The default.
    #[default]
    Telex,
    /// VNI, legacy 1: `a1` → `á`.
    Vni,
    /// Simple Telex 1, legacy 2: a reduced Telex whose special keys differ
    /// (see `docs/02-input-pipeline.md` §3).
    #[serde(rename = "simple_telex_1")]
    SimpleTelex1,
    /// Simple Telex 2, legacy 3.
    #[serde(rename = "simple_telex_2")]
    SimpleTelex2,
}

impl Method {
    /// Every method, in legacy id order.
    pub const ALL: [Method; 4] = [
        Method::Telex,
        Method::Vni,
        Method::SimpleTelex1,
        Method::SimpleTelex2,
    ];

    /// The legacy `vInputType` value.
    pub const fn legacy_id(self) -> u8 {
        match self {
            Method::Telex => 0,
            Method::Vni => 1,
            Method::SimpleTelex1 => 2,
            Method::SimpleTelex2 => 3,
        }
    }

    /// Decode a legacy `vInputType` value; `None` when out of range.
    pub const fn from_legacy_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Method::Telex),
            1 => Some(Method::Vni),
            2 => Some(Method::SimpleTelex1),
            3 => Some(Method::SimpleTelex2),
            _ => None,
        }
    }

    /// Human label, as the settings UI shows it.
    pub const fn label(self) -> &'static str {
        match self {
            Method::Telex => "Telex",
            Method::Vni => "VNI",
            Method::SimpleTelex1 => "Simple Telex 1",
            Method::SimpleTelex2 => "Simple Telex 2",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_ids_round_trip() {
        for method in Method::ALL {
            assert_eq!(Method::from_legacy_id(method.legacy_id()), Some(method));
        }
        assert_eq!(Method::from_legacy_id(4), None);
        assert_eq!(Method::Telex.legacy_id(), 0);
        assert_eq!(Method::SimpleTelex2.legacy_id(), 3);
    }

    #[test]
    fn default_is_telex() {
        assert_eq!(Method::default(), Method::Telex);
    }

    #[test]
    fn serde_names_match_the_golden_format() {
        for (method, name) in [
            (Method::Telex, "\"telex\""),
            (Method::Vni, "\"vni\""),
            (Method::SimpleTelex1, "\"simple_telex_1\""),
            (Method::SimpleTelex2, "\"simple_telex_2\""),
        ] {
            assert_eq!(serde_json::to_string(&method).unwrap(), name);
        }
    }
}
