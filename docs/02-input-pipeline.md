# 02 - The Vietnamese input engine: keystroke to text, and how to port it

Status: forensic + design note for the VieKeys rewrite.
Owner: `engine` (swarm "VieKeys: OpenKey forensics + rewrite options").
Scope: `Sources/OpenKey/engine/` (the pure-C++ part) and the host contract it
implements. The app layer (event tap, accessibility, smart switch, tray UI) is
out of scope here and covered by `01-liveness.md`, `03-platform-migration.md`,
`04-ui-options.md`.

Everything below was read out of the code and then **re-verified by execution**
through `docs/harness/` (503 golden vectors, see §11). Where a statement
describes behaviour that looks like a bug, the golden vector that pins it is
named.

---

## 1. What the engine is, exactly

| file | lines | role |
|---|---|---|
| `Engine.cpp` | 1558 | the state machine: `vKeyHandleEvent`, spelling gate, mark placement, grammar pass, macro bookkeeping |
| `Vietnamese.cpp` | 576 | all data tables: vowel/cluster/consonant tables, the 5 output code tables, keycode<->char map |
| `Macro.cpp` | 293 | macro table (`map<vector<Uint32>, MacroData>`), lookup, capitalisation variants, disk format |
| `ConvertTool.cpp` | 180 | bulk re-encoding of an existing string (the "convert tool"), not part of typing |
| `SmartSwitchKey.cpp` | 73 | per-app language memory; **never called by the engine** |
| `DataType.h` | 156 | bit masks, `vKeyHookState`, input-type/event enums |
| `Engine.h` | 245 | the `extern int` config surface + entry points |

Public API (declared `Engine.h`, defined `Engine.cpp`):

```c++
void* vKeyInit();                     // reset word state, return &HookState
void  vKeyHandleEvent(vKeyEvent, vKeyEventState, Uint16 data,
                      Uint8 capsStatus = 0, bool otherControlKey = false);
void  startNewSession();
void  vEnglishMode(vKeyEventState, Uint16 data, bool isCaps, bool otherControlKey);
void  vTempOffSpellChecking();        // flip vCheckSpelling
void  vSetCheckSpelling();            // remember the user's spelling setting
void  vTempOffEngine(bool off = true);
Uint32 getCharacterCode(const Uint32& data);
```

The engine is **layout-agnostic and screen-agnostic**: it is fed key *codes*
(macOS virtual keycodes by default, see `engine/platforms/mac.h`), and it
returns a *rewrite plan* that the host applies to its own text field.

### Verified build facts (not assumptions)

* The engine compiles standalone; the swarm brief's claim that only
  `_vAllowConsonantZFWJ`, `_vAutoCapsMacro`, `_vCheckSpelling` are missing is
  **wrong for this fork**: the brief's command includes `Eng.cpp`, which does
  not exist here. The real command is

  ```
  clang++ -std=c++17 -w -I Sources/OpenKey/engine \
      Engine.cpp Vietnamese.cpp ConvertTool.cpp Macro.cpp SmartSwitchKey.cpp
  ```

  and it leaves **13** undefined globals (`_vAllowConsonantZFWJ`,
  `_vAutoCapsMacro`, `_vCheckSpelling`, `_vCodeTable`, `_vFreeMark`,
  `_vInputType`, `_vQuickEndConsonant`, `_vQuickStartConsonant`,
  `_vQuickTelex`, `_vRestoreIfWrongSpelling`, `_vUpperCaseFirstChar`,
  `_vUseMacro`, `_vUseModernOrthography`). `docs/harness/shim.cpp`
  defines exactly those.
* The macOS defaults live in
  `Sources/OpenKey/macOS/ModernKey/AppDelegate.m` and are mirrored by the
  shim: `vInputType=0` (Telex), `vCodeTable=0` (Unicode), `vCheckSpelling=1`,
  `vUseMacro=1`, everything else 0.
  One trap: the static initialisers say `vUseModernOrthography = 1`
  (`AppDelegate.m:33`) but `loadDefaultConfig` — first launch and "reset to
  default" — writes `0`, i.e. **old** orthography (`AppDelegate.m:296`). Both
  behaviours are pinned by the `ortho.modern.*` / `ortho.old.*` pairs; the
  shim keeps the static initialiser (modern = 1) so a case that says nothing
  is modern.

## 2. The host contract

`vKeyHandleEvent` writes everything into one global `vKeyHookState HookState`
(`DataType.h`) and the host reads it after every key:

```c++
struct vKeyHookState {
    Byte code;            // 0 do-nothing, 1 process, 2 break-word (never produced), 3 restore, 4 macro
    Byte backspaceCount;  // characters to delete before inserting
    Byte newCharCount;    // characters in charData to insert
    Byte extCode;         // 0 = none, 1 = word break, 2 = delete key, 3 = normal key, 4 = grammar rewrite
    Uint32 charData[32];  // the characters, newest first: insert charData[newCharCount-1] .. charData[0]
    vector<Uint32> macroKey, macroData;
};
```

The macOS host (`OpenKey.mm`, callback around line 713) applies it like this —
this *is* the semantics the Rust port must reproduce:

```text
vKeyHandleEvent(Keyboard, KeyDown, keycode, shiftOrCapsLock ? 1|2 : 0, ctrl/opt/cmd ? true : false)

if code == vDoNothing:                      # consume = false
    the original key event passes through   # the OS types the normal character,
                                            # and the engine has already recorded it
                                            # in TypingWord
elif code in {vWillProcess, vRestore, vRestoreAndStartNewSession}:
    delete backspaceCount characters
    insert charData[newCharCount-1] ... charData[0]
    if code != vWillProcess:                # vRestore / vRestoreAndStartNewSession
        replay the current key              # the key is typed literally after the rewrite
    if code == vRestoreAndStartNewSession:
        startNewSession()
elif code == vReplaceMaro:
    delete backspaceCount characters        # == macroKey.size() at lookup time
    insert macroData[0] ... macroData[n-1]  # forward order, unlike charData
    replay the current key                  # the word-break key that triggered the macro
```

`extCode` is only host bookkeeping — the engine never consumes it:

* `1` word break: reset the host's "characters I typed" bookkeeping;
* `2` the Delete key was pressed (the host must pass the real backspace
  through; the engine only drops its own word entry);
* `3` normal key;
* `4` "the engine rewrote earlier characters" — used with `checkGrammar` and
  `reverseLastStandaloneChar`; the macOS host skips its autocomplete fix-up for
  these.

**In-place rewrite, not append.** Almost every Vietnamese transformation shows
up as `delete k` + `insert m` where both counts can be > 0 (a tone on `uowf`
sends `backspaceCount = 3`, `newCharCount = 3`). A port that only ever appends
cannot express the engine's output.

### Host bookkeeping the engine is blind to (`syncKey`)

For the "double code" tables (VNI Windows = 2, Unicode compound = 3) one engine
character can occupy two host characters, and macOS needs an extra backspace
when deleting it. The macOS host keeps a `_syncKey` stack
(`InsertKeyLength()` at `OpenKey.mm:248`, consumed at `:722`). The engine
neither produces nor reads it: it counts *characters*, the host maps
characters to code units. A cross-platform port must keep an equivalent
per-word "units per character" map next to the text it wrote.

## 3. The config surface

13 globals are read by the engine. They become `EngineConfig` fields in Rust;
nothing else is needed by the core.

| global | values | effect |
|---|---|---|
| `vInputType` | 0 Telex, 1 VNI, 2 SimpleTelex1, 3 SimpleTelex2 | selects `ProcessingChar[][]` (tone/modifier keys), `IS_SPECIALKEY`, and one standalone-`w` branch |
| `vCodeTable` | 0 Unicode, 1 TCVN3, 2 VNI-Windows, 3 Unicode compound, 4 CP1258 | indexes `_codeTable[]` in `getCharacterCode` |
| `vCheckSpelling` | 0/1 | gate for every transformation, see §6; **mutated at runtime** by `vTempOffSpellChecking`/`vSetCheckSpelling` |
| `vUseModernOrthography` | 0 old (`hóa`), 1 modern (`hoá`) | `handleModernMark` vs `handleOldMark` |
| `vFreeMark` | 0/1 | 1 disables the `checkGrammar` re-arrangement pass |
| `vQuickTelex` | 0/1 | `cc→ch, gg→gi, kk→kh, nn→ng, qq→qu, pp→ph, tt→th` (see §7.6) |
| `vRestoreIfWrongSpelling` | 0/1 | on a word break, undo the whole word if it is unspellable |
| `vAllowConsonantZFWJ` | 0/1 | z/f/w/j count as consonants in `_consonantTable` |
| `vQuickStartConsonant` | 0/1 | on break: `f→ph`, `j→gi`, `w→qu` at word start |
| `vQuickEndConsonant` | 0/1 | on break: `g→ng`, `h→nh`, `k→ch` at word end |
| `vUseMacro` | 0/1 | macro expansion on a word-break key |
| `vAutoCapsMacro` | 0/1 | `Btw`/`BTW` match `btw` and capitalise the expansion |
| `vUpperCaseFirstChar` | 0/1 | capitalise the first letter of a word after `.` or Return |

`Engine.h` declares **22** `extern int` globals in total. 13 are read by the
engine (§ above); these **9** are declared but have **0 reads** in any engine
`.cpp` (verified by `grep -c` over `Engine.cpp`, `Vietnamese.cpp`,
`ConvertTool.cpp`, `Macro.cpp`, `SmartSwitchKey.cpp` - each name occurs only in
its `Engine.h` declaration):

`vLanguage`, `vSwitchKeyStatus`, `vFixRecommendBrowser`,
`vUseMacroInEnglishMode`, `vUseSmartSwitchKey`, `vTempOffSpelling`,
`vTempOffOpenKey`, `vRememberCode`, `vOtherLanguage`.

Four further names show up in the app layer but are **not engine symbols at
all** - not in `Engine.h`, and absent from the whole `Sources/OpenKey/engine`
tree (including `platforms/{mac,win32,linux}.h`): `vSendKeyStepByStep`,
`vShowIconOnDock`, `vPerformLayoutCompat`, `vFixChromiumBrowser`. They are host
code (`AppDelegate.m`, `OpenKey.mm`, `ViewController.m`, the win32
`stdafx.h`); do not count them as part of the engine's config surface.

Two consequences for the port:

* **Vietnamese/English switching is a host concern.** The engine always
  transforms; `vLanguage` never reaches it. The host decides whether to call
  `vKeyHandleEvent` or `vEnglishMode` (the latter only does macro expansion).
* Smart-switch, the tray menu, and the "hotkey" handling are pure host code.

## 4. The word model

One word is a fixed 32-entry array of packed `Uint32` (`MAX_BUFF`, `TypingWord`):

| bits | meaning |
|---|---|
| 0-15 | keycode (`KEY_A` … `KEY_EQUALS`) **or** character code, depending on bit 25 |
| 16 | `CAPS_MASK` – this entry is upper case |
| 17 | `TONE_MASK` – circumflex: `â ê ô`, and "Đ" on `KEY_D` |
| 18 | `TONEW_MASK` – breve/horn: `ă ơ ư` |
| 19-23 | `MARK_MASK` – one of `MARK1..5` = sắc, huyền, hỏi, ngã, nặng |
| 24 | `STANDALONE_MASK` – produced by the standalone `w`/`[`/`]` trick |
| 25 | `CHAR_CODE_MASK` – 0 = still a keycode, 1 = already a code-table character |

Consequences a port must absorb:

* `TONE_MASK`/`TONEW_MASK` are **not** tone bits; they are the
  circumflex/breve-horn modifiers. Tones live in `MARK_MASK`. `KEY_D|TONE_MASK`
  means "đ" — the same bit, overloaded.
* `ư` and `ơ` are *not* stored as `KEY_W`: they are `KEY_U|TONEW_MASK` and
  `KEY_O|TONEW_MASK`. `ă` is `KEY_A|TONEW_MASK`, `â` is `KEY_A|TONE_MASK`,
  `ê` is `KEY_E|TONE_MASK`, `ô` is `KEY_O|TONE_MASK`.
* Therefore "the character on screen" is only materialised at the end by
  `getCharacterCode()` (§8); everything in between is keycode + flags.

Side state that must survive between keystrokes:

| state | purpose |
|---|---|
| `TypingWord[32]`, `_index` | current word |
| `KeyStates[32]`, `_stateIndex` | raw keys of the word, for `vRestoreIfWrongSpelling` |
| `_typingStates` (`list<vector<Uint32>>`) | stack of finished words/space runs, so Backspace at position 0 can restore the previous word |
| `_longWordHelper` | entries pushed out of the 32-slot window when a word gets longer |
| `_specialChar` | pending punctuation keys (see §9) |
| `_spaceCount` | pending spaces |
| `tempDisableKey` | "spelling is broken, pass keys through" latch (§6) |
| `_upperCaseStatus` | 0 none, 1 after `.`, 2 after Return / "capitalise next word" |
| `_hasHandledMacro`, `_hasHandleQuickConsonant`, `_willTempOffEngine` | one-shot latches |
| `HookState.macroKey` | keys typed since the last break, for macro lookup |
| `_useSpellCheckingBefore` | the user's spelling setting, restored at every session start |

## 5. One keystroke, in order

`vKeyHandleEvent` (Engine.cpp:1314) is one big if/else. The order matters —
reproduce it literally.

```text
1. isCaps = (capsStatus == 1) || (capsStatus == 2)          # Shift or CapsLock

2. BREAK BRANCH, entered when any of:
      (IS_NUMBER_KEY(data) && capsStatus == 1)   # Shift+digit = symbol
   || otherControlKey
   || isWordBreak(event, state, data)            # Esc Tab Enter Return arrows , . / ; ' \ - = ` ; Mouse
   || (_index == 0 && IS_NUMBER_KEY(data))
   →
     hCode = hBPC = hNCC = 0, hExt = 1
     a. macro?          vUseMacro && isMacroBreakCode(data) && !_hasHandledMacro && findMacro()
                        -> hCode = vReplaceMaro, hBPC = macroKey.size()
     b. quick consonant? (vQuickStartConsonant||vQuickEndConsonant) && !tempDisableKey
                        && isMacroBreakCode(data) -> checkQuickConsonant()
     c. restore?        vRestoreIfWrongSpelling && isWordBreak: force checkSpelling(true);
                        if tempDisableKey && !checkRestoreIfWrongSpelling(vRestoreAndStartNewSession)
                        -> hCode = vDoNothing
     d. _isCharKeyCode = (state == KeyDown) && data ∈ _charKeyCode
        (the 21 printable keys: ` 1..0 - = [ ] \ ; ' , . /)
        if !_isCharKeyCode: _specialChar.clear(); _typingStates.clear()
        else:               saveWord() (or saveWord(KEY_SPACE, _spaceCount));
                            _specialChar.push_back(data|caps); hExt = 3
     e. if hCode == vDoNothing: startNewSession(); vCheckSpelling = _useSpellCheckingBefore;
                                _willTempOffEngine = false
        else if hCode == vReplaceMaro || _hasHandleQuickConsonant: _index = 0
     f. macro bookkeeping: _isCharKeyCode ? macroKey.push_back(data|caps) : macroKey.clear()
     g. upper-case-first: data == '.' -> status 1; Return/Enter -> status 2; else 0

3. SPACE
     if !tempDisableKey && vCheckSpelling: checkSpelling(true)        # force vowel check
     a. macro   -> vReplaceMaro, hBPC = macroKey.size(), _spaceCount++, _hasHandledMacro = true
     b. quick consonant (same gate, !tempDisableKey) -> _spaceCount++
     c. vRestoreIfWrongSpelling && tempDisableKey -> checkRestoreIfWrongSpelling(vRestore)
     d. else hCode = vDoNothing, _spaceCount++
     macroKey.clear() if vUseMacro
     if vUpperCaseFirstChar && status == 1: status = 2
     if _spaceCount == 1: saveSpecialChar() or saveWord()
     vCheckSpelling = _useSpellCheckingBefore; _willTempOffEngine = false

4. DELETE (backspace, keycode 51)
     hCode = vDoNothing, hExt = 2
     drop from _specialChar, else _spaceCount, else _index-- (+ _longWordHelper shuffle,
     checkSpelling()), hBPC = hNCC = 0
     if _index == 0: startNewSession(); _specialChar.clear(); restoreLastTypingState()
     else:           checkGrammar(1)                  # the only grammar call with delta != 0/-1

5. _willTempOffEngine: hCode = vDoNothing, hExt = 3, return

6. NORMAL KEY
     if _spaceCount > 0: startNewSession(); saveWord(KEY_SPACE, _spaceCount); _spaceCount = 0
     else if _specialChar.size() > 0: saveSpecialChar()
     insertState(data, isCaps)                        # KeyStates += raw key
     if !IS_SPECIALKEY(data) || tempDisableKey:
         quick telex? (vQuickTelex && IS_QUICK_TELEX_KEY(data)) -> handleQuickTelex(); return
         else hCode = vDoNothing, hExt = 3, insertKey(data, isCaps)
     else:
         hExt = 3; handleMainKey(data, isCaps)
     if !vFreeMark && !IS_KEY_D(data):
         checkGrammar(hCode == vDoNothing ? -1 : 0)
     if hCode == vRestore: insertKey(data, isCaps); _stateIndex--
     if vUseMacro: rebuild macroKey from the rewrite
     if vUpperCaseFirstChar && _index == 1 && status == 2: upperCaseFirstCharacter()
     if IS_BRACKET_KEY(data) && (hData[0] is a bracket || input type is SimpleTelex1/2):
         close the word, _index = 0, tempDisableKey = false, _specialChar.push_back(data)
```

`IS_SPECIALKEY` (DataType.h) is the set of keys the transformation path may
consume: Telex `{w e r o [ ] a s d f j z x}`, VNI `{0..9}`, SimpleTelex1
`{w e r o a s d f j z x}` (no brackets), SimpleTelex2 the same as 1.
Everything else is inserted verbatim.

## 6. The spelling gate (`checkSpelling`, Engine.cpp:176)

`insertKey()` calls `checkSpelling()` after every appended key when
`vCheckSpelling` is on. It sets two flags and one latch:

* `_spellingOK` – the consonant skeleton is valid;
* `_spellingVowelOK` – the vowel cluster is valid (only verified when
  `forceCheckVowel`, which happens on space and on word break);
* `tempDisableKey = !(_spellingOK && _spellingVowelOK)` – while set, the next
  keys bypass all transformation (they are inserted verbatim, `hExt = 3`).

Algorithm, in this order:

1. `_spellingEndIndex = _index`, minus one if the last key is `]`.
2. **First consonant**: if entry 0 is a consonant, match it against
   `_consonantTable` ({ngh ph th tr gi ch nh ng kh gh g c q k t r h b m v n l x p
   s d f w z j}, with `CONSONANT_ALLOW_MASK` on f/w/z/j and
   `END_CONSONANT_MASK` on f/w/j). The comparison masks those bits out only
   when `vQuickStartConsonant` (start) / `vQuickEndConsonant` (end) /
   `vAllowConsonantZFWJ` (allow) is on — so **turning quick consonants on
   silently makes `f…`, `w…`, `j…` words spellable**, which is what lets
   `fanh → phanh` work at all (`quickstart.fanh`).
   If the consonant runs exactly to the end of the word, the word is OK
   ("for `d` case").
3. `VSI = k = j`, with two special cases: `qu` (skip the `u` after `q`) and
   `gi` (start the vowel at `i`).
4. Take up to 3 vowels; `VEI = k`.
5. If a vowel was found: with `forceCheckVowel` and more than one vowel, the
   cluster must appear in `_vowelCombine`; otherwise a single vowel passes.
6. **End consonant**: match `_endConsonantTable` ({t p c n m g k h ch nh ng})
   from `k`; the word is OK when the table run reaches the end.
7. **Mark restriction**: a word ending in `ch` may not carry `~ \` ?`, and a
   word ending in `t` may not carry them either, unless the mark is on the
   vowel right before.

`tempDisableKey` is the reason half of the "weird" golden outputs look weird,
and it is *not* purely "invalid word": see the `ư` quirk below.

### Known quirks in the gate (all pinned by golden vectors)

* `word` → `ưỏd` (`telex.literal.word`). A standalone `w` stores
  `KEY_U|TONEW_MASK`, so entry 0 is a **vowel**, the vowel scan runs over
  `ưo`, `_spellingOK` becomes true, and `r` is then free to become a mark.
* `ie` + mark → `íe` (`telex.cluster.ie.*`): without the double `e` the cluster
  is not `iê`, and `handleModernMark` rule 3.1 puts the mark on the `i`.
* `test` → `tét`, `text` → `tẽt` (`telex.literal.*`): `s`/`x` are tone keys
  whenever the word is still spellable, so a low-case English word gets a
  Vietnamese tone. This is the classic "OpenKey mangles my English" report —
  it is *by design* in Vietnamese mode.
* Shift+digit is always a word break (`(IS_NUMBER_KEY(data) && capsStatus == 1)`),
  so `@ # $ …` end the word without touching it.

## 7. The transformation path (`handleMainKey`, Engine.cpp:1055)

Dispatch order, first match wins:

1. **`z`** (`IS_KEY_Z`, input-type dependent: in VNI the `z` is *not* a
   remove-mark key, `0` is) → `removeMark()`: delete `MARK_MASK` from every
   vowel in the word; if nothing changed, `z` is inserted literally (`asz` →
   `a`, `aszz` → `az`, `oiz` → `oiz`; see `telex.undo.*`).
2. **`[`** → `checkForStandaloneChar(data, caps, KEY_O)` → `ơ`; **`]`** →
   `ư`. `[` at position 0 inserts `[` and then *rewrites the last entry* to
   `KEY_O|TONEW_MASK|STANDALONE`. A second `[` escapes it (`[[` → `[`).
3. **`d`** (`IS_KEY_D`, in VNI also `9`) → `insertD`: walk back to the `d`,
   set/clear `TONE_MASK` on it (= đ), re-send the tail. `dd` → `đ`, `ddd` →
   `dd` (the third `d` restores and is re-inserted literally), `dddd` → `dđ`.
   `d` after a consonant always un-latches `tempDisableKey`.
4. **mark keys** (`s f r x j`, in VNI `1 2 3 4 5`) → for every table in
   `_vowelForMark`, `checkCorrectVowel()` decides whether the mark key belongs
   to this word:
   * the word must end with one of the table's suffix patterns;
   * the `qu` prefix is excluded;
   * `ch`/`t` endings reject `~ \` ?` (`checkCorrectVowel`);
   * a doubled last letter rejects the mark.
   On success → `insertMark(markMask)`; on failure the key is inserted
   literally.
5. **vowel modifiers** (`a e o w`, in VNI `6 7 8`): for every pattern in
   `_vowel[key]`, `checkCorrectVowel`; on success:
   * `IS_KEY_DOUBLE` (`a e o` in Telex, `6` in VNI) → `insertAOE`: clears
     `TONEW` on the vowel span, toggles `TONE_MASK` on the last matching
     letter → `aa`→`â`, `ee`→`ê`, `oo`→`ô`, `a6`/`e6`/`o6` in VNI;
   * `IS_KEY_W` → `insertW` (§7.1).
6. otherwise `insertKey` (or, for `w` outside SimpleTelex1, the standalone-`w`
   path).

### 7.1 `insertW` – the `w` key (Engine.cpp:871)

`w` is four different things depending on context; this is the single most
bug-prone corner of the engine.

* Multi-vowel word (§7.2): if the vowel span already carries `TONEW`, `w`
  **restores** it (deletes the horns) and latches `tempDisableKey`; otherwise it
  adds horns: `uo`→`ươ` (with special cases for `th`/`q` prefixes), `ua/ui/uu/oi`
  → horn on the first vowel, `io/oa` → horn on the second, everything else
  → do nothing.
* Single letter:
  * `a`→`ă`, `o`→`ơ`, `u`→`ư` (set `TONEW`, clear `TONE`);
  * a letter that already has `TONEW` → restore (delete the modifier) and
    latch; for standalone `u` it becomes a literal `w`, for standalone `o` it
    restores to `o`;
  * anything else → `tempDisableKey`, `hCode = vDoNothing`.
* Word length 0 → insert the key and rewrite it to `KEY_U|TONEW|STANDALONE`
  → `w` = `ư`. Length 1 → same unless the first letter is in
  `_standaloneWbad = {w e y f j k z}`. Length 2 → only for
  `_doubleWAllowed = {tr th ch nh ng kh gi ph gh}`.
* `w` is skipped entirely in SimpleTelex1 (`simple1.ws` → `ws`, `simple2.ws`
  → `ứ`), and those two input types differ in nothing else.

### 7.2 `insertAOE` / `insertD`

Both are "toggle the modifier on the last matching letter and re-send the whole
tail from that letter": `hBPC = _index - position`, `hNCC = hBPC`, `hData` is
filled newest-first. `insertAOE` first clears `TONEW_MASK` across the whole
vowel span, so `aw` then `a` (i.e. `awa`) rewrites `ă` to `â`.

### 7.3 `insertMark` and mark placement

`insertMark` (§6 of the code) finds the vowel span (`findAndCalculateVowel`),
asks `handleModernMark` or `handleOldMark` where the mark belongs
(`vowelWillSetMark`), and then:

* if that position already carries the same mark → **duplicate = restore**:
  clear all marks, `hCode = vRestore`, latch `tempDisableKey`. That is why
  `ass` → `as` and `aass` → `âs` (the duplicate key is re-typed literally; the
  modifier bits are kept, only the mark is removed).
* else clear other marks, set this one, re-send `VSI.._index-1`.

`findAndCalculateVowel` (Engine.cpp:560) scans backwards; `gi` and `qu` stop
the vowel run (`gìn`, `quá`), and the `u` of `qu` is removed from the span.

`handleModernMark` (629) encodes the modern rules, in this order — the last
assignment wins:

| word shape | mark goes to |
|---|---|
| default | last vowel (`VEI`) |
| 3 vowels `oai uyu oeo uya` | 2nd vowel |
| `oi ai ui` | 1st vowel |
| `…ay` | the `a` |
| `uo` | the `o` |
| 2nd vowel is `o`/`u` | `VEI-1` |
| 1st vowel is `o`/`u` | `VEI` |
| `ie iê yê uô ươ` (and their `TONEW` forms) | if followed by `p t m n o u i c ch nh ng` → 2nd vowel, else 1st |
| `ia iu io` (not after `g`) | 1st vowel; after `g` → 2nd |
| `ua` (not after `q`, and no end consonant) | 1st vowel; after `q` → 2nd |
| `oo` | last vowel |

Rule 3.2 in that function (`ia`, `ya`, `ua`, `ưu`) is dead code — every one of
its conditions compares `CHR(VSI)` with two different letters at once (see
§7.7), so those shapes are decided by rule 4. The `ch`/`nh`/`ng` alternatives
inside rule 3.1 are dead the same way; a following `n`/`c` still hits the
single-letter list.

`handleOldMark` (727) is much smaller: first vowel, or 2nd vowel when there are
3 vowels / an end consonant, or on `ê`/`ơ`.

Golden pairs to compare the two: `ortho.modern.*` vs `ortho.old.*`
(`hoas` → `hoá` / `hóa`, `thuys` → `thuý` / `thúy`, `khoes` → `khoé` / `khóe`).

### 7.4 `checkGrammar` – the late re-arrangement pass (Engine.cpp:290)

Runs after every normal key (skipped when `vFreeMark` is on or the key was `d`),
and after every backspace. It re-runs `findAndCalculateVowel(true)`, then:

1. fixes `uơ`/`ưo` sequences (`thuơn`, `ưoi`, `ưoc`, …) by syncing the two
   `TONEW` bits;
2. **moves a mark** that is no longer on the vowel `insertMark` would pick now
   (this is what makes `o s a` become `oá` in modern mode);
3. emits a rewrite (`backspaceCount = _index - VSI + delta`, `newCharCount`,
   `hExt = 4`) only if something changed.

`vFreeMark = 1` disables exactly this pass; `freemark.on/off.*` in golden shows
the difference (`osa` → `óa` vs `oá`, `usy` → `úy` vs `uý`, `ase` → `áe` vs
`aé`).

### 7.5 `checkQuickConsonant` (1237)

Fires only on a word-break key (space or `, . / ; ' \ - =`), only when the word
is spellable (`!tempDisableKey`), and requires `_index > 1`:

* `vQuickStartConsonant`: if entry 0 is `f`/`j`/`w` → insert the partner
  (`ph`, `gi`, `qu`) and shift the tail right;
* `vQuickEndConsonant`: if the last entry is `g`/`h`/`k` and it is preceded by
  a vowel → expand to `ng`/`nh`/`ch`;
* result: `hCode = vRestore`, `hBPC = _index`, `hNCC = _index + 1`, the whole
  word is re-sent, and `_index` is then zeroed (the word is finished).

Because the `w`→`ư` rewrite happens earlier, `wen` can never become `quen`
(`quickstart.wen` → `ưen `) — a genuine ordering bug, preserve it.

### 7.6 `vQuickTelex` (1195, gate at DataType.h)

`IS_QUICK_TELEX_KEY(code)` requires the *same letter typed twice* and
`code ∈ {c g k n q p t}` — **`u` is missing even though `_quickTelex` contains
`KEY_U → "uu"`**, so the documented `uu → ươ` shortcut is unreachable.
`quicktelex.uu` → `uu` pins that bug. The shortcut replaces the previous letter
with the pair (`hBPC = 1`, `hNCC = 2`) and returns immediately — it skips
spelling, grammar, macro and bracket handling.

### 7.7 Bug catalogue (preserve, do not "fix")

Each item is pinned by at least one golden vector; a port that repairs them
fails the oracle, and users' muscle memory depends on them.

| # | bug | evidence |
|---|---|---|
| 1 | quick telex never fires for `u` (`IS_QUICK_TELEX_KEY` omits `KEY_U` although `_quickTelex` has `uu→ươ`) | `quicktelex.uu` → `uu` |
| 2 | quick-start `w→qu` is unreachable: `w` is rewritten to `ư` before the break-key check | `quickstart.wen` → `ưen ` |
| 3 | mark rule 3.1 compares `CHR(VSI+2)` against two different letters at once (`… == KEY_C && … == KEY_H`), so its `ch`/`nh`/`ng` cases are dead; rule 3.2 is dead the same way (`CHR(VSI) == KEY_I && CHR(VSI) == KEY_A`) | `handleModernMark`, Engine.cpp:672-674, 692-697 |
| 4 | `ư` (from `w`) counts as a vowel for spelling, so `w…` words stay "spellable" and get transformed | `telex.literal.word` → `ưỏd` |
| 5 | duplicate-mark restore removes the mark but keeps the circumflex/breve bits | `telex.undo.aass` → `âs` |
| 6 | `ie`/`ye` without the circumflex takes the tone on the first vowel | `telex.cluster.ie.sac` → `íe` |
| 7 | `dddd` restores to `dđ` (the restore re-inserts the literal `d` after the `đ`) | `telex.diacritic.dddd` |
| 8 | enabling quick consonants changes spellability (the masked table entries match their bare letter) | `quickstart.fanh` vs `quickstart.noBreak` |
| 9 | the space branch clears `HookState.macroKey` before the host reads it, so the delete count is only available as `backspaceCount` | `macro.plain` |
| 10 | `TONE_MASK` doubles as the đ flag on `KEY_D` | `code.*.dd` |
| 11 | `vBreakWord` (`code == 2`) is declared but never produced | `DataType.h:50`, no assignment in Engine.cpp |
| 12 | `_typingStates` is only trimmed on breaks/mouse, so a long single-line paragraph grows it without bound (memory only, no behaviour change) | `saveWord()`, Engine.cpp:381 |

## 8. From packed word to bytes (`getCharacterCode`, Engine.cpp:501)

`getCharacterCode()` is the only place where a code table is consulted.

```
key    = data & 0xFFFF
capIdx = 1 if CAPS_MASK else 0
if MARK_MASK:
    markIdx = {1:0, 2:2, 3:4, 4:6, 5:8}[mark] + capIdx
    if key in {a o u e} and no TONE/TONEW: markIdx += 4      # plain vowels use 4..13
    key |= TONE_MASK or TONEW_MASK if set
    return _codeTable[vCodeTable][key][markIdx] | CHAR_CODE_MASK
else if TONE/TONEW:
    return _codeTable[vCodeTable][key][capIdx or capIdx+2] | CHAR_CODE_MASK
```

The five tables (`Vietnamese.cpp:411`), all rows shaped
`{CAPS, lower, CAPS_MODIFIED, lower_MODIFIED, then 10 tone variants}`:

| index | name | encoding |
|---|---|---|
| 0 | Unicode | one UTF-16 unit per character |
| 1 | TCVN3 (ABC) | one byte; e.g. `á` = 0xB8, `đ` = 0xAE |
| 2 | VNI Windows | two bytes: ASCII base, then a mark byte (only if > 32) |
| 3 | Unicode compound | one code unit = `base \| (mark<<13)`, mark 1..5 = U+0301, U+0300, U+0309, U+0303, U+0323; the host splits it into base + combining mark |
| 4 | Vietnamese locale CP 1258 | two bytes, same low-then-high rule as VNI |

The host emits a legacy two-byte character as **low byte first, then high byte
if > 32** (`OpenKey.mm:296`); the golden `out_hex` for `code.vni_windows.as` is
`61 f9`, for `code.cp1258.as` `61 ec`.

There is no VIQR and no "VNI Mac" table in this fork — the menu offers exactly
those five (`AppDelegate.m:200-360`). A port that claims VIQR has to invent it.

## 9. Word boundaries, history, and resets

* `startNewSession()` clears `_index`, `hBPC`, `hNCC`, `tempDisableKey`,
  `_stateIndex`, `_hasHandledMacro`, `_hasHandleQuickConsonant`,
  `_longWordHelper`. It does **not** touch `_typingStates`, `_specialChar`,
  `_spaceCount`, `_upperCaseStatus` or `HookState.macroKey`.
* `saveWord()` pushes the current `TypingWord` onto `_typingStates`; spaces are
  saved as a run (`saveWord(KEY_SPACE, count)`), punctuation as `_specialChar`.
* Backspace at position 0 calls `restoreLastTypingState()`, which brings the
  **previous word** back (`as<space><backspace>s` → `as`, golden
  `boundary/seq` cases). This is why `space then backspace` is not a no-op.
* A mouse click is a word break: the host calls
  `vKeyHandleEvent(Mouse, MouseDown, 0)`, which clears `_specialChar` and
  `_typingStates` and starts a new session. The harness uses the same call as
  its reset primitive.
* `[`/`]` in Telex are *not* always standalone: after a rewrite, if the last
  written character is a bracket, the engine closes the word and stores the
  bracket in `_specialChar` instead (`vKeyHandleEvent` step 6, last block).

## 10. What a Rust port must reproduce, in order

1. Bit-for-bit word entries: keycode, `CAPS`, circumflex/breve bits, mark,
   `STANDALONE`, `char-code`. Do not "simplify" into a `char` early; the
   rewrite decisions depend on the flags.
2. `isCaps = shift || capsLock`, and the `capsStatus == 1` distinction for
   digit keys.
3. The break-branch ordering of §5 step 2 (macro → quick consonant → restore →
   bookkeeping), including `_specialChar`/`_typingStates` clearing for
   non-printable keys.
4. The space branch's **forced** `checkSpelling(true)` before deciding
   macro/quick-consonant/restore.
5. `insertKey` = append + `checkSpelling` + the "`d` after a consonant un-latches"
   rule.
6. `handleMainKey` dispatch order `z → [ ] → d → mark → a e o w`.
7. `checkCorrectVowel`'s three rejections (suffix mismatch, `qu` prefix,
   `ch`/`t` + `~ \` ?`, doubled letter) before any mark is applied.
8. `findAndCalculateVowel`'s `gi`/`qu` truncation, then modern/old placement
   tables exactly as §7.3.
9. Duplicate mark ⇒ restore + latch, never "apply again".
10. `checkGrammar` after every normal key (unless `vFreeMark`), with the
    `uơ`/`ưo` fix and mark re-placement.
11. `vRestore` ⇒ the host replays the current key; the engine *also* inserts it
    into `TypingWord` and decrements `_stateIndex`.
12. Quick consonant only on a break key, only for a spellable word, and `_index`
    is zeroed afterwards.
13. Quick telex before everything else in the normal-key path, and only for
    `c g k n q p t`.
14. `getCharacterCode` at the end only, with the exact code-table row layout
    and the low-byte-first rule for tables 1/2/4.
15. Macro lookup on space and on `, . / ; ' \ - =`, with `backspaceCount`
    (not `macroKey.size()` after the fact) as the delete count.

## 11. Proposed Rust layout

Two crates keep the core pure (`no_std`-able: no OS, no I/O, no locale):

```text
crates/viekeys-engine/            # pure keystroke -> action
  src/lib.rs            public API: Engine, Config, Action, Character
  src/config.rs         Config (the 13 fields) + InputType + CodeTable enums
  src/keystroke.rs      Key { code: u16, caps: Caps, ctrl: bool }, KeyEvent::{Down,Up,Mouse}
  src/word.rs           Word { cells: [Cell; 32], len } + Cell bitflags (same 26 bits)
  src/state.rs          EngineState: word, key_history, typing_states, long_word, special, space_count, latches
  src/spelling.rs       check_spelling() -> Spelling { ok, vowel_ok } and the temp-disable latch
  src/vowels.rs         find_and_calculate_vowel(), can_has_end_consonant()
  src/marks.rs          check_correct_vowel(), modern/old placement, insert_mark()
  src/transform.rs      handle_main_key(): z / [ ] / d / mark / a-e-o-w
  src/grammar.rs        check_grammar()
  src/encode.rs         get_character_code(): code tables, Unit { chars: [u16; 2], len }
  src/macro_table.rs    MacroTable (host-provided), find_macro() + autocaps
  src/tables/*.rs       generated const tables (see below)
crates/viekeys-host/              # applies Action to a real text field
  src/apply.rs          delete n chars, insert units, replay key, keep units_per_char
crates/viekeys-platform-{macos,windows,linux}/   # keycodes, event tap, layout map
```

API shape (one keystroke in, one action out — no globals):

```rust
pub enum Action {
    /// `vDoNothing`: the host must let the keystroke through (the character
    /// is printed by the OS); the engine already recorded it.
    PassThrough { ext: ExtCode },
    /// `vWillProcess` / `vRestore` / `vRestoreAndStartNewSession`
    Rewrite { delete: u8, insert: Vec<Character>, replay_key: Option<KeyCode>, new_session: bool, ext: ExtCode },
    /// `vReplaceMaro`
    Macro { delete: u8, insert: Vec<Character>, replay_key: KeyCode },
}

pub struct Engine { cfg: Config, state: EngineState, macros: MacroTable }
impl Engine {
    pub fn new(cfg: Config) -> Self;
    pub fn handle(&mut self, ev: KeyEvent) -> Action;   // pure, deterministic
    pub fn start_new_session(&mut self);                // host: app/window switch
    pub fn set_spell_checking(&mut self, on: bool);      // vSetCheckSpelling
    pub fn toggle_spell_checking_temporarily(&mut self); // vTempOffSpellChecking
}
```

Mapping from the C++ globals to Rust: the 13 fields of `Config`, plus runtime
*mutability* of `check_spelling` (the engine changes it), which is why
`Config` cannot be `immutable` inside `Engine` — keep `cfg.spell_checking` and
an `spell_checking_before` field, both on the state, exposed through the two
setters above.

`Character` should be `{ units: [u16; 2], len: u8, code_table: CodeTable }` so
the host knows how many platform characters one engine character occupies
(the `syncKey` problem, §2) without re-deriving it.

Tables to port verbatim as generated Rust (`const`), all from
`Vietnamese.cpp`: `_vowel`, `_vowelCombine`, `_vowelForMark`, `_consonantD`,
`_consonantTable`, `_endConsonantTable`, `_standaloneWbad`, `_doubleWAllowed`,
`_quickStartConsonant`, `_quickEndConsonant`, `_quickTelex`, `_codeTable[5]`,
`_unicodeCompoundMark`, `_characterMap` (+ its inverse). Generate them from the
C++ source with a small script rather than retyping: a single wrong entry
changes behaviour silently.

Testing: `tests/golden.rs` loads `docs/harness/golden.json`, replays
`keys` with the documented host algorithm (a 40-line mirror of §2, also
provided as `viekeys_host::apply`), and asserts `out_hex` (and the cell count)
for all 503 vectors. Keep the JSON as the single source of truth for behaviour;
do not re-derive expectations by hand.

## 12. The harness (`docs/harness/`)

| file | what it is |
|---|---|
| `shim.cpp` | defines the 13 app-layer globals the engine needs, with the macOS defaults (`AppDelegate.m:29-53`) |
| `driver.cpp` | the 503-vector table, the token/keycode plumbing, the host apply model, JSON emit/verify |
| `run.sh` | builds the engine + harness into `$TMPDIR` and verifies `golden.json`; `--regen` rewrites it, `--print` dumps, `--trace --only <id>` explains a case keystroke by keystroke |
| `golden.json` | the oracle: one case per line, 503 cases; `--verify` compares every line, so both `out_hex` and `out_text` are checked |

```bash
bash docs/harness/run.sh                    # verify (non-zero on mismatch)
bash docs/harness/run.sh --regen            # rewrite golden.json
bash docs/harness/run.sh --trace --only macro.plain
```

On a mismatch the driver prints the first differing line pair and a count of
differing *case* lines ("`9 of 503 case lines differ`", or "`header/metadata
differs, but all 503 case lines match`" when only the header moved), and exits
1 in both cases. `--regen` refuses to run with `--only`, so a filtered run can
never truncate the oracle.

Key-token grammar: `a A . , ; ' / - = ` [ ] \` are literal keys (upper case =
Shift), plus `sp bs ret enter tab esc lt rt up dn`, `^x` (caps lock) and
`ctl:x` (another control key held). Multi-character tokens that are not a
special key name (`vieetj`, `as bs`) are split into single keystrokes.

`out_hex` is the bytes the host types, in order: UTF-8 for code tables 0 and 3,
raw legacy bytes for 1/2/4. `out_text` is a rendering of the same bytes: for
tables 0/3 it is the UTF-8 text, for the legacy tables every byte is shown as
U+00XX. `--verify` compares whole case lines, so both fields are compared;
`out_hex` is the field to trust when porting, `out_text` is there for humans.

Coverage (case counts): telex 257 (tones on every vowel, upper case,
diacritics and escapes, diacritic+mark, 26 vowel clusters × 2 marks, clusters +
end consonants, `w` ambiguity, doubled letters, `z/f/j/w` as consonants,
English-looking words, mixed case, caps lock), vni 49, simple telex 12,
sequences/backspace 19, boundaries 13, restore-if-wrong-spelling 14,
spell-check-off 10, free-mark 16, orthography 24, code tables 22, quick telex
12, quick consonants 11, `d`-stroke 6, macro 7, upper-case-first 5, long words
3, digits 5, control key 3.

Adding a vector: add a line to the right group in `driver.cpp`
(`add(vs, "group.name", "a s")`), run `run.sh --regen`, and *read* the new
output before committing it. `--regen` records whatever the engine does, so it
is not a correctness check — it is a notarisation. The verification is that a
future engine still matches.

## 13. Things this document does not cover

* The event tap, accessibility plumbing, timeout/re-enable, Chromium/Excel
  workarounds (`vFixChromiumBrowser`, `vSendKeyStepByStep`,
  `shouldUseRecommendWorkaround`) — see `01-liveness.md`.
* Smart-switch key storage and the per-app language memory (`SmartSwitchKey.cpp`
  is dead code from the engine's point of view).
* The bulk converter (`ConvertTool.cpp`) and macro disk format (`Macro.cpp`
  `initMacroMap`/`getMacroSaveData`).
* Linux/Windows keycodes (`engine/platforms/{linux,win32}.h`): the harness and
  golden vectors use the macOS keycode set. A port should carry its own
  layout→keycode map and reuse the engine logic unchanged.
