//! The socket thread: ask the daemon for status and its config, carry the
//! window's changes to it.
//!
//! Two rules from the brief shape this file. The window must stay usable with
//! nothing else running, so an absent or dead socket is a state, not an error.
//! And the window must never block on IPC, so the poll's socket calls happen
//! here, on one thread, with short timeouts; the UI thread only reads the
//! snapshot. (A save asks for the daemon's config on the calling thread, see
//! [`Shared::apply_patch`]'s note: it is the person's own action, and it is what
//! makes two changes made close together both survive.)

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gokeys_core::Config;
use gokeys_daemon::ipc::{Request, Response};
use tauri::{AppHandle, Emitter};

use super::state::{LinkCommand, Shared};
use super::VIEW_EVENT;
use crate::view::DaemonView;

/// How often the socket is asked for a status snapshot.
const POLL: Duration = Duration::from_secs(2);

/// How often it is asked while a window or the panel is on screen: the
/// Việt/Anh a page shows is the one the daemon has, not one up to two seconds
/// older (`person: "the V/E switch feels slow"`).
const POLL_VISIBLE: Duration = Duration::from_millis(250);

/// How long one socket call may take before it counts as "no daemon".
const TIMEOUT: Duration = Duration::from_millis(500);

/// Start the thread. It lives as long as the app does.
///
/// `window` is the this-process claim from `single.rs`; the same loop that asks
/// the daemon for status also answers "come forward" from a second launch.
pub fn spawn(
    handle: AppHandle,
    shared: Arc<Shared>,
    commands: Receiver<LinkCommand>,
    window: super::single::Listen,
    start_engine: bool,
) {
    // The window's own thread: a click on the menu-bar icon waits 1.5 s at
    // most, and the poll below sleeps two.
    let listener_thread = std::thread::Builder::new()
        .name("gokeys-window".into())
        .spawn({
            let handle = handle.clone();
            let shared = shared.clone();
            move || super::single::serve(window, handle, shared)
        });
    if let Err(error) = listener_thread {
        eprintln!("gokeys: cannot start the window thread: {error}");
    }
    // The daemon's own events: a Việt/Anh switch made from the icon, the
    // toggle chord or another app reaches the open page at once instead of at
    // the next poll (`Request::Subscribe` streams `LanguageChanged` and friends).
    let events = shared.clone();
    let subscribed = std::thread::Builder::new()
        .name("gokeys-events".into())
        .spawn(move || super::link::subscribe(&events));
    if let Err(error) = subscribed {
        eprintln!("gokeys: cannot start the event thread: {error}");
    }
    let spawned = std::thread::Builder::new()
        .name("gokeys-ipc".into())
        .spawn(move || run(&handle, &shared, &commands, start_engine));
    if let Err(error) = spawned {
        eprintln!("gokeys: cannot start the socket thread: {error}");
    }
}

/// How long to wait before the next snapshot: a page on screen shows what the
/// engine has within a fourth of a second, a hidden one costs nothing.
pub fn poll_interval(visible: bool) -> Duration {
    if visible {
        POLL_VISIBLE
    } else {
        POLL
    }
}

/// Whether an event changes something a page draws (a keystroke does not).
fn worth_a_paint(event: &gokeys_platform::Event) -> bool {
    use gokeys_platform::Event;
    matches!(
        event,
        Event::LanguageChanged(_)
            | Event::MethodChanged(_)
            | Event::EncodingChanged(_)
            | Event::ForegroundAppChanged { .. }
            | Event::PermissionChanged(_)
            | Event::HealthChanged(_)
    )
}

/// Follow the daemon's events and wake the poll when one matters.
///
/// A kept-open connection per daemon; the loop reconnects when the engine goes
/// away or comes back, and the daemon ends a subscription whose peer closed.
pub fn subscribe(shared: &Arc<Shared>) {
    loop {
        let socket = socket_path();
        if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&socket) {
            use gokeys_daemon::ipc::Response;
            stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let asked = gokeys_daemon::ipc::write_message(&mut stream, &Request::Subscribe)
                .and_then(|()| gokeys_daemon::ipc::read_message::<_, Response>(&mut stream));
            if asked.is_ok() {
                loop {
                    match gokeys_daemon::ipc::read_message::<_, Response>(&mut stream) {
                        Ok(Response::Event(event)) => {
                            if worth_a_paint(&event) {
                                shared.wake();
                            }
                        }
                        Ok(_) => {}
                        // Timed out with nothing to say, or the engine left.
                        Err(_) => break,
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Whether something is actually accepting on the socket.
///
/// A socket *file* outlives the process that made it: after a crash the file
/// is still there and connecting is refused. Existence is therefore the wrong
/// test for "the engine is up".
fn daemon_listening(socket: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(socket).is_ok()
    }
    #[cfg(not(unix))]
    {
        socket.exists()
    }
}

/// What the window does about the daemon's process, and nothing more.
///
/// launchd owns restarts: a crashed daemon comes back by itself (`KeepAlive`)
/// and a daemon the person quits stays quit (`SuccessfulExit=false` with
/// exit 0). A window that also restarted it would compete with that policy and
/// hide a crash loop. So the window starts the daemon **once**, when it opens,
/// through launchd when a job exists; after that only the person's click on
/// "Bật goKeys" starts anything.
#[derive(Default)]
struct Lifecycle {
    /// The one start the window makes on its own has been made.
    opened: bool,
    /// The last start failed, so the window says why and offers a retry.
    failure: Option<String>,
    /// When the last start was made, to notice a daemon that never answers.
    started_at: Option<std::time::Instant>,
}

impl Lifecycle {
    /// How long a started daemon may take to answer before the window says so.
    const ANSWER_WINDOW: Duration = Duration::from_secs(5);

    /// The start the window makes on its own, once, when it opens.
    fn open_once(&mut self, start: impl FnOnce() -> Result<(), String>) {
        if self.opened || self.failure.is_some() {
            return;
        }
        self.opened = true;
        self.try_start(start);
    }

    /// The person pressed "Bật goKeys": start again, whatever happened before.
    fn retry(&mut self, start: impl FnOnce() -> Result<(), String>) {
        self.opened = true;
        self.failure = None;
        self.try_start(start);
    }

    fn try_start(&mut self, start: impl FnOnce() -> Result<(), String>) {
        match start() {
            Ok(()) => self.started_at = Some(std::time::Instant::now()),
            Err(reason) => self.failure = Some(reason),
        }
    }

    /// A status snapshot answered: the daemon is up, so no failure is shown.
    fn answered(&mut self) {
        self.started_at = None;
        self.failure = None;
    }

    /// The sentence the window shows, if anything is wrong.
    fn reason(&mut self) -> Option<String> {
        if let Some(reason) = &self.failure {
            return Some(reason.clone());
        }
        // Started, but nothing answered inside the window: launchd may not have
        // finished, or the binary is not the one this window expects.
        let started = self.started_at?;
        (started.elapsed() > Self::ANSWER_WINDOW)
            .then(|| "Đã bật goKeys nhưng không thấy bộ gõ trả lời sau 5 giây".to_string())
    }
}

/// Start the daemon, through launchd when a job is registered and by spawning
/// the binary only when that is not possible.
///
/// The child is deliberately not waited for and not tied to this window's
/// lifetime: it is the process that owns the menu-bar item, so it has to outlive
/// the window. It is started as a plain `run`, never as launchd's own copy: the
/// daemon takes a lock (`server::acquire_lock`), so a copy that finds it held
/// exits 0 quietly. `--launchd` would make it wait outside the job instead and
/// bring typing back after a Quit the person asked for. Nothing here deletes the
/// socket file — only the daemon that holds the lock may.
fn start_daemon_result() -> Result<(), String> {
    // launchd gives the daemon `KeepAlive`, so a crash is followed by a restart
    // without this window. Only when no job is registered (a terminal launch, a
    // session without a gui domain) does the window spawn it directly.
    if gokeys_daemon::login_item::start_through_launchd(&gokeys_daemon::login_item::system_runner)
        .is_ok()
    {
        return Ok(());
    }
    let daemon = std::env::current_exe()
        .ok()
        .and_then(|here| here.parent().map(|dir| dir.join("gokeysd")))
        .filter(|daemon| daemon.exists())
        .ok_or_else(|| "không tìm thấy gokeysd cạnh cửa sổ này".to_string())?;
    daemon_command(&daemon)
        .spawn()
        .map(|_child| ())
        .map_err(|error| {
            eprintln!("gokeys: cannot start {}: {error}", daemon.display());
            "không chạy được gokeysd; chi tiết đã ghi vào nhật ký".to_string()
        })
}

/// The fallback start's command, in one place so its arguments are pinned.
///
/// Exactly `run`: no `--launchd`. A copy this window starts is not launchd's
/// job, and `--launchd` would make it wait on the lock and take over later,
/// undoing a Quit the person asked for.
fn daemon_command(daemon: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(daemon);
    command
        .arg("run")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

fn run(
    handle: &AppHandle,
    shared: &Arc<Shared>,
    commands: &Receiver<LinkCommand>,
    start_engine: bool,
) {
    let socket = socket_path();
    // One start, when the window opens, and never another on its own: launchd
    // restarts a crashed daemon and leaves a quit one alone.
    let mut life = Lifecycle::default();
    if start_engine {
        life.open_once(start_daemon_result);
    }
    let mut tables = tables_stamp();
    // The window is a helper of the engine, not a second app: once the engine
    // has been seen and then stays gone (a Quit from the icon, a crash launchd
    // does not restart), this process ends with it. Five seconds is longer
    // than a launchd restart takes.
    let mut seen = false;
    let mut gone: Option<Instant> = None;
    loop {
        // A change the window asked for reaches the daemon before this poll
        // reads its config back, so the read cannot hand an older document to
        // the page: two changes made in quick succession both land.
        while let Ok(command) = commands.try_recv() {
            carry(&socket, &mut life, command);
        }
        if daemon_listening(&socket) {
            life.answered();
            shared.saw_engine();
            seen = true;
            gone = None;
        } else if seen {
            let since = *gone.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_secs(5) {
                eprintln!("gokeys: the engine is gone; closing the window process");
                handle.exit(0);
                return;
            }
        }
        let stamp = tables_stamp();
        let tables_changed = stamp != tables;
        tables = stamp;
        // The revision is read *before* the config, and a save in that window
        // is not overtaken by what the daemon still had.
        let seen = shared.revision();
        let config = fetch_config(&socket);
        publish(
            handle,
            shared,
            view_of(&socket, &mut life),
            config,
            seen,
            tables_changed,
        );

        // A visible page polls quickly; the speed costs nothing while nothing
        // is on screen.
        let wait = poll_interval(shared.visible());
        match commands.recv_timeout(wait) {
            Ok(command) => carry(&socket, &mut life, command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Do what the window asked for. A write to a daemon that is not there is not an
/// error: the config file is authoritative and the daemon reads it on start.
fn carry(socket: &Path, life: &mut Lifecycle, command: LinkCommand) {
    match command {
        LinkCommand::SetConfig(config) => {
            let _ = request(socket, &Request::SetConfig(config));
        }
        LinkCommand::RetryDaemon => life.retry(start_daemon_result),
        // While a shortcut is recorded the tap must let the keys through, so
        // the page sees the chord it is recording; `false` always follows.
        LinkCommand::Hold(hold) => {
            let _ = request(socket, &Request::HoldHotkeys(hold));
        }
        // The poll below reads the flag from `Shared`; nothing to carry.
        LinkCommand::Wake => {}
    }
}

/// The socket every call goes to.
pub(crate) fn socket_path() -> PathBuf {
    gokeys_daemon::config_file::state_dir().join("daemon.sock")
}

/// The daemon's own config, which is the document the menu bar, the toggle
/// hotkey and `gokeysctl` change while this window is open.
///
/// `None` when nothing answered: the caller then falls back to the file, which
/// is what the daemon wrote last and what it reads when it starts.
pub(crate) fn fetch_config(socket: &Path) -> Option<Config> {
    match request(socket, &Request::GetConfig) {
        Ok(Response::Config(config)) => Some(config),
        Ok(other) => {
            eprintln!("gokeys: the daemon answered a config request with {other:?}");
            None
        }
        Err(_) => None,
    }
}

/// The two tables beside the config, by modification time.
///
/// They change without a config change — a first-seen app the daemon records,
/// `gokeysctl app` — and the page that shows them has to re-read them within
/// one poll. A file that is not there yet is no timestamp, not an error.
fn tables_stamp() -> (Option<SystemTime>, Option<SystemTime>) {
    let dir = gokeys_daemon::config_file::state_dir();
    let stamp = |name: &str| {
        std::fs::metadata(dir.join(name))
            .and_then(|meta| meta.modified())
            .ok()
    };
    (stamp("apps.json"), stamp("macros.json"))
}

/// Adopt a snapshot and tell the window when it changed.
///
/// `seen` is the config revision the caller read before asking the daemon: a
/// save that landed in between is newer than the answer, so the answer is
/// dropped and the next poll brings the saved document back.
fn publish(
    handle: &AppHandle,
    shared: &Arc<Shared>,
    daemon: DaemonView,
    config: Option<Config>,
    seen: u64,
    tables: bool,
) {
    let adopted = config.is_some_and(|config| shared.adopt_config(config, seen));
    if !shared.set_daemon(daemon) && !adopted && !tables {
        return;
    }
    let view = shared.view();
    let _ = handle.emit(VIEW_EVENT, &view);
}

fn view_of(socket: &Path, life: &mut Lifecycle) -> DaemonView {
    match request(socket, &Request::Status) {
        Ok(Response::Status(status)) => DaemonView::from_status(&status),
        Ok(other) => {
            eprintln!("gokeys: the daemon answered a status request with {other:?}");
            offline_with(life)
        }
        Err(_) => offline_with(life),
    }
}

/// No daemon answered: the window says why it stopped trying, if it did.
fn offline_with(life: &mut Lifecycle) -> DaemonView {
    let mut view = DaemonView::offline();
    if let Some(reason) = life.reason() {
        view.reason = reason;
        view.retry = true;
    }
    view
}

#[cfg(unix)]
pub(crate) fn request(socket: &Path, message: &Request) -> Result<Response, String> {
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(TIMEOUT)))
        .map_err(|error| error.to_string())?;
    gokeys_daemon::ipc::write_message(&mut stream, message).map_err(|error| error.to_string())?;
    gokeys_daemon::ipc::read_message::<_, Response>(&mut stream).map_err(|error| error.to_string())
}

#[cfg(not(unix))]
pub(crate) fn request(_socket: &Path, _message: &Request) -> Result<Response, String> {
    Err("this platform has no daemon socket yet".to_string())
}

#[cfg(test)]
mod tests {
    use super::Lifecycle;
    use std::time::Duration;

    /// A page on screen is refreshed four times a second; a hidden one every two.
    /// This is the Việt/Anh a person sees after switching from the menu bar or
    /// another app (`person: the V/E switch feels slow`).
    #[test]
    fn a_visible_page_is_refreshed_fast() {
        assert_eq!(super::poll_interval(true), Duration::from_millis(250));
        assert_eq!(super::poll_interval(false), Duration::from_secs(2));
    }

    /// The events that change what a page draws wake the poll; a keystroke does
    /// not, or the socket thread would be woken on every letter.
    #[test]
    fn only_drawn_events_wake_the_poll() {
        use gokeys_platform::Event;
        assert!(super::worth_a_paint(&Event::LanguageChanged(
            gokeys_core::Language::English
        )));
        assert!(super::worth_a_paint(&Event::HealthChanged(
            gokeys_platform::Health::Healthy
        )));
        let key = Event::Keystroke {
            key: gokeys_core::Key::new(gokeys_core::Code::Char('a')),
            outcome: gokeys_platform::KeyOutcome::PassedThrough,
        };
        assert!(!super::worth_a_paint(&key));
        assert!(!super::worth_a_paint(&Event::Shutdown));
    }

    /// The poll's own request, over a real socket: what the daemon answers with
    /// is the config the window adopts, so a change made from the menu bar, the
    /// toggle hotkey or `gokeysctl` shows within one poll.
    #[cfg(unix)]
    #[test]
    fn the_poll_reads_the_config_the_daemon_has() {
        use gokeys_core::Method;

        let dir = std::env::temp_dir().join(format!("gokeys-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a temporary state directory");
        let socket = dir.join("daemon.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).expect("bind the socket");
        let expected = gokeys_core::Config {
            method: Method::Vni,
            ..gokeys_core::Config::default()
        };
        let answered = expected.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("the window connects");
            let asked: super::Request = gokeys_daemon::ipc::read_message(&mut stream)
                .expect("the window asks for a config");
            assert_eq!(asked, super::Request::GetConfig);
            gokeys_daemon::ipc::write_message(&mut stream, &super::Response::Config(answered))
                .expect("the daemon answers");
        });

        let fetched = super::fetch_config(&socket).expect("the daemon answered");
        assert_eq!(fetched.method, Method::Vni);
        server.join().expect("the fake daemon finished");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The fallback start runs plain `run`: never `--launchd`, which would wait
    /// outside launchd's job and bring typing back after a Quit.
    #[test]
    fn the_fallback_start_is_a_plain_run() {
        let command = super::daemon_command(std::path::Path::new("/tmp/gokeysd"));
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["run"], "the fallback must not pass --launchd");
        assert_eq!(command.get_program().to_string_lossy(), "/tmp/gokeysd");
    }

    /// The window starts the daemon once, when it opens, and never again on its
    /// own: launchd owns restarts.
    #[test]
    fn one_start_on_open_and_none_after() {
        let mut life = Lifecycle::default();
        let mut starts = 0;
        life.open_once(|| {
            starts += 1;
            Ok(())
        });
        assert_eq!(starts, 1);
        // The open-time start cannot happen twice, whatever the caller does.
        life.open_once(|| {
            starts += 1;
            Ok(())
        });
        assert_eq!(starts, 1, "the window does not start a second daemon");
    }

    /// A failed start is remembered with its reason and does not retry by itself.
    #[test]
    fn a_failed_start_says_why_and_waits_for_the_person() {
        let mut life = Lifecycle::default();
        life.open_once(|| Err("không tìm thấy gokeysd cạnh cửa sổ này".to_string()));
        assert_eq!(
            life.reason().as_deref(),
            Some("không tìm thấy gokeysd cạnh cửa sổ này")
        );
        // Polling does not start anything, so the reason stays until the person
        // asks again.
        assert!(life.reason().is_some());
    }

    /// The person's click starts it: exactly once.
    #[test]
    fn the_click_starts_once() {
        let mut life = Lifecycle::default();
        life.open_once(|| Ok(()));
        let mut starts = 0;
        life.retry(|| {
            starts += 1;
            Ok(())
        });
        assert_eq!(starts, 1);
        assert!(life.reason().is_none(), "a start clears the last failure");
    }

    /// A daemon that was started but never answered is reported after five
    /// seconds, and an answer clears it.
    #[test]
    fn a_silent_daemon_is_reported_after_five_seconds() {
        let mut life = Lifecycle::default();
        life.open_once(|| Ok(()));
        assert!(life.reason().is_none(), "not yet: it may still be starting");
        std::thread::sleep(std::time::Duration::from_millis(10));
        let said = Lifecycle {
            started_at: Some(std::time::Instant::now() - std::time::Duration::from_secs(6)),
            ..Default::default()
        }
        .reason();
        assert!(said.is_some(), "{said:?}");
        life.answered();
        assert!(life.reason().is_none(), "an answer ends the wait");
    }
}
