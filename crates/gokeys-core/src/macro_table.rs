//! Text macros: `btw` → `by the way` (legacy `Macro.cpp`).
//!
//! The table is host-owned and configured by the user; the engine looks a word
//! up on a word break. This module is the table, the matching rules, and the
//! three persisted forms of the legacy app: the JSON document goKeys stores,
//! the `.txt` exchange file (`saveToFile` / `readFromFile`, `Macro.cpp:248-293`)
//! and the binary blob the legacy apps kept in preferences (`initMacroMap` /
//! `getMacroSaveData`, `Macro.cpp:80-136`).
//!
//! A macro can be disabled: a disabled entry keeps its place in the table (the
//! settings UI edits it, the user just switched it off) but never fires and is
//! not written to the legacy `.txt`, which has no column for it.

use serde::{Deserialize, Serialize};

use crate::cell::{char_to_cell, CHAR_CODE_MASK, PURE_CHARACTER_MASK};
use crate::smart_switch::LegacyBlobError;
use crate::tables::CODE_TABLE;

/// The header line of the legacy `.txt` export (`Macro.cpp:251`).
const LEGACY_TXT_HEADER: &str = ";Compatible OpenKey Macro Data file for UniKey*** version=1 ***";

/// One macro: the trigger word and what it expands to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    /// Trigger typed by the user, lower case as the legacy app stored it.
    pub key: String,
    /// Text inserted when the trigger is completed by a word-break key.
    pub value: String,
    /// Whether the macro fires; a disabled macro is edited but never matched.
    #[serde(default = "enabled")]
    pub enabled: bool,
}

/// The default of [`Macro::enabled`]: a macro the user added is live.
fn enabled() -> bool {
    true
}

impl Macro {
    /// Build an enabled macro.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            enabled: true,
        }
    }

    /// True when `typed` matches the trigger, honouring the legacy case rules
    /// (`Macro.cpp:165-195`, `vAutoCapsMacro`).
    ///
    /// An exact match always expands. With `auto_caps` on the legacy is stricter
    /// than an ASCII case-insensitive compare:
    ///
    /// - the **first** letter of the trigger must be upper case (Unicode case,
    ///   so `Đ` and `Ư` count, not only `A`-`Z`); it is lower-cased for the
    ///   lookup, and only the first letter of the expansion is upper-cased;
    /// - if the **second** letter is upper case too, the rest is compared
    ///   without case and the whole expansion is upper-cased;
    /// - if the second letter is not upper case, the rest must match exactly
    ///   (`BtW` does not match `btw`, `btW` does not match `btw`).
    ///
    /// A disabled macro never matches, so nothing expands it.
    pub fn matches(&self, typed: &str, auto_caps: bool) -> Option<MacroMatch> {
        if !self.enabled {
            return None;
        }
        if typed == self.key {
            return Some(MacroMatch {
                capitalise: false,
                upper: false,
            });
        }
        if !auto_caps {
            return None;
        }
        let mut chars = typed.chars();
        let first = chars.next()?;
        if !first.is_uppercase() {
            return None;
        }
        let rest: String = chars.as_str().to_string();
        let lower_first = first.to_lowercase().collect::<String>() + &rest;
        // Second letter upper: compare the whole trigger without case, and
        // upper-case the expansion.
        let second_upper = rest.chars().next().is_some_and(|c| c.is_uppercase());
        if second_upper {
            if lower_first.to_lowercase() == self.key.to_lowercase() {
                return Some(MacroMatch {
                    capitalise: true,
                    upper: true,
                });
            }
            return None;
        }
        if lower_first == self.key {
            return Some(MacroMatch {
                capitalise: true,
                upper: false,
            });
        }
        None
    }
}

/// How a matched macro expansion must be cased.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacroMatch {
    /// The trigger was typed in a different case than stored, so `vAutoCapsMacro`
    /// applies: capitalise the first letter of the expansion.
    pub capitalise: bool,
    /// The trigger was typed in all upper case: upper-case the whole expansion.
    pub upper: bool,
}

impl MacroMatch {
    /// Apply this case rule to a macro expansion.
    pub fn apply_to(self, text: &str) -> String {
        if self.upper {
            return text.to_uppercase();
        }
        if !self.capitalise {
            return text.to_string();
        }
        let mut chars = text.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        }
    }
}

/// The user's macro table: key → expansion, one entry per key.
///
/// Serialises as a plain JSON list of [`Macro`], the shape the settings UI and
/// the daemon's `macros.json` share.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MacroTable {
    entries: Vec<Macro>,
}

impl MacroTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build from a list; a later entry with the same key wins.
    pub fn from_entries(entries: impl IntoIterator<Item = Macro>) -> Self {
        let mut table = Self::new();
        for entry in entries {
            table.insert(entry);
        }
        table
    }

    /// Add or replace a macro.
    pub fn insert(&mut self, entry: Macro) {
        match self.entries.iter_mut().find(|e| e.key == entry.key) {
            Some(existing) => *existing = entry,
            None => self.entries.push(entry),
        }
    }

    /// Remove the macro with this key, if any.
    pub fn remove(&mut self, key: &str) -> Option<Macro> {
        let index = self.entries.iter().position(|e| e.key == key)?;
        Some(self.entries.swap_remove(index))
    }

    /// The macro whose key is exactly `key`.
    pub fn get(&self, key: &str) -> Option<&Macro> {
        self.entries.iter().find(|e| e.key == key)
    }

    /// Look up a completed word, honouring `vAutoCapsMacro`.
    pub fn lookup(&self, typed: &str, auto_caps: bool) -> Option<(&Macro, MacroMatch)> {
        self.entries
            .iter()
            .find_map(|entry| entry.matches(typed, auto_caps).map(|m| (entry, m)))
    }

    /// Every entry, in insertion order, disabled ones included.
    pub fn entries(&self) -> &[Macro] {
        &self.entries
    }

    /// Number of macros, disabled ones included.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no macro is configured.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Read the legacy `.txt` exchange file (`Macro.cpp:258-293`).
    ///
    /// A leading `;` comment line is skipped (the legacy file always starts
    /// with one; a hand-made file without it is read whole), then one
    /// `key:value` per line, first occurrence of a key wins. Every imported
    /// macro is enabled: the legacy format has no other state.
    pub fn from_legacy_txt(text: &str) -> Self {
        let mut table = Self::new();
        for (index, line) in text.lines().enumerate() {
            if index == 0 && line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = split_legacy_line(line) else {
                continue;
            };
            if table.get(key).is_none() {
                table.insert(Macro::new(key, value));
            }
        }
        table
    }

    /// Write the legacy `.txt` exchange file (`Macro.cpp:248-256`).
    ///
    /// Keys are ordered by their packed character codes, which is the order the
    /// legacy map iterated in, so a file the legacy app re-exports matches this
    /// one byte for byte. Disabled macros are left out: the legacy app would
    /// read every line as enabled.
    ///
    /// The format splits a line on the first colon, so a key that itself
    /// contains one comes back truncated at it (`a:b:v` reads as `a` → `b:v`).
    /// That is the legacy writer's own limitation; the JSON document is the
    /// lossless store, this file exists to move macros to and from the old app.
    pub fn to_legacy_txt(&self) -> String {
        let mut live: Vec<&Macro> = self.entries.iter().filter(|e| e.enabled).collect();
        live.sort_by_cached_key(|entry| packed_key(&entry.key));
        let mut out = String::with_capacity(LEGACY_TXT_HEADER.len() + 1 + live.len() * 24);
        out.push_str(LEGACY_TXT_HEADER);
        out.push('\n');
        for entry in live {
            out.push_str(&entry.key);
            out.push(':');
            out.push_str(&entry.value);
            out.push('\n');
        }
        out
    }

    /// Decode the legacy `macroData` blob (`Macro.cpp:80-110`).
    ///
    /// Layout: `u16 LE count`, then per macro `u8 key length`, the key's UTF-8
    /// bytes, `u16 LE value length`, the value's UTF-8 bytes. A later record for
    /// the same key wins, as it did in the legacy map.
    pub fn from_legacy_blob(blob: &[u8]) -> Result<Self, LegacyBlobError> {
        let (count_bytes, mut rest) = blob.split_at_checked(2).ok_or(LegacyBlobError::Truncated)?;
        let count = u16::from_le_bytes([count_bytes[0], count_bytes[1]]);
        let mut table = Self::new();

        for _ in 0..count {
            let (&key_len, tail) = rest.split_first().ok_or(LegacyBlobError::Truncated)?;
            let (key_bytes, tail) = tail
                .split_at_checked(key_len as usize)
                .ok_or(LegacyBlobError::Truncated)?;
            let (value_len_bytes, tail) =
                tail.split_at_checked(2).ok_or(LegacyBlobError::Truncated)?;
            let value_len = u16::from_le_bytes([value_len_bytes[0], value_len_bytes[1]]);
            let (value_bytes, tail) = tail
                .split_at_checked(value_len as usize)
                .ok_or(LegacyBlobError::Truncated)?;
            let key = std::str::from_utf8(key_bytes).map_err(|_| LegacyBlobError::Utf8)?;
            let value = std::str::from_utf8(value_bytes).map_err(|_| LegacyBlobError::Utf8)?;
            table.insert(Macro::new(key, value));
            rest = tail;
        }

        Ok(table)
    }
}

impl FromIterator<Macro> for MacroTable {
    fn from_iter<T: IntoIterator<Item = Macro>>(iter: T) -> Self {
        Self::from_entries(iter)
    }
}

/// Split one `key:value` line the way the legacy reader did (`Macro.cpp:271-289`):
/// the first colon separates them, except for a line that starts with one — the
/// legacy loop then kept consuming segments until the key was non-empty, which
/// recovers keys that themselves contain a colon.
fn split_legacy_line(line: &str) -> Option<(&str, &str)> {
    let first = line.find(':')?;
    let (mut key_end, mut value_start) = (first, first + 1);
    if key_end == 0 && value_start < line.len() {
        if let Some(offset) = line[value_start..].find(':') {
            key_end = value_start + offset;
            value_start = key_end + 1;
        }
    }
    if key_end == 0 {
        return None;
    }
    Some((&line[..key_end], &line[value_start..]))
}

/// The legacy map key of `text`: its characters as packed codes, which is what
/// the legacy `map<vector<Uint32>, MacroData>` sorted on.
fn packed_key(text: &str) -> Vec<u32> {
    let mut out = Vec::with_capacity(text.chars().count());
    convert_text(text, 0, &mut out);
    out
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
    for (key, row) in CODE_TABLE[0] {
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
    CODE_TABLE[encoding]
        .iter()
        .find(|(candidate, _)| *candidate == key)
        .and_then(|(_, row)| row.get(column))
        .copied()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The entries in a canonical order, so a test can ignore which order a
    /// read produced.
    fn sorted(table: &MacroTable) -> Vec<Macro> {
        let mut entries = table.entries().to_vec();
        entries.sort_by(|a, b| a.key.cmp(&b.key));
        entries
    }

    fn table(pairs: &[(&str, &str)]) -> MacroTable {
        MacroTable::from_entries(pairs.iter().map(|(k, v)| Macro::new(*k, *v)))
    }

    /// A blob in the legacy `macroData` layout.
    fn blob(records: &[(&str, &str)]) -> Vec<u8> {
        let mut out = (records.len() as u16).to_le_bytes().to_vec();
        for (key, value) in records {
            out.push(key.len() as u8);
            out.extend_from_slice(key.as_bytes());
            out.extend_from_slice(&(value.len() as u16).to_le_bytes());
            out.extend_from_slice(value.as_bytes());
        }
        out
    }

    #[test]
    fn lookup_finds_the_expansion() {
        let macros = table(&[("btw", "by the way")]);
        let (entry, _) = macros.lookup("btw", false).expect("exact match");
        assert_eq!(entry.value, "by the way");
        assert_eq!(macros.lookup("bt", false), None);
        assert!(MacroTable::new().is_empty());
    }

    #[test]
    fn auto_caps_matches_either_case_and_cases_the_expansion() {
        let macros = table(&[("btw", "by the way")]);
        let (_, matched) = macros.lookup("Btw", true).expect("auto-caps match");
        assert_eq!(matched.apply_to("by the way"), "By the way");
        let (_, matched) = macros.lookup("BTW", true).expect("auto-caps match");
        assert_eq!(matched.apply_to("by the way"), "BY THE WAY");
        assert_eq!(macros.lookup("Btw", false), None, "auto-caps is off");
    }

    #[test]
    fn a_disabled_macro_never_fires() {
        let mut macros = table(&[("btw", "by the way")]);
        assert!(macros.lookup("btw", true).is_some());
        macros.insert(Macro {
            enabled: false,
            ..Macro::new("btw", "by the way")
        });
        assert_eq!(macros.lookup("btw", true), None);
        assert_eq!(macros.len(), 1, "the entry is kept for editing");
    }

    #[test]
    fn legacy_macro_txt_round_trips() {
        let macros = table(&[
            ("btw", "by the way"),
            ("vn", "Việt Nam"),
            ("ko", "không"),
            (":emoji", "🙂 xong"),
        ]);
        let text = macros.to_legacy_txt();
        assert_eq!(
            text,
            ";Compatible OpenKey Macro Data file for UniKey*** version=1 ***\n\
             btw:by the way\n\
             ko:không\n\
             vn:Việt Nam\n\
             :emoji:🙂 xong\n",
            "the export is the legacy file, header and all"
        );
        assert_eq!(sorted(&MacroTable::from_legacy_txt(&text)), sorted(&macros));
    }

    #[test]
    fn legacy_txt_keeps_the_first_of_a_repeated_key_left_to_right() {
        // The legacy reader skipped a key it already had and split on the first
        // colon, keeping the rest (colons included) in the expansion.
        let text = ";header\n\
                    ko:không\n\
                    msg:a:b:c\n\
                    ko:no\n";
        let macros = MacroTable::from_legacy_txt(text);
        assert_eq!(macros.len(), 2);
        assert_eq!(macros.get("ko").map(|m| m.value.as_str()), Some("không"));
        assert_eq!(macros.get("msg").map(|m| m.value.as_str()), Some("a:b:c"));
    }

    #[test]
    fn legacy_txt_without_a_header_is_read_whole() {
        let macros = MacroTable::from_legacy_txt("ko:không\n");
        assert_eq!(macros.get("ko").map(|m| m.value.as_str()), Some("không"));
    }

    #[test]
    fn legacy_txt_skips_malformed_lines() {
        let macros =
            MacroTable::from_legacy_txt(";header\n\nno colon here\n:value only\nko:không\n");
        assert_eq!(macros.len(), 1);
        assert_eq!(macros.get("ko").map(|m| m.value.as_str()), Some("không"));
    }

    #[test]
    fn legacy_txt_leaves_disabled_macros_out() {
        let mut macros = table(&[("btw", "by the way")]);
        macros.insert(Macro {
            enabled: false,
            ..Macro::new("off", "never")
        });
        assert_eq!(
            macros.to_legacy_txt(),
            format!("{LEGACY_TXT_HEADER}\nbtw:by the way\n")
        );
    }

    #[test]
    fn legacy_txt_orders_like_the_legacy_map() {
        // The legacy map sorted on packed codes: plain keys in ASCII order, a
        // shifted key (':' is shift-;) next, then characters the code table
        // encodes (they carry CHAR_CODE_MASK, above every key).
        let macros = table(&[(":", "colon"), ("à", "a grave"), ("b", "bee"), ("a", "aye")]);
        let text = macros.to_legacy_txt();
        let lines: Vec<&str> = text.lines().skip(1).collect();
        assert_eq!(lines, ["a:aye", "b:bee", "::colon", "à:a grave"]);
    }

    #[test]
    fn json_round_trips_with_the_three_fields() {
        let macros = table(&[("btw", "by the way")]);
        let json = serde_json::to_string(&macros).unwrap();
        assert_eq!(
            json,
            "[{\"key\":\"btw\",\"value\":\"by the way\",\"enabled\":true}]"
        );
        assert_eq!(serde_json::from_str::<MacroTable>(&json).unwrap(), macros);
    }

    #[test]
    fn an_entry_without_the_enabled_flag_is_enabled() {
        let macros: MacroTable =
            serde_json::from_str("[{\"key\":\"btw\",\"value\":\"by the way\"}]").unwrap();
        assert!(macros.get("btw").unwrap().enabled);
    }

    #[test]
    fn decodes_the_legacy_blob() {
        let raw = blob(&[("btw", "by the way"), ("vn", "Việt Nam")]);
        let macros = MacroTable::from_legacy_blob(&raw).unwrap();
        assert_eq!(macros.len(), 2);
        assert_eq!(macros.get("vn").map(|m| m.value.as_str()), Some("Việt Nam"));
        assert_eq!(
            macros.to_legacy_txt(),
            table(&[("btw", "by the way"), ("vn", "Việt Nam")]).to_legacy_txt()
        );
    }

    #[test]
    fn an_empty_blob_decodes_to_an_empty_table() {
        assert!(MacroTable::from_legacy_blob(&blob(&[])).unwrap().is_empty());
    }

    #[test]
    fn truncated_blobs_are_rejected() {
        let raw = blob(&[("btw", "by the way")]);
        for cut in 0..raw.len() {
            assert_eq!(
                MacroTable::from_legacy_blob(&raw[..cut]).unwrap_err(),
                LegacyBlobError::Truncated,
                "prefix of {cut} bytes must be rejected"
            );
        }
    }

    #[test]
    fn non_utf8_blob_strings_are_rejected() {
        let mut raw = 1u16.to_le_bytes().to_vec();
        raw.extend_from_slice(&[1, 0xff]);
        raw.extend_from_slice(&1u16.to_le_bytes());
        raw.extend_from_slice(b"x");
        assert_eq!(
            MacroTable::from_legacy_blob(&raw).unwrap_err(),
            LegacyBlobError::Utf8
        );
    }
}
