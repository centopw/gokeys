# gokeys-macos

The macOS input transport: a session `CGEventTap` on its own thread, a watchdog
that cannot latch, the permission preflight, and the synthetic-event injector.

## What this crate implements

| module | what it does |
|---|---|
| `tap` | `CGEventTapCreate` at `kCGSessionEventTap`, head-inserted, default (modifying) mode, `keyDown`/`keyUp`/`flagsChanged` plus left/right mouse down and drag; dedicated `gokeys-tap` thread with its own `CFRunLoop`; `kCGEventTapDisabledByTimeout`/`…ByUserInput` re-enabled inside the callback; 1 s watchdog that re-enables or recreates with capped backoff; app switches read from `kCGEventTargetUnixProcessID` on the key itself |
| `shared` | atomics the callback writes (keys seen, latency, last event, re-arm counters, the two host flags the callback reads) and mutexes only the timer/status paths touch |
| `permission` | `AXIsProcessTrusted`, `CGPreflightPostEventAccess`, `IOHIDCheckAccess(kIOHIDRequestTypeListenEvent)`, stale-entry detection from a fingerprint of the running binary, System Settings deep links, `tccutil reset` recovery |
| `inject_cg` | posts the engine's edit through the tap's own proxy (`CGEventTapPostEvent`), so the replacement is ordered with the keys around it; the pure `steps` function turns edit + app + settings + sync state into at most four steps; the charset split (`Encoding::typed`) for the posted text and the `_syncKey` lengths; the per-app workarounds and the 16-unit chunking; the source tagged with `CGEventSourceSetUserData`; a recording sink under the posting path so tests exercise `apply`/`replay`/`passed_through` for real |
| `frontmost` | `NSWorkspace.frontmostApplication.bundleIdentifier` polled 1 s off the tap callback, plus `NSRunningApplication` pid→bundle id with a cache for the per-key switch check, and the input source's language for `vOtherLanguage` |
| `icon` | the status item's vector images from the design (`menubar-v.svg`/`menubar-e.svg`): an 18 pt plate with a knocked-out `V`, or a stroked `E` ring; `Biểu tượng xám` makes it a template image; `V` is `#1a46d2` (`#a9c0ff` on a dark menu bar), `E` is `#5b6785` (`#97a5cf` on dark); a paused capture draws the same picture at 45 %, a transport that cannot type puts a plain 6 pt amber dot on the tile's top-right corner (`#d97706`, `#fbbf24` on dark, black in the template) with a 1 pt clearance cut around it and the tile/letter at 80 % so the letter stays whole; the accessibility label names the language plus `đang tạm nghỉ`/`chưa gõ được`; drawn with CoreGraphics into a 2x bitmap, so tests compare pixels |
| `openkey` | the legacy OpenKey app (`com.tuyenmai.openkey`, matched without regard to case; the `com.tuyenmai.OpenKeyHelper` login helper is not it) watched through `NSWorkspace.runningApplications` and its launch/terminate notices: `watch_openkey(tell)` reports the state at start and on every change, so the daemon pauses exactly as it does for the VieKeys engine and two engines never type every letter twice |
| `menu` | the optional menu-bar item: the language icon (`Capture` = working/paused/cannot type), and a menu with language, method, encoding, tap health and Quit; left click asks `MenuActions::show_panel` on its own thread (the daemon starts the settings app and waits 1.5 s for `ok`), right/Control-click or an unanswered panel pops the native menu, and a click during the wait is ignored; answers Finder/Spotlight reopening the app with the same Settings action the menu item uses |
| `inject` | the pure edit→plan mapping (`deletes`, `text`, `replay`, the engine's `ext`) with the deletion bound |

`MacTransport` is the `Transport` implementation. Constructing it does not
touch the OS; `start` probes permission, spawns the tap thread and waits up to
3 s for the thread's report.

The tap callback (`tap::tap_callback`) returns quickly by design:

* own synthetic events (user-data marker) are passed straight through;
* the proxy of the running callback is recorded for its whole duration, so
  anything the processor posts enters the stream at the tap's position instead
  of racing the next real key;
* a changed target pid is an app switch: the processor hears about it before the
  key that revealed it is processed;
* keys held with Command/Control/Option are delivered too — the processor
  matches the language toggle chord and passes every other shortcut through;
  `Key.code` for them is the plain character (Option+Z is `z` with Alt held);
* a click or drag ends the word in flight, and `flagsChanged` reaches the
  processor as `modifiers_changed(before, after)`;
* the poller's app only fills in while events carry no target pid; once an
  event names an app it wins, because `NSWorkspace` still calls the app
  underneath frontmost while a panel such as Spotlight has focus;
* the processor is reached with `try_lock`; a busy processor means
  `Disposition::PassThrough` plus a dropped-event counter, never a blocked
  callback;
* callback duration is sampled and a >5 ms sample is recorded as an error.

`scripts/type-probe.swift` is the end-to-end check the person can run by hand:
it opens its own window with a text field, posts raw unmarked keys at 8 ms,
prints what the field holds and exits.

## Injection: which mechanism, and why

`docs/03-platform-migration.md` §5.1 picks a real input method (`IMKServer` +
`IMKInputController`) for the shipping app: real marked text, no synthetic
Backspaces, works in sandboxed/Electron clients, needs no Accessibility grant
for typing, and survives the 27.3 per-app permission split. The cost is a product
change: the user selects "goKeys" as an input source, like the built-in
Vietnamese one.

This crate implements the **Global mode** fallback for users who grant
Accessibility: type-anywhere, macros and hotkeys. Limits, stated in
`src/inject_cg.rs`: no preedit; some renderers drop synthetic Unicode events
(hence the `send_key_step_by_step` / `fix_chromium_browser` strategy); Secure
Input suppresses posting; and every edit whose deletion batch exceeds 64 is
refused rather than posted, because an unbounded callback is how the old app lost
its tap.

## What it needs from the OS

* **Accessibility** (`kTCCServiceAccessibility`) for the event tap and for
  posting input events. **Input Monitoring** (`kTCCServiceListenEvent`) is not
  needed, but a *denied* entry there, such as one left by a build signed with
  another key, withholds letters even while its switch looks on. The person has
  to remove goKeys from that list.
* A session where nothing else holds **Secure Input** for capture and posting.
  When another app does hold it (a password prompt, `security` in Terminal, the
  lock screen), macOS delivers no keys at all: the watchdog tick reports
  `Health::Degraded(Degraded::SecureInput(owner))` with the holder's pid, bundle
  id and name, so the menu can say which app has the keyboard instead of
  "typing is broken". It is not an error and not ours to fix; it clears by
  itself when the holder releases it.
* No private APIs. TCC's database is not read (that would need Full Disk
  Access); a stale entry is inferred from a recorded fingerprint of the binary,
  and recovered with `tccutil reset`.

Without the grants `start` returns `TransportError::Permission(..)` and the
daemon keeps serving status — it does not exit and it does not swallow keys.

## When a callback panics

Health is decided once per watchdog tick by a pure `decide_health`: a dead tap
wins over everything, then a caught panic (visible for ten seconds), then a slow
callback, then a re-armed tap, then Secure Input. One decision, one publication,
so a reader can never see an intermediate value.

A panic that unwinds out of an `extern "C"` callback aborts the process, and a
keyboard daemon that dies stops typing with no message. Both `tap_callback` and
`timer_callback` run their body inside `catch_unwind`: the panic becomes the
original event (the key is typed), the word in flight is reset
(`note_foreground`), `Stats::panics` goes up, and the tap, its timer and the
processor's poisoned lock are all recovered. `a_panicking_processor_lets_the_key_through`
drives that path with a processor that panics on its first key.

## Test commands

These run headless, with no accessibility grant:

```sh
cargo test -p gokeys-macos
cargo clippy -p gokeys-macos --all-targets -- -D warnings
cargo fmt -p gokeys-macos -- --check
```

The watchdog/permission state machines themselves live in
`gokeys-platform` and are covered there; this crate's tests cover the pure
edit→plan mapping, the injection strategy selection, the state file, the deep
links, the bundle id, that the frontmost app is either absent or a real bundle
id, the per-app workaround matrix, all five charsets through the real engine and
a simulated field (sentences with spaces, a user ⌫, a line longer than the
bookkeeping's capacity, a click and a charset change), key order under fast
typing (through a recording sink under the posting path), the app-switch order
in `tap_callback` itself, the polled fallback, the two-code deletion
bookkeeping, the event source's marker, the Secure Input state, and both panic
guards.

## Session events: the checks a person has to do

Nothing here can be proven by a unit test on one Mac: a test cannot sleep the
machine, lock the screen, switch users or unplug a display. The fakes cover the
mapping and the tap thread's reaction (`events.rs` and `tap.rs` tests drive every
event name through `SystemEvent::from_notification` and every pause/resume path
through `TapState`). What is left for a person, in order, with the daemon
running from step 4 of *Exercising the real path*:

1. **Screen lock.** Lock the screen (⌃⌘Q), wait a few seconds, unlock and type
   `as` in TextEdit. While locked, `gokeysd status` (from a second terminal)
   must read `health degraded` with the paused reason (`Degraded::SessionInactive`;
   the sentence is the window's) and `tap enabled=false` — never `dead`, and
   never `healthy`. After the unlock: `health degraded` with a re-arm count one
   higher (the tap reports "just re-armed" for 60 s), then `healthy`; `as`
   becomes `á`.
2. **Sleep and wake.** `pmset sleepnow`, wake, type. Same sequence: paused while
   asleep (the last status before the machine sleeps is the paused one), one
   re-arm on wake, `keys seen` advances again, and the first word typed after the
   wake is composed correctly (the word in flight ended; the per-app workarounds
   still know the app).
3. **Fast user switching.** With two accounts logged in, switch to the other
   user (menu bar → your name → Login Window → the other user). In the **other**
   user's session our daemon must not see keys, and its own status must read
   `paused`. Switch back: capture resumes on its own, and the first key works.
   Then start `gokeysd` in the second user's session as well: both must type in
   their own session at the same time, each with its own `~/Library/Application
   Support/gokeys` state.
4. **Display sleep only.** `pmset displaysleepnow`, press a key to wake the
   display: `ScreensWake` must re-arm (count +1 only if the tap actually needed
   it) and typing must work without a restart.
5. **Input source change.** Switch the keyboard input source with the menu-bar
   input menu (e.g. U.S. → ABC) and type. The layout used must follow the change
   immediately (`InputSourceChanged` ends the word and replaces the snapshot);
   with `vOtherLanguage` on, a non-English source must let keys through rather
   than compose Vietnamese into the other language's text.
6. **Diagnostics.** Menu bar → **Sao chép chẩn đoán**, paste into a text editor:
   counters and error lines only, no typed text, no clipboard text, no macro
   contents. **Khởi động lại bộ bắt phím** must not change the health word by
   itself: it goes through the same verification as a wake (the tap thread
   asks `CGEventTapIsEnabled` before reporting anything).

Step 7, **a missed come-back**: no notification is guaranteed. The tick re-asks
the OS every second (`kCGSSessionOnConsoleKey`, `kCGSSessionScreenIsLocked` —
documented as present only while locked, so an absent key means unlocked — and
`CGDisplayIsAsleep` for the display's own sleep), and a tick gap on
`CLOCK_MONOTONIC_RAW`, the clock that keeps counting during sleep, clears the
sleep reason, and two ticks on an awake Mac drop the sleep reason even when the
sleep was shorter than that gap and its wake was missed. To see it by hand: pause by locking (step 1), then `kill -STOP` the
daemon before unlocking, unlock, `kill -CONT` it — typing must come back within
a second without any event reaching it.

If any step shows `dead` where the list says `paused`, or `healthy` while no key
reaches the app, that is the failure `docs/01-liveness.md` §4 ranks first —
capture the diagnostics text from step 6 with the report.

## Exercising the real path

1. Build, check, then run:

   ```sh
   cd gokeys   # your clone
   cargo build -p gokeys-daemon
   ./target/debug/gokeysd --check      # grants, blocked letters, stale; exit 0 only when it can type
   ./target/debug/gokeysd run --verbose
   ```

2. **What to click.** Open System Settings → Privacy & Security → **Accessibility**,
   press `+`, and add the binary that `run` is executing (for a cargo build:
   `target/debug/gokeysd`; for the installed app: `goKeys.app`). If it is also
   listed under **Input Monitoring**, remove it there. You cannot do this from
   code: TCC needs a human click, and the prompt only appears once.

3. **Code-signing consequence.** A TCC entry is bound to the code signature (and
   its path). An ad-hoc-signed `cargo` binary gets a *new* signature on every
   rebuild, so the switch can stay ON while `AXIsProcessTrusted()` returns false:
   that is the `stale entry yes` state. Fix it with
   `./target/debug/gokeysd reset-permission` (or `tccutil reset Accessibility
   app.gokeys`), then grant again. A bundled app signed with a stable Team ID and
   bundle id `app.gokeys` keeps its grant across updates.

4. In a text editor, type Telex: `as` should become `á`. `run --verbose` prints
   one line per key (`key 'a' -> replace back=1 text="á" [swallowed]`) and a
   heartbeat every 5 s with `health`, tap state and last-event age.
   `gokeysd status` must show `health healthy`, an advancing `keys seen`, and
   `tap enabled=true`.

5. Prove the failure is fixed by hand: with the daemon running, hold a
   CPU-bound task for several seconds (e.g. `yes > /dev/null` × cores) and type
   again. If the tap is disabled, `gokeysd status` must show
   `health degraded`/`dead` with a re-arm count instead of a healthy-looking
   process that ignores keys; capture recovers on its own within the backoff
   window without a restart.

6. Delete the permission state to simulate a stale entry:
   `rm "$HOME/Library/Application Support/gokeys/grant-fingerprint"`, revoke and
   re-grant Accessibility; the status must say `permission stale-entry`, never
   `granted`.
