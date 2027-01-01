//! What a person's own typing taught: how often they use a word, which words they
//! use together, and which reading they chose when a guess was wrong.
//!
//! Counts only, never sentences, times or applications. What may leave memory is
//! decided in one place, [`Learned::to_save`].

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize};

use crate::{neighbours, Choice};

/// The most words and word pairs kept.
const MAX_WORDS: usize = 5_000;
const MAX_PAIRS: usize = 20_000;

/// A word used less often than this is held in memory only.
const USES_TO_SAVE: u32 = 3;

/// A longer run of letters is no word.
const LONGEST: usize = 24;

/// In how many phrases a reading must be chosen, with none the other way, to hold
/// after every word.
const PHRASES: usize = 3;

/// The name of "after any word" among the words before a correction. No word is
/// spelled like it.
const ANYWHERE: &str = "*";

/// What a person's typing taught.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned {
    #[serde(deserialize_with = "known_version")]
    version: u32,
    /// How often each word was used.
    words: BTreeMap<String, u32>,
    /// How often two words stood together, named as [`neighbours`] does.
    pairs: BTreeMap<String, u32>,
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
    /// How often it was used, or chosen when that is more.
    pub times: u32,
    /// The person chose this reading for its keys.
    pub corrected: bool,
}

impl Default for Learned {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            words: BTreeMap::new(),
            pairs: BTreeMap::new(),
            corrections: BTreeMap::new(),
        }
    }
}

impl Learned {
    /// The layout of the saved document. Any other is refused, not half understood.
    pub const VERSION: u32 = 1;

    /// A word whose reading is certain was typed, after `previous` when that one is
    /// certain too.
    pub fn used(&mut self, previous: Option<&str>, text: &str) {
        let text = text.to_lowercase();
        if let Some(previous) = previous {
            let pair = neighbours(&previous.to_lowercase(), &text);
            count(&mut self.pairs, pair, MAX_PAIRS);
        }
        count(&mut self.words, text, MAX_WORDS);
    }

    /// The person chose a reading for these keys, after `previous` or after any word.
    pub fn correct(&mut self, previous: Option<&str>, keys: &str, choice: Choice, text: &str) {
        let previous = previous.map_or_else(|| ANYWHERE.to_owned(), str::to_lowercase);
        let places = self.corrections.entry(keys.to_lowercase()).or_default();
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

    /// How often this word was used.
    pub fn word(&self, text: &str) -> u32 {
        self.words.get(&text.to_lowercase()).copied().unwrap_or(0)
    }

    /// How often `text` followed `previous`.
    pub fn pair(&self, previous: &str, text: &str) -> u32 {
        let pair = neighbours(&previous.to_lowercase(), &text.to_lowercase());
        self.pairs.get(&pair).copied().unwrap_or(0)
    }

    /// The part that may be written to disk: words used often enough and corrections,
    /// and of both only what reads like a word ([`may_be_saved`]).
    pub fn to_save(&self) -> Self {
        let words: BTreeMap<_, _> = self
            .words
            .iter()
            .filter(|(text, times)| **times >= USES_TO_SAVE && may_be_saved(text))
            .map(|(text, times)| (text.clone(), *times))
            .collect();
        let mut corrections = BTreeMap::new();
        for (keys, places) in &self.corrections {
            let kept: BTreeMap<_, _> = places
                .iter()
                .filter(|(previous, said)| {
                    let place = previous.is_empty() || *previous == ANYWHERE;
                    (place || may_be_saved(previous)) && may_be_saved(&said.text)
                })
                .map(|(previous, said)| (previous.clone(), said.clone()))
                .collect();
            if !kept.is_empty() {
                corrections.insert(keys.clone(), kept);
            }
        }
        let corrected = corrected_texts(&corrections);
        let known = |text: &str| words.contains_key(text) || corrected.contains(text);
        let pairs = self
            .pairs
            .iter()
            .filter(|(pair, _)| {
                pair.split_once(' ')
                    .is_some_and(|(a, b)| known(a) && known(b))
            })
            .map(|(pair, times)| (pair.clone(), *times))
            .collect();
        Self {
            version: Self::VERSION,
            words,
            pairs,
            corrections,
        }
    }

    /// The learned words, the most used first. It shows what is saved and no more.
    pub fn listed(&self) -> Vec<LearnedWord> {
        let saved = self.to_save();
        let mut words = saved.words;
        let corrected: BTreeSet<String> = corrected_texts(&saved.corrections)
            .into_iter()
            .map(str::to_owned)
            .collect();
        for said in saved.corrections.values().flat_map(BTreeMap::values) {
            let times = words.entry(said.text.clone()).or_default();
            *times = said.times.max(*times);
        }
        let mut listed: Vec<_> = words
            .into_iter()
            .map(|(text, times)| LearnedWord {
                corrected: corrected.contains(&text),
                text,
                times,
            })
            .collect();
        listed.sort_by(|a, b| b.times.cmp(&a.times).then_with(|| a.text.cmp(&b.text)));
        listed
    }

    /// Forget a word: its uses, its pairs, and every correction it has a part in.
    pub fn forget(&mut self, text: &str) {
        let text = text.to_lowercase();
        self.words.remove(&text);
        self.pairs
            .retain(|pair, _| pair.split(' ').all(|word| word != text));
        self.corrections.remove(&text);
        for places in self.corrections.values_mut() {
            places.retain(|previous, said| *previous != text && said.text != text);
        }
        self.corrections.retain(|_, places| !places.is_empty());
    }

    /// Nothing was learned.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.pairs.is_empty() && self.corrections.is_empty()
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

/// The words the corrections chose.
fn corrected_texts(corrections: &BTreeMap<String, BTreeMap<String, Correction>>) -> BTreeSet<&str> {
    corrections
        .values()
        .flat_map(BTreeMap::values)
        .map(|said| said.text.as_str())
        .collect()
}

/// Count one more, and make room when there are too many: every count is halved, so
/// old habits fade, and the smallest go. A quarter of the room is freed at once, or
/// each new word would halve the rest again.
fn count(counts: &mut BTreeMap<String, u32>, name: String, most: usize) {
    let times = counts.entry(name).or_default();
    *times = times.saturating_add(1);
    if counts.len() <= most {
        return;
    }
    counts.retain(|_, times| {
        *times /= 2;
        *times > 0
    });
    let room = most / 4 * 3;
    if counts.len() > room {
        let mut by_use: Vec<_> = counts.iter().map(|(n, t)| (*t, n.clone())).collect();
        by_use.sort_unstable();
        for (_, name) in &by_use[..by_use.len() - room] {
            counts.remove(name);
        }
    }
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

    fn use_times(learned: &mut Learned, text: &str, times: usize) {
        for _ in 0..times {
            learned.used(None, text);
        }
    }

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
    fn two_uses_stay_in_memory_and_three_are_saved() {
        let mut learned = Learned::default();
        use_times(&mut learned, "Ardia", 2);
        use_times(&mut learned, "mở", 3);
        learned.used(Some("mở"), "ardia");
        assert_eq!(learned.to_save().word("ardia"), 3);
        assert_eq!(learned.to_save().pair("mở", "ardia"), 1);

        let mut learned = Learned::default();
        use_times(&mut learned, "mở", 3);
        learned.used(Some("mở"), "ardia");
        learned.used(Some("mở"), "ardia");
        assert_eq!(learned.word("ardia"), 2);
        assert_eq!(learned.to_save().word("ardia"), 0);
        assert_eq!(learned.to_save().pair("mở", "ardia"), 0);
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
            use_times(&mut learned, text, 5);
            learned.used(Some(text), "nhà");
            learned.correct(None, text, AsTyped, text);
            learned.correct(Some(text), "car", AsTyped, "car");
        }
        let json = serde_json::to_string(&learned.to_save()).expect("json");
        for text in ["otp", "car", "a@b", "var", "aaa"] {
            assert!(!json.contains(text), "{text}: {json}");
        }
    }

    #[test]
    fn a_full_store_halves_and_stays_within_its_limits() {
        let word = |mut n: usize| {
            let mut text = String::new();
            for _ in 0..4 {
                text.push(char::from(b'a' + (n % 26) as u8));
                n /= 26;
            }
            text
        };
        let mut learned = Learned::default();
        use_times(&mut learned, "được", 100);
        for n in 0..6_000 {
            learned.used(None, &word(n));
        }
        assert!(learned.words.len() <= MAX_WORDS);
        assert!(learned.word("được") >= 50, "{}", learned.word("được"));

        let mut learned = Learned::default();
        for _ in 0..100 {
            learned.used(Some("cả"), "nhà");
        }
        for n in 0..21_000 {
            learned.used(Some(&word(n)), "nhà");
        }
        assert!(learned.pairs.len() <= MAX_PAIRS);
        assert!(learned.pair("cả", "nhà") >= 50);
    }

    /// A vocabulary that is all in regular use must not be halved by every new word.
    #[test]
    fn a_full_store_makes_room_for_many_words_at_once() {
        let mut learned = Learned::default();
        for n in 0..MAX_WORDS {
            learned.words.insert(format!("w{n}"), 1_000);
        }
        for n in 0..1_000 {
            learned.used(None, &format!("x{n}"));
        }
        assert!(learned.words.values().any(|times| *times == 500));
    }

    #[test]
    fn forgetting_a_word_takes_its_pairs_and_corrections() {
        let mut learned = Learned::default();
        for text in ["thuê", "car", "mới"] {
            use_times(&mut learned, text, 3);
        }
        learned.used(Some("thuê"), "car");
        learned.used(Some("car"), "mới");
        learned.correct(Some("thuê"), "car", AsTyped, "car");
        learned.correct(Some("car"), "mois", Vietnamese, "mới");
        learned.forget("Car");
        let json = serde_json::to_string(&learned).expect("json");
        assert!(!json.contains("car"), "{json}");
        assert_eq!(learned.word("thuê"), 3);
    }

    #[test]
    fn the_list_shows_used_and_corrected_words() {
        let mut learned = Learned::default();
        use_times(&mut learned, "nhà", 4);
        use_times(&mut learned, "ít", 1);
        learned.correct(Some("thuê"), "car", AsTyped, "car");
        let listed = learned.listed();
        let texts: Vec<_> = listed
            .iter()
            .map(|w| (w.text.as_str(), w.times, w.corrected))
            .collect();
        assert_eq!(texts, [("nhà", 4, false), ("car", 1, true)]);
    }

    #[test]
    fn another_version_does_not_decode() {
        let json = serde_json::to_string(&Learned::default()).expect("json");
        assert!(serde_json::from_str::<Learned>(&json).is_ok());
        let newer = json.replace("\"version\":1", "\"version\":2");
        assert_ne!(json, newer);
        assert!(serde_json::from_str::<Learned>(&newer).is_err());
    }
}
