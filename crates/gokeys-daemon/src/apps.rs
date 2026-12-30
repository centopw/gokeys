//! Per-application preferences: the language and charset to use in each app.
//!
//! The legacy app kept this in one `smartSwitchKey` blob keyed by bundle id,
//! packing language and charset into one byte (`language | encoding << 1`), and
//! rewrote it on every switch. goKeys stores the same thing as
//! `apps.json` beside `config.json`, one object per app, so the settings window
//! can list and edit it (`docs/05-feature-parity.md` §6).
//!
//! Two independent settings read it: `use_smart_switch_key` (language) and
//! `remember_encoding` (charset). An entry also carries `excluded`, which the
//! settings window sets for an app that must never be touched: every key passes
//! through untouched, encoding and language included.

use gokeys_core::{AppId, Encoding, Language};
use serde::{Deserialize, Serialize};

/// goKeys' own bundle identifier.
///
/// The legacy app never made itself the frontmost app it remembers
/// (`OpenKey.mm:157`): a language or charset change made in its own window
/// belongs to the app the person came from. [`is_own_app`] is that one rule.
pub const OWN_BUNDLE_ID: &str = "com.centopw.gokeys";

/// The bundle identifier of the app these names replaced (VieKeys).
///
/// It is goKeys itself under its old name: the same window and the same menu
/// bar, so an `apps.json` entry for it is dropped like an entry for
/// [`OWN_BUNDLE_ID`] (`SPEC.md` §1) and its window never becomes the app a
/// setting is remembered for.
pub const OLD_BUNDLE_ID: &str = "com.centopw.viekeys";

/// The refusal shown when `SetApp` / `SetApps` names goKeys itself.
pub const OWN_APP_REFUSAL: &str =
    "apps.json never records goKeys itself; a change made in its own window belongs to the app in front before it";

/// True when `app` is goKeys itself, under either of its names.
///
/// Its window is not an application the per-app memory describes: it never
/// becomes the current app, nothing is resolved, applied or recorded for it,
/// and the last real app stays the one a change is remembered for.
pub fn is_own_app(app: &AppId) -> bool {
    app.as_str() == OWN_BUNDLE_ID || app.as_str() == OLD_BUNDLE_ID
}

/// One app's remembered state, or its exclusion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppEntry {
    /// Language to switch to when this app comes forward; `None` keeps the
    /// current one.
    pub language: Option<Language>,
    /// Charset to switch to when this app comes forward; `None` keeps the
    /// current one.
    pub encoding: Option<Encoding>,
    /// Every key is left to the OS in this app.
    pub excluded: bool,
}

impl AppEntry {
    /// The state recorded for a newly seen app: the current one, so the first
    /// switch back to it restores what the user had.
    pub fn recording(language: Language, encoding: Encoding) -> Self {
        Self {
            language: Some(language),
            encoding: Some(encoding),
            excluded: false,
        }
    }

    /// True when nothing is recorded and the app is not excluded.
    pub fn is_empty(self) -> bool {
        self.language.is_none() && self.encoding.is_none() && !self.excluded
    }
}

/// The whole table: `apps.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppTable {
    entries: std::collections::BTreeMap<String, AppEntry>,
}

impl AppTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop any entry for goKeys itself, under its current or its old name, as
    /// an `apps.json` written before the own-window rule or before the rename
    /// can hold. True when there was one.
    pub fn drop_own_app(&mut self) -> bool {
        let current = self.entries.remove(OWN_BUNDLE_ID).is_some();
        let old = self.entries.remove(OLD_BUNDLE_ID).is_some();
        current || old
    }

    /// The table without goKeys' own entry.
    pub fn without_own_app(mut self) -> Self {
        self.drop_own_app();
        self
    }

    /// True when the table names goKeys itself, under either name, which no
    /// document may keep.
    pub fn names_own_app(&self) -> bool {
        self.entries.contains_key(OWN_BUNDLE_ID) || self.entries.contains_key(OLD_BUNDLE_ID)
    }

    /// The entry for `app`, if any.
    pub fn get(&self, app: &AppId) -> Option<&AppEntry> {
        self.entries.get(app.as_str())
    }

    /// Record or replace one app's entry.
    pub fn set(&mut self, app: &AppId, entry: AppEntry) {
        self.entries.insert(app.as_str().to_owned(), entry);
    }

    /// Nothing is remembered for `app` any more.
    pub fn remove(&mut self, app: &AppId) -> Option<AppEntry> {
        self.entries.remove(app.as_str())
    }

    /// True when every key in `app` must be left alone.
    pub fn is_excluded(&self, app: &AppId) -> bool {
        self.get(app).is_some_and(|entry| entry.excluded)
    }

    /// Number of apps remembered, exclusions included.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The apps, in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, AppEntry)> + '_ {
        self.entries
            .iter()
            .map(|(app, entry)| (app.as_str(), *entry))
    }

    /// What `note_app` should apply for `app`.
    ///
    /// `None` means nothing at all (excluded, or the table says nothing about
    /// this app, or both settings are off). Both settings are independent, so
    /// the caller decides per field; this is the full decision.
    pub fn resolve(&self, app: &AppId, options: UseOptions) -> AppAction {
        let Some(entry) = self.get(app) else {
            return AppAction::FirstSight;
        };
        if entry.excluded {
            return AppAction::Excluded;
        }
        AppAction::Apply {
            language: options.use_language.then_some(entry.language).flatten(),
            encoding: options.use_encoding.then_some(entry.encoding).flatten(),
        }
    }
}

/// The two independent settings that read the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UseOptions {
    /// `use_smart_switch_key`.
    pub use_language: bool,
    /// `remember_encoding`.
    pub use_encoding: bool,
}

impl UseOptions {
    /// Both settings off: the table is never consulted.
    pub fn disabled(self) -> bool {
        !self.use_language && !self.use_encoding
    }
}

/// What to do when the frontmost app becomes one the user is typing into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppAction {
    /// An app we know: apply these fields, `None` meaning "leave as it is".
    Apply {
        /// Language to switch to.
        language: Option<Language>,
        /// Charset to switch to.
        encoding: Option<Encoding>,
    },
    /// First sight: record the current state, change nothing (the legacy
    /// `-1` return from `getAppInputMethodStatus`).
    #[default]
    FirstSight,
    /// Every key passes through and nothing is remembered.
    Excluded,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> AppId {
        AppId::new(id)
    }

    #[test]
    fn an_unknown_app_is_a_first_sight() {
        let table = AppTable::new();
        assert_eq!(
            table.resolve(
                &app("com.apple.TextEdit"),
                UseOptions {
                    use_language: true,
                    use_encoding: true
                }
            ),
            AppAction::FirstSight
        );
    }

    #[test]
    fn an_excluded_app_is_excluded_even_with_both_switches_on() {
        let mut table = AppTable::new();
        table.set(
            &app("com.apple.Terminal"),
            AppEntry {
                excluded: true,
                ..AppEntry::default()
            },
        );
        assert!(table.is_excluded(&app("com.apple.Terminal")));
        assert_eq!(
            table.resolve(
                &app("com.apple.Terminal"),
                UseOptions {
                    use_language: true,
                    use_encoding: true
                }
            ),
            AppAction::Excluded
        );
        assert_eq!(
            table.resolve(
                &app("com.apple.Terminal"),
                UseOptions {
                    use_language: false,
                    use_encoding: false
                }
            ),
            AppAction::Excluded,
            "an exclusion does not depend on the remember switches"
        );
    }

    #[test]
    fn the_two_remember_settings_are_independent() {
        let mut table = AppTable::new();
        let entry = AppEntry {
            language: Some(Language::English),
            encoding: Some(Encoding::Tcvn3),
            excluded: false,
        };
        table.set(&app("com.example.editor"), entry);

        let both = table.resolve(
            &app("com.example.editor"),
            UseOptions {
                use_language: true,
                use_encoding: true,
            },
        );
        assert_eq!(
            both,
            AppAction::Apply {
                language: Some(Language::English),
                encoding: Some(Encoding::Tcvn3)
            }
        );

        let language_only = table.resolve(
            &app("com.example.editor"),
            UseOptions {
                use_language: true,
                use_encoding: false,
            },
        );
        assert_eq!(
            language_only,
            AppAction::Apply {
                language: Some(Language::English),
                encoding: None
            }
        );

        let encoding_only = table.resolve(
            &app("com.example.editor"),
            UseOptions {
                use_language: false,
                use_encoding: true,
            },
        );
        assert_eq!(
            encoding_only,
            AppAction::Apply {
                language: None,
                encoding: Some(Encoding::Tcvn3)
            }
        );
    }

    #[test]
    fn the_table_round_trips_as_a_plain_json_object() {
        let mut table = AppTable::new();
        table.set(
            &app("com.apple.Safari"),
            AppEntry::recording(Language::English, Encoding::Unicode),
        );
        table.set(
            &app("com.apple.Terminal"),
            AppEntry {
                excluded: true,
                ..AppEntry::default()
            },
        );
        let json = serde_json::to_string(&table).expect("serializes");
        assert!(json.starts_with('{'), "{json}");
        let back: AppTable = serde_json::from_str(&json).expect("deserializes");
        assert_eq!(back, table);
        assert_eq!(back.len(), 2);
    }

    #[test]
    fn a_missing_field_falls_back_to_the_default_and_old_files_load() {
        let table: AppTable =
            serde_json::from_str(r#"{"com.apple.TextEdit":{"language":"english"}}"#)
                .expect("a hand-edited entry loads");
        let entry = table.get(&app("com.apple.TextEdit")).expect("entry");
        assert_eq!(entry.language, Some(Language::English));
        assert_eq!(entry.encoding, None);
        assert!(!entry.excluded);
    }
}
