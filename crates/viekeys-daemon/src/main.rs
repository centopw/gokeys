//! `viekeysd`: the headless VieKeys daemon.
//!
//! Scaffold: it builds the native transport, prints the status snapshot the menu
//! bar will render and exits. Starting the transport and serving IPC land with
//! the transport and engine ports.

#![deny(missing_docs)]

use viekeys_core::Config;
use viekeys_daemon::Daemon;
use viekeys_platform::Transport;

#[cfg(target_os = "macos")]
fn native_transport() -> impl Transport {
    viekeys_macos::MacTransport
}

#[cfg(target_os = "windows")]
fn native_transport() -> impl Transport {
    viekeys_windows::WindowsTransport
}

#[cfg(target_os = "linux")]
fn native_transport() -> impl Transport {
    viekeys_linux::LinuxTransport
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
compile_error!("viekeysd has no transport for this platform");

fn main() {
    let config = Config::default();
    let daemon = Daemon::new(native_transport(), config);
    let status = daemon.status();

    println!("viekeysd {}", env!("CARGO_PKG_VERSION"));
    println!("  health      {}", status.health.code());
    println!("  permission  {}", status.permission.code());
    println!("  method      {}", status.method.label());
    println!("  encoding    {}", status.encoding.label());
    println!(
        "  language    {}",
        match status.language {
            viekeys_core::Language::Vietnamese => "Vietnamese",
            viekeys_core::Language::English => "English",
        }
    );
}
