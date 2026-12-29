//! VieKeys daemon: the headless process.
//!
//! Owns the one thing that needs input permission — the platform transport — the
//! engine, and the config. The UI is out-of-band: a keystroke goes
//! transport → engine → transport inside this process, and never crosses IPC
//! (`docs/03-platform-migration.md` §6.2). The UI talks here only for status,
//! config and the conversion trace.
//!
//! Scaffold: the wiring, the status snapshot and the IPC message types are real;
//! [`Engine::feed`](viekeys_core::Engine::feed) is still `todo!()`, so the daemon
//! does not process keys yet.

#![deny(missing_docs)]

pub mod ipc;

use viekeys_core::{Config, Edit, Encoding, Engine, Key, Language, Method};
use viekeys_platform::{AppId, Event, Health, Permission, Transport, TransportError};

/// What the UI and the menu bar render.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    /// Transport health right now.
    pub health: Health,
    /// Permission state right now.
    pub permission: Permission,
    /// Active language mode.
    pub language: Language,
    /// Active input method.
    pub method: Method,
    /// Active output encoding.
    pub encoding: Encoding,
    /// Frontmost application, when the platform reports one.
    pub foreground_app: Option<AppId>,
}

/// The daemon: one transport, one engine, one config document.
#[derive(Debug)]
pub struct Daemon<T: Transport> {
    transport: T,
    engine: Engine,
    foreground_app: Option<AppId>,
}

impl<T: Transport> Daemon<T> {
    /// Build a daemon around a transport and a config. Nothing is started.
    pub fn new(transport: T, config: Config) -> Self {
        Self {
            transport,
            engine: Engine::new(config),
            foreground_app: None,
        }
    }

    /// Start the transport and, if permission is missing, report that instead of
    /// failing the process (`docs/01-liveness.md` §6 rule 5).
    pub fn start(&mut self) -> Result<(), TransportError> {
        self.transport.start()
    }

    /// Stop the transport.
    pub fn stop(&mut self) {
        self.transport.stop();
    }

    /// The active configuration.
    pub fn config(&self) -> &Config {
        self.engine.config()
    }

    /// Replace the configuration. The engine is reset, because a method or
    /// encoding change mid-word has no meaning.
    pub fn set_config(&mut self, config: Config) {
        self.engine.set_config(config);
        self.engine.reset();
    }

    /// The engine, for the macro table and for tests.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The transport, for health probes.
    pub fn transport(&self) -> &T {
        &self.transport
    }

    /// The status snapshot the UI renders.
    pub fn status(&self) -> Status {
        Status {
            health: self.transport.health(),
            permission: self.transport.permission(),
            language: self.engine.config().language,
            method: self.engine.config().method,
            encoding: self.engine.config().encoding,
            foreground_app: self.foreground_app.clone(),
        }
    }

    /// Feed a captured key to the engine.
    pub fn feed(&mut self, key: Key) -> Edit {
        self.engine.feed(key)
    }

    /// Record the frontmost application and emit the event that carries the
    /// smart-switch decision to the UI.
    pub fn note_foreground_app(&mut self, app: AppId) -> Event {
        self.foreground_app = Some(app.clone());
        Event::ForegroundAppChanged {
            app,
            language: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viekeys_core::Platform;
    use viekeys_platform::NullTransport;

    #[test]
    fn status_reflects_the_config() {
        let config = Config::legacy_defaults(Platform::Windows);
        let daemon = Daemon::new(NullTransport, config);
        let status = daemon.status();
        assert_eq!(status.method, daemon.config().method);
        assert_eq!(status.encoding, daemon.config().encoding);
        assert_eq!(status.language, Language::Vietnamese);
        assert_eq!(status.permission, Permission::Missing);
        assert!(matches!(
            status.health,
            Health::Dead(viekeys_platform::Dead::NotRunning)
        ));
    }

    #[test]
    fn config_changes_are_applied() {
        let mut daemon = Daemon::new(NullTransport, Config::default());
        let vni = Config {
            method: Method::Vni,
            encoding: Encoding::Tcvn3,
            ..Config::default()
        };
        daemon.set_config(vni);
        assert_eq!(daemon.status().method, Method::Vni);
        assert_eq!(daemon.status().encoding, Encoding::Tcvn3);
    }

    #[test]
    fn foreground_app_is_tracked() {
        let mut daemon = Daemon::new(NullTransport, Config::default());
        assert_eq!(daemon.status().foreground_app, None);
        let event = daemon.note_foreground_app(AppId::new("com.apple.Terminal"));
        assert_eq!(
            event,
            Event::ForegroundAppChanged {
                app: AppId::new("com.apple.Terminal"),
                language: None,
            }
        );
        assert_eq!(
            daemon.status().foreground_app,
            Some(AppId::new("com.apple.Terminal"))
        );
    }

    #[test]
    fn start_and_stop_go_through_the_transport() {
        let mut daemon = Daemon::new(NullTransport, Config::default());
        assert_eq!(daemon.start(), Ok(()));
        daemon.stop();
    }
}
