//! The bulk converter: the legacy "Công cụ chuyển mã" (`ConvertTool.cpp`).
//!
//! [`convert`] re-encodes text between any two of the five charsets and applies
//! the case and remove-mark transforms of `docs/05-feature-parity.md` §4. It is
//! a pure string function: the clipboard, the missing-input dialog and the
//! "done" alert are host concerns, which is why only their settings live here.
//!
//! # Differences from the legacy tool
//!
//! Four behaviours of `ConvertTool.cpp` are defects, and are fixed here rather
//! than copied (each is observable, so the tests pin the fixed result):
//!
//! * The legacy UI had four exclusive case radios, and when none was set — the
//!   state a fresh install was in — its code lower-cased every character. That
//!   state is [`CaseChange::None`], and it leaves the input's own case alone,
//!   so "no case transform" means what it says.
//! * "To upper" never reached the upper column: a character the source table
//!   already spelled in upper case (any `À`, `Đ`…) was flipped *down*, because
//!   the legacy condition tested the source column and then took the opposite
//!   one. [`CaseChange::Upper`] upper-cases every character.
//! * Removing a mark ignored `To upper`/`To lower` and the two capitalisation
//!   modes, so a stripped word could come out lower case inside a sentence it
//!   had capitalised. Remove-mark now follows the case choice for every mode.
//! * The legacy loop had a pair-reading branch and a single-character fallback,
//!   and only the pair branch encoded the result for the target charset; the
//!   fallback pushed the table value as one character. Every character that took
//!   it — the last character of a text, and every single-byte VNI Windows /
//!   CP1258 glyph — came out as one raw 16-bit code instead of the target
//!   charset's units. Every character is encoded the same way here.
//!
//! The sentence and word breaks of [`CaseChange::FirstLetter`] and
//! [`CaseChange::EachWord`] are otherwise the legacy ones.
//!
//! # Two-byte source handling
//!
//! The legacy table for VNI Windows and CP1258 addresses one glyph with two
//! bytes, and Unicode compound (dấu rời) writes a base letter followed by a
//! combining mark. Reading them is the reverse of [`Encoding::typed`], which is
//! the single place the split between a packed code and the characters on screen
//! lives; the reader reads the pair, and falls back to the single character when
//! the pair is not in the table.

use serde::{Deserialize, Serialize};

use crate::encoding::{Encoding, COMPOUND_MARKS};
use crate::tables::CODE_TABLE;

/// Which case transform a conversion applies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseChange {
    /// Leave the input's case as it is.
    #[default]
    None,
    /// Upper-case every character.
    Upper,
    /// Lower-case every character.
    Lower,
    /// Upper-case the first letter of every sentence: after a newline, and after
    /// `.`, `?` or `!` followed by a space.
    FirstLetter,
    /// Upper-case the first letter of every word: after any space.
    EachWord,
}

/// The settings of one conversion (`docs/05-feature-parity.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct ConvertOptions {
    /// Charset the input text is in.
    pub from: Encoding,
    /// Charset to write.
    pub to: Encoding,
    /// Case transform, applied after the charset change.
    pub case: CaseChange,
    /// Strip every tone and diacritic, leaving the base letters.
    pub remove_marks: bool,
    /// Show the "conversion finished" alert. Host setting: [`convert`] only
    /// carries it so the settings document stays in one struct.
    pub alert_when_done: bool,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            from: Encoding::Unicode,
            to: Encoding::Unicode,
            case: CaseChange::None,
            remove_marks: false,
            alert_when_done: true,
        }
    }
}

/// Convert `text` from `options.from` to `options.to`.
pub fn convert(text: &str, options: &ConvertOptions) -> String {
    let from = options.from.legacy_id() as usize;
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // The legacy `shouldUpperCase` / `hasBreak`: whether the next letter starts a
    // sentence, and whether a sentence-ending mark was just typed.
    let mut should_upper = matches!(options.case, CaseChange::FirstLetter | CaseChange::EachWord);
    let mut has_break = false;

    while let Some(c) = chars.next() {
        let base = low16(c);
        // A pair is only read when a second character is left, exactly like the
        // legacy loop's `i < data.size() - 1` guard.
        let mut paired = false;
        let mut t = base;
        if let Some(&next) = chars.peek() {
            match options.from {
                // VNI Windows and CP1258: low byte, then high byte.
                Encoding::VniWindows | Encoding::Cp1258 => {
                    t = base | (low16(next) << 8);
                    paired = true;
                }
                // Unicode compound: base letter, then a combining mark.
                Encoding::UnicodeCompound => {
                    if let Some(index) = compound_mark_index(next) {
                        t = base | index;
                        paired = true;
                    }
                }
                Encoding::Unicode | Encoding::Tcvn3 => {}
            }
        }

        if let Some((key, column)) = find_key_code(t, from) {
            if paired {
                chars.next();
            }
            let upper = is_upper(options.case, should_upper, column);
            push_converted(&mut out, options, key, column, upper);
            should_upper = false;
            has_break = false;
            continue;
        }

        // The pair was not in the table: retry the single character, as the
        // legacy loop did after its pair lookup failed.
        if let Some((key, column)) = find_key_code(base, from) {
            let upper = is_upper(options.case, should_upper, column);
            push_converted(&mut out, options, key, column, upper);
            should_upper = false;
            has_break = false;
            continue;
        }

        // Not a character of the source charset: pass it through, recased.
        match options.case {
            CaseChange::None => out.push(c),
            CaseChange::Upper => push_upper(&mut out, c),
            CaseChange::Lower => out.extend(c.to_lowercase()),
            CaseChange::FirstLetter | CaseChange::EachWord => {
                if should_upper {
                    push_upper(&mut out, c);
                } else {
                    out.extend(c.to_lowercase());
                }
            }
        }

        // The sentence/word state machine, verbatim from `ConvertTool.cpp`: a
        // newline starts a sentence; a space after a `.`/`?`/`!` starts one for
        // `FirstLetter`; any other space starts a word for `EachWord`.
        let starts_sentence =
            matches!(options.case, CaseChange::FirstLetter | CaseChange::EachWord);
        if base == u16::from(b'\n') || (has_break && base == u16::from(b' ')) {
            if starts_sentence {
                should_upper = true;
            }
        } else if base == u16::from(b' ') && options.case == CaseChange::EachWord {
            should_upper = true;
        } else if matches!(base, 0x2E | 0x3F | 0x21) {
            has_break = true;
        } else {
            should_upper = false;
            has_break = false;
        }
    }

    out
}

/// The low 16 bits of a character, the width the legacy tables use.
fn low16(c: char) -> u16 {
    (u32::from(c) & 0xFFFF) as u16
}

/// The packed mark bit for `c` (`getUnicodeCompoundMarkIndex`), or `None`.
fn compound_mark_index(c: char) -> Option<u16> {
    COMPOUND_MARKS
        .iter()
        .position(|mark| *mark == u32::from(c) & 0xFFFF)
        .map(|i| ((i + 1) << 13) as u16)
}

/// The code-table key and column a charset uses for `unit` (`findKeyCode`).
///
/// The columns of a row are `(upper, lower)` case pairs. TCVN3 (ABC) has no
/// separate upper-case glyph for a toned vowel, so both columns of such a pair
/// hold the same byte; that byte cannot say which case it was, and the port
/// reads it as the lower case the legacy tool wrote. Reading it as upper is how
/// a TCVN3 conversion used to come back capitalised (`tiẾng viỆt`).
fn find_key_code(unit: u16, encoding: usize) -> Option<(u32, usize)> {
    for (key, row) in CODE_TABLE[encoding] {
        let mut even = None;
        let mut odd = None;
        for (column, u) in row.iter().enumerate() {
            if *u == unit {
                if column % 2 == 0 {
                    even = even.or(Some(column));
                } else {
                    odd = odd.or(Some(column));
                }
            }
        }
        if let Some(column) = odd.or(even) {
            return Some((*key, column));
        }
    }
    None
}

/// Whether a code-table character comes out upper case.
///
/// Columns are `(UPPER, lower)` pairs, the legacy layout.
fn is_upper(case: CaseChange, should_upper: bool, column: usize) -> bool {
    match case {
        CaseChange::Upper => true,
        CaseChange::Lower => false,
        CaseChange::FirstLetter | CaseChange::EachWord => should_upper,
        CaseChange::None => column % 2 == 0,
    }
}

/// Push one charset character of `key` in the column's case.
fn push_converted(
    out: &mut String,
    options: &ConvertOptions,
    key: u32,
    column: usize,
    upper: bool,
) {
    let to = options.to.legacy_id() as usize;
    let table_unit = if options.remove_marks {
        // `keyCodeToCharacter((Uint8)j)`: the bare letter. The port's key codes
        // are the characters themselves.
        let base = char::from((key & 0xFF) as u8);
        if upper {
            base.to_ascii_uppercase() as u16
        } else {
            base.to_ascii_lowercase() as u16
        }
    } else {
        let upper_column = if column % 2 == 0 { column } else { column - 1 };
        let wanted = if upper {
            upper_column
        } else {
            upper_column + 1
        };
        let row = CODE_TABLE[to].iter().find(|(k, _)| *k == key);
        match row.and_then(|(_, row)| row.get(wanted)) {
            Some(unit) => *unit,
            None => return,
        }
    };

    // The split into the characters a field shows lives once, on `Encoding`.
    let typed = options.to.typed(u32::from(table_unit));
    out.push(typed.0);
    out.extend(typed.1);
}

/// Push one character of the source text upper case.
fn push_upper(out: &mut String, c: char) {
    out.extend(c.to_uppercase());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line of Vietnamese with every accented vowel, both cases.
    const SAMPLE: &str = "Tôi là người Việt Nam. Đây là tiếng Việt: ă â đ ê ô ơ ư.";
    const SAMPLE_UPPER: &str = "Á À Ả Ã Ạ Ấ Ầ Ẩ Ẫ Ậ Ắ Ằ Ẳ Ẵ Ặ É È Ẻ Ẽ Ẹ Í Ì Ỉ Ĩ Ị Ó Ò Ỏ Õ Ọ Ố Ồ Ổ Ỗ Ộ Ớ Ờ Ở Ỡ Ợ Ú Ù Ủ Ũ Ụ Ứ Ừ Ử Ữ Ự Ý Ỳ Ỷ Ỹ Ỵ";

    fn options(from: Encoding, to: Encoding) -> ConvertOptions {
        ConvertOptions {
            from,
            to,
            ..ConvertOptions::default()
        }
    }

    /// Convert `text`, assumed to be in `from`, into `to`.
    fn via(text: &str, from: Encoding, to: Encoding) -> String {
        convert(text, &options(from, to))
    }

    #[test]
    fn convert_between_every_charset_pair() {
        // Text in each charset, produced from the same Unicode source.
        for &from in &Encoding::ALL {
            let source = via(SAMPLE, Encoding::Unicode, from);
            assert!(
                !source.is_empty(),
                "{} source must render something",
                from.label()
            );
            for &to in &Encoding::ALL {
                let converted = convert(
                    &source,
                    &ConvertOptions {
                        from,
                        to,
                        ..ConvertOptions::default()
                    },
                );
                assert!(
                    !converted.is_empty(),
                    "{} -> {} must produce text",
                    from.label(),
                    to.label()
                );
                // The output is valid text in the destination charset: reading
                // it as that charset and writing it back changes nothing.
                assert_eq!(
                    via(&converted, to, to),
                    converted,
                    "{} -> {} is not stable in {}",
                    from.label(),
                    to.label(),
                    to.label()
                );
                // The charsets that keep case restore the exact Unicode text.
                // TCVN3 (ABC) cannot: its accented vowels have a single byte for
                // both cases, so it reads back upper case.
                let back = via(&converted, to, Encoding::Unicode);
                if from == Encoding::Tcvn3 || to == Encoding::Tcvn3 {
                    assert_eq!(
                        back.to_lowercase(),
                        SAMPLE.to_lowercase(),
                        "{} -> {} -> unicode (case-insensitive)",
                        from.label(),
                        to.label()
                    );
                } else {
                    assert_eq!(
                        back,
                        SAMPLE,
                        "{} -> {} -> unicode",
                        from.label(),
                        to.label()
                    );
                }
            }
        }
    }

    #[test]
    fn every_pair_preserves_the_upper_case_sample() {
        for &from in &Encoding::ALL {
            let source = via(SAMPLE_UPPER, Encoding::Unicode, from);
            for &to in &Encoding::ALL {
                let converted = convert(&source, &options(from, to));
                let back = via(&converted, to, Encoding::Unicode);
                if from == Encoding::Tcvn3 || to == Encoding::Tcvn3 {
                    // TCVN3 (ABC) spells a toned vowel with one byte for both
                    // cases, so its case is gone; the legacy tool reads that
                    // byte as lower case.
                    assert_eq!(
                        back,
                        SAMPLE_UPPER.to_lowercase(),
                        "{} -> {}",
                        from.label(),
                        to.label()
                    );
                } else {
                    assert_eq!(back, SAMPLE_UPPER, "{} -> {}", from.label(), to.label());
                }
            }
        }
    }

    #[test]
    fn case_transforms_follow_the_legacy_rules() {
        let text = "xin chào. cách mạng! ừ";
        let first = convert(
            text,
            &ConvertOptions {
                case: CaseChange::FirstLetter,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(first, "Xin chào. Cách mạng! Ừ");
        let each = convert(
            text,
            &ConvertOptions {
                case: CaseChange::EachWord,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(each, "Xin Chào. Cách Mạng! Ừ");
        let lower = convert(
            "XIN CHÀO MiXeD",
            &ConvertOptions {
                case: CaseChange::Lower,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(lower, "xin chào mixed");
        let upper = convert(
            "Xin chào",
            &ConvertOptions {
                case: CaseChange::Upper,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(upper, "XIN CHÀO");
        let none = convert("Xin Chào", &ConvertOptions::default());
        assert_eq!(none, "Xin Chào");
    }

    #[test]
    fn upper_case_reaches_the_upper_columns() {
        // The legacy "to upper" flipped an already-upper character down; the
        // option says every character, the last one included.
        let options = ConvertOptions {
            case: CaseChange::Upper,
            ..ConvertOptions::default()
        };
        assert_eq!(convert("À Đường", &options), "À ĐƯỜNG");
        assert_eq!(
            convert("ữ", &options),
            "Ữ",
            "the last character is transformed like any other"
        );
        assert_eq!(
            via("ữ", Encoding::Unicode, Encoding::VniWindows)
                .chars()
                .count(),
            2,
            "a two-unit character is spelled out even at the end of the text"
        );
    }

    #[test]
    fn case_transforms_apply_inside_a_charset_change() {
        // TCVN3 (ABC) writes a toned vowel with one byte for both cases, so a
        // case transform survives only on the characters the charset can tell
        // apart. This is the legacy behaviour (`ConvertTool.cpp` looks the byte
        // up and takes the lower column), and reading it back as upper case is
        // what used to turn "tiếng việt" into "tiẾng viỆt".
        let options = ConvertOptions {
            from: Encoding::Unicode,
            to: Encoding::Tcvn3,
            case: CaseChange::Upper,
            ..ConvertOptions::default()
        };
        let converted = convert("xin chao", &options);
        assert_eq!(converted.to_uppercase(), "XIN CHAO");
        assert_eq!(
            convert(
                &converted,
                &ConvertOptions {
                    from: Encoding::Tcvn3,
                    ..ConvertOptions::default()
                }
            ),
            "XIN CHAO"
        );

        // The default case option leaves the input alone all the way through
        // TCVN3: what comes back is the original lower-case text, not a
        // capitalised marked vowel.
        let plain = convert(
            "tiếng việt",
            &ConvertOptions {
                from: Encoding::Unicode,
                to: Encoding::Tcvn3,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(
            convert(
                &plain,
                &ConvertOptions {
                    from: Encoding::Tcvn3,
                    ..ConvertOptions::default()
                }
            ),
            "tiếng việt"
        );
    }

    #[test]
    fn removing_marks_keeps_the_chosen_case() {
        for (case, expected) in [
            (
                CaseChange::None,
                "Toi la nguoi Viet Nam. Day la tieng Viet: a a d e o o u.",
            ),
            (
                CaseChange::Lower,
                "toi la nguoi viet nam. day la tieng viet: a a d e o o u.",
            ),
            (
                CaseChange::Upper,
                "TOI LA NGUOI VIET NAM. DAY LA TIENG VIET: A A D E O O U.",
            ),
            (
                CaseChange::FirstLetter,
                "Toi la nguoi viet nam. Day la tieng viet: a a d e o o u.",
            ),
            (
                CaseChange::EachWord,
                "Toi La Nguoi Viet Nam. Day La Tieng Viet: A A D E O O U.",
            ),
        ] {
            let stripped = convert(
                SAMPLE,
                &ConvertOptions {
                    remove_marks: true,
                    case,
                    ..ConvertOptions::default()
                },
            );
            assert_eq!(stripped, expected, "case {case:?}");
        }
    }

    #[test]
    fn removing_marks_from_a_two_byte_charset_uses_the_base_letter() {
        let vni = via("Việt", Encoding::Unicode, Encoding::VniWindows);
        let stripped = convert(
            &vni,
            &ConvertOptions {
                from: Encoding::VniWindows,
                remove_marks: true,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(stripped, "Viet");
    }

    #[test]
    fn a_single_glyph_is_encoded_like_any_other() {
        // VNI Windows spells "í" with one byte. The legacy fallback branch wrote
        // the dấu rời form as one raw code; here it is base letter plus mark,
        // even in the middle of a text.
        let converted = convert(
            "íx",
            &ConvertOptions {
                from: Encoding::VniWindows,
                to: Encoding::UnicodeCompound,
                ..ConvertOptions::default()
            },
        );
        assert_eq!(converted, "i\u{0301}x");
    }

    #[test]
    fn a_two_byte_charset_is_read_pair_by_pair() {
        // "ế" is two bytes in VNI Windows and one character (byte) in TCVN3.
        let vni = via("ế", Encoding::Unicode, Encoding::VniWindows);
        assert_eq!(vni.chars().count(), 2);
        assert_eq!(via(&vni, Encoding::VniWindows, Encoding::Unicode), "ế");
    }

    #[test]
    fn unicode_compound_marks_are_read_and_written() {
        let compound = via("ắ", Encoding::Unicode, Encoding::UnicodeCompound);
        let mut chars = compound.chars();
        assert_eq!(chars.next(), Some('ă'));
        assert_eq!(chars.next(), Some('\u{0301}'));
        assert_eq!(chars.next(), None);
        assert_eq!(
            via(&compound, Encoding::UnicodeCompound, Encoding::Unicode),
            "ắ"
        );
    }

    #[test]
    fn text_outside_the_charset_passes_through() {
        let options = ConvertOptions {
            from: Encoding::Unicode,
            to: Encoding::VniWindows,
            ..ConvertOptions::default()
        };
        assert_eq!(convert("abc 🙂", &options), "abc 🙂");
    }

    #[test]
    fn a_plain_charset_round_trip_is_identity() {
        for &encoding in &Encoding::ALL {
            assert_eq!(
                via(SAMPLE, encoding, encoding),
                SAMPLE,
                "{}",
                encoding.label()
            );
        }
    }

    #[test]
    fn serde_round_trips_the_options() {
        let options = ConvertOptions {
            from: Encoding::Unicode,
            to: Encoding::Cp1258,
            case: CaseChange::EachWord,
            remove_marks: true,
            alert_when_done: false,
        };
        let json = serde_json::to_string(&options).unwrap();
        assert_eq!(json, "{\"from\":\"unicode\",\"to\":\"cp1258\",\"case\":\"each_word\",\"remove_marks\":true,\"alert_when_done\":false}");
        assert_eq!(
            serde_json::from_str::<ConvertOptions>(&json).unwrap(),
            options
        );
    }

    #[test]
    fn old_options_objects_keep_the_defaults() {
        let options: ConvertOptions = serde_json::from_str("{\"to\":\"tcvn3\"}").unwrap();
        assert_eq!(
            options,
            ConvertOptions {
                to: Encoding::Tcvn3,
                ..ConvertOptions::default()
            }
        );
        assert!(options.alert_when_done, "the legacy alert is on by default");
        assert_eq!(options.from, Encoding::Unicode);
    }
}
