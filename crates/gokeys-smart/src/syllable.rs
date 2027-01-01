//! Is a string a possible Vietnamese syllable?
//!
//! The same structural rule the corpus validator applies (`data/smart/check.py`):
//! an onset, a nucleus and an optional coda, at most one tone, and two
//! restrictions the spelling obeys — `ă`/`â` cannot be the whole nucleus, and a
//! stop coda (`c ch p t`) only carries sắc or nặng.
//!
//! This is what "possible Vietnamese" means here: a reading the engine could
//! produce for some syllable, whether or not anyone writes it often.

/// Longest first, and the empty onset last: a syllable may start with a vowel
/// (`em`, `an`, `ơi`).
const ONSETS: [&str; 29] = [
    "ngh", "ng", "nh", "ch", "gh", "gi", "kh", "ph", "qu", "th", "tr", "b", "c", "d", "đ", "g",
    "h", "k", "l", "m", "n", "p", "q", "r", "s", "t", "v", "x", "",
];

const NUCLEI: [&str; 55] = [
    "a", "ă", "â", "e", "ê", "i", "o", "ô", "ơ", "u", "ư", "y", "ai", "ao", "au", "ay", "âu", "ây",
    "eo", "êu", "ia", "iê", "iêu", "iu", "oa", "oă", "oe", "oi", "ôi", "ơi", "ua", "uâ", "uê",
    "ui", "uô", "uơ", "uy", "ưa", "ưi", "ưu", "ươ", "yê", "yêu", "oai", "oao", "oay", "oeo", "uây",
    "uôi", "uya", "uyê", "uyu", "ươi", "ươu", "uyp",
];

/// Nuclei that only appear with no coda (`ai`, `ao`, `ôi`, `ươi`…).
const OPEN_ONLY: [&str; 30] = [
    "ai", "ao", "au", "ay", "âu", "ây", "eo", "êu", "ia", "iêu", "iu", "oi", "ôi", "ơi", "ua",
    "uây", "ui", "uôi", "uya", "uyu", "ưa", "ưi", "ưu", "ươi", "ươu", "yêu", "oai", "oao", "oay",
    "oeo",
];

const CODAS: [&str; 8] = ["c", "ch", "m", "n", "ng", "nh", "p", "t"];
const STOP_CODAS: [&str; 4] = ["c", "ch", "p", "t"];

const VOWELS: [(char, [char; 6]); 12] = [
    ('a', ['a', 'à', 'á', 'ả', 'ã', 'ạ']),
    ('ă', ['ă', 'ằ', 'ắ', 'ẳ', 'ẵ', 'ặ']),
    ('â', ['â', 'ầ', 'ấ', 'ẩ', 'ẫ', 'ậ']),
    ('e', ['e', 'è', 'é', 'ẻ', 'ẽ', 'ẹ']),
    ('ê', ['ê', 'ề', 'ế', 'ể', 'ễ', 'ệ']),
    ('i', ['i', 'ì', 'í', 'ỉ', 'ĩ', 'ị']),
    ('o', ['o', 'ò', 'ó', 'ỏ', 'õ', 'ọ']),
    ('ô', ['ô', 'ồ', 'ố', 'ổ', 'ỗ', 'ộ']),
    ('ơ', ['ơ', 'ờ', 'ớ', 'ở', 'ỡ', 'ợ']),
    ('u', ['u', 'ù', 'ú', 'ủ', 'ũ', 'ụ']),
    ('ư', ['ư', 'ừ', 'ứ', 'ử', 'ữ', 'ự']),
    ('y', ['y', 'ỳ', 'ý', 'ỷ', 'ỹ', 'ỵ']),
];

const CONSONANTS: [char; 21] = [
    'b', 'c', 'd', 'đ', 'g', 'h', 'k', 'l', 'm', 'n', 'p', 'q', 'r', 's', 't', 'v', 'x', 'f', 'j',
    'w', 'z',
];

/// The unaccented spelling and the tone (`0` none, `1..=5` huyền, sắc, hỏi,
/// ngã, nặng) of one lowercase Vietnamese letter.
///
/// Unknown letters return `None`; callers decide what a non-letter means.
pub(crate) fn letter(c: char) -> Option<(char, u8)> {
    let lc = c.to_lowercase().next().unwrap_or(c);
    for (base, forms) in VOWELS.iter() {
        for (tone, spelled) in forms.iter().enumerate() {
            if *spelled == lc {
                return Some((*base, tone as u8));
            }
        }
    }
    if CONSONANTS.contains(&lc) || lc.is_ascii_lowercase() {
        return Some((lc, 0));
    }
    None
}

fn is_open_only(nucleus: &str) -> bool {
    OPEN_ONLY.contains(&nucleus)
}

/// Try every split of `s` into onset + nucleus + coda; `s` is unaccented.
fn splits(s: &str, tone: u8) -> bool {
    for onset in ONSETS {
        let Some(rest) = s.strip_prefix(onset) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        // Before `e`, `ê`, `i` and `y` the spelling is `k` and `ngh`.
        if matches!(onset, "c" | "ng") && rest.starts_with(['e', 'ê', 'i', 'y']) {
            continue;
        }
        for nucleus in NUCLEI {
            let Some(coda) = rest.strip_prefix(nucleus) else {
                continue;
            };
            if coda.is_empty() {
                if nucleus == "ă" || nucleus == "â" {
                    continue;
                }
                return true;
            }
            if !CODAS.contains(&coda) || is_open_only(nucleus) {
                continue;
            }
            if STOP_CODAS.contains(&coda) && tone != 2 && tone != 5 {
                continue;
            }
            return true;
        }
    }
    false
}

/// True when `word` is spelled the way some Vietnamese syllable could be.
///
/// Case is ignored; a word with a digit, a space or a letter Vietnamese does
/// not have is never a syllable.
pub fn is_syllable(word: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    let mut plain = String::with_capacity(word.len());
    let mut tone = 0u8;
    for c in word.chars() {
        match letter(c) {
            Some((base, t)) => {
                if t != 0 {
                    if tone != 0 {
                        return false;
                    }
                    tone = t;
                }
                plain.push(base);
            }
            None => return false,
        }
    }
    splits(&plain, tone)
}

/// Is this letter a Vietnamese consonant (`đ`, `t`, `n`…)?
pub(crate) fn is_consonant(c: char) -> bool {
    let lc = c.to_lowercase().next().unwrap_or(c);
    CONSONANTS.contains(&lc) || (lc.is_ascii_lowercase() && !("aeiouy".contains(lc)))
}

/// The letter a character is, ignoring its tone (`ế` -> `ê`, `ạ` -> `a`).
pub(crate) fn base(c: char) -> char {
    letter(c).map(|(base, _)| base).unwrap_or(c)
}

/// The spelling with its tone marks removed (`tiếng` -> `tiêng`).
pub fn strip_tone(word: &str) -> String {
    word.chars()
        .map(|c| letter(c).map(|(base, _)| base).unwrap_or(c))
        .collect()
}

/// The word with its one tone moved to each of its vowels in turn: `quaá` is `quáa`
/// and `quaá`.
pub(crate) fn tone_placings(plain: &str, tone: u8) -> impl Iterator<Item = String> + '_ {
    plain.char_indices().filter_map(move |(at, c)| {
        let (_, forms) = VOWELS.iter().find(|(vowel, _)| *vowel == c)?;
        let (head, tail) = plain.split_at(at);
        let toned = forms.get(usize::from(tone))?;
        Some(format!("{head}{toned}{}", &tail[c.len_utf8()..]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_syllables_parse() {
        for word in [
            "em",
            "cho",
            "tiếng",
            "người",
            "quá",
            "quý",
            "già",
            "nghỉ",
            "trường",
            "được",
            "hông",
            "hí",
            "tét",
            "cả",
            "ứa",
            "ăn",
            "uống",
            "yêu",
            "khuyê",
            "oái",
        ] {
            assert!(is_syllable(word), "{word}");
        }
    }

    #[test]
    fn impossible_spellings_fail() {
        for word in [
            "", "check", "graphql", "test123", "ntn", "nt", "ă", "â", "tétc", "ítc", "khôngg",
            "wifi",
        ] {
            assert!(!is_syllable(word), "{word}");
        }
    }

    #[test]
    fn tone_rules_hold() {
        // A stop coda carries sắc or nặng only.
        assert!(is_syllable("mắt"));
        assert!(is_syllable("mặt"));
        assert!(!is_syllable("mằt"));
        assert!(!is_syllable("mảt"));
    }

    #[test]
    fn front_vowels_take_k_and_ngh() {
        for word in ["kĩ", "kể", "nghĩ", "nghe", "gì", "chị", "cả", "ngã"] {
            assert!(is_syllable(word), "{word}");
        }
        for word in ["cĩ", "cể", "ngĩn", "nge"] {
            assert!(!is_syllable(word), "{word}");
        }
    }

    #[test]
    fn two_marks_fail() {
        assert!(!is_syllable("téét"));
    }

    #[test]
    fn tone_strips_to_the_base() {
        assert_eq!(strip_tone("tiếng"), "tiêng");
        assert_eq!(strip_tone("đẹp"), "đep");
        assert_eq!(strip_tone("abc"), "abc");
    }
}
