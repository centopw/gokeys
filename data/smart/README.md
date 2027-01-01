# Smart mode data

Ground truth for the smart input mode: the engine must decide, per token,
whether the raw keys stay as typed (English, a name, code, an abbreviation) or
become Vietnamese (`tieengs` -> `tiếng`), inside sentences that mix Vietnamese,
English, teencode and slang.

This directory is data only. No Rust, no classifier code: the evaluation stays
independent of the implementation.

Every sentence here was written by a language model for this project, sentence
by sentence, in chat voice. None of it was collected from real people, copied
from chats or scraped from the web, and it contains no personal data.

Run the checker (standard library only):

```
cd <repo root> && python3 -I data/smart/check.py
```

It exits non-zero on any problem and prints a summary table. Current result:
`OK: all checks passed`.

## Layout

```
data/smart/
  eval/dev.tsv        950 sentences
  eval/test.tsv       600 sentences
  eval/people.tsv     four people: their own words and sentence frames
  lexicon/en.tsv     48,430 English words + relative frequency
  lexicon/vi.tsv      7,385 Vietnamese syllables + relative frequency
  lexicon/teencode.tsv  413 teencode entries
  lexicon/pairs-vi.tsv  28,809 Vietnamese word pairs + how much likelier
  lexicon/pairs-en.tsv  27,842 English word pairs + how much likelier
  lexicon/borrowed.tsv  86 English words Vietnamese borrows + frequency
  lexicon/names.tsv   103 names + how often they were seen
  build_pairs.py      builds the pair lists, borrowed.tsv and names.tsv
  check.py            validator for everything above
  README.md           this file
```

### eval/people.tsv

`person <TAB> kind <TAB> text`, for the learning simulation
(`crates/gokeys-daemon/tests/learning.rs`). `thing`, `name` and `act` are the words
the person keeps using, and a `frame` is a sentence with slots for them. Some of each
person's words are everyday words in both languages (`theme` is also `thêm`), and some
frames hold the Vietnamese one. The words were written before any weight was chosen. `developer` and `student` were
used to choose how learning works; `shop` and `gamer` were held out.

### eval/dev.tsv, eval/test.tsv

One sentence per line: `id <TAB> category <TAB> sentence`.

* `id` is `dev-0001` / `test-0001`; ids are unique in the whole corpus.
* The sentence column is the exact text the person wants on screen.
* A token that must stay as typed is wrapped: `{en:...}` for English, a name,
  code or abbreviation; `{tc:...}` for teencode. Everything unmarked is standard
  Vietnamese, written with its marks, or a number.
* Markup never contains spaces: `{en:fix} {en:bug}` marks two tokens.

Example: `Em {en:check} lại {en:PR} giúp anh {tc:vs}, {en:test} {en:case} này đang {en:fail} á`

Categories (sentences: dev/test):

| category        | dev/test | what it is |
|-----------------|----------|------------|
| office_dev      | 80/50    | office and developer chat, code switching into English jargon |
| casual_chat     | 80/50    | friends and family chatting, light English, everyday slang |
| teencode_heavy  | 80/50    | dense teencode, stretched words, dropped letters |
| gaming          | 80/50    | game chat: roles, ping, patch, rank, tournaments |
| shopping        | 80/50    | talking to a shop: size, order, sale, delivery, returns |
| social_media    | 80/50    | comments, posts, stories, reach, follow, analytics |
| study           | 80/50    | school and university: assignment, lecture, exam, thesis |
| pure_vi         | 160/100  | standard Vietnamese only, no markup, formal and everyday prose |
| pure_en         | 130/90   | English only: every token is marked `{en:...}` |
| ambiguous       | 100/60   | Telex keys that are both English and a Vietnamese syllable, both senses |

Total 1,550 sentences, 61.3% dev / 38.7% test. Both halves were written from
scratch with different topics, speakers and verbs; the test half is not a
reworded dev half.

Register varies on purpose: northern and southern phrasing, young and older
speakers, work and family settings, short messages, one-word replies, long
messages, questions, deadlines, complaints and jokes. Mixed sentences switch
between Vietnamese and English several times:

`{en:PR} số {en:412} đổi hẳn sang {en:GraphQL}, em xem {en:schema} giúp chị`

Typing noise that people really leave is allowed when it is part of the intended
output (teencode forms, dropped letters inside `{tc:...}`); the corpus itself is
NFC and spelled properly.

### lexicon/en.tsv, lexicon/vi.tsv

`form <TAB> frequency`, frequency is relative occurrences per million, sorted
descending. `en.tsv` forms are lowercase ASCII (letters, `'`, `-`). `vi.tsv`
forms are NFC lowercase Vietnamese syllables, each one structurally valid
(onset + nucleus + coda + at most one tone, stop codas only with sắc/nặng).

### lexicon/pairs-vi.tsv, lexicon/pairs-en.tsv

`previous word <TAB> value`: 100 * ln(P(word | previous) / P(word)), so
`phía bên` says how much likelier `bên` is after `phía` than anywhere. Only
pairs with one of the 835 words that clash are listed (the Telex keys of an English word compose a
Vietnamese one, `car` -> `cả`), on either side of the pair, only the pairs that make the word likelier, and
only those seen at least 4 times. Built by `build_pairs.py`, whose header has the
commands. Every 200th line of the corpus is left out, for testing.

### lexicon/borrowed.tsv

`English word <TAB> occurrences per million in Vietnamese text`, for the words that
clash: `bar` is as common there as `bả`. Counted in lower case and only in lines
whose other words mostly carry marks, so names and untranslated lines stay out.
The words chat borrows and subtitles hardly know (`reset`, `host`, `hero`) are
written in `build_pairs.py` (`CHAT`) at 20 per million. `pairs-vi.tsv` holds the
neighbours of the borrowed words too (`quán bar`).

### lexicon/names.tsv

`English word <TAB> times seen`, for the words that clash and are names when a capital
starts them inside a Vietnamese sentence: `ở Los Angeles` was seen 371 times and `Ló`
in that place once. Films hardly know Vietnamese names, so the keys that also type one
(`Lana` for Lân, `Lee` for Lê) are left out by hand in `build_pairs.py`.

### lexicon/teencode.tsv

`form <TAB> meaning <TAB> kind`, meaning written in standard Vietnamese.

* `literal` - stays as typed, no tone marks (may contain `đ`): `ko` không,
  `đc` được, `vs` với, `ntn` như thế nào, `mn` mọi người, `hok` không, `lm` làm,
  `bt` bình thường, `ck` chuyển khoản, `gato`, `sll`, `sbt`.
* `accented` - nonstandard spelling that carries tone marks and keeps them:
  `zậy` vậy, `wá` quá, `kó` có, `rùi` rồi, `thía` thế, `khôg` không,
  `nhữg` những, `mún` muốn.
* `stretched` - deliberate letter repetition: `đẹpppp`, `quáaaa`, `ơiiii`,
  `mệtttt`, `okeee`.

The brief names two kinds (stays as typed / needs marks). Stretched forms are a
third, separate kind because stretched words are required by the corpus and
behave differently for the engine: the repetition must survive, marks included.

The corpus uses 142 of the 410 forms, including every form the brief names
(`k kh hông dc ntn z v bth ng nma cmt stt gato uk ukm oke okela zui zô wên kó
bít thik hihi haha kkk nhữg`). No single form exceeds 5% of all teencode uses
(the largest is 4.5%), and `vs` appears only where it means "với"
(`giúp {tc:tui} {tc:vs}`).

## Sources

Retrieved 2026-12-29, each in its own fresh empty directory under `/tmp`,
treated as untrusted data and deleted after processing.

1. English and Vietnamese word frequencies:
   `https://raw.githubusercontent.com/hermitdave/FrequencyWords/master/content/2018/en/en_50k.txt`
   and `.../vi/vi_50k.txt`
   (hermitdave/FrequencyWords, derived from OpenSubtitles 2018 subtitles,
   licence CC-BY-SA-4.0). 50,000 lines each.
2. Word pairs: OPUS OpenSubtitles v2018, en-vi, Moses format,
   `https://object.pouta.csc.fi/OPUS-OpenSubtitles/v2018/moses/en-vi.txt.zip`,
   3,505,276 lines a side, retrieved 2027-01-01 (http://www.opensubtitles.org/;
   P. Lison and J. Tiedemann, 2016, OpenSubtitles2016, LREC 2016). Only counts are
   kept, no sentences.
3. English word list used to verify vocabulary additions:
   `https://raw.githubusercontent.com/dwyl/english-words/master/words_alpha.txt`
   (licence: Unlicense, public domain). 370,105 lines.

The sentences are model-written, not sourced.

## Processing

English (`en.tsv`)

* Keep single-token lines matching `[a-z][a-z'-]*`, drop one-letter entries
  except `a` and `i`, drop anything carrying a Vietnamese diacritic.
* Cleaning rule: a bare form that is also a valid Vietnamese syllable is kept
  only when the English corpus itself ranks it in the top 8,000 (`the`, `no`,
  `can`, `man`, `six`); lower-ranked collisions are dropped as Vietnamese noise.
* Add a curated conversational/technical vocabulary list (commit, deploy,
  refactor, npm, lint, sprint, gank, pay, graphql, redis, csv, markdown,
  dockerfile, sitemap, healthcheck, idempotency, url...). Entries absent from
  the subtitle corpus get a floor frequency of 0.01 and were checked against the
  public English word list where a form is a normal English word.
* Frequency is occurrences per million over the whole source file.

Vietnamese (`vi.tsv`)

* NFC, lowercase, keep only forms that pass the structural syllable validator.
* This file is a syllable inventory, so it must cover what Vietnamese sentences
  actually use: an unmarked syllable stays even when the same string is also an
  English word (`em`, `con`, `cho`, `ban`, `the`, `tin`). Dropping those was the
  bug the verifier found; the stricter "truly English" filter applies only to
  the English list.
* Every row obeys the spelling rule, including the one the validator now
  enforces: a stop coda (`c`, `ch`, `p`, `t`) must carry sắc or nặng. 326 rows
  that came from unaccented subtitle text (`it`, `that`, `up`, `but`, `đươc`)
  were removed because no Vietnamese syllable can be spelled that way.
* Rows that are teencode-style spellings are kept only when the form also has an
  independent reading as a Vietnamese syllable (`hông` hip, `thui` roast, `tui`
  southern "tôi", plus accented slang such as `rùi`, `bít`, `xịn`). Pure
  abbreviations with no such reading (`ko`, `k`, `kh`, `khum`, `hem`, `hơm`,
  `lun`, `iu`, `ny`, `rep`) are not syllables and were removed; those live in
  `teencode.tsv` only.
* Rare rows still come from subtitle noise: unaccented or mistyped text that
  happens to be a possible syllable (`gun`, `chinh`) is kept as observed data.
* Three syllables used by the corpus but absent from the subtitle list
  (`chõng`, `sôn`, `trắm`) are kept with a floor frequency of 0.01 and marked as
  such here; everything else carries its real frequency per million.
* Duplicates collapse to the most frequent occurrence; frequency per million.

Teencode

* Written from the forms Vietnamese speakers actually type; each form carries
  its standard Vietnamese meaning. Kinds follow the mechanical rule in the
  section above, checked by `check.py`.

## What check.py verifies

* Per file and per category counts, the 60/40 split, mandatory minima.
* NFC for all files, no duplicate ids, and no duplicate sentence within or
  across dev and test. The duplicate key ignores case, markup, punctuation and
  spacing, so `... {en:PR},` and `... {en:PR}.` count as the same sentence.
* Valid markup: balanced braces, known tags, no spaces inside, no leftovers.
* Every unmarked token is a well formed Vietnamese syllable or a number, and
  every such syllable is present in `vi.tsv` (currently 1,291 distinct forms,
  100% covered). Removing a core syllable such as `em` or `cho` fails the check.
* `pure_vi` has no markup; `pure_en` has no unmarked word.
* Every `{en:X}` is in `en.tsv`, or is an all-caps abbreviation, a code with
  digits or punctuation, or a capitalised name that is not a Vietnamese
  syllable; no Vietnamese word is marked as English.
* Every `{tc:X}` is in `teencode.tsv`; literals carry no tone marks, accented
  forms carry tone marks, stretched forms repeat one letter three times.
* Lexicon columns, sort order, positive frequencies, minimum sizes, all three
  teencode kinds. Every `vi.tsv` row must be a valid syllable under the
  stop-coda rule, and the teencode abbreviations `ko k kh khum hem hơm lun iu ny
  rep` are rejected from the syllable inventory.
* Split leakage: fewer than 5% of test sentences may share a 4-word run with any
  dev sentence (currently 3.0%), and no clause of three or more words may appear
  in more than two dev sentences (currently none).
* Teencode coverage: at least 120 distinct forms are used, no form is above 5%
  of all uses, and every form named in the brief appears inside `{tc:...}`.
* Telex round trip: for every required pair the English word's Telex keys really
  produce the Vietnamese syllable (`his` -> `hí`, `been` -> `bên`, `test` -> `tét`).
  594 such pairs exist in the lexicons; the corpus uses 41 of them in both senses,
  and all 18 pairs named in the brief appear in both senses.

## Known limits

* The sentences are model-written, so they imitate chat rather than being chat.
  Some lines are less idiomatic than a native speaker would write, and the
  distribution of teencode is deliberately broad for coverage, not measured.
* 3.0% of test sentences still share a four-word run with dev, mostly ordinary
  collocations such as `có mất phí không` or `shop xem giúp em`. The cap is
  enforced at 5%; zero would require unnatural paraphrasing of common phrases.
* `sôn` (Telex of "soon") has no everyday Vietnamese word; its Vietnamese sense
  is written as an onomatopoeia (`tiếng sôn sôn`). The same applies to a few
  mechanically derived pairs that are valid syllables but rare words.
* The `ambiguous` category contains question-style sentences about the word
  itself (`Câu này dùng {en:his} đúng chưa ạ?`). They are realistic in bilingual
  chat and keep the two senses unmistakable, but they are metalinguistic rather
  than spontaneous.
* Word frequencies come from subtitles, so they are a proxy for chat frequency,
  not a measurement of it. Because `vi.tsv` is a syllable inventory, it also
  contains strings that are English words too (`ban`, `the`, `tin`) and spoken or
  slang spellings that are valid syllables (`tui`, `hông`, `rùi`); the English
  list is the one that filters those out. Some rare rows are unaccented or
  mistyped subtitle text, kept as observed.
