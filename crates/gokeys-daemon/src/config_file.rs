//! Where the config document lives and how it is written.
//!
//! `docs/03-platform-migration.md` §6.3: one schema with `schema_version`,
//! atomic writes, the daemon is the single writer. A torn config would reset a
//! user's settings, so the write goes to a sibling temporary file and is then
//! renamed over the real one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gokeys_core::{Config, SCHEMA_VERSION};
use serde::de::DeserializeOwned;
use serde::Serialize;

/// A config file problem worth naming to the user.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be read or written.
    Io(io::Error),
    /// The file is not the schema this build speaks.
    Schema {
        /// Version found in the document.
        found: u32,
        /// Version this build writes.
        supported: u32,
    },
    /// The document is not valid JSON for [`Config`].
    Decode(String),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(error) => write!(f, "{error}"),
            ConfigError::Schema { found, supported } => write!(
                f,
                "config schema {found} is newer than this build ({supported}); refusing to guess"
            ),
            ConfigError::Decode(error) => write!(f, "invalid config document: {error}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<io::Error> for ConfigError {
    fn from(error: io::Error) -> Self {
        ConfigError::Io(error)
    }
}

/// `$GOKEYS_CONFIG`, else the per-user application-support path.
pub fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("GOKEYS_CONFIG") {
        return PathBuf::from(path);
    }
    let base = state_dir();
    base.join("config.json")
}

/// The per-user directory that holds one folder per application name.
///
/// `GOKEYS_STATE_DIR` names a whole state directory for tests, so it applies to
/// [`state_dir`] alone: the folder of the app this one replaced is always found
/// where that app put it.
fn state_root() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
        home.join("Library/Application Support")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map_or_else(|| PathBuf::from("."), PathBuf::from)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_CONFIG_HOME").map_or_else(
            || {
                let home =
                    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
                home.join(".config")
            },
            PathBuf::from,
        )
    }
}

/// The per-user state directory, matching the socket's parent directory.
pub fn state_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GOKEYS_STATE_DIR") {
        return PathBuf::from(dir);
    }
    state_root().join("gokeys")
}

/// Where the app this one replaced kept its state: beside ours, under its own
/// name.
///
/// Derived from [`state_dir`] so a test's state directory has its own old folder
/// beside it rather than the person's; the real default is still
/// `…/Application Support/viekeys`. Read only: [`crate::predecessor`] copies
/// three documents off it and probes its engine lock, and the old app may still
/// be installed and running.
pub fn predecessor_state_dir() -> PathBuf {
    state_dir().with_file_name(crate::predecessor::OLD_DIRECTORY)
}

/// The legacy defaults for the platform this build runs on.
pub fn platform() -> gokeys_core::Platform {
    #[cfg(target_os = "macos")]
    {
        gokeys_core::Platform::MacOs
    }
    #[cfg(target_os = "windows")]
    {
        gokeys_core::Platform::Windows
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        gokeys_core::Platform::Linux
    }
}

/// Load a config document.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = fs::read_to_string(path)?;
    let config: Config =
        serde_json::from_str(&text).map_err(|error| ConfigError::Decode(error.to_string()))?;
    if config.schema_version > SCHEMA_VERSION {
        return Err(ConfigError::Schema {
            found: config.schema_version,
            supported: SCHEMA_VERSION,
        });
    }
    Ok(config)
}

/// Load a config: ours, else the replaced app's, else the platform defaults.
///
/// The replaced app's document is as good as ours — the person's real settings
/// must be in use from the first start, whether or not the eager copy
/// ([`crate::predecessor::import`]) could be made. The copy is still attempted
/// first, so that the old folder can be deleted later.
pub fn load_or_default(path: &Path) -> Result<Config, ConfigError> {
    take_over_predecessor(path);
    match load(path) {
        Ok(config) => Ok(config),
        Err(ConfigError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(old) = old_file(path) {
                if let Ok(config) = read_old::<Config>(&old) {
                    return Ok(config);
                }
            }
            Ok(new_install())
        }
        Err(error) => Err(error),
    }
}

/// [`new_install`] as whatever document the caller reads.
///
/// The type is a type parameter on the loader, and the one document that needs
/// the new-install defaults is `Config`; the conversion keeps that fact in this
/// function instead of at two call sites.
fn new_install_as<T: DeserializeOwned + Default>() -> T {
    serde_json::from_value(serde_json::to_value(new_install()).unwrap_or_default())
        .unwrap_or_default()
}

/// The settings a brand-new install starts with.
///
/// One deliberate difference from the platform defaults: the toggle chord plays
/// a short sound (`HAS_BEEP`, [`crate::hotkey::BEEP`]). A switch the person
/// cannot see — the icon is in a menu bar a full-screen app hides, the app is
/// busy — otherwise looks like a press that did nothing. A config file that
/// already exists keeps whatever it has.
pub fn new_install() -> Config {
    let mut config = Config::legacy_defaults(platform());
    config.switch_key_status |= crate::hotkey::BEEP;
    config
}

/// Write a config document atomically.
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    write_json(path, config)
}

/// Save a changed config over the document as it is now, keeping what another
/// writer changed meanwhile.
///
/// `base` is the document the caller's copy was based on — what it loaded, or
/// what it last saved. Only the settings that differ between `base` and `next`
/// are written: a daemon that started on the defaults while the move from the
/// old app was unfinished must not put its defaults back over a `config.json`
/// the settings window moved in meanwhile (`#271` 3). The document that ends up
/// on disk is returned, so the caller can keep its copy equal to the file.
pub fn save_over(path: &Path, base: &Config, next: &Config) -> io::Result<Config> {
    let current = match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<serde_json::Value>(&text).ok(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        // A file that cannot be read is a failed save, never a reason to
        // replace it blind: the next start quarantines it and says so.
        Err(error) => return Err(error),
    };
    let Some(mut file) = current.clone().and_then(|value| match value {
        serde_json::Value::Object(map) => Some(map),
        _ => None,
    }) else {
        // No document yet, or one this build cannot read at all: write the
        // caller's whole document, which is what a save has always done.
        write_json(path, next)?;
        return Ok(next.clone());
    };
    if let Some(found) = file
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
    {
        if found > u64::from(SCHEMA_VERSION) {
            return Err(io::Error::other(format!(
                "the document on disk is schema {found}, newer than this build ({SCHEMA_VERSION}); \
                 refusing to mix the two"
            )));
        }
    }
    let base = serde_json::to_value(base)
        .map_err(|error| io::Error::other(format!("document does not serialize: {error}")))?;
    let changed = serde_json::to_value(next)
        .map_err(|error| io::Error::other(format!("document does not serialize: {error}")))?;
    if let (serde_json::Value::Object(base), serde_json::Value::Object(changed)) = (base, changed) {
        for (key, value) in changed {
            if base.get(&key) != Some(&value) {
                file.insert(key, value);
            }
        }
    }
    // The file is written by this build, so it says so: an older document's
    // version would otherwise survive a merge untouched.
    file.insert("schema_version".to_owned(), SCHEMA_VERSION.into());
    let merged = serde_json::Value::Object(file.clone());
    match serde_json::from_value::<Config>(merged.clone()) {
        Ok(config) => {
            // No write when the file already says exactly this: a `reload`
            // would otherwise rewrite the file it just read.
            if current.as_ref() != Some(&merged) {
                write_json(path, &config)?;
            }
            Ok(config)
        }
        Err(error) => {
            // The file holds something this build cannot read even unchanged:
            // the caller's document wins, as it did before the merge.
            crate::problems::log(format_args!(
                "{} could not be merged ({error}); writing the current settings whole",
                path.display()
            ));
            write_json(path, next)?;
            Ok(next.clone())
        }
    }
}

/// Read a document the old app kept, with the rules this build applies to its
/// own: it must read, parse, and not be a newer schema.
pub(crate) fn read_old<T: DeserializeOwned>(path: &Path) -> Result<T, ConfigError> {
    let text = fs::read_to_string(path)?;
    let value: T =
        serde_json::from_str(&text).map_err(|error| ConfigError::Decode(error.to_string()))?;
    // Only the settings carry a version; a document from a newer build is not
    // ours to read.
    let found = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|value| {
            value
                .get("schema_version")
                .and_then(serde_json::Value::as_u64)
        })
        .unwrap_or(0);
    if found > u64::from(SCHEMA_VERSION) {
        return Err(ConfigError::Schema {
            found: u32::try_from(found).unwrap_or(u32::MAX),
            supported: SCHEMA_VERSION,
        });
    }
    Ok(value)
}

/// Where the old app keeps the document named by `path`, when goKeys reads that
/// document from its own default place.
fn old_file(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?;
    if path.parent()? != state_dir() {
        return None;
    }
    Some(predecessor_state_dir().join(name))
}

/// Write any settings document atomically: sibling temporary, then rename.
///
/// A torn config, macro table or app table would lose the user's settings, so
/// every writer in this crate goes through here (`docs/03-platform-migration.md`
/// §6.3).
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    write_json_as(path, value, &mut fs::OpenOptions::new())
}

/// [`write_json`] for a document only the person's own account may read. The
/// temporary is never readable by others either.
pub fn write_private_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // The mode is for a new file: one left behind by a crash keeps its own.
    match fs::remove_file(path.with_extension("json.tmp")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    write_json_as(path, value, &mut options)
}

fn write_json_as<T: Serialize>(
    path: &Path,
    value: &T,
    options: &mut fs::OpenOptions,
) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| io::Error::other(format!("document does not serialize: {error}")))?;
    let temporary = path.with_extension("json.tmp");
    let mut file = options
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary)?;
    io::Write::write_all(&mut file, text.as_bytes())?;
    drop(file);
    fs::rename(&temporary, path)?;
    Ok(())
}

/// Read any settings document.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, ConfigError> {
    let text = fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(|error| ConfigError::Decode(error.to_string()))
}

/// Take the replaced app's documents over before the first read of the
/// person's own settings.
///
/// Only the default document takes part: any other path is a caller's own
/// (a test, `GOKEYS_CONFIG`, one document under a directory) and must not drag
/// the old folder's contents into it. The rule of "first run" is
/// [`crate::predecessor::import`]'s: a missing `config.json`, not a missing
/// folder.
fn take_over_predecessor(path: &Path) {
    if path != default_path() {
        return;
    }
    let Some(dir) = path.parent() else {
        return;
    };
    let _ = crate::predecessor::import(dir, &predecessor_state_dir());
}

/// Load a settings document: ours, else the replaced app's, else the defaults.
///
/// A damaged file of ours must never stop typing and must never be overwritten
/// silently: it is renamed to `<name>.bad-<stamp>`, the defaults are used, and
/// the returned note is what the status shows. A missing file is a first run;
/// the old app's copy is used while it can be read, and when it cannot, one
/// note says so and that the old copy is untouched.
pub fn load_or_default_noted<T: DeserializeOwned + Default>(
    path: &Path,
    document: crate::problems::Document,
) -> (T, Option<String>) {
    take_over_predecessor(path);
    match read_json::<T>(path) {
        Ok(value) => (value, None),
        Err(ConfigError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            // A first run with NOTHING to read — no file of ours and no old
            // copy — gets the new-install defaults, which is where the switch
            // sound is turned on. A first run that found the old app's copy and
            // could not use it is not that case: the person had settings, and
            // `T::default()` is what a lost document has always fallen back to.
            let default = || T::default();
            if let Some(old) = old_file(path) {
                match read_old::<T>(&old) {
                    Ok(value) => return (value, None),
                    Err(ConfigError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => {
                        // There, and not ours to use. The sentence names the
                        // document, not a path, and says the old copy stays.
                        crate::problems::log(format_args!(
                            "{} was not used from the old app's folder: {error}",
                            old.display()
                        ));
                        let damaged = matches!(error, ConfigError::Decode(_));
                        return (
                            default(),
                            Some(crate::problems::old_document(document, damaged).to_owned()),
                        );
                    }
                }
            }
            if document == crate::problems::Document::Settings {
                (new_install_as(), None)
            } else {
                (T::default(), None)
            }
        }
        Err(error) => {
            let error = for_the_log(&error, document);
            match quarantine(path) {
                Ok(kept) => {
                    // The path and the parser's words are for the log: the sentence
                    // below is what the person reads (see `crate::problems`).
                    crate::problems::log(format_args!(
                        "{} was damaged ({error}); kept as {} and started from defaults",
                        path.display(),
                        kept.display()
                    ));
                    (
                        T::default(),
                        Some(crate::problems::damaged(document, true).to_owned()),
                    )
                }
                Err(rename_error) => {
                    crate::problems::log(format_args!(
                        "{} was damaged ({error}) and could not be moved aside ({rename_error}); \
                     started from defaults and left it untouched",
                        path.display()
                    ));
                    (
                        T::default(),
                        Some(crate::problems::damaged(document, false).to_owned()),
                    )
                }
            }
        }
    }
}

/// The parser quotes the document, and the log is no place for a word somebody typed.
fn for_the_log(error: &ConfigError, document: crate::problems::Document) -> String {
    match error {
        ConfigError::Decode(_) if document == crate::problems::Document::Learned => {
            "not valid".to_owned()
        }
        error => error.to_string(),
    }
}

/// Move a damaged settings file to a dated sibling without losing it.
pub fn quarantine(path: &Path) -> io::Result<PathBuf> {
    let stamp = timestamp();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".to_owned());
    let kept = path.with_file_name(format!("{name}.bad-{stamp}"));
    fs::rename(path, &kept)?;
    Ok(kept)
}

/// `YYYYMMDD-HHMMSS` in UTC, for the damaged-file name.
fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(days as i64);
    let (hour, minute, second) = (rest / 3600, (rest % 3600) / 60, rest % 60);
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

/// Days since 1970-01-01 to a Gregorian date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gokeys-daemon-config-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_learned_word_is_not_logged() {
        use crate::problems::Document;
        let error = ConfigError::Decode("invalid type: string \"hunter\"".to_owned());
        assert!(!for_the_log(&error, Document::Learned).contains("hunter"));
        assert!(for_the_log(&error, Document::Settings).contains("hunter"));
    }

    #[test]
    fn a_config_round_trips_and_leaves_no_temporary_file() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("config.json");
        let config = Config {
            method: gokeys_core::Method::Vni,
            ..Config::default()
        };
        save(&path, &config).expect("config is written");

        let loaded = load(&path).expect("config is read back");
        assert_eq!(loaded, config);
        assert!(!path.with_extension("json.tmp").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_save_keeps_the_settings_another_writer_changed_meanwhile() {
        // The window finished the move from the old app while this daemon held
        // the defaults: its TCVN3 charset must survive the daemon's next change
        // (`#271` 3).
        let dir = temp_dir("merge");
        fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("config.json");
        let defaults = Config::legacy_defaults(gokeys_core::Platform::MacOs);
        let moved = Config {
            encoding: gokeys_core::Encoding::Tcvn3,
            ..defaults.clone()
        };
        save(&path, &moved).expect("the move finished");

        let mut changed = defaults.clone();
        changed.language = gokeys_core::Language::English;
        let merged = save_over(&path, &defaults, &changed).expect("the change is saved");
        assert_eq!(merged.encoding, gokeys_core::Encoding::Tcvn3);
        assert_eq!(merged.language, gokeys_core::Language::English);
        assert_eq!(load(&path).expect("read back"), merged);

        // Nothing changed and the file already says so: no rewrite.
        let stamp = fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .expect("mtime");
        save_over(&path, &merged, &merged).expect("no change is a save");
        assert_eq!(
            fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .expect("mtime"),
            stamp,
            "an unchanged save leaves the file alone"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_file_is_a_first_run_not_an_error() {
        let dir = temp_dir("missing");
        let path = dir.join("config.json");
        let config = load_or_default(&path).expect("first run");
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_file_is_kept_and_defaults_load() {
        let dir = temp_dir("damaged");
        let path = dir.join("apps.json");
        fs::create_dir_all(&dir).expect("dir");
        fs::write(&path, b"{ this is not json").expect("write");

        let (value, note) =
            load_or_default_noted::<Vec<String>>(&path, crate::problems::Document::Apps);
        assert!(value.is_empty());
        let note = note.expect("a damaged file is reported, not hidden");
        assert!(note.contains("bị hỏng"), "{note}");
        assert_eq!(
            note,
            crate::problems::damaged(crate::problems::Document::Apps, true)
        );
        assert!(!path.exists(), "the bad file must not be left in place");

        let kept: Vec<_> = fs::read_dir(&dir)
            .expect("dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".bad-"))
            .collect();
        assert_eq!(kept.len(), 1, "one dated copy: {kept:?}");
        let text = fs::read_to_string(dir.join(&kept[0])).expect("kept file readable");
        assert_eq!(text, "{ this is not json", "the damaged bytes survive");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_schema_is_refused_instead_of_half_understood() {
        let dir = temp_dir("schema");
        let path = dir.join("config.json");
        fs::create_dir_all(&dir).expect("dir");
        let config = Config {
            schema_version: SCHEMA_VERSION + 1,
            ..Config::default()
        };
        fs::write(&path, serde_json::to_string(&config).expect("serializes")).expect("write");
        match load(&path) {
            Err(ConfigError::Schema { found, supported }) => {
                assert_eq!(found, SCHEMA_VERSION + 1);
                assert_eq!(supported, SCHEMA_VERSION);
            }
            other => panic!("expected a schema error, got {other:?}"),
        }
        let _ = fs::remove_dir_all(dir);
    }
}
