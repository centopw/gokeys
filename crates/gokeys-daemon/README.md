# gokeys-daemon

The headless goKeys process: it owns the platform transport (the only thing
that needs input permission), the engine, the config and the IPC surface. No UI
lives here.

## What this crate implements

| module | what it does |
|---|---|
| `processor` | transport → engine → injector, with `ProcessCounters`; `SharedProcessor` lets the daemon reconfigure settings while capture runs and passes a key through instead of waiting on a busy lock |
| `config_file` | JSON config at the per-user application-support path, atomic write (temp + rename), schema-version refusal, and a load that takes ours, else the replaced app's file while it reads and parses, else the platform legacy defaults; a save keeps the settings another writer changed meanwhile (only the changed fields are written) |
| `ipc` | versioned 6-byte header + postcard payload, `Request`/`Response`, `MAX_FRAME_BYTES` refusal, version check before decode |
| `server` (Unix) | `daemon.sock` in a `0700` directory with a `0600` socket, per-user peer check (`getpeereid`/`SO_PEERCRED`), one thread per connection |
| `Daemon` | start/stop, status snapshot, event bus, command handling, config reload |
| `hotkey` | the packed `SwitchKeyStatus`/`convertToolHotKey` bitfield decoded into a chord, with the legacy exact-modifier match and the modifiers-only form |
| `apps` | `apps.json`: language and charset per application, plus `excluded` (every key passes through) |
| `host` | `macros.json` + `apps.json` loading and atomic writes, damaged-file quarantine, the per-app decision, the icon appearance, the login item |
| `legacy_import` | one-time import of `com.tuyenmai.openkey` (settings, the `macroData` blob, the `smartSwitchKey` blob), read-only |
| `predecessor` | the app the rename replaced (VieKeys): copies its `config.json`, `apps.json` and `macros.json` into our folder as a convenience — judged by the document, never over a goKeys file, never its permission fingerprint, `config.json` last, and only a file that reads and parses (an unreadable or damaged one is left where it is with one sentence in the status) — keeps the tap off while the old engine still holds its lock, and asks that engine to quit (`Request::QuitPredecessor`, `gokeysd quit-viekeys`) for the window's notice. The legacy OpenKey app is watched the same way through `gokeys_macos::openkey`: either one pauses capture, names itself in the status and resumes when it quits |
| `smart` | smart typing's sentence, its words and the flip key: the field and the engine's history are the processor's business, the decision is `gokeys-smart`'s |
| `login_item` | the `LaunchAgent` plist: `KeepAlive SuccessfulExit=false` + `ThrottleInterval`, written only for an `.app` inside `/Applications` |
| `clipboard` | quick convert in place, both pasteboard representations kept, the two legacy alerts |
| `settings_window` | `gokeys-settings --page <key>`, launching the window beside the daemon; and `show_panel` — the menu-bar panel request on `window.sock` with a one-click acknowledgement socket, 1.5 s, nothing sent after the deadline (board #239) |

Status snapshot fields: health, permission, language, method, encoding,
frontmost app, tap statistics (last event, tap latency/max/over-budget, tap
enabled, generation, re-arm count, keys seen, dropped, uptime), processor
counters (engine keys, consumed, posted, post failures), dropped keys, the last
error, `problems` (a damaged settings file kept aside, a login item that could
not be written), `current_app`, `excluded`, `paused_by_engine` ("VieKeys" or "OpenKey"
while that engine keeps goKeys paused, for the window's notice and its
"Thoát VieKeys" action),
and the macro count.

Command surface (`Request`, protocol version 6): `Status`, `GetConfig`,
`SetConfig`, `SetMethod`, `SetEncoding`, `SetLanguage`, `Reload`,
`ResetPermission`, `GetMacros`, `SetMacros`, `SetMacro`, `RemoveMacro`,
`GetApps`, `SetApp`, `RemoveApp`, `SetApps`, `ConvertText`,
`ConvertClipboard`, `QuitPredecessor`, `HoldHotkeys(bool)`, and `Subscribe`,
which streams `Response::Event` frames on the same connection. No request answers `IpcError::Unsupported` any more; the
variant stays so a UI built against an older daemon can decode the reply it got.

## Host settings

Every host setting in `docs/05-feature-parity.md` §1 is read:

| setting | what it does |
|---|---|
| `switch_key_status` | the toggle chord, on key-down or on a bare modifier release; swallowed, plays the mode sound when bit `0x8000` is set (Tink for Vietnamese, Pop for English; on for a new install), ends the word, remembered for the app. A chord that names a key with no Control, Option or Command cannot fire and is refused at decode, so `0x811` (⇧T) is never a shortcut |
| `convert_hotkey` | the same for the clipboard conversion; `0xFE0000FE` is "off", and the same modifier rule applies |
| `use_macro` | the engine expands `macros.json` |
| `use_macro_in_english_mode` | macros also fire in English mode |
| `use_smart_switch_key` | the app's remembered language is applied on a switch |
| `remember_encoding` | the app's remembered charset is applied on a switch (independent of the language) |
| `smart_typing` | `gokeys-smart` decides each word break: the Vietnamese reading the engine composed, or the keys as typed. Off by default. While it is on, in Unicode and Vietnamese mode, the engine's own `restore_if_wrong_spelling` yields to it (one policy per break); in any other charset the word lists, which are Unicode words, cannot answer, so smart typing does nothing and that restore stays in force. A word is rewritten through the injector like any other edit, the sentence is dropped on a click, an arrow, Escape, an app switch, a language switch and Secure Input, and `⌃⌥Z` puts the other reading of the last word back and remembers that word (`Smart::learn`); the chord is goKeys' only while the setting does something in the frontmost app (Vietnamese mode, not excluded, no Secure Input), and everywhere else the app keeps it. When the last word also changed the one before it, the first press undoes that change and the second brings it back and goes on to the last word. Nothing typed is logged, and nothing is written to disk unless `learn_typing` is on; the word lists load once, off the key path |
| `learn_typing` | keeps the words the person changed back, each with the word before it, in `learned.json` (mode 0600) beside the config, so the next start knows them. Off by default, and it needs `smart_typing`. It learns from `⌃⌥Z`, a doubled last key (`carr`) and a word deleted and retyped the other way twice; a word counts when the next one is typed. A word alone on its line, or inside an address, a path or a name of code, is kept neither as the correction nor as the word before; words with digits or brackets, Secure Input and excluded apps teach nothing. Written at most every 30 seconds, and at once on stop, on switching off and on deleting. A file that cannot be read is set aside as `learned.json.bad-<stamp>`; deleting one word or all of them deletes those copies too |
| `temp_off_spelling` | a bare ⌃ tap flips spell checking for one word |
| `temp_off_open_key` | a bare ⌘ tap suspends composing for one word |
| `show_icon_on_dock` / `gray_icon` | the activation policy and the template status icon, live |
| `launch_at_login` | the `LaunchAgent` plist, written or removed when the setting changes |

## What it needs from the OS

* A platform transport crate (`gokeys-macos` on macOS). On macOS, the daemon
  binary needs Accessibility only; see
  [`../gokeys-macos/README.md`](../gokeys-macos/README.md).
* A private per-user directory for `config.json` and `daemon.sock`
  (`$GOKEYS_STATE_DIR` overrides it; `$GOKEYS_CONFIG` overrides just the
  config path). On Windows this build compiles but has no IPC server/client:
  named pipes are not implemented yet.

## Test commands

Headless, no accessibility grant needed:

```sh
cargo test -p gokeys-daemon
cargo clippy -p gokeys-daemon --all-targets -- -D warnings
cargo fmt -p gokeys-daemon -- --check
```

Covered without any real tap: a missing/stale permission becomes
`TransportError::Permission` plus a status reason (never a fatal process),
`toggle_hotkey_switches_language_and_swallows_the_chord`,
`macros_load_from_disk_and_expand`,
`smart_switch_restores_language_and_encoding_per_app` and
`every_host_setting_has_an_effect` (one table-driven test that fails when a host
setting stops changing behaviour) run headless in `tests/host.rs`. `tests/switch.rs`
covers the V/E switch as one round: `a_burst_of_presses_always_ends_in_the_mode_the_count_says`
(interleaved drains), `a_queued_switch_does_not_undo_a_newer_mode`,
`an_unsafe_chord_is_stored_as_nothing_instead_of_refused`,
`the_recorder_holds_both_chords_off_and_the_hold_ends_by_itself`,
`a_press_reaches_the_icon_well_under_fifty_milliseconds` (measured, median µs),
`an_idle_poll_is_cheap_enough_to_keep_the_cpu_at_zero_percent`, and the new-install
sound. A damaged
settings file is kept as `<name>.bad-<stamp>` and reported. Also: keys flow
transport → engine → injector with a fake transport, the status
snapshot's last-event timestamp advances monotonically, polling publishes
health/permission transitions, the command channel sets language/method and
resets permission, config writes persist atomically and reload, a newer schema
is rejected, and a request crosses a real Unix socket.

## Exercising the real path

```sh
cd gokeys   # your clone
cargo build -p gokeys-daemon

# permission states, no tap started; exit 0 only when Accessibility is granted
./target/debug/gokeysd --check

# terminal 1 — capture, foreground, one line per key, heartbeat every 5 s
./target/debug/gokeysd run --verbose
# Ctrl-C stops the tap and exits 0

# terminal 2 — the snapshot and the command channel
./target/debug/gokeysd status          # also the default: `gokeysd` alone
./target/debug/gokeysd method vni
./target/debug/gokeysd lang en
./target/debug/gokeysd reload
./target/debug/gokeysd learned         # the corrections it keeps, when learn_typing is on
./target/debug/gokeysd reset-permission   # tccutil reset + ask again
./target/debug/gokeysd config
```

`--check` prints one line per grant and names the System Settings pane when one
is missing; it exits 0 only when Accessibility and post-event access are granted
and no old Input Monitoring entry blocks the letters, 2 otherwise. `run` needs
the same, and its failure line names what is missing.

`run --verbose` prints `key 'a' -> replace back=1 text="á" [swallowed]` per
keystroke, and `heartbeat health=... permission=... tap=... last_event=...`.
On macOS `run` also installs a menu-bar item (no Dock icon by default): `vn`/`en`,
or `!` when the tap is not healthy, with the whole `docs/05` §3 menu plus the
one-click toggles only the Windows tray had — Vietnamese/English, all four input
methods, all five charsets, spell checking, macros, smart switch, the convert
window, quick convert with its chord, the settings window, the macro page, about,
the two icon settings, start at login, a live tap/permission/key line, a
"typing paused" line naming the app that holds Secure Input, and Quit. Check
marks follow the daemon state once a second. The status item needs the
main thread, so capture runs on a worker while AppKit owns the run loop; if no
window server is available the item is skipped and capture still runs.

The binary stays a plain executable at `target/{debug,release}/gokeysd`; the
installer (`scripts/install-macos.sh`) copies it, beside the settings window,
into `goKeys.app/Contents/MacOS/` with `LSUIElement` and bundle id
`com.centopw.gokeys`. Paths come from the home directory,
never the working directory, so launchd can run it. Without the grants it does
not exit: it prints the permission states, keeps serving status, and retries
capture every two seconds because the user grants them while the app is running.
