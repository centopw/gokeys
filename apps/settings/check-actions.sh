#!/bin/bash
# One control, one call. Every control on the surfaces is used once with the
# bridge stubbed, and the calls it makes are checked against a table: a control
# wired twice shows up as two calls, a control wired to nothing shows up as
# none, and a control nobody declared fails the run instead of being skipped.
# The pages run in WebKit, the engine of the app's own windows.
#
# Usage: apps/settings/check-actions.sh [--keep] [surface…]
#   --keep     keep the renders in a temp dir
#   surface…   `window`, `panel`, `setup`, `guide` (default: all four)
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
UI="$ROOT/apps/settings/ui"
. "$ROOT/apps/settings/checks/webkit.sh"

KEEP=0
SURFACES=()
while [ $# -gt 0 ]; do
  case "$1" in
    --keep) KEEP=1 ;;
    window | panel | setup | guide) SURFACES+=("$1") ;;
    *) echo "check-actions: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done
if [ ${#SURFACES[@]} -eq 0 ]; then SURFACES=(window panel setup guide); fi

WORK=$(mktemp -d /tmp/gokeys-actions.XXXXXX)
cleanup() {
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
for name, script in [("index.html", "app.js"), ("panel.html", "panel.js"), ("setup.html", "setup.js"), ("guide.html", "guide.js")]:
    html = (work / name).read_text()
    html = html.replace('<link rel="stylesheet" href="reset.css">',
                        '<link rel="stylesheet" href="reset.css"><script src="stub.js"></script>')
    if name == "panel.html":
        html = html.replace('<link rel="stylesheet" href="reset.css">',
                            '<style>html,body{width:348px;height:900px}</style><link rel="stylesheet" href="reset.css">', 1)
    # The guide's own script is not deferred; the probe still runs after it.
    probe = '<script src="guide.js"></script><script src="probe.js" defer></script>'
    if name == "guide.html":
        html = html.replace('<script src="guide.js"></script>', probe)
    else:
        html = html.replace(f'<script src="{script}" defer></script>',
                            f'<script src="{script}" defer></script><script src="probe.js" defer></script>')
    (work / name.replace(".html", ".test.html")).write_text(html)
    if name == "panel.html":
        # The window's own created height: a page taller than this one is the
        # panel the person opens, and the height it asks for has to be the
        # page's, not the window's.
        (work / "panel-short.test.html").write_text(html.replace("height:900px}", "height:360px}"))
PY

JOBS=()
printf '%s\n' "${SURFACES[@]}" | grep -qx window && JOBS+=(window window-learned window-missing window-partial window-old-engine window-openkey window-page-tat window-page-app window-page-phim window-page-ma window-page-may)
# Each state of the permission step is its own render: the card it draws, the
# one button that state leaves, and the label that button carries.
printf '%s\n' "${SURFACES[@]}" | grep -qx setup && JOBS+=(setup-method setup-prefs setup-access setup-ready setup-support \
  setup-access-stale setup-access-revoked setup-access-partial setup-access-partial-waiting setup-access-partial-nobundle setup-access-down setup-access-opened setup-access-nobundle \
  setup-access-waiting setup-access-closed setup-access-cancel setup-access-closed-event setup-access-poll-retry setup-access-help)
printf '%s\n' "${SURFACES[@]}" | grep -qx panel && JOBS+=(panel-home panel-khi panel-tat panel-app panel-phim panel-may panel-heights-0 panel-heights-8 panel-heights-360)
# The permission banner: the drag picture, the switch it becomes, the monitor
# pane, the way back, a refused reopen and a good one after it.
printf '%s\n' "${SURFACES[@]}" | grep -qx guide &&
  JOBS+=(guide-drag guide-switch guide-monitor guide-back guide-refused guide-reopened guide-notewithbutton)

url() {
  case "$1" in
    # home -> another page -> home gives back the height home asked for, with no
    # apps and with eight.
    panel-heights-0) echo "panel.test.html?p=home&heights=1&apps=0&t=light" ;;
    panel-heights-8) echo "panel.test.html?p=home&heights=1&apps=8&t=dark" ;;
    panel-heights-360) echo "panel-short.test.html?p=home&heights=1&apps=0&t=light" ;;
    window) echo "index.test.html" ;;
    window-partial) echo "index.test.html?state=partial&page=may" ;;
    window-learned) echo "index.test.html?learned=1" ;;
    window-page-*) echo "index.test.html?page=${1#window-page-}" ;;
    window-*) echo "index.test.html?state=${1#window-}" ;;
    setup-access-stale) echo "setup.test.html?screen=access&state=stale" ;;
    setup-access-revoked) echo "setup.test.html?screen=access&state=revoked" ;;
    setup-access-partial) echo "setup.test.html?screen=access&state=partial" ;;
    setup-access-partial-waiting) echo "setup.test.html?screen=access&state=partial&guideopen=1&again=1" ;;
    setup-access-partial-nobundle) echo "setup.test.html?screen=access&state=partial&nobundle=1&again=1" ;;
    setup-access-down) echo "setup.test.html?screen=access&state=down&stilldown=1" ;;
    setup-access-waiting) echo "setup.test.html?screen=access&state=missing&guideopen=1" ;;
    setup-access-closed) echo "setup.test.html?screen=access&state=missing&guideopen=closed" ;;
    setup-access-opened) echo "setup.test.html?screen=access&state=missing&opened=1" ;;
    setup-access-nobundle) echo "setup.test.html?screen=access&state=missing&opened=1&nobundle=1" ;;
    setup-access-cancel) echo "setup.test.html?screen=access&state=down&stilldown=1&cancel=1" ;;
    setup-access-closed-event) echo "setup.test.html?screen=access&state=missing&guideopen=1&closed=1" ;;
    setup-access-poll-retry) echo "setup.test.html?screen=access&state=missing&guideopen=1&retrypoll=1" ;;
    setup-access-help) echo "setup.test.html?screen=access&state=partial&help=1" ;;
    guide-drag) echo "guide.test.html?step=drag&guideopen=1&job=drag" ;;
    guide-switch) echo "guide.test.html?step=drag&guideopen=1&job=switch" ;;
    guide-monitor) echo "guide.test.html?step=monitor&job=monitor" ;;
    guide-back) echo "guide.test.html?step=back&guideopen=1&job=back" ;;
    guide-refused) echo "guide.test.html?step=switch&job=refused" ;;
    guide-reopened) echo "guide.test.html?step=switch&job=reopened" ;;
    guide-notewithbutton) echo "guide.test.html?step=switch&job=notewithbutton" ;;
    setup-*) echo "setup.test.html?screen=${1#setup-}" ;;
    *) echo "panel.test.html?p=${1#panel-}" ;;
  esac
}

list() {
  local job size
  for job in "$@"; do
    size="980\t720"
    case "$job" in
      panel-heights-360) size="348\t360" ;;
      panel-*) size="348\t900" ;;
      guide-*) size="520\t96" ;;
    esac
    printf "%s\t%s\t$size\n" "$job" "$(url "$job")"
  done
}

# The permission step spends real seconds waiting, so it starts first.
list "${JOBS[@]}" | awk '/^setup-access/ {print; next} {rest = rest $0 "\n"} END {printf "%s", rest}' \
  > "$WORK/jobs.tsv" || exit 2
webkit_run "$WORK" "$WORK/ui" "$WORK/jobs.tsv" action-report 8 || exit 2

# The probe is all timers. On a very busy machine one can starve, so a surface
# with a fault gets one more run by itself: a control that is really broken
# fails again.
for job in "${JOBS[@]}"; do
  if grep -q '"faults": *\[\]' "$WORK/reports/$job.json"; then continue; fi
  echo "check-actions: $job had no clean report; running it again alone" >&2
  list "$job" > "$WORK/jobs.tsv" || exit 2
  webkit_run "$WORK" "$WORK/ui" "$WORK/jobs.tsv" action-report 1 || exit 2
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
