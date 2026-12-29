# 03 — Platform migration: OpenKey (Objective-C) → VieKeys (Rust)

**Date:** 2026-12-29
**Host:** macOS 26.6.2 (25G83), Apple Silicon; Xcode 27.0 (27A266a); SDK 27.0 (`MacOSX27.0.sdk`).
**Scope:** everything *around* the engine — build, distribution, input capture, process model, UI shell, risk. Engine semantics (tone placement, code tables) are out of scope; this document specifies the seam the engine must sit behind.
**Evidence policy:** every deprecation claim below has the compiler output or the SDK/Apple text next to it. Anything reasoned but not directly observed is tagged **INFERENCE**. Evidence IDs (EV-n) resolve in Appendix A; links in Appendix B.

---

## 0. Verdict

1. **The macOS source does not build on this machine.** Not a warning: a hard stop. The project's deployment target is 10.10; Xcode 27 accepts only 12.0–27.0.x (EV-2). Raised to 12.0 it builds cleanly, with 9 unique warnings (8 deprecation sites + 1 autosynthesis) (EV-3, EV-4).
2. **The shipping bundle cannot be reproduced from this tree.** HEAD has one native target; the `OpenKeyHelper` and `OpenKeyUpdate` schemes reference targets that were deleted in commit `1ae3d55` (2023-01-17) and both fail with "Scheme … is not currently configured for the build action" (EV-6, EV-7, EV-21). The installed updater binary has **no source in the repository**.
3. **Runtime on macOS 26.6.2 still works** — signed universal app, native arm64, login helper running (Accessibility grant **INFERENCE** from the app being in daily use) — but three latent failures are already live in the code: no secure-input detection, no event-tap re-enable, no permission-revocation recovery (EV-12). A Vietnamese IME on macOS 26 is currently broken by Chrome's secure-input bug today (EV-18).
4. **Distribution is the weakest link, not the code.** Developer ID signature, **no hardened runtime**, **no stapled ticket**, `spctl` reports `source=Developer ID` (not "Notarized Developer ID"), and the in-app updater mounts a downloaded DMG with `hdiutil` with no signature verification visible in the binary (EV-8, EV-9, EV-12). The update feed advertises 2.0.3 (build 47) while the installed app is 2.0.5 (build 49) — nobody is being updated (EV-10).
5. **There is no cross-platform input API.** macOS: IMK (proper IME) vs. CGEventTap (global hook); Windows: TSF vs. `WH_KEYBOARD_LL` + `SendInput`; Linux: IBus/input-method-v2 vs. X11 XRecord/XTEST, and Wayland forbids global interception. Each has a different permission and a different set of apps where it silently fails.
6. **Recommendation:** engine crate with no OS types (`Key` in, `Edit` out) + one transport crate per OS + a headless daemon + Tauri v2 settings UI (framework-level; visual direction stays a separate decision). On macOS make **IMK the primary transport and the event tap an opt-in "global mode"**, because the tap's permission model is being tightened in macOS 27.3 (EV-15, EV-17).

**The one thing that would derail the project:** betting the product on a permanently-granted active `CGEventTap`. Design for a transport that can be swapped per OS release.

---

## 1. What was actually run

```bash
sw_vers; xcodebuild -version; xcrun --show-sdk-version          # EV-1
xcodebuild -project Sources/OpenKey/macOS/OpenKey.xcodeproj -scheme OpenKey \
  -configuration Release -derivedDataPath /tmp/okbuild/dd \
  SYMROOT=/tmp/okbuild/sym OBJROOT=/tmp/okbuild/obj \
  CODE_SIGNING_ALLOWED=NO build                                  # EV-2 (fails)
# same command + MACOSX_DEPLOYMENT_TARGET=12.0                   # EV-3 (succeeds)
# same command + MACOSX_DEPLOYMENT_TARGET=26.0                   # EV-5 (surfaces SMAppService-era warnings)
xcodebuild -scheme OpenKeyHelper … ; -scheme OpenKeyUpdate …     # EV-6 (both fail)
clang++ -std=c++{14,17,20,23,26} -fsyntax-only <codecvt probe>    # EV-11
codesign -dv --verbose=4 /Applications/OpenKey.app ; lipo -archs … ; \
  xcrun stapler validate … ; spctl -a -vvv -t exec …              # EV-8
launchctl list | grep -i openkey ; log show …                     # EV-9
curl https://raw.githubusercontent.com/tuyenvm/OpenKey/master/version.json  # EV-10
```

No source file was modified; builds wrote only to `/tmp/okbuild`. `git status` is clean.

---

## 2. What breaks today (macOS 26 / Xcode 27)

### 2.1 Hard blocker: deployment target

```
$ xcodebuild … build
error: The macOS deployment target 'MACOSX_DEPLOYMENT_TARGET' is set to 10.10,
but the range of supported deployment target versions is 12.0 to 27.0.x.
(in target 'OpenKey' from project 'OpenKey')
** BUILD FAILED **   (exit 65)
```

`project.pbxproj` target settings: `MACOSX_DEPLOYMENT_TARGET = 10.10` (Release/Debug at target level), project level 10.14, `MARKETING_VERSION = 2.0.4`, `CURRENT_PROJECT_VERSION = 48`, `CLANG_CXX_LANGUAGE_STANDARD = gnu++14`, `CLANG_ENABLE_MODULES = NO` at target level (EV-4). Reverting to 10.13 in commit `28329bb` ("reverse dev team name and min macos target") is what made the project unbuildable by later Xcodes.

Overriding to 12.0 builds both slices (`x86_64 arm64`) with exit 0. So the source itself is fine; the *project settings* are the break.

### 2.2 Deprecation warnings (verbatim, target 12.0)

Each line occurs twice (once per architecture). This is the complete set (EV-4). The `SMLoginItemSetEnabled` row only appears when the deployment target is raised to ≥13; it is hidden at 12.0 because the deprecation postdates the target (EV-5):

| API | Warning text | Deprecated | Replacement | Sites |
|---|---|---|---|---|
| `setAllowedFileTypes:` | `'setAllowedFileTypes:' is deprecated: first deprecated in macOS 12.0 - Use -allowedContentTypes instead` | 12.0 | `allowedContentTypes` | MacroViewController.mm:87, :111 |
| `NSCriticalAlertStyle` | `'NSCriticalAlertStyle' is deprecated: first deprecated in macOS 10.12` | 10.12 | `NSAlertStyleCritical` | MacroViewController.mm:98, :124 |
| `NSKeyDownMask` | `'NSKeyDownMask' is deprecated: first deprecated in macOS 10.12` | 10.12 | `NSEventMaskKeyDown` | MyTextField.m:28 |
| `fullPathForApplication:` | `'fullPathForApplication:' is deprecated: first deprecated in macOS 11.0 - Use -[NSWorkspace URLForApplicationWithBundleIdentifier:] instead.` | 11.0 | `URLForApplicationWithBundleIdentifier:` | OpenKeyManager.m:232 |
| `NSWorkspaceLaunchConfigurationArguments` | `'NSWorkspaceLaunchConfigurationArguments' is deprecated: first deprecated in macOS 11.0 - Use -[NSWorkspaceOpenConfiguration setArguments:] instead.` | 11.0 | `NSWorkspaceOpenConfiguration.arguments` | OpenKeyManager.m:235 |
| `launchApplicationAtURL:options:configuration:error:` | `'launchApplicationAtURL:options:configuration:error:' is deprecated: first deprecated in macOS 11.0 - Use -[NSWorkspace openApplicationAtURL:configuration:completionHandler:] instead.` | 11.0 | `openApplicationAtURL:configuration:completionHandler:` | OpenKeyManager.m:235 |
| `SMLoginItemSetEnabled` | `'SMLoginItemSetEnabled' is deprecated: first deprecated in macOS 13.0 - Please use SMAppService instead` | 13.0 | `SMAppService` | AppDelegate.m:324 |
| *(not a deprecation)* | `autosynthesized property 'macroContent' will use synthesized instance variable '_macroContent', not existing instance variable 'macroContent'` | — | rename ivar | MacroViewController.mm:19 |

Two important negatives, because they are commonly assumed:

* **Carbon is not "deprecated" in the SDK.** The build imports `<Carbon/Carbon.h>` and calls `TISCopyCurrentKeyboardInputSource` with zero warnings. SDK 27 still ships `Carbon.framework` → `HIToolbox` → `TextInputSources.h`, and neither `TISCopyCurrentKeyboardInputSource`, `TISGetInputSourceProperty`, nor `IsSecureEventInputEnabled` carry a deprecation attribute (EV-13). `CGEvent.h` contains no `API_DEPRECATED` at all: the only `DEPRECATED` string is a prose comment above `CGEventPostToPSN` ("DEPRECATED; use CGEventPostToPid instead"), a function that is still `API_AVAILABLE(macos(10.4))` and therefore produces no compiler warning. `CGEventTapCreate` and `CGEventTapCreateForPSN` are undecorated.
  Tension to be aware of: macOS 26 release notes say "AGL is no longer available in the macOS SDK … and Carbon no longer exists in the SDK" (EV-16). The observed SDK contradicts the second clause for HIToolbox. **INFERENCE:** the note refers to the Carbon *application* framework/AGL, not to HIToolbox's TIS surface; either way, HIToolbox is the last thing to keep depending on.
* **There is no Boost anywhere in this repository.** `grep -rni boost` over `engine/` and `macOS/ModernKey/` returns nothing. The Boost.Predef hypothesis does not apply.

### 2.3 C++: `codecvt`/`wstring_convert`

The project pins `gnu++14`, which is the only reason the engine compiles silently. Probe with the same SDK (EV-11):

```
c++14: rc=0  diagnostics=0
c++17: warning: 'codecvt_utf8_utf16<wchar_t>' is deprecated [-Wdeprecated-declarations]
c++20: warning: 'codecvt_utf8_utf16<wchar_t>' is deprecated [-Wdeprecated-declarations]
c++23: warning: 'codecvt_utf8_utf16<wchar_t>' is deprecated [-Wdeprecated-declarations]
c++26: error: no member named 'wstring_convert' in namespace 'std'
```

Header note: `codecvt:573: class _LIBCPP_DEPRECATED_IN_CXX17 codecvt_utf8_utf16 …`.

Source: `Engine.cpp:126` — `static std::wstring_convert<std::codecvt_utf8_utf16<wchar_t>> converter;`, exported in `Engine.h:242-243` as `wstring utf8ToWideString(...)` / `string wideStringToUtf8(...)`; `ConvertTool.cpp` includes `<codecvt>` too.
Consequences for the port: the engine's public API is `std::wstring`, which is **UTF-32 on macOS/Linux and UTF-16 on Windows** — the current "pure engine" is not actually portable in its string layer, and `codecvt_utf8_utf16<wchar_t>` is the wrong tool on 32-bit `wchar_t` platforms anyway. The Rust engine must take/return `String` (UTF-8) or `Vec<char>`, with conversion at the transport boundary only. Do not port `<codecvt>`; use `char::from_u32`/`char::encode_utf16` if UTF-16 is needed for Win32 calls.

### 2.4 Project/version skew and the missing helpers

* `xcodebuild -list`: **Targets: `OpenKey`**; **Schemes: `OpenKey`, `OpenKeyHelper`, `OpenKeyUpdate`** (EV-7).
* `xcodebuild -scheme OpenKeyHelper` → `error: Scheme OpenKeyHelper is not currently configured for the build action.` (exit 66); same for `OpenKeyUpdate` (EV-6).
* The targets were removed in `1ae3d55` "Add Simple Telex 2" (2023-01-17), which deleted 295 lines from `project.pbxproj` (4 targets → 1) while keeping the schemes.
* The `OpenKeyUpdate` *group* still points at `Sources/OpenKey/macOS/OpenKeyUpdate`, a directory that does not exist in any revision (also absent at tag 2.0.5). The installed `OpenKeyUpdate.app` therefore has **no corresponding source in the repository** (EV-8, EV-21).
* Version skew, three ways (EV-10): installed **2.0.5 (49)**, repo `MARKETING_VERSION 2.0.4 / CURRENT_PROJECT_VERSION 48`, update feed **2.0.3 (47)**. The feed is older than every current build, so `checkNewVersion` never offers an update.

### 2.5 Deadweight to drop, not port

| Item | Observation |
|---|---|
| `EventKit.framework` | linked in the Frameworks phase, never imported or called (EV-4) |
| `IOKit.framework` | file reference only, not linked, not used |
| `OTHER_LDFLAGS = ("-lc++\n-lc++")` | duplicated `-lc++` in one string with an embedded newline (Release + Debug) |
| `NSAppleEventsUsageDescription` = "Used for keyboard" | no AppleEvents are used; the only AppleScript is a dead fallback (see 3.3) |
| `NSInitialToolTipDelay` written at every launch | tooltip hack, not a product setting |
| `Status*.tiff` + manual `GrayIcon` | status-bar images with a hand-rolled `setTemplate:` toggle; replace with SF Symbols/asset-catalog template images |
| 2,281-line `Main.storyboard` + helper `MainMenu.xib` | `ibtool` compiles them with no warnings — they are *not* deprecated, but they are undiffable and a merge magnet. Replace with programmatic AppKit or the new UI shell. |
| manual `.xcodeproj` | 644-line pbxproj, no generator, no macOS CI. Replace with Cargo/`xtask` bundling (or XcodeGen if an Xcode project is needed at all). |

---

## 3. Runtime behaviour on macOS 26.6.2

### 3.1 Still working (verified)

* `/Applications/OpenKey.app` is a universal binary: `x86_64 arm64` (EV-8). No `ARCHS`/`EXCLUDED_ARCHS`/Rosetta override exists in the project, so Release builds both slices and the arm64 slice runs natively.
* Developer ID signature `Developer ID Application: Tuyen Mai (7X875U5EVD)`, timestamp 2022-03-19 (EV-8).
* The app and its login helper are running: `launchctl list` shows `com.tuyenmai.OpenKeyHelper` (PID 901) and the app (PID 87138) (EV-9).
* The legacy login item is functional on 26.6: the helper is `submitted by smd`, and the app's launch performs `LSSharedFileListCopySnapshot` calls — consistent with `SMLoginItemSetEnabled`'s legacy implementation (EV-9).
* Single-instance-per-user logic is correct for Fast User Switching: it compares `proc_pidinfo().pbi_uid` against `getuid()` (AppDelegate.m:124-145).

### 3.2 Latent failures in the current design

| # | Failure | Evidence |
|---|---|---|
| R1 | **Secure input stops all typing, silently.** No `IsSecureEventInputEnabled()` call anywhere. Password fields, Terminal's "Secure Keyboard Entry", and apps that leak secure input (Chrome, current) disable the tap. | `grep -rn 'IsSecureEventInputEnabled'` → none (EV-12); TN2150: "keyboard events cannot be intercepted by a keyboard intercept process" (EV-14); Chromium #594466360 "disabling all IMEs", Dec 2026 (EV-18) |
| R2 | **Tap dies after a timeout and never comes back.** No `kCGEventTapDisabledByTimeout` / `kCGEventTapDisabledByUserInput` handling; `CGEventTapEnable` is called exactly once at creation. | `grep -rn 'DisabledBy'` → none (EV-12); CGEvent.h: "If a tap becomes unresponsive … an event tap may be re-enabled by calling this function" (EV-13); CGEventTypes.h: out-of-band types delivered to the callback (EV-13) |
| R3 | **Permission revocation/denial kills the process.** On launch, if `AXIsProcessTrusted` is false the app shows one alert and calls `[NSApp terminate:0]` (askPermission); there is no re-check on activation. | AppDelegate.m:105-111, :147-151, MJAccessibilityUtils.m (EV-12) |
| R4 | **No preedit / marked text.** The app suppresses keys and re-injects Unicode characters, deleting previous characters with synthetic Backspace (or Shift+Left on some apps). Undo, IME-aware editors, autocomplete and spell-check see keystroke soup. | OpenKey.mm:120-121 (Backspace events), 254-305 (`CGEventKeyboardSetUnicodeString`, `CGEventTapPostEvent`), 743-760 (per-app workarounds) (EV-12) |
| R5 | **Hardcoded app lists.** `com.sublimetext.3`, `com.google.Chrome`, `com.brave.Browser`, Edge variants, `com.apple.*`, `com.apple.Spotlight` decide behavior by bundle ID. New apps get wrong behavior until someone patches a list. | OpenKey.mm:55-60 (EV-12) |
| R6 | **BMP-only injection.** `SendPureCharacter(const Uint16&)` sets one `UniChar`; non-BMP text (emoji) cannot be emitted. | OpenKey.mm:252-259 (EV-12) |
| R7 | **Over-release / leak in the frontmost-language check.** `CFRelease(langRef)` releases a borrowed `CFArrayGetValueAtIndex` result; `isource` (a `TISCopy…` +1 reference) leaks on both the non-English early `return event` (OpenKey.mm:704) and the empty-language-array path. | OpenKey.mm:695-708 (EV-12) |
| R8 | **Settings reset writes the wrong keys.** `loadDefaultConfig` writes `vCodeTable` into `SwitchKeyStatus` (should be `DEFAULT_SWITCH_STATUS = 0x7A000206`), and `vUseMacroInEnglishMode` into `SendKeyStepByStep`. "Restore defaults" therefore wipes the switch hotkey and the step-by-step flag. | AppDelegate.m:294, :301 (EV-12) |

### 3.3 What this means for the rewrite

The current app is a *global key hook that fakes an IME*. That is why it needs Accessibility, why it fights Chromium/Spotlight/Sublime, and why R1/R2 kill it without a message. A Rust rewrite should keep that capability (users rely on "type Vietnamese anywhere without switching") but must not make it the only implementation of text input. See §5.

---

## 4. Distribution reality

### 4.1 What the installed build actually is

| Property | Observed value | How |
|---|---|---|
| Version | 2.0.5 (CFBundleVersion 49) | Info.plist |
| Architecture | universal `x86_64 arm64` | `lipo -archs` |
| SDK it was built with | `DTPlatformVersion 11.3`, `LSMinimumSystemVersion 10.10` | Info.plist |
| Signature | Developer ID Application: Tuyen Mai (7X875U5EVD), 2022-03-19 | `codesign -dv` |
| Hardened runtime | **off** — `flags=0x0(none)` | `codesign -dv` |
| Entitlements | **empty dict** (no sandbox, no `cs.*`) | `codesign -d --entitlements -` |
| Notarization ticket | **none stapled** — "does not have a ticket stapled to it" | `stapler validate` |
| Gatekeeper verdict | `accepted`, `source=Developer ID` — not the `source=Notarized Developer ID` form **INFERENCE** | `spctl -a -vvv -t exec` |
| Quarantine | present (`com.apple.quarantine: 03c1;…;Zen;…`) | `xattr -l` |
| Update path | `https://raw.githubusercontent.com/tuyenvm/OpenKey/master/version.json` → GitHub release `OpenKey<ver>.dmg` → `hdiutil attach` | strings of `OpenKeyUpdate` (EV-8) |
| Update payload verification | none visible (no codesign/`SecStaticCode`/hash strings in the helper) | **INFERENCE** from strings |

Notarization requires the hardened runtime: "Enable the Hardened Runtime capability for your app and command line targets", and "when you enable the extra security enforced by the hardened runtime, **as notarization requires**" (Apple, EV-B). With `flags=0x0` this build cannot be notarized as shipped.

### 4.2 Login item: deprecated API, still working

`SMLoginItemSetEnabled` is called on every launch with `com.tuyenmai.OpenKeyHelper` (AppDelegate.m:321-325). SDK header:

```objc
/*! … This API has been deprecated. Please use SMAppService to enable SMLoginItems … */
__OSX_DEPRECATED(10.6, 13.0, "Please use SMAppService instead")
Boolean SMLoginItemSetEnabled(CFStringRef identifier, Boolean enabled);
```

It still works on 26.6 (helper running, EV-9), but the replacement is not cosmetic: `SMAppService` gives you `SMAppServiceStatusRequiresApproval`, and registration requires a code-signed app ("Apps that use SMAppService APIs must be code signed", `SMAppService.h`, EV-13). The old API cannot report "the user turned it off in System Settings".

### 4.3 Multi-user

The app supports one instance per user (per-uid check) and stores state per user in `~/Library/Application Support/OpenKey` (directory absent on this machine; settings live in the `com.tuyenmai.openkey` defaults domain). The updater writes per-user and launches a per-user helper. This is the right shape; keep it, but move to a per-user LaunchAgent (`+[SMAppService agentServiceWithPlistName:]`) or `+[SMAppService mainAppService]` so the daemon's lifecycle is managed by launchd rather than a helper app whose only job is to keep the app alive.

### 4.4 What a new project must do on macOS 26 that OpenKey does not

1. **Build with a supported floor.** Target macOS 13 (Xcode 27 accepts ≥12.0; 13 unlocks `SMAppService`).
2. **Harden, notarize, staple.** `codesign --options runtime --timestamp`, `notarytool submit --wait`, `stapler staple`, then verify with `spctl -a -vvv` and `stapler validate` in CI. Use a stable Team ID and bundle ID: TCC keys on the code's designated requirement, and ad-hoc signing has no stable DR (EV-B forum).
3. **Register as a login item with `SMAppService`** and surface `RequiresApproval` in the UI; never assume registration succeeded.
4. **Make permission onboarding survivable:** `AXIsProcessTrustedWithOptions` prompt + a button that opens `x-apple.systempreferences:…Privacy_Accessibility`; re-check on `NSApplicationDidBecomeActive`; do not terminate the app on denial — run in a degraded mode and say so.
5. **Detect secure input and tap death** (`IsSecureEventInputEnabled`, `kCGEventTapDisabledBy*`) and show state in the menu bar; re-enable the tap and re-create it if needed.
6. **Replace the updater.** Sparkle 2 (EdDSA-signed appcast) or Tauri's updater with signature verification; never mount and copy an unsigned DMG. Ship the helper from source; delete `OpenKeyUpdate` or rebuild it in-tree.
7. **Use a real text-input path** (IMK) for preedit/marked text and for apps where synthetic Unicode misbehaves.
8. **Version the settings schema** and migrate the legacy defaults domain instead of reading `NSUserDefaults` from engine globals.
9. **Log with `os_log`/`Logger`** with privacy annotations (the current code uses `fprintf`; nothing survives in the unified log).
10. **Drop the leftovers:** empty entitlements, dead EventKit/IOKit links, the misleading `NSAppleEventsUsageDescription`, the AppleScript fallback, the duplicated `-lc++`.
11. **Keep the universal binary** while macOS 26 still runs Intel; treat arm64 as the primary slice (it already is).

Also note for the updater: for apps linked on/after macOS 26, `URLSession`'s default minimum TLS is 1.2 (macOS 26 release notes, EV-16). `raw.githubusercontent.com` and GitHub releases are fine, but pin/verify HTTPS and ATS.

---

## 5. Cross-platform input capture design

### 5.0 Two models, not one

| | **Proper IME** (IMK / TSF / IBus) | **Global key hook** (CGEventTap / WH_KEYBOARD_LL / XRecord) |
|---|---|---|
| How text arrives | The client asks the IME for text; the IME gets a composition context | The hook sees raw keys before the app and suppresses/re-injects |
| Preedit / marked text | Yes | No — must synthesize Backspace |
| Works in sandboxed apps | Yes | Only if the app can hold Accessibility/Input Monitoring |
| Needs user to select the IME | Yes (input source / language / engine) | No — always on |
| Sees keys outside text fields | No | Yes (hotkeys, macros) |
| Permission | None (macOS/Windows); engine registration | macOS: Accessibility; Windows: none for the hook, but injection is UIPI-limited; Linux: none on X11 |
| Failure mode | IME not selected | Silent death (secure input, hook timeout, permission) |

VieKeys needs both behaviours but only one can be the default per OS. The engine must not care which one is in use.

### 5.1 macOS

**A. CGEventTap (what OpenKey ships).**
APIs: `CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionDefault, mask, cb, ctx)`, suppress by returning `NULL`, inject with `CGEventTapPostEvent(proxy, ev)` + `CGEventKeyboardSetUnicodeString`, or `CGEventPost(.cghidEventTap, ev)`.

* Permission: **Accessibility** (TCC). Apple DTS, 2026: "Historically, Input Monitor gated access to `CGEventTap`, but you could also gain access to it via Accessibility. If you only need `CGEventTap` and don't need other Accessibility APIs, that's the direction I'd go." (EV-15)
* Hard limit — secure input: Apple TN2150: "This function protects keyboard entry so that keyboard events cannot be intercepted by a keyboard intercept process" (EV-14). Current, live bug: Chrome holds secure input after leaving a password field and "every third-party input method is greyed out … disabling all IMEs" (EV-18). Detect with `IsSecureEventInputEnabled()` and `ioreg -l -w 0 | grep kCGSSessionSecureInputPID`.
* Hard limit — timeouts: the tap is disabled and the callback receives `kCGEventTapDisabledByTimeout`/`…ByUserInput`; you must call `CGEventTapEnable` again (EV-13). The current app never does (§3 R2).
* Hard limit — no preedit, per-app hacks (§3 R4/R5).
* Hard limit — forward: macOS 27.3 beta splits "Device Control and Data Access" into **System & App Protection Override** and **Accessibility**, offers per-app scoping/ask-each-time, and adds a menu-bar transparency indicator; Apple says to "adjust how you onboard users and make sure apps can gracefully handle having access to only a limited set of folders or apps" (EV-17). A developer thread on 27.3 beta 2 reports that a `default` (read/write) `CGEventTap` at `kCGSessionEventTap` "fails silently, again with no OS dialog or prompt" even with the prompt API and the Settings deep link; the 27.3 release notes themselves distinguish "apps that use the Accessibility API or apps that install listening event taps" from apps that post input events (EV-15, EV-17). That is a beta observation, **not** verified on 26.6 — but it is the strongest signal in this document.

**B. InputMethodKit (proper IME).**
APIs: `IMKServer`, `IMKInputController` (`handleEvent:client:`, `insertText:replacementRange:`, `setMarkedText:…`), installed under `~/Library/Input Methods/` or `/Library/Input Methods/`, registered with `TISRegisterInputSource` (header explicitly documents those two directories, EV-13). Present and **not deprecated** in SDK 27 (no `API_DEPRECATED` in `IMKInputController.h`, `IMKServer.h`).

* Gives real marked text, so no Backspace hacks, and works in sandboxed/Electron/Chromium clients.
* User must switch to the "VieKeys" input source; cannot be always-on; no global hotkey/macro interception outside text clients.
* No Accessibility grant is required **INFERENCE**; secure input still suppresses it by design.
* One place where a tiny Objective-C shim may be justified (or `objc2`'s `declare_class!` subclassing `IMKInputController`).

**Verdict:** ship both behind one trait. Default: **IMK** for typing; **tap** as an opt-in "Global mode" for users who want type-anywhere + macros, gated on Accessibility and with a health indicator.

This is a UX change worth naming: IMK asks the user to select "VieKeys" once (exactly like the built-in Vietnamese input source), whereas today OpenKey types without switching. In exchange it removes the Accessibility dependency for the main path, gives real marked text, and survives the 27.3 permission split. Tap mode preserves the old habit for users who explicitly grant it. If both are active, the daemon must check `TISCopyCurrentKeyboardInputSource` and disable the tap while the VieKeys input source is selected, otherwise every keystroke is processed twice.

### 5.2 Windows

**A. Low-level keyboard hook (what OpenKey win32 ships).**
`SetWindowsHookExW(WH_KEYBOARD_LL, proc, hInstance, 0)` + message loop; swallow by returning 1, otherwise `CallNextHookEx`; inject with `SendInput`:

> "If `dwFlags` specifies `KEYEVENTF_UNICODE`, `wScan` specifies a Unicode character which is to be sent to the foreground application." … "the system synthesizes a `VK_PACKET` keystroke" (Microsoft, EV-19)

Hard limits:
* Hook timeout: "If the hook procedure times out, the system passes the message to the next hook. However, on Windows 7 and later, the hook is silently removed without being called. **There is no way for the application to know whether the hook is removed.**" Timeout comes from `HKCU\Control Panel\Desktop\LowLevelHooksTimeout`, max 1000 ms (EV-19). → Need a watchdog (e.g. re-install the hook on a timer/foreground change) and a latency budget in the callback.
* Injection across integrity: "Applications are permitted to inject input only into applications that are at an equal or lesser integrity level", and "neither `GetLastError` nor the return value will indicate the failure was caused by UIPI blocking" (EV-19). → Typing into elevated apps will silently not be corrected. Interception across integrity levels is not documented as blocked for LL hooks **INFERENCE**, so the likely symptom is "raw keys land, Vietnamese never appears".
* Secure desktop (UAC prompt, lock screen, Ctrl+Alt+Del) is a different desktop; no user-session hook sees it.
* Raw Input is Microsoft's suggested alternative for monitoring, but it **cannot suppress** events, so it cannot be the IME transport. Microsoft's note applies to monitoring-only tools (EV-19).

**B. Text Services Framework (proper IME).**
`ITfTextInputProcessorEx` in an in-process COM DLL, registered as a text service. Microsoft's current IME requirements: "Use the Text Services Framework (TSF) to implement IMEs. Previously, you had the option of using the Input Method Manager (IMM32) … **Now the system blocks IMEs that are implemented by using IMM32**" (EV-19).

* Real preedit, works in TSF-aware apps (Win32, UWP/WinUI, Office, Chromium), loaded into each client process → must be extremely robust (a panic kills the host app); C++/COM ABI means a Rust `cdylib` with `#[no_mangle]` COM exports, or a thin C++ shim over the Rust core.
* Installation/registration typically needs admin (HKLM CLSID + profile) **INFERENCE**; that conflicts with OpenKey's "download and run" distribution.
* Verdict: **LL hook + SendInput is the default** (parity with today's Windows app, no admin, works everywhere a normal app runs); TSF is a later opt-in mode for apps/enterprise. Invest in the watchdog and in an in-app "elevated target" hint.

### 5.3 Linux

There is no single story. Matrix of what actually works (EV-20):

| Environment | Intercept keys | Commit/preedit text | Permission | Notes |
|---|---|---|---|---|
| X11 session | XRecord (`x11rb` `record`) | XTEST (`xtest::fake_input`) | none | Works in every X11 client; no native-Wayland clients exist in an X11 session |
| GNOME (Wayland) | **No** global hook | **IBus engine** only | none | "GNOME-Shell can connect ibus-daemon with D-Bus methods without using the Wayland input-method protocols" (IBus wiki). Mutter does **not** implement `input_method_v2` for third-party IMEs (Canonical research, 2026-07). |
| KDE Plasma (Wayland) | No global hook | IBus via `input-method-v1` | none | "Plasma Wayland supports the Wayland input-method protocol version 1 and IBus has supported it since 1.5.29" (IBus wiki). KWin does not implement v2 (WindInput issue, Oct 2026). |
| wlroots-family + smithay compositors: sway, Hyprland, labwc, COSMIC | No global hook | `zwp_input_method_v2` (`input-method-unstable-v2`) | compositor launches/configures the IME | The only v2 family; requires the compositor to start the input method. COSMIC is not wlroots but ships a v2 frontend (Canonical research, EV-20) |
| Any Wayland, apps on XWayland | XRecord sees XWayland clients only | XTEST into XWayland | none | Not a solution for native Wayland apps |
| Any Wayland | `zwp_virtual_keyboard_v1` = injection only | yes (synthetic keys) | compositor policy | wlroots/COSMIC; GNOME does not expose it; layout hazards |
| Any Wayland | `evdev`/`uinput` | synthetic keys | root / `input` group / udev rule; `EVIOCGRAB` to suppress | Not shippable: needs privileges, breaks the compositor's input, no focus/app identity |

Fcitx5: an addon is a C++ shared library (`fcitx::InputMethodEngine`); there is no external D-Bus engine protocol, so supporting it means a C++ `cdylib` shim (or skip Fcitx5 initially). The Fcitx wiki itself says "the support of input method is not really ideal" on Wayland and that some X11 features are not supported.

Feature consequences on Wayland:
* **App-aware smart switching**: available only through the IBus engine's focus callback (the engine is told the client object path/name, `FocusInId(object_path, client)`; EV-20). There is no global "frontmost app" API.
* **Macros / type-anywhere**: only inside the engine's clients (IBus/v2), not system-wide.
* **Clipboard convert**: fine everywhere (`arboard`), since it does not need focus.
* **Global hotkeys**: `org.freedesktop.portal.GlobalShortcuts` with a user-consent dialog; direct key grabs are impossible on Wayland (EV-20).

**Verdict:** **IBus engine first** (the only path that works on GNOME and KDE), `input-method-v2` for wlroots/COSMIC, **X11 XRecord+XTEST** for X11 sessions. Do not build an evdev/uinput backend. Scope the Linux promise accordingly: "works with your desktop's IME framework", not "types anywhere".

### 5.4 One-screen capability matrix

| OS | Transport | Intercept? | Commit text? | Preedit? | Permission | Fails in |
|---|---|---|---|---|---|---|
| macOS | CGEventTap | yes | yes (synthetic keys) | no | Accessibility | secure input; tap timeout; macOS 27.3 beta default taps |
| macOS | IMK | only when selected | yes | yes | none | secure input; input source not selected |
| Windows | WH_KEYBOARD_LL | yes | SendInput Unicode | no | none | elevated targets (injection), hook timeout, secure desktop |
| Windows | TSF | yes (selected) | yes | yes | registration (admin **INFERENCE**) | non-TSF apps; some classic console hosts |
| Linux X11 | XRecord/XTEST | yes | synthetic keys | no | none | Wayland-native clients |
| Linux Wayland | IBus engine | yes (selected) | yes | yes | none | apps outside IBus; GNOME only via IBus |
| Linux Wayland | input-method-v2 | yes (selected) | yes | yes | compositor | GNOME, KWin (v1 only) |
| Linux Wayland | virtual-keyboard | no | synthetic keys | no | compositor | GNOME; no suppression |

---

## 6. Recommended architecture

### 6.1 Workspace layout

```
viekey/
├── Cargo.toml                    # [workspace], resolver = "2"
├── crates/
│   ├── viekey-engine/            # pure Rust; no OS types; Key/Modifiers in, Edit out
│   ├── viekey-config/            # serde schema, versioning, migrations, legacy import
│   ├── viekey-ipc/               # versioned length-prefixed messages (postcard) over UDS/named pipe
│   ├── viekey-platform/          # traits only: InputSource, TextSink, AppIdentity, Hotkey, Autostart, Permission
│   ├── viekey-macos/             # objc2: CGEventTap + IMK + TCC + SMAppService + NSWorkspace
│   ├── viekey-windows/           # windows-rs: WH_KEYBOARD_LL, SendInput, registry, (later TSF cdylib)
│   ├── viekey-linux/             # x11rb (record/xtest), zbus (IBus), wayland-client (input-method-v2)
│   ├── viekey-daemon/            # headless product: transport + engine + config + IPC server
│   ├── viekey-cli/               # viekeyctl status|mode|convert|config
│   └── viekey-ui/                # settings/about/convert window (shell below)
├── ui/                           # front-end assets for the UI shell
└── xtask/                        # bundle, sign, notarize, staple, package
```

Rules that matter more than the exact names:

* `viekey-engine` must not depend on `objc2`, `windows`, `x11rb`, or `tokio`; it is testable on any host and fuzzable offline.
* The platform crates are the only place that knows keycodes. Today the engine embeds macOS virtual keycodes (`engine/platforms/mac.h: KEY_A 0`, `KEY_ESC 53`, …) and `#ifdef`s a per-OS header (`DataType.h:83-88`). In Rust: `enum Key { A, B, …, Backspace, Space, Modifier(Mod), Unknown(u32) }`, mapped by the transport.
* The engine returns **edits**, not keystrokes: `Commit(String)`, `Backspace(n)`, `Replace { back: n, text: String }`, `Consume`, `Pass`, `Beep`. The transport decides whether that becomes `CGEventTapPostEvent`, `SendInput`, `insertText:`, `CommitText` on IBus, or nothing. This is the seam that makes the macOS "fake IME" vs. IMK decision, and the Windows hook vs. TSF decision, local to one crate.
* App identity for smart switching is a normalized `AppId` (`bundle id` / `exe name` / `app_id|WM_CLASS|IBus client name`), stored as an opaque string. The legacy blob format is easy to import: `u16 LE count`, then `[u8 len][utf8 bundle id][u8 value]` (`SmartSwitchKey.cpp`).

### 6.2 Process model

* **Daemon** owns the transport, the engine, and the config. It is the only process that needs input permissions.
* **UI is optional and out-of-band.** The hot path must never cross IPC: a keystroke goes hook → engine → transport inside the daemon. UI talks to the daemon only for status/config/convert.
* One daemon per user session. Sockets: `~/Library/Application Support/viekey/daemon.sock` (macOS), `\\.\pipe\viekey-<sid-hash>` with `PIPE_REJECT_REMOTE_CLIENTS` (Windows), `$XDG_RUNTIME_DIR/viekey/daemon.sock` (Linux, `0700` dir). Verify peer credentials (`getpeereid`/`LOCAL_PEERCRED`, pipe client SID) — the config API can change what every keystroke does.
* Lifecycle: macOS `+[SMAppService mainAppService]` or `+[SMAppService agentServiceWithPlistName:]` with a plist in `Contents/Library/LaunchAgents`; Windows `HKCU\…\Run` + named-mutex single instance; Linux systemd user unit/XDG autostart, and for IBus let `ibus-daemon` start the engine from the component XML.
* IPC messages: `GetStatus`, `Subscribe`, `SetConfig(patch)`, `ConvertClipboard`, `Reload`, `Diagnostics`. Version the protocol; the UI and daemon ship together but must not crash on a mismatch.

### 6.3 Settings and migration

* One schema (TOML or JSON) with `schema_version`; atomic writes; daemon is the single writer; UI edits via IPC.
* Import the legacy `com.tuyenmai.openkey` defaults on first run (unsandboxed apps may read another domain with `CFPreferencesCopyAppValue`). Exact keys in the source: `InputMethod`, `InputType`, `CodeTable`, `FreeMark`, `Spelling`, `SwitchKeyStatus`, `QuickTelex`, `ModernOrthography`, `RestoreIfInvalidWord`, `FixRecommendBrowser`, `UseMacro`, `UseMacroInEnglishMode`, `SendKeyStepByStep`, `UseSmartSwitchKey`, `UpperCaseFirstChar`, `vTempOffSpelling`, `vAllowConsonantZFWJ`, `vQuickStartConsonant`, `vQuickEndConsonant`, `vRememberCode`, `vOtherLanguage`, `vTempOffOpenKey`, `vShowIconOnDock`, `vFixChromiumBrowser`, `vPerformLayoutCompat`, `vAutoCapsMacro`, `GrayIcon`, `RunOnStartup`, `DontCheckUpdate`, `ShowUIOnStartup`, `convertToolHotKey`, `convertToolFromCode`, `convertToolToCode`, `convertToolToAllCaps`, `convertToolToAllNonCaps`, `convertToolToCapsFirstLetter`, `convertToolToCapsEachWord`, `macroData`, plus the binary `smartSwitchKey`. Do not migrate `NSWindow Frame …` / `NSInitialToolTipDelay`.
* Fix the two reset bugs while importing (R8): `SwitchKeyStatus` must be `0x7A000206`-style key data, not the code table; `SendKeyStepByStep` must be its own value.
* Beware `FixChromiumBrowser`/`PerformLayoutCompat` semantics: they exist *because* of the synthetic-key transport. In a proper-IME mode they should be ignored, not ported.

### 6.4 UI shell

| Option | Pros | Cons | Verdict |
|---|---|---|---|
| **Tauri v2** (2.13) | one UI for 3 OSes; web design/iteration matches an in-flux visual direction; plugins for updater, autostart, single-instance, tray; system webview (no bundled Chromium); Rust backend | WebKitGTK on Linux (packaging, rendering variance); non-native feel; larger attack surface than native controls | **Recommended** |
| Native per OS (AppKit / WinUI / GTK) | best platform feel and accessibility; smallest surface | three UIs, three skill sets, slowest iteration | Not now |
| Slint (1.19) | Rust-native declarative, compiled, no webview, small binary | custom widgets, smaller ecosystem, no web designers | Runner-up if a webview is a hard no |
| iced (0.14) | pure Rust, GPU, Elm architecture | widget/text-input maturity; non-native look | No |
| egui/eframe (0.38) | fastest prototyping, immediate mode | dev-tool look; not a product shell | Prototypes only |

**Recommendation:** Tauri v2 for the settings/about/convert window, with a **native menu-bar item** (NSStatusItem / tray / StatusNotifierItem) and the daemon separate. The shell only renders and edits config; the typing path never enters the webview. This keeps the visual-direction decision free (HTML/CSS restyle) and keeps a Slint swap cheap because the IPC contract is the boundary.

Packaging: `tauri-bundler` or `xtask` produces `.app` + signed/notarized DMG on macOS, MSI/portable zip with Authenticode on Windows, `.deb`/`.rpm`/Flatpak on Linux. Notarization and signature verification belong in CI, gated, not in a release checklist.

---

## 7. Risk table (ordered by likelihood to derail)

| # | Risk | Why it derails | Likelihood | Mitigation that removes it |
|---|---|---|---|---|
| 1 | **macOS permission model changes** (27.3 beta split; default taps failing silently) | The product's core macOS UX is an active event tap; if it silently stops, users see a dead IME and there is no in-app way to explain it | High (in beta now) | IMK as a first-class transport; tap behind a runtime permission probe with a visible health state; apply for the assistive-technology entitlement Apple mentions; test every macOS beta |
| 2 | **Wayland has no global interception** and DE fragmentation | Promising "types anywhere on Linux" is undeliverable; GNOME only accepts IBus | Certain | Ship IBus engine first; input-method-v2 for wlroots/COSMIC; X11 fallback; publish a support matrix; no evdev |
| 3 | **Secure input** silently disables typing (Chrome is broken as of Dec 2026) | Users conclude the app is broken; no error is shown | Certain | Detect + surface state; never try to bypass; IMK/TSF/IBus users are also affected but see the OS input-source state |
| 4 | **Distribution identity** (notarization, bundle ID, Team ID, ad-hoc DR) | An unnotarized build is blocked; re-signing with a different ID/certificate silently loses the Accessibility grant because TCC keys on the designated requirement | High on first releases | Freeze bundle ID + Team ID before beta; hardened runtime; notarize + staple in CI; keep the same signing identity forever |
| 5 | **Windows hook/injection limits** (UIPI, silent hook removal, elevated apps) | Correcting text in elevated or secure-desktop contexts is impossible; users blame the IME | High | Watchdog re-install, latency budget, "elevated target" indicator; TSF mode for full fidelity; document limits |
| 6 | **Update channel** is unsafe/stale (unverified DMG, no source, feed behind builds) | Either no one updates, or you ship an RCE primitive | Certain today | Sparkle 2/Tauri updater with EdDSA signatures; appcast in the fork's repo; verify the payload; delete the old helper |
| 7 | **Engine port divergence** (tone placement, restore behaviour, code tables) | Core output is wrong; trust is lost faster than features win it | Medium-high | Golden corpus + differential test: replay a large key-event corpus through old C++ and new Rust, compare edits byte-for-byte per code table |
| 8 | **Per-app compatibility** of synthetic text (no preedit, autocomplete, undo) | Constant bug reports across Chromium/Spotlight/Electron/Office | Certain for the hook transport | Use proper IME transports where possible; replace bundle-ID lists with capability probes + user-visible fallback; per-app smoke tests in CI |
| 9 | **Daemon lifecycle / IPC** (orphans, fast user switching, socket collisions, UI deadlock) | Multiple IMEs fight or typing stops after login | Medium | Per-session sockets + peer credential checks; launchd/systemd supervision; single-instance lock; UI timeouts |
| 10 | **Linux packaging/sandbox** (Flatpak portals, IBus component path, distro differences) | The engine cannot be discovered or cannot talk to the compositor | Medium | Flatpak with IBus/portal permissions; ship component XML; test GNOME and KDE; deb/rpm |
| 11 | **Webview variance on Linux** (WebKitGTK) | UI looks/behaves differently or is missing | Medium-low | Pin WebKitGTK 4.1; test distros; Slint fallback behind the IPC boundary |

Reordering note: if the team decides "macOS tap only, forever", risk #1 moves from "contained by an alternative" to "project-ending", and #3 becomes daily.

---

## 8. Migration sequence (what to build, in what order)

**Phase 0 — freeze and skeleton (1–2 weeks).** Choose final bundle ID and Team ID. Create the workspace, the `Key`/`Edit` engine API, and the golden-corpus harness against the current C++ engine. Prove one macOS transport (IMK preferred) end-to-end in a scratch app. Set up CI that signs, notarizes, staples, and validates a DMG.

**Phase 1 — macOS v1.** IMK transport (marked text) + optional tap mode with secure-input and timeout handling; `SMAppService` login item; config schema + legacy import; Tauri settings window; Sparkle/Tauri updater. Exit criteria: signed+notarized DMG, typing works in Notes/Safari/Chrome/VS Code with no Accessibility grant, tap mode works in the same apps with a grant, state visible when secure input is on.

**Phase 2 — Windows v1.** LL hook + `SendInput` with watchdog, per-user install, settings import from the win32 app, `HKCU` autostart, Authenticode signing. Exit criteria: parity with the existing win32 app in normal apps; elevated-target limitation documented in the UI.

**Phase 3 — Linux v1.** IBus engine (GNOME + KDE) with focus/app identity and content-type handling; `input-method-v2` for wlroots/COSMIC; X11 XRecord/XTEST fallback; Flatpak + deb/rpm. Exit criteria: typing in GNOME Text Editor, Firefox, VS Code (X11 and Wayland sessions); no root, no evdev.

**Phase 4 — convergence.** Shared UI polish, `viekeyctl`, diagnostics bundle (`ioreg` secure-input PID, permission state, hook/tap health, engine trace ring buffer), release automation. Keep per-transport capability flags in the UI instead of pretending all OSes are equal.

---

## Appendix A — evidence log

**EV-1 Environment.** `sw_vers` → `ProductVersion 26.6.2`, `BuildVersion 25G83`. `xcodebuild -version` → `Xcode 27.0 / Build 27A266a`. `xcrun --show-sdk-version` → `27.0`.

**EV-2 Build failure.**
```
error: The macOS deployment target 'MACOSX_DEPLOYMENT_TARGET' is set to 10.10,
but the range of supported deployment target versions is 12.0 to 27.0.x.
(in target 'OpenKey' from project 'OpenKey')
** BUILD FAILED **   exit=65
```

**EV-3 Successful build with `MACOSX_DEPLOYMENT_TARGET=12.0`.** exit=0; 18 warning lines = 9 unique × 2 architectures; output at `/tmp/okbuild/build2.log`. Resulting bundle: universal, no `Contents/Library/LoginItems`.

**EV-4 Full warning set (EV-3 log, verbatim).** See §2.2 table. Also: `xcodebuild -showBuildSettings`-equivalent values read from `project.pbxproj`: `MACOSX_DEPLOYMENT_TARGET 10.10` (target), `10.14` (project), `CLANG_CXX_LANGUAGE_STANDARD gnu++14`, `CODE_SIGN_STYLE Automatic`, no `ENABLE_HARDENED_RUNTIME`, no `ENABLE_APP_SANDBOX`, `CODE_SIGN_ENTITLEMENTS` absent, no `ARCHS`/`EXCLUDED_ARCHS`, `OTHER_LDFLAGS ("-lc++\n-lc++")`.

**EV-5 SMAppService-era warning.** With `MACOSX_DEPLOYMENT_TARGET=26.0`: `AppDelegate.m: warning: 'SMLoginItemSetEnabled' is deprecated: first deprecated in macOS 13.0 - Please use SMAppService instead [-Wdeprecated-declarations]`. (It is hidden at lower targets because the deprecation is newer than the deployment target; clang only warns when the API is deprecated at or before the target.)

**EV-6 Broken schemes.** Both commands exit 66: `xcodebuild: error: Scheme OpenKeyHelper is not currently configured for the build action.` / same for `OpenKeyUpdate`.

**EV-7 Project shape.** `xcodebuild -list` → Targets: `OpenKey`; Schemes: `OpenKey`, `OpenKeyHelper`, `OpenKeyUpdate`.

**EV-8 Installed app.**
```
codesign -dv --verbose=4 /Applications/OpenKey.app
  Identifier=com.tuyenmai.openkey
  Format=app bundle with Mach-O universal (x86_64 arm64)
  CodeDirectory … flags=0x0(none)
  Authority=Developer ID Application: Tuyen Mai (7X875U5EVD)
  Timestamp=19 Mar 2022 at 8:57:52 AM
codesign -d --entitlements - … → empty <dict/>
xcrun stapler validate … → "OpenKey.app does not have a ticket stapled to it."
spctl -a -vvv -t exec … → "accepted", "source=Developer ID"
xattr -l … → com.apple.quarantine: 03c1;…;Zen;…
plutil -p …/Info.plist → CFBundleShortVersionString 2.0.5, CFBundleVersion 49, LSMinimumSystemVersion 10.10, LSUIElement true
strings …/LoginItems/OpenKeyUpdate.app/Contents/MacOS/OpenKeyUpdate →
  https://raw.githubusercontent.com/tuyenvm/OpenKey/master/version.json
  https://github.com/tuyenvm/OpenKey/releases/download/%@/OpenKey%@.dmg
  hdiutil attach "%@"
```
`strings` search for `codesign|SecStaticCode|sha|shasum|verify` returns nothing.

**EV-9 Runtime.** `launchctl list` → `901 0 com.tuyenmai.OpenKeyHelper`, `87138 0 application.com.tuyenmai.openkey…`. `launchctl print gui/$UID/com.tuyenmai.OpenKeyHelper` → `state = running`, `submitted by smd`. `ps -p 87138` → `/Applications/OpenKey.app/Contents/MacOS/OpenKey`, started 2026-12-29 09:24:41. `log show --last 12h --predicate 'process == "OpenKey"'` → repeated `(SharedFileList) #SFLAPI LSSharedFileListCopySnapshot` at launch.

**EV-10 Version skew.** Live `version.json` → `latestVersion {versionName 2.0.3, versionCode 47}`; repo `project.pbxproj` → 2.0.4/48; installed Info.plist → 2.0.5/49. Updater code: `OpenKeyManager.m:150-196` compares feed `versionCode` to `CFBundleVersion`.

**EV-11 C++ probe.** `clang++ -std=c++{14,17,20,23,26} -fsyntax-only` on a `std::wstring_convert<std::codecvt_utf8_utf16<wchar_t>>` snippet: rc 0/0/0/0/1; warnings from C++17 onward; C++26 `error: no member named 'wstring_convert' in namespace 'std'`. Source: `Engine.cpp:126-133`, `Engine.h:242-243`, `ConvertTool.cpp:8-9`.

**EV-12 Source observations.**
```
grep -rn 'IsSecureEventInputEnabled|DisabledBy' Sources/OpenKey/macOS → none
OpenKeyManager.m:53  CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, 0, eventMask, OpenKeyCallback, NULL)
OpenKeyManager.m:69-75  CFMachPortCreateRunLoopSource … CGEventTapEnable(eventTap, true)
OpenKey.mm:254-259 CGEventKeyboardSetUnicodeString(_newEventDown, 1, &ch); CGEventTapPostEvent(_proxy, …)
OpenKey.mm:55-60  hardcoded bundle lists (_niceSpaceApp, _unicodeCompoundApp, …)
OpenKey.mm:695-708 TISCopyCurrentKeyboardInputSource; CFRelease(langRef) on a borrowed ref;
                  isource leaks at :704 (non-en early return) and when the language array is empty
AppDelegate.m:124-145 per-uid single-instance check
AppDelegate.m:147-151 terminate on missing Accessibility
AppDelegate.m:294,301 wrong-key default writes
```
`plutil -p Sources/OpenKey/macOS/ModernKey/Info.plist` → `LSUIElement true`, `NSMainStoryboardFile Main`, `NSAppleEventsUsageDescription "Used for keyboard"`, no Input Monitoring usage key.

**EV-13 SDK headers (MacOSX27.0.sdk).**
```
CGEventTypes.h:128-131  "Out of band event types … kCGEventTapDisabledByTimeout = 0xFFFFFFFE, kCGEventTapDisabledByUserInput = 0xFFFFFFFF"
CGEvent.h:320-328      "Taps are normally enabled when created. If a tap becomes unresponsive … an event tap may be re-enabled by calling this function."
SMLoginItem.h:13-36    "This API has been deprecated. Please use SMAppService to enable SMLoginItems" / __OSX_DEPRECATED(10.6, 13.0, …)
SMAppService.h:31-35   SMAppServiceStatus{NotRegistered, Enabled, RequiresApproval, NotFound}
SMAppService.h:47      "For SMAppServices initialized as LoginItems, the register and unregister APIs provide a replacement for SMLoginItemSetEnabled."
SMAppService.h         "Apps that use SMAppService APIs must be code signed."
TextInputSources.h     TISRegisterInputSource: "/Library/Input Methods/" or "~/Library/Input Methods/"
IMKInputController.h   present, no API_DEPRECATED
CGEvent.h:367          /* DEPRECATED; use CGEventPostToPid instead. */ — prose comment only,
                       CGEventPostToPSN is still API_AVAILABLE(10.4); CGEvent.h has no API_DEPRECATED
```

**EV-14 TN2150** (Using Secure Event Input Fairly): "This function protects keyboard entry so that keyboard events cannot be intercepted by a keyboard intercept process." … "The original implementation of EnableSecureEventInput was such that when a process enabled secure input entry and had keyboard focus, keyboard events were not passed to intercept processes."

**EV-15 Apple DTS / beta reports.** DTS, 2026: "Historically, Input Monitor gated access to `CGEventTap`, but you could also gain access to it via Accessibility. If you only need `CGEventTap` and don't need other Accessibility APIs, that's the direction I'd go." Developer thread (Nov 2026, macOS 27.3 beta 2/RC): "any version of the 'default' tap (which implies read/write access) fails silently, again with no OS dialog or prompt". The same post lists the Accessibility prompt API, `CGRequestListenEventAccess`, and the Settings deep link as non-functional in that beta; a listen-only tap is not in its failing list, but the thread does not establish that it works. Not reproduced on 26.6.

**EV-16 macOS 26 release notes.** "AGL is no longer available in the macOS SDK. … Carbon no longer exists in the SDK." … "For apps linked on or after iOS 26 and macOS 26, the default minimum TLS version of URLSession and Network frameworks has changed from 1.0 to 1.2."

**EV-17 macOS 27.3 release notes + Apple news (2026-11-16).** Device Control and Data Access splits into (1) System & App Protection Override and (2) Accessibility; per-app scoping, ask-each-time option, transparency indicator; "You should be prepared to adjust how you onboard users and make sure apps can gracefully handle having access to only a limited set of folders or apps"; entitlements for assistive technologies; "does not affect apps that use the Accessibility API or apps that install listening event taps."

**EV-18 Chromium #594466360** (Dec 8, 2026), "macOS: Chrome keeps Secure Input on after app switch from password field, disabling all IMEs": "Secure Event Input stays enabled and is held by Chrome's process. You can check this with `ioreg -l -w 0 | grep kCGSSessionSecureInputPID` … macOS switches the input source to ABC. Every third-party input method is greyed out in the input menu and cannot be selected."

**EV-19 Microsoft Learn.**
* IME requirements: "Use the Text Services Framework (TSF) to implement IMEs. Previously, you had the option of using the Input Method Manager (IMM32) … Now the system blocks IMEs that are implemented by using Input Method Manager (IMM32)."
* LowLevelKeyboardProc: "If the hook procedure times out, the system passes the message to the next hook. However, on Windows 7 and later, the hook is silently removed without being called. There is no way for the application to know whether the hook is removed." (`LowLevelHooksTimeout`, max 1000 ms.)
* SendInput: "This function fails when it is blocked by UIPI. Note that neither GetLastError nor the return value will indicate the failure was caused by UIPI blocking." / "Applications are permitted to inject input only into applications that are at an equal or lesser integrity level."
* KEYBDINPUT: "If dwFlags specifies KEYEVENTF_UNICODE, wScan specifies a Unicode character which is to be sent to the foreground application."
* UIPI: "prevents lower-privilege applications from sending window messages or installing hooks in higher-privilege processes."

**EV-20 Linux.**
* IBus wiki: "GNOME-Shell can connect ibus-daemon with D-Bus methods without using the Wayland input-method protocols." / "Plasma Wayland supports the Wayland input-method protocol version 1 and IBus has supported it since 1.5.29."
* Canonical, `specs/003-desktop-injection/research.md` (2026-07-19): "mutter/GNOME does not implement `input_method_v2` for third-party input methods — on GNOME the only practical text-injection path is IBus … wlroots compositors (sway, etc.) do implement v2."
* WindInput #192 (Oct 2026): KWin implements `input-method-v1` only.
* Fcitx wiki: "the support of input method is not really ideal" on Wayland; addons are shared libraries (`fcitx::InputMethodEngine`), no D-Bus engine protocol.
* `IBus.Engine` exposes `FocusInId(object_path, client)` — the only portable app identity on Wayland.
* Wayland protocols: `input-method-unstable-v1/v2`, `text-input-unstable-v3`, `virtual-keyboard-unstable-v1` (injection only).

**EV-21 Git history.**
```
1ae3d55 2023-01-17 "Add 'Simple Telex 2'"      project.pbxproj: 4 targets → 1 (−295 lines)
28329bb 2023-04-02 "reverse dev team name …"   10.13 → 10.10
tag 2.0.5  2022-03-08  project had 4 targets; OpenKeyUpdate sources already absent
HEAD 2026-06-15  MARKETING_VERSION 2.0.4 / build 48
```

---

## Appendix B — sources

* Quartz Event Services — https://developer.apple.com/documentation/coregraphics/quartz-event-services
* `CGEvent.tapCreate` — https://developer.apple.com/documentation/coregraphics/cgevent/tapcreate(tap:place:options:eventsOfInterest:callback:userInfo:)
* Apple DTS on tap permission — https://developer.apple.com/forums/thread/857997
* TN2150 Using Secure Event Input Fairly — https://developer.apple.com/library/archive/technotes/tn2150/
* Chromium secure-input/IME bug — https://issues.chromium.org/issues/594466360
* Notarizing macOS software — https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution
* Hardened Runtime — https://developer.apple.com/documentation/security/hardened-runtime
* `SMAppService` — https://developer.apple.com/documentation/servicemanagement/smappservice
* Input Method Kit — https://developer.apple.com/documentation/inputmethodkit
* `TISRegisterInputSource`, `SMLoginItemSetEnabled` — quoted from the SDK 27 headers (`TextInputSources.h`, `SMLoginItem.h`); Apple's doc-site URLs for these legacy C functions are not stable, so the header text in EV-13 is the reference.
* TN3127 Inside Code Signing: Requirements — https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements
* Gatekeeper — https://support.apple.com/guide/platform-support/review-gatekeeper-security-technology-runtime-supbb8762b42/web
* macOS 26 release notes — https://developer.apple.com/documentation/macos-release-notes/macos-26-release-notes
* macOS 27.3 release notes — https://developer.apple.com/documentation/macos-release-notes/macos-27_3-release-notes
* Apple news, Device Control / Accessibility split — https://developer.apple.com/news/?id=oqng0zjk
* IME requirements (TSF) — https://learn.microsoft.com/en-us/windows/apps/develop/input/input-method-editor-requirements
* Text Services Framework — https://learn.microsoft.com/en-us/windows/win32/tsf/text-services-framework
* `SetWindowsHookExW` — https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowshookexw
* LowLevelKeyboardProc — https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc
* `SendInput` — https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput
* KEYBDINPUT — https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-keybdinput
* UIPI / integrity — https://learn.microsoft.com/en-us/previous-versions/dotnet/articles/bb625963(v=msdn.10)
* Raw Input — https://learn.microsoft.com/en-us/windows/win32/inputdev/raw-input
* IBus on Wayland — https://github.com/ibus/ibus/wiki/WaylandDesktop
* IBus engine interface — https://github.com/ibus/ibus/blob/main/src/ibusengine.c
* Fcitx 5 on Wayland — https://fcitx-im.org/wiki/Using_Fcitx_5_on_Wayland
* Fcitx addon types — https://fcitx-im.org/wiki/Addon_Type
* Wayland input-method v2 — https://wayland.app/protocols/input-method-unstable-v2
* Wayland text-input v3 — https://wayland.app/protocols/text-input-unstable-v3
* Virtual keyboard protocol — https://wayland.app/protocols/virtual-keyboard-unstable-v1
* GlobalShortcuts portal — https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html
