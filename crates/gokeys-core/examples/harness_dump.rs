//! Differential harness: this engine on stdin, one line per keystroke
//! sequence, `keys<TAB>text-the-field-ends-with` on stdout. A `<=` in the line
//! is a backspace, as in the fuzz corpus this harness comes from.
//!
//! `docs/harness/diff.sh` runs this next to a binary built from the legacy C++
//! engine with the same interface, and compares the two line by line. The
//! field starts with `XY`, so text deleted from before the word shows up as a
//! missing prefix.
//!
//! Settings arrive as one `u32` bitmask, the same numbering `docs/harness/
//! diff_legacy.cpp` and the fuzz corpus use:
//!
//! | bit | setting |
//! |---|---|
//! | 0 | `spell_checking` off |
//! | 1 | `modern_orthography` on |
//! | 2 | `restore_if_wrong_spelling` on |
//! | 3 | `quick_telex` on |
//! | 4 | `free_mark` on |
//! | 5 | `allow_consonant_zfwj` on |
//! | 6 | `quick_start_consonant` on |
//! | 7 | `quick_end_consonant` on |
//! | 8-9 | method: 0 Telex, 1 VNI, 2 Simple Telex 1, 3 Simple Telex 2 |
//!
//! Usage: `harness_dump <mask> < lines`. Macro expansion is off unless
//! `DIF_MACROS` names a table (`ko=không;btw=by the way`), as in the fuzz
//! corpus, so no vector depends on it unless it asks.

use std::io::{BufRead, Write};

use gokeys_core::{Code, Config, Edit, Engine, Key, Macro, MacroTable, Method, Replay};

fn main() {
    let mask: u32 = std::env::args()
        .nth(1)
        .expect("usage: harness_dump <mask>")
        .parse()
        .expect("mask must be a number");
    let bit = |i: u32| mask >> i & 1 == 1;
    // An optional macro table for both sides, `DIF_MACROS="ko=không;btw=by the
    // way"`, so the sweep covers the macro path the legacy engine has.
    let mut macros = MacroTable::new();
    if let Ok(all) = std::env::var("DIF_MACROS") {
        for pair in all.split(';') {
            if let Some((key, value)) = pair.split_once('=') {
                macros.insert(Macro::new(key, value));
            }
        }
    }
    let config = Config {
        spell_checking: !bit(0),
        modern_orthography: bit(1),
        restore_if_wrong_spelling: bit(2),
        quick_telex: bit(3),
        free_mark: bit(4),
        allow_consonant_zfwj: bit(5),
        quick_start_consonant: bit(6),
        quick_end_consonant: bit(7),
        method: [
            Method::Telex,
            Method::Vni,
            Method::SimpleTelex1,
            Method::SimpleTelex2,
        ][(mask >> 8 & 3) as usize],
        use_macro: !macros.is_empty(),
        ..Config::default()
    };

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let keys = line.expect("stdin");
        let mut engine = Engine::new(config.clone());
        engine.set_macros(macros.clone());
        let mut field = String::from("XY");
        for c in keys.chars() {
            let key = match c {
                ' ' => Key::new(Code::Space),
                '<' => Key::new(Code::Backspace),
                '\r' => Key::new(Code::Return),
                '\t' => Key::new(Code::Tab),
                c => Key::new(Code::Char(c)),
            };
            match engine.feed(key) {
                Edit::PassThrough { .. } => {
                    if c == '<' {
                        field.pop();
                    } else {
                        field.push(c)
                    }
                }
                Edit::Replace {
                    back, text, replay, ..
                } => {
                    truncate(&mut field, back);
                    field.push_str(&text);
                    if replay != Replay::No {
                        field.push(c);
                    }
                }
                Edit::Macro {
                    back, text: insert, ..
                } => {
                    truncate(&mut field, back);
                    field.push_str(&insert);
                    // the host replays the break key itself
                    match c {
                        '\r' => field.push('\n'),
                        '\t' => field.push('\t'),
                        ' ' => field.push(' '),
                        other => field.push(other),
                    }
                }
            }
        }
        writeln!(out, "{keys}\t{field}").expect("stdout");
    }
}

fn truncate(field: &mut String, back: u16) {
    for _ in 0..back {
        field.pop();
    }
}
