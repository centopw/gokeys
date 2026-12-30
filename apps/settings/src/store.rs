// The commands that read and write these documents are behind `tauri-app`, so a
// default build (CI, a machine with no webview) sees the module as unused while
// the tests below still exercise its parsers.
#![allow(dead_code)]

//! The two documents beside `config.json`: `macros.json` and `apps.json`.
//!
//! Both belong to the daemon (`gokeys-daemon/src/host.rs`), so this module
//! calls that crate's `Host` — its load, its save, its atomic write — instead of
//! keeping a second copy of the format. A window with no daemon running still
//! reads and writes them, and the daemon picks the files up when it starts or
//! when it is told to reload.

use std::io;
use std::path::PathBuf;

use gokeys_core::{AppId, Encoding, Language, Macro, MacroTable};
use serde::Serialize;

/// Where the documents live: the same state directory as the config and socket.
pub fn dir() -> PathBuf {
    gokeys_daemon::config_file::state_dir()
}

/// One macro, as the window lists and edits it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct MacroRow {
    /// What is typed.
    pub key: String,
    /// What it becomes.
    pub value: String,
    /// Whether it fires. A disabled macro is kept and edited but never matched.
    pub enabled: bool,
}

/// The macro table from disk, in the stored order.
pub fn macros() -> Vec<MacroRow> {
    macros_in(&dir())
}

/// The macro table in `dir`, in the stored order.
pub fn macros_in(dir: &std::path::Path) -> Vec<MacroRow> {
    macro_rows(gokeys_daemon::host::Host::load(dir).macros())
}

/// One macro table as the rows a page lists.
pub fn macro_rows(table: &MacroTable) -> Vec<MacroRow> {
    table
        .entries()
        .iter()
        .map(|entry| MacroRow {
            key: entry.key.clone(),
            value: entry.value.clone(),
            enabled: entry.enabled,
        })
        .collect()
}

/// Replace the whole macro table: what an import writes.
pub fn set_macros(rows: &[MacroRow]) -> io::Result<()> {
    set_macros_in(&dir(), rows)
}

/// Replace the whole macro table in `dir`.
pub fn set_macros_in(dir: &std::path::Path, rows: &[MacroRow]) -> io::Result<()> {
    let table = MacroTable::from_entries(rows.iter().filter_map(row_macro));
    let mut host = gokeys_daemon::host::Host::load(dir);
    host.set_macros(table)
}

/// Add or replace one shortcut, leaving the other rows on disk alone.
///
/// An edit is one row's intent, and a table read a moment ago can be missing a
/// row the panel or `gokeysctl` added since: writing the whole table back would
/// delete it (`verifier #302`).
pub fn set_macro(row: &MacroRow) -> io::Result<()> {
    set_macro_in(&dir(), row)
}

/// Add or replace one shortcut in `dir`, leaving the other rows alone.
pub fn set_macro_in(dir: &std::path::Path, row: &MacroRow) -> io::Result<()> {
    let Some(entry) = row_macro(row) else {
        return Ok(());
    };
    let mut host = gokeys_daemon::host::Host::load(dir);
    let mut table = host.macros().clone();
    table.insert(entry);
    host.set_macros(table)
}

/// Forget one shortcut, leaving the other rows on disk alone.
pub fn remove_macro(key: &str) -> io::Result<()> {
    remove_macro_in(&dir(), key)
}

/// Forget one shortcut in `dir`, leaving the other rows alone.
pub fn remove_macro_in(dir: &std::path::Path, key: &str) -> io::Result<()> {
    let mut host = gokeys_daemon::host::Host::load(dir);
    let mut table = host.macros().clone();
    table.remove(&key.trim().to_lowercase());
    host.set_macros(table)
}

/// One row as a macro; a blank key or value is not a macro.
pub fn row_macro(row: &MacroRow) -> Option<Macro> {
    let key = row.key.trim().to_lowercase();
    if key.is_empty() || row.value.is_empty() {
        return None;
    }
    Some(Macro {
        key,
        value: row.value.clone(),
        enabled: row.enabled,
    })
}

/// The macro table as the legacy `.txt` export, for "Xuất .txt".
pub fn macros_to_text(rows: &[MacroRow]) -> String {
    MacroTable::from_entries(rows.iter().filter_map(row_macro)).to_legacy_txt()
}

/// Parse a `.txt` macro export.
///
/// The legacy format is `key:value` per line (`Macro.cpp:248`), written with a
/// `;` header and read back with the first occurrence of a key winning; every
/// macro it holds is enabled, because that format has no other state. A file
/// with no colon is read as the `key=value` list people keep in notes.
pub fn macros_from_text(text: &str) -> Vec<MacroRow> {
    let rows = |table: &MacroTable| -> Vec<MacroRow> {
        table
            .entries()
            .iter()
            .map(|entry| MacroRow {
                key: entry.key.clone(),
                value: entry.value.clone(),
                enabled: entry.enabled,
            })
            .collect()
    };
    let legacy = MacroTable::from_legacy_txt(text);
    if !legacy.is_empty() || text.contains(':') {
        return rows(&legacy);
    }
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            // Comments in either dialect, and the legacy file's own
            // `;…version=1…` header, which must not read as a macro.
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                return None;
            }
            let (key, value) = line.split_once('=')?;
            row_macro(&MacroRow {
                key: key.trim().to_string(),
                value: value.trim().to_string(),
                enabled: true,
            })
            .map(|entry| MacroRow {
                key: entry.key,
                value: entry.value,
                enabled: entry.enabled,
            })
        })
        .collect()
}

/// One row of the per-app table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct AppRow {
    /// Bundle id (macOS), executable name (Windows) or app id (Linux).
    pub id: String,
    /// What the list calls it.
    pub name: String,
    /// `vietnamese`, `english`, or empty for "keep whatever is current".
    pub language: String,
    /// The charset this app switches to, or empty for "keep".
    pub encoding: String,
    /// Every key is left to the OS here.
    pub excluded: bool,
}

/// The per-app table from disk, sorted the way a person scans a list.
pub fn apps() -> Vec<AppRow> {
    apps_in(&dir())
}

/// The per-app table in `dir`.
pub fn apps_in(dir: &std::path::Path) -> Vec<AppRow> {
    app_rows(gokeys_daemon::host::Host::load(dir).apps())
}

/// One app table as the rows a page lists, sorted the way a person scans it.
pub fn app_rows(table: &gokeys_daemon::apps::AppTable) -> Vec<AppRow> {
    let mut rows: Vec<AppRow> = table
        .iter()
        .map(|(id, entry)| AppRow {
            id: id.to_string(),
            // Empty when no app of that id is installed: the pages leave such a
            // row out of their sentences rather than print a bundle id tail.
            name: bundle_name(id).unwrap_or_default(),
            language: entry
                .language
                .map(language_key)
                .unwrap_or_default()
                .to_string(),
            encoding: entry
                .encoding
                .map(|encoding| encoding_key(encoding).to_string())
                .unwrap_or_default(),
            excluded: entry.excluded,
        })
        .collect();
    rows.sort_by_key(|row| row.name.to_lowercase());
    rows
}

/// Store one app, replacing whatever it had.
pub fn set_app(row: &AppRow) -> io::Result<()> {
    set_app_in(&dir(), row)
}

/// Store one app's row in `dir`, leaving the other apps alone.
pub fn set_app_in(dir: &std::path::Path, row: &AppRow) -> io::Result<()> {
    let mut host = gokeys_daemon::host::Host::load(dir);
    host.set_app(
        &AppId::new(row.id.trim().to_string()),
        gokeys_daemon::apps::AppEntry {
            language: language_of(&row.language),
            encoding: encoding_of(&row.encoding),
            excluded: row.excluded,
        },
    )
}

/// Forget one app and write the table.
pub fn remove_app(id: &str) -> io::Result<()> {
    remove_app_in(&dir(), id)
}

/// Forget one app in `dir`, leaving the other apps alone.
pub fn remove_app_in(dir: &std::path::Path, id: &str) -> io::Result<()> {
    let mut host = gokeys_daemon::host::Host::load(dir);
    host.remove_app(&AppId::new(id.to_string()))
}

/// The name Finder shows for this bundle id, as macOS itself reports it.
///
/// The bundle id's tail is not a name: `com.ardia.browser` is "Ardia",
/// `com.apple.finder` is "Finder", and `com.apple.UserNotificationCenter` has no
/// app at all. Only LaunchServices knows which, so the window asks it instead of
/// guessing (`verifier` on the installed build, 13:09). A bundle that is not
/// installed answers `None`, and the pages then leave that row out.
pub fn bundle_name(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    let cache = name_cache();
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(known) = cache.get(id) {
        return known.clone();
    }
    let resolved = macos::bundle_name(id);
    // A session's answers do not change: an app installed while the window is
    // open is a launch away from being named (`Thêm ứng dụng…` lists the disk).
    cache.insert(id.to_string(), resolved.clone());
    resolved
}

/// Resolved names by bundle id, `None` included: LaunchServices answers are a
/// session's worth of facts, and a poll every 2 s must not ask twice.
fn name_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, Option<String>>> {
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[cfg(target_os = "macos")]
mod macos {
    /// LaunchServices → the `.app` bundle → its file name, which is what Finder
    /// and Spotlight show the person.
    ///
    /// Only a bundle where a person keeps apps answers: `/Applications`,
    /// `/System/Applications` (Utilities included), `~/Applications`, plus
    /// Finder, which Apple ships in CoreServices. A CoreServices service or a
    /// helper answers `None` — `com.apple.UserNotificationCenter` is a system
    /// alert daemon that can come frontmost, and it has no place in a sentence
    /// about the apps a person types in.
    pub fn bundle_name(id: &str) -> Option<String> {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::NSString;

        let id = NSString::from_str(id);
        let workspace = NSWorkspace::sharedWorkspace();
        let url = workspace.URLForApplicationWithBundleIdentifier(&id)?;
        let path = url.path()?;
        let path = path.to_string();
        if !person_facing(&path) {
            return None;
        }
        let file = path.rsplit('/').next()?;
        let stem = file.strip_suffix(".app").unwrap_or(file);
        let stem = stem.trim();
        (!stem.is_empty()).then(|| stem.to_string())
    }

    /// Whether this bundle sits where a person keeps the apps they open.
    ///
    /// Every such place is an `Applications` folder: `/Applications`,
    /// `/System/Applications`, `~/Applications`, and on recent macOS Safari's
    /// own cryptex (`/System/Cryptexes/App/System/Applications`). Finder is the
    /// one app Apple ships elsewhere and the person still opens.
    fn person_facing(path: &str) -> bool {
        path.split('/').any(|part| part == "Applications")
            || path.starts_with("/System/Library/CoreServices/Finder.app")
    }
}

#[cfg(not(target_os = "macos"))]
mod macos {
    pub fn bundle_name(_id: &str) -> Option<String> {
        None
    }
}

fn language_key(language: Language) -> &'static str {
    match language {
        Language::Vietnamese => "vietnamese",
        Language::English => "english",
    }
}

pub fn language_of(key: &str) -> Option<Language> {
    match key {
        "vietnamese" => Some(Language::Vietnamese),
        "english" => Some(Language::English),
        _ => None,
    }
}

fn encoding_key(encoding: Encoding) -> &'static str {
    match encoding {
        Encoding::Unicode => "unicode",
        Encoding::Tcvn3 => "tcvn3",
        Encoding::VniWindows => "vni_windows",
        Encoding::UnicodeCompound => "unicode_compound",
        Encoding::Cp1258 => "cp1258",
    }
}

pub fn encoding_of(key: &str) -> Option<Encoding> {
    Encoding::ALL
        .into_iter()
        .find(|encoding| encoding_key(*encoding) == key)
}

/// Applications in `/Applications` and `~/Applications`, for "Thêm ứng dụng…":
/// the bundle id and the bundle's display name, read from `Info.plist`.
pub fn installed_apps() -> Vec<AppRow> {
    let mut found = Vec::new();
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(home.join("Applications"));
    }
    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "app") {
                continue;
            }
            let Some(id) = bundle_id(&path) else { continue };
            found.push(AppRow {
                name: path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().to_string())
                    .unwrap_or_else(|| id.clone()),
                id,
                language: String::new(),
                encoding: String::new(),
                excluded: false,
            });
        }
    }
    found.sort_by_key(|row| row.name.to_lowercase());
    found.dedup_by(|a, b| a.id == b.id);
    found
}

/// The `CFBundleIdentifier` of an app bundle.
fn bundle_id(bundle: &std::path::Path) -> Option<String> {
    let plist = std::fs::read(bundle.join("Contents/Info.plist")).ok()?;
    if let Some(id) = plist_string(&plist, "CFBundleIdentifier") {
        return Some(id);
    }
    // A binary plist is unreadable here; `defaults` is the system's own reader.
    let output = std::process::Command::new("defaults")
        .arg("read")
        .arg(bundle.join("Contents/Info"))
        .arg("CFBundleIdentifier")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|id| !id.is_empty())
}

/// A value from an XML plist: `<key>CFBundleIdentifier</key><string>…</string>`.
fn plist_string(plist: &[u8], key: &str) -> Option<String> {
    let text = std::str::from_utf8(plist).ok()?;
    let after = text.split(&format!("<key>{key}</key>")).nth(1)?;
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")?;
    let value = after[start..start + end].trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorder in `ui/app.js` packs a chord itself (it has to, the keys are
    /// pressed in the webview), so its key table and its bit flags must be the
    /// ones `gokeys_daemon::hotkey` reads. This is the join between the two:
    /// a key renamed or a flag moved on either side fails here.
    #[test]
    fn the_window_packs_a_chord_exactly_like_the_daemon() {
        let script = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/common.js"),
        )
        .expect("ui/common.js is readable");
        let table = script
            .split_once("const KEYCODES = {")
            .expect("ui/common.js has a KEYCODES table")
            .1;
        let table = &table[..table.find("};").expect("the table closes")];
        // `"'"` is a key and a quote, so the entries are parsed respecting
        // quotes rather than split on commas.
        let mut checked = 0;
        for entry in table.split(',') {
            let entry = entry.trim();
            let Some((key, code)) = split_entry(entry) else {
                continue;
            };
            let Ok(code) = code.parse::<u8>() else {
                continue;
            };
            let named = match key.as_str() {
                " " => gokeys_core::Code::Space,
                "⌫" => gokeys_core::Code::Backspace,
                "⏎" => gokeys_core::Code::Return,
                "⎋" => gokeys_core::Code::Escape,
                "←" => gokeys_core::Code::Left,
                "→" => gokeys_core::Code::Right,
                "↓" => gokeys_core::Code::Down,
                "↑" => gokeys_core::Code::Up,
                single => gokeys_core::Code::Char(single.chars().next().unwrap()),
            };
            assert_eq!(
                gokeys_daemon::hotkey::keycode_of(named),
                Some(code),
                "ui/app.js packs {key:?} as {code}, the daemon does not"
            );
            checked += 1;
        }
        assert!(checked > 40, "only {checked} keys were compared");
    }

    /// `key: code` from one entry of the window's table, quotes respected:
    /// `a: 0`, `"1": 18`, `"'": 39`.
    fn split_entry(entry: &str) -> Option<(String, &str)> {
        let entry = entry.trim();
        let (key, rest) = match entry.strip_prefix('"') {
            // `"1": 18` or `"'": 39`: the key ends at the closing quote.
            Some(quoted) => {
                let end = quoted.find('"')?;
                (&quoted[..end], &quoted[end + 1..])
            }
            // `a: 0`: a bare identifier, then the colon.
            None => entry.split_once(':')?,
        };
        // A bare key's `split_once` already consumed the colon; a quoted key's
        // did not, so both are trimmed the same way.
        let code = rest.trim().trim_start_matches(':').trim();
        Some((key.to_string(), code))
    }

    #[test]
    fn the_legacy_text_format_round_trips_the_live_macros() {
        let rows = vec![
            MacroRow {
                key: "vn".to_string(),
                value: "Việt Nam".to_string(),
                enabled: true,
            },
            MacroRow {
                key: "cty".to_string(),
                value: "công ty".to_string(),
                enabled: true,
            },
        ];
        let text = macros_to_text(&rows);
        assert!(
            text.starts_with(';'),
            "the legacy file starts with its header"
        );
        // Sorted by packed key, not by the order they were given.
        let mut expected = rows;
        expected.sort_by_key(|row| row.key.clone());
        let mut parsed = macros_from_text(&text);
        parsed.sort_by_key(|row| row.key.clone());
        assert_eq!(parsed, expected);
    }

    /// The legacy format has no disabled state: a disabled macro is left out of
    /// the export rather than silently enabled by the next import.
    #[test]
    fn a_disabled_macro_is_not_written_to_the_legacy_file() {
        let rows = vec![MacroRow {
            key: "off".to_string(),
            value: "x".to_string(),
            enabled: false,
        }];
        let text = macros_to_text(&rows);
        assert!(!text.contains("off"), "{text}");
        assert!(macros_from_text(&text).is_empty());
    }

    #[test]
    fn a_plain_equals_file_is_read_too() {
        let rows = macros_from_text("vn=Việt Nam\ncty = công ty\n# a comment\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].key, "vn");
        assert_eq!(rows[1].value, "công ty");
    }

    /// A name comes from the app, not from the id. Real ids, through
    /// LaunchServices: this Mac's own apps, and one id that has no app at all —
    /// the row that used to read "UserNotificationCenter".
    #[cfg(target_os = "macos")]
    #[test]
    fn a_name_comes_from_the_app_not_the_id() {
        // The ids the person saw as "finder", "tern", "UserNotificationCenter"
        // on the installed build, and the system service that must stay out.
        for (id, name) in [
            ("com.apple.finder", Some("Finder")),
            ("com.apple.Terminal", Some("Terminal")),
            ("com.apple.ActivityMonitor", Some("Activity Monitor")),
            ("com.apple.dock", None),
            ("com.apple.UserNotificationCenter", None),
            ("com.apple.viekey.never-installed", None),
        ] {
            assert_eq!(bundle_name(id).as_deref(), name, "{id}");
        }
        assert_eq!(bundle_name(""), None);
    }

    /// Every row the real scan finds carries the bundle's own name, never a
    /// reverse-DNS tail (`verifier`, installed build 13:09).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_scan_names_each_bundle_it_finds() {
        let rows = installed_apps();
        assert!(
            !rows.is_empty(),
            "this Mac has no app under /Applications or ~/Applications"
        );
        for row in &rows {
            assert!(!row.name.is_empty(), "{} has no name", row.id);
            assert!(
                !row.name.contains('.') || row.name.starts_with('.'),
                "{} is named like an id: {}",
                row.id,
                row.name
            );
            // Not compared with the scan's name: a Mac can hold two copies of one
            // app under different file names (GitHub's has several Xcodes), and
            // either name is right.
            assert!(
                bundle_name(&row.id).is_some_and(|name| name != row.id),
                "{} was found by the scan but has no name",
                row.id
            );
        }
    }

    /// The per-app table's rows take their names from the apps, and an id with
    /// no app comes back with no name (the page skips it).
    #[cfg(target_os = "macos")]
    #[test]
    fn table_rows_are_named_from_the_apps() {
        let dir = std::env::temp_dir().join(format!("gokeys-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary state directory");
        let mut table = gokeys_daemon::apps::AppTable::new();
        table.set(
            &gokeys_core::AppId::new("com.apple.TextEdit".to_string()),
            gokeys_daemon::apps::AppEntry {
                language: Some(gokeys_core::Language::English),
                encoding: None,
                excluded: false,
            },
        );
        table.set(
            &gokeys_core::AppId::new("com.apple.viekey.never-installed".to_string()),
            gokeys_daemon::apps::AppEntry::default(),
        );
        let rows = app_rows(&table);
        let named: Vec<&str> = rows
            .iter()
            .filter(|row| !row.name.is_empty())
            .map(|row| row.name.as_str())
            .collect();
        assert_eq!(named, ["TextEdit"]);
        assert!(rows.iter().any(|row| row.name.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_value_is_not_a_macro() {
        assert!(row_macro(&MacroRow {
            key: "vn".to_string(),
            value: String::new(),
            enabled: true,
        })
        .is_none());
        assert!(row_macro(&MacroRow {
            key: "  ".to_string(),
            value: "x".to_string(),
            enabled: true,
        })
        .is_none());
    }
}
