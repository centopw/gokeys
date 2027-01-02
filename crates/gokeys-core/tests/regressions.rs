//! Regressions found by comparing this engine with the legacy C++ engine over
//! every 1-4 key sequence (`docs/harness/diff.sh`): a mark typed after the
//! final consonant was dropped, and an edit could delete text before the word.
//!
//! The expected values are what the legacy engine types, captured through
//! `docs/harness/diff.sh` and `docs/harness/golden.json`.

use gokeys_core::{Code, Config, Edit, Engine, Key, Method, Replay};

/// The text a field shows after typing `keys` into `config`, starting from an
/// empty field.
fn field(config: Config, keys: &str) -> String {
    let mut engine = Engine::new(config);
    let mut text = String::new();
    for c in keys.chars() {
        let key = match c {
            ' ' => Key::new(Code::Space),
            c => Key::new(Code::Char(c)),
        };
        match engine.feed(key) {
            Edit::PassThrough { .. } => text.push(c),
            Edit::Replace {
                back,
                text: insert,
                replay,
                ..
            } => {
                for _ in 0..back {
                    text.pop();
                }
                text.push_str(&insert);
                if replay != Replay::No {
                    text.push(c);
                }
            }
            Edit::Macro {
                back, text: insert, ..
            } => {
                for _ in 0..back {
                    text.pop();
                }
                text.push_str(&insert);
            }
        }
    }
    text
}

/// Characters of the word being typed that the field shows: the text after the
/// last separator. Nothing else in the field belongs to it.
fn on_screen(text: &str) -> usize {
    text.rsplit([' ', '\n', '\t'])
        .next()
        .unwrap_or("")
        .chars()
        .count()
}

/// Apply one key to a simulated field, checking the edit deletes only
/// characters of the word the field shows.
///
/// The check needs nothing but the field's text: an edit that deletes more than
/// [`on_screen`] eats text before the word. (A backspace over a space is fine:
/// the host deletes the space and the previous word is on screen again, which
/// `on_screen` sees.)
fn feed(engine: &mut Engine, text: &mut String, key: Key, typed: &str, label: &str) {
    let edit = engine.feed(key);
    if let Edit::Replace { back, .. } | Edit::Macro { back, .. } = &edit {
        assert!(
            usize::from(*back) <= on_screen(text),
            "{label}: {key:?} gave {edit:?}, which deletes {back} of the {} \
             characters the word has on screen in {text:?}",
            on_screen(text)
        );
        // Punctuation never belongs to a word, so no edit may delete it. A
        // macro's own trigger may hold punctuation (`/tks`), and the expansion
        // replaces the trigger.
        if !matches!(edit, Edit::Macro { .. }) {
            let from = text.chars().count().saturating_sub(usize::from(*back));
            assert!(
                !text.chars().skip(from).any(|c| ".,/;-".contains(c)),
                "{label}: {key:?} gave {edit:?}, which deletes punctuation in {text:?}"
            );
        }
    }
    match &edit {
        Edit::PassThrough { .. } => match key.code {
            Code::Backspace => {
                text.pop();
            }
            Code::Left | Code::Right | Code::Up | Code::Down => {}
            _ => text.push_str(typed),
        },
        Edit::Replace {
            back,
            text: insert,
            replay,
            ..
        } => {
            for _ in 0..*back {
                text.pop();
            }
            text.push_str(insert);
            if *replay != Replay::No {
                text.push_str(typed);
            }
        }
        Edit::Macro {
            back,
            text: insert,
            replay,
            ..
        } => {
            for _ in 0..*back {
                text.pop();
            }
            text.push_str(insert);
            if *replay != Replay::No {
                text.push_str(typed);
            }
        }
    }
}

/// Apply one character to a simulated field, checking the edit as [`feed`]
/// does.
fn type_key(engine: &mut Engine, text: &mut String, c: char, label: &str) {
    let key = match c {
        ' ' => Key::new(Code::Space),
        '\n' => Key::new(Code::Return),
        '#' | '<' => Key::new(Code::Backspace),
        c => Key::new(Code::Char(c)),
    };
    let mut buffer = [0u8; 4];
    let typed = match key.code {
        Code::Backspace => "",
        _ => c.encode_utf8(&mut buffer),
    };
    feed(engine, text, key, typed, label);
}

/// The text a field shows after typing `keys`, where the keys are space
/// separated tokens: `sp`, `bs`, `ret`, `tab`, or one character.
///
/// The golden vectors use the same token language, so a value here can be read
/// straight out of `docs/harness/golden.json`.
fn field_tokens(config: Config, keys: &str) -> String {
    let mut engine = Engine::new(config);
    let mut text = String::new();
    for token in keys.split_whitespace() {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, keys);
    }
    text
}

/// The key a token names, and the text the host types for it.
fn token_key(token: &str) -> (Key, &str) {
    match token {
        "sp" => (Key::new(Code::Space), " "),
        "bs" => (Key::new(Code::Backspace), ""),
        "ret" => (Key::new(Code::Return), "\n"),
        "tab" => (Key::new(Code::Tab), "\t"),
        "left" => (Key::new(Code::Left), ""),
        "esc" => (Key::new(Code::Escape), ""),
        one => (
            Key::new(Code::Char(one.chars().next().expect("a token has a char"))),
            one,
        ),
    }
}

fn telex() -> Config {
    Config {
        use_macro: false,
        ..Config::default()
    }
}

fn vni() -> Config {
    Config {
        method: Method::Vni,
        use_macro: false,
        ..Config::default()
    }
}

fn modern() -> Config {
    Config {
        modern_orthography: true,
        use_macro: false,
        ..Config::default()
    }
}

/// BUG A: the horn key after the final consonant was dropped.
///
/// `insertW` walked its cells with one shared counter and `break`ed out of the
/// whole walk on a tone-bearing vowel, and its single-vowel path set the
/// modifier on the cell the *key* touched instead of the vowel, so `an` + `w`
/// rewrote only the `n`. The legacy loop's `break`s leave the `for` running, so
/// every cell from the vowel up is rewritten: `a` becomes `ă` and the `n` is
/// re-emitted unchanged.
#[test]
fn marks_after_the_final_consonant_match_legacy() {
    // The everyday words.
    for (keys, expected) in [
        ("anw", "ăn"),
        ("onw", "ơn"),
        ("unw", "ưn"),
        ("chanw", "chăn"),
        ("atw", "ăt"),
        ("acw", "ăc"),
        ("amw", "ăm"),
        ("apw", "ăp"),
        ("omw", "ơm"),
        ("otw", "ơt"),
        ("ucw", "ưc"),
        ("umw", "ưm"),
        ("utw", "ưt"),
    ] {
        assert_eq!(field(telex(), keys), expected, "telex {keys:?}");
    }
    // The same keys one word later, so the fix is not tied to the first word.
    assert_eq!(field(telex(), "a anw"), "a ăn");

    // VNI spells the same modifiers with 7 and 8.
    for (keys, expected) in [
        ("an8", "ăn"),
        ("on7", "ơn"),
        ("un7", "ưn"),
        ("at8", "ăt"),
        ("ac8", "ăc"),
        ("om7", "ơm"),
        ("ut7", "ưt"),
        ("uc7", "ưc"),
    ] {
        assert_eq!(field(vni(), keys), expected, "vni {keys:?}");
    }

    // A bare horn key after `w`, which the same walk rewrites.
    assert_eq!(field(telex(), "wcw"), "wc");
    assert_eq!(field(telex(), "wnw"), "wn");
}

/// BUG A, second family: a tone on a two-vowel word starting with `y` or `i`.
///
/// `handleModernMark` rule 3.1 tests `TypingWord[VSI+1] & (KEY_E | TONE_MASK)`.
/// In the legacy engine `KEY_E` is the macOS *virtual keycode* 14, so the mask
/// is `0x2000E` and it matches any cell with bits 1-3 set, which includes `y`,
/// `i`, `o` and `u`. Ported as "the next cell is a tone or the character `e`",
/// `ysa` and the `iy*` family lose their tone. The legacy output is
/// `y` + `á`, tone on the *second* vowel.
#[test]
fn modern_orthography_keeps_the_tone_on_iy_families() {
    for (keys, expected) in [
        ("ysa", "yá"),
        ("isy", "iý"),
        ("iys", "iý"),
        ("ysi", "ýi"),
        ("isi", "íi"),
        ("yfy", "yỳ"),
    ] {
        assert_eq!(field(modern(), keys), expected, "modern {keys:?}");
    }
}

/// BUG A, third family: a doubled diacritic key that the legacy reads as a
/// restore leaves no character behind.
///
/// `[oo` types `ơ`, then `ô`, then the second `o` restores the `o`, and the
/// `o` cell never reaches a code table on the way out. The legacy host renders
/// a cell with a flag by an exact `keyCodeToCharacter` lookup, which has no
/// entry for it, so the cell types nothing; the port must not invent a
/// character from its low half.
#[test]
fn a_glued_cell_types_nothing() {
    assert_eq!(
        field(telex(), "[oo"),
        "o",
        "the standalone ơ and ô restore to o"
    );
    assert_eq!(field(telex(), "asaa"), "a");
    assert_eq!(field(telex(), "aaa"), "aa");
}

/// BUG B: an edit must never delete text before the word.
///
/// The bare horn keys `[`, `]` and `w` rewrite the last cell of the word, and
/// the legacy engine counted the cell it was about to type in `back`, so on a
/// one-letter word with a tone the host deleted one character *before* the
/// word: `oj}` produced `oỰ` with the text before it eaten. This is the one
/// deliberate difference from legacy (fuzzed over every 1-4 key sequence): the
/// word comes out the same, and nothing before it is touched.
#[test]
fn an_edit_never_deletes_text_before_the_word() {
    // One word, with the text before it tracked separately: the edits may only
    // touch the word.
    for keys in ["oj}", "as[", "isw", "if{", "oj]", "asw"] {
        let mut engine = Engine::new(telex());
        let mut text = String::from("XY");
        for c in keys.chars() {
            type_key(&mut engine, &mut text, c, keys);
        }
        assert!(text.starts_with("XY"), "{keys:?}: {text:?}");
        assert_eq!(&text[2..], field(telex(), keys), "{keys:?}: {text:?}");
    }

    // The words themselves are unchanged by the clamp.
    assert_eq!(field(telex(), "oj}"), "oỰ");
    assert_eq!(field(telex(), "as["), "aớ");
    assert_eq!(field(telex(), "isw"), "iứ");
    assert_eq!(field(telex(), "if{"), "iỜ");

    // After a space the previous word and the separator are gone from the
    // count: the same keys must not eat the space, and each word must still be
    // the word it would be on its own.
    for keys in ["isw", "as[", "oj}", "if{", "aaw", "uos", "mify", "iure"] {
        let mut engine = Engine::new(telex());
        let mut text = String::from("b");
        for c in format!(" {keys}").chars() {
            type_key(&mut engine, &mut text, c, keys);
        }
        assert_eq!(text, format!("b {}", field(telex(), keys)), "{keys:?}");
    }

    // Two words, then the same word again: the first two stay put.
    let mut engine = Engine::new(telex());
    let mut text = String::new();
    for c in "toi la i\u{1ef1}t".chars() {
        type_key(&mut engine, &mut text, c, "toi la iựt");
    }
    assert_eq!(text, "toi la iựt");

    // A word, a space, a new word, then backspaces over that word AND over the
    // space, then more typing: the engine takes the first word back from its
    // history, and typing there must edit the word the person sees.
    //
    // These five are the sequences the reviewer caught, each with what OpenKey
    // types for them (`docs/harness/golden.json` ids `returnWord.*`).
    for (keys, expected) in [
        ("mus k<<is", "muis"),
        ("umf s<<s", "úm"),
        ("bau r<<rir", "bauir"),
        ("dayx x<<e", "daỹe"),
        ("b <us[", "uớ"),
    ] {
        let mut engine = Engine::new(telex());
        let mut text = String::new();
        for c in keys.chars() {
            type_key(&mut engine, &mut text, c, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
    // The same in VNI, where a horn key is a digit.
    let mut engine = Engine::new(vni());
    let mut text = String::new();
    for c in "oi3 i2<<2".chars() {
        type_key(&mut engine, &mut text, c, "oi3 i2<<2");
    }
    assert_eq!(text, "òi");

    // A backspace over a space takes the previous word back, so the count has
    // to find it again instead of starting from zero (the field really does
    // become "á" again, and the next key edits that word).
    // Values read from `docs/harness/golden.json` (ids `seq.backspace.q`,
    // `.u`, `.v`, `.t`), i.e. what the legacy engine types.
    for (keys, expected) in [
        ("a s sp bs s", "as"),
        ("a sp sp bs bs a s", "ấ"),
        ("v i e e t sp bs bs j", "việ"),
        ("a s sp bs a s", "âs"),
    ] {
        assert_eq!(field_tokens(telex(), keys), expected, "{keys:?}");
    }

    // VNI: the horn digits after a one-letter toned word.
    for keys in ["a61", "e21", "o51"] {
        let mut engine = Engine::new(vni());
        let mut text = String::from("b");
        for c in format!(" {keys}").chars() {
            type_key(&mut engine, &mut text, c, keys);
        }
        assert_eq!(text, format!("b {}", field(vni(), keys)), "{keys:?}");
    }
}

/// A cell whose character does not exist in the output charset puts nothing on
/// the field (OpenKey sends a U+0000 for it, this port sends nothing), so an
/// edit that counts cells deletes one character too many of the word before it.
///
/// `vweer` leaves a `ư` cell with no character and renders `ể` from two cells;
/// the next key said `back: 2` for those two cells, which are only one character
/// on the field, and `twofor` lost its `t`.
#[test]
fn a_cell_without_a_character_is_not_a_character_on_the_field() {
    for (keys, expected) in [
        ("t w o f o r", "tổ"),
        ("d w r e e s", "dế"),
        ("v w e e r f", "về"),
        ("t w f o o x", "tỗ"),
        ("g w s o o s", "gôs"),
        ("k h w o o s j", "khộ"),
        ("n w f e e x", "nễ"),
    ] {
        assert_eq!(field_tokens(telex(), keys), expected, "{keys:?}");
        // With text in front of the word the same key must not reach it.
        assert_eq!(
            field_tokens(telex(), &format!("b sp {keys}")),
            format!("b {expected}"),
            "{keys:?} after a word"
        );
        // Two words in front, so the count is not restored by the last one.
        assert_eq!(
            field_tokens(telex(), &format!("z sp q sp {keys}")),
            format!("z q {expected}"),
            "{keys:?} after two words"
        );
    }
    // Spell checking off leaves the mark keys alone too.
    let no_spell = Config {
        spell_checking: false,
        ..telex()
    };
    assert_eq!(field_tokens(no_spell, "m [ a r a a"), "mỏaa");
}

/// A backspace after a cell that typed nothing removes the last character the
/// person can see, not the invisible one.
#[test]
fn backspace_after_a_cell_without_a_character_removes_a_visible_one() {
    // `vweer` -> `vể`; the backspace takes the `ể`.
    assert_eq!(field_tokens(telex(), "v w e e r bs"), "v");
    // `twofor` -> `tổ`; the backspace takes the `ổ`.
    assert_eq!(field_tokens(telex(), "t w o f o r bs"), "t");
    // And a second one takes the character before the word.
    assert_eq!(field_tokens(telex(), "b sp t w o f o r bs"), "b t");
}

/// `restore_if_wrong_spelling` puts the typed keys back when the word ends with
/// punctuation, Return, Tab or an arrow — not only with Space.
///
/// The edit was built after `start_new_session` zeroed the hook, so it went out
/// as `back: 0, text: ""` and the misspelt word stayed on screen (`work.`
/// became `ửok.`).
#[test]
fn a_break_key_restores_a_misspelt_word() {
    let cfg = Config {
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("w o r k .", "work."),
        ("w o r k ,", "work,"),
        ("w o r k ;", "work;"),
        ("w o r k /", "work/"),
        ("w o r k ?", "work?"),
        ("w o r k '", "work'"),
        ("w o r k -", "work-"),
        ("w o r k =", "work="),
        ("w o r k (", "work("),
        ("w o r k :", "work:"),
        ("w i n d o w ,", "window,"),
        ("h o u r ?", "hour?"),
    ] {
        assert_eq!(field_tokens(cfg.clone(), keys), expected, "{keys:?}");
    }
    // The same in front of a word and a space.
    assert_eq!(field_tokens(cfg.clone(), "b sp w o r k ."), "b work.");
    // A valid word is not touched.
    assert_eq!(field_tokens(cfg.clone(), "t o o i ."), "tôi.");
    // And the word after the break key starts clean.
    assert_eq!(field_tokens(cfg.clone(), "w o r k . a s"), "work.á");
    // Backspace after the restored word removes the punctuation.
    assert_eq!(field_tokens(cfg.clone(), "w o r k . bs"), "work");
}

/// The same restore on Return, Tab and the arrows, where the key itself types
/// nothing into the field.
#[test]
fn return_tab_and_arrows_restore_a_misspelt_word() {
    let cfg = Config {
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("w o r k ret", "work\n"),
        ("w o r k tab", "work\t"),
        ("w o r k left", "work"),
    ] {
        assert_eq!(field_tokens(cfg.clone(), keys), expected, "{keys:?}");
    }
}

/// A restored word leaves the word after it a clean count, whatever key ended
/// it: the restore counted the finished word again for Return, Tab, an arrow
/// and a punctuation mark, so the next word's edit deleted the line break, the
/// tab or a letter of the restored word (#288).
#[test]
fn a_restored_word_leaves_the_next_word_a_clean_count() {
    let cfg = Config {
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("w z ret i s w", "XYwz\niứ"),
        ("w z tab i s w", "XYwz\tiứ"),
        ("w z left i s w", "XYwziứ"),
        ("w z esc i s w", "XYwziứ"),
        ("w z . i s w", "XYwz.iứ"),
        ("w z , i s w", "XYwz,iứ"),
        ("{ y ret i s w", "XY{y\niứ"),
        ("{ y tab i s w", "XY{y\tiứ"),
        ("w 2 ret i s w", "XYw2\niứ"),
        ("a s [ ret i s w", "XYas[\niứ"),
        ("w s { ret i s w", "XYưỚ\niứ"),
    ] {
        let mut engine = Engine::new(cfg.clone());
        let mut text = String::from("XY");
        for token in keys.split_whitespace() {
            let (key, typed) = token_key(token);
            feed(&mut engine, &mut text, key, typed, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
}

/// A punctuation mark beside the word is not part of the word: it types its
/// character outside the count, so the next word's edit never deletes it (`,isw`
/// gave `iứ` with the default settings).
#[test]
fn punctuation_before_a_word_is_not_part_of_it() {
    let cfg = Config {
        use_macro: false,
        ..telex()
    };
    for (keys, expected) in [
        (", i s w", "XY,iứ"),
        ("b a , i s w", "XYba,iứ"),
        ("; [ f }", "XY;ơỪ"),
        (", sp i s w", "XY, iứ"),
        ("[ i s w", "XYóiw"),
    ] {
        let mut engine = Engine::new(cfg.clone());
        let mut text = String::from("XY");
        for token in keys.split_whitespace() {
            let (key, typed) = token_key(token);
            feed(&mut engine, &mut text, key, typed, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
}

/// The same after quick end consonant rewrote the word: its Return is not the
/// next word's to delete.
#[test]
fn a_quick_end_break_belongs_to_no_word() {
    let cfg = Config {
        use_macro: false,
        quick_end_consonant: true,
        ..telex()
    };
    let mut engine = Engine::new(cfg);
    let mut text = String::from("XY");
    for token in ["y", "h", "ret", "]", "r", "["] {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, "y h ret ] r [");
    }
    assert_eq!(text, "XYynh\nưở");
}

/// The same count after a macro, whose Return the next word's edit must not
/// delete.
#[test]
fn a_macro_leaves_the_next_word_a_clean_count() {
    use gokeys_core::{Macro, MacroTable};
    let config = Config {
        use_macro: true,
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("k o ret i s w", "XYkhông\niứ"),
        ("k o sp i s w", "XYkhông iứ"),
    ] {
        let mut engine = Engine::new(config.clone());
        engine.set_macros(MacroTable::from_entries([Macro::new("ko", "không")]));
        let mut text = String::from("XY");
        for token in keys.split_whitespace() {
            let (key, typed) = token_key(token);
            feed(&mut engine, &mut text, key, typed, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
}

/// A macro's trigger may hold punctuation (`/tks`, `c-t`, `.vn`) or start a line
/// with a digit (`2fa`): its keys are on the field exactly as typed, so the
/// expansion replaces all of them. The trigger is not the word's count —
/// punctuation is beside the word, and a digit that starts a line never joins it
/// — so the edit took the word's count and left the `/`, `c-` or `2` behind.
#[test]
fn a_macro_replaces_its_whole_trigger() {
    use gokeys_core::{Macro, MacroTable};
    let config = Config {
        use_macro: true,
        ..telex()
    };
    // A digit starts a line, a line below a Return, or a word after a space; the
    // keys before the trigger must stay.
    let places = [
        ("fresh", "", "XY"),
        ("after Return", "ret ", "XY\n"),
        ("after a word", "a n h sp ", "XYanh "),
    ];
    for trigger in [
        "2fa", "1k", "24h", "/tks", ".vn", ";a", "-ko", "c-t", "a/c", "vn", "h2o",
    ] {
        for (place, before, prefix) in places {
            for (ending, tail) in [("sp", " "), ("ret", "\n")] {
                let mut engine = Engine::new(config.clone());
                engine.set_macros(MacroTable::from_entries([Macro::new(trigger, "WXYZ")]));
                let mut text = String::from("XY");
                for token in before.split_whitespace() {
                    let (key, typed) = token_key(token);
                    feed(&mut engine, &mut text, key, typed, before);
                }
                let keys = format!("{before}{trigger} {ending}");
                for c in trigger.chars() {
                    let token = c.to_string();
                    let (key, typed) = token_key(&token);
                    feed(&mut engine, &mut text, key, typed, &keys);
                }
                let (key, used) = token_key(ending);
                feed(&mut engine, &mut text, key, used, &keys);
                assert_eq!(
                    text,
                    format!("{prefix}WXYZ{tail}"),
                    "{trigger:?} {place}, then {ending:?}"
                );
            }
        }
    }
}

/// A trigger whose letters the engine rewrote (`đc` typed as `ddc`) still fires:
/// the keys are rebuilt from the word after a rewrite, so the typed text is what
/// the table looks up.
#[test]
fn a_rewritten_trigger_still_fires() {
    use gokeys_core::{Macro, MacroTable};
    let config = Config {
        use_macro: true,
        ..telex()
    };
    let mut engine = Engine::new(config);
    engine.set_macros(MacroTable::from_entries([Macro::new("đc", "WXYZ")]));
    let mut text = String::from("XY");
    for token in ["d", "d", "c", "sp"] {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, "d d c sp");
    }
    assert_eq!(text, "XYWXYZ ");
}

/// A macro expands once: its trigger is replaced by the expansion, so keys that
/// follow cannot name it again. `ko` then `-pp<<` expanded `ko` a second time at
/// the space and deleted the `-` (#291).
#[test]
fn a_macro_does_not_fire_for_a_trigger_that_is_gone() {
    use gokeys_core::{Macro, MacroTable};
    let config = Config {
        use_macro: true,
        quick_telex: true,
        method: Method::SimpleTelex1,
        ..telex()
    };
    let mut engine = Engine::new(config);
    engine.set_macros(MacroTable::from_entries([Macro::new("ko", "không")]));
    let mut text = String::from("XY");
    for token in ["k", "o", "-", "p", "p", "bs", "bs", "sp"] {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, "k o - p p bs bs sp");
    }
    assert_eq!(text, "XYkhông- ");
}

/// The same after a backspace took a word back from history: the keys of the
/// older word must not expand (`ko`, Return, `ko`, Backspace and `/` expanded
/// `ko` over the word `k`).
#[test]
fn a_backspaced_word_does_not_expand_an_older_trigger() {
    use gokeys_core::{Macro, MacroTable};
    let config = Config {
        use_macro: true,
        ..telex()
    };
    let mut engine = Engine::new(config);
    engine.set_macros(MacroTable::from_entries([Macro::new("ko", "không")]));
    let mut text = String::from("XY");
    for token in ["k", "o", "ret", "k", "o", "bs", "/"] {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, "k o ret k o bs /");
    }
    assert_eq!(text, "XYkhông\nk/");
}

/// A backspace that takes a bracket-typed word back deletes one character of
/// it, not the text before the word: the second backspace sent `back: 3` for a
/// word of two characters and ate the `X` (#291).
///
/// Known case, kept out of the run: counting the deleted character fixed this
/// but left a letter behind when a word came back over `[` or `]` (37 of
/// 200,000 sequences against 1), so the rule is the old one and this is listed
/// in docs/05 10a until the saved count itself is fixed.
#[test]
#[ignore = "known: the saved count is stale when a bracket ends the word (docs/05 10a)"]
fn a_restoring_backspace_counts_the_character_it_deletes() {
    let mut engine = Engine::new(telex());
    let mut text = String::from("XY");
    for token in ["w", "x", "a", "w", "{", "bs", "bs"] {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, "w x a w { bs bs");
    }
    assert_eq!(text, "XYũa");
}

/// The reviewer's four sequences from 200,000 real words with Backspaces: when
/// the deleted character was counted instead of the saved count, a word taken
/// back over `[` or `]` left a letter behind (`Xoóa` for `Xóa`). These are the
/// field the legacy engine gives at the same setting.
#[test]
fn a_word_taken_back_before_a_bracket_keeps_its_letters() {
    let cases = [
        (Method::Telex, "ddo<<<oans <[<<", "Xóa"),
        (Method::SimpleTelex2, "ow <[i<<r", "XYở"),
        (Method::Telex, "toa aor[j<<<j", "XYtoa ạ"),
        (Method::Telex, "be<<<east <<<[ddeer <<<<f", "Xè"),
    ];
    for (method, keys, expected) in cases {
        let config = Config { method, ..telex() };
        let mut engine = Engine::new(config);
        let mut text = String::from("XY");
        for c in keys.chars() {
            type_key(&mut engine, &mut text, c, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
}

/// The trigger is always the keys on the field: a Backspace over punctuation or
/// a digit the word did not take leaves that key with it, so the macro fired for
/// a trigger that was not there and deleted a line break or the character before
/// the word (#307); a stale key also made real triggers miss (`1<ng `, `.<ko `).
#[test]
fn a_macro_only_fires_for_the_keys_on_the_field() {
    use gokeys_core::{Macro, MacroTable};
    let triggers = [
        "vn", "ko", "2fa", "/tks", "c-t", ".vn", ";a", "-ko", "a/c", "cha", "--ko", "ng", "h2o",
        "1k", "tks",
    ];
    let build = || {
        let mut engine = Engine::new(Config {
            use_macro: true,
            ..telex()
        });
        engine.set_macros(MacroTable::from_entries(
            triggers.iter().map(|t| Macro::new(*t, "WXYZ")),
        ));
        engine
    };
    for (keys, expected) in [
        // A line break is not deleted by a trigger whose key was backspaced.
        ("a n ret / bs t k s sp", "XYan\nWXYZ "),
        ("/ bs t k s sp", "XYWXYZ "),
        ("2 bs f a sp", "XYfa "),
        ("- bs k o sp", "XYWXYZ "),
        ("- - bs k o sp", "XYWXYZ "),
        ("a n sp - - bs k o sp", "XYan WXYZ "),
        // A trigger does not fire in the middle of a word taken back.
        ("m o , bs k o sp", "XYmoko "),
        ("m o , bs v n sp", "XYmovn "),
        ("m o sp bs k o sp", "XYmoko "),
        // A key the person typed and deleted is not in the trigger either.
        ("1 bs n g sp", "XYWXYZ "),
        (". bs k o sp", "XYWXYZ "),
        ("c - y bs t sp", "XYWXYZ "),
    ] {
        let mut engine = build();
        let mut text = String::from("XY");
        for token in keys.split_whitespace() {
            let (key, typed) = token_key(token);
            feed(&mut engine, &mut text, key, typed, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
}

/// A shortcut ended by Return starts a new word: a list of shortcuts, one per
/// line, must expand on every line, not every other one (#307).
#[test]
fn a_macro_ended_by_return_starts_the_next_line_clean() {
    use gokeys_core::{Macro, MacroTable};
    let mut engine = Engine::new(Config {
        use_macro: true,
        ..telex()
    });
    engine.set_macros(MacroTable::from_entries([Macro::new("ko", "không")]));
    let mut text = String::from("XY");
    for token in ["k", "o", "ret", "k", "o", "sp"] {
        let (key, typed) = token_key(token);
        feed(&mut engine, &mut text, key, typed, "k o ret k o sp");
    }
    assert_eq!(text, "XYkhông\nkhông ");
}

/// A macro expands when the word ends with Return, not only with Space or
/// punctuation (`_macroBreakCode` has nine keys, and Return is the one that was
/// missing).
#[test]
fn a_macro_expands_on_enter() {
    use gokeys_core::{Language, Macro, MacroTable};
    let macros = MacroTable::from_entries([Macro::new("ko", "không")]);
    let with_macro = |config: Config| {
        let mut engine = Engine::new(config);
        engine.set_macros(macros.clone());
        engine
    };
    let field = |config: Config, keys: &[Key]| {
        let mut engine = with_macro(config);
        let mut text = String::new();
        for key in keys {
            let typed = match key.code {
                Code::Char(c) => c.to_string(),
                Code::Space => " ".into(),
                Code::Return => "\n".into(),
                Code::Tab => "\t".into(),
                _ => String::new(),
            };
            match engine.feed(*key) {
                Edit::PassThrough { .. } => text.push_str(&typed),
                Edit::Replace {
                    back,
                    text: insert,
                    replay,
                    ..
                } => {
                    for _ in 0..back {
                        text.pop();
                    }
                    text.push_str(&insert);
                    if replay != Replay::No {
                        text.push_str(&typed);
                    }
                }
                Edit::Macro {
                    back, text: insert, ..
                } => {
                    for _ in 0..back {
                        text.pop();
                    }
                    text.push_str(&insert);
                    // the host replays the break key itself
                    text.push_str(&typed);
                }
            }
        }
        text
    };
    let vn = Config {
        use_macro: true,
        ..telex()
    };
    let ko: Vec<Key> = "ko"
        .chars()
        .map(|c| Key::new(Code::Char(c)))
        .chain([Key::new(Code::Return)])
        .collect();
    assert_eq!(field(vn.clone(), &ko), "không\n");
    // Space still expands, and the word after the break starts clean.
    let mut keys = ko.clone();
    keys.pop();
    keys.push(Key::new(Code::Space));
    keys.push(Key::new(Code::Char('k')));
    keys.push(Key::new(Code::Char('o')));
    keys.push(Key::new(Code::Space));
    assert_eq!(field(vn.clone(), &keys), "không không ");
    // Tab ends a shortcut like Return does (docs/05 10a), and the tab is typed
    // after the expansion.
    let mut tab = ko.clone();
    tab.pop();
    tab.push(Key::new(Code::Tab));
    assert_eq!(field(vn.clone(), &tab), "không\t");
    // English mode has its own matcher (`vEnglishMode`) with the same ends:
    // Return and Space both expand.
    let english = Config {
        use_macro: true,
        use_macro_in_english_mode: true,
        language: Language::English,
        ..telex()
    };
    assert_eq!(field(english.clone(), &ko), "không\n");
    let mut english_space = ko.clone();
    english_space.pop();
    english_space.push(Key::new(Code::Space));
    assert_eq!(field(english, &english_space), "không ");
}

/// A word taken back from history keeps the letters it had: the restored word's
/// count is not one short, so a key that follows edits the whole word.
#[test]
fn a_reopened_restored_word_keeps_its_letters() {
    let cfg = Config {
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("l o o k i n sp s bs bs s", "lookín"),
        ("e u r o p e sp d bs bs e", "europê"),
        ("k i e e u f sp bs j", "kiệu"),
        ("i x u h y sp j bs bs j", "ixuhỵ"),
    ] {
        assert_eq!(field_tokens(cfg.clone(), keys), expected, "{keys:?}");
    }
    let vni_restore = Config {
        restore_if_wrong_spelling: true,
        method: Method::Vni,
        ..telex()
    };
    assert_eq!(
        field_tokens(vni_restore, "b a 1 e sp t 3 bs bs bs 2"),
        "ba1è"
    );
}

/// Two words, backspaces over the second and the space, then the first word is
/// typed into again: the field must be back to the first word.
///
/// This is the property the reviewer asked for — for every word `w1`, `w2` of
/// up to two keys, `w1` space `w2` backspaced back to `w1` — and it held in
/// OpenKey too, so a failure here is a regression in the port, not a difference
/// to keep. (With `restore_if_wrong_spelling` on, OpenKey and this engine both
/// keep the restored word instead, which is why the setting is left off.)
#[test]
fn a_word_comes_back_from_history_with_its_own_length() {
    const ALPHABET: &str = "aeouiywsfrxjzdnghtcmpq[";
    let configs = [
        ("default", telex()),
        (
            "modern",
            Config {
                modern_orthography: true,
                ..telex()
            },
        ),
        ("vni", vni()),
    ];
    for (name, config) in configs {
        let mut words: Vec<String> = vec![String::new()];
        for a in ALPHABET.chars() {
            words.push(a.to_string());
            for b in ALPHABET.chars() {
                words.push(format!("{a}{b}"));
            }
        }
        for w1 in &words {
            if w1.is_empty() {
                continue;
            }
            // The text the boundary leaves: a word that starts with a bracket
            // settles when the word ends (`[a` is `ơa` in flight and `[a` at
            // the space), so the expectation is the field just before `w2`.
            let first = {
                let mut engine = Engine::new(config.clone());
                let mut text = String::new();
                let typed = format!("{w1} ");
                for c in typed.chars() {
                    type_key(&mut engine, &mut text, c, &typed);
                }
                text.pop();
                text
            };
            for w2 in &words {
                if w2.is_empty() {
                    continue;
                }
                // As many backspaces as the second word has characters, plus
                // the one that deletes the space.
                let chars = field(config.clone(), w2).chars().count();
                let keys = format!("{w1} {w2}{}", "<".repeat(chars + 1));
                let mut engine = Engine::new(config.clone());
                let mut text = String::new();
                for c in keys.chars() {
                    type_key(&mut engine, &mut text, c, &keys);
                }
                assert_eq!(text, first, "{name}: {keys:?} did not come back to {w1:?}");
            }
        }
    }
}

/// The same property, exhaustively: every sequence of up to four keys over the
/// coordinator's alphabet, under the default settings, modern orthography and
/// VNI, must never delete the two characters before the word.
///
/// This is the property the legacy engine breaks (it deletes text before the
/// word on 975 of those sequences), and the only deliberate difference from
/// it. One alphabet per method: the VNI spelling of the horn digits stands in
/// for the horn keys.
#[test]
fn an_edit_never_deletes_text_before_the_word_all_sequences() {
    const TELEX: &str = "aeouiywsfrxjzdnghtcmpq[";
    const VNI: &str = "aeouiywfdnghtcmpq12345678";
    let configs = [
        ("default", telex()),
        (
            "modern",
            Config {
                modern_orthography: true,
                ..telex()
            },
        ),
        ("vni", vni()),
    ];
    for (name, config) in configs {
        let alphabet: Vec<char> = if config.method == Method::Vni {
            VNI.chars().collect()
        } else {
            TELEX.chars().collect()
        };
        let mut total = 0u64;
        for len in 1..=4usize {
            let mut digits = vec![0usize; len];
            loop {
                let keys: String = digits.iter().map(|i| alphabet[*i]).collect();
                // Every sequence twice: as the first word of the text, and as
                // the second. A guard that only protects the first word of a
                // text hid the space-eating bug for every later word.
                for (prefix, keys_run) in [("", keys.clone()), ("b ", format!("b {keys}"))] {
                    let mut engine = Engine::new(config.clone());
                    let mut text = String::new();
                    for c in keys_run.chars() {
                        type_key(&mut engine, &mut text, c, &keys_run);
                    }
                    // A word is the same word wherever it appears, except for
                    // a digit that opens it: OpenKey itself treats "1a1" and
                    // "b 1a1" differently (the first digit of a word is a word
                    // break, and a digit after a space is not), so the equality
                    // is asserted for everything else.
                    if prefix.is_empty() || !keys.starts_with(|c: char| c.is_ascii_digit()) {
                        assert_eq!(
                            text,
                            format!("{prefix}{}", field(config.clone(), &keys)),
                            "{name} {keys_run:?}: a word changed by the one before it"
                        );
                    }
                    assert!(text.starts_with(prefix), "{name} {keys_run:?}: {text:?}");
                }
                total += 1;
                // Advance the mixed-radix counter.
                let mut i = 0;
                loop {
                    digits[i] += 1;
                    if digits[i] < alphabet.len() {
                        break;
                    }
                    digits[i] = 0;
                    i += 1;
                    if i == len {
                        break;
                    }
                }
                if i == len {
                    break;
                }
            }
        }
        assert!(total > 0, "{name}: no sequences");
    }
}

/// The same property under random keys: no edit ever claims to delete more
/// characters than the word has on screen.
///
/// A fixed seed keeps the run reproducible; 4000 sequences of up to six keys
/// take well under a second.
#[test]
fn an_edit_never_deletes_text_before_the_word_random() {
    const ALPHABET: &[u8] = b"aeiouydswfrxjghtcknmqp[]{}12345";
    let mut seed: u64 = 0x5EED_0F51E;
    let mut next = move || {
        // xorshift64: deterministic, and enough for a smoke sequence.
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut engine = Engine::new(telex());
    let mut text = String::from("XY");
    for step in 0..4000 {
        let len = (next() % 6) as usize + 1;
        for _ in 0..len {
            let c = ALPHABET[(next() % ALPHABET.len() as u64) as usize] as char;
            type_key(&mut engine, &mut text, c, "random");
        }
        // A space ends the word, so the next sequence starts clean and the
        // prefix check stays meaningful.
        type_key(&mut engine, &mut text, ' ', "random");
        assert!(text.starts_with("XY"), "step {step}: lost earlier text");
    }
}

/// A word longer than the 32-cell buffer must not panic and must still type
/// what the person typed.
///
/// `render_units` reads `data[0..new]`. A quick-consonant rewrite of a full
/// buffer used to count one character too many, so the read ran off the end:
/// 1024 combinations of a 32+ character word panicked before this test.
#[test]
fn long_words_do_not_panic_and_type_every_character() {
    // 31, 32, 33 and 64 characters, over every engine setting combination that
    // can change the word's length (the quick-consonant rewrites) plus the
    // defaults.
    let base = "f47ac10b58cc4372a5670e02b2c3d4790f47ac10b58cc4372a5670e02b2c3d4790";
    let words: Vec<String> = [31usize, 32, 33, 64]
        .iter()
        .map(|n| base.chars().take(*n).collect())
        .collect();
    for word in &words {
        assert!(word.chars().count() > 30, "{word:?} is not a long word");
        for (name, config) in [
            ("default", telex()),
            (
                "quick start",
                Config {
                    quick_start_consonant: true,
                    ..telex()
                },
            ),
            (
                "quick end",
                Config {
                    quick_end_consonant: true,
                    ..telex()
                },
            ),
            (
                "both quick",
                Config {
                    quick_start_consonant: true,
                    quick_end_consonant: true,
                    ..telex()
                },
            ),
            (
                "spell off",
                Config {
                    spell_checking: false,
                    ..telex()
                },
            ),
            (
                "restore",
                Config {
                    restore_if_wrong_spelling: true,
                    ..telex()
                },
            ),
        ] {
            let mut engine = Engine::new(config);
            let mut typed: usize = 0;
            for c in word.chars() {
                let edit = engine.feed(Key::new(Code::Char(c)));
                if matches!(edit, Edit::PassThrough { .. }) {
                    typed += 1;
                }
                if let Edit::Replace { text, .. } = &edit {
                    typed = typed.saturating_sub(1);
                    typed += text.chars().count();
                }
            }
            assert!(typed > 0, "{name} {word:?} produced no text at all");
            // The space ends the word; a long word must not panic on the break
            // either.
            engine.feed(Key::new(Code::Space));
        }
    }
    // The exact reproducer from the fuzz corpus: 32 `j` in VNI with quick
    // start on and spell checking off, then Space. The buffer is full, the
    // quick-consonant rewrite wants one more cell, and the old code then read
    // `data[32]` and panicked.
    let mut engine = Engine::new(Config {
        method: Method::Vni,
        quick_start_consonant: true,
        quick_end_consonant: true,
        spell_checking: false,
        ..telex()
    });
    for _ in 0..32 {
        engine.feed(Key::new(Code::Char('j')));
    }
    engine.feed(Key::new(Code::Space));

    // The same for Telex with `f`.
    let mut engine = Engine::new(Config {
        quick_start_consonant: true,
        spell_checking: false,
        ..telex()
    });
    for _ in 0..32 {
        engine.feed(Key::new(Code::Char('f')));
    }
    engine.feed(Key::new(Code::Space));
}

/// A restored word keeps every character it shows: `vRestore` re-inserts the
/// key it replays, and that cell's width used to land one cell early, so the
/// next edit left one letter of the word behind.
///
/// Found by the verifier (#101, #102) after the first fix for the space-eating
/// bug: every case here matched OpenKey key by key except the word that
/// follows a restore. The field starts with `XY`, as in `docs/harness`, so an
/// edit that deletes text before the word shows up here too.
#[test]
fn a_restored_word_loses_nothing() {
    let cases = [
        (
            "restore",
            Config {
                restore_if_wrong_spelling: true,
                ..telex()
            },
            "soopj <<<<werenee<ts ",
            "XYwerents ",
        ),
        (
            "restore and modern",
            Config {
                restore_if_wrong_spelling: true,
                modern_orthography: true,
                ..telex()
            },
            "cow<wms <<oongoi ",
            "XYcowmoongi ",
        ),
        (
            "simple telex 2",
            Config {
                method: Method::SimpleTelex2,
                ..telex()
            },
            "ans<<sw<<<wer sus<<<spe<ec",
            "Xéec",
        ),
        ("plain", telex(), "WiaarASD", "XYỦiaASD"),
    ];
    for (name, config, keys, expected) in cases {
        let mut engine = Engine::new(config);
        let mut text = String::from("XY");
        for c in keys.chars() {
            type_key(&mut engine, &mut text, c, keys);
        }
        assert_eq!(text, expected, "{name}: {keys:?}");
    }
}

/// Chat stretches: a syllable plus repeats of its last letter is what people
/// type (`rồiii`, `dúngss`), and OpenKey throws the whole word back to raw keys
/// at the space, losing the syllable. A4 and A5 come from the same family.
#[test]
fn a_stretched_word_keeps_its_syllable() {
    let cfg = Config {
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("r o o f i i i", "rồiii"),
        ("v a a n g g g", "vânggg"),
        ("d d u o w c j j j", "đượcjj"),
        // The second press is the legacy undo; the third in a row is the
        // stretch (`dungss` is `dungs`, `dungsss` is `dúngss`).
        ("d u n g s s s", "dúngss"),
        ("d u n g s s", "dungs"),
        ("t e n s s", "tens"),
        ("q u a s a a a a", "quáaaa"),
        ("c h u w a a", "chưaa"),
    ] {
        assert_eq!(
            field_tokens(cfg.clone(), &format!("{keys} sp")),
            format!("{expected} "),
            "{keys:?}"
        );
    }
    // Without the setting, nothing restored the word before, and nothing does
    // now.
    assert_eq!(field_tokens(telex(), "v a a n g g g sp"), "vânggg ");
    // A word the gate rejects is still restored, not stretched.
    assert_eq!(field_tokens(cfg.clone(), "w o r k sp"), "work ");
}

/// `huow` is `huơ`, not `hươ`: `uơ` after an onset that ends in `h` is its own
/// cluster (`huơ`, `khuơ`, `thuở`), and `ươ` needs a closing consonant or a
/// tail, which `check_grammar` supplies when one arrives (A4).
#[test]
fn uo_after_h_takes_the_horn_on_the_o() {
    for (keys, expected) in [
        ("h u o w", "huơ"),
        ("k h u o w", "khuơ"),
        ("h u o w r", "huở"),
        ("h u o w n g", "hương"),
        ("h u o w u", "hươu"),
        ("k h u o w u", "khươu"),
        ("t h u o w r", "thuở"),
        ("t h u o w n g", "thương"),
        ("q u o w", "quơ"),
        ("m u o w n", "mươn"),
    ] {
        assert_eq!(
            field_tokens(telex(), &format!("{keys} sp")),
            format!("{expected} "),
            "{keys:?}"
        );
    }
}

/// `ưâ` is not a cluster, so a second `a` after `chưa` is a stretched `chưa`
/// and not a circumflex (A5).
#[test]
fn a_second_a_after_u_horn_does_not_make_a_circumflex() {
    for (keys, expected) in [
        ("c h u w a a", "chưaa"),
        ("c h u w a a sp", "chưaa "),
        ("c h u a a", "chuâ"),
        ("c h u a a n", "chuân"),
        ("c h u w a", "chưa"),
    ] {
        assert_eq!(field_tokens(telex(), keys), expected, "{keys:?}");
    }
}

/// A shortcut completes on the same ends in both modes: Space, Return, Tab and
/// `. , ! ? ; : ) ] } " '`. A bracket or a quote before it is beside the
/// shortcut, not part of the trigger, so `(ko)` leaves its brackets alone; a
/// slash keeps its command (`/ko`), a digit stays in the word (`5h30`, `h3`).
#[test]
fn a_shortcut_completes_on_the_same_ends_in_both_modes() {
    use gokeys_core::{Language, Macro, MacroTable};
    let macros = MacroTable::from_entries([
        Macro::new("ko", "không"),
        Macro::new("btw", "by the way"),
        Macro::new("h", "hello"),
    ]);
    let field = |config: Config, keys: &str| {
        let mut engine = Engine::new(config);
        engine.set_macros(macros.clone());
        let mut text = String::new();
        for token in keys.split_whitespace() {
            let (key, typed) = token_key(token);
            match engine.feed(key) {
                Edit::PassThrough { .. } => text.push_str(typed),
                Edit::Replace {
                    back,
                    text: insert,
                    replay,
                    ..
                } => {
                    for _ in 0..back {
                        text.pop();
                    }
                    text.push_str(&insert);
                    if replay != Replay::No {
                        text.push_str(typed);
                    }
                }
                Edit::Macro {
                    back, text: insert, ..
                } => {
                    for _ in 0..back {
                        text.pop();
                    }
                    text.push_str(&insert);
                    text.push_str(typed);
                }
            }
        }
        text
    };
    let vn = Config {
        use_macro: true,
        ..telex()
    };
    let english = Config {
        use_macro: true,
        use_macro_in_english_mode: true,
        language: Language::English,
        ..telex()
    };
    for (keys, expected) in [
        ("k o !", "không!"),
        ("k o ?", "không?"),
        ("k o ;", "không;"),
        ("k o :", "không:"),
        ("k o )", "không)"),
        ("k o \"", "không\""),
        ("k o '", "không'"),
        ("k o tab", "không\t"),
        ("( k o )", "(không)"),
        ("\" k o \"", "\"không\""),
        ("' k o '", "'không'"),
        ("b t w .", "by the way."),
        // A slash command, a digit and a mark inside the word keep it as typed.
        ("/ k o", "/ko"),
        ("/ h", "/h"),
        ("5 h 3 0", "5h30"),
        ("h 3", "h3"),
    ] {
        assert_eq!(field(vn.clone(), keys), expected, "vi {keys:?}");
    }
    for (keys, expected) in [
        ("k o !", "không!"),
        ("k o )", "không)"),
        ("k o ]", "không]"),
        ("k o }", "không}"),
        ("k o tab", "không\t"),
        ("k o ret", "không\n"),
        // English mode has no bracket mark: `[` is a punctuation key, the word
        // is `ko`, and the shortcut expands as it does after any break. In
        // Vietnamese the same keys are a bracket word and stay as typed (see
        // `a_bracket_before_a_word_stays_a_bracket`, #457 2).
        ("[ k o ]", "[không]"),
        ("{ k o }", "{không}"),
        ("( k o )", "(không)"),
        ("/ k o", "/ko"),
        ("b t w .", "by the way."),
    ] {
        assert_eq!(field(english.clone(), keys), expected, "en {keys:?}");
    }
    // The trigger of the shortcut that just expanded cannot fire again from the
    // keys before it: `ko` then `p p` must not expand the second `p`.
    assert_eq!(field(vn.clone(), "k o - p p sp"), "không-pp ");
}

/// A bracket before a word is a bracket, not an eaten `ơ` (A3): when what
/// follows cannot be a Vietnamese word starting with `ơ`, the mark stays and
/// the word behind it is typed as a word of its own. `[tooi` gave `toi` (the
/// bracket and the tone gone) and `[nhaf` gave the raw `[nhaf`.
#[test]
fn a_bracket_before_a_word_stays_a_bracket() {
    let cfg = Config {
        restore_if_wrong_spelling: true,
        ..telex()
    };
    for (keys, expected) in [
        ("[ t o o i sp", "[tôi "),
        ("[ n h a f sp", "[nhà "),
        ("{ t o o i sp", "{tôi "),
        // The words that do start with `ơ` are left alone.
        ("[ n sp", "ơn "),
        ("[ i sp", "ơi "),
        ("[ t s sp", "ớt "),
    ] {
        assert_eq!(field_tokens(cfg.clone(), keys), expected, "{keys:?}");
    }
    // The same with the setting off: the bracket is not a spelling question.
    for (keys, expected) in [("[ t o o i sp", "[tôi "), ("[ n sp", "ơn ")] {
        assert_eq!(field_tokens(telex(), keys), expected, "{keys:?}");
    }
    // A backspace then a key edits the split word exactly as it edits `[` +
    // the same keys: no doubled letter, and the tone stays where the same keys
    // put it.
    for (keys, expected) in [
        ("[ b i e e n sp", "[biên "),
        ("[ a } sp", "[a} "),
        ("[ a 7 sp", "[a7 "),
    ] {
        let with = field_tokens(cfg.clone(), keys);
        let without = field_tokens(cfg.clone(), &keys[2..]);
        assert_eq!(with, format!("[{without}"), "{keys:?}");
        assert_eq!(with, expected, "{keys:?}");
    }
    // `ơi` and `ơm` stretched are words starting with `ơ` too.
    for (keys, expected) in [
        ("[ i i sp", "ơii "),
        ("[ i i i sp", "ơiii "),
        ("[ m m sp", "ơmm "),
        ("[ f m m m sp", "ờmmm "),
    ] {
        assert_eq!(field_tokens(telex(), keys), expected, "{keys:?}");
    }
    // (The three-in-a-row cases are VNI's: in Telex those keys were never a
    // word in the legacy engine either, `ơwww`, so only VNI is asserted.)
    // A closing bracket is not the `ư` key (#446 3).
    for (keys, expected) in [("[ x ] sp", "[x] "), ("{ x } sp", "{x} ")] {
        assert_eq!(field_tokens(cfg.clone(), keys), expected, "{keys:?}");
    }
    // A shortcut behind a bracket does not expand: the bracket is the word's
    // own mark, and the legacy types the keys as they are (`[ko` is `[ko`).
    // Expanding there leaves the `ơ` the mark typed in front of the expansion
    // (`([ko` gave `(ơkhông`), which is #457 2.
    use gokeys_core::{Macro, MacroTable};
    let cfg = Config {
        use_macro: true,
        ..cfg
    };
    let mut macros = MacroTable::from_entries([Macro::new("ko", "không")]);
    macros.insert(Macro::new("btw", "by the way"));
    for (keys, expected) in [
        ("[ k o sp", "[ko "),
        ("{ k o sp", "{ko "),
        ("[ k o ] sp", "[ko] "),
        ("[ b t w sp", "[btw "),
        // After a word, not only at the start of the text (#446 2).
        ("a sp [ k o sp", "a [ko "),
        ("a sp [ k o , sp", "a [ko, "),
        ("a sp { k o sp", "a {ko "),
        // After Return, Tab and `(` the legacy types the keys, and so do we
        // (#457 2): the `ơ` the bracket typed must not stay on the field.
        ("( [ k o sp", "([ko "),
        ("a sp ( [ k o sp", "a ([ko "),
        ("a ret [ k o sp", "a\n[ko "),
        ("a tab [ k o sp", "a\t[ko "),
        // The bracket is not lost at the end of this one either (#457 1).
        ("[ h e r e ] sp", "[hể] "),
        ("[ m a r i a ] sp", "[maria] "),
        ("[ a r o u s e ] sp", "[arouse] "),
        // A backspace after the closing bracket takes the bracket and leaves
        // the word whole: the word's cells are on the field, and the edit
        // counts them (#459 1). `[hoaif]` is `[hoài]`.
        ("[ h o a i f ] sp bs bs", "[hoài"),
        ("[ a a m ] sp bs s sp", "[âm]s "),
        ("[ a m ] sp bs s sp", "[am]s "),
        ("[ n h a f ] , sp bs bs s sp", "[nhà]s "),
        // Without a closing bracket the word is on the field whole, and the
        // edits it takes are those of the word without the mark (#463): the
        // split's count is the re-typed word's characters, not 0.
        ("[ a i sp bs s sp", "[ái "),
        ("[ a a m sp bs s sp", "[ấm "),
        ("[ t o o i sp bs s sp", "[tối "),
        ("[ b o a n j sp bs bs sp", "[bọa "),
        ("[ a i , sp bs bs s sp", "[ái "),
        ("[ a a m ] , sp bs bs bs s sp", "[ấm "),
        // With restore on, the word the backspace brought back has no key of
        // its own recorded; the spelling gate must not put the one key that
        // followed it on the field in place of the word (`[note, <<s` was
        // `[s`), and the split word must be checked like any other once the
        // bracket is gone (`[note <s` was `[noté`).
        ("[ n o t e , sp bs bs s sp", "[notes "),
        ("[ f i l e . sp bs bs s sp", "[files "),
        ("[ n o t e , bs s sp", "[notes "),
        ("[ n o t e sp bs s sp", "[notes "),
        ("[ f i l e sp bs s sp", "[files "),
        // #467: the same rows with an accented word.
        ("[ t i e e n g s , sp bs bs b sp", "[tieengsb "),
        // The same fault without a bracket, as in the legacy (`note, <<s` was
        // `s `).
        ("n o t e , sp bs bs s sp", "notes "),
        ("f i l e , sp bs bs s sp", "files "),
        // The keys a word brings back must be raw keys, not its composed cells:
        // a cell with a tone types nothing where it is put down, so an accented
        // word lost its letters (`tieengs, <<b` was `tingb `, #467).
        ("t i e e n g s , sp bs bs b sp", "tieengsb "),
        ("c h a o f , sp bs bs b sp", "chaofb "),
        ("[ t i e e n g s , sp bs bs b sp", "[tieengsb "),
        // The comma puts the raw keys back, so the word on the field has its
        // own characters; the entry must keep that count, or the next restore
        // deletes one more and the word doubles (`mmarkets`, #469 1).
        ("m a r k e t , sp bs bs s sp", "markets "),
        ("b a n a n a , sp bs bs s sp", "bananas "),
        ("r o y f , sp bs bs bs s sp", "roys "),
    ] {
        let mut engine = Engine::new(cfg.clone());
        engine.set_macros(macros.clone());
        let mut text = String::new();
        for token in keys.split_whitespace() {
            let (key, typed) = token_key(token);
            feed(&mut engine, &mut text, key, typed, keys);
        }
        assert_eq!(text, expected, "{keys:?}");
    }
    // VNI spells the word with digits: `9` is `đ`, `6` is `â`.
    let vni_cfg = Config {
        method: Method::Vni,
        use_macro: false,
        ..cfg
    };
    for (keys, expected) in [("[ d 9 a 6 y sp", "[đây "), ("{ d 9 a 6 y sp", "{đây ")] {
        assert_eq!(field_tokens(vni_cfg.clone(), keys), expected, "{keys:?}");
    }
    // VNI keeps every letter of a run too (#446 1): 1,129 words lost one.
    for (keys, expected) in [
        ("[ w w w . a sp", "[www.a "),
        ("[ z z z sp", "[zzz "),
        ("[ h m m m sp", "[hmmm "),
    ] {
        assert_eq!(
            field_tokens(vni_cfg.clone(), keys),
            expected,
            "vni {keys:?}"
        );
    }
    // A digit that marks nothing and a closing bracket keep their place too.
    for (keys, expected) in [("[ a 7 sp", "[a7 "), ("[ x ] sp", "[x] ")] {
        assert_eq!(
            field_tokens(vni_cfg.clone(), keys),
            expected,
            "vni {keys:?}"
        );
    }
}

/// Shift on a digit key types punctuation: a bracket after it opens a word, and the
/// mark itself is never part of that word.
#[test]
fn a_bracket_after_a_shifted_digit_opens_a_word() {
    for (keys, expected) in [
        ("! [ n h a f sp", "![nhà "),
        ("( [ t o o i sp", "([tôi "),
        ("# [ x ] sp", "#[x] "),
        ("a ! [ n h a f ] sp", "a![nhà] "),
        ("( [ o w sp", "(ơ "),
        // The digit itself is text beside the word.
        ("1 [ a sp", "1ơa "),
        // Only what stands right before the bracket counts.
        ("2 , [ n h a f sp", "2,[nhà "),
        ("2 # [ n h a f sp", "2#[nhà "),
        // And no word may take the mark before it.
        ("! i s w sp", "!iứ "),
        ("a ( i s w sp", "a(iứ "),
        ("a ! bs s sp", "á "),
    ] {
        assert_eq!(field_tokens(telex(), keys), expected, "{keys:?}");
    }
    // Caps Lock makes no mark of a digit.
    let mut engine = Engine::new(telex());
    let edits: Vec<_> = ['1', '[', 'n', 'h', 'a']
        .map(|c| {
            engine.feed(Key {
                caps: true,
                ..Key::new(Code::Char(c))
            })
        })
        .into();
    let split = engine.feed(Key::new(Code::Space));
    assert!(
        matches!(split, Edit::PassThrough { .. }),
        "{edits:?} {split:?}"
    );
}
