//! The in-window typing test: replay raw keystrokes through the real engine.
//!
//! The composer must work before any permission is granted, so it cannot go
//! through the daemon: it feeds [`gokeys_core::Engine`] in this process and
//! renders what the engine would have written into the focused field. The
//! replay is stateless — every input event re-runs the whole string — so the
//! preview can never drift from the config the window shows, and a deleted
//! keystroke simply disappears from the next replay.

use gokeys_core::{Code, Config, Edit, Engine, Key, Language};
use serde::Serialize;

/// What the composer shows after replaying its raw keys.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Typed {
    /// The text the engine would have produced, with the in-place rewrites
    /// applied: delete `back`, insert `text`, exactly like the injector does.
    pub output: String,
    /// The trailing word in flight — what the rail's "Từ đang gõ" card names.
    pub word: String,
    /// The raw keys of that word, most recent last.
    pub keys: Vec<char>,
}

/// Replay a raw keystroke string through a fresh engine built from `config`.
///
/// Always in Vietnamese: this answers "what will my typing look like", and with
/// the switch on English it would only copy the keys and look broken.
pub fn replay(config: &Config, keys: &str) -> Typed {
    let mut engine = Engine::new(Config {
        language: Language::Vietnamese,
        ..config.clone()
    });
    let mut out: Vec<char> = Vec::new();
    let mut typed: Vec<char> = Vec::new();

    for ch in keys.chars() {
        let code = match ch {
            '\n' => Code::Return,
            '\t' => Code::Tab,
            other => Code::Char(other),
        };
        match engine.feed(Key::new(code)) {
            Edit::PassThrough { .. } => out.push(ch),
            Edit::Replace { back, text, .. } | Edit::Macro { back, text, .. } => {
                out.truncate(out.len().saturating_sub(usize::from(back)));
                out.extend(text.chars());
            }
        }
        if ch.is_whitespace() {
            typed.clear();
        } else {
            typed.push(ch);
        }
    }

    let word = trailing_word(&out);
    Typed {
        output: out.into_iter().collect(),
        word: word.into_iter().collect(),
        keys: typed,
    }
}

/// The characters after the last whitespace, i.e. the word still being typed.
pub fn trailing_word(text: &[char]) -> Vec<char> {
    let mut word: Vec<char> = text
        .iter()
        .rev()
        .take_while(|ch| !ch.is_whitespace())
        .copied()
        .collect();
    word.reverse();
    word
}

#[cfg(test)]
mod tests {
    use super::*;
    use gokeys_core::{Encoding, Method};

    fn config() -> Config {
        Config {
            method: Method::Telex,
            encoding: Encoding::Unicode,
            ..Config::default()
        }
    }

    #[test]
    fn telex_keys_compose_one_vietnamese_word() {
        let typed = replay(&config(), "tieengs");
        assert_eq!(typed.output, "tiếng");
        assert_eq!(typed.word, "tiếng");
        assert_eq!(typed.keys, "tieengs".chars().collect::<Vec<_>>());
    }

    #[test]
    fn a_space_closes_the_word_and_opens_a_new_one() {
        let typed = replay(&config(), "tieengs vieetj");
        assert_eq!(typed.output, "tiếng việt");
        assert_eq!(typed.word, "việt");
    }

    #[test]
    fn vni_keys_compose_the_same_word() {
        let config = Config {
            method: Method::Vni,
            ..config()
        };
        assert_eq!(replay(&config, "tie61ng").output, "tiếng");
        assert_eq!(replay(&config, "vie65t").output, "việt");
    }

    #[test]
    fn deleting_a_key_takes_its_diacritic_with_it() {
        // The replay is stateless: deleting the `s` is just a shorter string,
        // and the word comes back without the tone it carried.
        assert_eq!(replay(&config(), "tieengs").output, "tiếng");
        assert_eq!(replay(&config(), "tieeng").output, "tiêng");
        assert_eq!(replay(&config(), "tieen").output, "tiên");
    }

    #[test]
    fn english_mode_still_shows_the_vietnamese_word() {
        let config = Config {
            language: Language::English,
            ..config()
        };
        assert_eq!(replay(&config, "tieengs").output, "tiếng");
    }

    #[test]
    fn the_trailing_word_ignores_earlier_words_and_spaces() {
        let chars: Vec<char> = "đã gõ xong ".chars().collect();
        assert!(trailing_word(&chars).is_empty());
        let chars: Vec<char> = "một hai ba".chars().collect();
        assert_eq!(trailing_word(&chars).into_iter().collect::<String>(), "ba");
    }
}
