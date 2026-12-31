//! The host settings, proven end to end through the daemon and the processor.
//!
//! Every setting in `docs/05-feature-parity.md` §1 that is a *host* concern
//! (rather than an engine global) must change observable behaviour, or it is a
//! switch nobody reads. These four tests are the brief's contracts: the chord,
//! the macro table, the per-app table and the table-driven proof that no host
//! setting is inert.

use std::sync::{mpsc, Arc, Mutex};

use gokeys_core::{
    Code, Config, Edit, Encoding, Key, Language, Macro, MacroTable, Modifiers, Platform,
};
use gokeys_daemon::apps::{AppEntry, AppTable};
use gokeys_daemon::processor::{HostEvent, Processor};
use gokeys_daemon::Daemon;
use gokeys_platform::testing::FakeTransport;
use gokeys_platform::{Disposition, Injector, KeyProcessor};

type Records = Arc<Mutex<Vec<Edit>>>;

/// An injector that records edits instead of posting them.
struct Recording {
    edits: Records,
}

impl Recording {
    fn new() -> (Self, Records) {
        let edits: Records = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                edits: Arc::clone(&edits),
            },
            edits,
        )
    }
}

impl Injector for Recording {
    fn apply(&mut self, edit: &Edit) -> bool {
        self.edits
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(edit.clone());
        true
    }

    fn replay(&mut self, _key: Key) -> bool {
        true
    }
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gokeys-host-it-{name}-{}", std::process::id()));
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

#[test]
fn toggle_hotkey_switches_language_and_swallows_the_chord() {
    let config = Config::legacy_defaults(Platform::MacOs);
    assert_eq!(config.language, Language::Vietnamese);
    let (injector, _edits) = Recording::new();
    let (host_tx, host_rx) = mpsc::sync_channel(8);
    let mut processor = Processor::new(config, Box::new(injector)).with_host_events(host_tx);

    // The chord itself is swallowed and changes nothing in the field.
    assert_eq!(processor.process(option_z()), Disposition::Consumed);
    assert_eq!(
        processor.engine().config().language,
        Language::English,
        "the engine now composes English"
    );
    assert_eq!(
        host_rx.try_recv(),
        Ok(HostEvent::Language {
            app: None,
            language: Language::English,
            encoding: Encoding::Unicode,
        }),
        "the daemon is told, so the document and the per-app table follow"
    );

    // A second press comes back to Vietnamese: the toggle works both ways.
    assert_eq!(processor.process(option_z()), Disposition::Consumed);
    assert_eq!(processor.engine().config().language, Language::Vietnamese);
    assert_eq!(
        host_rx.try_recv(),
        Ok(HostEvent::Language {
            app: None,
            language: Language::Vietnamese,
            encoding: Encoding::Unicode,
        })
    );

    // The beep bit is part of the value, not of the language switch: a chord
    // set with 0x8000 still switches.
    let mut beeping = Config::legacy_defaults(Platform::MacOs);
    beeping.switch_key_status |= 0x8000;
    let (injector, _edits) = Recording::new();
    let mut processor = Processor::new(beeping, Box::new(injector));
    assert_eq!(processor.process(option_z()), Disposition::Consumed);
    assert_eq!(processor.engine().config().language, Language::English);

    // A plain Z is not the chord: it reaches the engine and passes through.
    let mut plain = Config::legacy_defaults(Platform::MacOs);
    plain.switch_key_status = 0xFE00_00FE;
    let (injector, _edits) = Recording::new();
    let mut processor = Processor::new(plain, Box::new(injector));
    assert_eq!(
        processor.process(option_z()),
        Disposition::PassThrough,
        "with no chord configured, Option+Z is the OS's"
    );
    assert_eq!(processor.engine().config().language, Language::Vietnamese);

    // The convert chord runs the clipboard conversion instead of the toggle.
    let mut converting = Config::legacy_defaults(Platform::MacOs);
    // The switch chord is cleared so the same key reaches the convert match:
    // when both name one key, the switch wins (the legacy order).
    converting.switch_key_status = 0xFE00_00FE;
    converting.convert_hotkey = 0x7A00_0206;
    let (injector, _edits) = Recording::new();
    let (host_tx, host_rx) = mpsc::sync_channel(8);
    let mut processor = Processor::new(converting, Box::new(injector)).with_host_events(host_tx);
    assert_eq!(processor.process(option_z()), Disposition::Consumed);
    assert_eq!(host_rx.try_recv(), Ok(HostEvent::QuickConvert));
    assert_eq!(
        processor.engine().config().language,
        Language::Vietnamese,
        "the convert chord converts, it does not switch"
    );
}

#[test]
fn macros_load_from_disk_and_expand() {
    let dir = temp_dir("macros");
    std::fs::write(
        dir.join("macros.json"),
        r#"[
            {"key": "btw", "value": "by the way", "enabled": true},
            {"key": "vn", "value": "Việt Nam", "enabled": true}
        ]"#,
    )
    .expect("macros.json");

    let (injector, edits) = Recording::new();
    let mut daemon = Daemon::with_injector(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
        Box::new(injector),
    )
    // `None` BEFORE the directory: `with_host_dir` applies the login item, and
    // the default is the user's real ~/Library/LaunchAgents (`verifier #92` 7).
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");

    // Typing the trigger and then Space expands it: the engine gets the table
    // from `macros.json` at start, not only in a unit test.
    for character in "btw".chars() {
        daemon
            .transport_mut()
            .press(Key::new(Code::Char(character)));
    }
    daemon.transport_mut().press(Key::new(Code::Space));

    let posted = edits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let expansion = posted.iter().find_map(|edit| match edit {
        Edit::Macro { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(
        expansion.as_deref(),
        Some("by the way"),
        "edits: {posted:?}"
    );

    // The table the daemon reports is the one the engine uses.
    assert_eq!(daemon.status().macros, 2);
    assert_eq!(
        daemon
            .host()
            .macros()
            .get("vn")
            .map(|entry| entry.value.as_str()),
        Some("Việt Nam")
    );

    // A change through the command surface is written and reaches the engine.
    use gokeys_daemon::ipc::{Request, Response};
    let mut table = daemon.host().macros().clone();
    table.insert(Macro::new("brb", "be right back"));
    match daemon.handle(Request::SetMacros(table)) {
        Response::Macros(table) => assert_eq!(table.len(), 3),
        other => panic!("unexpected {other:?}"),
    }
    let on_disk: MacroTable =
        serde_json::from_str(&std::fs::read_to_string(dir.join("macros.json")).expect("read"))
            .expect("parse");
    assert_eq!(on_disk.len(), 3, "written to disk");
    // And the engine expands the new macro.
    for character in "brb".chars() {
        daemon
            .transport_mut()
            .press(Key::new(Code::Char(character)));
    }
    daemon.transport_mut().press(Key::new(Code::Space));
    let posted = edits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(
        posted.iter().any(|edit| matches!(
            edit,
            Edit::Macro { text, .. } if text == "be right back"
        )),
        "edits: {posted:?}"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn smart_switch_restores_language_and_encoding_per_app() {
    let dir = temp_dir("smart-switch");
    let mut apps = AppTable::new();
    apps.set(
        &gokeys_core::AppId::new("com.example.editor"),
        AppEntry {
            language: Some(Language::English),
            encoding: Some(Encoding::Tcvn3),
            excluded: false,
        },
    );
    apps.set(
        &gokeys_core::AppId::new("com.example.terminal"),
        AppEntry {
            excluded: true,
            ..AppEntry::default()
        },
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&apps).expect("serializes"),
    )
    .expect("apps.json");

    let (injector, edits) = Recording::new();
    let mut daemon = Daemon::with_injector(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
        Box::new(injector),
    )
    // `None` BEFORE the directory: `with_host_dir` applies the login item, and
    // the default is the user's real ~/Library/LaunchAgents (`verifier #92` 7).
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");

    let editor = gokeys_core::AppId::new("com.example.editor");
    // The REAL path: the tap only ever calls the installed processor, and the
    // run loop's `poll` is what drains the switch into the daemon (#66 item 1).
    // `Daemon::note_app` is a convenience for other callers, not this.
    let handle = daemon.processor_handle();
    switch(&handle, &mut daemon, &editor);

    let config = daemon.config().clone();
    assert_eq!(config.language, Language::English, "language restored");
    assert_eq!(config.encoding, Encoding::Tcvn3, "encoding restored");
    assert_eq!(daemon.status().current_app, Some(editor.clone()));
    // ...and the documents agree with the engine, not with the old mode.
    assert_eq!(daemon.status().language, Language::English);

    // The two settings are independent. A change is remembered for the app that
    // is frontmost, so the change is made while a different app has focus; the
    // editor's own entry then stays what it was.
    let other = gokeys_core::AppId::new("com.example.other");
    switch(&handle, &mut daemon, &other);
    use gokeys_daemon::ipc::Request;
    let mut config = daemon.config().clone();
    config.language = Language::Vietnamese;
    config.encoding = Encoding::Unicode;
    config.remember_encoding = false;
    daemon.handle(Request::SetConfig(config));

    switch(&handle, &mut daemon, &editor);
    let config = daemon.config().clone();
    assert_eq!(
        config.language,
        Language::English,
        "language still restored"
    );
    assert_eq!(
        config.encoding,
        Encoding::Unicode,
        "remember_encoding is off, so the charset is left alone"
    );

    // An excluded app is reported, and every key passes through untouched.
    // It must not leave a problem line behind either: leaving it for the editor
    // has to clear it, since `Status.excluded` is the state (`verifier #92` 1).
    let terminal = gokeys_core::AppId::new("com.example.terminal");
    switch(&handle, &mut daemon, &terminal);
    assert!(daemon.status().excluded, "the terminal is excluded");
    let before = edits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .len();
    for character in ['a', 's'] {
        assert_eq!(
            daemon
                .transport_mut()
                .press(Key::new(Code::Char(character))),
            Some(Disposition::PassThrough)
        );
    }
    let after = edits
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .len();
    assert_eq!(before, after, "nothing is posted in an excluded app");
    assert!(
        !daemon
            .status()
            .problems
            .iter()
            .any(|problem| problem.contains("excluded")),
        "an excluded app is a state, not a warning: {:?}",
        daemon.status().problems
    );

    // And it is gone after switching somewhere else, rather than accumulating.
    switch(&handle, &mut daemon, &editor);
    assert!(!daemon.status().excluded);
    assert!(
        !daemon
            .status()
            .problems
            .iter()
            .any(|problem| problem.contains("excluded")),
        "no excluded line survives the switch: {:?}",
        daemon.status().problems
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn saving_the_app_table_keeps_the_current_app_and_the_notes() {
    // `Request::SetApps` used to re-read both documents, which reset the current
    // app and every note (`verifier #92` item 4). The sequence that showed it:
    // in A, save the table, toggle the language, go to B, choose Vietnamese,
    // come back to A — A must still be English.
    let dir = temp_dir("set-apps");
    // A and B are already in the table, so neither switch records a new entry and
    // nothing else pushes the table: the ONLY thing that can teach the processor
    // about A's new language is the push inside `try_set_config`.
    let mut apps = gokeys_daemon::apps::AppTable::new();
    for id in ["com.example.a", "com.example.b"] {
        apps.set(
            &gokeys_core::AppId::new(id),
            gokeys_daemon::apps::AppEntry::recording(Language::Vietnamese, Encoding::Unicode),
        );
    }
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&apps).expect("serializes"),
    )
    .expect("apps.json");
    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    // A problem that must survive the save.
    daemon.host_mut().note("a note that must survive");
    let handle = daemon.processor_handle();

    let a = gokeys_core::AppId::new("com.example.a");
    let b = gokeys_core::AppId::new("com.example.b");
    switch(&handle, &mut daemon, &a);
    assert_eq!(daemon.status().current_app, Some(a.clone()));

    use gokeys_daemon::ipc::Request;
    let table = daemon.host().apps().clone();
    let response = daemon.handle(Request::SetApps(table));
    assert!(
        matches!(response, gokeys_daemon::ipc::Response::Apps(_)),
        "{response:?}"
    );
    assert_eq!(
        daemon.status().current_app,
        Some(a.clone()),
        "saving the table does not forget the app in front"
    );
    assert!(
        daemon
            .status()
            .problems
            .iter()
            .any(|problem| problem == "a note that must survive"),
        "saving the table keeps the problems: {:?}",
        daemon.status().problems
    );

    // English in A, Vietnamese in B, back to A: A's own choice wins.
    let mut config = daemon.config().clone();
    config.language = Language::English;
    daemon.handle(Request::SetConfig(config));
    switch(&handle, &mut daemon, &b);
    let mut config = daemon.config().clone();
    config.language = Language::Vietnamese;
    daemon.handle(Request::SetConfig(config));
    switch(&handle, &mut daemon, &a);
    assert_eq!(
        daemon.config().language,
        Language::English,
        "A is still English after saving the table"
    );

    let _ = std::fs::remove_dir_all(dir);
}

/// Deliver one app switch exactly as the tap does — into the installed
/// processor — and then run one daemon poll, which is the run loop's turn.
fn switch(
    handle: &std::sync::Arc<std::sync::Mutex<gokeys_daemon::Processor>>,
    daemon: &mut Daemon<FakeTransport>,
    app: &gokeys_core::AppId,
) {
    gokeys_daemon::lock_processor(handle).note_app(app);
    daemon.poll();
}

#[test]
fn the_two_counters_reach_the_status_the_window_reads() {
    // `verifier #117` item 2: the counters were counted in the processor but
    // nothing checked that `Daemon::status()` copies them into `Status.stats`,
    // which is the struct the window renders.
    let dir = temp_dir("counters");
    let mut apps = gokeys_daemon::apps::AppTable::new();
    let english = gokeys_core::AppId::new("com.example.english");
    apps.set(
        &english,
        gokeys_daemon::apps::AppEntry::recording(Language::English, Encoding::Unicode),
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&apps).expect("serializes"),
    )
    .expect("apps.json");
    let macros = MacroTable::from_entries([Macro::new("btw", "by the way")]);
    std::fs::write(
        dir.join("macros.json"),
        serde_json::to_string(&macros).expect("serializes"),
    )
    .expect("macros.json");

    let mut config = Config::legacy_defaults(Platform::MacOs);
    config.use_macro = true;
    // A recording injector: the default one refuses every edit, and a refused
    // post is not an expansion.
    let (injector, _edits) = Recording::new();
    let mut daemon = Daemon::with_injector(FakeTransport::new(), config, Box::new(injector))
        .with_launch_agents(None)
        .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();

    // Nothing has happened yet.
    let status = daemon.status();
    assert_eq!(status.stats.macros_expanded, 0);
    assert_eq!(status.stats.language_switches, 0);

    // One real expansion, through the transport the tap uses.
    for character in "btw ".chars() {
        let _ = daemon
            .transport_mut()
            .press(Key::new(Code::Char(character)));
    }
    daemon.poll();
    let status = daemon.status();
    assert_eq!(
        status.stats.macros_expanded, 1,
        "the expansion reaches Status.stats"
    );

    // One real switch: entering an app remembered as English.
    gokeys_daemon::lock_processor(&handle).note_app(&english);
    daemon.poll();
    let status = daemon.status();
    assert_eq!(
        status.stats.language_switches, 1,
        "the per-app restore reaches Status.stats"
    );
    assert_eq!(status.language, Language::English);
    assert_eq!(status.counters.language_switches, 1);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_settings_change_arrives_after_an_unpolled_app_switch() {
    // `verifier #92` item 5 / `#95` item 5: a `SetMethod` that lands between an
    // app switch and the next poll must be applied to a daemon that already
    // adopted the new app's language. Without the drain at the top of
    // `Daemon::handle` the engine and the daemon disagree until the next switch.
    let dir = temp_dir("unpolled-switch");
    let mut apps = gokeys_daemon::apps::AppTable::new();
    let b = gokeys_core::AppId::new("com.example.b");
    apps.set(
        &b,
        gokeys_daemon::apps::AppEntry::recording(Language::English, Encoding::Unicode),
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&apps).expect("serializes"),
    )
    .expect("apps.json");

    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();

    // The tap switched to B; NOTHING polls yet.
    gokeys_daemon::lock_processor(&handle).note_app(&b);
    // A settings command arrives first.
    use gokeys_daemon::ipc::Request;
    daemon.handle(Request::SetMethod(gokeys_core::Method::Vni));

    assert_eq!(
        daemon.config().language,
        Language::English,
        "the daemon adopted B's language before applying the change"
    );
    assert_eq!(daemon.config().method, gokeys_core::Method::Vni);
    let engine = gokeys_daemon::lock_processor(&handle)
        .engine()
        .config()
        .clone();
    assert_eq!(
        engine.language,
        daemon.config().language,
        "engine and daemon agree"
    );
    assert_eq!(engine.method, gokeys_core::Method::Vni);

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn every_host_setting_has_an_effect() {
    // Each row: a setting, two configs that differ only in it, and a probe that
    // must answer differently. A setting that stops being read makes its row
    // equal and this test fail, which is the point.
    struct Row {
        name: &'static str,
        probe: fn(bool) -> String,
    }

    fn chord_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.switch_key_status = if on { 0x7A00_0206 } else { 0xFE00_00FE };
        let (injector, _edits) = Recording::new();
        let mut processor = Processor::new(config, Box::new(injector));
        format!("{:?}", processor.process(option_z()))
    }

    fn convert_chord_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.switch_key_status = 0xFE00_00FE;
        config.convert_hotkey = if on { 0x7A00_0206 } else { 0xFE00_00FE };
        let (injector, _edits) = Recording::new();
        let (host_tx, host_rx) = mpsc::sync_channel(8);
        let mut processor = Processor::new(config, Box::new(injector)).with_host_events(host_tx);
        let disposition = processor.process(option_z());
        format!("{disposition:?}/{:?}", host_rx.try_recv().ok())
    }

    fn macro_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.use_macro = on;
        let mut processor = Processor::new(config, Box::new(Recording::new().0));
        processor.set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
        for character in "btw".chars() {
            processor.process(Key::new(Code::Char(character)));
        }
        format!("{:?}", processor.process(Key::new(Code::Space)))
    }

    fn english_macro_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.language = Language::English;
        config.use_macro = true;
        config.use_macro_in_english_mode = on;
        let mut processor = Processor::new(config, Box::new(Recording::new().0));
        processor.set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
        for character in "btw".chars() {
            processor.process(Key::new(Code::Char(character)));
        }
        format!("{:?}", processor.process(Key::new(Code::Space)))
    }

    /// Smart typing's own answer at one break: the word `test` composes as
    /// `tét`, and the setting turns it back into the keys.
    fn smart_typing_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.smart_typing = on;
        let (injector, edits) = Recording::new();
        let mut processor = Processor::new(config, Box::new(injector));
        for character in "test".chars() {
            processor.process(Key::new(Code::Char(character)));
        }
        processor.process(Key::new(Code::Space));
        let edits = edits.lock().unwrap();
        // The correction is the only post that carries the whole word (`test`);
        // the engine's own edits carry `té`, `tét`. It goes through the injector
        // like any other edit, so `NormalKey` like the engine's restore.
        let corrections: Vec<String> = edits
            .iter()
            .filter(|edit| edit.text() == Some("test"))
            .map(|edit| format!("{}:{:?}", edit.back(), edit.text()))
            .collect();
        format!("{corrections:?}")
    }

    fn smart_switch_probe(on: bool) -> String {
        let mut apps = AppTable::new();
        apps.set(
            &gokeys_core::AppId::new("com.example.app"),
            AppEntry {
                language: Some(Language::English),
                encoding: Some(Encoding::Tcvn3),
                excluded: false,
            },
        );
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.use_smart_switch_key = on;
        config.remember_encoding = false;
        let (injector, _edits) = Recording::new();
        let mut processor = Processor::new(config, Box::new(injector));
        processor.set_apps(apps);
        processor.note_app(&gokeys_core::AppId::new("com.example.app"));
        format!("{:?}", processor.engine().config().language)
    }

    fn remember_encoding_probe(on: bool) -> String {
        let mut apps = AppTable::new();
        apps.set(
            &gokeys_core::AppId::new("com.example.app"),
            AppEntry {
                language: Some(Language::English),
                encoding: Some(Encoding::Tcvn3),
                excluded: false,
            },
        );
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.use_smart_switch_key = false;
        config.remember_encoding = on;
        let (injector, _edits) = Recording::new();
        let mut processor = Processor::new(config, Box::new(injector));
        processor.set_apps(apps);
        processor.note_app(&gokeys_core::AppId::new("com.example.app"));
        format!("{:?}", processor.engine().config().encoding)
    }

    fn temp_off_spelling_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.temp_off_spelling = on;
        // `restore_if_wrong_spelling` is what makes the spell gate visible: an
        // unspellable word is put back as typed when the gate is on, and left
        // composed when the gesture turned it off for this word.
        config.restore_if_wrong_spelling = true;
        let (injector, _edits) = Recording::new();
        let mut processor = Processor::new(config, Box::new(injector));
        // Hold Control, release it with nothing typed in between: the gesture.
        let ctrl_down = Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        };
        processor.modifiers_changed(Modifiers::NONE, ctrl_down);
        processor.modifiers_changed(ctrl_down, Modifiers::NONE);
        for character in "wd".chars() {
            processor.process(Key::new(Code::Char(character)));
        }
        format!("{:?}", processor.process(Key::new(Code::Space)))
    }

    fn temp_off_open_key_probe(on: bool) -> String {
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.temp_off_open_key = on;
        let (injector, _edits) = Recording::new();
        let mut processor = Processor::new(config, Box::new(injector));
        let cmd_down = Modifiers {
            cmd: true,
            ..Modifiers::NONE
        };
        processor.modifiers_changed(Modifiers::NONE, cmd_down);
        processor.modifiers_changed(cmd_down, Modifiers::NONE);
        // With the engine suspended, `a` is just `a`: `đ`-style rewrites on the
        // next key would otherwise be posted.
        processor.process(Key::new(Code::Char('a')));
        format!("{:?}", processor.process(Key::new(Code::Char('w'))))
    }

    /// The menu's own check-mark state, through a real daemon: the same call
    /// `DaemonMenu::state` makes, so a setting that stops reaching the menu
    /// fails this row (`#66` item 11).
    #[cfg(target_os = "macos")]
    fn menu_state(config: &Config) -> gokeys_macos::MenuState {
        let mut daemon = Daemon::new(FakeTransport::new(), config.clone());
        daemon.start().expect("capture starts");
        daemon.menu_state()
    }

    #[cfg(target_os = "macos")]
    fn dock_icon_probe(on: bool) -> String {
        menu_state(&Config {
            show_icon_on_dock: on,
            ..Config::legacy_defaults(Platform::MacOs)
        })
        .show_icon_on_dock
        .to_string()
    }

    #[cfg(target_os = "macos")]
    fn gray_icon_probe(on: bool) -> String {
        menu_state(&Config {
            gray_icon: on,
            ..Config::legacy_defaults(Platform::MacOs)
        })
        .gray_icon
        .to_string()
    }

    #[cfg(not(target_os = "macos"))]
    fn dock_icon_probe(on: bool) -> String {
        gokeys_daemon::host::Appearance::from_config(&Config {
            show_icon_on_dock: on,
            ..Config::legacy_defaults(Platform::MacOs)
        })
        .dock_icon
        .to_string()
    }

    #[cfg(not(target_os = "macos"))]
    fn gray_icon_probe(on: bool) -> String {
        gokeys_daemon::host::Appearance::from_config(&Config {
            gray_icon: on,
            ..Config::legacy_defaults(Platform::MacOs)
        })
        .template_icon
        .to_string()
    }

    fn launch_at_login_probe(on: bool) -> String {
        let root = temp_dir(&format!("login-{on}"));
        let applications = root.join("Applications");
        let daemon = applications.join("goKeys.app/Contents/MacOS/gokeysd");
        std::fs::create_dir_all(daemon.parent().expect("parent")).expect("dir");
        std::fs::write(&daemon, b"").expect("binary");
        let agents = root.join("LaunchAgents");
        let support = root.join("Support");
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.launch_at_login = on;
        // launchd is injected and refuses, so nothing here can reach the user's
        // real launchctl or LaunchAgents. The row is about *where* the job
        // goes: on is the login item, off is goKeys' own folder (crash
        // recovery without starting at login).
        let never = |_args: &[&str]| -> std::io::Result<std::process::Output> {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "the tests never reach launchd",
            ))
        };
        let wrote = gokeys_daemon::login_item::apply(
            config.launch_at_login,
            &daemon,
            &agents,
            &support,
            &applications,
            &never,
        );
        let written = wrote.map(|applied| applied.is_some()).unwrap_or(false);
        let name = gokeys_daemon::login_item::file_name();
        let in_login_item = agents.join(&name).exists();
        let in_gokeys_folder = support.join(&name).exists();
        let _ = std::fs::remove_dir_all(root);
        format!("{written}/{in_login_item}/{in_gokeys_folder}")
    }

    let rows = [
        Row {
            name: "switch_key_status",
            probe: chord_probe,
        },
        Row {
            name: "convert_hotkey",
            probe: convert_chord_probe,
        },
        Row {
            name: "use_macro",
            probe: macro_probe,
        },
        Row {
            name: "use_macro_in_english_mode",
            probe: english_macro_probe,
        },
        Row {
            name: "smart_typing",
            probe: smart_typing_probe,
        },
        Row {
            name: "use_smart_switch_key",
            probe: smart_switch_probe,
        },
        Row {
            name: "remember_encoding",
            probe: remember_encoding_probe,
        },
        Row {
            name: "temp_off_spelling",
            probe: temp_off_spelling_probe,
        },
        Row {
            name: "temp_off_open_key",
            probe: temp_off_open_key_probe,
        },
        Row {
            name: "show_icon_on_dock",
            probe: dock_icon_probe,
        },
        Row {
            name: "gray_icon",
            probe: gray_icon_probe,
        },
        Row {
            name: "launch_at_login",
            probe: launch_at_login_probe,
        },
    ];

    for row in rows {
        let off = (row.probe)(false);
        let on = (row.probe)(true);
        assert_ne!(
            off, on,
            "host setting `{}` no longer changes anything (off={off}, on={on})",
            row.name
        );
    }
}

#[test]
fn smart_typing_is_live_through_the_config_path() {
    // The switch is saved by the window or the CLI and reaches the tap without
    // a restart; the word lists are loaded once, off the hot path.
    let dir = temp_dir("smart-config");
    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();
    assert!(!gokeys_daemon::lock_processor(&handle).smart_typing());

    let mut config = daemon.config().clone();
    config.smart_typing = true;
    // A person who had the engine's own "put the keys back" on keeps the
    // setting; smart typing just decides the break itself while it is on.
    config.restore_if_wrong_spelling = true;
    let response = daemon.handle(gokeys_daemon::ipc::Request::SetConfig(config.clone()));
    assert!(
        matches!(response, gokeys_daemon::ipc::Response::Config(_)),
        "{response:?}"
    );
    assert!(daemon.config().smart_typing, "the document has the setting");
    {
        let processor = gokeys_daemon::lock_processor(&handle);
        assert!(processor.smart_typing(), "the word lists are loaded");
        assert!(
            !processor.engine().config().restore_if_wrong_spelling,
            "the word lists decide the break, not the engine's own restore"
        );
    }

    let mut config = daemon.config().clone();
    config.smart_typing = false;
    daemon.handle(gokeys_daemon::ipc::Request::SetConfig(config));
    let processor = gokeys_daemon::lock_processor(&handle);
    assert!(!processor.smart_typing(), "the word lists are freed");
    assert!(
        processor.engine().config().restore_if_wrong_spelling,
        "the engine's own setting is back in force"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The installed app's own bundle id: the window the person configures with.
fn own_app() -> gokeys_core::AppId {
    gokeys_core::AppId::new(gokeys_daemon::apps::OWN_BUNDLE_ID)
}

#[test]
fn a_change_made_in_our_own_window_belongs_to_the_app_behind_it() {
    // The user's report: `apps.json` grew `com.centopw.gokeys`, so a change
    // made in the settings window was saved for goKeys itself. The legacy app
    // keeps `_frontMostApp` when its own window comes forward (`OpenKey.mm:157`).
    let dir = temp_dir("own-window-change");
    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();

    let editor = gokeys_core::AppId::new("com.example.editor");
    switch(&handle, &mut daemon, &editor);
    assert_eq!(daemon.status().current_app, Some(editor.clone()));

    switch(&handle, &mut daemon, &own_app());
    let status = daemon.status();
    assert_eq!(
        status.current_app,
        Some(editor.clone()),
        "our own window never becomes the remembered app"
    );
    assert!(
        status.last_error.is_none(),
        "nothing tried to record our own window: {:?}",
        status.last_error
    );
    drop(status);

    // The person changes the charset while the settings window is in front.
    use gokeys_daemon::ipc::Request;
    let mut config = daemon.config().clone();
    config.encoding = Encoding::Tcvn3;
    assert!(matches!(
        daemon.handle(Request::SetConfig(config)),
        gokeys_daemon::ipc::Response::Config(_)
    ));

    let apps = daemon.host().apps().clone();
    assert_eq!(
        apps.get(&editor).and_then(|entry| entry.encoding),
        Some(Encoding::Tcvn3),
        "the change is remembered for the app the person came from"
    );
    assert!(
        apps.get(&own_app()).is_none(),
        "nothing is remembered for our own window"
    );
    let saved = std::fs::read_to_string(dir.join("apps.json")).expect("apps.json");
    assert!(
        !saved.contains(gokeys_daemon::apps::OWN_BUNDLE_ID),
        "apps.json must not name goKeys itself: {saved}"
    );

    // Back in the editor the charset is the one chosen in our window.
    switch(&handle, &mut daemon, &editor);
    assert_eq!(daemon.config().encoding, Encoding::Tcvn3);
    assert_eq!(daemon.status().current_app, Some(editor.clone()));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_old_entry_for_our_own_window_cannot_set_the_mode_of_the_next_app() {
    // The rest of the user's report: the own entry switched the global mode as
    // the window came forward, and the next new app copied it at first sight.
    let dir = temp_dir("own-window-old-entry");
    let editor = gokeys_core::AppId::new("com.example.editor");
    let mut seeded = AppTable::new();
    seeded.set(
        &own_app(),
        AppEntry::recording(Language::English, Encoding::Tcvn3),
    );
    seeded.set(
        &editor,
        AppEntry::recording(Language::Vietnamese, Encoding::Unicode),
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&seeded).expect("serializes"),
    )
    .expect("apps.json");

    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();

    // A file with our own entry loads without it, and without it on disk.
    assert!(
        daemon.host().apps().get(&own_app()).is_none(),
        "the own entry is dropped at load"
    );
    let loaded = std::fs::read_to_string(dir.join("apps.json")).expect("apps.json");
    assert!(
        !loaded.contains(gokeys_daemon::apps::OWN_BUNDLE_ID),
        "the file is rewritten without it: {loaded}"
    );

    switch(&handle, &mut daemon, &editor);
    assert_eq!(daemon.config().language, Language::Vietnamese);
    switch(&handle, &mut daemon, &own_app());
    assert_eq!(
        daemon.config().language,
        Language::Vietnamese,
        "coming forward does not switch the global mode"
    );
    assert_eq!(daemon.config().encoding, Encoding::Unicode);

    // A never-seen app records the global value, not the stale own entry.
    let fresh = gokeys_core::AppId::new("com.example.fresh");
    switch(&handle, &mut daemon, &fresh);
    let entry = daemon
        .host()
        .apps()
        .get(&fresh)
        .copied()
        .expect("the new app is recorded");
    assert_eq!(entry.language, Some(Language::Vietnamese));
    assert_eq!(entry.encoding, Some(Encoding::Unicode));

    let _ = std::fs::remove_dir_all(dir);
}

/// The app the rename replaced: `com.centopw.viekeys`, goKeys under its old
/// name. Its window is this app's window (`SPEC.md` §1).
fn old_app() -> gokeys_core::AppId {
    gokeys_core::AppId::new(gokeys_daemon::apps::OLD_BUNDLE_ID)
}

#[test]
fn an_apps_file_from_the_old_app_loses_its_own_entry() {
    let dir = temp_dir("old-app-entry");
    let editor = gokeys_core::AppId::new("com.example.editor");
    let mut seeded = AppTable::new();
    seeded.set(
        &old_app(),
        AppEntry::recording(Language::English, Encoding::Tcvn3),
    );
    seeded.set(
        &editor,
        AppEntry::recording(Language::Vietnamese, Encoding::Unicode),
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&seeded).expect("serializes"),
    )
    .expect("apps.json");

    let host = gokeys_daemon::host::Host::load(&dir);
    assert!(
        host.apps().get(&old_app()).is_none(),
        "an entry for the old app is an entry for goKeys itself"
    );
    assert!(
        host.apps().get(&editor).is_some(),
        "the apps the person really used stay"
    );
    let loaded = std::fs::read_to_string(dir.join("apps.json")).expect("apps.json");
    assert!(
        !loaded.contains(gokeys_daemon::apps::OLD_BUNDLE_ID),
        "the file is rewritten without it: {loaded}"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_switch_to_the_old_app_window_belongs_to_the_app_behind_it() {
    let dir = temp_dir("old-app-window");
    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();

    let editor = gokeys_core::AppId::new("com.example.editor");
    switch(&handle, &mut daemon, &editor);
    switch(&handle, &mut daemon, &old_app());
    assert_eq!(
        daemon.status().current_app,
        Some(editor.clone()),
        "the old app's window is goKeys' own window"
    );
    assert!(
        daemon.host().apps().get(&old_app()).is_none(),
        "nothing is remembered for it"
    );
    let saved = std::fs::read_to_string(dir.join("apps.json")).unwrap_or_default();
    assert!(!saved.contains(gokeys_daemon::apps::OLD_BUNDLE_ID));

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn our_own_window_is_not_excluded_and_typing_in_it_still_works() {
    let dir = temp_dir("own-window-typing");
    let editor = gokeys_core::AppId::new("com.example.editor");
    let mut seeded = AppTable::new();
    seeded.set(
        &editor,
        AppEntry {
            excluded: true,
            ..AppEntry::default()
        },
    );
    std::fs::write(
        dir.join("apps.json"),
        serde_json::to_string(&seeded).expect("serializes"),
    )
    .expect("apps.json");

    let (injector, edits) = Recording::new();
    let mut daemon = Daemon::with_injector(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
        Box::new(injector),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");
    let handle = daemon.processor_handle();

    // The exclusion of the real app is unchanged.
    switch(&handle, &mut daemon, &editor);
    assert!(daemon.status().excluded, "the editor still passes through");

    // Our own window is not that app: keys are still composed there, so the
    // search box and the macro editor work (and a save in it cannot re-exclude
    // them).
    switch(&handle, &mut daemon, &own_app());
    assert!(
        !daemon.status().excluded,
        "the editor's exclusion does not follow us into our own window"
    );
    let before = edits.lock().expect("edits").len();
    {
        let mut processor = gokeys_daemon::lock_processor(&handle);
        processor.process(Key::new(Code::Char('a')));
        processor.process(Key::new(Code::Char('s')));
        // The next save of the table, made from our own window, must not
        // re-apply the editor's exclusion.
        let table = daemon_table(&mut daemon);
        processor.set_apps(table);
        assert!(!processor.is_excluded());
    }
    assert!(
        edits.lock().expect("edits").len() > before,
        "typing in our own window still reaches the field"
    );

    switch(&handle, &mut daemon, &editor);
    assert!(
        daemon.status().excluded,
        "the real app's exclusion is unchanged"
    );

    let _ = std::fs::remove_dir_all(dir);
}

/// The table the daemon would save, as `SetApps` would deliver it.
fn daemon_table(daemon: &mut Daemon<FakeTransport>) -> AppTable {
    match daemon.handle(gokeys_daemon::ipc::Request::GetApps) {
        gokeys_daemon::ipc::Response::Apps(table) => table,
        other => panic!("GetApps answered {other:?}"),
    }
}

#[test]
fn set_app_and_set_apps_refuse_gokeys_itself() {
    let dir = temp_dir("own-window-refused");
    let mut daemon = Daemon::new(
        FakeTransport::new(),
        Config::legacy_defaults(Platform::MacOs),
    )
    .with_launch_agents(None)
    .with_host_dir(dir.clone());
    daemon.start().expect("capture starts");

    use gokeys_daemon::ipc::{Request, Response};
    let refused = daemon.handle(Request::SetApp {
        app: own_app(),
        entry: AppEntry::recording(Language::English, Encoding::Tcvn3),
    });
    assert!(
        matches!(refused, Response::Error(_)),
        "SetApp refuses our own window: {refused:?}"
    );
    assert!(daemon.host().apps().get(&own_app()).is_none());

    let mut table = AppTable::new();
    table.set(
        &own_app(),
        AppEntry::recording(Language::English, Encoding::Tcvn3),
    );
    let refused = daemon.handle(Request::SetApps(table));
    assert!(
        matches!(refused, Response::Error(_)),
        "SetApps refuses a table that names our own window: {refused:?}"
    );

    // The old name is our own window too (`SPEC.md` §1): the same refusal.
    let refused = daemon.handle(Request::SetApp {
        app: old_app(),
        entry: AppEntry::recording(Language::English, Encoding::Tcvn3),
    });
    assert!(
        matches!(refused, Response::Error(_)),
        "SetApp refuses the old app's id: {refused:?}"
    );

    let saved = std::fs::read_to_string(dir.join("apps.json")).unwrap_or_default();
    assert!(
        !saved.contains(gokeys_daemon::apps::OWN_BUNDLE_ID),
        "{saved}"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_processor_decides_nothing_for_our_own_window() {
    // `OpenKey.mm:157` keeps `_frontMostApp`: the front app being our own
    // bundle is not an app switch at all — nothing is resolved, applied,
    // recorded or reported, so the daemon never sees it as an app.
    let (injector, _edits) = Recording::new();
    let (host_tx, host_rx) = mpsc::sync_channel(8);
    let mut processor =
        Processor::new(Config::legacy_defaults(Platform::MacOs), Box::new(injector))
            .with_host_events(host_tx);

    let editor = gokeys_core::AppId::new("com.example.editor");
    processor.note_app(&editor);
    assert!(matches!(
        host_rx.try_recv(),
        Ok(HostEvent::AppEntered { .. })
    ));

    // An entry for our own window, as a table written by an older build holds:
    // it is not applied here either.
    let mut stale = AppTable::new();
    stale.set(
        &own_app(),
        AppEntry::recording(Language::English, Encoding::Tcvn3),
    );
    stale.set(
        &editor,
        AppEntry::recording(Language::Vietnamese, Encoding::Unicode),
    );
    processor.set_apps(stale);
    processor.note_app(&own_app());

    assert_eq!(processor.engine().config().language, Language::Vietnamese);
    assert_eq!(processor.engine().config().encoding, Encoding::Unicode);
    assert!(
        host_rx.try_recv().is_err(),
        "no app switch is reported for our own window"
    );
}
