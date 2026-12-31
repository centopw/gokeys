//! Start at login: a `LaunchAgent` plist for the app bundle.
//!
//! `docs/05-feature-parity.md` §7 and the coordinator's reliability note: the
//! agent restarts the daemon after an *abnormal* exit (`Quit` must stay quit),
//! which is `KeepAlive { SuccessfulExit = false }` with a `ThrottleInterval` so
//! a crash loop cannot spin. The plist is only ever written for a binary inside
//! an `.app` in `/Applications`: a `target/` build has a new signature every
//! time, so a login item pointing at it would be a grant that dies on the next
//! `cargo build`.
//!
//! Every path is a parameter, so the tests run against a temporary directory
//! and never touch the real `~/Library/LaunchAgents`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The launchd label; it is also the file name.
pub const LABEL: &str = "com.centopw.gokeys.daemon";

/// Where the daemon lives inside the bundle.
const DAEMON_IN_BUNDLE: &str = "Contents/MacOS/gokeysd";

/// Seconds launchd waits before restarting a thrashed job.
const THROTTLE_SECONDS: u32 = 10;

/// The `KeepAlive` policy: restart after a crash, never after `Quit`.
///
/// `Quit` is `exit(0)`, which launchd calls a successful exit, so
/// `SuccessfulExit = false` means "restart only when it did not exit cleanly".
/// Without this the app would come straight back after the user quit it.
pub const KEEP_ALIVE_SUCCESSFUL_EXIT: bool = false;

/// The agent plist for `bundle` (an app path) or `daemon` (a bare binary).
///
/// `args` are the daemon arguments (`run`). Returned as text so the caller can
/// write it, and the tests can compare it.
pub fn plist(label: &str, program: &Path, args: &[&str]) -> String {
    let mut arguments = String::new();
    arguments.push_str(&format!(
        "    <string>{}</string>\n",
        escape(&program.to_string_lossy())
    ));
    for argument in args {
        arguments.push_str(&format!("    <string>{}</string>\n", escape(argument)));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
{arguments}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>{THROTTLE_SECONDS}</integer>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
"#,
        label = escape(label)
    )
}

/// Where the job's plist lives.
///
/// Two places, one job. `LaunchAgents` is the login item: macOS loads it at
/// login. The support folder is for the setting's *off* state: a job
/// bootstrapped from there restarts the daemon after a crash in this session
/// and is gone at the next login, which is exactly "khởi động cùng máy" off
/// without losing crash recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// `~/Library/LaunchAgents`: loaded at login.
    LoginAgents,
    /// goKeys' own support folder: this session only.
    SupportFolder,
}

/// The plist's file name, the same in both places.
pub fn file_name() -> String {
    format!("{LABEL}.plist")
}

/// The plist path for `location`.
pub fn plist_in(location: Location, launch_agents: &Path, support: &Path) -> PathBuf {
    match location {
        Location::LoginAgents => launch_agents.join(file_name()),
        Location::SupportFolder => support.join(file_name()),
    }
}

/// goKeys' own support folder, where the off-state job lives.
///
/// The same folder as the config and the app tables (`config_file::state_dir`),
/// so there is one place for everything this app owns.
pub fn support_dir() -> PathBuf {
    crate::config_file::state_dir()
}

/// The daemon inside `app`, when `app` is an installed bundle.
pub fn daemon_in(app: &Path) -> Option<PathBuf> {
    let daemon = app.join(DAEMON_IN_BUNDLE);
    daemon.is_file().then_some(daemon)
}

/// The one directory an installed app lives in.
pub const INSTALL_ROOT: &str = "/Applications";

/// True when `path` is a launchable installation: an `.app` bundle directly
/// inside `root` (`/Applications` in real use), the one place a signature
/// survives a rebuild.
pub fn is_installed_app_in(path: &Path, root: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    path.extension().is_some_and(|extension| extension == "app") && parent == root
}

/// True when `path` is an `.app` bundle in [`INSTALL_ROOT`].
pub fn is_installed_app(path: &Path) -> bool {
    is_installed_app_in(path, Path::new(INSTALL_ROOT))
}

/// Write the job for `enabled` and tell launchd about it.
///
/// The setting decides *where* the plist lives, not whether crash recovery
/// exists (`docs/01-liveness.md` §6 rule 9: a crashed daemon must not stay dead
/// until the next login):
///
/// * on — `LaunchAgents`, so macOS also starts it at login;
/// * off — goKeys' own support folder, so macOS restarts it after a crash in
///   this session and never loads it at login.
///
/// A job already loaded with this label is left alone (`bootstrap` answers
/// "already loaded") and only kickstarted, because unloading it to move the
/// file would kill the daemon the person is typing through. The new location is
/// in place for the next start either way.
///
/// Returns what is on disk, or `None` when the setting cannot apply here (a
/// `target/` build), which the caller reports instead of pretending.
pub fn apply(
    enabled: bool,
    binary: &Path,
    launch_agents: &Path,
    support: &Path,
    install_root: &Path,
    run: Runner<'_>,
) -> Result<Option<Applied>, io::Error> {
    let app = binary.ancestors().find(|ancestor| {
        ancestor
            .extension()
            .is_some_and(|extension| extension == "app")
    });
    let Some(app) = app.filter(|app| is_installed_app_in(app, install_root)) else {
        // Not installed: say so by writing nothing. A login item for a
        // `target/` binary would be a grant that dies on the next build.
        return Ok(None);
    };
    let Some(daemon) = daemon_in(app) else {
        return Ok(None);
    };

    let location = if enabled {
        Location::LoginAgents
    } else {
        Location::SupportFolder
    };
    let path = plist_in(location, launch_agents, support);
    let other = plist_in(
        if enabled {
            Location::SupportFolder
        } else {
            Location::LoginAgents
        },
        launch_agents,
        support,
    );

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // `--launchd` is the copy's own identity: nobody is waiting for it, so it
    // never asks a question and, when the daemon lock is held, waits for it
    // instead of leaving (`#142` item 1).
    let text = plist(LABEL, &daemon, &["run", "--launchd"]);
    let temporary = path.with_extension("plist.tmp");
    fs::write(&temporary, text.as_bytes())?;
    fs::rename(&temporary, &path)?;
    // One job, one plist: the copy in the other place would be a second job with
    // the same label, and launchd would refuse whichever it saw second.
    match fs::remove_file(&other) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    // The files are the durable half, launchd is the running half: a failure is
    // reported by the caller as "not told", never dropped here.
    let launchd = register(&path, run).err();
    Ok(Some(Applied { location, launchd }))
}

/// What [`apply`] left behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// Where the plist is now.
    pub location: Location,
    /// Set when launchd refused the job or was unreachable: the plist is on
    /// disk, but nothing will restart the daemon until something bootstraps it.
    pub launchd: Option<LaunchdError>,
}

/// The per-user `~/Library/LaunchAgents`.
pub fn default_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/LaunchAgents"))
}

/// The app bundle this process runs from, when it is installed.
pub fn installed_app() -> Option<PathBuf> {
    let binary = std::env::current_exe().ok()?;
    binary
        .ancestors()
        .find(|ancestor| {
            ancestor
                .extension()
                .is_some_and(|extension| extension == "app")
        })
        .filter(|app| is_installed_app(app))
        .map(Path::to_path_buf)
}

/// A command runner: the launchd calls, with the OS boundary named.
///
/// The tests pass a recorder, so nothing here ever talks to the real launchd or
/// writes the real `~/Library/LaunchAgents`.
pub type Runner<'a> = &'a dyn Fn(&[&str]) -> std::io::Result<std::process::Output>;

/// A runner a struct can own (the daemon holds one, so a test can inject its
/// recorder instead of reaching the real launchd).
pub type OwnedRunner =
    std::sync::Arc<dyn Fn(&[&str]) -> std::io::Result<std::process::Output> + Send + Sync>;

/// Run one command for real.
pub fn system_runner(args: &[&str]) -> std::io::Result<std::process::Output> {
    let (program, rest) = args
        .split_first()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no program given"))?;
    std::process::Command::new(program).args(rest).output()
}

/// Why launchd could not start the daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchdError {
    /// The step that failed (`bootstrap`, `kickstart`, `enable`).
    pub step: &'static str,
    /// What launchctl said, for the log.
    pub message: String,
}

impl std::fmt::Display for LaunchdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "launchctl {} failed: {}", self.step, self.message)
    }
}

/// Start the daemon through launchd, so `KeepAlive` covers it.
///
/// The job's copy runs `run --launchd`, which marks it as nobody's start: when
/// the daemon lock is held it WAITS for it instead of stepping aside. That wait
/// is the recovery — the moment the running daemon stops (a crash, a takeover,
/// an update), the waiting copy takes the lock and typing continues, with
/// "khởi động cùng máy" on or off.
///
/// **This does not take over a daemon that is already running**, and it does not
/// cover that process either: it keeps running outside the job, and the job's
/// copy waits beside it. A deliberate stop (`Quit`, a takeover) boots the job
/// out first, so the waiting copy dies with it and nothing resurrects a daemon
/// the person just quit.
///
/// What it does:
///
/// 1. `launchctl bootstrap gui/<uid> <plist>` — registers the job and starts it;
/// 2. if it is already registered (`bootstrap` fails with "already bootstrapped",
///    exit 37), `launchctl kickstart gui/<uid>/<label>` — a restart, not a
///    second copy: launchd owns the one process and its `KeepAlive` policy.
///
/// With the daemon's own lock in place (`server::acquire_lock`), a job that is
/// somehow started twice still cannot produce two taps.
///
/// Returns `Ok(())` when launchd now has the job; the caller falls back to
/// spawning the binary only when this errors (a non-launchd session: ssh,
/// a sandbox without a gui domain).
pub fn start_through_launchd(run: Runner<'_>) -> Result<(), LaunchdError> {
    let Some(agents) = default_dir() else {
        return Err(LaunchdError {
            step: "default_dir",
            message: "HOME is not set, so ~/Library/LaunchAgents is unknown".to_owned(),
        });
    };
    start_from(&agents, &support_dir(), run)
}

/// [`start_through_launchd`] with both places named (tests use temp folders).
///
/// Either location counts: the setting only decides which one holds the plist,
/// and both describe the same job.
pub fn start_from(
    launch_agents: &Path,
    support: &Path,
    run: Runner<'_>,
) -> Result<(), LaunchdError> {
    // The login item first: when both exist the setting is on, and that copy is
    // the one macOS loads at login anyway.
    for location in [Location::LoginAgents, Location::SupportFolder] {
        let path = plist_in(location, launch_agents, support);
        if path.exists() {
            return register(&path, run);
        }
    }
    Err(LaunchdError {
        step: "bootstrap",
        message: "no job plist in LaunchAgents or the support folder".to_owned(),
    })
}

/// [`start_through_launchd`] against a named `LaunchAgents` directory.
pub fn start_in(agents: &Path, run: Runner<'_>) -> Result<(), LaunchdError> {
    let path = agents.join(file_name());
    if !path.exists() {
        return Err(LaunchdError {
            step: "bootstrap",
            message: format!("no agent at {}", path.display()),
        });
    }
    register(&path, run)
}

/// Load the job from `path` (or start it again when it is already loaded).
///
/// `bootstrap` registers and starts; a job with this label that is already
/// loaded refuses it ("service already loaded", exit 37), and that is the normal
/// case once the daemon is running, so it falls through to `kickstart` without
/// `-k`: nothing here may kill the daemon that is typing.
pub fn register(path: &Path, run: Runner<'_>) -> Result<(), LaunchdError> {
    let uid = unsafe { getuid() };
    let plist = path.to_string_lossy().into_owned();
    let domain = format!("gui/{uid}");
    let target = format!("gui/{uid}/{LABEL}");

    let bootstrapped = run(&["launchctl", "bootstrap", &domain, &plist]);
    if let Ok(output) = &bootstrapped {
        if output.status.success() {
            return Ok(());
        }
    }
    // Already registered, or a service that was disabled: ask it to run now.
    launchctl(run, "kickstart", &["launchctl", "kickstart", &target])
}

/// Run one `launchctl` command, with what it said when it refuses.
fn launchctl(run: Runner<'_>, step: &'static str, args: &[&str]) -> Result<(), LaunchdError> {
    match run(args) {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(LaunchdError {
            step,
            message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        }),
        Err(error) => Err(LaunchdError {
            step,
            message: error.to_string(),
        }),
    }
}

/// Restart the loaded job: kill this instance, start a fresh one.
///
/// `-k` is the whole point: unlike [`register`], which must never kill the
/// daemon that is typing, this restart is deliberate and the running instance is
/// the one being replaced. A new process is the only way to clear an answer
/// macOS caches per process (the Input Monitoring refusal), so the person's fix
/// takes effect without them quitting goKeys.
///
/// The job's copy is `run --launchd`, so the new instance waits for the daemon
/// lock instead of stepping aside, and launchd's `KeepAlive` keeps it covered
/// afterwards.
pub fn restart(run: Runner<'_>) -> Result<(), LaunchdError> {
    let uid = unsafe { getuid() };
    let target = format!("gui/{uid}/{LABEL}");
    launchctl(run, "kickstart", &["launchctl", "kickstart", "-k", &target])
}

/// Stop the loaded job, so nothing restarts the daemon after a *deliberate*
/// exit (`Quit`, a takeover, an uninstall).
///
/// A crash must NOT come through here: the waiting successor a job keeps
/// (`run` blocks on the daemon lock when launchd started it) is what turns a
/// crash into an instant restart. `Quit` and a takeover remove the job, so the
/// successor dies with it and the quit really quits.
pub fn bootout(run: Runner<'_>) -> Result<(), LaunchdError> {
    let uid = unsafe { getuid() };
    let target = format!("gui/{uid}/{LABEL}");
    launchctl(run, "bootout", &["launchctl", "bootout", &target])
}

/// Remove both plists, and the job with them: the uninstall step.
///
/// A plist left behind would have launchd start a binary that no longer exists,
/// and then restart it on every crash; either place alone would do that, so both
/// are removed and the job is booted out first (its process is the daemon).
pub fn remove_all(launch_agents: &Path, support: &Path, run: Runner<'_>) -> io::Result<()> {
    // Best effort: a job that was never loaded answers with an error nobody
    // needs, and the files below are the durable half.
    if let Err(error) = bootout(run) {
        crate::problems::log(error);
    }
    for path in [
        plist_in(Location::LoginAgents, launch_agents, support),
        plist_in(Location::SupportFolder, launch_agents, support),
    ] {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

extern "C" {
    fn getuid() -> u32;
}

/// The `launchctl` line that restarts the daemon job by hand.
pub fn kickstart_command() -> String {
    format!(
        "launchctl kickstart -k gui/{}/{}",
        unsafe { getuid() },
        LABEL
    )
}

/// Escape XML text.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::sync::{Arc, Mutex};

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gokeys-launchd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Build `…/Applications/goKeys.app/Contents/MacOS/gokeysd` under `root`.
    fn installed(root: &Path) -> PathBuf {
        let daemon = root
            .join("Applications")
            .join("goKeys.app")
            .join(DAEMON_IN_BUNDLE);
        fs::create_dir_all(daemon.parent().expect("parent")).expect("dir");
        fs::write(&daemon, b"#!/bin/sh\n").expect("binary");
        daemon
    }

    #[test]
    fn the_agent_restarts_after_a_crash_but_not_after_quit() {
        let text = plist(
            LABEL,
            Path::new("/Applications/goKeys.app/Contents/MacOS/gokeysd"),
            &["run", "--launchd"],
        );
        assert!(
            text.contains("<key>SuccessfulExit</key>\n    <false/>"),
            "{text}"
        );
        assert!(text.contains("<key>RunAtLoad</key>"), "{text}");
        assert!(text.contains("<key>ThrottleInterval</key>"), "{text}");
        const { assert!(!KEEP_ALIVE_SUCCESSFUL_EXIT) };
        // The plist must be valid XML with the daemon and its argument.
        assert!(text.contains("<string>/Applications/goKeys.app/Contents/MacOS/gokeysd</string>"));
        assert!(text.contains("<string>run</string>"));
        assert!(text.contains("<string>--launchd</string>"));
        assert!(text.ends_with("</plist>\n"));
    }

    /// What the recorder was asked to run, in order.
    #[derive(Default, Clone)]
    struct Commands(Arc<Mutex<Vec<Vec<String>>>>);

    impl Commands {
        fn runner(&self) -> impl Fn(&[&str]) -> std::io::Result<std::process::Output> + '_ {
            let seen = Arc::clone(&self.0);
            move |args: &[&str]| {
                seen.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(args.iter().map(|argument| (*argument).to_owned()).collect());
                Ok(std::process::Output {
                    status: std::process::ExitStatus::from_raw(0),
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }

        fn seen(&self) -> Vec<Vec<String>> {
            self.0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    #[test]
    fn a_restart_kills_this_instance_and_starts_the_job_again() {
        // The Input Monitoring recovery: a fresh process is the only way past
        // the answer macOS cached here, so the job must be told `-k`; without
        // it launchd would consider the old instance still running.
        let commands = Commands::default();
        restart(&commands.runner()).expect("restart");
        let uid = unsafe { getuid() };
        assert_eq!(
            commands.seen(),
            vec![vec![
                "launchctl".to_owned(),
                "kickstart".to_owned(),
                "-k".to_owned(),
                format!("gui/{uid}/{LABEL}"),
            ]]
        );
    }

    #[test]
    fn a_target_build_gets_no_login_item() {
        let root = temp_dir("target");
        let binary = root.join("target/release/gokeysd");
        fs::create_dir_all(binary.parent().expect("parent")).expect("dir");
        fs::write(&binary, b"x").expect("binary");
        let agents = root.join("LaunchAgents");
        let support = root.join("Support");
        let applications = root.join("Applications");
        let commands = Commands::default();

        let wrote = apply(
            true,
            &binary,
            &agents,
            &support,
            &applications,
            &commands.runner(),
        )
        .expect("no error");
        assert_eq!(wrote, None, "a target/ binary is not an installation");
        assert!(!agents.join(file_name()).exists());
        assert!(
            !support.join(file_name()).exists(),
            "a target/ build must not write the crash-recovery job either"
        );
        assert!(commands.seen().is_empty(), "launchd is not asked");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_setting_only_moves_the_job_between_the_two_places() {
        // Both states keep crash recovery; only "on" also starts at login.
        let root = temp_dir("toggle");
        let daemon = installed(&root);
        let agents = root.join("LaunchAgents");
        let support = root.join("Support");
        let applications = root.join("Applications");
        let commands = Commands::default();
        let run = commands.runner();

        let on = apply(true, &daemon, &agents, &support, &applications, &run)
            .expect("write")
            .expect("an installed app gets a job");
        assert_eq!(on.location, Location::LoginAgents);
        assert!(on.launchd.is_none(), "launchd was told: {on:?}");
        let login_plist = agents.join(file_name());
        assert!(
            login_plist.exists(),
            "start at login is the LaunchAgents copy"
        );
        assert!(!support.join(file_name()).exists(), "one job, one plist");
        let text = fs::read_to_string(&login_plist).expect("read back");
        assert!(text.contains(&escape(&daemon.to_string_lossy())));
        assert!(text.contains("<string>run</string>"));
        assert!(text.contains("<string>--launchd</string>"));
        assert!(
            text.contains("<key>SuccessfulExit</key>\n    <false/>"),
            "Quit (exit 0) stays quit: {text}"
        );

        let off = apply(false, &daemon, &agents, &support, &applications, &run)
            .expect("move")
            .expect("the setting off still gets a job");
        assert_eq!(off.location, Location::SupportFolder);
        let support_plist = support.join(file_name());
        assert!(
            support_plist.exists(),
            "the off state lives in goKeys' folder"
        );
        assert!(!login_plist.exists(), "and not in LaunchAgents");
        assert_eq!(
            fs::read_to_string(&support_plist).expect("read back"),
            text,
            "the same job, in either place"
        );

        // The move reaches launchd, and it never unloads the job: a bootout or
        // `kickstart -k` would kill the daemon the person is typing through.
        let seen = commands.seen();
        assert!(
            seen.iter()
                .any(|args| args.get(1) == Some(&"bootstrap".to_owned())
                    && args.last() == Some(&support_plist.to_string_lossy().into_owned())),
            "the off-state job is bootstrapped from the support folder: {seen:?}"
        );
        assert!(
            !seen
                .iter()
                .any(|args| args.get(1) == Some(&"bootout".to_owned())),
            "moving the job must not kill the running daemon: {seen:?}"
        );
        assert!(
            !seen.iter().any(|args| args.contains(&"-k".to_owned())),
            "nothing here may restart the daemon: {seen:?}"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn uninstalling_removes_the_job_from_both_places() {
        let root = temp_dir("uninstall");
        let daemon = installed(&root);
        let agents = root.join("LaunchAgents");
        let support = root.join("Support");
        let applications = root.join("Applications");
        let commands = Commands::default();
        let run = commands.runner();

        apply(true, &daemon, &agents, &support, &applications, &run).expect("on");
        // Both files present, as a half-finished move would leave them: neither
        // may survive the uninstall.
        fs::create_dir_all(&support).expect("dir");
        fs::write(support.join(file_name()), b"<plist/>").expect("second copy");

        remove_all(&agents, &support, &run).expect("remove both");

        assert!(!agents.join(file_name()).exists());
        assert!(!support.join(file_name()).exists());
        assert!(
            commands
                .seen()
                .iter()
                .any(|args| args.get(1) == Some(&"bootout".to_owned())),
            "the job is booted out with its plists: {:?}",
            commands.seen()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn start_from_uses_whichever_place_holds_the_job() {
        let root = temp_dir("start-from");
        let agents = root.join("LaunchAgents");
        let support = root.join("Support");
        fs::create_dir_all(&agents).expect("dir");
        fs::create_dir_all(&support).expect("dir");

        // The off state: only the support copy exists, and it is used.
        fs::write(support.join(file_name()), b"<plist/>").expect("plist");
        let commands = Commands::default();
        start_from(&agents, &support, &commands.runner()).expect("bootstrap");
        assert_eq!(
            commands.seen()[0].last().map(String::as_str),
            Some(
                support
                    .join(file_name())
                    .to_string_lossy()
                    .into_owned()
                    .as_str()
            ),
            "the support copy is the job that gets loaded"
        );

        // Both present: the login item wins, because that is the copy macOS
        // loads at login.
        fs::write(agents.join(file_name()), b"<plist/>").expect("plist");
        let commands = Commands::default();
        start_from(&agents, &support, &commands.runner()).expect("bootstrap");
        assert!(
            commands.seen()[0].last().map(String::as_str)
                == Some(
                    agents
                        .join(file_name())
                        .to_string_lossy()
                        .into_owned()
                        .as_str()
                ),
            "{:?}",
            commands.seen()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn the_bundle_path_is_recognised_and_a_loose_binary_is_not() {
        assert!(is_installed_app(Path::new("/Applications/goKeys.app")));
        assert!(!is_installed_app(Path::new("/tmp/goKeys.app")));
        assert!(!is_installed_app(Path::new("/Applications/goKeys")));
        assert!(!is_installed_app(Path::new("/Applications/NotAnApp")));
    }

    #[test]
    fn xml_special_characters_are_escaped() {
        let text = plist(
            "a&b",
            Path::new("/Applications/A&B.app/gokeysd"),
            &["run", "--launchd"],
        );
        assert!(text.contains("a&amp;b"));
        assert!(text.contains("A&amp;B.app"));
    }

    #[test]
    fn a_registered_job_is_kickstarted_not_bootstrapped_again() {
        // The runner records the command lines; nothing touches real launchd.
        use std::sync::Mutex;
        let seen: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());

        // A temp agent directory, so the "is it there" check passes without
        // touching the real ~/Library/LaunchAgents or racing other tests.
        let home = temp_dir("launchd");
        let agents = home.join("LaunchAgents");
        fs::create_dir_all(&agents).expect("dir");
        fs::write(agents.join(format!("{LABEL}.plist")), b"<plist/>").expect("plist");

        // bootstrap says "already bootstrapped" (exit 37); kickstart succeeds.
        let runner = |args: &[&str]| -> std::io::Result<std::process::Output> {
            seen.lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(args.iter().map(|a| (*a).to_owned()).collect());
            use std::os::unix::process::ExitStatusExt;
            let code = if args.get(1) == Some(&"bootstrap") {
                37
            } else {
                0
            };
            Ok(std::process::Output {
                status: std::process::ExitStatus::from_raw(code << 8),
                stdout: Vec::new(),
                stderr: b"already bootstrapped".to_vec(),
            })
        };
        let result = start_in(&agents, &runner);
        assert!(result.is_ok(), "{result:?}");
        let seen = seen.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert_eq!(seen.len(), 2, "bootstrap then kickstart: {seen:?}");
        assert_eq!(seen[0][1], "bootstrap");
        assert_eq!(seen[1][1], "kickstart");
        assert!(seen[1][2].contains(LABEL), "{seen:?}");
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn without_an_agent_launchd_is_not_asked_and_the_caller_falls_back() {
        let home = temp_dir("launchd-missing");
        let agents = home.join("LaunchAgents");
        fs::create_dir_all(&agents).expect("dir");
        let runner = |_args: &[&str]| -> std::io::Result<std::process::Output> {
            panic!("launchctl must not be called without an agent");
        };
        let result = start_in(&agents, &runner);
        let error = result.expect_err("no agent means no launchd start");
        assert_eq!(error.step, "bootstrap");
        assert!(error.message.contains("no agent at"), "{error}");
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn a_kickstart_that_fails_is_reported_with_launchctl_s_message() {
        let home = temp_dir("launchd-fail");
        let agents = home.join("LaunchAgents");
        fs::create_dir_all(&agents).expect("dir");
        fs::write(agents.join(format!("{LABEL}.plist")), b"<plist/>").expect("plist");

        let runner = |args: &[&str]| -> std::io::Result<std::process::Output> {
            use std::os::unix::process::ExitStatusExt;
            let (code, stderr): (i32, &[u8]) = if args.get(1) == Some(&"bootstrap") {
                (37, b"already bootstrapped")
            } else {
                (113, b"Could not find service")
            };
            Ok(std::process::Output {
                status: std::process::ExitStatus::from_raw(code << 8),
                stdout: Vec::new(),
                stderr: stderr.to_vec(),
            })
        };
        let result = start_in(&agents, &runner);
        let error = result.expect_err("kickstart failed");
        assert_eq!(error.step, "kickstart");
        assert!(error.message.contains("Could not find service"), "{error}");
        let _ = fs::remove_dir_all(home);
    }
}
