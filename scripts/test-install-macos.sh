#!/usr/bin/env bash
# Prove that scripts/install-macos.sh can never leave the Mac without the app.
#
# It builds nothing and touches nothing outside a temp directory: it copies the
# installer, redirects the two cargo builds and the two binary paths to stubs,
# and runs it several times against a fake target. Each case asserts on the
# files that remain.
#
#   scripts/test-install-macos.sh            # all cases
#   scripts/test-install-macos.sh --keep     # leave the temp tree for inspection
#
# Exit 0 means every case behaved. A non-zero exit names the case that failed.
set -uo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
KEEP=0
for arg in "$@"; do
  case "$arg" in
    --keep) KEEP=1 ;;
    -h | --help) sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/gokeys-install-test.XXXXXX")"
# An isolated home: the installer looks for the login item under
# $HOME/Library/LaunchAgents and would otherwise reach the REAL launchd of the
# person running the tests (bootstrap/kickstart), and their real plist would
# change which restart branch runs.
FAKE_HOME="$WORK/home"
mkdir -p "$FAKE_HOME/Library/LaunchAgents"
export HOME="$FAKE_HOME"
FAIL=0
cleanup() {
  status=$?
  # Failures keep the work directory: the message below points at the logs.
  if [ "$KEEP" = "1" ] || [ "${FAIL:-1}" != "0" ]; then
    echo "kept: $WORK"
  else
    rm -rf "$WORK"
  fi
  exit "$status"
}
trap cleanup EXIT

# --- The one stub for anything that would reach the real system --------------
# One stub `launchctl`, first in PATH, exported ONCE and never removed: a case
# that clears it is how an earlier version ran `launchctl bootout
# gui/<uid>/com.centopw.gokeys.daemon` against the person's own job.
# A guard below can exit(2) before the reporting block below exists, and the
# cleanup trap reads this; unset would abort the trap itself.
FAIL=0
STUB_BIN="$WORK/bin"
mkdir -p "$STUB_BIN"
LAUNCHCTL_STUB="$STUB_BIN/launchctl"
cat >"$LAUNCHCTL_STUB" <<STUB
#!/bin/sh
: "\${GOKEYS_LAUNCHCTL_LOG:?the launchctl stub needs its log}"
case "\$1" in
  bootout | bootstrap | kickstart | print | enable | disable) ;;
  *) echo "launchctl stub: unexpected command \"\$1\"" >&2; exit 64 ;;
esac
printf '%s\n' "\$*" >>"\$GOKEYS_LAUNCHCTL_LOG"
exit 0
STUB
chmod +x "$LAUNCHCTL_STUB"
export GOKEYS_LAUNCHCTL_LOG="$WORK/launchctl.log"
: >"$GOKEYS_LAUNCHCTL_LOG"
export PATH="$STUB_BIN:$PATH"

# Nothing runs a case unless every system-reaching command is the stub. This is
# the guard that makes the incident impossible to repeat: exit 2, before any
# case, if `launchctl` resolves anywhere else.
require_stub() {
  local name="$1" resolved
  resolved="$(command -v "$name" 2>/dev/null || true)"
  if [ "$resolved" != "$STUB_BIN/$name" ]; then
    echo "!! refusing to run: '$name' resolves to '${resolved:-nothing}'," >&2
    echo "!! not to the stub $STUB_BIN/$name (the real one is the person's)" >&2
    exit 2
  fi
}
require_stub launchctl

# pgrep and kill may only ever name processes inside $WORK: the person's own
# goKeys is the one thing a test must never touch, however the pattern is
# written.
only_under_work() {
  case "$1" in
    *"$WORK"*) return 0 ;;
    *)
      echo "!! refusing: '$1' does not name anything under $WORK" >&2
      exit 2
      ;;
  esac
}
wpids() {
  only_under_work "$1"
  pgrep -f "$1" || true
}

wkill() {
  local pid="$1" command
  command="$(ps -o command= -p "$pid" 2>/dev/null || true)"
  case "$command" in
    "") return 0 ;;
    *"$WORK"*) kill "$pid" 2>/dev/null || true ;;
    *)
      echo "!! refusing to kill $pid: $command" >&2
      exit 2
      ;;
  esac
}

# The installer retires the app the rename replaced (VieKeys): its launchd job
# and its bundle. The person's own copy is at /Applications, so every case names
# a copy under $WORK instead; the guard refuses to run otherwise.
OLD_APP="$WORK/old/VieKeys.app"
OLD_LABEL="com.centopw.viekeys.daemon"
export GOKEYS_OLD_APP="$OLD_APP"
only_under_work "$OLD_APP"

# Opening the installed app is the one other system-reaching action: it gets a
# stub that records its arguments, so "goKeys was started" is a fact in a log.
OPEN_STUB="$STUB_BIN/open"
cat >"$OPEN_STUB" <<STUB
#!/bin/sh
printf '%s\n' "\$*" >>"\$GOKEYS_OPEN_LOG"
exit 0
STUB
chmod +x "$OPEN_STUB"
export GOKEYS_OPEN_LOG="$WORK/open.log"
: >"$GOKEYS_OPEN_LOG"
export GOKEYS_OPEN="$OPEN_STUB"
# The polite wait for the old app's processes, short enough for a test.
export GOKEYS_QUIT_STEPS=2

# The old app's bundle id, in a binary Info.plist: the installer must ask
# PlistBuddy for it, and grepping the bytes must not be enough. $2 overrides
# the id, for a bundle that is not the old app.
write_old_info_plist() {
  local app="$1" id="${2:-com.centopw.viekeys}"
  mkdir -p "$app/Contents"
  printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>%s</string></dict></plist>\n' \
    "$id" >"$app/Contents/Info.plist"
  plutil -convert binary1 "$app/Contents/Info.plist" >/dev/null 2>&1 || true
}

# A person who has been using VieKeys: the bundle, its job plist in both places
# the daemon looks, and an empty Trash.
make_old_app() {
  rm -rf "$OLD_APP" "$FAKE_HOME/.Trash"
  mkdir -p "$OLD_APP/Contents/MacOS" "$FAKE_HOME/Library/Application Support/viekeys"
  echo "old app" >"$OLD_APP/marker"
  write_old_info_plist "$OLD_APP"
  printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
    >"$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist"
  printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
    >"$FAKE_HOME/Library/Application Support/viekeys/$OLD_LABEL.plist"
}

# Stub binaries: shell scripts, never a copy of a system binary (a copied
# /bin/sleep is killed by macOS on launch and fills the user's crash log).
# The daemon stub logs its argv, because "restarted without `run`" is exactly
# the bug that turned typing off after an update.
printf '#!/bin/sh\nprintf "%%s\\n" "$*" >>"$GOKEYS_STUB_LOG"\nexit 0\n' \
  >"$STUB_BIN/gokeysd"
chmod +x "$STUB_BIN/gokeysd"
printf '#!/bin/sh\nexit 0\n' >"$STUB_BIN/gokeys-settings"
chmod +x "$STUB_BIN/gokeys-settings"

say() { printf '%-58s %s\n' "$1" "$2"; }
pass() { say "$1" "ok"; }
fail() {
  say "$1" "FAIL $2"
  FAIL=1
}

# The installer, with only its inputs redirected. INTERRUPT_HERE=1 makes it
# stop exactly between the two renames, which is the window this test is about.
CORRUPT=""
make_installer() {
  local target="$1" interrupt="$2"
  cp "$REPO/scripts/install-macos.sh" "$WORK/install.sh"
  python3 - "$WORK/install.sh" "$REPO" "$WORK/bin" "$interrupt" "${CORRUPT:-}" <<'PY'
import sys
path, repo, bins, interrupt, corrupt = sys.argv[1:6]
text = open(path).read()
text = text.replace('REPO="$(cd "$(dirname "$0")/.." && pwd)"', 'REPO="%s"' % repo)
text = text.replace('SETTINGS_BIN="$BIN_DIR/gokeys-settings"', 'SETTINGS_BIN="%s/gokeys-settings"' % bins)
text = text.replace('DAEMON_BIN="$BIN_DIR/gokeysd"', 'DAEMON_BIN="%s/gokeysd"' % bins)
text = text.replace('cargo build $CARGO_PROFILE_FLAG -p gokeys-settings --features tauri-app', 'true')
text = text.replace('cargo build $CARGO_PROFILE_FLAG -p gokeys-daemon', 'true')
if interrupt == "1":
    text = text.replace(
        'if ! mv "$STAGE" "$TARGET_APP"; then',
        'if [ "${INTERRUPT_HERE:-0}" = "1" ]; then echo "!! simulated Ctrl-C"; exit 130; fi\n'
        'if ! mv "$STAGE" "$TARGET_APP"; then',
    )
if corrupt:
    text = text.replace(
        '<key>CFBundleShortVersionString</key><string>${APP_VERSION}</string>',
        '<key>CFBundleShortVersionString</key><string>9.9.9</string>',
    )
open(path, "w").write(text)
PY
}

fresh_target() {
  local app="$1"
  rm -rf "$app"
  mkdir -p "$app"
  echo "previous app" >"$app/marker"
}

# --- 1. a clean install replaces the app ------------------------------------
APP="$WORK/app/goKeys.app"
fresh_target "$APP"
make_installer "$APP" 0
if GOKEYS_APP_PATH="$APP" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/1.log" 2>&1; then
  if [ -x "$APP/Contents/MacOS/gokeysd" ] && [ -x "$APP/Contents/MacOS/gokeys-settings" ]; then
    pass "clean install replaces the bundle"
  else
    fail "clean install replaces the bundle" "binaries missing"
  fi
else
  fail "clean install replaces the bundle" "installer exited non-zero"
fi

# The version comes from Cargo.toml, not a literal.
VERSION="$(awk '
  /^\[workspace\.package\]/ { in_pkg = 1; next }
  /^\[/ { in_pkg = 0 }
  in_pkg && /^[[:space:]]*version[[:space:]]*=/ {
    line = $0; sub(/^[^=]*=[[:space:]]*"/, "", line); sub(/".*$/, "", line); print line; exit
  }' "$REPO/Cargo.toml")"
PLIST_VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' \
  "$APP/Contents/Info.plist" 2>/dev/null || true)"
if [ -n "$VERSION" ] && [ "$PLIST_VERSION" = "$VERSION" ]; then
  pass "bundle version matches Cargo.toml ($VERSION)"
else
  fail "bundle version matches Cargo.toml" "plist '$PLIST_VERSION' vs Cargo.toml '$VERSION'"
fi

# --- 2. interrupted between the two renames: the OLD app must come back -----
fresh_target "$APP"
make_installer "$APP" 1
GOKEYS_APP_PATH="$APP" GOKEYS_ALLOWADHOC=1 INTERRUPT_HERE=1 bash "$WORK/install.sh" \
  >"$WORK/2.log" 2>&1
if [ "$(cat "$APP/marker" 2>/dev/null)" = "previous app" ]; then
  pass "interrupted mid-swap restores the previous app"
else
  fail "interrupted mid-swap restores the previous app" "the app is gone or replaced"
fi
if [ -d "$APP" ] && [ -z "$(ls -A "$WORK/app" | grep -v gokeys-install 2>/dev/null)" ]; then
  true
fi
# No half-installed sibling left behind.
LEFT="$(ls -a "$WORK/app" | grep -E '^\.goKeys\.app\.(new|old|bad)\.' || true)"
if [ -z "$LEFT" ]; then
  pass "interrupted mid-swap leaves no staging copy"
else
  fail "interrupted mid-swap leaves no staging copy" "left: $LEFT"
fi

# --- 3. a new bundle that fails verification is never installed -------------
fresh_target "$APP"
CORRUPT=1
make_installer "$APP" 0
CORRUPT=""
BEFORE="$(cat "$APP/marker")"
if GOKEYS_APP_PATH="$APP" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/3.log" 2>&1; then
  fail "broken new bundle is refused" "installer exited zero"
else
  if [ "$(cat "$APP/marker" 2>/dev/null)" = "$BEFORE" ]; then
    pass "broken new bundle is refused and the old app survives"
  else
    fail "broken new bundle is refused and the old app survives" "the target changed"
  fi
fi
CORRUPT=""

# --- 4. no signing identity, no --ad-hoc: refuse before touching anything ---
fresh_target "$APP"
make_installer "$APP" 0
BEFORE="$(cat "$APP/marker")"
if GOKEYS_APP_PATH="$APP" GOKEYS_SIGN_ID="No Such Identity $$" \
  bash "$WORK/install.sh" >"$WORK/4.log" 2>&1; then
  fail "missing identity refuses the install" "installer exited zero"
else
  if [ "$(cat "$APP/marker" 2>/dev/null)" = "$BEFORE" ] && grep -q "no code-signing identity" "$WORK/4.log"; then
    pass "missing identity refuses before touching the target"
  else
    fail "missing identity refuses before touching the target" "target changed or message missing"
  fi
fi

# --- 7. an update restarts a running daemon WITH `run` ----------------------
# The one case that used to turn typing off: after the swap, the installer
# restarted the daemon with no arguments, and `gokeysd` reads no argument as
# `status` (print and exit). The stub logs what it was started with.
APP2="$WORK/app2/goKeys.app"
rm -rf "$WORK/app2"
mkdir -p "$APP2"
echo "daemon only" >"$APP2/marker"
make_installer "$APP2" 0
STUB_LOG="$WORK/stub-argv.log"
: >"$STUB_LOG"
export GOKEYS_STUB_LOG="$STUB_LOG"
# A real process whose argv0 is the installed daemon path, so the installer's
# exact-path match finds it. `exec -a` inside a tiny shell does that without
# copying any system binary (a copied one is killed by macOS on launch).
cat >"$WORK/run-as.sh" <<'SHIM'
#!/bin/sh
exec -a "$1" /bin/sleep 120
SHIM
chmod +x "$WORK/run-as.sh"
"$WORK/run-as.sh" "$APP2/Contents/MacOS/gokeysd" &
RUNNING=$!
# Wait until the process really carries the daemon's argv0, or the installer's
# exact-path match may run before `exec -a` did and take the wrong branch.
# Anchored exactly as the installer matches it: unanchored, the intermediate
# `/bin/sh run-as.sh <path>` also matches, and the loop would pass before
# `exec -a` gave the process the daemon's argv0.
for _ in 1 2 3 4 5 6 7 8 9 10; do
  wpids "^$APP2/Contents/MacOS/gokeysd" | grep -q . && break
  sleep 0.2
done
sleep 0.3
if GOKEYS_APP_PATH="$APP2" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/7.log" 2>&1; then
  # What did the installer start? It starts the daemon in the background, so
  # give the stub a moment to write its argv (bounded, never a bare sleep).
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    [ -s "$STUB_LOG" ] && break
    sleep 0.2
  done
  ARGS="$(cat "$STUB_LOG" 2>/dev/null | tr '\n' '|')"
  if [ -n "$ARGS" ] && [ "$ARGS" != "|" ]; then
    if printf '%s' "$ARGS" | grep -q 'run'; then
      pass "a running daemon is restarted with 'run' (args: $ARGS)"
    else
      fail "a running daemon is restarted with 'run'" "started with args: $ARGS"
    fi
  else
    # The install refused because the fake daemon did not exit: also correct,
    # but it means this case never reached the restart.
    if grep -q "did not exit" "$WORK/7.log"; then
      pass "a daemon that will not exit blocks the install"
    else
      fail "a running daemon is restarted with 'run'" "the restart branch was not reached"
    fi
  fi
else
  if grep -q "did not exit" "$WORK/7.log"; then
    pass "a daemon that will not exit blocks the install"
  else
    fail "a running daemon is restarted with 'run'" "installer exited non-zero"
  fi
fi
wkill "$RUNNING"
wait "$RUNNING" 2>/dev/null || true
unset GOKEYS_STUB_LOG

# --- 8. with a login item present the restart goes through launchd ----------
# Not through the real launchd: THE stub `launchctl` (first in PATH, checked by
# require_stub) records what it was asked.
APP3="$WORK/app3/goKeys.app"
rm -rf "$WORK/app3"
mkdir -p "$APP3"
echo "daemon only" >"$APP3/marker"
make_installer "$APP3" 0
: >"$GOKEYS_LAUNCHCTL_LOG"
printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
  >"$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist"
: >"$STUB_LOG"
# A daemon of the TARGET is running, so the installer takes its restart branch.
"$WORK/run-as.sh" "$APP3/Contents/MacOS/gokeysd" &
RUNNING3=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
  wpids "^$APP3/Contents/MacOS/gokeysd" | grep -q . && break
  sleep 0.2
done
if PATH="$WORK/bin:$PATH" GOKEYS_APP_PATH="$APP3" GOKEYS_ALLOWADHOC=1 \
  bash "$WORK/install.sh" >"$WORK/8.log" 2>&1; then
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    [ -s "$GOKEYS_LAUNCHCTL_LOG" ] && break
    sleep 0.2
  done
  if grep -qE '^(bootstrap|kickstart) gui/' "$GOKEYS_LAUNCHCTL_LOG"; then
    pass "with a login item the daemon is restarted through launchd"
  else
    fail "with a login item the daemon is restarted through launchd" \
      "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
  fi
  if [ -s "$STUB_LOG" ]; then
    fail "launchd path does not fall back to nohup" "stub ran: $(tr '\n' '|' <"$STUB_LOG")"
  else
    pass "launchd path does not fall back to nohup"
  fi
else
  fail "with a login item the daemon is restarted through launchd" "installer exited non-zero"
fi
wkill "$RUNNING3"
wait "$RUNNING3" 2>/dev/null || true
rm -f "$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist"

# --- 9. uninstall asks the daemon to remove the job, then removes the app ----
APP4="$WORK/app4/goKeys.app"
rm -rf "$WORK/app4"
mkdir -p "$APP4"
make_installer "$APP4" 0
STUB_LOG4="$WORK/stub-argv4.log"
: >"$STUB_LOG4"
# A person's documents, which an uninstall must not touch.
mkdir -p "$FAKE_HOME/Library/Application Support/gokeys"
echo '{"schema_version":1}' >"$FAKE_HOME/Library/Application Support/gokeys/config.json"
if GOKEYS_STUB_LOG="$STUB_LOG4" GOKEYS_APP_PATH="$APP4" GOKEYS_ALLOWADHOC=1 \
  bash "$WORK/install.sh" >"$WORK/9install.log" 2>&1; then
  : >"$STUB_LOG4"
  if GOKEYS_STUB_LOG="$STUB_LOG4" GOKEYS_APP_PATH="$APP4" \
    bash "$WORK/install.sh" --uninstall >"$WORK/9.log" 2>&1; then
    if [ ! -e "$APP4" ]; then
      pass "uninstall removes the bundle"
    else
      fail "uninstall removes the bundle" "still there"
    fi
    if grep -q '^remove-login-item$' "$STUB_LOG4"; then
      pass "uninstall removes the launchd job before the app"
    else
      fail "uninstall removes the launchd job before the app" \
        "the bundle daemon was asked: $(tr '\n' '|' <"$STUB_LOG4")"
    fi
    if [ -f "$FAKE_HOME/Library/Application Support/gokeys/config.json" ]; then
      pass "uninstall keeps the person's settings"
    else
      fail "uninstall keeps the person's settings" "config.json is gone"
    fi
  else
    fail "uninstall removes the bundle" "installer exited non-zero"
  fi
else
  fail "uninstall removes the bundle" "the install before it failed"
fi

# --- 10. uninstall stops copies running from exactly that app path ----------
APP5="$WORK/app5/goKeys.app"
rm -rf "$WORK/app5"
mkdir -p "$APP5"
make_installer "$APP5" 0
if GOKEYS_APP_PATH="$APP5" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
  >"$WORK/10install.log" 2>&1; then
  # Both binaries running *from that path*, with that exact argv0, which is what
  # the installer matches on. Nothing else on this machine is touched.
  "$WORK/run-as.sh" "$APP5/Contents/MacOS/gokeysd" run &
  RUN_DAEMON=$!
  "$WORK/run-as.sh" "$APP5/Contents/MacOS/gokeys-settings" &
  RUN_WINDOW=$!
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    if wpids "^$APP5/Contents/MacOS/gokeysd" | grep -q . &&
      wpids "^$APP5/Contents/MacOS/gokeys-settings" | grep -q .; then
      break
    fi
    sleep 0.2
  done
  if GOKEYS_APP_PATH="$APP5" bash "$WORK/install.sh" --uninstall >"$WORK/10.log" 2>&1; then
    if wpids "^$APP5/Contents/MacOS/gokeysd" | grep -q . ||
      wpids "^$APP5/Contents/MacOS/gokeys-settings" | grep -q .; then
      fail "uninstall stops the copies at the app path" "still running"
    else
      pass "uninstall stops the copies at the app path"
    fi
    if [ ! -e "$APP5" ]; then
      pass "uninstall removes the stopped bundle"
    else
      fail "uninstall removes the stopped bundle" "still there"
    fi
  else
    fail "uninstall stops the copies at the app path" "uninstaller exited non-zero"
  fi
  wkill "$RUN_DAEMON"
  wkill "$RUN_WINDOW"
  wait "$RUN_DAEMON" "$RUN_WINDOW" 2>/dev/null || true
else
  fail "uninstall stops the copies at the app path" "the install before it failed"
fi

# --- 11. a failing remove-login-item falls back to the by-hand removal ------
APP6="$WORK/app6/goKeys.app"
rm -rf "$WORK/app6"
mkdir -p "$APP6"
make_installer "$APP6" 0
if GOKEYS_APP_PATH="$APP6" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
  >"$WORK/11install.log" 2>&1; then
  # The new bundle's daemon refuses: an older build that does not know the
  # command behaves the same. launchctl is the stub that records.
  printf '#!/bin/sh\nexit 1\n' >"$APP6/Contents/MacOS/gokeysd"
  chmod +x "$APP6/Contents/MacOS/gokeysd"
  printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
    >"$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist"
  mkdir -p "$FAKE_HOME/Library/Application Support/gokeys"
  printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
    >"$FAKE_HOME/Library/Application Support/gokeys/com.centopw.gokeys.daemon.plist"
  : >"$GOKEYS_LAUNCHCTL_LOG"
  if PATH="$WORK/bin:$PATH" GOKEYS_APP_PATH="$APP6" \
    bash "$WORK/install.sh" --uninstall >"$WORK/11.log" 2>&1; then
    if [ ! -e "$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist" ] &&
      [ ! -e "$FAKE_HOME/Library/Application Support/gokeys/com.centopw.gokeys.daemon.plist" ]; then
      pass "a failed remove-login-item still removes both plists"
    else
      fail "a failed remove-login-item still removes both plists" "a plist is left"
    fi
    if grep -q '^bootout gui/' "$GOKEYS_LAUNCHCTL_LOG"; then
      pass "the fallback boots the job out"
    else
      fail "the fallback boots the job out" \
        "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
    fi
    if [ ! -e "$APP6" ]; then
      pass "the fallback lets the uninstall finish"
    else
      fail "the fallback lets the uninstall finish" "the app is still there"
    fi
  else
    fail "a failed remove-login-item still removes both plists" "uninstaller exited non-zero"
  fi
else
  fail "a failed remove-login-item still removes both plists" "the install before it failed"
fi

# --- 12. a plist that cannot be removed keeps the app and fails ------------
APP7="$WORK/app7/goKeys.app"
rm -rf "$WORK/app7"
mkdir -p "$APP7"
make_installer "$APP7" 0
if GOKEYS_APP_PATH="$APP7" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
  >"$WORK/12install.log" 2>&1; then
  printf '#!/bin/sh\nexit 1\n' >"$APP7/Contents/MacOS/gokeysd"
  chmod +x "$APP7/Contents/MacOS/gokeysd"
  AGENT_DIR="$FAKE_HOME/Library/LaunchAgents"
  printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
    >"$AGENT_DIR/com.centopw.gokeys.daemon.plist"
  # The directory cannot be written, so `rm -f` inside it fails for a non-root
  # user and the plist really stays.
  chmod 500 "$AGENT_DIR"
  STATUS=0
  PATH="$WORK/bin:$PATH" GOKEYS_APP_PATH="$APP7" \
    bash "$WORK/install.sh" --uninstall >"$WORK/12.log" 2>&1 || STATUS=$?
  chmod 755 "$AGENT_DIR"
  if [ "$STATUS" != "0" ]; then
    pass "a plist that cannot be removed fails the uninstall"
  else
    fail "a plist that cannot be removed fails the uninstall" "exit code was 0"
  fi
  if [ -e "$APP7" ]; then
    pass "and the app is kept, so no job starts a missing binary"
  else
    fail "and the app is kept, so no job starts a missing binary" "the app was deleted"
  fi
  # The person has to be told why, not left with rm's own message (a bare
  # `rm -f` failure used to end the script there): this is the sentence.
  if grep -q "was kept" "$WORK/12.log"; then
    pass "and says why the app was kept"
  else
    fail "and says why the app was kept" \
      "log: $(tr '\n' '|' <"$WORK/12.log")"
  fi
  rm -f "$AGENT_DIR/com.centopw.gokeys.daemon.plist"
else
  fail "a plist that cannot be removed fails the uninstall" "the install before it failed"
fi

# --- 12b. a copy that will not stop keeps the app as well -------------------
# Item 5 of #203: deleting the bundle under a live daemon leaves it holding the
# tap with no app to grant it to, so this case is the same shape as 12.
APP9="$WORK/app9/goKeys.app"
rm -rf "$WORK/app9"
mkdir -p "$APP9"
make_installer "$APP9" 0
if GOKEYS_APP_PATH="$APP9" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
  >"$WORK/12binstall.log" 2>&1; then
  # A "daemon" at that exact path that ignores SIGTERM: /bin/sleep in a shell
  # that traps TERM (the disposition survives `exec`), so the installer's 5 s
  # wait times out. `remove-login-item` answers at once and refuses, so the
  # uninstall is not left waiting for the sleep itself.
  cat >"$WORK/stubborn.sh" <<'SHIM'
#!/bin/sh
if [ "$1" = "remove-login-item" ]; then exit 1; fi
trap '' TERM
exec -a "$0" /bin/sleep 60
SHIM
  chmod +x "$WORK/stubborn.sh"
  cp "$WORK/stubborn.sh" "$APP9/Contents/MacOS/gokeysd"
  "$APP9/Contents/MacOS/gokeysd" &
  STUBBORN=$!
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    wpids "^$APP9/Contents/MacOS/gokeysd" | grep -q . && break
    sleep 0.2
  done
  STATUS=0
  GOKEYS_APP_PATH="$APP9" bash "$WORK/install.sh" --uninstall >"$WORK/12b.log" 2>&1 || STATUS=$?
  if [ "$STATUS" != "0" ]; then
    pass "a copy that will not stop fails the uninstall"
  else
    fail "a copy that will not stop fails the uninstall" "exit code was 0"
  fi
  if [ -e "$APP9" ]; then
    pass "and the app is kept while that copy runs"
  else
    fail "and the app is kept while that copy runs" "the app was deleted"
  fi
  kill -9 "$STUBBORN" 2>/dev/null || true
  wait "$STUBBORN" 2>/dev/null || true
else
  fail "a copy that will not stop fails the uninstall" "the install before it failed"
fi

# --- 13. the restart finds the job in goKeys' own folder -------------------
APP8="$WORK/app8/goKeys.app"
rm -rf "$WORK/app8"
mkdir -p "$APP8"
make_installer "$APP8" 0
: >"$GOKEYS_LAUNCHCTL_LOG"
# The setting is off: the plist is in the support folder, not LaunchAgents.
rm -f "$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist"
mkdir -p "$FAKE_HOME/Library/Application Support/gokeys"
SUPPORT_PLIST="$FAKE_HOME/Library/Application Support/gokeys/com.centopw.gokeys.daemon.plist"
printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' >"$SUPPORT_PLIST"
"$WORK/run-as.sh" "$APP8/Contents/MacOS/gokeysd" &
RUNNING8=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
  wpids "^$APP8/Contents/MacOS/gokeysd" | grep -q . && break
  sleep 0.2
done
if PATH="$WORK/bin:$PATH" GOKEYS_APP_PATH="$APP8" GOKEYS_ALLOWADHOC=1 \
  bash "$WORK/install.sh" >"$WORK/13.log" 2>&1; then
  if grep -qF "bootstrap gui/$(id -u) $SUPPORT_PLIST" "$GOKEYS_LAUNCHCTL_LOG"; then
    pass "the restart finds the job in goKeys' own folder"
  else
    fail "the restart finds the job in goKeys' own folder" \
      "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
  fi
else
  fail "the restart finds the job in goKeys' own folder" "installer exited non-zero"
fi
wkill "$RUNNING8"
wait "$RUNNING8" 2>/dev/null || true
rm -f "$SUPPORT_PLIST"

# --- 12. the old app and its job are retired after the new app is verified ---
APP9="$WORK/app9/goKeys.app"
rm -rf "$WORK/app9"
mkdir -p "$APP9"
echo "previous app" >"$APP9/marker"
make_installer "$APP9" 0
make_old_app
: >"$GOKEYS_LAUNCHCTL_LOG"
if GOKEYS_APP_PATH="$APP9" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/12.log" 2>&1; then
  if [ -e "$OLD_APP" ]; then
    fail "the old app is moved to the Trash" "still at $OLD_APP"
  elif [ "$(cat "$FAKE_HOME/.Trash/VieKeys.app/marker" 2>/dev/null)" = "old app" ]; then
    pass "the old app is moved to the Trash, whole"
  else
    fail "the old app is moved to the Trash" "no VieKeys.app in the Trash"
  fi
  if grep -qE "^bootout gui/[0-9]+/${OLD_LABEL}$" "$GOKEYS_LAUNCHCTL_LOG"; then
    pass "the old launchd job is stopped"
  else
    fail "the old launchd job is stopped" \
      "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
  fi
  if [ -e "$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist" ] ||
    [ -e "$FAKE_HOME/Library/Application Support/viekeys/$OLD_LABEL.plist" ]; then
    fail "the old job's plists are gone" "one is still there"
  else
    pass "the old job's plists are gone"
  fi
  # The order the spec asks for: retire only after the NEW app is in place and
  # verified. Line numbers, because a message that only appears is not enough.
  VERIFIED_AT="$(grep -n -F "==> verifying $APP9" "$WORK/12.log" | tail -1 | cut -d: -f1)"
  RETIRED_AT="$(grep -n -F "==> retiring the old app" "$WORK/12.log" | cut -d: -f1)"
  if [ -n "$VERIFIED_AT" ] && [ -n "$RETIRED_AT" ] && [ "$RETIRED_AT" -gt "$VERIFIED_AT" ]; then
    pass "the old app is retired after the new one is verified"
  else
    fail "the old app is retired after the new one is verified" \
      "verify line ${VERIFIED_AT:-none}, retire line ${RETIRED_AT:-none}"
  fi
else
  fail "the old app is retired after the new one is verified" "installer exited non-zero"
fi

# --- 13. a refused install never touches the old app or its job -------------
fresh_target "$APP9"
make_old_app
: >"$GOKEYS_OPEN_LOG"
OMARK="$(cat "$OLD_APP/marker")"
CORRUPT=1
make_installer "$APP9" 0
CORRUPT=""
: >"$GOKEYS_LAUNCHCTL_LOG"
if GOKEYS_APP_PATH="$APP9" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/13.log" 2>&1; then
  fail "a refused install leaves the old app alone" "installer exited zero"
else
  if [ "$(cat "$OLD_APP/marker" 2>/dev/null)" = "$OMARK" ] &&
    [ -e "$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist" ]; then
    pass "a refused install leaves the old app and its job alone"
  else
    fail "a refused install leaves the old app and its job alone" "the old app or job changed"
  fi
  if grep -q "$OLD_LABEL" "$GOKEYS_LAUNCHCTL_LOG"; then
    fail "a refused install does not stop the old job" \
      "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
  else
    pass "a refused install does not stop the old job"
  fi
  if [ -s "$GOKEYS_OPEN_LOG" ]; then
    fail "a refused install starts nothing" "opened: $(tr '\n' '|' <"$GOKEYS_OPEN_LOG")"
  else
    pass "a refused install starts nothing"
  fi
  if [ -e "$FAKE_HOME/.Trash/VieKeys.app" ]; then
    fail "a refused install moves nothing to the Trash" "VieKeys.app is in the Trash"
  fi
fi
rm -rf "$OLD_APP" "$FAKE_HOME/.Trash" "$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist" \
  "$FAKE_HOME/Library/Application Support/viekeys"

# --- 14. a running old engine is asked to quit before its app is moved ------
APP10="$WORK/app10/goKeys.app"
rm -rf "$WORK/app10"
mkdir -p "$APP10"
echo "previous app" >"$APP10/marker"
make_installer "$APP10" 0
make_old_app
: >"$GOKEYS_LAUNCHCTL_LOG"
: >"$GOKEYS_OPEN_LOG"
# The engine started by opening the app: its argv0 is inside the old bundle,
# which is how the installer finds it.
"$WORK/run-as.sh" "$OLD_APP/Contents/MacOS/viekeysd" run &
OLD_ENGINE=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
  wpids "^$OLD_APP/Contents/MacOS/viekeysd" | grep -q . && break
  sleep 0.2
done
if wpids "^$OLD_APP/Contents/MacOS/viekeysd" | grep -q .; then
  if GOKEYS_APP_PATH="$APP10" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/14.log" 2>&1; then
    if wpids "^$OLD_APP/Contents/MacOS/viekeysd" | grep -q .; then
      fail "a running old engine is stopped" "still running"
    else
      pass "a running old engine is stopped"
    fi
    QUIT_AT="$(grep -n -F "quitting copies of" "$WORK/14.log" | head -1 | cut -d: -f1)"
    MOVED_AT="$(grep -n -F "moved $OLD_APP" "$WORK/14.log" | head -1 | cut -d: -f1)"
    if [ -n "$QUIT_AT" ] && [ -n "$MOVED_AT" ] && [ "$QUIT_AT" -lt "$MOVED_AT" ]; then
      pass "the engine is stopped before the app moves"
    else
      fail "the engine is stopped before the app moves" \
        "quit line ${QUIT_AT:-none}, moved line ${MOVED_AT:-none}"
    fi
    if [ -e "$OLD_APP" ]; then
      fail "the stopped app is moved to the Trash" "still at $OLD_APP"
    else
      pass "the stopped app is moved to the Trash"
    fi
    if grep -qF -- "-a $APP10" "$GOKEYS_OPEN_LOG"; then
      pass "goKeys starts in the old app's place"
    else
      fail "goKeys starts in the old app's place" \
        "opened: $(tr '\n' '|' <"$GOKEYS_OPEN_LOG")"
    fi
  else
    fail "a running old engine is stopped" "installer exited non-zero"
  fi
else
  fail "a running old engine is stopped" "the stand-in engine never started"
fi
wkill "$OLD_ENGINE"
kill -9 "$OLD_ENGINE" 2>/dev/null || true
wait "$OLD_ENGINE" 2>/dev/null || true

# --- 15. an old engine that will not quit keeps its app and starts nothing --
rm -rf "$OLD_APP" "$FAKE_HOME/.Trash"
mkdir -p "$OLD_APP"
echo "old app" >"$OLD_APP/marker"
write_old_info_plist "$OLD_APP"
# Ignores SIGTERM and shows the old path as its own argv0, like a stuck engine.
# `trap ''` survives `exec`: the ignored disposition is inherited, so the sleep
# below cannot be asked to stop, and the argv0 is the bundle's own path.
cat >"$WORK/ignore-term.sh" <<'SHIM'
#!/bin/sh
trap '' TERM
exec -a "$1" /bin/sleep 120
SHIM
chmod +x "$WORK/ignore-term.sh"
"$WORK/ignore-term.sh" "$OLD_APP/Contents/MacOS/viekeysd" &
STUBBORN=$!
for _ in 1 2 3 4 5 6 7 8 9 10; do
  wpids "^$OLD_APP/Contents/MacOS/viekeysd" | grep -q . && break
  sleep 0.2
done
: >"$GOKEYS_OPEN_LOG"
if GOKEYS_APP_PATH="$APP10" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/15.log" 2>&1; then
  if [ -e "$OLD_APP/marker" ]; then
    pass "an engine that will not quit keeps its app"
  else
    fail "an engine that will not quit keeps its app" "the app was moved anyway"
  fi
  if [ -s "$GOKEYS_OPEN_LOG" ]; then
    fail "nothing starts while the old engine still runs" \
      "opened: $(tr '\n' '|' <"$GOKEYS_OPEN_LOG")"
  else
    pass "nothing starts while the old engine still runs"
  fi
else
  fail "an engine that will not quit keeps its app" "installer exited non-zero"
fi
kill -9 "$STUBBORN" 2>/dev/null || true
wait "$STUBBORN" 2>/dev/null || true
rm -rf "$OLD_APP" "$FAKE_HOME/.Trash"

# --- 16. the old login item on: goKeys starts through launchd ---------------
APP11="$WORK/app11/goKeys.app"
rm -rf "$WORK/app11"
mkdir -p "$APP11"
echo "previous app" >"$APP11/marker"
make_installer "$APP11" 0
rm -rf "$OLD_APP" "$FAKE_HOME/.Trash"
mkdir -p "$OLD_APP"
echo "old app" >"$OLD_APP/marker"
write_old_info_plist "$OLD_APP"
printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
  >"$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist"
printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' \
  >"$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist"
: >"$GOKEYS_LAUNCHCTL_LOG"
: >"$GOKEYS_OPEN_LOG"
if GOKEYS_APP_PATH="$APP11" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/16.log" 2>&1; then
  if grep -qE "^bootstrap gui/[0-9]+ .*com\.centopw\.gokeys\.daemon\.plist" "$GOKEYS_LAUNCHCTL_LOG"; then
    pass "with the login item on, goKeys starts through launchd"
  else
    fail "with the login item on, goKeys starts through launchd" \
      "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
  fi
  if [ -s "$GOKEYS_OPEN_LOG" ]; then
    fail "launchd start does not open the app as a fallback" \
      "opened: $(tr '\n' '|' <"$GOKEYS_OPEN_LOG")"
  else
    pass "launchd start does not open the app as a fallback"
  fi
else
  fail "with the login item on, goKeys starts through launchd" "installer exited non-zero"
fi
rm -f "$FAKE_HOME/Library/LaunchAgents/com.centopw.gokeys.daemon.plist"
rm -rf "$OLD_APP" "$FAKE_HOME/.Trash" "$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist"

# --- 17. a bundle at the old path that is not the old app is never trashed ---
# The path is not the proof: the bundle id is. A stranger's app sitting where
# VieKeys used to be stays where it is, with a warning, and the install is good.
APP13="$WORK/app13/goKeys.app"
rm -rf "$WORK/app13"
mkdir -p "$APP13"
echo "previous app" >"$APP13/marker"
make_installer "$APP13" 0
make_old_app
write_old_info_plist "$OLD_APP" com.stranger.other
: >"$GOKEYS_LAUNCHCTL_LOG"
STATUS=0
GOKEYS_APP_PATH="$APP13" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
  >"$WORK/18.log" 2>"$WORK/18.err" || STATUS=$?
if [ "$STATUS" = "0" ] && [ -e "$OLD_APP/marker" ] &&
  [ ! -e "$FAKE_HOME/.Trash/VieKeys.app" ]; then
  pass "a bundle that is not the old app is kept, not trashed"
else
  fail "a bundle that is not the old app is kept, not trashed" \
    "exit ${STATUS}, trash: $(ls "$FAKE_HOME/.Trash" 2>/dev/null | tr '\n' ' ')"
fi
if grep -qF "kept $OLD_APP" "$WORK/18.err" && grep -q 'not the old app' "$WORK/18.err"; then
  pass "and the skipped move is a warning on stderr"
else
  fail "and the skipped move is a warning on stderr" \
    "stderr: $(tr '\n' '|' <"$WORK/18.err")"
fi
# The job is keyed by the old label, never by a path, so it is still retired.
if grep -qE "^bootout gui/[0-9]+/${OLD_LABEL}$" "$GOKEYS_LAUNCHCTL_LOG" &&
  [ ! -e "$FAKE_HOME/Library/LaunchAgents/$OLD_LABEL.plist" ]; then
  pass "the old label's job is still retired"
else
  fail "the old label's job is still retired" \
    "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
fi

# No Info.plist at all: not the old app either, and kept for the same reason.
make_old_app
rm -f "$OLD_APP/Contents/Info.plist"
: >"$GOKEYS_LAUNCHCTL_LOG"
STATUS=0
GOKEYS_APP_PATH="$APP13" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
  >"$WORK/18b.log" 2>"$WORK/18b.err" || STATUS=$?
if [ "$STATUS" = "0" ] && [ -e "$OLD_APP/marker" ] &&
  [ ! -e "$FAKE_HOME/.Trash/VieKeys.app" ]; then
  pass "a bundle without a readable Info.plist is kept"
else
  fail "a bundle without a readable Info.plist is kept" "exit ${STATUS}"
fi
if grep -qF "kept $OLD_APP" "$WORK/18b.err"; then
  pass "and says so on stderr"
else
  fail "and says so on stderr" "stderr: $(tr '\n' '|' <"$WORK/18b.err")"
fi

# --- 18. GOKEYS_OLD_APP naming the installed app is never trashed -----------
# The two names resolve to one path; the installer must warn once, keep goKeys
# and still exit 0. A realpath that fails forces the normalised-string compare,
# and the trailing slash is what that comparison has to absorb.
APP14="$WORK/app14/goKeys.app"
rm -rf "$WORK/app14"
mkdir -p "$APP14"
echo "previous app" >"$APP14/marker"
make_installer "$APP14" 0
make_old_app
mkdir -p "$WORK/no-realpath"
printf '#!/bin/sh\nexit 1\n' >"$WORK/no-realpath/realpath"
chmod +x "$WORK/no-realpath/realpath"
: >"$GOKEYS_LAUNCHCTL_LOG"
STATUS=0
PATH="$WORK/no-realpath:$PATH" GOKEYS_OLD_APP="$APP14/" GOKEYS_APP_PATH="$APP14" \
  GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" >"$WORK/19.log" 2>"$WORK/19.err" || STATUS=$?
if [ "$STATUS" = "0" ] && [ -x "$APP14/Contents/MacOS/gokeysd" ]; then
  pass "GOKEYS_OLD_APP naming the new app leaves the install good"
else
  fail "GOKEYS_OLD_APP naming the new app leaves the install good" "exit ${STATUS}"
fi
if [ ! -e "$FAKE_HOME/.Trash/goKeys.app" ] && [ ! -e "$FAKE_HOME/.Trash/VieKeys.app" ]; then
  pass "and the app it names is not in the Trash"
else
  fail "and the app it names is not in the Trash" \
    "trash: $(ls "$FAKE_HOME/.Trash" 2>/dev/null | tr '\n' ' ')"
fi
WARNINGS="$(grep -cF "GOKEYS_OLD_APP names the app goKeys just installed" "$WORK/19.err" || true)"
if [ "$WARNINGS" = "1" ]; then
  pass "and warns once on stderr"
else
  fail "and warns once on stderr" \
    "${WARNINGS:-0} warning(s): $(tr '\n' '|' <"$WORK/19.err")"
fi
if grep -q "$OLD_LABEL" "$GOKEYS_LAUNCHCTL_LOG"; then
  fail "and retires nothing, not even the old job" \
    "launchctl saw: $(tr '\n' '|' <"$GOKEYS_LAUNCHCTL_LOG")"
else
  pass "and retires nothing, not even the old job"
fi

# --- 20. a stale daemon.lock never names a process to kill ------------------
# The old engine writes its pid into viekeys/daemon.lock and never deletes the
# file; after a reboot that number can belong to something else. The installer
# must not act on the lock at all: an unrelated process whose pid happens to be
# in it survives, and the old app is still retired (`verifier #289`).
APP14="$WORK/app14/goKeys.app"
rm -rf "$WORK/app14"
mkdir -p "$APP14"
echo "previous app" >"$APP14/marker"
make_installer "$APP14" 0
make_old_app
LOCK="$FAKE_HOME/Library/Application Support/viekeys/daemon.lock"
sleep 60 &
UNRELATED=$!
printf '%s\n' "$UNRELATED" >"$LOCK"
if [ -n "$UNRELATED" ] && kill -0 "$UNRELATED" 2>/dev/null; then
  : >"$GOKEYS_OPEN_LOG"
  if GOKEYS_APP_PATH="$APP14" GOKEYS_ALLOWADHOC=1 bash "$WORK/install.sh" \
    >"$WORK/20.log" 2>&1; then
    if kill -0 "$UNRELATED" 2>/dev/null; then
      pass "a pid named in a stale lock is never killed"
    else
      fail "a pid named in a stale lock is never killed" "the unrelated process was killed"
    fi
    if [ ! -e "$OLD_APP" ]; then
      pass "and the old app is still retired"
    else
      fail "and the old app is still retired" "still at $OLD_APP"
    fi
  else
    fail "a pid named in a stale lock is never killed" "installer exited non-zero"
  fi
else
  fail "a pid named in a stale lock is never killed" "the probe process did not start"
fi
kill "$UNRELATED" 2>/dev/null || true
rm -f "$LOCK"

echo
if [ "$FAIL" = "0" ]; then
  echo "installer: all cases behaved."
else
  echo "installer: at least one case failed (logs in $WORK)."
fi
exit "$FAIL"
