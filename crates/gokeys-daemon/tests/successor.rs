//! The launchd successor, driven as a real process.
//!
//! `server::tests` covers the lock and the socket inside one process. The
//! successor is a *second* process and its whole contract is "wait for the
//! lock, leave when told", so it is run: the test holds the daemon lock in its
//! own process, starts `gokeysd run --launchd` against a temporary state
//! directory, and must see it wait (not step aside) and die on `SIGTERM`
//! (`#160` item 7).
//!
//! The lock is never released while the child runs, and the child is killed by a
//! guard declared *after* the lock, so it always dies before the lock can be
//! freed: an assertion that fires half way can never leave a process that takes
//! the lock and starts a real tap. Nothing here reaches the real keyboard, the
//! real config, the real socket or the real `~/Library/LaunchAgents`.
//!
//! `env!("CARGO_BIN_EXE_gokeysd")` is baked in at compile time, so after a
//! build into a different target directory this test must be recompiled (`touch`
//! it, or delete its binary) or it runs the previous daemon.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Kills the child when it goes out of scope, before the lock it was waiting
/// for is released (`#177` item 3): an assertion that fires must not leave a
/// process that can take the daemon lock and install a real tap.
struct KillOnDrop {
    child: Option<Child>,
}

impl KillOnDrop {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }

    fn child(&mut self) -> &mut Child {
        self.child.as_mut().expect("the child is still owned here")
    }

    /// Take the child back out, when the test has already waited for it.
    fn take(&mut self) -> Option<Child> {
        self.child.take()
    }
}

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // SIGKILL, then reap: a waiter that is gone cannot take the lock.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A state directory of our own, so the child reads no real document.
///
/// It removes itself when the test ends, passed or failed: a red run must not
/// leave `gokeys-successor-*` behind (`#195`).
struct StateDir(PathBuf);

impl StateDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("gokeys-successor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("state dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for StateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_launchd_copy_waits_for_the_lock_and_leaves_on_sigterm() {
    let state = StateDir::new("wait");
    let dir = state.path();
    // The daemon lock, held here for the whole test: the child waits forever
    // without it, which is what a successor is for.
    let lock = gokeys_daemon::server::acquire_lock(&dir.join("daemon.lock"))
        .expect("lock file")
        .expect("the test claims the lock");

    // The guard is declared after the lock, so on an early return or a panic it
    // is dropped first: the child dies, then the lock is released, and the child
    // never gets a chance to start a tap.
    let mut guarded = KillOnDrop::new(
        Command::new(env!("CARGO_BIN_EXE_gokeysd"))
            .arg("run")
            .arg("--launchd")
            .env("GOKEYS_STATE_DIR", dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the daemon binary starts"),
    );

    // It must WAIT, not step aside: a copy that leaves would leave the job
    // stopped. The line it prints on the way is also the proof that its stop
    // handlers are installed, so the SIGTERM below is a stop and not a kill.
    let stdout = guarded.child().stdout.take().expect("piped stdout");
    let (said, heard) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stdout).lines() {
            match line {
                Ok(line) => {
                    if said.send(line).is_err() {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut waiting = false;
    while !waiting {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            !left.is_zero(),
            "the successor never said it was waiting, so it stepped aside"
        );
        match heard.recv_timeout(left) {
            Ok(line) => waiting = line.contains("waiting for the running daemon"),
            Err(_) => break,
        }
    }
    assert!(
        waiting,
        "the launchd copy left instead of waiting for the lock"
    );
    if let Some(status) = guarded.child().try_wait().expect("try_wait") {
        panic!("the launchd copy left instead of waiting for the lock: {status:?}");
    }
    assert!(
        !dir.join("daemon.sock").exists(),
        "nothing may be served before the lock"
    );

    // launchd stops the job with SIGTERM (a bootout at Quit): the successor
    // must go, and go quietly.
    unsafe {
        libc_kill(guarded.child().id() as i32, 15);
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    let status = loop {
        if let Some(status) = guarded.child().try_wait().expect("try_wait") {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "the successor ignored SIGTERM while waiting"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        status.code(),
        Some(0),
        "a stopped successor exits successfully: {status:?}"
    );
    // Reaped above; nothing left for the guard to kill.
    assert!(guarded.take().is_some());
    drop(lock);
}

#[test]
fn a_second_start_that_is_not_the_job_steps_aside_without_touching_launchd() {
    let state = StateDir::new("second");
    let dir = state.path();
    let _lock = gokeys_daemon::server::acquire_lock(&dir.join("daemon.lock"))
        .expect("lock file")
        .expect("the test claims the lock");

    // No `--launchd`: a plain second start. It prints the line, exits 0 and
    // must not wait (only the job's copy becomes the successor).
    let output = Command::new(env!("CARGO_BIN_EXE_gokeysd"))
        .arg("run")
        .env("GOKEYS_STATE_DIR", dir)
        .stdin(Stdio::null())
        .output()
        .expect("the daemon binary runs");
    assert!(
        output.status.success(),
        "a second start steps aside with success: {:?}",
        output.status
    );
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("another instance is running"),
        "the line is the whole message: {said}"
    );
    assert!(
        said.contains("--take-over"),
        "and it names the way to replace the daemon: {said}"
    );
    assert!(
        !dir.join("daemon.sock").exists(),
        "a copy that stepped aside serves nothing"
    );
    assert!(
        !dir.join(gokeys_daemon::login_item::file_name()).exists(),
        "and writes no job of its own"
    );
}

// `kill(2)`, because the standard library has no signal call and this test
// needs exactly one.
extern "C" {
    #[link_name = "kill"]
    fn c_kill(pid: i32, signal: i32) -> i32;
}

unsafe fn libc_kill(pid: i32, signal: i32) {
    // Safety: a plain libc call with the pid of the child this test started.
    let _ = c_kill(pid, signal);
}
