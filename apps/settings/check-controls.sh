#!/bin/bash
# The dropdown and the tip, on their own: a demo page rendered in WebKit, the
# engine of the app's own windows, at the window's size and the panel's, light
# and dark, plus a reduced motion render and one with a real pointer. The probe
# drives each behaviour and reports one check per rule.
#
# Usage: apps/settings/check-controls.sh [--keep] [--shots DIR] [--prove [MUTANT]]
#   --keep        keep the renders in a temp dir
#   --shots DIR   also save the screenshots under DIR
#   --prove       break one thing at a time (or only MUTANT) and show each check
#                 going red
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
UI="$ROOT/apps/settings/ui"
CHECKS="$ROOT/apps/settings/checks"
. "$CHECKS/webkit.sh"

KEEP=0
SHOTS=""
PROVE=0
MUTANT=""
while [ $# -gt 0 ]; do
  case "$1" in
    --keep) KEEP=1 ;;
    --shots) shift; SHOTS=${1:-} ;;
    --prove) PROVE=1; case "${2:-}" in "" | --*) ;; *) shift; MUTANT=$1 ;; esac ;;
    *) echo "check-controls: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done

WORK=$(mktemp -d /tmp/gokeys-controls.XXXXXX)
cleanup() {
  if [ "$KEEP" -eq 1 ]; then echo "check-controls: renders kept in $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

# One copy of the pages per folder: `real`, or one per mutant. The mutation goes
# in before the two test pages are built, so it reaches them too.
prepare() { # folder [mutant]
  mkdir -p "$WORK/root"
  cp -R "$UI" "$WORK/root/$1"
  cp "$CHECKS"/controls-{probe,hover}.js "$CHECKS/controls-demo.html" "$WORK/root/$1/"
  if [ -n "${2:-}" ] && ! python3 -I "$CHECKS/controls-mutants.py" "$2" "$WORK/root/$1"; then
    echo "check-controls: could not apply the mutation $2" >&2
    exit 3
  fi
  local script
  for script in probe hover; do
    sed "s#</html>#<script src=\"controls-$script.js\" defer></script></html>#" \
      "$WORK/root/$1/controls-demo.html" > "$WORK/root/$1/controls-$script.html"
  done
}

job() { # name folder render
  local page=probe size="980\t720" query reduce=""
  case "$3" in
    window-light) query="t=light" ;;
    window-dark) query="t=dark" ;;
    panel-light) query="panel=1&t=light"; size="500\t900" ;;
    panel-dark) query="panel=1&t=dark"; size="500\t900" ;;
    reduced) query="t=light"; reduce=reduce ;;
    pointer) page=hover; query="t=light&mount=support" ;;
  esac
  printf "%s\t%s\t$size\t%s\n" "$1" "$2/controls-$page.html?$query" "$reduce" >> "$WORK/jobs.tsv"
}

# Prints a verdict per report; exit 1 when a check is broken. With a second
# argument, only whether that check is among the broken ones.
judge() {
  python3 -I - "$WORK/reports/$1.json" "$1" "${2:-}" <<'PY'
import json, sys
path, job, wanted = sys.argv[1:]
raw = open(path).read()
data = json.loads(raw) if raw else {"fatal": "the page did not render (no report)"}
checks = data.get("checks") or []
bad = [c for c in checks if not c.get("pass")]
if wanted:
    sys.exit(0 if any(c["name"] == wanted for c in bad) else 1)
if data.get("fatal") or not checks:
    print(f"FAIL {job}: the probe died: {(data.get('fatal') or 'no checks').splitlines()[0]}")
    sys.exit(1)
if bad:
    print(f"FAIL {job}: {len(bad)} of {len(checks)} checks broken")
    for check in bad:
        print("  -", check.get("name"), ":", check.get("why"))
    sys.exit(1)
print(f"ok   {job}: {len(checks)} checks")
PY
}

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
art-update-word:art-update:window-light
art-update-play:art-update:window-light
art-update-inplace:art-update:window-light
art-typing-method:art-update:window-light
art-lag:art-motion:window-light
support-qr-motion:support-qr:window-light
art-reduced:art-motion:reduced
support-list:support-list:window-light
support-open:support-open:window-light
support-qr:support-qr:window-light
support-qr-src:support-qr:window-light
support-qr-size:support-qr:window-light
support-qr-white:support-qr:window-light
support-back:support-back:window-light
support-copy:support-copy:window-light
support-empty:support-empty:window-light
support-reaction:support-reaction:window-light
menu-size:menu-size:window-light
menu-option:menu-size:window-light
menu-gap:menu-size:window-light
menu-clear:clamp:window-light
menu-stale:menu-size:window-light
tip-stale:scroll:window-light
"

if [ "$PROVE" -eq 1 ]; then
  ROWS=()
  for row in $MUTANTS; do
    IFS=: read -r mutant check render <<< "$row"
    [ -z "$MUTANT" ] || [ "$MUTANT" = "$mutant" ] || continue
    prepare "$mutant" "$mutant"
    [ "$check" = hover ] && job "$mutant.pointer" "$mutant" pointer
    job "$mutant" "$mutant" "$render"
    ROWS+=("$mutant:$check")
  done
  if [ ${#ROWS[@]} -eq 0 ]; then
    echo "check-controls: no mutant called $MUTANT" >&2
    exit 2
  fi
  # Each page mostly waits on its own timers, so many fit side by side.
  webkit_run "$WORK" "$WORK/root" "$WORK/jobs.tsv" controls-report 10 || exit 2
  FAILED=0
  for row in "${ROWS[@]}"; do
    IFS=: read -r mutant check <<< "$row"
    if judge "$mutant" "$check" || { [ "$check" = hover ] && judge "$mutant.pointer" hover; }; then
      echo "red  $check  via $mutant"
    else
      echo "MISS $mutant: expected $check, saw"
      judge "$mutant" | sed 's/^/  /'
      FAILED=$((FAILED + 1))
    fi
  done
  if [ "$FAILED" -eq 0 ]; then
    echo "check-controls: every check went red once (${#ROWS[@]} mutations)"
    exit 0
  fi
  echo "check-controls: $FAILED mutation(s) did not prove their check"
  exit 1
fi

prepare real
RENDERS=(window-light window-dark panel-light panel-dark reduced pointer)
for render in "${RENDERS[@]}"; do job "$render" real "$render"; done
webkit_run "$WORK" "$WORK/root" "$WORK/jobs.tsv" controls-report 6 || exit 2

CODE=0
for render in "${RENDERS[@]}"; do judge "$render" || CODE=1; done

if [ -n "$SHOTS" ]; then
  mkdir -p "$SHOTS"
  # The demo opens its menu or tip by itself; the element only says "settled".
  sed 's#</html>#<script>setTimeout(() => document.body.insertAdjacentHTML("beforeend", "<pre id=settled hidden>1</pre>"), 1500)</script></html>#' \
    "$CHECKS/controls-demo.html" > "$WORK/root/real/shot.html"
  {
    printf 'ui-kit-window-%s-menu\treal/shot.html?t=%s&shot=menu\t980\t720\n' light light dark dark
    printf 'ui-kit-panel-%s-menu\treal/shot.html?panel=1&t=%s&shot=menu\t500\t900\n' light light dark dark
    printf 'ui-kit-window-light-tip\treal/shot.html?t=light&shot=tip\t980\t720\n'
  } > "$WORK/shots.tsv"
  webkit_run "$WORK" "$WORK/root" "$WORK/shots.tsv" settled 5 "$SHOTS" || exit 2
fi

if [ "$CODE" -eq 0 ]; then
  echo "check-controls: every rule holds (${#RENDERS[@]} renders)"
else
  echo "check-controls: faults above"
fi
exit "$CODE"
