//! The daemon's own settings documents and host side effects.
//!
//! Four files live in the state directory, all written atomically through
//! [`config_file::write_json`]:
//!
//! * `config.json` — the settings document (the daemon is its single writer);
//! * `macros.json` — the macro table the engine expands (`docs/05` §5);
//! * `apps.json` — language and charset per application (`docs/05` §6);
//! * `learned.json` — what typing taught, when the person asked for that.
//!
//! Nothing here runs on the tap thread. The processor carries a copy of the app
//! table (so the first key after a switch is in the right mode) and queues a
//! [`HostEvent`](crate::processor::HostEvent); the run loop drains it and this
//! module does the file I/O.

use std::io;
use std::path::{Path, PathBuf};

use gokeys_core::{AppId, Config, Encoding, Language, MacroTable};
use gokeys_smart::Learned;

use crate::apps::{self, AppAction, AppEntry, AppTable, UseOptions};
use crate::config_file;

/// What a newly entered application wants applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnteredApp {
    /// Every key passes through in this app.
    pub excluded: bool,
    /// Language to switch to.
    pub language: Option<Language>,
    /// Charset to switch to.
    pub encoding: Option<Encoding>,
    /// The app had no entry and one was recorded at its current state.
    pub recorded: bool,
}

/// Apply the difference between `base` and `next` to `disk`, the table as it is
/// now.
///
/// A key this host never knew is the other writer's and stays; a key that was
/// dropped from the memory is dropped from the file; only a changed entry is
/// overwritten.
fn merge_apps(disk: &mut AppTable, base: &AppTable, next: &AppTable) {
    for (app, entry) in next.iter() {
        let app = AppId::new(app);
        if base.get(&app) != Some(&entry) {
            disk.set(&app, entry);
        }
    }
    for (app, _) in base.iter() {
        let app = AppId::new(app);
        if next.get(&app).is_none() {
            disk.remove(&app);
        }
    }
}

/// [`merge_apps`] for the macro table, keyed by the trigger word.
fn merge_macros(disk: &mut MacroTable, base: &MacroTable, next: &MacroTable) {
    for entry in next.entries() {
        if base.get(&entry.key) != Some(entry) {
            disk.insert(entry.clone());
        }
    }
    for entry in base.entries() {
        if next.get(&entry.key).is_none() {
            disk.remove(&entry.key);
        }
    }
}

/// The host's documents and the app the user is typing into.
pub struct Host {
    dir: PathBuf,
    macros: MacroTable,
    apps: AppTable,
    /// `macros.json` and `apps.json` as this host last read or wrote them.
    ///
    /// A write carries only what changed since, so a table another writer put
    /// on disk after this host started — the old app's, imported by the window —
    /// is not replaced whole by a daemon that never saw it (`#289` 1).
    macros_on_disk: MacroTable,
    apps_on_disk: AppTable,
    notes: Vec<String>,
    /// Moments worth knowing about that are not faults (an import ran, the
    /// login item was registered). Kept apart from [`Host::notes`] so the menu
    /// does not dress a success up as a warning.
    notices: Vec<String>,
    current_app: Option<AppId>,
    /// False for a host built in memory: nothing is read from disk, nothing is
    /// written. A unit test must never touch the user's real settings.
    persist: bool,
    /// `learned.json` is there and could not be read or set aside.
    learned_unreadable: bool,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host")
            .field("dir", &self.dir)
            .field("macros", &self.macros.len())
            .field("apps", &self.apps.len())
            .field("notes", &self.notes)
            .field("current_app", &self.current_app)
            .finish_non_exhaustive()
    }
}

impl Host {
    /// Load `macros.json` and `apps.json` from `dir`.
    ///
    /// A damaged file is kept as `<name>.bad-<stamp>` and reported in
    /// [`Host::notes`]; it never stops typing and is never overwritten silently.
    pub fn load(dir: &Path) -> Self {
        let (macros, macro_note) = config_file::load_or_default_noted::<MacroTable>(
            &dir.join("macros.json"),
            crate::problems::Document::Macros,
        );
        let (mut apps, app_note) = config_file::load_or_default_noted::<AppTable>(
            &dir.join("apps.json"),
            crate::problems::Document::Apps,
        );
        // An older build remembered goKeys' own window like an application
        // (`OpenKey.mm:157` never did): that entry is dropped, and the file
        // rewritten, so switching to our window cannot set the mode. The table
        // as the file has it is the base, or the drop would look like no change.
        let on_disk = apps.clone();
        let dropped = apps.drop_own_app() && app_note.is_none();
        let mut notes = Vec::new();
        if let Some(note) = macro_note {
            notes.push(note);
        }
        if let Some(note) = app_note {
            notes.push(note);
        }
        let mut host = Self {
            dir: dir.to_path_buf(),
            macros_on_disk: macros.clone(),
            apps_on_disk: on_disk,
            macros,
            apps,
            notes,
            notices: Vec::new(),
            current_app: None,
            persist: true,
            learned_unreadable: false,
        };
        if dropped {
            let table = host.apps.clone();
            let _ = host.commit_apps(table);
        }
        host
    }

    /// An empty host that reads and writes nothing.
    ///
    /// What a daemon built in a test starts with: `with_host_dir` is what reads
    /// the real documents, so a test run can never quarantine or rewrite the
    /// user's own files.
    pub fn in_memory() -> Self {
        Self {
            dir: PathBuf::new(),
            macros_on_disk: MacroTable::new(),
            apps_on_disk: AppTable::new(),
            macros: MacroTable::new(),
            apps: AppTable::new(),
            notes: Vec::new(),
            notices: Vec::new(),
            current_app: None,
            persist: false,
            learned_unreadable: false,
        }
    }

    /// A host with the given documents, for tests.
    pub fn with_documents(dir: &Path, macros: MacroTable, apps: AppTable) -> Self {
        Self {
            dir: dir.to_path_buf(),
            macros_on_disk: macros.clone(),
            apps_on_disk: apps.clone(),
            macros,
            apps,
            notes: Vec::new(),
            notices: Vec::new(),
            current_app: None,
            persist: true,
            learned_unreadable: false,
        }
    }

    /// The state directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The macro table.
    pub fn macros(&self) -> &MacroTable {
        &self.macros
    }

    /// Replace the app table in memory and on disk, keeping everything else.
    ///
    /// `Host::load` is for starting up: it resets the current app, the notes and
    /// the notices. Re-reading one document through it dropped the foreground
    /// app and every problem line (`verifier #92` item 4).
    pub fn replace_apps(&mut self, table: AppTable) -> io::Result<()> {
        if table.names_own_app() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                apps::OWN_APP_REFUSAL,
            ));
        }
        // Write first, then adopt: a rejected table must not stay in memory where
        // the next save would write it anyway (`verifier #95` item 4).
        self.commit_apps(table)
    }

    /// The per-app table.
    pub fn apps(&self) -> &AppTable {
        &self.apps
    }

    fn learned_path(&self) -> PathBuf {
        self.dir.join("learned.json")
    }

    /// Read `learned.json`. Without one, or with a damaged or a newer one, nothing is
    /// learned yet; such a file is set aside like any other document.
    pub fn load_learned(&mut self) -> Learned {
        if !self.persist {
            return Learned::default();
        }
        let path = self.learned_path();
        let (learned, note) =
            config_file::load_or_default_noted(&path, crate::problems::Document::Learned);
        if let Some(note) = note {
            self.learned_unreadable = path.exists();
            self.note(note);
        }
        learned
    }

    /// Write `learned.json`, readable by this account only. A file that could be
    /// neither read nor set aside is left as it is.
    pub fn save_learned(&self, learned: &Learned) -> io::Result<()> {
        if !self.persist || self.learned_unreadable {
            return Ok(());
        }
        config_file::write_private_json(&self.learned_path(), learned)
    }

    /// The files with learned words that could not be read: the copies set aside, and
    /// `learned.json` itself when it could not be moved.
    pub fn unreadable_learned(&self) -> io::Result<Vec<PathBuf>> {
        if !self.persist {
            return Ok(Vec::new());
        }
        let entries = match std::fs::read_dir(&self.dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("learned.json.bad-")
                || (self.learned_unreadable && name == "learned.json")
            {
                files.push(entry.path());
            }
        }
        Ok(files)
    }

    /// Delete `learned.json` and every copy of it that was set aside.
    pub fn delete_learned(&mut self) -> io::Result<()> {
        if !self.persist {
            return Ok(());
        }
        let path = self.learned_path();
        for file in [path.with_extension("json.tmp"), path] {
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        self.learned_unreadable = false;
        self.delete_unreadable_learned()
    }

    /// Delete what could not be read: nobody can say which words are in it.
    pub fn delete_unreadable_learned(&mut self) -> io::Result<()> {
        for file in self.unreadable_learned()? {
            std::fs::remove_file(file)?;
        }
        self.learned_unreadable = false;
        for set_aside in [true, false] {
            self.clear_note(crate::problems::damaged(
                crate::problems::Document::Learned,
                set_aside,
            ));
        }
        Ok(())
    }

    /// Problems worth showing in the status: damaged files, a failed import, a
    /// login item that could not be written.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// Record one problem: something the user may have to act on.
    pub fn note(&mut self, note: impl Into<String>) {
        let note = note.into();
        if !self.notes.contains(&note) {
            self.notes.push(note);
        }
    }

    /// Record that a problem is over (a clipboard attempt that now found text).
    pub fn clear_note(&mut self, prefix: &str) {
        self.notes.retain(|note| !note.starts_with(prefix));
    }

    /// Record one success or harmless change: shown as information, not as a
    /// warning, because it is not something to fix.
    pub fn notice(&mut self, note: impl Into<String>) {
        let note = note.into();
        if !self.notices.contains(&note) {
            self.notices.push(note);
        }
    }

    /// The information lines.
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// The app the user is typing into, once the tap has reported one.
    pub fn current_app(&self) -> Option<&AppId> {
        self.current_app.as_ref()
    }

    /// Record which app is frontmost without deciding anything: the processor
    /// already made the decision on the hot path.
    ///
    /// goKeys' own window is not one of the apps the memory describes
    /// (`OpenKey.mm:157`): the last real app stays current, so a change made
    /// while our window is in front is remembered for it.
    pub fn note_current(&mut self, app: &AppId) {
        if apps::is_own_app(app) {
            return;
        }
        self.current_app = Some(app.clone());
    }

    /// Replace the macro table and write it.
    pub fn set_macros(&mut self, macros: MacroTable) -> io::Result<()> {
        self.commit_macros(macros)
    }

    /// Record one app's state and write the table.
    ///
    /// goKeys itself is refused: its window is not an app the memory
    /// describes (`OpenKey.mm:157`).
    pub fn set_app(&mut self, app: &AppId, entry: AppEntry) -> io::Result<()> {
        if apps::is_own_app(app) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                apps::OWN_APP_REFUSAL,
            ));
        }
        let mut next = self.apps.clone();
        next.set(app, entry);
        self.commit_apps(next)
    }

    /// Forget one app and write the table.
    pub fn remove_app(&mut self, app: &AppId) -> io::Result<()> {
        let mut next = self.apps.clone();
        next.remove(app);
        self.commit_apps(next)
    }

    /// Write `next` as `apps.json` and adopt what was written.
    ///
    /// Only the entries that changed since the table this host last read or
    /// wrote are written over the file as it is now: a table that reached the
    /// disk after this host started is kept (`#289` 1).
    fn commit_apps(&mut self, next: AppTable) -> io::Result<()> {
        if !self.persist {
            self.apps = next;
            return Ok(());
        }
        let path = self.dir.join("apps.json");
        let merged = match config_file::read_json::<AppTable>(&path) {
            Ok(mut disk) => {
                merge_apps(&mut disk, &self.apps_on_disk, &next);
                disk
            }
            // No table of ours yet, or one this build cannot read: ours wins.
            Err(_) => next,
        };
        config_file::write_json(&path, &merged)?;
        self.apps_on_disk = merged.clone();
        self.apps = merged;
        Ok(())
    }

    /// [`commit_apps`](Self::commit_apps) for `macros.json`.
    fn commit_macros(&mut self, next: MacroTable) -> io::Result<()> {
        if !self.persist {
            self.macros = next;
            return Ok(());
        }
        let path = self.dir.join("macros.json");
        let merged = match config_file::read_json::<MacroTable>(&path) {
            Ok(mut disk) => {
                merge_macros(&mut disk, &self.macros_on_disk, &next);
                disk
            }
            Err(_) => next,
        };
        config_file::write_json(&path, &merged)?;
        self.macros_on_disk = merged.clone();
        self.macros = merged;
        Ok(())
    }

    /// Apply the per-app rules for `app`, recording it on first sight.
    ///
    /// This is the legacy `OnActiveAppChanged` (`OpenKey.mm:207-233`) without the
    /// app write: language and charset are independent settings, and the current
    /// state is recorded for an app never seen before so the next switch back
    /// restores it.
    pub fn enter_app(&mut self, app: &AppId, config: &Config) -> EnteredApp {
        // Our own window changes nothing and is not remembered
        // (`OpenKey.mm:157`): the last real app stays current.
        if apps::is_own_app(app) {
            return EnteredApp {
                excluded: false,
                language: None,
                encoding: None,
                recorded: false,
            };
        }
        self.current_app = Some(app.clone());
        let options = UseOptions {
            use_language: config.use_smart_switch_key,
            use_encoding: config.remember_encoding,
        };
        if options.disabled() && !self.apps.is_excluded(app) {
            return EnteredApp {
                excluded: false,
                language: None,
                encoding: None,
                recorded: false,
            };
        }
        match self.apps.resolve(app, options) {
            AppAction::Excluded => EnteredApp {
                excluded: true,
                language: None,
                encoding: None,
                recorded: false,
            },
            AppAction::Apply { language, encoding } => EnteredApp {
                excluded: false,
                language,
                encoding,
                recorded: false,
            },
            AppAction::FirstSight => {
                // `getAppInputMethodStatus` records the current state and
                // returns -1; the first sight changes nothing but is remembered.
                self.apps
                    .set(app, AppEntry::recording(config.language, config.encoding));
                EnteredApp {
                    excluded: false,
                    language: None,
                    encoding: None,
                    recorded: true,
                }
            }
        }
    }

    /// The user changed language or charset: remember it for the current app.
    ///
    /// The legacy `OnInputMethodChanged` / `OnTableCodeChange` write both fields,
    /// so a change to either stores the pair for the app being typed into.
    pub fn remember(&mut self, app: &AppId, config: &Config) -> io::Result<bool> {
        if apps::is_own_app(app) || self.apps.is_excluded(app) {
            return Ok(false);
        }
        let wanted = AppEntry {
            language: Some(config.language),
            encoding: Some(config.encoding),
            excluded: false,
        };
        let unchanged = matches!(
            self.apps.get(app),
            Some(existing)
                if existing.language == wanted.language
                    && existing.encoding == wanted.encoding
                    && !existing.excluded
        );
        if unchanged {
            return Ok(false);
        }
        // Build, write, then adopt, like the other three app-table calls: a table
        // that could not be written must not stay in memory, where the next call
        // would see "unchanged" and never retry the write (`verifier #104` 2).
        let mut next = self.apps.clone();
        next.set(app, wanted);
        self.commit_apps(next)?;
        Ok(true)
    }
}

/// What the menu bar and the dock should look like right now.
///
/// Pure, so the settings that drive it (`show_icon_on_dock`, `gray_icon`) can be
/// proven to change something without AppKit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Appearance {
    /// `vShowIconOnDock`: a Dock icon beside the menu bar item.
    pub dock_icon: bool,
    /// `GrayIcon`: the status item is a template (grey) image.
    pub template_icon: bool,
}

impl Appearance {
    /// The appearance the config asks for.
    pub fn from_config(config: &Config) -> Self {
        Self {
            dock_icon: config.show_icon_on_dock,
            template_icon: config.gray_icon,
        }
    }
}

/// Write or remove the login item to match `config.launch_at_login`.
///
/// Returns a note when the setting cannot apply here (the binary is not inside
/// an installed `.app`), which the status shows instead of pretending.
/// What changing the start-at-login setting did.
///
/// A typed answer, because the caller has to file it: registering a job is
/// information, while "the plist is written but launchd was not told" is a
/// problem the user must see. Sorting on the message text got that wrong once
/// (`verifier #92` item 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginItemOutcome {
    /// Nothing to do (the setting is off).
    Unchanged,
    /// The plist is written and launchd knows the job.
    Registered(String),
    /// The plist is written but launchd does not know the job.
    RegisteredWithoutLaunchd(String),
    /// The setting is on, but this binary is not in an installed app.
    NotInstalled(String),
    /// The plist could not be written or removed.
    Failed(String),
}

/// Write (or remove) the login item for this build, with the typed outcome.
impl LoginItemOutcome {
    /// Whether the user has to act. Only a registration is information.
    pub fn is_problem(&self) -> bool {
        matches!(
            self,
            LoginItemOutcome::RegisteredWithoutLaunchd(_)
                | LoginItemOutcome::NotInstalled(_)
                | LoginItemOutcome::Failed(_)
        )
    }

    /// The line to show, if any.
    pub fn message(&self) -> Option<&str> {
        match self {
            LoginItemOutcome::Unchanged => None,
            LoginItemOutcome::Registered(text)
            | LoginItemOutcome::RegisteredWithoutLaunchd(text)
            | LoginItemOutcome::NotInstalled(text)
            | LoginItemOutcome::Failed(text) => Some(text),
        }
    }
}

/// Write (or move) the login item for this build, with the typed outcome.
pub fn apply_launch_at_login(
    config: &Config,
    executable: &Path,
    launch_agents: &Path,
    support: &Path,
    run: crate::login_item::Runner<'_>,
) -> LoginItemOutcome {
    apply_launch_at_login_in(
        config,
        executable,
        launch_agents,
        support,
        Path::new(crate::login_item::INSTALL_ROOT),
        run,
    )
}

/// [`apply_launch_at_login`] with the install root named (tests use a temp dir).
pub fn apply_launch_at_login_in(
    config: &Config,
    executable: &Path,
    launch_agents: &Path,
    support: &Path,
    install_root: &Path,
    run: crate::login_item::Runner<'_>,
) -> LoginItemOutcome {
    let applied = crate::login_item::apply(
        config.launch_at_login,
        executable,
        launch_agents,
        support,
        install_root,
        run,
    );
    match applied {
        Ok(Some(applied)) => match (applied.location, applied.launchd) {
            // The job is written and launchd has it. Crash recovery does not
            // reach backwards to the process that is running now: it holds the
            // lock and the tap, and the job's copy (`run --launchd`) waits on the
            // lock and takes over when this process stops. So the notice states
            // what the job does, not that this process is covered.
            (crate::login_item::Location::LoginAgents, None) => {
                LoginItemOutcome::Registered(crate::problems::CRASH_RECOVERY_ON.to_owned())
            }
            (_, None) => LoginItemOutcome::Unchanged,
            (_, Some(error)) => {
                crate::problems::log(error);
                LoginItemOutcome::RegisteredWithoutLaunchd(
                    crate::problems::LAUNCHD_NOT_TOLD.to_owned(),
                )
            }
        },
        Ok(None) if config.launch_at_login => {
            LoginItemOutcome::NotInstalled(crate::problems::NOT_INSTALLED.to_owned())
        }
        Ok(None) => LoginItemOutcome::Unchanged,
        Err(error) => {
            crate::problems::log(format_args!("cannot change the login item: {error}"));
            LoginItemOutcome::Failed(crate::problems::LOGIN_ITEM_FAILED.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gokeys-host-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn app(id: &str) -> AppId {
        AppId::new(id)
    }

    #[test]
    fn a_table_that_arrives_after_the_host_started_is_kept() {
        // `#289` 1: the daemon started before the old app's tables could be
        // read, and the window imported them afterwards. Its next write must
        // carry only its own change, not replace the tables it never saw.
        let dir = temp_dir("late-tables");
        let mut host = Host::with_documents(&dir, MacroTable::new(), AppTable::new());

        let mut arrived = AppTable::new();
        arrived.set(
            &app("com.example.editor"),
            AppEntry::recording(Language::English, Encoding::Tcvn3),
        );
        config_file::write_json(&dir.join("apps.json"), &arrived).expect("the import");
        let mut macros = MacroTable::new();
        macros.insert(gokeys_core::Macro::new("btw", "by the way"));
        config_file::write_json(&dir.join("macros.json"), &macros).expect("the import");

        host.set_app(
            &app("com.example.mail"),
            AppEntry::recording(Language::Vietnamese, Encoding::Unicode),
        )
        .expect("the app is recorded");
        host.set_macros(MacroTable::from_entries([gokeys_core::Macro::new(
            "brb",
            "be right back",
        )]))
        .expect("the macro is recorded");

        let apps: AppTable =
            config_file::read_json(&dir.join("apps.json")).expect("apps read back");
        assert!(
            apps.get(&app("com.example.editor")).is_some(),
            "the table that arrived stays"
        );
        assert!(apps.get(&app("com.example.mail")).is_some());
        let macros: MacroTable =
            config_file::read_json(&dir.join("macros.json")).expect("macros read back");
        assert_eq!(
            macros.get("btw").map(|entry| entry.value.as_str()),
            Some("by the way"),
            "the macro table that arrived stays"
        );
        assert_eq!(
            macros.get("brb").map(|entry| entry.value.as_str()),
            Some("be right back")
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_removed_app_is_removed_from_the_file() {
        // The merge must not resurrect: an entry this host knew and dropped is
        // dropped from the file too.
        let dir = temp_dir("merge-remove");
        let mut started = AppTable::new();
        started.set(
            &app("com.example.editor"),
            AppEntry::recording(Language::English, Encoding::Tcvn3),
        );
        let mut host = Host::with_documents(&dir, MacroTable::new(), started);
        config_file::write_json(&dir.join("apps.json"), host.apps()).expect("the file");
        host.remove_app(&app("com.example.editor"))
            .expect("the app is forgotten");
        let apps: AppTable =
            config_file::read_json(&dir.join("apps.json")).expect("apps read back");
        assert!(apps.get(&app("com.example.editor")).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_table_that_cannot_be_written_is_not_adopted() {
        // `verifier #95` item 4 and `#120`: every app-table call writes first and
        // only then adopts, so a rejected write leaves nothing behind. Each arm
        // below is a mutation that must fail this test: assign-then-save in
        // replace_apps, in set_app, in remove_app, and in remember.
        let dir = temp_dir("apps-write-first");
        // The parent of apps.json is a regular file, so every write fails.
        let blocker = dir.join("nope");
        fs::write(&blocker, b"not a directory").expect("blocker");

        let a = app("com.example.a");
        let existing = app("com.example.existing");
        let mut table = AppTable::new();
        table.set(
            &existing,
            AppEntry::recording(Language::English, Encoding::Unicode),
        );
        let mut host = Host::with_documents(&blocker, MacroTable::new(), table);

        // replace_apps: the whole table is rejected.
        let mut wanted = AppTable::new();
        wanted.set(
            &a,
            AppEntry::recording(Language::English, Encoding::Unicode),
        );
        assert!(host.replace_apps(wanted).is_err(), "the write fails");
        assert_eq!(
            host.apps().len(),
            1,
            "the rejected table is not adopted: {:?}",
            host.apps()
        );
        assert!(host.apps().get(&a).is_none());

        // set_app: the new entry is not adopted.
        assert!(host
            .set_app(
                &a,
                AppEntry::recording(Language::English, Encoding::Unicode)
            )
            .is_err());
        assert!(
            host.apps().get(&a).is_none(),
            "set_app does not adopt either: {:?}",
            host.apps()
        );

        // remove_app: the existed entry is still there.
        assert!(host.remove_app(&existing).is_err(), "the write fails");
        assert!(
            host.apps().get(&existing).is_some(),
            "remove_app does not delete before the write: {:?}",
            host.apps()
        );

        // remember: the language change is not stored, and - because nothing was
        // stored - a second call tries again instead of seeing "unchanged" and
        // giving up (the state that made the old order lose the entry for good).
        // Vietnamese is the default: the seeded entry is English, so this really
        // is a change to store.
        let config = gokeys_core::Config::legacy_defaults(gokeys_core::Platform::MacOs);
        assert!(
            host.remember(&existing, &config).is_err(),
            "the write fails"
        );
        assert_eq!(
            host.apps().get(&existing).and_then(|entry| entry.language),
            Some(Language::English),
            "the seeded entry is unchanged, not half-written: {:?}",
            host.apps()
        );
        assert!(
            host.remember(&existing, &config).is_err(),
            "a failed remember is retried, not reported as unchanged"
        );

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_registration_is_information_and_the_rest_are_problems() {
        // `verifier #92` item 2: a launchd failure was filed as a success
        // because the old code sorted on the message text, and the failure text
        // begins with the success text.
        let registered = LoginItemOutcome::Registered("written and registered".into());
        assert!(!registered.is_problem());
        assert!(registered.message().is_some());

        for outcome in [
            LoginItemOutcome::RegisteredWithoutLaunchd(
                "written, but launchd was not told: no gui domain".into(),
            ),
            LoginItemOutcome::NotInstalled("not inside an installed app".into()),
            LoginItemOutcome::Failed("cannot write".into()),
        ] {
            assert!(
                outcome.is_problem(),
                "{outcome:?} needs the user's attention"
            );
        }
        assert_eq!(LoginItemOutcome::Unchanged.message(), None);
        assert!(!LoginItemOutcome::Unchanged.is_problem());
    }

    #[test]
    fn macros_load_from_disk_and_are_written_back() {
        let dir = temp_dir("macros");
        let mut table = MacroTable::new();
        table.insert(
            MacroTable::new()
                .entries()
                .first()
                .cloned()
                .unwrap_or(gokeys_core::Macro::new("btw", "by the way")),
        );
        fs::write(
            dir.join("macros.json"),
            r#"[{"key":"btw","value":"by the way","enabled":true},{"key":"vn","value":"Việt Nam","enabled":false}]"#,
        )
        .expect("write");

        let mut host = Host::load(&dir);
        assert_eq!(host.macros().len(), 2);
        assert_eq!(host.macros().get("vn").expect("macro").value, "Việt Nam");
        assert!(!host.macros().get("vn").expect("macro").enabled);

        table.insert(gokeys_core::Macro::new("brb", "be right back"));
        host.set_macros(table).expect("write macros");
        let reloaded = Host::load(&dir);
        assert_eq!(
            reloaded.macros().get("btw").expect("macro").value,
            "by the way"
        );
        assert_eq!(
            reloaded.macros().get("brb").expect("macro").value,
            "be right back"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_first_sight_records_the_current_state_and_changes_nothing() {
        let dir = temp_dir("first-sight");
        let mut host = Host::load(&dir);
        let config = Config::default();
        let entered = host.enter_app(&app("com.example.app"), &config);
        assert!(!entered.excluded);
        assert_eq!(entered.language, None);
        assert_eq!(entered.encoding, None);
        assert!(entered.recorded);
        let recorded = host.apps().get(&app("com.example.app")).expect("recorded");
        assert_eq!(recorded.language, Some(config.language));
        assert_eq!(recorded.encoding, Some(config.encoding));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn both_remember_settings_are_independent_and_excluded_wins() {
        let dir = temp_dir("remember");
        let mut host = Host::load(&dir);
        host.set_app(
            &app("com.example.editor"),
            AppEntry {
                language: Some(Language::English),
                encoding: Some(Encoding::Tcvn3),
                excluded: false,
            },
        )
        .expect("set");
        host.set_app(
            &app("com.example.terminal"),
            AppEntry {
                excluded: true,
                ..AppEntry::default()
            },
        )
        .expect("set");

        let mut config = Config {
            use_smart_switch_key: true,
            remember_encoding: false,
            ..Config::default()
        };
        let entered = host.enter_app(&app("com.example.editor"), &config);
        assert_eq!(entered.language, Some(Language::English));
        assert_eq!(entered.encoding, None, "remember_encoding is off");

        config.remember_encoding = true;
        config.use_smart_switch_key = false;
        let entered = host.enter_app(&app("com.example.editor"), &config);
        assert_eq!(entered.language, None, "use_smart_switch_key is off");
        assert_eq!(entered.encoding, Some(Encoding::Tcvn3));

        config.use_smart_switch_key = true;
        let entered = host.enter_app(&app("com.example.terminal"), &config);
        assert!(entered.excluded);
        assert_eq!(entered.language, None);
        assert_eq!(entered.encoding, None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_is_remembered_for_the_current_app() {
        let dir = temp_dir("remember-change");
        let mut host = Host::load(&dir);
        host.enter_app(&app("com.example.app"), &Config::default());
        let config = Config {
            language: Language::English,
            encoding: Encoding::VniWindows,
            ..Config::default()
        };
        assert!(host
            .remember(&app("com.example.app"), &config)
            .expect("write"));
        let entry = host.apps().get(&app("com.example.app")).expect("entry");
        assert_eq!(entry.language, Some(Language::English));
        assert_eq!(entry.encoding, Some(Encoding::VniWindows));
        // The second identical change writes nothing.
        assert!(!host
            .remember(&app("com.example.app"), &config)
            .expect("no write"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_macros_file_is_kept_and_typing_continues() {
        let dir = temp_dir("damaged");
        fs::write(dir.join("apps.json"), b"not json at all").expect("write");
        let host = Host::load(&dir);
        assert!(host.macros().is_empty());
        assert!(host.apps().is_empty());
        assert_eq!(host.notes().len(), 1, "{:?}", host.notes());
        assert_eq!(
            host.notes()[0],
            crate::problems::damaged(crate::problems::Document::Apps, true)
        );
        let kept = fs::read_dir(&dir)
            .expect("dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".bad-"))
            .count();
        assert_eq!(kept, 1, "the bad file is beside the good one");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_appearance_follows_the_two_icon_settings() {
        // `gray_icon` ships on (the legacy default), so the proof is that each
        // setting changes the appearance on its own — not that either is off.
        let plain = Appearance::from_config(&Config {
            show_icon_on_dock: false,
            gray_icon: false,
            ..Config::default()
        });
        assert!(!plain.dock_icon);
        assert!(!plain.template_icon);
        let docked = Appearance::from_config(&Config {
            show_icon_on_dock: true,
            gray_icon: false,
            ..Config::default()
        });
        assert!(docked.dock_icon);
        assert!(!docked.template_icon);
        let grey = Appearance::from_config(&Config {
            show_icon_on_dock: false,
            gray_icon: true,
            ..Config::default()
        });
        assert!(!grey.dock_icon);
        assert!(grey.template_icon);
        assert!(Appearance::from_config(&Config::default()).template_icon);
    }
}
