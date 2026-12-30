//! First start, the way the two real processes do it.
//!
//! The daemon claims `daemon.lock` before it loads anything, and the settings
//! window binds `window.sock` as it starts; both create the state folder. The
//! move from the replaced app must not be a function of the folder then — it is
//! judged by `config.json` — or a person who ran either process once never gets
//! their settings moved (`#243` item 1).
//!
//! These tests take the real paths: they set `GOKEYS_STATE_DIR`, claim the real
//! lock through `server::acquire_lock`, and read through the same
//! `config_file` functions `main` and the window call.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use gokeys_core::{Config, Encoding, Language, Method, Platform};
use gokeys_daemon::problems::Document;

/// One test at a time: the state directory is process-wide environment.
static ENV: Mutex<()> = Mutex::new(());

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "gokeys-start-{name}-{}-{stamp}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    Scratch(dir)
}

/// The person's old app: settings in a language and charset that are not the
/// defaults, so "the moved document was read" cannot be a coincidence.
fn an_old_app(root: &Path) -> Config {
    let config = Config {
        encoding: Encoding::Tcvn3,
        ..Config::legacy_defaults(Platform::MacOs)
    };
    assert_ne!(
        config.encoding,
        Config::legacy_defaults(Platform::MacOs).encoding,
        "the fixture must differ from the defaults"
    );
    let old = root.join("viekeys");
    std::fs::create_dir_all(&old).expect("old folder");
    std::fs::write(
        old.join("config.json"),
        serde_json::to_string_pretty(&config).expect("serializes"),
    )
    .expect("old config");
    std::fs::write(old.join("apps.json"), "{}").expect("old apps");
    std::fs::write(old.join("macros.json"), "[]").expect("old macros");
    config
}

fn use_state_dir(root: &Path) -> PathBuf {
    let state = root.join("gokeys");
    std::env::set_var("GOKEYS_STATE_DIR", &state);
    state
}

#[test]
fn a_start_that_takes_the_lock_first_still_moves_the_settings() {
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("lock-first");
    let old = an_old_app(&root.0);
    let state = use_state_dir(&root.0);

    // Exactly the order `main` uses: the lock is claimed first, and claiming it
    // creates the state folder before any document is read.
    let lock = gokeys_daemon::server::acquire_lock(&gokeys_daemon::server::lock_path())
        .expect("lock file")
        .expect("this process is the first holder");
    assert!(state.is_dir(), "the lock created the folder");
    assert!(
        !state.join("config.json").exists(),
        "the lock writes no settings"
    );

    let path = gokeys_daemon::config_file::default_path();
    let (config, note) =
        gokeys_daemon::config_file::load_or_default_noted::<Config>(&path, Document::Settings);
    std::env::remove_var("GOKEYS_STATE_DIR");
    drop(lock);

    assert!(note.is_none(), "a first run is not a problem: {note:?}");
    assert_eq!(
        config.encoding, old.encoding,
        "start-up reads the moved settings, not the platform defaults"
    );
    for name in ["config.json", "apps.json", "macros.json"] {
        assert!(state.join(name).is_file(), "{name} was moved");
    }
    assert!(
        root.0.join("viekeys").join("config.json").is_file(),
        "the old folder is left as it is"
    );
}

#[test]
fn a_window_that_started_first_does_not_block_the_move() {
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("window-first");
    let old = an_old_app(&root.0);
    let state = use_state_dir(&root.0);

    // The window is the bundle's main executable: it binds its socket first and
    // only then reads the config document.
    std::fs::create_dir_all(&state).expect("window made the folder");
    std::fs::write(state.join("window.sock"), b"").expect("window socket");

    let path = gokeys_daemon::config_file::default_path();
    let config = gokeys_daemon::config_file::load_or_default(&path).expect("loads");
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        config.encoding, old.encoding,
        "the window shows the moved settings, not defaults"
    );
    assert!(
        state.join("window.sock").is_file(),
        "the window's own file is left alone"
    );
    assert!(state.join("apps.json").is_file(), "the rest is moved too");
}

#[test]
fn the_old_settings_are_read_when_the_copy_cannot_be_made() {
    use std::os::unix::fs::PermissionsExt;

    // The heart of the rule: ours if it exists, else the old app's if it reads
    // and parses. A copy that cannot be made (a full or unwritable disk) must
    // not leave the daemon typing with the defaults instead of the person's
    // settings (`#271` 3).
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("copy-impossible");
    let old = an_old_app(&root.0);
    let state = use_state_dir(&root.0);

    // Start-up as `main` runs it: claim the lock, then read.
    let lock = gokeys_daemon::server::acquire_lock(&gokeys_daemon::server::lock_path())
        .expect("lock file")
        .expect("first holder");
    std::fs::set_permissions(&state, PermissionsExt::from_mode(0o500)).expect("chmod");
    if std::fs::write(state.join("probe"), b"x").is_ok() {
        // A privileged runner ignores the mode: the rule cannot be shown.
        return;
    }
    let path = gokeys_daemon::config_file::default_path();
    let (config, note) =
        gokeys_daemon::config_file::load_or_default_noted::<Config>(&path, Document::Settings);
    std::fs::set_permissions(&state, PermissionsExt::from_mode(0o755)).expect("chmod back");
    assert_eq!(config.encoding, old.encoding, "the old settings are in use");
    assert!(note.is_none(), "there is nothing to report: {note:?}");

    // One setting changes: the save lands on the old values, not on defaults.
    let changed = Config {
        method: Method::Vni,
        ..config
    };
    gokeys_daemon::config_file::save(&path, &changed).expect("the change is saved");
    let saved = gokeys_daemon::config_file::load(&path).expect("read back");
    drop(lock);
    std::env::remove_var("GOKEYS_STATE_DIR");
    assert_eq!(saved.encoding, old.encoding, "the old charset is kept");
    assert_eq!(saved.method, Method::Vni, "the change is saved");
    assert_eq!(
        std::fs::read_to_string(root.0.join("viekeys/config.json")).unwrap(),
        serde_json::to_string_pretty(&old).unwrap(),
        "the old folder is left as it was"
    );
}

#[test]
fn a_damaged_old_config_is_reported_and_a_change_is_still_saved() {
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("damaged-old");
    let old_dir = root.0.join("viekeys");
    std::fs::create_dir_all(&old_dir).expect("old folder");
    std::fs::write(old_dir.join("config.json"), "{\"encoding\":").expect("old config");
    std::fs::write(old_dir.join("apps.json"), "{}").expect("old apps");
    let state = use_state_dir(&root.0);
    let path = gokeys_daemon::config_file::default_path();

    let (config, note) =
        gokeys_daemon::config_file::load_or_default_noted::<Config>(&path, Document::Settings);
    let changed = Config {
        method: Method::Vni,
        ..config.clone()
    };
    gokeys_daemon::config_file::save(&path, &changed).expect("the change is saved");
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        config,
        Config::legacy_defaults(gokeys_daemon::config_file::platform()),
        "the damaged file is not used"
    );
    assert_eq!(
        note.as_deref(),
        Some(gokeys_daemon::problems::old_document(
            Document::Settings,
            true
        )),
        "one sentence says the old copy stays"
    );
    assert!(
        state.join("apps.json").is_file(),
        "the usable document is still taken over"
    );
    assert_eq!(
        gokeys_daemon::config_file::load(&path)
            .expect("read back")
            .method,
        Method::Vni
    );
    assert_eq!(
        std::fs::read_to_string(old_dir.join("config.json")).unwrap(),
        "{\"encoding\":",
        "the damaged old file is untouched"
    );
}

#[test]
fn an_unreadable_old_config_is_reported_and_a_change_is_still_saved() {
    use std::os::unix::fs::PermissionsExt;

    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("unreadable-old");
    let old_dir = root.0.join("viekeys");
    std::fs::create_dir_all(&old_dir).expect("old folder");
    std::fs::write(old_dir.join("config.json"), "{}").expect("old config");
    std::fs::write(old_dir.join("apps.json"), "{}").expect("old apps");
    let unreadable = old_dir.join("config.json");
    std::fs::set_permissions(&unreadable, PermissionsExt::from_mode(0o000)).expect("chmod");
    if std::fs::File::open(&unreadable).is_ok() {
        // A privileged runner ignores the mode: the rule cannot be shown.
        return;
    }
    let state = use_state_dir(&root.0);
    let path = gokeys_daemon::config_file::default_path();

    let (config, note) =
        gokeys_daemon::config_file::load_or_default_noted::<Config>(&path, Document::Settings);
    let changed = Config {
        method: Method::Vni,
        ..config.clone()
    };
    gokeys_daemon::config_file::save(&path, &changed).expect("the change is saved");
    std::fs::set_permissions(&unreadable, PermissionsExt::from_mode(0o644)).expect("chmod back");
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        config,
        Config::legacy_defaults(gokeys_daemon::config_file::platform())
    );
    assert_eq!(
        note.as_deref(),
        Some(gokeys_daemon::problems::old_document(
            Document::Settings,
            false
        ))
    );
    assert_eq!(
        gokeys_daemon::config_file::load(&path)
            .expect("read back")
            .method,
        Method::Vni
    );
    assert_eq!(std::fs::read_to_string(&unreadable).unwrap(), "{}");
    assert!(!state.join("config.json.lost").exists(), "no marker files");
}

#[test]
fn a_folder_that_cannot_be_searched_is_reported_and_a_change_is_still_saved() {
    use std::os::unix::fs::PermissionsExt;

    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("unsearchable-old");
    let old_dir = root.0.join("viekeys");
    std::fs::create_dir_all(&old_dir).expect("old folder");
    std::fs::write(old_dir.join("config.json"), "{}").expect("old config");
    std::fs::set_permissions(&old_dir, PermissionsExt::from_mode(0o000)).expect("chmod");
    if std::fs::metadata(old_dir.join("config.json")).is_ok() {
        // A privileged runner ignores the mode: the rule cannot be shown.
        return;
    }
    let state = use_state_dir(&root.0);
    let path = gokeys_daemon::config_file::default_path();

    let (config, note) =
        gokeys_daemon::config_file::load_or_default_noted::<Config>(&path, Document::Settings);
    let changed = Config {
        method: Method::Vni,
        ..config.clone()
    };
    gokeys_daemon::config_file::save(&path, &changed).expect("the change is saved");
    std::fs::set_permissions(&old_dir, PermissionsExt::from_mode(0o755)).expect("chmod back");
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        config,
        Config::legacy_defaults(gokeys_daemon::config_file::platform())
    );
    assert_eq!(
        note.as_deref(),
        Some(gokeys_daemon::problems::old_document(
            Document::Settings,
            false
        ))
    );
    assert!(path.exists(), "the change was saved to our own document");
    assert_eq!(
        std::fs::read_to_string(old_dir.join("config.json")).unwrap(),
        "{}",
        "the old folder is untouched"
    );
    assert!(!state.join("apps.json").exists(), "nothing was invented");
}

#[test]
fn the_old_app_table_is_read_when_ours_was_never_written() {
    use gokeys_core::AppId;
    use gokeys_daemon::apps::{AppEntry, AppTable};

    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("old-apps");
    let old_dir = root.0.join("viekeys");
    std::fs::create_dir_all(&old_dir).expect("old folder");
    std::fs::write(
        old_dir.join("config.json"),
        serde_json::to_string_pretty(&Config {
            encoding: Encoding::Tcvn3,
            ..Config::legacy_defaults(Platform::MacOs)
        })
        .expect("config"),
    )
    .expect("old config");
    let mut table = AppTable::new();
    table.set(
        &AppId::new("com.example.editor"),
        AppEntry {
            language: Some(Language::English),
            ..AppEntry::default()
        },
    );
    std::fs::write(
        old_dir.join("apps.json"),
        serde_json::to_string(&table).expect("table"),
    )
    .expect("old apps");
    let state = use_state_dir(&root.0);

    // The daemon reads `apps.json` through the same rule as the settings.
    let host = gokeys_daemon::host::Host::load(&state);
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        host.apps()
            .get(&AppId::new("com.example.editor"))
            .and_then(|entry| entry.language),
        Some(Language::English),
        "the old per-app table is in use, not an empty one"
    );
}

#[test]
fn a_document_that_is_not_the_persons_settings_moves_nothing() {
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("other-path");
    an_old_app(&root.0);
    let state = use_state_dir(&root.0);

    // A caller with its own path (a test, GOKEYS_CONFIG, one document) must not
    // drag the old folder's contents into it.
    let other = state.join("elsewhere/config.json");
    let config = gokeys_daemon::config_file::load_or_default(&other).expect("loads");
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        config.encoding,
        Config::legacy_defaults(Platform::MacOs).encoding
    );
    assert!(!other.exists(), "a first run writes no document");
    assert!(
        !other.parent().expect("parent").join("apps.json").exists(),
        "nothing followed the old folder into that path"
    );
}

#[test]
fn an_old_path_that_is_a_file_does_not_get_in_the_way() {
    // `#289` 2: `…/viekeys` exists but is not a folder (someone put a file
    // there). The lookups answer ENOTDIR, which must read as "nothing to use",
    // never as an error: the person can still save, and the file is untouched.
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("old-is-file");
    std::fs::write(root.0.join("viekeys"), b"not a folder").expect("the file");
    let state = use_state_dir(&root.0);
    let path = gokeys_daemon::config_file::default_path();

    let (config, note) =
        gokeys_daemon::config_file::load_or_default_noted::<Config>(&path, Document::Settings);
    let changed = Config {
        method: Method::Vni,
        ..config.clone()
    };
    gokeys_daemon::config_file::save(&path, &changed).expect("the change is saved");
    let host = gokeys_daemon::host::Host::load(&state);
    std::env::remove_var("GOKEYS_STATE_DIR");

    assert_eq!(
        config,
        Config::legacy_defaults(gokeys_daemon::config_file::platform())
    );
    assert_eq!(
        note.as_deref(),
        Some(gokeys_daemon::problems::old_document(
            Document::Settings,
            false
        )),
        "the person is told the old file was not used"
    );
    assert_eq!(
        gokeys_daemon::config_file::load(&path)
            .expect("read back")
            .method,
        Method::Vni
    );
    assert!(host.apps().is_empty(), "no table was invented");
    assert_eq!(
        std::fs::read(root.0.join("viekeys")).expect("still there"),
        b"not a folder",
        "the file is untouched"
    );
}

#[test]
fn an_unusable_old_table_is_named_in_the_problems() {
    // `#289` 3: when the old app's table is not used, the sentence is in the
    // status the window shows (`Status.problems` is `Host::notes`), not only in
    // the log.
    let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = scratch("old-table-note");
    let old_dir = root.0.join("viekeys");
    std::fs::create_dir_all(&old_dir).expect("old folder");
    std::fs::write(old_dir.join("apps.json"), "{ not json").expect("old apps");
    std::fs::write(old_dir.join("macros.json"), "{ not a list").expect("old macros");
    let state = use_state_dir(&root.0);

    let host = gokeys_daemon::host::Host::load(&state);
    std::env::remove_var("GOKEYS_STATE_DIR");

    let notes = host.notes();
    assert!(
        notes
            .iter()
            .any(|note| note == gokeys_daemon::problems::old_document(Document::Apps, true)),
        "the per-app table is named: {notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|note| note == gokeys_daemon::problems::old_document(Document::Macros, true)),
        "the macro table is named: {notes:?}"
    );
    assert!(
        host.apps().is_empty() && host.macros().is_empty(),
        "the unusable tables are not used"
    );
}
