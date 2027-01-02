//! Smart typing: at each word break, keep the Vietnamese reading the engine
//! composed or put the keys back as the person typed them.
//!
//! The decision belongs to [`gokeys_smart`]: the word lists say which reading
//! is the word, and the sentence so far leans the close calls. This module is
//! the part a word list cannot do — the sentence's memory and what the field and
//! the engine's history must be told — so the processor stays a router:
//!
//! * [`SmartTyping::at_break`] runs before the break key reaches the engine and
//!   answers what the field should hold instead of the engine's word;
//!   The word before it may change with it, when it was the first of its sentence
//!   and only the next word could tell what it was (`This sinh` -> `Thí sinh`);
//! * [`SmartTyping::settled`] runs after the key's own edit was posted and
//!   remembers the word for the flip key;
//! * [`SmartTyping::flip`] is the flip key: the other reading of the word the
//!   last break decided, remembered for that word ([`gokeys_smart::Smart::learn_after`]).
//!
//! Nothing here touches the OS, the field or the engine: the processor posts
//! the text it is given through the injector path every engine edit takes, and
//! tells the engine when its saved word no longer describes the field.

use gokeys_core::{Code, InFlight, Key};
use gokeys_smart::{Choice, Context, Decision, Learned, Smart, Typed};

use crate::brackets::Brackets;
use crate::learning::{undoubled, Heard, Listener};

/// The longest word this ever rewrites. The transport refuses a deletion batch
/// beyond its own limit (64), and nothing that long is a word.
const LONGEST_WORD: usize = 64;

/// The sentence, the word lists, and the word one key can still flip.
pub struct SmartTyping {
    smart: Smart,
    context: Context,
    last: Option<Word>,
    /// The last word, while the field holds it, one space or a dot and the word being
    /// typed, and nothing else.
    before: Option<Before>,
    /// The word before the last one, when the last one changed it.
    corrected: Option<Corrected>,
    /// Learns from the typing, when the person asked for that.
    listener: Option<Listener>,
    /// The text since an open bracket, as the field shows it.
    pub(crate) brackets: Brackets,
}

/// A word the next one changed, which the flip key can still put back.
struct Corrected {
    /// What the field shows for it, and what the flip key would show instead.
    shown: String,
    other: String,
    /// The sentence with that other reading.
    context: Context,
    /// The character between it and the last word.
    between: char,
    /// What the field holds after it and that character: the last word and its separator.
    rest: String,
    /// The flip key has put the first reading back.
    undone: bool,
}

/// A decided word the next one may still change.
struct Before {
    typed: Typed,
    /// The sentence it was decided in, itself not included.
    context: Context,
    /// What the field shows for it.
    shown: String,
    /// What ended it: a space, or a dot that may begin the ending of a file's name.
    between: char,
}

/// What the flip key asks of the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flip {
    /// Characters to delete before the caret: the word and its separator.
    pub back: u16,
    /// What to type in their place.
    pub text: String,
    /// The engine still holds that word in history, so a Backspace over the
    /// separator would restore text the field no longer shows: drop it.
    pub forget: bool,
    /// The reading this puts on the field for the last word, and the choice it
    /// stands for; kept until the post is known to have landed
    /// ([`SmartTyping::flipped`]). `None` when only the word before it changes.
    last: Option<(Choice, String)>,
}

/// One word at the break, before the field is touched.
pub struct AtBreak {
    /// Characters to delete before the caret: the word's own, and those of the
    /// word before it when that one changes too.
    pub back: u16,
    /// The text to put in place of the engine's word, when it must change.
    pub replace_with: Option<String>,
    decided: Word,
    /// What the next break may ask again, once this one is on the field.
    before: Before,
    corrected: Option<Corrected>,
}

/// A word the break decided, as the field and the history have it.
struct Word {
    /// The keys as the person typed them.
    keys: String,
    /// The Vietnamese reading the engine composed.
    composed: String,
    /// The word before it, as far as the sentence knows one.
    previous: String,
    /// What the field holds for the word now.
    shown: String,
    /// The Vietnamese reading a flip goes back to.
    viet: String,
    /// The character that ended the word, when a flip can re-type it (a space
    /// or punctuation; empty for Return, Tab and the like).
    separator: String,
    /// The engine saved this word in its history for a Backspace restore.
    in_history: bool,
    /// The word says something about the sentence's language.
    evidence: bool,
}

impl SmartTyping {
    /// Load the word lists once: 1.7 MB of read-only data plus the index the
    /// crate builds in one pass. Never on the key path.
    pub fn new() -> Self {
        Self {
            smart: Smart::new(),
            context: Context::new(),
            last: None,
            before: None,
            corrected: None,
            listener: None,
            brackets: Brackets::default(),
        }
    }

    /// Learn from typing, or stop and ignore what was learned. Either way it starts
    /// from an empty store ([`SmartTyping::set_learned`]). While off, a flip is
    /// remembered until the app quits, and nothing else is.
    pub fn set_learning(&mut self, on: bool) {
        if on != self.listener.is_some() {
            self.listener = on.then(Listener::default);
            self.smart.set_learned(Learned::default());
        }
    }

    /// What was learned; `None` while learning is off.
    pub fn learned(&self) -> Option<&Learned> {
        self.listener.as_ref().map(|_| self.smart.learned())
    }

    /// Forget a word. What was learned is then still to be written.
    pub fn forget(&mut self, word: &str) {
        self.smart.forget(word);
        self.learned_unsaved();
    }

    /// What was learned is still to be written.
    pub fn learned_unsaved(&mut self) {
        if let Some(listener) = &mut self.listener {
            listener.changed = true;
        }
    }

    /// Go on from what was learned before, and from nothing heard since. Does nothing
    /// while learning is off.
    pub fn set_learned(&mut self, learned: Learned) {
        if let Some(listener) = &mut self.listener {
            *listener = Listener::default();
            self.smart.set_learned(learned);
        }
    }

    /// Was anything learned since this was last asked?
    pub fn learned_changed(&mut self) -> bool {
        self.listener
            .as_mut()
            .is_some_and(|listener| std::mem::take(&mut listener.changed))
    }

    /// A separator that ended no word, `None` for a key that ends the line.
    pub fn passed(&mut self, mark: Option<char>) {
        if mark.is_none() {
            self.context.new_line();
        }
        match (&mut self.listener, mark) {
            (Some(listener), Some(mark)) => listener.mark(mark),
            (Some(listener), None) => listener.end_line(&mut self.smart),
            (None, _) => {}
        }
    }

    /// Backspace, `inside` the word being typed or over what stands before it.
    pub fn backspace(&mut self, inside: bool) {
        if let Some(listener) = &mut self.listener {
            listener.backspace(inside);
        }
    }

    /// The caret may be anywhere in the line.
    pub fn caret_lost(&mut self) {
        self.brackets.clear();
        if let Some(listener) = &mut self.listener {
            listener.lost();
        }
    }

    /// Read keys the engine's way.
    pub fn set_method(&mut self, method: gokeys_smart::Method) {
        self.smart.set_method(method);
    }

    /// Forget the sentence and the word the flip key could still change: the
    /// caret, the language or the app moved.
    pub fn clear(&mut self) {
        self.context.clear();
        self.brackets.clear();
        self.clear_flip();
        self.before = None;
        self.passed(None);
    }

    /// The field between the last word and the caret is no longer one space and
    /// the word being typed (a Backspace, a second separator, a macro): the last
    /// word stays what it is.
    pub fn leave_before(&mut self) {
        self.before = None;
    }

    /// A mark that stands apart from the last word (`nhập \"Mã`) parts it from the
    /// next one too. A digit is a word of its own, not a mark.
    pub fn separated_by(&mut self, mark: char) {
        if mark.is_alphanumeric() {
            self.context.digit();
        } else {
            self.context.separated_by(mark.encode_utf8(&mut [0; 4]));
        }
    }

    /// The word the break key ends: what the field should hold instead of the
    /// engine's composition, if anything.
    ///
    /// `separator` is the character the key types beside the word, for the flip
    /// key; `None` when the key types none (Return, Tab, Escape, the arrows).
    pub fn at_break(&mut self, word: InFlight, separator: Option<String>) -> AtBreak {
        let typed = Typed {
            keys: word.keys,
            composed: word.composed,
            undone: None,
        };
        let before = self.before.take();
        // The caret's own count must be this word and nothing more, or the space
        // is not where the replacement would look for it.
        let alone = word.on_field == typed.composed.chars().count();
        let changed = before.filter(|_| alone).and_then(|before| {
            let again = if before.between == '.' {
                self.smart
                    .decide_file(&before.typed, &before.context, &typed)
            } else {
                self.smart
                    .decide_again(&before.typed, &before.context, &typed)
            }?;
            let text = again.text(&before.typed)?.to_owned();
            let unchanged = std::mem::replace(&mut self.context, before.context);
            self.context.record_word(&before.typed, again);
            self.context
                .separated_by(before.between.encode_utf8(&mut [0; 4]));
            Some((before.shown, text, before.between, unchanged))
        });
        let context = self.context.clone();
        let previous = self.context.previous().to_owned();
        let decision = match separator.as_deref() {
            Some(mark) => self.smart.decide_before(&typed, &self.context, mark),
            None => self.smart.decide(&typed, &self.context),
        };
        let (evidence, choice) = (decision.evidence, decision.choice);
        let shown = decision
            .text(&typed)
            .map_or_else(|| typed.keys.clone(), str::to_owned);
        let same_decision = changed.is_some().then(|| decision.clone());
        // The sentence leans on this word whatever happens to the field: the
        // decision is the same decision either way.
        self.context.record_word(&typed, decision);
        match separator.as_deref() {
            Some(mark) => self.context.separated_by(mark),
            None => self.context.new_line(),
        }
        let viet = if choice == Choice::Vietnamese {
            shown.clone()
        } else {
            typed.composed.clone()
        };
        // The word's own characters are what a replacement deletes, counted
        // back from the caret. The engine's count may be larger — a bracket
        // the split gave back stands in front of the word, and that one is not
        // the word's — so a larger count is not a reason to leave the word
        // alone; only a count too small to hold the word is.
        let mut back = typed.composed.chars().count();
        let span_ok = word.on_field >= back && back <= LONGEST_WORD;
        // The crate is the one that knows when a word is unsure: its ties keep
        // the Vietnamese reading, and the only uncertainty left here is the
        // field's, handled above.
        let mut replace_with = (span_ok && shown != typed.composed).then_some(shown.clone());
        // Both words go in one replacement, so the field never shows one of them
        // changed and the other not.
        let mut corrected = None;
        if let Some((old, new, between, mut unchanged)) = changed {
            let both = old.chars().count() + 1 + back;
            if both <= LONGEST_WORD {
                back = both;
                replace_with = Some(format!("{new}{between}{shown}"));
                // Only a separator that typed a character can be typed again.
                corrected = separator
                    .as_ref()
                    .zip(same_decision)
                    .map(|(mark, decision)| {
                        unchanged.record_word(&typed, decision);
                        unchanged.separated_by(mark);
                        Corrected {
                            shown: new,
                            other: old,
                            context: unchanged,
                            between,
                            rest: format!("{shown}{mark}"),
                            undone: false,
                        }
                    });
            }
        }
        AtBreak {
            back: u16::try_from(back).unwrap_or(u16::MAX),
            replace_with,
            corrected,
            before: Before {
                typed: typed.clone(),
                context,
                shown: shown.clone(),
                between: ' ',
            },
            decided: Word {
                shown,
                keys: typed.keys,
                composed: typed.composed,
                previous,
                viet,
                separator: separator.unwrap_or_default(),
                in_history: true,
                evidence,
            },
        }
    }

    /// Is this a word of a Vietnamese sentence, as far as the lists know?
    pub fn is_vietnamese(&self, word: &str) -> bool {
        self.smart.is_vietnamese_text(word)
    }

    /// The word between brackets: the text to show when it is an English word, and
    /// `None` when the engine's reading stands. The flip key and the next word have
    /// no say in it, since the closing bracket stands between them and the word.
    pub fn in_brackets(&mut self, keys: String, composed: String) -> Option<String> {
        self.clear_flip();
        self.before = None;
        if let Some(listener) = &mut self.listener {
            listener.in_brackets();
        }
        let typed = Typed {
            keys,
            composed,
            undone: None,
        };
        let decision = self.smart.decide(&typed, &self.context);
        let shown = decision.text(&typed).unwrap_or(&typed.keys).to_owned();
        if decision.choice == Choice::Vietnamese {
            return None;
        }
        self.context.record_word(&typed, decision);
        self.context.separated_by("]");
        Some(shown)
    }

    /// The break's own key has been posted: remember the word the flip key can
    /// still change.
    ///
    /// `replaced` says whether the field took the replacement; a refused post
    /// leaves the engine's word in the field, and the engine's history entry is
    /// then still the truth. `short` is the word without its last key, when that key
    /// was pressed twice and learning is on.
    pub fn settled(&mut self, at_break: AtBreak, replaced: bool, short: Option<Typed>) {
        let mut word = at_break.decided;
        word.in_history = !replaced;
        if !replaced {
            // The refused post left the engine's word in the field, and the
            // field's space is beside that word: the flip must rebuild from the
            // word itself, not from the reading nobody saw.
            word.shown = word.composed.clone();
        }
        if let Some(listener) = &mut self.listener {
            let other = if word.shown == word.viet {
                &word.keys
            } else {
                &word.viet
            };
            let heard = Heard {
                typed: Typed {
                    keys: word.keys.clone(),
                    composed: word.composed.clone(),
                    undone: None,
                },
                shown: word.shown.clone(),
                other: other.clone(),
                previous: None,
                said: short.and_then(|short| undoubled(&self.smart, short, &word.shown)),
            };
            let separator = word.separator.chars().next();
            listener.ended(&mut self.smart, heard, word.previous.clone(), separator);
        }
        let between = word.separator.chars().next();
        let between = between.filter(|mark| matches!(mark, ' ' | '.'));
        self.before = between.map(|between| Before {
            shown: word.shown.clone(),
            between,
            ..at_break.before
        });
        // Two readings that are the same text cannot be flipped; a key that
        // did not type a character beside the word leaves nothing to rebuild
        // the field from.
        let flippable = word.separator.chars().count() == 1 && word.keys != word.viet;
        self.last = flippable.then_some(word);
        self.corrected = at_break.corrected.filter(|_| replaced);
    }

    /// The other key came: the flip is gone.
    pub fn clear_flip(&mut self) {
        self.last = None;
        self.corrected = None;
    }

    /// The flip key: what it would put on the field.
    ///
    /// That is the other reading of the last word, unless this word changed the one
    /// before it. Then the first press undoes that change, which nobody asked for,
    /// and the second one brings it back and goes on to the last word.
    ///
    /// Nothing is remembered here. The post can be refused, and then the word,
    /// the table and the sentence must be exactly what they were — remembering
    /// first made a refused flip followed by a second one rewrite the wrong
    /// span (`anh test ` -> `anh ttest `, `verifier #438` item 2).
    pub fn flip(&self) -> Option<Flip> {
        let Some(first) = &self.corrected else {
            return self.flip_last();
        };
        let last = self.flip_last().filter(|_| first.undone);
        let rest = last.as_ref().map_or(&first.rest, |flip| &flip.text);
        let back = first.shown.chars().count() + 1 + first.rest.chars().count();
        if back > LONGEST_WORD {
            return None;
        }
        Some(Flip {
            back: u16::try_from(back).ok()?,
            text: format!("{}{}{rest}", first.other, first.between),
            // The correction took the place of the engine's words already.
            forget: false,
            last: last.and_then(|flip| flip.last),
        })
    }

    fn flip_last(&self) -> Option<Flip> {
        let word = self.last.as_ref()?;
        // The flip goes between the two readings the lists weighed: the
        // Vietnamese one and the keys as typed. A third reading (the undo's
        // `test` from `tesst`) flips to the Vietnamese word, because that is
        // what the engine had.
        let (choice, target) = if word.shown == word.viet {
            (Choice::AsTyped, word.keys.clone())
        } else {
            (Choice::Vietnamese, word.viet.clone())
        };
        if target == word.shown {
            return None;
        }
        let back = word.shown.chars().count() + word.separator.chars().count();
        // The transport refuses a deletion batch this long, and a flip that
        // cannot reach the field must not eat the word it meant to change.
        if back > LONGEST_WORD {
            return None;
        }
        let back = u16::try_from(back).ok()?;
        Some(Flip {
            back,
            text: format!("{target}{}", word.separator),
            forget: word.in_history,
            last: Some((choice, target)),
        })
    }

    /// The flip reached the field: remember it, so the same word is decided
    /// that way from now on, and a second flip goes back.
    pub fn flipped(&mut self, flip: Flip) {
        // The person has said what the word is; the next one has no say.
        self.before = None;
        if let Some(first) = &mut self.corrected {
            std::mem::swap(&mut first.shown, &mut first.other);
            std::mem::swap(&mut first.context, &mut self.context);
            first.undone = !first.undone;
        }
        // Nothing is learned from the word before: both its readings are words, and
        // only its neighbour misled (`Chef Thái` does not make `chè` wrong).
        let Some((choice, target)) = flip.last else {
            return;
        };
        self.corrected = None;
        let Some(mut word) = self.last.take() else {
            return;
        };
        let typed = Typed {
            keys: word.keys.clone(),
            composed: word.composed.clone(),
            undone: None,
        };
        self.smart
            .learn_after(&word.previous, &typed, choice, &target);
        if let Some(listener) = &mut self.listener {
            listener.flipped(choice, &target);
        }
        self.context.record(
            &word.keys,
            Decision {
                choice,
                sure: Decision::CERTAIN,
                text: Some(target.clone()),
                evidence: word.evidence,
            },
        );
        self.context.separated_by(&word.separator);
        // A second flip goes back: the field now holds the other reading, and
        // that word is no longer in the engine's history.
        word.shown = target;
        word.in_history = false;
        self.last = Some(word);
    }
}

impl Default for SmartTyping {
    fn default() -> Self {
        Self::new()
    }
}

/// The character a break key types beside the word, when a flip can re-type it.
pub fn separator_of(key: &Key) -> Option<String> {
    match key.code {
        Code::Space => Some(" ".to_owned()),
        Code::Char(c) => Some(c.to_string()),
        _ => None,
    }
}
