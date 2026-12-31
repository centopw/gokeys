# gokeys-settings

For new desktop UI work, follow [Guided Setup A](../../docs/gokeys/ui/guided-setup/README.md).
It contains the approved preview, tokens and checks. This document describes the
current Tauri app.

The settings window and the menu-bar panel: a Tauri v2 shell that loads the one
page in `ui/index.html` and the panel in `ui/panel.html`. It edits the daemon's
config document, reads the daemon's status over its socket, and never touches
keys. **It asks for no system permission of any kind**: a settings window is not
a privileged component, and the app has to open and be usable on a machine where
no grant has ever been given.

## Running it

The app you verify is the installed one:

```sh
scripts/install-macos.sh                            # release build, sign, install to /Applications/goKeys.app
open -a goKeys                                        # the window, no permission needed
/Applications/goKeys.app/Contents/MacOS/gokeysd status   # what the daemon sees
```

There is also a workspace-only entry point, which never opens a window:

```sh
cargo run -p gokeys-settings                          # the shell is off: prints the config document
```

The Tauri shell is a feature (`tauri-app`), off by default so
`cargo build --workspace` stays green on a machine without a display or the
platform webview headers; there is no `cargo-tauri` CLI here.

**Do not keep a `target/debug` window or `target/debug/gokeysd run` alive.** They
are different builds of the same bundle id, so they fight the installed app for
`daemon.sock` and can add a second source of status/trace, which is how a working
app looks broken. If a debug run is the only way to see something, kill it by pid
the moment the check is done.

## What the window does

| piece | where | what |
|---|---|---|
| the page | `ui/index.html`, `ui/app.js` | the whole setup as Vietnamese sentences on one page: the four pickers, the one notice, Gõ thử, the switch rows, shortcuts, apps, the converter and Hệ thống. `--page <old name>` scrolls to the row that replaced that page; there are no page files and no sidebar |
| the panel | `ui/panel.html`, `ui/panel.js` | the menu-bar panel: 348 points wide, its own window, six pages inside it (home and the five rows), the same `look.css`, `common.js` and commands as the window |
| daemon + status | `src/app/link.rs` | one background thread starts `gokeysd` from this bundle when nothing is listening, then polls `~/Library/Application Support/gokeys/daemon.sock` every 2 s with short timeouts and emits `gokeys://view`. No socket is a state ("Bộ gõ chưa chạy"), never an error and never a block |
| typing test | `src/typing.rs` | the composer replays its raw keys through `gokeys_core::Engine` in this process and prints the Vietnamese result under the input, so the product works before any grant |
| config | `src/config_store.rs` | `~/Library/Application Support/gokeys/config.json`, read on start, written on change, missing tolerated, a corrupt file kept aside as `config.json.corrupt` |
| permission card | `ui/app.js` | the one notice above the sentence follows the daemon's state, worst first (missing, one of two grants, stale, revoked, the old engine or OpenKey still running, engine stopped, paused, wrong charset, last error); **Mở Cài đặt** opens the exact pane, **Bắt đầu lại** reports and copies the `tccutil reset` commands — the app never runs `tccutil` itself. The old-engine pause is `paused_by_engine`: "<name> vẫn đang chạy nên goKeys tạm dừng gõ. Thoát <name> để gõ tiếp." with a **Thoát <name>** button that sends `QuitPredecessor`: for VieKeys the daemon stops the old engine, for OpenKey it asks that app to quit as its own Quit command would. A refusal ("no OpenKey is running") is shown as a Vietnamese sentence, not as the engine's log line. A `config.json` that could not be read is the first notice, with the path its damaged copy was kept at |
| app names | `src/store.rs` (`bundle_name`) | a name comes from LaunchServices and the bundle itself, never from the id: `com.ardia.browser` is "Ardia", `com.apple.finder` is "Finder". Only a bundle where a person keeps apps answers (`/Applications`, `/System/Applications` and its `Utilities`, `~/Applications`, Safari's cryptex, plus Finder); a CoreServices service such as `com.apple.UserNotificationCenter` answers nothing, and both surfaces leave that row out instead of printing its id. The answer is resolved in Rust, so the window's sentence and the panel's title are right on the first paint, before any app list has loaded |
| the two tables | `ui/common.js`, `src/app/commands.rs` | a shortcut or an app edit is one row's intent: `SetMacro` / `RemoveMacro` / `SetApp` / `RemoveApp` over the socket, and the daemon's answer is the table drawn, so the engine applies it at once and a row added elsewhere is neither hidden nor written away. A rename is a new key and then the old one gone. The files are written only when no engine answers; an import replaces the whole table with `SetMacros` |
| saving | `ui/rules.js` (`patchOf`), `src/app/state.rs` | a change sends only the field the person touched, applied to the daemon's newest config; a live render adopts a change made elsewhere without moving focus, the typed test text or an open popover |
| the guide | `ui/setup.html`, `ui/setup.js` | Guided Setup A: typing style, behavior, permissions, ready and optional support, back/skip/continue in one footer, every control writing the real config. The permission rows are the daemon's report and nothing else; **Mở Cài đặt** starts `guide_open`, the banner that opens the pane and offers `goKeys.app` as a file drag (`src/app/guide.rs`) |
| when it opens | `src/app/state.rs` (`setup_needed`, `mark_setup_pending`), `src/app/mod.rs` | a first run only, and it stays owed until it is finished: the first start writes `ui.json` `{"setup":false}` beside the config it creates, so opening the panel alone cannot lose an unfinished guide on the next launch. An existing person never lands there uninvited; Settings has **Xem lại hướng dẫn**, the missing-grant notices and the panel's note open it at the permissions page (`open_setup`, which adds `again=1` so the last page says **Về cài đặt**). Finishing, "Để sau" and "Mọi cài đặt" call `leave_setup`, which records `ui.json` and loads `index.html` in the same webview; Settings keeps its scroll position and half-typed fields across that trip (`ui/app.js`, `sessionStorage`) |

Commands (`src/app/commands.rs`): `view`, `set_config`, `type_text`,
`convert_text`, `macros`, `set_macros`, `set_macro`, `remove_macro`, `apps`,
`set_app`, `remove_app`,
`installed_apps`, `import_macros`, `export_macros`, `clipboard_read`,
`clipboard_write`, `clipboard_convert`, `save_text`, `open_repo`, `open_pane`,
`reset_permission`, `reset_config`, `retry_daemon`, `resize_panel`,
`hide_panel`, `open_settings`, `finish_setup`, `open_setup`,
`leave_setup`, `open_link`, `guide_open`, `guide_close`, `guide_back`,
`guide_drag`, `guide_state`, `quit_gokeys`, `log`. The front end's own capability is
`capabilities/settings-window.json`: the app's commands need no permission, but
the core calls it makes (`event.listen`, `toggleMaximize`) do, and without them
the window keeps drawing the mock's default labels.

## One status item, and it is not ours

The window is secondary. The product lives in the menu bar
(`docs/05-feature-parity.md` BC10): **one** menu-bar item per user session, no
dock icon unless `vShowIconOnDock` is on, and the health surface described in
`docs/01-liveness.md` §6 rule 8.

That item belongs to `gokeysd`, not to this app — the daemon is the process that
must stay up while the window is closed, and its menu already carries language,
method, encoding, tap health and quit. So this crate must not build a status
item, an icon or a title of its own: a second item would be a duplicate with no
distinct meaning, and it is why `tray-icon` is not a feature of this crate's
Tauri dependency (`src/app/mod.rs`).

Closing the window hides it. The process stays ready for the icon's panel and
quits when the engine goes (or at once when there was no engine and no panel was
ever opened). The daemon is started from this bundle when nothing is listening
(`src/app/link.rs`) and is a separate process, so it and its item outlive the
window.

## The panel

A left click on the icon asks for the panel; right or Control-click still opens
the daemon's native menu. The daemon sends one line on `window.sock`:

    panel <x> <y> <w> <h>

`x y w h` is the icon's frame in screen points (Cocoa space, origin bottom-left).
The app shows the panel under the icon on the icon's display, clamped to that
display's visible area (`src/app/panel.rs`), and answers `ok` on the same
connection once the panel is really up — or once this click closed it, because a
click on the icon while the panel is open blurs it first (a close within 300 ms
counts as that click). `no` comes back at once when there is no panel to show;
the daemon then opens its menu and does not wait out its 1.5 s. If the daemon has
already closed the connection (it gave up), nothing is shown: one click must not
produce the menu *and* the panel. `show <page>` still travels the same socket for
the Settings window and has no answer.

When nothing is listening the daemon starts `gokeys-settings --background`: that
launch claims the socket, shows no window and no Dock icon, starts no second
engine, and waits for lines. It answers a click in about 0.2 s, of which the
panel's own show is ~10 ms.

The window is exactly as tall as the page (`resize_panel` from the page's
measure), stays above other windows, has no title bar and no dock icon, and
returns the keyboard to the app that had it when it closes. On macOS its
`NSWindow` joins every Space, floats over a full-screen app, stays out of the
window cycle and sits at the pop-up menu level (101); the settings window moves
to the active Space instead. It is built at startup; the settings window is
built on demand (`src/app/mod.rs`), so a panel click never pays for a second
webview.

The item's **Settings** action runs the sibling `gokeys-settings` binary
directly (`crates/gokeys-daemon/src/menu_actions.rs`) and does **not** use
`open -b com.centopw.gokeys`: the daemon's status item registers that process as
a running instance of the bundle, so LaunchServices answers "open the app" by
activating the daemon and no window ever appears. Running the binary directly
means a launch can arrive while a window is open, so the window is
single-instance (`src/app/single.rs`): the first process binds
`window.sock` in the state directory, a second launch says `show` on it, and that
process comes forward and exits. The app is an accessory app, so the raise also
activates it (`src/app/mod.rs`, `activate`) — an unactivated process's window
stays behind whatever is in front.

## Layout

| path | what |
|---|---|
| `ui/index.html`, `ui/look.css`, `ui/reset.css` | the window's markup and the chosen design's styles |
| `ui/panel.html`, `ui/panel.js` | the menu-bar panel's markup and pages |
| `ui/app.js`, `ui/common.js` | the window's paint and actions; the shared settings names, saving, chord arithmetic |
| `ui/BeVietnamPro-*.ttf`, `ui/OFL.txt` | the bundled font and its licence |
| `src/main.rs` | entry, the launch parser (`--page`, `--background`), the tests that pin the front end to the config |
| `src/typing.rs`, `src/config_store.rs`, `src/view.rs` | engine replay, the config file, the flattened daemon view |
| `src/app/` | Tauri builder, window, socket thread and daemon launch, single-instance claim, commands, activation |
| `build.rs` | `tauri_build::try_build` with build-script codegen, so a new file under `ui/` is embedded on the next build |

`ui/index.html` and `ui/panel.html` use live app data. The
`no_sample_text_ships` test bans the old mock's sample text from every
shipped file, and every `data-field` in the markup must
name a field `gokeys_core::Config` has (`every_edited_field_is_a_real_setting`).

## Checking the window's layout

`check-layout.sh` opens the window at 980x720, 760x560, 1280x800 and 1440x900,
light and dark, in every state (normal, missing permission, one of two, engine
stopped, paused, wrong charset, empty, 40 shortcuts, long names), and the panel
at 348 points on all six pages — and fails on what a screenshot only shows to a
person who looks: text outside its box, a label cut with no ellipsis, a control
Tab cannot reach, a control covered by another, a panel page taller than its
window or a card wider than 348, and the page wider than the window.

    apps/settings/check-layout.sh            # both surfaces, ~50 s
    apps/settings/check-layout.sh --keep     # keep the PNGs in /tmp to look at
    apps/settings/check-layout.sh --shots DIR  # save one picture per state
    apps/settings/check-layout.sh window     # only the window

## Checking that one click does one thing

`check-actions.sh` uses every control on both surfaces with the bridge stubbed,
and compares the calls it makes with a declared list: a control wired twice
shows up as two calls, one wired to nothing as none, and a control nobody
declared fails the run instead of being skipped. The popover, the converter with
a result, the import question and the reset question are each driven through
their real path. `check-webkit.sh` runs the same probe in a real WKWebView — the
engine the window actually uses — with an off-screen driver built by `swiftc`.

    apps/settings/check-actions.sh    # ~4 s
    apps/settings/check-webkit.sh     # ~15 s, needs the Xcode command line tools

`rules.js` holds the rules the surfaces depend on (chord comparison, the import
merge, the smallest patch) with no DOM around them; `rules.test.js` runs them
under `node --test`:

    node --test apps/settings/ui/rules.test.js

The scripts' stubbed view uses `stub-config.json`, the shipped default config
printed by `cargo run -q -p gokeys-settings --example stub-config`. A field
renamed in `gokeys_core::Config` fails `the_layout_fixture_is_the_real_default_config`
instead of hiding as an empty row.
