#!/usr/bin/env bash
# Verify the installed VieKeys.app the way a human would: is it there, is it
# signed, what does it think its permissions are, and does the event tap live.
#
# Run after scripts/install-macos.sh. Read-only with respect to the app; it only
# starts the daemon briefly to read health lines.
set -uo pipefail

APP="/Applications/VieKeys.app"
BIN="$APP/Contents/MacOS/viekeysd"
BUNDLE_ID="com.centopw.viekeys"
FAIL=0

say() { printf '%-28s %s\n' "$1" "$2"; }
ok()  { say "$1" "OK  $2"; }
bad() { say "$1" "FAIL $2"; FAIL=1; }

echo "== installation =="
if [ -d "$APP" ]; then ok "bundle" "$APP"; else bad "bundle" "missing at $APP"; fi
if [ -x "$BIN" ]; then ok "executable" "$BIN"; else bad "executable" "missing or not executable"; fi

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
echo "== event tap liveness, 8 seconds =="
if [ -x "$BIN" ]; then
  LOG="$(mktemp)"
  "$BIN" run --verbose >"$LOG" 2>&1 &
  PID=$!
  sleep 8
  kill "$PID" 2>/dev/null || true
  wait "$PID" 2>/dev/null || true
  echo "$LOG" | tail -12 | sed 's/^/    /'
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

echo
if [ $FAIL -eq 0 ]; then
  echo "VERDICT: installed and healthy."
else
  echo "VERDICT: something above is FAIL — fix that before typing."
  echo "If Accessibility says granted but the tap is dead, the grant belongs to an"
  echo "older signature: tccutil reset Accessibility $BUNDLE_ID, re-grant, re-run."
fi
exit $FAIL
