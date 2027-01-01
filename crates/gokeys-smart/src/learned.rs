//! What a person taught smart typing: which reading they chose when a guess was wrong,
//! and after which word.
//!
//! Corrections only. What is typed otherwise is not kept, in memory or on disk: word
//! counts were tried and made no guess better (`docs/superpowers/specs`). What may leave
//! memory is decided in one place, [`Learned::to_save`].

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::Choice;

/// The most words kept.
const MAX_WORDS: usize = 5_000;

/// A longer run of letters is no word.
const LONGEST: usize = 24;

/// In how many phrases a reading must be chosen, with none the other way, to hold
/// after every word.
const PHRASES: usize = 3;

/// The name of "after any word" among the words before a correction. No word is
/// spelled like it.
const ANYWHERE: &str = "*";

/// What a person's corrections taught.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    #[serde(deserialize_with = "known_version")]
    version: u32,
    /// The keys of a word, the word before it or [`ANYWHERE`], and what was chosen.
    corrections: BTreeMap<String, BTreeMap<String, Correction>>,
}

/// The reading a person chose for a word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    /// The reading chosen last.
    pub choice: Choice,
    /// What it put on screen, in lower case.
    pub text: String,
    /// How often in a row it was chosen.
    pub times: u32,
}

/// One learned word, for showing it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnedWord {
    /// The word, in lower case.
    pub text: String,
    /// How often it was chosen.
    pub times: u32,
}

impl Default for Learned {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            corrections: BTreeMap::new(),
        }
    }
}

impl Learned {
    /// The layout of the saved document. Any other is refused, not half understood.
    pub const VERSION: u32 = 1;

    /// The person chose a reading for these keys, after `previous` or after any word.
    pub fn correct(&mut self, previous: Option<&str>, keys: &str, choice: Choice, text: &str) {
        let previous = previous.map_or_else(|| ANYWHERE.to_owned(), str::to_lowercase);
        let keys = keys.to_lowercase();
        if self.corrections.len() >= MAX_WORDS && !self.corrections.contains_key(&keys) {
            self.drop_the_least_chosen();
        }
        let places = self.corrections.entry(keys).or_default();
        let times = places
            .get(&previous)
            .filter(|old| old.choice == choice)
            .map_or(0, |old| old.times);
        places.insert(
            previous,
            Correction {
                choice,
                text: text.to_lowercase(),
                times: times.saturating_add(1),
            },
        );
    }

    /// The reading the person chose for these keys: after this very word, after any
    /// word, or else the one [`PHRASES`] phrases agree on.
    pub fn correction(&self, previous: &str, keys: &str) -> Option<&Correction> {
        let places = self.corrections.get(&keys.to_lowercase())?;
        if let Some(said) = places
            .get(&previous.to_lowercase())
            .or_else(|| places.get(ANYWHERE))
        {
            return Some(said);
        }
        let first = places.values().next()?;
        let agreed =
            places.len() >= PHRASES && places.values().all(|other| other.choice == first.choice);
        agreed.then_some(first)
    }

    /// Make room for one more word.
    fn drop_the_least_chosen(&mut self) {
        let chosen =
            |places: &BTreeMap<_, Correction>| places.values().map(|said| said.times).max();
        let least = self
            .corrections
            .iter()
            .min_by_key(|(_, places)| chosen(places))
            .map(|(keys, _)| keys.clone());
        if let Some(keys) = least {
            self.corrections.remove(&keys);
        }
    }

    /// The part that may be written to disk: what reads like a word ([`may_be_saved`]).
    pub fn to_save(&self) -> Self {
        let mut saved = self.clone();
        for places in saved.corrections.values_mut() {
            places.retain(|previous, said| {
                let place = previous.is_empty() || previous == ANYWHERE;
                (place || may_be_saved(previous)) && may_be_saved(&said.text)
            });
        }
        saved.corrections.retain(|_, places| !places.is_empty());
        saved
    }

    /// The learned words, the most often chosen first. It shows what is saved and no
    /// more.
    pub fn listed(&self) -> Vec<LearnedWord> {
        let mut words = BTreeMap::<String, u32>::new();
        for said in self
            .to_save()
            .corrections
            .into_values()
            .flat_map(BTreeMap::into_values)
        {
            let times = words.entry(said.text).or_default();
            *times = times.saturating_add(said.times);
        }
        let mut listed: Vec<_> = words
            .into_iter()
            .map(|(text, times)| LearnedWord { text, times })
            .collect();
        listed.sort_by(|a, b| b.times.cmp(&a.times).then_with(|| a.text.cmp(&b.text)));
        listed
    }

    /// Forget a word: every correction it has a part in.
    pub fn forget(&mut self, text: &str) {
        let text = text.to_lowercase();
        self.corrections.remove(&text);
        for places in self.corrections.values_mut() {
            places.retain(|previous, said| *previous != text && said.text != text);
        }
        self.corrections.retain(|_, places| !places.is_empty());
    }

    /// Nothing was learned.
    pub fn is_empty(&self) -> bool {
        self.corrections.is_empty()
    }
}

/// Could this be a word, and not a code, an address or a name of code? Letters only,
/// and an apostrophe for `don't`.
pub fn may_be_saved(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
        && text.chars().count() <= LONGEST
        && text
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, '\'' | '’'))
}

fn known_version<'de, D: Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(from)?;
    if version == Learned::VERSION {
        Ok(version)
    } else {
        Err(serde::de::Error::custom(format!(
            "learned words of version {version}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Choice::{AsTyped, Vietnamese};

    fn chosen(learned: &Learned, previous: &str, keys: &str) -> Option<Choice> {
        learned.correction(previous, keys).map(|c| c.choice)
    }

    #[test]
    fn three_phrases_make_it_right_everywhere() {
        let mut learned = Learned::default();
        learned.correct(Some("thuê"), "car", AsTyped, "car");
        learned.correct(Some("mua"), "car", AsTyped, "car");
        assert_eq!(chosen(&learned, "bán", "car"), None);
        assert_eq!(chosen(&learned, "Thuê", "Car"), Some(AsTyped));
        learned.correct(Some("rửa"), "car", AsTyped, "car");
        assert_eq!(chosen(&learned, "bán", "car"), Some(AsTyped));
    }

    #[test]
    fn one_phrase_the_other_way_keeps_it_to_phrases() {
        let mut learned = Learned::default();
        for previous in ["thuê", "mua", "rửa"] {
            learned.correct(Some(previous), "car", AsTyped, "car");
        }
        learned.correct(Some("tất"), "car", Vietnamese, "cả");
        assert_eq!(chosen(&learned, "bán", "car"), None);
        assert_eq!(chosen(&learned, "tất", "car"), Some(Vietnamese));
        assert_eq!(chosen(&learned, "mua", "car"), Some(AsTyped));
    }

    #[test]
    fn a_phrase_says_more_than_every_sentence() {
        let mut learned = Learned::default();
        learned.correct(None, "test", AsTyped, "test");
        learned.correct(Some("bánh"), "test", Vietnamese, "tét");
        assert_eq!(chosen(&learned, "bánh", "test"), Some(Vietnamese));
        assert_eq!(chosen(&learned, "chạy", "test"), Some(AsTyped));
    }

    #[test]
    fn the_newer_correction_wins() {
        let mut learned = Learned::default();
        for _ in 0..5 {
            learned.correct(Some("thuê"), "car", AsTyped, "car");
        }
        assert_eq!(learned.correction("thuê", "car").expect("kept").times, 5);
        learned.correct(Some("thuê"), "car", Vietnamese, "cả");
        let now = learned.correction("thuê", "car").expect("kept");
        assert_eq!((now.choice, now.times), (Vietnamese, 1));
    }

    #[test]
    fn a_correction_is_saved_at_once() {
        let mut learned = Learned::default();
        learned.correct(Some("thuê"), "car", AsTyped, "car");
        assert_eq!(chosen(&learned.to_save(), "thuê", "car"), Some(AsTyped));
        // Typed in VNI, whose keys are digits: the word itself has none.
        learned.correct(None, "ca3", Vietnamese, "cả");
        assert_eq!(chosen(&learned.to_save(), "", "ca3"), Some(Vietnamese));
    }

    #[test]
    fn nothing_private_is_saved() {
        let mut learned = Learned::default();
        let long = "a".repeat(25);
        for text in ["otp123", "car_id", "a@b.com", "/var", &long] {
            learned.correct(None, text, AsTyped, text);
            learned.correct(Some(text), "car", AsTyped, "car");
        }
        let json = serde_json::to_string(&learned.to_save()).expect("json");
        for text in ["otp", "car", "a@b", "var", "aaa"] {
            assert!(!json.contains(text), "{text}: {json}");
        }
    }

    #[test]
    fn another_version_does_not_decode() {
        let json = serde_json::to_string(&Learned::default()).expect("json");
        assert!(serde_json::from_str::<Learned>(&json).is_ok());
        let newer = json.replace("\"version\":1", "\"version\":2");
        assert_ne!(json, newer);
        assert!(serde_json::from_str::<Learned>(&newer).is_err());
    }

    #[test]
    fn a_full_store_drops_the_least_chosen() {
        let mut learned = Learned::default();
        for _ in 0..2 {
            learned.correct(Some("thuê"), "car", AsTyped, "car");
        }
        for n in 0..6_000 {
            learned.correct(None, &format!("w{n}"), AsTyped, "word");
        }
        assert_eq!(learned.corrections.len(), MAX_WORDS);
        assert!(learned.correction("thuê", "car").is_some());
        assert!(
            learned.correction("", "w5999").is_some(),
            "the newest stays"
        );
    }

    #[test]
    fn forgetting_a_word_takes_every_correction_it_is_in() {
        let mut learned = Learned::default();
        learned.correct(Some("thuê"), "car", AsTyped, "car");
        learned.correct(Some("car"), "mois", Vietnamese, "mới");
        learned.correct(None, "test", AsTyped, "test");
        learned.forget("Car");
        let json = serde_json::to_string(&learned).expect("json");
        assert!(!json.contains("car"), "{json}");
        assert!(learned.correction("", "test").is_some());
    }

    #[test]
    fn the_list_shows_the_words_chosen() {
        let mut learned = Learned::default();
        learned.correct(Some("thuê"), "car", AsTyped, "car");
        learned.correct(Some("mua"), "car", AsTyped, "car");
        learned.correct(None, "tets", Vietnamese, "tét");
        learned.correct(None, "pin123", AsTyped, "pin123");
        let listed = learned.listed();
        let texts: Vec<_> = listed.iter().map(|w| (w.text.as_str(), w.times)).collect();
        assert_eq!(texts, [("car", 2), ("tét", 1)]);
    }
}
