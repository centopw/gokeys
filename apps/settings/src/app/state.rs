//! The window's shared state: one config document, one daemon view.
//!
//! The socket thread (see `link`) is the only place that talks to the daemon on
//! a poll, so every value here is set under a mutex that is never held across
//! IPC. The one exception is a save, which asks the daemon for its config
//! first (see [`Shared::apply_patch`]) and runs on the command's own thread.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Mutex, MutexGuard};

use gokeys_core::Config;

use crate::view::{DaemonView, UiView};

/// A change the window asks the socket thread to carry to the daemon.
#[derive(Clone, Debug)]
pub enum LinkCommand {
    /// Replace the daemon's config; dropped when no daemon is listening.
    SetConfig(Config),
    /// Start the daemon again after the window stopped trying (its own cap).
    RetryDaemon,
    /// Hold both chords off (or let them go) while a shortcut is recorded.
    Hold(bool),
    /// Something happened in the daemon: poll now rather than at the next tick.
    Wake,
}

/// Everything the commands and the socket thread share.
pub struct Shared {
    config: Mutex<Config>,
    daemon: Mutex<DaemonView>,
    path: PathBuf,
    /// The daemon's socket, kept here so a save asks *that* daemon for the
    /// newest config and a test asks nobody.
    socket: PathBuf,
    notice: Mutex<Option<String>>,
    commands: Mutex<Sender<LinkCommand>>,
    page: Mutex<(String, u64)>,
    /// Save counter. The poll reads it before asking the daemon for a config,
    /// so a document the daemon had *before* a save landed cannot take the save
    /// back on screen.
    revision: AtomicU64,
    /// One save at a time: two changes made in quick succession each merge onto
    /// the newest document, never onto the same one.
    saving: Mutex<()>,
    /// Whether the engine has ever answered: the window process lives on for
    /// the menu-bar panel, which is only worth staying ready for when there is
    /// an engine to quit with.
    seen_engine: AtomicBool,
    /// Whether the panel has been opened at least once.
    panel_used: AtomicBool,
    /// The surfaces currently on screen ("window", "panel"): a visible page
    /// polls quickly so its Việt/Anh is current.
    visible: Mutex<std::collections::HashSet<String>>,
    /// Whether the first-run guide has been finished (or put off). The
    /// settings app keeps this, beside the config, so the daemon never has to
    /// know a guide exists.
    /// The guide's record beside the config: `Some(true)` over, `Some(false)`
    /// owed, `None` when no record exists (read as: a first run owes it).
    setup: Mutex<Option<bool>>,
    /// This process started without a config file: the first run on this Mac.
    fresh: bool,
}

impl Shared {
    /// Load-time state: the config read from disk and no daemon observed yet.
    ///
    /// `page` is the page `--page` asked for; `""` is the shell's own panel.
    pub fn new(
        config: Config,
        path: PathBuf,
        socket: PathBuf,
        notice: Option<String>,
        page: String,
    ) -> (Self, Receiver<LinkCommand>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let setup = read_setup(&path);
        // The daemon writes the config on its own first start; this process
        // writes it a moment later. Either way, no file now means a first run.
        let fresh = !path.exists();
        let shared = Self {
            config: Mutex::new(config),
            daemon: Mutex::new(DaemonView::offline()),
            path,
            socket,
            notice: Mutex::new(notice),
            commands: Mutex::new(sender),
            page: Mutex::new((page, 1)),
            revision: AtomicU64::new(0),
            saving: Mutex::new(()),
            seen_engine: AtomicBool::new(false),
            panel_used: AtomicBool::new(false),
            visible: Mutex::new(std::collections::HashSet::new()),
            setup: Mutex::new(setup),
            fresh,
        };
        (shared, receiver)
    }

    /// The page the window should show: `""` for the shell's own panel, else a
    /// key from [`crate::PAGES`]. A second launch overrides it, which is how
    /// the daemon's menu opens an already-open window on another page.
    pub fn page(&self) -> (String, u64) {
        lock(&self.page).clone()
    }

    /// Show `page` next; true when it names a page this window routes. Every
    /// accepted request gets a new number, even when it names the page already
    /// shown, so the window can tell a repeated request from no request.
    pub fn set_page(&self, page: &str) -> bool {
        let known = crate::page_key(page);
        if let Some(key) = known {
            let mut page = lock(&self.page);
            let request = page.1 + 1;
            *page = (key.to_string(), request);
        }
        known.is_some()
    }

    /// The whole render: config, daemon, where the config lives.
    pub fn view(&self) -> UiView {
        let (page, page_request) = self.page();
        UiView::new(
            lock(&self.config).clone(),
            lock(&self.daemon).clone(),
            self.path.display().to_string(),
            lock(&self.notice).clone(),
            page,
            page_request,
        )
    }

    /// Record that `surface` is on screen (or no longer is).
    pub fn set_visible(&self, surface: &str, visible: bool) {
        let mut shown = lock(&self.visible);
        if visible {
            shown.insert(surface.to_string());
        } else {
            shown.remove(surface);
        }
    }

    /// Whether any surface is on screen.
    pub fn visible(&self) -> bool {
        !lock(&self.visible).is_empty()
    }

    /// Ask the socket thread to ask the daemon now (a daemon event arrived).
    pub fn wake(&self) {
        if let Ok(sender) = self.commands.lock() {
            let _ = sender.send(LinkCommand::Wake);
        }
    }

    /// Hold (or release) both chords while a shortcut is recorded.
    pub fn hold_hotkeys(&self, hold: bool) {
        if let Ok(sender) = self.commands.lock() {
            let _ = sender.send(LinkCommand::Hold(hold));
        }
    }

    /// Remember that the engine answered at least once.
    pub fn saw_engine(&self) {
        self.seen_engine.store(true, Ordering::Relaxed);
    }

    /// Remember that the panel has been opened.
    pub fn used_panel(&self) {
        self.panel_used.store(true, Ordering::Relaxed);
    }

    /// Whether this process has a reason to outlive its window: a running
    /// engine to quit with, or the panel that must open instantly next time.
    pub fn stays_after_close(&self) -> bool {
        self.seen_engine.load(Ordering::Relaxed) || self.panel_used.load(Ordering::Relaxed)
    }

    /// The guide is owed to this Mac until it is finished or put off.
    ///
    /// A first run starts it. After that it keeps coming back because the
    /// pending state is written beside the config the moment a first run is
    /// seen: opening the panel alone writes `config.json` (this process does),
    /// so "no config at start" alone would lose an unfinished guide on the
    /// second launch. A machine that already had a config never gets it.
    pub fn setup_needed(&self) -> bool {
        match *lock(&self.setup) {
            Some(done) => !done,
            None => self.fresh,
        }
    }

    /// Remember, beside the config, that this Mac owes the guide. Written once,
    /// on the start that first sees a first run, so any later launch knows.
    pub fn mark_setup_pending(&self) {
        let mut record = lock(&self.setup);
        if record.is_some() || !self.fresh {
            return;
        }
        *record = Some(false);
        drop(record);
        self.write_setup(false);
    }

    /// Record that the guide is over. The file beside the config survives a
    /// restart; a write that fails still counts for this process, and says so
    /// in the terminal rather than in the person's face.
    pub fn finish_setup(&self) {
        *lock(&self.setup) = Some(true);
        self.write_setup(true);
    }

    /// The daemon's own writer: atomic, and it makes the state directory on a
    /// first run. A write that fails says so in the terminal, never in the
    /// person's face.
    fn write_setup(&self, done: bool) {
        let body = serde_json::json!({ "setup": done });
        let path = self.ui_state_path();
        if let Err(error) = gokeys_daemon::config_file::write_json(&path, &body) {
            eprintln!("gokeys: cannot write {}: {error}", path.display());
        }
    }

    /// The settings app's own record, beside the config it belongs to.
    fn ui_state_path(&self) -> PathBuf {
        self.path.with_file_name("ui.json")
    }

    /// The config the composer types with.
    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    /// Save the person's change: only the fields they touched, applied to the
    /// newest config.
    ///
    /// The newest config is the daemon's, asked for now: the menu bar, the
    /// toggle hotkey and `gokeysctl` all change it while this window is open,
    /// and the window's own copy of it is as old as its last render. With no
    /// daemon answering, it is the file the daemon wrote last; with no readable
    /// file either, the copy on screen, so a save still lands rather than being
    /// refused over a config the window cannot read.
    pub fn apply_patch(&self, patch: serde_json::Value) -> Result<UiView, String> {
        let _saving = lock(&self.saving);
        let base = super::link::fetch_config(&self.socket)
            .or_else(|| crate::config_store::read(&self.path).ok())
            .unwrap_or_else(|| self.config());
        let changed = crate::patch::merge(&base, &patch)?;
        self.store(changed)
    }

    /// Replace the whole document: "Cài đặt gốc" asks for exactly that, and a
    /// change is what [`Shared::apply_patch`] is for.
    pub fn apply(&self, config: Config) -> Result<UiView, String> {
        let _saving = lock(&self.saving);
        self.store(config)
    }

    /// Write, adopt, and ask the socket thread to tell the daemon. A daemon that
    /// is not running is not an error: the file is the source of truth and the
    /// daemon reads it when it starts.
    fn store(&self, config: Config) -> Result<UiView, String> {
        crate::config_store::save(&self.path, &config).map_err(|error| format!("{error}"))?;
        // Before the config itself: a poll that read the counter earlier than
        // this line is answered by the daemon's older document and dropped.
        self.revision.fetch_add(1, Ordering::SeqCst);
        *lock(&self.config) = config.clone();
        let sender = lock(&self.commands).clone();
        let _ = sender.send(LinkCommand::SetConfig(config));
        Ok(self.view())
    }

    /// The save counter, read before a poll asks the daemon for its config.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    /// Adopt the config the daemon reported; true when it differs and no save
    /// has landed since `seen` was read.
    pub fn adopt_config(&self, config: Config, seen: u64) -> bool {
        if self.revision() != seen {
            return false;
        }
        let mut mine = lock(&self.config);
        if *mine == config {
            return false;
        }
        *mine = config;
        true
    }

    /// Ask the socket thread to start the daemon again.
    pub fn retry_daemon(&self) {
        let sender = lock(&self.commands).clone();
        let _ = sender.send(LinkCommand::RetryDaemon);
    }

    /// Adopt a daemon snapshot; true when anything changed.
    pub fn set_daemon(&self, view: DaemonView) -> bool {
        let mut daemon = lock(&self.daemon);
        if *daemon == view {
            return false;
        }
        *daemon = view;
        true
    }
}

/// The guide's record beside `config.json`: `{"setup":true}` once it is over,
/// `{"setup":false}` while the first run still owes it. No file is `None`.
fn read_setup(config_path: &Path) -> Option<bool> {
    let path = config_path.with_file_name("ui.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
        .and_then(|value| value.get("setup").and_then(|done| done.as_bool()))
}

/// A lock that survives a panic on another thread: a poisoned config is still
/// the config the window has to render.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::{Encoding, Language, Method};

    /// One test's own state directory and socket path, so nothing here reads
    /// the person's config or talks to the daemon they are using.
    struct Fixture {
        shared: Shared,
        commands: Receiver<LinkCommand>,
        path: PathBuf,
    }

    impl Fixture {
        /// A window showing `config`, with no file and nobody on the socket.
        fn new(name: &str, config: Config) -> Self {
            let dir =
                std::env::temp_dir().join(format!("gokeys-shared-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a temporary state directory");
            let (shared, commands) = Shared::new(
                config,
                dir.join("config.json"),
                dir.join("daemon.sock"), // nothing listens there
                None,
                String::new(),
            );
            Self {
                shared,
                commands,
                path: dir.join("config.json"),
            }
        }

        fn stored(&self) -> Config {
            crate::config_store::read(&self.path).expect("the file this save wrote")
        }

        /// The daemon's own write, as the menu bar or `gokeysctl` makes it.
        fn external(&self, config: &Config) {
            crate::config_store::save(&self.path, config).expect("an external write");
        }
    }

    /// The window as the person had it: Unicode tổ hợp, the charset they chose
    /// before someone set Unicode elsewhere.
    fn window_config() -> Config {
        Config {
            encoding: Encoding::UnicodeCompound,
            ..Config::default()
        }
    }

    /// The live bug: the charset was set to Unicode outside the window, the
    /// window still showed Unicode tổ hợp, and the next popup it touched sent
    /// the whole old document back. The change now lands on the newest config,
    /// so both changes are kept.
    #[test]
    fn a_change_keeps_an_external_change_and_nothing_else_moves() {
        let fixture = Fixture::new("newest", window_config());
        let newest = Config {
            encoding: Encoding::Unicode,
            ..Config::default()
        };
        fixture.external(&newest);
        // The window is still showing the config it read at start.
        assert_eq!(fixture.shared.config().encoding, Encoding::UnicodeCompound);

        let view = fixture
            .shared
            .apply_patch(serde_json::json!({ "method": "vni" }))
            .expect("the save lands");
        assert_eq!(
            view.config.encoding,
            Encoding::Unicode,
            "the charset survived"
        );
        assert_eq!(view.config.method, Method::Vni);
        let stored = fixture.stored();
        assert_eq!(stored.encoding, Encoding::Unicode);
        assert_eq!(stored.method, Method::Vni);
    }

    /// The window with no daemon: the file is the newest document, and a change
    /// made by another writer between two saves is kept by the second one.
    #[test]
    fn two_changes_in_a_row_both_survive_offline() {
        let fixture = Fixture::new("two", Config::default());
        fixture
            .shared
            .apply_patch(serde_json::json!({ "encoding": "unicode" }))
            .expect("the first save");
        fixture
            .shared
            .apply_patch(serde_json::json!({ "method": "vni" }))
            .expect("the second save");
        let stored = fixture.stored();
        assert_eq!(stored.encoding, Encoding::Unicode);
        assert_eq!(stored.method, Method::Vni);
    }

    /// The shipped state with no file and no daemon: a save still lands, on the
    /// config the window is showing.
    #[test]
    fn a_first_save_needs_neither_a_daemon_nor_a_file() {
        let fixture = Fixture::new("first", Config::default());
        assert!(!fixture.path.exists());
        let view = fixture
            .shared
            .apply_patch(serde_json::json!({ "language": "english" }))
            .expect("the save lands");
        assert_eq!(view.config.language, Language::English);
        assert!(fixture.path.exists());
    }

    /// What the poll does with the daemon's document: the view changes, and a
    /// second identical answer is not another render.
    #[test]
    fn an_external_change_reaches_the_view() {
        let fixture = Fixture::new("adopt", Config::default());
        let mut changed = fixture.shared.config();
        changed.method = Method::Vni;
        let seen = fixture.shared.revision();
        assert!(fixture.shared.adopt_config(changed.clone(), seen));
        assert_eq!(fixture.shared.view().config.method, Method::Vni);
        assert!(
            !fixture.shared.adopt_config(changed, seen),
            "no change, no render"
        );
    }

    /// A poll that read the counter before a save landed is answered by the
    /// document the daemon had then; adopting it would put the old value back
    /// under the person's hand, so it is dropped.
    #[test]
    fn a_poll_that_started_before_a_save_cannot_undo_it() {
        let fixture = Fixture::new("revision", Config::default());
        let seen = fixture.shared.revision();
        fixture
            .shared
            .apply_patch(serde_json::json!({ "encoding": "unicode" }))
            .expect("the save lands");
        let mut older = fixture.shared.config();
        older.encoding = Encoding::UnicodeCompound;
        assert!(!fixture.shared.adopt_config(older, seen));
        assert_eq!(fixture.shared.view().config.encoding, Encoding::Unicode);
    }

    /// A first run opens the guide; finishing records it beside the config and
    /// a later process stays out of it.
    #[test]
    fn only_a_first_run_opens_the_guide() {
        let fixture = Fixture::new("setup", Config::default());
        assert!(fixture.shared.setup_needed(), "a first run shows the guide");
        fixture.shared.finish_setup();
        assert!(!fixture.shared.setup_needed());
        assert!(!fixture.shared.setup_needed(), "finished is not owed");
        let record = fixture.path.with_file_name("ui.json");
        assert!(record.exists(), "the record sits beside the config");
        let (shared, _commands) = Shared::new(
            fixture.shared.config(),
            fixture.path.clone(),
            fixture.path.with_file_name("daemon.sock"),
            None,
            String::new(),
        );
        assert!(!shared.setup_needed(), "a later process reads the record");
        let _ = std::fs::remove_dir_all(fixture.path.parent().unwrap());
    }

    /// Asking for the page already on screen is still a request: it gets a new
    /// number, which is how the window tells "open Gõ tắt again" from no news.
    #[test]
    fn asking_for_the_same_page_again_is_a_new_request() {
        let fixture = Fixture::new("page-request", Config::default());
        let (start, start_request) = fixture.shared.page();
        assert_eq!(start, "");
        assert!(start_request >= 1);

        assert!(fixture.shared.set_page("go-tat"));
        let (first_page, first_request) = fixture.shared.page();
        assert_eq!(first_page, "go-tat");
        assert!(first_request > start_request);

        assert!(fixture.shared.set_page("go-tat"));
        let (again_page, again_request) = fixture.shared.page();
        assert_eq!(again_page, "go-tat");
        assert!(
            again_request > first_request,
            "the same page asked twice is two requests"
        );

        let view = fixture.shared.view();
        assert_eq!(view.page, "go-tat");
        assert_eq!(view.page_request, again_request);
        let _ = std::fs::remove_dir_all(fixture.path.parent().unwrap());
    }

    /// The guide someone closed at step one must come back: the first start
    /// writes `config.json` too (even for `--background`), so the next launch
    /// sees a config and would otherwise drop an unfinished guide.
    #[test]
    fn an_unfinished_guide_survives_the_next_launch() {
        let fixture = Fixture::new("pending", Config::default());
        assert!(fixture.shared.setup_needed());
        fixture.shared.mark_setup_pending();
        // The first start's own write, as `run` does it.
        crate::config_store::save(&fixture.path, &fixture.shared.config())
            .expect("the first run writes its document");
        let (shared, _commands) = Shared::new(
            fixture.shared.config(),
            fixture.path.clone(),
            fixture.path.with_file_name("daemon.sock"),
            None,
            String::new(),
        );
        assert!(
            shared.setup_needed(),
            "an unfinished guide opens again on the next launch"
        );
        // Finishing it ends that for good.
        shared.finish_setup();
        let (later, _commands) = Shared::new(
            fixture.shared.config(),
            fixture.path.clone(),
            fixture.path.with_file_name("daemon.sock"),
            None,
            String::new(),
        );
        assert!(!later.setup_needed());
        let _ = std::fs::remove_dir_all(fixture.path.parent().unwrap());
    }

    /// Someone who already has a config is not a first run, even without a
    /// record: the guide must never surprise an existing person.
    #[test]
    fn an_existing_config_is_not_a_first_run() {
        let dir =
            std::env::temp_dir().join(format!("gokeys-shared-existing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary state directory");
        let path = dir.join("config.json");
        crate::config_store::save(&path, &Config::default()).expect("an existing config");
        let (shared, _commands) = Shared::new(
            Config::default(),
            path.clone(),
            dir.join("daemon.sock"),
            None,
            String::new(),
        );
        assert!(!shared.setup_needed());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The save is handed to the socket thread, which is the only writer of the
    /// daemon's copy: a save that is not carried would be undone by the next
    /// poll.
    #[test]
    fn a_save_is_handed_to_the_socket_thread() {
        let fixture = Fixture::new("carry", Config::default());
        fixture
            .shared
            .apply_patch(serde_json::json!({ "encoding": "unicode" }))
            .expect("the save lands");
        match fixture.commands.try_recv() {
            Ok(LinkCommand::SetConfig(config)) => assert_eq!(config.encoding, Encoding::Unicode),
            other => panic!("expected the save on the wire, got {other:?}"),
        }
    }
}
