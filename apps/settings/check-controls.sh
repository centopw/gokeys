#!/bin/bash
# The dropdown and the tip, on their own: a demo page rendered in headless
# Chrome at the window's size and the panel's, light and dark, plus a reduced
# motion render. The probe drives each behaviour and reports one check per rule.
#
# Usage: apps/settings/check-controls.sh [--keep] [--shots DIR] [--prove]
#   --keep        keep the renders in a temp dir
#   --shots DIR   also save the screenshots under DIR
#   --prove       break one thing at a time and show each check going red
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
SETTINGS="$ROOT/apps/settings"
UI="$SETTINGS/ui"
CHECKS="$SETTINGS/checks"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
if [ ! -x "$CHROME" ]; then
  echo "check-controls: Chrome is not at $CHROME" >&2
  exit 2
fi
if ! command -v node >/dev/null 2>&1; then
  echo "check-controls: node is missing (the hover check drives Chrome itself)" >&2
  exit 2
fi

KEEP=0
SHOTS=""
PROVE=0
MUTANT=""
JOB=""
QUIET=0
while [ $# -gt 0 ]; do
  case "$1" in
    --keep) KEEP=1 ;;
    --shots) shift; SHOTS=${1:-} ;;
    --prove) PROVE=1 ;;
    --mutant) shift; MUTANT=${1:-} ;;
    --job) shift; JOB=${1:-} ;;
    --quiet) QUIET=1 ;;
    *) echo "check-controls: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done

# each mutant, the check it must turn red, and the render that shows it.
MUTANTS="
static:static:window-light
aria:aria:window-light
open-down:mouse:window-light
press-drag:mouse:window-light
click-away:mouse:window-light
second-click:mouse:window-light
hover:hover:window-light
button:buttons:window-light
keys:keys:window-light
typeahead:typeahead:window-light
typeahead-rank:typeahead-rank:window-light
change:change:window-light
repaint:repaint:window-light
repaint-scroll:repaint-scroll:window-light
command:command:window-light
clamp:clamp:window-light
align:align:window-light
needroom:needroom:window-light
needroom-amount:needroom-amount:window-light
hover-css:hover:window-light
needroom-layout:needroom-amount:window-light
search:search:window-light
scroll:scroll:window-light
tip-delay:tip-show:window-light
tip-hide:tip-hide:window-light
tip-repaint:tip-repaint:window-light
tip-sweep:tip-sweep:window-light
tip-next:tip-next:window-light
tip-next-wait:tip-next:window-light
value-normal:repaint-scroll:window-light
tip-desc:tip-shape:window-light
tip-clamp:tip-shape:window-light
motion:motion:window-light
reduced:motion:reduced
art-mark:art-pages:window-light
art-motion:art-motion:window-light
art-shared:art-motion:window-light
art-props:art-props:window-light
art-wake:art-wake:window-light
art-focus:art-focus:window-light
art-focus-input:art-focus:window-light
art-focus-face:art-focus:window-light
art-focus-pick:art-focus:window-light
hover-caps:hover:window-light
art-typing-redraw:art-update:window-light
art-keyhole-stale:art-update:window-light
art-switch-halo:art-focus:window-light
art-row-radius:art-focus:window-light
art-row-ring:support-coffee:window-light
art-update-word:art-update:window-light
art-update-play:art-update:window-light
art-update-inplace:art-update:window-light
art-typing-method:art-update:window-light
art-lag:art-motion:window-light
support-cup-tab:support-coffee:window-light
art-reduced:art-motion:reduced
support-list:support-list:window-light
support-open:support-open:window-light
support-coffee:support-coffee:window-light
support-reaction:support-reaction:window-light
menu-size:menu-size:window-light
menu-option:menu-size:window-light
menu-gap:menu-size:window-light
menu-clear:clamp:window-light
menu-stale:menu-size:window-light
tip-stale:scroll:window-light
"

if [ "$PROVE" -eq 1 ]; then
  FAILED=0
  COUNT=0
  for row in $MUTANTS; do
    IFS=: read -r mutant check job <<< "$row"
    COUNT=$((COUNT + 1))
    if out=$(bash "$SETTINGS/check-controls.sh" --mutant "$mutant" --job "$job" --quiet); then
      echo "MISS $mutant: $check stayed green"
      echo "$out" | sed 's/^/  /'
      FAILED=1
    elif echo "$out" | grep -q -- "- $check :"; then
      echo "red  $check  via $mutant"
    else
      echo "MISS $mutant: expected $check, saw"
      echo "$out" | sed 's/^/  /'
      FAILED=1
    fi
  done
  if [ "$FAILED" -eq 0 ]; then
    echo "check-controls: every check went red once ($COUNT mutations)"
  else
    echo "check-controls: $FAILED mutation(s) did not prove their check"
  fi
  exit "$FAILED"
fi

WORK=$(mktemp -d /tmp/gokeys-controls.XXXXXX)
PORT=$(( 49000 + RANDOM % 2000 ))
SERVER=
cleanup() {
  if [ -n "$SERVER" ]; then
    kill "$SERVER" 2>/dev/null
    wait "$SERVER" 2>/dev/null
  fi
  if [ "$KEEP" -eq 1 ]; then echo "check-controls: renders kept in $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

cp -R "$UI" "$WORK/ui"
mkdir -p "$WORK/reports" "$WORK/shots"
cp "$CHECKS/controls-demo.html" "$WORK/ui/controls-demo.html"
cp "$CHECKS/controls-probe.js" "$WORK/ui/controls-probe.js"

if [ -n "$MUTANT" ]; then
  if ! python3 "$CHECKS/controls-mutants.py" "$MUTANT" "$WORK/ui"; then
    echo "check-controls: could not apply the mutation $MUTANT" >&2
    exit 3
  fi
fi

python3 - "$WORK/ui" <<'PY'
import pathlib, sys
ui = pathlib.Path(sys.argv[1])
html = (ui / "controls-demo.html").read_text()
html = html.replace("</html>", '<script src="controls-probe.js" defer></script></html>')
(ui / "controls.test.html").write_text(html)
PY

cd "$WORK/ui" || exit 2
python3 -I -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1 &
SERVER=$!
sleep 0.6

render() {
  local job=$1 budget=${2:-20000} size query extra=""
  case "$job" in
    window-light) size=980,720; query="t=light" ;;
    window-dark) size=980,720; query="t=dark" ;;
    panel-light) size=500,900; query="panel=1&t=light" ;;
    panel-dark) size=500,900; query="panel=1&t=dark" ;;
    reduced) size=980,720; query="t=light"; extra="--force-prefers-reduced-motion" ;;
    *) echo "check-controls: unknown render $job" >&2; return 2 ;;
  esac
  # shellcheck disable=SC2086
  "$CHROME" --headless=new --user-data-dir="$WORK/profile-$job" --no-first-run \
    --disable-gpu --hide-scrollbars --window-size="$size" $extra \
    --virtual-time-budget="$budget" \
    --dump-dom "http://127.0.0.1:$PORT/controls.test.html?$query" 2>/dev/null |
    grep -a -o '<pre id="controls-report">[^<]*</pre>' | sed 's/<[^>]*>//g' | tail -1 > "$WORK/reports/$job.json"
}

shot() {
  local name=$1 size=$2 query=$3
  # shellcheck disable=SC2086
  "$CHROME" --headless=new --user-data-dir="$WORK/profile-shot-$name" --no-first-run \
    --disable-gpu --hide-scrollbars --window-size="$size" --virtual-time-budget=2500 \
    --screenshot="$WORK/shots/$name.png" \
    --dump-dom "http://127.0.0.1:$PORT/controls-demo.html?$query" >/dev/null 2>&1
  if [[ "$name" == *panel* ]] && [ -f "$WORK/shots/$name.png" ]; then
    # centred, so the crop that keeps the panel is the centred one
    sips -c 900 348 "$WORK/shots/$name.png" --out "$WORK/shots/$name.png" >/dev/null 2>&1
  fi
  if [ -n "$SHOTS" ] && [ -f "$WORK/shots/$name.png" ]; then
    mkdir -p "$SHOTS" && cp "$WORK/shots/$name.png" "$SHOTS/"
  fi
}

JOBS=(window-light window-dark panel-light panel-dark reduced)
if [ -n "$JOB" ]; then JOBS=("$JOB"); fi

PIDS=()
for job in "${JOBS[@]}"; do
  render "$job" &
  PIDS+=($!)
done
for pid in "${PIDS[@]}"; do wait "$pid"; done

# A render that starts without painting is the browser, not the page: try the
# missing ones again, alone and with more time.
for job in "${JOBS[@]}"; do
  [ -s "$WORK/reports/$job.json" ] && continue
  [ "$QUIET" -eq 0 ] && echo "check-controls: $job produced no report; rendering it again alone" >&2
  render "$job" 40000
done

CODE=0
TOTAL=0
for job in "${JOBS[@]}"; do
  report="$WORK/reports/$job.json"
  if [ ! -s "$report" ]; then
    echo "FAIL $job: the page did not render (no report)"
    CODE=1
    continue
  fi
  if ! python3 - "$job" "$(cat "$report")" <<'PY'
import json, sys
job, raw = sys.argv[1], sys.argv[2]
data = json.loads(raw)
checks = data.get("checks") or []
if data.get("fatal"):
    print(f"FAIL {job}: the probe died: {data['fatal'].splitlines()[0]}")
    sys.exit(1)
bad = [c for c in checks if not c.get("pass")]
if bad:
    print(f"FAIL {job}: {len(bad)} of {len(checks)} checks broken")
    for check in bad:
        print("  -", check.get("name"), ":", check.get("why"))
    sys.exit(1)
print(f"ok   {job}: {len(checks)} checks")
PY
  then
    CODE=1
  fi
  TOTAL=$((TOTAL + 1))
done

if [ -z "$JOB" ] || [ "$JOB" = "window-light" ] || [ "$JOB" = "panel-light" ]; then
  if [ "$QUIET" -eq 0 ]; then
    SPIDS=()
    shot ui-kit-window-light-menu 980,720 "t=light&shot=menu" & SPIDS+=($!)
    shot ui-kit-window-dark-menu 980,720 "t=dark&shot=menu" & SPIDS+=($!)
    shot ui-kit-panel-light-menu 500,900 "panel=1&t=light&shot=menu" & SPIDS+=($!)
    shot ui-kit-panel-dark-menu 500,900 "panel=1&t=dark&shot=menu" & SPIDS+=($!)
    shot ui-kit-window-light-tip 980,720 "t=light&shot=tip" & SPIDS+=($!)
    for pid in "${SPIDS[@]}"; do wait "$pid"; done
  fi
fi

# The one state a page's own script cannot make: a real pointer resting on one
# row while the keyboard is on another. Chrome's own input dispatch sets it.
if [ -z "$JOB" ] || [ "$JOB" = "window-light" ]; then
  if out=$(node "$CHECKS/controls-hover.mjs" "http://127.0.0.1:$PORT/controls-demo.html?t=light&mount=support" 2>&1); then
    [ "$QUIET" -eq 0 ] && echo "$out"
  else
    echo "$out"
    CODE=1
  fi
  TOTAL=$((TOTAL + 1))
fi

if [ "$CODE" -eq 0 ]; then
  echo "check-controls: every rule holds ($TOTAL renders)"
else
  echo "check-controls: faults above"
fi
exit "$CODE"
