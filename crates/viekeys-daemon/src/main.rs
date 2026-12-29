//! `viekeysd`: the headless VieKeys daemon.
//!
//! Command surface (installer contract, coordinator #125):
//!
//! * no arguments, or `status` — print the status snapshot and exit 0;
//! * `--check` — one line per grant (Accessibility, Input Monitoring, post
//!   events) plus the stale-entry state, naming the System Settings pane when a
//!   grant is missing; exit 0 only when capture and injection can both work;
//!   starts no tap;
//! * `run [--verbose]` — start the transport and stay in the foreground until
//!   SIGINT/SIGTERM; `--verbose` prints one line per key (key, engine decision,
//!   resulting text) and a five-second heartbeat with tap health and last-event
//!   age.
//!
//! It must work when launched by launchd from `VieKeys.app`, not only from a
//! terminal: paths come from `$HOME`/`$VIEKEYS_STATE_DIR`, never the working
//! directory, and a missing Accessibility grant is a visible state that is
//! re-checked every two seconds — the user grants it while the app is running,
//! which is exactly the flow the settings UI shows. Nothing here terminates on
//! a missing permission.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use viekeys_core::{Config, Edit, Encoding, Key, Language, Method, Replay};
use viekeys_daemon::config_file;
use viekeys_daemon::ipc::Request;
#[cfg(unix)]
use viekeys_daemon::ipc::Response;
use viekeys_daemon::processor::TraceFrame;
use viekeys_daemon::{lock_daemon, Daemon};
#[cfg(target_os = "linux")]
use viekeys_platform::Injector;
use viekeys_platform::{KeyOutcome, Transport};

#[cfg(target_os = "macos")]
mod menu_actions;

/// How often capture is retried after a permission failure.
const RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// How often the run loop polls the transport.
const TICK: Duration = Duration::from_millis(100);

/// How often `run` prints its heartbeat.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

#[cfg(target_os = "macos")]
fn build_daemon(config: Config, path: std::path::PathBuf) -> Daemon<viekeys_macos::MacTransport> {
    Daemon::with_injector(
        viekeys_macos::MacTransport::new(),
        config,
        Box::new(viekeys_macos::CgEventInjector::new()),
    )
    .with_config_path(path)
}

#[cfg(target_os = "windows")]
fn build_daemon(
    config: Config,
    path: std::path::PathBuf,
) -> Daemon<viekeys_windows::WindowsTransport> {
    Daemon::with_injector(
        viekeys_windows::WindowsTransport::new(),
        config,
        Box::new(viekeys_windows::WindowsInjector::new()),
    )
    .with_config_path(path)
}

#[cfg(target_os = "linux")]
fn build_daemon(config: Config, path: std::path::PathBuf) -> Daemon<viekeys_linux::LinuxTransport> {
    let transport = viekeys_linux::LinuxTransport::new();
    let injector: Box<dyn Injector> = Box::new(transport.injector());
    Daemon::with_injector(transport, config, injector).with_config_path(path)
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let rest: Vec<String> = args.collect();
    match command.as_deref() {
        None | Some("status") => status(),
        Some("--check" | "check") => check(),
        Some("run") => run(rest
            .iter()
            .any(|argument| argument == "--verbose" || argument == "-v")),
        Some("config") => client(Request::GetConfig),
        Some("reload") => client(Request::Reload),
        Some("reset-permission") => client(Request::ResetPermission),
        Some("lang") => match rest.first().map(String::as_str) {
            Some("vi" | "vi-vn" | "vietnamese") => {
                client(Request::SetLanguage(Language::Vietnamese))
            }
            Some("en" | "english") => client(Request::SetLanguage(Language::English)),
            _ => usage("lang needs `vi` or `en`"),
        },
        Some("method") => match rest.first().map(String::as_str) {
            Some("telex") => client(Request::SetMethod(Method::Telex)),
            Some("vni") => client(Request::SetMethod(Method::Vni)),
            Some("simple-telex" | "simple-telex-1") => {
                client(Request::SetMethod(Method::SimpleTelex1))
            }
            Some("simple-telex-2") => client(Request::SetMethod(Method::SimpleTelex2)),
            _ => usage("method needs `telex`, `vni`, `simple-telex-1` or `simple-telex-2`"),
        },
        Some("encoding") => match rest.first().map(String::as_str) {
            Some("unicode") => client(Request::SetEncoding(Encoding::Unicode)),
            Some("tcvn3" | "tcvn") => client(Request::SetEncoding(Encoding::Tcvn3)),
            Some("vni-windows" | "vniwindows") => {
                client(Request::SetEncoding(Encoding::VniWindows))
            }
            _ => usage("encoding needs `unicode`, `tcvn3` or `vni-windows`"),
        },
        Some("help" | "-h" | "--help") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => usage(&format!("unknown command `{other}`")),
    }
}

/// `status`: the snapshot from the running daemon, or the local state when no
/// daemon is reachable. Always exits 0, because "no daemon" is an answer.
fn status() -> ExitCode {
    #[cfg(unix)]
    {
        let path = viekeys_daemon::server::socket_path();
        match viekeys_daemon::server::request(&path, &Request::Status) {
            Ok(Response::Status(status)) => {
                print_status(&status);
                return ExitCode::SUCCESS;
            }
            Ok(Response::Error(error)) => eprintln!("viekeysd: {error:?}"),
            Ok(_) => eprintln!("viekeysd: unexpected reply to a status request"),
            Err(error) => println!("daemon      not running ({}: {error})", path.display()),
        }
    }
    print_permission_block();
    ExitCode::SUCCESS
}

/// `--check`: one line per permission, no tap started.
///
/// Exit 0 only when capture and injection can both work (all three grants):
/// that is the condition the installer's verifier needs, and the same condition
/// `run` requires before it starts the tap.
fn check() -> ExitCode {
    let usable = print_permission_block();
    if usable {
        ExitCode::SUCCESS
    } else {
        // Reserved by the installer contract: 2 means "needs the human".
        ExitCode::from(2)
    }
}

/// Print Accessibility, Input Monitoring, post-event access and the stale state.
///
/// Returns whether every grant is present (the exit-code rule for `--check`).
fn print_permission_block() -> bool {
    #[cfg(target_os = "macos")]
    {
        let report = viekeys_macos::check_permissions();
        print_grant(
            "accessibility",
            report.accessibility,
            "Privacy & Security > Accessibility",
        );
        print_grant(
            "input monitoring",
            report.input_monitoring,
            "Privacy & Security > Input Monitoring",
        );
        print_grant(
            "post events",
            report.post_events,
            "Privacy & Security > Accessibility",
        );
        println!(
            "stale entry        {}",
            if report.stale {
                "yes (grant belongs to another build; use reset-permission)"
            } else {
                "no"
            }
        );
        report.usable()
    }
    #[cfg(not(target_os = "macos"))]
    {
        println!("accessibility      unsupported on this platform");
        println!("input monitoring   unsupported on this platform");
        println!("post events        unsupported on this platform");
        println!("stale entry        no");
        false
    }
}

/// Name the grants capture is still waiting for, and the panes they live in.
///
/// `run` requires Accessibility (tap + posting) and Input Monitoring (reading
/// keys typed into other apps); a missing one is the only reason capture does
/// not start, so the line says which.
#[cfg(target_os = "macos")]
fn missing_grants_line() -> Option<String> {
    let report = viekeys_macos::check_permissions();
    let mut missing = Vec::new();
    if !report.accessibility {
        missing.push("accessibility (Privacy & Security > Accessibility)");
    }
    if !report.input_monitoring {
        missing.push("input monitoring (Privacy & Security > Input Monitoring)");
    }
    if !report.post_events {
        missing.push("post events (Privacy & Security > Accessibility)");
    }
    if missing.is_empty() {
        None
    } else {
        Some(format!(
            "viekeysd: capture needs all three grants; missing: {}",
            missing.join(", ")
        ))
    }
}

#[cfg(not(target_os = "macos"))]
fn missing_grants_line() -> Option<String> {
    None
}

/// One permission line: state, and the pane to open when it is missing.
#[cfg(target_os = "macos")]
fn print_grant(name: &str, granted: bool, pane: &str) {
    if granted {
        println!("{name:<18} granted");
    } else {
        println!("{name:<18} missing  (open System Settings > {pane})");
    }
}

fn run(verbose: bool) -> ExitCode {
    install_stop_handlers();

    let path = config_file::default_path();
    let config = match config_file::load_or_default(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!(
                "viekeysd: {}: {error}; starting from the platform defaults",
                path.display()
            );
            Config::legacy_defaults(config_file::platform())
        }
    };

    let daemon = Arc::new(std::sync::Mutex::new(build_daemon(config, path.clone())));

    #[cfg(unix)]
    {
        let socket = viekeys_daemon::server::socket_path();
        match viekeys_daemon::server::bind(&socket) {
            Ok(listener) => {
                println!("viekeysd: listening on {}", socket.display());
                let server_daemon = Arc::clone(&daemon);
                std::thread::spawn(move || {
                    viekeys_daemon::server::serve(server_daemon, listener);
                });
            }
            Err(error) => {
                // One daemon per user, or two menu-bar items and two taps fight
                // over the same keys. A second copy steps aside.
                if socket.exists() {
                    println!(
                        "viekeysd: already running ({} is in use); leaving it alone",
                        socket.display()
                    );
                    return ExitCode::SUCCESS;
                }
                eprintln!("viekeysd: cannot bind {}: {error}", socket.display());
            }
        }
    }

    println!(
        "viekeysd {} ({})",
        env!("CARGO_PKG_VERSION"),
        path.display()
    );
    print_permission_block();
    let initial = lock_daemon(&daemon).start();
    let last_reason = match &initial {
        Ok(()) => {
            println!("viekeysd: capture started");
            None
        }
        Err(error) => {
            println!(
                "viekeysd: capture not started: {error}; re-checking every {} s while the app stays open",
                RETRY_INTERVAL.as_secs()
            );
            if let Some(line) = missing_grants_line() {
                println!("{line}");
            }
            Some(error.to_string())
        }
    };

    // The status item must live on the main thread. When AppKit can create it,
    // the capture loop moves to a worker; otherwise the loop stays here and the
    // daemon still captures, it is just not visible.
    #[cfg(target_os = "macos")]
    {
        let menu = menu_actions::DaemonMenu::new(Arc::clone(&daemon));
        if viekeys_macos::install_menu_bar(Box::new(menu)) {
            println!("viekeysd: menu bar item installed (vn/en, ! when capture is down)");
            let worker_daemon = Arc::clone(&daemon);
            let worker_reason = last_reason.clone();
            let spawned = std::thread::Builder::new()
                .name("viekeysd-loop".to_owned())
                .spawn(move || daemon_loop(worker_daemon, verbose, worker_reason));
            match spawned {
                Ok(_worker) => {
                    viekeys_macos::run_menu_loop();
                    lock_daemon(&daemon).stop();
                    println!("viekeysd: stopped");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("viekeysd: cannot spawn the capture loop: {error}");
                }
            }
        }
        daemon_loop(daemon, verbose, last_reason);
    }
    #[cfg(not(target_os = "macos"))]
    {
        daemon_loop(daemon, verbose, last_reason);
    }
}

/// The capture loop: poll, retry while permission is missing, trace, heartbeat.
///
/// Ends by stopping the transport and exiting 0 on SIGINT/SIGTERM, which is the
/// `run` contract for launchd and the installer's kill.
fn daemon_loop<T: Transport + 'static>(
    daemon: Arc<std::sync::Mutex<Daemon<T>>>,
    verbose: bool,
    mut last_reason: Option<String>,
) -> ! {
    let mut last_retry = Instant::now();
    let mut last_heartbeat = Instant::now();

    while !stop_requested() {
        std::thread::sleep(TICK);
        let mut daemon = lock_daemon(&daemon);
        daemon.poll();

        for frame in daemon.take_traces() {
            if verbose {
                println!("{}", describe_trace(&frame));
            }
        }

        if !daemon.is_running() && last_retry.elapsed() >= RETRY_INTERVAL {
            last_retry = Instant::now();
            match daemon.start() {
                Ok(()) => {
                    println!("viekeysd: capture started");
                    last_reason = None;
                }
                Err(error) => {
                    let reason = error.to_string();
                    // Print when the reason changes, not every two seconds.
                    if last_reason.as_deref() != Some(reason.as_str()) {
                        println!("viekeysd: capture not started: {reason}");
                        if let Some(line) = missing_grants_line() {
                            println!("{line}");
                        }
                        last_reason = Some(reason);
                    }
                }
            }
        }

        if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
            last_heartbeat = Instant::now();
            println!("{}", heartbeat(&daemon.status()));
        }
    }

    let mut daemon = lock_daemon(&daemon);
    daemon.stop();
    println!("viekeysd: stopped");
    std::process::exit(0)
}

fn heartbeat(status: &viekeys_daemon::Status) -> String {
    let age = match status.stats.last_event_ms {
        Some(last) => format!(
            "{:.1}s ago",
            status.stats.uptime_ms.saturating_sub(last) as f64 / 1000.0
        ),
        None => "never".to_owned(),
    };
    format!(
        "heartbeat health={} permission={} tap={} generation={} rearms={} keys={} last_event={}",
        status.health.code(),
        status.permission.code(),
        if status.stats.tap_enabled {
            "enabled"
        } else {
            "disabled"
        },
        status.stats.tap_generation,
        status.stats.rearm_count,
        status.stats.keys_seen,
        age
    )
}

fn describe_trace(frame: &TraceFrame) -> String {
    let outcome = match frame.outcome {
        KeyOutcome::Handled => "swallowed",
        KeyOutcome::PassedThrough => "passed through",
        KeyOutcome::PostedOriginal => "replacement failed, original passed through",
    };
    format!(
        "key {} -> {} [{outcome}]",
        describe_key(&frame.key),
        describe_edit(&frame.edit)
    )
}

fn describe_key(key: &Key) -> String {
    let mut name = match key.code {
        viekeys_core::Code::Char(character) => format!("'{character}'"),
        viekeys_core::Code::Space => "space".to_owned(),
        viekeys_core::Code::Backspace => "backspace".to_owned(),
        viekeys_core::Code::Return => "return".to_owned(),
        viekeys_core::Code::Tab => "tab".to_owned(),
        viekeys_core::Code::Escape => "escape".to_owned(),
        viekeys_core::Code::Left => "left".to_owned(),
        viekeys_core::Code::Right => "right".to_owned(),
        viekeys_core::Code::Up => "up".to_owned(),
        viekeys_core::Code::Down => "down".to_owned(),
        other => format!("{other:?}"),
    };
    if key.mods.cmd {
        name = format!("cmd+{name}");
    }
    if key.mods.ctrl {
        name = format!("ctrl+{name}");
    }
    if key.mods.alt {
        name = format!("alt+{name}");
    }
    if key.mods.shift {
        name.push_str("+shift");
    }
    if key.caps {
        name.push_str("+caps");
    }
    name
}

fn describe_edit(edit: &Edit) -> String {
    match edit {
        Edit::PassThrough { .. } => "pass-through".to_owned(),
        Edit::Replace {
            back, text, replay, ..
        } => format!(
            "replace back={back} text={text:?}{}",
            replay_suffix(*replay)
        ),
        Edit::Macro {
            back, text, replay, ..
        } => format!("macro back={back} text={text:?}{}", replay_suffix(*replay)),
    }
}

fn replay_suffix(replay: Replay) -> &'static str {
    match replay {
        Replay::No => "",
        Replay::Yes => " +replay",
        Replay::YesAndStartNewSession => " +replay,new-session",
    }
}

fn client(request: Request) -> ExitCode {
    #[cfg(unix)]
    {
        let path = viekeys_daemon::server::socket_path();
        match viekeys_daemon::server::request(&path, &request) {
            Ok(Response::Status(status)) => {
                print_status(&status);
                ExitCode::SUCCESS
            }
            Ok(Response::Config(config)) => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&config).unwrap_or_else(|_| "{}".to_owned())
                );
                ExitCode::SUCCESS
            }
            Ok(Response::Ok) => ExitCode::SUCCESS,
            Ok(Response::Error(error)) => {
                eprintln!("viekeysd: {error:?}");
                ExitCode::FAILURE
            }
            Err(error) => {
                eprintln!(
                    "viekeysd: cannot reach the daemon at {}: {error}",
                    path.display()
                );
                ExitCode::FAILURE
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = request;
        eprintln!("viekeysd: this build has no IPC client (Unix sockets only)");
        ExitCode::FAILURE
    }
}

#[cfg(unix)]
fn print_status(status: &viekeys_daemon::Status) {
    println!("health      {}", status.health.code());
    println!("permission  {}", status.permission.code());
    println!("method      {}", status.method.label());
    println!("encoding    {}", status.encoding.label());
    println!(
        "language    {}",
        match status.language {
            Language::Vietnamese => "Vietnamese",
            Language::English => "English",
        }
    );
    println!(
        "app         {}",
        status
            .foreground_app
            .as_ref()
            .map_or("<none>", |app| app.as_str())
    );
    println!("uptime      {} ms", status.stats.uptime_ms);
    println!("keys seen   {}", status.stats.keys_seen);
    println!(
        "tap latency {} us (max {} us, over budget {})",
        status.stats.last_latency_us, status.stats.max_latency_us, status.stats.over_budget
    );
    println!(
        "tap         enabled={} generation={} rearms={}",
        status.stats.tap_enabled, status.stats.tap_generation, status.stats.rearm_count
    );
    println!(
        "last event  {}",
        status
            .stats
            .last_event_ms
            .map_or("<none>".to_owned(), |ms| format!("{ms} ms"))
    );
    println!(
        "edits       engine={} consumed={} posted={} failed={}",
        status.counters.keys,
        status.counters.consumed,
        status.counters.posted,
        status.counters.post_failures
    );
    println!("dropped     {}", status.dropped);
    if let Some(error) = &status.last_error {
        println!("last error  {error}");
    }
}

fn usage(message: &str) -> ExitCode {
    eprintln!("viekeysd: {message}");
    print_usage();
    ExitCode::FAILURE
}

fn print_usage() {
    println!(
        "usage: viekeysd [status|--check|run [--verbose]|config|lang vi|en|method telex|vni|simple-telex-1|simple-telex-2|encoding unicode|tcvn3|vni-windows|reload|reset-permission]"
    );
}

#[cfg(unix)]
mod signals {
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Set by the SIGINT/SIGTERM handler; only an atomic store, which is
    /// async-signal-safe.
    static STOP: AtomicBool = AtomicBool::new(false);

    extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }

    extern "C" fn on_stop(_signal: i32) {
        STOP.store(true, Ordering::Relaxed);
    }

    /// Ask the process to stop on SIGINT (2) and SIGTERM (15).
    pub(super) fn install() {
        unsafe {
            signal(2, on_stop as *const () as usize);
            signal(15, on_stop as *const () as usize);
        }
    }

    /// Whether a stop was requested.
    pub(super) fn requested() -> bool {
        STOP.load(Ordering::Relaxed)
    }
}

#[cfg(unix)]
fn install_stop_handlers() {
    signals::install();
}

#[cfg(not(unix))]
fn install_stop_handlers() {}

#[cfg(unix)]
fn stop_requested() -> bool {
    signals::requested()
}

#[cfg(not(unix))]
fn stop_requested() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use viekeys_core::{Code, Ext};

    #[test]
    fn a_trace_line_names_the_key_the_edit_and_the_resulting_text() {
        let frame = TraceFrame {
            key: Key::new(Code::Char('a')),
            edit: Edit::Replace {
                back: 1,
                text: "á".to_owned(),
                replay: Replay::No,
                ext: Ext::GrammarRewrite,
            },
            outcome: KeyOutcome::Handled,
        };
        let line = describe_trace(&frame);
        assert!(line.contains("'a'"), "{line}");
        assert!(line.contains("replace back=1"), "{line}");
        assert!(line.contains("text=\"á\""), "{line}");
        assert!(line.contains("swallowed"), "{line}");
    }

    #[test]
    fn a_pass_through_line_says_so_and_replays_are_visible() {
        let frame = TraceFrame {
            key: Key::new(Code::Space),
            edit: Edit::PassThrough {
                ext: Ext::WordBreak,
            },
            outcome: KeyOutcome::PassedThrough,
        };
        assert!(describe_trace(&frame).contains("passed through"));

        let edit = Edit::Macro {
            back: 2,
            text: "đường".to_owned(),
            replay: Replay::YesAndStartNewSession,
            ext: Ext::NormalKey,
        };
        let label = describe_edit(&edit);
        assert!(label.starts_with("macro back=2"), "{label}");
        assert!(label.contains("+replay,new-session"), "{label}");
    }

    #[test]
    fn key_labels_carry_modifiers() {
        let key = Key {
            code: Code::Char('c'),
            caps: false,
            mods: viekeys_core::Modifiers {
                ctrl: false,
                alt: false,
                shift: true,
                cmd: true,
            },
        };
        assert_eq!(describe_key(&key), "cmd+'c'+shift");
    }

    #[test]
    fn the_heartbeat_reports_health_and_last_event_age() {
        use viekeys_platform::NullTransport;

        let daemon = Daemon::new(NullTransport, Config::default());
        let line = heartbeat(&daemon.status());
        assert!(line.starts_with("heartbeat "), "{line}");
        assert!(line.contains("health=dead"), "{line}");
        assert!(line.contains("last_event=never"), "{line}");
    }
}
