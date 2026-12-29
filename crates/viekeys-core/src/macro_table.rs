//! Text macros: `btw` → `by the way` (legacy `Macro.cpp`).
//!
//! The table itself is host-owned and configured by the user; the engine only
//! looks a word up on a word break. `docs/05-feature-parity.md` §1 names the two
//! legacy storage blobs (`macroData`, `smartSwitchKey`); the blob decoding
//! arrives with the daemon's import path, this module is the lookup table plus
//! the matching rules that do not depend on the engine state.

use serde::{Deserialize, Serialize};

/// One macro: the trigger word and what it expands to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    /// Trigger typed by the user, lower case as the legacy app stored it.
    pub trigger: String,
    /// Text inserted when the trigger is completed by a word-break key.
    pub text: String,
}

impl Macro {
    /// Build a macro.
    pub fn new(trigger: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            trigger: trigger.into(),
            text: text.into(),
        }
    }

    /// True when `typed` matches the trigger, honouring the legacy case rules:
    /// exact match always; with `auto_caps` on, an all-lower or all-upper
    /// trigger matches either case, and the whole expansion is then capitalised.
    pub fn matches(&self, typed: &str, auto_caps: bool) -> Option<MacroMatch> {
        if typed == self.trigger {
            return Some(MacroMatch {
                capitalise: false,
                upper: false,
            });
        }
        if auto_caps && typed.eq_ignore_ascii_case(&self.trigger) {
            return Some(MacroMatch {
                capitalise: true,
                upper: typed.chars().all(|c| !c.is_lowercase()),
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

/// The user's macro table: trigger → expansion, one entry per trigger.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MacroTable {
    entries: Vec<Macro>,
}

impl MacroTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build from a list; a later entry with the same trigger wins.
    pub fn from_entries(entries: impl IntoIterator<Item = Macro>) -> Self {
        let mut table = Self::new();
        for entry in entries {
            table.insert(entry);
        }
        table
    }

    /// Add or replace a macro.
    pub fn insert(&mut self, entry: Macro) {
        match self.entries.iter_mut().find(|e| e.trigger == entry.trigger) {
            Some(existing) => *existing = entry,
            None => self.entries.push(entry),
        }
    }

    /// Remove the macro with this trigger, if any.
    pub fn remove(&mut self, trigger: &str) -> Option<Macro> {
        let index = self.entries.iter().position(|e| e.trigger == trigger)?;
        Some(self.entries.swap_remove(index))
    }

    /// The macro whose trigger is exactly `trigger`.
    pub fn get(&self, trigger: &str) -> Option<&Macro> {
        self.entries.iter().find(|e| e.trigger == trigger)
    }

    /// Look up a completed word, honouring `vAutoCapsMacro`.
    pub fn lookup(&self, typed: &str, auto_caps: bool) -> Option<(&Macro, MacroMatch)> {
        self.entries
            .iter()
            .find_map(|entry| entry.matches(typed, auto_caps).map(|m| (entry, m)))
    }

    /// Every entry, in insertion order.
    pub fn entries(&self) -> &[Macro] {
        &self.entries
    }

    /// Number of macros.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when no macros are configured.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl FromIterator<Macro> for MacroTable {
    fn from_iter<T: IntoIterator<Item = Macro>>(iter: T) -> Self {
        Self::from_entries(iter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> MacroTable {
        MacroTable::from_entries([
            Macro::new("btw", "by the way"),
            Macro::new("vn", "Việt Nam"),
            Macro::new("ms", "microsoft"),
        ])
    }

    #[test]
    fn lookup_finds_the_trigger() {
        let table = table();
        let (entry, m) = table.lookup("vn", false).unwrap();
        assert_eq!(entry.text, "Việt Nam");
        assert_eq!(m.apply_to(&entry.text), "Việt Nam");
        assert!(table.lookup("nope", false).is_none());
    }

    #[test]
    fn duplicate_triggers_replace_rather_than_accumulate() {
        let mut table = MacroTable::new();
        table.insert(Macro::new("btw", "by the way"));
        table.insert(Macro::new("btw", "be that way"));
        assert_eq!(table.len(), 1);
        assert_eq!(table.get("btw").unwrap().text, "be that way");
    }

    #[test]
    fn auto_caps_capitalises_only_the_first_letter() {
        let table = table();
        let (entry, m) = table.lookup("Btw", true).unwrap();
        assert_eq!(m.apply_to(&entry.text), "By the way");
        // Without auto-caps the same input is not a match.
        assert!(table.lookup("Btw", false).is_none());
    }

    #[test]
    fn all_caps_trigger_upper_cases_the_expansion() {
        let table = table();
        let (entry, m) = table.lookup("BTW", true).unwrap();
        assert_eq!(m.apply_to(&entry.text), "BY THE WAY");
    }

    #[test]
    fn removal_drops_the_entry() {
        let mut table = table();
        assert_eq!(table.remove("ms").unwrap().text, "microsoft");
        assert!(table.remove("ms").is_none());
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn empty_expansion_stays_empty_when_capitalised() {
        let m = MacroMatch {
            capitalise: true,
            upper: false,
        };
        assert_eq!(m.apply_to(""), "");
        assert_eq!(MacroTable::new().lookup("btw", true), None);
        assert!(MacroTable::new().is_empty());
    }
}
