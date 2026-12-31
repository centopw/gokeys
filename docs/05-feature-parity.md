# 05 — Feature parity inventory

What OpenKey does today, so goKeys does not silently drop something people depend on.

Evidence base: this repository at `89c2fd3`. All `file:line` references are to that commit.
Files read in full or by section: `Sources/OpenKey/macOS/ModernKey/{AppDelegate.m,ViewController.m,OpenKeyManager.m,OpenKey.mm,MacroViewController.mm,ConvertToolViewController.mm,MyTextField.m,MJAccessibilityUtils.m,AboutViewController.m,Info.plist,Base.lproj/Main.storyboard}`, `Sources/OpenKey/macOS/OpenKeyHelper/AppDelegate.m`, `Sources/OpenKey/win32/OpenKey/OpenKey/{OpenKey.cpp,AppDelegate.cpp,MainControlDialog.cpp,SystemTrayHelper.cpp,OpenKeyHelper.cpp,OpenKey.rc}`, `Sources/OpenKey/engine/{Engine.cpp,Engine.h,Macro.cpp,ConvertTool.cpp,SmartSwitchKey.cpp,DataType.h,Vietnamese.cpp}`.

Short paths used below: `mac:` = `Sources/OpenKey/macOS/ModernKey/`, `win:` = `Sources/OpenKey/win32/OpenKey/OpenKey/`, `eng:` = `Sources/OpenKey/engine/`.

Priority scale: **P0** = without it Vietnamese typing in daily work is unusable; **P1** = a real group of users loses their workflow; **P2** = cosmetic, convenience, or platform plumbing.

---

## Behavioural contracts we must not break

These are not features; they are the properties every feature above them assumes. Losing one is worse than losing the feature that exposed it.

**BC1 — Composition happens in the focused app, as keystrokes.**
Characters are replaced by sending backspaces and retyping into the app itself (`mac:OpenKey.mm:369-382`, `760-780`; `win:OpenKey.cpp:269-289`, `626-640`). No overlay window, no accessibility text insertion, no clipboard (except the explicit convert tool). Consequences people rely on: undo works like typing, caret stays put, IME-independent apps work, and the text goes wherever the keyboard focus is. Any rewrite that inserts text through an accessibility API changes undo granularity and breaks apps that ignore AX.

**BC2 — Works in every app that accepts keystrokes, with no per-app integration.**
Chromium/Electron, Office, terminals, JetBrains, Spotlight, and legacy editors all compose correctly today (`mac:OpenKey.mm:742-762`). This is achieved by a session-level event tap plus per-app workarounds (see §6), not by app plugins.

**BC3 — Word model and "session" semantics.**
The engine tracks the current word; word break keys (space, tab, enter, punctuation, numbers, arrows), mouse clicks, app switches (`mac:AppDelegate.m:545-547`) and charset/input-method changes start a new session (`eng:Engine.cpp:457-466`). Toggling Vietnamese mid-word must leave the already-typed text intact and start clean. Restore-to-raw-keys for misspellings (`vRestoreIfWrongSpelling`) and the "restore and start new session" path (`vRestoreAndStartNewSession`, `eng:Engine.cpp:1320-1346`) both depend on this.

**BC4 — Shift to English is instant and global, and controls pass through untouched.**
A single chord toggles Vietnamese/English, echoing a beep if enabled (`mac:OpenKey.mm:533-542`). While in English, or while any of Cmd/Ctrl/Option/Fn/numpad/Help is held, the app must see the original keystroke unchanged (`mac:OpenKey.mm:16-18`, `670-673`, `120-121`). This is how Cmd+C, Ctrl+W, function keys and Vim-style bindings keep working.

**BC5 — Legacy input habits must keep producing the same characters.**
Telex, VNI, Simple Telex 1 and Simple Telex 2, with the same tone-placement rules, same free-mark rules, same "quick telex" expansions, same consonant restrictions. Users have muscle memory for edge cases (e.g. `quởn`, `tuyps` in `CHANGELOG.md:6,27`). A rewrite may not "fix" these silently.

**BC6 — Every charset people already produce must remain byte-identical.**
Unicode (precomposed), TCVN3 (ABC), VNI Windows, Unicode tổ hợp (decomposed), Vietnamese Locale CP 1258 (`mac:OpenKeyManager.m:95-101`, `eng:Vietnamese.cpp:411-520`). Two of these are two-byte-per-character encodings and the backspace/arrow bookkeeping is charset-dependent (`mac:OpenKey.mm:369-407`).

**BC7 — No lost or doubled keystrokes.**
The injected events must not be reprocessed by the IME (`mac:OpenKey.mm:602-606`: private event source check) and replacement runs must not race with the user's next key. Doubling bugs are the historically reported failure mode; the "empty character" trick exists only to stop app autocomplete from racing us.

**BC8 — Per-app state persists.**
Language and charset are remembered per frontmost app (`smartsSwitchKey`, `eng:SmartSwitchKey.cpp:46-73`) across restarts and across app switches, including multiple users on one Mac (`mac:AppDelegate.m:126-146`).

**BC9 — User data survives.**
Macro table (`macroData`) and per-app map (`smartSwitchKey`) are opaque binary blobs today (`eng:Macro.cpp:58-66`, `eng:SmartSwitchKey.cpp:29-43`). Users also have `.txt` macro exports made by the app (`mac:MacroViewController.mm:80-118`). A rewrite must import existing macro exports, and must not strand stored state.

**BC10 — Agent app, single instance per user, menu-bar first.**
No dock icon unless asked (`mac:Info.plist:31`, `mac:AppDelegate.m:153-155`), one instance per logged-in user, no interference with Fast User Switching.

---

## 1. Settings inventory

Storage: macOS `NSUserDefaults` in the app domain, read through `LOAD_DATA(...)` (`mac:OpenKey.mm:23`) and written by every control in `mac:ViewController.m` / `mac:AppDelegate.m`. Windows uses `HKEY_CURRENT_USER\SOFTWARE\TuyenMai\OpenKey` values via `APP_GET_DATA` (`win:OpenKeyHelper.cpp:25`, `win:OpenKey.cpp:81-125`), plus two binary blobs (`macroData`, `smartSwitchKey`).

Defaults column: **mac first run** = what `loadDefaultConfig` writes (`mac:AppDelegate.m:289-322`) and what the compile-time globals say (`mac:AppDelegate.m:28-58`) — where they disagree both values are shown, because the disagreement is real and shipped. **win** = registry read defaults (`win:OpenKey.cpp:81-125`).

| Setting (NSUserDefaults key / reg value) | Type | Default mac / win | What it changes | Where it is applied |
|---|---|---|---|---|
| `InputMethod` (`vLanguage`) | int, 0=English 1=Vietnamese | 1 / 1 | Which language mode is active; status icon and menu checkmark | `mac:AppDelegate.m:364-382,427-441`; `win:OpenKey.cpp:81` |
| `InputType` (`vInputType`) | int: 0 Telex, 1 VNI, 2 Simple Telex 1, 3 Simple Telex 2 | 0 / 0 (Win UI only offers 0-2) | Key interpretation rules | `mac:AppDelegate.m:384-399`; `eng:DataType.h:30-38` |
| `CodeTable` (`vCodeTable`) | int: 0 Unicode, 1 TCVN3 (ABC), 2 VNI Windows, 3 Unicode tổ hợp, 4 CP1258 | 0 / 0 | Output charset of every emitted character | `mac:AppDelegate.m:405-419`; `eng:Vietnamese.cpp:411-520` |
| `SwitchKeyStatus` (`vSwitchKeyStatus`) | int bitfield: 0x100 Ctrl, 0x200 Option/Alt, 0x400 Cmd/Win, 0x800 Shift, 0x8000 beep, bits 16-23 keycode, bits 24-31 character | mac `0x7A000206` (⌥Z). win `0x7A000206` read from a fresh registry — that is the **mac** keycode 0x06 for Z and equals no Windows VK, so the intended `0x5A00025A` (Alt+Z) only lands after "Cài đặt gốc" | The Vietnamese/English toggle chord | `mac:AppDelegate.m:35-36,401-403`; `mac:OpenKey.mm:515-531`; `win:OpenKey.cpp:88`; `win:AppDelegate.cpp:27,180` |
| `Spelling` (`vCheckSpelling`) | int bool | 1 / 1 | Relative spell checking while typing; gates restore/ZWJF/temp-off controls | `eng:Engine.cpp:361,1336,1385`; `mac:ViewController.m:192-199` |
| `ModernOrthography` (`vUseModernOrthography`) | int bool | global 1, first-run writes 0 / global 1, read default 0 | Tone placement style: `oà, uý` (on) vs `òa, úy` (off) | `eng:Engine.cpp:768` |
| `QuickTelex` (`vQuickTelex`) | int bool | 0 / 0 | `cc=ch, gg=gi, kk=kh, nn=ng, qq=qu, pp=ph, tt=th` | `eng:Engine.cpp:1195-1202` |
| `RestoreIfInvalidWord` (`vRestoreIfWrongSpelling`) | int bool | 0 / 1 | Invalid Vietnamese word is replaced by the raw keys typed | `eng:Engine.cpp:1204-1221` |
| `FixRecommendBrowser` (`vFixRecommendBrowser`) | int bool | 1 / 1 | Enables the autocomplete workaround (wrongly named "fix suggestion") | `mac:OpenKey.mm:189-194`; `win:OpenKey.cpp:603` |
| `vFixChromiumBrowser` | int bool | 0 / 0 | Chromium-only variant of the workaround (Shift+Left instead of a space) | `mac:OpenKey.mm:743-749`; `win:OpenKey.cpp:608-612` |
| `FreeMark` (`vFreeMark`) | int bool | 0 / 0 | Allows tone marks on a bare `d` (free marking) | `eng:Engine.cpp:1504`. **Dead on both platforms**: forced to 0 at init (`mac:OpenKey.mm:90`, `win:OpenKey.cpp:83`) although the mac UI has a live checkbox writing it (`mac:ViewController.m:182-185`) |
| `UseMacro` (`vUseMacro`) | int bool | 1 / 1 | Macro expansion while typing | `eng:Engine.cpp:1050`; `mac:ViewController.m:310-313` |
| `UseMacroInEnglishMode` (`vUseMacroInEnglishMode`) | int bool | global 1, first-run writes 0 / global 1, read 0 | Macros also fire in English mode | `mac:OpenKey.mm:671-682`; `eng:Engine.cpp:1284-1313` |
| `vAutoCapsMacro` | int bool | 0 / 0 | Macro output is capitalised to match how the trigger was typed | `eng:Macro.cpp:156-197` |
| `SendKeyStepByStep` (`vSendKeyStepByStep`) | int bool | 0 / 1 | Mac: send characters one keycode at a time instead of one unicode string (troubleshooting). Win: same flag is exposed as "Dùng Clipboard" but **inverted** — off means "paste the string via clipboard + Shift+Insert" | `mac:OpenKey.mm:764-778`; `win:OpenKey.cpp:443-455,366` |
| `UseSmartSwitchKey` (`vUseSmartSwitchKey`) | int bool | 1 / 1 | Remember language per frontmost app | `mac:OpenKey.mm:207-227`; `mac:AppDelegate.m:549-552` |
| `vRememberCode` | int bool | 1 / 1 | Remember charset per frontmost app | `mac:OpenKey.mm:219-232`; `win:OpenKey.cpp:676-703` |
| `UpperCaseFirstChar` (`vUpperCaseFirstChar`) | int bool | 0 / 0 | Capitalise first letter of a sentence/line | `eng:Engine.cpp:1042-1054,1376,1407,1533` |
| `vTempOffSpelling` | int bool | 0 / 0 | Holding Ctrl while typing one word temporarily flips spell checking | `mac:OpenKey.mm:652-654`; `eng:Engine.cpp:1223-1231` |
| `vTempOffOpenKey` | int bool | 0 / 0 | Holding Cmd (mac) / Alt (win) suspends the IME until the next word | `mac:OpenKey.mm:655-657`; `eng:Engine.cpp:1233-1235` |
| `vAllowConsonantZFWJ` | int bool | 0 / 0 | `z w j f` allowed as consonants while spell checking | `eng:Engine.cpp:195-196` |
| `vQuickStartConsonant` | int bool | 0 / 0 | `f→ph, j→gi, w→qu` at word start | `eng:Engine.cpp:1237-1281` |
| `vQuickEndConsonant` | int bool | 0 / 0 | `g→ng, h→nh, k→ch` at word end | `eng:Engine.cpp:1237-1281` |
| `vOtherLanguage` | int bool | 1 / 1 | Only compose Vietnamese when the OS input source language is `en` | `mac:OpenKey.mm:693-713` |
| `vShowIconOnDock` | int bool, mac only | 0 | Dock icon visible in addition to menu bar | `mac:AppDelegate.m:320-322`, `mac:ViewController.m:360-367` |
| `vPerformLayoutCompat` | int bool, mac only | 0 | Re-derive keycode from the character, so Telex works on Dvorak/Colemak | `mac:OpenKey.mm:610-613,573-599` |
| `GrayIcon` | int bool, mac | 1 / n/a (win: `vUseGrayIcon` 0 = "modern icon") | Template/grey menu-bar icon | `mac:AppDelegate.m:364-382`; `win:MainControlDialog.cpp:345` |
| `RunOnStartup` (mac) / `vRunWithWindows` (win) | int bool | 1 / 1 | Launch at login (mac via `SMLoginItemSetEnabled` on the helper; win via `Run` registry key) | `mac:AppDelegate.m:323-325`; `win:OpenKeyHelper.cpp:94-115` |
| `ShowUIOnStartup` (mac) / `vShowOnStartUp` (win) | int bool | mac: never written by `loadDefaultConfig`, effectively 0 / 1 | Open the control panel on launch | `mac:AppDelegate.m:164-172`; `win:OpenKey.cpp:95` |
| `DontCheckUpdate` (mac) / `vCheckNewVersion` (win) | int bool | 0 / 0 | Auto-update check at launch (mac inverts the flag in UI) | `mac:AppDelegate.m:182-186`; `win:OpenKey.cpp:108` |
| `NonFirstTime` | int, internal | 0 | First-launch detection (writes defaults once) | `mac:AppDelegate.m:176-180` |
| `macroData` | NSData / reg binary | empty | Serialised macro table | `mac:OpenKey.mm:126-128`; `eng:Macro.cpp:58-66` |
| `smartSwitchKey` | NSData / reg binary | empty | app → stored value `language \| (codeTable << 1)` | `mac:OpenKey.mm:131-132`; `eng:SmartSwitchKey.cpp:18-43` |
| `convertToolFromCode`, `convertToolToCode` | int | 0 / 0 | Convert tool source/target charset | `mac:OpenKey.mm:138-139` |
| `convertToolToAllCaps`, `convertToolToAllNonCaps`, `convertToolToCapsFirstLetter`, `convertToolToCapsEachWord` | int bool, mutually exclusive | 0 | Case transforms during conversion | `mac:ConvertToolViewController.mm:57-97`; `eng:ConvertTool.cpp:76-90` |
| `convertToolRemoveMark` | int bool | 0 | Strip all diacritics during conversion | `eng:ConvertTool.cpp:104-110` |
| `convertToolDontAlertWhenCompleted` | int bool (inverted meaning) | 0 → alert shown | Suppress the "chuyển mã thành công" dialog | `mac:OpenKey.mm:133`; `mac:ConvertToolViewController.mm:36,66-69` |
| `convertToolHotKey` | int bitfield, same layout as `vSwitchKeyStatus` | `0xFE0000FE` = disabled | Global quick-convert chord | `mac:OpenKey.mm:140-143`; `mac:AppDelegate.m:245-285` |
| `NSInitialToolTipDelay` | int | 50, app-written | Tooltip responsiveness | `mac:AppDelegate.m:124` |
| `vSupportMetroApp`, `vRunAsAdmin`, `vCreateDesktopShortcut` | int bool, win only | 0 / 0 / 0 | UWP app support, elevation, desktop shortcut | `win:OpenKey.cpp:104-107` |

Runtime-only globals that are **not** persisted: `vLanguage` is re-read from `InputMethod` every fill (`mac:AppDelegate.m:381`), and `vCheckSpelling` is mutated in memory by temp-off (`eng:Engine.cpp:1225`) then restored on the next session (`138-140`, `1361`, `1418`).

Known default inconsistencies (deliberate list, not all bugs to fix — decisions in §11):
- `vUseModernOrthography` compiles as 1 but first run writes 0 (`mac:AppDelegate.m:33` vs `:296`); Windows reads 0 despite the global being 1 (`win:AppDelegate.cpp:24` vs `win:OpenKey.cpp:86`). Shipped behaviour is **old orthography** on both.
- First-run `loadDefaultConfig` writes the wrong values into two keys: `SwitchKeyStatus` gets `vCodeTable` (`mac:AppDelegate.m:294`) and `SendKeyStepByStep` gets `vUseMacroInEnglishMode` (`:301`). Both survive only because `fillData` substitutes the compile-time default when `SwitchKeyStatus` reads 0 (`mac:AppDelegate.m:401-403`).
- `vRestoreIfWrongSpelling` and `vUseMacroInEnglishMode` default to 0 on mac first run but 1 on Windows.

---

## 2. Hotkeys and chords

| Chord | Default | Trigger | Evidence |
|---|---|---|---|
| Toggle Vietnamese/English | ⌥Z (mac) / Alt+Z (win) | `switchLanguage()`, beep if 0x8000, notifies smart-switch map | `mac:OpenKey.mm:533-542,617-632`; `win:OpenKey.cpp:383-415,520-530` |
| Toggle chord, user-defined | same bitfield, any key incl. Space; empty = no key, modifiers alone still valid | works on key-down and on flag-release (so `⌥Z` fires even if Z came first) | `mac:OpenKey.mm:636-650`; `win:OpenKey.cpp:515-560`; `mac:MyTextField.m:40-56` |
| Quick convert (clipboard) | disabled (`0xFE0000FE`) until set | Runs charset/case conversion over the clipboard and alerts | `mac:OpenKey.mm:626-630`; `mac:AppDelegate.m:484-492` |
| Temporary spell-check off | hold ⌃ (mac) / Ctrl (win) | Flips `vCheckSpelling` for one word | `mac:OpenKey.mm:652-654`; `eng:Engine.cpp:1223-1231` |
| Temporary engine off | hold ⌘ (mac) / Alt (win) | Suspends composing until next word | `mac:OpenKey.mm:655-657` |
| Quit | ⌘Q in status menu | Terminates app | `mac:AppDelegate.m:238` |
| Win32 tray: single left click | n/a | Toggles Vietnamese (no panel) | `win:SystemTrayHelper.cpp:86-89` |

Nothing else has a key equivalent: every other command is mouse-only in the menu (`theMenu setAutoenablesItems:NO`, no `keyEquivalent` except quit, `mac:AppDelegate.m:201-242`).

---

## 3. Menu bar (macOS) and tray (Windows)

macOS status menu, built in `mac:AppDelegate.m:201-242`, state mirrored in `fillData` (`:364-425`):

| Item | Action | Effect |
|---|---|---|
| Bật Tiếng Việt | `onInputMethodSelected` → `onImputMethodChanged:YES` (`:427-455`) | Toggles language, updates icon + smart-switch entry |
| submenu Kiểu gõ | `onInputTypeSelected:` (`:448-459`) | Telex / VNI / Simple Telex 1 / Simple Telex 2, persisted |
| Unicode dựng sẵn, TCVN3 (ABC), VNI Windows | `onCodeSelected:` (`:461-471`) | Sets charset; triggers `OnTableCodeChange` → engine reset + remember-code write |
| submenu Bảng mã khác | Unicode tổ hợp, Vietnamese Locale CP 1258 | Same |
| Công cụ chuyển mã... | `onConvertTool` (`:473-482`) | Floating convert window |
| Chuyển mã nhanh - [⌥…] | `onQuickConvert` (`:484-492`) | Converts clipboard in place, alerts |
| Bảng điều khiển... | `onControlPanelSelected` (`:494-504`) | Main preferences window (4 tabs) |
| Gõ tắt... | `onMacroSelected` (`:506-516`) | Macro editor window |
| Giới thiệu | `onAboutSelected` (`:518-527`) | About + update check |
| Thoát (⌘Q) | `terminate:` | Quit |

Windows tray menu (`win:SystemTrayHelper.cpp:56-78`, dispatch `:98-165`) is a superset of the mac menu and a superset of what mac users can reach without opening the panel: it also exposes **Bật kiểm tra chính tả**, **Bật loại trừ ứng dụng thông minh** (smart switch), **Bật gõ tắt** as direct toggles. mac has no equivalent one-click toggles, only the panel.

---

## 4. Convert tool ("Công cụ chuyển mã")

| Behaviour | Detail | Evidence |
|---|---|---|
| In-place clipboard conversion | Reads clipboard text, converts, writes result back; mac preserves both `NSPasteboardTypeHTML` and plain text | `mac:OpenKeyManager.m:109-131` |
| Missing clipboard input | Explicit dialog "Không có dữ liệu trong clipboard!" | `mac:AppDelegate.m:490-492`, `mac:ConvertToolViewController.mm:175-183` |
| Charset pair | Any of the 5 charsets → any other, plus a "Đảo" (swap) button | `mac:ConvertToolViewController.mm:24-45,126-132` |
| Two-byte source handling | VNI/CP1258 read as 2 bytes per glyph, Unicode tổ hợp reassembled from a following combining mark | `eng:ConvertTool.cpp:76-100` |
| Case transforms (exclusive radios) | To upper, to lower, capitalise first letter, capitalise each word | `mac:ConvertToolViewController.mm:57-97`; `eng:ConvertTool.cpp:90-93` |
| Breaking for capitalisation | Sentence start after newline and after `.?!`; word start after space | `eng:ConvertTool.cpp:160-176` |
| Remove marks | Converts accented glyphs to their base letter, honouring case options | `eng:ConvertTool.cpp:104-121` |
| Alert on completion | Optional, default on | `mac:OpenKey.mm:133` |
| Dedicated hotkey | Same bitfield layout as the toggle key, default disabled, displayed in the menu title | `mac:AppDelegate.m:245-285`; `win:ConvertToolDialog.cpp:117-121` |
| Windows only | Conversion UI forces and disables a "Chuyển mã trong Clipboard" checkbox — the tool only ever works on the clipboard | `win:ConvertToolDialog.cpp:115-116` |

---

## 5. Macro editing ("Gõ tắt")

| Behaviour | Detail | Evidence |
|---|---|---|
| Add / edit by re-typing the same key | Button label flips between "Thêm" and "Sửa" when the typed key already exists | `mac:MacroViewController.mm:65-79,130-140` |
| Delete by name | Deletes and clears fields | `mac:MacroViewController.mm:53-64` |
| Table listing | Two columns: trigger, expansion | `mac:MacroViewController.mm:149-167` |
| Import `.txt` with keep-or-replace choice | Alert offers keeping current data | `mac:MacroViewController.mm:81-104`; `eng:Macro.cpp:200-293` |
| Export `.txt` | `OpenKeyMacro.txt` suggestion | `mac:MacroViewController.mm:106-117` |
| Auto-capitalise toggle | Live in the macro window and the panel | `mac:MacroViewController.mm:142-147` |
| Expansion matching | Key is converted to char codes, matched on word break/space; auto-caps lowercases the trigger then re-cases the expansion | `eng:Macro.cpp:156-197`; `eng:Engine.cpp:1329-1334` |
| Storage | Binary blob in preferences; format documented inline | `eng:Macro.cpp:58-66` |
| Matching in English mode | Same matcher runs on the raw key buffer, gated by `vUseMacroInEnglishMode` | `mac:OpenKey.mm:671-682`; `eng:Engine.cpp:1284-1313` |
| Windows equivalents | Same operations in `win:MacroDialog.cpp`; labels in `win:OpenKey.rc:138-155` | `win:MacroDialog.cpp:116,251` |

No default macro table ships on either platform (nothing pre-populated in `eng:Macro.cpp`); the tooltip example `ko=không` is documentation only (`Main.storyboard` tooltip).

---

## 6. Smart switch, per-app memory, and hardcoded app hacks

| Behaviour | Detail | Evidence |
|---|---|---|
| Remember language per app | `_languageTemp = getAppInputMethodStatus(bundleId, vLanguage \| (vCodeTable << 1))`; on first sight the app is recorded with the current state, and `-1` is returned | `mac:OpenKey.mm:207-227`; `eng:SmartSwitchKey.cpp:46-60` |
| Remember charset per app | Independent `vRememberCode` toggle, same map, applies `onCodeTableChanged` | `mac:OpenKey.mm:219-232`, `:461-471` |
| Window for new sessions | App activation recomputes state and starts a new session; space change also resets | `mac:OpenKey.mm:207-227`; `mac:AppDelegate.m:545-552` |
| Windows exclusion of Explorer | Hardcoded: `explorer.exe` is ignored by smart switch | `win:OpenKey.cpp:678-680` |
| Windows keyed by exe name | `getFrontMostAppExecuteName()`; Metro/UWP apps resolve through `ApplicationFrameHost.exe` | `win:OpenKey.cpp:676-703` |
| macOS keyed by bundle id | Falls back to localised name, then `"UnknownApp"` | `mac:OpenKey.mm:156-167` |
| **Autocomplete workaround — empty character** | Before replacing text, inject U+202F (or U+200C, see below) and add one backspace, so the app commits its autocomplete range | `mac:OpenKey.mm:742-755`; `win:OpenKey.cpp:602-613` |
| **Workaround suppression list** | `_recommendWorkaroundDisabledApp = @[@"com.apple.Spotlight"]`; also suppressed while any on-screen window is owned by Spotlight | `mac:OpenKey.mm:60,178-194` |
| **Selection-replacement mode** | For Spotlight-equivalent apps, replace via Shift+Left selection instead of backspaces | `mac:OpenKey.mm:196-198,756-762` |
| **Chromium doubling fix** | In `_unicodeCompoundApp` apps with `vFixChromiumBrowser`, use Shift+Left instead of the empty character, and drop one backspace | `mac:OpenKey.mm:743-749`; `win:OpenKey.cpp:608-612` against `_chromiumBrowser = {chrome.exe, brave.exe, msedge.exe}` (`win:OpenKey.cpp:32-34`) |
| `_unicodeCompoundApp` contents | prefix `com.apple.`, plus Chrome, Brave, and the four Edge bundle ids | `mac:OpenKey.mm:57-59` |
| **Sublime empty-char substitution** | `_niceSpaceApp = {com.sublimetext.3, com.sublimetext.2}` receive U+200C instead of U+202F | `mac:OpenKey.mm:52-55,344-346` |
| Engine-side opt-out of the empty character | `extCode == 4` tells the platform not to inject it (set for reversed/standalone-char rewrites) | `eng:Engine.cpp:345,990`; used at `mac:OpenKey.mm:742` |
| Two-byte charset bookkeeping | `_syncKey` records how many code units each glyph consumed, so backspace and Shift+Left emit the right count for VNI / Unicode tổ hợp | `mac:OpenKey.mm:249-251,369-407,738-760`; `win:OpenKey.cpp:590-600` |
| Metro double-backspace | Windows broadcasts an extra `WM_CHAR VK_BACK` pair per backspace for UWP apps | `win:OpenKey.cpp:271-274,283-286,698-701` |
| Other-language gating | `vOtherLanguage` asks TIS for the current input source language and passes keys through unless it starts with `en` | `mac:OpenKey.mm:693-713` |

There is **no user-editable app list** anywhere: every exception is a hardcoded string array. The UI labels the smart-switch feature "Loại trừ ứng dụng thông minh" on Windows (`win:OpenKey.rc:202`) and "Chuyển chế độ thông minh" on macOS (`Main.storyboard`), though both implement *remember*, not *exclude*.

---

## 7. Platform plumbing

| Behaviour | Detail | Evidence | Verdict | Pri |
|---|---|---|---|---|
| Event tap at session level, head insert, key down/up/flags/mouse | Requires Accessibility permission; if absent, a modal asks and the app quits | `mac:OpenKeyManager.m:37-83`; `mac:AppDelegate.m:94-116,149-152` | Keep | P0 |
| Sleep/wake recovery | Stop tap on sleep, re-create on wake; Re-init is idempotent | `mac:AppDelegate.m:537-543`; `mac:OpenKeyManager.m:37-83` | Keep — otherwise the IME dies after every lid close | P0 |
| Single instance per user | Quits if the same bundle is already running for this uid; helper app re-launches the main app at login | `mac:AppDelegate.m:126-146`; `mac:OpenKeyHelper/AppDelegate.m:23-48` | Keep | P1 |
| Launch at login | `SMLoginItemSetEnabled("com.tuyenmai.OpenKeyHelper")` | `mac:AppDelegate.m:323-325` | Keep (redesign as a normal launch agent) | P1 |
| Menu-bar-only app | `LSUIElement = true`; optional dock icon | `mac:Info.plist:31`; `mac:AppDelegate.m:320-322` | Keep | P1 |
| Update check from `version.json` on GitHub, then launch an updater bundle | Compares `CFBundleVersion`; on accept copies `OpenKeyUpdate.app` to Application Support and launches it, then quits | `mac:OpenKeyManager.m:149-235`; `version.json` | Redesign — self-updating is a signing/notarisation trap and goKeys will ship through package channels | P2 |
| Build-date display in About | `__DATE__` of compile | `mac:OpenKeyManager.m:104-106` | Drop | P2 |
| Windows elevation and Metro | "Chạy với quyền Admin" restarts elevated; UWP support via `ApplicationFrameHost` | `win:AppDelegate.cpp:172-200`; `win:OpenKey.cpp:271-286` | Platform-specific; decide for a Windows target | P1 |
| Windows desktop shortcut creation | Optional | `win:MainControlDialog.cpp:183-184,532-538` | Drop (installer's job) | P2 |

---

## 8. Consolidated feature inventory

Columns: **Feature | Where it lives | User-visible effect | Keep / Redesign / Drop (reason) | Priority**.
Rows are grouped by area; each group is an independent table so the verdict and priority stay readable. Counts: **49 rows here**, **16 more in the §9 platform-gap tables** (65 total), **40 settings rows in §1**, 10 contracts above, 12 defects and 12 decisions below.

### 8.1 Typing core

| Feature | Where it lives | User-visible effect | Verdict | Pri |
|---|---|---|---|---|
| Telex composition incl. `w` for ư, `[` `]` for ơ/ư, doubled marks | `eng:Engine.cpp:1055-1194,1500-1550`; `eng:DataType.h:136-146` | Standard Telex typing | Keep — the default habit of most users | P0 |
| VNI composition with digit keys | `eng:DataType.h:136-146`; `eng:Engine.cpp:1055-1194` | `a1` → `á`, etc. | Keep | P1 |
| Simple Telex 1 and 2 | `eng:DataType.h:136-146`; `mac:AppDelegate.m:326-338` | Restricted mark sets | Keep both (mac users can pick either; Win only ships one) | P2 |
| Tone placement / modern vs old orthography | `eng:Engine.cpp:629-807` | `hoà` vs `hòa` | Keep — some documents require one form | P0 (new-orthography path), P1 (old) |
| Relative spell checking | `eng:Engine.cpp:361,1336-1420` | Fewer wrong Vietnamese words while typing English words | Keep | P0 |
| Restore raw keys on invalid word | `eng:Engine.cpp:1204-1221,1314-1348` | Typing `hello` in Vietnamese mode still gives `hello` | Keep | P0 |
| Free marking (`d` + tone) | `eng:Engine.cpp:1504` (dead switch) | Tone can precede the vowel | Redesign: revive or delete the checkbox — today it is a liar | P2 |
| Quick Telex pairs | `eng:Engine.cpp:1195-1202` | `cc` → `ch` | Keep | P1 |
| Quick start/end consonants | `eng:Engine.cpp:1237-1281` | `f` → `ph`, `g` → `ng` | Keep | P2 |
| ZWJF as consonants | `eng:Engine.cpp:195-196` | `z`, `w`, `j`, `f` usable as consonants under spell check | Keep | P1 |
| Auto-capitalise sentence start | `eng:Engine.cpp:1042-1054,1376,1407,1533` | First letter of a new sentence is uppercase | Keep | P1 |
| Macro expansion + auto-caps | `eng:Macro.cpp:156-197`; `eng:Engine.cpp:1050,1329-1334` | `ko` → `không` | Keep | P1 |
| Macro in English mode | `eng:Engine.cpp:1284-1313` | Same expansions without switching language | Keep | P2 |
| Charset: Unicode precomposed | `eng:Vietnamese.cpp:411-520` | Correct Vietnamese everywhere | Keep | P0 |
| Charset: TCVN3, VNI Windows, CP1258, Unicode tổ hợp | `mac:OpenKey.mm:267-337`; `eng:Vietnamese.cpp:411-520`; `eng:ConvertTool.cpp:51-178` | Legacy documents and old software | Keep — dropping every non-Unicode charset is defensible only with a documented migration path through the convert tool | P1 |
| Two-byte backspace/arrow synchronisation | `mac:OpenKey.mm:249-251,369-407,738-760` | Editing during VNI/decomposed typing does not corrupt text | Keep | P1 |
| Word-break and new-session rules | `eng:Engine.cpp:457-467,1314-1348`; `mac:OpenKey.mm:687-690` | Space, punctuation, arrows, mouse, app switch end the word | Keep | P0 |
| Modifier and control-key passthrough | `mac:OpenKey.mm:16-18,670-673` | Cmd+C, Ctrl+W, F-keys, arrows unchanged | Keep — silently breaking shortcuts is the worst parity failure | P0 |
| English-mode pass-through + macro | `mac:OpenKey.mm:668-682` | Vietnamese off means app receives keys verbatim | Keep | P0 |
| Other-language gating via input source | `mac:OpenKey.mm:693-713` | No Vietnamese when the OS keyboard language is Japanese | Redesign — the mac check keys on the *input source*, not the app; verify semantics before porting | P2 |

### 8.2 Switching and per-app memory

| Feature | Where it lives | User-visible effect | Verdict | Pri |
|---|---|---|---|---|
| Programmable toggle chord (modifiers + any key, incl. Space, beep option) | `mac:OpenKey.mm:515-542`; `mac:ViewController.m:241-281`; `mac:MyTextField.m:40-56` | One key to switch to English and back | Keep | P0 |
| Remember language per app | `eng:SmartSwitchKey.cpp:46-73`; `mac:OpenKey.mm:207-227` | Switching to Terminal restores English, back to Safari restores Vietnamese | Keep | P0 |
| Remember charset per app | `mac:OpenKey.mm:219-232` | Photoshop keeps a different charset | Keep | P1 |
| Temporary spell-check off (hold Ctrl) | `mac:OpenKey.mm:652-654` | Type a foreign name without losing marks | Keep | P1 |
| Temporary engine off (hold Cmd/Alt) | `mac:OpenKey.mm:655-657` | Suspend for one word | Keep | P1 |
| Beep on toggle | `mac:OpenKey.mm:533-542` | Audible feedback | Keep | P2 |
| No user-editable app lists | n/a | — | Redesign: expose the smart-switch map and the quirk lists, or people will keep being surprised by hardcoded behaviour | P2 |

### 8.3 Chrome/Spotlight/editors workarounds

| Feature | Where it lives | User-visible effect | Verdict | Pri |
|---|---|---|---|---|
| Empty-character injection before replacement | `mac:OpenKey.mm:339-357,742-755` | No duplicated/garbled words in Chrome, Excel, Slack | Keep — Chromium and Slack are daily-work surfaces | P0 |
| Chromium-only Shift+Left variant | `mac:OpenKey.mm:743-749` | Fix for the remaining doubling in Chromium address bars | Keep (redesign as a capability probe rather than a bundle list) | P1 |
| Spotlight selection replacement | `mac:OpenKey.mm:178-198,756-762` | Spotlight search field not left with stray text | Keep | P1 |
| Sublime zero-width-space variant | `mac:OpenKey.mm:52-55,344-346` | Sublime does not insert a visible gap | Keep | P2 |
| Engine `extCode == 4` opt-out | `eng:Engine.cpp:345,990` | No stray narrow space when restoring a word | Keep | P1 |
| Windows Metro double-backspace | `win:OpenKey.cpp:271-286` | UWP apps delete the right amount | Platform-specific: keep for a Windows target | P2 |
| Windows clipboard paste output mode | `win:OpenKey.cpp:371-380` | Makes some legacy apps and games usable | Redesign: decide per platform (see §11) | P2 |

### 8.4 Surfaces and plumbing

| Feature | Where it lives | User-visible effect | Verdict | Pri |
|---|---|---|---|---|
| Status-bar menu with language, input type, charset, tools, panel, macro, about, quit | `mac:AppDelegate.m:201-242` | Everything reachable in two clicks | Keep (add the missing quick toggles Windows has) | P0 |
| Control panel: 4 tabs (primary, macro, system, info) | `mac:ViewController.m:54-107`; `Main.storyboard` | All settings in one window | Redesign (see 04-ui-options) | P1 |
| Convert tool window + quick convert | `mac:ConvertToolViewController.mm`; `mac:OpenKeyManager.m:109-131` | Fix a copied paragraph's charset | Keep | P1 |
| Macro editor with import/export | `mac:MacroViewController.mm` | Maintain the shorthand table | Keep | P1 |
| Accessibility permission prompt | `mac:AppDelegate.m:94-116,149-152` | Explains why nothing types | Keep | P0 |
| Sleep/wake tap restart | `mac:AppDelegate.m:537-543` | Still works after lid close | Keep | P0 |
| Space change resets session | `mac:AppDelegate.m:545-547` | No cross-space contamination | Keep | P1 |
| Single instance per user | `mac:AppDelegate.m:126-146` | Two users can each run it | Keep | P1 |
| Launch at login | `mac:AppDelegate.m:323-325` | Autostart | Keep | P1 |
| Dock icon toggle | `mac:AppDelegate.m:320-322` | Visible in Dock if wanted | Keep | P2 |
| Grey/monochrome status icon | `mac:AppDelegate.m:364-382` | Matches menu-bar style | Keep | P2 |
| Panel on launch | `mac:AppDelegate.m:164-172` | Easier first run | Keep | P2 |
| Update check + updater bundle | `mac:OpenKeyManager.m:149-235` | In-app upgrade prompt | Redesign (package manager / notarised updater) | P2 |
| Reset to defaults button | `mac:ViewController.m:495-511` | Recovery from bad config | Keep | P2 |
| About window with links and version | `mac:AboutViewController.m` | Support and version info | Keep | P2 |

---

## 9. Platform gap analysis

### Present in Win32, absent on macOS (candidates to add for a cross-platform rewrite)

| Feature | Where | Effect | Verdict | Pri |
|---|---|---|---|---|
| Spell-check toggle from the tray | `win:SystemTrayHelper.cpp:58,108-110` | One-click spelling off | Keep | P1 |
| Smart-switch and macro toggles from the tray | `win:SystemTrayHelper.cpp:59-60,114-120` | One-click | Keep | P2 |
| Output via clipboard + Shift+Insert | `win:OpenKey.cpp:371-380,443-455` | Works in apps that ignore synthetic key events | Redesign — no Unix equivalent; only meaningful on Windows | P2 |
| UWP/Metro support | `win:OpenKey.cpp:271-286,698-701` | Typing in Store apps | Platform plumbing | P2 |
| Elevated restart (`vRunAsAdmin`) | `win:AppDelegate.cpp:172-200` | Typing inside games/anti-cheat apps | Redesign: an explicit "elevated helper" story | P1 |
| Desktop shortcut creation | `win:MainControlDialog.cpp:183-184` | Discoverability | Drop | P2 |
| Modern taskbar icon option | `win:OpenKey.cpp:93`; `win:MainControlDialog.cpp:174-175,346` | Visual consistency | Keep | P2 |
| Ctrl/Alt/Win/Shift chord options | `win:OpenKey.rc:123-126` | Windows modifier vocabulary | Keep on Windows | P0 (on Win) |
| Single "Simple Telex" instead of two variants | `win:OpenKeyManager.cpp:20` | Fewer choices | Keep mac's two, map Windows' one onto Simple Telex 1 | P2 |

### Present on macOS, absent in Win32

| Feature | Where | Effect | Verdict | Pri |
|---|---|---|---|---|
| Simple Telex 2 as a separate mode | `mac:AppDelegate.m:330-338` | Distinct mark set | Decide whether to keep two variants | P2 |
| `vPerformLayoutCompat` (Dvorak/Colemak) | `mac:OpenKey.mm:573-613` | Telex on non-QWERTY layouts | Keep — required if goKeys targets non-US layouts anywhere | P1 |
| Spotlight-style selection replacement | `mac:OpenKey.mm:196-198` | Correct behaviour in a search field that eats backspaces | Keep (generalise to "selection-based replacement") | P1 |
| Dock icon toggle | `mac:AppDelegate.m:320-322` | Dock visibility | Keep | P2 |
| Per-user single instance | `mac:AppDelegate.m:126-146` | Multi-user Macs | Keep | P1 |
| Accessibility-permission onboarding | `mac:AppDelegate.m:94-116` | Users understand the failure | Keep | P0 |
| Mouse-drag also ends session | `mac:OpenKey.mm:687-690` | Selecting text mid-word behaves | Keep | P1 |

---

## 10. Defects and traps found while reading (fix or consciously preserve)

1. `FreeMark` is a dead switch: UI writes it, both platforms force it to 0 at init (`mac:OpenKey.mm:90`, `win:OpenKey.cpp:83`), yet the engine branches on it (`eng:Engine.cpp:1504`). Users who ticked "Cho phép bỏ dấu tự do" got nothing.
2. First-run config writes the wrong value into `SwitchKeyStatus` and `SendKeyStepByStep` (`mac:AppDelegate.m:294,301`). A rewrite must not copy that code path, but must also not "improve" the defaults people ended up with.
3. Default orthography is old-style in practice, despite the compile-time constant saying modern (`mac:AppDelegate.m:33` vs `:296`; `win:AppDelegate.cpp:24` vs `win:OpenKey.cpp:86`).
4. `vUseMacroInEnglishMode` and `vRestoreIfWrongSpelling` defaults differ per platform (0 on mac first run, 1 on Windows), so identical settings screens produce different behaviour.
5. Temp-off-spelling flips the global `vCheckSpelling` rather than skipping the check for one word (`eng:Engine.cpp:1223-1227`); it is restored only when a new session starts. A rewrite that models this per-word will behave differently in the middle of an existing word.
6. `_unicodeCompoundApp` uses prefix matching including `com.apple.` (`mac:OpenKey.mm:57,169-176`), so *every Apple app* is treated as "unicode compound sensitive". That is a behavioural contract in disguise, not an oversight.
7. Spotlight is special-cased by window owner name (`mac:OpenKey.mm:178-187` compares `kCGWindowOwnerName` to `@"Spotlight"`) — fragile across macOS versions, and there is no API-stable replacement.
8. The "fix suggestion" workaround injects a real (invisible) character into the user's document (`U+202F`/`U+200C`) before deleting it (`mac:OpenKey.mm:339-357`). This is observable: selecting the text may reveal narrow no-break spaces in some apps, and it affects undo.
9. Windows Chromium list is exact exe names (`chrome.exe`), the macOS list is bundle-id prefixes; a rewritten Chromium detection has to pick one strategy.
10. Windows exposes the same flag as "use clipboard" while macOS exposes it as "send key by key" (`mac:ViewController.m:284-288`; `win:MainControlDialog.cpp:366`). Same setting, opposite meaning.
11. Windows first run writes the macOS Z keycode into the toggle-chord setting (`win:OpenKey.cpp:88`), while the hook compares against Windows virtual-key codes (`win:OpenKey.cpp:517-524`). Read from code: a settings-free Windows profile appears to have no working toggle chord until the user sets one or presses "Cài đặt gốc". Worth reproducing on a real Windows box before porting the defaults.
12. Windows "Cài đặt gốc" (reset) turns macros **off** (`win:AppDelegate.cpp:183`) although a fresh install starts with them on (`win:OpenKey.cpp:91`). A reset silently removes a feature the user had.

---

## 10a. Deliberate differences from OpenKey in goKeys

Each of them is listed here so a difference in a comparison is never a
surprise. The first is a repair: **an edit never deletes text before the word.**
Both legacy engines count the character they are about to type in
`backspaceCount`, so a bare horn key (`[`, `]`, `w`) after a one-letter word
that already has a tone deletes one character of the text BEFORE the word:

| typed | OpenKey field (text before the word was "XY") | goKeys field |
|---|---|---|
| `as[` | `Xaớ ` | `XYaớ ` |
| `isw` | `Xiứ ` | `XYiứ ` |
| `oj}` | `XoỰ ` | `XYoỰ ` |

The words themselves are identical; only the character before the word is kept.
`docs/harness/diff.sh` allows exactly this class and fails anything else.

goKeys tracks how many characters the word being typed has on the field and
caps every edit's `backspaceCount` at it, so the count is exact: it can neither
eat earlier text nor leave a letter behind. The count starts again at every
word boundary — a space, a line break, a tab, a punctuation mark — so a word is
never affected by the one before it (`b sp i s w` keeps its space, where OpenKey
gives `biứ`).

A word takes its own count with it into the typing history: the entry the engine
saves at the break carries the number of characters it has on the field, and a
backspace that takes the word back — over one or several spaces, over the
letters typed after it, over a restored word or a macro, or past the start of a
word longer than the 32-cell buffer — puts that number back. That is how
`mus k<<is` edits the word the person sees (`muis`), and how a space that was
never typed at all (`b sp bs us[`) still leaves the count right.

The count also starts again at the key that ended the word, whatever ended it:
a restore, a macro or a quick end consonant rewrite, and whatever key it was —
Return, Tab, Escape, forward Delete, an arrow, or the punctuation a restore
replays. OpenKey keeps the finished word in `backspaceCount` there unless the
key was a space, so with `restore_if_wrong_spelling` on, `wz` Return `isw` gives
`wziứ` (the line break is deleted and the lines join), Tab does the same, an
arrow deletes the letter before the cursor, and `wz` Escape `isw` deletes the
`z`. A macro's Return deletes the break too (`ko` Return `isw` gives
`khôngiứ`), and so does a quick end rewrite (`yh` Return `]r[` gives `ynhưở`).
goKeys gives `wz`, the break, then `iứ`, the same after `{y`, `w2` and `as[`,
and keeps the break after the macro and the quick end rewrite.

Punctuation typed before a word is beside it, not part of it, so it does not
raise the cap either: OpenKey deletes the comma in `,isw` (it gives `iứ`) and in
`ba,isw` (it gives `baiứ`); goKeys gives `,iứ` and `ba,iứ`. Brackets and the VNI
digits do count, because they type cells of the word: `[` is a horn key (`[isw`
gives `óiw`) and `1` a mark key.

`docs/harness/diff.sh` cannot see either difference: the legacy engine deletes
the same text, so the lines agree, its fixed alphabets contain no punctuation,
and its sequences are too short for the break chains.

Four more places where this port is deliberately not OpenKey, all small and
all listed here so a difference in a comparison is never a surprise:

- **Restore before a shifted digit.** With `restore_if_wrong_spelling` on,
  OpenKey restores a misspelt word before `. , ; / ? ' " - = :`, Return, Tab and
  the arrows, but not before a key that gives `!` or `)`; those stay
  `ửok!`. goKeys restores before them too (`work!` → `work!`), because they
  type a character and end the word just like the others.
- **No NUL for a cell the output charset cannot spell.** OpenKey sends a
  U+0000 for such a cell (`OpenKey.mm:448`); goKeys sends nothing, and counts
  the characters the cells really have on the field instead of the cells. The
  visible result is OpenKey's with its NULs removed: `twofor` gives `tổ` in
  both, where a cell-counting port would give `ổ`.
- **A macro is not expanded from a key code.** With `autoCapsMacro` on and a
  trigger `a`, OpenKey expands `w ` to `anh ` (it compares the key code, and
  `w` is code 0 there); goKeys compares the typed text and types `w `.
- **A macro replaces exactly its own keys.** The expansion deletes the
  characters the trigger's keys put on the field — punctuation and the digit
  that starts a line included (`/tks`, `c-t`, `2fa`) — which the word's own
  count leaves out. The trigger is the keys still on the field: a Backspace
  over punctuation or a digit leaves that key with it (`/<tks` types `tks`, not
  `/tks`), a word taken back brings its own keys back (`c-y<t` finds `c-t`,
  `mo,<ko` types `moko` where OpenKey expands `ko` inside the word), and a Tab
  or a Return between the keys and the caret clears them in English mode. So
  `ko`, Return, `ko-j`, three backspaces and `/` type `k/` (OpenKey keeps the
  older `ko` keys and runs the macro over the word `k`). An expansion also
  clears the keys it replaced, so a trigger cannot fire again from keys that
  sat before it: `ko` then `-pp<<` and Space keeps the `-`.
- **A shortcut ended by Return starts a new word.** OpenKey leaves its "handled"
  flag set, so a list of shortcuts, one per line, expands on every other line;
  goKeys expands on every line (`ko` Return `ko` Space gives `không`, a line
  break, then `không`). The golden vector `macro.enter.then` records the legacy
  bytes and `crates/gokeys-core/tests/golden.rs` lists this one deliberate
  difference.

The case rules for `autoCapsMacro` are OpenKey's (`Macro.cpp:165-195`): the
first letter of the trigger must be upper case; a second upper letter compares
the rest without case and upper-cases the whole expansion (`BTw` → `BY THE
WAY`); otherwise the rest must match exactly and only the first letter of the
expansion is upper-cased (`Btw` → `By the way`), so `BtW` and `btW` do not
match `btw`. Unicode case, so `Đ` and `Ư` count.

Two smaller repairs where the legacy behaviour was a defect rather than a
feature, both pinned by `crates/gokeys-core/src/convert.rs` tests:

- **Convert tool, remove marks:** the legacy code ignored the capitalisation
  options when stripping marks, so `Toi` could come back `toi`. goKeys applies
  the chosen case.
- **Convert tool, TCVN3 (ABC):** a toned vowel has one byte for both cases.
  goKeys reads it as lower case (what the legacy tool wrote), so a TCVN3 round
  trip of `tiếng việt` no longer returns `tiẾng việt`.

### The five engine classes and the layout rule (2026-12-30)

Read back from 2,036 user reports in other Vietnamese apps; each has a test in
`crates/gokeys-core/tests/regressions.rs` (A6 in `frontmost.rs`) and each is a
difference OpenKey does not have. The keys are Telex unless the line says VNI.
`docs/harness/diff.sh` allows exactly these classes on its sweeps — the stretch
and the `ưa` class, each checked on the two fields, a shortcut ending on a new
end key, and the bracket lines against a second run of the port that types the
same keys without the bracket — and fails anything else.

- **A stretched word keeps its syllable.** A word that is a syllable plus a run
  of the same letter (`rồiii`, `vânggg`, `quáaaa`) is what people type to
  stretch a chat word, and OpenKey throws the whole word back to the raw keys at
  the space (`roofiii`, `vaanggg`, `quasaaaa`). goKeys keeps it when the
  syllable is three letters or more, the run starts inside the syllable or right
  after it, and the run is no longer than the syllable (`sư` plus `uu` is not a
  stretch). A **closed** syllable of three letters or more takes a repeat of its
  tone key as a letter only at the **third** press in a row: `dungsss` gives
  `dúngss`, where OpenKey gives `dungss`. The second press stays the legacy
  undo (`dungss` is `dungs`, `tenss` is `tens`), because that is how a tone
  comes off; an open syllable (`aass` is `âs`), a one-letter one and a tone key
  the word already contains (`ưns`, where the `s` is the word's own consonant)
  keep the undo too, and so does `mus k<<is` (`muis`). The stretch is kept while
  the run of the tone key is still at the end of the word, so an English word
  the person typed with a tripled tone letter (`necesssary`, `trafffic`,
  `recesss`) still rests on its raw keys at the space: every common English word
  with one doubled tone letter types exactly as OpenKey types it, with the
  setting off and on (`docs/harness/diff.sh` and the verifier's `sweep.py`
  count 0). Two repeats are not enough to tell a stretch from an English word
  the spelling gate happens to accept (`will`, `detest` are restored, as
  before), so the space keeps only a run of three or more; the shorter ones are
  recognised as they are typed (A5).
- **A shortcut completes on the same ends in both modes.** Space, Return, Tab
  and `. , ! ? ; : ) ] } " '`, plus the legacy `/`, `\`, `-`, `=` and backquote
  set. OpenKey
  completed a shortcut on Space (both modes), Return and eight punctuation keys
  in Vietnamese only, and Tab never; English mode had Space alone. A mark that
  opens what it types is beside the shortcut, not part of it, so `(ko)` gives
  `(không)` and `"ko"` gives `"không"`; a slash keeps its command (`/ko` stays
  `/ko`), and a digit stays in the word (`5h30`, `h3`, and `/h` when `h` is a
  shortcut). In English mode a shortcut does not fire from keys typed after a
  backspace deleted a separator (`s` Space Backspace `1k` does not expand `1k`),
  because those keys began inside `s1k`; Space keeps the legacy behaviour there.
  `]` and `}` are the `ư` key and an end at once, so a trigger that reaches
  them expands (`ko]` is `không]`) and one that does not keeps typing its word.
  The vector `macro.tab` keeps the legacy bytes; `crates/gokeys-core/tests/golden.rs`
  lists the bytes this port types instead.
- **A bracket before a word is a bracket (A3).** `[` is the `ơ` key, so
  `[tooi` typed an `ơ` and then lost both the bracket and the tone (`toi`), and
  `[nhaf` came back raw. When what follows cannot be a Vietnamese word starting
  with `ơ`, goKeys gives the bracket back and types the keys after it as a word
  of their own: `[tôi`, `[nhà`, `[đây`, `{đây` (VNI `[d9a6y`, where `[` stays a
  cell of the word). The words that do start with `ơ` are untouched: `[n` is
  `ơn`, `[i` is `ơi`, `[ts` is `ớt`. The same keys give `[will` rather than
  `[ưill`. It takes a bracket that is the first character of the word (a digit
  typed before it, `1[a`, is not) and a word that is all of the text (a lone
  digit stays as it was); Simple Telex keeps `[` as a bracket and passes it
  through, so there is nothing to give back. The word is typed again in the
  target charset, not converted twice, so `[aacs` in TCVN3 is the bracket plus
  the same bytes `aacs` types there, in every encoding. `ơi` and `ơm` stretched
  (`[ii` `ơii`, `[fmmm` `ờmmm`) are words starting with `ơ` and are left alone.
  A shortcut behind the bracket does not expand: the bracket is the word's own
  mark and the keys are typed as they are (`[ko` is `[ko`, `[ko]` is `[ko]`,
  `[btw` is `[btw`), as the legacy types them, and after Return, Tab or `(` too.
  A closing bracket the word cannot use as a letter is typed after it, so no
  character is lost: `[here]` is `[hể]`, `[maria]` is `[maria]`, `[x]` is
  `[x]`. The word the comma puts back is on the field with its own characters,
  and the count the entry keeps is that one, so the next restore does not delete
  a character more (`market, <<s` is `markets`, not `mmarkets`). A word a
  Backspace brought back keeps the keys it was typed with, not
  its composed cells (a cell that carries a tone types nothing where it is put
  down, so `tieengs, <<b` lost its letters), and the next key extends it instead
  of standing in for it (`note, <<s` is `notes`, not the legacy's `s`); a split
  word whose bracket is gone is checked like any other word (`[note <s` is
  `[notes`, not `[noté`). A bracket word takes its
  edits like the word without the mark, with or
  without a closing bracket (`[ai` Backspace `s` is `[ái`, `[aam <s` is `[ấm`).
  The bracket is on the field as a character of its own, so a Backspace
  takes it back and leaves the word whole (`[hoaif]` Backspace Backspace is
  `[hoài`, `[aam]` Backspace `s` is `[âm]s`), as it is without the mark. And the
  split word takes the next key the
  way the same word does without the bracket: `[tooi` Backspace `s` is `[tos`,
  `[tooi` `s` is `[tối`; the characters the edit rewrites are the ones the
  field has (the `ơ` the bracket typed is one of them), so no letter is
  doubled and none is lost. A closing bracket is the word's punctuation, as the
  legacy types it (`[a}` is `[a}`, `[w}` is `[w}`, `[asa]` is `[ấ]`), and
  `[will`, `[a7` keep their keys as `[` plus the same keys type them.
- **`uơ` after an onset that ends in `h`, and after `q` (A4).** `huow` is `huơ`, `khuow` is
  `khuơ`, `huowr` is `huở`; OpenKey gives `hươ`, `khươ`, `hưở`. `ươ` needs a
  closing consonant or a tail, and when one arrives the `u` takes the horn too:
  `huowng` is `hương`, `huowu` is `hươu` (the one tail that is a letter, and
  only after that `h`), `khuowu` is `khươu`, `thuowng` is `thương` and `thuowr`
  is `thuở` (unchanged). `au[u` and `s}ou` stay as the legacy types them.
- **`ư` + `â` is not a cluster (A5).** `chuwaa` gave the unspellable `chưâ`;
  goKeys types the second `a` as a letter, so the word is the stretched
  `chưaa`. `chuaa` still gives `chuâ` (`uâ` takes a closing consonant, as in
  `chuẩn`).
- **Every Latin keyboard layout composes (A6, macOS).** OpenKey stopped
  composing unless the input source's first language tag was `en`, so German,
  French and US International paused Vietnamese even though they type the same
  letters (XK#16). goKeys asks Text Input Sources for the *type* and the
  ASCII-capable property: a keyboard layout that can type ASCII composes,
  whatever its language; an input method leaves the language tag to decide, as
  it always did: Apple's Vietnamese and a Japanese IME in kana mode pause (their
  tags are `vi`, `ja`), and a Romaji IME, whose tag is `en` and with which
  people type Latin text, composes. A layout that cannot type ASCII pauses. When
  the type cannot be read, the language tag decides as before. No new setting;
  `vOtherLanguage` still owns the switch. The tap and `frontmost.rs` tests pin
  the three answers.

### Known, left open: a shortcut fired from keys a backspace had joined

A backspace that deletes the space, or a whole word, leaves the shortcut trigger
holding keys that are no longer the text before the caret: `,ko were` plus three
backspaces and Space expands `ko` from the comma and deletes it (`, WXYZ`), and
`1k` does the same in English mode after `s`, Space, Backspace. The trigger is
the keys typed since the last word break whatever was deleted underneath them,
which is OpenKey's rule and the previous engine build's; the reviewer's macro
checker counts it as a ghost on both. Fixing it means invalidating the trigger
whenever a backspace eats text the trigger does not hold, which turned ~20k
`missed` shortcuts into non-expansions when tried (the trigger must survive the
ordinary backspace inside a word). Left open with the other backspace-chain
cases above.

### Known, left open: a backspace chain across a space after a key the word did not take

A key the host typed but the word did not take (a VNI digit that marks nothing,
`a7`; a Tab in English mode) leaves the count and the word buffer one character
apart. A space after it, then backspaces, can then take a spaces entry back from
history while the host deletes something else, and the next edit deletes one
character before the word:
`w}}` Space `a7` Backspace Backspace `;` (VNI, quick start consonant) deletes
the space, and `u` Space `owsw` Space Backspace Backspace Backspace `r` crosses
the line break. Both were found by the reviewer's checker in about 2 of 16.4M
random runs (the port reports 1–9 per 15M-key seed). OpenKey has the same
index/screen split but no count cap, so it is not a regression against it. The
coordinator left it for after the install (2026-12-30).

The saved count can also be stale when a bracket ended the word: the entry holds
the word before the bracket's rewrite, so `wxaw{<<` sends `back: 3` for a word of
two characters and deletes the `X`; OpenKey keeps it (`XYũa`). Counting the
deleted character instead fixed this but left a letter behind when a word came
back over `[` or `]` — 37 odd cases in 200,000 sequences (`Xoóa` for `Xóa`)
against the 1 this costs — so the old rule stays and the real cure is to save the
count of the word the bracket left, not to change the decrement. Left for after
the install by the coordinator (2026-12-30); the test is
`a_restoring_backspace_counts_the_character_it_deletes`, `#[ignore]`d.

Two shortcut defects found while fixing the trigger keys, left as they are
(2026-12-30): with quick telex on (off by default) `kko` Space types `kkhông`
although the field shows `kho`, because `on_key` returns before the trigger keys
are updated — OpenKey does the same; and `;aaa` Return (the field is `;aa`) is
taken as the trigger `;a` (rare, not compared with OpenKey). The reviewer's
checker reports the first as `ghost`/`inside` with quick telex on.

---

## 11. Decisions for the person (either choice is defensible)

1. **Insertion strategy.** Keep in-app replacement (BC1) or introduce an accessibility/text-insertion path for reliability in apps that fight synthetic keys? Recommendation: keep in-app replacement as primary, because undo and focus semantics are what users know.
2. **Chromium/Spotlight workarounds.** Port them as-is (bundle list + window-owner-name probe), or replace with capability detection? Recommendation: port as-is first for parity, then improve, because the doubling bug is the historically loudest complaint.
3. **Legacy charsets.** Ship TCVN3, VNI Windows, CP1258, Unicode tổ hợp in v1, or Unicode-only plus a conversion path? Recommendation: ship Unicode plus the convert tool in v1, add the others when a user needs them — but say so in the release notes, because "my old document is TCVN3" is a real workflow.
4. **FreeMark.** Restore the feature behind a working switch, or delete the checkbox? Recommendation: delete the UI and keep the engine branch off; nothing observably worked.
5. **Clipboard output mode (Windows).** Keep it as a compatibility escape hatch, or rely on SendInput only? Recommendation: keep, gated behind an "advanced" toggle, because games and legacy Win32 controls need it.
6. **Simple Telex 1 vs 2.** Two modes or one? Recommendation: keep both; cost is a menu entry and a charset table column.
7. **Smart-switch semantics.** "Remember per app" (implemented) vs "exclude these apps" (Windows label). Recommendation: keep remember, rename the Windows string, and add an explicit exclusion list later.
8. **Macro storage.** Keep the binary blob (parity, zero migration) or switch to a portable text format and keep a one-time importer? Recommendation: new text format plus importer — it removes the opaque blob without stranding data.
9. **Updating.** In-app updater (as today) or delegate to Homebrew/sparkle-less package flows? Recommendation: no self-updater in v1.
10. **Toggle chord defaults.** ⌥Z was the mac default string; Alt+Z is what Windows shipped. Recommendation: keep each platform's muscle memory; do not unify.
11. **Per-app exception lists.** Keep them hardcoded (safe, invisible) or expose them in settings? Recommendation: hardcode in v1, expose in v2 with telemetry-free bug reports driving additions.
12. **Metro/UWP and elevated mode.** Are Windows Store apps and games in scope for v1? If not, say explicitly, because `vSupportMetroApp`/`vRunAsAdmin` exist precisely because users demanded them.

---

## Appendix: how this inventory was built

- Every `NSUserDefaults` key was found by grepping the mac sources for `LOAD_DATA`, `integerForKey`, `boolForKey`, `objectForKey`, `setInteger`, and cross-checked against the UI controls wired in `ViewController.m`, `MacroViewController.mm`, `ConvertToolViewController.mm`, `AboutViewController.m`.
- Every engine behaviour was traced from `Engine.cpp` globals declared in `AppDelegate.m` / `OpenKey.cpp` to the branch that consumes them.
- Platform gaps were established by grepping each flag name across both platform trees, then reading the call sites; a flag absent from the other tree is listed in §9.
- No source file was modified, no app was launched, and no build was performed to produce this document. Behaviour stated here is read from code, so anything requiring a running app (timing of the empty-character race, exact undo granularity per app) is marked only where it matters and remains unverified at runtime.
