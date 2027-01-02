//! goKeys daemon: the headless process.
//!
//! Owns the one thing that needs input permission — the platform transport — the
//! engine, and the config. The UI is out-of-band: a keystroke goes
//! transport → engine → injector inside this process, and never crosses IPC
//! (`docs/03-platform-migration.md` §6.2). The UI talks here only for status,
//! config and the conversion trace.
//!
//! [`Daemon::new`] wires the real pieces with a [`NullInjector`] so a test or
//! the settings UI can hold one; [`Daemon::with_injector`] is what `gokeysd`
//! uses with the platform injector. [`Daemon::start`] installs the shared
//! processor into the transport and starts capture. [`Daemon::handle`] is the
//! whole command surface: status, config, reload, reset permission.

#![deny(missing_docs)]

pub mod apps;
mod brackets;
pub mod clipboard;
pub mod config_file;
pub mod host;
pub mod hotkey;
pub mod ipc;
mod learning;
pub mod legacy_import;
pub mod letters;
pub mod login_item;
pub mod predecessor;
pub mod problems;
pub mod processor;
pub mod settings_window;
pub mod smart;

#[cfg(unix)]
pub mod server;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gokeys_core::{
    AppId, Config, Edit, Encoding, Engine, Key, Language, MacroTable, Method, SCHEMA_VERSION,
};
use gokeys_platform::bus::{EventBus, Subscription};
use gokeys_platform::{
    Event, Health, Injector, KeyProcessor, NullInjector, Permission, Stats, Transport,
    TransportError,
};

use apps::{AppEntry, AppTable};
use host::Host;
use processor::HostEvent;

pub use processor::{lock_processor, ProcessCounters, Processor, SharedProcessor, TraceFrame};

use ipc::{IpcError, Request, Response};

/// How many conversion-trace frames may queue before the oldest are dropped.
///
/// The trace is for the settings window; a closed window must never grow
/// memory or slow the tap, so the queue is bounded and `try_send`.
const TRACE_QUEUE: usize = 256;

/// What was learned since this was last asked, to write it.
fn unsaved(processor: &mut Processor) -> Option<gokeys_smart::Learned> {
    processor
        .learned_changed()
        .then(|| processor.learned().cloned())
        .flatten()
}

/// How long what was learned may wait before it is written.
const LEARNED_EVERY: Duration = Duration::from_secs(30);

/// How many processed keys to keep for a polling reader.
const TRACE_LOG_CAPACITY: usize = 1024;

/// Perform a queued clipboard conversion with the daemon lock released.
///
/// Split out of `Daemon` on purpose: the conversion shows a modal alert on the
/// main thread, and the main thread's menu timer needs the daemon lock. Passing
/// the converter in also makes the property testable without an alert — the
/// closure can assert that `try_lock` succeeds while it runs.
pub fn run_pending_convert<T, F>(daemon: &Arc<Mutex<Daemon<T>>>, convert: F)
where
    T: Transport + 'static,
    F: FnOnce(&Config) -> clipboard::ConvertOutcome,
{
    let Some(config) = lock_daemon(daemon).take_pending_convert() else {
        return;
    };
    let outcome = convert(&config);
    lock_daemon(daemon).note_clipboard_outcome(&outcome);
}

/// The error a failed `apps.json` write becomes on the command surface.
///
/// A refused table or app is the host's answer, not a write that went wrong
/// (`Host::set_app` / `Host::replace_apps`): it is shown as it is, because
/// "cannot write apps.json" would blame the disk for a rule.
fn apps_write_error(error: io::Error) -> String {
    if error.kind() == io::ErrorKind::InvalidInput {
        return error.to_string();
    }
    format!("cannot write apps.json: {error}")
}

/// The daemon's diagnostic report: every observed fact as one `key  value` line.
///
/// One text for both surfaces that must agree: the `status` command prints it,
/// and the menu's **Copy diagnostics** puts it on the pasteboard
/// (`docs/01-liveness.md` §6 rules 8 and 15). Times are milliseconds since the
/// transport started, so a report can be compared to another without a clock.
pub fn diagnostics(status: &Status) -> String {
    // Headings are Vietnamese: this text is pasted into a report and read by a
    // person, the same as the problems below it (`#142` item 7).
    let mut out = String::with_capacity(1024);
    let millis =
        |value: Option<u64>| value.map_or_else(|| "chưa có".to_owned(), |ms| format!("{ms} ms"));
    row(
        &mut out,
        "phiên bản",
        format!(
            "{} (IPC {}, {} {})",
            env!("CARGO_PKG_VERSION"),
            ipc::PROTOCOL_VERSION,
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
    );
    // The tri-state alone is not a reason: rule 8 asks for the reason code, and
    // "dead" without "tap-disabled" says nothing a person can act on.
    row(
        &mut out,
        "sức khỏe",
        format!(
            "{} ({})",
            status.health.code(),
            health_reason(&status.health)
        ),
    );
    row(&mut out, "quyền", status.permission.code());
    row(&mut out, "phương thức", status.method.label());
    row(&mut out, "bảng mã", status.encoding.label());
    row(
        &mut out,
        "ngôn ngữ",
        match status.language {
            Language::Vietnamese => "Vietnamese",
            Language::English => "English",
        },
    );
    // No application name, here or below: the diagnostics are pasted into a
    // report and sent somewhere (`#139` review), so they carry counters and
    // states only, never which app the person was typing into.
    row(
        &mut out,
        "ứng dụng",
        if status.foreground_app.is_some() {
            "known"
        } else {
            "<none>"
        },
    );
    row(
        &mut out,
        "thời gian",
        format!("{} ms", status.stats.uptime_ms),
    );
    row(&mut out, "phím", status.stats.keys_seen);
    row(
        &mut out,
        "độ trễ",
        format!(
            "{} us (max {} us, over budget {})",
            status.stats.last_latency_us, status.stats.max_latency_us, status.stats.over_budget
        ),
    );
    row(
        &mut out,
        "bộ bắt phím",
        format!(
            "enabled={} generation={} rearms={}",
            status.stats.tap_enabled, status.stats.tap_generation, status.stats.rearm_count
        ),
    );
    row(&mut out, "sự kiện cuối", millis(status.stats.last_event_ms));
    row(&mut out, "cài lại cuối", millis(status.stats.last_rearm_ms));
    // The counters a person pastes into a report, in words they use: keys the
    // daemon took, times it had to rewrite a word, times the rewrite reached
    // the application, and how often it did not. Bare `0 0 0` reads like a dead
    // daemon, so the line names the two states that leave it all zero — English
    // mode, and words with no mark to compose (`#432`, and the person's own
    // `engine=2184 consumed=0 posted=0` on a Mac that was in English).
    row(
        &mut out,
        "chỉnh sửa",
        format!(
            "{} phím đã nhận, {} lần sửa chữ, {} lần gửi được, {} lỗi{}",
            status.counters.keys,
            status.counters.consumed,
            status.counters.posted,
            status.counters.post_failures,
            if status.counters.keys > 0
                && status.counters.consumed == 0
                && status.counters.posted == 0
                && status.counters.post_failures == 0
            {
                " (chưa có từ nào cần sửa: đang ở chế độ English, hoặc gõ không dấu)"
            } else {
                ""
            }
        ),
    );
    // Whether a press was seen at all: the one number a person can check when
    // they say the toggle "did nothing" (`status` shows it too).
    row(
        &mut out,
        "chuyển V/E",
        format!("{} lần", status.counters.language_switches),
    );
    row(&mut out, "bỏ qua", status.dropped);
    // A paused state, not a failure: the keyboard belongs to someone else until
    // that app lets it go.
    if let Some(owner) = secure_input_owner(&status.health) {
        row(
            &mut out,
            "tạm dừng",
            format!("Secure Input held by {owner}"),
        );
    }
    row(&mut out, "gõ tắt", format!("{} configured", status.macros));
    if status.excluded {
        row(
            &mut out,
            "chế độ app",
            "excluded (every key passes through)",
        );
    }
    for problem in &status.problems {
        row(&mut out, "vấn đề", problem);
    }
    for notice in &status.notices {
        row(&mut out, "ghi chú", notice);
    }
    if let Some(error) = &status.last_error {
        row(&mut out, "lỗi cuối", error);
    }
    out
}

/// One `label` + value line of the diagnostics.
fn row(out: &mut String, label: &str, value: impl std::fmt::Display) {
    use std::fmt::Write;

    let _ = writeln!(out, "{label:<13}{value}");
}

/// The reason behind the tri-state, as a short code.
///
/// `Health::code` is only healthy/degraded/dead; the reason is what says whether
/// the person has to do anything (`docs/01-liveness.md` §6 rule 8). One copy, so
/// the menu and the diagnostics cannot disagree.
pub fn health_reason(health: &Health) -> &'static str {
    use gokeys_platform::{Dead, Degraded};
    match health {
        Health::Healthy => "ok",
        Health::Degraded(Degraded::TapReinstalled) => "re-armed",
        Health::Degraded(Degraded::LatencyBudgetExceeded) => "over-budget",
        Health::Degraded(Degraded::PartialCapture) => "partial",
        Health::Degraded(Degraded::SecureInput(_)) => "secure-input",
        Health::Degraded(Degraded::SessionInactive) => "paused",
        Health::Dead(Dead::NotRunning) => "not-running",
        Health::Dead(Dead::TapDisabled) => "tap-disabled",
        Health::Dead(Dead::NoEvents) => "no-events",
        Health::Dead(Dead::Permission(_)) => "no-permission",
        Health::Dead(Dead::PlatformRefused) => "refused",
    }
}

/// The Secure Input holder's label, when another process owns the keyboard.
pub fn secure_input_owner(health: &Health) -> Option<String> {
    let Health::Degraded(gokeys_platform::Degraded::SecureInput(owner)) = health else {
        return None;
    };
    Some(owner.label().unwrap_or_else(|| "ứng dụng khác".to_owned()))
}

/// How many host events may queue before the oldest are dropped. A language
/// toggle and a clipboard conversion are rare; a stuck run loop is not a reason
/// to grow memory on the tap thread.
const HOST_QUEUE: usize = 32;

/// What the UI and the menu bar render.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    /// Transport health right now.
    pub health: Health,
    /// Permission state right now.
    pub permission: Permission,
    /// Active language mode.
    pub language: Language,
    /// Active input method.
    pub method: Method,
    /// Active output encoding.
    pub encoding: Encoding,
    /// Frontmost application, when the platform reports one.
    pub foreground_app: Option<AppId>,
    /// Observed transport statistics: tap latency, keys seen, dropped, last
    /// event, re-arm history, uptime.
    pub stats: Stats,
    /// Observed engine/injector counters.
    pub counters: ProcessCounters,
    /// Keys passed through because capture could not process them in time:
    /// the transport's drops plus processor contention.
    pub dropped: u64,
    /// Last error from the transport or from a config write, for diagnostics.
    pub last_error: Option<String>,
    /// Problems the user should know about but that stop nothing: a damaged
    /// settings file that was kept beside the good one, a login item that could
    /// not be written, a failed legacy import. Rendered as a warning.
    #[serde(default)]
    pub problems: Vec<String>,
    /// Things that happened and are fine (an import ran, the login item was
    /// registered). Rendered as information, never as a warning.
    #[serde(default)]
    pub notices: Vec<String>,
    /// The app the user is typing into, once the tap has reported one.
    #[serde(default)]
    pub current_app: Option<AppId>,
    /// True while every key in `current_app` passes through untouched.
    #[serde(default)]
    pub excluded: bool,
    /// The macro table size, for the menu and the window without a second call.
    #[serde(default)]
    pub macros: usize,
    /// The app these names replaced (VieKeys), while its engine runs and keeps
    /// goKeys paused.
    ///
    /// The capture loop is the only writer: it pauses on the report and resumes
    /// when the report stops, so a name here is a pause that is really in force.
    /// The window's notice offers "Thoát <name>" beside it.
    #[serde(default)]
    pub paused_by_engine: Option<String>,
}

/// The daemon: one transport, one processor (engine + injector), one config.
pub struct Daemon<T: Transport> {
    transport: T,
    config: Config,
    processor: SharedProcessor,
    trace: Receiver<TraceFrame>,
    trace_log: Vec<TraceFrame>,
    events: EventBus,
    foreground_app: Option<AppId>,
    started_at: Option<Instant>,
    running: bool,
    last_health: Health,
    last_permission: Permission,
    last_error: Option<String>,
    config_path: Option<PathBuf>,
    /// The document `config` was last based on: what was loaded, or what the
    /// last save wrote. A save applies only the difference to this over the
    /// file as it is now, so a daemon started on defaults cannot write them
    /// over a `config.json` another writer moved in meanwhile (`#271` 3).
    config_base: Config,
    host: Host,
    host_events: Receiver<HostEvent>,
    /// Where the login item goes; the real `~/Library/LaunchAgents` unless a
    /// test (or a non-macOS build) says otherwise.
    launch_agents: Option<PathBuf>,
    /// goKeys' own support folder, where the *off* state's job lives so crash
    /// recovery does not depend on "khởi động cùng máy". `None` until a caller
    /// names it, for the same reason as `launch_agents`.
    support_dir: Option<PathBuf>,
    /// The launchd calls, injectable so a test never reaches the real one.
    launchd: Option<login_item::OwnedRunner>,
    /// A clipboard conversion was asked for and has not run yet.
    ///
    /// The conversion shows a modal alert on the main thread and must not run
    /// while the daemon lock is held: the main thread's menu timer asks for that
    /// lock, so the alert would wait for the very thread that must show it.
    /// Whoever drops the lock first performs it (see [`run_pending_convert`]).
    pending_convert: bool,
    /// The replaced app's engine that is keeping capture off, as the capture
    /// loop last reported it (`set_paused_by_engine`).
    paused_by_engine: Option<String>,
    /// When `learned.json` was last written, or this daemon was made.
    learned_kept_at: Instant,
    /// Whether the transport has been asked for its grants at least once.
    ///
    /// Until it is, `permission()` reports the transport's own default rather
    /// than an answer: `Permission::Missing` is what "nobody has looked" looks
    /// like, and a socket that reports it names a grant the person must give.
    asked: bool,
}

impl<T: Transport> std::fmt::Debug for Daemon<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Daemon")
            .field("running", &self.running)
            .field("config_path", &self.config_path)
            .field("last_health", &self.last_health)
            .field("last_permission", &self.last_permission)
            .finish_non_exhaustive()
    }
}

impl<T: Transport> Daemon<T> {
    /// Build a daemon around a transport and a config; nothing is started.
    ///
    /// The injector posts nothing, which is the honest placeholder for the
    /// settings UI's snapshot and for tests that replace it.
    pub fn new(transport: T, config: Config) -> Self {
        Self::with_injector(transport, config, Box::new(NullInjector))
    }

    /// Build a daemon with a real injection mechanism.
    pub fn with_injector(transport: T, config: Config, injector: Box<dyn Injector>) -> Self {
        let (trace_tx, trace) = std::sync::mpsc::sync_channel(TRACE_QUEUE);
        let (host_tx, host_events) = std::sync::mpsc::sync_channel(HOST_QUEUE);
        let processor = SharedProcessor::new(
            Processor::new(config.clone(), injector)
                .with_trace(trace_tx)
                .with_host_events(host_tx),
        );
        Self {
            transport,
            config_base: config.clone(),
            config,
            processor,
            trace,
            trace_log: Vec::new(),
            events: EventBus::new(),
            foreground_app: None,
            started_at: None,
            running: false,
            last_health: Health::Dead(gokeys_platform::Dead::NotRunning),
            last_permission: Permission::Missing,
            last_error: None,
            config_path: None,
            // Nothing is read from disk until a caller names a directory
            // (`with_host_dir`, or `load_host` from `run`): a daemon built in a
            // unit test must never quarantine or rewrite the user's own files.
            host: Host::in_memory(),
            host_events,
            // Nothing until a caller names it: a daemon built in a test must
            // not be able to write (or delete) the user's real plist. `run`
            // opts in with `with_launch_agents(login_item::default_dir())`.
            launch_agents: None,
            support_dir: None,
            launchd: None,
            pending_convert: false,
            paused_by_engine: None,
            learned_kept_at: Instant::now(),
            asked: false,
        }
    }

    /// Read `macros.json` and `apps.json` from the real state directory.
    pub fn with_default_host(mut self) -> Self {
        self.host = Host::load(&config_file::state_dir());
        self.apply_host();
        self
    }

    /// Read `macros.json` and `apps.json` from `dir` and apply them.
    pub fn with_host_dir(mut self, dir: PathBuf) -> Self {
        self.host = Host::load(&dir);
        self.apply_host();
        self
    }

    /// Queue a clipboard conversion for whoever holds the lock next.
    pub fn request_convert(&mut self) {
        self.pending_convert = true;
    }

    /// Take the queued conversion, if there is one.
    ///
    /// Call it AFTER dropping the daemon lock; [`run_pending_convert`] does.
    pub fn take_pending_convert(&mut self) -> Option<Config> {
        if !self.pending_convert {
            return None;
        }
        self.pending_convert = false;
        Some(self.config.clone())
    }

    /// Record what a conversion did, for the status line.
    ///
    /// A missing clipboard is the moment's state, not a fault: it is shown while
    /// it lasts and cleared by the next attempt that found text, instead of
    /// leaving one warning per keypress.
    pub fn note_clipboard_outcome(&mut self, outcome: &clipboard::ConvertOutcome) {
        match outcome {
            clipboard::ConvertOutcome::NothingToConvert => {
                self.host.note(problems::CLIPBOARD_EMPTY)
            }
            clipboard::ConvertOutcome::Converted { .. } => {
                self.host.clear_note(problems::CLIPBOARD_EMPTY)
            }
        }
    }

    /// Write or remove the login item now, for the current setting.
    ///
    /// Called once at startup by `run`, and by a change of the setting. It is
    /// not part of pushing the documents: see [`Daemon::apply_host`].
    pub fn apply_launch_at_login(&mut self) {
        self.push_launch_at_login();
    }

    /// Read the host documents from the real state directory.
    pub fn load_host(&mut self) {
        self.host = Host::load(&config_file::state_dir());
        self.apply_host();
    }

    /// Write the login item somewhere else (tests, and platforms without one).
    pub fn with_launch_agents(mut self, dir: Option<PathBuf>) -> Self {
        self.launch_agents = dir;
        self
    }

    /// Use `dir` as goKeys' support folder for the off-state job (tests).
    pub fn with_support_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.support_dir = dir;
        self
    }

    /// Replace the launchd runner (tests: a recorder, never the real launchd).
    pub fn with_launchd(mut self, run: Option<login_item::OwnedRunner>) -> Self {
        self.launchd = run;
        self
    }

    /// The launchd calls this daemon makes: the injected recorder, or the real
    /// one when a caller deliberately turned the job on by naming the folder.
    fn launchd(&self) -> login_item::OwnedRunner {
        match &self.launchd {
            Some(run) => Arc::clone(run),
            None => Arc::new(login_item::system_runner),
        }
    }

    /// Push the host documents into the processor and the transport.
    ///
    /// Documents only. Writing the login item is a side effect on launchd, not a
    /// push: it belongs to `start()` and to a change of the setting. Doing it
    /// here meant any builder call that loads the host documents could write — or
    /// with the default `launch_at_login`, delete — the user's real
    /// `~/Library/LaunchAgents` plist before a test switched the directory
    /// (`verifier #92` item 7).
    fn apply_host(&mut self) {
        self.push_macros();
        self.push_apps();
        self.push_learned();
    }

    /// Hand what was learned before to the processor, when it is learning.
    fn push_learned(&mut self) {
        if self.learning() {
            let learned = self.host.load_learned();
            lock_processor(self.processor.handle()).set_learned(learned);
        }
    }

    fn learning(&self) -> bool {
        lock_processor(self.processor.handle()).learned().is_some()
    }

    /// Write what was learned since the last time, when it is due. The run loop calls
    /// this through [`Daemon::poll`].
    pub fn keep_learned(&mut self, now: Instant) {
        if now.saturating_duration_since(self.learned_kept_at) >= LEARNED_EVERY {
            self.learned_kept_at = now;
            let _ = self.save_learned();
        }
    }

    /// Write what was learned since the last time, now.
    fn save_learned(&mut self) -> Result<(), String> {
        let learned = unsaved(&mut lock_processor(self.processor.handle()));
        // The rest is done with the lock released: the next key needs it.
        let Some(learned) = learned else {
            return Ok(());
        };
        let written = self.write_learned(&learned);
        if written.is_err() {
            lock_processor(self.processor.handle()).learned_unsaved();
        }
        written
    }

    fn write_learned(&mut self, learned: &gokeys_smart::Learned) -> Result<(), String> {
        let written = self.host.save_learned(&learned.to_save());
        written.map_err(|error| {
            let error = format!("cannot write learned.json: {error}");
            self.last_error = Some(error.clone());
            error
        })
    }

    /// What is or would be in the file, whether learning is on or not.
    fn learned_words(&mut self) -> Response {
        let now = lock_processor(self.processor.handle()).learned().cloned();
        let learned = now.unwrap_or_else(|| self.host.load_learned());
        Response::Learned(ipc::LearnedWords {
            words: learned.listed(),
            // A folder that cannot be listed may hold one.
            unreadable: self
                .host
                .unreadable_learned()
                .map_or(true, |files| !files.is_empty()),
        })
    }

    fn forget_learned(&mut self, word: &str) -> Response {
        // Also a flip that is only remembered until the app quits.
        lock_processor(self.processor.handle()).forget_learned(word);
        let from_file = (!self.learning()).then(|| {
            let mut learned = self.host.load_learned();
            learned.forget(word);
            learned
        });
        // Nobody can say whether the word is in there too.
        if let Err(error) = self.host.delete_unreadable_learned() {
            return Response::Error(IpcError::Rejected(format!(
                "cannot delete learned.json.bad-*: {error}"
            )));
        }
        let written = match from_file {
            Some(learned) => self.write_learned(&learned),
            None => self.save_learned(),
        };
        match written {
            Ok(()) => self.learned_words(),
            Err(error) => Response::Error(IpcError::Rejected(error)),
        }
    }

    fn clear_learned(&mut self) -> Response {
        // The file first: if it stays, the list must still show what is in it.
        if let Err(error) = self.host.delete_learned() {
            return Response::Error(IpcError::Rejected(format!(
                "cannot delete learned.json: {error}"
            )));
        }
        lock_processor(self.processor.handle()).set_learned(gokeys_smart::Learned::default());
        self.learned_words()
    }

    fn push_macros(&mut self) {
        lock_processor(self.processor.handle()).set_macros(self.host.macros().clone());
    }

    /// Hand the per-app table to the processor.
    ///
    /// The processor records a first-sight app itself, on the hot path, and the
    /// daemon only learns of it when the queued event is drained. Overwriting
    /// the processor's copy with the daemon's older one would forget that
    /// record, so an app the daemon knows nothing about is taken from the
    /// processor before the push — and the daemon adopts it, or the next write
    /// would drop it again.
    fn push_apps(&mut self) {
        let mut processor = lock_processor(self.processor.handle());
        let mut merged = self.host.apps().clone();
        let mut adopted = false;
        for (app, entry) in processor.apps().iter() {
            let id = AppId::new(app);
            // The daemon holds this app at a different value: the person just
            // changed it through the window, the menu or the CLI, and that
            // decision is newer than anything the hot path recorded before it.
            if merged.get(&id).is_some() {
                continue;
            }
            merged.set(&id, entry);
            adopted = true;
        }
        if adopted {
            match self.host.replace_apps(merged.clone()) {
                Ok(()) => {}
                Err(error) => self.last_error = Some(format!("cannot write apps.json: {error}")),
            }
            merged = self.host.apps().clone();
        }
        processor.set_apps(merged);
    }

    fn push_launch_at_login(&mut self) {
        let (Some(launch_agents), Some(support)) =
            (self.launch_agents.clone(), self.support_dir.clone())
        else {
            return;
        };
        let executable = std::env::current_exe().unwrap_or_default();
        let runner = self.launchd();
        let outcome = host::apply_launch_at_login(
            &self.config,
            &executable,
            &launch_agents,
            &support,
            &*runner,
        );
        self.file_login_item_outcome(&outcome);
    }

    /// Stop capture and remove the launchd job, so nothing restarts this daemon.
    ///
    /// `Quit` and a takeover both mean "stop": the job's waiting successor
    /// (`run` blocks on the daemon lock when launchd started it) is what makes a
    /// *crash* an instant restart, and it must die with a deliberate exit or the
    /// quit would be undone a second later.
    pub fn quit(&mut self) {
        self.stop();
        if self.launch_agents.is_none() {
            return;
        }
        let runner = self.launchd();
        if let Err(error) = login_item::bootout(&*runner) {
            // A job that was never loaded is the normal case for a daemon that
            // was started by hand; the exit below is the answer either way.
            problems::log(error);
        }
    }

    /// File a login-item outcome as information or as a problem.
    ///
    /// A typed decision, not a look at the message text: registering the job is
    /// information, anything else needs the user. Kept separate from
    /// `push_launch_at_login` so the filing is testable without launchd.
    fn file_login_item_outcome(&mut self, outcome: &host::LoginItemOutcome) {
        let Some(message) = outcome.message() else {
            return;
        };
        if outcome.is_problem() {
            self.host.note(message);
        } else {
            self.host.notice(message);
        }
    }

    /// The installed processor handle, as the transport holds it.
    ///
    /// The tap calls this, never [`Daemon::note_app`]: a test that wants the
    /// real app-switch path must go through it and then [`Daemon::poll`].
    pub fn processor_handle(&self) -> Arc<Mutex<Processor>> {
        Arc::clone(self.processor.handle())
    }

    /// The host documents (macros, per-app table, problems).
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// The host documents, mutable, for the start-up steps.
    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }

    /// Apply a first-run import: settings, macro table and per-app table.
    ///
    /// The legacy preferences are only read; what is written is this app's own
    /// documents. A failure to write one is a status note, not a failed start:
    /// typing must work even when a file does not.
    pub fn apply_legacy_import(
        &mut self,
        import: &legacy_import::LegacyImport,
        config_path: &std::path::Path,
    ) {
        let mut saved = true;
        if let Some(config) = import.config.clone() {
            let merged = Config {
                schema_version: SCHEMA_VERSION,
                ..config
            };
            if let Err(error) = self.try_set_config_with_path(merged, config_path) {
                saved = false;
                problems::log(format_args!("legacy settings were not saved: {error}"));
                self.host.note(problems::LEGACY_SETTINGS_UNSAVED);
            }
        }
        if !import.macros.is_empty() {
            if let Err(error) = self.host.set_macros(import.macros.clone()) {
                saved = false;
                problems::log(format_args!("legacy macros were not saved: {error}"));
                self.host.note(problems::LEGACY_MACROS_UNSAVED);
            } else {
                self.push_macros();
            }
        }
        // A legacy blob can name the app it came from if that bundle id happens
        // to be ours; an import is not a `SetApps` and must not fail over one
        // entry, so it is dropped rather than refused.
        let imported_apps = import.apps.clone().without_own_app();
        if !imported_apps.is_empty() {
            match self.host.replace_apps(imported_apps) {
                Ok(()) => self.push_apps(),
                Err(error) => {
                    saved = false;
                    problems::log(format_args!("legacy app settings were not saved: {error}"));
                    self.host.note(problems::LEGACY_APPS_UNSAVED);
                }
            }
        }
        // The notes stay: a failed import is exactly what the user needs to see.
        // Success is only claimed when every document was written.
        if saved {
            self.host.notice(problems::LEGACY_IMPORTED);
        }
        // The marker is written HERE, in the only place that knows whether the
        // documents were saved. It used to be a bool returned to `main`, and the
        // step "pass that bool instead of `true`" was a line no test could see
        // (`verifier #104`). A failed import leaves no marker, so the next start
        // retries it instead of losing it.
        let dir = self.host.dir().to_path_buf();
        if !legacy_import::mark_imported_if_saved(&dir, saved) && saved {
            problems::log(format_args!(
                "cannot record the import in {}",
                dir.display()
            ));
            self.host.note(problems::LEGACY_IMPORT_UNRECORDED);
        }
    }

    /// Replace the config and write it to `path` rather than the stored one.
    fn try_set_config_with_path(
        &mut self,
        config: Config,
        path: &std::path::Path,
    ) -> Result<(), String> {
        config_file::save(path, &config)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        self.try_set_config(config)
    }

    /// Store and read the config at `path` (writes only on change).
    pub fn with_config_path(mut self, path: PathBuf) -> Self {
        self.config_path = Some(path);
        self
    }

    /// Start the transport with the shared processor installed.
    ///
    /// A missing permission is not a fatal error for the process: the reason is
    /// kept in the status and the caller retries (`docs/01-liveness.md` §6
    /// rule 9).
    pub fn start(&mut self) -> Result<(), TransportError> {
        self.transport
            .install_processor(Box::new(self.processor.clone()));
        self.transport.set_config(self.config.clone());
        self.last_permission = self.transport.permission();
        let result = self.transport.start();
        match &result {
            Ok(()) => {
                self.running = true;
                self.started_at = Some(Instant::now());
                self.last_error = None;
            }
            Err(error) => {
                self.running = false;
                self.last_error = Some(error.to_string());
            }
        }
        self.last_permission = self.transport.permission();
        self.last_health = self.transport.health();
        // `start` is the ask: the macOS transport probes the OS before it
        // installs the tap, and reports a missing grant as the reason it did
        // not start rather than as a state nobody has looked up.
        self.asked = true;
        result
    }

    /// Stop capture; keep the config and the counters.
    pub fn stop(&mut self) {
        self.transport.stop();
        self.running = false;
        self.started_at = None;
        self.last_health = Health::Dead(gokeys_platform::Dead::NotRunning);
        let _ = self.save_learned();
    }

    /// Whether capture is started.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// The active configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Replace the configuration and persist it. A failed write is reported in
    /// the status, not silently dropped.
    pub fn set_config(&mut self, config: Config) {
        if let Err(error) = self.try_set_config(config) {
            self.last_error = Some(error);
        }
    }

    /// Replace the configuration, failing when it cannot be persisted.
    pub fn try_set_config(&mut self, config: Config) -> Result<(), String> {
        self.try_write_config(config, true)
    }

    /// Persist a write the tap thread already applied to the engine.
    ///
    /// The toggle chord changes the engine on the hot path and queues the
    /// document write, and a second press can land before that write is drained:
    /// this never puts a language back into the engine. Every OTHER setting is
    /// still pushed — a write merges what another writer put in `config.json`,
    /// and a method or charset that reaches only the document is a menu that
    /// says VNI while the engine types Telex (`verifier #326` p1).
    fn mirror_config(&mut self, config: Config) -> Result<(), String> {
        self.try_write_config(config, false)
    }

    /// Write the document and push the result to the engine.
    ///
    /// The LANGUAGE in the engine wins, unless this write really changes it.
    /// Two cases need that rule:
    ///
    /// * a write the tap makes after a chord (`mirror_config`): the engine
    ///   already holds the new mode, and a queued copy must not put the old one
    ///   back;
    /// * a save that copies the config before writing it: a chord that lands
    ///   during the write would otherwise be undone when the save finishes
    ///   (`verifier #326` item 3 — a lost switch).
    ///
    /// Every OTHER setting in the written (merged) config is pushed as it is:
    /// a method the window changed is a method the engine must use, even when
    /// no language travels with it (`verifier #326`, the p1 must-fix).
    ///
    /// The CHARSET follows the same rule, because a per-app restore changes it
    /// on the tap thread too: a toggle made in app A (Unicode) whose write is
    /// drained after app B (TCVN3) came forward used to give B Unicode, and the
    /// menu showed the document's TCVN3 — B typed the wrong characters and
    /// nothing said so (`verifier #342` q1, q2). The engine's charset wins,
    /// unless this write is what changes it: either it asks for another charset,
    /// or the merge brought one from disk that the daemon had not read.
    ///
    /// `language_is_instruction` is false for the tap's own write: there the
    /// language is the engine's, stated back to the document, never a request.
    fn try_write_config(
        &mut self,
        config: Config,
        language_is_instruction: bool,
    ) -> Result<(), String> {
        if config.schema_version > SCHEMA_VERSION {
            return Err(format!(
                "config schema {} is newer than this daemon ({SCHEMA_VERSION})",
                config.schema_version
            ));
        }
        // What the file says after this change, not this daemon's whole copy:
        // another writer may have changed settings it never read (the window
        // finished the move from the old app, say), and they stay (`#271` 3).
        let previous = self.config.clone();
        let explicit_language = language_is_instruction && config.language != previous.language;
        let next = match &self.config_path {
            Some(path) => {
                let merged = config_file::save_over(path, &self.config_base, &config)
                    .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
                self.config_base = merged.clone();
                merged
            }
            None => {
                self.config_base = config.clone();
                config
            }
        };
        // The merge is what makes a charset change "someone else's decision": a
        // window save that carries the charset it read is a copy, not a request.
        let explicit_encoding = next.encoding != previous.encoding;
        let launch_at_login_changed = previous.launch_at_login != next.launch_at_login;
        let remembered = (previous.language != next.language || previous.encoding != next.encoding)
            .then(|| self.host.current_app().cloned())
            .flatten();
        // A write that keeps the mode is not a mode change: this save carries
        // the language it read before it started, so a chord that fired since
        // must not be overwritten by it. A write that really changes the mode —
        // the menu, the window, the CLI asking for the other one — keeps its own.
        self.config = next.clone();
        // Turning learning off drops what the processor holds, and turning it on
        // starts from the file. Both happen under the lock of the push, so nothing
        // learned around it is lost.
        let was_learning = self.learning();
        let learns = next.smart_typing && next.learn_typing;
        let kept = (learns && !was_learning).then(|| self.host.load_learned());
        let mut last = None;
        {
            // One processor lock covers the engine's language, the decision and
            // the push, so a press cannot slip between them.
            let mut processor = lock_processor(self.processor.handle());
            let mut pushed = next.clone();
            pushed.language = if explicit_language {
                next.language
            } else {
                processor.engine().config().language
            };
            pushed.encoding = if explicit_encoding {
                next.encoding
            } else {
                processor.engine().config().encoding
            };
            // The document states the mode too, and the menu, the window and the
            // icon draw it: an older copy would contradict the engine, and the
            // next save would push it back.
            self.config.language = pushed.language;
            self.config.encoding = pushed.encoding;
            // A push resets the engine, so an equal config is not pushed: every
            // save would otherwise end the word in flight.
            if *processor.engine().config() != pushed {
                if was_learning && !learns {
                    last = unsaved(&mut processor);
                }
                processor.set_config(pushed);
            }
            if let Some(kept) = kept {
                processor.set_learned(kept);
            }
        }
        if let Some(last) = last {
            let _ = self.write_learned(&last);
        }
        let next = self.config.clone();
        self.transport.set_config(next.clone());
        if launch_at_login_changed {
            self.push_launch_at_login();
        }
        // A language or charset change through the menu, the window or the CLI
        // is remembered for the app being typed into (`OnInputMethodChanged` /
        // `OnTableCodeChange` in the legacy app).
        if let Some(app) = remembered {
            let config = self.config.clone();
            match self.host.remember(&app, &config) {
                // The processor holds its own copy of the table, and the next
                // app switch decides from it: without this push, leaving and
                // coming back would restore the language from before the change.
                Ok(true) => self.push_apps(),
                Ok(false) => {}
                Err(error) => self.last_error = Some(format!("cannot write apps.json: {error}")),
            }
        }
        Ok(())
    }

    /// Replace the macro table the engine expands and write `macros.json`.
    pub fn set_macros(&mut self, macros: MacroTable) -> Result<(), String> {
        self.host
            .set_macros(macros)
            .map_err(|error| format!("cannot write macros.json: {error}"))?;
        self.push_macros();
        Ok(())
    }

    /// Record one app's entry and write `apps.json`.
    pub fn set_app(&mut self, app: &AppId, entry: AppEntry) -> Result<(), String> {
        self.host.set_app(app, entry).map_err(apps_write_error)?;
        self.push_apps();
        Ok(())
    }

    /// Forget one app and write `apps.json`.
    pub fn remove_app(&mut self, app: &AppId) -> Result<(), String> {
        self.host
            .remove_app(app)
            .map_err(|error| format!("cannot write apps.json: {error}"))?;
        self.push_apps();
        Ok(())
    }

    /// Re-read the config from disk.
    pub fn reload(&mut self) -> Result<(), String> {
        let Some(path) = self.config_path.clone() else {
            return Err("this daemon has no config file".to_owned());
        };
        let config = config_file::load(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        self.try_set_config(config)
    }

    /// The appearance the two icon settings ask for.
    ///
    /// Pure in the config, so the settings that drive the menu bar and the Dock
    /// can be proven to change something without AppKit (`#66` item 11).
    pub fn appearance(&self) -> host::Appearance {
        host::Appearance::from_config(&self.config)
    }

    /// The full check-mark state the macOS status item draws.
    ///
    /// The single place it is built, used by both `DaemonMenu::state` and the
    /// menu-parity tests, so the menu cannot drift from the daemon.
    #[cfg(target_os = "macos")]
    pub fn menu_state(&self) -> gokeys_macos::MenuState {
        gokeys_macos::MenuState {
            language: self.config.language,
            method: self.config.method,
            encoding: self.config.encoding,
            spell_checking: self.config.spell_checking,
            use_macro: self.config.use_macro,
            use_smart_switch_key: self.config.use_smart_switch_key,
            show_icon_on_dock: self.config.show_icon_on_dock,
            gray_icon: self.config.gray_icon,
            launch_at_login: self.config.launch_at_login,
            convert_chord: hotkey::Chord::from_packed(self.config.convert_hotkey)
                .map(hotkey::Chord::label),
        }
    }

    /// The status snapshot the UI renders.
    pub fn status(&self) -> Status {
        let mut stats = self.transport.stats();
        let counters = lock_processor(self.processor.handle()).counters();
        // The engine is where a macro expands and where the language flips, so the
        // two counters the window shows come from there, not from the transport.
        stats.macros_expanded = counters.macros_expanded;
        stats.language_switches = counters.language_switches;
        let dropped = stats.dropped.saturating_add(self.processor.dropped());
        Status {
            health: self.transport.health(),
            permission: self.transport.permission(),
            language: self.config.language,
            method: self.config.method,
            encoding: self.config.encoding,
            foreground_app: self.foreground_app.clone(),
            stats,
            counters,
            dropped,
            last_error: self
                .last_error
                .clone()
                .or_else(|| self.transport.last_error()),
            problems: self.host.notes().to_vec(),
            notices: self.host.notices().to_vec(),
            current_app: self.host.current_app().cloned(),
            excluded: lock_processor(self.processor.handle()).is_excluded(),
            macros: self.host.macros().len(),
            paused_by_engine: self.paused_by_engine.clone(),
        }
    }

    /// The status a [`Request::Status`] is answered with: the grants are asked
    /// for first, once.
    ///
    /// The socket answers from the moment it is bound, which is before this
    /// process has asked for its grants, and the window's launch reads the first
    /// answer it gets to choose between Settings and the permission step. Until
    /// the transport is asked it reports its own default, `Permission::Missing`
    /// — a code that names a grant the person must give — so a launch after an
    /// update, when the grant is fine and only the entry is new, would open the
    /// permission list for a working install (`#495`). Asking here is harmless
    /// when everything is granted, and it is the ask the startup path makes a
    /// moment later either way; the answer is therefore never the default, and
    /// nothing about the startup order has to stay right for that to hold.
    fn answer_status(&mut self) -> Status {
        if !self.asked {
            self.request_permission();
        }
        self.status()
    }

    /// Record (or clear) the other app whose engine keeps goKeys paused.
    ///
    /// Called by the capture loop, which is where the probe lives: the status
    /// then cannot claim a pause that nothing enforces.
    pub fn set_paused_by_engine(&mut self, name: Option<String>) {
        self.paused_by_engine = name;
    }

    /// Feed a captured key to the engine without injecting (trace/debug).
    pub fn feed(&mut self, key: Key) -> Edit {
        lock_processor(self.processor.handle()).feed(key)
    }

    /// Read the engine without holding the lock past the call.
    pub fn with_engine<R>(&self, f: impl FnOnce(&Engine) -> R) -> R {
        f(lock_processor(self.processor.handle()).engine())
    }

    /// The transport, for health probes.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// The transport, mutable, so a caller can request or reset permission.
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Ask the transport to re-arm its tap now: the menu's **Re-arm tap**.
    ///
    /// The request is asynchronous (`docs/01-liveness.md` §6 rule 8): the answer
    /// is never "the tap is up", it is the *observed* status after asking, so a
    /// caller can only report what the transport says.
    pub fn rearm(&mut self) -> Status {
        self.transport.rearm();
        // The answer is what the transport says now, never a cached claim, and
        // the poll publishes the change the same as for any other transition.
        self.status()
    }

    /// Ask the OS for every grant this transport needs, showing its prompts.
    ///
    /// This is rule 5's production caller: without it the permission prompts only
    /// existed behind the settings window, so a first run stayed silently
    /// capture-less until the person found the pane themselves.
    pub fn request_permission(&mut self) -> Status {
        self.transport.request_permission();
        // From here on the transport has an answer, not its default.
        self.asked = true;
        self.status()
    }

    /// The event bus the UI subscribes to.
    pub fn events(&self) -> &EventBus {
        &self.events
    }

    /// Subscribe to daemon events.
    pub fn subscribe(&self) -> Subscription {
        self.events.subscribe()
    }

    /// Tell the daemon that `app` is now frontmost, as the tap does.
    ///
    /// The processor makes the per-app decision on the hot path (so the first
    /// key is already in the right mode) and queues what the daemon must write;
    /// this mirrors the decision into the document and publishes the event.
    pub fn note_app(&mut self, app: &AppId) -> Event {
        self.foreground_app = Some(app.clone());
        lock_processor(self.processor.handle()).note_app(app);
        // The engine may now use the app's language and charset; take that copy.
        let (language, encoding) = {
            let processor = lock_processor(self.processor.handle());
            (
                processor.engine().config().language,
                processor.engine().config().encoding,
            )
        };
        self.config.language = language;
        self.config.encoding = encoding;
        self.host.note_current(app);
        self.drain_host_events();
        let event = Event::ForegroundAppChanged {
            app: app.clone(),
            language: Some(language),
        };
        self.events.publish(event.clone());
        event
    }

    /// Record the frontmost application and emit the event that carries the
    /// smart-switch decision to the UI.
    pub fn note_foreground_app(&mut self, app: AppId) -> Event {
        self.note_app(&app)
    }

    /// Take the processed keys collected since the last call.
    ///
    /// The CLI uses this for `run --verbose`; the settings window can use it for
    /// a conversion trace. The log is bounded, so an unread trace never grows.
    pub fn take_traces(&mut self) -> Vec<TraceFrame> {
        std::mem::take(&mut self.trace_log)
    }

    /// Publish state changes and drain the conversion trace.
    ///
    /// The run loop calls this once a second; it is also what makes the health
    /// and permission transitions visible to a subscribed UI. Returns how many
    /// events were published.
    pub fn poll(&mut self) -> usize {
        let mut published = 0;

        // The tap thread queues what it must not do itself: remember a language
        // toggle for the current app, convert the clipboard, write a newly seen
        // app. This is where that work happens.
        published += self.drain_host_events();
        self.keep_learned(Instant::now());

        while let Ok(frame) = self.trace.try_recv() {
            self.events.publish(Event::Keystroke {
                key: frame.key,
                outcome: frame.outcome,
            });
            self.trace_log.push(frame);
            published += 1;
        }
        if self.trace_log.len() > TRACE_LOG_CAPACITY {
            let excess = self.trace_log.len() - TRACE_LOG_CAPACITY;
            self.trace_log.drain(..excess);
        }

        let health = self.transport.health();
        if health != self.last_health {
            self.last_health = health.clone();
            // Secure Input takes the keyboard for another app: the sentence
            // being typed ends there, and nothing reaches the processor to say
            // so (`gokeys-macos` probes it on the watchdog tick). Smart typing's
            // sentence is dropped here, off the hot path.
            // Secure Input takes the keyboard for another app: the sentence
            // being typed ends there, and nothing reaches the processor to say
            // so. `note_secure_input` drops it (and stops smart typing until the
            // keyboard comes back), off the hot path.
            self.processor.note_secure_input(matches!(
                health,
                Health::Degraded(gokeys_platform::Degraded::SecureInput(_))
            ));
            self.events.publish(Event::HealthChanged(health));
            published += 1;
        }
        let permission = self.transport.permission();
        if permission != self.last_permission {
            self.last_permission = permission;
            self.events.publish(Event::PermissionChanged(permission));
            published += 1;
        }
        let app = self.transport.foreground_app();
        if app != self.foreground_app {
            self.foreground_app = app.clone();
            if let Some(app) = app {
                self.events.publish(Event::ForegroundAppChanged {
                    app,
                    language: None,
                });
                published += 1;
            }
        }
        published
    }

    /// Bind the calling thread as the one the tap wakes when it queues work.
    ///
    /// The run loop calls this once, on its own thread: [`Processor::queue`]
    /// unparks it, and the loop's `park_timeout` waits on it. Without the pair
    /// the loop sleeps a whole tick after every toggle, and a switch the person
    /// cannot see land looks like one that never happened.
    pub fn wake_here(&self) {
        let thread = Arc::new(std::thread::current());
        lock_processor(self.processor.handle()).wake_run_loop(thread);
    }

    /// Poll, and say whether the mode changed — the moment the icon must be
    /// redrawn.
    ///
    /// Every path to a language change ends in `self.config.language`: the
    /// toggle chord's queued event, a menu or window write over IPC, and a
    /// per-app restore. One comparison covers all three, and the icon follows
    /// the document instead of a one-second timer.
    ///
    /// The caller does the waiting (`park_timeout` **outside** the lock, or a
    /// status request would block behind a sleeping run loop).
    pub fn poll_language_changed(&mut self) -> bool {
        let before = self.config.language;
        self.poll();
        self.config.language != before
    }

    /// One IPC request. The whole command surface lives here so the socket
    /// server stays a transport detail.
    pub fn handle(&mut self, request: Request) -> Response {
        // Fold in what the tap thread queued first. Otherwise a settings change
        // that arrives within one poll interval of an app switch is applied to a
        // daemon that has not yet adopted the new app's language, and the two
        // disagree until the next switch (`verifier #92` item 5).
        self.drain_host_events();
        match request {
            Request::Status => Response::Status(self.answer_status()),
            Request::GetConfig => Response::Config(self.config.clone()),
            Request::SetConfig(config) => {
                // A chord that names a key with no Control, Option or Command
                // can never fire (`hotkey::Chord::from_packed`): storing it
                // would show a shortcut in the window that the tap ignores, so
                // the save succeeds with the legacy "no chord" instead of
                // refusing. Both windows — the toggle, the convert — and the
                // config loaded at start go through the same decode, so the
                // file, the menu label and the tap agree.
                let config = Config {
                    switch_key_status: hotkey::sanitize(config.switch_key_status),
                    convert_hotkey: hotkey::sanitize(config.convert_hotkey),
                    ..config
                };
                match self.try_set_config(config) {
                    Ok(()) => Response::Config(self.config.clone()),
                    Err(error) => Response::Error(IpcError::Rejected(error)),
                }
            }
            Request::SetMethod(method) => {
                let mut config = self.config.clone();
                config.method = method;
                self.rewrite_config(config)
            }
            Request::SetEncoding(encoding) => {
                let mut config = self.config.clone();
                config.encoding = encoding;
                self.rewrite_config(config)
            }
            Request::SetLanguage(language) => {
                let mut config = self.config.clone();
                config.language = language;
                self.rewrite_config(config)
            }
            Request::Reload => match self.reload() {
                Ok(()) => Response::Config(self.config.clone()),
                Err(error) => Response::Error(IpcError::Rejected(error)),
            },
            Request::ResetPermission => match self.transport.reset_permission() {
                Ok(permission) => {
                    self.last_permission = permission;
                    self.last_health = self.transport.health();
                    self.asked = true;
                    Response::Status(self.status())
                }
                Err(error) => Response::Error(IpcError::Rejected(error.to_string())),
            },
            Request::GetLearned => self.learned_words(),
            Request::ForgetLearned(word) => self.forget_learned(&word),
            Request::ClearLearned => self.clear_learned(),
            Request::GetMacros => Response::Macros(self.host.macros().clone()),
            Request::SetMacros(macros) => match self.set_macros(macros) {
                Ok(()) => Response::Macros(self.host.macros().clone()),
                Err(error) => Response::Error(IpcError::Rejected(error)),
            },
            Request::SetMacro(entry) => {
                let mut macros = self.host.macros().clone();
                macros.insert(entry);
                match self.set_macros(macros) {
                    Ok(()) => Response::Macros(self.host.macros().clone()),
                    Err(error) => Response::Error(IpcError::Rejected(error)),
                }
            }
            Request::RemoveMacro(key) => {
                let mut macros = self.host.macros().clone();
                macros.remove(&key);
                match self.set_macros(macros) {
                    Ok(()) => Response::Macros(self.host.macros().clone()),
                    Err(error) => Response::Error(IpcError::Rejected(error)),
                }
            }
            Request::GetApps => Response::Apps(self.host.apps().clone()),
            Request::SetApp { app, entry } => match self.set_app(&app, entry) {
                Ok(()) => Response::Apps(self.host.apps().clone()),
                Err(error) => Response::Error(IpcError::Rejected(error)),
            },
            Request::RemoveApp(app) => match self.remove_app(&app) {
                Ok(()) => Response::Apps(self.host.apps().clone()),
                Err(error) => Response::Error(IpcError::Rejected(error)),
            },
            Request::SetApps(table) => self.replace_apps(table),
            Request::ConvertText { text, options } => Response::Converted {
                text: Some(gokeys_core::convert(&text, &options)),
                converted: true,
            },
            // Refused, not queued: this runs under the daemon lock, and the
            // conversion shows a modal alert on the main thread, which needs that
            // lock (see `pending_convert`). The socket server answers this request
            // itself, outside the lock; the menu calls `request_convert` and then
            // `run_pending_convert`.
            Request::ConvertClipboard => Response::Error(IpcError::Rejected(
                "clipboard conversion must run outside the daemon lock".to_owned(),
            )),
            // Asked for by a second instance that the person chose to replace
            // (`docs/01-liveness.md` §6 rule 11): stop capture, answer, and the
            // socket server ends the process so the new one can take the lock.
            Request::Shutdown => {
                // A deliberate exit: the job goes too, or its successor takes
                // the lock back and the second instance's takeover times out.
                self.quit();
                Response::Status(self.status())
            }
            // The socket server answers this by streaming events; a direct
            // caller gets the acknowledgement.
            Request::Subscribe => Response::Ok,
            // The window's shortcut recorder: while held, both chords stay off
            // and every key is the recorder's. It ends by itself after the
            // processor's hold timeout, so a window that dies mid-recording
            // cannot leave the toggle dead.
            Request::HoldHotkeys(hold) => {
                lock_processor(self.processor.handle()).hold_hotkeys(hold);
                Response::Ok
            }
            // The window's "Thoát VieKeys" / "Thoát OpenKey" button: ask the
            // engine that keeps capture off to leave. Which one it is comes
            // from the pause in force, never from a guess, and only a click
            // reaches this: the pause ends by itself when that engine goes.
            Request::QuitPredecessor => match quit_target(self.paused_by_engine.as_deref()) {
                QuitTarget::OpenKey => quit_openkey(),
                QuitTarget::Predecessor => {
                    if crate::predecessor::quit_engine() {
                        Response::Ok
                    } else {
                        Response::Error(IpcError::Rejected(
                            "no VieKeys engine is running".to_owned(),
                        ))
                    }
                }
            },
        }
    }

    fn replace_apps(&mut self, table: AppTable) -> Response {
        // Only the table: re-reading the documents here would forget which app
        // is in front and every problem line already shown (`verifier #92`).
        if let Err(error) = self.host.replace_apps(table) {
            return Response::Error(IpcError::Rejected(apps_write_error(error)));
        }
        self.push_apps();
        Response::Apps(self.host.apps().clone())
    }

    /// Drain what the tap thread queued and act on it off the hot path.
    ///
    /// A language toggle is remembered for the current app, the quick-convert
    /// chord only QUEUES the conversion (`pending_convert`; the alert it shows
    /// must not run under this lock), and a first-sight app is written once.
    /// Returns how many events were handled.
    pub fn drain_host_events(&mut self) -> usize {
        let mut handled = 0;
        while let Ok(event) = self.host_events.try_recv() {
            handled += 1;
            self.handle_host_event(event);
        }
        handled
    }

    fn handle_host_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::Language {
                app,
                language,
                encoding,
            } => {
                // What came from the processor is mirrored and saved, never
                // pushed back: the engine is the truth. Another press, or an
                // app switch, may have moved it since this event was queued, so
                // the document copies the engine as it is NOW (`mirror_config`);
                // writing the queued value back through `try_set_config` would
                // put an older mode into a newer engine and the next press would
                // start from the wrong side.
                let current = lock_processor(self.processor.handle())
                    .engine()
                    .config()
                    .language;
                let mut config = self.config.clone();
                config.language = current;
                if let Err(error) = self.mirror_config(config) {
                    // The switch is real even when the file cannot take it.
                    self.config.language = current;
                    self.last_error = Some(error);
                }
                self.events.publish(Event::LanguageChanged(current));
                // The app's entry records the switch that was made in it, with
                // the mode it produced — not the mode the daemon happens to be
                // on when the queue drains.
                self.remember_switch(app.as_ref(), language, encoding, false);
            }
            HostEvent::QuickConvert => {
                // Queued, not done: this runs under the daemon lock (the tap
                // thread's poll, or a menu command), and the conversion shows a
                // modal alert on the main thread, which needs that lock for its
                // menu timer. See `pending_convert`.
                self.pending_convert = true;
            }
            HostEvent::AppEntered {
                app,
                language,
                encoding,
                excluded,
                recorded,
            } => self.app_entered(&app, language, encoding, excluded, recorded),
        }
    }

    /// Take the per-app decision the processor made on the tap thread.
    ///
    /// This is the real path: the tap calls the processor, never this daemon
    /// (`#66` item 1). Everything the switch decided — the mode in force, the
    /// exclusion, and whether the app was recorded at first sight — arrives here
    /// and is mirrored into the document and `apps.json`; without it the next
    /// config write would push the previous app's language back into the engine.
    fn app_entered(
        &mut self,
        app: &AppId,
        language: Language,
        encoding: Encoding,
        _excluded: bool,
        recorded: bool,
    ) {
        self.foreground_app = Some(app.clone());
        self.host.note_current(app);
        let changed = self.config.language != language || self.config.encoding != encoding;
        self.config.language = language;
        self.config.encoding = encoding;

        if recorded {
            // The processor already recorded the entry in its own copy; write
            // the same entry here, then hand the merged table back to it.
            let entry = AppEntry::recording(language, encoding);
            if let Err(error) = self.host.set_app(app, entry) {
                self.last_error = Some(format!("cannot write apps.json: {error}"));
            }
            self.push_apps();
        }
        if changed {
            self.events.publish(Event::LanguageChanged(language));
            // The per-app restore moved the mode: the icon states the mode the
            // person is in, so it moves with it instead of on the next tick.
            refresh_menu_bar();
        }
        self.events.publish(Event::ForegroundAppChanged {
            app: app.clone(),
            language: Some(language),
        });
        // An excluded app is a state, not a fault: `Status.excluded` says so
        // while it is true, and a problem line would outlive the switch and fill
        // the menu with one warning per excluded app ever visited.
    }

    /// Remember the state for the app the switch was made in.
    ///
    /// The app comes from the event, not from the daemon's idea of the
    /// frontmost app: the queue can be drained after the person has moved on,
    /// and then `current_app` names the wrong app. `None` (an event queued
    /// before any app was known) falls back to the last real app, which is the
    /// state a change made in our own window has always been remembered for.
    fn remember_switch(
        &mut self,
        app: Option<&AppId>,
        language: Language,
        encoding: Encoding,
        from_engine: bool,
    ) {
        let app = match app {
            Some(app) => app.clone(),
            None => match self.host.current_app().cloned() {
                Some(app) => app,
                None => return,
            },
        };
        // The entry stores the language and charset as they were when the switch
        // fired; `from_engine` says the pair is the engine's own state, which is
        // what a menu or window change leaves behind.
        let (language, encoding) = if from_engine {
            let config = lock_processor(self.processor.handle());
            let in_force = config.engine().config();
            (in_force.language, in_force.encoding)
        } else {
            (language, encoding)
        };
        let entry = crate::apps::AppEntry {
            language: Some(language),
            encoding: Some(encoding),
            excluded: false,
        };
        match self.host.set_app(&app, entry) {
            Ok(()) => {
                self.push_apps();
                self.events.publish(Event::ForegroundAppChanged {
                    app,
                    language: Some(language),
                });
            }
            Err(error) => self.last_error = Some(format!("cannot write apps.json: {error}")),
        }
    }

    fn rewrite_config(&mut self, config: Config) -> Response {
        match self.try_set_config(config) {
            Ok(()) => Response::Config(self.config.clone()),
            Err(error) => Response::Error(IpcError::Rejected(error)),
        }
    }
}

/// Redraw the menu bar now, from any thread. A no-op where there is no menu.
pub fn refresh_menu_bar() {
    #[cfg(target_os = "macos")]
    gokeys_macos::menu::refresh_soon();
}

/// Lock a daemon shared between the run loop and socket connections.
pub fn lock_daemon<T: Transport>(daemon: &Arc<Mutex<Daemon<T>>>) -> MutexGuard<'_, Daemon<T>> {
    daemon
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The engine the window's "quit" button should ask to leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QuitTarget {
    /// The legacy OpenKey app, quit with its own polite terminate.
    OpenKey,
    /// The engine of the app these names replaced, quit through its lock.
    Predecessor,
}

/// Which engine a click on the pause notice names.
///
/// The pause in force is the only source: OpenKey and the replaced app's engine
/// pause capture with those exact names (`main::other_engine`), so a button that
/// shows "Thoát OpenKey" quits OpenKey and nothing else.
fn quit_target(paused_by: Option<&str>) -> QuitTarget {
    match paused_by {
        Some("OpenKey") => QuitTarget::OpenKey,
        _ => QuitTarget::Predecessor,
    }
}

/// Ask the running OpenKey app to quit, for the window's own button.
///
/// That is `-[NSRunningApplication terminate]`, the ordinary quit request, so it
/// saves and closes as if the person had chosen its Quit. Only a click gets
/// here: goKeys never quits another app on its own initiative, and this never
/// sends a signal.
fn quit_openkey() -> Response {
    #[cfg(target_os = "macos")]
    {
        if gokeys_macos::openkey::ask_openkey_to_quit() {
            Response::Ok
        } else {
            Response::Error(IpcError::Rejected("no OpenKey is running".to_owned()))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Response::Error(IpcError::Rejected("OpenKey is a macOS app".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    use gokeys_core::{Code, Platform};
    use gokeys_platform::testing::FakeTransport;
    use gokeys_platform::{Dead, Injector, NullTransport};

    fn config() -> Config {
        Config::legacy_defaults(Platform::MacOs)
    }

    #[test]
    fn every_problem_the_daemon_raises_is_one_vietnamese_sentence_for_the_person() {
        // `Status.problems` reaches the window unchanged, so the daemon owns the
        // wording: no raw error, no path, no English prefix to match on. Every
        // path below really fails, and the sentence it files is checked.
        let dir = std::env::temp_dir().join(format!("gokeys-wording-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");

        // 1. A damaged document, quarantined beside the good one.
        std::fs::write(dir.join("apps.json"), b"{ not json").expect("write");
        let mut daemon = Daemon::new(FakeTransport::new(), config())
            .with_launch_agents(None)
            .with_host_dir(dir.clone());

        // 2. A legacy import whose config path cannot be written.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"not a directory").expect("blocker");
        let import = legacy_import::LegacyImport {
            config: Some(config()),
            macros: MacroTable::new(),
            apps: AppTable::new(),
        };
        daemon.apply_legacy_import(&import, &blocker.join("config.json"));

        // 3. A quick convert with nothing on the clipboard.
        daemon.note_clipboard_outcome(&clipboard::ConvertOutcome::NothingToConvert);

        let problems = daemon.status().problems;
        assert!(problems.len() >= 3, "every failure is filed: {problems:?}");
        for text in &problems {
            problems::wording_is_for_the_person(text).unwrap_or_else(|why| panic!("{why}"));
        }
        assert!(
            problems
                .iter()
                .any(|text| text == problems::LEGACY_SETTINGS_UNSAVED),
            "{problems:?}"
        );
        assert!(
            problems
                .iter()
                .any(|text| text == problems::CLIPBOARD_EMPTY),
            "{problems:?}"
        );
        // And nothing in the list names the files or repeats the io error.
        for text in &problems {
            assert!(
                !text.contains(&dir.to_string_lossy().into_owned()),
                "{text}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_legacy_import_keeps_its_notes_and_is_not_claimed() {
        // `verifier #92` item 3: the import re-read the documents through
        // `Host::load`, which threw away the "not saved" notes, announced success
        // anyway, and let the caller write the done marker — so a failed import
        // was lost and never retried.
        let dir = std::env::temp_dir().join(format!("gokeys-import-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let mut daemon = Daemon::new(FakeTransport::new(), config())
            .with_launch_agents(None)
            .with_host_dir(dir.clone());

        let legacy = Config {
            method: gokeys_core::Method::Vni,
            ..config()
        };
        let import = legacy_import::LegacyImport {
            config: Some(legacy.clone()),
            macros: MacroTable::new(),
            apps: AppTable::new(),
        };
        // A config path that cannot be written: its parent is a regular file,
        // so even `create_dir_all` fails (a missing directory would be created).
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"not a directory").expect("blocker");
        let unwritable = blocker.join("config.json");
        daemon.apply_legacy_import(&import, &unwritable);

        let status = daemon.status();
        assert!(
            status
                .problems
                .iter()
                .any(|line| line == problems::LEGACY_SETTINGS_UNSAVED),
            "the failure is kept, as the sentence for a person: {:?}",
            status.problems
        );
        assert!(
            !status
                .notices
                .iter()
                .any(|line| line == problems::LEGACY_IMPORTED),
            "a failed import is not announced as a success: {:?}",
            status.notices
        );
        assert!(
            !dir.join(legacy_import::IMPORT_MARKER).exists(),
            "a failed import writes no marker, so the next start retries"
        );

        // And a saved import does: one marker per import, written by the daemon.
        let import = legacy_import::LegacyImport {
            config: Some(legacy),
            macros: MacroTable::new(),
            apps: AppTable::new(),
        };
        let writable = dir.join("config.json");
        daemon.apply_legacy_import(&import, &writable);
        assert!(
            dir.join(legacy_import::IMPORT_MARKER).exists(),
            "a saved import is recorded so the next start does not repeat it"
        );

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_login_item_outcome_is_filed_by_kind_not_by_its_wording() {
        // `verifier #92` item 2: the failure text begins with the success text,
        // so filing by prefix put a launchd failure in the notices and the user
        // never saw it.
        let dir = std::env::temp_dir().join(format!("gokeys-login-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let mut daemon = Daemon::new(FakeTransport::new(), config())
            .with_launch_agents(None)
            .with_host_dir(dir.clone());

        daemon.file_login_item_outcome(&host::LoginItemOutcome::RegisteredWithoutLaunchd(
            "start at login written, but launchd was not told: no gui domain".to_owned(),
        ));
        let status = daemon.status();
        assert!(
            status
                .problems
                .iter()
                .any(|line| line.contains("launchd was not told")),
            "a launchd failure is a problem: {:?}",
            status.problems
        );
        assert!(
            !status
                .notices
                .iter()
                .any(|line| line.contains("launchd was not told")),
            "and not a notice: {:?}",
            status.notices
        );

        daemon.file_login_item_outcome(&host::LoginItemOutcome::Registered(
            "start at login written and registered".to_owned(),
        ));
        let status = daemon.status();
        assert!(
            status
                .notices
                .iter()
                .any(|line| line.contains("registered")),
            "a registration is information: {:?}",
            status.notices
        );
        assert!(
            !status
                .problems
                .iter()
                .any(|line| line.contains("registered")),
            "and not a problem: {:?}",
            status.problems
        );

        let _ = std::fs::remove_dir_all(dir);
    }

    #[derive(Default)]
    struct RecordingInjector {
        edits: Arc<StdMutex<Vec<Edit>>>,
    }

    impl Injector for RecordingInjector {
        fn apply(&mut self, edit: &Edit) -> bool {
            self.edits
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(edit.clone());
            true
        }

        fn replay(&mut self, _key: Key) -> bool {
            true
        }
    }

    #[test]
    fn status_reflects_the_config() {
        let daemon = Daemon::new(NullTransport, config());
        let status = daemon.status();
        assert_eq!(status.method, daemon.config().method);
        assert_eq!(status.encoding, daemon.config().encoding);
        assert_eq!(status.language, Language::Vietnamese);
        assert_eq!(status.permission, Permission::Missing);
        assert!(matches!(status.health, Health::Dead(Dead::NotRunning)));
    }

    #[test]
    fn a_pause_for_the_old_engine_is_named_for_the_windows_notice() {
        let mut daemon = Daemon::new(NullTransport, config());
        assert_eq!(daemon.status().paused_by_engine, None);
        // The capture loop is the writer; the window reads the name and offers
        // its "Thoát VieKeys" action beside the sentence.
        daemon.set_paused_by_engine(Some("VieKeys".to_owned()));
        assert_eq!(daemon.status().paused_by_engine.as_deref(), Some("VieKeys"));
        daemon.set_paused_by_engine(None);
        assert_eq!(daemon.status().paused_by_engine, None);
    }

    #[test]
    fn config_changes_survive_and_reach_the_transport() {
        let mut daemon = Daemon::new(FakeTransport::new(), Config::default());
        let vni = Config {
            method: Method::Vni,
            encoding: Encoding::Tcvn3,
            ..Config::default()
        };
        daemon.set_config(vni.clone());
        assert_eq!(daemon.status().method, Method::Vni);
        assert_eq!(daemon.status().encoding, Encoding::Tcvn3);
        assert_eq!(
            daemon.transport().applied_config().map(|c| c.method),
            Some(Method::Vni)
        );
        // The engine was reconfigured too: the same key sequence now follows
        // VNI, where `a1` is the tone mark.
        let _ = daemon.feed(Key::new(Code::Char('a')));
        let edit = daemon.feed(Key::new(Code::Char('1')));
        assert_eq!(daemon.config().method, Method::Vni);
        assert!(edit.is_consumed(), "VNI `a1` rewrites the word: {edit:?}");
    }

    #[test]
    fn a_missing_permission_is_reported_with_its_reason_not_fatal() {
        let mut daemon = Daemon::new(
            FakeTransport::with_permission(Permission::StaleEntry),
            config(),
        );
        let error = daemon.start().expect_err("capture must not start");
        assert_eq!(error, TransportError::Permission(Permission::StaleEntry));
        let status = daemon.status();
        assert_eq!(status.permission, Permission::StaleEntry);
        assert_eq!(
            status.health,
            Health::Dead(Dead::Permission(Permission::StaleEntry))
        );
        assert!(!daemon.is_running());
    }

    #[test]
    fn keys_flow_from_the_transport_through_the_engine_to_the_injector() {
        let injector = RecordingInjector::default();
        let edits = Arc::clone(&injector.edits);
        let mut daemon = Daemon::with_injector(FakeTransport::new(), config(), Box::new(injector));
        daemon.start().expect("capture starts");

        let engine_expected = {
            let mut engine = Engine::new(config());
            let _ = engine.feed(Key::new(Code::Char('a')));
            engine.feed(Key::new(Code::Char('s')))
        };

        let first = daemon
            .transport_mut()
            .press(Key::new(Code::Char('a')))
            .expect("processor installed");
        let second = daemon
            .transport_mut()
            .press(Key::new(Code::Char('s')))
            .expect("processor installed");

        assert_eq!(first, gokeys_platform::Disposition::PassThrough);
        let recorded = edits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if engine_expected.is_consumed() {
            assert_eq!(second, gokeys_platform::Disposition::Consumed);
            assert_eq!(recorded.last(), Some(&engine_expected));
            assert_eq!(daemon.status().counters.posted, 1);
        } else {
            assert_eq!(second, gokeys_platform::Disposition::PassThrough);
            assert!(recorded.is_empty());
        }
        assert_eq!(daemon.status().counters.keys, 2);
    }

    /// A transport that answers the re-arm request and reports a healthy tap
    /// only after it has been asked (the menu's Re-arm action, rule 8).
    struct Rearming {
        rearms: Arc<std::sync::atomic::AtomicU32>,
        healthy: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Transport for Rearming {
        fn start(&mut self) -> Result<(), TransportError> {
            Ok(())
        }
        fn stop(&mut self) {}
        fn health(&self) -> Health {
            if self.healthy.load(std::sync::atomic::Ordering::SeqCst) {
                Health::Healthy
            } else {
                Health::Dead(Dead::TapDisabled)
            }
        }
        fn permission(&self) -> Permission {
            Permission::Granted
        }
        fn rearm(&mut self) {
            self.rearms
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.healthy
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn asking_for_the_grants_reaches_the_transport_and_returns_its_answer() {
        // Rule 5's production caller: the daemon is what shows the OS prompts,
        // and the status it returns is the transport's answer, not a guess.
        let mut daemon = Daemon::new(
            FakeTransport::with_permission(Permission::Missing),
            config(),
        );
        assert_eq!(daemon.transport().request_calls(), 0);
        let status = daemon.request_permission();
        assert_eq!(
            daemon.transport().request_calls(),
            1,
            "the OS prompts were asked for once"
        );
        assert_eq!(
            status.permission,
            Permission::Missing,
            "the report is the transport's"
        );
    }

    #[test]
    fn the_first_status_a_socket_answers_is_a_probe_not_the_default() {
        // `#495`: the socket starts answering as soon as it is bound, which is
        // before the process has asked for its grants, and a launch reads the
        // first answer it gets to choose between Settings and the permission
        // step. The transport's answer before it is asked is its own default —
        // `missing` — so a launch after an update would open the permission
        // list for a grant that is fine.
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        assert_eq!(daemon.transport().request_calls(), 0, "nothing has asked");
        let Response::Status(first) = daemon.handle(Request::Status) else {
            panic!("a status request answers with a status");
        };
        assert_eq!(
            daemon.transport().request_calls(),
            1,
            "the first answer asks the transport before it reports"
        );
        assert_eq!(first.permission, Permission::Granted);
        // A window polls every tick: the next answers are the record, not
        // another ask for the grants.
        let Response::Status(second) = daemon.handle(Request::Status) else {
            panic!("a status request answers with a status");
        };
        assert_eq!(second.permission, Permission::Granted);
        assert_eq!(
            daemon.transport().request_calls(),
            1,
            "asked once, then answered from what was recorded"
        );
    }

    #[test]
    fn the_re_arm_action_asks_the_transport_and_reports_what_it_observed() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

        let rearms = Arc::new(AtomicU32::new(0));
        let healthy = Arc::new(AtomicBool::new(false));
        let mut daemon = Daemon::new(
            Rearming {
                rearms: Arc::clone(&rearms),
                healthy: Arc::clone(&healthy),
            },
            config(),
        );
        assert_eq!(daemon.status().health, Health::Dead(Dead::TapDisabled));
        let after = daemon.rearm();
        assert_eq!(
            rearms.load(Ordering::SeqCst),
            1,
            "the re-arm request reached the transport"
        );
        // The answer is the observed state, not "the tap is up": this transport
        // reports healthy only because it was asked.
        assert_eq!(after.health, Health::Healthy);
    }

    /// A launchd runner that records the command lines and succeeds.
    fn recorder() -> (login_item::OwnedRunner, Arc<StdMutex<Vec<Vec<String>>>>) {
        use std::os::unix::process::ExitStatusExt;

        let seen: Arc<StdMutex<Vec<Vec<String>>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let run: login_item::OwnedRunner = Arc::new(move |args: &[&str]| {
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(args.iter().map(|argument| (*argument).to_owned()).collect());
            Ok(std::process::Output {
                status: std::process::ExitStatus::from_raw(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        });
        (run, seen)
    }

    fn booted_out(seen: &Arc<StdMutex<Vec<Vec<String>>>>) -> bool {
        seen.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .any(|args| args.get(1).is_some_and(|verb| verb == "bootout"))
    }

    #[test]
    fn quit_and_shutdown_remove_the_job_so_a_quit_stays_quit() {
        // A job left loaded would have its waiting successor take the lock back
        // a moment after `Quit`, and the person's quit would look broken.
        let dir = std::env::temp_dir().join(format!("gokeys-quit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let (run, seen) = recorder();
        let mut daemon = Daemon::new(FakeTransport::new(), config())
            .with_launch_agents(Some(dir.clone()))
            .with_support_dir(Some(dir.clone()))
            .with_launchd(Some(run));

        daemon.start().expect("capture starts");
        daemon.quit();
        assert!(!daemon.is_running());
        assert!(booted_out(&seen), "Quit removes the job: {:?}", seen);

        // The same for the takeover path (`Request::Shutdown`), which is a
        // deliberate stop too.
        seen.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        daemon.start().expect("capture starts again");
        assert!(matches!(
            daemon.handle(Request::Shutdown),
            Response::Status(_)
        ));
        assert!(!daemon.is_running());
        assert!(booted_out(&seen), "a takeover removes the job: {:?}", seen);

        // A daemon nobody gave a launchd folder (a test, a bare build) must
        // never reach the real launchd.
        let (quiet_run, quiet) = recorder();
        let mut bare = Daemon::new(FakeTransport::new(), config()).with_launchd(Some(quiet_run));
        bare.quit();
        assert!(
            quiet
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty(),
            "no job was named, so launchd is not called"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_shutdown_request_stops_capture_and_answers_before_the_exit() {
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        daemon.start().expect("capture starts");
        assert!(daemon.is_running());
        match daemon.handle(Request::Shutdown) {
            Response::Status(status) => {
                assert_eq!(
                    status.health,
                    Health::Dead(Dead::NotRunning),
                    "capture stopped"
                );
            }
            other => panic!("unexpected reply {other:?}"),
        }
        assert!(!daemon.is_running());
    }

    #[test]
    fn the_counters_line_says_why_nothing_was_rewritten() {
        // An English session rewrites nothing, and the line must say so instead
        // of leaving `0` looking like a broken daemon.
        let mut english = Daemon::new(
            FakeTransport::new(),
            Config {
                language: Language::English,
                ..config()
            },
        );
        english.start().expect("capture starts");
        for character in "ab".chars() {
            english
                .transport_mut()
                .press(Key::new(Code::Char(character)))
                .expect("processor installed");
        }
        let text = diagnostics(&english.status());
        assert!(
            text.contains("2 phím đã nhận, 0 lần sửa chữ, 0 lần gửi được, 0 lỗi"),
            "{text}"
        );
        assert!(
            text.contains("chưa có từ nào cần sửa: đang ở chế độ English, hoặc gõ không dấu"),
            "the line explains its zeros: {text}"
        );

        // A Vietnamese word with a mark is rewritten, so the hint is gone.
        let mut vietnamese = Daemon::with_injector(
            FakeTransport::new(),
            config(),
            Box::new(RecordingInjector::default()),
        );
        vietnamese.start().expect("capture starts");
        for character in "aa".chars() {
            vietnamese
                .transport_mut()
                .press(Key::new(Code::Char(character)))
                .expect("processor installed");
        }
        let text = diagnostics(&vietnamese.status());
        assert!(
            text.contains("2 phím đã nhận, 1 lần sửa chữ, 1 lần gửi được, 0 lỗi"),
            "{text}"
        );
        assert!(!text.contains("chưa có từ nào cần sửa"), "{text}");

        // A refused post is not "nothing needed changing": the failure is the
        // fact, and the line must not explain it away.
        let mut refused = Daemon::new(FakeTransport::new(), config());
        refused.start().expect("capture starts");
        for character in "aa".chars() {
            refused
                .transport_mut()
                .press(Key::new(Code::Char(character)))
                .expect("processor installed");
        }
        let text = diagnostics(&refused.status());
        assert!(
            text.contains("2 phím đã nhận, 0 lần sửa chữ, 0 lần gửi được, 1 lỗi"),
            "{text}"
        );
        assert!(!text.contains("chưa có từ nào cần sửa"), "{text}");
    }

    #[test]
    fn diagnostics_carry_every_fact_the_menu_and_the_status_command_show() {
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        daemon.start().expect("capture starts");
        {
            let stats = daemon.transport_mut().stats_mut();
            stats.uptime_ms = 90_000;
            stats.observe_event(4_000);
            stats.observe_recreate(2_000);
            stats.dropped = 3;
        }
        daemon.transport_mut().set_permission(Permission::Partial);
        daemon.host_mut().note(problems::LOGIN_ITEM_FAILED);
        let text = diagnostics(&daemon.status());
        for line in [
            // The version and the protocol, then the state with its reason: a
            // bare "dead" is not a reason code (`#142` item 5).
            concat!("phiên bản    ", env!("CARGO_PKG_VERSION"), " (IPC 6,"),
            "sức khỏe     dead (no-permission)",
            "quyền        partial",
            "bộ bắt phím  enabled=true generation=1 rearms=1",
            "sự kiện cuối 4000 ms",
            "cài lại cuối 2000 ms",
            "chuyển V/E   0 lần",
            "bỏ qua       3",
            "vấn đề       Không đổi được thiết lập khởi động cùng máy.",
        ] {
            assert!(text.contains(line), "missing {line:?} from:\n{text}");
        }
        assert!(
            text.ends_with('\n'),
            "the copy ends with a newline: {text:?}"
        );
    }

    #[test]
    fn the_status_snapshot_carries_a_monotonically_advancing_last_event() {
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        daemon.start().expect("capture starts");
        daemon
            .transport_mut()
            .press(Key::new(Code::Char('a')))
            .expect("processor installed");
        let first = daemon.status().stats.last_event_ms.expect("an event");
        daemon.transport_mut().advance(500);
        daemon
            .transport_mut()
            .press(Key::new(Code::Char('b')))
            .expect("processor installed");
        let second = daemon.status().stats.last_event_ms.expect("an event");
        assert!(second > first, "{second} must advance past {first}");
        assert_eq!(daemon.status().stats.keys_seen, 2);
    }

    #[test]
    fn polling_publishes_health_and_permission_transitions() {
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        daemon.start().expect("capture starts");
        let subscription = daemon.subscribe();

        daemon.transport_mut().set_permission(Permission::Missing);
        let published = daemon.poll();
        assert!(published >= 2, "health and permission both changed");
        let received: Vec<Event> = std::iter::from_fn(|| subscription.try_recv()).collect();
        assert!(received.contains(&Event::PermissionChanged(Permission::Missing)));
        assert!(received.iter().any(|event| matches!(
            event,
            Event::HealthChanged(Health::Dead(Dead::Permission(Permission::Missing)))
        )));
    }

    #[test]
    fn the_pause_notice_button_names_the_engine_that_is_paused() {
        // A button that says "Thoát OpenKey" quits OpenKey; one that says
        // "Thoát VieKeys" never reaches OpenKey. The pause in force decides.
        // The quit itself is not called here: OpenKey is running on this Mac
        // and in use, and the terminate is polite but real.
        assert_eq!(quit_target(Some("OpenKey")), QuitTarget::OpenKey);
        assert_eq!(quit_target(Some("VieKeys")), QuitTarget::Predecessor);
        assert_eq!(quit_target(None), QuitTarget::Predecessor);
    }

    #[test]
    fn the_command_channel_sets_language_method_and_resets_permission() {
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        daemon.start().expect("capture starts");

        match daemon.handle(Request::SetLanguage(Language::English)) {
            Response::Config(config) => assert_eq!(config.language, Language::English),
            other => panic!("unexpected {other:?}"),
        }
        match daemon.handle(Request::SetMethod(Method::Vni)) {
            Response::Config(config) => assert_eq!(config.method, Method::Vni),
            other => panic!("unexpected {other:?}"),
        }

        daemon.transport_mut().set_reset_result(Permission::Missing);
        match daemon.handle(Request::ResetPermission) {
            Response::Status(status) => assert_eq!(status.permission, Permission::Missing),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(daemon.transport().reset_calls(), 1);
        // Nothing answers Unsupported any more: Subscribe is served by the
        // socket, and a direct caller gets the acknowledgement.
        assert_eq!(daemon.handle(Request::Subscribe), Response::Ok);
    }

    #[test]
    fn a_daemon_started_on_defaults_does_not_write_them_over_a_late_move() {
        // `#271` 3: the move from the old app was unfinished when this daemon
        // started, so it holds the defaults. The window finishes the move, and
        // the daemon's next change must not put its defaults back over the
        // settings that just arrived.
        let dir = std::env::temp_dir().join(format!(
            "gokeys-daemon-late-move-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.json");
        let defaults = config();

        let mut daemon =
            Daemon::new(FakeTransport::new(), defaults.clone()).with_config_path(path.clone());
        let moved = Config {
            encoding: gokeys_core::Encoding::Tcvn3,
            ..defaults.clone()
        };
        config_file::save(&path, &moved).expect("the move finished");

        let mut changed = daemon.config().clone();
        changed.language = Language::English;
        daemon.try_set_config(changed).expect("the change is saved");

        let on_disk = config_file::load(&path).expect("read back");
        assert_eq!(
            on_disk.encoding,
            gokeys_core::Encoding::Tcvn3,
            "the moved charset stays"
        );
        assert_eq!(on_disk.language, Language::English, "the change is saved");
        assert_eq!(
            daemon.config().encoding,
            gokeys_core::Encoding::Tcvn3,
            "and the daemon holds what is on disk"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_config_write_is_persisted_and_can_be_reloaded() {
        let dir = std::env::temp_dir().join(format!(
            "gokeys-daemon-lib-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("config.json");

        let mut daemon = Daemon::new(FakeTransport::new(), config()).with_config_path(path.clone());
        match daemon.handle(Request::SetMethod(Method::Vni)) {
            Response::Config(config) => assert_eq!(config.method, Method::Vni),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            config_file::load(&path).expect("persisted").method,
            Method::Vni
        );

        // A fresh daemon with the same file starts from the defaults and picks
        // the saved method up on reload.
        let mut reopened =
            Daemon::new(FakeTransport::new(), config()).with_config_path(path.clone());
        assert_eq!(reopened.config().method, Method::Telex);
        assert!(matches!(
            reopened.handle(Request::Reload),
            Response::Config(_)
        ));
        assert_eq!(reopened.config().method, Method::Vni);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_newer_schema_is_rejected_not_applied() {
        let mut daemon = Daemon::new(FakeTransport::new(), config());
        let mut newer = config();
        newer.schema_version = SCHEMA_VERSION + 1;
        match daemon.handle(Request::SetConfig(newer)) {
            Response::Error(IpcError::Rejected(message)) => {
                assert!(message.contains("newer"), "{message}");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(daemon.config().schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn foreground_app_changes_are_tracked_and_published() {
        let mut daemon = Daemon::new(NullTransport, Config::default());
        assert_eq!(daemon.status().foreground_app, None);
        let subscription = daemon.subscribe();
        let event = daemon.note_foreground_app(AppId::new("com.apple.Terminal"));
        // The switch carries the language in force after the per-app decision
        // (the default config remembers per app, so the first sight records
        // the current mode and changes nothing).
        let expected = Event::ForegroundAppChanged {
            app: AppId::new("com.apple.Terminal"),
            language: Some(Language::Vietnamese),
        };
        assert_eq!(event, expected);
        assert_eq!(subscription.try_recv(), Some(expected));
        assert_eq!(
            daemon.status().foreground_app,
            Some(AppId::new("com.apple.Terminal"))
        );
    }

    #[test]
    fn start_and_stop_go_through_the_transport() {
        let mut daemon = Daemon::new(NullTransport, Config::default());
        assert_eq!(daemon.start(), Ok(()));
        daemon.stop();
        assert!(!daemon.is_running());
        assert!(matches!(
            daemon.status().health,
            Health::Dead(Dead::NotRunning)
        ));
    }

    #[test]
    fn the_engine_can_be_read_without_exposing_a_lock() {
        let daemon = Daemon::new(NullTransport, Config::default());
        let method = daemon.with_engine(|engine| engine.config().method);
        assert_eq!(method, Method::Telex);
    }
}
