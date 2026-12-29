# viekeys-settings

The settings window: a Tauri v2 shell that loads `ui/index.html`, which is the
chosen UI direction (option B, `docs/04-ui-options.md`) copied from the design
mockups. It reads and writes the daemon's config over the IPC types in
`viekeys_daemon::ipc`; it never touches keys itself.

`ui/index.html` is `docs/ui/design.html` verbatim. `docs/04-ui-options.md` names
`docs/ui/option-b.html` as the direction-B artefact; the two are the same
direction rendered at two points, and consolidating them into one front end is the
first job of whoever wires the window to the daemon.

## Status

Skeleton. The front end is the static mockup (`ui/index.html`, plus
`docs/ui/shots/` for the reference renders); no Tauri command is wired to a live
daemon yet. The crate builds and runs with the shell disabled, which is what
`cargo build --workspace` does:

```sh
cargo run -p viekeys-settings            # prints the config document the window edits
cargo run -p viekeys-settings --features tauri-app   # opens the window (needs the Tauri v2 CLI + a webview)
```

The feature is off by default so a machine without the Tauri CLI, the platform
webview headers or a display can still build and test the workspace.

## Requirement: menu bar, not dock

The window is secondary. The product lives in the menu bar
(`docs/05-feature-parity.md` BC10): one menu-bar item per user session, no dock
icon unless `vShowIconOnDock` is on, and the health surface described in
`docs/01-liveness.md` §6 rule 8 — healthy / degraded / dead, reason code, time of
the last received event, last re-arm, tap generation, and a **Re-arm tap**
action. On Windows that becomes a notification-area icon; on Linux a
StatusNotifierItem (libappindicator). Keep that item alive while this window is
closed, and open this window from it.

## Layout

| path | what |
|---|---|
| `ui/index.html` | the window's front end (copy of `docs/ui/design.html`) |
| `src/main.rs` | Tauri builder, commands, and the shell-less fallback |
| `build.rs` | `tauri_build::build()` only when `tauri-app` is enabled |
| `tauri.conf.json` | window, identifier and bundle settings |
