//! End to end: keys through the real processor, engine and injector, read back
//! from a text field.
//!
//! The unit tests in `gokeys-macos` prove one edit at a time. This types whole
//! random streams — words, spaces, Backspaces, Return, arrows, clicks, app
//! switches, Cmd shortcuts that paste, and posts the OS refuses — and holds two
//! rules after every key:
//!
//! 1. text that was in the field before the current word never changes, unless
//!    the user pressed Backspace into it;
//! 2. the TCVN3, VNI Windows, Unicode compound and CP1258 fields, decoded, hold
//!    the same letters as the Unicode field for the same keys.
//!
//! The field model is [`gokeys_platform::testing::TextField`], the same one the
//! injector's own tests use. Nothing here touches a window server: the injector
//! posts into a sink that applies each event to the field, and can refuse, the
//! way a lost post-event grant does.

#![cfg(target_os = "macos")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use gokeys_core::{convert, AppId, Code, Config, ConvertOptions, Encoding, Key, Modifiers};
use gokeys_daemon::processor::Processor;
use gokeys_macos::probe::{self, Posted};
use gokeys_macos::CgEventInjector;
use gokeys_platform::testing::TextField;
use gokeys_platform::{Disposition, KeyProcessor};

/// Fixed, so a failure is one line to re-run rather than a mystery. Every seed
/// runs all five encodings.
const SEEDS: [u64; 4] = [7, 11, 23, 42];

/// One key in this many is refused by the OS, in every encoding at once, so the
/// five runs stay comparable. The refusal is every action whose index is
/// `REFUSED_AT` mod this; a pass-through key cannot be refused — the OS types
/// it straight into the field — so only an injected key counts.
const REFUSED_EVERY: usize = 23;
const REFUSED_AT: usize = 7;

/// What a Cmd+V pastes. No spaces: a paste is one word as far as the field is
/// concerned.
const PASTED: &str = "xyz";

/// The invisible characters the per-app workarounds post before a replacement;
/// they are not letters, so they never take part in a comparison.
const SENTINELS: [char; 2] = ['\u{202F}', '\u{200C}'];

/// The frontmost app, `None` for one with no bundle id.
const APPS: &[Option<&str>] = &[
    None,
    Some("com.google.Chrome"),
    Some("com.apple.Safari"),
    Some("com.apple.Spotlight"),
    Some("com.sublimetext.3"),
    Some("com.example.editor"),
    Some("company.thebrowser.Browser"),
];

#[test]
fn a_random_stream_never_loses_text_and_every_charset_agrees() {
    let _probe = Probe::new();
    let refusals: usize = SEEDS.into_iter().map(run_seed).sum();
    assert!(refusals > 0, "the refused-post path never ran");
}

/// The two cases the reviewer probed by hand (#74): a shortcut pastes between
/// two keys, and a new session means the injector's counts no longer describe
/// the field, so one Backspace deletes exactly one character.
#[test]
fn the_reviewer_cases_stay_fixed() {
    let _probe = Probe::new();
    let config = configs_for(3)[0].1.clone();

    // a, Cmd+V "xyz", s -> "axyzs": the shortcut ends the word, so `s` does not
    // rewrite across the paste.
    let mut world = probe_world(Encoding::Unicode, &config);
    world.key(Key::new(Code::Char('a')));
    world.paste();
    world.key(Key::new(Code::Char('s')));
    assert_eq!(world.text(), "axyzs");

    // `as` in a two-code charset, then the caret belongs to another field that
    // holds "xyz": one Backspace deletes one character, not the two codes the
    // stack still remembers from before the switch.
    let mut world = probe_world(Encoding::Cp1258, &config);
    for character in "as".chars() {
        world.key(Key::new(Code::Char(character)));
    }
    world.switch_to(None);
    world.other_field("xyz");
    world.key(Key::new(Code::Backspace));
    assert_eq!(world.text(), "xy");
}

/// One world, alone, with its own single-field sink installed.
fn probe_world(encoding: Encoding, config: &Config) -> World {
    let posting = Arc::new(Posting::new(1));
    probe::set_sink(Some(Box::new({
        let posting = Arc::clone(&posting);
        move |posted: Posted<'_>| posting.post(posted)
    })));
    World::new(encoding, "probe", config, &posting, 0)
}

fn run_seed(seed: u64) -> usize {
    let actions = script(seed);
    let mut panics = 0;
    let mut refusals = 0;

    for (variant, config) in configs_for(seed) {
        let posting = Arc::new(Posting::new(Encoding::ALL.len()));
        probe::set_sink(Some(Box::new({
            let posting = Arc::clone(&posting);
            move |posted: Posted<'_>| posting.post(posted)
        })));
        let mut worlds: Vec<World> = Encoding::ALL
            .iter()
            .enumerate()
            .map(|(slot, encoding)| World::new(*encoding, variant, &config, &posting, slot))
            .collect();

        for (index, action) in actions.iter().enumerate() {
            posting.key.store(index, Ordering::Relaxed);
            for world in &mut worlds {
                let before: Vec<char> = world.text().chars().collect();
                if world.apply(*action) {
                    panics += 1;
                    world.assert_the_key_survived(*action, &before, seed, index, &actions);
                }
                world.check(seed, index, &actions);
            }
            check_charsets(&worlds, seed, index, &actions);
        }
        refusals += posting.refusals();
    }

    if panics > 0 {
        // Not a failure: the guard's job is exactly this. Worth seeing under
        // `--nocapture` while the engine still panics.
        println!("seed {seed}: {panics} keys panicked and passed through");
    }
    refusals
}

/// The five fields, decoded, must read the same.
fn check_charsets(worlds: &[World], seed: u64, index: usize, actions: &[Action]) {
    let unicode: Vec<char> = worlds[0].chars();
    for world in &worlds[1..] {
        let got = world.decoded();
        // TCVN3 has one byte for both cases of a toned vowel, and `convert`
        // reads that byte as lower case by design (its own tests pin the upper
        // case as lost). The engine types `}` as a capital horn — `oj}` gives
        // `oỰ`, as the legacy build does — so TCVN3 cannot hold the case and
        // only this charset is compared without it. The other three are exact.
        let same = if world.encoding == Encoding::Tcvn3 {
            lower(got.iter().copied()).eq(lower(unicode.iter().copied()))
        } else {
            got == unicode
        };
        if same {
            continue;
        }
        let at = unicode
            .iter()
            .zip(&got)
            .position(|(left, right)| left != right)
            .unwrap_or(unicode.len().min(got.len()));
        let from = at.saturating_sub(12);
        panic!(
            "seed {seed} ({}, {:?}): {:?} into {:?} does not hold the Unicode letters after `{}`, first at {at}\n  \
             unicode: {:?}\n  raw: {:?}\n  {}: {:?}\n  keys: {}",
            world.config,
            world.app,
            world.encoding,
            world.app,
            render(actions[index]),
            &unicode[from..],
            worlds[0].text().chars().rev().take(40).collect::<String>(),
            world.encoding.label(),
            &got[from..],
            trace(actions, index),
        );
    }
}

// ---- the field, one per charset ------------------------------------------

struct World {
    processor: Processor,
    posting: Arc<Posting>,
    /// Which charset's field this world types into.
    slot: usize,
    encoding: Encoding,
    /// The config variant this world runs, for failure messages.
    config: &'static str,
    /// The frontmost app, for failure messages.
    app: Option<&'static str>,
    /// The text that must not change: everything before the current word.
    committed: Vec<char>,
}

impl World {
    fn new(
        encoding: Encoding,
        variant: &'static str,
        config: &Config,
        posting: &Arc<Posting>,
        slot: usize,
    ) -> Self {
        let mut config = config.clone();
        config.encoding = encoding;
        Self {
            processor: Processor::new(config, Box::new(CgEventInjector::new())),
            posting: Arc::clone(posting),
            slot,
            encoding,
            config: variant,
            app: None,
            committed: Vec::new(),
        }
    }

    fn field(&self) -> MutexGuard<'_, TextField> {
        self.posting.fields[self.slot]
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn text(&self) -> String {
        self.field().text()
    }

    fn chars(&self) -> Vec<char> {
        self.text()
            .chars()
            .filter(|c| !SENTINELS.contains(c))
            .collect()
    }

    /// What the field holds, in Unicode: a legacy charset holds bytes, so they
    /// are decoded back to the letters the user reads.
    fn decoded(&self) -> Vec<char> {
        let raw = self.text();
        let letters: String = raw.chars().filter(|c| !SENTINELS.contains(c)).collect();
        if self.encoding == Encoding::Unicode {
            letters.chars().collect()
        } else {
            convert(
                &letters,
                &ConvertOptions {
                    from: self.encoding,
                    to: Encoding::Unicode,
                    ..ConvertOptions::default()
                },
            )
            .chars()
            .collect()
        }
    }

    /// One action against the processor. Returns whether a panic had to be
    /// caught, which only `Action::Key` can do.
    fn apply(&mut self, action: Action) -> bool {
        self.posting.active.store(self.slot, Ordering::Relaxed);
        match action {
            Action::Key(key) => self.key(key),
            Action::Click => {
                self.processor.note_pointer();
                false
            }
            Action::Switch(app) => {
                self.switch_to(app);
                false
            }
            Action::Paste => self.paste(),
        }
    }

    /// One key through the processor, then the field for whatever the OS still
    /// types.
    fn key(&mut self, key: Key) -> bool {
        let (disposition, panicked) = self.press(key);
        if disposition == Disposition::PassThrough && !key.mods.is_shortcut() {
            self.type_through(key);
        }
        panicked
    }

    /// The guard's promise: the word is dropped, the key is not. What the field
    /// held is still there, and the user's key was typed on top of it.
    fn assert_the_key_survived(
        &self,
        action: Action,
        before: &[char],
        seed: u64,
        index: usize,
        actions: &[Action],
    ) {
        let Action::Key(key) = action else {
            unreachable!("only a key can panic the engine");
        };
        let mut expected = before.to_vec();
        typed(key, &mut expected);
        assert_eq!(
            self.text().chars().collect::<Vec<_>>(),
            expected,
            "seed {seed}: a panic at `{}` lost the key\n  keys: {}",
            render(action),
            trace(actions, index),
        );
    }

    /// `run_guarded` is the tap's own guard, so a panicking word is recovered
    /// here exactly as it is in production.
    fn press(&mut self, key: Key) -> (Disposition, bool) {
        match probe::run_guarded(&mut self.processor, key) {
            Some(disposition) => (disposition, false),
            None => (Disposition::PassThrough, true),
        }
    }

    /// The OS types the key: this is what a pass-through disposition promises.
    fn type_through(&mut self, key: Key) {
        let mut field = self.field();
        match key.code {
            Code::Char(character) => field.insert(&character.to_string()),
            Code::Space => field.insert(" "),
            Code::Return => field.insert("\n"),
            Code::Backspace => field.backspace(),
            _ => {}
        }
    }

    fn switch_to(&mut self, app: Option<&'static str>) {
        self.app = app;
        match app {
            Some(app) => self.processor.note_app(&AppId::new(app)),
            None => self.processor.note_foreground(),
        }
        // Whether one Backspace deletes a whole character or one code is the
        // app's behaviour, not a guess: the injector's own rule decides the
        // presses, so the field deletes the same way.
        let clustered = probe::app_clusters_combining_marks(self.encoding, app);
        self.field().set_clustered(clustered);
    }

    /// Cmd+V: the shortcut belongs to the OS, then the OS pastes.
    fn paste(&mut self) -> bool {
        let key = Key::new(Code::Char('v')).with_mods(Modifiers {
            cmd: true,
            ..Modifiers::NONE
        });
        let (disposition, _) = self.press(key);
        assert_eq!(disposition, Disposition::PassThrough, "a shortcut passes");
        self.field().insert(PASTED);
        false
    }

    /// The field now belongs to another app and holds `text`: nothing in it came
    /// from this engine, and the injector's counts describe neither.
    fn other_field(&mut self, text: &str) {
        *self.field() = TextField::default();
        self.field().insert(text);
    }

    /// Rule 1, after every key.
    fn check(&mut self, seed: u64, index: usize, actions: &[Action]) {
        let action = actions[index];
        let text: Vec<char> = self.text().chars().collect();

        if is_backspace(action) {
            // A Backspace may eat into the text before the word, but only from
            // its end: nothing earlier may move.
            while self.committed.len() > text.len() {
                self.committed.pop();
            }
        } else if breaks_the_word(action) {
            // A break may rewrite the word in flight (restore-if-invalid,
            // quick start/end), but it must not reach into the text before it:
            // the space that ends this word joins that text only after the
            // break itself has been checked.
            self.assert_committed(&text, seed, action, index, actions);
            self.committed = text;
            return;
        }
        self.assert_committed(&text, seed, action, index, actions);
    }

    fn assert_committed(
        &self,
        text: &[char],
        seed: u64,
        action: Action,
        index: usize,
        actions: &[Action],
    ) {
        assert!(
            text.starts_with(&self.committed),
            "seed {seed} ({}, {:?}): `{}` changed text that was already there\n  \
             committed: {:?}\n  now:       {:?}\n  keys: {}",
            self.config,
            self.app,
            render(action),
            self.committed,
            text,
            trace(actions, index),
        );
    }
}

// ---- the posting sink ----------------------------------------------------

/// Where the injector posts when a test owns the process: each encoding's
/// field, which one is active, and which key is being typed (so the same key is
/// refused in every encoding).
struct Posting {
    fields: Vec<Arc<Mutex<TextField>>>,
    active: AtomicUsize,
    key: AtomicUsize,
    refusals: AtomicUsize,
}

impl Posting {
    fn new(encodings: usize) -> Self {
        Self {
            fields: (0..encodings)
                .map(|_| Arc::new(Mutex::new(TextField::default())))
                .collect(),
            active: AtomicUsize::new(0),
            key: AtomicUsize::new(0),
            refusals: AtomicUsize::new(0),
        }
    }

    /// Posts refused, for the proof that this path ran.
    fn refusals(&self) -> usize {
        self.refusals.load(Ordering::Relaxed)
    }

    /// True for the one key in twenty-three the OS refuses.
    fn refusing(&self) -> bool {
        self.key.load(Ordering::Relaxed) % REFUSED_EVERY == REFUSED_AT
    }

    /// Apply one posted event to the active field; `false` is a refused post.
    fn post(&self, posted: Posted<'_>) -> bool {
        if self.refusing() {
            self.refusals.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let slot = self.active.load(Ordering::Relaxed);
        let mut field = self.fields[slot]
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match probe::typing(posted) {
            probe::Typing::Backspace => field.backspace(),
            probe::Typing::SelectLeft => field.select_left(),
            probe::Typing::Space => field.insert(" "),
            probe::Typing::Return => field.insert("\n"),
            // A caret move or Tab at the end of the field changes no text.
            probe::Typing::Nothing => {}
            probe::Typing::Text(text) => field.insert(text),
        }
        true
    }
}

/// The sink is process-global: one test at a time, and out again even on a
/// panic, or a failure here would type into the next test.
struct Probe {
    _lock: MutexGuard<'static, ()>,
}

impl Probe {
    fn new() -> Self {
        static LOCK: Mutex<()> = Mutex::new(());
        let lock = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Self { _lock: lock }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        probe::set_sink(None);
    }
}

// ---- the script ----------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Key(Key),
    Click,
    Switch(Option<&'static str>),
    Paste,
}

fn configs_for(seed: u64) -> [(&'static str, Config); 2] {
    let checking = Config {
        spell_checking: true,
        quick_start_consonant: true,
        quick_end_consonant: true,
        // Both workarounds on and off across the seeds, since the sentinel and
        // the selection replace different text.
        fix_recommend_browser: seed % 2 == 0,
        fix_chromium_browser: seed % 3 == 1,
        ..Config::default()
    };
    // The settings that let the engine rewrite a word the user has finished:
    // restore an invalid word, place the tone the modern way, no spelling gate.
    // They are not only the defaults, and they change what a word break emits.
    let rewriting = Config {
        spell_checking: false,
        modern_orthography: true,
        restore_if_wrong_spelling: true,
        ..checking.clone()
    };
    [("checking", checking), ("rewriting", rewriting)]
}

/// English words Telex rewrites, and bare horn keys after a toned letter. Each
/// is typed after a word and a space: the space is text the engine must never
/// touch, and the word in front is what an over-long back count would reach.
const AFTER_A_WORD: &[&str] = &[
    "warsaw", "warfare", "western", "werewolf", "wearable", "twosome", "swoosh", "as[", "isw",
    "oj}",
];
const FRONT_WORD: &str = "ban";

fn script(seed: u64) -> Vec<Action> {
    let mut rng = Rng::new(seed);
    let mut actions = Vec::new();

    // The lengths either side of the engine's 32-cell buffer, and one far past
    // it: the quick-consonant pass has been seen to panic at exactly 32, and a
    // panic must still type the key.
    let mut words: Vec<String> = [31, 32, 33, 64]
        .iter()
        .map(|length| word(&mut rng, *length))
        .collect();
    for known in [
        "tieengs", "vieejt", "nuwowcs", "ddaast", "as", "uow", "atoans", "ddi", "aa",
    ] {
        let at = rng.below(words.len() + 1);
        words.insert(at, known.to_owned());
    }
    for _ in 0..20 {
        let length = rng.below(8) + 1;
        let at = rng.below(words.len() + 1);
        words.insert(at, word(&mut rng, length));
    }

    for target in AFTER_A_WORD {
        for character in FRONT_WORD.chars().chain([' ']) {
            let key = if character == ' ' {
                Key::new(Code::Space)
            } else {
                Key::new(Code::Char(character))
            };
            actions.push(Action::Key(key));
        }
        for character in target.chars() {
            actions.push(Action::Key(Key::new(Code::Char(character))));
        }
        actions.push(break_action(&mut rng));
    }

    for word in words {
        for character in word.chars() {
            actions.push(Action::Key(Key::new(Code::Char(character))));
            if rng.chance(8) {
                actions.push(Action::Key(Key::new(Code::Backspace)));
            }
        }
        actions.push(break_action(&mut rng));
    }
    actions
}

fn word(rng: &mut Rng, length: usize) -> String {
    // Mostly letters; the marks turn pairs into Vietnamese characters, and `z`
    // takes one away again.
    const LETTERS: &[char] = &[
        'a', 'e', 'i', 'o', 'u', 'y', 'b', 'c', 'd', 'g', 'h', 'k', 'l', 'm', 'n', 'p', 'q', 'r',
        's', 't', 'v',
    ];
    const MARKS: &[char] = &['s', 'f', 'r', 'j', 'w', 'x', 'z', 'd'];
    (0..length)
        .map(|_| {
            if rng.chance(18) {
                MARKS[rng.below(MARKS.len())]
            } else {
                LETTERS[rng.below(LETTERS.len())]
            }
        })
        .collect()
}

fn break_action(rng: &mut Rng) -> Action {
    match rng.below(100) {
        0..=54 => Action::Key(Key::new(Code::Space)),
        55..=63 => Action::Key(Key::new(Code::Return)),
        64..=71 => Action::Key(Key::new(Code::Left)),
        72..=77 => Action::Key(Key::new(Code::Right)),
        78..=82 => Action::Key(Key::new(Code::Up)),
        83..=85 => Action::Key(Key::new(Code::Down)),
        86..=90 => Action::Click,
        91..=96 => Action::Switch(APPS[rng.below(APPS.len())]),
        _ => Action::Paste,
    }
}

fn is_backspace(action: Action) -> bool {
    matches!(
        action,
        Action::Key(Key {
            code: Code::Backspace,
            ..
        })
    )
}

/// Anything that ends the word in flight: a break key, a click, an app change
/// or a shortcut. The text up to here is what must never move.
fn breaks_the_word(action: Action) -> bool {
    match action {
        Action::Key(key) => {
            matches!(
                key.code,
                Code::Space
                    | Code::Return
                    | Code::Backspace
                    | Code::Tab
                    | Code::Escape
                    | Code::Left
                    | Code::Right
                    | Code::Up
                    | Code::Down
            ) || key.mods.is_shortcut()
        }
        Action::Click | Action::Switch(_) | Action::Paste => true,
    }
}

/// The characters of `chars`, each lowered. `char::to_lowercase` can yield more
/// than one character, so the pieces are flattened out.
fn lower(chars: impl Iterator<Item = char>) -> impl Iterator<Item = char> {
    chars.flat_map(char::to_lowercase)
}

/// The character the OS types for a pass-through key, into a plain buffer.
fn typed(key: Key, into: &mut Vec<char>) {
    match key.code {
        Code::Char(character) => into.push(character),
        Code::Space => into.push(' '),
        Code::Return => into.push('\n'),
        Code::Backspace => {
            into.pop();
        }
        _ => {}
    }
}

fn render(action: Action) -> String {
    match action {
        Action::Key(key) => match key.code {
            Code::Char(character) => character.to_string(),
            Code::Space => "␣".to_owned(),
            Code::Return => "⏎".to_owned(),
            Code::Backspace => "⌫".to_owned(),
            Code::Left => "←".to_owned(),
            Code::Right => "→".to_owned(),
            Code::Up => "↑".to_owned(),
            Code::Down => "↓".to_owned(),
            Code::Tab => "⇥".to_owned(),
            Code::Escape => "⎋".to_owned(),
            other => format!("<{other:?}>"),
        },
        Action::Click => "|click|".to_owned(),
        Action::Switch(Some(app)) => format!("[{app}]"),
        Action::Switch(None) => "[app]".to_owned(),
        Action::Paste => "|paste|".to_owned(),
    }
}

/// A shortened key list, for a failure message: the last forty actions.
fn trace(actions: &[Action], upto: usize) -> String {
    let start = upto.saturating_sub(40);
    actions[start..=upto]
        .iter()
        .map(|action| render(*action))
        .collect()
}

/// A deterministic generator: same seed, same keys, on every machine.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(limit).expect("small limit")).expect("small")
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

// ---- a word a break key ends (restore_if_wrong_spelling) -------------------

/// What the recording sink saw, in order.
///
/// Keycodes are the HIToolbox ones the injector posts: 36 Return, 48 Tab, 49
/// Space, 51 delete, 123 left arrow. Recorded rather than translated so the
/// order and the modifiers survive into the assertions.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    /// A virtual keycode and the flags it was posted with.
    Key(u16, u64),
    /// Characters, already in the target encoding.
    Text(String),
}

impl Seen {
    /// Apply one posted event to a plain field.
    fn apply(&self, field: &mut String) {
        match self {
            Seen::Text(text) => field.push_str(text),
            Seen::Key(51, _) => {
                field.pop();
            }
            Seen::Key(36, _) => field.push('\n'),
            Seen::Key(48, _) => field.push('\t'),
            Seen::Key(49, _) => field.push(' '),
            // A caret move changes no text.
            Seen::Key(_, _) => {}
        }
    }
}

/// Install a sink that records instead of posting; `slow` adds a delay to every
/// post, the injector's stand-in for a window server that is thinking.
fn recording_sink(slow: bool) -> (probe::Sink, Arc<Mutex<Vec<Seen>>>) {
    let events: Arc<Mutex<Vec<Seen>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&events);
    let sink: probe::Sink = Box::new(move |posted: Posted<'_>| {
        if slow {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        let mut events = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match posted {
            Posted::Key(code, flags) => events.push(Seen::Key(code, flags)),
            Posted::Text(text) => events.push(Seen::Text(text.to_owned())),
        }
        true
    });
    (sink, events)
}

const SHIFT_FLAG: u64 = 0x0002_0000;
const KVK_DELETE: u16 = 51;
const KVK_RETURN: u16 = 36;
const KVK_TAB: u16 = 48;

/// One break key that ends a word.
struct Break {
    name: &'static str,
    code: Code,
    mods: Modifiers,
    /// The keycode a named replay must post; `None` for a character, which is
    /// replayed as text.
    keycode: Option<u16>,
    /// What the field holds after the key went through.
    terminator: &'static str,
}

fn breaks() -> [Break; 5] {
    [
        Break {
            name: "Return",
            code: Code::Return,
            mods: Modifiers::default(),
            keycode: Some(KVK_RETURN),
            terminator: "\n",
        },
        Break {
            name: "Shift+Return",
            code: Code::Return,
            mods: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            keycode: Some(KVK_RETURN),
            terminator: "\n",
        },
        Break {
            name: "Tab",
            code: Code::Tab,
            mods: Modifiers::default(),
            keycode: Some(KVK_TAB),
            terminator: "\t",
        },
        Break {
            name: "Left",
            code: Code::Left,
            mods: Modifiers::default(),
            keycode: Some(123),
            terminator: "",
        },
        Break {
            name: "period",
            code: Code::Char('.'),
            mods: Modifiers::default(),
            keycode: None,
            terminator: ".",
        },
    ]
}

/// A word the engine puts back when a break key ends it must reach the app in
/// the order a chat box reads it: the deletes, then the restored word, then the
/// key **once**, with the modifiers the user pressed.
///
/// Driven with a hand-made `Edit` because `restore_if_wrong_spelling` does not
/// produce one for these keys yet (core-finish is landing that); the shape is
/// exactly the one the host will see: `Edit::Replace { replay:
/// YesAndStartNewSession }` with the restored text. The word is ASCII so the
/// five encodings type the same characters and the assertion can be exact; the
/// encodings still take their own posting path.
#[test]
fn a_restored_word_arrives_before_the_break_key_and_the_key_exactly_once() {
    use gokeys_core::{Edit, Ext, Key, Replay};
    use gokeys_platform::Injector;

    const WORD: &str = "tieengs";
    let edit = Edit::Replace {
        back: WORD.len() as u16,
        text: WORD.to_owned(),
        replay: Replay::YesAndStartNewSession,
        ext: Ext::WordBreak,
    };

    for slow in [false, true] {
        for encoding in Encoding::ALL {
            for item in breaks() {
                let _probe = Probe::new();
                let (sink, events) = recording_sink(slow);
                probe::set_sink(Some(sink));

                let config = Config {
                    encoding,
                    restore_if_wrong_spelling: true,
                    // Off, so the event list is the order itself and not the
                    // order plus a sentinel; the sentinel path has its own
                    // assertion below.
                    fix_recommend_browser: false,
                    ..Config::default()
                };
                let mut injector = CgEventInjector::new();
                injector.apply_settings(&config);
                // The word is in the field, so the injector's lengths describe
                // it: `back` cannot be applied honestly to an empty stack.
                for character in WORD.chars() {
                    injector.passed_through(Key::new(Code::Char(character)), Ext::NormalKey);
                }

                assert!(
                    injector.apply(&edit),
                    "{} / {encoding:?} / slow={slow}: the replacement must be posted",
                    item.name
                );
                let key = Key {
                    code: item.code,
                    caps: false,
                    mods: item.mods,
                };
                assert!(
                    injector.replay(key),
                    "{} / {encoding:?} / slow={slow}: the key itself must be replayed",
                    item.name
                );

                let seen = events
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let context = format!("{} / {encoding:?} / slow={slow}", item.name);

                // 1. The deletes come first, all of them, before any text.
                let first_text = seen
                    .iter()
                    .position(|event| matches!(event, Seen::Text(_)))
                    .unwrap_or(seen.len());
                let deletes = seen
                    .iter()
                    .take_while(|event| matches!(event, Seen::Key(KVK_DELETE, _)))
                    .count();
                assert_eq!(
                    deletes,
                    WORD.len(),
                    "{context}: every character of the wrong word is deleted first, got {seen:?}"
                );
                assert_eq!(
                    first_text, deletes,
                    "{context}: the delete batch must not be split by text"
                );

                // 2. The key is last, exactly once.
                let key_events = seen
                    .iter()
                    .filter(|event| match (item.keycode, event) {
                        (Some(keycode), Seen::Key(code, _)) => *code == keycode,
                        (None, Seen::Text(text)) => text == item.terminator,
                        _ => false,
                    })
                    .count();
                assert_eq!(
                    key_events, 1,
                    "{context}: the app must see the key exactly once, got {seen:?}"
                );
                match item.keycode {
                    Some(keycode) => assert_eq!(
                        seen.last(),
                        Some(&Seen::Key(keycode, expected_flags(&item))),
                        "{context}: the key is last and keeps its own modifiers"
                    ),
                    None => assert_eq!(
                        seen.last(),
                        Some(&Seen::Text(item.terminator.to_owned())),
                        "{context}: the character is last"
                    ),
                }

                // 3. The field: the restored word, then what the key does.
                let mut field = WORD.to_owned();
                for event in &seen {
                    event.apply(&mut field);
                }
                assert_eq!(
                    field,
                    format!("{WORD}{}", item.terminator),
                    "{context}: the restored word must be in place before the key"
                );
            }
        }
    }

    // The shipping default has the autocomplete workaround on, which posts one
    // invisible sentinel before the deletes. That sentinel is allowed to be
    // first — it is the first thing the app must see — but nothing else about
    // the order may change.
    for encoding in Encoding::ALL {
        let _probe = Probe::new();
        let (sink, events) = recording_sink(false);
        probe::set_sink(Some(sink));

        let config = Config {
            encoding,
            restore_if_wrong_spelling: true,
            fix_recommend_browser: true,
            ..Config::default()
        };
        let mut injector = CgEventInjector::new();
        injector.apply_settings(&config);
        for character in WORD.chars() {
            injector.passed_through(Key::new(Code::Char(character)), Ext::NormalKey);
        }
        assert!(injector.apply(&edit), "{encoding:?}: the replacement");
        assert!(
            injector.replay(Key {
                code: Code::Return,
                caps: false,
                mods: Modifiers::default(),
            }),
            "{encoding:?}: the key"
        );

        let seen = events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        assert!(
            matches!(seen.first(), Some(Seen::Text(text)) if SENTINELS.iter().any(|sentinel| text.starts_with(*sentinel))),
            "{encoding:?}: the workaround's sentinel goes first, got {seen:?}"
        );
        assert_eq!(
            seen.last(),
            Some(&Seen::Key(KVK_RETURN, 0)),
            "{encoding:?}: the Return is still last and still one"
        );
        assert_eq!(
            seen.iter()
                .filter(|event| **event == Seen::Key(KVK_RETURN, 0))
                .count(),
            1,
            "{encoding:?}: exactly one Return with the workaround on"
        );
    }
}

fn expected_flags(item: &Break) -> u64 {
    if item.mods.shift {
        SHIFT_FLAG
    } else {
        0
    }
}

/// Cmd+Enter sends in a chat app, so it is a shortcut and is never rewritten:
/// the processor lets the OS type it, and the app sees exactly one Return with
/// Cmd on it (the test types nothing itself, which is the point).
#[test]
fn a_command_return_is_a_shortcut_and_the_app_sees_exactly_one() {
    let _probe = Probe::new();
    let (sink, events) = recording_sink(false);
    probe::set_sink(Some(sink));

    let mut processor = Processor::new(Config::default(), Box::new(CgEventInjector::new()));
    for character in "tieengs".chars() {
        processor.process(Key::new(Code::Char(character)));
    }
    events
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clear();

    let return_key = Key {
        code: Code::Return,
        caps: false,
        mods: Modifiers {
            cmd: true,
            ..Modifiers::default()
        },
    };
    assert_eq!(
        processor.process(return_key),
        Disposition::PassThrough,
        "a shortcut is the OS's to type, never ours to rewrite"
    );
    assert!(
        events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_empty(),
        "nothing was posted: exactly one Return reaches the app, the user's own"
    );
}

/// The host path, whatever the engine decides: a wrong word ended by Return must
/// put exactly one newline in the field — never none, never two.
///
/// This is the property a chat box depends on, and it holds today (the word is
/// passed through raw) and after `restore_if_wrong_spelling` starts returning an
/// edit with text (the deletes, the restored word, then our one replayed
/// Return). It is written as one invariant on purpose: it does not depend on
/// core's timing.
#[test]
fn a_wrong_word_ended_by_return_never_loses_or_doubles_the_return() {
    /// Feed one key and apply whatever left the injector, plus the key itself
    /// when the OS types it.
    fn feed(
        field: &mut String,
        events: &Arc<Mutex<Vec<Seen>>>,
        processor: &mut Processor,
        key: Key,
    ) -> Disposition {
        let before = events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len();
        let disposition = processor.process(key);
        let posted = events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())[before..]
            .to_vec();
        for event in &posted {
            event.apply(field);
        }
        if disposition == Disposition::PassThrough {
            match key.code {
                Code::Char(character) => field.push(character),
                Code::Return => field.push('\n'),
                _ => {}
            }
        }
        disposition
    }

    for slow in [false, true] {
        for word in ["tieengs", "tieeng", "qwerty"] {
            let _probe = Probe::new();
            let (sink, events) = recording_sink(slow);
            probe::set_sink(Some(sink));

            let config = Config {
                restore_if_wrong_spelling: true,
                spell_checking: true,
                ..Config::default()
            };
            let mut processor = Processor::new(config, Box::new(CgEventInjector::new()));
            let mut field = String::new();
            for character in word.chars() {
                feed(
                    &mut field,
                    &events,
                    &mut processor,
                    Key::new(Code::Char(character)),
                );
            }
            feed(
                &mut field,
                &events,
                &mut processor,
                Key {
                    code: Code::Return,
                    caps: false,
                    mods: Modifiers::default(),
                },
            );

            let context = format!("{word:?} + Return, slow={slow}");
            assert_eq!(
                field.matches('\n').count(),
                1,
                "{context}: exactly one Return reaches the app, field {field:?}"
            );
            assert!(
                field.ends_with('\n'),
                "{context}: and it is the last thing, field {field:?}"
            );
            // What the word became is the engine's business (today `tieengs`
            // composes to `tiếng` as it is typed; with the restore branch in it
            // may be put back raw instead). The host's business is the Return:
            // exactly one, last, and after whatever text the word produced.
            let typed = field.trim_end_matches('\n');
            assert!(
                !typed.is_empty(),
                "{context}: the word must be in the field, got {field:?}"
            );
        }
    }
}

/// `replay` answers false only when nothing of the key was posted, so the OS
/// must type the key itself: the app sees the replacement **and** exactly one
/// copy of the key (`#146`).
///
/// Driven through a macro, because that is a replay the engine produces today:
/// completing the trigger with a space expands it, and the space is then
/// replayed. The sink refuses only that post.
#[test]
fn a_refused_replay_passes_the_original_key_and_the_app_sees_it_once() {
    use gokeys_core::{Macro, MacroTable};
    use std::sync::atomic::AtomicUsize;

    // The sink is process-global: take the lock before installing, or another
    // test in this file replaces it mid-run.
    let _probe = Probe::new();
    let refusals = Arc::new(AtomicUsize::new(0));
    let field: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    {
        let refusals = Arc::clone(&refusals);
        let field = Arc::clone(&field);
        let sink: probe::Sink = Box::new(move |posted: Posted<'_>| {
            // The replay of the completing key is the only space posted: the
            // replacement goes out as its own string.
            if matches!(posted, Posted::Key(49, _)) && refusals.load(Ordering::Relaxed) == 0 {
                refusals.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            if let Posted::Text(text) = posted {
                field
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push_str(text);
            }
            true
        });
        probe::set_sink(Some(sink));
    }

    let config = Config {
        use_macro: true,
        ..Config::legacy_defaults(gokeys_core::Platform::MacOs)
    };
    let mut processor = Processor::new(config, Box::new(CgEventInjector::new()));
    let mut macros = MacroTable::new();
    macros.insert(Macro::new("btw", "nhan tien"));
    processor.set_macros(macros);

    let mut typed = String::new();
    for character in "btw".chars() {
        if processor.process(Key::new(Code::Char(character))) == Disposition::PassThrough {
            typed.push(character);
        }
    }
    let disposition = processor.process(Key::new(Code::Space));
    assert_eq!(
        refusals.load(Ordering::Relaxed),
        1,
        "the replay of the completing key is what the sink refused"
    );
    assert_eq!(
        disposition,
        Disposition::PassThrough,
        "a key that was never posted must reach the app through the OS"
    );

    // What the app ends up with: the injector's posts, then the OS typing the
    // refused key. Exact on the properties that matter, not on how the engine
    // counts its deletes.
    let mut text = field
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(
        !text.ends_with(' '),
        "a refused replay must not have posted the key, got {text:?}"
    );
    if disposition == Disposition::PassThrough {
        text.push(' ');
    }
    assert_eq!(
        text.matches("nhan tien").count(),
        1,
        "the expansion arrived once, got {text:?}"
    );
    assert!(
        text.ends_with("nhan tien "),
        "the expansion is followed by exactly the one key the OS typed, got {text:?}"
    );
}
