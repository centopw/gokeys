//! The menu-bar item's view of the daemon.
//!
//! Kept in the daemon crate because only it knows the transport type; the
//! AppKit plumbing lives in `viekeys_macos::menu`. Every action goes through the
//! same `Daemon::handle(Request)` the IPC socket uses, so the menu and the
//! settings window cannot disagree.

use std::sync::{Arc, Mutex};

use viekeys_daemon::ipc::Request;
use viekeys_daemon::{lock_daemon, Daemon};
use viekeys_macos::menu::{MenuActions, MenuCommand};
use viekeys_platform::Transport;

/// Menu actions applied to one daemon.
pub struct DaemonMenu<T: Transport + 'static> {
    daemon: Arc<Mutex<Daemon<T>>>,
}

impl<T: Transport + 'static> DaemonMenu<T> {
    /// Menu actions for `daemon`.
    pub fn new(daemon: Arc<Mutex<Daemon<T>>>) -> Self {
        Self { daemon }
    }
}

impl<T: Transport + 'static> MenuActions for DaemonMenu<T> {
    fn apply(&self, command: MenuCommand) {
        let request = match command {
            MenuCommand::Language(language) => Request::SetLanguage(language),
            MenuCommand::Method(method) => Request::SetMethod(method),
            MenuCommand::Encoding(encoding) => Request::SetEncoding(encoding),
            MenuCommand::Settings => {
                // The daemon ships inside the same bundle as the window.
                let _ = std::process::Command::new("open")
                    .args(["-b", "com.centopw.viekeys"])
                    .status();
                return;
            }
            MenuCommand::Quit => return,
        };
        let mut daemon = lock_daemon(&self.daemon);
        let _ = daemon.handle(request);
        daemon.poll();
    }

    fn quit(&self) {
        lock_daemon(&self.daemon).stop();
    }

    fn title(&self) -> String {
        // The language always shows: a bare "!" loses the one thing the status
        // item exists to state, and the menu bar is the only surface the app
        // has when its window is closed.
        let status = lock_daemon(&self.daemon).status();
        let language = match status.language {
            viekeys_core::Language::Vietnamese => "vn",
            viekeys_core::Language::English => "en",
        };
        if status.health.is_healthy() {
            language.to_owned()
        } else {
            format!("{language}!")
        }
    }

    fn health_line(&self) -> String {
        let status = lock_daemon(&self.daemon).status();
        format!(
            "tap: {} · permission: {} · {} keys",
            status.health.code(),
            status.permission.code(),
            status.stats.keys_seen
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viekeys_core::{Config, Encoding, Language, Method, Platform};
    use viekeys_platform::testing::FakeTransport;
    use viekeys_platform::Permission;

    fn menu() -> DaemonMenu<FakeTransport> {
        let mut daemon = Daemon::new(
            FakeTransport::new(),
            Config::legacy_defaults(Platform::MacOs),
        );
        daemon.start().expect("fake capture starts");
        DaemonMenu::new(Arc::new(Mutex::new(daemon)))
    }

    #[test]
    fn the_title_follows_the_language_and_flags_an_unhealthy_tap() {
        let menu = menu();
        assert_eq!(menu.title(), "vn");

        menu.apply(MenuCommand::Language(Language::English));
        assert_eq!(menu.title(), "en");

        lock_daemon(&menu.daemon)
            .transport_mut()
            .set_permission(Permission::Missing);
        // The language survives a dead tap: "!" alone would hide which mode the
        // person is in, and the menu bar is the whole UI when the window is shut.
        assert_eq!(menu.title(), "en!");
    }

    #[test]
    fn menu_commands_reach_the_daemon_config() {
        let menu = menu();
        menu.apply(MenuCommand::Method(Method::Vni));
        menu.apply(MenuCommand::Encoding(Encoding::Tcvn3));
        let daemon = lock_daemon(&menu.daemon);
        assert_eq!(daemon.config().method, Method::Vni);
        assert_eq!(daemon.config().encoding, Encoding::Tcvn3);
    }

    #[test]
    fn the_health_line_shows_tap_state_and_the_key_count() {
        let menu = menu();
        let line = menu.health_line();
        assert!(line.contains("tap: healthy"), "{line}");
        assert!(line.contains("permission: granted"), "{line}");
        assert!(line.contains("0 keys"), "{line}");
    }

    #[test]
    fn quit_stops_capture() {
        let menu = menu();
        assert!(lock_daemon(&menu.daemon).is_running());
        menu.quit();
        assert!(!lock_daemon(&menu.daemon).is_running());
    }
}
