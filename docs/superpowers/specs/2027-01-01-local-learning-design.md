# Local learning for smart typing

Status: approved by the owner on 2027-01-01, and narrowed the same day.

**Narrowed after measuring: only corrections are kept.** Counts of words and word pairs
were built and tried on four simulated people. At modest weights they changed no guess;
at weights strong enough to matter they broke other sentences (95 wrong words became
125 in 8,356). Corrections alone took mistakes in week 4 from 11–23 per 1,000 words to
7–10. So the counts are gone, and with them the 3-use rule and the pair limit. Where the
text below speaks of use counts or pairs, this paragraph holds instead. What is kept is
the corrected word, its keys, the reading chosen and how often, and the word before it.
A word alone on its line is never learned: it may be a password.

## Intent

The more someone uses goKeys, the better it guesses their words, and everything it
learns stays on their Mac. Today it learns only from ⌃⌥Z and forgets on restart.

Decided by the owner: learn from all normal typing; keep counts of words and word
pairs on disk, never sentences; change the README line that says nothing is saved.

Everything below marked *(call)* was decided by the builder and is open to correction.

## Goals

- A correction is remembered after a restart.
- After a few corrections in different phrases, a word is right everywhere.
- The person's own words, names and phrases count towards every later guess.
- They can see what was learned, delete one word, delete everything, or turn it off.

## Non-goals *(call)*

- Suggesting or completing words while typing.
- Sync between Macs, export, or any network use.
- Learning while typing in English mode, or with smart typing off.

## Must never happen

- **It teaches itself its own mistakes.** If goKeys writes `cả` for `car` and the person
  does not notice, that must not count as proof for `cả`.
- **A secret reaches the disk**, such as a one-off code or a password typed in a plain field.
- Typing becomes slower, or a damaged file stops typing.
- People who never teach it anything get different guesses from today.

## Approaches

| | How it works | Trade-off |
|---|---|---|
| **A. Personal counts (chosen)** | The person's counts become one more word list next to the built-in ones, in the same scoring | Learns from everything, readable, one word can be deleted, instant |
| B. Saved rules | Each ⌃⌥Z becomes a permanent rule | Very simple, but learns nothing from normal typing |
| C. Small trained model | A model on the Mac, retrained in the background | May guess better with a lot of text, but needs that text kept to train on, and one word cannot be taken out |

A fits what is there: the scoring already adds up word and pair frequencies. C works
against the choice to keep no sentences.

## What it learns from

| Signal | Strength | Why |
|---|---|---|
| ⌃⌥Z | strong | The person says what the word is |
| Last key doubled (`carr` for `car`) | strong | Same |
| Word deleted and typed again with the other reading kept | medium | Likely a correction |
| Word with one possible reading (`brief`, `được`) | counts as use | Nothing to mistake |
| Word with two readings, left alone | not counted for either reading | It may be an unnoticed mistake |

Pairs are counted only
between words whose reading is certain, or that the person corrected.

## What is never learned

- Password fields (Secure Input) and excluded apps.
- Paths, addresses and names of code (`/var`, `car_id`, `a@b.com`), anything with a digit,
  and anything longer than 24 letters.
- Text between brackets, and expanded shortcuts.
- **A word seen fewer than 3 times** *(call)*: until then it is held in memory only and
  lost on restart. Corrections are the exception: they are saved at once.

## What is kept

One file, `learned.json`, in the goKeys support folder, readable only by the person's
account:

- word: how often used;
- pair of words: how often together;
- corrected word: how often each reading was chosen, and after which word.

No times, no app names, no order beyond the pair. At most 5,000 words and 20,000 pairs
*(call)*. When full, all counts are halved and the smallest dropped, so old habits fade.

## How it changes a guess

- The same phrase corrected once is right the next time, as today.
- Corrected in three different phrases with none the other way: right everywhere.
- A newer correction outweighs an older one, so a change of mind wins quickly.
- Use counts can only tip a close decision. They never beat a correction.
- With nothing learned, every guess is identical to today's.

The exact weights are left to the builder, chosen by measurement.

## Settings

Under "Gõ thông minh" on the typing page, following the Guided Setup guide:

```
Học từ bạn đã sửa                                        [ o]
Lần sau gõ đúng từ bạn đã đổi lại · Chỉ lưu trên máy này

   Đã học 214 từ                     [Xem]  [Xoá tất cả]
```

"Xem" opens a searchable list; each word can be deleted. "Xoá tất cả" asks first.
Turning the switch off stops learning and ignores what was learned, but keeps the
file; deleting is a separate choice.

The switch is **off by default** *(call)*: earlier versions promised to save nothing, so
an update must not start saving without the person choosing it.

## README line

Replaces "Không kết nối mạng, không lưu lại những gì bạn gõ." when this ships, not before:

> - Không kết nối mạng. Mặc định goKeys không lưu gì bạn gõ. Nếu bạn bật **Học từ bạn đã
>   sửa**, goKeys chỉ nhớ từ bạn đổi lại và từ đứng ngay trước nó, lưu ngay trên máy bạn.
>   Xem lại hay xoá lúc nào cũng được.

## Constraints

- The daemon is the only writer. Writing happens away from the key path, at most every
  30 seconds and on quit, using the existing atomic write.
- A missing, damaged or newer file means "nothing learned": typing goes on and the
  damaged file is set aside, not overwritten.
- No new dependency.

## How we know it works

1. **It gets better:** simulated people with their own vocabulary type and correct for
   several weeks. Mistakes per 1,000 words must fall, and the curve is reported.
2. **It does no harm:** the built-in test sentences score the same with nothing learned,
   and do not get worse after learning from an unrelated person.
3. **No self-teaching:** a simulated person who never corrects anything must end with the
   same guesses as on day one for every word with two readings.
4. **Nothing private:** a test types passwords, codes and addresses and checks the file.
5. The random typing test also runs with learning on.

## Order of work

1. Keep corrections across restarts, with the switch and "Xoá tất cả".
2. Learn words and pairs from normal typing, with the simulations above.
3. The list in Settings, the README line and the release.
