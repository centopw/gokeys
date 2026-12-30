//! The switch under a race: the coordinator's two red cases, kept.
//!
//! (a) ⌥Z in app A, then app B comes forward before the tick. The queued switch
//!     must not push A's mode into the engine that already serves B.
//! (b) Five toggles with polls interleaved, 300 times: the mode at the end must
//!     be the mode the presses decide, in the engine, the document, the file and
//!     the app's `apps.json` entry.

use std::sync::{Arc, Mutex};

use gokeys_core::{AppId, Code, Config, Edit, Key, Language, Modifiers, Platform};
use gokeys_daemon::apps::AppTable;
use gokeys_daemon::Daemon;
use gokeys_platform::testing::FakeTransport;
use gokeys_platform::{Injector, KeyProcessor};

/// Every edit lands: a refused post would change what is being measured.
struct Nul;

impl Injector for Nul {
    fn apply(&mut self, _edit: &Edit) -> bool {
        true
    }

    fn replay(&mut self, _key: Key) -> bool {
        true
    }
}

fn option_z() -> Key {
    Key::new(Code::Char('z')).with_mods(Modifiers {
        alt: true,
        ..Modifiers::NONE
    })
}

fn other_language(language: Language) -> Language {
    match language {
        Language::Vietnamese => Language::English,
        Language::English => Language::Vietnamese,
    }
}

/// A daemon with its own files, capture started, and its temp folder.
fn daemon(name: &str) -> (Daemon<FakeTransport>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("gk-toggle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let mut daemon = Daemon::with_injector(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
        Box::new(Nul),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone())
    .with_config_path(dir.join("config.json"));
    daemon.start().expect("capture starts");
    (daemon, dir)
}

/// Engine, document, file, status and the app's `apps.json` entry must agree.
fn assert_all_agree(
    daemon: &mut Daemon<FakeTransport>,
    dir: &std::path::Path,
    want: Language,
    app: &AppId,
) {
    assert_eq!(
        daemon.with_engine(|engine| engine.config().language),
        want,
        "the engine"
    );
    assert_eq!(daemon.config().language, want, "the document");
    assert_eq!(daemon.status().language, want, "the status and icon");
    let text = std::fs::read_to_string(dir.join("config.json")).expect("config.json");
    let stored: Config = serde_json::from_str(&text).expect("decodes");
    assert_eq!(stored.language, want, "the saved settings");
    let apps = gokeys_daemon::config_file::read_json::<AppTable>(&dir.join("apps.json"))
        .expect("apps.json");
    if let Some(entry) = apps.get(app) {
        assert_eq!(entry.language, Some(want), "the app's remembered mode");
    }
}

#[test]
fn toggle_then_leave_app_before_the_tick() {
    // The realistic one: the person toggles in Slack and clicks into Mail before
    // 100 ms pass. The queued switch names the mode, not the app, so draining it
    // after Mail's restore put Slack's mode into the engine serving Mail.
    let (mut daemon, dir) = daemon("leave");
    let handle = daemon.processor_handle();
    let (a, b) = (AppId::new("com.example.a"), AppId::new("com.example.b"));

    // Both apps are known, both remembered Vietnamese.
    for app in [&a, &b] {
        gokeys_daemon::lock_processor(&handle).note_app(app);
        daemon.poll();
    }
    // In A: toggle to English, then B comes forward, all before the tick.
    gokeys_daemon::lock_processor(&handle).note_app(&a);
    daemon.poll();
    assert_eq!(
        gokeys_daemon::lock_processor(&handle).process(option_z()),
        gokeys_platform::Disposition::Consumed
    );
    gokeys_daemon::lock_processor(&handle).note_app(&b);

    daemon.poll();
    assert_eq!(
        gokeys_daemon::lock_processor(&handle)
            .engine()
            .config()
            .language,
        Language::Vietnamese,
        "B asked for Vietnamese; the queued A switch must not overwrite it"
    );
    for _ in 0..2 {
        daemon.poll();
    }
    assert_all_agree(&mut daemon, &dir, Language::Vietnamese, &b);
    // The switch happened in A, and A's entry is the one that changed.
    let apps = gokeys_daemon::config_file::read_json::<AppTable>(&dir.join("apps.json"))
        .expect("apps.json");
    assert_eq!(
        apps.get(&a).and_then(|entry| entry.language),
        Some(Language::English),
        "the toggle is remembered for the app it was made in"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn burst_with_a_slow_save() {
    // Five presses with a slow save interleaved: the end must be the mode the
    // presses decide, whichever save lands between them.
    let (mut daemon, dir) = daemon("burst");
    let handle = daemon.processor_handle();
    let app = AppId::new("com.example.a");
    gokeys_daemon::lock_processor(&handle).note_app(&app);
    daemon.poll();
    let daemon = Arc::new(Mutex::new(daemon));

    let mut wrong = 0;
    for round in 0..300u64 {
        let start = gokeys_daemon::lock_processor(&handle)
            .engine()
            .config()
            .language;
        let saver = {
            let daemon = Arc::clone(&daemon);
            std::thread::spawn(move || {
                for _ in 0..6 {
                    daemon.lock().expect("unpoisoned").poll();
                    std::thread::sleep(std::time::Duration::from_micros(300));
                }
            })
        };
        for press in 0..5u64 {
            assert_eq!(
                gokeys_daemon::lock_processor(&handle).process(option_z()),
                gokeys_platform::Disposition::Consumed
            );
            std::thread::sleep(std::time::Duration::from_micros(
                200 + (round * 37 + press * 91) % 700,
            ));
        }
        saver.join().expect("saver");
        let mut daemon = daemon.lock().expect("unpoisoned");
        daemon.poll();
        let end = gokeys_daemon::lock_processor(&handle)
            .engine()
            .config()
            .language;
        let want = if 5 % 2 == 0 {
            start
        } else {
            other_language(start)
        };
        if end != want || daemon.config().language != want {
            wrong += 1;
        }
    }
    assert_eq!(
        wrong, 0,
        "5 presses must end on the opposite mode, every time"
    );

    let mut daemon = daemon.lock().expect("unpoisoned");
    let want = daemon.config().language;
    assert_all_agree(&mut daemon, &dir, want, &app);
    drop(daemon);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_hot_path_record_survives_the_next_push_of_the_table() {
    // `push_apps` hands the daemon's table to the processor. The processor
    // records a first-sight app itself, on the hot path; if that entry is not
    // folded in first, the push overwrites it and the app is recorded again on
    // every visit — and a window write to another row would erase it.
    let (mut daemon, dir) = daemon("push");
    let handle = daemon.processor_handle();
    let first = AppId::new("com.example.first");
    let second = AppId::new("com.example.second");

    // The processor records `first` at first sight and tells the daemon.
    gokeys_daemon::lock_processor(&handle).note_app(&first);
    daemon.poll();
    // A window write to a different row: it pushes the table back.
    daemon
        .set_app(
            &second,
            gokeys_daemon::apps::AppEntry::recording(
                Language::English,
                gokeys_core::Encoding::Unicode,
            ),
        )
        .expect("sets one app");
    // The hot-path record is still there, and both rows are on disk.
    let apps = gokeys_daemon::config_file::read_json::<AppTable>(&dir.join("apps.json"))
        .expect("apps.json");
    assert!(
        apps.get(&first).is_some(),
        "the app recorded on the hot path is still remembered: {apps:?}"
    );
    assert!(apps.get(&second).is_some(), "and the window's row is there");
    assert!(
        gokeys_daemon::lock_processor(&handle)
            .apps()
            .get(&first)
            .is_some(),
        "the processor still holds it too, so the next visit is not a first sight"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
