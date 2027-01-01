//! What typing teaches and what it must not, through the real processor and engine.

mod common;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gokeys_core::{AppId, Code, Config, Key, Language, Method};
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
    world.type_text("ddi\n");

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
    // "Delete everything" starts the count again.
    world.processor.set_learned(Learned::default());
    world.type_text("nhaf banhs test ");
    backspaces(&mut world, 5);
    world.type_text("tets ");
    assert!(learned(&world).correction("bánh", "test").is_none());
}

/// The promise in Settings: what is typed and not corrected is not kept.
#[test]
fn ordinary_typing_leaves_nothing() {
    let mut world = learning();
    for _ in 0..10 {
        world.type_text("minhf thuee car ddi hocj brief, test Ardia\n");
    }
    assert!(learned(&world).is_empty(), "{:?}", learned(&world));
}

/// The same doubled key that teaches `car` in a sentence teaches nothing here.
#[test]
fn nothing_private_reaches_the_file() {
    let teaches = |before: &str, text: &str, after: &str| {
        let mut world = learning();
        for _ in 0..5 {
            for part in [before, text, after] {
                world.type_text(part);
            }
        }
        !learned(&world).to_save().is_empty()
    };
    assert!(teaches("ddi ", "carr", " ddi\n"), "in a sentence");
    assert!(teaches("ddi ", "carr", "\n"), "at its end");
    for (before, after) in [
        ("", "\n"),
        ("ddi /", " ddi\n"),
        ("ddi /var/", "/log ddi\n"),
        ("ddi a@", ".com ddi\n"),
        ("ddi ", "_id ddi\n"),
        ("ddi ", "7 ddi\n"),
        ("ddi 7", " ddi\n"),
        ("ddi [", "] ddi\n"),
        ("ddi hello!", " ddi\n"),
        ("ddi ", "!hello ddi\n"),
    ] {
        assert!(!teaches(before, "carr", after), "{before}carr{after}");
    }

    // A password deleted and typed again at a prompt.
    let mut world = learning();
    for _ in 0..5 {
        world.type_text("test ");
        backspaces(&mut world, 5);
        world.type_text("tets\n");
    }
    assert!(learned(&world).is_empty());

    let mut world = learning();
    world.processor.note_secure_input(true);
    world.type_text("ddi carr ddi\n");
    world.processor.note_secure_input(false);
    let terminal = AppId::new("com.example.terminal");
    let mut apps = AppTable::new();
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
    world.type_text("ddi carr ddi\n");
    assert!(learned(&world).is_empty());
}

/// A word that is left out is not kept as the neighbour of another one either.
#[test]
fn a_word_left_out_is_no_neighbour() {
    for before in [
        "sudo ls\nhunter\n",
        "ddi a@hunter ",
        "ddi abc!hunter ",
        "ddi /var/hunter ",
        "ddi [hunter] ",
        "ddi hunter\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}",
    ] {
        for flip in [false, true] {
            let mut world = learning();
            for part in before.split_inclusive('\u{8}') {
                world.type_text(part.trim_end_matches('\u{8}'));
                backspaces(&mut world, usize::from(part.ends_with('\u{8}')));
            }
            world.type_text(if flip { "car " } else { "carr " });
            if flip {
                world.flip();
            }
            world.type_text("ddi\n");
            let json = saved(&world);
            assert!(!json.contains("hunter"), "{before:?} {flip}: {json}");
        }
    }
}

/// The flip key works at once everywhere, and what it says is kept by the same rules.
#[test]
fn a_flip_is_kept_only_where_a_word_is() {
    let keeps = |before: &str, after: &str| {
        let mut world = learning();
        world.type_text(before);
        world.flip();
        world.type_text(after);
        saved(&world).contains("car")
    };
    assert!(keeps("thuee car ", "ddi\n"));
    assert!(keeps("thuee car ", "\n"));
    for (before, after) in [
        ("car ", "\n"),
        ("ddi /car ", "ddi\n"),
        ("ddi a@car.", "com ddi\n"),
        ("ddi car_", "id ddi\n"),
    ] {
        assert!(!keeps(before, after), "{before}{after}");
    }
}

#[test]
fn a_path_may_start_a_line() {
    let mut world = learning();
    world.type_text("ddi thuee\n/car ");
    assert!(world.field().ends_with("\n/car "), "{}", world.field());
}

/// Deleted before the next word, it may have been a slip.
#[test]
fn a_deleted_correction_teaches_nothing() {
    let mut world = learning();
    world.type_text("ddi carr ");
    backspaces(&mut world, 4);
    world.type_text("nhaf ddi\n");
    assert!(learned(&world).is_empty());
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
    world.type_text("nha2\n");
    let json = saved(&world);
    assert!(json.contains("\"cả\""), "{json}");
}

#[test]
fn english_mode_and_the_switch_off_learn_nothing() {
    let mut english = World::new(Config {
        language: Language::English,
        ..learning_config()
    });
    english.type_text("ddi carr ddi carr ddi\n");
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
    world.type_text("ddi carr ");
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
        let dir = common::temp_dir(&format!("learn-{name}"));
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
        Response::Learned(learned) => learned.words.into_iter().map(|word| word.text).collect(),
        other => panic!("{other:?}"),
    }
}

/// Teaches `car` and `max`.
const SENTENCE: &str = "thuee carr anh maxx ddi\n";
/// Teaches `theme`.
const ANOTHER: &str = "suwar themee ddi\n";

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
    assert_eq!(words(next.handle(Request::GetLearned)), ["car", "max"]);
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
    assert!(mac.kept().contains("car"));

    type_at(&daemon, ANOTHER);
    daemon.keep_learned(start + Duration::from_secs(60));
    assert!(!mac.kept().contains("theme"));
    daemon.stop();
    assert!(mac.kept().contains("theme"));

    // Nothing new, nothing written.
    fs::remove_file(mac.file()).expect("removed");
    daemon.keep_learned(start + Duration::from_secs(600));
    daemon.stop();
    assert!(!mac.file().exists());
}

#[test]
fn a_damaged_or_newer_file_is_set_aside_and_typing_goes_on() {
    for text in ["{ nonsense", r#"{"version":2,"corrections":{}}"#] {
        let mac = Mac::new("damaged");
        fs::write(mac.file(), text).expect("write");
        let mut daemon = mac.start(learning_config());
        assert!(!mac.file().exists(), "set aside");
        assert_eq!(mac.kept(), text, "its content stays");
        type_at(&daemon, SENTENCE);
        daemon.stop();
        assert_eq!(words(daemon.handle(Request::GetLearned)), ["car", "max"]);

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
    type_at(&daemon, ANOTHER);
    let left = words(daemon.handle(Request::ForgetLearned("car".into())));
    assert_eq!(left, ["max", "theme"]);
    assert!(!mac.kept().contains("car"), "at once, not in 30 seconds");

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
        assert!(mac.kept().contains("car"), "nothing learned is lost");
        type_at(&daemon, ANOTHER);
        // What was kept can still be seen, and deleted, while it is off.
        assert_eq!(words(daemon.handle(Request::GetLearned)), ["car", "max"]);
        daemon.set_config(learning_config());
        assert_eq!(words(daemon.handle(Request::GetLearned)), ["car", "max"]);
    }
    daemon.set_config(smart_config());
    let left = words(daemon.handle(Request::ForgetLearned("car".into())));
    assert_eq!(left, ["max"]);
    assert!(!mac.kept().contains("car"));
    daemon.handle(Request::ClearLearned);
    assert_eq!(mac.kept(), "");
}

/// A copy that could not be read may hold any word: it is reported, so that it can be
/// deleted, and it does not outlive a word that is.
#[test]
fn an_unreadable_copy_is_reported_and_goes_with_a_deleted_word() {
    for config in [learning_config(), smart_config()] {
        let mac = Mac::new("unreadable");
        fs::write(mac.file(), r#"{"version":1,"corrections":"hunter"}"#).expect("write");
        let mut daemon = mac.start(config);
        let unreadable = |response| match response {
            Response::Learned(learned) => learned.unreadable,
            other => panic!("{other:?}"),
        };
        // With learning off the file is first read when somebody asks.
        daemon.handle(Request::GetLearned);
        assert!(unreadable(daemon.handle(Request::GetLearned)));
        assert!(mac.kept().contains("hunter"));
        assert!(!unreadable(
            daemon.handle(Request::ForgetLearned("car".into()))
        ));
        assert!(!mac.kept().contains("hunter"));
    }
}

#[test]
fn a_failed_deletion_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let mac = Mac::new("locked");
    let mut daemon = mac.start(learning_config());
    type_at(&daemon, SENTENCE);
    daemon.stop();
    let lock = |mode| {
        fs::set_permissions(&mac.dir, fs::Permissions::from_mode(mode)).expect("mode");
    };
    lock(0o500);
    let cleared = daemon.handle(Request::ClearLearned);
    let still = words(daemon.handle(Request::GetLearned));
    let forgotten = daemon.handle(Request::ForgetLearned("car".into()));
    lock(0o700);
    assert!(matches!(cleared, Response::Error(_)), "{cleared:?}");
    assert_eq!(still, ["car", "max"]);
    assert!(matches!(forgotten, Response::Error(_)), "{forgotten:?}");
    daemon.stop();
    assert!(!mac.kept().contains("car"), "written when it can be");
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
    for n in 0..5_000 {
        for previous in ["thuê", "mua", "bán", "rửa"] {
            full.correct(Some(previous), &letters(n), Choice::AsTyped, &letters(n));
        }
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

/* ---- people who type for weeks ---------------------------------------------- */

/// The Telex keys of a Vietnamese word, its tone at the end.
fn telex(word: &str) -> String {
    const LETTERS: [(&str, &str); 7] = [
        ("âầấẩẫậ", "aa"),
        ("ăằắẳẵặ", "aw"),
        ("êềếểễệ", "ee"),
        ("ôồốổỗộ", "oo"),
        ("ơờớởỡợ", "ow"),
        ("ưừứửữự", "uw"),
        ("đ", "dd"),
    ];
    const PLAIN: [&str; 6] = ["aàáảãạ", "eèéẻẽẹ", "iìíỉĩị", "oòóỏõọ", "uùúủũụ", "yỳýỷỹỵ"];
    let plain = PLAIN.iter().map(|row| (*row, &row[..1]));
    let rows: Vec<(&str, &str)> = LETTERS.into_iter().chain(plain).collect();
    let (mut keys, mut tone) = (String::new(), None);
    for c in word.chars() {
        let lower = c.to_lowercase().next().expect("a letter");
        let found = rows
            .iter()
            .find_map(|(row, keys)| Some((row.chars().position(|r| r == lower)?, *keys)));
        let (at, typed) = found.unwrap_or((0, ""));
        if at > 0 {
            tone = ['f', 's', 'r', 'x', 'j'].get(at - 1).copied();
        }
        let typed = if typed.is_empty() {
            lower.to_string()
        } else {
            typed.to_owned()
        };
        let mut typed = typed.chars();
        let first = typed.next().expect("a key");
        keys.push(if c.is_uppercase() {
            first.to_ascii_uppercase()
        } else {
            first
        });
        keys.extend(typed);
    }
    keys.extend(tone);
    keys
}

/// A sentence as the pieces to type: the keys, and what they are meant to show.
fn pieces(marked: &str) -> Vec<(String, String)> {
    let mut pieces = Vec::new();
    let mut rest = marked;
    while let Some(c) = rest.chars().next() {
        let (keys, text, len) = if let Some(inner) = rest.strip_prefix('{') {
            let (inner, _) = inner.split_once('}').expect("closed");
            let (kind, text) = inner.split_once(':').expect("marked");
            let keys = if kind == "en" {
                text.to_owned()
            } else {
                telex(text)
            };
            (keys, text, inner.len() + 2)
        } else {
            let word = c.is_alphabetic();
            let len = rest
                .find(|c: char| c.is_alphabetic() != word || c == '{')
                .unwrap_or(rest.len());
            let text = &rest[..len];
            (if word { telex(text) } else { text.to_owned() }, text, len)
        };
        pieces.push((keys, text.to_owned()));
        rest = &rest[len..];
    }
    pieces
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).expect("small")
    }
}

const WEEKS: usize = 4;

/// Four weeks of sentences: 200 a week in the person's own words and 20 of the
/// development sentences on their topic. None comes twice.
fn weeks(person: &str, topic: &str) -> Vec<Vec<String>> {
    let read = |name: &str| {
        let path = format!(
            "{}/../../data/smart/eval/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        fs::read_to_string(path).expect("data")
    };
    let rows = read("people.tsv");
    let of = |kind: &str| -> Vec<&str> {
        rows.lines()
            .filter_map(|line| line.strip_prefix(&format!("{person}\t{kind}\t")))
            .collect()
    };
    let frames = of("frame");
    let slots = ["thing", "name", "act"].map(|kind| (format!("{{{kind}}}"), of(kind)));
    let dev = read("dev.tsv");
    let mut others = dev.lines().filter_map(|line| {
        line.split_once(&format!("\t{topic}\t"))
            .map(|(_, text)| text)
    });
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let mut seen = std::collections::BTreeSet::new();
    (0..WEEKS)
        .map(|_| {
            let mut week = Vec::new();
            while week.len() < 220 {
                if week.len() % 11 == 10 {
                    week.push(others.next().expect("80 sentences a topic").to_owned());
                    continue;
                }
                let mut text = frames[dice.below(frames.len())].to_owned();
                for (slot, words) in &slots {
                    while text.contains(slot) {
                        let word = words[dice.below(words.len())];
                        let marked = if word.is_ascii() {
                            format!("{{en:{word}}}")
                        } else {
                            word.to_owned()
                        };
                        text = text.replacen(slot, &marked, 1);
                    }
                }
                if seen.insert(text.clone()) {
                    week.push(text);
                }
            }
            week
        })
        .collect()
}

/// Type the sentences as this person does: a wrong word is flipped `notices` times
/// in ten. Answers how many words there were, and how many goKeys got wrong.
fn type_sentences(
    world: &mut World,
    sentences: &[String],
    notices: usize,
    dice: &mut Dice,
) -> (usize, usize) {
    let (mut words, mut wrong) = (0, 0);
    for sentence in sentences {
        let mut pieces = pieces(sentence);
        pieces.push(("\n".into(), "\n".into()));
        for pair in pieces.windows(2) {
            let [(keys, text), (mark, _)] = pair else {
                unreachable!("two at a time")
            };
            if !text.chars().all(char::is_alphabetic) {
                // The first character of a mark was typed with the word before it.
                world.type_text(&text[text.chars().next().map_or(0, char::len_utf8)..]);
                continue;
            }
            world.type_text(keys);
            let mark = mark.chars().next().expect("a mark").to_string();
            world.type_text(&mark);
            words += 1;
            if !world.field().ends_with(&format!("{text}{mark}")) {
                wrong += 1;
                if dice.below(10) < notices {
                    world.flip();
                }
            }
        }
    }
    (words, wrong)
}

/// Mistakes per 1,000 words in each week.
fn mistakes(person: &str, topic: &str, learning: bool) -> Vec<f64> {
    let mut kept = Learned::default();
    let mut dice = Dice(0xD1B5_4A32_D192_ED03);
    weeks(person, topic)
        .iter()
        .map(|week| {
            // Each week the Mac restarts.
            let mut world = World::new(Config {
                learn_typing: learning,
                ..smart_config()
            });
            world.processor.set_learned(kept.clone());
            let (words, wrong) = type_sentences(&mut world, week, 8, &mut dice);
            if let Some(learned) = world.processor.learned() {
                kept = learned.to_save();
            }
            1_000.0 * wrong as f64 / words as f64
        })
        .collect()
}

const PEOPLE: [(&str, &str); 4] = [
    ("developer", "office_dev"),
    ("student", "study"),
    ("shop", "shopping"),
    ("gamer", "gaming"),
];

#[test]
fn people_make_fewer_corrections_every_week() {
    for (person, topic) in PEOPLE {
        let today = mistakes(person, topic, false);
        let learning = mistakes(person, topic, true);
        println!("{person:10} off {today:5.1?}  learning {learning:5.1?}");
        assert!(learning[3] <= 0.7 * learning[0], "{person}: {learning:?}");
        let sum = |weeks: &[f64]| weeks.iter().sum::<f64>();
        assert!(sum(&learning) < sum(&today), "{person}");
    }
}

fn after_four_weeks(person: &str, topic: &str, notices: usize) -> Learned {
    let mut world = learning();
    let mut dice = Dice(0xD1B5_4A32_D192_ED03);
    for week in weeks(person, topic) {
        type_sentences(&mut world, &week, notices, &mut dice);
    }
    learned(&world).to_save()
}

#[test]
fn never_correcting_teaches_nothing() {
    for (person, topic) in PEOPLE {
        let kept = after_four_weeks(person, topic, 0);
        assert!(kept.is_empty(), "{person}: {kept:?}");
    }
}

#[test]
fn a_strangers_habits_do_no_harm() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/smart/eval/dev.tsv");
    let dev = fs::read_to_string(path).expect("data");
    let dev: Vec<String> = dev
        .lines()
        .map(|line| line.rsplit('\t').next().expect("a sentence").to_owned())
        .collect();
    let wrong = |kept: &Learned| {
        let mut world = learning();
        world.processor.set_learned(kept.clone());
        type_sentences(&mut world, &dev, 0, &mut Dice(1))
    };
    let (words, before) = wrong(&Learned::default());
    let mut worse = false;
    for (person, topic) in PEOPLE {
        let (_, after) = wrong(&after_four_weeks(person, topic, 8));
        println!("{person:10} {before} -> {after} wrong of {words}");
        // A phrase one person corrected is now and then another's.
        worse |= after > before + words / 1_000;
    }
    assert!(!worse, "someone's habits broke another person's sentences");
}
