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
//! # The method
//!
//! The reading of the *keys* depends on how the person's method lets them write
//! a mark, and the caller says which one it is ([`Smart::set_method`]): Telex
//! puts the mark in letters (`as` is `á`, a doubled key undoes one, `zaajy` is
//! the chat form `zậy`), VNI puts it in digits (`a1` is `á`, `d9` is `đ`). Under
//! VNI a letter is only ever a letter, so there are two readings, not three, and
//! plain English — which the same keys spell under Telex — stays as typed:
//! `was`, `her`, `abusee`.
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
//! Five things, in order:
//!
//! 1. **A shape the lists cannot see.** An all-caps word whose keys carry no Telex
//!    modifier is a name or an acronym and keeps its capitals (`PR`, `API`,
//!    `APA`); `DD` is the Telex `đ`, so `DDL` is `ĐL`. Anything the engine could
//!    read as Vietnamese is weighed exactly as its lower-case twin (`VIEETJ` ->
//!    `VIỆT`, `CAR` -> `CẢ` like `car` -> `cả`). Twenty tech and office names
//!    keep their letters (`OS`, `UX`, `ERP`, `SAAS`, `ASAP`, `DDOS`…), and they
//!    yield to a sentence *written in capitals*, because `ĐÓ` is a word: `BIJ
//!    DDOS` is `BỊ ĐÓ` while `web bị DDOS` is the attack. `SEX`, `GIF` and `MAX`
//!    are not on that list: they are how `SẼ`, `GÌ` and `MÃ` are typed, and one
//!    capital word for emphasis must stay the word.
//! 2. **Chat spelling.** If one reading is a teencode form and the other is not,
//!    the form wins: `đc`, `bít`, `zậy`, `đẹpppp` are words people write, whatever
//!    the frequency lists say. The keys may also *name* a form the engine could not
//!    compose (`zaajy` -> `zậy`), and that is a reading of its own.
//! 3. **Can it be Vietnamese at all?** A composed spelling that no syllable could
//!    have is not a reading: the keys stay (`check`, `error`, `PR`). A word made by
//!    repeating its last letter is a reading when the word under the repeats is
//!    Vietnamese (`rồiii`, `dduowcjjj`).
//! 4. **The readings' frequencies** (`data/smart/lexicon`), with the English list's
//!    curated chat words lifted off its 0.01 floor, common Vietnamese syllables
//!    counted as the words they are, and a rare spelling at the list's edge not
//!    beating a word people use.
//! 5. **The sentence so far.** The lean shifts both sides: a run of English lifts
//!    the English reading *and* lowers the Vietnamese one; a run of Vietnamese
//!    lifts the Vietnamese reading without lowering English below its own weight.
//!    Ties keep Vietnamese, because the engine's reading is the one the person
//!    had on screen and did not object to.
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
//! off; the flip key calls [`Smart::learn_after`] with the opposite choice for the word
//! just decided, and [`Learned::forget`] drops it again. What was learned lives in
//! memory: writing it down is the caller's business ([`Learned::to_save`]).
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
//! | `RestoreIfInvalidWord` on (today's best) | 81.2% | 88.0% | 96.3% | 100% |
//! | this crate | **96.5%** | **99.3%** | **100%** | **99.78%** |
//! | oracle (keep whichever reading was wanted) | 99.5% | 100% | 98.8% | 100% |
//!
//! The settings were chosen on these sentences. On subtitle lines left out of the
//! pair counts (`data/smart/build_pairs.py`), each with a clashing word, 99.8% of
//! 3,000 Vietnamese and 99.0% of 2,741 English lines are fully right.
//!
//! The word before tells two readings apart (`the car`, `cả tối`), and so does the
//! word after for a word with nothing before it ([`Smart::decide_again`]): that one
//! took the English lines from 96.2% to 99.0%. Letting the word after vote on the
//! *language* was measured first and cost more than it gave, because Vietnamese
//! borrows words (`Box này`); it votes only when it is a word nobody borrows.
//!
//! An English word is weighed twice: as English, and as a word Vietnamese borrows
//! (`borrowed.tsv`), by its frequency and neighbours in Vietnamese text. On 90
//! sentences written for it, half wanting `hero`, `bar`, `reset` and half wanting
//! `hẻo`, `bả`, `rết`, that took the first half from 53% to 91% right and left the
//! second at 44 of 45.
//!
//! VNI has its own line, because its letters *are* letters ([`Method::Vni`]): with
//! the method set, 99.9% of sentences and 99.8% of mixed ones are fully right,
//! 100% of English, teencode and Vietnamese words — against 99.4% of mixed for the
//! engine's own restore. The class this fixes is the one that only shows outside
//! the corpus: every word of an English dictionary typed as its own letters comes
//! back unchanged, 0 of 234,289 (`--dict`); read as Telex keys, 571 of the same
//! dictionary change, 564 of them losing a doubled letter (`abusee` -> `abuse`).
//!
//! One decision costs 1.2 µs in release on this machine, measured at low load
//! (200,000 calls, mixed words, one loaded table). The number only means anything
//! on a quiet machine: the same run reports 4-25 µs while other builds share the
//! CPU, so compare timings taken together and nothing else. The embedded list is 1.7 MB of read-only data; the
//! index on top of it is ~350 KB of heap, built in one pass at [`Smart::new`].
//!
//! # The three readings, and the classes people report
//!
//! The choice is not binary. A third reading is what the person's *own* key
//! repeated takes away: people press the mark key twice to undo it, so `tesst`
//! must read `test` and `passs` must read `pass`. That is a whole extra reading —
//! neither the composed Vietnamese nor the keys — so [`Choice::Undone`] carries
//! its text, and the tests generate the class from the English word list: every
//! word with a Telex key letter doubled at the end reads as the word.
//!
//! The four classes the coordinator reported (`PROBLEMS.md` §C) all pass, in
//! their own list and as the whole-sentence cases:
//!
//! | class | what it is | reads |
//! |---|---|---|
//! | C1 | a doubled key undoes the mark | `tesst` -> `test`, `passs` -> `pass` |
//! | C2 | a word the list barely knows keeps its English | `quest`, `momo`, `test` |
//! | C3 | a stretched chat word keeps its marks and repeats | `roofiii` -> `rồiii`, `dduowcjjj` -> `đượcjj` |
//! | C4 | chat spelling the engine cannot compose, and names | `zaajy` -> `zậy`, `dzaayj` -> `dzậy`, `DDL` -> `ĐL` |
//!
//! # Real typing the dev set does not contain
//!
//! `data/smart/eval/dev.tsv` has one word per chunk, no numbers and no `x`
//! syllables, so the dev score cannot see these; they are tests instead, and all
//! of them are fixed:
//!
//! * **The undo after a pause.** The third reading is the keys with one letter of
//!   a doubled pair deleted, in the case they were typed: `tesst` -> `test`, `boxx` -> `box`, `armss` ->
//!   `arms`, `gaspss` -> `gasps`, `Thiss` -> `This`, `TESST` -> `TEST`. Of 604
//!   generated cases from the English
//!   list (`--doubled`), 595 show the word and 9 keep the keys — and all 9 are
//!   cases where the keys are themselves a listed English word or name (`herr`,
//!   `hiss`, `carr`, `farr`, `barr`, `starr`, `alexx`, `caress`, `wolff`), which
//!   is the right reading, not a miss.
//! * **A number before a word.** A number, a code or a name is evidence for
//!   neither language, so it does not lean the sentence: the lean after `3` is
//!   exactly `0.0`, and `sachs`, `its`, `max` decide the same with and without
//!   numbers in front of them.
//! * **`x` syllables.** `x` was missing from the onset list, so `xân`, `xuốt`,
//!   `xoèn`, `xễng`, `xáu`, `xút`, `xụt`, `xất` fell back to raw keys; `oeo` was
//!   missing from the open-only nuclei too.
//! * **`đ` and its fragments.** `dd` -> `đ`, `ddt` -> `đt`, `ddc` -> `đc`,
//!   `ddaws` -> `đắ`, while `DDOS` stays `DDOS` and `dodge` stays `dodge`.
//! * **Vietnamese written in capitals.** `VIỆT`, `THÔNG BÁO TUYỂN DỤNG NHÂN
//!   VIÊN`, `HÀ NỘI`, `HỢP ĐỒNG ĐĂNG KÝ`. An all-caps word is only an acronym
//!   when nobody typed Telex into it: the keys carry no doubled letter and no
//!   final tone key (`PR`, `API`, `SDK`, `APA`), or the word is one of the
//!   acronyms named in the crate's acronym list (`DDOS`, which is letter for
//!   letter `ĐÓ`, and the tech names below).
//!   Everything else gets the weighing of its lower-case twin, and the
//!   composition already carries the capitals. Twenty tech and office names keep
//!   their letters instead (`OS`, `UX`, `ERP`, `SAAS`, `ASAP`, `DDOS`…), because
//!   Telex would turn them into words nobody means; they yield to a sentence
//!   *written in capitals* (`BIJ DDOS` is `BỊ ĐÓ`), which is tested on the last
//!   four words — a name in capitals (`bij VNG OS`) is not a sentence in capitals,
//!   and a digit or a one-letter word does not break one (`NGÀY 5 THÁNG 6 Ở ĐÓ`).
//!   `SEX`, `GIF` and `MAX` are deliberately not on that list: they are how
//!   `SẼ`, `GÌ` and `MÃ` are typed, and one capital word for emphasis is normal
//!   Vietnamese.
//!
//!   Of 7,347 listed syllables typed in capitals (`--caps`), 4 do not come back
//!   as the capitalised lower-case answer — `ddos`, `var`, `dos`, `ups`, 1.0% of
//!   running Vietnamese typed alone. Whole sentences typed in capitals
//!   (`--capsent`): **6 words are right in lower case and wrong in capitals, in 8
//!   of 950 sentences** (and 2 differ the other way), against 32 before this
//!   rule. They are `BEEN`, `CAR`, `MONS`, `ZOO` and `DDOS` twice: an unmarked
//!   capital word whose lower-case twin wins on the sentence's lean, and a named
//!   acronym where the sentence has not leaned yet (`lean == 0`). The same rule
//!   costs one English word in the lower-case run (`CI` leans Vietnamese,
//!   because `ci` is in the Vietnamese list) — 2235 -> 2234.
//! * **Case in every correction.** `Thiss` -> `This`, `WEEN` -> `WÊN`, `Ween` ->
//!   `Wên`: a reading built from the keys takes the capitals they were typed in.
//! * **Stretched words at any length.** `đẹp` stretched to three, four, six or
//!   eight `p`s keeps its marks, because the word may take one letter of the run
//!   as its own last letter.
//!
//! # Known failure
//!
//! `Nginx` (and `nginx`) reads `Ngĩn`. The keys are in neither list, and the
//! composition is a syllable the inventory has never written but the spelling
//! allows, which is the same shape as a real Vietnamese word the subtitle list
//! misses — so the shape alone cannot tell a server name from a syllable. It is
//! recorded rather than special-cased: a rule strong enough to reject `Ngĩn`
//! would also reject `xoèn`, `xân` and the rest of the possible-but-unwritten
//! syllables the corpus needs. What *is* fixed is that it is no longer counted as
//! evidence for Vietnamese: its lean is `0.0`.
//!
//! A mixed-case name inside a sentence written in capitals still blocks the
//! capitals signal — `CHUYỂN ĐẾN iPhone Ở DDOS` keeps `DDOS` where `ĐÓ` was
//! meant. The signal is "the remembered words have no lower-case letter", and
//! `iPhone` has one. Accepted rather than special-cased: a rule that ignored
//! mixed-case names would make `bị iPhone DDOS` read `ĐÓ`.
//!
//! # What still fails on dev
//!
//! 44 of 660 mixed sentences and 17 Vietnamese words (99.71%). The causes are
//! *not* one shape, and an earlier version of this note got two of them wrong:
//!
//! * **The word is much more frequent in English.** `been` (dev-0242, dev-0265)
//!   is 1744.75 in the English list against `bên` at 736.74, so it wins on its
//!   own weight even with no sentence at all — the Vietnamese ranking is not the
//!   problem, `bên` ranks 236th of 7,385. `queen` (dev-0290) is the lean: `Support
//!   queen ward` starts with an English word, and `queen` at 73.10 beats `quên`
//!   at 358.80 only once the sentence lifts English. A word whose keys are a
//!   *chat form* typed unchanged used to lean the wrong way and made this class
//!   worse; that is fixed (`ak`, `tui` now lean Vietnamese), which recovered
//!   `quên` outside the gaming rows.
//! * **The Vietnamese word is genuinely rare.** `bún` is 0.53 and `móp` 0.34
//!   against `buns` 3.72 and `mops` 0.35, so `buns` (dev-0081, dev-0348) and
//!   `mops` lose on the numbers, not on a rule.
//! * **One-word sentences.** Most of the rest are the `ambiguous` category's
//!   single word (`gas` -> `gas`, `Box` -> `Bõ`, `As` -> `Á`), where the English
//!   word is the only thing the sentence says.
//!
//! The list is one command:
//! `cargo run --release -p gokeys-smart --example smart_eval -- --mode smart --verbose 400`.
//! Most are the `ambiguous` category's one-word sentences (`Box` for `Bõ`), where
//! the English word is the only thing the sentence says.
//!
#![deny(missing_docs)]

mod learned;
mod lexicon;
mod syllable;

pub use learned::{may_be_saved, Correction, Learned, LearnedWord};
use lexicon::Lexicon;
use serde::{Deserialize, Serialize};

/// Which reading of the word stays on screen.
///
/// Three states, not two. The third is what the field shows when the *person*
/// undid a mark by pressing its key twice — `tesst` becomes `test`, `passs`
/// becomes `pass` — which is neither the Vietnamese reading the engine composed
/// nor the keys as typed. It is a whole extra reading, and the one that settles
/// the words people complain about most: a doubled key is a habit, not an
/// English word, so its result has to be available.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Choice {
    /// Keep the composed Vietnamese word (`tiếng`).
    Vietnamese,
    /// Put the keys back as typed (`test`, `PR`, `ko`).
    AsTyped,
    /// Keep what the undo left on screen (`test` from `tesst`). Callers read the
    /// text from [`Typed::undone`]; when that is `None` this choice is not
    /// offered and never returned.
    ///
    /// Never returned under [`Method::Vni`]: the second letter of a doubled pair
    /// is a letter there, not the undo of a mark.
    Undone,
}

/// The readings of one word, as they sit at the break.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Typed {
    /// The keys the person pressed for this word, in order (`tieengs`).
    pub keys: String,
    /// What the engine has on screen for it (`tiếng`).
    pub composed: String,
    /// What is on screen *after the person undid a mark*, when the last key
    /// repeated the one before it and took a mark away (`tesst` -> `test`).
    ///
    /// The caller fills it once per word with what the field showed one press
    /// ago, or leaves it empty: without it the third reading is still found by
    /// deleting a doubled letter, just less exactly.
    pub undone: Option<String>,
}

/// The answer for one word.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// Which reading stays.
    pub choice: Choice,
    /// How sure, `0.0..=1.0`. Below `0.5` the score was against the choice.
    pub sure: f32,
    /// The exact text to show, when it is neither [`Typed::composed`] nor
    /// [`Typed::keys`]: the undo's result (`test` for `tesst`) and a chat form
    /// the engine could not compose (`zậy` for `zaajy`). `None` means "the text
    /// the choice names".
    pub text: Option<String>,
    /// Whether this word says anything about the sentence's language. A number
    /// (`3`), a code (`h3`) or a name neither list knows (`Nginx`) is evidence
    /// for neither, and [`Context::record`] must not lean the sentence on it.
    pub evidence: bool,
}

impl Decision {
    /// A decision the frequency tables left no doubt about.
    pub const CERTAIN: f32 = 1.0;

    /// The text to put on screen, given what is there now.
    pub fn text<'a>(&'a self, word: &'a Typed) -> Option<&'a str> {
        if let Some(text) = &self.text {
            return Some(text);
        }
        match self.choice {
            Choice::Vietnamese => Some(&word.composed),
            Choice::AsTyped => Some(&word.keys),
            Choice::Undone => None,
        }
    }
}

/// How many decided words of the sentence the decision looks at.
pub const CONTEXT_WORDS: usize = 4;

/// How much agreed-on words are needed before the context counts fully: one word
/// that is sure of its language leans two thirds, four lean eight ninths. A
/// borrowed word is not sure of it (`BORROWED`), so it hardly leans at all.
const CONTEXT_MASS: f32 = 0.5;

#[derive(Clone, Debug)]
struct Post {
    keys: String,
    /// What the field shows for it, lower case; empty when the caller did not say.
    shown: String,
    choice: Choice,
    sure: f32,
    /// Whether this word says anything about the sentence's language. A number
    /// (`3`), a code (`h3`), a name no list knows (`Nginx`) is evidence for
    /// neither Vietnamese nor English, so it must not move the lean.
    evidence: bool,
    /// Whether this word was typed without any lower-case letter. It is the tell
    /// that separates a sentence *written in capitals* (`ANH EM BÊN NHAU`, where
    /// `DDOS` is `ĐÓ`) from a lower-case sentence that mentions a word in capitals
    /// (`web bị DDOS`, where `DDOS` is the attack). A digit and a one-letter word
    /// count as capitals, so `NGÀY 5 THÁNG 6 Ở ĐÓ` stays one sentence.
    caps: bool,
    /// Whether it started with a capital letter.
    capital: bool,
    /// Whether a mark other than a comma follows it: a quote or a colon may start
    /// a sentence of its own.
    closed: bool,
}

/// The last few decided words of the sentence, and what was decided for them.
///
/// The caller owns this and clears it at the end of a sentence: a sentence is
/// the unit the language lives in, and a new one starts with no lean.
#[derive(Clone, Debug, Default)]
pub struct Context {
    posts: [Option<Post>; CONTEXT_WORDS],
    len: usize,
    /// The next word goes on with a path, an address or a name of code (`/var`,
    /// `@nerf`, `user_this`), which is never written with marks.
    code: bool,
    /// A word or a number stands right before the caret.
    touching: bool,
    /// The next word goes on with a name or an English word, after a hyphen
    /// (`Scooby-Doo`).
    hyphened: bool,
}

impl Context {
    /// An empty context: the sentence has just started.
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget every word (the sentence ended, or the caret moved elsewhere).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Remember the decision for one word.
    pub fn record(&mut self, keys: &str, decision: Decision) {
        let evidence = decision.evidence;
        self.record_with(keys, decision, evidence);
    }

    /// Remember a word the caller knows the language of — or knows it says
    /// nothing about it (`evidence == false`: a number, a code, a name).
    pub fn record_with(&mut self, keys: &str, decision: Decision, evidence: bool) {
        self.touching = true;
        self.hyphened = false;
        if self.len == CONTEXT_WORDS {
            self.posts.rotate_left(1);
            self.len -= 1;
        }
        self.posts[self.len] = Some(Post {
            keys: keys.to_lowercase(),
            shown: match (decision.text, decision.choice) {
                (Some(text), _) => text.to_lowercase(),
                (None, Choice::AsTyped) => keys.to_lowercase(),
                (None, _) => String::new(),
            },
            choice: decision.choice,
            sure: decision.sure.clamp(0.0, 1.0),
            evidence,
            // A word breaks a sentence written in capitals only if it has a
            // lower-case letter. A digit (`5`) and a one-letter word (`Y`, `A`)
            // do not, and must not stop `DDOS` being `ĐÓ`.
            caps: !keys.chars().any(char::is_lowercase),
            capital: keys.starts_with(char::is_uppercase),
            closed: false,
        });
        self.len += 1;
    }

    /// Remember the decision for a word whose two readings the caller has. This
    /// is the one to use while typing: the next word is also judged by the text
    /// it follows, which the keys alone do not tell.
    pub fn record_word(&mut self, word: &Typed, mut decision: Decision) {
        decision.text = decision.text(word).map(str::to_owned);
        self.record(&word.keys, decision);
    }

    /// What was typed right after the last word: two words are neighbours only
    /// across a space, so a mark between them parts them.
    pub fn separated_by(&mut self, text: &str) {
        self.code = match text {
            "_" | "@" => true,
            // `/var`, and not `và/hoặc` or `100/cái`.
            "/" => self.code || !self.touching,
            "." | "-" => self.code,
            _ => false,
        };
        self.hyphened = text == "-" && self.touching && self.after_as_typed();
        self.touching = false;
        if text.chars().all(char::is_whitespace) {
            return;
        }
        if let Some(post) = self.posts[..self.len].last_mut().and_then(Option::as_mut) {
            post.shown.clear();
            post.closed |= text.trim() != ",";
        }
    }

    /// The line ended. The sentence may go on, but the next word has no neighbour: the
    /// last one may have been a command, or a password.
    pub fn new_line(&mut self) {
        self.code = false;
        self.hyphened = false;
        self.touching = false;
        if let Some(post) = self.posts[..self.len].last_mut().and_then(Option::as_mut) {
            post.shown.clear();
        }
    }

    /// The text of the word before the one being decided; empty when there is
    /// none or it is not known.
    pub fn previous(&self) -> &str {
        let last = self.posts[..self.len].last().and_then(Option::as_ref);
        last.map_or("", |post| &post.shown)
    }

    /// Was the word before left as the keys spell it?
    fn after_as_typed(&self) -> bool {
        let last = self.posts[..self.len].last().and_then(Option::as_ref);
        last.is_some_and(|post| post.choice == Choice::AsTyped)
    }

    /// Is the word before one of a Vietnamese sentence, and no name?
    fn after_vietnamese(&self) -> bool {
        let last = self.posts[..self.len].last().and_then(Option::as_ref);
        last.is_some_and(|post| post.choice == Choice::Vietnamese && post.evidence && !post.capital)
    }

    /// A digit was typed: a mark after it stands right beside it.
    pub fn digit(&mut self) {
        self.touching = true;
    }

    /// The word before, unless the sentence starts here or may start here.
    fn sentence_goes_on(&self) -> Option<&Post> {
        let last = self.posts[..self.len].last().and_then(Option::as_ref);
        last.filter(|post| !post.closed)
    }

    /// Remember a word, working out from both readings whether it is evidence:
    /// a number or a code (`3`, `h3`) says nothing about the sentence's language.
    pub fn record_checked(&mut self, smart: &Smart, keys: &str, decision: Decision) {
        let evidence = smart.is_evidence(keys);
        self.record_with(keys, decision, evidence);
    }

    /// Are the words remembered so far all capitals? That is what separates a
    /// sentence *written in capitals* (`BIJ DDOS`, where `ĐÓ` is the word) from a
    /// lower-case sentence that happens to contain capitals — a name (`bij VNG
    /// OS`) or the attack (`web bị DDOS`). One word is not enough: an acronym in
    /// capitals is a name the sentence mentions, and the sentence's voice is the
    /// words around it.
    ///
    /// The memory is [`CONTEXT_WORDS`], so this is the last four words, not the
    /// whole sentence: a lower-case word five places back is forgotten. A
    /// mixed-case name is a known limit — `CHUYỂN ĐẾN iPhone` blocks it.
    fn sentence_in_capitals(&self) -> bool {
        self.posts[..self.len]
            .iter()
            .flatten()
            .all(|post| post.caps)
    }

    /// How English the sentence looks: `+1.0` all English, `-1.0` all
    /// Vietnamese, `0.0` nothing known. Weighted by each decision's surety and
    /// by recency.
    pub fn lean(&self) -> f32 {
        let mut english = 0.0;
        let mut total = 0.0;
        if self.posts[..self.len].iter().flatten().all(|p| !p.evidence) {
            return 0.0;
        }
        for (i, post) in self.posts[..self.len].iter().enumerate() {
            let Some(post) = post else { continue };
            if !post.evidence {
                continue;
            }
            // The nearest word counts most; older ones still shape the sentence.
            let recency = 0.4 + 0.6 * (i + 1) as f32 / self.len as f32;
            let weight = post.sure * recency;
            total += weight;
            // `AsTyped` and `Undone` are both English readings: the undo restores
            // an English word (`tesst` -> `test`), so counting it as Vietnamese
            // would lean a sentence the wrong way.
            if matches!(post.choice, Choice::AsTyped | Choice::Undone) {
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
/// * `curated_floor` / `curated_score` — the English list's curated chat words
///   sit at a 0.01 floor and are lifted to a real word's weight.
/// * `context_pull` — how far the last few decided words can swing one word. It
///   is the whole difference between `test` inside a sentence of English and
///   `tét` inside a sentence of Vietnamese.
/// * `common_from` / `common_bonus` — a Vietnamese syllable at the head of the
///   inventory is a word people write, not a spelling seen once.
/// * `rare_below` — how low a Vietnamese spelling must score before an English
///   word the list has in use may take its place.
/// * `undo_penalty`, `undo_ceiling` — the reading a doubled key undoes, and when
///   a real Vietnamese word refuses to be undone at all.
/// * `repeat_penalty` — what a stretched word's extra repeats cost.
/// * `family_penalty` — what reading through the tone family costs.
/// * `teencode_pull` — what a chat form is worth.
/// * `unseen` — what a spelling that is possible but never written is worth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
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
    /// What each extra repeat of the last letter costs, for a stretched word
    /// (`rồiii`, `vânggg`, `đượcjj`). The repeats are the point, so this is small.
    pub repeat_penalty: f32,
    /// What reading the undo costs. The undone reading deletes a letter, so it
    /// has to be at least as good as the others to be worth it, and being a
    /// *word* where the keys are not is usually enough on its own.
    pub undo_penalty: f32,
    /// A Vietnamese syllable scoring below this is a spelling seen once in the
    /// subtitles (`môm` at -189, `quét`'s `quêu` at -600), not a word people
    /// write, and it does not beat an English word the list has in real use.
    /// Above it the syllable is defended: `cót` at -18 keeps its ground next to
    /// `cots`, and every common syllable is far above it.
    pub rare_below: f32,
    /// The score a Vietnamese reading needs before the sentence's Vietnamese
    /// support reaches it. `0.0` pays every reading that is a word at all.
    pub lift_from: f32,
    /// Above this, the composed text is a Vietnamese word worth defending, so a
    /// doubled letter in the keys is taken as part of the spelling (`theem` is
    /// `thêm`, not `them`) instead of as an undo. Below it the composition is
    /// noise (`tést`, `thê`) and the undo may claim the word. Only a doubled
    /// word ever reaches this rule, so rare-but-real syllables typed once are
    /// untouched.
    pub undo_ceiling: f32,
    /// How much of what the previous word says about this one is believed.
    pub pair_pull: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            curated_floor: -300.0,
            curated_score: 400.0,
            context_pull: 1800.0,
            unseen: -600.0,
            common_from: 700.0,
            common_bonus: 450.0,
            family_penalty: 100.0,
            teencode_pull: 300.0,
            repeat_penalty: 40.0,
            undo_penalty: 0.0,
            undo_ceiling: 200.0,
            rare_below: -20.0,
            lift_from: 0.0,
            pair_pull: 1.5,
        }
    }
}

/// From here up an English word is one people write every day. Of the pairs in
/// the list that differ by a doubled last key, only `off` and `ass` are above it
/// while their single form (`of`, `as`) is more common still.
const EVERYDAY: f32 = 300.0;

/// An English word this frequent is part of the language's frame (`she`, `have`)
/// and says in full that the sentence is English. One below `BORROWED_BELOW` is as
/// easily a word Vietnamese borrowed, and says only `BORROWED` of that.
const ENGLISH_FROM: f32 = 750.0;
const BORROWED_BELOW: f32 = 500.0;
const BORROWED: f32 = 0.05;

/// Everyday English words that Vietnamese says all day too: `Thế ok`, `Đi show`,
/// `Đi be` (the ride app).
const SHARED: [&str; 11] = [
    "ah", "be", "hello", "hey", "huh", "oh", "ok", "okay", "show", "uh", "yeah",
];

/// The one everyday English word that people leave at the end of a Vietnamese sentence
/// (`không biết how`) and whose twin `hơ` is rare. The others with a rare twin (`is`,
/// `his`, `of`) never end one.
const HOW: &str = "how";

/// What ends the name of a file or a site. Nothing here is a Vietnamese word, or an
/// English one that starts a sentence.
const EXTENSIONS: [&str; 46] = [
    "apk", "bat", "cfg", "com", "conf", "cpp", "css", "csv", "dll", "dmg", "doc", "docx", "env",
    "exe", "gif", "html", "ini", "io", "iso", "java", "jpeg", "jpg", "js", "json", "jsx", "md",
    "mov", "net", "org", "pdf", "php", "png", "ppt", "pptx", "py", "rar", "rs", "sql", "svg",
    "toml", "ts", "tsx", "txt", "xlsx", "yml", "zip",
];

/// An English word this far above its Vietnamese reading is never that one: `is`
/// is not `í` and `was` is not `ứa`, while `to`, `in` and `no` are words in both.
const NEVER_VIETNAMESE: f32 = 470.0;

/// From here up (once per million) an English entry is a word, not a rare name.
const IN_USE: f32 = 0.0;

/// What it costs a Vietnamese reading that one tone key set and another replaced:
/// `nerf` is `nè` only for someone who took `nẻ` back, about one time in thirty.
const REPLACED_TONE: f32 = 350.0;

/// An English word this far above a rare Vietnamese one is about seven times as
/// common.
const OUTNUMBERED: f32 = 200.0;

/// How far below `Tuning::common_from` a Vietnamese syllable still earns part of
/// the common bonus.
const COMMON_RAMP: f32 = 100.0;

/// Which keys the person's method adds to the letters.
///
/// This is the crate's own copy of the engine's method, because the decision
/// depends on no crate: Telex is [`Method::Telex`], and the two simple Telex
/// methods read their letters the same way, so they are Telex here too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Method {
    /// Marks written with letters: `as` is `á`, `dd` is `đ`, `ss` undoes one.
    #[default]
    Telex,
    /// Marks written with digits: `a1` is `á`, `d9` is `đ`. Letters are letters.
    Vni,
}

/// What is known to come after the word being decided.
#[derive(Clone, Copy)]
enum After<'a> {
    Unknown,
    Apostrophe,
    Hyphen,
    Code,
    Word(&'a Typed),
}

/// The word decider.
pub struct Smart {
    lex: Lexicon,
    /// Flips since the app started, wherever they were made. Never saved.
    session: Learned,
    /// What may be saved.
    learned: Learned,
    tuning: Tuning,
    method: Method,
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
            session: Learned::default(),
            learned: Learned::default(),
            tuning: Tuning::default(),
            method: Method::Telex,
        }
    }

    /// Load for a method other than the default Telex.
    pub fn with_method(method: Method) -> Self {
        let mut smart = Self::new();
        smart.method = method;
        smart
    }

    /// The method the keys are read with.
    pub fn method(&self) -> Method {
        self.method
    }

    /// Read the keys with this method. The caller sets it whenever the engine's
    /// own method changes — the keys of one word are read one way, and the
    /// decision is wrong if it reads them the other way (`was` is `ứa` under
    /// Telex and `was` under VNI).
    pub fn set_method(&mut self, method: Method) {
        self.method = method;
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
    ///
    /// Three readings are scored on one scale — the log-frequency of the words
    /// they spell — and the best wins:
    ///
    /// * **Vietnamese**, the text the engine composed, when a syllable could be
    ///   spelled that way (or it is a stretched word);
    /// * **As typed**, the keys, when they spell an English word (or a teencode
    ///   form, or nothing at all);
    /// * **Undone**, the keys with one letter of a repeated pair deleted, when
    ///   that spells an English word: `tesst` -> `test`, `thee` -> `the`. Under
    ///   [`Method::Vni`] this reading does not exist, and the chat form read out
    ///   of the keys (`zaajy` -> `zậy`) does not either: a doubled letter is a
    ///   letter, and a mark is a digit.
    ///
    /// Ties go to Vietnamese, because the engine's reading is the one the person
    /// had on screen and did not object to.
    pub fn decide(&self, word: &Typed, context: &Context) -> Decision {
        self.decide_with(word, context, After::Unknown)
    }

    /// Decide a word that the mark `mark` ends. An English word goes on after an
    /// apostrophe (`there's`) and a name of code after `_` or `@` (`car_id`); no
    /// Vietnamese word does.
    pub fn decide_before(&self, word: &Typed, context: &Context, mark: &str) -> Decision {
        let after = match mark {
            "'" | "’" => After::Apostrophe,
            "-" => After::Hyphen,
            "_" | "@" => After::Code,
            _ => After::Unknown,
        };
        self.decide_with(word, context, after)
    }

    /// Decide a word again now that the word after it is known; `None` when the
    /// answer stands.
    ///
    /// `before` is the context the word was first decided in, and `next` the word
    /// after it. A word with nothing before it is asked again: `thí` and `this` are
    /// equally good first words, and only one of them is followed by `sinh`. So is one
    /// after an English word or a name (`Monica did it`), and one that is hardly ever
    /// the Vietnamese word (`không hiểu how to`). Everywhere else the word before has
    /// already told them apart, and a field that changes behind the caret has to be
    /// worth it.
    pub fn decide_again(&self, word: &Typed, before: &Context, next: &Typed) -> Option<Decision> {
        let open = before.previous().is_empty()
            || before.after_as_typed()
            || self.goes_on_in_english(word, next)
            || word.keys.to_lowercase() == HOW;
        if !open {
            return None;
        }
        let first = self.decide(word, before);
        let again = self.decide_with(word, before, After::Word(next));
        (again.text(word) != first.text(word)).then_some(again)
    }

    /// Decide a word again when a dot and `next` follow it: `car` before `.jpg` is the
    /// name of a file, which is never written with marks. `None` when the answer stands.
    pub fn decide_file(&self, word: &Typed, before: &Context, next: &Typed) -> Option<Decision> {
        if !EXTENSIONS.contains(&next.keys.to_lowercase().as_str())
            || self.everyday_vietnamese(word)
            || self.decide(word, before).text(word) == Some(&word.keys)
        {
            return None;
        }
        Some(Decision {
            evidence: false,
            ..keep_keys(Decision::CERTAIN)
        })
    }

    /// An everyday Vietnamese word whose keys are no English one.
    fn everyday_vietnamese(&self, word: &Typed) -> bool {
        let keys = word.keys.to_lowercase();
        // `/var` is a path, though no list has the word.
        keys != "var"
            && self.english(&keys).is_none()
            && self
                .vietnamese_freq(&word.composed)
                .is_some_and(|vi| vi >= EVERYDAY)
    }

    fn decide_with(&self, word: &Typed, context: &Context, after: After) -> Decision {
        // `Wi-Fi`, and not the rare `ưi`.
        let no_word = matches!(after, After::Hyphen)
            && self.english(&word.keys.to_lowercase()).is_some()
            && !self.is_teencode(&word.composed)
            && self
                .vietnamese(&word.composed.to_lowercase())
                .is_none_or(|vi| vi < EVERYDAY);
        // `nam /nữ` is a slash in the wrong place, not a path.
        let spelled = context.code || context.hyphened || matches!(after, After::Code);
        if no_word || spelled && !self.everyday_vietnamese(word) {
            return Decision {
                evidence: false,
                ..keep_keys(Decision::CERTAIN)
            };
        }
        let mut decision = self.decide_inner(word, context, after);
        // A chat form typed and shown unchanged is Vietnamese, whatever the
        // engine did: `ak` is `à`, `tui` is `tôi`. The reading is `AsTyped` only
        // because nothing had to be converted, and letting that stand would tell
        // the sentence's lean the opposite of the truth — which is how `quên`
        // became `queen` after `ak tui`.
        if decision.choice == Choice::AsTyped
            && decision.text.is_none()
            && word.keys.to_lowercase() == word.composed.to_lowercase()
            && self.is_teencode(&word.composed)
        {
            decision.choice = Choice::Vietnamese;
        }
        let shown = decision.text(word).unwrap_or(&word.composed).to_string();
        decision.evidence = self.evidence_shown(&word.keys, &word.composed, &shown);
        // Vietnamese borrows nouns all day (`meeting cả buổi sáng`, `cloud bên
        // mình`) and never borrows `the` or `she`: the more everyday the English
        // word, the more it says that the sentence is English.
        if matches!(decision.choice, Choice::AsTyped | Choice::Undone) {
            let freq = self.english(&shown.to_lowercase()).unwrap_or(0.0);
            decision.sure *= everyday_english(freq).max(BORROWED);
            // `Angie's` is a word of an English sentence whoever Angie is.
            if matches!(after, After::Apostrophe) {
                decision.sure = Decision::CERTAIN;
                decision.evidence = true;
            }
        }
        decision
    }

    /// Is this a name inside a sentence: `ở Los`, `này, Max`, `iPhone 15 Pro Max`?
    /// The first word of a sentence has its capital anyway, and so has every word
    /// of a title (`Trung Tâm Mã Hoá`), so a capital there says nothing.
    fn is_a_name(&self, word: &Typed, keys: &str, context: &Context) -> bool {
        let Some(previous) = context.sentence_goes_on() else {
            return false;
        };
        // After a comma the text is not known, only the capital.
        let title = previous.capital
            && (previous.shown.is_empty() || self.vietnamese(&previous.shown).is_some());
        let one_capital = word.keys.starts_with(char::is_uppercase)
            && !word.keys.chars().skip(1).any(char::is_uppercase);
        one_capital && !title && self.lex.names.get(keys).is_some()
    }

    /// Which language the word after speaks for by itself, from -1 (Vietnamese:
    /// `cháo lòng`) to 1 (English: `did you` in full, `these people` nearly so). A
    /// word of both, or one Vietnamese borrows, settles nothing that the pairs do
    /// not.
    fn next_lean(&self, next: &Typed) -> f32 {
        let keys = next.keys.to_lowercase();
        // The Vietnamese list has these two only from lines left in English.
        if next.keys == "I" || keys == "the" {
            return 1.0;
        }
        if SHARED.contains(&keys.as_str()) {
            return 0.0;
        }
        let composed = next.composed.to_lowercase();
        let english = self.english(&keys).unwrap_or(self.tuning.unseen);
        let vietnamese = self.vietnamese(&composed).unwrap_or(f32::MIN);
        if composed != keys && vietnamese - english >= NEVER_VIETNAMESE {
            return -1.0;
        }
        if !self.only_english(&keys, &composed) {
            return 0.0;
        }
        everyday_english(english)
    }

    /// `books`: what follows `these`, and nothing Vietnamese borrows after `thế`.
    fn is_english_plural(&self, keys: &str) -> bool {
        keys.strip_suffix('s')
            .is_some_and(|one| one.len() > 2 && !one.ends_with('s') && self.english(one).is_some())
    }

    /// Are these keys so much more often the English word that they are never the
    /// Vietnamese one?
    fn only_english(&self, keys: &str, composed: &str) -> bool {
        let vietnamese = self.vietnamese(composed).unwrap_or(f32::MIN);
        self.english(keys)
            .is_some_and(|english| english - vietnamese >= NEVER_VIETNAMESE)
    }

    /// A word the Vietnamese list has and the English one does not.
    fn is_vietnamese_only(&self, word: &Typed) -> bool {
        self.lex.vi.get(&word.composed.to_lowercase()).is_some()
            && self.english(&word.keys.to_lowercase()).is_none()
    }

    /// Is this hardly ever the Vietnamese word, and followed by one that goes with the
    /// English one (`how to`)?
    fn goes_on_in_english(&self, word: &Typed, next: &Typed) -> bool {
        let (keys, next) = (word.keys.to_lowercase(), next.keys.to_lowercase());
        self.pair(&self.lex.en_pairs, &keys, &next) > 0.0
            && self.only_english(&keys, &word.composed.to_lowercase())
    }

    /// The decision itself, without the "is this word evidence at all" answer.
    fn decide_inner(&self, word: &Typed, context: &Context, after: After) -> Decision {
        let keys = word.keys.to_lowercase();
        let composed = word.composed.to_lowercase();
        // Under VNI a letter is a letter: the second of a doubled pair is not the
        // undo of a mark, and a chat form is never read out of the keys. Those
        // two readings are Telex's way of writing, not the word's.
        let letters_only = self.method == Method::Vni;

        let previous = context.previous();
        let said = self.session.said(previous, &keys);
        if let Some(said) = said.or_else(|| self.learned.correction(previous, &keys)) {
            // VNI has no undo reading, so a flip learned while reading Telex keys
            // and read back under VNI means what is left: the keys themselves.
            let choice = match said.choice {
                Choice::Undone if letters_only => Choice::AsTyped,
                other => other,
            };
            // A remembered `Undone` still has to carry the text to show, in this
            // word's own capitals: a caller that follows the choice with `Decision::text` would otherwise have nothing.
            let text = if choice == Choice::Undone {
                self.undone_candidate(word, &keys)
                    .or_else(|| Some(word.composed.clone()))
            } else {
                None
            };
            return Decision {
                choice,
                sure: Decision::CERTAIN,
                text,
                evidence: true,
            };
        }

        // Acronyms keep their capitals, with the one composition people expect
        // (`DDL` -> `ĐL`).
        // A word in capitals inside a lower-case sentence is the word, not the
        // sentence's voice: `web bị DDOS` mentions the attack, so the acronym must
        // not be read as `ĐÓ` because a Vietnamese word precedes it.
        let lean = if context.sentence_in_capitals() {
            context.lean()
        } else {
            0.0
        };
        if let Some(decision) = self.acronym(word, &keys, lean) {
            return decision;
        }
        // `dd` is `đ`, `ddt` is `đt`: a `đ` and letters is a Vietnamese fragment,
        // not an English word (the currency, `đt` for a phone, `đắk` in a place
        // name). Only when the keys really started with `dd` — `dodge` is not
        // `đoge` — or, under VNI, with the `d9` that writes the same `đ`.
        if composed != keys && keys.starts_with(self.d_key()) && self.is_d_word(&composed) {
            return Decision {
                choice: Choice::Vietnamese,
                sure: Decision::CERTAIN,
                text: None,
                evidence: true,
            };
        }

        if self.is_a_name(word, &keys, context) {
            return keep_keys(Decision::CERTAIN);
        }

        // The sentence, as one number: positive is English, negative Vietnamese.
        // An apostrophe says that it is English, and a word after that belongs to
        // one language says which.
        let frame = match after {
            After::Apostrophe => 1.0,
            // `is là động từ`: no neighbour makes `í` of `is`.
            After::Word(next)
                if keys == "these"
                    && self.is_english_plural(&next.keys.to_lowercase())
                    && self.next_lean(next) >= 0.0 =>
            {
                1.0
            }
            After::Word(next) => match self.next_lean(next) {
                lean if lean < 0.0 && self.only_english(&keys, &composed) => 0.0,
                lean => lean,
            },
            After::Unknown | After::Hyphen | After::Code => 0.0,
        };
        let lean = (context.lean() + frame / (1.0 + CONTEXT_MASS)) * self.tuning.context_pull;
        // The word after, in both of its readings: the pairs below ask whether
        // `thể` goes with `í` or `there` with `is`.
        let (next_composed, next_keys) = match after {
            After::Word(next) => (next.composed.to_lowercase(), next.keys.to_lowercase()),
            _ => Default::default(),
        };
        let sentence_lift = if lean < 0.0 { -lean } else { 0.0 };

        // Vietnamese: the composed text, reading through the tone family when the
        // exact spelling is not written, and keeping a stretched word.
        // A syllable nobody writes does not live off its tone family when the keys
        // are a word: `wax` is not `ữa`, however common `ưa` is.
        let unwritten = self.lex.vi.get(&composed).is_none()
            && !self.is_teencode(&composed)
            && self.english(&keys).is_some_and(|en| en >= IN_USE);
        let raw_vietnamese = self.vietnamese(&composed).map(|vi| {
            if unwritten {
                self.tuning.unseen
            } else if !letters_only && replaces_a_tone(&keys) {
                vi - REPLACED_TONE
            } else {
                vi
            }
        });
        // A rare Vietnamese word gives way to an English one that is far more
        // common (`tét` to `test`), not to one as rare as itself (`móp` to `mops`).
        // What the word before adds to each reading: `bên` after `phía`, `car`
        // after `the`.
        let previous = context.previous();
        let vi_pair = self.pair(&self.lex.vi_pairs, previous, &composed)
            + self.pair(&self.lex.vi_pairs, &composed, &next_composed);
        let en_pair = self.pair(&self.lex.en_pairs, previous, &keys)
            + self.pair(&self.lex.en_pairs, &keys, &next_keys);
        let outnumbered = match (self.english(&keys), raw_vietnamese) {
            (Some(en), Some(vi)) => en + en_pair - vi - vi_pair >= OUTNUMBERED,
            _ => false,
        };
        let mut vietnamese = raw_vietnamese.or_else(|| {
            self.vietnamese_base(&composed)
                .map(|base| base - self.tuning.family_penalty)
        });
        if let Some(vi) = vietnamese {
            // Paid in full from `common_from`, and in part a little below it:
            // `bên` is hardly less of an everyday word than `thể`.
            let below = (self.tuning.common_from - vi).max(0.0);
            let common = self.tuning.common_bonus * (1.0 - below / COMMON_RAMP).max(0.0);
            let tc = if self.is_teencode(&composed) {
                self.tuning.teencode_pull
            } else {
                0.0
            };
            // The sentence's Vietnamese only reaches a syllable that is already a
            // word people write. A rare spelling (`môm`, `quét` typed `quest`) is
            // not made into the right reading by the sentence being Vietnamese;
            // it is only the *common* syllable that the sentence confirms.
            let lift = if vi + common + tc >= self.tuning.lift_from || !outnumbered {
                sentence_lift
            } else {
                0.0
            };
            vietnamese = Some(vi + common + tc + lift + vi_pair);
        }

        // As typed: an English word, a teencode form, or text no syllable can be.
        let mut as_typed = self.english(&keys);
        if as_typed.is_none() && self.is_teencode(&keys) {
            as_typed = Some(self.tuning.teencode_pull);
        }

        // Undone: a doubled letter taken away, when that spells an English word
        // the keys do not (`tesst`, `thee`, `aand`) — and it is not a chat form
        // (`ddc` is `đc`, `ween` is `ưên`).

        // The undo only competes when the person can see the Vietnamese word.
        // That is not only the spelled syllable: `theem` composes to `thêm`,
        // which is a word, so the doubled key is part of the spelling. It is the
        // syllable *family* that matters, so the tone-stripped form counts too.
        let defended = self
            .lex
            .vi
            .get(&composed)
            .map(f32::from)
            .or_else(|| {
                self.lex
                    .syllable
                    .get(&syllable::strip_tone(&composed))
                    .map(f32::from)
            })
            .is_some_and(|f| f >= self.tuning.undo_ceiling);
        let undone = if defended || letters_only {
            None
        } else {
            let composed_teencode = self.is_teencode(&composed);
            self.undone_candidate(word, &keys).and_then(|text| {
                // `pass` is a chat form *and* the undo of `passs`; the undo wins
                // when it is what the engine is showing.
                let is_the_shown = text.to_lowercase() == composed;
                if (self.lex.en.get(&keys).is_some() && !self.undoes_at_the_end(&keys, &composed))
                    || self.is_teencode(&keys)
                    || (!is_the_shown && (self.is_teencode(&text) || composed_teencode))
                {
                    return None;
                }
                let lower = text.to_lowercase();
                if lower.chars().count() < 3 {
                    return None;
                }
                self.english(&lower)
                    .map(|e| (text, e - self.tuning.undo_penalty))
            })
        };

        // The keys may name a chat form the engine could not compose: `zaajy` is
        // `zậy` when `z` is not allowed as an onset, `ween` is `wên`. That is a
        // reading of its own, and it is what the person typed for. It is only
        // taken when the keys are not already the form (`pass` is `pass`, and
        // the engine's `pas` is not), and not when the keys are an everyday
        // English word: `her` also types `hẻ`, so those two are weighed like any
        // other pair.
        //
        // `mệt wá` is chat for `mệt quá`: whoever writes `was` writes it in an English
        // sentence, or after a name.
        let everyday = self.english(&keys).is_some_and(|en| en >= EVERYDAY)
            && !(keys == "was" && context.after_vietnamese());
        if !letters_only && !self.is_teencode(&keys) && !everyday {
            if let Some(form) = self.teencode_for_keys(&keys) {
                let cased = match_case(&word.keys, form);
                // The field already shows the form: nothing to restore.
                if form == composed {
                    return Decision {
                        choice: Choice::Vietnamese,
                        sure: Decision::CERTAIN,
                        text: None,
                        evidence: true,
                    };
                }
                // Whether the *engine* failed to read the word, before the
                // sentence lifted anything: in a Vietnamese sentence the lift
                // makes `vietnamese` Some for `ưên`, which must not hide that the
                // chat form is the reading.
                // A rare word (`ứa` for `was`) is no reading either.
                let engine_lost_it =
                    composed == keys || raw_vietnamese.is_none_or(|vi| vi < self.tuning.rare_below);
                if engine_lost_it && !self.is_teencode(&composed) {
                    return Decision {
                        choice: Choice::Vietnamese,
                        sure: Decision::CERTAIN,
                        text: Some(cased),
                        evidence: true,
                    };
                }
            }
        }

        // A toned word with its last vowel held down: the engine moves the mark along
        // or takes it for a typo (`quasaaa`), and the word is `quá` all the same.
        // `Keefe` is not: there the vowel was doubled before the mark as well.
        let pressed = |last: char| keys.chars().filter(|key| *key == last).count();
        let held = trailing_run(&keys) > 1 || keys.chars().last().is_some_and(|c| pressed(c) == 2);
        if !letters_only && held && undone.is_none() && self.english(&keys).is_none() {
            if let Some(text) = self.held_vowel(&composed).or_else(|| lost_vowel(&keys)) {
                return Decision {
                    choice: Choice::Vietnamese,
                    sure: Decision::CERTAIN,
                    text: Some(match_case(&word.keys, &text)),
                    evidence: true,
                };
            }
        }

        // An English word reached by deleting one doubled letter *is* the text on
        // screen: the reading is the undo, whatever else the word spells (`pass`).
        if let Some((text, _)) = &undone {
            if text.to_lowercase() == composed {
                return Decision {
                    choice: Choice::Undone,
                    sure: Decision::CERTAIN,
                    text: Some(text.clone()),
                    evidence: true,
                };
            }
        }

        // The reading the engine composed is a chat form and the keys are not:
        // `ddc` is `đc`, and that is what the person typed for.
        if vietnamese.is_none() && self.is_teencode(&composed) && !self.is_teencode(&keys) {
            return Decision {
                choice: Choice::Vietnamese,
                sure: Decision::CERTAIN,
                text: None,
                evidence: true,
            };
        }

        if vietnamese.is_none() && as_typed.is_none() && undone.is_none() {
            return keep_keys(Decision::CERTAIN);
        }

        // A rare Vietnamese spelling does not beat an English word the list has
        // in real use: the syllable inventory's tail is subtitle noise (`môm`,
        // `tét`), while every English entry is a word (`momo`, `quest`, `test`).
        // A *common* syllable (`cả`, `có`, `thêm`) is untouched, and so is a
        // spelling at the edge of the list (`cót`), which the undo rule defends.
        let vietnamese = vietnamese.map(|vi| {
            // Nor is `how` ever `hơ` right after an everyday English word, however
            // Vietnamese the sentence was before it (`rất nhiều problems with how`).
            let switched = context.after_as_typed()
                && self
                    .english(previous)
                    .is_some_and(|en| en >= BORROWED_BELOW)
                && self.only_english(&keys, &composed);
            // And never before a word that goes with it in English (`how to`).
            let switched = switched
                || matches!(after, After::Word(next) if self.goes_on_in_english(word, next));
            // `không hiểu how` stands until a Vietnamese word follows (`bà hơ khô`).
            let switched = switched
                || keys == HOW
                    && context.after_vietnamese()
                    && !matches!(after, After::Word(next) if self.is_vietnamese_only(next));
            if switched || outnumbered && vi < self.tuning.rare_below {
                f32::NEG_INFINITY
            } else {
                vi
            }
        });

        // An English word is also a word of a Vietnamese sentence (`quán bar`, `nút
        // reset`). That reading is weighed the way its Vietnamese twin is: by how
        // often Vietnamese text holds it, next to these neighbours, and with the
        // same support from the sentence.
        let borrowed = self.lex.borrowed.get(&keys).map_or(f32::NEG_INFINITY, |b| {
            f32::from(b)
                + self.pair(&self.lex.vi_pairs, previous, &keys)
                + self.pair(&self.lex.vi_pairs, &keys, &next_composed)
                + sentence_lift
        });

        // A chat form typed as it is (`hix`) is a word of a Vietnamese sentence too.
        let chat = if self.is_teencode(&keys) {
            self.tuning.teencode_pull + sentence_lift
        } else {
            f32::NEG_INFINITY
        };

        // The three readings, best first on ties in this order.
        let mut best = (Choice::Vietnamese, vietnamese);
        let consider = |choice: Choice, score: Option<f32>, best: &mut (Choice, Option<f32>)| {
            if let Some(score) = score {
                match best.1 {
                    Some(b) if b >= score => {}
                    _ => *best = (choice, Some(score)),
                }
            }
        };
        // An undone reading must beat *both* others to be worth the extra edit.
        // It is moot when the engine already put the same word on screen
        // (`lesss` -> `less`, `passs` -> `pass`): the reading is composed, and
        // the field needs no edit at all.

        consider(Choice::Undone, undone.as_ref().map(|(_, s)| *s), &mut best);
        consider(
            Choice::AsTyped,
            as_typed.map(|s| (s + lean + en_pair).max(borrowed).max(chat)),
            &mut best,
        );

        let (mut choice, mut score) = best;

        // A stretched word: the reading whose trailing letter run matches the
        // keys' own run is the one the person typed. The engine sometimes adds
        // or drops one letter from a run (`rooifiii` -> `rồiiii`, `roofiii` ->
        // `rồiii`), and when it does, the field one key ago is the truthful
        // reading — so ask the undo, which is exactly that.
        // The field one press ago is exactly what the caller reported as the
        // undo, so the fix needs no new input.
        let mut undone_text = undone.map(|(text, _)| text);
        if !letters_only && requires_repeat_fix(choice, composed.as_str(), keys.as_str()) {
            if let Some(text) = &word.undone {
                let readable = self.vietnamese(text).is_some()
                    || self.vietnamese_base(text).is_some()
                    || self.is_teencode(text);
                if trailing_run(text) == trailing_run(&keys) && readable {
                    choice = Choice::Undone;
                    score = Some(Decision::CERTAIN);
                    undone_text = Some(text.clone());
                }
            }
        }

        let text = match choice {
            Choice::Undone => undone_text.or_else(|| self.undone_candidate(word, &keys)),
            _ => None,
        };
        let sure = match (score, choice) {
            (Some(s), Choice::Vietnamese) => surety(s - self.tuning.unseen, 600.0),
            (Some(s), _) => surety(s, 600.0),
            (None, _) => Decision::CERTAIN,
        };
        Decision {
            choice,
            sure: sure.clamp(0.0, 1.0),
            text,
            evidence: true,
        }
    }

    /// The stretched word `composed` stands for, when it is a toned everyday word whose
    /// last vowel is repeated: `quaáa` is `quáaa`, `rôìi` is `rồii`. `None` too when
    /// the mark stands before the repeats and the engine had it right (`rồiii`).
    fn held_vowel(&self, composed: &str) -> Option<String> {
        let last = syllable::base(composed.chars().last()?);
        let held = composed
            .chars()
            .rev()
            .take_while(|c| syllable::base(*c) == last)
            .count();
        let mut tones = composed.chars().filter_map(syllable::letter);
        let (_, tone) = tones.by_ref().find(|(_, tone)| *tone > 0)?;
        if held < 2 || tones.any(|(_, tone)| tone > 0) {
            return None;
        }
        let mut plain = syllable::strip_tone(composed);
        let extra = plain.split_off(plain.len() - (held - 1) * last.len_utf8());
        syllable::tone_placings(&plain, tone)
            .filter_map(|form| Some((self.lex.vi.get(&form)?, form)))
            .filter(|(freq, _)| f32::from(*freq) >= IN_USE)
            .max()
            .map(|(_, form)| form + &extra)
            .filter(|text| text != composed || trailing_run(composed) < held)
    }

    /// A word written with the Vietnamese `đ` and consonants only: the currency
    /// `đ`, `đt` (điện thoại), `đc` — the engine composed `đ` from `dd` and there
    /// is no other reading of it.
    fn is_d_word(&self, composed: &str) -> bool {
        let mut chars = composed.chars();
        let Some(first) = chars.next() else {
            return false;
        };
        if first != 'đ' && first != 'Đ' {
            return false;
        }
        // Everything after the `đ` must be a letter: the currency `đ`, `đt`,
        // `đc`, and names (`đắk` in Đắk Lắk). A digit or a stray mark means the
        // word is something else.
        chars.all(|c| {
            let lower = c.to_lowercase().next().unwrap_or(c);
            syllable::is_consonant(lower)
                || matches!(
                    syllable::base(lower),
                    'a' | 'ă' | 'â' | 'e' | 'ê' | 'i' | 'o' | 'ô' | 'ơ' | 'u' | 'ư' | 'y'
                )
        })
    }

    /// An all-caps acronym: keep the capitals, and keep the engine's `Đ` when the
    /// keys start with `DD` (`DDL` -> `ĐL`, `DDHQG` -> `ĐHQG`).
    fn acronym(&self, word: &Typed, keys: &str, lean: f32) -> Option<Decision> {
        let composed_lower = word.composed.to_lowercase();
        let composed_vietnamese =
            self.is_vietnamese_text(&composed_lower) || self.vietnamese(&composed_lower).is_some();
        // A named acronym is an acronym unless the sentence is Vietnamese and the
        // composition is a Vietnamese word: `DDOS` is also how `ĐÓ` is typed in
        // capitals, and `ĐÓ` is a word people write.
        let named = ACRONYMS.contains(&keys) && !(lean < 0.0 && composed_vietnamese);
        let raw: Vec<char> = word.keys.chars().collect();
        let letters = raw.iter().filter(|c| c.is_alphabetic());
        let all_caps = raw.len() >= 2
            && letters.clone().count() >= 1
            && letters.clone().count() >= 2
            && letters.clone().all(|c| c.is_uppercase());
        if !all_caps {
            return None;
        }
        // `DD` is the Telex `đ`, which in an acronym is what people want
        // (`DDL` -> `ĐL`, `DDHQG` -> `ĐHQG`). The engine also *marks* what
        // follows (`DDOS` -> `ĐÓ`); a mark has no place in an acronym, so the
        // composition is kept only when it is exactly `Đ` plus the keys that
        // followed `dd` — `ĐL` = `Đ` + `L`, but `ĐÓ` is not `Đ` + `OS`.
        let composed_caps: Vec<char> = word.composed.chars().collect();
        let tail: Vec<char> = raw.iter().skip(2).copied().collect();
        let d = self.d_key();
        let keeps_letters = keys.starts_with(d)
            && composed_caps.len() == tail.len() + 1
            && composed_caps[0] == 'Đ'
            && composed_caps[1..] == tail[..];
        if keys.starts_with(d) && keeps_letters {
            return Some(Decision {
                choice: Choice::Vietnamese,
                sure: Decision::CERTAIN,
                text: None,
                evidence: true,
            });
        }
        // `DDOS` composed `ĐÓ`: a mark has no place in an acronym, so the letters
        // stay. But when the composition is a different *all-caps* word, the
        // engine undid something inside the caps (`TESST` -> `TEST`), and the
        // normal decision has to see it.
        // `DDAS` is `ĐÁ`, `DDOONGF` is `ĐỒNG`: a `đ` word typed in capitals is
        // Vietnamese, and the normal decision weighs it as it weighs the lower
        // case. The exceptions are the acronyms people really write, which are
        // letter for letter the same shape (`DDOS` and `DDAS` differ only in one
        // vowel) — no list can tell `ĐÓ` from the attack, so those are named.
        if keys.starts_with(d) && !named {
            if composed_vietnamese {
                return None;
            }
            return Some(keep_keys(Decision::CERTAIN));
        }
        // Vietnamese written in capitals (headings, forms, notices: `VIỆT`,
        // `THÔNG BÁO`, `HÀ NỘI`). The marks the engine put on the composition are
        // the word, so this is not an acronym at all: the normal decision weighs
        // the English and Vietnamese readings exactly as it does in lower case,
        // and the composition already carries the capitals.
        // Anything the engine could read as Vietnamese is Vietnamese typed in
        // capitals (`COOIF` -> `CỒI`); the weighing is then the same as in lower
        // case, which is what a capital word must get.
        if !named
            && (composed_vietnamese
                || (self.method == Method::Telex && self.teencode_for_keys(keys).is_some())
                || self.modified_keys(keys))
        {
            return None;
        }
        // The undo inside capitals (`TESST` -> `TEST`): the composition is the
        // keys with one letter of a doubled pair gone. Anything else the engine
        // rewrote inside caps (`CAR` -> `CẢ`) is not an acronym reading.
        let composed_upper = word.composed.to_uppercase();
        let raw_upper: Vec<char> = raw
            .iter()
            .map(|c| c.to_uppercase().next().unwrap_or(*c))
            .collect();
        // A named acronym is not the undo of anything: `SAAS` is the software
        // model, not `SAS` with a letter doubled.
        let undoes = self.method == Method::Telex;
        for i in (0..raw_upper.len().saturating_sub(1)).filter(|_| !named && undoes) {
            if raw_upper[i] != raw_upper[i + 1] {
                continue;
            }
            // `DD` is `đ`, not a doubled `d`: `DDOS` is not the undo of `DOS`.
            if i == 0 && keys.starts_with(d) {
                continue;
            }
            let candidate: String = raw_upper
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i + 1)
                .map(|(_, c)| *c)
                .collect();
            // The engine undid it, or it did not (`GIIS`, where `GIS` is the
            // word): either way the reading is the undo, and the acronym rule
            // has nothing to say.
            if candidate == composed_upper || self.lex.en.get(&candidate.to_lowercase()).is_some() {
                return None;
            }
        }
        Some(keep_keys(Decision::CERTAIN))
    }

    /// The text the undo would leave, and the English word it is.
    ///
    /// The caller's [`Typed::undone`] wins when it has one, because it can read
    /// the field; otherwise each repeated pair is tried by deleting its second
    /// letter, from the end backwards (the newest press is the newest habit).
    fn undone_candidate(&self, word: &Typed, keys: &str) -> Option<String> {
        // The deletion is built from the keys **as typed**, so the reading keeps
        // their capitals: `Thiss` reads `This`, `Armss` reads `Arms`, and a
        // sentence that starts a word must not come back lowercase.
        let chars: Vec<char> = word.keys.chars().collect();
        let mut deletions: Vec<String> = Vec::new();
        for i in 0..chars.len().saturating_sub(1) {
            // Only a key that types a mark can take one off: the `ll` of
            // `fuelling` is two letters whatever the list knows.
            if chars[i] != chars[i + 1] || !telex_mark_key(chars[i]) {
                continue;
            }
            let candidate: String = chars
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i + 1)
                .map(|(_, c)| *c)
                .collect();
            if !deletions.contains(&candidate) {
                deletions.push(candidate);
            }
        }
        let composed = word.composed.to_lowercase();
        // The engine often undoes the mark itself (`tesst` -> `test`, `Thiss` ->
        // `This`, `passs` -> `pass`): the composition is then one of those
        // deletions, so the field already shows the word — cased, as the engine
        // composed it. The choice is still `Undone`, because the reading is the
        // English word and the sentence must lean that way.
        if deletions
            .iter()
            .any(|d| d.to_lowercase() == composed && d.to_lowercase() != keys.to_lowercase())
            && self.lex.en.get(&composed).is_some()
        {
            return Some(word.composed.clone());
        }
        // Otherwise the reading is the deletion itself (`armss` -> `arms`, where
        // the engine rewrote the word to `ams`), if that is a word.
        for candidate in &deletions {
            let lower = candidate.to_lowercase();
            if lower != keys.to_lowercase() && self.lex.en.get(&lower).is_some() {
                return Some(candidate.clone());
            }
        }
        // A caller that knows the field one press ago has the most direct answer.
        if let Some(undone) = &word.undone {
            let lower = undone.to_lowercase();
            if !lower.is_empty() && self.lex.en.get(&lower).is_some() {
                return Some(undone.clone());
            }
        }
        // The engine may also have produced a word the keys were not.
        if composed != keys.to_lowercase() && self.lex.en.get(&composed).is_some() {
            return Some(word.composed.clone());
        }
        None
    }

    /// Is the doubled last key an undo, although the keys spell a word too?
    ///
    /// `carr` is a surname, but who types it saw `cả` and wants `car`. The rarer
    /// word is not what was meant, unless it is an everyday word itself: `off`
    /// is rarer than `of`, and `pass` is not rarer than `pas`.
    fn undoes_at_the_end(&self, keys: &str, composed: &str) -> bool {
        let last = keys.chars().last();
        let single = &keys[..keys.len() - last.map_or(0, char::len_utf8)];
        single == composed
            && single.chars().last() == last
            && match (self.lex.en.get(single), self.lex.en.get(keys)) {
                (Some(single), Some(keys)) => keys < single && f32::from(keys) < EVERYDAY,
                _ => false,
            }
    }

    /// What `previous` adds to `word` in one language's pairs, in the unit of the
    /// scores; 0 for a pair the corpus does not know.
    fn pair(&self, pairs: &lexicon::Table, previous: &str, word: &str) -> f32 {
        let value = pairs.get(&neighbours(previous, word)).unwrap_or(0);
        self.tuning.pair_pull * f32::from(value)
    }

    /// The keys the `đ` is typed with: `dd` under Telex, `d9` under VNI.
    fn d_key(&self) -> &'static str {
        match self.method {
            Method::Telex => "dd",
            Method::Vni => "d9",
        }
    }

    /// Did the person press a key for a mark? The test is the method's own
    /// alphabet: a letter modifier under Telex, a digit under VNI.
    fn modified_keys(&self, keys: &str) -> bool {
        match self.method {
            Method::Telex => telex_modified(keys),
            Method::Vni => vni_modified(keys),
        }
    }

    /// The longest Vietnamese word at the start of `composed` with nothing but
    /// one repeated letter after it, scored with the repeats' penalty.
    ///
    /// This is what makes `rồiii` -> `rồi` + `ii` and `chưaaa` -> `chưa` + `aa`
    /// readings at all: the repeats are the point, and the word under them is
    /// the word.
    fn vietnamese_base(&self, composed: &str) -> Option<f32> {
        let chars: Vec<char> = composed.chars().collect();
        let mut best: Option<f32> = None;
        for cut in (1..chars.len()).rev() {
            let (head, tail) = chars.split_at(cut);
            if tail.len() < 2 || !tail.windows(2).all(|w| w[0] == w[1]) {
                continue;
            }
            let letter = tail[0];
            let head: String = head.iter().collect();
            // The run must repeat the letter the word ends with (`rồi` + `ii`,
            // `vâng` + `gg`), or be a tone key pressed past its mark (`được` +
            // `jj`). `cảdd` is neither: `dd` is the Telex `đ`, and the engine
            // would have made one.
            let ends_with_it = head
                .chars()
                .last()
                .is_some_and(|c| syllable::base(c) == syllable::base(letter));
            let tone_key = matches!(letter, 's' | 'f' | 'r' | 'x' | 'j');
            if !ends_with_it && !tone_key {
                continue;
            }
            // The word may take one letter of the run as its own last letter:
            // `đẹpppppp` is `đẹp` plus `ppppp`, not `đẹ` plus `pppppp`.
            let with_one: String = head.chars().chain(std::iter::once(letter)).collect();
            let extra = if with_one != head {
                tail.len() - 1
            } else {
                tail.len()
            };
            for (candidate, repeats) in [(&head, tail.len()), (&with_one, extra)] {
                let Some(score) = self.lex.vi.get(candidate).map(f32::from) else {
                    continue;
                };
                let score = score - self.tuning.repeat_penalty * repeats as f32;
                if score > best.unwrap_or(f32::NEG_INFINITY) {
                    best = Some(score);
                }
            }
        }
        // `quáaaa`: the repeats themselves may hold a mark key, so the same test
        // on the text with its repeats cut to one letter covers `quá`.
        let stripped = strip_repeats(composed);
        if stripped != composed {
            let repeats = composed.chars().count() - stripped.chars().count() + 1;
            if let Some(score) = self.lex.vi.get(&stripped).map(f32::from) {
                let score = score - self.tuning.repeat_penalty * repeats as f32;
                if score > best.unwrap_or(f32::NEG_INFINITY) {
                    best = Some(score);
                }
            }
        }
        best.filter(|s| *s > self.tuning.unseen)
    }

    /// The English score of a word: the entry's log-frequency, lifted off the
    /// curated floor, plus the handicap. `None` when the list does not have it.
    fn english(&self, keys: &str) -> Option<f32> {
        let raw = self.lex.en.get(keys)?;
        let mut f = f32::from(raw);
        if f <= self.tuning.curated_floor {
            f = f.max(self.tuning.curated_score);
        }
        Some(f)
    }

    /// The frequency the Vietnamese reading of `composed` can expect.
    ///
    /// The exact spelled syllable first; then its tone-stripped family, because
    /// the corpus lists one spelling per syllable and a person may type another
    /// tone; then the floor for a spelling that is possible but unseen. A tone
    /// the syllable cannot carry (`cảt`, `ẽp`) is no reading at all, however
    /// common the family is.
    fn vietnamese(&self, composed: &str) -> Option<f32> {
        if let Some(exact) = self.lex.vi.get(composed) {
            return Some(f32::from(exact));
        }
        if !syllable::is_syllable(composed) {
            return None;
        }
        let family = self
            .lex
            .syllable
            .get(&syllable::strip_tone(composed))
            .map(|f| f32::from(f) - self.tuning.family_penalty)
            .filter(|f| *f > self.tuning.unseen);
        family.or(Some(self.tuning.unseen))
    }

    /// Does this word say anything about the sentence's language?
    ///
    /// A number (`3`), a code (`h3`), a URL fragment or a name no list knows
    /// (`Nginx`) is evidence for neither, and must not lean the sentence: a
    /// number is the case people hit most, since `3` is typed before a Vietnamese
    /// word as often as before an English one.
    pub fn is_evidence(&self, word: &str) -> bool {
        self.evidence(word, word)
    }

    /// The same, for a caller that has both readings in hand.
    pub fn evidence_for(&self, keys: &str, composed: &str) -> bool {
        self.evidence(keys, composed)
    }

    /// The same, given the text the decision will show.
    pub fn evidence_text(&self, keys: &str, composed: &str, shown: &str) -> bool {
        self.evidence_shown(keys, composed, shown)
    }

    /// The same, given both readings *and* the text the decision will show.
    ///
    /// The shown text is the one that matters: an undone word (`tesst` ->
    /// `test`) is English evidence even though neither the keys nor the
    /// composition is in the English list, and a number is not evidence for
    /// anything.
    fn evidence_shown(&self, keys: &str, composed: &str, shown: &str) -> bool {
        let keys = keys.to_lowercase();
        let composed = composed.to_lowercase();
        let shown = shown.to_lowercase();
        if keys.chars().any(|c| c.is_ascii_digit()) || shown.chars().any(|c| c.is_ascii_digit()) {
            return false;
        }
        if keys.is_empty() {
            return false;
        }
        // Only a *known* word counts: a spelling that is merely possible
        // (`Ngĩn`, `xoèn`) is not evidence, because it says nothing about which
        // language the person is writing — it is a name as easily as a syllable.
        self.lex.en.get(&shown).is_some()
            || self.lex.en.get(&keys).is_some()
            || self.lex.vi.get(&composed).is_some()
            || self.lex.vi.get(&keys).is_some()
            || self.is_teencode(&shown)
            || self.is_teencode(&keys)
            || self.is_teencode(&composed)
    }

    /// The same from the two readings alone; the decision supplies the shown text
    /// to `evidence_shown` when it has one.
    fn evidence(&self, keys: &str, composed: &str) -> bool {
        self.evidence_shown(keys, composed, composed)
    }

    /// Is `word` a teencode form (any kind)? The caller may keep it as typed.
    pub fn is_teencode(&self, word: &str) -> bool {
        self.lex.teencode.get(&word.to_lowercase()).is_some()
    }

    /// Is this text a Vietnamese word people actually write (not merely a
    /// spelling the syllable table allows)?
    ///
    /// The difference matters for capitals: `THÔNG` is a word typed in capitals,
    /// while `PR` and `API` are not words at all.
    pub fn is_vietnamese_text(&self, text: &str) -> bool {
        let lower = text.to_lowercase();
        self.lex.vi.get(&lower).is_some() || self.is_teencode(&lower)
    }

    /// The teencode form these keys name, when the engine could not compose it
    /// (`zậy` for `zaajy`, `wên` for `ween`).
    pub fn teencode_for_keys(&self, keys: &str) -> Option<&'static str> {
        let form = self.lex.tc_keys.get(&keys.to_lowercase())?;
        self.lex.teencode.form_at(form as usize)
    }

    /// What the person's typing taught, without the flips that are only for now.
    pub fn learned(&self) -> &Learned {
        &self.learned
    }

    /// The same, to teach it more.
    pub fn learned_mut(&mut self) -> &mut Learned {
        &mut self.learned
    }

    /// Start from what was learned before, and from nothing else.
    pub fn set_learned(&mut self, learned: Learned) {
        self.learned = learned;
        self.session = Learned::default();
    }

    /// Forget a word altogether.
    pub fn forget(&mut self, word: &str) {
        self.learned.forget(word);
        self.session.forget(word);
    }

    /// Remember a correction like [`Smart::learn_after`], and let it be saved. Only for
    /// words the caller knows to be words of a sentence. `previous` is `None` when that
    /// one is not: then only a correction that holds after any word is remembered.
    /// Answers whether it was.
    pub fn keep_after(
        &mut self,
        previous: Option<&str>,
        word: &Typed,
        choice: Choice,
        text: &str,
    ) -> bool {
        let place = self.place(previous.unwrap_or_default(), word);
        if place.is_some() && previous.is_none() {
            return false;
        }
        self.session.correct(place, &word.keys, choice, text);
        self.learned.correct(place, &word.keys, choice, text);
        true
    }

    /// Remember a correction until the app quits, where it was made: after the word
    /// `previous`. `text` is what the choice shows.
    ///
    /// When both readings are everyday words the correction says what this one was,
    /// not what the keys always are: `thuê car` must not turn `cả nhà` into `car nhà`.
    /// It is then remembered for the same neighbour only.
    pub fn learn_after(&mut self, previous: &str, word: &Typed, choice: Choice, text: &str) {
        let place = self.place(previous, word);
        self.session.correct(place, &word.keys, choice, text);
    }

    /// `previous` when a correction of this word holds only after it.
    fn place<'a>(&self, previous: &'a str, word: &Typed) -> Option<&'a str> {
        let vietnamese = self.vietnamese_freq(&word.composed.to_lowercase());
        let both = [self.english(&word.keys.to_lowercase()), vietnamese];
        let both = both.iter().all(|f| f.is_some_and(|f| f >= EVERYDAY));
        both.then_some(previous)
    }

    /// The text a word can only be, or `None` when it has two readings or none that
    /// is known: then only the person can say which one it was.
    pub fn only_reading(&self, word: &Typed) -> Option<String> {
        if word.keys == word.composed {
            return Some(word.keys.clone());
        }
        let keys = word.keys.to_lowercase();
        let composed = word.composed.to_lowercase();
        let english = self.lex.en.get(&keys).is_some();
        let as_typed = english || self.lex.borrowed.get(&keys).is_some() || self.is_teencode(&keys);
        match (as_typed, self.is_vietnamese_text(&composed)) {
            (false, true) => Some(word.composed.clone()),
            (true, false) if english => Some(word.keys.clone()),
            _ => None,
        }
    }

    /// The English score of a word: `100 * ln(occurrences per million)`.
    pub fn english_freq(&self, word: &str) -> Option<f32> {
        self.lex.en.get(&word.to_lowercase()).map(f32::from)
    }

    /// The Vietnamese frequency of a spelling.
    pub fn vietnamese_freq(&self, word: &str) -> Option<f32> {
        self.vietnamese(&word.to_lowercase())
    }

    /// Is this exact spelling in the Vietnamese list?
    pub fn lists_vietnamese(&self, word: &str) -> bool {
        self.lex.vi.get(&word.to_lowercase()).is_some()
    }

    /// The syllable table's size, for the size report.
    pub fn syllable_forms(&self) -> usize {
        self.lex.syllable.len()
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
/// The length of the run of one repeated letter at the end of `text`.
fn trailing_run(text: &str) -> usize {
    let mut chars = text.chars().rev();
    let Some(first) = chars.next() else {
        return 0;
    };
    1 + chars.take_while(|c| *c == first).count()
}

/// Does a Vietnamese reading whose composed text has a *different* trailing run
/// than the keys need re-checking against the undo? The engine sometimes adds a
/// letter to a run (`rooifiii` -> `rồiiii`) and sometimes takes the last one off
/// (`roofiii` -> `rồiii` for keys ending in three `i`s, where only two repeats
/// belong to the word). Either way the field one press ago is the truthful
/// reading, so any difference in the run is worth the check.
fn requires_repeat_fix(choice: Choice, composed: &str, keys: &str) -> bool {
    choice == Choice::Vietnamese && composed != keys && trailing_run(composed) != trailing_run(keys)
}

/// The text with each run of a repeated letter cut to one (`rồiii` -> `rồi`).
fn strip_repeats(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous = None;
    for c in text.chars() {
        if Some(c) != previous {
            out.push(c);
        }
        previous = Some(c);
    }
    out
}

/// Where an English word stands between one that Vietnamese may borrow (0) and one
/// that only an English sentence holds (1).
fn everyday_english(score: f32) -> f32 {
    ((score - BORROWED_BELOW) / (ENGLISH_FROM - BORROWED_BELOW)).clamp(0.0, 1.0)
}

fn keep_keys(sure: f32) -> Decision {
    Decision {
        choice: Choice::AsTyped,
        sure,
        text: None,
        evidence: true,
    }
}

/// A word and the one before it, the way the pair lists name them.
fn neighbours(previous: &str, keys: &str) -> String {
    format!("{previous} {keys}")
}

/// `àa` for the keys `afaa`, and so on: the engine, like OpenKey, loses the mark and a
/// letter when the vowel is the whole word (`a`).
fn lost_vowel(keys: &str) -> Option<String> {
    let mut chars = keys.chars();
    let (vowel, mark) = (chars.next()?, chars.next()?);
    let tone = "fsrxj".find(mark)? + 1;
    let held = matches!(vowel, 'a' | 'e' | 'o') && chars.as_str() == format!("{vowel}{vowel}");
    let toned = syllable::tone_placings(&vowel.to_string(), u8::try_from(tone).ok()?).next()?;
    held.then(|| format!("{toned}{vowel}"))
}

/// Do these Telex keys, which compose a syllable, set its tone more than once? No
/// syllable has a tone key among its letters after the vowel.
fn replaces_a_tone(keys: &str) -> bool {
    let vowel = |key: char| matches!(key, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    let tones = keys.trim_start_matches(|key| !vowel(key));
    tones.matches(['s', 'f', 'r', 'x', 'j']).count() > 1
}

/// Does this key type a Telex mark, so that pressing it again takes it off?
fn telex_mark_key(key: char) -> bool {
    "sfrxjaeodw".contains(key.to_ascii_lowercase())
}

/// Do these keys carry a Telex modifier a person actually typed — a doubled
/// letter (`COOIF` -> `CÔI`) or a tone key at the end (`IAJ` -> `ỊA`)?
///
/// This is what separates Vietnamese written in capitals from an acronym:
/// `APA` has neither, so although the engine will read it as `ÂP`, nobody typed
/// that. `PR`, `API`, `SDK` have neither either.
fn telex_modified(keys: &str) -> bool {
    let chars: Vec<char> = keys.chars().collect();
    let doubled = chars.windows(2).any(|w| w[0] == w[1]);
    let tone = chars
        .last()
        .is_some_and(|c| matches!(c, 's' | 'f' | 'r' | 'x' | 'j' | 'w'));
    doubled || tone
}

/// The same question under VNI: the marks are digits, and a digit in the keys is
/// a key the person pressed for one (`A1` is `Á`, `D9` is `Đ`).
fn vni_modified(keys: &str) -> bool {
    keys.chars().any(|c| c.is_ascii_digit())
}

/// All-caps tokens that are acronyms of their own, not Vietnamese words typed in
/// capitals.
///
/// These are the tech and office words people write inside Vietnamese sentences
/// (`hệ điều hành OS`, `thiết kế UX`, `theo ERP`). Telex would turn each of them
/// into a Vietnamese word — `OS` is `Ó`, `UX` is `Ũ`, `SAAS` is `SAS`, `ZOO` is
/// `ZÔ` — and nobody means that. Only the word itself can say which was meant, so
/// they are named. Like `DDOS`, a named acronym still yields to a sentence
/// *written in capitals*: there the person is writing Vietnamese, and `Ũ` is the
/// word. The test is the words remembered ([`CONTEXT_WORDS`], the last four), not
/// the word before, so a name in capitals (`bij VNG OS`) is not mistaken for a
/// sentence in capitals.
///
/// `SEX`, `GIF` and `MAX` are deliberately absent. They are how `SẼ`, `GÌ` and
/// `MÃ` are typed — 9128, 8955 and 157 per million in the Vietnamese list — and a
/// single capital word for emphasis is normal Vietnamese. The cost is `file GIF`
/// and `giá MAX` converting; that is the better mistake, because the undo key
/// (`GIFf`) fixes a word that should have kept its letters, while nothing fixes a
/// Vietnamese word that was turned into an acronym.
const ACRONYMS: [&str; 20] = [
    "aaa", "aac", "api", "asap", "ci", "ddhqg", "ddl", "ddos", "dos", "erp", "os", "paas", "pr",
    "roas", "saas", "sars", "ups", "ux", "var", "zoo",
];

/// Give a replacement text the capitals its keys were typed in.
///
/// `Ween` + `wên` -> `Wên`; `WEEN` + `wên` -> `WÊN`; `ween` stays `wên`. A
/// correction must never undo the capital the person typed: a sentence-initial
/// word and a heading are both normal Vietnamese.
fn match_case(keys: &str, text: &str) -> String {
    let letters: Vec<char> = keys.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase()) {
        return text.to_uppercase();
    }
    let Some(first) = letters.first() else {
        return text.to_string();
    };
    if !first.is_uppercase() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 1);
    let mut chars = text.chars();
    if let Some(c) = chars.next() {
        out.extend(c.to_uppercase());
    }
    out.push_str(chars.as_str());
    out
}

fn surety(diff: f32, scale: f32) -> f32 {
    (1.0 / (1.0 + (-diff / scale).exp())).clamp(0.0, 1.0)
}
