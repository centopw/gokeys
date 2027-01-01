//! What typing teaches and what it must not, through the real processor and engine.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gokeys_core::{AppId, Code, Config, Key, Language, Macro, MacroTable, Method};
use gokeys_daemon::apps::{AppEntry, AppTable};
use gokeys_daemon::ipc::{Request, Response};
use gokeys_daemon::Daemon;
use gokeys_platform::testing::FakeTransport;
use gokeys_platform::KeyProcessor;
use gokeys_smart::{Choice, Learned};

use common::{smart_config, World};

fn learning_config() -> Config {
    Config {
        learn_typing: true,
        ..smart_config()
    }
}

fn learning() -> World {
    World::new(learning_config())
}

fn learned(world: &World) -> &Learned {
    world.processor.learned().expect("learning is on")
}

/// What the file would hold.
fn saved(world: &World) -> String {
    serde_json::to_string(&learned(world).to_save()).expect("json")
}

/// The same person after a restart.
fn restarted(world: &World) -> World {
    let mut next = learning();
    next.processor.set_learned(learned(world).to_save());
    next
}

fn backspaces(world: &mut World, times: usize) {
    for _ in 0..times {
        world.key(Key::new(Code::Backspace));
    }
}

#[test]
fn a_flip_survives_a_restart() {
    let mut world = learning();
    world.type_text("thuee car ");
    assert_eq!(world.field(), "thuê cả ");
    world.flip();
    assert_eq!(world.field(), "thuê car ");

    let mut world = restarted(&world);
    world.type_text("thuee car ");
    assert_eq!(world.field(), "thuê car ");
}

#[test]
fn a_doubled_last_key_is_a_correction() {
    let mut world = learning();
    world.type_text("thuee carr thuee car ");
    assert_eq!(world.field(), "thuê car thuê car ");

    let mut world = learning();
    world.type_text("anh less anh off anh class anh pass anh ");
    for keys in ["les", "of", "clas", "pas", "less", "off", "class", "pass"] {
        assert!(
            learned(&world).correction("anh", keys).is_none(),
            "{keys} is no correction"
        );
    }
}

#[test]
fn deleting_and_retyping_counts_the_second_time() {
    let mut world = learning();
    for _ in 0..2 {
        world.type_text("banhs test ");
        assert!(world.field().ends_with("bánh test "), "{}", world.field());
        backspaces(&mut world, 5);
        world.type_text("tets ");
        assert!(world.field().ends_with("bánh tét "), "{}", world.field());
    }
    let said = learned(&world).correction("bánh", "test").map(|c| c.choice);
    assert_eq!(said, Some(Choice::Vietnamese));

    // Once may be a change of mind.
    let mut world = learning();
    world.type_text("banhs test ");
    backspaces(&mut world, 5);
    world.type_text("tets ");
    assert!(learned(&world).correction("bánh", "test").is_none());
}

#[test]
fn a_word_left_alone_proves_nothing() {
    let mut world = learning();
    for _ in 0..10 {
        world.type_text("minhf thuee car ddi hocj\n");
    }
    assert_eq!(learned(&world).word("car"), 0);
    assert_eq!(learned(&world).word("cả"), 0);
    assert!(learned(&world).correction("thuê", "car").is_none());
    assert_eq!(learned(&world).word("thuê"), 10);
    assert_eq!(learned(&world).pair("mình", "thuê"), 10);
    assert_eq!(learned(&world).pair("thuê", "đi"), 0, "car stood between");
    assert_eq!(learned(&world).pair("đi", "học"), 10);
}

#[test]
fn a_corrected_word_counts_from_then_on() {
    let mut world = learning();
    world.type_text("thuee car ");
    world.flip();
    world.type_text("ddi thuee car ddi ");
    assert_eq!(learned(&world).word("car"), 2);
    assert_eq!(learned(&world).pair("thuê", "car"), 2);
    assert_eq!(learned(&world).word("cả"), 0);
}

#[test]
fn a_deleted_word_is_not_counted() {
    let mut world = learning();
    world.type_text("ddi hocj thooi ");
    backspaces(&mut world, 5);
    world.type_text("nhes ddi ");
    assert_eq!(learned(&world).word("học"), 1);
    assert_eq!(learned(&world).word("thôi"), 0);
}

/// The engine no longer knows all the keys of a word that was repaired with
/// Backspace, so smart typing leaves it alone. Its neighbours are no pair.
#[test]
fn a_repaired_word_is_left_out_and_parts_its_neighbours() {
    let mut world = learning();
    world.type_text("ddi nhaf");
    backspaces(&mut world, 1);
    world.type_text("af laf ddi ");
    assert_eq!(world.field(), "đi nhà là đi ");
    assert_eq!(learned(&world).word("nhà"), 0);
    assert_eq!(learned(&world).word("đi"), 1);
    assert_eq!(learned(&world).word("là"), 1);
    assert_eq!(learned(&world).pair("đi", "là"), 0);
}

#[test]
fn vni_corrections_are_saved() {
    let vni = || {
        World::new(Config {
            method: Method::Vni,
            ..learning_config()
        })
    };
    let mut world = vni();
    world.type_text("anh ca3 ");
    world.flip();
    world.flip();
    assert_eq!(world.field(), "anh cả ");
    let json = saved(&world);
    assert!(json.contains("\"cả\""), "{json}");
}

/// Each of these is typed five times, in a sentence where the plain words around it
/// are learned, so that only the exclusion can keep it out.
#[test]
fn nothing_private_reaches_the_file() {
    let mut world = learning();
    world
        .processor
        .set_macros(MacroTable::from_entries([Macro::new("btw", "zulu kilo")]));
    for _ in 0..5 {
        for text in [
            "/quebec/tango ",
            "romeo@sierra.com ",
            "uniform_victor ",
            "482913 ",
            "G-482913 ",
            "xray7 ",
            "[whiskey] ",
            "[dduowngf] ",
            "btw ",
            "oscar!papa ",
        ] {
            world.type_text("ddi hocj ");
            world.type_text(text);
            world.type_text("ddi hocj\n");
        }
        // A password at a prompt: one word, alone on its line.
        for line in ["foxtrot\n", "ddi\n", "golf!hotel\n", "india1juliet\n"] {
            world.type_text(line);
        }
        world.type_text("foxtrox ");
        backspaces(&mut world, 8);
        world.type_text("foxtrot\n");

        world.processor.note_secure_input(true);
        world.type_text("ddi lima lima\n");
        world.processor.note_secure_input(false);

        let mut apps = AppTable::new();
        let terminal = AppId::new("com.example.terminal");
        apps.set(
            &terminal,
            AppEntry {
                language: None,
                encoding: None,
                excluded: true,
            },
        );
        world.processor.set_apps(apps);
        world.processor.note_app(&terminal);
        world.type_text("ddi mike mike\n");
        world.processor.note_app(&AppId::new("com.example.editor"));
    }
    let json = saved(&world);
    assert!(json.contains("\"học\""), "the rest was learned: {json}");
    for secret in [
        "quebec",
        "tango",
        "romeo",
        "sierra",
        "com",
        "uniform",
        "victor",
        "482913",
        "\"g\"",
        "xray",
        "whiskey",
        "đường",
        "btw",
        "zulu",
        "kilo",
        "oscar",
        "papa",
        "foxtro",
        "golf",
        "hotel",
        "india",
        "juliet",
        "lima",
        "mike",
    ] {
        assert!(!json.contains(secret), "{secret} is in {json}");
    }
}

#[test]
fn english_mode_and_the_switch_off_learn_nothing() {
    let mut english = World::new(Config {
        language: Language::English,
        ..learning_config()
    });
    english.type_text("brief brief brief brief brief\n");
    assert!(learned(&english).is_empty());

    let mut off = World::new(smart_config());
    off.type_text("ddi hocj thuee car ");
    off.flip();
    assert!(off.processor.learned().is_none());
    // The flip still holds for the session, as before this feature.
    off.type_text("thuee car ");
    assert!(off.field().ends_with("thuê car "), "{}", off.field());
}

#[test]
fn switching_off_forgets_what_was_learned_here() {
    let mut world = learning();
    world.type_text("thuee car ");
    world.flip();
    world.processor.set_config(smart_config());
    world.type_text("thuee car ");
    assert!(world.field().ends_with("thuê cả "), "{}", world.field());
}

#[test]
fn a_change_is_reported_once() {
    let mut world = learning();
    world.type_text("ddi ");
    assert!(!world.processor.learned_changed());
    world.type_text("hocj ");
    assert!(world.processor.learned_changed());
    assert!(!world.processor.learned_changed());
}

/* ---- what is kept on disk -------------------------------------------------- */

struct Mac {
    dir: PathBuf,
}

impl Mac {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("gokeys-learn-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        Self { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join("learned.json")
    }

    fn start(&self, config: Config) -> Daemon<FakeTransport> {
        Daemon::with_injector(
            FakeTransport::new(),
            config,
            Box::<common::Field>::default(),
        )
        .with_launch_agents(None)
        .with_host_dir(self.dir.clone())
    }

    /// Everything in the folder that could hold a learned word.
    fn kept(&self) -> String {
        fs::read_dir(&self.dir)
            .expect("dir")
            .map(|entry| entry.expect("entry").path())
            .filter(|path| path.to_string_lossy().contains("learned"))
            .map(|path| fs::read_to_string(path).expect("text"))
            .collect()
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn type_at(daemon: &Daemon<FakeTransport>, text: &str) {
    let handle = daemon.processor_handle();
    let mut processor = gokeys_daemon::lock_processor(&handle);
    for c in text.chars() {
        processor.process(common::char_key(c));
    }
}

fn words(response: Response) -> Vec<String> {
    match response {
        Response::Learned(words) => words.into_iter().map(|word| word.text).collect(),
        other => panic!("{other:?}"),
    }
}

const SENTENCE: &str = "ddi hocj ddi hocj ddi hocj\n";

#[test]
fn what_was_learned_is_there_after_a_restart_and_only_the_person_can_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let mac = Mac::new("restart");
    let mut daemon = mac.start(learning_config());
    type_at(&daemon, SENTENCE);
    daemon.stop();
    let mode = fs::metadata(mac.file()).expect("file").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let mut next = mac.start(learning_config());
    assert_eq!(words(next.handle(Request::GetLearned)), ["học", "đi"]);
}

#[test]
fn it_writes_at_most_every_thirty_seconds_and_on_stop() {
    let mac = Mac::new("often");
    let mut daemon = mac.start(learning_config());
    let start = Instant::now();
    type_at(&daemon, SENTENCE);
    daemon.keep_learned(start + Duration::from_secs(29));
    assert!(!mac.file().exists());
    daemon.keep_learned(start + Duration::from_secs(31));
    assert!(mac.kept().contains("học"));

    type_at(&daemon, "laf nhaf laf nhaf laf nhaf\n");
    daemon.keep_learned(start + Duration::from_secs(60));
    assert!(!mac.kept().contains("nhà"));
    daemon.stop();
    assert!(mac.kept().contains("nhà"));

    // Nothing new, nothing written.
    fs::remove_file(mac.file()).expect("removed");
    daemon.keep_learned(start + Duration::from_secs(600));
    daemon.stop();
    assert!(!mac.file().exists());
}

#[test]
fn a_damaged_or_newer_file_is_set_aside_and_typing_goes_on() {
    for text in [
        "{ nonsense",
        r#"{"version":2,"words":{"học":9},"pairs":{},"corrections":{}}"#,
    ] {
        let mac = Mac::new("damaged");
        fs::write(mac.file(), text).expect("write");
        let mut daemon = mac.start(learning_config());
        assert!(!mac.file().exists(), "set aside");
        assert_eq!(mac.kept(), text, "its content stays");
        type_at(&daemon, SENTENCE);
        daemon.stop();
        assert_eq!(words(daemon.handle(Request::GetLearned)), ["học", "đi"]);

        // "Delete everything" means the copy as well.
        assert!(words(daemon.handle(Request::ClearLearned)).is_empty());
        assert_eq!(mac.kept(), "");
    }
}

#[test]
fn nothing_deleted_comes_back() {
    let mac = Mac::new("deleted");
    let mut daemon = mac.start(learning_config());
    type_at(&daemon, SENTENCE);
    daemon.stop();
    type_at(&daemon, "laf nhaf laf nhaf laf nhaf\n");
    let left = words(daemon.handle(Request::ForgetLearned("học".into())));
    assert_eq!(left, ["là", "nhà", "đi"]);
    assert!(!mac.kept().contains("học"), "at once, not in 30 seconds");

    daemon.handle(Request::ClearLearned);
    daemon.stop();
    assert_eq!(mac.kept(), "");
    assert!(words(mac.start(learning_config()).handle(Request::GetLearned)).is_empty());
}

#[test]
fn off_keeps_the_file_and_on_reads_it_again() {
    let mac = Mac::new("switch");
    let mut daemon = mac.start(learning_config());
    type_at(&daemon, SENTENCE);
    for off in [
        smart_config(),
        Config {
            smart_typing: false,
            ..learning_config()
        },
    ] {
        daemon.set_config(off);
        assert!(mac.kept().contains("học"), "nothing learned is lost");
        type_at(&daemon, "laf nhaf laf nhaf laf nhaf\n");
        // What was kept can still be seen, and deleted, while it is off.
        assert_eq!(words(daemon.handle(Request::GetLearned)), ["học", "đi"]);
        daemon.set_config(learning_config());
        assert_eq!(words(daemon.handle(Request::GetLearned)), ["học", "đi"]);
    }
    daemon.set_config(smart_config());
    let left = words(daemon.handle(Request::ForgetLearned("học".into())));
    assert_eq!(left, ["đi"]);
    assert!(!mac.kept().contains("học"));
    daemon.handle(Request::ClearLearned);
    assert_eq!(mac.kept(), "");
}

/// The copy is taken while the person types, under the lock every key needs.
#[test]
#[cfg_attr(debug_assertions, ignore = "only a release build says something")]
fn a_full_store_does_not_hold_up_a_key() {
    let letters = |mut n: usize| {
        let mut text = String::from("từ");
        for _ in 0..3 {
            text.push(char::from(b'a' + u8::try_from(n % 26).expect("letter")));
            n /= 26;
        }
        text
    };
    let mut full = Learned::default();
    for _ in 0..3 {
        for n in 0..5_000 {
            full.used(None, &letters(n));
        }
    }
    for n in 0..15_000 {
        full.used(
            Some(&letters(n % 4_999)),
            &letters((n * 7 + n / 4_999) % 5_000),
        );
    }
    let slowest = (0..20)
        .map(|_| {
            let start = Instant::now();
            let copy = full.clone();
            let taken = start.elapsed();
            assert!(!copy.to_save().is_empty());
            taken
        })
        .max()
        .expect("runs");
    println!("slowest copy: {slowest:?}");
    assert!(slowest < Duration::from_millis(5), "{slowest:?}");
}
