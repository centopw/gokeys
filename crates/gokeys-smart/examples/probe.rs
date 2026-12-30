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
    let zfwj = std::env::var_os("ZWJ").is_some();
    let mut c = Config::legacy_defaults(Platform::MacOs);
    c.restore_if_wrong_spelling = false;
    c.use_macro = false;
    c.allow_consonant_zfwj = zfwj;
    let s = Smart::new();
    for w in std::env::args().skip(1) {
        let comp = compose(&c, &w);
        let d = s.decide(
            &Typed {
                keys: w.clone(),
                composed: comp.clone(),
            },
            &Context::new(),
        );
        let shown = if d.choice == Choice::Vietnamese {
            &comp
        } else {
            &w
        };
        println!(
            "{:>10} -> comp {:>10}  shown {:>10}  en {:>6}  vi {:>6}  {:?}",
            w,
            comp,
            shown,
            s.english_freq(&w)
                .map(|f| format!("{f:.0}"))
                .unwrap_or("-".into()),
            s.vietnamese_freq(&comp)
                .map(|f| format!("{f:.0}"))
                .unwrap_or("-".into()),
            d.choice
        );
    }
}
