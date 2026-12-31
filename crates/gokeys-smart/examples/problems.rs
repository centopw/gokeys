// The reported problems (coordinator's shots/coord-research/smart.txt), each
// line `keys of one sentence|wanted sentence`, decided word by word.
use gokeys_core::{Code, Config, Edit, Engine, Key, Platform, Replay};
use gokeys_smart::{Context, Smart, Typed};

/// The text on screen after each key, and what it was one key ago when the last
/// key repeated the one before it (the mark it undid).
fn compose_undo(c: &Config, w: &str) -> (String, Option<String>) {
    let mut e = Engine::new(c.clone());
    let mut f = String::new();
    let mut previous = String::new();
    for ch in w.chars() {
        previous = f.clone();
        match e.feed(Key::new(Code::Char(ch))) {
            Edit::PassThrough { .. } => f.push(ch),
            Edit::Replace {
                back, text, replay, ..
            }
            | Edit::Macro {
                back, text, replay, ..
            } => {
                for _ in 0..back {
                    f.pop();
                }
                f.push_str(&text);
                if replay != Replay::No {
                    f.push(ch);
                }
            }
        }
    }
    let chars: Vec<char> = w.chars().collect();
    let undone = if chars.len() >= 2 && chars[chars.len() - 1] == chars[chars.len() - 2] {
        Some(previous)
    } else {
        None
    };
    (f, undone)
}

fn main() {
    let path = std::env::args().nth(1).expect("list file");
    let mut c = Config::legacy_defaults(Platform::MacOs);
    c.restore_if_wrong_spelling = false;
    c.use_macro = false;
    c.allow_consonant_zfwj = true;
    let s = Smart::new();
    let (mut n, mut bad) = (0, 0);
    for line in std::fs::read_to_string(path).unwrap().lines() {
        if line.trim().is_empty() {
            continue;
        }
        let Some((sent, want)) = line.split_once('|') else {
            continue;
        };
        let mut cx = Context::new();
        let mut out = Vec::new();
        for w in sent.split(' ') {
            let (comp, undone) = compose_undo(&c, w);
            let typed = Typed {
                keys: w.into(),
                composed: comp.clone(),
                undone,
            };
            let d = s.decide(&typed, &cx);
            out.push(d.text(&typed).unwrap_or_default().to_string());
            cx.record(w, d);
        }
        let got = out.join(" ");
        n += 1;
        if got != want {
            bad += 1;
            println!("DIFF {sent}\n  got  {got}\n  want {want}");
        }
    }
    println!("{n} lines, {bad} differ");
}
