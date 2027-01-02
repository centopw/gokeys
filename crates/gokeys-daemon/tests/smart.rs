//! Smart typing, end to end: keys through the real processor and engine, the
//! field read back, with the words and sentences taken from the development
//! corpus (`data/smart/eval/dev.tsv`).
//!
//! What is proven here is the wiring, not the word lists' numbers (the crate's
//! own `examples/smart_eval.rs` measures those): a break rewrites the word
//! through the injector, the flip key puts the other reading back and the choice
//! is remembered, a macro wins, an app switch drops the sentence, a refused post
//! leaves the word alone, and with the setting off the field is exactly what the
//! engine produced before this feature existed.

mod common;

use gokeys_core::{
    AppId, Code, Config, Edit, Engine, Ext, Key, Language, Macro, MacroTable, Method, Modifiers,
    Platform, Replay,
};
use gokeys_daemon::apps::{AppEntry, AppTable};
use gokeys_platform::{Disposition, KeyProcessor};

use common::{char_key, flip_key, smart_config, World};

/// The field a bare engine produces for `keys`: what the daemon did before this
/// feature existed, computed through no processor at all.
fn engine_alone(config: &Config, keys: &str) -> String {
    let mut config = config.clone();
    config.smart_typing = false;
    let mut engine = Engine::new(config);
    let mut field = String::new();
    for c in keys.chars() {
        let key = char_key(c);
        match engine.feed(key) {
            Edit::PassThrough { .. } => field.push(c),
            Edit::Replace {
                back, text, replay, ..
            }
            | Edit::Macro {
                back, text, replay, ..
            } => {
                for _ in 0..back {
                    field.pop();
                }
                field.push_str(&text);
                if replay != Replay::No {
                    field.push(c);
                }
            }
        }
    }
    field
}

#[test]
fn a_break_puts_the_english_word_back() {
    let mut world = World::new(smart_config());
    // dev-0006: "Cái {en:test} này {en:flaky}, em bỏ qua tạm rồi mở {en:ticket}
    // sau". `test` composes as `tét` (the `s` is the acute) and the break turns
    // it back into the word; `flaky` and `ticket` are already what was typed.
    world.type_text("Cais test nayf flaky, em bor qua tamj rooif mowr ticket sau");
    assert_eq!(
        world.field(),
        "Cái test này flaky, em bỏ qua tạm rồi mở ticket sau",
        "the whole sentence, with the English words kept"
    );
}

#[test]
fn the_vietnamese_reading_stays_when_it_is_the_word() {
    let mut world = World::new(smart_config());
    // dev-0143: "Nay chợ vắng, tao mua được mớ rau rẻ" — nothing to change.
    world.type_text("Nay chowj vawngs, tao mua dduowcj mows rau rer");
    assert_eq!(world.field(), "Nay chợ vắng, tao mua được mớ rau rẻ");
}

#[test]
fn the_flip_key_puts_the_other_reading_back_and_remembers_it() {
    let mut world = World::new(smart_config());
    world.type_text("test ");
    assert_eq!(world.field(), "test ", "the break kept the word");

    assert_eq!(world.flip(), Disposition::Consumed, "the chord is ours");
    assert_eq!(
        world.field(),
        "tét ",
        "the flip put the Vietnamese reading back"
    );

    // The choice is remembered for that word: typing it again keeps the
    // Vietnamese reading without a second flip.
    world.type_text("test ");
    assert_eq!(world.field(), "tét tét ", "the flip is remembered");

    // A second flip goes back, and the field keeps one separator.
    assert_eq!(world.flip(), Disposition::Consumed);
    assert_eq!(world.field(), "tét test ");
}

#[test]
fn the_flip_first_undoes_what_the_next_word_changed() {
    for (typed, steps) in [
        // `thái` has another reading too: the second press goes on to it.
        (
            "Chef thais ",
            &["Chè thái ", "Chef thái ", "Chè thais ", "Chè thái "][..],
        ),
        // `you` has none, so the presses go back and forth.
        (
            "Did you ",
            &["Did you ", "Đi you ", "Did you ", "Đi you "][..],
        ),
        ("Chaos longf,", &["Cháo lòng,", "Chaos lòng,"][..]),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        for (press, wanted) in steps.iter().enumerate() {
            if press > 0 {
                assert_eq!(world.flip(), Disposition::Consumed);
            }
            assert_eq!(world.field(), *wanted, "{typed} {press}");
        }
    }
}

#[test]
fn a_held_vowel_keeps_the_word_and_its_mark() {
    for (typed, wanted) in [
        ("ddepj quasaaa ", "đẹp quáaa "),
        ("ddepj quasaaaaaa ", "đẹp quáaaaaa "),
        ("veef nhafaa ", "về nhàa "),
        ("daj vaang ajaaa ", "dạ vâng ạaa "),
        ("xong rooifi ", "xong rồii "),
        ("afaa ", "àa "),
        ("daj vaang ajaa ", "dạ vâng ạa "),
        ("xong rooifiii ", "xong rồiiii "),
        ("buoonf quasaaa, ", "buồn quáaa, "),
        ("DDEPJ QUASAAA ", "ĐẸP QUÁAA "),
        // Chat words, in a Vietnamese sentence and in an English one.
        ("Hix ddau quas ", "Hix đau quá "),
        ("Doo doo ", "Dô dô "),
        ("anh Keefe ", "anh Keefe "),
        ("Hee hee ", "Hee hee "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn names_of_code_and_addresses_take_no_marks() {
    for (typed, wanted) in [
        ("gox cd /var/log/cars ", "gõ cd /var/log/cars "),
        ("bieens car_id sai ", "biến car_id sai "),
        ("theo @nerf_this ddi ", "theo @nerf_this đi "),
        ("mail car@test.com nhes ", "mail car@test.com nhé "),
        (
            "https://github.com/cars/this xem nayf ",
            "https://github.com/cars/this xem này ",
        ),
        // A slash between words of a sentence is not a path.
        ("vaf/hoawcj car hai ", "và/hoặc cả hai "),
        ("50k/cais ", "50k/cái "),
        ("20/cais ", "20/cái "),
        ("2 cais/thangs ", "2 cái/tháng "),
        ("20 / cais ", "20 / cái "),
        ("nam /nuwx ", "nam /nữ "),
        ("(cais nayf) ", "(cái này) "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn a_flip_between_two_everyday_words_is_remembered_for_its_neighbour() {
    for (flipped, after, next, wanted) in [
        // The same words again need no second flip, and other sentences keep theirs.
        ("thuee car ", "thuê car ", "thuee car ", "thuê car "),
        ("thuee car ", "thuê car ", "goij car nhaf ", "gọi cả nhà "),
        ("gias max ", "giá max ", "nhaapj max nayf ", "nhập mã này "),
        ("gias max ", "giá max ", "gias max ", "giá max "),
        // A word with one everyday reading is remembered everywhere.
        ("mua tax ", "mua tax ", "tinhs tax ", "tính tax "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(flipped);
        world.flip();
        assert_eq!(world.field(), after, "{flipped}");
        world.type_text(next);
        assert_eq!(world.field(), format!("{after}{wanted}"), "{flipped}{next}");
    }
}

#[test]
fn undoing_the_first_word_is_not_a_rule_for_it() {
    let mut world = World::new(smart_config());
    world.type_text("Chef thais ");
    world.flip();
    world.type_text("naaus awn. ");
    assert_eq!(world.field(), "Chef thái nấu ăn. ");
    world.type_text("Chef thais ngon ");
    assert_eq!(world.field(), "Chef thái nấu ăn. Chè thái ngon ");
}

#[test]
fn the_flip_is_gone_once_another_key_is_typed() {
    let mut world = World::new(smart_config());
    world.type_text("test ");
    world.type_text("x");
    let before = world.field();
    assert_eq!(world.flip(), Disposition::Consumed);
    assert_eq!(world.field(), before, "the word is no longer the last one");
}

#[test]
fn a_shortcut_wins_over_the_word_lists() {
    let mut world = World::new(smart_config());
    world
        .processor
        .set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
    world.type_text("btw ");
    assert_eq!(
        world.field(),
        "by the way ",
        "the macro expanded and smart typing left it alone"
    );
    assert!(
        world.posts().iter().all(|edit| edit.text() != Some("btw")),
        "smart typing posted nothing over the expansion: {:?}",
        world.posts()
    );
}

#[test]
fn the_flip_rebuilds_the_punctuation_it_replaced() {
    let mut world = World::new(smart_config());
    world.type_text("test,");
    assert_eq!(world.field(), "test,");
    assert_eq!(world.flip(), Disposition::Consumed);
    assert_eq!(world.field(), "tét,", "the comma came back with the word");
}

#[test]
fn secure_input_leaves_every_word_as_the_engine_composed_it() {
    let mut world = World::new(smart_config());
    // A password prompt holds the keyboard: the OS drops what this daemon posts
    // and the field hides its text, so smart typing does nothing at all.
    world.processor.note_secure_input(true);
    world.type_text("test ");
    assert_eq!(world.field(), "tét ");
    assert!(
        world.posts().iter().all(|edit| edit.text() != Some("test")),
        "no correction was attempted: {:?}",
        world.posts()
    );

    // It comes back: the sentence starts from nothing, and the next word works.
    world.processor.note_secure_input(false);
    world.type_text("test ");
    assert_eq!(world.field(), "tét test ");
}

#[test]
fn backspaces_into_the_word_before_a_corrected_one_keep_the_text() {
    // `verifier #438` item 1: after a correction, the restore chain brought
    // back the previous word with a count written for a caret the corrected
    // word was standing on, and the next edit deleted text from the word before
    // it (`ticket test` + Backspaces + `st` gave `tickst`).
    for (keys, after, expected) in [
        ("ticket test ", "st ", "ticket test "),
        ("ticket bus ", "bus ", "ticket bbus "),
        ("flaky, was ", "t ", "flaky, wt "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(keys);
        for _ in 0..3 {
            world.key(Key::new(Code::Backspace));
        }
        let kept: String = keys.chars().take(keys.chars().count() - 3).collect();
        assert_eq!(
            world.field(),
            kept,
            "three Backspaces delete exactly three characters of {keys:?}"
        );
        world.type_text(after);
        assert_eq!(
            world.field(),
            expected,
            "typing on after the Backspaces, from {keys:?}"
        );
    }
}

#[test]
fn a_refused_flip_changes_nothing_and_the_next_one_asks_again() {
    let mut world = World::new(smart_config());
    world.type_text("anh test ");
    assert_eq!(world.field(), "anh test ");
    world.refuse_posts();
    assert_eq!(world.flip(), Disposition::Consumed);
    assert_eq!(
        world.field(),
        "anh test ",
        "the refused flip left the word as it was"
    );
    world.allow_posts();
    assert_eq!(world.flip(), Disposition::Consumed);
    assert_eq!(
        world.field(),
        "anh tét ",
        "the next flip asks for the same reading again, not the opposite of one nobody saw"
    );
}

#[test]
fn the_flip_chord_belongs_to_the_app_when_smart_typing_does_nothing_there() {
    // An excluded app is promised every key, the flip chord included.
    let mut apps = AppTable::new();
    apps.set(
        &AppId::new("com.example.terminal"),
        AppEntry {
            language: None,
            encoding: None,
            excluded: true,
        },
    );
    let mut excluded = World::new(smart_config());
    excluded.processor.set_apps(apps);
    excluded
        .processor
        .note_app(&AppId::new("com.example.terminal"));
    assert_eq!(excluded.flip(), Disposition::PassThrough);

    // English mode: smart typing does nothing there either.
    let mut english = World::new(Config {
        language: Language::English,
        ..smart_config()
    });
    assert_eq!(english.flip(), Disposition::PassThrough);
}

#[test]
fn another_app_drops_the_sentence() {
    // `his`/`hí` is decided by the sentence: a Vietnamese run keeps `hí`, and
    // with nothing behind it the English word wins.
    let mut world = World::new(smart_config());
    world.type_text("anh em noi his ");
    assert_eq!(world.field(), "anh em noi hí ");

    let mut world = World::new(smart_config());
    world.type_text("anh em noi ");
    world.processor.note_app(&AppId::new("com.example.other"));
    world.type_text("his ");
    assert_eq!(
        world.field(),
        "anh em noi his ",
        "the sentence before the switch no longer leans"
    );
}

#[test]
fn a_click_or_an_arrow_drops_the_sentence() {
    for (name, act) in [
        (
            "click",
            Box::new(|world: &mut World| world.processor.note_pointer()) as Box<dyn Fn(&mut World)>,
        ),
        (
            "arrow",
            Box::new(|world: &mut World| {
                world.key(Key::new(Code::Left));
            }),
        ),
    ] {
        let mut world = World::new(smart_config());
        world.type_text("anh em noi ");
        act(&mut world);
        world.type_text("bus ");
        assert_eq!(
            world.field(),
            "anh em noi bus ",
            "after a {name} the sentence leans on nothing"
        );
    }
}

#[test]
fn a_language_switch_drops_the_sentence() {
    // The sentence was Vietnamese; the toggle puts the engine in English and
    // the words before the switch say nothing about the next ones.
    let mut world = World::new(smart_config());
    world.type_text("anh em noi ");
    let toggle = Key::new(Code::Char('z')).with_mods(Modifiers {
        alt: true,
        ..Modifiers::NONE
    });
    assert_eq!(world.key(toggle), Disposition::Consumed);
    assert_eq!(
        world.processor.engine().config().language,
        Language::English,
        "the chord switched the mode"
    );
    // Back to Vietnamese: the first word is decided with nothing behind it.
    assert_eq!(world.key(toggle), Disposition::Consumed);
    world.type_text("bus ");
    assert_eq!(world.field(), "anh em noi bus ");
}

#[test]
fn english_mode_does_nothing() {
    let mut world = World::new(Config {
        language: Language::English,
        ..smart_config()
    });
    world.type_text("tieengs ");
    assert_eq!(world.field(), "tieengs ", "English mode passes the keys");
    assert!(
        world.posts().is_empty(),
        "nothing was posted: {:?}",
        world.posts()
    );
}

#[test]
fn a_refused_post_keeps_the_word_and_its_restore() {
    let mut world = World::new(smart_config());
    world.type_text("test");
    // Only the correction the break posts is refused, the way a lost
    // post-event grant refuses it.
    world.refuse_posts();
    world.key(Key::new(Code::Space));
    assert_eq!(
        world.field(),
        "tét ",
        "the refused correction left the composed word"
    );
    // The engine still owns the word, so the Backspace over the separator does
    // what it did before: nothing is lost.
    world.allow_posts();
    world.key(Key::new(Code::Backspace));
    let after = world.field();
    assert!(
        !after.is_empty() && after.starts_with("tét"),
        "the restore stayed inside the word: {after:?}"
    );
}

#[test]
fn the_correction_lands_before_the_separator_and_two_words_in_a_row_are_right() {
    let mut world = World::new(smart_config());
    // Two words with nothing typed between them: each correction is posted
    // before its own separator is let through, so `back` counts the word alone.
    world.type_text("test is ");
    assert_eq!(world.field(), "test is ", "both words, both separators");
    let steps: Vec<String> = world
        .log()
        .into_iter()
        .filter(|step| step == "post:3:test" || step == "post:1:is" || step == "type: ")
        .collect();
    assert_eq!(
        steps,
        [
            "post:3:test".to_owned(),
            "type: ".to_owned(),
            "post:1:is".to_owned(),
            "type: ".to_owned(),
        ],
        "each correction comes before the separator that follows it"
    );
    // What the corrections asked to delete is each word's own characters, and
    // they carry `NormalKey` like the engine's own restore: `GrammarRewrite`
    // would opt an address bar out of the autocomplete workaround.
    let corrections: Vec<(u16, String, Ext)> = world
        .posts()
        .into_iter()
        .filter(|edit| matches!(edit.text(), Some("test") | Some("is")))
        .map(|edit| {
            (
                edit.back(),
                edit.text().unwrap_or("").to_owned(),
                edit.ext(),
            )
        })
        .collect();
    assert_eq!(
        corrections,
        [
            (3, "test".to_owned(), Ext::NormalKey),
            (1, "is".to_owned(), Ext::NormalKey),
        ],
        "back counts the word, never the separator"
    );
}

#[test]
fn a_rewritten_word_is_not_restored_with_the_wrong_count() {
    let mut world = World::new(smart_config());
    world.type_text("test ");
    assert_eq!(world.field(), "test ");
    // The field shows four characters where the engine composed three. The
    // break dropped the saved word, so a Backspace over the separator deletes
    // exactly one character: no restore, no eaten text.
    world.key(Key::new(Code::Backspace));
    assert_eq!(
        world.field(),
        "test",
        "the Backspace is the OS's: one character, nothing restored"
    );
    // Nothing was posted for it, so no restore edit rewrote the word.
    let posts_after: Vec<Edit> = world.posts();
    world.key(Key::new(Code::Backspace));
    assert_eq!(world.field(), "tes");
    assert_eq!(world.posts(), posts_after, "no restore was posted either");
    // Typing on starts a word at the caret: its edits touch the new word only.
    world.type_text("as");
    assert_eq!(world.field(), "tesá", "the mark rewrote one character");
}

#[test]
fn a_return_ends_the_word_and_the_correction_lands_before_it() {
    let mut world = World::new(smart_config());
    world.type_text("test");
    world.key(Key::new(Code::Return));
    assert_eq!(
        world.field(),
        "test\n",
        "the word is corrected and the line break follows it"
    );
}

#[test]
fn with_the_setting_off_the_field_is_the_engine_alone() {
    let off = Config::legacy_defaults(Platform::MacOs);
    // Words smart typing would change, and words it would not.
    for keys in [
        "test ",
        "Cais test ",
        "car ",
        "is ",
        "anh em noi ",
        "tieengs ",
        "khoong ",
        "DDL ",
        "PR ",
        "test\n",
        "nguwowif ",
    ] {
        let mut world = World::new(off.clone());
        world.type_text(keys);
        assert_eq!(
            world.field(),
            engine_alone(&off, keys),
            "off must be the engine's own output for {keys:?}"
        );
    }
}

#[test]
fn the_flip_chord_is_an_ordinary_shortcut_when_the_setting_is_off() {
    let mut on = World::new(smart_config());
    assert_eq!(on.flip(), Disposition::Consumed);

    let mut off = World::new(Config::legacy_defaults(Platform::MacOs));
    assert_eq!(
        off.flip(),
        Disposition::PassThrough,
        "with the setting off the chord belongs to the system, as before"
    );
    assert!(off.field().is_empty());
}

// ---- the five faults the verifier found (#473 item C) ---------------------

/// `World` with a key that is a Backspace for `<` and the character otherwise.
fn typed_key(c: char) -> Key {
    if c == '<' {
        Key::new(Code::Backspace)
    } else {
        char_key(c)
    }
}

/// Type `text`, where `<` is a Backspace and `@` the flip chord.
fn type_with(world: &mut World, text: &str) {
    for c in text.chars() {
        if c == '@' {
            world.flip();
        } else {
            world.key(typed_key(c));
        }
    }
}

#[test]
fn a_charset_other_than_unicode_leaves_the_engine_restore_in_force() {
    // The word lists are Unicode words: outside Unicode every reading they
    // could offer is in the wrong charset, so smart typing does nothing there
    // and the engine's own "Khôi phục từ sai" is what puts the keys back.
    let mut config = smart_config();
    config.encoding = gokeys_core::Encoding::Tcvn3;
    config.restore_if_wrong_spelling = true;
    let off = {
        let mut c = config.clone();
        c.smart_typing = false;
        c
    };
    let mut world = World::new(config);
    assert!(
        world.processor.engine().config().restore_if_wrong_spelling,
        "the engine's own restore must stay in force while smart typing is on"
    );
    world.type_text("tieengs ");
    let mut bare = World::new(off);
    bare.type_text("tieengs ");
    assert_eq!(
        world.field(),
        bare.field(),
        "outside Unicode the field is the engine's own output"
    );
    assert_eq!(
        world.posts(),
        bare.posts(),
        "smart typing posted nothing of its own"
    );
}

#[test]
fn an_opening_bracket_before_the_word_survives_a_correction_and_a_flip() {
    let mut world = World::new(smart_config());
    world.type_text("(test ");
    assert_eq!(
        world.field(),
        "(test ",
        "the word after a bracket is decided like any other"
    );
    world.flip();
    assert_eq!(
        world.field(),
        "(tét ",
        "the flip rewrites the word, not the bracket before it"
    );
    world.flip();
    assert_eq!(world.field(), "(test ");

    // A word the lists read as English, flipped to Vietnamese: the bracket is
    // one character in front of the word and must not be in the span.
    let mut world = World::new(smart_config());
    world.type_text("anh (card ");
    assert_eq!(world.field(), "anh (card ");
    world.flip();
    assert_eq!(world.field(), "anh (cảd ", "the bracket stays");
    world.flip();
    assert_eq!(world.field(), "anh (card ");
}

#[test]
fn a_macro_expansion_is_never_taken_for_a_word() {
    // `btw <<(` leaves the expansion partly deleted; the text on the field is
    // no longer the trigger, so nothing may rewrite it.
    let mut config = smart_config();
    config.use_macro = true;
    let mut world = World::new(config.clone());
    world
        .processor
        .set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
    type_with(&mut world, "btw <<(");
    let mut off = Config {
        smart_typing: false,
        ..config
    };
    off.use_macro = true;
    let mut bare = World::new(off);
    bare.processor
        .set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
    type_with(&mut bare, "btw <<(");
    assert_eq!(
        world.field(),
        bare.field(),
        "the expansion's remains are left alone"
    );
    assert_eq!(world.field(), "by the wa(");
}

#[test]
fn a_refused_correction_then_two_flips_put_the_separator_back() {
    let mut world = World::new(smart_config());
    world.type_text("anh tes");
    world.refuse_posts();
    world.type_text("t ");
    assert_eq!(world.field(), "anh tét ", "the refused post left the word");
    world.allow_posts();
    world.flip();
    assert_eq!(world.field(), "anh test ");
    world.flip();
    assert_eq!(
        world.field(),
        "anh tét ",
        "the space before the word is not eaten by the flip"
    );
}

#[test]
fn a_word_at_the_engine_buffer_is_not_decided() {
    // The engine keeps 32 cells and spills the word's front into a side
    // buffer; its keys and its count then describe only the tail on the field,
    // and a correction built from them loses the letters in front (`tieengs`
    // plus 27 letters came back as `ếng...`). A word that fills the buffer is
    // left to the engine.
    for length in [32, 33, 34] {
        let body: String = "test"
            .chars()
            .chain("bcdghklm".chars().cycle())
            .take(length)
            .collect();
        let keys = format!("anh {body} ");
        let mut world = World::new(smart_config());
        world.type_text(&keys);
        let mut bare = World::new(Config::legacy_defaults(Platform::MacOs));
        bare.type_text(&keys);
        assert_eq!(
            world.field(),
            bare.field(),
            "a {length}-key word is the engine's own output"
        );
    }
}

#[test]
fn vni_reads_its_keys_from_the_first_key() {
    // `Processor::new` builds smart typing too, and the daemon starts through
    // it: a VNI person must get VNI readings before the settings window has
    // ever called `set_config`. In Telex keys `was` is the chat form of `wá`;
    // in VNI the digits write the marks, so `was` is a word as typed.
    let mut config = smart_config();
    config.method = Method::Vni;
    let mut world = World::new(config.clone());
    world.type_text("was ");
    assert_eq!(world.field(), "was ", "a VNI startup leaves `was` alone");

    // The same configuration through the settings path answers the same way.
    let mut world = World::new(Config::legacy_defaults(Platform::MacOs));
    world.processor.set_config(config.clone());
    world.type_text("was ");
    assert_eq!(world.field(), "was ");

    // And VNI still composes: `tie6ng1` is `tiếng`.
    let mut world = World::new(config);
    world.type_text("tie6ng1 ");
    assert_eq!(world.field(), "tiếng ", "the VNI word is composed");
}

#[test]
fn a_word_the_engine_put_a_letter_outside_is_replaced_whole() {
    // `week` types `ưêk` in Telex: the engine's word is `êk`, and the `ư` in
    // front of it is outside. A correction built from `êk` typed `ưweek`; the
    // keys in an empty engine give the whole text, so all of it is replaced.
    let mut world = World::new(smart_config());
    world.type_text("tuaanf nayf week ");
    assert_eq!(world.field(), "tuần này week ");
    world.flip();
    assert_eq!(world.field(), "tuần này ưêk ");
    world.flip();
    assert_eq!(world.field(), "tuần này week ");
}

#[test]
fn a_word_joined_to_a_shortcut_is_not_decided() {
    // The shortcut's text stands in for the trigger and the word starts after
    // it: `ko/` expands to `không/`, and the keys `kocard` describe `ko` plus
    // `card`, not the `cảd` on the field. Deciding it typed them all again.
    let mut config = smart_config();
    config.use_macro = true;
    let macros = MacroTable::from_entries([Macro::new("ko", "không")]);
    let mut world = World::new(config.clone());
    world.processor.set_macros(macros.clone());
    world.type_text("ko/card ");
    let mut bare = World::new(Config {
        smart_typing: false,
        ..config
    });
    bare.processor.set_macros(macros.clone());
    bare.type_text("ko/card ");
    assert_eq!(
        world.field(),
        bare.field(),
        "the expansion and the word are the engine's own"
    );
    assert_eq!(world.field(), "không/cảd ");

    // The same after `]`, where the engine keeps the marked form of the word
    // it composed (`cảd` becomes `ca]d`, so the field reads `mais`).
    let mut world = World::new(config.clone());
    world.processor.set_macros(macros.clone());
    world.type_text("ko]mais,");
    let mut bare = World::new(Config {
        smart_typing: false,
        ..config
    });
    bare.processor.set_macros(macros);
    bare.type_text("ko]mais,");
    assert_eq!(world.field(), bare.field(), "the engine's own text");
    assert_eq!(world.field(), "không]mais,");
}

#[test]
fn a_flip_behind_a_bracket_gives_the_keys_back() {
    // The engine drops a letter here: `anh cux[(` leaves `anh uỡ(`. The flip
    // replaces what is really on the field, and nothing before it.
    let mut world = World::new(smart_config());
    world.type_text("anh cux[(");
    assert_eq!(world.field(), "anh uỡ(");
    world.flip();
    assert_eq!(world.field(), "anh cux[(");
}

#[test]
fn a_double_letter_that_undoes_a_mark_stays_in_an_english_word() {
    // The README's own example. `ss` takes the acute off `pá`, and the engine's
    // legacy record of the keys lost one `s` with it, so `password` was never
    // even considered.
    let mut world = World::new(smart_config());
    world.type_text("Tooi queen password roofi, coffee tomorrow sorry\n");
    assert_eq!(
        world.field(),
        "Tôi quên password rồi, coffee tomorrow sorry\n"
    );

    // Pressing the key twice on purpose still gives the word without it.
    let mut world = World::new(smart_config());
    world.type_text("tesst passs ");
    assert_eq!(world.field(), "test pass ");

    // A letter taken back and typed again.
    let mut world = World::new(smart_config());
    world.type_text("passwor");
    world.key(Key::new(Code::Backspace));
    world.type_text("rd ");
    assert_eq!(world.field(), "password ");
}

/// The English words of the development sentences through the real path: the
/// evaluation in `gokeys-smart` hands the decision its own record of the keys,
/// so it cannot see a key the engine loses on the way.
#[test]
fn the_corpus_english_words_survive_the_real_path() {
    let corpus = include_str!("../../../data/smart/eval/dev.tsv");
    let mut words: Vec<&str> = corpus
        .split("{en:")
        .skip(1)
        .filter_map(|rest| rest.split('}').next())
        .filter(|word| word.chars().all(|c| c.is_ascii_alphabetic()))
        .collect();
    words.sort_unstable();
    words.dedup();
    let wrong: Vec<String> = words
        .iter()
        .filter_map(|word| {
            let mut world = World::new(smart_config());
            world.type_text(word);
            world.type_text(" ");
            let field = world.field();
            (field.trim_end() != *word).then(|| format!("{word} -> {field}"))
        })
        .collect();
    assert!(words.len() > 900, "{} words", words.len());
    // What is left spells a Vietnamese word too (`car` is `cả`), and here no
    // sentence stands around it to decide.
    assert!(
        wrong.len() * 100 <= words.len() * 4,
        "{} of {} words changed: {wrong:?}",
        wrong.len(),
        words.len()
    );
}

#[test]
fn doubling_the_last_key_fixes_an_english_word_read_as_vietnamese() {
    // `car` reads as `cả`, so the person presses `r` again; `carr` is a surname
    // in the word list, and must not win over what they asked for.
    for (keys, wanted) in [
        ("carr", "car"),
        ("herr", "her"),
        ("Herr", "Her"),
        ("hiss", "his"),
        ("barr", "bar"),
        ("maxx", "max"),
        ("sixx", "six"),
        // These words really end in two.
        ("pass", "pass"),
        ("boss", "boss"),
        ("miss", "miss"),
        ("loss", "loss"),
        ("less", "less"),
        ("off", "off"),
        ("mass", "mass"),
        // Three presses: the undo, then the letter itself.
        ("carrr", "carr"),
    ] {
        for sentence in ["", "tooi mua "] {
            let mut world = World::new(smart_config());
            world.type_text(sentence);
            let before = world.field();
            world.type_text(keys);
            world.type_text(" ");
            assert_eq!(world.field(), format!("{before}{wanted} "), "{keys}");
        }
    }
}

#[test]
fn the_reading_people_write_wins_through_the_real_path() {
    for (typed, wanted) in [
        // No Vietnamese syllable carries these spellings.
        ("theem test cho cart ", "thêm test cho cart "),
        ("restart Nginx giups chij ", "restart Nginx giúp chị "),
        // `her` also types the chat form `hẻ`; an English sentence wants `her`.
        ("She keeps her ", "She keeps her "),
        // An everyday Vietnamese word first in the sentence.
        ("Been kia ", "Bên kia "),
        // A rare word of a Vietnamese sentence against a rare English one, and
        // against a far more common one.
        ("mua theem moojt too buns ", "mua thêm một tô bún "),
        ("em chayj laij test ", "em chạy lại test "),
        // A borrowed noun does not make the sentence English; `she` does.
        ("Hotel been kia ", "Hotel bên kia "),
        ("Healer been minhf ", "Healer bên mình "),
        ("Team meeting car buooir ", "Team meeting cả buổi "),
        // The word before tells the two readings apart.
        ("The car ", "The car "),
        ("Her car ", "Her car "),
        ("The cow ", "The cow "),
        // One English word does not make the sentence English.
        ("Server lag car toois ", "Server lag cả tối "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn the_next_word_settles_the_first_one() {
    for (typed, wanted) in [
        ("This sinh ", "Thí sinh "),
        ("Chaos longf ", "Cháo lòng "),
        ("Chef thais ", "Chè thái "),
        ("Rets quas ", "Rét quá "),
        ("Too phowr ", "Tô phở "),
        ("is laf ", "is là "),
        ("Server ddang ", "Server đang "),
        ("Team minhf ", "Team mình "),
        ("Hotel been ", "Hotel bên "),
        ("There are ", "There are "),
        ("There was ", "There was "),
        ("Did you ", "Did you "),
        ("These people ", "These people "),
        ("There could ", "There could "),
        ("There has ", "There has "),
        ("Did I ", "Did I "),
        ("Did the ", "Did the "),
        ("There must ", "There must "),
        // The first word may be right already, and a word Vietnamese also has
        // (`to`) or borrowed says nothing about it.
        ("Did chowi ", "Đi chơi "),
        ("Thees as ", "Thế á "),
        ("Car to ", "Cả to "),
        ("Box nayf ", "Box này "),
        ("Thees ok ", "Thế ok "),
        ("Thees okay ", "Thế okay "),
        ("Ddi show ", "Đi show "),
        ("Ddi be ", "Đi be "),
        ("Thees deadline ", "Thế deadline "),
        ("Ddi shopping ", "Đi shopping "),
        ("Car team ", "Cả team "),
        ("Ddi party ", "Đi party "),
        ("Car game ", "Cả game "),
        ("Thees meeting ", "Thế meeting "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn names_files_and_chat_words_keep_their_spelling() {
    for (typed, wanted) in [
        // A name or a borrowed word goes on after a hyphen.
        ("phim Scooby-Doo ", "phim Scooby-Doo "),
        ("bawts Wi-Fi ", "bắt Wi-Fi "),
        ("Haf Nooij-Huees ", "Hà Nội-Huế "),
        ("email-cuar ", "email-của "),
        ("mej-cons ", "mẹ-cón "),
        // The name of a file is known by what follows its dot.
        ("guwir car.jpg nha ", "gửi car.jpg nha "),
        ("max.com ", "max.com "),
        ("taats car. ddi ", "tất cả. đi "),
        ("taats car.ddi ", "tất cả.đi "),
        // `wá` is `quá` after a Vietnamese word, and never after an English one.
        ("meejt was ddi ", "mệt wá đi "),
        ("vui was ", "vui wá "),
        ("He was tired ", "He was tired "),
        ("Lan was here ", "Lan was here "),
        ("sus quas ", "sus quá "),
        // The word after says what the one before was.
        ("khoong hieeur how to do ", "không hiểu how to do "),
        ("khoong hieeur how ", "không hiểu how "),
        ("khoong bieets how, ", "không biết how, "),
        ("baf how khoo ", "bà hơ khô "),
        ("mej how tay cho bes ", "mẹ hơ tay cho bé "),
        ("caay sus ", "cây sú "),
        ("ruwngf sus ", "rừng sú "),
        ("cuwowif his his khi ", "cười hí hí khi "),
        ("Monica did it ", "Monica did it "),
        ("Lan ddi chowi ", "Lan đi chơi "),
        ("These drugs ", "These drugs "),
        ("These books ", "These books "),
        ("Thees sales ", "Thế sales "),
        ("[fix] ", "[fix] "),
        ("a[i] ", "a[i] "),
        ("[si ", "ới "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn a_pair_of_brackets_is_a_pair_of_brackets() {
    for (typed, wanted) in [
        ("- [ ] mua suwax ", "- [ ] mua sữa "),
        ("- [x] task ", "- [x] task "),
        ("a = []", "a = []"),
        ("{}", "{}"),
        ("{ } ", "{ } "),
        ("[] nhaf ", "[] nhà "),
        ("[ Dog ] ", "[ Dog ] "),
        ("[ test ], ", "[ test ], "),
        ("{ name } ", "{ name } "),
        ("[1, 2]", "[1, 2]"),
        ("[a, b] ", "[a, b] "),
        ("[one, test] ", "[one, test] "),
        ("[\"a\"]", "[\"a\"]"),
        ("[ \"a\" ] ", "[ \"a\" ] "),
        ("[tin nongs] ", "[tin nóng] "),
        ("[ ] [ ] ", "[ ] [ ] "),
        // `[` and `]` are also how `ơ` and `ư` are typed.
        ("[ thees ] ", "ơ thế ư "),
        ("[ vaayj ]? ", "ơ vậy ư? "),
        ("[ kiaf ][ts rooif ", "ơ kìa ướt rồi "),
        ("[ ][ts ", "ơ ướt "),
        ("t][ng ng][if b][ri ", "tương người bưởi "),
        ("[a, th] ", "[a, thư "),
        ("] ", "ư "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn brackets_are_left_alone_when_the_caret_moved() {
    let mut world = World::new(smart_config());
    world.type_text("[ ");
    world.key(Key::new(Code::Left));
    world.type_text("] ");
    assert_eq!(world.field(), "ơ ư ");

    // Deleted and typed again, the pair is what the field shows.
    let mut world = World::new(smart_config());
    world.type_text("[ ab");
    for _ in 0..4 {
        world.key(Key::new(Code::Backspace));
    }
    world.type_text("] ");
    assert_eq!(world.field(), "ư ");
}

/// The flip key undoes the change of a file's name like any other.
#[test]
fn a_changed_file_name_can_be_flipped_back() {
    let mut world = World::new(smart_config());
    world.type_text("gui car.jpg ");
    assert_eq!(world.field(), "gui car.jpg ");
    world.flip();
    assert_eq!(world.field(), "gui cả.jpg ");
    world.flip();
    assert_eq!(world.field(), "gui car.jpg ");
}

#[test]
fn an_everyday_english_word_switches_the_sentence() {
    for (typed, wanted) in [
        (
            "vaanx conf raats nhieeuf problems with how it being handles ",
            "vẫn còn rất nhiều problems with how it being handles ",
        ),
        ("anh chuwa bieets about how ", "anh chưa biết about how "),
        // After a Vietnamese word the Vietnamese twins stand.
        ("baf how khoo ", "bà hơ khô "),
        ("con ngwaj his vang ", "con ngựa hí vang "),
        ("bes must tay ", "bé mút tay "),
        ("tieengs is owis ", "tiếng í ới "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn chat_words_survive_in_a_vietnamese_sentence() {
    for (typed, wanted) in [
        // `pải`, `bía` and `ữa` are syllables nobody writes.
        ("ddeer em pair vowis banj ", "để em pair với bạn "),
        ("cais bias nayf ", "cái bias này "),
        ("mua wax tocs ", "mua wax tóc "),
        // `nè` and `bút` this way take one tone back and type another.
        ("phaanf nerf nayf ", "phần nerf này "),
        ("combo burst manhj ", "combo burst mạnh "),
        ("nos seen rooif ", "nó seen rồi "),
        ("mua gems ddi ", "mua gems đi "),
        // Their Vietnamese twins, where they are at home.
        ("con oocs seen ", "con ốc sên "),
        ("sao em nef ", "sao em nè "),
        ("caay buts nayf ", "cây bút này "),
        ("mua cars nayf ", "mua cá này "),
        ("nooif chaos nayf ", "nồi cháo này "),
        ("thay tax cho bes ", "thay tã cho bé "),
        ("con reer nhaf nayf ", "con rể nhà này "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn a_capital_inside_a_sentence_marks_a_name() {
    for (typed, wanted) in [
        ("anh Max ddeens ", "anh Max đến "),
        ("mua iPhone 15 Pro Max nha ", "mua iPhone 15 Pro Max nha "),
        ("caauj Queen aj ", "cậu Queen ạ "),
        ("bay sang Los Angeles ", "bay sang Los Angeles "),
        ("dungf Visa nha ", "dùng Visa nha "),
        ("ddi thooi, Max ", "đi thôi, Max "),
        // Vietnamese names keep their marks, whichever way they are typed.
        ("anh Lana ddeens ", "anh Lân đến "),
        ("chij Hana ddeens ", "chị Hân đến "),
        ("anh Lee ddeens ", "anh Lê đến "),
        ("bawcs Kinh Bawcs ", "bắc Kinh Bắc "),
        // A title, the start of a sentence and a word without a capital.
        ("Trung Taam Max Soos ", "Trung Tâm Mã Số "),
        ("Max soos ", "Mã số "),
        ("xong. Max soos ", "xong. Mã số "),
        ("nhaapj: Max soos ", "nhập: Mã số "),
        ("nhaapj \"Max soos ", "nhập \"Mã số "),
        ("nhaapj max soos ", "nhập mã số "),
        ("NHAAPJ MAX SOOS ", "NHẬP MÃ SỐ "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn a_borrowed_word_and_its_vietnamese_twin_each_keep_their_sentence() {
    for (typed, wanted) in [
        ("Con hero nayf ", "Con hero này "),
        ("Quans bar ddos ", "Quán bar đó "),
        ("Cais box nayf ", "Cái box này "),
        ("baams reset nha ", "bấm reset nha "),
        ("Ai host buooir nayf ", "Ai host buổi này "),
        // The same keys, in the sentences of the Vietnamese word.
        ("Hoom qua bar giaanj ", "Hôm qua bả giận "),
        ("Con reset bof ", "Con rết bò "),
        ("Mua hai lits suwax ", "Mua hai lít sữa "),
        ("Quets nhaf xong ", "Quét nhà xong "),
        ("Cho con bus ", "Cho con bú "),
        ("Be bes ddang bus ", "Be bé đang bú "),
        ("Xe bus ", "Xe bus "),
        ("Mic nayf ref quas ", "Mic này rè quá "),
        ("Ddeens quans buns ", "Đến quán bún "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn text_the_corpus_never_had() {
    for (typed, wanted) in [
        // An apostrophe goes on with an English word, at any place in a sentence.
        ("There's a car ", "There's a car "),
        ("Honey, there's ", "Honey, there's "),
        ("Jack's been talking ", "Jack's been talking "),
        // It may also close a quotation, and the sentence still speaks for that.
        ("Tuwf naof laf 'car' ", "Từ nào là 'cả' "),
        // `ll` and `nn` take no mark off.
        ("fuelling ", "fuelling "),
        ("Altmann ", "Altmann "),
        ("tesst ", "test "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn an_english_word_in_brackets_keeps_its_letters() {
    for (typed, wanted) in [
        ("[Garfield] ", "[Garfield] "),
        ("[Frank] ", "[Frank] "),
        ("[test] ", "[test] "),
        ("[run] ", "[run] "),
        ("[error]: ", "[error]: "),
        ("[x] ", "[x] "),
        ("{first} ", "{first} "),
        ("[link](test) ", "[link](test) "),
        ("xem [test], ", "xem [test], "),
        ("[test case] ", "[test case] "),
        ("a[12] ", "a[12] "),
        ("a[0] ", "a[0] "),
        ("[1] ", "[1] "),
        // Vietnamese between brackets, and the words `[` is the `ơ` of.
        ("[tooi] ", "[tôi] "),
        ("[nhaf] ", "[nhà] "),
        ("![anhr](test.png) ", "![ảnh](test.png) "),
        ("![nhaf](test.png) ", "![nhà](test.png) "),
        ("([test]) ", "([test]) "),
        ("{Owr ddaau} ", "{Ở đâu} "),
        ("[owr nhaf, owr ddaau] ", "[ở nhà, ở đâu] "),
        ("[nhaf cuar]", "[nhà của]"),
        ("[nhaf gi]x ", "[nhà giữ "),
        ("[awn] ", "[ăn] "),
        ("[oong baf] ", "[ông bà] "),
        ("[em] ", "[em] "),
        ("[uw] ", "[ư] "),
        ("[owr ddaau] ", "[ở đâu] "),
        ("[is ", "ới "),
        ("[n ", "ơn "),
        ("[si ", "ới "),
        ("[ ", "ơ "),
        ("c[m ", "cơm "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed}");
    }
}

#[test]
fn the_first_word_is_left_alone_when_more_than_a_space_follows_it() {
    // Whatever parts the two words, the text before the caret is not what a
    // two-word replacement would count.
    for (typed, wanted) in [
        ("There  are ", "Thể  are "),
        ("There, are ", "Thể, are "),
        ("There (are ", "Thể (are "),
    ] {
        let mut world = World::new(smart_config());
        world.type_text(typed);
        assert_eq!(world.field(), wanted, "{typed:?}");
    }

    // A Backspace anywhere between the two breaks.
    let mut world = World::new(smart_config());
    world.type_text("There arx");
    world.key(Key::new(Code::Backspace));
    world.type_text("re ");
    assert!(world.field().starts_with("Thể "), "{}", world.field());

    // A new line, and a caret that moved.
    let mut world = World::new(smart_config());
    world.type_text("There");
    world.key(Key::new(Code::Return));
    world.type_text("are ");
    assert_eq!(world.field(), "Thể\nare ");
    let mut world = World::new(smart_config());
    world.type_text("There ");
    world.key(Key::new(Code::Left));
    world.type_text("are ");
    assert_eq!(world.field(), "Thể are ");

    // Home, End and the forward Delete reach the processor as unknown keys.
    let mut world = World::new(smart_config());
    world.type_text("There ");
    world.key(Key::new(Code::Unknown(0x77)));
    world.type_text("are ");
    assert_eq!(world.field(), "Thể are ");

    // The flip key said what the word is.
    let mut world = World::new(smart_config());
    world.type_text("There ");
    world.key(flip_key());
    world.key(flip_key());
    world.type_text("are ");
    assert_eq!(world.field(), "Thể are ");
}

#[test]
fn a_macro_between_the_two_words_keeps_the_first_one() {
    let mut config = smart_config();
    config.use_macro = true;
    let mut world = World::new(config);
    world
        .processor
        .set_macros(MacroTable::from_entries([Macro::new("btw", "by the way")]));
    world.type_text("There btw are ");
    assert_eq!(world.field(), "Thể by the way are ");
}

#[test]
fn a_refused_two_word_correction_leaves_both_words() {
    let mut world = World::new(smart_config());
    world.type_text("There are");
    world.refuse_posts();
    world.type_text(" ");
    world.allow_posts();
    // Nothing was posted, so both are what the engine composed.
    assert_eq!(world.field(), "Thể ảe ");
}

#[test]
fn backspacing_into_a_two_word_correction_edits_what_the_field_shows() {
    let mut world = World::new(smart_config());
    world.type_text("There are ");
    for _ in 0..5 {
        world.key(Key::new(Code::Backspace));
    }
    assert_eq!(world.field(), "There");
    // `s` would mark a word taken back from history; this one is plain text.
    world.type_text("s ");
    assert_eq!(world.field(), "Theres ");
}

/// The marks and spaces of `text`, with `w` for every word.
fn skeleton(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if !c.is_alphabetic() {
            out.push(c);
        } else if !out.ends_with('w') {
            out.push('w');
        }
    }
    out
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphabetic())
        .filter(|word| !word.is_empty())
}

/// Brackets are put back, and never anything else around them.
#[test]
fn random_brackets_never_damage_the_text() {
    const PIECES: [&str; 25] = [
        "[", "{", "[ ", "{ ", "] ", "} ", "], ", " ] ", "]\"", "test ", "car, ", "nhaf ", "a",
        "b ", "1 ", "2", "\"a\"", ": ", " ", "Dog ", "!", "(", "#", "nhaf", "owr ",
    ];
    // What a key may show: a bracket is its vowel too, and a word has no tones here.
    let plain = |text: &str| -> String {
        let text: String = text
            .chars()
            .map(|c| match c {
                'ơ' | '[' => '[',
                'Ơ' | '{' => '{',
                'ư' | ']' => ']',
                'Ư' | '}' => '}',
                c if c.is_alphabetic() => 'w',
                c => c,
            })
            .collect();
        let mut out = String::new();
        for c in text.chars().filter(|c| *c != 'w') {
            out.push(c);
        }
        out
    };
    let mut seed = 0xD1B5_4A32_D192_ED03_u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % n as u64).expect("small")
    };
    for round in 0..1_000 {
        let mut world = World::new(smart_config());
        let (mut typed, mut script) = (String::new(), String::new());
        for _ in 0..=below(9) {
            // Two opening brackets in a row are one: the second undoes the vowel.
            let piece = loop {
                let piece = PIECES[below(PIECES.len())];
                let after_open = typed.ends_with(['[', '{', ']', '}']);
                let in_word = typed.ends_with(char::is_alphanumeric);
                let opens = piece.starts_with(['[', '{']);
                if !(opens && (after_open || in_word)) {
                    break piece;
                }
            };
            if below(15) == 0 {
                world.refuse_posts();
                script.push('!');
            }
            world.type_text(piece);
            world.allow_posts();
            typed += piece;
            script += piece;
            let field = world.field();
            assert_eq!(
                plain(&field),
                plain(&typed),
                "{round}: {script:?} -> {field:?}"
            );
            if below(6) == 0 {
                let before = world.field();
                world.key(Key::new(Code::Backspace));
                script.push('<');
                typed = world.field();
                assert_eq!(
                    typed.chars().count(),
                    before.chars().count() - 1,
                    "{round}: {script:?}: {before:?} -> {typed:?}"
                );
                break;
            }
        }
    }
}

/// Whatever is typed, corrected and flipped, only words change: each stays one of its
/// own readings, and no space or mark around them is lost, added or moved.
#[test]
fn random_typing_never_damages_the_text_around_a_word() {
    const WORDS: [&str; 40] = [
        "chef", "thais", "chaos", "longf", "These", "people", "Did", "you", "there", "could",
        "car", "test", "cais", "nayf", "tesst", "passs", "Max", "anh", "queen", "quaan", "ddc",
        "zaajy", "DDOS", "ddang", "pair", "nerf", "i", "I", "a", "as", "is", "been", "hero",
        "rooif", "Trung", "taam", "the", "thees", "x", "ddi",
    ];
    // The second word of each settles the first one.
    const PAIRS: [[&str; 2]; 5] = [
        ["chef", "thais"],
        ["chaos", "longf"],
        ["These", "people"],
        ["Did", "you"],
        ["there", "could"],
    ];
    const MARKS: [&str; 26] = [
        " ", " ", " ", " ", " ", " ", " ", " ", " ", " ", " ", " ", " ", " ", " ", ", ", ". ",
        "! ", ": ", " \"", "\" ", " (", ") ", "-", "  ", " 3 ",
    ];
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        usize::try_from(seed % n as u64).expect("small")
    };
    let mut corrected_twice = 0;
    for round in 0..800 {
        // A flip is remembered, so every round starts with nothing learned.
        let mut world = World::new(Config {
            learn_typing: round % 2 == 1,
            ..smart_config()
        });
        let (mut typed, mut script, mut edited) = (String::new(), String::new(), false);
        let opening = PAIRS.get(below(2 * PAIRS.len()));
        for at in 0..=1 + below(5) {
            let word = match opening.and_then(|pair| pair.get(at)) {
                Some(word) => word,
                None => WORDS[below(WORDS.len())],
            };
            let mark = MARKS[below(MARKS.len())];
            if below(12) == 0 {
                world.refuse_posts();
            }
            world.type_text(word);
            world.type_text(mark);
            world.allow_posts();
            typed += word;
            typed += mark;
            script = script + word + mark;
            for _ in 0..below(8).saturating_sub(3) {
                world.flip();
                script.push('@');
            }
            let field = world.field();
            assert_eq!(
                skeleton(&field),
                skeleton(&typed),
                "{round}: {script:?} -> {field:?}"
            );
            // A word is one of its readings, and none has more letters than keys.
            // (A word taken up again after a Backspace may go back to its keys.)
            for (shown, keys) in words(&field).zip(words(&typed)).filter(|_| !edited) {
                assert!(
                    shown.chars().count() <= keys.chars().count(),
                    "{round}: {script:?} -> {field:?}"
                );
            }
            // Backspace is the person's key: it takes one character, whatever was
            // corrected or flipped behind it, and the typing goes on from there.
            for _ in 0..below(9).saturating_sub(4) {
                edited = true;
                let before = world.field();
                world.key(Key::new(Code::Backspace));
                script.push('<');
                typed = world.field();
                assert_eq!(
                    typed.chars().count(),
                    before.chars().count().saturating_sub(1),
                    "{round}: {script:?}: {before:?} -> {typed:?}"
                );
            }
        }
        let both = |edit: &Edit| {
            edit.text()
                .is_some_and(|text| text.trim_end().contains(' '))
        };
        corrected_twice += world.posts().iter().filter(|edit| both(edit)).count();
    }
    assert!(
        corrected_twice > 10,
        "the two-word edits were hardly tried: {corrected_twice}"
    );
}
