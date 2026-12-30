//! Opening the settings window on a named page.
//!
//! The window is its own binary inside the same bundle
//! (`Contents/MacOS/gokeys-settings`), so the daemon launches it directly and
//! passes the page the menu asked for: `gokeys-settings --page <key>`.
//!
//! Not `open -b com.centopw.gokeys`: the daemon installs a status item, which
//! registers this process as a running instance of the bundle, and LaunchServices
//! answers "open the app" by activating the daemon, so no window ever appears.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The page keys the menu and the CLI may ask for.
///
/// They are the `apps/settings/ui/pages` names plus the shell's own page (`null`
/// in the window's `NAV`, `index.html`): the settings window routes its sidebar
/// with these keys.
pub const PAGES: [&str; 6] = [
    "tong-quan",
    "phim-tat",
    "go-tat",
    "chuyen-ma",
    "ung-dung",
    "gioi-thieu",
];

/// The page a keyword stands for, accepting the English menu names too.
pub fn page_for(name: &str) -> Option<&'static str> {
    let page = match name {
        "tong-quan" | "overview" => "tong-quan",
        "phim-tat" | "hotkeys" => "phim-tat",
        "go-tat" | "macros" => "go-tat",
        "chuyen-ma" | "convert" => "chuyen-ma",
        "ung-dung" | "apps" => "ung-dung",
        "gioi-thieu" | "about" => "gioi-thieu",
        // The shell's own page: the settings document itself.
        "cai-dat" | "settings" | "bo-go" | "input" | "" => "",
        _ => return None,
    };
    Some(page)
}

/// The `--page` argument for `key`; `None` when no key is needed.
///
/// The shell's own page (`index.html`) is what the window shows by default, so
/// naming it would add an argument with no meaning.
pub fn page_argument(key: &str) -> Option<String> {
    page_for(key)
        .filter(|page| !page.is_empty())
        .map(str::to_owned)
}

/// The settings binary beside this executable.
pub fn window_binary() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let window = here.parent()?.join("gokeys-settings");
    window.exists().then_some(window)
}

/// Launch the window on `page` (empty = the settings document).
///
/// A missing binary is reported, never fatal: the menu item then does nothing
/// visible, which is exactly what the daemon logs.
pub fn open(page: &str) -> Result<u32, String> {
    open_at(&window_binary(), page)
}

/// Launch `binary` on `page`; the child's pid is returned without waiting.
pub fn open_at(binary: &Option<PathBuf>, page: &str) -> Result<u32, String> {
    let Some(binary) = binary else {
        return Err(
            "no gokeys-settings beside gokeysd; the settings window cannot open".to_owned(),
        );
    };
    let mut command = Command::new(binary);
    if let Some(key) = page_argument(page) {
        command.arg("--page").arg(key);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own process group: launchd kills what is left of a job's group
        // when the job ends, and the window a person opened must survive the
        // daemon's crash, Quit or takeover (`#160` item 4).
        .process_group(0)
        // launchd's label is inherited by every descendant, and a copy that
        // reads it would think it belongs to the job. The window is not the
        // job (`#160` item 5).
        .env_remove("XPC_SERVICE_NAME")
        .spawn()
        .map(|child| child.id())
        .map_err(|error| format!("cannot open {}: {error}", binary.display()))
}

/// The binary path, without the existence test.
pub fn binary_in(dir: &Path) -> PathBuf {
    dir.join("gokeys-settings")
}

/// The settings app's single-instance socket, beside the config.
pub const WINDOW_SOCKET: &str = "window.sock";

/// How long a click on the menu-bar icon may take.
///
/// The same 1.5 s every other window request allows: after it the icon must do
/// something, and what it does is the native menu.
pub const PANEL_LIMIT: Duration = Duration::from_millis(1500);

/// Ask the settings app to show (or close) its menu-bar panel under `anchor`.
///
/// `anchor` is the status item's button, `[x, y, width, height]` in Cocoa screen
/// points with the origin at its bottom left, so the panel opens under the icon
/// on the icon's display.
///
/// The wire is decision A (board #245): connect to the app's [`WINDOW_SOCKET`],
/// send one line `panel x y w h` and read `ok` or `no` on that same connection.
/// A second line closes an open panel and still answers `ok`. When nothing is
/// listening the app is started with `--background` (no window, no Dock icon)
/// and the connect is retried until the deadline; the line is sent once, and
/// nothing at all is written after the deadline, so the panel and the caller's
/// native menu can never both appear for one click.
///
/// Returns whether the app answered `ok`. Blocking for at most [`PANEL_LIMIT`],
/// and it takes no lock — not the processor's, not the host's — so a busy or
/// paused daemon cannot deadlock it. Call it from the menu's own thread, never
/// from the event tap: the tap callback must not wait on another process.
pub fn show_panel(anchor: [f64; 4]) -> bool {
    request_panel(
        &crate::config_file::state_dir().join(WINDOW_SOCKET),
        anchor,
        PANEL_LIMIT,
        || start_background(&window_binary()),
    )
}

/// The request, with the socket, the deadline and the start injectable.
fn request_panel(
    socket: &Path,
    anchor: [f64; 4],
    limit: Duration,
    start: impl FnOnce() -> bool,
) -> bool {
    let deadline = Instant::now() + limit;
    let line = panel_line(anchor);
    let mut request = hand_over(socket, &line);
    if request.is_none() {
        // Nobody is listening: the app is not running. It starts without a
        // window and serves the line like any other launch would.
        start();
        request = retry_hand_over(socket, &line, deadline);
    }
    let Some(mut stream) = request else {
        return false;
    };
    read_answer(&mut stream, deadline)
}

/// `panel <x> <y> <w> <h>`, one decimal like the settings app reads it.
fn panel_line(anchor: [f64; 4]) -> String {
    format!(
        "panel {:.1} {:.1} {:.1} {:.1}\n",
        anchor[0], anchor[1], anchor[2], anchor[3]
    )
}

/// One line to the running app, keeping the connection for its answer.
fn hand_over(socket: &Path, line: &str) -> Option<UnixStream> {
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.write_all(line.as_bytes()).ok()?;
    let _ = stream.set_nonblocking(true);
    Some(stream)
}

/// Keep trying to reach the app while it starts, until the deadline.
fn retry_hand_over(socket: &Path, line: &str, deadline: Instant) -> Option<UnixStream> {
    loop {
        if let Some(stream) = hand_over(socket, line) {
            return Some(stream);
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(20)));
    }
}

/// Wait for `ok` or `no` on the request connection.
///
/// The connection carries the whole answer, so a closed one that never said
/// either is a refusal, not a reason to keep waiting: the click must resolve
/// before the menu is drawn.
fn read_answer(stream: &mut UnixStream, deadline: Instant) -> bool {
    let mut buffer = [0u8; 64];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return false,
            Ok(read) => {
                if let Some(answer) = answer_to(&String::from_utf8_lossy(&buffer[..read])) {
                    return answer;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => return false,
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(5)));
    }
}

/// What one answer line means: `None` is not an answer (a partial line).
fn answer_to(said: &str) -> Option<bool> {
    match said.trim() {
        "ok" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

/// Start the app with no window, so it can serve the panel line.
///
/// `gokeys-settings --background` claims `window.sock` and shows nothing until
/// a request names a panel. Its own process group and no launchd label, exactly
/// like [`open_at`]: the panel must outlive a daemon restart and must not think
/// it belongs to the job.
fn start_background(binary: &Option<PathBuf>) -> bool {
    let Some(binary) = binary else {
        return false;
    };
    Command::new(binary)
        .arg("--background")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .env_remove("XPC_SERVICE_NAME")
        .spawn()
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;

    /// Serialise the one test that changes the process environment: another
    /// test spawning a child while it is set would inherit the label.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_window_gets_its_own_process_group_and_no_launchd_label() {
        let _serial = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        /// Removes the scratch directory when the test ends, passed or failed:
        /// a red run must not leave `gokeys-window-*` behind (`#195`).
        struct Scratch(std::path::PathBuf);

        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let scratch = {
            let dir = std::env::temp_dir().join(format!("gokeys-window-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("dir");
            Scratch(dir)
        };
        let dir = scratch.0.clone();
        let out = dir.join("child.txt");
        // The stand-in window reports what a real one would inherit: its own
        // process group id, and launchd's label if it were passed down. It
        // writes a temporary name and renames it, so a reader never sees the
        // file before its content exists (`#203` item 4).
        let script = dir.join("window.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n\
                 tmp='{out}.tmp'\n\
                 printf 'pid=%s pgid=%s xpc=%s\\n' \"$$\" \"$(ps -o pgid= -p $$ | tr -d ' ')\" \"${{XPC_SERVICE_NAME:-unset}}\" > \"$tmp\"\n\
                 mv \"$tmp\" '{out}'\n",
                out = out.display()
            ),
        )
        .expect("script");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, PermissionsExt::from_mode(0o755)).expect("chmod");
        }

        // The daemon launchd started carries the label; its window must not.
        std::env::set_var("XPC_SERVICE_NAME", crate::login_item::LABEL);
        let spawned = open_at(&Some(script), "");
        std::env::remove_var("XPC_SERVICE_NAME");
        let child = spawned.expect("the stand-in window starts");

        // The rename is atomic, and the non-empty read is the belt beside it.
        // Generous on purpose: this waits for a real child shell, and the test
        // suite runs several crates' tests at once on one machine (the
        // reviewer's #314 saw the 5 s limit expire under load). A green run
        // leaves the loop as soon as the file is there, so the limit costs
        // nothing when it is not needed.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let said = loop {
            if let Ok(text) = std::fs::read_to_string(&out) {
                if !text.trim().is_empty() {
                    break text;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the child never wrote its state"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let field = |name: &str| -> String {
            said.split_whitespace()
                .find_map(|pair| {
                    pair.strip_prefix(name)
                        .and_then(|rest| rest.strip_prefix('='))
                })
                .unwrap_or_default()
                .to_owned()
        };
        assert_eq!(
            field("pid"),
            child.to_string(),
            "the pid open_at returned is the child: {said}"
        );
        assert_eq!(
            field("pgid"),
            field("pid"),
            "the window leads its own process group, so launchd's group kill misses it: {said}"
        );
        assert_eq!(
            field("xpc"),
            "unset",
            "the job's label is not passed to the window: {said}"
        );
    }

    #[test]
    fn every_page_key_is_recognised_and_checked_against_pages() {
        for page in PAGES {
            assert_eq!(page_for(page), Some(page), "the page names itself");
        }
        // The English names the menu uses map to the same files.
        assert_eq!(page_for("macros"), Some("go-tat"));
        assert_eq!(page_for("hotkeys"), Some("phim-tat"));
        assert_eq!(page_for("convert"), Some("chuyen-ma"));
        assert_eq!(page_for("apps"), Some("ung-dung"));
        assert_eq!(page_for("about"), Some("gioi-thieu"));
        assert_eq!(page_for("overview"), Some("tong-quan"));
        // The shell's own page needs no argument at all.
        assert_eq!(page_for("settings"), Some(""));
        assert_eq!(page_argument("settings"), None);
        assert_eq!(page_argument("macros"), Some("go-tat".to_owned()));
        assert_eq!(page_for("nope"), None);
    }

    #[test]
    fn a_missing_window_binary_is_an_error_not_a_panic() {
        let error = open_at(&None, "macros").expect_err("no binary");
        assert!(error.contains("settings window cannot open"), "{error}");
        assert_eq!(
            binary_in(Path::new("/Applications/goKeys.app/Contents/MacOS")),
            PathBuf::from("/Applications/goKeys.app/Contents/MacOS/gokeys-settings")
        );
    }

    /// A scratch directory that removes itself, passed or failed.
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
        // A unix socket path must fit `sockaddr_un.sun_path` (104 bytes), and
        // macOS gives a per-user temporary directory long enough to break that
        // with the name below. `/tmp` is short and this machine's.
        let dir = PathBuf::from("/tmp").join(format!("gk-p-{name}-{}-{stamp}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch");
        Scratch(dir)
    }

    /// The settings app's socket, answered by a stand-in below.
    fn listening(socket: &Path) -> UnixListener {
        if let Some(parent) = socket.parent() {
            std::fs::create_dir_all(parent).expect("parent");
        }
        let _ = std::fs::remove_file(socket);
        UnixListener::bind(socket).expect("bind the stand-in window")
    }

    /// Read the one request line a stand-in accepts.
    fn one_line(stream: &UnixStream) -> String {
        let mut said = String::new();
        BufReader::new(stream.try_clone().expect("clone"))
            .read_line(&mut said)
            .expect("one line");
        said
    }

    /// A stand-in that answers on the request connection itself.
    fn answering(
        socket: &Path,
        answer: &'static [u8],
        delay: Duration,
    ) -> (
        std::sync::mpsc::Receiver<String>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = listening(socket);
        let (lines, incoming) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("one request");
            let said = one_line(&stream);
            lines.send(said).expect("the request line");
            std::thread::sleep(delay);
            let _ = stream.write_all(answer);
        });
        (incoming, server)
    }

    #[test]
    fn an_ok_on_the_request_connection_is_an_answer() {
        let dir = scratch("ok");
        let socket = dir.0.join(WINDOW_SOCKET);
        let (line, server) = answering(&socket, b"ok\n", Duration::ZERO);
        let answered = request_panel(
            &socket,
            [10.0, 20.0, 30.0, 40.0],
            Duration::from_secs(2),
            || false,
        );
        let said = line
            .recv_timeout(Duration::from_secs(2))
            .expect("the request line");
        server.join().expect("the stand-in");
        assert!(answered, "ok means the click was used");
        assert_eq!(
            said, "panel 10.0 20.0 30.0 40.0\n",
            "the rectangle travels as one line, and nothing else"
        );
    }

    #[test]
    fn a_no_is_a_refusal() {
        let dir = scratch("no");
        let socket = dir.0.join(WINDOW_SOCKET);
        let (line, server) = answering(&socket, b"no\n", Duration::ZERO);
        let answered = request_panel(&socket, [0.0; 4], Duration::from_secs(2), || false);
        let _ = line.recv_timeout(Duration::from_secs(2)).expect("line");
        server.join().expect("the stand-in");
        assert!(!answered, "no means the app cannot show the panel");
    }

    #[test]
    fn silence_runs_out_the_clock() {
        let dir = scratch("silence");
        let socket = dir.0.join(WINDOW_SOCKET);
        // Accepts and says nothing: a running app that never got its panel up.
        let (line, server) = answering(&socket, b"", Duration::from_millis(400));
        let started = Instant::now();
        let answered = request_panel(&socket, [0.0; 4], Duration::from_millis(100), || false);
        let waited = started.elapsed();
        let _ = line.recv_timeout(Duration::from_secs(2)).expect("line");
        server.join().expect("the stand-in");
        assert!(!answered, "silence is not an answer");
        assert!(waited >= Duration::from_millis(100), "{waited:?}");
        assert!(waited < Duration::from_millis(400), "{waited:?}");
    }

    #[test]
    fn a_late_start_is_reached_on_the_retry() {
        let dir = scratch("late-start");
        let socket = dir.0.join(WINDOW_SOCKET);
        let (lines, incoming) = std::sync::mpsc::channel();
        let late = socket.clone();
        let started = std::cell::Cell::new(false);
        let answered = request_panel(
            &socket,
            [1.0, 2.0, 3.0, 4.0],
            Duration::from_secs(3),
            || {
                started.set(true);
                std::thread::spawn(move || {
                    // The app takes a moment to claim its socket.
                    std::thread::sleep(Duration::from_millis(150));
                    let listener = listening(&late);
                    let (mut stream, _) = listener.accept().expect("the retried line");
                    lines.send(one_line(&stream)).expect("the request line");
                    let _ = stream.write_all(b"ok\n");
                });
                true
            },
        );
        let said = incoming
            .recv_timeout(Duration::from_secs(3))
            .expect("the request line");
        assert!(started.get(), "the app was started when nothing listened");
        assert!(answered, "the retried line and its ok are an answer");
        assert_eq!(said, "panel 1.0 2.0 3.0 4.0\n");
    }

    #[test]
    fn an_answer_after_the_deadline_is_not_taken_and_nothing_more_is_sent() {
        let dir = scratch("late-answer");
        let socket = dir.0.join(WINDOW_SOCKET);
        let listener = listening(&socket);
        let (lines, incoming) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("one request");
            let said = one_line(&stream);
            lines.send(said).expect("the request line");
            std::thread::sleep(Duration::from_millis(250));
            let _ = stream.write_all(b"ok\n");
            // A second click would be a second connection; after the deadline
            // there must be none, or the panel and the menu both appear.
            listener.set_nonblocking(true).expect("nonblocking");
            let until = Instant::now() + Duration::from_millis(300);
            let mut extra = 0;
            while Instant::now() < until {
                match listener.accept() {
                    Ok(_) => extra += 1,
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            extra
        });
        let started = Instant::now();
        let answered = request_panel(&socket, [5.0; 4], Duration::from_millis(80), || false);
        let waited = started.elapsed();
        let said = incoming
            .recv_timeout(Duration::from_secs(2))
            .expect("the request line");
        assert!(!answered, "an answer after the deadline is not an answer");
        assert!(waited >= Duration::from_millis(80), "{waited:?}");
        assert_eq!(said, "panel 5.0 5.0 5.0 5.0\n");
        let extra = server.join().expect("the stand-in");
        assert_eq!(extra, 0, "nothing is sent after the deadline");
    }

    #[test]
    fn a_start_that_never_binds_answers_nothing() {
        let dir = scratch("nobody");
        let socket = dir.0.join(WINDOW_SOCKET);
        let started = Instant::now();
        let answered = request_panel(&socket, [0.0; 4], Duration::from_millis(120), || true);
        assert!(!answered, "a socket nobody answers on is not an answer");
        assert!(
            started.elapsed() >= Duration::from_millis(120),
            "the whole deadline is given to the app"
        );
    }

    #[test]
    fn the_start_is_a_background_launch() {
        let dir = scratch("start-args");
        let out = dir.0.join("args.txt");
        let script = dir.0.join("settings.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\n", out.display()),
        )
        .expect("script");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, PermissionsExt::from_mode(0o755)).expect("chmod");
        }
        assert!(
            start_background(&Some(script.clone())),
            "the stand-in starts"
        );
        // 30 s for the same reason as above: a real child, under load.
        let deadline = Instant::now() + Duration::from_secs(30);
        let args = loop {
            if let Ok(text) = std::fs::read_to_string(&out) {
                if !text.trim().is_empty() {
                    break text;
                }
            }
            assert!(Instant::now() < deadline, "the stand-in never ran");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(
            args.trim(),
            "--background",
            "no window, no Dock icon: the settings side is told by the flag alone"
        );
        assert!(!start_background(&None), "no binary, nothing is started");
    }
}
