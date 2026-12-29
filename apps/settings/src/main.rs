//! Tauri v2 shell for the VieKeys settings window.
//!
//! The window loads `ui/index.html` — the chosen UI direction
//! (`docs/04-ui-options.md`, option B) copied verbatim from the design mockups —
//! and talks to the daemon over the IPC types in [`viekeys_daemon::ipc`].
//!
//! The crate builds with the `tauri-app` feature off, which is how CI and a
//! contributor without the Tauri CLI keep `cargo build --workspace` green; the
//! binary then prints the config document the window edits instead of opening
//! one. See `README.md` for the tray/menu-bar requirement.

/// The Tauri application, only compiled with the `tauri-app` feature.
#[cfg(feature = "tauri-app")]
mod app {
    use viekeys_core::Config;
    use viekeys_daemon::ipc::{Header, Response, PROTOCOL_VERSION};
    use viekeys_daemon::Daemon;
    use viekeys_platform::NullTransport;

    /// Hand the window the config it edits. The real implementation asks the
    /// daemon over IPC instead of reading a default.
    #[tauri::command]
    fn config() -> Config {
        Config::default()
    }

    /// The IPC frame prefix the window must send, so the front end and the
    /// daemon agree on one constant.
    #[tauri::command]
    fn ipc_header() -> Header {
        Header {
            version: PROTOCOL_VERSION,
            len: 0,
        }
    }

    /// Answer the window's status call with the daemon snapshot.
    #[tauri::command]
    fn status() -> Response {
        let daemon = Daemon::new(NullTransport, Config::default());
        Response::Status(daemon.status())
    }

    /// Open the settings window.
    pub fn run() {
        tauri::Builder::default()
            .invoke_handler(tauri::generate_handler![config, ipc_header, status])
            .run(tauri::generate_context!())
            .expect("failed to run the VieKeys settings window");
    }
}

#[cfg(feature = "tauri-app")]
fn main() {
    app::run();
}

#[cfg(not(feature = "tauri-app"))]
fn main() {
    use viekeys_core::Config;
    use viekeys_daemon::Daemon;
    use viekeys_platform::NullTransport;

    let config = Config::default();
    let daemon = Daemon::new(NullTransport, config.clone());

    println!("viekeys-settings {}", env!("CARGO_PKG_VERSION"));
    println!("The Tauri shell is off: build with `--features tauri-app` to open ui/index.html.");
    println!("daemon health: {}", daemon.status().health.code());
    println!(
        "config the window edits:\n{}",
        serde_json::to_string_pretty(&config).expect("config serializes")
    );
}

#[cfg(test)]
mod tests {
    /// `tauri.conf.json` sets `frontendDist` to `ui`, so `ui/index.html` is the
    /// document the shipped webview loads, while `docs/viekey/ui/design.html` is
    /// the design record with one source of truth. A copy that nobody re-runs is
    /// exactly how the shipped UI drifts from the design, so the copy is checked
    /// instead of trusted.
    #[test]
    fn shipped_ui_matches_the_design_file() {
        let crate_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let shipped = read(crate_dir.join("ui/index.html"));
        let design = read(crate_dir.join("../../docs/viekey/ui/design.html"));
        assert_eq!(
            shipped, design,
            "apps/settings/ui/index.html is stale: copy docs/viekey/ui/design.html over it"
        );
    }

    fn read(path: std::path::PathBuf) -> String {
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {path:?}: {e}"))
    }
}
