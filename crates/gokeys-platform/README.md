# gokeys-platform

The OS-agnostic seam between the goKeys daemon and whatever platform code
captures keys.

## What this crate implements

| item | purpose |
|---|---|
| `Transport` | one OS input transport: `start`, `install_processor`, `stop`, `health`, `permission`, `set_config`, `stats`, `foreground_app`, `request_permission`, `reset_permission` |
| `KeyProcessor` / `Disposition` | the hot path contract: one `Key` in, "swallow" or "pass through" out, plus off-hot-path notices `note_permission`, `note_foreground`, `note_pointer`, `note_app` and `modifiers_changed(before, after)` |
| `Injector` | applies the engine's `Edit` to the focused field; separate so an IMK path and a CGEventTap path can coexist. `set_config` and `set_app` are off-hot-path settings the per-app posting workarounds need |
| `Permission` | `Missing`, `Granted`, `Partial`, `StaleEntry`, `RevokedWhileRunning` — never a boolean |
| `Health` | tri-state `Healthy` / `Degraded` / `Dead` with the reason the UI shows; `Degraded::SecureInput(SecureInput)` names the app holding macOS Secure Input (pid, bundle id, display name) — a paused state, not an error |
| `watchdog` | the re-arm state machine: re-enable, then recreate, with a 100 ms→2 s capped backoff and a generation counter |
| `permission::decide` | pure permission state machine (stale entry vs revoked vs first run) |
| `stats::Stats` | latency, keys seen, dropped, caught panics, re-arm history, monotonic last-event timestamp, uptime |
| `bus::EventBus` | the channel the settings UI subscribes to |
| `testing` | `FakeTap`, `FakeTransport`, `RecordingProcessor` for headless tests |

`docs/01-liveness.md` §6 is the source of truth. The failure this crate encodes
against: a tap that macOS disabled while the process stayed alive. Here a
disabled tap is `Dead(TapDisabled)`, a recovery is `Degraded(TapReinstalled)`,
and neither is inferred from silence — the watchdog asks the OS.

Mapping from the task brief's state names:

| brief | this crate |
|---|---|
| Running | `Health::Healthy` |
| TapDisabled | `Health::Dead(Dead::TapDisabled)` |
| TapReinstalled | `Health::Degraded(Degraded::TapReinstalled)` |
| PermissionMissing / Partial / Stale | `Health::Dead(Dead::Permission(..))` plus `Permission::{Missing, Partial, StaleEntry}` |
| Stopped | `Health::Dead(Dead::NotRunning)` |
| Secure Input held by another app | `Health::Degraded(Degraded::SecureInput(..))` with the holder named |

`Health` and `Degraded` are `Clone` but not `Copy`: the Secure Input state
carries the holder's pid, bundle id and display name.

## What it needs from the OS

Nothing. No Apple types, no I/O, no threads. That is what lets the watchdog and
permission state machines be tested on Linux CI and on a macOS runner with no
accessibility grant.

## Test commands

```sh
cargo test -p gokeys-platform
cargo clippy -p gokeys-platform --all-targets -- -D warnings
cargo fmt -p gokeys-platform -- --check
```

The tests that matter here:

* `watchdog::tests::watchdog_re_enables_a_disabled_tap_on_the_first_tick`
* `watchdog::tests::backoff_waits_between_recreate_attempts_and_grows`
* `watchdog::tests::the_backoff_window_holds_off_a_hot_loop`
* `watchdog::tests::recreation_recovers_capture_and_reports_the_new_generation`
* `permission::tests::a_grant_for_another_build_is_stale_not_granted`
* `stats::tests::last_event_timestamp_only_advances`
* `testing::tests::a_tap_the_fake_marks_disabled_is_visible_and_re_armable`

## Exercising the real path

This crate has no real path of its own. Run it through
[`gokeysd`](../gokeys-daemon/README.md) on macOS.
