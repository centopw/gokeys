# 01 — Liveness: why OpenKey 2.0.5 is running but stops converting

Scope: Forensics on the *installed* app `/Applications/OpenKey.app` (v2.0.5, build 49, universal
x86_64+arm64, signed 2022-03-19 by `Developer ID Application: Tuyen Mai (7X875U5EVD)`) running as
pid 87138 on macOS 26.6.2 (25G83), arm64. All probes were read-only; nothing was restarted, quit,
re-installed or reconfigured. Source evidence is from this repo; where the shipped binary differs
from repo HEAD that is called out explicitly.

---

## 1. Summary

**The process has no CoreGraphics event tap at all.** `+[OpenKeyManager initEventTap]` was called
once at launch (09:24:41), `CGEventTapCreate` returned `NULL`, the failure is reported only by
`fprintf(stderr, …)` (OpenKeyManager.m:60-64). Nothing then schedules another attempt: `_isInited`
stays `NO` (it is only set on success, :66), so the sole other places that call `initEventTap` are
sleep/wake (:537-539) and the control-panel `viewWillAppear` (ViewController.m:118-127), neither of
which fires while the app sits idle with no window. The app therefore keeps its status item, keeps a
healthy idle AppKit run loop, produces no crash report — and never sees a keystroke again.

Behind the `NULL` path there is a second, purely structural hole: after a *successful* creation,
`if (_isInited) return true;` (OpenKeyManager.m:38-39) short-circuits every later re-arm call, so a
tap that macOS disables (timeout, lock, session switch) can never be re-enabled by the app itself.

That single fact is proven structurally, not guessed (§2.1). Behind it sits the design hole that
makes *any* tap failure permanent: nothing in the codebase handles `kCGEventTapDisabledByTimeout` /
`kCGEventTapDisabledByUserInput`, nothing calls `CGEventTapEnable` again after creation, and the tap
lives on the AppKit main run loop next to blocking Cocoa/LaunchServices/TextInputSources wakes. So
there are two independent ways to end up in exactly the observed state, and the app cannot tell
them apart or report either.

---

## 2. Evidence

Collection date 2026-12-29, all outputs also saved under
`$SB_SWARM_DIR/shots/` (`sample-87138.txt`, `openkey.log`, `tccd.log`, `ws-*.log`).

| # | Probe | Result |
|---|-------|--------|
| E1 | `ps -o pid,stat,%cpu,lstart,etime -p 87138`, `lsappinfo info -all` | pid 87138 runs since **09:24:41**, state `S`, CPU `0.0`, parent `launchd`; `LSApplicationHasSignalledItIsReady=true` (AppKit considers the launch finished) |
| E2 | `ps -M -p 87138` | **3 threads**: main, `com.apple.NSEventThread`, one idle `start_wqthread` |
| E3 | `sample 87138 2` | main thread 1767/1767 samples: `NSApplicationMain → -[NSApplication run] → nextEventMatchingMask: → _DPSNextEvent → … → __CFRunLoopRun → mach_msg`. No dispatch block on the stack, no `CFRunLoopRun` frame |
| E4 | `~/Library/Logs/DiagnosticReports`, `/Library/Logs/DiagnosticReports` | **no** OpenKey crash/hang report |
| E5 | `codesign -dvvv` / `spctl -a -vv` | `Authority=Developer ID Application: Tuyen Mai (7X875U5EVD)`, `TeamIdentifier=7X875U5EVD`, `spctl: accepted, source=Developer ID` |
| E6 | `strings -a` + `otool -tv` on the binary | build stamp `Mar 19 2022`; contains `failed to create event tap`; **no** `Spotlight`, no `isSpotlightVisible`, no `isLike` |
| E7 | `otool -tv -arch arm64` | `bl _CGEventTapCreate` @0x10000d528, `bl _CGEventTapEnable` @0x10000d57c, `bl _CFRunLoopRun` @0x10000d580 — the shipped build still contains the 2022 `CFRunLoopRun()` (removed in repo commit `a582ac4`, 2026-06-02) |
| E8 | `sqlite3 /Library/Application Support/com.apple.TCC/TCC.db` | `kTCCServiceAccessibility\|com.tuyenmai.openkey\|2\|2026-05-12`; stored csreq pins `com.tuyenmai.openkey` + Developer ID CA + `subject.OU=7X875U5EVD`, i.e. it **matches this binary** |
| E9 | same DB, other services | OpenKey has **no** `kTCCServiceListenEvent` (Input Monitoring) and no `kTCCServicePostEvent` row. Apps on this machine that do monitor/inject keys all have one: `ghosttype`, `obsproject`, `org.openlogi`, `tv.parsec` (ListenEvent=2), `com.lamquangminh.evkey`, `dev.herdr.core`, `net.sonuscape.mouseless` (PostEvent=2) |
| E10 | `log show … process=="tccd" … "openkey"` | at 09:24:41.844 `TCCAccessRequest for kTCCServiceAccessibility` by pid 87138 (the app's own launch gate, which passed — the app would otherwise have terminated, AppDelegate.m:149-153); at 09:24:41.980 **WindowServer** asked tccd to check access for accessor `com.tuyenmai.openkey` — that is the event-tap creation gate. Outcome is not logged |
| E11 | `log show --last 6h --predicate 'process=="OpenKey"'` | only `com.apple.FrontBoard:SceneClient … [com.apple.controlcenter:…] Sending action(s) in update: NSSceneFenceAction` lines until 13:51 (the status-item scene is hosted by ControlCenter on macOS 26). No tap, AX or error lines |
| E12 | `defaults read com.tuyenmai.openkey` | `InputMethod=1`, `CodeTable=0`, **`SendKeyStepByStep=1`**, `FixRecommendBrowser=1`, `UseSmartSwitchKey=1`, `GrayIcon=1`, `RunOnStartup=1`; **no** `vOtherLanguage` key → defaults to `1` in source |
| E13 | decoded `smartSwitchKey` blob (135 entries) | per-app remembered mode, e.g. `so.stencil.tern → 0` (**English**), `com.apple.TextEdit → 1`, `com.ardia.browser → 1`, `UnknownApp → 1` |
| E14 | `lsappinfo front`, `defaults read com.apple.HIToolbox` | frontmost `com.ardia.browser` (Ardia); current keyboard layout `com.apple.keylayout.ABC` (primary language `en`) |
| E15 | `pmset -g log` | boot 08:33:11, last wake 09:01 → **no sleep/wake after the app launched at 09:24:41** |
| E16 | `CGWindowListCopyWindowInfo` (Swift one-liner, on-screen only) | 39 on-screen windows, **none** owned by OpenKey (no control panel window now) |
| E17 | repo grep over `Sources/OpenKey/macOS` | `kCGEventTapDisabledByTimeout` 0, `kCGEventTapDisabledByUserInput` 0, `CGEventTapIsEnabled` 0, `NSWorkspaceSessionDidBecomeActive` 0, `screenIsLocked` 0, `NSTimer` 0, `watchdog` 0 |

### 2.1 Proof that no tap exists in pid 87138

The shipped 2.0.5 `initEventTap` ends with a blocking `CFRunLoopRun()` (E7; source at the build date:

```objc
// Sources/OpenKey/macOS/ModernKey/OpenKeyManager.m  (2022 code, still what runs on disk)
CGEventTapEnable(eventTap, true);
CFRunLoopRun();          // returns only on CFRunLoopStop
return YES;
```

`initEventTap` is called from a `dispatch_get_main_queue()` block inside
`applicationDidFinishLaunching` (AppDelegate.m:164-174). Therefore:

* tap created → main thread is *inside* `CFRunLoopRun()` forever → the launch block never finishes;
* tap **not** created (`CGEventTapCreate` → `NULL`) → `return NO` (OpenKeyManager.m:60-64), the block
  completes, and the app settles into the normal AppKit loop.

Live stack (E3) is the second case, unambiguously: `-[NSApplication run] → nextEventMatchingMask:`
is the *outer* run loop waiting for the next event, with no `__CFRunLoopDoBlocks` /
`_dispatch_call_block_and_release → CFRunLoopRun` frames. `applicationDidFinishLaunching` completed,
so `initEventTap` returned `NO`, so the process has been tap-less since 09:24:41. This is also why
the app answers `lsappinfo` as fully launched (E1) and why nothing logs: the only trace is `stderr`,
which a launchd-started `LSUIElement` app does not surface anywhere.

Repro of the same check on any machine: `sample $(pgrep -x OpenKey) 1 | sed -n '1,45p'`.

### 2.2 Source evidence for the tap itself

```objc
// Sources/OpenKey/macOS/ModernKey/OpenKeyManager.m
27  static BOOL _isInited = NO;
37  +(BOOL)initEventTap {
38      if (_isInited)
39          return true;                       // ← no re-arm, ever
45      eventMask = ((1 << kCGEventKeyDown) | … | (1 << kCGEventLeftMouseDragged));
53      eventTap = CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, 0, eventMask,
                                    OpenKeyCallback, NULL);
60      if (!eventTap) {
62          fprintf(stderr, "failed to create event tap\n");
63          return NO;                         // ← no UI, no retry scheduled, `_isInited` stays NO
66      _isInited = YES;
72      CFRunLoopAddSource(CFRunLoopGetCurrent(), runLoopSource, kCFRunLoopCommonModes);
75      CGEventTapEnable(eventTap, true);
80  +(BOOL)stopEventTap { … }                  // only place that clears `_isInited`
```

At repo HEAD (post-`a582ac4`) the only differences are that the blocking `CFRunLoopRun()` /
`CFRunLoopStop()` pair is gone and the removal uses `kCFRunLoopCommonModes`. Everything that matters
for liveness — `_isInited` as a one-way latch *on the success path*, a single main-thread run-loop
source, and a `NULL` return that schedules nothing — is unchanged.

Who calls it, and on which thread (all main thread; there is no other thread in the app — repo grep
finds no `pthread_create`, `NSThread` or `dispatch_queue_create`, and live `ps -M` shows 3 threads):

* AppDelegate.m:164-174 — `dispatch_async(dispatch_get_main_queue(), ^{ … initEventTap … })` at
  launch; on failure it opens the control panel (`onControlPanelSelected`) and shows nothing else.
* ViewController.m:118-127 — `viewWillAppear` → `initKey` → same call; the "permission warning" and
  "retry" UI are **commented out** there.
* AppDelegate.m:536-542 — `receiveWakeNote:` → `initEventTap`, `receiveSleepNote:` → `stopEventTap`,
  registered in `registerSupportedNotification` (AppDelegate.m:555-572) for
  `NSWorkspaceDidWakeNotification`, `NSWorkspaceWillSleepNotification`,
  `NSWorkspaceActiveSpaceDidChangeNotification`, `NSWorkspaceDidActivateApplicationNotification`.

---

## 3. Mechanism — what macOS 26 does to a session event tap

1. **Where the tap sits.** `CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, 0, …)`
   (OpenKeyManager.m:53-57) installs an *active* (modifying, `options = 0`, not listen-only) tap in
   WindowServer at the head of the current login session's event stream. Every matching HID event —
   key down/up, flags changed, **and** mouse down/drag, per the mask at OpenKeyManager.m:45-51 — is
   handed to `OpenKeyCallback` *before* the foreground app sees it. The callback's return value is
   the event the system continues with; `NULL` **deletes** the key (OpenKey.mm:742-790).

2. **The callback runs on the tap owner's run loop, under a time budget.** WindowServer calls into
   the client and waits. If the client does not answer in budget, WindowServer declares the tap
   unresponsive: it **disables** it and delivers an out-of-band event to the callback. This machine's
   SDK says it plainly:

   ```
   // MacOSX.sdk/CoreGraphics.framework/Headers/CGEventTypes.h:128-131
   /* Out of band event types. These are delivered to the event tap callback
      to notify it of unusual conditions that disable the event tap. */
   kCGEventTapDisabledByTimeout = 0xFFFFFFFE,
   kCGEventTapDisabledByUserInput = 0xFFFFFFFF
   // CGEvent.h:317-325
   /* Taps are normally enabled when created. If a tap becomes unresponsive or
      a user requests taps be disabled, an appropriate `kCGEventTapDisabled...'
      event is passed to the registered CGEventTapCallBack function. An event
      tap may be re-enabled by calling this function. */
   ```

   The exact budget is not documented in the SDK; the long-standing empirical figure is ~0.25 s per
   callback. **[INFERENCE — exact value unverified, direction is certain.]**

3. **Disabling is silent to everyone but the callback.** No crash, no log line, no state change in
   the app; the process keeps its windows, its status item and an idle main thread. Typed keys now
   flow straight to the frontmost app, untouched: *plain Latin text still appears, Vietnamese
   conversion stops*. If a keystroke had already been swallowed (`return NULL`) before the disable,
   that keystroke is simply lost.

4. **OpenKey ignores step 2 completely.** Repo-wide grep finds **zero** occurrences of
   `kCGEventTapDisabledByTimeout` / `kCGEventTapDisabledByUserInput` (E17). The callback's type filter
   (OpenKey.mm:663-667) treats the out-of-band event as an unknown type and returns it unchanged, so
   the notification is dropped on the floor and the tap stays disabled for the lifetime of the
   process. Even if someone did call `initEventTap` again (wake, control-panel re-appear),
   `if (_isInited) return true;` (OpenKeyManager.m:38-39) returns *before* `CGEventTapEnable`, so
   recovery is structurally impossible: `_isInited` records "we once had a tap", not "the tap is
   alive".

5. **The other way to lose it: `CGEventTapCreate` returns `NULL`.** On failure the code prints to
   `stderr` and returns `NO`; nothing retries it on its own or tells the user, and the control-panel
   window that `AppDelegate` opens on failure (AppDelegate.m:165-167) is indistinguishable from the
   normal window. Since macOS 10.15 the gate is TCC, and on macOS 26 the gate is checked *by WindowServer*
   (E10). OpenKey only ever asks for Accessibility (`MJAccessibilityUtils.m:20-40`,
   `AXIsProcessTrustedWithOptions(NULL)` / `kAXTrustedCheckOptionPrompt`) — there is no Input
   Monitoring (`kTCCServiceListenEvent`) or event-injection (`kTCCServicePostEvent`) request anywhere
   in the tree, and on this machine OpenKey is the only key-handling app without such a row (E9).

6. **Today's instance is case 5.** Accessibility is granted and its csreq matches the binary (E8), the
   launch gate passed (E10), `applicationDidFinishLaunching` completed (E3), and `CFRunLoopRun` is
   present in the binary (E7) but not on the stack — so `CGEventTapCreate` returned `NULL` at
   09:24:41. Why is not directly observable from outside (the tccd answer for the WindowServer check
   at 09:24:41.980 is not logged); see §4.1.

7. **Why the user cannot tell.** The status item is still there and still clickable, but on macOS 26
   it is a ControlCenter-hosted scene (E11), so it reflects nothing about the tap. The icon's
   grey/colour state is driven by `vLanguage` and `GrayIcon` (E12), not by tap health. Nothing on
   screen, in `log show`, or in `~/Library/Logs` records that the app has been deaf since launch.

8. **Sleep/lock/FUS are separate, unfixed holes** (not the cause today — E15 shows no sleep after
   launch): `stopEventTap` runs on `NSWorkspaceWillSleepNotification` only. There is no observer for
   `NSWorkspaceSessionDidBecomeActive/ResignActive` (fast user switching), no screen-lock/unlock
   notification, no `NSWorkspaceScreensDidWakeNotification`, and no periodic liveness check (E17).
   Any path that invalidates the tap without `stopEventTap` — lock, session switch, timeout, TCC
   revocation, GPU/loginwindow restart — leaves the app permanently and silently dead. A failed
   re-create in `receiveWakeNote:` lands in exactly the state observed here.

---

## 4. Ranked failure modes

Confidence is about *this codebase on macOS 26*, not about Apple's intent.

### 4.1 `CGEventTapCreate` returned `NULL` at launch — **observed, confidence high**

This is the live state of pid 87138 (§2.1, E3/E7). Symptom: app alive, icon present, keys pass through
unconverted, no logs, no crash, `_isInited == NO` so even smart-switch language tracking is dead
(OpenKey.mm:207-225 is only reached from the app-switch observer when `isInited`, AppDelegate.m:549-553).

Root cause of the `NULL` itself is **not** Accessibility: the grant exists and its code requirement
matches (E8). Leading candidate, **[INFERENCE]**: on macOS 26 a keyboard-observing tap additionally
requires Input Monitoring, and OpenKey has no `kTCCServiceListenEvent` row and never requests one
(E9). Secondary candidates: transient WindowServer/TCC state at that instant (the login instance
started at 08:33 and was replaced at 09:24; a fresh process retries exactly once at launch plus once
per control-panel appearance, so one bad moment silences the app until the user reopens the panel —
and nothing tells them to), or a policy affecting this 2022-vintage, pre-hardened-runtime-consent
build. Discriminating these needs one relaunch + `log stream` (procedure step 5).

### 4.2 Tap disabled by timeout with no re-enable — **latent, confidence high**

The classic "works for a while, then silent" mode. The callback runs on the AppKit main thread
(OpenKeyManager.m:72) and does blocking work per event (§4.6), so any main-thread stall (menu/nib
load, alert, `NSUserDefaults` write, LaunchServices/IPC hiccup after wake) pushes the callback over
budget. WindowServer disables the tap, delivers `kCGEventTapDisabledByTimeout`, the code ignores it,
and `_isInited` makes sure it can never be re-enabled (OpenKeyManager.m:38-39; the wake handler at
AppDelegate.m:537-539 and the panel's `viewWillAppear` do call `initEventTap`, but it returns `true`
immediately without touching the disabled mach port). Permanent until relaunch — and, per §4.1, a
relaunch may not help. Keys now pass through raw.

### 4.3 No re-arm after sleep / lock / fast-user-switch — **latent, confidence high; not today's cause**

`stopEventTap` on sleep, `initEventTap` on wake (AppDelegate.m:536-542) is the *only* lifecycle. No
lock/unlock handling, no session-active observer, no screens-did-wake, no verification that
`CGEventTapIsEnabled` is true after wake, no retry if the post-wake create fails. E15 shows this was
not exercised in the current instance, but it is the most likely explanation for the user's previous
"it used to work, then one morning it didn't" experiences.

### 4.4 Tap alive, synthetic keystrokes suppressed — **plausible, confidence low–medium (symptom-dependent)**

If the user's report is literal ("no characters at all appear, not even Latin"), then the tap must be
alive and returning `NULL` while its `CGEventTapPostEvent` output is not delivered — e.g. because
event injection is now gated (`kTCCServicePostEvent`, absent for OpenKey, E9) or because another
process holds Secure Input. That state contradicts E3 for pid 87138, so it can only have occurred in
an earlier instance. It matters for the rewrite because it is the only mode in which the user loses
characters instead of merely losing conversion.

### 4.5 Engine-level "looks identical" no-ops — **medium; partly not in the installed build**

Indistinguishable from liveness failures when observed from outside:

* **Per-app smart switch** (installed build has it): `vUseSmartSwitchKey=1` and a remembered
  **English** entry makes the app return every event untouched (OpenKey.mm:672-685). The blob on this
  machine contains such entries, e.g. `so.stencil.tern → 0` (E13). State is keyed by bundle id and
  only refreshed on app activation *while a tap exists* — so a dead tap also freezes the mode.
* **Input-source language gate** (`vOtherLanguage`): **repo HEAD only** (OpenKey.mm:694-714,
  introduced 2023-04-02). It queries `TISCopyCurrentKeyboardInputSource()` per keydown and returns
  early unless the source's primary language is `"en"` — through `-[NSString isLike:]`, a private
  Foundation method used nowhere else in the tree. Not in the installed 2022 binary (E6), so not the
  cause today, but it is a designed trap for anyone whose input source reports `vi`, `en-US`-style or
  no languages array.
* **Spotlight / selection workarounds**: also **repo HEAD only** (`isSpotlightVisible`,
  `_recommendWorkaroundDisabledApp = @["com.apple.Spotlight"]`, OpenKey.mm:58, 178-199). In HEAD, when
  Spotlight is on screen the app switches to selection-replacement (Shift+Left + backspaces) and can
  visibly eat text. Not in the installed binary.

### 4.6 Main-thread blocking inside the callback — **the trigger that makes 4.2 happen, confidence medium–high**

Per event, on the AppKit main thread, the callback can call:

| Call | Where | Cost / risk |
|------|-------|-------------|
| `[[NSWorkspace sharedWorkspace] frontmostApplication]` (`FRONT_APP`, OpenKey.mm:15) | 344, 375, 397, 546, 726, 742, 743, 756 | AppKit/LaunchServices query, several times per keystroke; can stall when LaunchServices is busy (post-wake, app churn) |
| `CGWindowListCopyWindowInfo(…OnScreenOnly…)` via `isSpotlightVisible` (178-188) | through 189-199 at 742, 756 | synchronous WindowServer round-trip + dictionary per on-screen window (39 now, E16), up to twice per processed key — **HEAD only** |
| `TISCopyCurrentKeyboardInputSource()` / `TISGetInputSourceProperty` (694-714) | every keydown | IPC to the input-source server; also two refcount bugs: `CFRelease(langRef)` (706) releases a *borrowed* object, the non-English early return (703-705) leaks `isource`, and `CFArrayGetCount(languages)` (700) is unguarded when the property is `NULL` — **HEAD only** |
| `[appDelegate onImputMethodChanged:]` → `NSUserDefaults` read+write + menu/panel `fillData` (AppDelegate.m:427-442) | `switchLanguage()` OpenKey.mm:533-542, called from the callback at 621 and 641 | cfprefsd IPC (and fsync) plus AppKit redraws **inside the tap callback** |
| `NSEvent` creation from the CGEvent (`ConvertEventToKeyboadLayoutCompatKeyCode`, 590-595) | 610-613 when `vPerformLayoutCompat` | AppKit object creation in the tap path (pref is 0 here) |
| posting: `SendKeyCode` 267-336, `SendEmptyCharacter` 339-354, `SendBackspace` 369-382, `SendShiftAndLeftArrow` 384-410, `SendNewCharString` 423-513, `handleMacro` 544-570 | callback 742-790 | each output character costs 2-4 `CGEventTapPostEvent` window-server round-trips; the code assumes posted events re-enter the callback (source-state check, 602-605), so one keystroke can cost several extra callbacks |

Configuration multiplies this: `SendKeyStepByStep=1` (E12) emits one key-code event pair per output
character instead of one string event; `vFixChromiumBrowser` adds a `SendShiftAndLeftArrow` loop for
Chromium-family apps; the mask includes `kCGEventLeftMouseDragged` (OpenKeyManager.m:50-51), so every
drag motion event also runs the callback (OpenKey.mm:688-690). All of it is unnecessary in a tap whose
job is: translate one key, post one event.

### 4.7 TCC revocation / re-signing / OS update — **possible in general, not here**

`auth_value=2` with a matching csreq (E8) rules this out for the current instance. It remains a real
mode for other machines (TCC reset, app replaced by an unsigned dev build, `tccutil reset
Accessibility`), and it is silent: `AXIsProcessTrusted` is checked **once**, at launch
(AppDelegate.m:149-153). If it is false then, `askPermission` shows a Vietnamese alert and then calls
`[NSApp terminate:0]` (AppDelegate.m:94-112) — for an `LSUIElement` app that is a silent exit, and the
user's next action (launch again while the old instance lingers) is swallowed by the duplicate-instance
check (AppDelegate.m:122-146).

---

## 5. Verification procedure (2 minutes, on the user's machine, read-only)

```bash
# 0) the process and its threads
pgrep -x OpenKey && ps -M -p $(pgrep -x OpenKey) | head
```

1. **Does a tap exist right now?**
   ```bash
   sample $(pgrep -x OpenKey) 1 | sed -n '1,45p'
   ```
   * stack contains `__CFRunLoopDoBlocks … CFRunLoopRun` → the 2022 build *has* a tap trapped in its
     own nested run loop (expected only for the shipped 2.0.5 build; means the problem is not
     creation — go to step 4);
   * stack goes `-[NSApplication run] → nextEventMatchingMask: → … → mach_msg` (what we see today) →
     `initEventTap` returned `NO`, there is **no tap**; keys are being passed through untouched.

2. **Permission gates** — System Settings → Privacy & Security:
   * *Accessibility*: OpenKey listed and switched on? (expected: yes, E8)
   * *Input Monitoring*: is OpenKey listed at all? (expected: **no**, E9 — the app never asks)

3. **Split the symptom** — open TextEdit, type `as` then `aa`:
   * `as`/`aa` appear as raw Latin, no `á`/`ấ` → tap absent or disabled (§4.1-4.3).
   * **nothing** appears → tap alive but injection suppressed (§4.4): check whether another app holds
     Secure Input (try Terminal vs TextEdit) and look at the injection gate in step 5.

4. **Prove the timeout failure mode** (only when a tap exists): type a word while opening a large app
   or a menu-heavy panel; if conversion dies mid-word and does not return until relaunch, that is
   `kCGEventTapDisabledByTimeout` with no re-enable (§4.2).

5. **Watch the gate live** (needs one relaunch — the only step that changes anything):
   ```bash
   log stream --style compact --predicate 'process == "OpenKey" OR (process == "tccd" AND eventMessage CONTAINS[c] "openkey") OR (process == "WindowServer" AND eventMessage CONTAINS[c] "tap")'
   # in another terminal: quit and reopen OpenKey, then immediately do step 1 again
   ```
   Today's `stderr` line (`failed to create event tap`) is not captured by the unified log; consider
   running the app once from Terminal with `open -a /Applications/OpenKey.app --stdout /tmp/ok.out` if
   you need that string.

6. **TCC sanity check**
   ```bash
   sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" \
     "select service,client,auth_value from access where client like '%openkey%';"
   # expected: kTCCServiceAccessibility|com.tuyenmai.openkey|2
   ```

---

## 6. Required design rules for the Rust version

Non-negotiable, each mapped to the failure it removes. "Healthy" must be an *observed* property, never
a boolean set once at startup.

1. **Dedicated tap thread with its own run loop.** Create the tap, its mach-port source and its
   `CFRunLoop` on a thread the app owns (`tap-thread`); never on the main/UI loop. The callback must be
   a `extern "C"` function with no allocation, no Objective-C/AppKit, no locks that a UI thread can
   hold. *Removes 4.6 and the main-thread starvation that triggers 4.2.*
2. **Handle the out-of-band events in the callback.** `kCGEventTapDisabledByTimeout` and
   `kCGEventTapDisabledByUserInput` → `CGEventTapEnable(tap, true)` immediately, bump a counter, and
   emit a log record with the type and the elapsed time since the last event. *Removes 4.2.*
3. **Watchdog + re-arm, not a latch.** A timer on the tap thread (1 s) checks `CGEventTapIsEnabled`
   and port validity; if disabled → re-enable; if the enable fails twice → recreate the tap with
   backoff. No `if (inited) return` short-circuit anywhere; "tap handle exists" and "tap is enabled"
   are separate states. *Removes 4.2 and the "relaunch is the only fix" property.*
4. **Re-arm matrix.** Handle: `NSWorkspaceDidWakeNotification`,
   `NSWorkspaceScreensDidWakeNotification`, `NSWorkspaceSessionDidBecomeActive/ResignActive`,
   `NSWorkspaceWillSleepNotification`, screen lock/unlock, and accessibility-trust changes
   (`AXIsProcessTrusted` polled every 5 s on the UI thread, or the TCC change notification). After
   every path, verify `CGEventTapIsEnabled` before declaring healthy. *Removes 4.3 and 4.7.*
5. **Full consent handling.** Request *both* Accessibility and Input Monitoring at first run, report
   which one is missing by name, deep-link to the exact Settings pane, and never `exit()` when a
   permission is absent — keep a visible, actionable state. Recheck trust on every re-arm. *Addresses
   the 4.1 gate and the silent termination in 4.7.*
6. **Snapshot state off the tap thread.** Frontmost application, input-source language, layout, focus
   and Spotlight visibility are collected by UI-thread observers into atomics/an `Arc<Mutex<Snapshot>>`
   that the callback only reads. Never query `NSWorkspace`, `CGWindowList*`, TIS, `NSUserDefaults` or
   the filesystem inside the callback. Budget: p50 < 200 µs, hard fail > 5 ms with a counter and a
   log record. *Removes 4.6 and makes 4.2 unreachable by design.*
7. **Post, then swallow — never swallow blindly.** Return the original event if the replacement could
   not be posted (count posts and confirm the tap is enabled before deciding); keep a "processed vs
   posted" counter and a monotonic "last event received" timestamp. *Prevents 4.4's character loss.*
8. **Health surface in the menu bar, tri-state.** Healthy / degraded (re-armed in the last minute,
   or budget overruns) / dead (no tap or no events for N seconds). Menu shows: state, reason code, time
   of last received event, last re-arm, tap generation counter, and a **Re-arm tap** action plus
   **Copy diagnostics**. The icon must never look healthy without a live, enabled tap. *Deletes the
   "alive but deaf" state that made this bug invisible.*
9. **Honest failure at startup.** Create the tap before showing any UI. On failure show a blocking,
   actionable message with the reason (tap creation refused / permission X missing / no session) and
   auto-retry with backoff every 2 s; the app must start and *stay* running in a visibly degraded
   state, never silently inert. *Removes 4.1's silent `stderr`-only path.*
10. **No nested run loops, no second `CFRunLoopRun`.** The AppKit main loop stays AppKit's; the tap
    loop is its own thread and its own `CFRunLoop`. *Removes the 2022 `CFRunLoopRun` bug and its
    dead-menu-bar side effects.*
11. **Single instance without silence.** Take an explicit lock (or an `NSRunningApplication` check)
    but *never* terminate silently on a duplicate: surface "another instance is running (pid X)" and
    offer to take over. *Removes the invisible no-op relaunch.*
12. **No private APIs for language detection.** Implement input-source language matching from
    `TISGetInputSourceProperty` semantics explicitly (and cache it per keydown); do not rely on
    `-[NSString isLike:]`. Treat a missing languages array and a missing current source as "unknown"
    with a defined policy, not as a reason to return early. *Removes the 4.5 trap.*
13. **Minimal event mask.** Tap only what is translated (`keyDown`/`keyUp`/`flagsChanged`). Mouse
    events exist only to reset session state: use `mouseDown` at most, never `mouseDragged`, or drop
    them entirely and reset on a short idle timer. *Cuts callback load by 10-100× during drags.*
14. **Bounded per-event work regardless of settings.** `SendKeyStepByStep`, Chromium workarounds and
    macro expansion must be expressed as a small, pre-built event plan (≤ N events, N bounded) —
    never an unbounded loop of posts inside the callback.
15. **Everything above is testable without a human.** Expose tap state, generation, counters and last
    event time in a status file/CLI (`openkeyctl status`), and keep the engine pure so the
    harness (02-input-pipeline) can prove conversion independent of the tap. A dead tap must then be
    a *transport* metric that the verifier can assert on, not a mystery report from a user.

**Never** ship: a tap created on the AppKit thread; a `CGEventTapCreate` failure that only writes to
`stderr`; an `isInited`-style latch that blocks re-enable; a status icon as the only health signal; a
permission prompt that terminates the app.
