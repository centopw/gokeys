// The reported problems (coordinator's shots/coord-research/smart.txt), each
// line `keys of one sentence|wanted sentence`, decided word by word.
use gokeys_core::{Code, Config, Edit, Engine, Key, Platform, Replay};
use gokeys_smart::{Choice, Context, Smart, Typed};

fn compose(c: &Config, w: &str) -> String {
    let mut e = Engine::new(c.clone());
    let mut f = String::new();
    for ch in w.chars() {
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
    f
}

fn main() {
    let path = std::env::args().nth(1).expect("list file");
    let mut c = Config::legacy_defaults(Platform::MacOs);
    c.restore_if_wrong_spelling = false;
    c.use_macro = false;
    c.allow_consonant_zfwj = std::env::var_os("ZWJ").is_some();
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
            let comp = compose(&c, w);
            let d = s.decide(
                &Typed {
                    keys: w.into(),
                    composed: comp.clone(),
                },
                &cx,
            );
            out.push(if d.choice == Choice::Vietnamese {
                comp
            } else {
                w.to_string()
            });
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
