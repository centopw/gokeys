//! The Unix-socket side of the IPC surface.
//!
//! `docs/03-platform-migration.md` §6.2: one daemon per user session, socket at
//! `~/Library/Application Support/gokeys/daemon.sock`, peer credentials checked.
//! The socket lives in a `0700` directory and the socket itself is `0600`; every
//! accepted connection must come from this user, because the config API can
//! change what every keystroke does.
//!
//! Windows uses a named pipe in the shipping app; this build serves Unix sockets
//! only and `gokeysd` says so instead of pretending.
//!
//! One daemon per user is enforced by an exclusive `flock` on `daemon.lock`,
//! taken before the socket is touched. Removing a stale socket without that
//! lock is how two daemons came to run at once (and process every key twice).

use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gokeys_platform::Transport;

use crate::ipc::{self, FrameError, IpcError, Request, Response};
use crate::{lock_daemon, Daemon};

/// How long a connection may sit idle before it is dropped.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(30);

/// How often a subscription checks for events and for a closed peer.
const SUBSCRIPTION_POLL: Duration = Duration::from_millis(100);

/// How long a daemon gets to stop cleanly after answering `Shutdown` before the
/// process ends anyway. Small enough that the whole takeover stays inside its
/// timeout, long enough that a healthy daemon releases the tap itself.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(300);

extern "C" {
    fn geteuid() -> u32;
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
extern "C" {
    fn getpeereid(fd: i32, euid: *mut u32, egid: *mut u32) -> i32;
}

/// The default socket path: beside the config, in the per-user state dir.
pub fn socket_path() -> PathBuf {
    crate::config_file::state_dir().join("daemon.sock")
}

/// The default lock path: beside the socket.
pub fn lock_path() -> PathBuf {
    crate::config_file::state_dir().join("daemon.lock")
}

/// Whether some process holds the daemon lock at `path`.
///
/// A probe, not a claim: it never creates the file or its directory, because
/// the path may belong to the app this one replaced (`crate::predecessor`). A
/// missing file is "nobody ever started here"; a lock that this probe takes is
/// released by closing the probe file, so asking the question changes nothing.
pub fn lock_held(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let fd = file.as_raw_fd();
    loop {
        // Safety: `fd` is open for the life of `file`.
        let status = unsafe { flock(fd, LOCK_EX | LOCK_NB) };
        if status == 0 {
            return false;
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            // Held by another process: the fact the caller asked for.
            io::ErrorKind::WouldBlock => return true,
            io::ErrorKind::Interrupted => continue,
            _ => return false,
        }
    }
}

extern "C" {
    /// `flock(2)`: advisory lock on an open file description.
    fn flock(fd: i32, operation: i32) -> i32;
}

/// `LOCK_EX`: exclusive.
const LOCK_EX: i32 = 2;
/// `LOCK_NB`: do not wait for a held lock.
const LOCK_NB: i32 = 4;

/// The exclusive claim on being *the* daemon for this user.
///
/// Held for the life of the process: the kernel drops the lock when the process
/// exits by any means, including `SIGKILL`, so there is no stale lock to clean
/// up and no way for a second daemon to start. That matters because two daemons
/// means two taps, and then every keystroke is processed twice.
#[derive(Debug)]
pub struct DaemonLock {
    _file: std::fs::File,
}

/// Take the exclusive daemon lock, or say another process holds it.
///
/// `Ok(None)` means "already running": the caller must exit without touching the
/// socket, the tap or the menu.
pub fn acquire_lock(path: &Path) -> io::Result<Option<DaemonLock>> {
    if let Some(parent) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    let fd = file.as_raw_fd();
    // `flock` can be interrupted; a retry is correct and cheap. Every other
    // failure is a real error: returning a "lock" we do not hold would be a lie
    // that silently turns the single-instance guard off (`verifier #117` item 3
    // was a test seeing exactly this class of answer).
    loop {
        // Safety: `fd` is open for the life of `file`.
        let status = unsafe { flock(fd, LOCK_EX | LOCK_NB) };
        if status == 0 {
            // Record who holds it: a second start must be able to say
            // "another instance is running (pid X)" and offer to take over
            // (`docs/01-liveness.md` §6 rule 11). Best effort — the lock is the
            // fact, the pid is the message.
            let _ = write_pid(&mut file);
            return Ok(Some(DaemonLock { _file: file }));
        }
        let error = io::Error::last_os_error();
        match error.kind() {
            // Held by another process: the expected answer for a second start.
            io::ErrorKind::WouldBlock => return Ok(None),
            io::ErrorKind::Interrupted => continue,
            _ => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("flock {}: {error}", path.display()),
                ))
            }
        }
    }
}

/// The pid recorded in the lock file by its holder, when one is there.
///
/// `None` means nobody has written it yet (a holder from before this existed, or
/// a holder that has just taken the lock). The pid is a message, never a fact:
/// every decision about who is the daemon is made by the lock itself.
pub fn holder_pid(path: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    text.trim().parse().ok()
}

/// Write this process's pid into the lock file it just claimed.
fn write_pid(file: &mut std::fs::File) -> io::Result<()> {
    use std::io::Write;

    file.set_len(0)?;
    file.write_all(format!("{}\n", std::process::id()).as_bytes())?;
    file.flush()
}

/// Ask the daemon at `socket` to stop, then claim the lock before `timeout`.
///
/// The replacement path of rule 11. Asking over the socket is what makes it
/// safe: only the process that owns the socket can answer, so no pid is ever
/// signalled on a guess. The wait is for the *lock*, not for the reply — the
/// holder releases it when it exits.
pub fn take_over(socket: &Path, lock: &Path, timeout: Duration) -> io::Result<Option<DaemonLock>> {
    let deadline = std::time::Instant::now() + timeout;
    // A refusing, dying or wedged daemon is not an error here: the lock is the
    // answer, and the ask itself is bounded by the same deadline.
    let _ = request_within(
        socket,
        &Request::Shutdown,
        deadline.saturating_duration_since(std::time::Instant::now()),
    );
    loop {
        if let Some(lock) = acquire_lock(lock)? {
            return Ok(Some(lock));
        }
        if std::time::Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Bind the socket, creating the private directory it lives in.
///
/// **Only call this while holding [`acquire_lock`].** Removing a stale socket is
/// safe then and only then: with the lock held, no other process is listening on
/// it. Without the lock this would delete a live daemon's socket, which is how
/// two daemons came to run at once.
pub fn bind(path: &Path) -> io::Result<UnixListener> {
    if let Some(parent) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        std::fs::set_permissions(parent, PermissionsExt::from_mode(0o700))?;
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o600))?;
    Ok(listener)
}

/// Accept connections forever, serving each on its own thread.
///
/// [`Request::Shutdown`] ends the process: a takeover waits for the daemon lock,
/// and the lock is released when the process exits, not when capture stops.
pub fn serve<T: Transport + 'static>(daemon: Arc<Mutex<Daemon<T>>>, listener: UnixListener) {
    serve_with(daemon, listener, || std::process::exit(0));
}

/// [`serve`] with the exit injected, for a test that must outlive the daemon it
/// asked to stop.
pub fn serve_with<T, F>(daemon: Arc<Mutex<Daemon<T>>>, listener: UnixListener, on_shutdown: F)
where
    T: Transport + 'static,
    F: Fn() + Send + Sync + 'static,
{
    let on_shutdown: Arc<dyn Fn() + Send + Sync> = Arc::new(on_shutdown);
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let daemon = Arc::clone(&daemon);
                let on_shutdown = Arc::clone(&on_shutdown);
                let spawned = std::thread::Builder::new()
                    .name("gokeys-ipc".to_owned())
                    .spawn(move || handle_connection(daemon, stream, on_shutdown));
                if let Err(error) = spawned {
                    eprintln!("gokeysd: cannot spawn an IPC connection thread: {error}");
                }
            }
            Err(error) => eprintln!("gokeysd: accept failed: {error}"),
        }
    }
}

fn handle_connection<T: Transport>(
    daemon: Arc<Mutex<Daemon<T>>>,
    mut stream: UnixStream,
    on_shutdown: Arc<dyn Fn() + Send + Sync>,
) {
    if !peer_is_this_user(&stream) {
        return;
    }
    let _ = stream.set_read_timeout(Some(CONNECTION_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECTION_TIMEOUT));
    loop {
        let request = match ipc::read_message::<_, Request>(&mut stream) {
            Ok(request) => request,
            Err(FrameError::Io(error)) if error.kind() == io::ErrorKind::UnexpectedEof => return,
            Err(FrameError::Io(_)) => return,
            Err(error) => {
                let response = Response::Error(frame_error_to_ipc(error));
                let _ = ipc::write_message(&mut stream, &response);
                return;
            }
        };
        if matches!(request, Request::Subscribe) {
            subscribe(&daemon, &mut stream);
            return;
        }
        // The clipboard conversion shows a modal alert on the main thread, so it
        // is answered here with the daemon lock released: doing it inside
        // `Daemon::handle` deadlocks the menu (`pending_convert` in lib.rs).
        if matches!(request, Request::ConvertClipboard) {
            let config = lock_daemon(&daemon).config().clone();
            let outcome = crate::clipboard::quick_convert(&config);
            lock_daemon(&daemon).note_clipboard_outcome(&outcome);
            let response = Response::Converted {
                text: None,
                converted: matches!(outcome, crate::clipboard::ConvertOutcome::Converted { .. }),
            };
            let _ = ipc::write_message(&mut stream, &response);
            return;
        }
        if matches!(request, Request::Shutdown) {
            // Answer before doing anything that can hang (`#142` item 2): a
            // daemon wedged in `stop()` or in a stuck tap thread must still be
            // replaceable, so the reply does not wait for the daemon lock.
            let _ = ipc::write_message(&mut stream, &Response::Ok);
            // The exit is guaranteed whatever the lock does: a short grace to
            // stop cleanly (capture, and the job so a successor does not undo a
            // takeover), then the process ends and the kernel drops the lock and
            // the tap.
            let stop = Arc::clone(&on_shutdown);
            std::thread::spawn(move || {
                std::thread::sleep(SHUTDOWN_GRACE);
                stop();
            });
            if let Ok(mut stopped) = daemon.try_lock() {
                stopped.handle(Request::Shutdown);
            }
            return;
        }
        let response = {
            let mut daemon = lock_daemon(&daemon);
            let before = daemon.config().language;
            let response = daemon.handle(request);
            // A mode change over IPC — the window, the CLI, a menu click — moves
            // the icon at once, not on the next tick: the connection thread
            // returns in microseconds and the run loop may be parked.
            if daemon.config().language != before {
                crate::refresh_menu_bar();
            }
            response
        };
        if ipc::write_message(&mut stream, &response).is_err() {
            return;
        }
    }
}

/// Stream events on this connection until the peer closes.
///
/// The subscriber is created under the daemon's lock and read without it: a
/// window that subscribes must never be able to stall the tap. The loop polls
/// the queue and the socket, so a window closed while nothing is happening ends
/// the subscription instead of leaving a thread blocked on a channel forever.
fn subscribe<T: Transport>(daemon: &Arc<Mutex<Daemon<T>>>, stream: &mut UnixStream) {
    let subscription = {
        let daemon = lock_daemon(daemon);
        daemon.subscribe()
    };
    if ipc::write_message(stream, &Response::Ok).is_err() {
        return;
    }
    let fd = stream.as_raw_fd();
    loop {
        let mut wrote = false;
        while let Some(event) = subscription.try_recv() {
            if ipc::write_message(stream, &Response::Event(event)).is_err() {
                return;
            }
            wrote = true;
        }
        if peer_closed(fd) {
            return;
        }
        if !wrote {
            std::thread::sleep(SUBSCRIPTION_POLL);
        }
    }
}

/// True when the peer has hung up (a zero-length peek succeeds).
fn peer_closed(fd: i32) -> bool {
    extern "C" {
        fn recv(fd: i32, buffer: *mut std::ffi::c_void, length: usize, flags: i32) -> isize;
    }
    /// Look at the next byte without consuming it.
    const MSG_PEEK: i32 = 0x2;
    /// Do not block when there is nothing to look at.
    const MSG_DONTWAIT: i32 = 0x10;
    let mut byte = 0u8;
    let peeked = unsafe {
        recv(
            fd,
            (&mut byte as *mut u8).cast(),
            1,
            MSG_PEEK | MSG_DONTWAIT,
        )
    };
    peeked == 0
}

fn frame_error_to_ipc(error: FrameError) -> IpcError {
    match error {
        FrameError::Version { daemon, peer } => IpcError::VersionMismatch { daemon, peer },
        FrameError::TooLarge(_) => IpcError::FrameTooLarge,
        FrameError::Decode(error) => IpcError::Rejected(error),
        FrameError::Io(error) => IpcError::Rejected(error.to_string()),
    }
}

fn peer_is_this_user(stream: &UnixStream) -> bool {
    let euid = unsafe { geteuid() };
    match peer_uid(stream.as_raw_fd()) {
        Some(uid) => uid == euid,
        // No peer-credential API on this Unix: the 0700 directory and 0600
        // socket are the gate. Recorded here because it is a real difference.
        None => !cfg!(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        )),
    }
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
fn peer_uid(fd: i32) -> Option<u32> {
    let mut uid: u32 = 0;
    let mut gid: u32 = 0;
    let status = unsafe { getpeereid(fd, &mut uid, &mut gid) };
    (status == 0).then_some(uid)
}

#[cfg(target_os = "linux")]
fn peer_uid(fd: i32) -> Option<u32> {
    #[repr(C)]
    struct UCred {
        pid: i32,
        uid: u32,
        gid: u32,
    }
    const SOL_SOCKET: i32 = 1;
    const SO_PEERCRED: i32 = 17;
    extern "C" {
        fn getsockopt(
            fd: i32,
            level: i32,
            option: i32,
            value: *mut std::ffi::c_void,
            length: *mut u32,
        ) -> i32;
    }
    let mut credentials = UCred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = u32::try_from(std::mem::size_of::<UCred>()).ok()?;
    let status = unsafe {
        getsockopt(
            fd,
            SOL_SOCKET,
            SO_PEERCRED,
            (&mut credentials as *mut UCred).cast(),
            &mut length,
        )
    };
    (status == 0).then_some(credentials.uid)
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
)))]
fn peer_uid(_fd: i32) -> Option<u32> {
    None
}

/// Send one request to a running daemon and read its answer.
pub fn request(path: &Path, request: &Request) -> Result<Response, FrameError> {
    request_within(path, request, CONNECTION_TIMEOUT)
}

/// [`request`] with its own read/write deadline.
///
/// A takeover must be bounded by one timeout end to end (`#142` item 2): a
/// daemon wedged in a `stop()` answers nothing, and the default 30 s wait would
/// be spent before the takeover's deadline even starts.
pub fn request_within(
    path: &Path,
    request: &Request,
    timeout: Duration,
) -> Result<Response, FrameError> {
    let deadline = timeout.max(Duration::from_millis(1));
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(deadline))?;
    stream.set_write_timeout(Some(deadline))?;
    ipc::write_message(&mut stream, request)?;
    ipc::read_message::<_, Response>(&mut stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::Config;
    use gokeys_platform::NullTransport;

    fn temp_socket(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gokeys-ipc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("daemon.sock")
    }

    /// A directory that removes itself at the end of the test, passed or failed:
    /// a red run must not leave `gokeys-ipc-*` behind (`#195`).
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("gokeys-ipc-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("dir");
            Self(dir)
        }

        fn socket(&self) -> PathBuf {
            self.0.join("daemon.sock")
        }

        fn lock(&self) -> PathBuf {
            self.0.join("daemon.lock")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_request_crosses_a_real_socket() {
        let path = temp_socket("status");
        let listener = bind(&path).expect("socket binds");
        let daemon = Arc::new(Mutex::new(Daemon::new(NullTransport, Config::default())));
        let server_daemon = Arc::clone(&daemon);
        let server = std::thread::spawn(move || serve(server_daemon, listener));

        let response = request(&path, &Request::Status).expect("status request");
        match response {
            Response::Status(status) => assert_eq!(status.method, Config::default().method),
            other => panic!("unexpected response {other:?}"),
        }

        // The accept loop never ends by design; the thread is left owning the
        // listener, so the socket file and the directory are removed here.
        drop(server);
        let _ = std::fs::remove_file(&path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// The two lock tests must not overlap.
    ///
    /// `fork`/`posix_spawn` duplicates every open descriptor into the child, and
    /// a duplicate keeps an `flock` alive until the child execs. The holder test
    /// spawns one, so running these two in parallel made "after the holder
    /// exits the lock is free" fail about half the time — a race in the test, not
    /// in the daemon.
    static LOCK_TESTS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_second_daemon_is_refused_and_the_first_keeps_its_socket() {
        let _serial = LOCK_TESTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let socket = temp_socket("single");
        let dir = socket.parent().expect("parent").to_path_buf();
        let lock = dir.join("daemon.lock");

        // The first daemon: lock, then socket, exactly as `run` does it.
        let held = acquire_lock(&lock)
            .expect("lock file")
            .expect("first claim");
        let listener = bind(&socket).expect("socket binds");
        let daemon = Arc::new(Mutex::new(Daemon::new(NullTransport, Config::default())));
        let server_daemon = Arc::clone(&daemon);
        std::thread::spawn(move || serve(server_daemon, listener));

        // A second start is refused before it can touch the socket. The probe
        // is dropped immediately: an `flock` is per open file description, so a
        // guard held here would keep the lock after `held` is dropped.
        let probe = acquire_lock(&lock).expect("lock file");
        assert!(probe.is_none(), "a held lock must refuse the second daemon");
        drop(probe);
        // And the first daemon's socket still answers: nothing stole it.
        match request(&socket, &Request::Status).expect("status still answers") {
            Response::Status(status) => assert_eq!(status.language, Config::default().language),
            other => panic!("unexpected response {other:?}"),
        }

        // The holder exits (the kernel drops the lock with the process). A lock
        // file that is still on disk is not a stale lock.
        drop(held);
        // The lock is released when the LAST descriptor closes. Another test in
        // this binary may fork a child (`defaults export`, `plutil`) in the
        // microseconds between our open and this close; the child holds the
        // duplicate until it execs. That is a property of the whole process, not
        // of the daemon, so the assertion waits it out instead of failing 1.5% of
        // the time under load (`verifier #117` item 3). A lock that is really
        // leaked never releases, and this still fails then.
        let mut again = None;
        for _ in 0..100 {
            if let Some(lock) = acquire_lock(&lock).expect("lock file") {
                again = Some(lock);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let again = again.expect(
            "after the holder exits the lock is free (a forked child can hold the \
             duplicate for a few microseconds)",
        );
        drop(again);

        // The old socket file is still there, and a new start may replace it
        // only now that it holds the lock.
        assert!(socket.exists(), "the dead daemon's socket file remains");
        let listener = bind(&socket).expect("a new start may replace the stale socket");
        drop(listener);
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wedged_daemon_is_still_replaced_inside_the_takeover_timeout() {
        // `#142` item 2: the verifier held the daemon mutex and the old takeover
        // spent 30.5 s on a 500 ms deadline. The reply must not need the lock,
        // and the whole attempt must fit in the timeout.
        let _serial = LOCK_TESTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let scratch = Scratch::new("wedged");
        let socket = scratch.socket();
        let lock = scratch.lock();

        let held = Arc::new(Mutex::new(Some(
            acquire_lock(&lock)
                .expect("lock file")
                .expect("first claim"),
        )));
        let listener = bind(&socket).expect("socket binds");
        let daemon = Arc::new(Mutex::new(Daemon::new(NullTransport, Config::default())));
        let (stopped, heard) = std::sync::mpsc::channel::<()>();
        let holder = Arc::clone(&held);
        let server_daemon = Arc::clone(&daemon);
        std::thread::spawn(move || {
            serve_with(server_daemon, listener, move || {
                let _ = holder
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                let _ = stopped.send(());
            })
        });

        // Wedge it: this guard is the lock the connection would need to stop
        // cleanly, and it is never available while the takeover runs.
        let wedged = daemon.lock().expect("the daemon lock is held");
        let started = std::time::Instant::now();
        let claimed = take_over(&socket, &lock, Duration::from_millis(500)).expect("takeover");
        let spent = started.elapsed();
        assert!(
            spent < Duration::from_secs(2),
            "a 500 ms takeover must not wait for the 30 s connection timeout, took {spent:?}"
        );
        assert!(
            heard.recv_timeout(Duration::from_secs(2)).is_ok(),
            "the wedged daemon still answered and exited"
        );
        // The grace exit frees the lock, so the replacement is real: the answer
        // never waited for the mutex, only for the process to go.
        assert!(
            claimed.is_some(),
            "the replacement claimed the lock the wedged daemon released"
        );
        drop(wedged);
        drop(daemon);
    }

    #[test]
    fn the_ask_itself_is_bounded_when_the_daemon_never_answers() {
        // `#168` item 3: the wedged daemon in the other test answers at once, so
        // it cannot tell "the request has its own deadline" from "the request
        // waits CONNECTION_TIMEOUT". A listener that never accepts does:
        // connect() succeeds into the backlog, and no reply ever comes.
        let scratch = Scratch::new("silent");
        let socket = scratch.socket();
        let lock = scratch.lock();
        let listener = bind(&socket).expect("socket binds");

        let started = std::time::Instant::now();
        let claimed = take_over(&socket, &lock, Duration::from_millis(500)).expect("takeover");
        let spent = started.elapsed();
        assert!(
            spent < Duration::from_secs(2),
            "a 500 ms takeover must not spend the 30 s connection timeout on the ask, took {spent:?}"
        );
        // The peer never answered, so nothing is known about the lock beyond
        // "it was free": the replacement takes it.
        assert!(claimed.is_some(), "the lock was free and nothing held it");
        drop(listener);
    }

    #[test]
    fn the_lock_file_never_keeps_digits_of_an_older_pid() {
        // `#142` item 6: without truncating, a 5-digit pid would leave the tail
        // of a 6-digit one and `holder_pid` would name a process that is not us.
        let dir = std::env::temp_dir().join(format!("gokeys-lock-pid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("daemon.lock");
        // Longer than any pid, so a missing truncate leaves a tail behind.
        std::fs::write(&path, b"12345678901234567890\n").expect("write");
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .expect("open");
        write_pid(&mut file).expect("write pid");
        assert_eq!(holder_pid(&path), Some(std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_lock_names_its_holder_and_a_second_start_can_replace_it() {
        let _serial = LOCK_TESTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let socket = temp_socket("takeover");
        let dir = socket.parent().expect("parent").to_path_buf();
        let lock = dir.join("daemon.lock");

        let held = Arc::new(Mutex::new(Some(
            acquire_lock(&lock)
                .expect("lock file")
                .expect("first claim"),
        )));
        assert_eq!(
            holder_pid(&lock),
            Some(std::process::id()),
            "the lock file names the process that holds it"
        );

        let listener = bind(&socket).expect("socket binds");
        let daemon = Arc::new(Mutex::new(Daemon::new(NullTransport, Config::default())));
        let server_daemon = Arc::clone(&daemon);
        // The real daemon would exit here; this test has to outlive it, so the
        // exit is replaced by exactly what a takeover waits for: the lock going
        // away, then the signal that the shutdown path ran.
        let (stopped, heard) = std::sync::mpsc::channel::<()>();
        let holder = Arc::clone(&held);
        std::thread::spawn(move || {
            serve_with(server_daemon, listener, move || {
                let _ = holder
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                let _ = stopped.send(());
            })
        });

        let claimed = take_over(&socket, &lock, Duration::from_secs(2)).expect("takeover");
        assert!(
            claimed.is_some(),
            "the replacement claimed the lock the old daemon released"
        );
        assert!(
            heard.recv_timeout(Duration::from_secs(2)).is_ok(),
            "the old daemon answered the shutdown request instead of being signalled"
        );
        drop(claimed);
        drop(daemon);
        let _ = std::fs::remove_file(&socket);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_killed_holder_does_not_leave_a_stale_lock() {
        let _serial = LOCK_TESTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // The claim is a kernel lock on an open descriptor, not a pid file, so
        // killing the holder with SIGKILL releases it. Proven across a real
        // process: a child takes the lock and is then killed.
        let dir = std::env::temp_dir().join(format!("gokeys-lock-kill-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let lock = dir.join("daemon.lock");
        let ready = dir.join("ready");

        // Perl is the direct child, so `kill` below kills the lock holder and
        // not a shell that would leave it running.
        let mut child = std::process::Command::new("/usr/bin/perl")
            .arg("-MFcntl=:flock")
            .arg("-e")
            .arg(
                "open(my $fh, '>', $ARGV[0]) or die $!; \
                 flock($fh, LOCK_EX|LOCK_NB) or die 'held'; \
                 open(my $r, '>', $ARGV[1]) or die $!; \
                 sleep 60;",
            )
            .arg(&lock)
            .arg(&ready)
            .spawn()
            .expect("child starts");

        // Wait for the child to take the lock (bounded).
        let mut held = false;
        for _ in 0..100 {
            if ready.exists() {
                held = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(held, "the child took the lock");
        assert!(
            acquire_lock(&lock).expect("lock file").is_none(),
            "while the child holds it, the lock is taken"
        );

        // SIGKILL: no cleanup runs in the child.
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            acquire_lock(&lock).expect("lock file").is_some(),
            "a killed holder leaves no stale lock behind"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_config_write_round_trips_over_the_socket() {
        let path = temp_socket("config");
        let listener = bind(&path).expect("socket binds");
        let daemon = Arc::new(Mutex::new(Daemon::new(NullTransport, Config::default())));
        let server_daemon = Arc::clone(&daemon);
        std::thread::spawn(move || serve(server_daemon, listener));

        let config = Config {
            method: gokeys_core::Method::Vni,
            ..Config::default()
        };
        let response = request(&path, &Request::SetConfig(config.clone())).expect("config request");
        match response {
            Response::Config(stored) => assert_eq!(stored, config),
            other => panic!("unexpected response {other:?}"),
        }
        let _ = std::fs::remove_file(&path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
