#!/usr/bin/env bash
# Prove that scripts/verify-macos.sh reports a healthy install correctly with a
# daemon already running, and never starts a second one.
#
# The bug this pins down (#74): the verifier started `gokeysd run --verbose`
# next to the user's daemon. The daemon holds a single-instance lock, so that
# copy exited at once and the verifier called a healthy install dead.
#
# It builds nothing and touches nothing outside a temp directory: a fake app
# bundle, a daemon stub that answers `status` from the environment, and a copy
# of the verifier with the code-signature check stubbed out. No real tap, no
# real daemon.
#
#   scripts/test-verify-macos.sh            # all cases
#   scripts/test-verify-macos.sh --keep     # leave the temp tree
#
# Exit 0 means every case behaved; otherwise the failing case is named.
set -uo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
KEEP=0
for arg in "$@"; do
  case "$arg" in
    --keep) KEEP=1 ;;
    -h | --help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/gokeys-verify-test.XXXXXX")"
cleanup() {
  status=$?
  if [ "$KEEP" = "1" ]; then
    echo "kept: $WORK"
  else
    rm -rf "$WORK"
  fi
  exit "$status"
}
trap cleanup EXIT

APP="$WORK/goKeys.app"
mkdir -p "$APP/Contents/MacOS"
cat >"$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.centopw.gokeys</string>
  <key>CFBundleShortVersionString</key><string>0.0.0-test</string>
  <key>LSUIElement</key><true/>
</dict>
</plist>
PLIST

# The daemon stub: `status` answers from the environment, `run` logs its argv
# and then sleeps so the verifier has something to kill.
cat >"$APP/Contents/MacOS/gokeysd" <<'STUB'
#!/bin/sh
: "${GOKEYS_STUB_LOG:?}"
printf '%s\n' "$*" >>"$GOKEYS_STUB_LOG"
case "$1" in
  --check)
    echo "accessibility      granted"
    exit 0
    ;;
  status)
    if [ "${GOKEYS_STUB_RUNNING:-0}" = "1" ]; then
      printf 'health      %s\n' "${GOKEYS_STUB_HEALTH:-healthy}"
      echo "permission  granted"
      echo "method      Telex"
      printf 'tap         enabled=%s generation=3 rearms=0\n' "${GOKEYS_STUB_TAP:-true}"
      exit 0
    fi
    echo "daemon      not running (/tmp/gokeys-test.sock: No such file or directory)"
    exit 0
    ;;
  run)
    echo "tap enabled on the HID tap"
    echo "health running"
    exec sleep 60
    ;;
esac
exit 0
STUB
chmod +x "$APP/Contents/MacOS/gokeysd"
printf '#!/bin/sh\nexit 0\n' >"$APP/Contents/MacOS/gokeys-settings"
chmod +x "$APP/Contents/MacOS/gokeys-settings"

# The verifier, with only the signature check redirected: the stub bundle is not
# signed, and that check has its own installer test.
VERIFY="$WORK/verify.sh"
cp "$REPO/scripts/verify-macos.sh" "$VERIFY"
python3 - "$VERIFY" <<'PY'
import sys

path = sys.argv[1]
text = open(path).read()
signed = 'if codesign --verify "$APP" >/dev/null 2>&1; then ok "codesign verify" "valid"; else bad "codesign verify" "invalid"; fi'
if signed not in text:
    sys.exit("the signature check moved; update this harness")
text = text.replace(signed, 'ok "codesign verify" "valid (stubbed)"')
open(path, "w").write(text)
PY

FAIL=0
say() { printf '%-58s %s\n' "$1" "$2"; }
pass() { say "$1" "ok"; }
fail() {
  say "$1" "FAIL $2"
  FAIL=1
}

run_case() {
  local name="$1" running="$2" health="$3" tap="$4"
  local log="$WORK/$name.daemon"
  : >"$log"
  GOKEYS_APP="$APP" \
    GOKEYS_STUB_LOG="$log" \
    GOKEYS_STUB_RUNNING="$running" \
    GOKEYS_STUB_HEALTH="$health" \
    GOKEYS_STUB_TAP="$tap" \
    "$VERIFY" >"$WORK/$name.out" 2>&1
  echo "$?" >"$WORK/$name.rc"
}

# 1. No daemon: the verifier starts this build, watches it, and stops only that.
run_case "no-daemon" 0 healthy true
if [ "$(cat "$WORK/no-daemon.rc")" = "0" ] &&
  grep -q '^run --verbose$' "$WORK/no-daemon.daemon" &&
  grep -q 'reported alive' "$WORK/no-daemon.out"; then
  pass "no daemon: starts one, sees the tap, exits 0"
else
  fail "no daemon" "see $WORK/no-daemon.out"
fi

# 2. The user's daemon answers: ask it, do not start anything, do not fail it.
run_case "running" 1 healthy true
if [ "$(cat "$WORK/running.rc")" = "0" ] &&
  ! grep -q '^run' "$WORK/running.daemon" &&
  grep -q 'enabled in the running daemon' "$WORK/running.out" &&
  grep -q 'reports healthy' "$WORK/running.out"; then
  pass "daemon running: asks it, starts nothing, exits 0"
else
  fail "daemon running" "see $WORK/running.out"
fi

# 3. A dead daemon still fails the verdict, without being replaced either.
run_case "dead" 1 dead true
if [ "$(cat "$WORK/dead.rc")" != "0" ] &&
  ! grep -q '^run' "$WORK/dead.daemon" &&
  grep -q 'FAIL' "$WORK/dead.out"; then
  pass "dead daemon: reported, not replaced, exits 1"
else
  fail "dead daemon" "see $WORK/dead.out"
fi

# 4. A running daemon with its tap disabled is a failure, not a pass.
run_case "tap-off" 1 healthy false
if [ "$(cat "$WORK/tap-off.rc")" != "0" ] &&
  ! grep -q '^run' "$WORK/tap-off.daemon" &&
  grep -q 'FAIL' "$WORK/tap-off.out"; then
  pass "tap disabled: reported, not restarted, exits 1"
else
  fail "tap disabled" "see $WORK/tap-off.out"
fi

if [ "$FAIL" = "0" ]; then
  echo "verifier: all cases behaved."
else
  echo "verifier: at least one case failed (logs in $WORK)."
fi
exit "$FAIL"
