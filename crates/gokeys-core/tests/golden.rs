//! Golden conformance harness.
//!
//! `docs/harness/golden.json` holds 503 vectors captured from the legacy C++
//! engine through `vKeyHandleEvent`, applied the way the macOS host applies
//! `vKeyHookState` (`docs/02-input-pipeline.md` §2). `out_hex` is the canonical
//! expectation: the bytes the host types, in order. `out_text` is a display
//! rendering only and is never asserted on.
//!
//! Two tests live here:
//!
//! * [`golden_vectors_match_the_case_schema`] proves the Rust types decode the
//!   real corpus — method and encoding names, flag types, the `macro` record —
//!   so a schema drift is caught before a replay mismatch hides it.
//! * [`golden_vectors_replay`] is the acceptance gate: every vector must produce
//!   the oracle's bytes and cell count.

use gokeys_core::{
    Code, Config, Edit, Encoding, Engine, Key, Macro, MacroTable, Method, Modifiers, Replay,
};
use serde::Deserialize;

/// The whole golden file.
#[derive(Debug, Deserialize)]
struct Golden {
    /// Format identifier, e.g. `gokeys-engine-golden/1`.
    format: String,
    /// Number of vectors, repeated from `cases.len()`.
    case_count: usize,
    /// The vectors.
    cases: Vec<Case>,
}

/// One golden vector.
#[derive(Debug, Deserialize)]
#[allow(
    dead_code,
    reason = "every field documents the corpus; the replay only reads some"
)]
struct Case {
    /// Stable vector name, e.g. `telex.tone.a.sac`.
    id: String,
    /// Space-separated key tokens (grammar in the file's `keys_grammar`).
    keys: String,
    /// Engine config for this vector.
    input_type: Method,
    /// Output encoding.
    code_table: Encoding,
    /// `vCheckSpelling`.
    spell_checking: u8,
    /// `vUseModernOrthography`.
    modern_orthography: u8,
    /// `vQuickTelex`.
    quick_telex: u8,
    /// `vRestoreIfWrongSpelling`.
    restore_if_wrong_spelling: u8,
    /// `vAllowConsonantZFWJ`.
    allow_consonant_zfwj: u8,
    /// `vQuickStartConsonant`.
    quick_start_consonant: u8,
    /// `vQuickEndConsonant`.
    quick_end_consonant: u8,
    /// `vFreeMark`.
    free_mark: u8,
    /// `vUpperCaseFirstChar`.
    upper_case_first_char: u8,
    /// `vUseMacro`.
    use_macro: u8,
    /// `vAutoCapsMacro`.
    auto_caps_macro: u8,
    /// CapsLock held while typing the vector.
    caps_lock: u8,
    /// The single macro installed for this vector, if any.
    #[serde(rename = "macro")]
    r#macro: Option<GoldenMacro>,
    /// Expected output bytes, hex, space separated.
    out_hex: String,
    /// Display rendering of `out_hex`; not asserted.
    out_text: String,
    /// Number of engine characters in the output word.
    cells: u32,
}

/// A macro as the legacy app stored it.
#[derive(Debug, Deserialize)]
struct GoldenMacro {
    /// Trigger word.
    key: String,
    /// Expansion.
    value: String,
}

fn load() -> Golden {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/harness/golden.json"
    );
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("cannot parse {path}: {e}"))
}

impl Case {
    /// The [`Config`] this vector was captured with.
    fn config(&self) -> Config {
        Config {
            method: self.input_type,
            encoding: self.code_table,
            spell_checking: self.spell_checking != 0,
            modern_orthography: self.modern_orthography != 0,
            quick_telex: self.quick_telex != 0,
            restore_if_wrong_spelling: self.restore_if_wrong_spelling != 0,
            allow_consonant_zfwj: self.allow_consonant_zfwj != 0,
            quick_start_consonant: self.quick_start_consonant != 0,
            quick_end_consonant: self.quick_end_consonant != 0,
            free_mark: self.free_mark != 0,
            upper_case_first_char: self.upper_case_first_char != 0,
            use_macro: self.use_macro != 0,
            auto_caps_macro: self.auto_caps_macro != 0,
            ..Config::default()
        }
    }

    fn macros(&self) -> MacroTable {
        match &self.r#macro {
            Some(m) => MacroTable::from_entries([Macro::new(m.key.clone(), m.value.clone())]),
            None => MacroTable::new(),
        }
    }

    fn keys(&self) -> Vec<Key> {
        self.keys
            .split_whitespace()
            .map(|token| parse_key(token, self.caps_lock != 0))
            .collect()
    }
}

/// Parse one key token of the golden grammar.
///
/// `sp`, `bs`, `ret`/`enter`, `tab`, `esc`, `lt`, `rt`, `up`, `dn` are named
/// keys; `ctl:x` is `x` with Control held; every other token is a literal
/// character, upper case meaning Shift was held.
fn parse_key(token: &str, caps: bool) -> Key {
    let key = match token {
        "sp" => Key::new(Code::Space),
        "bs" => Key::new(Code::Backspace),
        "ret" | "enter" => Key::new(Code::Return),
        "tab" => Key::new(Code::Tab),
        "esc" => Key::new(Code::Escape),
        "lt" => Key::new(Code::Left),
        "rt" => Key::new(Code::Right),
        "up" => Key::new(Code::Up),
        "dn" => Key::new(Code::Down),
        _ => {
            if let Some(rest) = token.strip_prefix("ctl:") {
                let c = rest
                    .chars()
                    .next()
                    .unwrap_or_else(|| panic!("empty ctl: token"));
                Key::new(Code::Char(c)).with_mods(Modifiers::CTRL)
            } else {
                let mut chars = token.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Key::new(Code::Char(c)),
                    _ => Key::new(Code::Unknown(0)),
                }
            }
        }
    };
    if caps {
        key.with_caps()
    } else {
        key
    }
}

/// The host mirror of `docs/02-input-pipeline.md` §2: apply one edit to the text
/// typed so far.
///
/// One engine cell is one character of the text: a replacement's `text` carries
/// one character per unit, whatever the charset needs on the wire (see
/// `src/encode.rs`), so a backspace pops exactly one cell.
///
/// A pass-through key is typed by the host, not by the engine — the legacy
/// `OpenKey.mm` types it with `keyCodeToCharacter(code | CAPS_MASK)` and gets
/// nothing back for a shifted digit or symbol, which is reproduced here.
fn literal(key: &Key) -> Option<char> {
    match (key.code, key.caps) {
        (Code::Space, _) => Some(' '),
        (Code::Return, _) => Some('\n'),
        (Code::Tab, _) => Some('\t'),
        (Code::Char(c), true) if c.is_ascii_alphabetic() => Some(c.to_ascii_uppercase()),
        (Code::Char(_), true) => None,
        (Code::Char(c), false) => Some(c),
        _ => None,
    }
}

fn apply(text: &mut String, cells: &mut u32, key: &Key, edit: &Edit) {
    match edit {
        Edit::PassThrough { .. } => {
            if key.is_shortcut() {
                return; // a control chord types nothing
            }
            if matches!(key.code, Code::Backspace) {
                text.pop();
                *cells = cells.saturating_sub(1);
                return;
            }
            if let Some(c) = literal(key) {
                text.push(c);
                *cells += 1;
            }
        }
        Edit::Replace {
            back,
            text: insert,
            replay,
            ..
        } => {
            for _ in 0..*back {
                text.pop();
                *cells = cells.saturating_sub(1);
            }
            text.push_str(insert);
            *cells += insert.chars().count() as u32;
            if *replay != Replay::No {
                if let Some(c) = literal(key) {
                    text.push(c);
                    *cells += 1;
                }
            }
        }
        Edit::Macro {
            back, text: insert, ..
        } => {
            for _ in 0..*back {
                text.pop();
                *cells = cells.saturating_sub(1);
            }
            text.push_str(insert);
            *cells += insert.chars().count() as u32;
            if let Some(c) = literal(key) {
                text.push(c);
                *cells += 1;
            }
        }
    }
}

/// The bytes the host sends for one character of the engine's text.
///
/// The engine emits one character per unit, and the split into the characters
/// on screen lives once, in [`Encoding::typed`]; this is the same step
/// `docs/harness/driver.cpp:renderUnit` applies, byte by byte: the two
/// characters of a one-byte charset are written as bytes, and a combining mark
/// follows its base letter as UTF-8.
fn bytes_of(encoding: Encoding, text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        let (first, second) = encoding.typed(u32::from(c));
        let mut buf = [0u8; 4];
        match encoding {
            Encoding::Unicode => {
                out.extend_from_slice(first.encode_utf8(&mut buf).as_bytes());
            }
            Encoding::UnicodeCompound => {
                out.extend_from_slice(first.encode_utf8(&mut buf).as_bytes());
                if let Some(mark) = second {
                    out.extend_from_slice(mark.encode_utf8(&mut buf).as_bytes());
                }
            }
            Encoding::Tcvn3 | Encoding::VniWindows | Encoding::Cp1258 => {
                out.push(first as u32 as u8);
                if let Some(high) = second {
                    out.push(high as u32 as u8);
                }
            }
        }
    }
    out
}

fn hex(case: &Case, text: &str) -> String {
    bytes_of(case.code_table, text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn golden_vectors_match_the_case_schema() {
    let golden = load();
    assert_eq!(golden.format, "gokeys-engine-golden/1");
    assert_eq!(
        golden.case_count,
        golden.cases.len(),
        "case_count must agree with the number of vectors"
    );
    assert!(!golden.cases.is_empty());

    // The schema is real: every vector decodes into a config, a macro table and
    // a key sequence.
    for case in &golden.cases {
        let _ = case.config();
        let _ = case.macros();
        assert!(!case.keys().is_empty(), "{} has no keys", case.id);
        // Some vectors legitimately end with nothing typed (e.g. a sequence that
        // deletes the word), so only the shape of the hex is checked.
        for byte in case.out_hex.split_whitespace() {
            assert!(
                byte.len() == 2 && byte.chars().all(|c| c.is_ascii_hexdigit()),
                "{} has a malformed expectation byte {byte:?}",
                case.id
            );
        }
    }
}

/// The vectors where this port deliberately differs from the legacy oracle,
/// with the bytes it types instead (docs/05 10a). The corpus keeps what the
/// legacy engine gave, so `docs/harness/run.sh --regen` still reproduces it.
///
/// * `macro.enter.then`: a shortcut ended by Return starts the next word, so a
///   list of shortcuts expands on every line and not every other one (#307).
/// * `macro.tab`: Tab ends a shortcut like Return does (docs/05 10a).
/// * `reopened.e`: the word a Backspace brings back has its own keys again, so
///   the key after it extends the word instead of replacing it (`lookins`, not
///   the legacy's `s`); the same fault is in the legacy without a bracket
///   (`note, <<s` is `s ` there), so no bracket is involved (#465 1).
const DELIBERATE: &[(&str, &str, u32)] = &[
    (
        "macro.enter.then",
        "6b 68 c3 b4 6e 67 0a 6b 68 c3 b4 6e 67 20",
        12,
    ),
    ("macro.tab", "6b 68 c3 b4 6e 67 09", 6),
    ("reopened.e", "6c 6f 6f 6b 69 6e 73 20 74 6f", 10),
];

#[test]
fn golden_vectors_replay() {
    let golden = load();

    for case in &golden.cases {
        let mut engine = Engine::new(case.config());
        engine.set_macros(case.macros());

        let mut typed = String::new();
        let mut cells = 0;

        for key in case.keys() {
            let edit = engine.feed(key);
            apply(&mut typed, &mut cells, &key, &edit);
        }

        let deliberate = DELIBERATE.iter().find(|(id, _, _)| *id == case.id);
        let expected = deliberate.map_or(case.out_hex.as_str(), |(_, bytes, _)| *bytes);
        let expected_cells = deliberate.map_or(case.cells, |(_, _, cells)| *cells);
        assert_eq!(hex(case, &typed), expected, "vector {} output", case.id);
        assert_eq!(cells, expected_cells, "vector {} cell count", case.id);
    }
}
