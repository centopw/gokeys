//! The socket thread: ask the daemon for status, carry config changes to it.
//!
//! Two rules from the brief shape this file. The window must stay usable with
//! nothing else running, so an absent or dead socket is a state, not an error.
//! And the window must never block on IPC, so every socket call happens here,
//! on one thread, with short timeouts; the UI thread only reads the snapshot.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use viekeys_daemon::ipc::{Request, Response};

use super::state::{LinkCommand, Shared};
use super::{tray, VIEW_EVENT};
use crate::view::DaemonView;

/// How often the socket is asked for a status snapshot.
const POLL: Duration = Duration::from_secs(2);

/// How long one socket call may take before it counts as "no daemon".
const TIMEOUT: Duration = Duration::from_millis(500);

/// Start the thread. It lives as long as the app does.
pub fn spawn(handle: AppHandle, shared: Arc<Shared>, commands: Receiver<LinkCommand>) {
    let spawned = std::thread::Builder::new()
        .name("viekeys-ipc".into())
        .spawn(move || run(&handle, &shared, &commands));
    if let Err(error) = spawned {
        eprintln!("viekeys: cannot start the socket thread: {error}");
    }
}


/// Start the daemon that ships beside this binary, once, when nothing is
/// listening.
///
/// `bg` deliberately: the daemon is a separate, menu-bar process that outlives
/// this window. A second copy is harmless — it fails to bind the socket and
/// exits — so no lock is needed here.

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

fn start_daemon() -> bool {
    let Ok(here) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = here.parent() else {
        return false;
    };
    let daemon = dir.join("viekeysd");
    if !daemon.exists() {
        return false;
    }
    match std::process::Command::new(&daemon)
        .arg("run")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(_child) => true,
        Err(error) => {
            eprintln!("viekeys: cannot start {}: {error}", daemon.display());
            false
        }
    }
}

fn run(handle: &AppHandle, shared: &Arc<Shared>, commands: &Receiver<LinkCommand>) {
    let socket = viekeys_daemon::config_file::state_dir().join("daemon.sock");
    let mut last_attempt: Option<std::time::Instant> = None;
    loop {
        // No daemon is a state, not an error — but the app is the thing the
        // person opened, so it is the app's job to bring its own engine up.
        if !daemon_listening(&socket) {
            let due = last_attempt
                .map(|at| at.elapsed() >= Duration::from_secs(5))
                .unwrap_or(true);
            if due {
                last_attempt = Some(std::time::Instant::now());
                if socket.exists() && !daemon_listening(&socket) {
                    let _ = std::fs::remove_file(&socket);
                }
                start_daemon();
            }
        }
        publish(handle, shared, view_of(&socket));

        match commands.recv_timeout(POLL) {
            Ok(LinkCommand::SetConfig(config)) => {
                // A write to a daemon that is not there is not an error: the
                // config file is authoritative and the daemon reads it on start.
                let _ = request(&socket, &Request::SetConfig(config));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Adopt a snapshot and tell the window and the menu bar when it changed.
fn publish(handle: &AppHandle, shared: &Arc<Shared>, view: DaemonView) {
    if !shared.set_daemon(view) {
        return;
    }
    let view = shared.view();
    let _ = handle.emit(VIEW_EVENT, &view);
    tray::sync(handle, &view);
}

fn view_of(socket: &Path) -> DaemonView {
    match request(socket, &Request::Status) {
        Ok(Response::Status(status)) => DaemonView::from_status(&status),
        Ok(other) => {
            eprintln!("viekeys: the daemon answered a status request with {other:?}");
            DaemonView::offline()
        }
        Err(_) => DaemonView::offline(),
    }
}

#[cfg(unix)]
fn request(socket: &Path, message: &Request) -> Result<Response, String> {
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(TIMEOUT)))
        .map_err(|error| error.to_string())?;
    viekeys_daemon::ipc::write_message(&mut stream, message).map_err(|error| error.to_string())?;
    viekeys_daemon::ipc::read_message::<_, Response>(&mut stream).map_err(|error| error.to_string())
}

#[cfg(not(unix))]
fn request(_socket: &Path, _message: &Request) -> Result<Response, String> {
    Err("this platform has no daemon socket yet".to_string())
}
