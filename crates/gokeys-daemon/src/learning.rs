//! Corrections a person makes while typing, and where they must not be heard
//! ([`gokeys_smart::Learned`] keeps them).
//!
//! There are three: the flip key, the last key pressed twice (`carr`), and a word deleted
//! and typed again the other way. A guess that is left alone says nothing, or goKeys would learn its own
//! mistakes.
//!
//! A correction counts when the next word is typed: until then the word may still be
//! deleted, and a word alone on its line may be a password typed at a prompt. A word that
//! touches anything but a space in front, or letters, digits or another word behind, is
//! part of an address, a path, a name of code or a password, and is left out. A word that
//! is left out is not kept as the neighbour of the next one either ([`Before`]). Nothing
//! here touches a file.

use std::collections::BTreeSet;

use gokeys_smart::{Choice, Smart, Typed};

/// A word that ended, as the person typed it and as the field shows it.
pub struct Heard {
    /// Both readings.
    pub typed: Typed,
    /// What the field shows, and what it would show with the other reading.
    pub shown: String,
    /// See [`Heard::shown`].
    pub other: String,
    /// The word before it in the sentence, for a correction. `None` when that word
    /// must not be kept.
    pub previous: Option<String>,
    /// What the person said the word is: its keys, the reading and its text.
    pub said: Option<(Typed, Choice, String)>,
}

/// What stands before the word being typed.
#[derive(Clone, Copy, Default)]
enum Before {
    /// Nothing: the line starts here. The sentence may still know a word of the line
    /// before, and that one may be a password.
    #[default]
    Start,
    /// A word that counts.
    Word,
    /// Something that is left out, or not known.
    Other,
}

impl Before {
    /// The word to keep a correction with; `previous` is what the sentence knows.
    fn neighbour(self, previous: String) -> Option<String> {
        match self {
            Self::Start => Some(String::new()),
            Self::Word => Some(previous),
            Self::Other => None,
        }
    }
}

/// The last word, which has not counted yet.
struct Held {
    heard: Heard,
    before: Before,
    /// It is the first of its line.
    first: bool,
    /// Something but a letter or a digit is known to follow it.
    closed: bool,
    /// Nothing but its separator stands between it and the next word or the caret.
    adjacent: bool,
}

/// Listens to one person's typing.
#[derive(Default)]
pub struct Listener {
    held: Option<Held>,
    before: Before,
    /// Words of this line so far.
    words: usize,
    /// The caret touches something that is no space.
    touching: bool,
    /// The word being deleted, and how many of its characters are left.
    erasing: Option<(Heard, usize)>,
    /// Words deleted and typed again the other way once.
    retyped: BTreeSet<(Option<String>, String)>,
    /// Something was learned since [`Listener::take_changed`].
    pub changed: bool,
}

impl Listener {
    /// A word ended and the field is settled. `separator` is the character that ended
    /// it, `None` when the line ended there. `previous` is the word before it, as far as
    /// the sentence knows one.
    pub fn ended(
        &mut self,
        smart: &mut Smart,
        mut heard: Heard,
        previous: String,
        separator: Option<char>,
    ) {
        let erased = self.erasing.take();
        let partly = erased.as_ref().is_some_and(|(_, left)| *left > 0);
        if self.touching || partly {
            if self.held.as_ref().is_some_and(|held| held.closed) {
                self.count(smart);
            }
            self.held = None;
            self.before = Before::Other;
        } else {
            self.count(smart);
            heard.previous = match &erased {
                // The sentence still has the erased word.
                Some((erased, _)) => erased.previous.clone(),
                None => self.before.neighbour(previous),
            };
            // A word alone on its line may be a password typed again.
            if let Some((erased, _)) = erased.filter(|_| self.words > 0) {
                self.retyped(smart, &heard, erased);
            }
            self.held = Some(Held {
                heard,
                before: self.before,
                first: self.words == 0,
                closed: separator.is_none_or(char::is_whitespace),
                adjacent: true,
            });
            self.before = Before::Word;
            self.words += 1;
        }
        match separator {
            Some(c) => {
                self.touching = !c.is_whitespace();
                if c.is_alphanumeric() {
                    self.held = None;
                    self.before = Before::Other;
                }
            }
            None => self.end_line(smart),
        }
    }

    /// A separator that ended no word.
    pub fn mark(&mut self, c: char) {
        self.erasing = None;
        self.touching = !c.is_whitespace();
        if let Some(held) = &mut self.held {
            held.adjacent = false;
            held.closed |= c.is_whitespace();
        }
        if c.is_alphanumeric() && self.held.as_ref().is_some_and(|held| !held.closed) {
            self.held = None;
            self.before = Before::Other;
        }
    }

    /// What is being typed is between brackets.
    pub fn in_brackets(&mut self) {
        self.touching = true;
        self.before = Before::Other;
    }

    /// The line, the field or the sentence ended. Its last word counts too, unless it
    /// is the only one.
    pub fn end_line(&mut self, smart: &mut Smart) {
        if self.held.as_ref().is_some_and(|held| !held.first) {
            self.count(smart);
        }
        self.held = None;
        self.erasing = None;
        self.before = Before::Start;
        self.words = 0;
        self.touching = false;
    }

    /// The caret went somewhere unknown in the line.
    pub fn lost(&mut self) {
        self.held = None;
        self.erasing = None;
        self.before = Before::Other;
        self.words = 0;
        self.touching = true;
    }

    /// Backspace; `inside` the word being typed, or over what stands before it.
    pub fn backspace(&mut self, inside: bool) {
        match &mut self.erasing {
            Some((_, 0)) if inside => {}
            Some((_, 0)) => self.lost(),
            Some((_, left)) => {
                *left -= 1;
                if *left == 0 {
                    self.words = self.words.saturating_sub(1);
                }
            }
            None if inside => {}
            None => match self.held.take().filter(|held| held.adjacent) {
                // This press took the separator.
                Some(held) => {
                    let left = held.heard.shown.chars().count();
                    self.before = held.before;
                    self.erasing = Some((held.heard, left));
                }
                None => self.lost(),
            },
        }
    }

    /// The flip key changed the last word to `text`.
    pub fn flipped(&mut self, choice: Choice, text: &str) {
        if let Some(Held { heard, .. }) = &mut self.held {
            heard.said = Some((heard.typed.clone(), choice, text.to_owned()));
            if heard.shown != text {
                heard.other = std::mem::replace(&mut heard.shown, text.to_owned());
            }
        }
    }

    /// The last word stands: what was said about it counts.
    fn count(&mut self, smart: &mut Smart) {
        let Some(Held { heard, .. }) = self.held.take() else {
            return;
        };
        if let Some((typed, choice, text)) = heard.said {
            self.changed |= smart.keep_after(heard.previous.as_deref(), &typed, choice, &text);
        }
    }

    /// `heard` was typed in the place of `erased`.
    fn retyped(&mut self, smart: &mut Smart, heard: &Heard, erased: Heard) {
        if heard.said.is_some() || heard.shown != erased.other || heard.shown == erased.shown {
            return;
        }
        // Once may be a change of mind.
        let place = (erased.previous.clone(), erased.typed.keys.to_lowercase());
        if self.retyped.insert(place) {
            return;
        }
        let choice = if erased.other == erased.typed.keys {
            Choice::AsTyped
        } else {
            Choice::Vietnamese
        };
        let previous = erased.previous.as_deref();
        self.changed |= smart.keep_after(previous, &erased.typed, choice, &erased.other);
    }
}

/// `carr` for `car`: the last key pressed twice takes the mark off again, so the person
/// says which reading the word has. `short` is the word without the second press, read
/// by the engine; the answer is what they said when that is what happened.
pub fn undoubled(smart: &Smart, short: Typed, shown: &str) -> Option<(Typed, Choice, String)> {
    (shown == short.keys && short.composed != short.keys && smart.only_reading(&short).is_none())
        .then(|| (short, Choice::AsTyped, shown.to_owned()))
}
