use gokeys_core::{Code, Config, Edit, Engine, Key, Platform, Replay};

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
    let text = std::fs::read_to_string("data/smart/lexicon/en.tsv").unwrap();
    let mut c = Config::legacy_defaults(Platform::MacOs);
    c.restore_if_wrong_spelling = false;
    c.use_macro = false;
    // per letter: cases where doubling that letter yields the word
    let mut stats = vec![
        ("s", 0, 0),
        ("f", 0, 0),
        ("r", 0, 0),
        ("x", 0, 0),
        ("j", 0, 0),
        ("w", 0, 0),
        ("a", 0, 0),
        ("e", 0, 0),
        ("o", 0, 0),
        ("d", 0, 0),
    ];
    let mut examples: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut cols = line.split('\t');
        let (Some(w), Some(f)) = (cols.next(), cols.next()) else {
            continue;
        };
        let freq: f32 = f.parse().unwrap_or(0.0);
        if freq < 20.0 || w.len() < 3 {
            continue;
        }
        for slot in stats.iter_mut() {
            let ch = slot.0.chars().next().unwrap();
            let mut hit = 0;
            let mut total = 0;
            for (i, c2) in w.chars().enumerate() {
                if c2 != ch {
                    continue;
                }
                let mut k: Vec<char> = w.chars().collect();
                k.insert(i + 1, ch);
                let keys: String = k.iter().collect();
                total += 1;
                if compose(&c, &keys) == w {
                    hit += 1;
                    if examples.len() < 12 && slot.0 == "s" {
                        examples.push(format!("{keys} -> {w}"));
                    }
                }
            }
            slot.1 += total;
            slot.2 += hit;
        }
    }
    for (l, total, hit) in &stats {
        println!("{l}: {hit}/{total} doubled forms come back as the word");
    }
    for e in &examples {
        println!("  {e}");
    }
}
