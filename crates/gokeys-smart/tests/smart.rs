//! The decision, as a caller sees it: the named words in both senses, the three
//! kinds of teencode, flips, capitals, and input that should never panic.

use gokeys_smart::{Choice, Context, Decision, Smart, Typed};

fn word(keys: &str, composed: &str) -> Typed {
    Typed {
        keys: keys.to_string(),
        composed: composed.to_string(),
        undone: None,
    }
}

/// Three decided words of an English sentence.
fn english_context() -> Context {
    let mut context = Context::new();
    for keys in ["the", "team", "will"] {
        context.record(
            keys,
            Decision {
                choice: Choice::AsTyped,
                sure: 1.0,
                text: None,
                evidence: true,
            },
        );
    }
    context
}

/// Three decided words of a Vietnamese sentence.
fn vietnamese_context() -> Context {
    let mut context = Context::new();
    for keys in ["anh", "em", "noi"] {
        context.record(
            keys,
            Decision {
                choice: Choice::Vietnamese,
                sure: 1.0,
                text: None,
                evidence: true,
            },
        );
    }
    context
}

fn chosen(smart: &Smart, keys: &str, composed: &str, context: &Context) -> String {
    let typed = word(keys, composed);
    let decision = smart.decide(&typed, context);
    decision.text(&typed).unwrap_or(keys).to_string()
}

#[test]
fn a_words_telex_keys_come_back_as_the_word() {
    let smart = Smart::new();
    for (keys, composed) in [
        ("tieengs", "tiếng"),
        ("nguwowif", "người"),
        ("khoong", "không"),
        ("rooif", "rồi"),
        ("ddi", "đi"),
        ("Em", "Em"),
        ("chuyeenj", "chuyện"),
        ("moojt", "một"),
    ] {
        assert_eq!(
            smart.decide(&word(keys, composed), &Context::new()).choice,
            Choice::Vietnamese,
            "{keys} should stay {composed}"
        );
    }
}

#[test]
fn the_named_pairs_take_the_sentence_they_are_in() {
    let smart = Smart::new();
    let english = english_context();
    let vietnamese = vietnamese_context();
    // Pairs where the Vietnamese syllable is a common word people write: the
    // sentence decides them, which is what the mode is for.
    for (keys, composed) in [
        ("car", "cả"),
        ("of", "ò"),
        ("is", "í"),
        ("his", "hí"),
        ("has", "há"),
        ("keeps", "kếp"),
    ] {
        assert_eq!(
            smart.decide(&word(keys, composed), &english).choice,
            Choice::AsTyped,
            "{keys} in an English sentence"
        );
        assert_eq!(
            smart.decide(&word(keys, composed), &vietnamese).choice,
            Choice::Vietnamese,
            "{keys} in a Vietnamese sentence"
        );
    }
    // Vietnamese borrows these more often than it writes their twin, so they need
    // more than a Vietnamese sentence to be read as it: a neighbour (`cho con bú`).
    for (keys, composed) in [("bus", "bú"), ("box", "bõ")] {
        for context in [&english, &vietnamese] {
            assert_eq!(
                smart.decide(&word(keys, composed), context).choice,
                Choice::AsTyped,
                "{keys}"
            );
        }
    }
}

/// `was` is never the rare `ứa`. In a Vietnamese sentence it is chat for `quá`.
#[test]
fn was_is_english_or_chat() {
    let smart = Smart::new();
    for (context, shown) in [
        (Context::new(), "was"),
        (english_context(), "was"),
        (vietnamese_context(), "wá"),
    ] {
        let was = word("was", "ứa");
        assert_eq!(smart.decide(&was, &context).text(&was), Some(shown));
    }
}

#[test]
fn a_word_the_syllable_list_barely_knows_loses_to_the_english_word() {
    let smart = Smart::new();
    // `tét` and `rôm` are in the inventory, but at the edge of it: a spelling
    // seen once in the subtitles is not a word people type, so the English word
    // wins in every sentence, Vietnamese ones included.
    for (keys, composed) in [("test", "tét"), ("room", "rôm")] {
        for context in [Context::new(), english_context(), vietnamese_context()] {
            assert_eq!(
                smart.decide(&word(keys, composed), &context).choice,
                Choice::AsTyped,
                "{keys}"
            );
        }
    }
}

#[test]
fn a_double_letter_that_no_syllable_has_never_turns() {
    let smart = Smart::new();
    // The brief's `error`: `rr` is not Vietnamese, so no reading of the keys is
    // Vietnamese and the word stays as typed in every sentence.
    for context in [Context::new(), english_context(), vietnamese_context()] {
        assert_eq!(
            smart.decide(&word("error", "ẻor"), &context).choice,
            Choice::AsTyped
        );
    }
}

#[test]
fn english_that_no_syllable_can_spell_stays() {
    let smart = Smart::new();
    for (keys, composed) in [
        ("check", "check"),
        ("PR", "PR"),
        ("lint", "lint"),
        ("graphql", "graphql"),
        ("fix", "fix"),
    ] {
        assert_eq!(
            smart.decide(&word(keys, composed), &Context::new()).choice,
            Choice::AsTyped,
            "{keys}"
        );
    }
}

#[test]
fn teencode_keeps_the_shape_it_was_typed_in() {
    let smart = Smart::new();
    // Literal teencode: no marks, nothing to convert, in any sentence.
    for (keys, composed) in [("ko", "ko"), ("dc", "dc"), ("ntn", "ntn"), ("vcl", "vcl")] {
        for context in [Context::new(), english_context(), vietnamese_context()] {
            assert_eq!(chosen(&smart, keys, composed, &context), keys);
        }
    }
    // Accented and stretched teencode: the marks and the repetition are the
    // point, so the reading they form has to survive in a Vietnamese sentence.
    for (keys, composed) in [
        ("bits", "bít"),
        ("zaajy", "zậy"),
        ("khoog", "khôg"),
        ("royf", "ròy"),
        ("ddejpppp", "đẹpppp"),
        ("quaaaas", "quáaaa"),
    ] {
        for context in [Context::new(), vietnamese_context()] {
            assert_eq!(
                chosen(&smart, keys, composed, &context),
                composed,
                "{keys} -> {composed}"
            );
        }
    }
}

#[test]
fn chat_spelling_keeps_its_marks_in_every_sentence() {
    let smart = Smart::new();
    // `bits` -> `bít` is the teencode reading and it outranks the English word in
    // both languages: chat spelling is evidence of the word, not of the sentence.
    for context in [Context::new(), english_context(), vietnamese_context()] {
        assert_eq!(
            smart.decide(&word("bits", "bít"), &context).choice,
            Choice::Vietnamese
        );
    }
}

#[test]
fn a_flip_is_remembered_and_forgotten() {
    let smart = &mut Smart::new();
    let word = word("test", "tét");
    assert_eq!(smart.decide(&word, &Context::new()).choice, Choice::AsTyped);

    smart
        .learned_mut()
        .correct(None, "test", Choice::Vietnamese, "tét");
    assert_eq!(
        smart.decide(&word, &Context::new()).choice,
        Choice::Vietnamese
    );
    // The flip outranks the sentence, or it could not fix a wrong guess.
    assert_eq!(
        smart.decide(&word, &english_context()).choice,
        Choice::Vietnamese
    );

    smart.forget("tét");
    assert_eq!(smart.decide(&word, &Context::new()).choice, Choice::AsTyped);
    assert!(smart.learned().is_empty());
}

#[test]
fn a_word_corrected_in_three_phrases_is_right_in_a_fourth() {
    let mut smart = Smart::new();
    let car = word("car", "cả");
    let after = |smart: &Smart, keys: &str, composed: &str| {
        let mut context = Context::new();
        let previous = word(keys, composed);
        let decision = smart.decide(&previous, &context);
        context.record_word(&previous, decision);
        smart.decide(&car, &context).choice
    };
    assert_eq!(after(&smart, "basn", "bán"), Choice::Vietnamese);
    for previous in ["thuê", "mua"] {
        smart.keep_after(Some(previous), &car, Choice::AsTyped, "car");
    }
    assert_eq!(after(&smart, "muaw", "mưa"), Choice::Vietnamese);
    assert_eq!(after(&smart, "basn", "bán"), Choice::Vietnamese);
    smart.keep_after(Some("rửa"), &car, Choice::AsTyped, "car");
    assert_eq!(after(&smart, "basn", "bán"), Choice::AsTyped);
}

/// With learning off a flip between two everyday words says nothing about a fourth phrase.
#[test]
fn flips_of_the_session_stay_with_their_neighbour_and_are_not_kept() {
    let mut smart = Smart::new();
    let car = word("car", "cả");
    let thue = word("thuee", "thuê");
    for previous in ["thuê", "mua", "rửa"] {
        smart.learn_after(previous, &car, Choice::AsTyped, "car");
    }
    assert!(smart.learned().is_empty());
    let after = |smart: &Smart, previous: &Typed| {
        let mut context = Context::new();
        context.record_word(previous, smart.decide(previous, &context));
        smart.decide(&car, &context).choice
    };
    assert_eq!(after(&smart, &thue), Choice::AsTyped);
    assert_eq!(after(&smart, &word("basn", "bán")), Choice::Vietnamese);
    smart.forget("car");
    assert_eq!(after(&smart, &thue), Choice::Vietnamese);
}

#[test]
fn only_reading_is_silent_about_two_readings() {
    let smart = Smart::new();
    let only = |keys, composed| smart.only_reading(&word(keys, composed));
    assert_eq!(only("car", "cả"), None);
    assert_eq!(only("how", "hơ"), None);
    assert_eq!(only("brief", "brief").as_deref(), Some("brief"));
    assert_eq!(only("Ardia", "Ardia").as_deref(), Some("Ardia"));
    assert_eq!(only("dduwowcj", "được").as_deref(), Some("được"));
    // Neither list knows either reading.
    assert_eq!(only("Zorvis", "Zỏvi"), None);
}

#[test]
fn a_flip_is_case_insensitive() {
    let smart = &mut Smart::new();
    smart
        .learned_mut()
        .correct(None, "Test", Choice::AsTyped, "Test");
    assert_eq!(
        smart
            .decide(&word("test", "tét"), &vietnamese_context())
            .choice,
        Choice::AsTyped
    );
    assert_eq!(smart.learned().listed().len(), 1);
}

#[test]
fn capitals_do_not_change_the_reading() {
    let smart = Smart::new();
    assert_eq!(
        smart.decide(&word("Car", "Cả"), &Context::new()).choice,
        Choice::Vietnamese
    );
    // A word in capitals gets the same weighing as the word in lower case
    // (`car` reads `cả`), so `CAR` reads `CẢ`; a token nobody typed as Telex —
    // `PR`, `API`, `APA` — keeps its letters as an acronym.
    assert_eq!(
        smart.decide(&word("CAR", "CẢ"), &Context::new()).choice,
        Choice::Vietnamese
    );
    assert_eq!(
        smart.decide(&word("PR", "PR"), &Context::new()).choice,
        Choice::AsTyped
    );
    assert_eq!(
        smart.decide(&word("API", "API"), &Context::new()).choice,
        Choice::AsTyped
    );
    assert_eq!(
        smart.decide(&word("APA", "ÂP"), &Context::new()).choice,
        Choice::AsTyped
    );
    assert_eq!(
        smart
            .decide(&word("Test", "Tét"), &english_context())
            .choice,
        Choice::AsTyped
    );
    assert_eq!(
        smart
            .decide(&word("Tiếng", "Tiếng"), &Context::new())
            .choice,
        Choice::Vietnamese
    );
}

#[test]
fn the_empty_word_and_very_long_words_are_handled() {
    let smart = Smart::new();
    assert_eq!(
        smart.decide(&word("", ""), &Context::new()).choice,
        Choice::AsTyped
    );
    let long_ascii = "a".repeat(4096);
    let long_marks = "tieengs".repeat(512);
    let long_mixed = "đẹp".repeat(1024);
    for keys in [&long_ascii, &long_marks, &long_mixed] {
        let decision = smart.decide(&word(keys, keys), &Context::new());
        assert!(matches!(
            decision.choice,
            Choice::Vietnamese | Choice::AsTyped
        ));
        assert!((0.0..=1.0).contains(&decision.sure));
    }
}

#[test]
fn random_input_never_panics() {
    let smart = Smart::new();
    // A tiny deterministic generator, so a failure is reproducible.
    let alphabet: Vec<char> = "abcdeghiklmnopqrstuvxyzáàảãạăâđêôơưýỳỷỹỵfjwzs'0123456789-_"
        .chars()
        .collect();
    let mut state: u64 = 0x5eed_1234_abcd_0001;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize
    };
    let mut context = Context::new();
    for _ in 0..20_000 {
        let chars = next() % 12;
        let keys: String = (0..chars)
            .map(|_| alphabet[next() % alphabet.len()])
            .collect();
        let composed: String = (0..chars)
            .map(|_| alphabet[next() % alphabet.len()])
            .collect();
        let decision = smart.decide(&word(&keys, &composed), &context);
        assert!(
            (0.0..=1.0).contains(&decision.sure),
            "{keys:?} {composed:?}"
        );
        context.record(&keys, decision);
    }
}

#[test]
fn the_context_forgets_and_reports() {
    let mut context = Context::new();
    assert_eq!(context.lean(), 0.0);
    assert_eq!(context.last(), None);

    for keys in ["anh", "em"] {
        context.record(
            keys,
            Decision {
                choice: Choice::Vietnamese,
                sure: 1.0,
                text: None,
                evidence: true,
            },
        );
    }
    assert_eq!(context.last(), Some("em"));
    assert!(context.lean() < 0.0);

    context.record(
        "the",
        Decision {
            choice: Choice::AsTyped,
            sure: 1.0,
            text: None,
            evidence: true,
        },
    );
    assert_eq!(context.last(), Some("the"));

    context.clear();
    assert_eq!(context.lean(), 0.0);
    assert_eq!(context.last(), None);
}

#[test]
fn the_tables_are_the_published_ones() {
    let smart = Smart::new();
    assert!(smart.english_forms() > 48_000);
    assert!(smart.vietnamese_forms() > 7_000);
    assert!(smart.teencode_forms() > 400);
    assert!(smart.english_freq("test").is_some());
    assert!(smart.english_freq("Test").is_some());
    assert!(smart.vietnamese_freq("cả").is_some());
    assert!(smart.is_teencode("ko"));
    assert!(smart.is_teencode("zậy"));
    assert!(!smart.is_teencode("tieengs"));
}

#[test]
fn the_same_word_gives_the_same_answer_twice() {
    let smart = Smart::new();
    let first = smart.decide(&word("car", "cả"), &Context::new());
    let second = smart.decide(&word("car", "cả"), &Context::new());
    assert_eq!(first, second);
}
