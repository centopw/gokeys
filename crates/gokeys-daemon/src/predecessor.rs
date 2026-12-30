//! The app this one replaced: its settings, and its engine.
//!
//! Until 2026-12-30 this app was called VieKeys and kept `config.json`,
//! `apps.json` and `macros.json` under `…/viekeys`. The rename left those three
//! documents under a stranger's name: goKeys reads them where they are until it
//! has copied them ([`import`]), so the person's settings are in use from the
//! first start whether or not the copy can be made. While the old engine still
//! runs goKeys keeps its tap out of the way, because two engines on one
//! keyboard type every letter twice.
//!
//! The old folder is only ever read. It may still be the old app's while that
//! app is installed and running.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// The documents a person owns: settings, per-app memory, shortcuts.
///
/// Everything else in that folder belongs to a running process (`daemon.sock`,
/// `daemon.lock`, `window.sock`) or to one signed build (`grant-fingerprint`).
pub const DOCUMENTS: [&str; 3] = ["config.json", "apps.json", "macros.json"];

/// The old engine's lock, beside its socket (`crate::server::lock_path`).
pub const ENGINE_LOCK: &str = "daemon.lock";

/// The folder the old app kept its documents in, beside our own state directory.
pub const OLD_DIRECTORY: &str = "viekeys";

/// The file the old engine holds while it runs.
pub fn engine_lock() -> PathBuf {
    state_dir().join(ENGINE_LOCK)
}

/// What a first start found in the old app's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Copied {
    /// The documents that were written, in [`DOCUMENTS`] order.
    pub names: Vec<&'static str>,
    /// The documents that could not be used, in the order they were tried:
    /// unreadable, or not valid for this build. Their old copies stay where
    /// they are.
    pub lost: Vec<&'static str>,
}

impl Copied {
    /// True when there was nothing to copy after all (every document lost a
    /// race with a fresh goKeys file, for instance).
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// Take over the old app's documents, once, never over a goKeys file.
///
/// This is a convenience, not a step anything waits for: a reader that does not
/// find our document reads the old folder's file instead
/// ([`crate::config_file`]), so the person's real settings are in use from the
/// first start even while nothing can be copied. What the copy buys is that the
/// old folder can be deleted later without losing anything.
///
/// "First run" is judged by the document, not by the folder: `config.json` is
/// the person's settings, and a folder without it is not. That distinction is
/// the rule, because two things create the folder before anything reads a
/// setting — the daemon's `daemon.lock` (claimed first, before the config is
/// loaded) and the settings window's `window.sock` (it is the bundle's main
/// executable) — and judging by the folder skipped the move for everyone.
///
/// `None` means there was nothing to do: `config.json` already exists (the
/// person has used this app, so its documents are the newer truth), the old
/// folder does not exist, or it holds none of [`DOCUMENTS`]. Each document is
/// created with `create_new` semantics ([`copy_new`]), so a file that appears
/// between the check and the copy is left alone.
///
/// Only a document this build can use is copied ([`take_document`]): one that
/// cannot be read, or does not parse, stays where it is and is named in
/// [`Copied::lost`] — it never holds up the copy of the others, and the readers
/// say what they used instead. `config.json` is copied **last**, once the other
/// documents have had their turn, because its presence is what makes the next
/// start skip this step.
///
/// The permission fingerprint is not copied on purpose: a grant belongs to one
/// signed build, and the old build's fingerprint would only make the new app
/// claim a grant it does not have.
pub fn import(state_dir: &Path, old_dir: &Path) -> Option<Copied> {
    if state_dir.join("config.json").exists() || !old_dir.is_dir() {
        return None;
    }
    // A document that cannot even be asked about is not absent: the copy below
    // reports the real error instead of a first run.
    let present: Vec<&'static str> = DOCUMENTS
        .iter()
        .copied()
        .filter(|name| presence(&old_dir.join(name)) != Presence::Missing)
        .collect();
    if present.is_empty() {
        return None;
    }
    let created = !state_dir.exists();
    if fs::create_dir_all(state_dir).is_err() {
        return None;
    }
    let mut copied = Copied::default();
    // Everything except the marker first, in `DOCUMENTS` order.
    for name in present
        .iter()
        .copied()
        .filter(|name| *name != "config.json")
    {
        take_document(name, old_dir, state_dir, &mut copied);
    }
    if present.contains(&"config.json") {
        take_document("config.json", old_dir, state_dir, &mut copied);
    }
    // Keep the order the public field promises, whatever order the copy took.
    copied
        .names
        .sort_by_key(|name| DOCUMENTS.iter().position(|known| known == name));
    if copied.is_empty() && created {
        // Nothing was written into a folder this call made: leave it as it was,
        // so the next start tries again instead of finding an empty folder.
        let _ = fs::remove_dir(state_dir);
    }
    Some(copied)
}

/// Copy one old document into our folder, when this build can use it as it is.
///
/// "Can use it" is the readers' own test ([`parses`]): a copy of anything else
/// would only be replaced by the defaults later, and the old file is better left
/// where the person can find it. Nothing here can fail a start: every problem
/// ends in [`Copied::lost`] and one line in the log.
fn take_document(name: &'static str, old_dir: &Path, state_dir: &Path, copied: &mut Copied) {
    let from = old_dir.join(name);
    let text = match fs::read_to_string(&from) {
        Ok(text) => text,
        Err(error) => {
            lost(name, &format!("it could not be read: {error}"), copied);
            return;
        }
    };
    if !parses(name, &text) {
        lost(name, "it is not valid for this build", copied);
        return;
    }
    match fs::File::open(&from) {
        Ok(source) => match copy_new(source, &state_dir.join(name)) {
            Ok(()) => copied.names.push(name),
            // Another start (the daemon and the window can race) has it.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            // Our own folder could not take it: the reader falls back to the
            // old file, so nothing is lost but the copy.
            Err(error) => lost(name, &format!("it could not be copied: {error}"), copied),
        },
        Err(error) => lost(
            name,
            &format!("it could not be read again: {error}"),
            copied,
        ),
    }
}

/// Name a document that stays in the old folder, once, in the log.
fn lost(name: &'static str, why: &str, copied: &mut Copied) {
    crate::problems::log(format_args!("{name} stays in the old app's folder: {why}"));
    copied.lost.push(name);
}

/// Whether a document's text is one this build can use.
///
/// The same test the readers apply: valid JSON for the document's type, and, for
/// the settings, not a newer schema than this build speaks.
fn parses(name: &str, text: &str) -> bool {
    match name {
        "config.json" => serde_json::from_str::<gokeys_core::Config>(text)
            .is_ok_and(|config| config.schema_version <= gokeys_core::SCHEMA_VERSION),
        "apps.json" => serde_json::from_str::<crate::apps::AppTable>(text).is_ok(),
        "macros.json" => serde_json::from_str::<gokeys_core::MacroTable>(text).is_ok(),
        _ => false,
    }
}

/// Whether goKeys already has settings to keep: ours, or the old app's while it
/// can still be read.
///
/// The OpenKey import is a first-run step, and it must not put OpenKey's
/// settings over either of these.
pub fn settings_exist(state_dir: &Path) -> bool {
    state_dir.join("config.json").is_file()
        || crate::config_file::read_old::<gokeys_core::Config>(
            &old_state_dir_for(state_dir).join("config.json"),
        )
        .is_ok()
}

/// What one document of the old folder is: there, absent, or unknown.
///
/// `is_file` answers "absent" for a permission error too, and then a first run
/// looks exactly like an old folder that simply has nothing to copy.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// There, and a file.
    File,
    /// Not there, or not a file.
    Missing,
    /// Could not be asked: the old folder cannot be searched.
    Unknown,
}

fn presence(path: &Path) -> Presence {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Presence::File,
        Ok(_) => Presence::Missing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Presence::Missing,
        Err(_) => Presence::Unknown,
    }
}

/// The old folder beside a given state directory, e.g. `…/viekeys` next to
/// `…/gokeys`.
fn old_state_dir_for(state_dir: &Path) -> PathBuf {
    state_dir.with_file_name(OLD_DIRECTORY)
}

/// Where the old app kept everything, beside our own state directory.
pub fn state_dir() -> PathBuf {
    crate::config_file::predecessor_state_dir()
}

/// Copies in flight, so two starts never write the same temporary name.
static TEMPORARY: AtomicU32 = AtomicU32::new(0);

/// Copy the opened old document to `to`, never over an existing `to`.
///
/// The copy is written under a unique temporary name in the target folder and
/// then hard-linked to `to`; `link(2)` fails when `to` exists and either
/// publishes the whole file or nothing, so a reader — the window can load the
/// config while the daemon is copying it — never sees a half-written document.
/// The temporary name is always removed, on every path.
fn copy_new(source: fs::File, to: &Path) -> io::Result<()> {
    copy_new_from(source, to, TEMPORARY.fetch_add(1, Ordering::Relaxed))
}

/// [`copy_new`] starting at a chosen temporary number, so a test can plant the
/// leftover a reused pid leaves behind (`#271` 6).
fn copy_new_from(mut source: fs::File, to: &Path, first: u32) -> io::Result<()> {
    let dir = to.parent().unwrap_or_else(|| Path::new("."));
    let name = to
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a copy needs a file name"))?;
    let (temporary, mut target) = {
        let mut n = 0u32;
        loop {
            let temporary = dir.join(format!(
                ".{}.import-{}-{}",
                name.to_string_lossy(),
                std::process::id(),
                first.wrapping_add(n)
            ));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
            {
                Ok(target) => break (temporary, target),
                // A leftover temporary of this very pid: the next number, not
                // "the document is already there" (`#271` 6).
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => n += 1,
                Err(error) => return Err(error),
            }
        }
    };
    let result = source
        .metadata()
        .and_then(|meta| {
            target.set_permissions(meta.permissions())?;
            io::copy(&mut source, &mut target).map(|_| ())
        })
        .and_then(|()| fs::hard_link(&temporary, to));
    drop(target);
    let _ = fs::remove_file(&temporary);
    result
}

/// Whether the old engine is running now.
///
/// The old daemon holds an exclusive `flock` on its `daemon.lock` for its whole
/// life and the kernel drops it on any exit, so the lock is the fact, exactly as
/// it is for this daemon (`crate::server::acquire_lock`).
pub fn engine_running(lock: &Path) -> bool {
    #[cfg(unix)]
    {
        crate::server::lock_held(lock)
    }
    #[cfg(not(unix))]
    {
        let _ = lock;
        false
    }
}

/// Ask the engine of the replaced app to quit.
///
/// The engine writes its pid into the lock file it holds, and the old app
/// already handles `SIGTERM`, so the request is polite. The pid is checked
/// against the process's own command line first: a stale number in the file
/// must never be the reason an unrelated process is killed.
///
/// Returns whether a process was asked. Whether it went is not this call's
/// business: the lock is the fact, and the capture loop resumes when it is
/// released.
pub fn quit_engine() -> bool {
    quit_engine_at(&engine_lock())
}

/// [`quit_engine`] over a named lock, so a test never reaches the real one.
fn quit_engine_at(lock: &Path) -> bool {
    if !engine_running(lock) {
        return false;
    }
    let Some(pid) = crate::server::holder_pid(lock) else {
        return false;
    };
    if !looks_like_old_engine(pid) {
        return false;
    }
    std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Whether `pid` is the old app's engine, by its command line.
///
/// `viekeysd` is the engine's binary name, in the bundle and in a dev build
/// alike; the bundle path covers a renamed copy of it.
fn looks_like_old_engine(pid: u32) -> bool {
    let Ok(output) = std::process::Command::new("ps")
        .args(["-o", "command=", "-p", &pid.to_string()])
        .output()
    else {
        return false;
    };
    let command = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
    command.contains("viekeysd") || command.contains("viekeys.app")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gokeys-predecessor-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write(path: &Path, text: &str) {
        fs::write(path, text).expect("write");
    }

    #[test]
    fn a_first_start_takes_over_the_persons_documents_and_nothing_else() {
        let root = temp("copy");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("config.json"), "{\"old\":1}");
        write(&old.join("apps.json"), "{}");
        write(
            &old.join("macros.json"),
            "[{\"key\":\"a\",\"value\":\"b\"}]",
        );
        // Not the person's: a running process's files and one build's grant.
        write(&old.join("grant-fingerprint"), "gone");
        write(&old.join("daemon.lock"), "123\n");

        let copied = import(&new, &old).expect("documents to take over");
        assert_eq!(copied.names, DOCUMENTS.to_vec());
        assert_eq!(
            fs::read_to_string(new.join("config.json")).unwrap(),
            "{\"old\":1}"
        );
        for name in DOCUMENTS {
            assert!(new.join(name).is_file(), "{name} was copied");
            assert_eq!(
                fs::read_to_string(old.join(name)).unwrap(),
                fs::read_to_string(new.join(name)).unwrap(),
                "{name} is byte for byte the old document"
            );
        }
        assert!(
            !new.join("grant-fingerprint").exists(),
            "a grant belongs to one signed build"
        );
        assert!(!new.join("daemon.lock").exists());
        assert!(
            old.join("grant-fingerprint").is_file(),
            "the old folder stays as it is"
        );
    }

    #[test]
    fn an_existing_gokeys_folder_is_never_touched() {
        let root = temp("existing");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        write(&old.join("config.json"), "{\"old\":1}");
        write(&new.join("config.json"), "{\"mine\":1}");

        assert_eq!(import(&new, &old), None, "first start only");
        assert_eq!(
            fs::read_to_string(new.join("config.json")).unwrap(),
            "{\"mine\":1}"
        );
        assert!(
            !new.join("apps.json").exists(),
            "not even a missing document is added later"
        );
    }

    #[test]
    fn each_document_is_created_not_overwritten() {
        let root = temp("no-overwrite");
        let from = root.join("from.json");
        let to = root.join("to.json");
        write(&from, "new");
        write(&to, "mine");
        let source = fs::File::open(&from).expect("source");
        assert!(copy_new(source, &to).is_err());
        assert_eq!(fs::read_to_string(&to).unwrap(), "mine");
        assert_eq!(fs::read_to_string(&from).unwrap(), "new");
    }

    #[test]
    fn no_old_folder_and_no_documents_are_not_a_first_start() {
        let root = temp("nothing");
        let new = root.join("gokeys");
        assert_eq!(import(&new, &root.join("missing")), None);
        assert!(!new.exists(), "nothing to take over, no folder invented");

        let old = root.join("viekeys");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("grant-fingerprint"), "gone");
        assert_eq!(import(&new, &old), None);
    }

    #[test]
    fn an_unwritable_state_folder_copies_nothing_and_blocks_nothing() {
        use std::os::unix::fs::PermissionsExt;

        // A state folder that cannot take the copies (a full or unwritable
        // disk): best effort means nothing is copied and nothing waits. The
        // readers use the old files until a copy can be made.
        let root = temp("unwritable");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        write(&old.join("config.json"), "{}");
        write(&old.join("apps.json"), "{}");
        write(&old.join("macros.json"), "[]");
        fs::set_permissions(&new, PermissionsExt::from_mode(0o500)).unwrap();
        if fs::write(new.join("probe"), b"x").is_ok() {
            // A privileged runner ignores the mode: the rule cannot be shown.
            let _ = fs::remove_dir_all(root);
            return;
        }

        let first = import(&new, &old).expect("there was something to take over");
        assert!(first.names.is_empty(), "nothing could be written");
        assert_eq!(first.lost, vec!["apps.json", "macros.json", "config.json"]);
        assert!(!new.join("config.json").exists());

        // The repair lets the next start copy everything, config.json last.
        fs::set_permissions(&new, PermissionsExt::from_mode(0o755)).unwrap();
        let second = import(&new, &old).expect("a second attempt");
        assert_eq!(
            second.names,
            vec!["config.json", "apps.json", "macros.json"]
        );
        for name in DOCUMENTS {
            assert!(new.join(name).is_file(), "{name} was taken over");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn two_starts_at_once_leave_three_complete_files_and_no_temporary() {
        let root = temp("at-once");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        let bodies = [
            (
                "config.json",
                serde_json::to_string(&gokeys_core::Config::default()).expect("config"),
            ),
            ("apps.json", "{\"com.example.editor\":{}}".to_owned()),
            ("macros.json", "[]".to_owned()),
        ];
        for (name, body) in &bodies {
            write(&old.join(name), body);
        }

        let starts: Vec<_> = (0..2)
            .map(|_| {
                let new = new.clone();
                let old = old.clone();
                std::thread::spawn(move || import(&new, &old))
            })
            .collect();
        for start in starts {
            start.join().expect("the start did not panic");
        }

        // Whatever interleaving happened, every document is whole and is the
        // old folder's bytes: `link(2)` publishes a finished file or nothing.
        for (name, body) in &bodies {
            assert_eq!(
                fs::read_to_string(new.join(name)).unwrap(),
                *body,
                "{name} is complete"
            );
            serde_json::from_str::<serde_json::Value>(&fs::read_to_string(new.join(name)).unwrap())
                .expect("a complete document is valid JSON");
        }
        for entry in fs::read_dir(&new).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(
                !name.contains(".import-"),
                "a temporary copy was left behind: {name}"
            );
        }
    }

    #[test]
    fn settings_exist_counts_our_file_and_a_readable_old_one() {
        // The OpenKey import is a first-run step: it must not put OpenKey's
        // settings over goKeys' own or over the old VieKeys settings that the
        // readers can still use.
        let root = temp("settings-exist");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        assert!(!settings_exist(&new), "a first run has neither");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("config.json"), "{}");
        assert!(settings_exist(&new), "the old settings count");
        write(&old.join("config.json"), "{ not json");
        assert!(!settings_exist(&new), "a damaged old file is not settings");
        fs::create_dir_all(&new).unwrap();
        write(&new.join("config.json"), "{}");
        assert!(settings_exist(&new), "our own settings count");
        assert_eq!(import(&new, &old), None, "ours are newer, nothing to do");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_old_engine_is_seen_by_its_lock() {
        let root = temp("engine");
        let lock = root.join(ENGINE_LOCK);
        assert!(
            !engine_running(&lock),
            "a lock file that does not exist is nobody"
        );

        let held = crate::server::acquire_lock(&lock)
            .expect("lock file")
            .expect("this process is the first holder");
        assert!(engine_running(&lock), "a held lock is a running engine");
        drop(held);
        // The kernel drops the lock with the last descriptor. A bounded retry
        // keeps this about the lock and not about close() being immediate: a
        // test binary that forked another test's child holds a copy until exec.
        let mut released = false;
        for _ in 0..50 {
            if !engine_running(&lock) {
                released = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(released, "released when its holder goes");
    }

    #[test]
    fn a_leftover_temporary_of_this_pid_does_not_block_the_copy() {
        // A copy killed at the wrong moment leaves `.to.json.import-<pid>-<n>`.
        // Pid reuse made the next copy take AlreadyExists from the TEMPORARY
        // name for "the document is already there" and skip the document
        // (`#271` 6).
        let root = temp("temp-leftover");
        let from = root.join("from.json");
        let to = root.join("to.json");
        write(&from, "new");
        let leftover = root.join(format!(".to.json.import-{}-0", std::process::id()));
        write(&leftover, "half");
        let source = fs::File::open(&from).expect("source");
        copy_new_from(source, &to, 0).expect("the next number is used");
        assert_eq!(fs::read_to_string(&to).unwrap(), "new");
        assert!(leftover.is_file(), "the old leftover is not ours to delete");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_damaged_old_config_is_left_alone_and_a_save_still_works() {
        // `#271` 1: a damaged old `config.json` is not copied, nothing waits,
        // and the person's settings are saved as on any other start.
        let root = temp("damaged-old");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("config.json"), "{\"encoding\":");
        write(&old.join("apps.json"), "{}");
        let copied = import(&new, &old).expect("there is something to take over");
        assert_eq!(copied.names, vec!["apps.json"], "only what can be used");
        assert_eq!(copied.lost, vec!["config.json"]);
        assert!(
            !new.join("config.json").exists(),
            "an unusable document is not copied"
        );

        let path = new.join("config.json");
        let changed = gokeys_core::Config {
            method: gokeys_core::Method::Vni,
            ..gokeys_core::Config::default()
        };
        crate::config_file::save(&path, &changed).expect("the person can save");
        assert_eq!(
            crate::config_file::load(&path).unwrap().method,
            gokeys_core::Method::Vni
        );
        assert_eq!(
            fs::read_to_string(old.join("config.json")).unwrap(),
            "{\"encoding\":",
            "the old file is left as it was"
        );
        assert!(
            !fs::read_dir(&new).unwrap().flatten().any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("config.json.bad-")),
            "the damaged file was never ours, so nothing was set aside"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_old_settings_are_left_alone_and_a_save_still_works() {
        // Mode 000 on the old `config.json`: the copy cannot be made and is not
        // waited for (`#271` 2). The old file is not touched, and a save goes
        // through as on any other start.
        use std::os::unix::fs::PermissionsExt;

        let root = temp("unreadable-old");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("config.json"), "{}");
        let unreadable = old.join("config.json");
        fs::set_permissions(&unreadable, PermissionsExt::from_mode(0o000)).expect("chmod");
        if fs::File::open(&unreadable).is_ok() {
            // A privileged runner ignores the mode: the rule cannot be shown.
            return;
        }

        let copied = import(&new, &old).expect("the old config is there");
        assert!(copied.names.is_empty(), "nothing could be copied");
        assert_eq!(copied.lost, vec!["config.json"]);
        assert!(!new.join("config.json").exists());
        crate::config_file::save(&new.join("config.json"), &gokeys_core::Config::default())
            .expect("the person can save");

        fs::set_permissions(&unreadable, PermissionsExt::from_mode(0o644)).expect("chmod back");
        assert_eq!(fs::read_to_string(&unreadable).unwrap(), "{}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreadable_table_does_not_hold_the_settings_back() {
        use std::os::unix::fs::PermissionsExt;

        let root = temp("unreadable-apps");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("config.json"), "{}");
        write(&old.join("apps.json"), "{}");
        let unreadable = old.join("apps.json");
        fs::set_permissions(&unreadable, PermissionsExt::from_mode(0o000)).expect("chmod");
        if fs::File::open(&unreadable).is_ok() {
            return;
        }

        let copied = import(&new, &old).expect("the old config is there");
        assert_eq!(copied.names, vec!["config.json"], "the settings arrive");
        assert_eq!(copied.lost, vec!["apps.json"]);
        assert!(!new.join("apps.json").exists(), "the old table does not");
        fs::set_permissions(&unreadable, PermissionsExt::from_mode(0o644)).expect("chmod back");
        assert_eq!(fs::read_to_string(&unreadable).unwrap(), "{}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_folder_that_cannot_be_searched_copies_nothing_and_blocks_nothing() {
        use std::os::unix::fs::PermissionsExt;

        // No search permission on the old folder: `is_file` answers "absent",
        // so a first run and an old folder with nothing in it look alike
        // (`#271` 5). Nothing is copied, nothing is touched, and a save works.
        let root = temp("unsearchable-old");
        let old = root.join("viekeys");
        let new = root.join("gokeys");
        fs::create_dir_all(&old).unwrap();
        write(&old.join("config.json"), "{}");
        fs::set_permissions(&old, PermissionsExt::from_mode(0o000)).expect("chmod");
        if fs::metadata(old.join("config.json")).is_ok() {
            return;
        }

        let copied = import(&new, &old).expect("the old settings are there");
        assert!(copied.names.is_empty(), "nothing could be read");
        assert_eq!(copied.lost, vec!["apps.json", "macros.json", "config.json"]);
        assert!(!new.join("config.json").exists());
        crate::config_file::save(&new.join("config.json"), &gokeys_core::Config::default())
            .expect("the person can save");
        fs::set_permissions(&old, PermissionsExt::from_mode(0o755)).expect("chmod back");
        assert_eq!(fs::read_to_string(old.join("config.json")).unwrap(), "{}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_quit_action_only_ever_asks_the_old_engine() {
        // Nothing holds a lock nobody ever made.
        let root = temp("quit-nothing");
        assert!(
            !quit_engine_at(&root.join(ENGINE_LOCK)),
            "nothing running, nothing to ask"
        );

        // This test process holds the lock, but its command line is not the old
        // engine's: the pid written in the file must not be trusted on its own,
        // or "Thoát VieKeys" could kill whatever reused the number.
        let root = temp("quit-stranger");
        let lock = crate::server::acquire_lock(&root.join(ENGINE_LOCK))
            .expect("lock file")
            .expect("first holder");
        assert!(engine_running(&root.join(ENGINE_LOCK)), "the lock is held");
        assert!(
            !quit_engine_at(&root.join(ENGINE_LOCK)),
            "a holder that is not viekeysd is never asked to quit"
        );
        drop(lock);
    }
}
