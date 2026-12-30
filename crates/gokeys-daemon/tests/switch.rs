//! The V/E switch as the person experiences it: the mode the icon shows, the
//! document and the file all follow one press, however fast the presses come.

use std::path::PathBuf;

use gokeys_core::{Code, Config, Edit, Key, Language, Modifiers, Platform};
use gokeys_daemon::hotkey::{BEEP, NONE};
use gokeys_daemon::ipc::{Request, Response};
use gokeys_daemon::processor::Processor;
use gokeys_daemon::Daemon;
use gokeys_platform::testing::FakeTransport;
use gokeys_platform::{Injector, KeyProcessor};

/// An injector that records edits instead of posting them: a refused post is a
/// key that never lands, and the switch tests must not depend on that.
#[derive(Clone, Copy)]
struct Recording;

impl Injector for Recording {
    fn apply(&mut self, _edit: &Edit) -> bool {
        true
    }

    fn replay(&mut self, _key: Key) -> bool {
        true
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gokeys-switch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

fn option_z() -> Key {
    Key::new(Code::Char('z')).with_mods(Modifiers {
        alt: true,
        ..Modifiers::NONE
    })
}

/// A daemon with real files and a recording injector, capture started.
fn daemon(name: &str) -> (Daemon<FakeTransport>, PathBuf) {
    let dir = temp_dir(name);
    let config = Config::legacy_defaults(Platform::MacOs);
    let mut daemon = Daemon::with_injector(FakeTransport::new(), config, Box::new(Recording))
        .with_launch_agents(None)
        .with_host_dir(dir.clone())
        .with_config_path(dir.join("config.json"));
    daemon.start().expect("capture starts");
    (daemon, dir)
}

/// The language the file on disk says.
fn file_language(dir: &std::path::Path) -> Language {
    let text = std::fs::read_to_string(dir.join("config.json")).expect("config.json");
    serde_json::from_str::<Config>(&text)
        .expect("decodes")
        .language
}

/// One key through the installed processor, as the tap delivers it.
fn press_key(daemon: &mut Daemon<FakeTransport>, key: Key) -> Option<gokeys_platform::Disposition> {
    daemon.transport_mut().press(key)
}

/// One press of the toggle chord through the transport, as the tap does it.
fn press(daemon: &mut Daemon<FakeTransport>) -> Language {
    daemon
        .transport_mut()
        .press(option_z())
        .expect("processor installed");
    daemon.poll();
    daemon.config().language
}

#[test]
fn a_burst_of_presses_always_ends_in_the_mode_the_count_says() {
    // `#?` the lost switch: each press was queued with the mode it produced, so
    // a press that landed before the queue drained was overwritten by the older
    // value and the next press started from the wrong side. Drain the queue at
    // every position and the mode is still the one an odd number of presses
    // decides — in the engine, the document and the file.
    for presses in [3usize, 4, 7] {
        for drain_at in 0..=presses {
            let name = format!("burst-{presses}-{drain_at}");
            let (mut daemon, dir) = daemon(&name);
            let mut expected = Language::Vietnamese;
            for index in 0..presses {
                if index == drain_at {
                    daemon.poll();
                }
                expected = match expected {
                    Language::Vietnamese => Language::English,
                    Language::English => Language::Vietnamese,
                };
                let now = press(&mut daemon);
                assert_eq!(
                    now, expected,
                    "{presses} presses, drained at {drain_at}: press {index} landed on {now:?}"
                );
            }
            // The daemon's own poll, then the three places the mode lives.
            daemon.poll();
            assert_eq!(
                daemon.config().language,
                expected,
                "{presses} presses, drained at {drain_at}: the document"
            );
            assert_eq!(
                daemon.with_engine(|engine| engine.config().language),
                expected,
                "{presses} presses, drained at {drain_at}: the engine"
            );
            assert_eq!(
                daemon.status().language,
                expected,
                "{presses} presses, drained at {drain_at}: the status"
            );
            assert_eq!(
                file_language(&dir),
                expected,
                "{presses} presses, drained at {drain_at}: the file"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[test]
fn an_unsafe_chord_is_stored_as_nothing_instead_of_refused() {
    // A window that records ⇧T (0x811) or a bare T (0x11) must be able to save:
    // the value can never fire, so it is stored as the legacy "no chord" and the
    // hotkey, the menu label and the file all agree that nothing is set.
    let (mut daemon, dir) = daemon("unsafe");
    for unsafe_value in [0x811u32, 0x11] {
        let mut config = daemon.config().clone();
        config.switch_key_status = unsafe_value;
        let response = daemon.handle(Request::SetConfig(config));
        match response {
            Response::Config(config) => {
                assert_eq!(
                    config.switch_key_status, NONE,
                    "0x{unsafe_value:X} is stored as no chord"
                );
            }
            other => panic!("the save must succeed, got {other:?}"),
        }
        assert_eq!(
            file_language(&dir),
            daemon.config().language,
            "and the file still reads"
        );
        let text = std::fs::read_to_string(dir.join("config.json")).expect("config.json");
        let stored: Config = serde_json::from_str(&text).expect("decodes");
        assert_eq!(stored.switch_key_status, NONE);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_recorder_holds_both_chords_off_and_the_hold_ends_by_itself() {
    // While the window records a shortcut it swallows ⌥Z, so the window never
    // sees it: the hold passes every key through. A window that dies while
    // holding must not leave the toggle dead, so the hold expires.
    let (mut daemon, dir) = daemon("hold");
    assert_eq!(daemon.handle(Request::HoldHotkeys(true)), Response::Ok);
    assert_eq!(
        press_key(&mut daemon, option_z()),
        Some(gokeys_platform::Disposition::PassThrough),
        "the recorder's key is not our chord"
    );
    daemon.poll();
    assert_eq!(
        daemon.config().language,
        Language::Vietnamese,
        "and nothing switched"
    );

    // A hold with no end from the window: the processor's own clock ends it.
    gokeys_daemon::lock_processor(&daemon.processor_handle())
        .hold_hotkeys_for(true, std::time::Duration::ZERO);
    assert_eq!(
        press_key(&mut daemon, option_z()),
        Some(gokeys_platform::Disposition::Consumed),
        "an expired hold no longer hides the chord"
    );
    daemon.poll();
    assert_eq!(daemon.config().language, Language::English);

    // And an explicit release ends a live hold at once.
    assert_eq!(daemon.handle(Request::HoldHotkeys(true)), Response::Ok);
    assert_eq!(
        press_key(&mut daemon, option_z()),
        Some(gokeys_platform::Disposition::PassThrough)
    );
    assert_eq!(daemon.handle(Request::HoldHotkeys(false)), Response::Ok);
    assert_eq!(
        press_key(&mut daemon, option_z()),
        Some(gokeys_platform::Disposition::Consumed)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_new_install_starts_with_the_switch_sound_on() {
    // The bit plays a short system sound instead of the alert beep; a fresh
    // config has it on so a switch is audible, and an existing file keeps its
    // own value.
    let dir = temp_dir("sound");
    let path = dir.join("config.json");
    let fresh = gokeys_daemon::config_file::load_or_default(&path).expect("first run");
    assert_ne!(
        fresh.switch_key_status & BEEP,
        0,
        "a new install hears the switch"
    );
    let mut old = Config::legacy_defaults(Platform::MacOs);
    old.switch_key_status &= !BEEP;
    gokeys_daemon::config_file::save(&path, &old).expect("write");
    let kept = gokeys_daemon::config_file::load_or_default(&path).expect("existing");
    assert_eq!(
        kept.switch_key_status & BEEP,
        0,
        "an existing file keeps its value"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_status_counts_a_seen_press() {
    // "did my press arrive at all" is the first question when a switch looks
    // missed, and it is answerable from the status alone.
    let (mut daemon, dir) = daemon("counted");
    let before = daemon.status().counters.language_switches;
    press(&mut daemon);
    press(&mut daemon);
    assert_eq!(
        daemon.status().counters.language_switches,
        before + 2,
        "two presses are two switches"
    );
    assert!(
        gokeys_daemon::diagnostics(&daemon.status()).contains("chuyển V/E"),
        "`gokeysd status` names the count"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_press_reaches_the_icon_well_under_fifty_milliseconds() {
    // "The chord fired" to "the run loop knows the mode moved", which is the
    // moment the icon is redrawn. The old loop slept a whole 100 ms TICK and the
    // icon waited for a 1 Hz timer on top; now the loop parks outside the lock
    // and `Processor::queue` unparks it.
    //
    // The measurement must not itself take the daemon lock in the hot window:
    // the loop holds it while it writes `config.json`, and under a loaded
    // machine a polling reader then queues behind that write and reports the
    // write's time, not the wake's (that is the 17.35 s in `verifier #324`: the
    // loop, not the icon). So the loop publishes the moment on its own atomics
    // and the measurement only reads them.
    let (daemon, dir) = daemon("latency");
    let handle = daemon.processor_handle();
    let daemon = std::sync::Arc::new(std::sync::Mutex::new(daemon));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // The last mode the loop has drained, and when it saw it.
    let seen_mode = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen_at = std::sync::Arc::new(std::sync::Mutex::new(None::<std::time::Instant>));

    let loop_daemon = std::sync::Arc::clone(&daemon);
    let run = std::sync::Arc::clone(&stop);
    let mode_atom = std::sync::Arc::clone(&seen_mode);
    let when = std::sync::Arc::clone(&seen_at);
    let tick = std::time::Duration::from_millis(100);
    let when_reader = std::sync::Arc::clone(&seen_at);
    let worker = std::thread::spawn(move || {
        gokeys_daemon::lock_daemon(&loop_daemon).wake_here();
        while !run.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::park_timeout(tick);
            let mut guard = gokeys_daemon::lock_daemon(&loop_daemon);
            let english = guard.poll_language_changed();
            if english {
                mode_atom.store(
                    guard.config().language == gokeys_core::Language::English,
                    std::sync::atomic::Ordering::SeqCst,
                );
                *when.lock().unwrap() = Some(std::time::Instant::now());
            }
        }
    });

    // Let the loop park, so this measures the wake, not a lucky poll.
    std::thread::sleep(std::time::Duration::from_millis(30));
    let mut samples = Vec::new();
    for round in 0..9 {
        let want = round % 2 == 0;
        let started = std::time::Instant::now();
        let disposition = gokeys_daemon::lock_processor(&handle).process(option_z());
        assert_eq!(
            disposition,
            gokeys_platform::Disposition::Consumed,
            "the chord is the tap's"
        );
        while seen_mode.load(std::sync::atomic::Ordering::SeqCst) != want
            && started.elapsed() < std::time::Duration::from_millis(500)
        {
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
        let at = *when_reader.lock().unwrap();
        samples.push(
            at.expect("the loop draining a change stamps it")
                .saturating_duration_since(started),
        );
        // Wait for the loop to have drained the switch before the next round.
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    samples.sort_unstable();
    let median = samples[samples.len() / 2];
    let worst = *samples.last().expect("samples");
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    {
        let daemon = daemon.lock().unwrap();
        gokeys_daemon::lock_processor(&daemon.processor_handle())
            .wake_run_loop(std::sync::Arc::new(std::thread::current()));
    }
    let _ = worker.join();

    println!("key to icon: median {median:?}, worst {worst:?}");
    // The wake, measured from the loop's own stamp: no lock the measurement
    // contends for, so a busy machine cannot inflate it into the write's time.
    assert!(
        median < std::time::Duration::from_millis(50),
        "a press must reach the icon under 50 ms, median {median:?} (worst {worst:?})"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_queued_switch_does_not_undo_a_newer_mode() {
    // The lost switch: a press queues its switch, then something newer moves
    // the mode before the queue is drained — here a per-app restore on the same
    // tap thread. Draining the queued value used to push the OLDER mode back
    // into the engine, so the next press started from the wrong side. The queue
    // now mirrors whatever the engine holds when it is drained.
    let dir = temp_dir("late");
    let app = gokeys_core::AppId::new("com.example.vietnamese");
    let mut apps = gokeys_daemon::apps::AppTable::new();
    apps.set(
        &app,
        gokeys_daemon::apps::AppEntry::recording(
            Language::Vietnamese,
            gokeys_core::Encoding::Unicode,
        ),
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&apps).expect("serializes"),
    )
    .expect("apps.json");

    let config = Config::legacy_defaults(Platform::MacOs);
    let mut daemon = Daemon::with_injector(FakeTransport::new(), config, Box::new(Recording))
        .with_launch_agents(None)
        .with_host_dir(dir.clone())
        .with_config_path(dir.join("config.json"));
    daemon.start().expect("capture starts");

    // The toggle makes English and queues the switch.
    assert_eq!(
        daemon.transport_mut().press(option_z()),
        Some(gokeys_platform::Disposition::Consumed)
    );
    // The app switch restores Vietnamese on the tap thread, before the queue is
    // drained — the newer decision.
    gokeys_daemon::lock_processor(&daemon.processor_handle()).note_app(&app);
    daemon.poll();
    daemon.poll();

    assert_eq!(
        daemon.with_engine(|engine| engine.config().language),
        Language::Vietnamese,
        "the engine keeps the newer mode"
    );
    assert_eq!(
        daemon.config().language,
        Language::Vietnamese,
        "the document"
    );
    assert_eq!(file_language(&dir), Language::Vietnamese, "the file");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_chord_switches_exactly_once_with_caps_or_after_an_app_switch() {
    // Through the real processor, with the events built by hand: a modifier
    // press is `modifiers_changed`, a key is `process`. The tap delivers key
    // PRESSES only (the mask's key-up branch never calls the processor, and its
    // own test proves that), so the orders that differ only in when the key
    // goes up are one sequence here.
    //
    // CapsLock types `Z`; the chord is still ⌥Z. And the first key after an app
    // switch belongs to the new app, where the chord must still fire.
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };

    for caps in [false, true] {
        let config = Config::legacy_defaults(Platform::MacOs);
        let (injector, _edits) = (Recording, ());
        let mut processor = Processor::new(config, Box::new(injector));
        processor.modifiers_changed(Modifiers::NONE, alt);
        let mut key = option_z();
        key.caps = caps;
        assert_eq!(
            processor.process(key),
            gokeys_platform::Disposition::Consumed,
            "caps={caps}: the chord is the tap's"
        );
        assert_eq!(
            processor.engine().config().language,
            Language::English,
            "caps={caps}: and it switched exactly once"
        );
    }

    let config = Config::legacy_defaults(Platform::MacOs);
    let mut processor = Processor::new(config, Box::new(Recording));
    processor.note_app(&gokeys_core::AppId::new("com.example.next"));
    processor.modifiers_changed(Modifiers::NONE, alt);
    assert_eq!(
        processor.process(option_z()),
        gokeys_platform::Disposition::Consumed,
        "the chord fires on the first key after an app switch"
    );
    assert_eq!(processor.engine().config().language, Language::English);
}

#[test]
fn an_idle_poll_is_cheap_enough_to_keep_the_cpu_at_zero_percent() {
    // The run loop wakes ten times a second even with nobody typing, so the work
    // in one `poll` is the whole idle cost. It was measured, not assumed: the
    // loop parks for `TICK` and does this much work ten times a second, which is
    // the number reported with the round.
    let (mut daemon, dir) = daemon("idle");
    // Warm up once: the first poll builds the status it compares against.
    daemon.poll();
    let rounds = 2_000;
    let started = std::time::Instant::now();
    for _ in 0..rounds {
        daemon.poll();
    }
    let per_poll = started.elapsed() / rounds;
    // 10 polls a second: a poll of 20 µs is 0.02 % of one core.
    println!(
        "idle poll: {per_poll:?} each, ~{:.4}% of a core",
        per_poll.as_secs_f64() * 10.0 * 100.0
    );
    assert!(
        per_poll < std::time::Duration::from_micros(200),
        "one idle poll costs {per_poll:?}; ten a second must stay far under a percent"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_daemon_starting_fresh_turns_the_switch_sound_on() {
    // `new_install` must be on the path the daemon really takes, not only in
    // the helper: a fresh state directory through the loader the daemon uses.
    let dir = temp_dir("fresh-daemon");
    let path = dir.join("config.json");
    let (config, note) = gokeys_daemon::config_file::load_or_default_noted::<Config>(
        &path,
        gokeys_daemon::problems::Document::Settings,
    );
    assert!(note.is_none(), "a first run is not a problem");
    assert_ne!(config.switch_key_status & BEEP, 0, "the sound is on");
    assert_eq!(
        config.switch_key_status & 0xFF,
        6,
        "and the chord is still ⌥Z"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
