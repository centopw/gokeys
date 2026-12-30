#!/usr/bin/env bash
# Build the settings window with the Tauri shell on and run it in the
# foreground, so the app's own log lines stay in this terminal.
#
# The shell is a feature (`tauri-app`) and it is off by default, which is what
# keeps `cargo build --workspace` green on a machine without a display or the
# platform webview headers. This is the only script that turns it on.
#
# The window needs no system permission of any kind: if something goes wrong it
# will be in the log below, not in Privacy & Security.
set -euo pipefail
cd "$(dirname "$0")/.."

echo "gokeys: building gokeys-settings with --features tauri-app"
exec cargo run -p gokeys-settings --features tauri-app "$@"
