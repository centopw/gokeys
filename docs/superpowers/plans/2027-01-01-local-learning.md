# Local Learning Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Smart typing learns a person's words, word pairs and corrections from normal typing, keeps them only on their Mac, and guesses better the more it is used.

**Architecture:** A new `Learned` store in `gokeys-smart` replaces the in-memory `flips` map and is read by the existing scoring. `SmartTyping` in the daemon decides what may be learned; `Host` reads and writes `learned.json` from the run loop. Settings talks to the daemon over the existing socket.

**Tech Stack:** Rust workspace, serde (already in the workspace), Tauri settings app in plain JavaScript.

**Spec:** `docs/superpowers/specs/2027-01-01-local-learning-design.md`

## Global Constraints

- Config flag `learn_typing`, default `false`. Learning runs only with `learn_typing && smart_typing`, in Vietnamese mode.
- One file, `learned.json`, in the state directory, mode `0600`. No times, app names or sentences in it.
- A word is saved after **3** uses; a correction at once. At most **5,000** words and **20,000** pairs; when full, halve every count and drop the smallest.
- Never learned: Secure Input, excluded apps, paths, addresses, names of code, anything with a digit, anything over **24** letters, bracketed text, expanded shortcuts.
- The daemon is the only writer, never on the key path, at most every **30 s** and on quit.
- Use counts only tip close decisions and never beat a correction.
- With nothing learned, every guess is identical to today's.
- No new dependency in the lock file. No network.
- App text is the spec's Vietnamese, word for word. No system dropdowns, dialogs or tooltips.
- Gate for every commit: `cargo test --workspace --no-fail-fast`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`, `./data/smart/check.py`. Commit messages carry no AI attribution.

## Builder's calls

- **A word alone on its line is not learned.** A password of letters only, typed into a plain field (a terminal prompt), looks like any other word. The first word of a line is counted only when a second one follows. This adds to the spec's exclusions.
- **A correction keeps the latest reading and how often it was chosen in a row**, not a count for each reading. That is enough for "newer outweighs older" and stores less.
- **Use counts must earn their place.** Task 5 measures them separately from corrections. If they bring no gain, the plan stops there and the owner decides whether to store them at all.

## Review Focus

1. A letters-only password typed at a terminal prompt and ended with Return, many times: never in the file (Task 3).
2. "Xoá tất cả" after a damaged file was set aside: the `learned.json.bad-*` copies go too (Task 4).
3. VNI: its keys contain digits (`ca3`), yet a correction to `cả` is saved and survives a restart (Task 3).
4. Switching learning off and on, or deleting everything, just before a pending write: nothing deleted comes back, nothing learned is lost (Task 4).
5. A full store being saved while someone types: no key waits more than 5 ms (Task 4).

## Files

| File | Responsibility |
|---|---|
| `crates/gokeys-smart/src/learned.rs` (new) | The store: counts, corrections, limits, what may be saved |
| `crates/gokeys-smart/src/lib.rs` | Ask the store in `decide_inner`; drop `flips` |
| `crates/gokeys-daemon/src/smart.rs`, `processor.rs` | Turn typing into learning signals; apply the exclusions |
| `crates/gokeys-daemon/src/host.rs`, `config_file.rs`, `problems.rs` | Read, write, set aside and delete the file |
| `crates/gokeys-daemon/src/lib.rs`, `ipc.rs` | 30-second save, save on quit, requests |
| `crates/gokeys-daemon/tests/common/mod.rs` (new) | `World`, `Field` and key helpers, moved from `tests/smart.rs` |
| `crates/gokeys-daemon/tests/learning.rs` (new) | Signals, privacy, simulated people |
| `data/smart/eval/people.tsv` (new) | What the simulated people type |
| `apps/settings/ui/*`, `apps/settings/src/app/commands.rs` | Switch, list, delete |

---

### Task 1: The store

**Files:** Create `crates/gokeys-smart/src/learned.rs`; modify `crates/gokeys-smart/{Cargo.toml,src/lib.rs}`; tests in `learned.rs`.

**Interfaces — Produces:**

```rust
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learned { /* version, words, pairs, corrections: BTreeMaps */ }
pub struct Correction { pub choice: Choice, pub text: String, pub times: u32 }
pub struct LearnedWord { pub text: String, pub times: u32, pub corrected: bool }

impl Learned {
    pub const VERSION: u32 = 1;
    pub fn used(&mut self, previous: Option<&str>, text: &str);
    pub fn correct(&mut self, previous: Option<&str>, keys: &str, choice: Choice, text: &str);
    pub fn correction(&self, previous: &str, keys: &str) -> Option<&Correction>;
    pub fn word(&self, text: &str) -> u32;
    pub fn pair(&self, previous: &str, text: &str) -> u32;
    pub fn to_save(&self) -> Learned;
    pub fn listed(&self) -> Vec<LearnedWord>;   // from to_save(), most used first, then by text
    pub fn forget(&mut self, text: &str);
    pub fn is_empty(&self) -> bool;
}
pub fn may_be_saved(text: &str) -> bool;        // letters, at most 24; no digit, `_`, `/`, `.`, `@`
```

Text and keys are stored in lower case. `previous: None` means "after any word".
`correction` answers the exact phrase first, then "after any word", then the reading that three or more phrases agree on with none the other way. Decoding another `version` is an error, so the loader sets that file aside.

- [ ] **Step 1: Write the failing tests**
  - `three_phrases_make_it_right_everywhere`: `car`→as typed after `thuê`, `mua`; `correction("bán","car")` is `None`; after `rửa` it is as typed.
  - `one_phrase_the_other_way_keeps_it_to_phrases`: the same plus `car`→Vietnamese after `tất`; `correction("bán","car")` is `None`, `correction("tất","car")` is Vietnamese.
  - `the_newer_correction_wins`: as typed five times after `thuê`, then Vietnamese once: Vietnamese, `times == 1`.
  - `two_uses_stay_in_memory_and_three_are_saved`: `to_save().word("ardia")` is 0 after two uses, 3 after three. A pair is saved only when both its words are.
  - `a_correction_is_saved_at_once`.
  - `nothing_private_is_saved`: `otp123`, `car_id`, `a@b.com`, `/var` and a 25-letter word, each used five times and corrected, leave `to_save().is_empty()`.
  - `a_full_store_halves_and_stays_within_its_limits`: 6,000 words, one of them used 100 times: at most 5,000 remain and that one is at 50 or more. The same for 21,000 pairs.
  - `forgetting_a_word_takes_its_pairs_and_corrections`: no key or value of the serialised store still holds the word.
  - `another_version_does_not_decode`.
- [ ] **Step 2:** Run `cargo test -p gokeys-smart learned`. Expected: does not compile, `Learned` missing.
- [ ] **Step 3: Implement `learned.rs`** with the interface above. Add `serde = { workspace = true }` to the crate and `Serialize, Deserialize` to `Choice`; `serde_json` is a dev-dependency only.
- [ ] **Step 4:** Run the same command. Expected: PASS. `git diff Cargo.lock` shows no new `[[package]]`.
- [ ] **Step 5: Commit** `feat(smart): a store for what a person's typing teaches`

### Task 2: Decisions ask the store

**Files:** Modify `crates/gokeys-smart/src/lib.rs` (`flips` at 716, lookup at 928, `learn`…`flips()` at 1717–1746); test `crates/gokeys-smart/tests/smart.rs`.

**Interfaces**
- Consumes: Task 1.
- Produces, replacing `learn`, `forget`, `flips`:

```rust
impl Smart {
    pub fn learned(&self) -> &Learned;
    pub fn learned_mut(&mut self) -> &mut Learned;
    pub fn set_learned(&mut self, learned: Learned);
    pub fn learn_after(&mut self, previous: &str, word: &Typed, choice: Choice, text: &str);
    /// The text a word can only be, or `None` when it has two readings.
    pub fn only_reading(&self, word: &Typed) -> Option<String>;
}
```

`learn_after` keeps today's rule: two everyday readings are remembered for the neighbour, anything else for every sentence. `only_reading` answers the text when keys and composed are equal, the Vietnamese reading when it is listed and the keys are no English, borrowed or chat word, and the keys when they are English and the composed text is neither listed nor a chat form.

- [ ] **Step 1: Write the failing tests**
  - `a_word_corrected_in_three_phrases_is_right_in_a_fourth`, through `decide`.
  - `only_reading_is_silent_about_two_readings`: `car`/`cả` and `how`/`hơ` → `None`; `brief`/`brief` → `brief`; `dduwowcj`/`được` → `được`.
  - Existing flip tests move to the new calls with their expectations unchanged.
- [ ] **Step 2:** Run `cargo test -p gokeys-smart`. Expected: does not compile.
- [ ] **Step 3: Implement**, deleting `flips`. Use counts do not change a score yet.
- [ ] **Step 4:** Run `cargo test -p gokeys-smart` (PASS), then `smart_eval --mode smart --split dev` for `telex`, `telexmid`, `vni`, `vnimid` before and after. Expected: identical output for all four.
- [ ] **Step 5: Commit** `feat(smart): three corrections make a word right everywhere`

### Task 3: Learn from typing

**Files:** Modify `crates/gokeys-core/src/config.rs:110,204`, `crates/gokeys-daemon/src/{smart.rs,processor.rs}`; create `tests/common/mod.rs`, `tests/learning.rs`; modify `tests/smart.rs` to use `common`.

**Interfaces**
- Consumes: Tasks 1 and 2.
- Produces:

```rust
// Config
pub learn_typing: bool,                          // serde default false
// SmartTyping
pub fn set_learning(&mut self, on: bool);        // off: starts from an empty store, flips last for the session as today
// Processor
pub fn set_learned(&mut self, learned: Learned); // kept while smart typing is off, applied when it loads
pub fn learned(&self) -> Option<&Learned>;       // None unless learning is on
pub fn learned_mut(&mut self) -> Option<&mut Learned>;
pub fn learned_changed(&mut self) -> bool;       // true once after a change
```

Signals, all in `SmartTyping`:

| Signal | Call |
|---|---|
| Flip reached the field | `learn_after` |
| Shown text is the keys without their doubled last letter, and those shorter keys have two readings (`carr`) | `learn_after` for the shorter keys, as typed |
| Word deleted whole by Backspace, and the next word shows its other reading | the same, but only the second time it happens |
| `only_reading` is `Some`, or a stored correction decided the word | `used` |

`used` gets a previous word only when that word was itself counted or corrected. The first word of a line waits until a second follows; `clear()`, or a word ended by a key that types no character, drops it.

- [ ] **Step 1:** Move `World`, `Field` and the key helpers to `tests/common/mod.rs`. Run `cargo test -p gokeys-daemon --test smart`. Expected: PASS, same number of tests.
- [ ] **Step 2: Write the failing tests** in `tests/learning.rs`, with `learn_typing` on unless said otherwise
  - `a_flip_survives_a_restart`: flip `thuê car`, move `to_save()` into a new `World`, type `thuee car `: the field holds `thuê car `.
  - `a_doubled_last_key_is_a_correction`: `thuee carr ` then `thuee car ` gives `thuê car `. `less`, `off` and `class` record no correction.
  - `deleting_and_retyping_counts_the_second_time`.
  - `a_word_left_alone_proves_nothing`: type `car ` in ten sentences without correcting: `word("car") == 0`, `word("cả") == 0`, no correction.
  - `vni_corrections_are_saved`: under VNI, `ca3` corrected to `cả` is in `to_save()`.
  - `nothing_private_reaches_the_file`: type each five times — text under Secure Input, text in an excluded app, `/var/log`, `a@b.com`, `car_id`, `482913`, `G-482913`, `[secret]`, a macro that expands, and `hunter` alone on a line ended by Return. The JSON of `to_save()` contains none of them, nor their parts.
  - `english_mode_and_the_switch_off_learn_nothing`.
  - Run the body of `random_typing_never_damages_the_text_around_a_word` with learning on as well.
- [ ] **Step 3:** Run `cargo test -p gokeys-daemon --test learning`. Expected: does not compile.
- [ ] **Step 4: Implement** the flag, the signals and the exclusions.
- [ ] **Step 5:** Run `cargo test -p gokeys-daemon`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(smart): learn from corrections and from words with one reading`

### Task 4: Keep it on disk

**Files:** Modify `crates/gokeys-daemon/src/{config_file.rs:299,problems.rs:15,host.rs,lib.rs,ipc.rs}`; tests in `tests/learning.rs` and `config_file.rs`.

**Interfaces**
- Consumes: the `Processor` calls of Task 3.
- Produces:

```rust
// config_file
pub fn write_private_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()>; // temporary created 0600
// problems::Document::Learned
// Host (in_memory() reads and writes nothing)
pub fn load_learned(&mut self) -> Learned;
pub fn save_learned(&self, learned: &Learned) -> io::Result<()>;
pub fn delete_learned(&self) -> io::Result<()>;   // learned.json, its temporary and every .bad-* copy
// ipc
Request::{GetLearned, ForgetLearned(String), ClearLearned}
Response::Learned(Vec<LearnedWord>)               // the reply to all three
```

`PROTOCOL_VERSION` becomes 6. `poll()` saves when something changed and 30 s have passed; `stop()` and switching the setting off save at once. Only the copy from `to_save()` is taken under the processor lock, never the file write. `write_json` and `write_private_json` share one body. Messages for a damaged file: "Tệp từ đã học bị hỏng nên goKeys đã để nó sang một bên và học lại từ đầu." and "Tệp từ đã học bị hỏng, goKeys học lại từ đầu và không ghi đè lên tệp đó."

- [ ] **Step 1: Write the failing tests**
  - `the_file_is_private_and_so_is_its_temporary`: mode `0600`.
  - `it_writes_at_most_every_thirty_seconds_and_on_stop`, with the clock passed in as an `Instant`.
  - `a_damaged_or_newer_file_is_set_aside_and_typing_goes_on`.
  - `clearing_removes_the_damaged_copies_too`.
  - `nothing_deleted_comes_back`: learn, clear, `stop()`: no file. Learn, forget one word, `stop()`: the word is nowhere in the file.
  - `off_keeps_the_file_and_on_reads_it_again`, with a change still unsaved when it is switched off.
  - `a_full_store_does_not_hold_up_a_key`: 5,000 words and 20,000 pairs, `to_save()` under 5 ms in a release build (`#[cfg_attr(debug_assertions, ignore)]`).
- [ ] **Step 2:** Run `cargo test -p gokeys-daemon learn`. Expected: does not compile.
- [ ] **Step 3: Implement.** If the 5 ms test fails, split the copy over several ticks rather than raise the limit.
- [ ] **Step 4:** Run `cargo test -p gokeys-daemon` and `cargo test --release -p gokeys-daemon a_full_store`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(daemon): keep what was learned on this Mac, and delete it on request`

### Task 5: Use counts, measured on simulated people

**Files:** Create `data/smart/eval/people.tsv`; modify `tests/learning.rs`, `crates/gokeys-smart/src/lib.rs` (`Tuning`, `decide_inner`), `data/smart/README.md` if it lists the eval files.

**Interfaces — Produces:** `Tuning { own_word: f32, own_pair: f32, own_limit: f32, .. }`. Together the personal counts add at most `own_limit` to a reading.

`people.tsv` has the columns `person`, `week`, `text`, with `{en:…}` marks as in `dev.tsv`. Four people (office developer, student, shop owner, gamer), four weeks, 60 sentences a week. Each has about 30 own names and words that come back in **new** sentences. The sentences are written before any weight is chosen. The shop owner and the gamer are held out: they are run once, after the weights are fixed.

A simulated person types a sentence into `World`, compares each word with what they meant, and presses ⌃⌥Z when it is wrong and they notice (4 times in 5, fixed seed).

- [ ] **Step 1: Write the failing tests**
  - `people_make_fewer_corrections_every_week`: for each person, mistakes per 1,000 words in week 4 are at least 30% below week 1. Prints person, week, and mistakes with learning off, corrections only, and corrections plus counts.
  - `never_correcting_changes_nothing`: after four weeks without a flip, every word of `people.tsv` with two readings gets the same guess as on day one.
  - `a_strangers_habits_do_no_harm`: after the gamer's four weeks, the dev sentences score no worse than with nothing learned.
  - `counts_never_beat_a_correction`.
- [ ] **Step 2:** Run `cargo test --release -p gokeys-daemon --test learning -- --nocapture`. Record the corrections-only numbers.
- [ ] **Step 3: Implement the personal scores**: `100 * ln` of the count, like the built-in lists, added to the reading and its pair and capped by `own_limit`. Choose the weights on the developer and the student only.
- [ ] **Step 4: Decide.** Keep the counts if they lower week-4 mistakes for the tuned people and do not raise them for the held-out ones. Otherwise set the weights to 0, stop, and show the owner both curves before going on.
- [ ] **Step 5:** Run the gate and repeat the four `smart_eval` runs of Task 2. Expected: PASS, and identical to today with nothing learned.
- [ ] **Step 6: Commit** `feat(smart): a person's own words and pairs tip close guesses`

### Task 6: Settings

**Files:** Modify `apps/settings/ui/{copy.js,app.js,common.js,look.css}`, `apps/settings/src/app/{commands.rs,mod.rs}`, `apps/settings/README.md`, and the probes in `apps/settings/checks/`. Read `docs/gokeys/ui/guided-setup/README.md` first.

**Interfaces**
- Consumes: the three requests of Task 4.
- Produces: commands `learned`, `forget_learned(text)`, `clear_learned`, each returning the list.

Copy: title "Học từ cách gõ của bạn"; note "Nhớ từ bạn hay dùng và từ bạn đã sửa · Chỉ lưu trên máy này"; row "Đã học N từ", "Xem", "Xoá tất cả"; empty "Chưa học từ nào"; search "Tìm từ"; confirm "Xoá tất cả từ đã học?" with "Xoá" and "Huỷ".

- [ ] **Step 1: Add failing checks** to the actions and controls probes: the row sits directly under `smart_typing` and is disabled while that is off; the switch sends only `learn_typing`; "Xoá tất cả" sends nothing before "Xoá"; deleting a word sends that word and moves focus to the next row; a live update keeps the search text and the focus; with no daemon the list row is hidden.
- [ ] **Step 2:** Run `check-actions.sh` and `check-controls.sh` in `apps/settings`. Expected: the new checks FAIL.
- [ ] **Step 3: Implement**, reusing `ask(detail, answers)` at `app.js:1288` and the macro table's row and delete button. The count row shows while the switch is on or a file remains, so what was kept can still be deleted after switching off.
- [ ] **Step 4:** Run `node apps/settings/check-design.mjs`, `check-actions.sh`, `check-controls.sh`, `check-layout.sh`. Expected: PASS. Look at the row, the list and the confirm in both themes, by keyboard and with reduced motion.
- [ ] **Step 5: Commit** `feat(settings): see, search and delete what goKeys learned`

### Task 7: README, notes and a real run

**Files:** Modify `README.md:15`, `CHANGELOG.md` (`## Sắp tới`).

- [ ] **Step 1:** Replace the README line with the spec's sentence, word for word. Add the feature to the changelog in natural Vietnamese, including that it is off by default.
- [ ] **Step 2:** Run the whole gate and the `reuse-guardian` check; fix what they find.
- [ ] **Step 3:** Install with `GOKEYS_SIGN_ID="goKeys Release" bash scripts/install-macos.sh`, turn `learn_typing` on for the owner as agreed, and check that `gokeysd status` is healthy. No typing is simulated on the real keyboard.
- [ ] **Step 4: Commit** `docs: what goKeys learns, and where it stays`, push, and wait for CI.
- [ ] **Step 5:** Report the curve. A release waits for the owner's yes.
