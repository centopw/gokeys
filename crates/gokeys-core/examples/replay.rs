//! Replay keystrokes through the engine and print what a focused field would
//! end up containing. Mirrors the transport: `PassThrough` appends the typed
//! character, `Replace` deletes `back` characters then inserts `text`.
//!
//! ```text
//! cargo run -p gokeys-core --example replay -- arr aarr tieengs
//! ```

use gokeys_core::{Code, Config, Edit, Engine, Key, Replay};

/// What the focused field shows after each key, given the engine's edits.
fn replay(word: &str) -> (String, Vec<String>) {
    let mut engine = Engine::new(Config::legacy_defaults(gokeys_core::Platform::MacOs));
    let mut field = String::new();
    let mut trace = Vec::new();

    for ch in word.chars() {
        let key = Key::new(Code::Char(ch));
        let edit = engine.feed(key);
        let typed = key.text().map(String::from).unwrap_or_default();

        match edit {
            Edit::PassThrough { .. } => field.push_str(&typed),
            Edit::Replace {
                back, text, replay, ..
            } => {
                for _ in 0..back {
                    field.pop();
                }
                field.push_str(&text);
                if replay != Replay::No {
                    field.push_str(&typed);
                }
            }
            Edit::Macro {
                back, text, replay, ..
            } => {
                for _ in 0..back {
                    field.pop();
                }
                field.push_str(&text);
                if replay != Replay::No {
                    field.push_str(&typed);
                }
            }
        }
        trace.push(format!("{ch} -> {field:?}"));
    }

    (field, trace)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words = if args.is_empty() {
        vec!["arr".to_string(), "aarr".to_string(), "tieengs".to_string()]
    } else {
        args
    };

    for word in words {
        let (field, trace) = replay(&word);
        println!("{word:<14} => {field:?}");
        for line in trace {
            println!("                 {line}");
        }
    }
}
