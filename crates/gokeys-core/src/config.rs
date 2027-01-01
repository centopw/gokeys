//! Configuration: the 13 engine globals plus the host settings that ship beside
//! them.
//!
//! Every field is one row of `docs/05-feature-parity.md` §1, keeping the legacy
//! default value so a fresh install behaves like OpenKey did. Three settings
//! default differently on Windows than on macOS (the legacy apps disagreed), so
//! defaults are per-platform: see [`Config::legacy_defaults`].
//!
//! The engine reads 13 of these (marked "engine" below). The rest are host
//! concerns — language switching, smart switch, browser workarounds, tray — but
//! they live in the same struct because the daemon is the single writer and the
//! settings UI edits one document.

use serde::{Deserialize, Serialize};

use crate::convert::ConvertOptions;
use crate::encoding::Encoding;
use crate::method::Method;

/// Current settings schema version. Bump when a migration is added.
pub const SCHEMA_VERSION: u32 = 1;

/// Which platform's legacy defaults to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    /// OpenKey 2.0.5 on macOS (the reference implementation).
    MacOs,
    /// OpenKey on Windows (the two apps drifted apart).
    Windows,
    /// No legacy app: starts from the macOS defaults.
    Linux,
}

/// Language mode. Host state: the engine always transforms, and the host
/// decides whether to call it at all (`vLanguage` has no reads in the engine).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// English: keys pass through, macros may still expand.
    English,
    /// Vietnamese: keys are transformed.
    #[default]
    Vietnamese,
}

impl Language {
    /// The legacy `InputMethod` value.
    pub const fn legacy_id(self) -> u8 {
        match self {
            Language::English => 0,
            Language::Vietnamese => 1,
        }
    }

    /// Decode a legacy `InputMethod` value; `None` when out of range.
    pub const fn from_legacy_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Language::English),
            1 => Some(Language::Vietnamese),
            _ => None,
        }
    }
}

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// Everything the daemon and the settings UI share.
///
/// Field comments name the legacy key and say whether the engine reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Settings file schema version.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,

    /// `InputMethod` — host: Vietnamese or English mode.
    pub language: Language,
    /// `InputType` — **engine**: Telex, VNI or a Simple Telex variant.
    pub method: Method,
    /// `CodeTable` — **engine**: output charset.
    pub encoding: Encoding,
    /// `Spelling` — **engine**: gate for every transformation.
    pub spell_checking: bool,
    /// `ModernOrthography` — **engine**: `hoá` (on) vs `hóa` (off) tone placement.
    ///
    /// The legacy global initialises to 1, but a fresh install writes 0
    /// (`loadDefaultConfig`, `mac:AppDelegate.m:296`), so the shipped default is
    /// the old style: `hóa`, `òa`, `úy`.
    pub modern_orthography: bool,
    /// `FreeMark` — **engine**: place a tone where it is typed instead of where
    /// spelling puts it: the grammar check that moves it onto the right vowel is
    /// skipped, so `o`, tone `s`, `a` gives `óa`, not `oá`. The legacy apps
    /// shipped it forced off (`mac:OpenKey.mm:90`); here it is a live switch.
    pub free_mark: bool,
    /// `QuickTelex` — **engine**: `cc→ch, gg→gi, kk→kh, nn→ng, qq→qu, pp→ph, tt→th`.
    pub quick_telex: bool,
    /// `RestoreIfInvalidWord` — **engine**: replace an unspellable word with the
    /// raw keys on word break.
    pub restore_if_wrong_spelling: bool,
    /// Host: smart typing (`gokeys-smart`). At each word break the daemon asks
    /// the word list which reading stays — the Vietnamese one the engine
    /// composed, or the keys as they were typed — and rewrites the word when
    /// the answer is the keys. A new setting with no legacy twin, so it ships
    /// off; while it is on, the daemon turns the engine's own
    /// [`Config::restore_if_wrong_spelling`] off, because one policy for the
    /// break is what keeps `smart` and "put the keys back" from fighting.
    pub smart_typing: bool,
    /// Host: learn words, word pairs and corrections from what is typed while
    /// [`Config::smart_typing`] is on, and keep the counts on this Mac. Nothing was
    /// ever saved before it existed, so it ships off.
    pub learn_typing: bool,
    /// `vAllowConsonantZFWJ` — **engine**: `z w j f` count as consonants while
    /// spell checking.
    pub allow_consonant_zfwj: bool,
    /// `vQuickStartConsonant` — **engine**: on break, `f→ph, j→gi, w→qu`.
    pub quick_start_consonant: bool,
    /// `vQuickEndConsonant` — **engine**: on break, `g→ng, h→nh, k→ch`.
    pub quick_end_consonant: bool,
    /// `UseMacro` — **engine**: macro expansion while typing.
    pub use_macro: bool,
    /// `vAutoCapsMacro` — **engine**: capitalise a macro expansion to match the
    /// trigger's case.
    pub auto_caps_macro: bool,
    /// `UpperCaseFirstChar` — **engine**: capitalise the first letter after `.` or Return.
    pub upper_case_first_char: bool,

    /// `UseMacroInEnglishMode` — host: macros also fire in English mode.
    pub use_macro_in_english_mode: bool,
    /// `UseSmartSwitchKey` — host: remember the language per frontmost app.
    pub use_smart_switch_key: bool,
    /// `vRememberCode` — host: remember the encoding per frontmost app.
    pub remember_encoding: bool,
    /// `vOtherLanguage` — host: only compose when the OS input source is `en`.
    pub other_language: bool,
    /// `FixRecommendBrowser` — host: the autocomplete workaround.
    pub fix_recommend_browser: bool,
    /// `vFixChromiumBrowser` — host: Chromium variant of that workaround.
    pub fix_chromium_browser: bool,
    /// `SendKeyStepByStep` — host: type one keycode per character instead of one
    /// unicode string (macOS). On Windows the same legacy flag meant "use the
    /// clipboard", which is why it defaults on there.
    pub send_key_step_by_step: bool,
    /// `vTempOffSpelling` — host: holding Ctrl while typing one word flips spell
    /// checking.
    pub temp_off_spelling: bool,
    /// `vTempOffOpenKey` — host: holding Cmd (macOS) / Alt (Windows) suspends the
    /// IME until the next word.
    pub temp_off_open_key: bool,
    /// `vShowIconOnDock` — host, macOS only: dock icon beside the menu bar icon.
    pub show_icon_on_dock: bool,
    /// `vPerformLayoutCompat` — host, macOS only: derive the keycode from the
    /// typed character so Telex works on Dvorak/Colemak.
    pub perform_layout_compat: bool,
    /// `GrayIcon` — host: template (grey) menu bar icon.
    pub gray_icon: bool,
    /// `SwitchKeyStatus` — host: the Vietnamese/English toggle chord, packed as
    /// `bits 24-31 character, bits 0-7 keycode, 0x800 shift, 0x400 cmd, 0x200
    /// alt, 0x100 ctrl, 0x8000 beep` (the legacy `GET_SWITCH_KEY` reads the low
    /// byte as the keycode; `Engine.h:30-37`).
    ///
    /// A fresh install on either platform stores `0x7A000206` (⌥Z, the macOS
    /// chord); Windows only reaches its intended `0x5A00025A` (Alt+Z) through
    /// "Cài đặt gốc", so the legacy default is the macOS value everywhere.
    pub switch_key_status: u32,
    /// `convertToolHotKey` — host: the convert-tool chord, packed like
    /// [`Config::switch_key_status`]; `0xFE0000FE` is the legacy "disabled"
    /// value (keycode `0xFE` matches no key).
    pub convert_hotkey: u32,
    /// Host: start the daemon at login (macOS LaunchAgent, Windows run key,
    /// Linux autostart entry). On by default: the app exists to translate keys,
    /// and a launch that silently did not happen is the failure mode
    /// `docs/01-liveness.md` is about.
    pub launch_at_login: bool,
    /// The convert tool's last-used settings (`docs/05-feature-parity.md` §4).
    pub convert: ConvertOptions,
}

impl Default for Config {
    /// macOS legacy defaults: the reference app this project replaces.
    fn default() -> Self {
        Self::legacy_defaults(Platform::MacOs)
    }
}

impl Config {
    /// A fresh config matching the legacy app on `platform`.
    pub fn legacy_defaults(platform: Platform) -> Self {
        // The two settings the macOS and Windows apps disagreed on. Everything
        // else, including the toggle chord, ships identical on both.
        let (restore_if_wrong_spelling, send_key_step_by_step) = match platform {
            Platform::MacOs | Platform::Linux => (false, false),
            Platform::Windows => (true, true),
        };

        Self {
            schema_version: SCHEMA_VERSION,
            language: Language::Vietnamese,
            method: Method::Telex,
            encoding: Encoding::Unicode,
            spell_checking: true,
            modern_orthography: false,
            free_mark: false,
            quick_telex: false,
            restore_if_wrong_spelling,
            smart_typing: false,
            learn_typing: false,
            allow_consonant_zfwj: false,
            quick_start_consonant: false,
            quick_end_consonant: false,
            use_macro: true,
            auto_caps_macro: false,
            upper_case_first_char: false,
            use_macro_in_english_mode: false,
            use_smart_switch_key: true,
            remember_encoding: true,
            other_language: true,
            fix_recommend_browser: true,
            fix_chromium_browser: false,
            send_key_step_by_step,
            temp_off_spelling: false,
            temp_off_open_key: false,
            show_icon_on_dock: false,
            perform_layout_compat: false,
            gray_icon: true,
            switch_key_status: 0x7A00_0206,
            convert_hotkey: 0xFE00_00FE,
            launch_at_login: true,
            convert: ConvertOptions::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_defaults_match_openkey_2_0_5() {
        let c = Config::default();
        assert_eq!(c.schema_version, SCHEMA_VERSION);
        assert_eq!(c.language, Language::Vietnamese);
        assert_eq!(c.method, Method::Telex);
        assert_eq!(c.encoding, Encoding::Unicode);
        assert!(c.spell_checking);
        assert!(!c.modern_orthography);
        assert!(!c.free_mark);
        assert!(!c.quick_telex);
        assert!(!c.restore_if_wrong_spelling);
        assert!(!c.smart_typing);
        assert!(!c.learn_typing);
        assert!(!c.allow_consonant_zfwj);
        assert!(!c.quick_start_consonant);
        assert!(!c.quick_end_consonant);
        assert!(c.use_macro);
        assert!(!c.auto_caps_macro);
        assert!(!c.upper_case_first_char);
        assert!(!c.use_macro_in_english_mode);
        assert!(c.use_smart_switch_key);
        assert!(c.remember_encoding);
        assert!(c.other_language);
        assert!(c.fix_recommend_browser);
        assert!(!c.fix_chromium_browser);
        assert!(!c.send_key_step_by_step);
        assert!(!c.temp_off_spelling);
        assert!(!c.temp_off_open_key);
        assert!(!c.show_icon_on_dock);
        assert!(!c.perform_layout_compat);
        assert!(c.gray_icon);
        assert_eq!(c.switch_key_status, 0x7A00_0206);
    }

    #[test]
    fn windows_differs_in_exactly_two_settings() {
        let mac = Config::legacy_defaults(Platform::MacOs);
        let win = Config::legacy_defaults(Platform::Windows);
        let differing: Vec<&str> = [
            (
                "restore_if_wrong_spelling",
                mac.restore_if_wrong_spelling != win.restore_if_wrong_spelling,
            ),
            (
                "send_key_step_by_step",
                mac.send_key_step_by_step != win.send_key_step_by_step,
            ),
        ]
        .into_iter()
        .filter(|(_, differs)| *differs)
        .map(|(name, _)| name)
        .collect();
        assert_eq!(
            differing,
            ["restore_if_wrong_spelling", "send_key_step_by_step"]
        );
        // The toggle chord is the macOS value on both: Windows' own constant only
        // lands after "Cài đặt gốc".
        assert_eq!(win.switch_key_status, mac.switch_key_status);
        assert_eq!(win.switch_key_status, 0x7A00_0206);
    }

    #[test]
    fn linux_starts_from_macos_defaults() {
        assert_eq!(
            Config::legacy_defaults(Platform::Linux),
            Config::legacy_defaults(Platform::MacOs)
        );
    }

    #[test]
    fn json_round_trip_loses_nothing() {
        let c = Config::legacy_defaults(Platform::Windows);
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), c);
    }

    #[test]
    fn empty_document_falls_back_to_every_default() {
        // `#[serde(default)]` plus per-field defaults: an empty file is a valid
        // config, which is what a fresh install writes.
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c, Config::default());
    }

    #[test]
    fn unknown_fields_are_ignored_for_forward_compatibility() {
        let c: Config = serde_json::from_str(r#"{"method":"vni","future_field":1}"#).unwrap();
        assert_eq!(c.method, Method::Vni);
    }

    #[test]
    fn language_legacy_ids_round_trip() {
        for lang in [Language::English, Language::Vietnamese] {
            assert_eq!(Language::from_legacy_id(lang.legacy_id()), Some(lang));
        }
        assert_eq!(Language::from_legacy_id(2), None);
        assert_eq!(Language::default(), Language::Vietnamese);
    }
}
