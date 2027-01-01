//! Corrections a person makes while typing, besides the flip key, and where they must not
//! be heard ([`gokeys_smart::Learned`] keeps them).
//!
//! There are two: the last key pressed twice (`carr`), and a word deleted and typed again
//! the other way. A guess that is left alone says nothing, or goKeys would learn its own
//! mistakes.
//!
//! A correction counts when the next word is typed: until then the word may still be
//! deleted, and a word alone on its line may be a password typed at a prompt. A word that
//! touches anything but a space in front, or letters, digits or another word behind, is
//! part of an address, a path, a name of code or a password, and is left out. Nothing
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
    /// The word before it in the sentence, for a correction.
    pub previous: String,
    /// The same keys without their last one, when that one was pressed twice.
    pub undoubled: Option<Typed>,
}

/// The last word, which has not counted yet.
struct Held {
    heard: Heard,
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
    /// Words of this line so far.
    words: usize,
    /// The caret touches something that is no space.
    touching: bool,
    /// The word being deleted, and how many of its characters are left.
    erasing: Option<(Heard, usize)>,
    /// Words deleted and typed again the other way once.
    retyped: BTreeSet<(String, String)>,
    /// Something was learned since [`Listener::take_changed`].
    pub changed: bool,
}

impl Listener {
    /// A word ended and the field is settled. `separator` is the character that ended
    /// it, `None` when the line ended there.
    pub fn ended(&mut self, smart: &mut Smart, heard: Heard, separator: Option<char>) {
        let erased = self.erasing.take();
        let partly = erased.as_ref().is_some_and(|(_, left)| *left > 0);
        if self.touching || partly {
            if self.held.as_ref().is_some_and(|held| held.closed) {
                self.count(smart);
            }
            self.held = None;
        } else {
            self.count(smart);
            // A word alone on its line may be a password typed again.
            if let Some((erased, _)) = erased.filter(|_| self.words > 0) {
                self.retyped(smart, &heard, erased);
            }
            self.held = Some(Held {
                heard,
                first: self.words == 0,
                closed: separator.is_none_or(char::is_whitespace),
                adjacent: true,
            });
            self.words += 1;
        }
        match separator {
            Some(c) => {
                self.touching = !c.is_whitespace();
                if c.is_alphanumeric() {
                    self.held = None;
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
        }
    }

    /// What is being typed is between brackets.
    pub fn in_brackets(&mut self) {
        self.touching = true;
    }

    /// The line, the field or the sentence ended. Its last word counts too, unless it
    /// is the only one.
    pub fn end_line(&mut self, smart: &mut Smart) {
        if self.held.as_ref().is_some_and(|held| !held.first) {
            self.count(smart);
        }
        self.held = None;
        self.erasing = None;
        self.words = 0;
        self.touching = false;
    }

    /// The caret went somewhere unknown in the line.
    pub fn lost(&mut self) {
        self.held = None;
        self.erasing = None;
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
                    self.erasing = Some((held.heard, left));
                }
                None => self.lost(),
            },
        }
    }

    /// The flip key changed the last word to `text`, and the store knows it.
    pub fn flipped(&mut self, text: &str) {
        self.changed = true;
        if let Some(Held { heard, .. }) = &mut self.held {
            heard.undoubled = None;
            if heard.shown != text {
                heard.other = std::mem::replace(&mut heard.shown, text.to_owned());
            }
        }
    }

    /// The last word stands: what its doubled key said counts.
    fn count(&mut self, smart: &mut Smart) {
        let Some(Held { heard, .. }) = self.held.take() else {
            return;
        };
        if let Some(short) = &heard.undoubled {
            smart.learn_after(&heard.previous, short, Choice::AsTyped, &short.keys);
            self.changed = true;
        }
    }

    /// `heard` was typed in the place of `erased`.
    fn retyped(&mut self, smart: &mut Smart, heard: &Heard, erased: Heard) {
        if heard.undoubled.is_some() || heard.shown != erased.other || heard.shown == erased.shown {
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
        smart.learn_after(&erased.previous, &erased.typed, choice, &erased.other);
        self.changed = true;
    }
}

/// `carr` for `car`: the last key pressed twice takes the mark off again, so the person
/// says which reading the word has. `short` is the word without the second press, read
/// by the engine; the answer is `short` when that is what happened.
pub fn undoubled(smart: &Smart, short: Typed, shown: &str) -> Option<Typed> {
    (shown == short.keys && short.composed != short.keys && smart.only_reading(&short).is_none())
        .then_some(short)
}
