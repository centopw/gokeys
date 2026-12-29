# viekeys-linux

Linux transport for VieKeys. Status: skeleton — `LinuxTransport` compiles and
reports `Dead(NotRunning)`; nothing touches the OS yet.

## What this crate will implement

`docs/03-platform-migration.md` §5.3. Linux has no single capture path, so the
transport picks a backend at start:

| backend | observe | inject | requires |
|---|---|---|---|
| X11 | `x11rb` XRecord | XTEST | an X display |
| Wayland | `input-method-v2` (`wayland-client`) | `commit_string` to the compositor | KWin / Sway / Hyprland / GNOME with the protocol |
| evdev | `/dev/input/event*` | `uinput` | the user in the `input` group |
| integrated | IBus/Fcitx5 engine (`zbus`) | text committed by the input method | the user selects the VieKeys input source |

The integrated path is the only one that behaves like a real input method (no
injection, no races with the compositor), and is the reason `wy`/`vn` keyboard
layout independence matters less here than on macOS.

App identity: focused window `app_id` / `WM_CLASS`, or the IBus client name,
normalised to `AppId`.

## Checking it later

```sh
cargo build -p viekeys-linux
```
