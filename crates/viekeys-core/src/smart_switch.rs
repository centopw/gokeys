//! Per-app preferences: "smart switch" and "remember code"
//! (legacy `SmartSwitchKey.cpp`).
//!
//! The legacy app remembered the language (and, with `vRememberCode`, the
//! encoding) per frontmost application, keyed by bundle identifier on macOS,
//! executable name on Windows and app id on Linux. The key is opaque here: the
//! transport normalises it into an [`AppId`] and the daemon looks it up when the
//! frontmost app changes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::config::Language;

/// A normalised application identity: macOS bundle id, Windows executable name,
/// or a Linux `app_id` / `WM_CLASS` / IBus client name. Opaque to the core.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppId(String);

impl AppId {
    /// Wrap a platform-supplied identifier.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The identifier as stored.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for AppId {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for AppId {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

/// A failure while decoding the legacy `smartSwitchKey` blob.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyBlobError {
    /// The blob ends before its own length prefixes say it should.
    Truncated,
    /// A bundle identifier is not valid UTF-8.
    Utf8,
}

impl std::fmt::Display for LegacyBlobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LegacyBlobError::Truncated => f.write_str("legacy smart-switch blob is truncated"),
            LegacyBlobError::Utf8 => {
                f.write_str("legacy smart-switch blob has a non-UTF-8 app identifier")
            }
        }
    }
}

impl std::error::Error for LegacyBlobError {}

/// The remembered language per application.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmartSwitch {
    entries: BTreeMap<AppId, Language>,
}

impl SmartSwitch {
    /// No remembered applications.
    pub fn new() -> Self {
        Self::default()
    }

    /// Remember `language` for `app`, replacing any previous value.
    pub fn insert(&mut self, app: AppId, language: Language) {
        self.entries.insert(app, language);
    }

    /// The remembered language for `app`.
    pub fn get(&self, app: &AppId) -> Option<Language> {
        self.entries.get(app).copied()
    }

    /// Forget `app`.
    pub fn remove(&mut self, app: &AppId) -> Option<Language> {
        self.entries.remove(app)
    }

    /// Number of remembered applications.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when nothing is remembered (the legacy "smart switch off" state).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Decode the legacy `smartSwitchKey` blob.
    ///
    /// Layout (`SmartSwitchKey.cpp`, documented in `docs/03-platform-migration.md`
    /// §6.1): `u16 LE count`, then `count` records of
    /// `[u8 len][utf8 bundle id][u8 language]`. A trailing language value outside
    /// `0..=1` is read as English, matching the legacy default.
    pub fn from_legacy_blob(blob: &[u8]) -> Result<Self, LegacyBlobError> {
        let (count_bytes, mut rest) = blob.split_at_checked(2).ok_or(LegacyBlobError::Truncated)?;
        let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]);
        let mut entries = BTreeMap::new();

        for _ in 0..count {
            let (&id_len, tail) = rest.split_first().ok_or(LegacyBlobError::Truncated)?;
            let (id_bytes, tail) = tail
                .split_at_checked(id_len as usize)
                .ok_or(LegacyBlobError::Truncated)?;
            let (&language, tail) = tail.split_first().ok_or(LegacyBlobError::Truncated)?;
            let app = std::str::from_utf8(id_bytes).map_err(|_| LegacyBlobError::Utf8)?;
            entries.insert(
                AppId::new(app),
                Language::from_legacy_id(language).unwrap_or(Language::English),
            );
            rest = tail;
        }

        Ok(Self { entries })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(records: &[(&str, u8)]) -> Vec<u8> {
        let mut out = (records.len() as u16).to_le_bytes().to_vec();
        for (id, language) in records {
            out.push(id.len() as u8);
            out.extend_from_slice(id.as_bytes());
            out.push(*language);
        }
        out
    }

    #[test]
    fn remembers_per_app() {
        let mut switch = SmartSwitch::new();
        switch.insert(AppId::new("com.apple.Terminal"), Language::English);
        switch.insert("com.google.Chrome".into(), Language::Vietnamese);
        assert_eq!(switch.len(), 2);
        assert_eq!(
            switch.get(&AppId::new("com.apple.Terminal")),
            Some(Language::English)
        );
        assert_eq!(
            switch.get(&AppId::new("com.google.Chrome")),
            Some(Language::Vietnamese)
        );
        assert_eq!(switch.get(&AppId::new("com.unknown")), None);
    }

    #[test]
    fn decodes_the_legacy_blob() {
        let raw = blob(&[
            ("com.apple.Terminal", 0),
            ("com.google.Chrome", 1),
            ("com.tinyspeck.slackmacgap", 1),
        ]);
        let switch = SmartSwitch::from_legacy_blob(&raw).unwrap();
        assert_eq!(switch.len(), 3);
        assert_eq!(
            switch.get(&AppId::new("com.apple.Terminal")),
            Some(Language::English)
        );
        assert_eq!(
            switch.get(&AppId::new("com.tinyspeck.slackmacgap")),
            Some(Language::Vietnamese)
        );
    }

    #[test]
    fn an_empty_blob_decodes_to_an_empty_table() {
        let switch = SmartSwitch::from_legacy_blob(&blob(&[])).unwrap();
        assert!(switch.is_empty());
    }

    #[test]
    fn truncated_blobs_are_rejected() {
        let raw = blob(&[("com.apple.Terminal", 1)]);
        for cut in 0..raw.len() {
            assert_eq!(
                SmartSwitch::from_legacy_blob(&raw[..cut]).unwrap_err(),
                LegacyBlobError::Truncated,
                "prefix of {cut} bytes must be rejected"
            );
        }
    }

    #[test]
    fn non_utf8_identifiers_are_rejected() {
        let mut raw = 1u16.to_le_bytes().to_vec();
        raw.extend_from_slice(&[2, 0xff, 0xfe, 1]);
        assert_eq!(
            SmartSwitch::from_legacy_blob(&raw).unwrap_err(),
            LegacyBlobError::Utf8
        );
    }

    #[test]
    fn out_of_range_language_reads_as_english() {
        let raw = blob(&[("com.apple.Safari", 7)]);
        let switch = SmartSwitch::from_legacy_blob(&raw).unwrap();
        assert_eq!(
            switch.get(&AppId::new("com.apple.Safari")),
            Some(Language::English)
        );
    }

    #[test]
    fn removal_forgets_the_app() {
        let mut switch = SmartSwitch::new();
        switch.insert(AppId::new("com.apple.Safari"), Language::Vietnamese);
        assert_eq!(
            switch.remove(&AppId::new("com.apple.Safari")),
            Some(Language::Vietnamese)
        );
        assert!(switch.remove(&AppId::new("com.apple.Safari")).is_none());
    }
}
