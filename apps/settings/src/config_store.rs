//! Where the window's settings live.
//!
//! One JSON document, the same one the daemon writes, in the per-user state
//! directory: `~/Library/Application Support/gokeys/config.json` on macOS. The
//! path honours `$GOKEYS_CONFIG` / `$GOKEYS_STATE_DIR` so a test and a second
//! profile never fight over the shipped file.

use std::io;
use std::path::{Path, PathBuf};

use gokeys_core::Config;

/// The config document the window reads on start and writes on every change.
pub fn path() -> PathBuf {
    gokeys_daemon::config_file::default_path()
}

/// A load result: the config, plus a line for the window when the file on disk
/// could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    /// The config the window starts from.
    pub config: Config,
    /// What happened to a file that could not be read, if anything.
    pub notice: Option<String>,
}

/// Read the config, tolerating a missing file and replacing a corrupt one.
///
/// A corrupt file is kept, not deleted: it is the only evidence of what the
/// person had, and the window says where it went.
pub fn load(path: &Path) -> Loaded {
    match gokeys_daemon::config_file::load_or_default(path) {
        Ok(config) => Loaded {
            config,
            notice: None,
        },
        Err(error) => {
            let aside = path.with_extension("json.corrupt");
            let moved = std::fs::rename(path, &aside).is_ok();
            Loaded {
                config: gokeys_daemon::config_file::new_install(),
                notice: Some(if moved {
                    format!(
                        "config.json không đọc được ({error}); đã giữ ở {} và dùng mặc định.",
                        aside.display()
                    )
                } else {
                    format!("config.json không đọc được ({error}); đang dùng mặc định.")
                }),
            }
        }
    }
}

/// Write the config atomically, creating the state directory on a first run.
pub fn save(path: &Path, config: &Config) -> io::Result<()> {
    gokeys_daemon::config_file::save(path, config)
}

/// The newest document on disk, for a save to build on.
///
/// Unlike [`load`] this has no side effects — it moves no file aside and writes
/// nothing — because it runs while the daemon may be writing the same file. A
/// missing file is the shipped defaults (a first run); a file that cannot be
/// decoded is an error, and the caller then saves on top of what the window
/// shows instead of guessing.
pub fn read(path: &Path) -> Result<Config, String> {
    gokeys_daemon::config_file::load_or_default(path).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::{Encoding, Method};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gokeys-settings-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn the_document_lives_in_the_state_directory() {
        let path = path();
        assert!(path.is_absolute(), "{path:?}");
        assert!(
            path.ends_with("config.json"),
            "the daemon reads the same file: {path:?}"
        );
    }

    /// The document a first run gets, which is what the daemon serves when
    /// there is no file (a new install has the toggle's sound on).
    fn platform_defaults() -> Config {
        gokeys_daemon::config_file::new_install()
    }

    #[test]
    fn a_first_run_reads_the_defaults_without_a_file() {
        let path = temp_dir("first").join("config.json");
        let loaded = load(&path);
        assert_eq!(loaded.config, platform_defaults());
        assert!(loaded.notice.is_none());
        assert!(!path.exists(), "reading must not create the file");
    }

    #[test]
    fn a_saved_config_survives_a_reload() {
        let path = temp_dir("round-trip").join("config.json");
        let config = Config {
            method: Method::Vni,
            encoding: Encoding::Tcvn3,
            spell_checking: false,
            ..Config::default()
        };
        save(&path, &config).expect("config is written");
        let loaded = load(&path);
        assert_eq!(loaded.config, config);
        assert!(loaded.notice.is_none());
    }

    #[test]
    fn a_corrupt_file_is_kept_aside_and_the_defaults_are_used() {
        let dir = temp_dir("corrupt");
        let path = dir.join("config.json");
        std::fs::write(&path, "{ not json").expect("write");

        let loaded = load(&path);
        assert_eq!(loaded.config, platform_defaults());
        assert!(
            loaded.notice.is_some(),
            "the window has to say what happened"
        );

        let aside = path.with_extension("json.corrupt");
        assert_eq!(
            std::fs::read_to_string(&aside).expect("the bad file is kept"),
            "{ not json"
        );
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A save builds on this: the newest document, with nothing moved aside,
    /// and the shipped defaults when there is no file yet.
    #[test]
    fn reading_the_newest_document_has_no_side_effects() {
        let dir = temp_dir("read");
        let path = dir.join("config.json");
        assert_eq!(read(&path).expect("a first run"), platform_defaults());

        let config = Config {
            encoding: Encoding::Unicode,
            ..Config::default()
        };
        save(&path, &config).expect("config is written");
        assert_eq!(read(&path).expect("the newest document"), config);

        // An unreadable document is an error, and the file stays where it is.
        std::fs::write(&path, "{ not json").expect("write");
        assert!(read(&path).is_err());
        assert!(path.exists(), "a save must not move the file aside");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
