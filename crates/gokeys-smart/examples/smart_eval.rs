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
//! * `--dict [path]` — every word of an English dictionary (`/usr/share/dict/words`
//!   by default) typed as its own letters, per method: how many come back as
//!   something else, and which reading took them.
//! * `--clashes` — the English words whose Telex keys compose another word, one
//!   `keys <TAB> composed` per line: the input of `data/smart/build_pairs.py`.

use std::collections::BTreeMap;

use gokeys_core::{Code, Config, Edit, Engine, Key, Method, Platform, Replay};
use gokeys_smart::{Choice, Context, Decision, Method as SmartMethod, Smart, Tuning, Typed};

/// The method this crate reads the keys with, given the keyboard being typed on.
/// The two simple Telex methods read letters the way Telex does.
fn smart_method(kb: Keyboard) -> SmartMethod {
    smart_method_of(kb.method())
}

/// The same, from the engine's own method.
fn smart_method_of(method: Method) -> SmartMethod {
    if method == Method::Vni {
        SmartMethod::Vni
    } else {
        SmartMethod::Telex
    }
}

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
/// The text the person sees. `Decision::text` is the public answer and the
/// harness must read it: a Vietnamese reading that replaces the composition
/// (`ween` -> `wên`, not the engine's `ưên`) says so there, and ignoring it
/// scores a correct decision as a miss.
fn reading<'a>(step: &'a Step, decision: &'a Decision) -> &'a str {
    if let Some(text) = decision.text.as_deref() {
        return text;
    }
    match decision.choice {
        Choice::Vietnamese => &step.composed,
        Choice::AsTyped | Choice::Undone => &step.keys,
    }
}

/// Compose a word's keys with a scratch engine, and report the field one press
/// ago when the last key repeated the one before it.
fn compose_keys(verifier: &mut Verifier, config: &Config, keys: &str) -> (String, Option<String>) {
    let mut engine = Engine::new(config.clone());
    let mut field: Vec<char> = Vec::new();
    let mut previous = Vec::new();
    for c in keys.chars() {
        previous = field.clone();
        let edit = engine.feed(Key::new(Code::Char(c)));
        apply(&mut field, &edit, Some(c));
    }
    let chars: Vec<char> = keys.chars().collect();
    let doubled = chars.len() >= 2 && chars[chars.len() - 1] == chars[chars.len() - 2];
    let _ = &mut *verifier;
    (
        field.iter().collect(),
        doubled.then(|| previous.iter().collect()),
    )
}

/// Whether this word says anything about the sentence's language.
fn each_evidence(smart: &Smart, step: &Step) -> bool {
    smart.evidence_for(&step.keys, &step.composed)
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
    let mut words: Vec<Word> = Vec::new();
    // Per chunk, the pieces of text: the literal prefix, the word, the tail.
    let mut chunks: Vec<Vec<String>> = Vec::new();

    // The word before this one and the context it was decided in, while only a
    // space parts the two.
    let mut last: Option<(Typed, Context)> = None;
    for (index, step) in trace.steps.iter().enumerate() {
        let mut decision = match mode {
            Mode::Off => Decision {
                choice: Choice::Vietnamese,
                sure: 1.0,
                text: None,
                evidence: true,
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
                text: None,
                evidence: true,
            },
            Mode::Oracle => Decision {
                choice: if step.wanted == step.composed {
                    Choice::Vietnamese
                } else if step.wanted == step.keys {
                    Choice::AsTyped
                } else {
                    Choice::Undone
                },
                sure: 1.0,
                text: Some(step.wanted.clone()),
                evidence: true,
            },
            Mode::Smart => {
                let typed = Typed {
                    keys: step.keys.clone(),
                    composed: step.composed.clone(),
                    undone: None,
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
                                    text: None,
                                    evidence: true,
                                },
                            );
                        } else if vi && !en {
                            asked.record(
                                &next.keys,
                                Decision {
                                    choice: Choice::Vietnamese,
                                    sure: 1.0,
                                    text: None,
                                    evidence: true,
                                },
                            );
                        }
                    }
                }
                smart.decide(&typed, &asked)
            }
        };
        let typed = Typed {
            keys: step.keys.clone(),
            composed: step.composed.clone(),
            undone: None,
        };
        if mode == Mode::Smart {
            let earlier = last.take().filter(|_| step.prefix.is_empty());
            if let Some((word, before)) = earlier {
                if let Some(again) = smart.decide_again(&word, &before, &typed) {
                    let text = again.text(&word).unwrap_or(&word.composed).to_string();
                    chunks.last_mut().expect("the word before")[1].clone_from(&text);
                    words.last_mut().expect("the word before").got = text;
                    context = before;
                    context.record_word(&word, again);
                    decision = smart.decide(&typed, &context);
                }
            }
            if step.tail.is_empty() {
                last = Some((typed.clone(), context.clone()));
            }
        }
        let shown = reading(step, &decision);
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
        context.record_word(&typed, decision);
        context.separated_by(&step.tail);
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
    let mut misses = false;
    let mut clashes = false;
    let mut caps = false;
    let mut capsent = false;
    let mut doubled = false;
    let mut repair = false;
    let mut lookahead = false;
    let mut time = false;
    let mut explain = false;
    let mut dict: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dict" => {
                dict = Some(match args.get(i + 1) {
                    Some(path) if !path.starts_with("--") => {
                        i += 1;
                        path.clone()
                    }
                    _ => "/usr/share/dict/words".to_string(),
                });
                i += 1;
            }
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
            "--caps" => {
                caps = true;
                i += 1;
            }
            "--capsent" => {
                capsent = true;
                i += 1;
            }
            "--doubled" => {
                doubled = true;
                i += 1;
            }
            "--clashes" => {
                clashes = true;
                i += 1;
            }
            "--misses" => {
                misses = true;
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

    if clashes {
        let smart = Smart::new();
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.allow_consonant_zfwj = true;
        let mut verifier = Verifier::new();
        let words = std::fs::read_to_string("data/smart/lexicon/en.tsv").expect("en.tsv");
        for word in words.lines().filter_map(|line| line.split('\t').next()) {
            let (composed, _) = compose_keys(&mut verifier, &config, word);
            if composed != word && smart.lists_vietnamese(&composed) {
                println!("{word}\t{composed}");
            }
        }
        return;
    }

    let rows = load(&split);
    let mut smart = Smart::new();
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
        smart.set_method(smart_method(kb0));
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
        smart.set_method(smart_method(kb0));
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
            tuned.set_method(smart_method(kb0));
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
                            undone: None,
                        },
                        &context,
                    );
                    if step.kind == Kind::Number {
                        context.record(&step.keys, decision);
                        continue;
                    }
                    let hit = reading(step, &decision) == step.wanted;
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
        smart.set_method(smart_method(kb0));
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
                            undone: None,
                        },
                        &context,
                    );
                    choices.push(decision.choice);
                    context.record(&step.keys, decision);
                    if repair && choices.len() >= 2 {
                        // Re-ask the word *before* this one with the real context
                        // it now has: the words before it, then this one. That is
                        // the one-word look-back the brief asks about — the word
                        // after, not the word itself.
                        let previous = &trace.steps[choices.len() - 2];
                        let mut before = Context::new();
                        for (i, earlier) in trace.steps[..choices.len() - 2].iter().enumerate() {
                            before.record(
                                &earlier.keys,
                                Decision {
                                    choice: choices[i],
                                    sure: 1.0,
                                    text: None,
                                    evidence: each_evidence(&smart, earlier),
                                },
                            );
                        }
                        before.record(
                            &step.keys,
                            Decision {
                                choice: choices[choices.len() - 1],
                                sure: 1.0,
                                text: None,
                                evidence: each_evidence(&smart, step),
                            },
                        );
                        let again = smart.decide(
                            &Typed {
                                keys: previous.keys.clone(),
                                composed: previous.composed.clone(),
                                undone: None,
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
                    if step.kind != Kind::Number
                        && reading(
                            step,
                            &Decision {
                                choice: *choice,
                                sure: 1.0,
                                text: None,
                                evidence: true,
                            },
                        ) != step.wanted
                    {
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

    if capsent {
        // Every dev sentence typed twice — as written, and in capitals — and the
        // words that are right in one and wrong in the other. A capital word must
        // get the reading of its lower-case twin; the cases where it does not are
        // the ones a person sees as "the keyboard broke my sentence".
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.restore_if_wrong_spelling = false;
        config.allow_consonant_zfwj = true;
        config.use_macro = false;
        let mut verifier = Verifier::new();
        let (mut lost, mut gained, mut sentences) = (0usize, 0usize, 0usize);
        let mut samples = Vec::new();
        for row in &rows {
            let mut lower = Context::new();
            let mut upper = Context::new();
            let mut sentence = false;
            for chunk in &row.chunks {
                for unit in chunk.iter().filter(|u| u.is_core()) {
                    let text = &unit.text;
                    let lkeys = keys_for(unit.kind, text, Keyboard::TelexEnd, &mut verifier);
                    let ukeys = lkeys.to_uppercase();
                    let (lc, lu) = compose_keys(&mut verifier, &config, &lkeys);
                    let (uc, uu) = compose_keys(&mut verifier, &config, &ukeys);
                    let lword = Typed {
                        keys: lkeys.clone(),
                        composed: lc,
                        undone: lu,
                    };
                    let uword = Typed {
                        keys: ukeys.clone(),
                        composed: uc,
                        undone: uu,
                    };
                    let ld = smart.decide(&lword, &lower);
                    let ud = smart.decide(&uword, &upper);
                    lower.record(&lkeys, ld.clone());
                    upper.record(&ukeys, ud.clone());
                    let lshown = ld.text(&lword).unwrap_or("").to_string();
                    let ushown = ud.text(&uword).unwrap_or("").to_string();
                    let lhit = lshown == *text;
                    let uhit = ushown == text.to_uppercase();
                    if lhit != uhit {
                        if lhit {
                            lost += 1;
                        } else {
                            gained += 1;
                        }
                        sentence = true;
                        if samples.len() < 20 {
                            samples.push(format!(
                            "{:?}: lower {lkeys} -> {lshown:?} ({}), caps {ukeys} -> {ushown:?} ({})",
                            text,
                            if lhit { "right" } else { "wrong" },
                            if uhit { "right" } else { "wrong" }
                        ));
                        }
                    }
                }
            }
            if sentence {
                sentences += 1;
            }
        }
        println!(
            "capitals: {lost} words right in lower case and wrong in capitals, {gained} the other way, in {sentences} of {} sentences",
            rows.len()
        );
        for s in samples {
            println!("  {s}");
        }
        return;
    }

    if caps {
        // Every listed syllable, typed in capitals, must come back as the word in
        // capitals: headings, forms and notices are written this way.
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.restore_if_wrong_spelling = false;
        config.allow_consonant_zfwj = true;
        config.use_macro = false;
        let mut verifier = Verifier::new();
        let list = std::fs::read_to_string("data/smart/lexicon/vi.tsv").unwrap_or_default();
        let (mut total, mut wrong, mut weight, mut lost) = (0usize, 0usize, 0.0f64, 0.0f64);
        let mut samples = Vec::new();
        for line in list.lines() {
            let mut cols = line.split('\t');
            let (Some(word), Some(freq)) = (cols.next(), cols.next()) else {
                continue;
            };
            let freq: f64 = freq.parse().unwrap_or(0.0);
            if word.chars().count() < 2 {
                continue;
            }
            // A person typing capitals types *all* capitals, so the keys are the
            // lower-case keys uppercased, and the requirement is that the answer
            // is the capitalised lower-case answer — not the listed spelling,
            // because capitals must not change the weighing (`been` and `BEEN`
            // are both English, `bên` and `BÊN` are both Vietnamese).
            let lower_keys = encode(word, Keyboard::TelexEnd);
            let keys = lower_keys.to_uppercase();
            let (lower_composed, lower_undone) = compose_keys(&mut verifier, &config, &lower_keys);
            let lower = Typed {
                keys: lower_keys.clone(),
                composed: lower_composed,
                undone: lower_undone,
            };
            let want = smart
                .decide(&lower, &Context::new())
                .text(&lower)
                .unwrap_or_default()
                .to_uppercase();
            let (composed, undone) = compose_keys(&mut verifier, &config, &keys);
            let typed = Typed {
                keys: keys.clone(),
                composed,
                undone,
            };
            let decision = smart.decide(&typed, &Context::new());
            let shown = decision.text(&typed).unwrap_or_default();
            total += 1;
            weight += freq;
            if shown != want {
                wrong += 1;
                lost += freq;
                if samples.len() < 15 {
                    samples.push(format!("{lower_keys} -> {keys} -> {shown} (want {want})"));
                }
            }
        }
        println!(
            "capitals: {total} syllables, {wrong} not the capitalised lower-case answer; by frequency {:.1}% lost",
            100.0 * lost / weight.max(1.0)
        );
        for s in samples {
            println!("  {s}");
        }
        return;
    }

    if let Some(file) = dict {
        // A dictionary as a person types it: each word's own letters, through the
        // real engine, decided at the break. A word that comes back as anything
        // else is a word smart typing breaks for someone writing English — the
        // measurement behind "523 of the dictionary change under VNI".
        let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{file}: {e}"));
        let mut words: Vec<String> = text
            .split_whitespace()
            .map(str::to_lowercase)
            .filter(|w| w.len() >= 3 && w.chars().all(|c| c.is_ascii_lowercase()))
            .collect();
        words.sort();
        words.dedup();
        let mut config = Config::legacy_defaults(Platform::MacOs);
        config.restore_if_wrong_spelling = false;
        config.allow_consonant_zfwj = true;
        config.use_macro = false;
        for method in [Method::Telex, Method::Vni] {
            config.method = method;
            let smart = Smart::with_method(smart_method_of(method));
            let context = Context::new();
            let mut verifier3 = Verifier::new();
            let (mut changed, mut viet, mut undone) = (0usize, 0usize, 0usize);
            let mut samples: Vec<String> = Vec::new();
            for word in &words {
                let (composed, undone_text) = compose_keys(&mut verifier3, &config, word);
                let typed = Typed {
                    keys: word.clone(),
                    composed,
                    undone: undone_text,
                };
                let decision = smart.decide(&typed, &context);
                let shown = decision.text(&typed).unwrap_or("");
                if shown == word {
                    continue;
                }
                changed += 1;
                match decision.choice {
                    Choice::Vietnamese => viet += 1,
                    Choice::Undone => undone += 1,
                    Choice::AsTyped => {}
                }
                if samples.len() < 12 {
                    samples.push(format!("{word} -> {shown} ({:?})", decision.choice));
                }
            }
            println!(
                "dict {file}: {} words, {:?} — {changed} change ({:.3}%): {viet} to Vietnamese, {undone} undo",
                words.len(),
                method,
                100.0 * changed as f64 / words.len().max(1) as f64
            );
            println!("  {}", samples.join("  "));
        }
        return;
    }

    if doubled {
        // The whole doubled-letter class: every English word in the list, each
        // Telex key letter doubled at each of its places, decided with the real
        // engine and this crate.
        let config = Config::legacy_defaults(Platform::MacOs);
        let mut config = config;
        config.restore_if_wrong_spelling = false;
        config.allow_consonant_zfwj = true;
        config.use_macro = false;
        let cases: Vec<(String, String)> = Vec::new();
        let _ = cases;
        let list = std::fs::read_to_string("data/smart/lexicon/en.tsv").unwrap_or_default();
        let (mut total, mut wrong) = (0usize, Vec::new());
        let (mut as_word, mut as_keys) = (0usize, 0usize);
        let mut verifier2 = Verifier::new();
        for line in list.lines() {
            let mut cols = line.split('\t');
            let (Some(word), Some(freq)) = (cols.next(), cols.next()) else {
                continue;
            };
            let freq: f32 = freq.parse().unwrap_or(0.0);
            if freq < 20.0 || word.chars().count() < 3 {
                continue;
            }
            let chars: Vec<char> = word.chars().collect();
            // The undo is the *last* key pressed twice, and the keys that take a
            // mark away are the tone keys (`s f r x j`) and `w` for `ư`. Doubling
            // a vowel or `d` inside a word is how people type `â`, `ê`, `ô`, `đ`
            // (`thaat` -> `thât`), which is a different class.
            {
                let Some(&c) = chars.last() else { continue };
                if !"sfrxjw".contains(c) {
                    continue;
                }
                let mut keys: Vec<char> = chars.clone();
                keys.push(c);
                let keys: String = keys.iter().collect();
                let (composed, undone) = compose_keys(&mut verifier2, &config, &keys);
                let word_typed = Typed {
                    keys: keys.clone(),
                    composed,
                    undone,
                };
                let decision = smart.decide(&word_typed, &Context::new());
                let shown = decision.text(&word_typed).unwrap_or_default();
                total += 1;
                if shown == word {
                    as_word += 1;
                } else if shown == keys {
                    // The keys came back unchanged. Defensible when the keys are
                    // themselves a word or a name (`herr`, `wolff`), but it is not
                    // the undo and must be counted separately.
                    as_keys += 1;
                    wrong.push(format!("{keys} -> keys (want {word})"));
                } else {
                    wrong.push(format!("{keys} -> {shown} (want {word})"));
                }
            }
        }
        println!(
            "doubled class: {total} cases — {as_word} show the word, {as_keys} show the keys, {} show something else",
            wrong.len() - as_keys
        );
        for w in wrong.iter().take(20) {
            println!("  {w}");
        }
        return;
    }

    if misses {
        let kind = std::env::var("KIND").unwrap_or_else(|_| "Tc".into());
        let (by_cat, _all) = evaluate(
            &rows,
            Keyboard::TelexEnd,
            Mode::Smart,
            &smart,
            &mut verifier,
            None,
            false,
        );
        let mut list = Vec::new();
        for (cat, t) in &by_cat {
            for (what, n) in &t.confusions {
                if what.contains(&format!("{kind} ")) {
                    list.push((*n, cat.clone(), what.clone()));
                }
            }
        }
        list.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        for (n, cat, what) in &list {
            println!("{n:>3}x {cat:<14} {what}");
        }
        return;
    }

    if exact {
        let kb0 = match kb_sel {
            Some(k) => k,
            None => Keyboard::TelexEnd,
        };
        smart.set_method(smart_method(kb0));
        let (by_cat, all) = evaluate(&rows, kb0, mode, &smart, &mut verifier, None, false);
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
        let forms = smart.english_forms()
            + smart.vietnamese_forms()
            + smart.teencode_forms()
            + smart.syllable_forms();
        println!(
            "heap: offsets+freqs = {forms} forms x 6 bytes = {} bytes",
            forms * 6
        );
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
                    text: None,
                    evidence: true,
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
                undone: None,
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
        smart.set_method(smart_method(kb));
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
