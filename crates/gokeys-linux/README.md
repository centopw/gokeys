# gokeys-linux

Linux transport for goKeys: `evdev` capture + `uinput` injection as the default
backend, with the IBus/Fcitx5 engine as the documented integrated path.

`docs/03-platform-migration.md` §5.3 is the platform survey. Note where this
crate and that document disagree: §5.3 concludes "do not build an evdev/uinput
backend, IBus engine first", because an evdev backend needs device privileges
and cannot type into a native Wayland client without `uinput`. This slice ships
the evdev backend as the default anyway, because it is the only path that works
on both X11 and Wayland without compositor support, and it ships the IBus
adapter as a skeleton; the README says which is which so nobody has to guess.

## Backends

| backend | observe | inject | requires | status |
|---|---|---|---|---|
| `evdev` + `uinput` | `/dev/input/event*` with `EVIOCGRAB` | a virtual keyboard on `/dev/uinput` | read `/dev/input`, write `/dev/uinput` (the `input` group, or the `uinput` udev rule) | **implemented, default** |
| IBus engine | the input method framework | commits text, no injection | the user selects the goKeys input source | **skeleton** (`src/ibus.rs`, `data/ibus/gokeys.xml`): entry points and XML, no D-Bus server yet |
| Fcitx5 | — | — | a C++ `cdylib` addon | not started; Fcitx5 has no external D-Bus engine protocol |
| X11 XRecord/XTEST, `input-method-v2` | — | — | X display / compositor protocol | not shipped; an evdev grab covers X11 and `input-method-v2` only serves wlroots-family compositors |

`LinuxTransport::with_backend(Backend::Ibus)` fails `start` with the reason
instead of pretending to work.

## The Wayland reality, said plainly

* An evdev grab **cannot type into a Wayland client** unless the process may
  write `/dev/uinput`; without that device the transport can capture and cannot
  deliver, so it reports `Dead` and names the missing grant.
* A grabbed device is invisible to the compositor. Every key the engine does not
  consume is **forwarded** through the same virtual keyboard, or the user loses
  it.
* `uinput` presses *keys*, not text. The injector can therefore only type
  characters the layout has: composed Vietnamese (`ế`, `uố`) is refused by
  `plan` *before* anything is deleted, and the original key passes through. That
  is the honest boundary of this backend, and the reason the IBus/Fcitx5 engine
  is the path that actually works for Vietnamese on Wayland.
* There is no focus API: `foreground_app()` returns `None` (smart switch gets
  its identity from the IBus engine's `FocusIn`, and from nothing at all on the
  evdev path).

## Liveness

A dead reader cannot be dressed up as healthy:

* a device that reports `POLLERR` / `ENODEV` is closed, counted and the device
  set rescanned;
* a reopen after a hotplug is `Degraded(TapReinstalled)` for a minute;
* no openable device at all is `Dead`, never "quiet, so probably fine";
* `EACCES` is `Dead(Permission(Missing))` and the UI can say "add yourself to
  the `input` group".

Not typing is not a failure: on this platform there is no honest way to tell
"nobody typed for two minutes" from "the reader is wedged", so the liveness
signal is the device set plus the last-event timestamp, not silence.

| `LinuxState` | `Health` |
|---|---|
| `Running` | `Healthy` |
| `Reopened` | `Degraded(TapReinstalled)` |
| `NoDevices` | `Dead(PlatformRefused)` |
| `PermissionDenied` | `Dead(Permission(Missing))` |
| `Stopped` | `Dead(NotRunning)` |

## Wiring it

```rust
use gokeys_platform::Transport;
use gokeys_linux::LinuxTransport;

let mut transport = LinuxTransport::new();       // evdev
let injector = transport.injector();             // same virtual keyboard
transport.install_processor(Box::new(processor)); // the processor owns `injector`
transport.start()?;                               // a missing grant is a health state, not an error
```

`LinuxTransport::state()`, `devices()`, `last_event_ms()`, `reopens()`,
`keyboard_error()` and `last_key()` are the observation surface.

## Device access

```sh
sudo usermod -aG input "$USER"     # read /dev/input (log out and back in)
# and either install the udev rule that makes /dev/uinput writable for the
# `input` group, or run the daemon with the rights that own the device
```

Without both, `devices()` is empty or `state()` is `PermissionDenied`, and the
virtual keyboard is missing (`keyboard_error()`).

## Checking it

```sh
cargo test -p gokeys-linux                                   # mapping, plans, liveness, ibus bits
cargo check --target x86_64-unknown-linux-musl -p gokeys-linux  # the /dev paths
cargo clippy --target x86_64-unknown-linux-musl -p gokeys-linux -- -D warnings
```

Off Linux the crate compiles to an honest stub: `start` returns
`TransportError::UnsupportedPlatform`, health is `Dead(NotRunning)`, and the
mapping, plan, liveness and IBus-adapter code is still built and tested on the
host.
