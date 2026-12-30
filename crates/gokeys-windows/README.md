# gokeys-windows

Windows transport for goKeys: a low-level keyboard hook plus `SendInput`, with
the liveness proof the platform otherwise does not give you.

`docs/03-platform-migration.md` §5.2 is the spec; this file records what shipped
and what is deliberately not here.

## What ships

| concern | decision |
|---|---|
| capture | `WH_KEYBOARD_LL`, installed on a dedicated thread (`gokeys-hook`) that owns the message pump; the hook procedure allocates nothing and never waits |
| fallback | **Raw Input is not shipped.** It observes but "cannot suppress events" (Microsoft), so it cannot be the transport for a method that rewrites the word before the caret — it would replace half of what the hook already does. It stays a documented monitoring-only option |
| integrated mode | a TSF text service is the later, properly integrated path (COM `cdylib`, registration usually needs admin); this crate keeps the seam and ships the hook |
| injection | `WindowsInjector` + `SendInput`: one `KEYEVENTF_UNICODE` press per UTF-16 unit (so a surrogate pair stays a pair), `VK_BACK` for deletions, every event stamped with a private `dwExtraInfo` marker (`0x56494B45`, `"VIKE"`) so the hook never reprocesses its own output |
| app identity | executable name of the foreground window's process, normalised to `AppId` — what the legacy app keyed its smart switch by |
| privilege | the daemon runs at the user's integrity level: no elevation, no UIPI bypass, no `vRunAsAdmin` |
| elevated targets | detected (`foreground_reachable`) and reported as `Degraded(PartialCapture)`: Windows blocks injection into a higher-integrity window *without saying so*, so "raw keys land, Vietnamese does not" is a health state rather than a bug report |
| settings | legacy values live in `HKEY_CURRENT_USER\SOFTWARE\TuyenMai\OpenKey`; the import path is `gokeys_core::legacy`. `vRestoreIfWrongSpelling` and `SendKeyStepByStep` default *on* here and *off* on macOS (`Config::legacy_defaults(Platform::Windows)`) |

## Liveness: the part Windows does not help with

Microsoft, on hook timeouts: *"on Windows 7 and later, the hook is silently
removed without being called. There is no way for the application to know
whether the hook is removed."* That is the Windows shape of the macOS "tap
disabled" failure — process alive, menu bar healthy, every keystroke ignored.

So the transport proves the hook instead of assuming it:

1. A key the user types is evidence; the hook records it.
2. After 2 s with no key, the watchdog sends one marked `VK_F24` press through
   `SendInput`. A live hook sees it, counts it, swallows it; no application ever
   sees a keystroke.
3. If the probe does not come back within 500 ms the OS has removed the hook:
   it is reinstalled at once and health reads `Degraded(TapReinstalled)` for a
   minute.
4. If reinstalling fails, health is `Dead(TapDisabled)` — the honest "alive but
   deaf" state.

`WindowsState` is this crate's vocabulary, mapped onto
`gokeys_platform::Health`:

| `WindowsState` | `Health` |
|---|---|
| `Running` | `Healthy` |
| `Reinstalled` | `Degraded(TapReinstalled)` |
| `ElevatedTarget` | `Degraded(PartialCapture)` |
| `HookSilent` | `Dead(TapDisabled)` |
| `NotPermitted` | `Dead(Permission(Missing))` |
| `Stopped` | `Dead(NotRunning)` |

A dead hook outranks an unreachable target; an unreachable target outranks the
reinstall probation.

## Wiring it

```rust
use gokeys_platform::Transport;
use gokeys_windows::{WindowsInjector, WindowsTransport};

let mut transport = WindowsTransport::new();
let mut injector = WindowsInjector::new();     // give it to your processor
transport.install_processor(Box::new(processor));
transport.start()?;
// per edit the processor applies:
//   injector.note_key(key);                 // so Replay::Yes can re-press it
//   let posted = injector.apply(&edit);     // false ⇒ pass the key through
```

`WindowsTransport::new()` (or `Default`) — not a unit value — because a running
hook and its watchdog are state. `WindowsTransport::state()`,
`last_error()`, `last_key()`, `stats()` and `foreground_app()` expose the
observation surface the UI and the verifier read.

## Limits worth knowing

* **Layout**: the mapping table is the US layout, which is what the legacy
  `keyCodeToCharacter` assumed on Windows. The engine only converts English
  letters, so a non-US layout keeps working for the keys the table names; a key
  outside it arrives as `Code::Unknown` and passes through rather than being
  mangled.
* **Replay** of a character is typed as Unicode (works on any layout);
  `Code::Unknown` cannot be replayed, so an edit that asks for it is refused.
* **Bounded work**: deletions above 64 or text above 512 bytes are refused, not
  clamped — the key passes through and the refusal is counted.
* **Secure desktop** (UAC prompt, lock screen, Ctrl+Alt+Del) is another desktop;
  no user-session hook sees it.

## Checking it

```sh
cargo test -p gokeys-windows                                  # pure mapping, plans, liveness
cargo check --target x86_64-pc-windows-msvc -p gokeys-windows # the Win32 paths
cargo clippy --target x86_64-pc-windows-msvc -p gokeys-windows -- -D warnings
```

Off Windows the crate compiles to an honest stub: `start` returns
`TransportError::UnsupportedPlatform`, health is `Dead(NotRunning)`, and the
mapping, plan and liveness code is still built and tested on the host — it is
the same code the Windows path runs.
