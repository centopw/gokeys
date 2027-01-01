//! `gokeysd`: the headless goKeys daemon.
//!
//! Command surface (installer contract, coordinator #125):
//!
//! * no arguments, or `status` — print the status snapshot and exit 0;
//! * `--check` — one line per grant (Accessibility, post events), whether an old
//!   Input Monitoring entry blocks the letters, and the stale-entry state, naming
//!   the System Settings pane to open; exit 0 only when capture and injection can both work;
//!   starts no tap;
//! * `run [--verbose]` — start the transport and stay in the foreground until
//!   SIGINT/SIGTERM; `--verbose` prints one line per key (key, engine decision,
//!   resulting text) and a five-second heartbeat with tap health and last-event
//!   age.
//!
//! It must work when launched by launchd from `goKeys.app`, not only from a
//! terminal: paths come from `$HOME`/`$GOKEYS_STATE_DIR`, never the working
//! directory, and a missing Accessibility grant is a visible state that is
//! re-checked every two seconds — the user grants it while the app is running,
//! which is exactly the flow the settings UI shows. Nothing here terminates on
//! a missing permission.

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gokeys_core::{Config, Edit, Encoding, Key, Language, Method, Replay};
use gokeys_daemon::config_file;
use gokeys_daemon::ipc::Request;
#[cfg(unix)]
use gokeys_daemon::ipc::Response;
use gokeys_daemon::processor::TraceFrame;
use gokeys_daemon::{lock_daemon, Daemon};
#[cfg(target_os = "linux")]
use gokeys_platform::Injector;
use gokeys_platform::{KeyOutcome, Transport};

#[cfg(target_os = "macos")]
mod menu_actions;

/// How often capture is retried after a permission failure.
const RETRY_INTERVAL: Duration = Duration::from_secs(2);

/// The run loop's idle bound: it polls at least this often, and the tap's
/// unpark makes a queued event act at once instead of a tick later.
const TICK: Duration = Duration::from_millis(100);

/// How often `run` prints its heartbeat.
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);

/// How often the other typing engine is looked for, at most.
///
/// One `openkey_running` asks the workspace about every running app — 178 µs
/// with 63 apps — and the tick is 100 ms, so asking each tick spends about a
/// fifth of a core all day on a laptop battery (`#262`). A pause up to a
/// second late costs nothing: the keys typed in that second are not lost.
const ENGINE_PROBE_INTERVAL: Duration = Duration::from_secs(1);

#[cfg(target_os = "macos")]
fn build_daemon(config: Config, path: std::path::PathBuf) -> Daemon<gokeys_macos::MacTransport> {
    Daemon::with_injector(
        gokeys_macos::MacTransport::new(),
        config,
        Box::new(gokeys_macos::CgEventInjector::new()),
    )
    .with_config_path(path)
    .with_launch_agents(gokeys_daemon::login_item::default_dir())
    .with_support_dir(Some(gokeys_daemon::login_item::support_dir()))
}

#[cfg(target_os = "windows")]
fn build_daemon(
    config: Config,
    path: std::path::PathBuf,
) -> Daemon<gokeys_windows::WindowsTransport> {
    Daemon::with_injector(
        gokeys_windows::WindowsTransport::new(),
        config,
        Box::new(gokeys_windows::WindowsInjector::new()),
    )
    .with_config_path(path)
    .with_launch_agents(gokeys_daemon::login_item::default_dir())
    .with_support_dir(Some(gokeys_daemon::login_item::support_dir()))
}

#[cfg(target_os = "linux")]
fn build_daemon(config: Config, path: std::path::PathBuf) -> Daemon<gokeys_linux::LinuxTransport> {
    let transport = gokeys_linux::LinuxTransport::new();
    let injector: Box<dyn Injector> = Box::new(transport.injector());
    Daemon::with_injector(transport, config, injector)
        .with_config_path(path)
        .with_launch_agents(gokeys_daemon::login_item::default_dir())
        .with_support_dir(Some(gokeys_daemon::login_item::support_dir()))
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    let rest: Vec<String> = args.collect();
    match command.as_deref() {
        None | Some("status") => status(),
        Some("--check" | "check") => check(),
        Some("--letters" | "letters") => letters(),
        Some("run") => run(run_options(&rest)),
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
            Some("unicode-compound" | "unicodecompound" | "compound") => {
                client(Request::SetEncoding(Encoding::UnicodeCompound))
            }
            Some("cp1258" | "vietnamese-locale-cp-1258") => {
                client(Request::SetEncoding(Encoding::Cp1258))
            }
            _ => usage(
                "encoding needs `unicode`, `tcvn3`, `vni-windows`, `unicode-compound` or `cp1258`",
            ),
        },
        Some("quit-viekeys" | "quit-predecessor") => client(Request::QuitPredecessor),
        Some("macros") => client(Request::GetMacros),
        Some("learned") => client(Request::GetLearned),
        Some("apps") => client(Request::GetApps),
        Some("convert") => match rest.first() {
            None => usage("convert needs the text to convert"),
            Some(text) => client(Request::ConvertText {
                text: text.clone(),
                options: config_file::load_or_default(&config_file::default_path())
                    .map_or_else(|_| Default::default(), |config| config.convert),
            }),
        },
        Some("quick-convert") => client(Request::ConvertClipboard),
        Some("remove-login-item") => remove_login_item(),
        Some("settings") => {
            // The contract: `gokeys-settings --page <key>`.
            let page = rest
                .iter()
                .position(|argument| argument == "--page")
                .and_then(|index| rest.get(index + 1))
                .map_or("", String::as_str);
            match gokeys_daemon::settings_window::open(page) {
                Ok(_) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("gokeysd: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("help" | "-h" | "--help") => {
            print_usage();
            ExitCode::SUCCESS
        }
        Some(other) => usage(&format!("unknown command `{other}`")),
    }
}

/// Take the daemon lock, or say who holds it and offer to replace that daemon.
///
/// Rule 11: a second start must never be a silent no-op. It names the holder by
/// pid, and the offer is answered by *asking the daemon over its socket* to stop
/// — never by signalling a pid, which a reused pid could make someone else's
/// process (`docs/01-liveness.md` §6 rule 11).
#[cfg(unix)]
fn claim_daemon_lock(
    replace: bool,
    launchd: bool,
    successor: bool,
) -> Result<Option<gokeys_daemon::server::DaemonLock>, ExitCode> {
    let lock_path = gokeys_daemon::server::lock_path();
    let socket = gokeys_daemon::server::socket_path();
    match gokeys_daemon::server::acquire_lock(&lock_path) {
        Ok(Some(lock)) => Ok(Some(lock)),
        Ok(None) => {
            match second_start(replace, launchd, successor) {
                // The job's own copy waits for the lock and takes over the
                // moment the running daemon dies: that is the crash recovery,
                // with "khởi động cùng máy" on or off.
                SecondStart::Wait => wait_for_lock(&lock_path, None),
                // The recovery's whole purpose can wait a moment longer than a
                // key; a copy still waiting after that is a stray, and it must
                // leave (see `SUCCESSOR_WAIT`).
                SecondStart::WaitFor => {
                    wait_for_lock(&lock_path, Some(Instant::now() + SUCCESSOR_WAIT))
                }
                // Any other copy steps aside and says so on the line: nobody
                // asked it a question, and a modal alert on a copy no person
                // started is the bug `#142` item 1 found.
                SecondStart::StepAside => {
                    let pid = gokeys_daemon::server::holder_pid(&lock_path);
                    println!("gokeysd: {}", second_instance_message(pid));
                    Ok(None)
                }
                SecondStart::Replace => replace_daemon(
                    &lock_path,
                    &socket,
                    &gokeys_daemon::login_item::system_runner,
                    TAKEOVER_TIMEOUT,
                ),
            }
        }
        Err(error) => {
            eprintln!("gokeysd: cannot take {}: {error}", lock_path.display());
            Err(ExitCode::FAILURE)
        }
    }
}

/// What a start that found the daemon lock held does.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SecondStart {
    /// Wait for the lock: the copy launchd started, which is the successor.
    Wait,
    /// Wait for the lock for a few seconds only: the recovery's successor,
    /// which nobody can boot out, so it must leave on its own.
    WaitFor,
    /// Print the line and leave: a plain second start.
    StepAside,
    /// Stop the running daemon and take its place (`--take-over`).
    Replace,
}

/// The decision, on its three flags, so `--take-over` cannot be ignored silently.
///
/// A launchd copy always wins the wait: it is the job's own, and its wait has no
/// end because launchd is what stops it. A recovery successor comes next: it
/// waits for the daemon it replaced, never for a person's answer.
#[cfg(unix)]
fn second_start(replace: bool, launchd: bool, successor: bool) -> SecondStart {
    if launchd {
        SecondStart::Wait
    } else if successor {
        SecondStart::WaitFor
    } else if replace {
        SecondStart::Replace
    } else {
        SecondStart::StepAside
    }
}

/// Replace the running daemon: the job goes first, then the ask, then the lock.
///
/// The bootout is deliberate order, not tidiness: a waiting successor holds no
/// claim a later bootout would release, and it would take the lock back from
/// under the replacement, so the job is removed before the lock is waited for.
#[cfg(unix)]
fn replace_daemon(
    lock_path: &std::path::Path,
    socket: &std::path::Path,
    runner: gokeys_daemon::login_item::Runner<'_>,
    timeout: std::time::Duration,
) -> Result<Option<gokeys_daemon::server::DaemonLock>, ExitCode> {
    let _ = gokeys_daemon::login_item::bootout(runner);
    match gokeys_daemon::server::take_over(socket, lock_path, timeout) {
        Ok(Some(lock)) => {
            println!("gokeysd: replaced the running daemon");
            Ok(Some(lock))
        }
        Ok(None) => {
            eprintln!(
                "gokeysd: the running daemon did not stop within {} s; leaving it alone",
                timeout.as_secs()
            );
            Ok(None)
        }
        Err(error) => {
            eprintln!("gokeysd: cannot take {}: {error}", lock_path.display());
            Ok(None)
        }
    }
}

/// How long a replacement waits for the old daemon to let go of the lock.
const TAKEOVER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// How often the launchd successor looks at the daemon lock.
const SUCCESSOR_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// How long the recovery's successor waits for the lock before leaving.
///
/// The lock is handed over in milliseconds; anything still waiting after this is
/// a stray. A stray has no job to boot it out (it is deliberately not
/// `--launchd`), so it would bring typing back after a `Quit` and could steal a
/// `--take-over`. Leaving is the only safe end for a copy nobody owns.
const SUCCESSOR_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Wait for the daemon lock as a successor, and take it when it frees.
///
/// Nothing else happens before the lock: no tap, no menu bar, no socket, so a
/// waiting successor is a second process with no surface and no work. launchd's
/// copy (`deadline` none) leaves when launchd stops the job (`bootout` at
/// `Quit`, at a takeover, or at an uninstall), which arrives as `SIGTERM`. The
/// recovery's successor has a deadline instead: past it, nobody is going to
/// stop the old daemon, so it leaves rather than sit outside anyone's job.
#[cfg(unix)]
fn wait_for_lock(
    lock_path: &std::path::Path,
    deadline: Option<Instant>,
) -> Result<Option<gokeys_daemon::server::DaemonLock>, ExitCode> {
    println!("gokeysd: waiting for the running daemon to stop");
    loop {
        if stop_requested() {
            return Ok(None);
        }
        match gokeys_daemon::server::acquire_lock(lock_path) {
            Ok(Some(lock)) => {
                println!("gokeysd: took over from the daemon that stopped");
                return Ok(Some(lock));
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("gokeysd: cannot take {}: {error}", lock_path.display());
                return Err(ExitCode::FAILURE);
            }
        }
        if let Some(deadline) = deadline {
            if Instant::now() >= deadline {
                println!("gokeysd: the running daemon did not stop; leaving it alone");
                return Ok(None);
            }
        }
        std::thread::sleep(SUCCESSOR_POLL);
    }
}

/// What a second start says: the holder by pid, and what will happen to it.
fn second_instance_message(pid: Option<u32>) -> String {
    let who = pid.map_or_else(
        || "another instance is running".to_owned(),
        |pid| format!("another instance is running (pid {pid})"),
    );
    // The offer, for a start nobody asked a question about: the command that
    // replaces it, and what doing nothing does.
    format!(
        "{who}; `gokeysd run --take-over` stops it and starts this one, anything else leaves it alone"
    )
}

/// `remove-login-item`: the uninstall step.
///
/// Removes the job from both places it can live (`login_item::remove_all`), so
/// nothing is left for launchd to start after the app is gone. The installer
/// calls it; a person can too.
fn remove_login_item() -> ExitCode {
    let Some(agents) = gokeys_daemon::login_item::default_dir() else {
        eprintln!("gokeysd: HOME is not set, so there is no login item to remove");
        return ExitCode::FAILURE;
    };
    let support = gokeys_daemon::login_item::support_dir();
    match gokeys_daemon::login_item::remove_all(
        &agents,
        &support,
        &gokeys_daemon::login_item::system_runner,
    ) {
        Ok(()) => {
            println!("gokeysd: login item removed");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gokeysd: cannot remove the login item: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `status`: the snapshot from the running daemon, or the local state when no
/// daemon is reachable. Always exits 0, because "no daemon" is an answer.
fn status() -> ExitCode {
    #[cfg(unix)]
    {
        let path = gokeys_daemon::server::socket_path();
        match gokeys_daemon::server::request(&path, &Request::Status) {
            Ok(Response::Status(status)) => {
                print_status(&status);
                return ExitCode::SUCCESS;
            }
            Ok(Response::Error(error)) => eprintln!("gokeysd: {error:?}"),
            Ok(_) => eprintln!("gokeysd: unexpected reply to a status request"),
            Err(error) => println!("daemon      not running ({}: {error})", path.display()),
        }
    }
    print_permission_block();
    ExitCode::SUCCESS
}

/// `--check`: one line per permission, no tap started.
///
/// Exit 0 only when capture and injection can both work (both grants, letters
/// not blocked):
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

/// `--letters`: whether Input Monitoring withholds letters from a tap here.
///
/// One line, no tap, no prompt, no state written. This is the question a running
/// daemon has to ask *another* process: macOS caches its own answer per process,
/// so after the person removes the old entry the daemon still hears "blocked"
/// until it restarts ([`gokeys_daemon::letters`]).
fn letters() -> ExitCode {
    #[cfg(target_os = "macos")]
    {
        let probe = gokeys_macos::MacPermission::new();
        if probe.signals().letters_blocked {
            println!("blocked");
        } else {
            println!("not blocked");
        }
        ExitCode::SUCCESS
    }
    #[cfg(not(target_os = "macos"))]
    {
        println!("unsupported");
        ExitCode::FAILURE
    }
}

/// Print Accessibility, post-event access, blocked letters and the stale state.
///
/// Returns whether goKeys can type (the exit-code rule for `--check`).
fn print_permission_block() -> bool {
    #[cfg(target_os = "macos")]
    {
        let report = gokeys_macos::check_permissions();
        print_grant(
            "accessibility",
            report.accessibility,
            "Privacy & Security > Accessibility",
        );
        print_grant(
            "post events",
            report.post_events,
            "Privacy & Security > Accessibility",
        );
        println!(
            "letters            {}",
            if report.letters_blocked {
                "blocked (remove goKeys from Privacy & Security > Input Monitoring)"
            } else {
                "not blocked"
            }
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
        println!("post events        unsupported on this platform");
        println!("stale entry        no");
        false
    }
}

/// Name the grants capture is still waiting for, and the panes they live in.
///
/// `run` requires Accessibility (tap + posting); a missing one is the only reason capture does
/// not start, so the line says which.
#[cfg(target_os = "macos")]
fn missing_grants_line() -> Option<String> {
    let report = gokeys_macos::check_permissions();
    let mut missing = Vec::new();
    if !report.accessibility {
        missing.push("accessibility (Privacy & Security > Accessibility)");
    }
    if !report.post_events {
        missing.push("post events (Privacy & Security > Accessibility)");
    }
    if report.letters_blocked {
        missing.push("letters (remove goKeys from Privacy & Security > Input Monitoring)");
    }
    if missing.is_empty() {
        None
    } else {
        Some(format!(
            "capture cannot type yet; missing: {}",
            missing.join(", ")
        ))
    }
}

/// The message a start that failed shows and prints.
///
/// Rule 9 wants the reason, what is missing and what happens next in one place:
/// the alert cannot scroll, so the retry is stated rather than implied.
fn startup_failure_message(reason: &str, missing: Option<&str>, retry_secs: u64) -> String {
    let mut message = format!("capture did not start: {reason}");
    if let Some(missing) = missing {
        message.push('\n');
        message.push_str(missing);
    }
    message.push_str(&format!(
        "\ngoKeys vẫn chạy và thử lại mỗi {retry_secs} giây. Mở System Settings > Quyền riêng tư & Bảo mật để cấp quyền."
    ));
    message
}

#[cfg(not(target_os = "macos"))]
fn missing_grants_line() -> Option<String> {
    None
}

/// The pane that grants the first missing permission.
///
/// Rule 5's deep link: the alert opens this pane, not the top of System
/// Settings, because "Privacy & Security" has three pages and the person cannot
/// tell which one is theirs. It takes the report, so the choice is testable
/// without the real grants.
#[cfg(target_os = "macos")]
fn missing_pane_in(report: gokeys_macos::PermissionReport) -> Option<gokeys_macos::SettingsPane> {
    if !report.accessibility || !report.post_events {
        Some(gokeys_macos::SettingsPane::Accessibility)
    } else if report.letters_blocked {
        Some(gokeys_macos::SettingsPane::InputMonitoring)
    } else {
        None
    }
}

/// The grants still missing, in Vietnamese, for the alert.
///
/// The English line (`missing_grants_line`) is for the log; this one is read by
/// a person, and the alert's other text is Vietnamese too (`#142` item 7).
#[cfg(target_os = "macos")]
fn missing_grants_sentence(report: gokeys_macos::PermissionReport) -> String {
    let mut missing = Vec::new();
    if !report.accessibility {
        missing.push("quyền Trợ năng (Accessibility)");
    }
    if !report.post_events {
        missing.push("quyền Gửi sự kiện (Accessibility)");
    }
    // Only when the other two grants are in place: otherwise the sentence would
    // name the Input Monitoring removal while the button opens Accessibility,
    // and an update from a build signed with another key can leave both.
    if report.letters_blocked && report.accessibility && report.post_events {
        return "Mục goKeys cũ trong Giám sát đầu vào đang chặn phím: xoá mục đó đi.".to_owned();
    }
    if missing.is_empty() {
        "Chưa bắt được phím vì lý do khác.".to_owned()
    } else {
        format!("goKeys còn thiếu {}.", missing.join(" và "))
    }
}

/// Whether a question can be asked here at all.
///
/// Only the installed app asks: a `target/` build, a run from a terminal or a
/// job launch (`--launchd`) prints its answer, because a modal alert there
/// would hang a script or ask a question nobody is waiting for (`#142` item 4).
#[cfg(target_os = "macos")]
fn can_ask() -> bool {
    can_ask_in(
        gokeys_daemon::login_item::installed_app().is_some(),
        std::io::IsTerminal::is_terminal(&std::io::stdin()),
    )
}

/// [`can_ask`] on its two facts, for the test.
#[cfg(target_os = "macos")]
fn can_ask_in(installed_app: bool, terminal: bool) -> bool {
    installed_app && !terminal
}

/// Show a failed start and deep-link the pane that fixes it, once the menu bar
/// and the capture loop are up.
///
/// The alert is the whole surface an `LSUIElement` process has (rule 9), and the
/// button is rule 5's production deep link. It is queued on the main run loop
/// rather than run in place: the retry the message promises lives on the worker,
/// and a modal alert on the main thread before the loop spins would hold the
/// menu bar back with it (`#142` item 3).
#[cfg(target_os = "macos")]
fn offer_settings_later(reason: &str) {
    if !can_ask() {
        return;
    }
    let report = gokeys_macos::check_permissions();
    let message =
        startup_failure_dialog(&missing_grants_sentence(report), RETRY_INTERVAL.as_secs());
    let pane = missing_pane_in(report);
    gokeys_daemon::clipboard::confirm_later(
        "Không bắt được phím",
        message,
        "Mở Cài đặt",
        "Đóng",
        Box::new(move || {
            let Some(pane) = pane else {
                return;
            };
            if let Err(error) = gokeys_macos::open_url(pane.url()) {
                eprintln!("gokeysd: cannot open {error}");
            }
        }),
    );
    let _ = reason;
}

/// The dialog body for a start that failed.
///
/// Vietnamese, because a person reads it; the transport's English reason is in
/// the log and on stdout (`#142` item 7).
fn startup_failure_dialog(missing: &str, retry_secs: u64) -> String {
    format!(
        "{missing}\n\ngoKeys vẫn chạy và tự thử lại mỗi {retry_secs} giây. \
         Bấm “Mở Cài đặt” để mở đúng mục trong Cài đặt Hệ thống."
    )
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

/// What `run` was asked for on the command line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RunOptions {
    /// Print every processed key.
    verbose: bool,
    /// Replace a daemon that is already running, without asking.
    take_over: bool,
    /// launchd started this copy (the plist passes it), so no person is
    /// waiting for it: it never shows an alert.
    launchd: bool,
    /// The restart after an Input Monitoring change started this copy: wait for
    /// the lock a few seconds, and leave if it does not free.
    successor: bool,
}

/// Parse `run`'s arguments.
fn run_options(arguments: &[String]) -> RunOptions {
    RunOptions {
        verbose: arguments
            .iter()
            .any(|argument| argument == "--verbose" || argument == "-v"),
        // The offer rule 11 makes is also a command, so a script or a
        // LaunchAgent retry never has to answer a modal alert.
        take_over: arguments.iter().any(|argument| argument == "--take-over"),
        launchd: arguments.iter().any(|argument| argument == "--launchd"),
        successor: arguments.iter().any(|argument| argument == "--successor"),
    }
}

fn run(options: RunOptions) -> ExitCode {
    let RunOptions {
        verbose,
        take_over,
        successor,
        ..
    } = options;
    // Only the plist's own argument marks a launchd copy: `XPC_SERVICE_NAME` is
    // inherited by every child (the settings window, a shell), so trusting it
    // made processes claim to be the job (`#160` item 5).
    let launchd = options.launchd;
    install_stop_handlers();

    // One daemon per user, claimed before anything else: the socket, the tap
    // and the menu bar item all belong to the lock holder. The kernel drops the
    // lock on any exit, including SIGKILL, so a crash never leaves a stale lock.
    #[cfg(unix)]
    let _daemon_lock = match claim_daemon_lock(take_over, launchd, successor) {
        Ok(Some(lock)) => lock,
        Ok(None) => return ExitCode::SUCCESS,
        Err(code) => return code,
    };

    // The app was called VieKeys until 2026-12-30 and kept its settings under
    // the old name. A first start after the rename takes them over once, before
    // anything reads them; the old folder is only read (`predecessor`).
    if let Some(copied) = gokeys_daemon::predecessor::import(
        &config_file::state_dir(),
        &config_file::predecessor_state_dir(),
    ) {
        if !copied.is_empty() {
            println!(
                "gokeysd: took over {} from VieKeys: {}",
                match copied.names.len() {
                    1 => "1 document".to_owned(),
                    n => format!("{n} documents"),
                },
                copied.names.join(", ")
            );
        }
        if !copied.lost.is_empty() {
            // Left in the old folder: unreadable or not valid for this build.
            // The readers fall back to the old file, so nothing is missing.
            eprintln!(
                "gokeysd: could not take over {} from VieKeys, left untouched: {}",
                match copied.lost.len() {
                    1 => "1 document".to_owned(),
                    n => format!("{n} documents"),
                },
                copied.lost.join(", ")
            );
        }
    }

    let path = config_file::default_path();
    // A damaged config is kept beside the good one and reported, never
    // overwritten silently and never a reason to stop typing.
    let (config, config_note) = config_file::load_or_default_noted::<Config>(
        &path,
        gokeys_daemon::problems::Document::Settings,
    );
    if let Some(note) = &config_note {
        eprintln!("gokeysd: {note}");
    }

    // First run with the legacy app installed: import its settings, macros and
    // per-app table once, without touching the legacy domain. Only when goKeys
    // has no settings yet — its own or the replaced app's, read or not: OpenKey
    // is older than either, and its settings must not win over them.
    let state_dir = config_file::state_dir();
    let mut imported = if gokeys_daemon::predecessor::settings_exist(&state_dir) {
        None
    } else {
        import_legacy(&state_dir)
    };

    let daemon = Arc::new(std::sync::Mutex::new(
        build_daemon(config, path.clone()).with_default_host(),
    ));
    {
        let mut daemon = lock_daemon(&daemon);
        daemon.apply_launch_at_login();
        if let Some(import) = imported.take() {
            // The daemon records the "already imported" marker itself, and only
            // when every document was written, so a failed import is retried at
            // the next start with the same legacy data still in place.
            daemon.apply_legacy_import(&import, &path);
        }
        if let Some(note) = config_note {
            daemon.host_mut().note(note);
        }
    }

    #[cfg(unix)]
    {
        let socket = gokeys_daemon::server::socket_path();
        match gokeys_daemon::server::bind(&socket) {
            Ok(listener) => {
                println!("gokeysd: listening on {}", socket.display());
                let server_daemon = Arc::clone(&daemon);
                std::thread::spawn(move || {
                    gokeys_daemon::server::serve(server_daemon, listener);
                });
            }
            Err(error) => {
                // One daemon per user, or two menu-bar items and two taps fight
                // over the same keys. A second copy steps aside.
                if socket.exists() {
                    println!(
                        "gokeysd: already running ({} is in use); leaving it alone",
                        socket.display()
                    );
                    return ExitCode::SUCCESS;
                }
                eprintln!("gokeysd: cannot bind {}: {error}", socket.display());
            }
        }
    }

    println!("gokeysd {} ({})", env!("CARGO_PKG_VERSION"), path.display());
    print_permission_block();
    // Rule 5's production caller: without this the OS prompts only existed
    // behind the settings window, so a first run was a dead menu bar and no
    // explanation. Asking is harmless when everything is granted.
    #[cfg(target_os = "macos")]
    if lock_daemon(&daemon).status().permission.needs_user_action() {
        let after = lock_daemon(&daemon).request_permission();
        println!(
            "gokeysd: asked for the grants; permission is now {}",
            after.permission.code()
        );
    }
    // Another engine may still be holding the keyboard. Starting beside it would
    // type every letter twice; the capture loop starts when it goes.
    let predecessor_lock = gokeys_daemon::predecessor::engine_lock();
    let initial = match other_engine(&predecessor_lock) {
        Some(name) => {
            println!("gokeysd: {name} is running; typing is paused until it quits");
            // The window reads these: the sentence says why, and the name feeds
            // its "Thoát …" action.
            let mut guard = lock_daemon(&daemon);
            guard
                .host_mut()
                .note(gokeys_daemon::problems::engine_pause(name));
            guard.set_paused_by_engine(Some(name.to_owned()));
            None
        }
        None => Some(lock_daemon(&daemon).start()),
    };
    let last_reason = match &initial {
        None => None,
        Some(Ok(())) => {
            println!("gokeysd: capture started");
            None
        }
        Some(Err(error)) => {
            let message = startup_failure_message(
                &error.to_string(),
                missing_grants_line().as_deref(),
                RETRY_INTERVAL.as_secs(),
            );
            println!("gokeysd: {}", message.replace('\n', "\ngokeysd: "));
            // The alert itself is shown further down, once the menu bar and the
            // retry loop are up (`#142` item 3).
            Some(error.to_string())
        }
    };

    // A refused Input Monitoring entry can be removed while this process runs,
    // and macOS keeps answering the refusal for this process: watch the fix from
    // a fresh process and restart onto it (`letters`). Its own thread, so the
    // ask never lands on the main thread or the key path.
    #[cfg(target_os = "macos")]
    {
        let watcher = Arc::clone(&daemon);
        if let Err(error) = std::thread::Builder::new()
            .name("gokeysd-letters".to_owned())
            .spawn(move || supervise_letters(watcher))
        {
            eprintln!("gokeysd: cannot watch Input Monitoring: {error}");
        }
    }

    // The status item must live on the main thread. When AppKit can create it,
    // the capture loop moves to a worker; otherwise the loop stays here and the
    // daemon still captures, it is just not visible.
    #[cfg(target_os = "macos")]
    {
        let menu = menu_actions::DaemonMenu::new(Arc::clone(&daemon));
        let installed = gokeys_macos::install_menu_bar(Box::new(menu));
        if !installed {
            // Rule 9 again, the other half: a failed status item leaves a
            // capture-only process, which is exactly the "alive but invisible"
            // state. It is recorded where the window and `status` can show it.
            let line = gokeys_daemon::problems::NO_MENU_BAR;
            println!("gokeysd: {line}");
            lock_daemon(&daemon).host_mut().note(line);
        }
        if installed {
            println!("gokeysd: menu bar item installed (vn/en, ! when capture is down)");
            let worker_daemon = Arc::clone(&daemon);
            let worker_reason = last_reason.clone();
            let spawned = std::thread::Builder::new()
                .name("gokeysd-loop".to_owned())
                .spawn(move || daemon_loop(worker_daemon, verbose, worker_reason));
            match spawned {
                Ok(_worker) => {
                    // Rule 9: an `LSUIElement` app has no terminal to explain
                    // itself in, and rule 5 wants the button that opens the
                    // exact pane. It goes up now — the menu item is installed
                    // and the retry loop is on its own thread, so the message's
                    // "tự thử lại mỗi 2 giây" is true while it is open.
                    #[cfg(target_os = "macos")]
                    if let Some(reason) = &last_reason {
                        offer_settings_later(reason);
                    }
                    #[cfg(not(target_os = "macos"))]
                    let _ = &last_reason;
                    gokeys_macos::run_menu_loop();
                    lock_daemon(&daemon).stop();
                    println!("gokeysd: stopped");
                    return ExitCode::SUCCESS;
                }
                Err(error) => {
                    eprintln!("gokeysd: cannot spawn the capture loop: {error}");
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

/// The other typing engine that must keep goKeys paused, if one is running.
///
/// The engine of the app these names replaced is found by the lock it holds
/// (`predecessor`); the legacy OpenKey app is found through the macOS workspace,
/// which `gokeys_macos` answers without a run loop. The old engine wins when
/// both run: it is the one the notice's action can quit.
fn other_engine(predecessor_lock: &std::path::Path) -> Option<&'static str> {
    if gokeys_daemon::predecessor::engine_running(predecessor_lock) {
        return Some("VieKeys");
    }
    #[cfg(target_os = "macos")]
    if gokeys_macos::openkey::openkey_running() {
        return Some("OpenKey");
    }
    None
}

/// Whether the other-engine probe is due, given when it last ran.
///
/// Split out from the loop so the rule can be tested without a daemon: a probe
/// per tick is what `#262` measured, and resume depends on the probe still
/// running once the other engine has quit.
fn engine_probe_due(last: Instant, now: Instant) -> bool {
    now.saturating_duration_since(last) >= ENGINE_PROBE_INTERVAL
}

/// Read the legacy app's domain and import it on the first start that finds it.
///
/// The dump goes to a temporary file in the state directory and is deleted after
/// it is read; the legacy preferences themselves are never written.
fn import_legacy(
    state_dir: &std::path::Path,
) -> Option<gokeys_daemon::legacy_import::LegacyImport> {
    let dump = state_dir.join("legacy.plist");
    if gokeys_daemon::legacy_import::dump_domain(gokeys_daemon::legacy_import::LEGACY_DOMAIN, &dump)
        .is_err()
    {
        // No legacy app on this Mac: nothing to import, and no marker either,
        // so a later legacy install is still picked up.
        return None;
    }
    let import = gokeys_daemon::legacy_import::first_run(state_dir, Some(&dump));
    let _ = std::fs::remove_file(&dump);
    // No marker here: it is written by `run` only after the daemon reports the
    // documents were saved. Marking it now meant a failed import (an unwritable
    // settings path) was recorded as done and never retried (`verifier #92` 3).
    import
}

/// How often the letter watcher looks at this process's cached answer.
#[cfg(target_os = "macos")]
const LETTERS_TICK: Duration = Duration::from_millis(500);

/// Watch for a stale Input Monitoring refusal and restart onto a fresh process.
///
/// macOS answers `IOHIDCheckAccess` per process: after the person removes the old
/// goKeys entry while this daemon runs, this process keeps hearing "denied" —
/// every letter is withheld and the status stays `Partial` — until it ends. This
/// thread asks a fresh process (`gokeysd --letters`) while the cached answer
/// still says blocked, and when that answer says the letters flow it restarts
/// the daemon: through the launchd job first, and with a bounded successor when
/// no job answers. It is a thread of its own — never the key path, never the
/// main thread — and asks one process at a time. A restart that cannot be made
/// ends the watch instead of looping, and a daemon the recovery itself started
/// never runs the watch at all (see [`started_by_recovery`]).
#[cfg(target_os = "macos")]
fn supervise_letters(daemon: Arc<std::sync::Mutex<Daemon<gokeys_macos::MacTransport>>>) {
    use gokeys_daemon::letters::{FreshCheck, Recovery, Step};

    // One person's fix, one restart: the only way a restart loop could run
    // across processes is for a daemon the recovery started to restart itself
    // again, so it does not. The mark covers one start (see `started_by_recovery`),
    // and a later start, or a person's next fix, gets a fresh watch.
    if started_by_recovery() {
        println!(
            "gokeysd: this start follows the Input Monitoring recovery; it will not restart itself again"
        );
        return;
    }

    // The transport has its own probe; this one is only the cached answer, and
    // the recovery never changes it.
    let cached = gokeys_macos::MacPermission::new();
    let fresh = SelfCheck::new();
    let mut recovery = Recovery::new();
    loop {
        let step = match recovery.tick(cached.signals().letters_blocked, Instant::now()) {
            Step::Ask => recovery.settle(fresh.letters_blocked()),
            other => other,
        };
        if step == Step::Restart {
            match restart_for_letters() {
                Ok(()) => {
                    // The lock goes first so the successor takes it at once;
                    // the socket and the menu bar are the new process's.
                    lock_daemon(&daemon).stop();
                    println!(
                        "gokeysd: Input Monitoring no longer blocks letters; restarted with the fresh answer"
                    );
                    std::process::exit(0);
                }
                Err(error) => {
                    eprintln!("gokeysd: cannot restart after the Input Monitoring change: {error}");
                    recovery.gave_up();
                    return;
                }
            }
        }
        std::thread::sleep(LETTERS_TICK);
    }
}

/// Make this daemon a new process, so the OS answers it afresh.
///
/// The job is asked first whichever copy this is: in the installed app even a
/// hand-run daemon registered the job at startup, and launchd's own copy is the
/// only successor a `Quit` can boot out. Only when no job answers does a
/// successor get started, and it is deliberately **not** `--launchd`: that wait
/// has no end and outlives the job's bootout, so a stray would bring typing back
/// after a `Quit` or steal a `--take-over` (the same reason the settings window
/// spawns a plain `run`, `apps/settings/src/app/link.rs`).
///
/// Returns only on failure: success means the job's new instance is starting, or
/// a bounded successor is waiting for the lock this process is about to drop.
/// Never leaves the keyboard dead — a failed start keeps the old daemon running,
/// visibly `Partial`, and says why.
#[cfg(target_os = "macos")]
fn restart_for_letters() -> Result<(), String> {
    mark_restarted();
    if gokeys_daemon::login_item::restart(&gokeys_daemon::login_item::system_runner).is_ok() {
        return Ok(());
    }
    let binary =
        std::env::current_exe().map_err(|error| format!("cannot find gokeysd: {error}"))?;
    successor_command(&binary)
        .spawn()
        .map(|_| ())
        .map_err(|error| {
            // No successor will run, so the next start must not think the
            // recovery restarted it.
            clear_restarted();
            format!("cannot start {}: {error}", binary.display())
        })
}

/// The recovery successor's command, in one place so its arguments are pinned.
///
/// Exactly `run --successor`: not `--launchd` (see [`restart_for_letters`]) and
/// not `--take-over` (the successor waits for our lock, it does not ask us to
/// stop).
#[cfg(target_os = "macos")]
fn successor_command(binary: &std::path::Path) -> std::process::Command {
    let mut command = std::process::Command::new(binary);
    command
        .arg("run")
        .arg("--successor")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

/// The file that marks the next daemon as one the recovery started.
#[cfg(target_os = "macos")]
fn restart_mark_path() -> std::path::PathBuf {
    config_file::state_dir().join("letters-restart")
}

/// Record that the next daemon is the one this recovery starts.
///
/// A restart loop across processes needs two processes to disagree for ever
/// (this one's cached answer "blocked", a fresh process's "not blocked"). The
/// mark bounds that to one restart per person's fix: the daemon that follows a
/// recovery restart does not restart itself for the refusal it inherited, and
/// arms once its own answer says the letters flow.
#[cfg(target_os = "macos")]
fn mark_restarted() {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    if let Err(error) = std::fs::write(restart_mark_path(), format!("{seconds}\n")) {
        eprintln!("gokeysd: cannot mark the restart: {error}");
    }
}

/// Forget the mark: the restart it announced will not happen.
#[cfg(target_os = "macos")]
fn clear_restarted() {
    let _ = std::fs::remove_file(restart_mark_path());
}

/// Whether this start is the daemon a recovery restart made, consuming the mark.
///
/// The mark is removed either way, so a stale one cannot silence a later start:
/// only the start right after the restart is covered, and only within
/// [`gokeys_daemon::letters::QUIET_AFTER_RESTART`] — a mark left behind by a
/// crash is no reason to stop watching.
#[cfg(target_os = "macos")]
fn started_by_recovery() -> bool {
    let path = restart_mark_path();
    let mark = std::fs::read_to_string(&path).ok();
    if mark.is_some() {
        clear_restarted();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    gokeys_daemon::letters::restart_suppresses(mark.as_deref(), now)
}

/// The fresh process the recovery asks: this same binary, `--letters`.
#[cfg(target_os = "macos")]
struct SelfCheck {
    binary: std::path::PathBuf,
    timeout: Duration,
}

#[cfg(target_os = "macos")]
impl SelfCheck {
    fn new() -> Self {
        Self {
            binary: std::env::current_exe().unwrap_or_default(),
            timeout: gokeys_daemon::letters::FRESH_TIMEOUT,
        }
    }
}

#[cfg(target_os = "macos")]
impl gokeys_daemon::letters::FreshCheck for SelfCheck {
    fn letters_blocked(&self) -> Option<bool> {
        use std::io::Read;

        let mut child = std::process::Command::new(&self.binary)
            .arg("--letters")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + self.timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                // A helper that failed is no answer, never "not blocked".
                Ok(Some(_)) => return None,
                Ok(None) => {}
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut text = String::new();
        child.stdout.take()?.read_to_string(&mut text).ok()?;
        gokeys_daemon::letters::parse(&text)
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
    let predecessor_lock = gokeys_daemon::predecessor::engine_lock();
    // The first probe is now; the loop repeats it at most once a second.
    let mut other = other_engine(&predecessor_lock);
    let mut last_engine_probe = Instant::now();
    let mut paused_by = other;

    // The tap unparks this thread the moment it queues work, so a toggle is
    // drained in microseconds instead of on the next tick.
    lock_daemon(&daemon).wake_here();

    while !stop_requested() {
        // The wait is outside the daemon lock: a status request or a menu
        // command must not queue behind a sleeping run loop, and the tap's
        // unpark is what makes this a microsecond wait after a switch.
        std::thread::park_timeout(TICK);
        let mut guard = lock_daemon(&daemon);
        let language_changed = guard.poll_language_changed();

        for frame in guard.take_traces() {
            if verbose {
                println!("{}", describe_trace(&frame));
            }
        }

        // Another engine can run beside this one — the engine of the app these
        // names replaced, or the legacy OpenKey app. Two taps see every key once
        // each, so its letters are typed twice: goKeys keeps its capture off
        // while either one runs, and takes the keyboard back when it quits.
        let now = Instant::now();
        if engine_probe_due(last_engine_probe, now) {
            last_engine_probe = now;
            other = other_engine(&predecessor_lock);
        }
        if let Some(name) = other {
            if guard.is_running() {
                guard.stop();
            }
            if paused_by != Some(name) {
                if let Some(previous) = paused_by {
                    guard
                        .host_mut()
                        .clear_note(&gokeys_daemon::problems::engine_pause(previous));
                }
                paused_by = Some(name);
                guard
                    .host_mut()
                    .note(gokeys_daemon::problems::engine_pause(name));
                guard.set_paused_by_engine(Some(name.to_owned()));
                println!("gokeysd: {name} is running; typing is paused until it quits");
            }
        } else if let Some(previous) = paused_by.take() {
            guard
                .host_mut()
                .clear_note(&gokeys_daemon::problems::engine_pause(previous));
            guard.set_paused_by_engine(None);
            println!("gokeysd: {previous} is gone; typing resumes");
        }
        if !guard.is_running() && other.is_none() && last_retry.elapsed() >= RETRY_INTERVAL {
            last_retry = Instant::now();
            match guard.start() {
                Ok(()) => {
                    println!("gokeysd: capture started");
                    last_reason = None;
                }
                Err(error) => {
                    let reason = error.to_string();
                    // Print when the reason changes, not every two seconds.
                    if last_reason.as_deref() != Some(reason.as_str()) {
                        println!(
                            "gokeysd: {}",
                            startup_failure_message(
                                &reason,
                                missing_grants_line().as_deref(),
                                RETRY_INTERVAL.as_secs()
                            )
                        );
                        last_reason = Some(reason);
                    }
                }
            }
        }

        if last_heartbeat.elapsed() >= HEARTBEAT_INTERVAL {
            last_heartbeat = Instant::now();
            println!("{}", heartbeat(&guard.status()));
        }

        drop(guard);
        // The icon follows the mode at once, not on the one-second tick: a
        // press whose switch the person cannot see looks like one that was
        // missed, and the next press flips the mode back. The redraw goes to
        // the main queue, so it is no part of this loop's latency.
        if language_changed {
            gokeys_daemon::refresh_menu_bar();
        }
        // A conversion queued by the chord runs here, with the lock released: the
        // alert it shows needs the main thread, which needs this lock.
        gokeys_daemon::run_pending_convert(&daemon, gokeys_daemon::clipboard::quick_convert);
    }

    let mut daemon = lock_daemon(&daemon);
    daemon.stop();
    println!("gokeysd: stopped");
    std::process::exit(0)
}

fn heartbeat(status: &gokeys_daemon::Status) -> String {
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
        gokeys_core::Code::Char(character) => format!("'{character}'"),
        gokeys_core::Code::Space => "space".to_owned(),
        gokeys_core::Code::Backspace => "backspace".to_owned(),
        gokeys_core::Code::Return => "return".to_owned(),
        gokeys_core::Code::Tab => "tab".to_owned(),
        gokeys_core::Code::Escape => "escape".to_owned(),
        gokeys_core::Code::Left => "left".to_owned(),
        gokeys_core::Code::Right => "right".to_owned(),
        gokeys_core::Code::Up => "up".to_owned(),
        gokeys_core::Code::Down => "down".to_owned(),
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
        let path = gokeys_daemon::server::socket_path();
        match gokeys_daemon::server::request(&path, &request) {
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
            Ok(Response::Learned(learned)) => {
                print_json(&learned);
                ExitCode::SUCCESS
            }
            Ok(Response::Macros(macros)) => {
                print_json(&macros);
                ExitCode::SUCCESS
            }
            Ok(Response::Apps(apps)) => {
                print_json(&apps);
                ExitCode::SUCCESS
            }
            Ok(Response::Converted { text, converted }) => match text {
                Some(text) => {
                    println!("{text}");
                    ExitCode::SUCCESS
                }
                None => {
                    println!(
                        "{}",
                        if converted {
                            "converted the clipboard"
                        } else {
                            "no text in the clipboard"
                        }
                    );
                    ExitCode::SUCCESS
                }
            },
            Ok(Response::Event(_)) => ExitCode::SUCCESS,
            Ok(Response::Ok) => ExitCode::SUCCESS,
            Ok(Response::Error(error)) => {
                eprintln!("gokeysd: {error:?}");
                ExitCode::FAILURE
            }
            Err(error) => {
                eprintln!(
                    "gokeysd: cannot reach the daemon at {}: {error}",
                    path.display()
                );
                ExitCode::FAILURE
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = request;
        eprintln!("gokeysd: this build has no IPC client (Unix sockets only)");
        ExitCode::FAILURE
    }
}

fn print_json<T: serde::Serialize>(value: &T) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".to_owned())
    );
}

#[cfg(unix)]
fn print_status(status: &gokeys_daemon::Status) {
    // The same text the menu's Copy diagnostics puts on the pasteboard: two
    // surfaces that disagreed about tap health is what rule 8 is about.
    print!("{}", gokeys_daemon::diagnostics(status));
}

fn usage(message: &str) -> ExitCode {
    eprintln!("gokeysd: {message}");
    print_usage();
    ExitCode::FAILURE
}

fn print_usage() {
    println!("usage: gokeysd <command>");
    println!();
    println!("  status              the running daemon's snapshot (or the local state)");
    println!("  --check             one line per grant, no tap started");
    println!("  --letters           one line: whether Input Monitoring withholds letters");
    println!("  run [--verbose] [--take-over] [--launchd] [--successor]");
    println!("                      capture in the foreground until SIGINT/SIGTERM;");
    println!("                      --take-over replaces a daemon that is already running;");
    println!(
        "                      --launchd is set by the agent plist: wait for the lock, no alerts;"
    );
    println!("                      --successor waits a few seconds for the lock, then leaves");
    println!("  config              print the config document");
    println!("  lang vi|en          switch Vietnamese/English");
    println!("  method telex|vni|simple-telex-1|simple-telex-2");
    println!("  encoding unicode|tcvn3|vni-windows|unicode-compound|cp1258");
    println!("  macros              print the macro table");
    println!("  learned             list the words learned from typing");
    println!("  apps                print the per-app table");
    println!("  convert <text>      convert with the convert tool's settings");
    println!("  quick-convert       convert the clipboard in place");
    println!("  settings [--page <key>]   open the settings window");
    println!("  reload              re-read config.json");
    println!("  reset-permission    forget the grants and ask again");
    println!("  remove-login-item   remove both login-item plists (uninstall)");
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
    use gokeys_core::{Code, Ext};

    #[test]
    fn the_other_engine_is_looked_for_at_most_once_a_second() {
        // A probe on every 100 ms tick cost 178 µs ten times a second all day
        // (`#262`); a second late still pauses typing, and resume rides on the
        // same probe, so the rule is "at most", never "less than".
        let start = Instant::now();
        assert!(!engine_probe_due(start, start));
        assert!(!engine_probe_due(start, start + TICK));
        assert!(!engine_probe_due(
            start,
            start + ENGINE_PROBE_INTERVAL - Duration::from_millis(1)
        ));
        assert!(engine_probe_due(start, start + ENGINE_PROBE_INTERVAL));
        assert!(engine_probe_due(
            start,
            start + ENGINE_PROBE_INTERVAL + Duration::from_secs(1)
        ));
    }

    #[test]
    fn a_second_start_decides_from_its_own_flags_only() {
        // `--take-over` is what turns "step aside" into "replace": ignoring it
        // left a wedged daemon with no way out (`#168` item 4).
        assert_eq!(second_start(false, false, false), SecondStart::StepAside);
        assert_eq!(second_start(true, false, false), SecondStart::Replace);
        assert_eq!(second_start(false, true, false), SecondStart::Wait);
        // The job's copy waits even when the flags are also given: it is not a
        // replacement, it is the successor.
        assert_eq!(second_start(true, true, true), SecondStart::Wait);
        // The recovery's successor waits for a few seconds and is never a
        // replacement: nobody can boot it out, so it must leave on its own.
        assert_eq!(second_start(false, false, true), SecondStart::WaitFor);
        assert_eq!(second_start(true, false, true), SecondStart::WaitFor);
    }

    #[test]
    fn a_restart_successor_is_bounded_and_not_launchds() {
        // `--launchd` waits for ever outside launchd's job: a leftover from it
        // brings typing back after a Quit and can steal a takeover, which is
        // why the settings window spawns a plain `run` too.
        let command = successor_command(std::path::Path::new(
            "/Applications/goKeys.app/Contents/MacOS/gokeysd",
        ));
        let arguments: Vec<&str> = command
            .get_args()
            .map(|argument| argument.to_str().expect("utf-8 arguments"))
            .collect();
        assert_eq!(arguments, ["run", "--successor"]);
        let options = run_options(&["run".to_owned(), "--successor".to_owned()]);
        assert!(options.successor);
        assert!(!options.launchd);
        assert!(!options.take_over);
        assert!(SUCCESSOR_WAIT <= Duration::from_secs(10));
    }

    #[test]
    fn replacing_removes_the_job_before_it_waits_for_the_lock() {
        // Order is the point, and time cannot show it: a fake server that
        // ACCEPTS the ask writes its arrival into the same timeline as the
        // runner's bootout, so the assertion is on the order itself even when
        // both paths are fast (`#177` item 4).
        /// Removes the scratch directory at the end of the test, passed or
        /// failed: a red run must not leave `gokeys-replace-*` behind.
        struct Scratch(std::path::PathBuf);

        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let scratch = {
            let dir = std::env::temp_dir().join(format!("gokeys-replace-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("dir");
            Scratch(dir)
        };
        let dir = scratch.0.clone();
        let lock = dir.join("daemon.lock");
        let socket = dir.join("daemon.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("socket binds");

        let timeline: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = |entry: &str, timeline: &std::sync::Arc<std::sync::Mutex<Vec<String>>>| {
            timeline
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(entry.to_owned());
        };
        // The peer: one accept, noted, then the connection is dropped so the
        // request ends at once with an error instead of a reply.
        {
            let timeline = std::sync::Arc::clone(&timeline);
            std::thread::spawn(move || {
                if let Ok((_stream, _)) = listener.accept() {
                    record("ask", &timeline);
                }
            });
        }
        let runner = {
            let timeline = std::sync::Arc::clone(&timeline);
            move |_args: &[&str]| -> std::io::Result<std::process::Output> {
                record("bootout", &timeline);
                use std::os::unix::process::ExitStatusExt;
                Ok(std::process::Output {
                    status: std::process::ExitStatus::from_raw(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        };

        let claimed = replace_daemon(
            &lock,
            &socket,
            &runner,
            std::time::Duration::from_millis(500),
        );
        assert!(
            claimed.expect("replace runs").is_some(),
            "a replacement takes the free lock"
        );
        let timeline = timeline
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        assert_eq!(
            timeline,
            vec!["bootout".to_owned(), "ask".to_owned()],
            "the job goes first, then the daemon is asked: {timeline:?}"
        );
        let _ = std::fs::remove_file(&socket);
    }

    #[test]
    fn run_parses_the_flags_the_plist_and_the_scripts_use() {
        // The plist passes `--launchd`, so the copy it starts must parse as
        // launchd's and never ask; a bare `run` is a person's start.
        let arguments = |list: &[&str]| -> Vec<String> {
            list.iter().map(|argument| (*argument).to_owned()).collect()
        };
        assert_eq!(
            run_options(&arguments(&["run"])),
            RunOptions::default(),
            "a bare run asks nobody and is not launchd's"
        );
        assert!(run_options(&arguments(&["--launchd"])).launchd);
        assert!(run_options(&arguments(&["--take-over"])).take_over);
        assert!(run_options(&arguments(&["--verbose"])).verbose);
        assert!(run_options(&arguments(&["-v"])).verbose);
        // The plist's own line, exactly as `login_item::plist` writes it.
        let plist_line = run_options(&arguments(&["--launchd"]));
        assert!(plist_line.launchd && !plist_line.take_over && !plist_line.verbose);
    }

    #[test]
    fn only_the_installed_app_outside_a_terminal_asks() {
        // `#142` item 4: `gokeysd run </dev/null` in CI must not open a modal.
        assert!(can_ask_in(true, false), "the app a person opened");
        assert!(!can_ask_in(true, true), "a run from a terminal prints");
        assert!(!can_ask_in(false, false), "a target/ build has no window");
        assert!(!can_ask_in(false, true));
    }

    #[test]
    fn the_deep_link_names_the_grant_that_is_actually_missing() {
        let all_granted = gokeys_macos::PermissionReport {
            permission: gokeys_platform::Permission::Granted,
            accessibility: true,
            post_events: true,
            letters_blocked: false,
            stale: false,
        };
        assert_eq!(missing_pane_in(all_granted), None);
        let no_accessibility = gokeys_macos::PermissionReport {
            accessibility: false,
            ..all_granted
        };
        assert_eq!(
            missing_pane_in(no_accessibility),
            Some(gokeys_macos::SettingsPane::Accessibility)
        );
        let blocked = gokeys_macos::PermissionReport {
            letters_blocked: true,
            ..all_granted
        };
        assert!(!blocked.usable());
        assert_eq!(
            missing_pane_in(blocked),
            Some(gokeys_macos::SettingsPane::InputMonitoring)
        );
        assert!(missing_grants_sentence(blocked).contains("xoá mục đó"));
        // The sentence names the same grant, so the alert and the button agree.
        assert!(missing_grants_sentence(no_accessibility).contains("Trợ năng"));
        // Both missing at once (an update from a build signed with another key
        // leaves the old entry and loses Accessibility): the button opens
        // Accessibility, so the sentence must name that, not the removal.
        let both = gokeys_macos::PermissionReport {
            accessibility: false,
            letters_blocked: true,
            ..all_granted
        };
        assert_eq!(
            missing_pane_in(both),
            Some(gokeys_macos::SettingsPane::Accessibility)
        );
        let sentence = missing_grants_sentence(both);
        assert!(sentence.contains("Trợ năng"), "{sentence}");
        assert!(!sentence.contains("xoá mục đó"), "{sentence}");
    }

    #[test]
    fn the_startup_dialog_is_vietnamese_and_promises_the_retry() {
        let dialog = startup_failure_dialog("goKeys còn thiếu quyền Trợ năng (Accessibility).", 2);
        assert!(dialog.contains("Trợ năng"), "{dialog}");
        assert!(dialog.contains("tự thử lại mỗi 2 giây"), "{dialog}");
        assert!(!dialog.contains("capture did not start"), "{dialog}");
    }

    #[test]
    fn only_the_plists_argument_marks_a_launchd_copy() {
        // `XPC_SERVICE_NAME` is inherited by children, so a copy the window
        // spawned would have claimed to be the job (`#160` item 5). The flag is
        // the only evidence, and the plist is the only place that sets it.
        assert!(run_options(&["--launchd".to_owned()]).launchd);
        assert!(!run_options(&[]).launchd);
        let plist = gokeys_daemon::login_item::plist(
            gokeys_daemon::login_item::LABEL,
            std::path::Path::new("/Applications/goKeys.app/Contents/MacOS/gokeysd"),
            &["run", "--launchd"],
        );
        assert!(plist.contains("<string>--launchd</string>"), "{plist}");
    }

    #[test]
    fn a_second_start_names_the_pid_and_both_ways_out() {
        // Rule 11: the line is the whole message a duplicate start gets, so it
        // has to name the holder and say what the two answers do.
        let named = second_instance_message(Some(4242));
        assert!(named.contains("pid 4242"), "{named}");
        assert!(named.contains("--take-over"), "{named}");
        assert!(named.contains("leaves it alone"), "{named}");
        // A holder from before the pid was recorded still gets a full message.
        let unnamed = second_instance_message(None);
        assert!(unnamed.contains("another instance is running"), "{unnamed}");
        assert!(!unnamed.contains("pid"), "{unnamed}");
    }

    #[test]
    fn a_failed_start_says_the_reason_what_is_missing_and_the_retry() {
        // Rule 9: an `LSUIElement` process has no terminal, so the alert is the
        // only place the reason can appear.
        let message = startup_failure_message(
            "tap creation refused",
            Some("capture cannot type yet; missing: post events"),
            2,
        );
        assert!(
            message.contains("capture did not start: tap creation refused"),
            "{message}"
        );
        assert!(message.contains("missing: post events"), "{message}");
        assert!(message.contains("thử lại mỗi 2 giây"), "{message}");
        // Nothing missing (no session, a refused tap) must not invent a grant.
        let bare = startup_failure_message("no window server", None, 2);
        assert!(!bare.contains("missing:"), "{bare}");
    }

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
            mods: gokeys_core::Modifiers {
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
        use gokeys_platform::NullTransport;

        let daemon = Daemon::new(NullTransport, Config::default());
        let line = heartbeat(&daemon.status());
        assert!(line.starts_with("heartbeat "), "{line}");
        assert!(line.contains("health=dead"), "{line}");
        assert!(line.contains("last_event=never"), "{line}");
    }
}
