//! One-time import of the legacy app's settings.
//!
//! The legacy apps persisted settings as integers: macOS in `NSUserDefaults`
//! under the app domain, Windows in `HKEY_CURRENT_USER\SOFTWARE\TuyenMai\OpenKey`.
//! The key names differ per platform (`Spelling` on both, `vAllowConsonantZFWJ`
//! only on macOS, `RestoreIfInvalidWord` for one setting, …, see
//! `docs/05-feature-parity.md` §1), so the import reads a plain map of the
//! legacy names as integers and applies whatever it finds on top of a base
//! [`Config`].
//!
//! Every field is `Option` because a missing legacy key means "keep the
//! default", and unknown keys are ignored, so a dump made by either app imports
//! cleanly. Values that are out of range (e.g. `InputType: 9`) are also treated
//! as missing rather than as an error: the legacy apps never validated them.

use serde::Deserialize;

use crate::config::{Config, Language};
use crate::encoding::Encoding;
use crate::method::Method;

/// The legacy settings, keyed by their original `NSUserDefaults` names.
///
/// Integers only: `NSUserDefaults`/registry values were never booleans, they
/// were 0/1. `SwitchKeyStatus` is the one value wide enough to need more than an
/// `i64`-sized flag, and it is stored as the raw bitfield.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct LegacySettings {
    /// `InputMethod`: 0 English, 1 Vietnamese.
    #[serde(rename = "InputMethod")]
    pub language: Option<i64>,
    /// `InputType`: 0 Telex, 1 VNI, 2 Simple Telex 1, 3 Simple Telex 2.
    #[serde(rename = "InputType")]
    pub method: Option<i64>,
    /// `CodeTable`: 0 Unicode, 1 TCVN3, 2 VNI Windows, 3 Unicode compound, 4 CP1258.
    #[serde(rename = "CodeTable")]
    pub encoding: Option<i64>,
    /// `SwitchKeyStatus`: the toggle chord bitfield.
    #[serde(rename = "SwitchKeyStatus")]
    pub switch_key_status: Option<u32>,
    /// `Spelling`: relative spell checking.
    #[serde(rename = "Spelling")]
    pub spell_checking: Option<i64>,
    /// `ModernOrthography`: tone placement style.
    #[serde(rename = "ModernOrthography")]
    pub modern_orthography: Option<i64>,
    /// `FreeMark`: tone on a bare `d`.
    #[serde(rename = "FreeMark")]
    pub free_mark: Option<i64>,
    /// `QuickTelex`: doubled-letter shortcuts.
    #[serde(rename = "QuickTelex")]
    pub quick_telex: Option<i64>,
    /// `RestoreIfInvalidWord`: undo unspellable words.
    #[serde(rename = "RestoreIfInvalidWord")]
    pub restore_if_wrong_spelling: Option<i64>,
    /// `UseMacro`: macro expansion while typing.
    #[serde(rename = "UseMacro")]
    pub use_macro: Option<i64>,
    /// `vAutoCapsMacro`: capitalise expansions.
    #[serde(rename = "vAutoCapsMacro")]
    pub auto_caps_macro: Option<i64>,
    /// `UpperCaseFirstChar`: capitalise after `.` or Return.
    #[serde(rename = "UpperCaseFirstChar")]
    pub upper_case_first_char: Option<i64>,
    /// `UseMacroInEnglishMode`: macros in English mode.
    #[serde(rename = "UseMacroInEnglishMode")]
    pub use_macro_in_english_mode: Option<i64>,
    /// `UseSmartSwitchKey`: remember the language per app.
    #[serde(rename = "UseSmartSwitchKey")]
    pub use_smart_switch_key: Option<i64>,
    /// `vRememberCode`: remember the encoding per app.
    #[serde(rename = "vRememberCode")]
    pub remember_encoding: Option<i64>,
    /// `vOtherLanguage`: only compose when the OS input source is `en`.
    #[serde(rename = "vOtherLanguage")]
    pub other_language: Option<i64>,
    /// `FixRecommendBrowser`: autocomplete workaround.
    #[serde(rename = "FixRecommendBrowser")]
    pub fix_recommend_browser: Option<i64>,
    /// `vFixChromiumBrowser`: Chromium variant of the workaround.
    #[serde(rename = "vFixChromiumBrowser")]
    pub fix_chromium_browser: Option<i64>,
    /// `SendKeyStepByStep`: one keycode per character (macOS) / clipboard (Windows).
    #[serde(rename = "SendKeyStepByStep")]
    pub send_key_step_by_step: Option<i64>,
    /// `vTempOffSpelling`: Ctrl held temporarily disables spell checking.
    #[serde(rename = "vTempOffSpelling")]
    pub temp_off_spelling: Option<i64>,
    /// `vTempOffOpenKey`: Cmd/Alt held suspends the IME for one word.
    #[serde(rename = "vTempOffOpenKey")]
    pub temp_off_open_key: Option<i64>,
    /// `vAllowConsonantZFWJ`: `z w j f` as consonants.
    #[serde(rename = "vAllowConsonantZFWJ")]
    pub allow_consonant_zfwj: Option<i64>,
    /// `vQuickStartConsonant`: `f→ph`, `j→gi`, `w→qu` at word start.
    #[serde(rename = "vQuickStartConsonant")]
    pub quick_start_consonant: Option<i64>,
    /// `vQuickEndConsonant`: `g→ng`, `h→nh`, `k→ch` at word end.
    #[serde(rename = "vQuickEndConsonant")]
    pub quick_end_consonant: Option<i64>,
    /// `vShowIconOnDock`: dock icon on macOS.
    #[serde(rename = "vShowIconOnDock")]
    pub show_icon_on_dock: Option<i64>,
    /// `vPerformLayoutCompat`: Dvorak/Colemak support on macOS.
    #[serde(rename = "vPerformLayoutCompat")]
    pub perform_layout_compat: Option<i64>,
    /// `GrayIcon`: template menu bar icon.
    #[serde(rename = "GrayIcon")]
    pub gray_icon: Option<i64>,
}

/// Legacy 0/1 integers were stored as flags; anything non-zero is `true`.
fn flag(value: Option<i64>) -> Option<bool> {
    value.map(|v| v != 0)
}

fn legacy_id(value: Option<i64>) -> Option<u8> {
    value.and_then(|v| u8::try_from(v).ok())
}

impl LegacySettings {
    /// Apply the imported values on top of `base`; missing or out-of-range
    /// values keep the base value. The schema version becomes the current one.
    pub fn apply(&self, mut base: Config) -> Config {
        if let Some(language) = legacy_id(self.language).and_then(Language::from_legacy_id) {
            base.language = language;
        }
        if let Some(method) = legacy_id(self.method).and_then(Method::from_legacy_id) {
            base.method = method;
        }
        if let Some(encoding) = legacy_id(self.encoding).and_then(Encoding::from_legacy_id) {
            base.encoding = encoding;
        }
        if let Some(switch_key_status) = self.switch_key_status {
            base.switch_key_status = switch_key_status;
        }

        macro_rules! apply_flags {
            ($($field:ident),* $(,)?) => {
                $(
                    if let Some(value) = flag(self.$field) {
                        base.$field = value;
                    }
                )*
            };
        }

        apply_flags!(
            spell_checking,
            modern_orthography,
            free_mark,
            quick_telex,
            restore_if_wrong_spelling,
            use_macro,
            auto_caps_macro,
            upper_case_first_char,
            use_macro_in_english_mode,
            use_smart_switch_key,
            remember_encoding,
            other_language,
            fix_recommend_browser,
            fix_chromium_browser,
            send_key_step_by_step,
            temp_off_spelling,
            temp_off_open_key,
            allow_consonant_zfwj,
            quick_start_consonant,
            quick_end_consonant,
            show_icon_on_dock,
            perform_layout_compat,
            gray_icon,
        );

        base.schema_version = crate::config::SCHEMA_VERSION;
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Platform, SCHEMA_VERSION};

    #[test]
    fn imports_a_macos_dump() {
        let json = r#"{
            "InputMethod": 0,
            "InputType": 1,
            "CodeTable": 2,
            "Spelling": 0,
            "ModernOrthography": 0,
            "vQuickTelex": 0,
            "QuickTelex": 1,
            "vAllowConsonantZFWJ": 1,
            "SwitchKeyStatus": 2046820870
        }"#;
        let settings: LegacySettings = serde_json::from_str(json).unwrap();
        let config = settings.apply(Config::legacy_defaults(Platform::MacOs));

        assert_eq!(config.language, Language::English);
        assert_eq!(config.method, Method::Vni);
        assert_eq!(config.encoding, Encoding::VniWindows);
        assert!(!config.spell_checking);
        assert!(!config.modern_orthography);
        assert!(config.quick_telex);
        assert!(config.allow_consonant_zfwj);
        assert_eq!(config.switch_key_status, 0x7A00_0206);
        // Untouched keys keep the base value.
        assert_eq!(config.use_macro, Config::default().use_macro);
        assert_eq!(config.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn import_defaults_to_the_given_base_and_platform_choice() {
        let settings = LegacySettings::default();
        let config = settings.apply(Config::legacy_defaults(Platform::Windows));
        assert_eq!(config, Config::legacy_defaults(Platform::Windows));
    }

    #[test]
    fn out_of_range_ids_are_ignored_not_fatal() {
        let settings: LegacySettings =
            serde_json::from_str(r#"{"InputType": 9, "CodeTable": -3}"#).unwrap();
        let config = settings.apply(Config::default());
        assert_eq!(config.method, Config::default().method);
        assert_eq!(config.encoding, Config::default().encoding);
    }

    #[test]
    fn unknown_legacy_keys_are_ignored() {
        let settings: LegacySettings =
            serde_json::from_str(r#"{"SomethingRemoved": 1, "Spelling": 1}"#).unwrap();
        let config = settings.apply(Config::default());
        assert!(config.spell_checking);
    }

    #[test]
    fn non_zero_flags_read_as_true() {
        let settings: LegacySettings =
            serde_json::from_str(r#"{"GrayIcon": -1, "FreeMark": 2}"#).unwrap();
        let config = settings.apply(Config::default());
        assert!(config.gray_icon);
        assert!(config.free_mark);
    }
}
