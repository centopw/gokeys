//! Which brackets on the field are a pair.
//!
//! Under Telex `[` and `]` type `ơ` and `ư`, so `[ ]`, `[1, 2]` and `{ name }` come out as
//! `ơ ư`. One bracket alone does not say which was meant, and by the time the second one
//! does, the first is words away. So the text typed since the first is kept here, as the
//! field shows it: in memory only, a few words at most, and dropped as soon as the caret
//! may be elsewhere.

use gokeys_core::{Code, Edit, Key};

/// A pair further apart is left alone: no more can be replaced at once.
const LONGEST: usize = 48;

/// The text since the first open bracket, and the brackets in it.
#[derive(Default)]
pub struct Brackets {
    text: Vec<char>,
    /// Where an opening bracket was typed and which one it was, the last one last.
    open: Vec<(usize, char)>,
    /// The same for a closing one.
    close: Option<(usize, char)>,
}

/// A pair, and what the field shows between the two.
pub struct Pair {
    /// The opening bracket, and whether the field shows its vowel instead.
    pub open: char,
    /// See [`Pair::open`].
    pub vowel: bool,
    /// The closing one.
    pub close: char,
    /// The text between them.
    pub inner: String,
}

impl Brackets {
    /// The caret may be anywhere.
    pub fn clear(&mut self) {
        self.text.clear();
        self.open.clear();
        self.close = None;
    }

    /// `key` is about to be typed, and it starts a word if it types a letter.
    pub fn typing(&mut self, key: &Key, starts_a_word: bool) {
        let at = self.text.len();
        match key.code {
            Code::Char(c @ ('[' | '{')) if starts_a_word => self.open.push((at, c)),
            Code::Char(c @ (']' | '}')) => self.close = Some((at, c)),
            _ => {}
        }
    }

    /// The field took this edit.
    pub fn edited(&mut self, edit: &Edit) {
        let (Edit::Replace { back, text, .. } | Edit::Macro { back, text, .. }) = edit else {
            return;
        };
        let Some(left) = self.text.len().checked_sub(usize::from(*back)) else {
            return self.clear();
        };
        self.text.truncate(left);
        self.text.extend(text.chars());
        self.check();
    }

    /// The field got `text`, which an opening bracket starts. Its vowel may have been
    /// lost on the way there (`[ow` is `ow`), and the bracket with it.
    pub fn opened(&mut self, bracket: char, text: &str) {
        if self.open.is_empty() {
            self.text = text.chars().collect();
        }
        let at = self.text.len().saturating_sub(text.chars().count());
        if self.open.last().is_none_or(|(last, _)| *last < at) {
            self.open.push((at, bracket));
        }
    }

    /// The key reached the field as it is.
    pub fn typed(&mut self, key: &Key) {
        match key.code {
            _ if key.is_shortcut() => return self.clear(),
            Code::Char(c) => self.text.push(c),
            Code::Space => self.text.push(' '),
            Code::Backspace if self.text.pop().is_some() => {}
            _ => return self.clear(),
        }
        self.check();
    }

    /// Forget what the field no longer shows as a bracket or its vowel.
    fn check(&mut self) {
        let text = &self.text;
        self.open.retain(|(at, c)| {
            text.get(*at)
                .is_some_and(|shown| shown == c || *shown == vowel(*c))
        });
        self.close = self.close.filter(|(at, c)| {
            text.get(*at)
                .is_some_and(|shown| shown == c || *shown == vowel(*c))
        });
        if self.open.is_empty() || self.text.len() > LONGEST {
            self.clear();
        }
    }

    /// The pair that `close` makes when it is typed now.
    pub fn closed_by(&self, close: char) -> Option<Pair> {
        self.pair(self.text.len(), close)
    }

    /// The pair whose closing bracket was the last key.
    pub fn closed(&self) -> Option<Pair> {
        let (at, close) = self.close?;
        (at + 1 == self.text.len())
            .then(|| self.pair(at, close))
            .flatten()
    }

    fn pair(&self, end: usize, close: char) -> Option<Pair> {
        let (at, open) = *self.open.last()?;
        if !matches!((open, close), ('[', ']') | ('{', '}')) {
            return None;
        }
        Some(Pair {
            open,
            vowel: self.text[at] != open,
            close,
            inner: self.text.get(at + 1..end)?.iter().collect(),
        })
    }

    /// The pair was put on the field: its opening bracket is closed.
    pub fn settled(&mut self) {
        self.open.pop();
        self.close = None;
        self.check();
    }
}

/// What the bracket types under Telex.
fn vowel(bracket: char) -> char {
    match bracket {
        '[' => 'ơ',
        '{' => 'Ơ',
        ']' => 'ư',
        _ => 'Ư',
    }
}
