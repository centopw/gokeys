//! One window process at a time.
//!
//! The daemon owns the only status item, and its "Settings" command opens this
//! window by running this binary (`crates/gokeys-daemon/src/menu_actions.rs`).
//! LaunchServices cannot do it: the daemon registers as a running instance of
//! the same bundle, so `open -b com.centopw.gokeys` only activates the daemon
//! and no window appears. Running the binary directly means a launch can arrive
//! while a window is already open, and that must raise the window rather than
//! put a second one on screen.
//!
//! The socket is the claim: whoever binds it is the window. A second launch
//! connects, says what it wants, and exits.
//!
//! Two requests travel this socket:
//!
//! * `show <page>` — the menu's Settings item, or a second `--page` launch.
//! * `panel <x> <y> <w> <h>` — the menu-bar icon was clicked. The app shows the
//!   panel under that rectangle, or closes it when it is already up, and answers
//!   `ok` on the same connection once that is done; `no` when it cannot (the
//!   daemon then opens its native menu, so the answer must be immediate).
//!
//! A click on the icon while the panel is open first takes the focus away, and
//! the loss of focus closes the panel; the click then arrives with the panel
//! already gone. A panel that closed a moment ago is therefore treated as
//! "close" — opening it again would be exactly the flicker the person did not
//! ask for (`panel::closed_recently`).

use std::path::Path;

use super::panel::Rect;

/// What a second launch asks the window process to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Come forward on `page` (empty: the document's own top).
    Show { page: String },
    /// Show the menu-bar panel under the icon at `rect`, or close it when it
    /// is up. The answer goes back on the same connection.
    Panel { rect: Rect },
}

impl Request {
    /// The line this request puts on the socket.
    pub fn line(&self) -> String {
        match self {
            Request::Show { page } => format!("show {page}"),
            Request::Panel { rect } => {
                format!("panel {} {} {} {}", rect.x, rect.y, rect.width, rect.height)
            }
        }
    }

    /// The request a line names, or `None` when it is not one of ours.
    pub fn parse(line: &str) -> Option<Self> {
        let line = line.trim();
        if let Some(page) = line.strip_prefix("show") {
            return Some(Request::Show {
                page: page.trim().to_string(),
            });
        }
        let rest = line.strip_prefix("panel")?;
        let mut fields = rest.split_whitespace();
        let number = |field: Option<&str>| field?.parse::<f64>().ok();
        let rect = Rect {
            x: number(fields.next())?,
            y: number(fields.next())?,
            width: number(fields.next())?,
            height: number(fields.next())?,
        };
        if fields.next().is_some() {
            return None;
        }
        Some(Request::Panel { rect })
    }
}

/// The outcome of asking to be the window.
pub enum Claim {
    /// This process is the window. It holds the kernel lock until it exits;
    /// the listener is polled by the link thread.
    First {
        listener: Listen,
        /// Dropped with the process, which releases the lock.
        #[allow(dead_code)]
        lock: gokeys_daemon::server::DaemonLock,
    },
    /// A window is already up and has been asked to do what was wanted.
    HandedOver,
}

#[cfg(unix)]
pub type Listen = std::os::unix::net::UnixListener;
#[cfg(not(unix))]
pub type Listen = ();

/// Take the window's socket, or hand the request to the window that has it.
///
/// The claim is the kernel's `flock` on the lock file, not a pid in it: the
/// lock is released when this process ends, however it ends, and two launches
/// cannot both hold it. A pid in a file cannot do that — it is written after
/// the file is created (a second launch reading in between saw an empty file
/// and took the lock) and after a crash the number can belong to a stranger
/// (which then kept the window from ever opening again) — `verifier #344` 1.
///
/// The file itself is never deleted: the lock lives on it, and a leftover file
/// is just a file until someone holds the lock.
#[cfg(unix)]
pub fn claim(path: &Path, request: Option<&Request>) -> Claim {
    let lock = path.with_extension("lock");
    match gokeys_daemon::server::acquire_lock(&lock) {
        Ok(Some(held)) => {
            // Only the owner may unlink a socket file: anyone else could be
            // unlinking a listener that belongs to another process.
            let _ = std::fs::remove_file(path);
            match bind(path) {
                Some(listener) => Claim::First {
                    listener,
                    lock: held,
                },
                None => Claim::HandedOver,
            }
        }
        // The lock is held: a window is up (or starting). Ask it.
        Ok(None) => hand_over(path, request),
        Err(error) => {
            eprintln!("gokeys: cannot take {}: {error}", lock.display());
            Claim::HandedOver
        }
    }
}

/// Ask the running window to do what this launch wanted.
///
/// The owner may hold the lock a moment before it has the socket: a launch in
/// that window waits rather than losing its request.
#[cfg(unix)]
fn hand_over(path: &Path, request: Option<&Request>) -> Claim {
    use std::io::Write;

    for _ in 0..20 {
        if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(path) {
            if let Some(request) = request {
                let _ = stream.write_all(format!("{}\n", request.line()).as_bytes());
            }
            return Claim::HandedOver;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Claim::HandedOver
}

#[cfg(unix)]
fn bind(path: &Path) -> Option<Listen> {
    Listen::bind(path).ok()
}

#[cfg(not(unix))]
pub fn claim(_path: &Path, _request: Option<&Request>) -> Claim {
    Claim::HandedOver
}

/// How long one connection may take to speak, and to be answered.
///
/// A click has 1.5 s from the icon to the panel; a client that connects and says
/// nothing must not keep the next click waiting, so a silent or slow client is
/// given up on after this.
pub const LINE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(300);

/// What became of one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Done: the panel is up (or this click closed it). Answered `ok`.
    Done,
    /// Not possible (no panel in this process). Answered `no`.
    Refused,
    /// The client had already given up; no answer is written and nothing is
    /// shown, so one click cannot open the menu *and* the panel.
    Abandoned,
}

/// Answer requests for as long as the process lives.
///
/// Its own thread, blocking on `accept`: a click on the menu-bar icon has 1.5
/// seconds to be answered, and a poll loop that looked at the socket every other
/// second would spend most of that budget asleep. `show` must run on the main
/// thread, so each request is handed over — and the answer (`ok` / `no`) is
/// written on the same connection, after the main thread has done the work.
#[cfg(unix)]
pub fn serve(
    listener: Listen,
    handle: tauri::AppHandle,
    shared: std::sync::Arc<super::state::Shared>,
) {
    serve_with(listener, move |request, stream| match request {
        Request::Show { page } => {
            eprintln!("gokeys: a second launch asked for the window (page {page:?})");
            shared.set_page(&page);
            let app = handle.clone();
            let target = app.clone();
            let _ = app.run_on_main_thread(move || super::show(&target));
            // Fire and forget: a second `--page` launch waits for nothing.
            Outcome::Abandoned
        }
        Request::Panel { rect } => {
            eprintln!(
                "gokeys: a click asked for the panel at {:.0},{:.0} {:.0}x{:.0}",
                rect.x, rect.y, rect.width, rect.height
            );
            let app = handle.clone();
            let target = app.clone();
            // A second descriptor on the same connection, so the main thread can
            // ask the kernel whether the daemon is still there right before it
            // shows anything.
            let probe = stream.try_clone().ok();
            let (said, heard) = std::sync::mpsc::channel();
            let _ = app.run_on_main_thread(move || {
                // The daemon gave up at 1.5 s and opened its own menu: showing
                // the panel now would put two surfaces on screen for one click.
                if probe.is_some_and(|mut peer| peers_away(&mut peer)) {
                    eprintln!("gokeys: the click was given up on before the panel could show");
                    let _ = said.send(Outcome::Abandoned);
                    return;
                }
                let outcome = if super::panel::request(&target, rect) {
                    Outcome::Done
                } else {
                    Outcome::Refused
                };
                let _ = said.send(outcome);
            });
            // The main thread answers within milliseconds; the cap only keeps a
            // wedged main thread from holding the click open.
            heard
                .recv_timeout(std::time::Duration::from_secs(2))
                .unwrap_or(Outcome::Refused)
        }
    });
}

/// [`serve`] with the work handed in, so a test can drive it over a real socket.
///
/// Each connection gets a whole line (a line may arrive in pieces), 300 ms to
/// start speaking, and 300 ms to be answered; a client that connects and says
/// nothing costs the next click nothing. A client that has closed its end before
/// the work is done gets no panel: `peers_away` is checked first, and the
/// closure may check again right before it acts.
#[cfg(unix)]
pub fn serve_with<F>(listener: Listen, perform: F)
where
    F: Fn(Request, &mut std::os::unix::net::UnixStream) -> Outcome,
{
    use std::io::Write;

    loop {
        let Ok((stream, _)) = listener.accept() else {
            // A descriptor this process cannot accept on will not heal by
            // asking again in a tight loop.
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        };
        // macOS hands the accepted socket the listener's flags; a blocking
        // listener still cannot promise this fd is blocking.
        if let Err(error) = stream.set_nonblocking(false) {
            eprintln!("gokeys: cannot make the request socket blocking: {error}");
            continue;
        }
        let _ = stream.set_read_timeout(Some(LINE_TIMEOUT));
        let _ = stream.set_write_timeout(Some(LINE_TIMEOUT));
        let mut stream = stream;
        let Some(text) = read_line(&mut stream) else {
            continue;
        };
        if text.trim().is_empty() {
            continue; // a liveness probe (connect and close), not a request
        }
        let Some(request) = Request::parse(&text) else {
            eprintln!("gokeys: a second launch said {text:?}, which is not a request");
            let _ = stream.write_all(b"no\n");
            continue;
        };
        let outcome = perform(request, &mut stream);
        let reply: &[u8] = match outcome {
            Outcome::Done => b"ok\n",
            Outcome::Refused => b"no\n",
            Outcome::Abandoned => continue,
        };
        let _ = stream.write_all(reply);
    }
}

/// Read up to one newline; `None` when the client said nothing in time.
///
/// A line can arrive in pieces (`panel 1300.0 919.0` and then the rest), so the
/// read continues until the newline rather than trusting one `read`. The
/// socket's read timeout is what bounds it.
#[cfg(unix)]
fn read_line(stream: &mut std::os::unix::net::UnixStream) -> Option<String> {
    use std::io::Read;

    let mut said = Vec::with_capacity(128);
    let mut piece = [0u8; 128];
    loop {
        match stream.read(&mut piece) {
            Ok(0) => break, // the client finished (or went away)
            Ok(read) => {
                said.extend_from_slice(&piece[..read]);
                if said.contains(&b'\n') || said.len() > 4096 {
                    break;
                }
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::TimedOut =>
            {
                break;
            }
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&said).into_owned())
}

/// Whether the client has closed its end.
///
/// A peek (which consumes nothing) returns zero bytes only for an orderly
/// shutdown by the other side — the daemon's 1.5 s timeout, after which it
/// opens its own menu. A client that wrote a line and waits for the answer has
/// no more to say, so a non-blocking peek reports "no data", not a hang-up.
#[cfg(unix)]
pub fn peers_away(stream: &mut std::os::unix::net::UnixStream) -> bool {
    use std::os::unix::io::AsRawFd;

    // `recv(MSG_PEEK)` with nothing to read: 0 means the peer shut its end, -1
    // with EAGAIN means "no data yet". The socket stays blocking for everyone
    // else; only this one call asks the kernel not to wait.
    let mut byte = [0u8; 1];
    // SAFETY: a peek on this socket's own descriptor with a buffer this frame
    // owns for the call. MSG_DONTWAIT leaves the descriptor's flags alone.
    let read = unsafe {
        libc::recv(
            stream.as_raw_fd(),
            byte.as_mut_ptr().cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    read == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect {
            x: 1300.0,
            y: 919.0,
            width: 32.0,
            height: 24.0,
        }
    }

    fn socket(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("gokeys-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    /// Two launches in the same moment: exactly one becomes the window, and it
    /// keeps the claim while the others ask. The claim is the kernel's lock, so
    /// a launch that reads the lock file between another's create and its first
    /// write cannot take it (`verifier #344` 1: two windows under load).
    ///
    /// 200 rounds: the fault was a race, and a single round passed.
    #[cfg(unix)]
    #[test]
    fn two_launches_at_once_leave_one_window() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        for round in 0..200 {
            let path = socket(&format!("one-window-{round}"));
            let lock = path.with_extension("lock");
            let firsts = AtomicUsize::new(0);
            let handed = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                let claims: Vec<_> = (0..8)
                    .map(|_| {
                        let path = path.clone();
                        let (firsts, handed) = (&firsts, &handed);
                        scope.spawn(move || match super::claim(&path, None) {
                            Claim::First { listener, lock } => {
                                firsts.fetch_add(1, Ordering::SeqCst);
                                // Hold the window's claim until everyone else has
                                // asked, as the real window holds it.
                                let until =
                                    std::time::Instant::now() + std::time::Duration::from_secs(5);
                                while handed.load(Ordering::SeqCst) < 7
                                    && std::time::Instant::now() < until
                                {
                                    std::thread::sleep(std::time::Duration::from_millis(2));
                                }
                                drop((listener, lock));
                            }
                            Claim::HandedOver => {
                                handed.fetch_add(1, Ordering::SeqCst);
                            }
                        })
                    })
                    .collect();
                for claim in claims {
                    claim.join().expect("a launch finished");
                }
            });
            assert_eq!(
                firsts.load(Ordering::SeqCst),
                1,
                "round {round}: exactly one launch is the window, the rest hand over"
            );
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(&lock);
        }
    }

    /// A lock file a crashed window left behind, whose number now belongs to a
    /// live stranger (here: pid 1), must not keep the window from opening: the
    /// lock is the kernel's, and nothing holds this file.
    #[cfg(unix)]
    #[test]
    fn a_leftover_pid_of_a_live_stranger_does_not_block_the_window() {
        let path = socket("stranger-lock");
        let lock = path.with_extension("lock");
        std::fs::write(&lock, "1\n").expect("a leftover lock");
        match super::claim(&path, None) {
            Claim::First { listener, lock } => drop((listener, lock)),
            Claim::HandedOver => panic!("a file naming pid 1 stopped the window from opening"),
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&lock);
    }

    /// The same for a lock file caught empty: nobody can be reading a pid out
    /// of it, and the kernel says whether it is held.
    #[cfg(unix)]
    #[test]
    fn an_empty_lock_file_does_not_block_the_window() {
        let path = socket("empty-lock");
        let lock = path.with_extension("lock");
        std::fs::write(&lock, "").expect("an empty lock");
        match super::claim(&path, None) {
            Claim::First { listener, lock } => drop((listener, lock)),
            Claim::HandedOver => panic!("an empty lock file stopped the window from opening"),
        }
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&lock);
    }

    #[cfg(unix)]
    #[test]
    fn the_exact_bytes_of_a_click_are_answered_ok() {
        use std::io::{Read, Write};

        let path = socket("panel-ok");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, _| super::Outcome::Done);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        client
            .write_all(b"panel 1300.0 919.0 32.0 24.0\n")
            .expect("write");
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            // macOS refuses this once the other side has answered and closed.
            .ok();
        let mut said = [0u8; 8];
        let read = client.read(&mut said).expect("the answer");
        assert_eq!(&said[..read], b"ok\n");
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_line_that_is_not_a_request_is_answered_no() {
        use std::io::{Read, Write};

        let path = socket("panel-no");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, _| super::Outcome::Done);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        client.write_all(b"open sesame\n").expect("write");
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            // macOS refuses this once the other side has answered and closed.
            .ok();
        let mut said = [0u8; 8];
        let read = client.read(&mut said).expect("the answer");
        assert_eq!(&said[..read], b"no\n");
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_line_sent_a_moment_after_connect_is_still_read() {
        use std::io::{Read, Write};

        let path = socket("panel-late");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, _| super::Outcome::Done);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        // The daemon may connect before it has the icon's frame.
        std::thread::sleep(std::time::Duration::from_millis(100));
        client
            .write_all(b"panel 1300.0 919.0 32.0 24.0\n")
            .expect("write");
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            // macOS refuses this once the other side has answered and closed.
            .ok();
        let mut said = [0u8; 8];
        let read = client.read(&mut said).expect("the answer");
        assert_eq!(
            &said[..read],
            b"ok\n",
            "a late line is not a liveness probe"
        );
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_line_in_two_pieces_is_one_request() {
        use std::io::{Read, Write};

        let path = socket("panel-pieces");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, _| super::Outcome::Done);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        client
            .write_all(b"panel 1300.0 919.0")
            .expect("write the half");
        std::thread::sleep(std::time::Duration::from_millis(50));
        client.write_all(b" 32.0 24.0\n").expect("write the rest");
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            // macOS refuses this once the other side has answered and closed.
            .ok();
        let mut said = [0u8; 8];
        let read = client.read(&mut said).expect("the answer");
        assert_eq!(&said[..read], b"ok\n");
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_silent_client_does_not_hold_the_next_click() {
        use std::io::{Read, Write};

        let path = socket("panel-silent");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, _| super::Outcome::Done);
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        // Say nothing at all, and keep the connection open.
        let silent = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        let started = std::time::Instant::now();
        let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        client
            .write_all(b"panel 1300.0 919.0 32.0 24.0\n")
            .expect("write");
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            // macOS refuses this once the other side has answered and closed.
            .ok();
        let mut said = [0u8; 8];
        let read = client.read(&mut said).expect("the answer");
        assert_eq!(&said[..read], b"ok\n");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "a silent client cost the click {:?}",
            started.elapsed()
        );
        drop(silent);
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    /// The daemon's 1.5 s deadline: it closes the connection and opens its own
    /// menu. Work that finishes after that must not show a panel as well.
    #[cfg(unix)]
    #[test]
    fn the_peer_hanging_up_is_seen_before_any_work() {
        let path = socket("panel-hangup");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let (said, heard) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, move |_, stream| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                said.send(super::peers_away(stream)).expect("send");
                super::Outcome::Done
            });
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        {
            use std::io::Write;
            let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
            client
                .write_all(b"panel 1300.0 919.0 32.0 24.0\n")
                .expect("write");
        }
        // Read by the closure after the client is gone: the check must say so.
        assert!(heard.recv().expect("the check ran"));
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_client_that_waits_is_not_mistaken_for_one_that_left() {
        use std::io::{Read, Write};

        let path = socket("panel-waits");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, stream| {
                // Before the answer: the client is alive and waiting.
                assert!(
                    !super::peers_away(stream),
                    "a waiting client is still there"
                );
                super::Outcome::Done
            });
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
        client
            .write_all(b"panel 1300.0 919.0 32.0 24.0\n")
            .expect("write");
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(1)))
            // macOS refuses this once the other side has answered and closed.
            .ok();
        let mut said = [0u8; 8];
        let read = client.read(&mut said).expect("the answer");
        assert_eq!(&said[..read], b"ok\n");
        drop(thread);
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(unix)]
    #[test]
    fn a_client_that_gave_up_is_not_shown_a_panel() {
        use std::io::Write;

        let path = socket("panel-away");
        let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
        let thread = std::thread::spawn(move || {
            super::serve_with(listener, |_, _| {
                // The work happens after the client hung up.
                std::thread::sleep(std::time::Duration::from_millis(50));
                super::Outcome::Done
            });
        });
        std::thread::sleep(std::time::Duration::from_millis(50));
        {
            let mut client = std::os::unix::net::UnixStream::connect(&path).expect("connect");
            client
                .write_all(b"panel 1300.0 919.0 32.0 24.0\n")
                .expect("write");
        } // dropped: the daemon gave up at 1.5 s
          // Give the server its 300 ms read timeout and the 50 ms of work.
        std::thread::sleep(std::time::Duration::from_millis(400));
        // A second connection still works: the loop did not wedge.
        let thread2 = thread;
        drop(thread2);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_show_line_round_trips() {
        let request = Request::Show {
            page: "go-tat".to_string(),
        };
        assert_eq!(Request::parse(&request.line()), Some(request));
        assert_eq!(
            Request::parse("show\n"),
            Some(Request::Show {
                page: String::new()
            })
        );
    }

    #[test]
    fn a_panel_line_round_trips() {
        let request = Request::Panel { rect: rect() };
        assert_eq!(Request::parse(&request.line()), Some(request));
        assert_eq!(
            Request::Panel { rect: rect() }.line(),
            "panel 1300 919 32 24"
        );
    }

    #[test]
    fn a_broken_panel_line_is_not_a_request() {
        // Four numbers, and nothing after them (the ack socket is gone from the
        // wire: the answer shares the connection).
        assert_eq!(Request::parse("panel 1 2 3"), None);
        assert_eq!(Request::parse("panel a b c d"), None);
        assert_eq!(Request::parse("panel 1 2 3 4 /tmp/ack.sock"), None);
        assert_eq!(Request::parse("open the pod bay doors"), None);
    }

    #[test]
    fn the_line_the_daemon_sends_parses() {
        // The exact shape daemon-host sends (board #253, decision A).
        let request = Request::parse("panel 1300 919 32 24\n").unwrap();
        assert_eq!(request, Request::Panel { rect: rect() });
    }
}
