#!/usr/bin/env bash
# Verify the installed goKeys.app the way a human would: is it there, is it
# signed, what does it think its permissions are, and does the event tap live.
#
# Run after scripts/install-macos.sh. Read-only with respect to the app; when no
# daemon is running it starts one briefly to read health lines, and when one is
# running it asks that daemon and leaves it alone.
set -uo pipefail

APP="${GOKEYS_APP:-/Applications/goKeys.app}"
BIN="$APP/Contents/MacOS/gokeysd"
UI_BIN="$APP/Contents/MacOS/gokeys-settings"
BUNDLE_ID="com.centopw.gokeys"
FAIL=0

say() { printf '%-28s %s\n' "$1" "$2"; }
ok()  { say "$1" "OK  $2"; }
bad() { say "$1" "FAIL $2"; FAIL=1; }

echo "== installation =="
if [ -d "$APP" ]; then ok "bundle" "$APP"; else bad "bundle" "missing at $APP"; fi
if [ -x "$BIN" ]; then ok "daemon exe" "$BIN"; else bad "daemon exe" "missing or not executable"; fi
if [ -x "$UI_BIN" ]; then ok "window exe" "$UI_BIN"; else bad "window exe" "missing or not executable"; fi

if [ -d "$APP" ]; then
  CDHASH="$(codesign -d --verbose=4 "$APP" 2>&1 | awk -F= '/^CDHash/{print $2; exit}')"
  IDENT="$(codesign -d --verbose=4 "$APP" 2>&1 | awk -F= '/^Authority|^Signature/{print $2; exit}')"
  say "cdhash" "${CDHASH:-none}"
  say "signature" "${IDENT:-ad-hoc}"
  if codesign --verify "$APP" >/dev/null 2>&1; then ok "codesign verify" "valid"; else bad "codesign verify" "invalid"; fi
  PLIST_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist" 2>/dev/null)"
  if [ "$PLIST_ID" = "$BUNDLE_ID" ]; then ok "bundle id" "$PLIST_ID"; else bad "bundle id" "expected $BUNDLE_ID, got $PLIST_ID"; fi
  LSI="$(/usr/libexec/PlistBuddy -c 'Print :LSUIElement' "$APP/Contents/Info.plist" 2>/dev/null)"
  if [ "$LSI" = "true" ]; then ok "menu-bar app" "LSUIElement=true"; else bad "menu-bar app" "LSUIElement=$LSI"; fi
fi

echo
echo "== permissions and status, from the app itself =="
if [ -x "$BIN" ]; then
  OUT="$("$BIN" --check 2>&1)"; RC=$?
  echo "$OUT" | sed 's/^/    /'
  if [ $RC -eq 0 ]; then ok "--check" "exit 0 (Accessibility granted)"; else bad "--check" "exit $RC (Accessibility not granted yet)"; fi
fi

echo
echo "== event tap liveness =="
if [ -x "$BIN" ]; then
  # The daemon holds a single-instance lock, so starting a second `run` next to
  # the user's would exit at once and read as a dead tap. Ask the running daemon
  # with `status` instead, and never stop or replace it: this script only ever
  # starts a daemon when nothing is running, and then it is ours to stop.
  STATUS="$("$BIN" status 2>&1)"
  if printf '%s\n' "$STATUS" | grep -q '^health '; then
    echo "    a daemon is running: asking it, and leaving it alone"
    printf '%s\n' "$STATUS" | sed 's/^/    /'
    HEALTH="$(printf '%s\n' "$STATUS" | awk '/^health/{print $2; exit}')"
    TAP="$(printf '%s\n' "$STATUS" | awk '/^tap /{print $2; exit}')"
    case "$HEALTH" in
      healthy) ok "health" "the running daemon reports healthy" ;;
      degraded) say "health" "degraded — the details are above (a re-arm or a slow key)" ;;
      *) bad "health" "the running daemon reports ${HEALTH:-nothing}" ;;
    esac
    case "$TAP" in
      enabled=true) ok "tap" "enabled in the running daemon" ;;
      *) bad "tap" "the running daemon reports ${TAP:-no tap line}" ;;
    esac
  else
    echo "    no daemon running: starting this build for 8 seconds"
    LOG="$(mktemp)"
    "$BIN" run --verbose >"$LOG" 2>&1 &
    PID=$!
    sleep 8
    kill "$PID" 2>/dev/null || true
    wait "$PID" 2>/dev/null || true
    tail -12 "$LOG" | sed 's/^/    /'
    if grep -qiE "tap .*(enabled|running|reinstalled)|health.*(running|ok)" "$LOG"; then
      ok "tap" "reported alive"
    else
      bad "tap" "no alive heartbeat in the first 8s"
    fi
    if grep -qi "disabled" "$LOG"; then
      say "tap disabled events" "seen (the watchdog must re-arm; check the lines above)"
    fi
    rm -f "$LOG"
  fi
fi

echo
if [ $FAIL -eq 0 ]; then
  echo "VERDICT: installed and healthy."
else
  echo "VERDICT: something above is FAIL — fix that before typing."
  echo "If Accessibility says granted but the tap is dead, the grant belongs to an"
  echo "older signature: tccutil reset Accessibility $BUNDLE_ID, re-grant, re-run."
fi
exit $FAIL
