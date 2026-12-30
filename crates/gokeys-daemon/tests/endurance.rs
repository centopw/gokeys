//! Endurance: a long typing session must stay flat in memory and fast per key.
//!
//! Both tests push deterministic, Vietnamese-looking key streams through the
//! real [`Processor`] — the real engine and the real `CgEventInjector` — with a
//! recording sink standing in for the window server. Every posted replacement is
//! replayed into a [`TextField`], and every pass-through key is typed by "the
//! OS" into the same field, exactly as `typing.rs` does.
//!
//! The stress test is `#[ignore]`d because it types three million keys; the
//! default gate runs the fifty-thousand-key session test instead.

#![cfg(target_os = "macos")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use gokeys_core::{Code, Config, Key};
use gokeys_daemon::processor::Processor;
use gokeys_macos::probe::{self, Posted, Typing};
use gokeys_macos::CgEventInjector;
use gokeys_platform::stats::{LATENCY_BUDGET_US, LATENCY_TARGET_US};
use gokeys_platform::testing::TextField;
use gokeys_platform::{Disposition, KeyProcessor};

/// The stress run. Three million keys is the point: a leak of even a few dozen
/// bytes per key would show up long before the end.
const STRESS_KEYS: usize = 3_000_000;

/// The session the normal test gate runs; large enough for a paragraph's worth
/// of history to accumulate, small enough to finish in a couple of seconds.
const SESSION_KEYS: usize = 50_000;

/// Fixed, so a failure is one line to re-run, not a mystery.
const SEED: u64 = 0x5EED_1234_ABCD_0001;

/// How often the stress run forgets what the field holds. The field model
/// stands in for another process's text view: its contents grow with what was
/// typed, so the model is cleared periodically and that growth is *not* counted
/// against the processor. The engine never reads the field, and the stress test
/// asserts nothing about its text.
const FIELD_RESET_EVERY: usize = 20_000;

/// The footprint bound for the stress run: baseline + 32 MiB (KiB here).
/// `ps -o rss=` reports KiB, so 32 MiB is 32 * 1024 = 32_768 KiB.
const RSS_GROWTH_LIMIT_KIB: u64 = 32 * 1024;

/// The session bound: growth from key 5,000 to key 50,000 stays under 16 MiB.
const SESSION_GROWTH_LIMIT_KIB: u64 = 16 * 1024;

/// The sink is process-global. Serialize the tests that install it and remove it
/// on drop, even on a panic, so a failure cannot type into the next test. The
/// ignored stress test takes the same guard, so `--ignored` (which runs both)
/// stays safe.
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

// ---- the key stream ------------------------------------------------------

/// A deterministic splitmix64 generator: same seed, same keys, on every machine.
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
}

/// The letters a Vietnamese typing method actually works with, plus the ASCII
/// tone/modifier sequences and the VNI tone digits. They are all ordinary
/// character keys as far as the processor is concerned.
const VOWELS: &[u8] = b"aeiou";
const MODIFIERS: &[u8] = b"wsfrxjz";

fn letter(rng: &mut Rng, last: bool) -> char {
    let roll = rng.below(100);
    if last && roll < 12 {
        // VNI tones are typed after the word's letters.
        (b'1' + rng.below(5) as u8) as char
    } else if roll < 10 {
        VOWELS[rng.below(VOWELS.len())] as char
    } else if roll < 20 {
        MODIFIERS[rng.below(MODIFIERS.len())] as char
    } else {
        (b'a' + rng.below(26) as u8) as char
    }
}

/// Syllables of two to six lowercase letters, a space after most of them, and
/// the occasional Backspace or Return. `Option<u8>` names the one key that may
/// follow a syllable: 1 space, 2 Backspace, 3 Return, `None` runs the next
/// syllable straight on (a word break by the next letter).
struct Typist {
    rng: Rng,
    letters_left: u8,
    gap: Option<u8>,
}

impl Typist {
    fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            letters_left: 0,
            gap: None,
        }
    }

    fn next_key(&mut self) -> Key {
        if self.letters_left > 0 {
            self.letters_left -= 1;
            let last = self.letters_left == 0;
            return Key::new(Code::Char(letter(&mut self.rng, last)));
        }
        if let Some(gap) = self.gap.take() {
            return match gap {
                1 => Key::new(Code::Space),
                2 => Key::new(Code::Backspace),
                _ => Key::new(Code::Return),
            };
        }
        let length = 2 + self.rng.below(5) as u8;
        self.letters_left = length - 1;
        self.gap = match self.rng.below(100) {
            0..=84 => Some(1),
            85..=89 => Some(2),
            90 => Some(3),
            _ => None,
        };
        Key::new(Code::Char(letter(&mut self.rng, false)))
    }
}

// ---- the harness ---------------------------------------------------------

/// Current resident set size, in KiB. macOS `ps` is the cheapest way to ask
/// without an FFI dependency.
fn rss_kib() -> u64 {
    let pid = std::process::id().to_string();
    let output = std::process::Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .expect("ps runs");
    assert!(output.status.success(), "ps failed: {output:?}");
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("ps prints a KiB count")
}

fn lock_field(field: &Mutex<TextField>) -> MutexGuard<'_, TextField> {
    field
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The OS types a pass-through key into the field itself.
fn type_through(field: &Mutex<TextField>, key: Key) {
    let mut field = lock_field(field);
    match key.code {
        Code::Char(character) => {
            let mut buffer = [0u8; 4];
            field.insert(character.encode_utf8(&mut buffer));
        }
        Code::Space => field.insert(" "),
        Code::Return => field.insert("\n"),
        Code::Backspace => field.backspace(),
        _ => {}
    }
}

/// Install the recording sink: every event the real injector posts is replayed
/// into `field`, and counted.
fn install_sink(field: &Arc<Mutex<TextField>>, posts: &Arc<AtomicU64>) {
    let field = Arc::clone(field);
    let posts = Arc::clone(posts);
    probe::set_sink(Some(Box::new(move |posted: Posted<'_>| {
        posts.fetch_add(1, Ordering::Relaxed);
        let mut field = lock_field(&field);
        match probe::typing(posted) {
            Typing::Backspace => field.backspace(),
            Typing::SelectLeft => field.select_left(),
            Typing::Space => field.insert(" "),
            Typing::Return => field.insert("\n"),
            Typing::Nothing => {}
            Typing::Text(text) => field.insert(text),
        }
        true
    })));
}

/// What one run measured.
struct Run {
    /// Per-key wall time, nanoseconds, in key order until `Latency::measure`
    /// sorts it.
    latencies: Vec<u32>,
    /// `(keys typed, RSS KiB)` at the baseline and every tenth of the run.
    rss: Vec<(usize, u64)>,
    text: String,
    keys_seen: u64,
    posts: u64,
}

fn drive(keys: usize, seed: u64, reset_every: usize) -> Run {
    let field = Arc::new(Mutex::new(TextField::default()));
    let posts = Arc::new(AtomicU64::new(0));
    install_sink(&field, &posts);

    let mut processor = Processor::new(Config::default(), Box::new(CgEventInjector::new()));
    let mut typist = Typist::new(seed);

    // Preallocated and touched before the baseline: the vector's pages must not
    // be counted as a leak, and entering a key never grows it.
    let mut latencies = vec![0u32; keys];
    // Touch every page now. `vec![0; n]` may hand back zeroed, not-yet-faulted
    // pages, and the kernel would then charge them to the run as the loop
    // writes them; a non-zero fill faults them before the baseline.
    latencies.fill(1);
    let mut rss = Vec::with_capacity(12);
    rss.push((0, rss_kib()));

    let step = (keys / 10).max(1);
    for (index, slot) in latencies.iter_mut().enumerate() {
        let key = typist.next_key();
        let started = Instant::now();
        let disposition = processor.process(key);
        // Nanoseconds: one key is often well under a microsecond on this Mac, and
        // a p50 that can only print "0 us" is not a measurement.
        let elapsed = started.elapsed().as_nanos();
        *slot = u32::try_from(elapsed).unwrap_or(u32::MAX);
        // The OS typing a pass-through key is the field's business, not the
        // processor's latency; it is counted after the measurement.
        if disposition == Disposition::PassThrough {
            type_through(&field, key);
        }
        // The window-server stand-in holds another process's document; keep it
        // bounded so its size is not mistaken for the engine's.
        if reset_every > 0 && (index + 1) % reset_every == 0 {
            *lock_field(&field) = TextField::default();
        }
        if (index + 1) % step == 0 {
            rss.push((index + 1, rss_kib()));
        }
    }

    let text = lock_field(&field).text();
    Run {
        latencies,
        rss,
        text,
        keys_seen: processor.counters().keys,
        posts: posts.load(Ordering::Relaxed),
    }
}

// No engine bookkeeping is sampled: `Engine`'s history accessors are core's to
// change, and the RSS bound below is what catches growth. Coupling this harness
// to an internal accessor is how it broke the gate once already.

/// The measured RSS at a given key count.
fn rss_at(run: &Run, keys: usize) -> u64 {
    run.rss
        .iter()
        .find(|(typed, _)| *typed == keys)
        .map(|(_, kib)| *kib)
        .unwrap_or_else(|| panic!("no RSS sample at {keys} keys; samples: {:?}", run.rss))
}

#[derive(Debug)]
/// Per-key wall time percentiles, in nanoseconds (`us()` prints them).
struct Latency {
    p50: u32,
    p999: u32,
    worst: u32,
}

impl Latency {
    /// Sorts the samples and reads p50, p99.9 and the worst one.
    fn measure(latencies: &mut [u32]) -> Self {
        assert!(!latencies.is_empty(), "no keys measured");
        latencies.sort_unstable();
        let at = |permille: usize| {
            let rank = (latencies.len() * permille).div_ceil(1000);
            latencies[rank.saturating_sub(1).min(latencies.len() - 1)]
        };
        Self {
            p50: at(500),
            p999: at(999),
            worst: *latencies.last().expect("not empty"),
        }
    }

    /// `hard` = this run asserts the 5 ms ceiling on the *worst key*, which is
    /// rule 6. The gate's 50k-key run asserts it on p99.9 instead and prints the
    /// worst: on a shared machine a single preempted key is the scheduler's
    /// latency, not the callback's, and the tree is built by several people at
    /// once. The 3M release run is deliberate and alone, so it keeps the hard
    /// bound.
    fn assert_within_budget(&self, context: &str, hard: bool) {
        let target_ns = u64::from(LATENCY_TARGET_US) * 1_000;
        let budget_ns = u64::from(LATENCY_BUDGET_US) * 1_000;
        assert!(
            u64::from(self.p50) < target_ns,
            "{context}: p50 {:.2} us is over the {LATENCY_TARGET_US} us target \
             (p99.9 {:.2} us, worst {:.2} us)",
            us(self.p50),
            us(self.p999),
            us(self.worst),
        );
        let (measured, label) = if hard {
            (u64::from(self.worst), "worst key")
        } else {
            (u64::from(self.p999), "p99.9")
        };
        assert!(
            measured < budget_ns,
            "{context}: {label} {:.2} us is over the {LATENCY_BUDGET_US} us budget \
             (p50 {:.2} us, p99.9 {:.2} us, worst {:.2} us)",
            us(if hard { self.worst } else { self.p999 }),
            us(self.p50),
            us(self.p999),
            us(self.worst),
        );
    }
}

/// Nanoseconds as microseconds, for anything a person reads.
fn us(ns: u32) -> f64 {
    f64::from(ns) / 1_000.0
}

fn mib(kib: u64) -> f64 {
    kib as f64 / 1024.0
}

// ---- the tests -----------------------------------------------------------

/// Three million keys: memory flat, every key inside budget.
///
/// Footprint bound, asserted exactly: RSS after the last key (the 100% sample)
/// is at most the RSS before the first key plus 32 MiB (`32_768` KiB). The
/// 3,000,000-slot latency vector is allocated before that baseline, so it is
/// not counted, and the field model is cleared every 20,000 keys, so the other
/// process's document is not counted either.
#[test]
#[ignore = "types 3,000,000 keys; run with --release -- --ignored --nocapture"]
fn millions_of_keys_keep_memory_flat_and_fast() {
    let _probe = Probe::new();
    let started = Instant::now();
    let mut run = drive(STRESS_KEYS, SEED, FIELD_RESET_EVERY);
    let latency = Latency::measure(&mut run.latencies);
    let elapsed = started.elapsed();

    let baseline = rss_at(&run, 0);
    let middle = rss_at(&run, STRESS_KEYS / 10);
    let full = rss_at(&run, STRESS_KEYS);
    let growth = full.saturating_sub(baseline);

    println!("endurance stress: {} keys, seed {SEED:#x}", STRESS_KEYS);
    println!(
        "  rss: baseline {baseline} KiB | 10% ({} keys) {middle} KiB | \
         100% ({} keys) {full} KiB | growth {growth} KiB ({:.1} MiB), bound {RSS_GROWTH_LIMIT_KIB} KiB (32 MiB)",
        STRESS_KEYS / 10,
        STRESS_KEYS,
        mib(growth),
    );
    println!(
        "  latency: p50 {:.2} us | p99.9 {:.2} us | worst {:.2} us",
        us(latency.p50),
        us(latency.p999),
        us(latency.worst)
    );
    println!(
        "  keys_seen {} | injected posts {} | final field {} chars",
        run.keys_seen,
        run.posts,
        run.text.chars().count()
    );
    println!("  total wall time {:.2} s", elapsed.as_secs_f64());

    assert_eq!(
        run.keys_seen, STRESS_KEYS as u64,
        "the processor saw {} keys, but {STRESS_KEYS} were fed",
        run.keys_seen
    );
    assert!(
        growth <= RSS_GROWTH_LIMIT_KIB,
        "RSS grew {growth} KiB ({:.1} MiB) over {} keys: baseline {baseline} KiB, \
         middle (10%) {middle} KiB, end {full} KiB; the bound is {RSS_GROWTH_LIMIT_KIB} KiB (32 MiB)",
        mib(growth),
        STRESS_KEYS,
    );
    latency.assert_within_budget("3,000,000 keys", true);
    assert!(
        elapsed < Duration::from_secs(60),
        "the stress run took {:.2} s, over the 60 s limit",
        elapsed.as_secs_f64(),
    );
}

/// A fifty-thousand-key session on the normal test path: fast, bounded, and
/// deterministic. The same seed replayed into a fresh processor must produce
/// the same final text.
#[test]
fn a_long_session_stays_bounded() {
    let _probe = Probe::new();
    let mut first = drive(SESSION_KEYS, SEED, 0);
    let second = drive(SESSION_KEYS, SEED, 0);
    let latency = Latency::measure(&mut first.latencies);

    let early = rss_at(&first, SESSION_KEYS / 10);
    let late = rss_at(&first, SESSION_KEYS);
    let growth = late.saturating_sub(early);

    println!("endurance session: {} keys, seed {SEED:#x}", SESSION_KEYS);
    println!(
        "  rss: 10% ({} keys) {early} KiB | 100% ({} keys) {late} KiB | \
         growth {growth} KiB ({:.1} MiB), bound {SESSION_GROWTH_LIMIT_KIB} KiB (16 MiB)",
        SESSION_KEYS / 10,
        SESSION_KEYS,
        mib(growth),
    );
    println!(
        "  latency: p50 {:.2} us | p99.9 {:.2} us | worst {:.2} us",
        us(latency.p50),
        us(latency.p999),
        us(latency.worst)
    );
    println!(
        "  keys_seen {} | injected posts {} | final field {} chars",
        first.keys_seen,
        first.posts,
        first.text.chars().count()
    );

    assert_eq!(
        first.keys_seen, SESSION_KEYS as u64,
        "the processor saw {} keys, but {SESSION_KEYS} were fed",
        first.keys_seen
    );
    assert_eq!(
        first.text, second.text,
        "the same seed typed different text on replay ({} vs {} chars): the engine is not deterministic",
        first.text.chars().count(),
        second.text.chars().count(),
    );
    assert_eq!(
        second.keys_seen, SESSION_KEYS as u64,
        "the replay saw {} keys, but {SESSION_KEYS} were fed",
        second.keys_seen
    );
    assert!(
        growth < SESSION_GROWTH_LIMIT_KIB,
        "RSS grew {growth} KiB ({:.1} MiB) from key {} to key {}: {early} KiB to {late} KiB; \
         the bound is {SESSION_GROWTH_LIMIT_KIB} KiB (16 MiB)",
        mib(growth),
        SESSION_KEYS / 10,
        SESSION_KEYS,
    );
    latency.assert_within_budget("50,000 keys", false);
}
