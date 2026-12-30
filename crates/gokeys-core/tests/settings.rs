//! Every engine setting must be observable from the public API: a setting the
//! engine reads but that never changes what it types is a lie in the settings
//! window (`docs/05-feature-parity.md` §1 lists the 13 the engine owns).

use gokeys_core::{
    Code, Config, Edit, Encoding, Engine, Key, Language, Macro, MacroTable, Method, Replay,
};

/// Type `keys` (space separated: a literal character, or `sp`) into an engine
/// with `config`, applying its edits the way a transport does, and return the
/// text the field ends up with.
fn run(config: &Config, macros: &MacroTable, keys: &str) -> String {
    let mut engine = Engine::new(config.clone());
    engine.set_macros(macros.clone());
    let mut text = String::new();
    for token in keys.split_whitespace() {
        let key = match token {
            "sp" => Key::new(Code::Space),
            "ret" => Key::new(Code::Return),
            token => {
                let mut chars = token.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    panic!("unknown key token {token:?}");
                };
                Key::new(Code::Char(c))
            }
        };
        match engine.feed(key) {
            Edit::PassThrough { .. } => {
                if let Some(c) = literal(&key) {
                    text.push(c);
                }
            }
            Edit::Replace {
                back,
                text: insert,
                replay,
                ..
            } => {
                truncate(&mut text, back);
                text.push_str(&insert);
                if replay != Replay::No {
                    if let Some(c) = literal(&key) {
                        text.push(c);
                    }
                }
            }
            Edit::Macro {
                back, text: insert, ..
            } => {
                truncate(&mut text, back);
                text.push_str(&insert);
                if let Some(c) = literal(&key) {
                    text.push(c);
                }
            }
        }
    }
    text
}

/// The character a key types when the engine passes it through.
fn literal(key: &Key) -> Option<char> {
    match key.code {
        Code::Space => Some(' '),
        Code::Return => Some('\n'),
        Code::Tab => Some('\t'),
        Code::Char(c) => Some(c),
        _ => None,
    }
}

/// Delete `back` characters, the transport's side of a replace.
fn truncate(text: &mut String, back: u16) {
    for _ in 0..back {
        text.pop();
    }
}

fn macros() -> MacroTable {
    MacroTable::from_entries([Macro::new("btw", "by the way")])
}

/// The 13 engine settings, each with a key string on which it is observable and
/// the text it produces on and off. `Config::default()` is the base; a case only
/// changes the setting it names (plus `modern_orthography` for free marking,
/// which is about where the tone goes and is only visible in the modern style).
#[test]
fn every_engine_setting_changes_the_output() {
    let cases: Vec<(&str, Config, Config, &str, &str, &str)> = vec![
        (
            "method",
            Config {
                method: Method::Telex,
                ..Config::default()
            },
            Config {
                method: Method::Vni,
                ..Config::default()
            },
            "a 1",
            "a1",
            "á",
        ),
        (
            "encoding",
            Config {
                encoding: Encoding::Unicode,
                ..Config::default()
            },
            Config {
                encoding: Encoding::Tcvn3,
                ..Config::default()
            },
            "a s",
            "á",
            "¸",
        ),
        (
            "spell_checking",
            Config {
                spell_checking: true,
                ..Config::default()
            },
            Config {
                spell_checking: false,
                ..Config::default()
            },
            "a d d sp",
            "add ",
            "ađ ",
        ),
        (
            "modern_orthography",
            Config {
                modern_orthography: true,
                ..Config::default()
            },
            Config {
                modern_orthography: false,
                ..Config::default()
            },
            "h o a s",
            "hoá",
            "hóa",
        ),
        (
            "free_mark",
            Config {
                free_mark: true,
                modern_orthography: true,
                ..Config::default()
            },
            Config {
                free_mark: false,
                modern_orthography: true,
                ..Config::default()
            },
            "o s a",
            "óa",
            "oá",
        ),
        (
            "quick_telex",
            Config {
                quick_telex: true,
                ..Config::default()
            },
            Config {
                quick_telex: false,
                ..Config::default()
            },
            "c c",
            "ch",
            "cc",
        ),
        (
            "restore_if_wrong_spelling",
            Config {
                restore_if_wrong_spelling: true,
                ..Config::default()
            },
            Config {
                restore_if_wrong_spelling: false,
                ..Config::default()
            },
            "i e s sp",
            "ies ",
            "íe ",
        ),
        (
            "allow_consonant_zfwj",
            Config {
                allow_consonant_zfwj: true,
                ..Config::default()
            },
            Config {
                allow_consonant_zfwj: false,
                ..Config::default()
            },
            "z a s",
            "zá",
            "zas",
        ),
        (
            "quick_start_consonant",
            Config {
                quick_start_consonant: true,
                ..Config::default()
            },
            Config {
                quick_start_consonant: false,
                ..Config::default()
            },
            "f a n h sp",
            "phanh ",
            "fanh ",
        ),
        (
            "quick_end_consonant",
            Config {
                quick_end_consonant: true,
                ..Config::default()
            },
            Config {
                quick_end_consonant: false,
                ..Config::default()
            },
            "h a g sp",
            "hang ",
            "hag ",
        ),
        (
            "use_macro",
            Config {
                use_macro: true,
                ..Config::default()
            },
            Config {
                use_macro: false,
                ..Config::default()
            },
            "b t w sp",
            "by the way ",
            "btw ",
        ),
        (
            "auto_caps_macro",
            Config {
                auto_caps_macro: true,
                ..Config::default()
            },
            Config {
                auto_caps_macro: false,
                ..Config::default()
            },
            "B T W sp",
            "BY THE WAY ",
            "BTW ",
        ),
        (
            "upper_case_first_char",
            Config {
                upper_case_first_char: true,
                ..Config::default()
            },
            Config {
                upper_case_first_char: false,
                ..Config::default()
            },
            "a s . sp a s",
            "á. Á",
            "á. á",
        ),
    ];
    assert_eq!(cases.len(), 13, "the engine owns 13 settings");
    let mut covered = Vec::new();
    for (setting, first, second, keys, want_first, want_second) in cases {
        covered.push(setting);
        assert_ne!(
            want_first, want_second,
            "{setting}: the two values must type different text"
        );
        assert_eq!(
            run(&first, &macros(), keys),
            want_first,
            "{setting} on the first value"
        );
        assert_eq!(
            run(&second, &macros(), keys),
            want_second,
            "{setting} on the second value"
        );
    }
    covered.sort_unstable();
    covered.dedup();
    assert_eq!(covered.len(), 13, "every setting has its own case");
}

#[test]
fn free_mark_lets_the_tone_land_before_the_vowel() {
    // docs/05 §1 / `Engine.cpp:1504`: with the switch on, the grammar check that
    // pulls a tone onto the right vowel is skipped, so a tone typed straight
    // after the first vowel stays there.
    let on = Config {
        free_mark: true,
        modern_orthography: true,
        ..Config::default()
    };
    let off = Config {
        free_mark: false,
        modern_orthography: true,
        ..Config::default()
    };
    assert_eq!(run(&on, &macros(), "o s a"), "óa");
    assert_eq!(run(&off, &macros(), "o s a"), "oá");
    assert_eq!(run(&on, &macros(), "u s y"), "úy");
    assert_eq!(run(&off, &macros(), "u s y"), "uý");
}

#[test]
fn english_mode_still_types_the_raw_keys() {
    let config = Config {
        language: Language::English,
        use_macro: true,
        use_macro_in_english_mode: true,
        ..Config::default()
    };
    assert_eq!(run(&config, &macros(), "a s"), "as");
    assert_eq!(run(&config, &macros(), "d d"), "dd");
}
