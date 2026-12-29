# viekeys-macos

macOS transport for VieKeys. Status: skeleton — [`MacTransport`](src/lib.rs)
compiles and reports `Dead(NotRunning)`; nothing touches the OS yet.

## What this crate will implement

A low-level keyboard tap on a thread this crate owns, plus the health surface the
menu bar renders (`docs/01-liveness.md` §6). The source of truth is
`docs/03-platform-migration.md` §5.1; the decisions it records:

| concern | decision |
|---|---|
| capture | `CGEventTapCreate` at `kCGSessionEventTap`, `kCGHeadInsertEventTap`, listen for key down/up and flags changed |
| thread | dedicated tap thread with its own `CFRunLoop`; the callback allocates nothing and never touches AppKit |
| failure | handle `kCGEventTapDisabledByTimeout` / `…ByUserInput` in the callback, watchdog every 1 s, recreate with backoff |
| re-arm | wake, screen wake, session activate/deactivate, screen lock, accessibility-trust change |
| permissions | Accessibility **and** Input Monitoring, reported by name (`viekeys_platform::Permission`), deep-linked to the right Settings pane |
| posting | `CGEventTapPostEvent` for the replacement text, Unicode string or one keycode per character (`SendKeyStepByStep`) |
| app identity | bundle identifier from `NSWorkspace`, snapshotted off the tap thread |
| alternative | an IMK input method (`IMKInputController`) instead of a fake IME; the crate must keep that seam isolated in one module |

## Checking it later

```sh
cargo build -p viekeys-macos
# and, once implemented, on a real session:
#   the menu bar must show healthy/degraded/dead, last event time and tap generation
```
