//! Replay raw keystrokes through the engine, the way the tap does.
//!
//! `cargo run -q -p viekeys-core --example replay -- "tieengs vieejt"`
use viekeys_core::{Code, Config, Edit, Engine, Key, Platform};

fn main() {
    let text = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let mut engine = Engine::new(Config::legacy_defaults(Platform::MacOs));
    let mut out: Vec<char> = Vec::new();
    for ch in text.chars() {
        let code = match ch {
            '\n' => Code::Return,
            '\t' => Code::Tab,
            other => Code::Char(other),
        };
        match engine.feed(Key::new(code)) {
            Edit::PassThrough { .. } => out.push(ch),
            Edit::Replace { back, text, .. } | Edit::Macro { back, text, .. } => {
                out.truncate(out.len().saturating_sub(usize::from(back)));
                out.extend(text.chars());
            }
        }
    }
    println!("{}", out.into_iter().collect::<String>());
}
