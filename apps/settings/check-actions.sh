#!/bin/bash
# One control, one call. Every control on the two surfaces is used once with the
# bridge stubbed, and the calls it makes are checked against a table: a control
# wired twice shows up as two calls, a control wired to nothing shows up as
# none, and a control nobody declared fails the run instead of being skipped.
#
# Usage: apps/settings/check-actions.sh [--keep] [surface…]
#   --keep     keep the renders in a temp dir
#   surface…   `window`, `panel` (default: both)
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
UI="$ROOT/apps/settings/ui"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
if [ ! -x "$CHROME" ]; then
  echo "check-actions: Chrome is not at $CHROME" >&2
  exit 2
fi

KEEP=0
SURFACES=()
while [ $# -gt 0 ]; do
  case "$1" in
    --keep) KEEP=1 ;;
    window | panel | setup) SURFACES+=("$1") ;;
    *) echo "check-actions: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done
if [ ${#SURFACES[@]} -eq 0 ]; then SURFACES=(window panel setup); fi

WORK=$(mktemp -d /tmp/gokeys-actions.XXXXXX)
PORT=$(( 49000 + RANDOM % 2000 ))
SERVER=
cleanup() {
  [ -n "$SERVER" ] && kill "$SERVER" 2>/dev/null
  if [ "$KEEP" -eq 1 ]; then echo "check-actions: renders kept in $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

cp -R "$UI" "$WORK/ui"
mkdir -p "$WORK/reports"

cp "$ROOT/apps/settings/checks/actions-stub.js" "$WORK/ui/stub.js"

REAL_CONFIG=$(cat "$ROOT/apps/settings/stub-config.json")
python3 - "$WORK/ui/stub.js" "$REAL_CONFIG" <<'PY'
import sys, pathlib
p = pathlib.Path(sys.argv[1])
p.write_text(p.read_text().replace("__CONFIG__", sys.argv[2]))
PY

cp "$ROOT/apps/settings/checks/actions-probe.js" "$WORK/ui/probe.js"

python3 - "$WORK/ui" <<'PY'
import sys, pathlib
work = pathlib.Path(sys.argv[1])
for name, script in [("index.html", "app.js"), ("panel.html", "panel.js"), ("setup.html", "setup.js")]:
    html = (work / name).read_text()
    html = html.replace('<link rel="stylesheet" href="reset.css">',
                        '<link rel="stylesheet" href="reset.css"><script src="stub.js"></script>')
    if name == "panel.html":
        html = html.replace('<link rel="stylesheet" href="reset.css">',
                            '<style>html,body{width:348px;height:900px}</style><link rel="stylesheet" href="reset.css">', 1)
    html = html.replace(f'<script src="{script}" defer></script>',
                        f'<script src="{script}" defer></script><script src="probe.js" defer></script>')
    (work / name.replace(".html", ".test.html")).write_text(html)
PY

cd "$WORK/ui" || exit 2
python3 -I -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1 &
SERVER=$!
sleep 0.6

JOBS=()
printf '%s\n' "${SURFACES[@]}" | grep -qx window && JOBS+=(window window-missing window-old-engine window-openkey)
printf '%s\n' "${SURFACES[@]}" | grep -qx setup && JOBS+=(setup-method setup-prefs setup-access setup-ready setup-support)
printf '%s\n' "${SURFACES[@]}" | grep -qx panel && JOBS+=(panel-home panel-khi panel-tat panel-app panel-phim panel-may)

url() {
  case "$1" in
    window) echo "index.test.html" ;;
    window-*) echo "index.test.html?state=${1#window-}" ;;
    setup-*) echo "setup.test.html?screen=${1#setup-}" ;;
    *) echo "panel.test.html?p=${1#panel-}" ;;
  esac
}

render() {
  local job=$1 budget=${2:-6000} profile=$1
  [ "$budget" = "6000" ] || profile="$1-retry"
  "$CHROME" --headless=new --user-data-dir="$WORK/profile-$profile" --no-first-run \
    --disable-gpu --hide-scrollbars --window-size=980,720 --virtual-time-budget="$budget" \
    --dump-dom "http://127.0.0.1:$PORT/$(url "$job")" 2>/dev/null |
    grep -a -o '<pre id="action-report">[^<]*</pre>' | sed 's/<[^>]*>//g' > "$WORK/reports/$job.json"
}

# One browser per two cores: more than that and a small machine misses the
# probe's waits.
LIMIT=$(( $(getconf _NPROCESSORS_ONLN) / 2 ))
[ "$LIMIT" -ge 1 ] || LIMIT=1
PIDS=()
for job in "${JOBS[@]}"; do
  render "$job" &
  PIDS+=($!)
  if [ "${#PIDS[@]}" -ge "$LIMIT" ]; then
    wait "${PIDS[@]}"
    PIDS=()
  fi
done
[ "${#PIDS[@]}" -eq 0 ] || wait "${PIDS[@]}"

# Several browsers at once occasionally start without painting anything; that is
# the harness, not the page. A missing report is rendered once more, alone and
# with more time — a page that is really broken reports its own fault, because
# the probe marks itself before it reads anything.
for job in "${JOBS[@]}"; do
  if grep -q '"faults": *\[\]' "$WORK/reports/$job.json"; then continue; fi
  echo "check-actions: $job had no clean report; rendering it again alone" >&2
  render "$job" 20000
done

FAILED=0
TOTAL=0
for report in "$WORK"/reports/*.json; do
  name=$(basename "$report" .json)
  TOTAL=$((TOTAL + 1))
  if [ ! -d "$WORK" ]; then
    echo "FAIL: the work folder $WORK vanished during the run; nothing to report"
    exit 3
  fi
  if [ ! -s "$report" ]; then
    echo "FAIL $name: the page did not render (no report)"
    FAILED=1
    continue
  fi
  if ! python3 - "$name" "$(cat "$report")" <<'PY'
import json, sys
name, raw = sys.argv[1], sys.argv[2]
report = json.loads(raw)
if report["faults"]:
    print(f"FAIL {name}: {len(report['faults'])} control(s) not behaving, {report['controls']} controls used")
    for fault in report["faults"][:10]:
        print("  -", fault.get("kind"), fault.get("control"), "calls", fault.get("calls"), "want", fault.get("want"))
    sys.exit(1)
print(f"ok   {name}: {report['controls']} controls, one call each")
PY
  then
    FAILED=1
  fi
done

if [ "$FAILED" -eq 0 ]; then
  echo "check-actions: every control makes its one call ($TOTAL surfaces)"
else
  echo "check-actions: $FAILED surface(s) with faults"
fi
exit "$FAILED"
