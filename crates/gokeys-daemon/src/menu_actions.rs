//! The menu-bar item's view of the daemon.
//!
//! Kept in the daemon crate because only it knows the transport type; the
//! AppKit plumbing lives in `gokeys_macos::menu`. Every action goes through the
//! same `Daemon::handle(Request)` the IPC socket uses, so the menu and the
//! settings window cannot disagree.

use std::sync::{Arc, Mutex};

use gokeys_core::{Config, Encoding, Language, Method};
use gokeys_daemon::apps::{AppEntry, AppTable};
use gokeys_daemon::ipc::Request;
use gokeys_daemon::{lock_daemon, Daemon};
use gokeys_macos::menu::{page_for, Capture, MenuActions, MenuCommand, MenuState};
use gokeys_platform::{Dead, Degraded, Health, Transport};

/// Menu actions applied to one daemon.
pub struct DaemonMenu<T: Transport + 'static> {
    daemon: Arc<Mutex<Daemon<T>>>,
    /// Where the settings window is, so the menu does not have to look every
    /// time; `None` means "beside this binary".
    window: Option<std::path::PathBuf>,
    /// The clipboard conversion, injectable so a test never rewrites the
    /// person's real clipboard and can see where the conversion runs
    /// (`verifier #95` item 3).
    convert: Box<dyn Fn(&Config) -> gokeys_daemon::clipboard::ConvertOutcome + Send + Sync>,
}

impl<T: Transport + 'static> DaemonMenu<T> {
    /// Menu actions for `daemon`.
    pub fn new(daemon: Arc<Mutex<Daemon<T>>>) -> Self {
        Self {
            daemon,
            window: None,
            convert: Box::new(gokeys_daemon::clipboard::quick_convert),
        }
    }

    /// Replace the clipboard conversion (tests: never touch the real one).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn with_convert(
        mut self,
        convert: impl Fn(&Config) -> gokeys_daemon::clipboard::ConvertOutcome + Send + Sync + 'static,
    ) -> Self {
        self.convert = Box::new(convert);
        self
    }

    /// Use `window` as the settings binary instead of the one beside this one.
    #[allow(dead_code)]
    pub fn with_window(mut self, window: Option<std::path::PathBuf>) -> Self {
        self.window = window;
        self
    }
}

impl<T: Transport + 'static> MenuActions for DaemonMenu<T> {
    fn apply(&self, command: MenuCommand) {
        // Window commands do not touch the daemon.
        if let Some(page) = page_for(&command) {
            let window = self
                .window
                .clone()
                .or_else(gokeys_daemon::settings_window::window_binary);
            if let Err(error) = gokeys_daemon::settings_window::open_at(&window, page) {
                eprintln!("gokeysd: {error}");
            }
            return;
        }

        // Quick convert shows a modal alert on the main thread. It must not run
        // while this thread holds the daemon lock: the menu's one-second timer
        // fires during `runModal`, calls `state()`, and would deadlock on the
        // lock this call still holds (`#66` item 4). So it is done without the
        // lock, and only the config is copied first.
        if matches!(command, MenuCommand::QuickConvert) {
            lock_daemon(&self.daemon).request_convert();
            let convert = &self.convert;
            gokeys_daemon::run_pending_convert(&self.daemon, |config| convert(config));
            return;
        }

        let mut daemon = lock_daemon(&self.daemon);
        // Adopt the app that took focus before reading the config: a toggle built
        // from a config that predates the switch would push the previous app's
        // language into the new app's entry (`verifier #95` item 2).
        daemon.drain_host_events();
        let request = match command {
            MenuCommand::Language(language) => Some(Request::SetLanguage(language)),
            MenuCommand::Method(method) => Some(Request::SetMethod(method)),
            MenuCommand::Encoding(encoding) => Some(Request::SetEncoding(encoding)),
            MenuCommand::ToggleSpelling => Some(toggle(&daemon, |config| {
                config.spell_checking = !config.spell_checking
            })),
            MenuCommand::ToggleMacros => Some(toggle(&daemon, |config| {
                config.use_macro = !config.use_macro
            })),
            MenuCommand::ToggleSmartSwitch => Some(toggle(&daemon, |config| {
                config.use_smart_switch_key = !config.use_smart_switch_key
            })),
            MenuCommand::ToggleDockIcon => Some(toggle(&daemon, |config| {
                config.show_icon_on_dock = !config.show_icon_on_dock
            })),
            MenuCommand::ToggleGrayIcon => Some(toggle(&daemon, |config| {
                config.gray_icon = !config.gray_icon
            })),
            MenuCommand::ToggleLaunchAtLogin => Some(toggle(&daemon, |config| {
                config.launch_at_login = !config.launch_at_login
            })),
            MenuCommand::Quit => None,
            // Re-arming asks the transport and changes no setting, so it is not a
            // `Request` (`docs/01-liveness.md` §6 rule 8). The line it prints is
            // the observed answer — the request reached a running tap — never
            // "the tap is up".
            MenuCommand::ReArm => {
                let status = daemon.rearm();
                eprintln!(
                    "gokeysd: re-arm asked (tap {} · generation {})",
                    status.health.code(),
                    status.stats.tap_generation
                );
                None
            }
            // Handled above, outside the lock.
            MenuCommand::QuickConvert => None,
            // Every window command was handled above.
            MenuCommand::Settings
            | MenuCommand::Macros
            | MenuCommand::About
            | MenuCommand::ConvertTool => None,
        };
        let before = daemon.config().language;
        if let Some(request) = request {
            let _ = daemon.handle(request);
        }
        let language_changed = daemon.config().language != before;
        // No `poll()` here: this runs on the main thread with the daemon lock
        // held, and draining can queue a conversion whose modal alert would then
        // be shown with the lock held — freezing the menu for its duration. The
        // capture thread polls on its own schedule, and any conversion it queued
        // is performed below, after the lock is released.
        drop(daemon);
        // A menu click on the language redraws the icon now: this runs on the
        // main thread, and the icon would otherwise wait for the one-second
        // tick (the run loop is parked when nothing is being typed).
        if language_changed {
            gokeys_daemon::refresh_menu_bar();
        }
        let convert = &self.convert;
        gokeys_daemon::run_pending_convert(&self.daemon, |config| convert(config));
    }

    fn quit(&self) {
        // `quit`, not `stop`: the launchd job goes too, or its waiting successor
        // would take the lock back a moment later and the person's Quit would
        // look broken (`docs/01-liveness.md` §6 rule 11's "Quit stays quit").
        lock_daemon(&self.daemon).quit();
    }

    /// The menu-bar panel is a window of the settings app, so the click is
    /// handed to it (`SPEC §3`, decision A on the board). The wait is the
    /// daemon's own: it holds no lock the processor needs — a paused daemon
    /// cannot deadlock the click — and it runs on the menu's thread, never the
    /// event tap's.
    fn show_panel(&self, anchor: [f64; 4]) -> bool {
        gokeys_daemon::settings_window::show_panel(anchor)
    }

    /// What the icon says about capture (`SPEC.md` §3): working, paused on
    /// purpose, or unable to type until a person acts.
    ///
    /// One decision for both the icon and the window's notice, from the same
    /// status: a permission a person must grant outranks everything (that is
    /// the `!` badge), then a pause with a reason that clears by itself (another
    /// engine holds the keyboard, Secure Input, the session is away), then a
    /// stopped transport, which is "cannot type" only when something is broken
    /// and "paused" when it was stopped on purpose.
    fn capture(&self) -> Capture {
        let status = lock_daemon(&self.daemon).status();
        if status.permission.needs_user_action() {
            return Capture::CannotType;
        }
        if status.paused_by_engine.is_some() {
            return Capture::Paused;
        }
        match status.health {
            Health::Healthy => Capture::Working,
            Health::Degraded(Degraded::SecureInput(_) | Degraded::SessionInactive) => {
                Capture::Paused
            }
            // Re-armed, over budget, partial capture: keys still go through.
            Health::Degraded(_) => Capture::Working,
            // Stopped on purpose (Quit, the old engine): nothing is broken.
            Health::Dead(Dead::NotRunning) => Capture::Paused,
            Health::Dead(_) => Capture::CannotType,
        }
    }

    fn title(&self) -> String {
        // The language always shows: a bare "!" loses the one thing the status
        // item exists to state, and the menu bar is the only surface the app
        // has when its window is closed.
        let status = lock_daemon(&self.daemon).status();
        let language = match status.language {
            Language::Vietnamese => "vn",
            Language::English => "en",
        };
        if status.health.is_healthy() {
            language.to_owned()
        } else {
            format!("{language}!")
        }
    }

    /// The health line: what rule 8 requires to be visible without opening
    /// anything — state, reason code, last event, last re-arm, generation.
    ///
    /// The ages are computed from the transport's own monotonic clock, so a
    /// line that says "0.3 s" cannot be a stale snapshot dressed up as live.
    fn health_line(&self) -> String {
        let status = lock_daemon(&self.daemon).status();
        let now = status.stats.uptime_ms;
        format!(
            "tap: {} ({}) · permission: {} · {} keys · event {} · re-arm {} · gen {} ({} re-arms)",
            status.health.code(),
            gokeys_daemon::health_reason(&status.health),
            status.permission.code(),
            status.stats.keys_seen,
            age(now, status.stats.last_event_ms),
            age(now, status.stats.last_rearm_ms),
            status.stats.tap_generation,
            status.stats.rearm_count
        )
    }

    /// Everything the `status` command prints, for the menu's **Copy
    /// diagnostics** (`docs/01-liveness.md` §6 rules 8 and 15).
    fn diagnostics(&self) -> String {
        gokeys_daemon::diagnostics(&lock_daemon(&self.daemon).status())
    }

    fn secure_input_line(&self) -> Option<String> {
        secure_line(&lock_daemon(&self.daemon).status().health)
    }

    fn state(&self) -> MenuState {
        lock_daemon(&self.daemon).menu_state()
    }

    fn problems(&self) -> Vec<String> {
        lock_daemon(&self.daemon).status().problems
    }
}

/// How long ago `at` was on the transport's clock: `0.3 s`, `12 s`, `4 m`, or
/// `chưa có` when it has not happened.
fn age(now_ms: u64, at_ms: Option<u64>) -> String {
    let Some(at) = at_ms else {
        return "chưa có".to_owned();
    };
    let ms = now_ms.saturating_sub(at);
    if ms < 10_000 {
        format!("{:.1} s", ms as f64 / 1000.0)
    } else if ms < 600_000 {
        format!("{} s", ms / 1000)
    } else {
        format!("{} m", ms / 60_000)
    }
}

/// The "keyboard is held by someone else" line, or `None` when it is not.
///
/// Plain Vietnamese, a paused state and not a failure: Secure Input clears by
/// itself when the holder releases the keyboard (`docs/01-liveness.md`).
fn secure_line(health: &gokeys_platform::Health) -> Option<String> {
    use gokeys_platform::{Degraded, Health};
    let Health::Degraded(Degraded::SecureInput(owner)) = health else {
        return None;
    };
    let who = owner.label().unwrap_or_else(|| "ứng dụng khác".to_owned());
    Some(format!("Tạm dừng gõ: {who} đang giữ bàn phím"))
}

/// A `SetConfig` request that flips one field.
fn toggle<T: Transport>(daemon: &Daemon<T>, change: impl FnOnce(&mut Config)) -> Request {
    let mut config = daemon.config().clone();
    change(&mut config);
    Request::SetConfig(config)
}

/// Silence the unused-import warning when the app table helpers are only used
/// by the window: they are part of the crate's public surface for it.
#[allow(dead_code)]
fn _app_types(_entry: AppEntry, _table: AppTable, _method: Method, _encoding: Encoding) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    use gokeys_core::{Code, Encoding, Key, Platform};
    use gokeys_daemon::ipc::Request;
    use gokeys_platform::testing::FakeTransport;
    use gokeys_platform::KeyProcessor;
    use gokeys_platform::Permission;
    use gokeys_platform::{Dead, Health, TransportError};

    /// A transport whose tap is dead until the re-arm request arrives.
    ///
    /// Rule 8's whole point: the menu may only report what it observed, so this
    /// transport answers "dead", then "healthy" *because* it was asked.
    struct Rearming {
        rearms: Arc<std::sync::atomic::AtomicU32>,
        healthy: Arc<AtomicBool>,
    }

    impl Transport for Rearming {
        fn start(&mut self) -> Result<(), TransportError> {
            Ok(())
        }
        fn stop(&mut self) {}
        fn health(&self) -> Health {
            if self.healthy.load(Ordering::SeqCst) {
                Health::Healthy
            } else {
                Health::Dead(Dead::TapDisabled)
            }
        }
        fn permission(&self) -> Permission {
            Permission::Granted
        }
        fn set_config(&mut self, _config: Config) {}
        fn rearm(&mut self) {
            self.rearms.fetch_add(1, Ordering::SeqCst);
            self.healthy.store(true, Ordering::SeqCst);
        }
    }

    fn menu() -> DaemonMenu<FakeTransport> {
        let mut daemon = Daemon::new(
            FakeTransport::new(),
            Config::legacy_defaults(Platform::MacOs),
        );
        let _ = daemon.start();
        DaemonMenu::new(Arc::new(Mutex::new(daemon)))
    }

    #[test]
    fn quick_convert_does_not_hold_the_daemon_lock() {
        // The conversion runs through the menu command with an injected
        // converter: no real clipboard is touched (`verifier #95` item 3), and the
        // converter can see whether the lock was free when it ran.
        static LOCK_WAS_FREE: AtomicBool = AtomicBool::new(false);
        static RAN: AtomicBool = AtomicBool::new(false);
        LOCK_WAS_FREE.store(false, Ordering::SeqCst);
        RAN.store(false, Ordering::SeqCst);

        let base = menu();
        let probe = Arc::clone(&base.daemon);
        let menu = base.with_convert(move |_config| {
            RAN.store(true, Ordering::SeqCst);
            // Same mutex, same thread: if `apply` still held the daemon lock,
            // this would fail exactly as the real main-thread alert would.
            LOCK_WAS_FREE.store(probe.try_lock().is_ok(), Ordering::SeqCst);
            gokeys_daemon::clipboard::ConvertOutcome::NothingToConvert
        });

        menu.apply(MenuCommand::QuickConvert);

        assert!(RAN.load(Ordering::SeqCst), "the conversion ran");
        assert!(
            LOCK_WAS_FREE.load(Ordering::SeqCst),
            "the daemon lock is held while converting"
        );
        let daemon = lock_daemon(&menu.daemon);
        assert!(
            daemon
                .status()
                .problems
                .iter()
                .any(|line| line == gokeys_daemon::problems::CLIPBOARD_EMPTY),
            "the outcome reached the status line: {:?}",
            daemon.status().problems
        );
    }

    #[test]
    fn a_queued_chord_conversion_runs_after_the_lock_is_released() {
        // `verifier #95` item 1: the drain in `handle()` turned the chord's event
        // into a conversion performed by `apply`, under the lock, on the main
        // thread. It is now queued and performed after the lock is released.
        static CONVERTED: AtomicBool = AtomicBool::new(false);
        static LOCK_WAS_FREE: AtomicBool = AtomicBool::new(false);
        CONVERTED.store(false, Ordering::SeqCst);
        LOCK_WAS_FREE.store(false, Ordering::SeqCst);

        let mut config = Config::legacy_defaults(Platform::MacOs);
        // Option+Z converts, and nothing switches: the default would otherwise
        // bind the same chord to the language toggle, which matches first.
        config.switch_key_status = 0xFE00_00FE;
        config.convert_hotkey = 0x7A00_0206;
        let mut daemon = Daemon::new(FakeTransport::new(), config);
        let _ = daemon.start();
        // The chord, pressed before any poll: the event sits in the queue.
        let _ = daemon
            .transport_mut()
            .press(Key::new(Code::Char('z')).with_mods(gokeys_core::Modifiers {
                alt: true,
                ..gokeys_core::Modifiers::NONE
            }));
        let base = DaemonMenu::new(Arc::new(Mutex::new(daemon)));
        let probe = Arc::clone(&base.daemon);
        let menu = base.with_convert(move |_config| {
            CONVERTED.store(true, Ordering::SeqCst);
            LOCK_WAS_FREE.store(probe.try_lock().is_ok(), Ordering::SeqCst);
            gokeys_daemon::clipboard::ConvertOutcome::NothingToConvert
        });

        menu.apply(MenuCommand::Language(Language::English));

        assert_eq!(menu.title(), "en");
        assert!(
            CONVERTED.load(Ordering::SeqCst),
            "the queued conversion still happens"
        );
        assert!(
            LOCK_WAS_FREE.load(Ordering::SeqCst),
            "and it happens with the daemon lock released"
        );
    }

    #[test]
    fn a_toggle_uses_the_config_of_the_app_that_took_focus() {
        // `verifier #95` item 2: the toggle cloned the config before the drain, so
        // switching to B and toggling before the poll wrote A's language into B.
        let dir = std::env::temp_dir().join(format!("gokeys-menu-drain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");

        let b = gokeys_core::AppId::new("com.example.b");
        let mut apps = gokeys_daemon::apps::AppTable::new();
        apps.set(
            &b,
            gokeys_daemon::apps::AppEntry::recording(Language::English, Encoding::Unicode),
        );
        std::fs::write(
            dir.join("apps.json"),
            serde_json::to_string(&apps).expect("serializes"),
        )
        .expect("apps.json");

        let mut daemon = Daemon::new(
            FakeTransport::new(),
            Config::legacy_defaults(Platform::MacOs),
        )
        .with_launch_agents(None)
        .with_host_dir(dir.clone());
        let _ = daemon.start();
        // The daemon is typing Vietnamese; B is remembered as English.
        let mut config = daemon.config().clone();
        config.language = Language::Vietnamese;
        daemon.handle(Request::SetConfig(config));
        let menu = DaemonMenu::new(Arc::new(Mutex::new(daemon)));

        // The tap switched to B and no poll has run yet.
        {
            let daemon = lock_daemon(&menu.daemon);
            gokeys_daemon::lock_processor(&daemon.processor_handle()).note_app(&b);
        }
        menu.apply(MenuCommand::ToggleSpelling);

        let daemon = lock_daemon(&menu.daemon);
        assert_eq!(
            daemon.config().language,
            Language::English,
            "the toggle adopts B's language instead of keeping the previous app's"
        );
        drop(daemon);
        let stored = std::fs::read_to_string(dir.join("apps.json")).expect("apps.json");
        assert!(
            stored.contains("english"),
            "B's entry keeps its own language: {stored}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_title_follows_the_language_and_flags_an_unhealthy_tap() {
        let menu = menu();
        assert_eq!(menu.title(), "vn");
        menu.apply(MenuCommand::Language(Language::English));
        assert_eq!(menu.title(), "en");
        menu.apply(MenuCommand::Language(Language::Vietnamese));
        assert_eq!(menu.title(), "vn");
        lock_daemon(&menu.daemon)
            .transport_mut()
            .set_permission(Permission::Missing);
        assert_eq!(menu.title(), "vn!");
    }

    #[test]
    fn the_health_line_shows_the_reason_the_ages_and_the_generation() {
        let menu = menu();
        let line = menu.health_line();
        assert!(line.contains("tap: healthy (ok)"), "{line}");
        assert!(line.contains("permission: granted"), "{line}");
        assert!(line.contains("0 keys"), "{line}");
        assert!(line.contains("event chưa có"), "{line}");
        // All six facts are on the line from the first draw, not only after the
        // first re-arm (`#142` item 5).
        assert!(line.contains("re-arm chưa có"), "{line}");
        assert!(line.contains("gen 0"), "{line}");

        // Rule 8's six facts, from the transport's own clock.
        {
            let mut daemon = lock_daemon(&menu.daemon);
            let stats = daemon.transport_mut().stats_mut();
            stats.uptime_ms = 10_000;
            stats.observe_event(4_000);
            stats.observe_recreate(2_000);
        }
        let line = menu.health_line();
        assert!(
            line.contains("event 6.0 s"),
            "the last event age is shown: {line}"
        );
        assert!(
            line.contains("re-arm 8.0 s"),
            "the last re-arm age is shown: {line}"
        );
        assert!(
            line.contains("gen 1"),
            "the tap generation is shown: {line}"
        );
        assert!(
            line.contains("1 re-arms"),
            "the re-arm count is shown: {line}"
        );
    }

    #[test]
    fn the_re_arm_item_asks_the_transport_and_reports_what_it_observed() {
        // `the_health_line...` cannot prove the Re-arm item reaches the
        // transport, so this one uses a transport that only heals when asked.
        let rearms = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let healthy = Arc::new(AtomicBool::new(false));
        let daemon = Daemon::new(
            Rearming {
                rearms: Arc::clone(&rearms),
                healthy: Arc::clone(&healthy),
            },
            Config::legacy_defaults(Platform::MacOs),
        );
        let menu = DaemonMenu::new(Arc::new(Mutex::new(daemon)));
        assert!(
            menu.health_line().contains("(tap-disabled)"),
            "{}",
            menu.health_line()
        );

        menu.apply(MenuCommand::ReArm);

        assert_eq!(
            rearms.load(Ordering::SeqCst),
            1,
            "the menu's Re-arm item asked the transport"
        );
        let line = menu.health_line();
        assert!(
            line.contains("tap: healthy (ok)"),
            "the line shows the observed result: {line}"
        );
        assert!(line.contains("event chưa có"), "{line}");
    }

    #[test]
    fn copy_diagnostics_is_the_same_text_the_status_command_prints() {
        let menu = menu();
        lock_daemon(&menu.daemon)
            .host_mut()
            .note(gokeys_daemon::problems::NO_MENU_BAR);
        let status = lock_daemon(&menu.daemon).status();
        assert_eq!(menu.diagnostics(), gokeys_daemon::diagnostics(&status));
        assert!(menu
            .diagnostics()
            .contains(gokeys_daemon::problems::NO_MENU_BAR));
    }

    #[test]
    fn menu_commands_reach_the_daemon_config() {
        let menu = menu();
        menu.apply(MenuCommand::Method(Method::Vni));
        menu.apply(MenuCommand::Encoding(Encoding::Tcvn3));
        menu.apply(MenuCommand::ToggleSpelling);
        menu.apply(MenuCommand::ToggleMacros);
        menu.apply(MenuCommand::ToggleSmartSwitch);
        menu.apply(MenuCommand::ToggleGrayIcon);
        let config = lock_daemon(&menu.daemon).config().clone();
        assert_eq!(config.method, Method::Vni);
        assert_eq!(config.encoding, Encoding::Tcvn3);
        assert!(
            !config.spell_checking,
            "the default is on, so one tap is off"
        );
        assert!(!config.use_macro);
        assert!(!config.use_smart_switch_key);
        // `gray_icon` ships on, so one tap turns it off: the tap changed it.
        assert!(!config.gray_icon);
        menu.apply(MenuCommand::ToggleGrayIcon);
        assert!(lock_daemon(&menu.daemon).config().gray_icon, "and back on");
    }

    #[test]
    fn every_check_mark_follows_the_daemon_state() {
        let menu = menu();
        menu.apply(MenuCommand::Method(Method::SimpleTelex2));
        menu.apply(MenuCommand::Encoding(Encoding::Cp1258));
        menu.apply(MenuCommand::Language(Language::English));
        let state = menu.state();
        assert_eq!(state.method, Method::SimpleTelex2);
        assert_eq!(state.encoding, Encoding::Cp1258);
        assert_eq!(state.language, Language::English);
        // The quick convert chord is shown from the packed value, and the
        // legacy "no chord" value shows nothing.
        assert_eq!(state.convert_chord, None);
    }

    #[test]
    fn the_icon_state_follows_permission_then_pause_then_health() {
        // Everything granted and started: working.
        let granted = menu();
        assert_eq!(granted.capture(), Capture::Working);

        // A permission a person must act on outranks the rest: the `!` badge.
        let mut daemon = Daemon::new(
            FakeTransport::with_permission(gokeys_platform::Permission::Missing),
            Config::legacy_defaults(Platform::MacOs),
        );
        let _ = daemon.start();
        let missing = DaemonMenu::new(Arc::new(Mutex::new(daemon)));
        assert_eq!(missing.capture(), Capture::CannotType);

        // The old app's engine holds the keyboard: paused at 45%, not broken.
        let paused = menu();
        lock_daemon(&paused.daemon).set_paused_by_engine(Some("VieKeys".to_owned()));
        assert_eq!(paused.capture(), Capture::Paused);

        // Stopped on purpose: paused, not "cannot type".
        let stopped = menu();
        lock_daemon(&stopped.daemon).stop();
        assert_eq!(stopped.capture(), Capture::Paused);
    }

    #[test]
    fn secure_input_is_a_paused_state_naming_the_app() {
        use gokeys_platform::{Degraded, Health, SecureInput};
        // The rendering decision, without an OS: the same match the daemon
        // makes in `secure_input_line`.
        let health = Health::Degraded(Degraded::SecureInput(SecureInput {
            pid: Some(42),
            app: Some(gokeys_core::AppId::new("com.apple.SecurityAgent")),
            name: Some("SecurityAgent".to_owned()),
        }));
        let line = secure_line(&health).expect("a line while held");
        assert!(line.contains("SecurityAgent"), "{line}");
        assert!(line.contains("Tạm dừng"), "{line}");
        assert!(!line.to_lowercase().contains("lỗi"), "not an error: {line}");
        assert_eq!(secure_line(&Health::Healthy), None);
    }

    #[test]
    fn the_menus_quit_removes_the_job_a_quit_would_be_undone_by() {
        // `stop()` alone leaves the waiting successor to take the lock back a
        // moment later, so a menu Quit must go through `Daemon::quit`
        // (`#160` item 7). The runner is injected: no launchd is touched.
        use std::sync::Mutex as StdMutex;

        let seen: Arc<StdMutex<Vec<Vec<String>>>> = Arc::new(StdMutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let run: gokeys_daemon::login_item::OwnedRunner = Arc::new(move |args: &[&str]| {
            sink.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(args.iter().map(|argument| (*argument).to_owned()).collect());
            use std::os::unix::process::ExitStatusExt;
            Ok(std::process::Output {
                status: std::process::ExitStatus::from_raw(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        });
        let dir = std::env::temp_dir().join(format!("gokeys-menu-quit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let mut daemon = Daemon::new(
            FakeTransport::new(),
            Config::legacy_defaults(Platform::MacOs),
        )
        .with_launch_agents(Some(dir.clone()))
        .with_support_dir(Some(dir.clone()))
        .with_launchd(Some(run));
        daemon.start().expect("capture starts");
        let menu = DaemonMenu::new(Arc::new(Mutex::new(daemon)));

        menu.quit();

        assert!(
            !lock_daemon(&menu.daemon).is_running(),
            "capture stopped first"
        );
        let seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(
            seen.iter()
                .any(|args| args.get(1).is_some_and(|verb| verb == "bootout")),
            "the menu's Quit removes the job: {seen:?}"
        );
        drop(seen);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn quit_stops_capture() {
        let menu = menu();
        assert!(lock_daemon(&menu.daemon).is_running());
        menu.quit();
        assert!(!lock_daemon(&menu.daemon).is_running());
    }
}
