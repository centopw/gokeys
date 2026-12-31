//! What the window and the menu bar render.
//!
//! One document per render: the config the window edits, and a flat, honest
//! view of the daemon. The daemon's own [`Status`] is a nested enum tree; the
//! window and the status item want one sentence and one key per state, so the
//! flattened here rather than in JavaScript.

use gokeys_core::Config;
use gokeys_daemon::Status;
use gokeys_platform::{Dead, Degraded, Health, Permission};
use serde::Serialize;

/// Everything the window renders in one pass.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct UiView {
    /// The config document the window edits.
    pub config: Config,
    /// How the daemon is right now.
    pub daemon: DaemonView,
    /// Where the config is written, so the window can say it.
    pub config_path: String,
    /// A line for the window when the config file needed replacing.
    pub notice: Option<String>,
    /// This build's version, for the Giới thiệu page.
    pub version: &'static str,
    /// The page `--page` asked for, `""` for the shell's own panel.
    ///
    /// The window routes to it on the first render and on every change (a
    /// second launch hands a new page to the window that is already open), so
    /// the route is part of the render and not a separate message that could
    /// arrive before the page it names.
    pub page: String,
    /// Which request the page above answers. It rises on every request, so
    /// asking for the page already shown still opens it again; the window's
    /// draft compares it to let a newer menu request win after the guide.
    pub page_request: u64,
}

impl UiView {
    /// Assemble a render.
    pub fn new(
        config: Config,
        daemon: DaemonView,
        config_path: String,
        notice: Option<String>,
        page: String,
        page_request: u64,
    ) -> Self {
        Self {
            config,
            daemon,
            config_path,
            notice,
            version: env!("CARGO_PKG_VERSION"),
            page,
            page_request,
        }
    }
}

/// The daemon as the window and the status item see it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DaemonView {
    /// True when the socket answered: only then is the rest observed.
    pub connected: bool,
    /// `healthy`, `degraded`, `dead`, or `offline` when nothing answered.
    pub health: &'static str,
    /// One Vietnamese sentence naming the state; the window prints it verbatim.
    pub reason: String,
    /// The app holding macOS Secure Input, when that is why typing pauses: the
    /// window shows a paused explanation (and what to do) rather than an error,
    /// because the state clears itself when that app lets go of the keyboard.
    pub paused_by: Option<String>,
    /// The permission key: `missing`, `granted`, `partial`, `stale-entry`,
    /// `revoked-while-running`, or `unknown` when no daemon answered.
    pub permission: &'static str,
    /// The method the daemon is running, when it answered.
    pub method: Option<&'static str>,
    /// The encoding the daemon is running, when it answered.
    pub encoding: Option<&'static str>,
    /// The language the daemon is running, when it answered.
    pub language: Option<&'static str>,
    /// Milliseconds since the transport started of the last key it received.
    pub last_event_ms: Option<u64>,
    /// Keys that passed through because capture could not keep up.
    pub dropped: u64,
    /// Every key event the transport has seen (the overview's first counter).
    pub keys_seen: u64,
    /// Macros the engine expanded since the daemon started.
    pub macros_expanded: u64,
    /// Vietnamese/English switches since the daemon started.
    pub language_switches: u64,
    /// Duration of the most recent callback, microseconds.
    pub last_latency_us: u32,
    /// Worst callback duration since the transport started, microseconds.
    pub max_latency_us: u32,
    /// Callbacks that exceeded the latency budget.
    pub over_budget: u64,
    /// Milliseconds since the transport started.
    pub uptime_ms: u64,
    /// Whether the tap reported itself enabled at the last watchdog tick.
    pub tap_enabled: bool,
    /// The frontmost application's bundle id, when the platform reports one.
    pub foreground_app: Option<String>,
    /// The frontmost application's name as Finder shows it, resolved here so
    /// the panel's title is right before any app list has loaded. Empty when
    /// that id has no app the person opens (a CoreServices service).
    pub foreground_app_name: String,
    /// The last error from the transport or a config write, when there is one.
    pub last_error: Option<String>,
    /// One line about what is wrong, in Vietnamese, from the daemon's own
    /// `problems` list. The raw text stays in the terminal (`warn`), never on
    /// screen: it carries file paths and error strings.
    pub warning: Option<String>,
    /// True when the window stopped restarting the daemon and the person has a
    /// retry to press; `reason` then says why it stopped.
    pub retry: bool,
    /// The app this product replaced, while its engine keeps goKeys paused
    /// ("VieKeys", "OpenKey"). The notice names it and offers to quit it.
    pub paused_by_engine: Option<String>,
}

impl DaemonView {
    /// No daemon answered on the socket: the window is still fully usable, so
    /// this is a state, not an error.
    pub fn offline() -> Self {
        Self {
            connected: false,
            health: "offline",
            reason: "Bộ gõ chưa chạy".to_string(),
            paused_by: None,
            permission: "unknown",
            method: None,
            encoding: None,
            language: None,
            last_event_ms: None,
            dropped: 0,
            keys_seen: 0,
            macros_expanded: 0,
            language_switches: 0,
            last_latency_us: 0,
            max_latency_us: 0,
            over_budget: 0,
            uptime_ms: 0,
            tap_enabled: false,
            foreground_app: None,
            foreground_app_name: String::new(),
            last_error: None,
            warning: None,
            retry: false,
            paused_by_engine: None,
        }
    }

    /// Flatten a live daemon snapshot.
    pub fn from_status(status: &Status) -> Self {
        Self {
            connected: true,
            health: status.health.code(),
            reason: reason(status.health.clone()),
            paused_by: match &status.health {
                Health::Degraded(Degraded::SecureInput(owner)) => {
                    Some(owner.label().unwrap_or_else(|| "một ứng dụng".to_string()))
                }
                // A locked screen or another user is the same kind of state: the
                // engine is fine and cannot see keys. Paused, never an error,
                // and nothing for the window to fix or restart.
                Health::Degraded(Degraded::SessionInactive) => {
                    Some("máy đang khoá hoặc người dùng khác".to_string())
                }
                _ => None,
            },
            permission: status.permission.code(),
            method: Some(status.method.label()),
            encoding: Some(status.encoding.label()),
            language: Some(match status.language {
                gokeys_core::Language::Vietnamese => "vi",
                gokeys_core::Language::English => "en",
            }),
            last_event_ms: status.stats.last_event_ms,
            dropped: status.dropped,
            keys_seen: status.stats.keys_seen,
            macros_expanded: status.stats.macros_expanded,
            language_switches: status.stats.language_switches,
            last_latency_us: status.stats.last_latency_us,
            max_latency_us: status.stats.max_latency_us,
            over_budget: status.stats.over_budget,
            uptime_ms: status.stats.uptime_ms,
            tap_enabled: status.stats.tap_enabled,
            foreground_app: status
                .foreground_app
                .as_ref()
                .map(|app| app.as_str().to_owned()),
            foreground_app_name: status
                .foreground_app
                .as_ref()
                .and_then(|app| crate::store::bundle_name(app.as_str()))
                .unwrap_or_default(),
            last_error: status.last_error.clone(),
            warning: problem_line(&status.problems),
            // A live daemon answered: there is nothing to retry.
            retry: false,
            paused_by_engine: status.paused_by_engine.clone(),
        }
    }
}

/// One Vietnamese sentence for the transport's state.
pub fn reason(health: Health) -> String {
    match health {
        Health::Healthy => "Đang gõ".to_string(),
        Health::Degraded(why) => match why {
            Degraded::TapReinstalled => "Vừa cài lại bộ bắt phím".to_string(),
            Degraded::LatencyBudgetExceeded => "Bắt phím chậm quá 5 ms".to_string(),
            Degraded::PartialCapture => "Đang dùng đường thay thế".to_string(),
            // Not a fault: macOS delivers no keys at all while another process
            // holds Secure Input, and the state clears itself when it lets go
            // (`docs/gokeys/platform` `SecureInput`). So the sentence says what
            // is happening and who is holding the keyboard, not that something
            // broke.
            Degraded::SecureInput(owner) => match owner.label() {
                Some(app) => format!("Đang tạm dừng: {app} đang giữ bàn phím"),
                None => "Đang tạm dừng: một ứng dụng đang giữ bàn phím".to_string(),
            },
            // The Mac locked, went to sleep, or another user came to the front:
            // the engine is fine and cannot see keys. Paused, never an error,
            // and nothing to fix.
            Degraded::SessionInactive => {
                "Đang tạm dừng: máy đang khoá hoặc người dùng khác đang dùng".to_string()
            }
        },
        Health::Dead(why) => match why {
            Dead::NotRunning => "Bộ gõ chưa chạy".to_string(),
            Dead::TapDisabled => "Bộ bắt phím bị hệ thống tắt".to_string(),
            Dead::NoEvents => "Không nhận được phím nào".to_string(),
            Dead::Permission(permission) => permission_line(permission),
            Dead::PlatformRefused => "Hệ thống chặn bắt phím".to_string(),
        },
    }
}

/// One Vietnamese sentence for a permission state.
pub fn permission_line(permission: Permission) -> String {
    match permission {
        Permission::Missing => "Chưa cấp quyền Trợ năng".to_string(),
        Permission::Granted => "Đã cấp quyền".to_string(),
        Permission::Partial => "Còn một mục cũ cần xoá".to_string(),
        Permission::StaleEntry => "Quyền cũ không còn hiệu lực".to_string(),
        Permission::RevokedWhileRunning => "Quyền vừa bị thu hồi".to_string(),
    }
}

/// The daemon's `problems` as one line a person can act on.
///
/// The daemon writes finished Vietnamese sentences (`crate::problems` on its
/// side) and logs the raw cause itself, so nothing here parses or translates:
/// matching on an English prefix would break the day a message is reworded, and
/// the raw text has already been filed where it belongs.
fn problem_line(problems: &[String]) -> Option<String> {
    let first = problems.first()?;
    let more = problems.len().saturating_sub(1);
    Some(if more == 0 {
        first.clone()
    } else {
        format!("{first} và {more} vấn đề khác.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::{Encoding, Language, Method};

    fn status(health: Health, permission: Permission) -> Status {
        let daemon = gokeys_daemon::Daemon::new(
            gokeys_platform::NullTransport,
            Config {
                method: Method::Vni,
                encoding: Encoding::Tcvn3,
                language: Language::English,
                ..Config::default()
            },
        );
        Status {
            health,
            permission,
            method: daemon.config().method,
            encoding: daemon.config().encoding,
            language: daemon.config().language,
            ..daemon.status()
        }
    }

    #[test]
    fn a_live_daemon_flattens_to_labels_the_window_prints() {
        let view = DaemonView::from_status(&status(Health::Healthy, Permission::Granted));
        assert!(view.connected);
        assert_eq!(view.health, "healthy");
        assert_eq!(view.reason, "Đang gõ");
        assert_eq!(view.permission, "granted");
        assert_eq!(view.method, Some("VNI"));
        assert_eq!(view.encoding, Some("TCVN3 (ABC)"));
        assert_eq!(view.language, Some("en"));
    }

    #[test]
    fn a_dead_tap_names_the_permission_that_is_missing() {
        let view = DaemonView::from_status(&status(
            Health::Dead(Dead::Permission(Permission::Partial)),
            Permission::Partial,
        ));
        assert_eq!(view.health, "dead");
        assert_eq!(view.reason, "Còn một mục cũ cần xoá");
    }

    #[test]
    fn a_pause_for_the_old_engine_names_it() {
        let mut daemon =
            gokeys_daemon::Daemon::new(gokeys_platform::NullTransport, Config::default());
        daemon.set_paused_by_engine(Some("VieKeys".to_string()));
        let view = DaemonView::from_status(&daemon.status());
        assert_eq!(view.paused_by_engine.as_deref(), Some("VieKeys"));
        assert_eq!(DaemonView::offline().paused_by_engine, None);
    }

    #[test]
    fn a_render_carries_the_version_the_window_prints() {
        let view = UiView::new(
            Config::default(),
            DaemonView::offline(),
            "/tmp/config.json".to_string(),
            None,
            String::new(),
            1,
        );
        assert_eq!(view.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(view.config_path, "/tmp/config.json");
        assert!(view.notice.is_none());
        assert_eq!(view.page, "", "the shell's own panel is the default page");
    }

    /// Secure Input is another app's password prompt, not a goKeys fault: the
    /// window has to name the holder and say typing is paused, and there is
    /// nothing to retry or to grant.
    #[test]
    fn a_secure_input_holder_pauses_typing_and_is_named() {
        let owner = gokeys_platform::SecureInput {
            pid: Some(4242),
            app: None,
            name: Some("SecurityAgent".to_string()),
        };
        let view = DaemonView::from_status(&status(
            Health::Degraded(Degraded::SecureInput(owner)),
            Permission::Granted,
        ));
        assert_eq!(view.health, "degraded");
        assert_eq!(view.paused_by.as_deref(), Some("SecurityAgent"));
        assert_eq!(
            view.reason,
            "Đang tạm dừng: SecurityAgent đang giữ bàn phím"
        );

        // The label falls back to the bundle id, then the pid; a session that
        // answers none of them still gets a sentence.
        let view = DaemonView::from_status(&status(
            Health::Degraded(Degraded::SecureInput(gokeys_platform::SecureInput {
                pid: Some(7),
                ..Default::default()
            })),
            Permission::Granted,
        ));
        assert_eq!(view.paused_by.as_deref(), Some("pid 7"));

        let view = DaemonView::from_status(&status(
            Health::Degraded(Degraded::SecureInput(Default::default())),
            Permission::Granted,
        ));
        assert_eq!(view.paused_by.as_deref(), Some("một ứng dụng"));
        assert!(view.reason.starts_with("Đang tạm dừng"));
    }

    #[test]
    fn offline_is_a_state_not_a_failure() {
        let view = DaemonView::offline();
        assert!(!view.connected);
        assert_eq!(view.health, "offline");
        assert_eq!(view.reason, "Bộ gõ chưa chạy");
        assert_eq!(view.permission, "unknown");
        assert_eq!(view.method, None);
    }

    #[test]
    fn every_health_and_permission_variant_has_a_sentence() {
        for health in [
            Health::Healthy,
            Health::Degraded(Degraded::TapReinstalled),
            Health::Degraded(Degraded::LatencyBudgetExceeded),
            Health::Degraded(Degraded::PartialCapture),
            Health::Degraded(Degraded::SecureInput(Default::default())),
            Health::Dead(Dead::NotRunning),
            Health::Dead(Dead::TapDisabled),
            Health::Dead(Dead::NoEvents),
            Health::Dead(Dead::Permission(Permission::Missing)),
            Health::Dead(Dead::PlatformRefused),
        ] {
            assert!(!reason(health.clone()).is_empty(), "{health:?}");
        }
        for permission in [
            Permission::Missing,
            Permission::Granted,
            Permission::Partial,
            Permission::StaleEntry,
            Permission::RevokedWhileRunning,
        ] {
            assert!(!permission_line(permission).is_empty(), "{permission:?}");
        }
    }
}
