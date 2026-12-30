//! Smart typing: for every word typed in Vietnamese mode, keep the Vietnamese
//! reading or go back to the keys as typed.
//!
//! The engine composes as it always did; this crate answers one question at the
//! word break — the word on screen is `composed`, the person typed `keys`: which
//! one stays? The answer is a language decision: `{en:test}` typed in a
//! Vietnamese sentence shows `tét` until the break, and must come back as `test`;
//! `tieengs` must stay `tiếng`.
//!
//! The decision is worth one call at each break, so the whole thing is pure and
//! small: the frequency of the two readings (`data/smart/lexicon`), a structural
//! check for "could this be Vietnamese at all", and the language of the last few
//! decided words of the sentence. No I/O, no clock, no threads; `decide` takes
//! `&self` and never allocates the tables.
//!
//! ```text
//! let smart = Smart::new();
//! let mut context = Context::new();
//! let decision = smart.decide(&Typed { keys: "tieengs".into(), composed: "tiếng".into() }, &context);
//! if decision.choice == Choice::AsTyped {
//!     // put the raw keys back on screen
//! }
//! context.record("tieengs", decision);
//! ```
//!
//! # How it decides
//!
//! Four things, in order:
//!
//! 1. **Chat spelling.** If one reading is a teencode form and the other is not,
//!    the form wins: `đc`, `bít`, `zậy`, `đẹpppp` are words people write, whatever
//!    the frequency lists say.
//! 2. **Can it be Vietnamese at all?** A composed spelling that no syllable could
//!    have is not a reading: the keys stay (`check`, `error`, `PR`).
//! 3. **The two frequencies** (`data/smart/lexicon`), with the English list's
//!    curated chat words lifted off its 0.01 floor and common Vietnamese syllables
//!    counted as the words they are.
//! 4. **The sentence so far.** A run of English lifts the English reading; a run
//!    of Vietnamese lifts the Vietnamese one. The context only ever adds, never
//!    takes away, which is why a reading nobody argued against keeps the ground
//!    it won on frequency.
//!
//! Both readings can be words: `test`/`tét`, `car`/`cả`, `of`/`ò`. Numbers alone
//! cannot settle those, so the decision weighs them and leans on the sentence. When
//! it is still unsure it keeps Vietnamese, because turning good Vietnamese into
//! raw keys is the mistake people notice.
//!
//! # Wiring it into typing
//!
//! The engine keeps composing as it does today, so the word is on screen before
//! the decision; the transport applies the answer at the word break:
//!
//! ```text
//! // on the break key, with the word still in the field:
//! let typed = Typed { keys: raw_keys_typed, composed: field_since_word_start };
//! let decision = smart.decide(&typed, &context);
//! if decision.choice == Choice::AsTyped && typed.composed != typed.keys {
//!     delete(typed.composed.chars().count());
//!     insert(&typed.keys);
//! }
//! context.record(&typed.keys, decision);
//! // the break character itself then goes through as usual
//! ```
//!
//! The engine's own `RestoreIfInvalidWord` does nothing this needs, so it stays
//! off; the flip key calls [`Smart::learn`] with the opposite choice for the word
//! just decided, and [`Smart::forget`] drops it again. The table lives in memory
//! only: writing it down is the caller's business.
//!
//! # Measured
//!
//! `examples/smart_eval.rs` replays `data/smart/eval/dev.tsv` (950 sentences,
//! 8,381 decided words: 2,271 English, 242 teencode, 5,868 Vietnamese) through
//! the real engine — keys derived per word, the tone at the end of the word and
//! right after the vowel, Telex and VNI — and compares the field with the wanted
//! text. Percentages are sentences fully right unless marked *words*. Telex,
//! tone at the end:
//!
//! | mode | mixed sentences | English words | teencode words | Vietnamese words |
//! |---|---|---|---|---|
//! | engine as shipped (`RestoreIfInvalidWord` off) | 65.5% | 69.6% | 97.5% | 100% |
//! | `RestoreIfInvalidWord` on (today's best) | 80.6% | 87.8% | 96.3% | 100% |
//! | this crate | **92.1%** | **98.1%** | **98.8%** | **99.81%** |
//! | oracle (keep whichever reading was wanted) | 99.5% | 100% | 98.8% | 100% |
//!
//! Per category, this crate against restore-on: gaming 82.5% (68.8%), office
//! 88.8% (80.0%), study 93.8% (88.8%), shopping 98.8% (93.8%), social 98.8%
//! (88.8%), casual 100% (100%), teencode 96.2% (91.2%), ambiguous 81.0% (43.0%),
//! pure Vietnamese 100% (100%), pure English 99.2% (41.5%). No category is worse
//! than restore-on.
//!
//! What each rule adds, measured by taking it out (`--ablate`):
//!
//! | rule | mixed | English words | teencode words | Vietnamese words |
//! |---|---|---|---|---|
//! | the two frequencies only | 85.2% | 98.0% | 87.2% | 99.16% |
//! | + curated chat words | 85.5% | 98.1% | 87.2% | 99.16% |
//! | + teencode forms | 88.9% | 98.1% | 98.8% | 99.16% |
//! | + common syllables | 88.9% | 98.1% | 98.8% | 99.16% |
//! | + the sentence (`all`) | 92.1% | 98.1% | 98.8% | 99.81% |
//! | all but the sentence | 88.9% | 98.1% | 98.8% | 99.16% |
//! | all but common syllables | 91.2% | 98.2% | 98.8% | 99.68% |
//! | all but teencode forms | 89.1% | 98.2% | 88.4% | 99.81% |
//! | all but curated chat words | 92.0% | 98.1% | 98.8% | 99.81% |
//!
//! The one-word look-ahead the brief asks to measure, not build: adding the next
//! word to the context when it is unambiguous *costs* 0.7 points of mixed
//! (92.1% -> 91.4%), because the next word is wrong as often as it is right
//! (`car` before `cả` in either language). A look-back repair that re-asks the
//! previous word once the next is decided changes **0** decisions — by
//! construction it is the same information — so it is not built either.
//!
//! VNI needs almost no decision — its keys are English words already (`test` stays
//! `test`) — and scores 99.9% of sentences with this crate against 99.6% with the
//! engine's own restore; the one VNI decision that matters is a typed teencode
//! form with marks (`quaaaa1` -> `quáaaa`).
//!
//! One decision costs 0.5 µs in release on this machine (200,000 calls, mixed
//! words, one loaded table). The embedded list is 748 KB of read-only data; the
//! index on top of it is 345 KB of heap (4-byte offsets and 2-byte frequencies
//! per form, 58,920 forms), built in one pass at [`Smart::new`].
//!
//! # What still fails on dev
//!
//! 52 of 660 mixed sentences: 19 in `ambiguous` (a one-word Vietnamese sentence
//! where the English word wins on frequency: `Box` for `Bõ`, `is` for `í`), 14
//! in `gaming` and 9 in `office` where the English vocabulary is rare enough to
//! lose (`nerf`, `queue`, `data`), and the rest single words in the other
//! categories. The full list is one command:
//! `cargo run --release -p gokeys-smart --example smart_eval -- --mode smart --verbose 400`.

#![deny(missing_docs)]

mod lexicon;
mod syllable;

use std::collections::BTreeMap;

use lexicon::Lexicon;

/// Which reading of the word stays on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    /// Keep the composed Vietnamese word (`tiếng`).
    Vietnamese,
    /// Put the keys back as typed (`test`, `PR`, `ko`).
    AsTyped,
}

/// The two readings of one word, as they sit at the break.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typed {
    /// The keys the person pressed for this word, in order (`tieengs`).
    pub keys: String,
    /// What the engine has on screen for it (`tiếng`).
    pub composed: String,
}

/// The answer for one word.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decision {
    /// Which reading stays.
    pub choice: Choice,
    /// How sure, `0.0..=1.0`. Below `0.5` the score was against the choice.
    pub sure: f32,
}

impl Decision {
    /// A decision the frequency tables left no doubt about.
    pub const CERTAIN: f32 = 1.0;
}

/// How many decided words of the sentence the decision looks at.
pub const CONTEXT_WORDS: usize = 4;

/// How much agreed-on words are needed before the context counts fully. With
/// two, one word leans a third, four lean two thirds.
const CONTEXT_MASS: f32 = 2.0;

#[derive(Clone, Debug)]
struct Post {
    keys: String,
    choice: Choice,
    sure: f32,
}

/// The last few decided words of the sentence, and what was decided for them.
///
/// The caller owns this and clears it at the end of a sentence: a sentence is
/// the unit the language lives in, and a new one starts with no lean.
#[derive(Clone, Debug, Default)]
pub struct Context {
    posts: [Option<Post>; CONTEXT_WORDS],
    len: usize,
}

impl Context {
    /// An empty context: the sentence has just started.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget every word (the sentence ended, or the caret moved elsewhere).
    pub fn clear(&mut self) {
        self.posts = Default::default();
        self.len = 0;
    }

    /// Remember the decision for one word.
    pub fn record(&mut self, keys: &str, decision: Decision) {
        if self.len == CONTEXT_WORDS {
            self.posts.rotate_left(1);
            self.len -= 1;
        }
        self.posts[self.len] = Some(Post {
            keys: keys.to_lowercase(),
            choice: decision.choice,
            sure: decision.sure.clamp(0.0, 1.0),
        });
        self.len += 1;
    }

    /// How English the sentence looks: `+1.0` all English, `-1.0` all
    /// Vietnamese, `0.0` nothing known. Weighted by each decision's surety and
    /// by recency.
    pub fn lean(&self) -> f32 {
        let mut english = 0.0;
        let mut total = 0.0;
        for (i, post) in self.posts[..self.len].iter().enumerate() {
            let Some(post) = post else { continue };
            // The nearest word counts most; older ones still shape the sentence.
            let recency = 0.4 + 0.6 * (i + 1) as f32 / self.len as f32;
            let weight = post.sure * recency;
            total += weight;
            if post.choice == Choice::AsTyped {
                english += weight;
            } else {
                english -= weight;
            }
        }
        if total == 0.0 {
            0.0
        } else {
            // One word is a hint, four agreeing words are the sentence talking;
            // without this a single English word would swing the next decision
            // as hard as a whole English sentence.
            (english / total) * (total / (total + CONTEXT_MASS))
        }
    }

    /// The last word decided, if any.
    pub fn last(&self) -> Option<&str> {
        self.posts[..self.len]
            .iter()
            .rev()
            .flatten()
            .next()
            .map(|p| p.keys.as_str())
    }
}

/// How the two readings are weighed.
///
/// The unit everywhere is `100 * ln(freq)`: one nat is 100.
///
/// * `english_lean` — the handicap English carries into the comparison. The
///   Vietnamese list is a syllable inventory (every spelling of every syllable),
///   the English list is filtered, and a tie must still read Vietnamese, so
///   English has to win by this much before it takes the word.
/// * `context_pull` — how far the last few decided words can swing one word.
///   It is the whole difference between `test` inside a sentence of English and
///   `tét` inside a sentence of Vietnamese.
/// * `unseen` — what a spelling that is possible but never written is worth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// The English handicap, in 100ths of a nat.
    pub english_lean: f32,
    /// The frequency below which an English entry is one of the curated chat
    /// words (the list marks those with a 0.01 floor: `nerf`, `deploy`, `exp`).
    pub curated_floor: f32,
    /// What such a curated word is worth: a word the list added on purpose is a
    /// word people write, so it should not lose to a rare syllable just because
    /// the subtitles never said it.
    pub curated_score: f32,
    /// The most the context may swing one word, in 100ths of a nat.
    pub context_pull: f32,
    /// The score of a possible but unseen syllable.
    pub unseen: f32,
    /// What a syllable has to score to count as a word people write, and what
    /// it is worth then. The Vietnamese list is an inventory, so its tail is
    /// spellings seen once in subtitles; a syllable at the head is a word, and
    /// the English reading of a word is not licence to take it away.
    pub common_from: f32,
    /// The bonus a common syllable carries.
    pub common_bonus: f32,
    /// What it costs to read a spelling through its tone family instead of
    /// finding it written (`hẻ` is not in the list; `he`'s family is).
    pub family_penalty: f32,
    /// What a teencode form is worth, either reading: a word typed in chat
    /// spelling is a word the person uses, so `bít` stays `bít` even though
    /// the English list also has `bits`.
    pub teencode_pull: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            english_lean: 0.0,
            curated_floor: -300.0,
            curated_score: 400.0,
            context_pull: 1800.0,
            unseen: -600.0,
            common_from: 700.0,
            common_bonus: 450.0,
            family_penalty: 100.0,
            teencode_pull: 300.0,
        }
    }
}

/// The word decider.
pub struct Smart {
    lex: Lexicon,
    flips: BTreeMap<String, Choice>,
    tuning: Tuning,
}

impl Default for Smart {
    fn default() -> Self {
        Self::new()
    }
}

impl Smart {
    /// Load the embedded word lists. One allocation pass, no I/O.
    pub fn new() -> Self {
        Self {
            lex: Lexicon::load(),
            flips: BTreeMap::new(),
            tuning: Tuning::default(),
        }
    }

    /// Load with a different weighing of the two readings.
    pub fn with_tuning(tuning: Tuning) -> Self {
        let mut smart = Self::new();
        smart.tuning = tuning;
        smart
    }

    /// The weighing in use.
    pub fn tuning(&self) -> Tuning {
        self.tuning
    }

    /// Replace the weighing.
    pub fn set_tuning(&mut self, tuning: Tuning) {
        self.tuning = tuning;
    }

    /// The choice for one word at a break.
    pub fn decide(&self, word: &Typed, context: &Context) -> Decision {
        let keys = word.keys.to_lowercase();
        let composed = word.composed.to_lowercase();

        if let Some(choice) = self.flips.get(&keys) {
            return Decision {
                choice: *choice,
                sure: Decision::CERTAIN,
            };
        }
        // Chat spelling is its own evidence: `đc`, `bít`, `zậy`, `đẹpppp` are
        // words people write, and the reading they form is worth more than the
        // plain frequency says. It is a bonus, not a verdict: `her` in an
        // English sentence also spells the teencode form `hẻ`.
        let keys_tc = if self.is_teencode(&keys) {
            self.tuning.teencode_pull
        } else {
            0.0
        };
        let composed_tc = if self.is_teencode(&composed) {
            self.tuning.teencode_pull
        } else {
            0.0
        };

        let english = self.lex.en.get(&keys).map(|f| {
            let f = f32::from(f);
            let f = if f <= self.tuning.curated_floor {
                f.max(self.tuning.curated_score)
            } else {
                f
            };
            f + self.tuning.english_lean
        });
        let vietnamese = self.vietnamese(&composed);

        match (english, vietnamese) {
            // Not a syllable the spelling allows; only chat spelling can claim
            // it (`đc`, `ntn`).
            (_, None) if composed_tc > 0.0 => Decision {
                choice: Choice::Vietnamese,
                sure: Decision::CERTAIN,
            },
            // Not a word Vietnamese can spell: the keys stay.
            (_, None) => as_typed(Decision::CERTAIN),
            // Not an English word: the Vietnamese reading wins.
            (None, Some(vi)) => Decision {
                choice: Choice::Vietnamese,
                sure: surety(vi + composed_tc - self.tuning.unseen, 600.0),
            },
            (Some(en), Some(vi)) => {
                // The context shifts the English claim both ways — a run of
                // English is what a sentence in English looks like, a run of
                // Vietnamese makes English less likely — and it only ever
                // *adds* to the Vietnamese claim, because the Vietnamese
                // reading is the one the engine already has and the person
                // meant it until something says otherwise.
                let lean = context.lean() * self.tuning.context_pull;
                let vietnamese_pull = if lean < 0.0 { -lean } else { 0.0 };
                let english_score = en + keys_tc + lean;
                let common = if vi >= self.tuning.common_from {
                    self.tuning.common_bonus
                } else {
                    0.0
                };
                let vietnamese_score = vi + composed_tc + common + vietnamese_pull;
                let diff = vietnamese_score - english_score;
                let choice = if diff > 0.0 {
                    Choice::Vietnamese
                } else {
                    Choice::AsTyped
                };
                Decision {
                    choice,
                    sure: surety(diff.abs(), 300.0),
                }
            }
        }
    }

    /// The frequency the Vietnamese reading of `composed` can expect.
    ///
    /// The exact spelled syllable first; then its tone-stripped family, because
    /// the corpus lists one spelling per syllable and a person may type another
    /// tone; then the floor for a spelling that is possible but unseen.
    fn vietnamese(&self, composed: &str) -> Option<f32> {
        let exact = self.lex.vi.get(composed);
        let family = self
            .lex
            .syllable
            .get(&syllable::strip_tone(composed))
            .map(|f| f32::from(f) - self.tuning.family_penalty)
            .filter(|f| *f > self.tuning.unseen);
        exact
            .map(f32::from)
            .or(family)
            .or_else(|| syllable::is_syllable(composed).then_some(self.tuning.unseen))
    }

    /// Is `word` a teencode form (any kind)? The caller may keep it as typed.
    pub fn is_teencode(&self, word: &str) -> bool {
        self.lex.teencode.get(&word.to_lowercase()).is_some()
    }

    /// Remember that the person flipped this word: the next time the keys come
    /// up, take this choice without asking. The caller stores nothing; this
    /// table is the store, and it never touches a file.
    pub fn learn(&mut self, keys: &str, choice: Choice) {
        self.flips.insert(keys.to_lowercase(), choice);
    }

    /// Forget the flip for this word.
    pub fn forget(&mut self, keys: &str) {
        self.flips.remove(&keys.to_lowercase());
    }

    /// The flips remembered so far, for showing them or saving them.
    pub fn flips(&self) -> impl Iterator<Item = (&str, Choice)> {
        self.flips.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// The English score of a word: `100 * ln(occurrences per million)`.
    pub fn english_freq(&self, word: &str) -> Option<f32> {
        self.lex.en.get(&word.to_lowercase()).map(f32::from)
    }

    /// The Vietnamese frequency of a spelling.
    pub fn vietnamese_freq(&self, word: &str) -> Option<f32> {
        self.vietnamese(&word.to_lowercase())
    }

    /// Number of English forms embedded.
    pub fn english_forms(&self) -> usize {
        self.lex.en.len()
    }

    /// Number of Vietnamese forms embedded.
    pub fn vietnamese_forms(&self) -> usize {
        self.lex.vi.len()
    }

    /// Number of teencode forms embedded.
    pub fn teencode_forms(&self) -> usize {
        self.lex.teencode.len()
    }
}

/// A decision of "the keys stay": raw keys, or no visible change at all.
fn as_typed(sure: f32) -> Decision {
    Decision {
        choice: Choice::AsTyped,
        sure,
    }
}

fn surety(diff: f32, scale: f32) -> f32 {
    (1.0 / (1.0 + (-diff / scale).exp())).clamp(0.0, 1.0)
}
