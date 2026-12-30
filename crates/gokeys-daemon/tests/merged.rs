//! Writes that merge, and the mode they must not disturb.
//!
//! Two rules, from `verifier #326`:
//!
//! * a write pushes every setting it carries to the engine (the p1 must-fix: a
//!   method edited on disk reached the document and never the engine);
//! * a write keeps the engine's language, because a press can land during the
//!   save and the write would otherwise undo it (item 3: a lost switch).

use std::path::{Path, PathBuf};

use gokeys_core::{
    AppId, Code, Config, Edit, Encoding, Key, Language, Method, Modifiers, Platform,
};
use gokeys_daemon::hotkey::{BEEP, NONE};
use gokeys_daemon::ipc::{Request, Response};
use gokeys_daemon::{lock_processor, Daemon};
use gokeys_platform::testing::FakeTransport;
use gokeys_platform::{Disposition, Injector, KeyProcessor};

/// Every edit lands; a refused post would change what is measured.
struct Recording;

impl Injector for Recording {
    fn apply(&mut self, _edit: &Edit) -> bool {
        true
    }

    fn replay(&mut self, _key: Key) -> bool {
        true
    }
}

fn chord() -> Key {
    Key::new(Code::Char('z')).with_mods(Modifiers {
        alt: true,
        ..Modifiers::NONE
    })
}

fn daemon(name: &str) -> (Daemon<FakeTransport>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("gokeys-merged-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let mut daemon = Daemon::with_injector(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
        Box::new(Recording),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone())
    .with_config_path(dir.join("config.json"));
    daemon.start().expect("capture starts");
    (daemon, dir)
}

fn press(daemon: &Daemon<FakeTransport>) -> Language {
    assert_eq!(
        lock_processor(&daemon.processor_handle()).process(chord()),
        Disposition::Consumed,
        "the chord is the tap's"
    );
    lock_processor(&daemon.processor_handle())
        .engine()
        .config()
        .language
}

/// Another writer changed the file behind the daemon's back.
fn on_disk(dir: &Path, change: impl FnOnce(&mut Config)) {
    let path = dir.join("config.json");
    let mut config = gokeys_daemon::config_file::load(&path).expect("a written config");
    change(&mut config);
    gokeys_daemon::config_file::save(&path, &config).expect("saved");
}

#[test]
fn merged_settings_reach_the_engine() {
    // The must-fix: a hand edit (or a window finishing the old app's move) sets
    // the method to VNI; the next toggle merges that into the document, and the
    // ENGINE must use VNI too. It used Telex until another setting was saved.
    let (mut daemon, dir) = daemon("p1");
    press(&daemon);
    daemon.poll();
    on_disk(&dir, |config| config.method = Method::Vni);
    press(&daemon);
    daemon.poll();

    assert_eq!(
        daemon.config().method,
        Method::Vni,
        "the document took the merged method"
    );
    assert_eq!(
        daemon.with_engine(|engine| engine.config().method),
        Method::Vni,
        "and the engine types with it, not with the Telex it had"
    );
    assert_eq!(
        daemon.with_engine(|engine| engine.config().language),
        daemon.config().language,
        "the mode is still the engine's"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_document_and_the_engine_agree_on_the_mode_after_a_merge() {
    // Two presses drained together, with the file changed underneath: the
    // document's mode is the engine's, never the file's stale copy.
    let (mut daemon, dir) = daemon("p2");
    press(&daemon);
    daemon.poll();
    press(&daemon);
    daemon.poll();
    on_disk(&dir, |config| config.language = Language::English);
    press(&daemon);
    press(&daemon);
    daemon.poll();
    daemon.poll();
    assert_eq!(
        daemon.config().language,
        daemon.with_engine(|engine| engine.config().language),
        "one mode, stated once"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_press_during_a_settings_save_survives() {
    // Item 3: `SetMethod` copies the language before it writes the file and
    // pushed it after, so a chord that fired during the write was undone. The
    // rule that fixes it is the same one: a save keeps the engine's language.
    let (mut daemon, dir) = daemon("p7");
    let handle = daemon.processor_handle();
    let worker = std::thread::spawn(move || {
        let mut lost = 0;
        for _ in 0..200 {
            let want = {
                let mut processor = lock_processor(&handle);
                processor.process(chord());
                processor.engine().config().language
            };
            std::thread::sleep(std::time::Duration::from_millis(1));
            if lock_processor(&handle).engine().config().language != want {
                lost += 1;
            }
        }
        lost
    });
    let mut round = 0;
    while !worker.is_finished() {
        let method = if round % 2 == 0 {
            Method::Vni
        } else {
            Method::Telex
        };
        round += 1;
        daemon.handle(Request::SetMethod(method));
    }
    let lost = worker.join().expect("the worker");
    println!("presses undone by a save in progress: {lost} of 200");
    assert_eq!(lost, 0, "a save must never undo a switch made during it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clearing_the_chord_keeps_the_sound_choice() {
    // Item 1: with no chord set, the sound bit is the only thing the value can
    // say. `sanitize` used to drop it with the chord, so the box would not stick.
    let (mut daemon, _dir) = daemon("p4");
    let mut config = daemon.config().clone();
    config.switch_key_status = NONE | BEEP;
    let Response::Config(stored) = daemon.handle(Request::SetConfig(config)) else {
        panic!("the save succeeds");
    };
    assert_ne!(
        stored.switch_key_status & BEEP,
        0,
        "the sound is still asked for with the chord cleared: 0x{:X}",
        stored.switch_key_status
    );
}

#[test]
fn undrained_bursts_end_on_the_mode_the_presses_decide() {
    // Item 5: my own burst test polled after every press, so two presses were
    // never queued at once. One to nine presses with a single drain: the engine,
    // the document and the file must agree with the parity of the presses.
    for presses in 1..=9u32 {
        let (mut daemon, dir) = daemon(&format!("p5-{presses}"));
        for _ in 0..presses {
            press(&daemon);
        }
        daemon.poll();
        let want = if presses % 2 == 1 {
            Language::English
        } else {
            Language::Vietnamese
        };
        assert_eq!(
            daemon.config().language,
            want,
            "{presses} presses: the document"
        );
        assert_eq!(
            daemon.with_engine(|engine| engine.config().language),
            want,
            "{presses} presses: the engine"
        );
        let text = std::fs::read_to_string(dir.join("config.json")).expect("config.json");
        let stored: Config = serde_json::from_str(&text).expect("decodes");
        assert_eq!(stored.language, want, "{presses} presses: the file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_save_that_really_changes_the_mode_still_changes_it() {
    // The other half of the rule: the menu, the window and the CLI ask for the
    // other mode with `SetLanguage`, and that write is an instruction, not a
    // copy. Otherwise the "keep the engine's language" rule would freeze the
    // mode against every surface but the chord.
    let (mut daemon, dir) = daemon("explicit");
    assert_eq!(
        daemon.handle(Request::SetLanguage(Language::English)),
        Response::Config(daemon.config().clone())
    );
    assert_eq!(
        daemon.with_engine(|engine| engine.config().language),
        Language::English,
        "the engine followed the explicit change"
    );
    // And the charset is an instruction too, with no language travelling.
    assert!(matches!(
        daemon.handle(Request::SetEncoding(Encoding::Tcvn3)),
        Response::Config(_)
    ));
    assert_eq!(
        daemon.with_engine(|engine| engine.config().encoding),
        Encoding::Tcvn3,
        "a save with no mode change still reaches the engine"
    );
    // A whole-config write from the window: the method arrives, the mode stays.
    let mut config = daemon.config().clone();
    config.method = Method::SimpleTelex1;
    config.language = Language::English;
    assert!(matches!(
        daemon.handle(Request::SetConfig(config)),
        Response::Config(_)
    ));
    assert_eq!(
        daemon.with_engine(|engine| engine.config().method),
        Method::SimpleTelex1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two apps with different charsets, and per-app memory on.
fn apps_with_encodings(name: &str) -> (Daemon<FakeTransport>, PathBuf, AppId, AppId) {
    let dir = std::env::temp_dir().join(format!("gokeys-enc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let mut config = Config::legacy_defaults(Platform::MacOs);
    config.use_smart_switch_key = true;
    config.remember_encoding = true;
    let mut daemon = Daemon::with_injector(FakeTransport::new(), config, Box::new(Recording))
        .with_launch_agents(None)
        .with_host_dir(dir.clone())
        .with_config_path(dir.join("config.json"));
    daemon.start().expect("capture starts");
    let (a, b) = (AppId::new("com.enc.a"), AppId::new("com.enc.b"));
    let entry = |encoding| gokeys_daemon::apps::AppEntry {
        language: Some(Language::Vietnamese),
        encoding: Some(encoding),
        excluded: false,
    };
    daemon.set_app(&a, entry(Encoding::Unicode)).expect("a");
    daemon.set_app(&b, entry(Encoding::Tcvn3)).expect("b");
    note(&daemon, &a);
    daemon.poll();
    (daemon, dir, a, b)
}

fn note(daemon: &Daemon<FakeTransport>, app: &AppId) {
    lock_processor(&daemon.processor_handle()).note_app(app);
}

#[test]
fn a_toggle_does_not_give_the_next_app_the_previous_charset() {
    // Verifier #342 q1: A is Unicode, B is TCVN3; press the toggle in A and let
    // B come forward before the queue drains. The write carried A's charset and
    // pushed it into the engine serving B: B typed Unicode while the menu showed
    // TCVN3. The charset now follows the same rule as the mode.
    let (mut daemon, dir, _a, b) = apps_with_encodings("q1");
    assert_eq!(
        daemon.with_engine(|engine| engine.config().encoding),
        Encoding::Unicode,
        "A types Unicode"
    );
    press(&daemon);
    note(&daemon, &b);
    let before_drain = daemon.with_engine(|engine| engine.config().encoding);
    daemon.poll();
    daemon.poll();
    let after_drain = daemon.with_engine(|engine| engine.config().encoding);
    assert_eq!(
        after_drain,
        Encoding::Tcvn3,
        "B keeps its charset across A's queued write (was {before_drain:?} before the drain)"
    );
    assert_eq!(
        daemon.config().encoding,
        Encoding::Tcvn3,
        "and the document says what the engine does"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_app_switch_during_a_save_keeps_the_charset() {
    // Verifier #342 q2: `SetMethod` copies the config before it writes the file;
    // an app switch inside that window used to be undone by the push, in 87 of
    // 200 rounds. The charset rule closes it.
    let (mut daemon, dir, a, b) = apps_with_encodings("q2");
    let mut lost = 0;
    for round in 0..200u64 {
        note(&daemon, &a);
        daemon.poll();
        let handle = daemon.processor_handle();
        let other = b.clone();
        let switcher = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_micros(round * 3));
            lock_processor(&handle).note_app(&other);
        });
        daemon.handle(Request::SetMethod(if round % 2 == 0 {
            Method::Vni
        } else {
            Method::Telex
        }));
        switcher.join().expect("switcher");
        daemon.poll();
        if daemon.with_engine(|engine| engine.config().encoding) != Encoding::Tcvn3 {
            lost += 1;
        }
    }
    assert_eq!(lost, 0, "an app switch during a save keeps its charset");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_charset_change_on_disk_still_reaches_the_engine() {
    // The other half of the rule: a merge that brings a charset from disk is a
    // decision the daemon had not read, and it must reach the engine, or the
    // "keep the engine's charset" rule would freeze it against every writer.
    let (mut daemon, dir) = daemon("disk-encoding");
    press(&daemon);
    daemon.poll();
    on_disk(&dir, |config| config.encoding = Encoding::Tcvn3);
    press(&daemon);
    daemon.poll();
    assert_eq!(
        daemon.with_engine(|engine| engine.config().encoding),
        Encoding::Tcvn3,
        "the charset another writer chose reaches the engine"
    );
    assert_eq!(daemon.config().encoding, Encoding::Tcvn3);
    let _ = std::fs::remove_dir_all(&dir);
}
