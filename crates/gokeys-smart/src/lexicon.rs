//! The embedded word lists.
//!
//! `data/lexicon.bin` is built by `tools/build_lexicon.py` from
//! `data/smart/lexicon/` (see `NOTICE` for the source and licence). The file is
//! four sorted tables — English, Vietnamese, teencode, and the tone-stripped
//! Vietnamese families — each a byte blob of forms with an offset index and one
//! log-frequency per form.
//!
//! Loading costs one pass over the offset and frequency arrays; the forms stay
//! in the binary and are only borrowed, so the whole table is a few hundred
//! kilobytes of heap on top of the read-only data.

/// Occurrences per million, as `100 * ln(freq)`.
pub(crate) type LogFreq = i16;

/// A sorted form table.
pub(crate) struct Table {
    forms: &'static [u8],
    offsets: Vec<u32>,
    freqs: Vec<LogFreq>,
}

impl Table {
    /// The frequency of `form`, if it is in the table.
    pub(crate) fn get(&self, form: &str) -> Option<LogFreq> {
        let key = form.as_bytes();
        let mut lo = 0;
        let mut hi = self.freqs.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            let bytes = self.form(mid);
            match bytes.cmp(key) {
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Greater => hi = mid,
                core::cmp::Ordering::Equal => return Some(self.freqs[mid]),
            }
        }
        None
    }

    fn form(&self, index: usize) -> &'static [u8] {
        let start = self.offsets[index] as usize;
        let end = self.offsets[index + 1] as usize;
        &self.forms[start..end]
    }

    /// The form at a table position, in sorted order.
    pub(crate) fn form_at(&self, index: usize) -> Option<&'static str> {
        if index >= self.freqs.len() {
            return None;
        }
        core::str::from_utf8(self.form(index)).ok()
    }

    /// Every form with its frequency, in sorted order.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&'static str, LogFreq)> + '_ {
        (0..self.freqs.len()).map(move |i| {
            let form = core::str::from_utf8(self.form(i)).unwrap_or("");
            (form, self.freqs[i])
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.freqs.len()
    }
}

/// The tables, read once per [`crate::Smart`].
pub(crate) struct Lexicon {
    pub(crate) en: Table,
    pub(crate) vi: Table,
    pub(crate) teencode: Table,
    pub(crate) syllable: Table,
    /// Telex keys -> teencode form: the spelling a person's keys name, for the
    /// forms the engine cannot compose itself (`zậy`, `wên` when `z` and `w` are
    /// not allowed as onsets, and any form typed with the tone in the other place).
    pub(crate) tc_keys: Table,
    /// `previous word` -> how much likelier the word is there than anywhere. Only
    /// pairs with a word whose keys clash with the other language are listed
    /// (`data/smart/build_pairs.py`).
    pub(crate) vi_pairs: Table,
    pub(crate) en_pairs: Table,
    /// English word -> its log-frequency in *Vietnamese* text (`bar`, `box`), for
    /// the words whose keys clash.
    pub(crate) borrowed: Table,
    /// The clashing words that are names when a capital starts them inside a
    /// Vietnamese sentence (`Max`, `Los`), and how often they were seen so.
    pub(crate) names: Table,
}

const DATA: &[u8] = include_bytes!("../data/lexicon.bin");

const MAGIC: &[u8] = b"VKLX01\0\0";

struct Cursor<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, len: usize) -> &'a [u8] {
        let out = &self.data[self.at..self.at + len];
        self.at += len;
        out
    }

    fn u32(&mut self) -> u32 {
        let b = self.take(4);
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
}

const HEADER: usize = 8 + 4;

impl Lexicon {
    pub(crate) fn load() -> Self {
        assert_eq!(&DATA[..8], MAGIC, "lexicon.bin is not this format");
        let mut cur = Cursor {
            data: DATA,
            at: HEADER,
        };
        let en = table(&mut cur);
        let vi = table(&mut cur);
        let teencode = table(&mut cur);
        let syllable = table(&mut cur);
        let tc_keys = table(&mut cur);
        let vi_pairs = table(&mut cur);
        let en_pairs = table(&mut cur);
        let borrowed = table(&mut cur);
        let names = table(&mut cur);
        Self {
            en,
            vi,
            teencode,
            syllable,
            tc_keys,
            vi_pairs,
            en_pairs,
            borrowed,
            names,
        }
    }
}

fn table(cur: &mut Cursor<'static>) -> Table {
    let count = cur.u32() as usize;
    let blob_len = cur.u32() as usize;
    let forms = cur.take(blob_len);
    let mut offsets = Vec::with_capacity(count + 1);
    for _ in 0..=count {
        offsets.push(cur.u32());
    }
    let mut freqs = Vec::with_capacity(count);
    for _ in 0..count {
        let b = cur.take(2);
        freqs.push(i16::from_le_bytes([b[0], b[1]]));
    }
    Table {
        forms,
        offsets,
        freqs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_load_and_are_sorted() {
        let lex = Lexicon::load();
        assert!(lex.en.len() > 40_000);
        assert!(lex.vi.len() > 7_000);
        assert!(lex.teencode.len() > 400);
        assert!(lex.syllable.len() > 2_000);
        for table in [&lex.en, &lex.vi] {
            let mut previous = "";
            for (form, _) in table.iter() {
                assert!(form > previous, "{form:?} after {previous:?}");
                previous = form;
            }
        }
    }

    #[test]
    fn known_words_are_found() {
        let lex = Lexicon::load();
        assert!(lex.en.get("test").is_some());
        assert!(lex.en.get("car").is_some());
        assert!(lex.en.get("Test").is_none());
        assert!(lex.vi.get("cả").is_some());
        assert!(lex.vi.get("tiếng").is_some());
        assert!(lex.syllable.get("ca").is_some());
        assert_eq!(lex.teencode.get("ko"), Some(1));
        assert_eq!(lex.teencode.get("zậy"), Some(2));
        assert!(lex.en.get("").is_none());
    }
}
