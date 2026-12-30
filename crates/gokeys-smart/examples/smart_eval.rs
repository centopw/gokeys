//! Smart-mode evaluation over `data/smart/eval/`.
//!
//! Each corpus sentence is turned back into the key presses a person would make
//! (Telex with the tone at the end of the word and right after the vowel, and
//! VNI both ways), replayed through the real `gokeys-core` engine, and the field
//! text is compared with the sentence the person wanted.
//!
//! ```text
//! cargo run --release -p gokeys-smart --example smart_eval -- --mode smart --kb telex
//! ```
//!
//! Modes: `off` (the engine as macOS ships it — no decision), `on`
//! (`RestoreIfInvalidWord` does the deciding), `smart` (this crate, engine
//! restore off), `oracle` (the best any decision could do on these candidates:
//! keep whichever reading matches the wanted text).
//!
//! `--check-keys` proves the harness itself: with no decision, every Vietnamese
//! word, teencode form and number must come out of the engine exactly as the
//! corpus wants. A miss there is a key-encoding bug here, not a decision
//! failure.
//!
//! Other probes, each one run and reported in the crate docs:
//!
//! * `--ablate` — each rule taken out, for the table of what it adds.
//! * `--lookahead` — the next word added to the context, the measurement the
//!   brief asks for instead of the feature.
//! * `--repair` — the previous word re-asked once the next is decided.
//! * `--exact` — counts behind the percentages.
//! * `--time` — one decision's cost in release.

use std::collections::BTreeMap;

use gokeys_core::{Code, Config, Edit, Engine, Key, Method, Platform, Replay};
use gokeys_smart::{Choice, Context, Decision, Smart, Tuning, Typed};

// ---------------------------------------------------------------- keyboard

/// Which input method the key presses use, and where the tone key sits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keyboard {
    TelexEnd,
    TelexMid,
    VniEnd,
    VniMid,
}

impl Keyboard {
    const ALL: [Keyboard; 4] = [
        Keyboard::TelexEnd,
        Keyboard::TelexMid,
        Keyboard::VniEnd,
        Keyboard::VniMid,
    ];

    fn name(self) -> &'static str {
        match self {
            Keyboard::TelexEnd => "telex/end",
            Keyboard::TelexMid => "telex/mid",
            Keyboard::VniEnd => "vni/end",
            Keyboard::VniMid => "vni/mid",
        }
    }

    fn method(self) -> Method {
        match self {
            Keyboard::TelexEnd | Keyboard::TelexMid => Method::Telex,
            Keyboard::VniEnd | Keyboard::VniMid => Method::Vni,
        }
    }

    fn vni(self) -> bool {
        self.method() == Method::Vni
    }

    fn mid(self) -> bool {
        matches!(self, Keyboard::TelexMid | Keyboard::VniMid)
    }

    /// The other place the tone key can go.
    fn other(self) -> Keyboard {
        match self {
            Keyboard::TelexEnd => Keyboard::TelexMid,
            Keyboard::TelexMid => Keyboard::TelexEnd,
            Keyboard::VniEnd => Keyboard::VniMid,
            Keyboard::VniMid => Keyboard::VniEnd,
        }
    }
}

// ----------------------------------------------------------------- letters
//
// One row per vowel a Vietnamese syllable can carry: the six spellings (no
// tone, then huyền, sắc, hỏi, ngã, nặng) and the key letters that type the base
// letter in each method.

const GROUPS: [(char, [char; 6], &str, &str); 12] = [
    ('a', ['a', 'à', 'á', 'ả', 'ã', 'ạ'], "a", "a"),
    ('a', ['ă', 'ằ', 'ắ', 'ẳ', 'ẵ', 'ặ'], "aw", "a8"),
    ('a', ['â', 'ầ', 'ấ', 'ẩ', 'ẫ', 'ậ'], "aa", "a6"),
    ('e', ['e', 'è', 'é', 'ẻ', 'ẽ', 'ẹ'], "e", "e"),
    ('e', ['ê', 'ề', 'ế', 'ể', 'ễ', 'ệ'], "ee", "e6"),
    ('i', ['i', 'ì', 'í', 'ỉ', 'ĩ', 'ị'], "i", "i"),
    ('o', ['o', 'ò', 'ó', 'ỏ', 'õ', 'ọ'], "o", "o"),
    ('o', ['ô', 'ồ', 'ố', 'ổ', 'ỗ', 'ộ'], "oo", "o6"),
    ('o', ['ơ', 'ờ', 'ớ', 'ở', 'ỡ', 'ợ'], "ow", "o7"),
    ('u', ['u', 'ù', 'ú', 'ủ', 'ũ', 'ụ'], "u", "u"),
    ('u', ['ư', 'ừ', 'ứ', 'ử', 'ữ', 'ự'], "uw", "u7"),
    ('y', ['y', 'ỳ', 'ý', 'ỷ', 'ỹ', 'ỵ'], "y", "y"),
];

const TONE_KEYS: [char; 5] = ['f', 's', 'r', 'x', 'j'];
const VNI_TONE_KEYS: [char; 5] = ['2', '1', '3', '4', '5'];

/// Which row of [`GROUPS`] spells `c`, and with which tone.
fn lookup(c: char) -> Option<(usize, usize)> {
    let lc = c.to_lowercase().next()?;
    for (row, group) in GROUPS.iter().enumerate() {
        for (tone, spelled) in group.1.iter().enumerate() {
            if *spelled == lc {
                return Some((row, tone));
            }
        }
    }
    None
}

/// The key presses that type `text` in this method.
fn encode(text: &str, kb: Keyboard) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<char> = Vec::with_capacity(text.len() + 4);
    let mut tone: Option<char> = None;
    let mut tone_pos = 0;

    for (i, c) in chars.iter().enumerate() {
        let upper = c.is_uppercase();
        if let Some((row, t)) = lookup(*c) {
            let keys = if kb.vni() {
                GROUPS[row].3
            } else {
                GROUPS[row].2
            };
            push_cased(&mut out, keys, upper);
            if t > 0 {
                tone = Some(if kb.vni() {
                    VNI_TONE_KEYS[t - 1]
                } else {
                    TONE_KEYS[t - 1]
                });
                // "Right after the vowel": the mark is where the wanted
                // spelling puts it, so the key goes right after that letter.
                let _ = i;
                tone_pos = out.len();
            }
        } else if matches!(*c, 'đ' | 'Đ') {
            push_cased(&mut out, if kb.vni() { "d9" } else { "dd" }, upper);
        } else {
            out.push(*c);
        }
    }

    let mut keys: String = out.iter().collect();
    if let Some(t) = tone {
        let pos = if kb.mid() { tone_pos } else { out.len() };
        let pos = keys
            .char_indices()
            .nth(pos)
            .map(|(b, _)| b)
            .unwrap_or(keys.len());
        keys.insert(pos, t);
    }
    keys
}

fn push_cased(out: &mut Vec<char>, s: &str, upper: bool) {
    for c in s.chars() {
        out.push(if upper {
            c.to_uppercase().next().unwrap_or(c)
        } else {
            c
        });
    }
}

// ------------------------------------------------------------------ corpus

/// What a token is, which is also what the wanted reading proves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    En,
    Tc,
    Vi,
    Number,
    Punct,
}

#[derive(Clone)]
struct Unit {
    kind: Kind,
    /// The text the person wants on screen for this unit.
    text: String,
}

impl Unit {
    fn is_core(&self) -> bool {
        matches!(self.kind, Kind::En | Kind::Tc | Kind::Vi | Kind::Number)
    }
}

fn parse_chunk(chunk: &str) -> Vec<Unit> {
    let chars: Vec<char> = chunk.chars().collect();
    let mut units = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let open = chars[i] == '{';
        let (kind, start, end) = if open {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '}' {
                j += 1;
            }
            let inner: String = chars[i + 1..j].iter().collect();
            let tag = inner.split_once(':').map(|(t, _)| t).unwrap_or("");
            let kind = match tag {
                "en" => Kind::En,
                "tc" => Kind::Tc,
                other => panic!("unknown markup {other:?} in {chunk:?}"),
            };
            (kind, i + 1 + tag.len() + 1, j + 1)
        } else if chars[i].is_alphabetic() {
            let mut j = i;
            while j < chars.len() && chars[j].is_alphabetic() {
                j += 1;
            }
            (Kind::Vi, i, j)
        } else if chars[i].is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && (chars[j].is_ascii_digit() || chars[j] == '.') {
                j += 1;
            }
            (Kind::Number, i, j)
        } else {
            let mut j = i;
            while j < chars.len() && !chars[j].is_alphanumeric() && chars[j] != '{' {
                j += 1;
            }
            (Kind::Punct, i, j)
        };
        // The marked case ends past the `}`; the others end at the token.
        let text_end = if open { end - 1 } else { end };
        units.push(Unit {
            kind,
            text: chars[start..text_end].iter().collect(),
        });
        i = end;
    }
    units
}

/// Proves that a key sequence really types a text, with the real engine.
struct Verifier {
    telex: Engine,
    vni: Engine,
}

impl Verifier {
    fn new() -> Self {
        let engine = |method| {
            let mut config = Config::legacy_defaults(Platform::MacOs);
            config.allow_consonant_zfwj = true;
            config.method = method;
            Engine::new(config)
        };
        Self {
            telex: engine(Method::Telex),
            vni: engine(Method::Vni),
        }
    }

    fn types(&mut self, keys: &str, text: &str, kb: Keyboard) -> bool {
        let engine = if kb.vni() {
            &mut self.vni
        } else {
            &mut self.telex
        };
        engine.reset();
        let mut field = Vec::new();
        for c in keys.chars() {
            let edit = engine.feed(Key::new(Code::Char(c)));
            apply(&mut field, &edit, Some(c));
        }
        field.iter().collect::<String>() == text
    }
}

/// The keys typed for a unit.
///
/// Vietnamese and marked teencode are typed by their keys. A word the engine
/// cannot reach with the tone at the end of the word is typed with the tone
/// right after the vowel instead: both are how people type, and a word the
/// engine cannot compose at all is the harness's ceiling, not a decision.
fn keys_for(kind: Kind, text: &str, kb: Keyboard, verifier: &mut Verifier) -> String {
    match kind {
        // English, names, code, numbers and punctuation are typed literally.
        Kind::En | Kind::Number | Kind::Punct => text.to_string(),
        Kind::Tc | Kind::Vi => {
            let first = encode(text, kb);
            let ok = verifier.types(&first, text, kb);
            let second = encode(text, kb.other());
            let ok2 = verifier.types(&second, text, kb.other());
            if std::env::var_os("SMART_DEBUG").is_some() && !ok2 {
                eprintln!("unreachable {text:?}: {first:?} {ok} / {second:?} {ok2}");
            }
            if ok {
                return first;
            }
            if ok2 {
                return second;
            }
            first
        }
    }
}

struct Row {
    id: String,
    cat: String,
    chunks: Vec<Vec<Unit>>,
    /// The sentence the person wanted.
    wanted: String,
}

fn load(split: &str) -> Vec<Row> {
    let path = format!("data/smart/eval/{split}.tsv");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut rows = Vec::new();
    for line in text.lines() {
        let mut cols = line.split('\t');
        let (Some(id), Some(cat), Some(sentence)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        let mut chunks = Vec::new();
        let mut wanted = String::new();
        for (n, chunk) in sentence.split(' ').enumerate() {
            let units = parse_chunk(chunk);
            if n > 0 {
                wanted.push(' ');
            }
            for u in &units {
                wanted.push_str(&u.text);
            }
            chunks.push(units);
        }
        rows.push(Row {
            id: id.to_string(),
            cat: cat.to_string(),
            chunks,
            wanted,
        });
    }
    rows
}

// ------------------------------------------------------------ engine replay

/// The field after one edit, mirroring the transport.
fn apply(field: &mut Vec<char>, edit: &Edit, typed: Option<char>) {
    match edit {
        Edit::PassThrough { .. } => {
            if let Some(c) = typed {
                field.push(c);
            }
        }
        Edit::Replace {
            back, text, replay, ..
        }
        | Edit::Macro {
            back, text, replay, ..
        } => {
            for _ in 0..*back {
                field.pop();
            }
            field.extend(text.chars());
            if *replay != Replay::No {
                if let Some(c) = typed {
                    field.push(c);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    On,
    Smart,
    Oracle,
}

impl Mode {
    fn parse(s: &str) -> Mode {
        match s {
            "off" => Mode::Off,
            "on" => Mode::On,
            "smart" => Mode::Smart,
            "oracle" => Mode::Oracle,
            other => panic!("unknown mode {other:?}"),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::On => "on",
            Mode::Smart => "smart",
            Mode::Oracle => "oracle",
        }
    }
}

struct Word {
    kind: Kind,
    wanted: String,
    got: String,
    /// The keys and the composed reading, for the confusion list.
    keys: String,
    composed: String,
}

struct Outcome {
    got: String,
    words: Vec<Word>,
}

/// One word of a sentence, as typed and as the engine rendered it.
struct Step {
    kind: Kind,
    keys: String,
    composed: String,
    wanted: String,
    /// The literal text before the word inside its chunk (`"` of `"em"`).
    prefix: String,
    /// The literal text after the word inside its chunk (`,` of `em,`).
    tail: String,
    /// What the engine's field shows for the whole chunk, break excluded.
    engine_chunk: String,
}

/// A sentence after the engine ran over it, before any decision.
struct Trace {
    cat: String,
    steps: Vec<Step>,
}

fn collect(row: &Row, kb: Keyboard, restore: bool, verifier: &mut Verifier) -> Trace {
    let mut config = Config::legacy_defaults(Platform::MacOs);
    config.method = kb.method();
    // Teencode types `z` and `w` as onsets (`zậy`, `wên`), which the engine only
    // converts when this legacy switch is on; off, those words come out as raw
    // keys and no decision can be judged on them.
    config.allow_consonant_zfwj = true;
    config.restore_if_wrong_spelling = restore;
    let mut engine = Engine::new(config);
    let mut field: Vec<char> = Vec::new();
    let mut steps = Vec::new();

    for chunk in &row.chunks {
        let start = field.len();
        let core_index = chunk.iter().position(Unit::is_core);
        let mut core: Option<Step> = None;
        for (index, unit) in chunk.iter().enumerate() {
            let keys = keys_for(unit.kind, &unit.text, kb, verifier);
            let before = field.len();
            for c in keys.chars() {
                let edit = engine.feed(Key::new(Code::Char(c)));
                apply(&mut field, &edit, Some(c));
            }
            if Some(index) == core_index {
                let prefix = chunk[..index].iter().map(|u| u.text.clone()).collect();
                let tail: String = chunk[index + 1..].iter().map(|u| u.text.clone()).collect();
                core = Some(Step {
                    kind: unit.kind,
                    keys,
                    composed: field[before..].iter().collect(),
                    wanted: unit.text.clone(),
                    prefix,
                    tail,
                    engine_chunk: String::new(),
                });
            }
        }
        let edit = engine.feed(Key::new(Code::Space));
        apply(&mut field, &edit, Some(' '));
        let Some(mut core) = core else { continue };
        // The chunk as the engine left it, without the trailing break.
        core.engine_chunk = field[start..field.len() - 1].iter().collect();
        steps.push(core);
    }

    Trace {
        cat: row.cat.clone(),
        steps,
    }
}

/// The text a word shows, given which reading won.
fn reading(step: &Step, choice: Choice) -> &str {
    match choice {
        Choice::Vietnamese => &step.composed,
        Choice::AsTyped => &step.keys,
    }
}

/// The sentence as the field would show it, from the chosen readings.
fn assemble(chunks: &[Vec<String>]) -> String {
    let mut got = String::new();
    for (i, chunk) in chunks.iter().enumerate() {
        if i > 0 {
            got.push(' ');
        }
        for part in chunk {
            got.push_str(part);
        }
    }
    got
}

fn run(
    row: &Row,
    kb: Keyboard,
    mode: Mode,
    smart: &Smart,
    verifier: &mut Verifier,
    explain: bool,
) -> Outcome {
    run_with(row, kb, mode, smart, verifier, explain, false)
}

/// `peek` adds the *next* word, when it is unambiguous, to the context before
/// deciding — the one-word look-ahead the brief asks to measure, not build.
#[allow(clippy::too_many_arguments)]
fn run_with(
    row: &Row,
    kb: Keyboard,
    mode: Mode,
    smart: &Smart,
    verifier: &mut Verifier,
    explain: bool,
    peek: bool,
) -> Outcome {
    let trace = collect(row, kb, mode == Mode::On, verifier);
    let mut context = Context::new();
    let mut words = Vec::new();
    // Per chunk, the pieces of text: the literal prefix, the word, the tail.
    let mut chunks: Vec<Vec<String>> = Vec::new();

    for (index, step) in trace.steps.iter().enumerate() {
        let decision = match mode {
            Mode::Off => Decision {
                choice: Choice::Vietnamese,
                sure: 1.0,
            },
            Mode::On => Decision {
                // The engine's own restore already decided; read the field.
                choice: if step.engine_chunk
                    == format!("{}{}{}", step.prefix, step.composed, step.tail)
                {
                    Choice::Vietnamese
                } else {
                    Choice::AsTyped
                },
                sure: 1.0,
            },
            Mode::Oracle => Decision {
                choice: if step.wanted == step.composed {
                    Choice::Vietnamese
                } else {
                    Choice::AsTyped
                },
                sure: 1.0,
            },
            Mode::Smart => {
                let typed = Typed {
                    keys: step.keys.clone(),
                    composed: step.composed.clone(),
                };
                let mut asked = context.clone();
                if peek {
                    if let Some(next) = trace.steps.get(index + 1) {
                        let en = smart.english_freq(&next.keys).is_some();
                        let vi = smart.vietnamese_freq(&next.composed).is_some();
                        if en && !vi {
                            asked.record(
                                &next.keys,
                                Decision {
                                    choice: Choice::AsTyped,
                                    sure: 1.0,
                                },
                            );
                        } else if vi && !en {
                            asked.record(
                                &next.keys,
                                Decision {
                                    choice: Choice::Vietnamese,
                                    sure: 1.0,
                                },
                            );
                        }
                    }
                }
                smart.decide(&typed, &asked)
            }
        };
        let shown = reading(step, decision.choice);
        if explain {
            println!(
                "{} {:>10} keys {:>12} composed {:>10} en {:>7} vi {:>7} lean {:>5.2} -> {:?} sure {:.2} {}",
                row.id,
                step.wanted,
                step.keys,
                step.composed,
                smart
                    .english_freq(&step.keys)
                    .map(|f| format!("{f:.0}"))
                    .unwrap_or_else(|| "-".into()),
                smart
                    .vietnamese_freq(&step.composed)
                    .map(|f| format!("{f:.0}"))
                    .unwrap_or_else(|| "-".into()),
                context.lean(),
                decision.choice,
                decision.sure,
                if shown == step.wanted { "" } else { "MISS" }
            );
        }
        chunks.push(vec![
            step.prefix.clone(),
            shown.to_string(),
            step.tail.clone(),
        ]);
        words.push(Word {
            kind: step.kind,
            wanted: step.wanted.clone(),
            got: shown.to_string(),
            keys: step.keys.clone(),
            composed: step.composed.clone(),
        });
        context.record(&step.keys, decision);
    }

    Outcome {
        got: assemble(&chunks),
        words,
    }
}

// ------------------------------------------------------------------ report

#[derive(Default)]
struct Tally {
    sentences: usize,
    right: usize,
    en: (usize, usize),
    tc: (usize, usize),
    vi: (usize, usize),
    failures: Vec<String>,
    confusions: BTreeMap<String, usize>,
}

impl Tally {
    fn pct(&self) -> f64 {
        if self.sentences == 0 {
            0.0
        } else {
            100.0 * self.right as f64 / self.sentences as f64
        }
    }

    fn word_pct(&self, w: (usize, usize)) -> f64 {
        if w.0 == 0 {
            0.0
        } else {
            100.0 * w.1 as f64 / w.0 as f64
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut mode = Mode::Off;
    let mut kb_sel: Option<Keyboard> = None;
    let mut split = "dev".to_string();
    let mut verbose = 0usize;
    let mut only_cat: Option<String> = None;
    let mut check_keys = false;
    let mut ablate = false;
    let mut exact = false;
    let mut repair = false;
    let mut lookahead = false;
    let mut time = false;
    let mut explain = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => {
                mode = Mode::parse(&args[i + 1]);
                i += 2;
            }
            "--kb" => {
                kb_sel = match args[i + 1].as_str() {
                    "all" => None,
                    "telex" => Some(Keyboard::TelexEnd),
                    "telexmid" => Some(Keyboard::TelexMid),
                    "vni" => Some(Keyboard::VniEnd),
                    "vnimid" => Some(Keyboard::VniMid),
                    other => panic!("unknown kb {other:?}"),
                };
                i += 2;
            }
            "--split" => {
                split = args[i + 1].clone();
                i += 2;
            }
            "--verbose" => {
                verbose = args[i + 1].parse().unwrap();
                i += 2;
            }
            "--cat" => {
                only_cat = Some(args[i + 1].clone());
                i += 2;
            }
            "--probe" => {
                i += 1;
            }
            "--time" => {
                time = true;
                i += 1;
            }
            "--lookahead" => {
                lookahead = true;
                i += 1;
            }
            "--repair" => {
                repair = true;
                i += 1;
            }
            "--exact" => {
                exact = true;
                i += 1;
            }
            "--ablate" => {
                ablate = true;
                i += 1;
            }
            "--explain" => {
                explain = true;
                i += 1;
            }
            "--check-keys" => {
                check_keys = true;
                i += 1;
            }
            other => panic!("unknown flag {other:?}"),
        }
    }

    let rows = load(&split);
    let smart = Smart::new();
    let mut verifier = Verifier::new();

    if check_keys {
        let mut bad = 0;
        let mut total = 0;
        for row in &rows {
            for kb in Keyboard::ALL {
                let out = run(row, kb, Mode::Off, &smart, &mut verifier, false);
                for w in &out.words {
                    let checked = matches!(w.kind, Kind::Vi | Kind::Tc | Kind::Number);
                    if !checked {
                        continue;
                    }
                    total += 1;
                    // A word counts as reachable when the engine can produce it
                    // either way: converted, or the raw keys the decision keeps.
                    let reachable =
                        w.composed == w.wanted || (w.kind != Kind::Vi && w.keys == w.wanted);
                    if !reachable {
                        bad += 1;
                        if bad <= 20 {
                            println!(
                                "{} {}: keys {:?} got {:?} wanted {:?}",
                                kb.name(),
                                row.id,
                                w.keys,
                                w.composed,
                                w.wanted
                            );
                        }
                    }
                }
            }
        }
        println!("key encoding: {bad} of {total} words the engine cannot reach");
        return;
    }

    let keyboards: Vec<Keyboard> = match kb_sel {
        Some(k) => vec![k],
        None => vec![Keyboard::TelexEnd],
    };

    if lookahead {
        let kb0 = match kb_sel {
            Some(k) => k,
            None => Keyboard::TelexEnd,
        };
        for peek in [false, true] {
            let (by_cat, all) = evaluate_with(
                &rows,
                kb0,
                Mode::Smart,
                &smart,
                &mut verifier,
                only_cat.as_deref(),
                false,
                peek,
            );
            let mut mixed = (0, 0);
            for (cat, t) in &by_cat {
                if !matches!(cat.as_str(), "pure_vi" | "pure_en") {
                    mixed.0 += t.sentences;
                    mixed.1 += t.right;
                }
            }
            println!(
                "peek {peek:<5}: mixed {:>5.1}%  amb {:>5.1}%  game {:>5.1}%  office {:>5.1}%  en {:.1}%  vi {:.2}%  tc {:.1}%",
                100.0 * mixed.1 as f64 / mixed.0 as f64,
                by_cat["ambiguous"].pct(),
                by_cat["gaming"].pct(),
                by_cat["office_dev"].pct(),
                all.word_pct(all.en),
                all.word_pct(all.vi),
                all.word_pct(all.tc),
            );
        }
        return;
    }

    if ablate {
        let kb0 = match kb_sel {
            Some(k) => k,
            None => Keyboard::TelexEnd,
        };
        let traces: Vec<Trace> = rows
            .iter()
            .filter(|r| only_cat.as_deref().is_none_or(|c| c == r.cat))
            .map(|r| collect(r, kb0, false, &mut verifier))
            .collect();
        let base = Tuning::default();
        let runs = [
            (
                "frequency only",
                Tuning {
                    context_pull: 0.0,
                    common_bonus: 0.0,
                    teencode_pull: 0.0,
                    curated_floor: f32::MIN,
                    ..base
                },
            ),
            (
                "+ curated words",
                Tuning {
                    context_pull: 0.0,
                    common_bonus: 0.0,
                    teencode_pull: 0.0,
                    ..base
                },
            ),
            (
                "+ teencode",
                Tuning {
                    context_pull: 0.0,
                    common_bonus: 0.0,
                    ..base
                },
            ),
            (
                "+ common syllables",
                Tuning {
                    context_pull: 0.0,
                    ..base
                },
            ),
            ("+ the sentence (all)", base),
            (
                "all - curated",
                Tuning {
                    curated_floor: f32::MIN,
                    ..base
                },
            ),
            (
                "all - teencode",
                Tuning {
                    teencode_pull: 0.0,
                    ..base
                },
            ),
            (
                "all - common",
                Tuning {
                    common_bonus: 0.0,
                    ..base
                },
            ),
            (
                "all - the sentence",
                Tuning {
                    context_pull: 0.0,
                    ..base
                },
            ),
        ];
        for (name, tuning) in runs {
            let mut tuned = Smart::new();
            tuned.set_tuning(tuning);
            let mut by_cat: BTreeMap<String, (usize, usize)> = BTreeMap::new();
            let mut kind = ((0, 0), (0, 0), (0, 0));
            for trace in &traces {
                let mut context = Context::new();
                let mut ok = true;
                for step in &trace.steps {
                    let decision = tuned.decide(
                        &Typed {
                            keys: step.keys.clone(),
                            composed: step.composed.clone(),
                        },
                        &context,
                    );
                    if step.kind == Kind::Number {
                        context.record(&step.keys, decision);
                        continue;
                    }
                    let hit = reading(step, decision.choice) == step.wanted;
                    ok &= hit;
                    let slot = match step.kind {
                        Kind::En => &mut kind.0,
                        Kind::Tc => &mut kind.1,
                        _ => &mut kind.2,
                    };
                    slot.0 += 1;
                    slot.1 += usize::from(hit);
                    context.record(&step.keys, decision);
                }
                let e = by_cat.entry(trace.cat.clone()).or_default();
                e.0 += 1;
                e.1 += usize::from(ok);
            }
            let mut mixed = (0, 0);
            for (cat, t) in &by_cat {
                if !matches!(cat.as_str(), "pure_vi" | "pure_en") {
                    mixed.0 += t.0;
                    mixed.1 += t.1;
                }
            }
            let pct = |t: (usize, usize)| 100.0 * t.1 as f64 / t.0 as f64;
            println!(
                "{name:<20} mixed {:>5.1}%  en {:>5.1}%  tc {:>5.1}%  vi {:>5.2}%",
                pct(mixed),
                pct(kind.0),
                pct(kind.1),
                pct(kind.2)
            );
        }
        return;
    }

    if repair {
        let kb0 = match kb_sel {
            Some(k) => k,
            None => Keyboard::TelexEnd,
        };
        let traces: Vec<Trace> = rows
            .iter()
            .filter(|r| only_cat.as_deref().is_none_or(|c| c == r.cat))
            .map(|r| collect(r, kb0, false, &mut verifier))
            .collect();
        // Decide left to right; with `repair`, after each word re-ask the
        // question for the word before it, with this word now in the context,
        // and change it when the answer differs.
        for repair in [false, true] {
            let mut by_cat: BTreeMap<String, (usize, usize)> = BTreeMap::new();
            let mut flipped = 0usize;
            for trace in &traces {
                let mut context = Context::new();
                let mut choices: Vec<Choice> = Vec::new();
                for step in &trace.steps {
                    let decision = smart.decide(
                        &Typed {
                            keys: step.keys.clone(),
                            composed: step.composed.clone(),
                        },
                        &context,
                    );
                    choices.push(decision.choice);
                    context.record(&step.keys, decision);
                    if repair && choices.len() >= 2 {
                        let previous = &trace.steps[choices.len() - 2];
                        // The context as it was when that word was decided.
                        let mut before = Context::new();
                        for (i, s2) in trace.steps[..choices.len() - 1].iter().enumerate() {
                            before.record(
                                &s2.keys,
                                Decision {
                                    choice: choices[i],
                                    sure: 1.0,
                                },
                            );
                        }
                        let again = smart.decide(
                            &Typed {
                                keys: previous.keys.clone(),
                                composed: previous.composed.clone(),
                            },
                            &before,
                        );
                        let i = choices.len() - 2;
                        if again.choice != choices[i] && previous.kind != Kind::Number {
                            choices[i] = again.choice;
                            flipped += 1;
                        }
                    }
                }
                let mut ok = true;
                for (step, choice) in trace.steps.iter().zip(&choices) {
                    if step.kind != Kind::Number && reading(step, *choice) != step.wanted {
                        ok = false;
                    }
                }
                let e = by_cat.entry(trace.cat.clone()).or_default();
                e.0 += 1;
                e.1 += usize::from(ok);
            }
            let mut mixed = (0, 0);
            for (cat, t) in &by_cat {
                if !matches!(cat.as_str(), "pure_vi" | "pure_en") {
                    mixed.0 += t.0;
                    mixed.1 += t.1;
                }
            }
            let pct = |t: (usize, usize)| 100.0 * t.1 as f64 / t.0 as f64;
            println!(
                "repair {repair:<5}: mixed {:>5.1}%  amb {:>5.1}%  game {:>5.1}%  office {:>5.1}%  study {:>5.1}%  ({} words changed)",
                pct(mixed),
                pct(by_cat["ambiguous"]),
                pct(by_cat["gaming"]),
                pct(by_cat["office_dev"]),
                pct(by_cat["study"]),
                flipped
            );
        }
        return;
    }

    if exact {
        let (by_cat, all) = evaluate(
            &rows,
            Keyboard::TelexEnd,
            Mode::Smart,
            &smart,
            &mut verifier,
            None,
            false,
        );
        let mut mixed = (0, 0);
        for (cat, t) in &by_cat {
            if !matches!(cat.as_str(), "pure_vi" | "pure_en") {
                mixed.0 += t.sentences;
                mixed.1 += t.right;
            }
        }
        println!(
            "decided words: en {} / {} / {}   tc {} / {} / {}   vi {} / {} / {}",
            all.en.1,
            all.en.0,
            100.0 * all.en.1 as f64 / all.en.0 as f64,
            all.tc.1,
            all.tc.0,
            100.0 * all.tc.1 as f64 / all.tc.0 as f64,
            all.vi.1,
            all.vi.0,
            100.0 * all.vi.1 as f64 / all.vi.0 as f64
        );
        println!(
            "mixed sentences: {} / {} = {:.3}%",
            mixed.1,
            mixed.0,
            100.0 * mixed.1 as f64 / mixed.0 as f64
        );
        for cat in ["pure_vi", "pure_en", "ambiguous"] {
            let t = &by_cat[cat];
            println!(
                "{cat}: {} / {} = {:.3}%",
                t.right,
                t.sentences,
                100.0 * t.right as f64 / t.sentences as f64
            );
        }
        println!("heap: offsets+freqs = {} bytes", 58_920 * 6);
        return;
    }

    if time {
        // One word of each kind, over a context that is already decided.
        let words = [
            ("tieengs", "tiếng"),
            ("test", "tét"),
            ("car", "cả"),
            ("nguwowif", "người"),
            ("bits", "bít"),
            ("check", "check"),
            ("zaajy", "zậy"),
            ("was", "ứa"),
        ];
        let mut context = Context::new();
        for keys in ["anh", "em", "noi", "rooif"] {
            context.record(
                keys,
                Decision {
                    choice: Choice::Vietnamese,
                    sure: 1.0,
                },
            );
        }
        let rounds = 200_000usize;
        let start = std::time::Instant::now();
        let mut sink = 0usize;
        for i in 0..rounds {
            let (keys, composed) = words[i % words.len()];
            let typed = Typed {
                keys: keys.to_string(),
                composed: composed.to_string(),
            };
            sink += usize::from(smart.decide(&typed, &context).choice == Choice::Vietnamese);
        }
        let elapsed = start.elapsed();
        println!(
            "decide: {:.2} us each over {rounds} calls ({sink} Vietnamese)",
            elapsed.as_secs_f64() * 1e6 / rounds as f64
        );
        return;
    }

    for kb in keyboards {
        let (by_cat, all) = evaluate(
            &rows,
            kb,
            mode,
            &smart,
            &mut verifier,
            only_cat.as_deref(),
            explain,
        );
        // Word tallies for the whole split, and the mixed-only sentences.
        let mut mixed = Tally::default();
        for (cat, t) in &by_cat {
            if !matches!(cat.as_str(), "pure_vi" | "pure_en") {
                mixed.sentences += t.sentences;
                mixed.right += t.right;
            }
        }
        println!(
            "{} mode={} split={}: overall {:.1}%  mixed {:.1}%  en {:.1}%  tc {:.1}%  vi {:.2}%",
            kb.name(),
            mode.name(),
            split,
            all.pct(),
            mixed.pct(),
            all.word_pct(all.en),
            all.word_pct(all.tc),
            all.word_pct(all.vi)
        );
        for (cat, t) in &by_cat {
            println!(
                "  {cat:<14} {:>3} sent {:>6.1}%   en {:>5.1}%  tc {:>5.1}%  vi {:>5.2}%  (en {}  tc {}  vi {})",
                t.sentences,
                t.pct(),
                t.word_pct(t.en),
                t.word_pct(t.tc),
                t.word_pct(t.vi),
                t.en.0,
                t.tc.0,
                t.vi.0
            );
            for f in &t.failures {
                println!("      {f}");
            }
        }
        if verbose > 0 {
            let mut worst: Vec<(&String, &usize)> = all.confusions.iter().collect();
            worst.sort_by(|a, b| b.1.cmp(a.1));
            for (what, n) in worst.iter().take(verbose) {
                println!("  {n:>4}x {what}");
            }
        }
    }
}

/// Run every row once and tally the result per category.
fn evaluate(
    rows: &[Row],
    kb: Keyboard,
    mode: Mode,
    smart: &Smart,
    verifier: &mut Verifier,
    only_cat: Option<&str>,
    explain: bool,
) -> (BTreeMap<String, Tally>, Tally) {
    evaluate_with(rows, kb, mode, smart, verifier, only_cat, explain, false)
}

/// `evaluate`, with the one-word look-ahead switch.
#[allow(clippy::too_many_arguments)]
fn evaluate_with(
    rows: &[Row],
    kb: Keyboard,
    mode: Mode,
    smart: &Smart,
    verifier: &mut Verifier,
    only_cat: Option<&str>,
    explain: bool,
    peek: bool,
) -> (BTreeMap<String, Tally>, Tally) {
    let mut by_cat: BTreeMap<String, Tally> = BTreeMap::new();
    let mut all = Tally::default();
    for row in rows {
        if only_cat.is_some_and(|c| c != row.cat) {
            continue;
        }
        let out = run_with(row, kb, mode, smart, verifier, explain, peek);
        let ok = out.got == row.wanted;
        let t = by_cat.entry(row.cat.clone()).or_default();
        t.sentences += 1;
        t.right += usize::from(ok);
        all.sentences += 1;
        all.right += usize::from(ok);
        for w in &out.words {
            let hit = w.got == w.wanted;
            let slot = match w.kind {
                Kind::En => Some(&mut t.en),
                Kind::Tc => Some(&mut t.tc),
                Kind::Vi => Some(&mut t.vi),
                _ => None,
            };
            if let Some(slot) = slot {
                slot.0 += 1;
                slot.1 += usize::from(hit);
            }
            if !hit {
                let key = format!(
                    "{:?} {:?} -> {:?} (wanted {:?})",
                    w.kind, w.keys, w.got, w.wanted
                );
                *t.confusions.entry(key).or_default() += 1;
            }
        }
        if !ok && t.failures.len() < 40 {
            t.failures
                .push(format!("{}: {:?} != {:?}", row.id, out.got, row.wanted));
        }
    }
    for t in by_cat.values() {
        all.en.0 += t.en.0;
        all.en.1 += t.en.1;
        all.tc.0 += t.tc.0;
        all.tc.1 += t.tc.1;
        all.vi.0 += t.vi.0;
        all.vi.1 += t.vi.1;
        for (what, n) in &t.confusions {
            *all.confusions.entry(what.clone()).or_default() += n;
        }
    }
    (by_cat, all)
}
