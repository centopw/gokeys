#!/bin/bash
# Every state of the two surfaces, measured in a real browser: the window at
# the sizes it allows, and the panel at its one width, light and dark.
#
# A screenshot only shows a fault to a person who looks; this probe reports what
# the eye catches: text outside the window or its card, a label cut with no
# ellipsis, a control the keyboard cannot reach, and — for the panel — a page
# taller than its window or a card wider than 348 points.
#
# Usage: apps/settings/check-layout.sh [--keep] [--shots DIR] [surface…]
#   --keep           keep the renders and screenshots in a temp dir
#   --shots DIR      also save a screenshot per render under DIR
#   surface…         `window`, `panel` (default: both)
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
UI="$ROOT/apps/settings/ui"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
if [ ! -x "$CHROME" ]; then
  echo "check-layout: Chrome is not at $CHROME" >&2
  exit 2
fi

KEEP=0
SHOTS=""
SURFACES=()
while [ $# -gt 0 ]; do
  case "$1" in
    --keep) KEEP=1 ;;
    --shots) SHOTS=$2; shift ;;
    window | panel | setup) SURFACES+=("$1") ;;
    *) echo "check-layout: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done
if [ ${#SURFACES[@]} -eq 0 ]; then SURFACES=(window panel setup); fi

WORK=$(mktemp -d /tmp/gokeys-layout.XXXXXX)
PORT=$(( 47000 + RANDOM % 2000 ))
SERVER=
cleanup() {
  [ -n "$SERVER" ] && kill "$SERVER" 2>/dev/null
  if [ "$KEEP" -eq 1 ]; then echo "check-layout: renders kept in $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

cp -R "$UI" "$WORK/ui"
mkdir -p "$WORK/reports" "$WORK/shots"
[ -n "$SHOTS" ] && mkdir -p "$SHOTS"

# The bridge, one state per query: `state=` picks the daemon's, `empty=1` and
# `many=1` the tables, `long=1` names long enough to be cut. The config is the
# real default (`stub-config.json`), so a field renamed in the core shows up.
cat > "$WORK/ui/stub.js" <<'JS'
(() => {
  const q = new URLSearchParams(location.search);
  const state = q.get("state") || "";
  const empty = q.get("empty") === "1";
  const many = q.get("many") === "1";
  const long = q.get("long") === "1";
  const dark = q.get("t") === "dark";
  document.addEventListener("DOMContentLoaded", () => {
    document.documentElement.dataset.t = dark ? "dark" : "light";
  });
  const daemon = {
    connected: state !== "stopped",
    health: state === "paused" ? "degraded" : "healthy",
    reason: state === "paused" ? "Một ứng dụng khác đang giữ bàn phím" : "Đang gõ",
    paused_by: state === "paused" ? "Telegram" : null,
    permission: state === "missing" ? "missing" : state === "partial" ? "partial" : state === "stale" ? "stale-entry" : "granted",
    tap_enabled: true, foreground_app: "com.tinyspeck.slackmacgap",
    foreground_app_name: "Slack",
    retry: false, keys_seen: 18234, macros_expanded: 41, language_switches: 12, dropped: 0,
    last_latency_us: 90, max_latency_us: 930, over_budget: 0, uptime_ms: 3600_000,
    last_event_ms: 900, last_error: null, warning: null,
  };
  const view = {
    config: __CONFIG__,
    daemon,
    config_path: "~/Library/Application Support/goKeys/config.json", notice: null,
    version: "0.1.0", page: q.get("page") || "",
  };
  if (state === "legacy") view.config.encoding = "vni_windows";
  if (state === "old-engine") view.daemon.paused_by_engine = "VieKeys";
  if (state === "openkey") view.daemon.paused_by_engine = "OpenKey";
  if (state === "paused") view.daemon.paused_by = "Telegram";
  // A config.json that could not be read: the window says so and where the old
  // file went, instead of quietly showing defaults (`verifier #302` item 3).
  if (state === "corrupt") {
    view.notice = "config.json không đọc được; đã giữ ở config.json.corrupt và dùng mặc định.";
  }
  const appName = long ? "Visual Studio Code — Insiders, bản thử nghiệm rất dài" : "Visual Studio Code";
  const apps = empty ? [] : [{ id: "com.microsoft.VSCode", name: appName, language: "vietnamese", encoding: "unicode", excluded: false }];
  const macros = empty ? [] : (many ? Array.from({ length: 40 }, (_, i) => ({
    key: "m" + (i + 1), value: "Mẫu câu trả lời số " + (i + 1), enabled: i % 3 !== 0,
  })) : [
    { key: "vn", value: long ? "Việt Nam, một đất nước với bề dày lịch sử và một tên gọi rất dài để thử cắt chữ" : "Việt Nam", enabled: true },
    { key: "cty", value: "công ty", enabled: false },
  ]);
  window.__shim = { view, apps, macros };
  window.__TAURI__ = { core: { invoke: async (cmd) => {
      if (cmd === "macros") return macros;
      if (cmd === "apps") return apps;
      if (cmd === "installed_apps") return apps.concat([
        { id: "com.tinyspeck.slackmacgap", name: "Slack", language: "", encoding: "", excluded: false },
      ]);
      if (cmd === "type_text") return { output: "tiếng", word: "tiếng", keys: [] };
      if (cmd === "convert_text") return { text: "", changed: 0, characters: 0, words: 0, micros: 1 };
      if (cmd === "log") return null;
      if (cmd === "resize_panel") return null;
      return view;
    } }, event: { listen: async () => () => {} } };
})();
JS

REAL_CONFIG=$(cat "$ROOT/apps/settings/stub-config.json")
python3 - "$WORK/ui/stub.js" "$REAL_CONFIG" <<'PY'
import sys, pathlib
p = pathlib.Path(sys.argv[1])
p.write_text(p.read_text().replace("__CONFIG__", sys.argv[2]))
PY

# The measurement, run after the page has painted. It knows nothing about what
# the page is for; it only asks where things are.
cat > "$WORK/ui/probe.js" <<'JS'
(() => {
  const NL = String.fromCharCode(10);
  const report = { faults: [], controls: 0, surface: document.getElementById("panel") ? "panel" : "window" };
  const visible = (el) => {
    const box = el.getBoundingClientRect();
    if (box.width === 0 && box.height === 0) return false;
    const style = getComputedStyle(el);
    return style.visibility !== "hidden" && style.display !== "none";
  };
  const name = (el) =>
    el.tagName.toLowerCase() +
    (el.id ? "#" + el.id : "") +
    (el.dataset.field ? "[" + el.dataset.field + "]" : "") +
    (el.className && typeof el.className === "string" ? "." + el.className.split(" ")[0] : "");
  // The nearest box that clips this element, or null when nothing does.
  const clipper = (el) => {
    for (let node = el.parentElement; node && node !== document.body; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (["auto", "scroll", "hidden", "clip"].includes(style.overflowX + "") ||
          ["auto", "scroll", "hidden", "clip"].includes(style.overflowY + "")) {
        return node;
      }
    }
    return null;
  };
  const root = document.getElementById("panel") || document.querySelector("main");
  if (!root) {
    report.faults.push({ kind: "no-root" });
  } else {
    if (report.surface === "panel") {
      const panel = document.getElementById("panel");
      const width = panel.getBoundingClientRect().width;
      if (Math.abs(width - 348) > 0.5) {
        report.faults.push({ kind: "panel-width", what: width });
      }
      const page = document.getElementById("pg");
      if (page && page.scrollHeight > page.clientHeight + 1) {
        report.faults.push({ kind: "panel-page-taller-than-window", what: page.scrollHeight + " in " + page.clientHeight });
      }
    }
    for (const el of root.querySelectorAll("body *")) {
      if (!visible(el)) continue;
      // Text a parent cuts without the ellipsis that says "there is more".
      const style = getComputedStyle(el);
      const clips = ["hidden", "clip"].includes(style.overflowX) || ["hidden", "clip"].includes(style.overflowY);
      const text = (el.childElementCount === 0 && el.textContent.trim()) || "";
      if (clips && text && el.scrollWidth > el.clientWidth + 1 &&
          style.textOverflow !== "ellipsis" && !["TEXTAREA", "INPUT", "SELECT", "BUTTON"].includes(el.tagName)) {
        report.faults.push({ kind: "cut-without-ellipsis", what: name(el), text: text.slice(0, 60) });
      }
      const box = el.getBoundingClientRect();
      const limit = clipper(el);
      if (!limit) continue;
      const lbox = limit.getBoundingClientRect();
      const scrollsX = limit.scrollWidth > limit.clientWidth + 1;
      const scrollsY = limit.scrollHeight > limit.clientHeight + 1;
      if ((box.right > lbox.right + 1 && !scrollsX) || (box.left < lbox.left - 1 && !scrollsX) ||
          (box.bottom > lbox.bottom + 1 && !scrollsY) || (box.top < lbox.top - 1 && !scrollsY)) {
        report.faults.push({ kind: "outside-its-box", what: name(el), where: Math.round(box.left) + ".." + Math.round(box.right) + " in " + Math.round(lbox.left) + ".." + Math.round(lbox.right) });
      }
    }
    // Every control is reachable with Tab; a negative tab index is a control
    // only a mouse can use.
    for (const el of root.querySelectorAll("button, select, input, textarea, summary")) {
      if (!visible(el) || el.disabled) continue;
      report.controls += 1;
      if (el.tabIndex < 0) {
        report.faults.push({ kind: "not-tab-reachable", what: name(el) });
      }
    }
    // A settings file that could not be read must say so on screen, in the
    // surface's own words (`verifier #302` item 3).
    const shim = window.__shim;
    if (shim && shim.view && shim.view.notice) {
      const said = document.getElementById("panel")
        ? (document.getElementById("pg").textContent || "").includes("không đọc được")
        : !document.getElementById("note").hidden &&
          document.getElementById("note-detail").textContent.includes("không đọc được");
      if (!said) report.faults.push({ kind: "corrupt-notice-missing" });
    }
    // The header carries the window's own chrome; nothing may be wider than
    // the window itself.
    if (document.documentElement.scrollWidth > innerWidth + 1) {
      report.faults.push({ kind: "page-wider-than-window", what: document.documentElement.scrollWidth + " > " + innerWidth });
    }
    if (report.surface === "window") {
      // A click target the person cannot hit because something else covers it.
      // Only controls on screen count: one scrolled out of the band is reached
      // by scrolling, and the point test would land on whatever is painted
      // where it would be.
      const onScreen = (el) => {
        const box = el.getBoundingClientRect();
        if (box.width === 0 || box.height === 0) return false;
        if (box.left < 0 || box.top < 0 || box.right > innerWidth || box.bottom > innerHeight) return false;
        for (let node = el.parentElement; node && node !== document.body; node = node.parentElement) {
          const style = getComputedStyle(node);
          if (!["auto", "scroll", "hidden", "clip"].includes(style.overflowY + "")) continue;
          const clip = node.getBoundingClientRect();
          if (box.top < clip.top - 1 || box.bottom > clip.bottom + 1) return false;
        }
        return true;
      };
      // A text field must be the design's: one line under it, no browser box.
      // This is the fault a screenshot showed only in dark mode (the add-form
      // fields had lost `class="line"`).
      for (const el of root.querySelectorAll('input:not([type]), input[type=text]')) {
        if (!visible(el)) continue;
        const style = getComputedStyle(el);
        const bordered = ["Top", "Right", "Bottom", "Left"].some((side) => parseFloat(style["border" + side + "Width"]) > 0);
        const painted = style.backgroundColor !== "rgba(0, 0, 0, 0)" && style.backgroundColor !== "transparent";
        // A shortcut cell is a plain field that only shows a line on hover; a
        // sentence field carries the design's one line under it.
        const underline = "m" in el.dataset ? true : style.boxShadow.includes("inset");
        if (bordered || painted || !underline) {
          report.faults.push({ kind: "unstyled-input", what: name(el), background: style.backgroundColor, border: style.borderTopWidth, shadow: style.boxShadow });
        }
      }
      for (const el of root.querySelectorAll("button, select, input[type=checkbox]")) {
        if (!visible(el) || !onScreen(el)) continue;
        const box = el.getBoundingClientRect();
        const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
        if (top && !el.contains(top) && !top.contains(el) && top !== el) {
          report.faults.push({ kind: "covered-control", what: name(el), by: name(top) });
        }
      }
    }
  }
  const pre = document.createElement("pre");
  pre.id = "layout-report";
  pre.textContent = JSON.stringify(report);
  document.body.append(pre);
})();
JS

python3 - "$WORK/ui" <<'PY'
import sys, pathlib
work = pathlib.Path(sys.argv[1])
for name, script, probe in [("index.html", "app.js", "probe.js"), ("panel.html", "panel.js", "probe.js"), ("setup.html", "setup.js", "probe.js")]:
    html = (work / name).read_text()
    html = html.replace('<link rel="stylesheet" href="reset.css">',
                        '<link rel="stylesheet" href="reset.css"><script src="stub.js"></script>')
    if name == "panel.html":
        html = html.replace('<link rel="stylesheet" href="reset.css">',
                            '<style>html,body{width:348px;height:900px}</style><link rel="stylesheet" href="reset.css">')
    html = html.replace(f'<script src="{script}" defer></script>',
                        f'<script src="{script}" defer></script><script src="{probe}" defer></script>')
    (work / name.replace(".html", ".test.html")).write_text(html)
PY

cd "$WORK/ui" || { echo "check-layout: cannot enter $WORK/ui (the temp folder is gone)"; exit 3; }
python3 -I -m http.server "$PORT" --bind 127.0.0.1 >/dev/null 2>&1 &
SERVER=$!
sleep 0.6

# Window: four sizes, both schemes, every state. Panel: 348 wide, both schemes,
# all six pages plus the states of its home card.
JOBS=()
if printf '%s\n' "${SURFACES[@]}" | grep -qx window; then
  for size in 980x720 760x560 1280x800 1440x900; do
    for theme in light dark; do
      for state in normal missing partial stopped paused legacy empty many long old-engine openkey corrupt; do
        JOBS+=("window|$size|$theme|$state")
      done
    done
  done
fi
if printf '%s\n' "${SURFACES[@]}" | grep -qx panel; then
  for theme in light dark; do
    for page in home khi tat app phim may; do
      JOBS+=("panel|348x900|$theme|page-$page")
    done
    for state in missing stopped old-engine openkey corrupt; do
      JOBS+=("panel|348x900|$theme|state-$state")
    done
  done
fi
if printf '%s\n' "${SURFACES[@]}" | grep -qx setup; then
  for size in 980x720 760x560 1280x800 1440x900; do
    for theme in light dark; do
      for screen in method prefs access ready support; do
        JOBS+=("setup|$size|$theme|screen-$screen")
      done
      for state in missing partial stopped; do
        JOBS+=("setup|$size|$theme|screen-access&state=$state")
      done
    done
  done
fi

render() {
  local job=$1 surface size theme variant
  IFS='|' read -r surface size theme variant <<< "$job"
  [ -d "$WORK" ] || return 0
  local query="t=$theme"
  case "$variant" in
    normal) ;;
    page-*) query="$query&p=${variant#page-}" ;;
    screen-*) query="$query&screen=${variant#screen-}" ;;
    state-*) query="$query&state=${variant#state-}" ;;
    empty | many | long) query="$query&$variant=1" ;;
    *) query="$query&state=$variant" ;;
  esac
  local file=index
  [ "$surface" = panel ] && file=panel
  [ "$surface" = setup ] && file=setup
  local name
  name=$(echo "$surface-$size-$theme-$variant" | tr '/ ' '__')
  for attempt in 1 2; do
    # Chrome's own words are kept: a render that produces no report is a browser
    # fault, and guessing at it wastes a minute.
    "$CHROME" --headless=new --user-data-dir="$WORK/profile-$name-$attempt" --no-first-run \
      --disable-gpu --hide-scrollbars --window-size="${size/x/,}" --virtual-time-budget=1500 \
      --screenshot="$WORK/shots/$name.png" \
      --dump-dom "http://127.0.0.1:$PORT/$file.test.html?$query" 2>"$WORK/chrome-$name-$attempt.log" |
      grep -a -o '<pre id="layout-report">[^<]*</pre>' | sed 's/<[^>]*>//g' > "$WORK/reports/$name.json"
    [ -s "$WORK/reports/$name.json" ] && break
  done
  [ -n "$SHOTS" ] && [ -f "$WORK/shots/$name.png" ] && cp "$WORK/shots/$name.png" "$SHOTS/" 2>/dev/null
  echo "$name"
}

# At most four browsers at once: fast enough to stay near a minute, quiet
# enough that a laptop stays usable. Batches, because `jobs` in a subshell
# cannot see this shell's jobs and `wait` would also wait for the server.
for ((start = 0; start < ${#JOBS[@]}; start += 4)); do
  batch=()
  for job in "${JOBS[@]:start:4}"; do
    render "$job" &
    batch+=($!)
  done
  for pid in "${batch[@]}"; do wait "$pid"; done
done

BROKEN=0
TOTAL=0
for report in "$WORK"/reports/*.json; do
  name=$(basename "$report" .json)
  TOTAL=$((TOTAL + 1))
  if [ ! -d "$WORK" ]; then
    # The work folder is the measurement's own; when it is gone every report is
    # "missing", and that is a broken run, not a page fault.
    echo "FAIL: the work folder $WORK vanished during the run; nothing to report"
    exit 3
  fi
  if [ ! -s "$report" ]; then
    echo "FAIL $name: the page did not render (no report)"
    for log in "$WORK/chrome-$name-"*.log; do
      [ -s "$log" ] && sed -n '1,3p' "$log" | sed 's/^/    chrome: /'
    done
    BROKEN=$((BROKEN + 1))
    continue
  fi
  if ! python3 - "$name" "$(cat "$report")" <<'PY'
import json, sys
name, raw = sys.argv[1], sys.argv[2]
report = json.loads(raw)
if report["faults"]:
    print(f"FAIL {name}: {len(report['faults'])} layout fault(s), {report['controls']} controls")
    for fault in report["faults"][:8]:
        print("  -", fault.get("kind"), fault.get("what", ""), fault.get("where", fault.get("text", "")))
    sys.exit(1)
print(f"ok   {name}: {report['controls']} controls inside their boxes")
PY
  then
    BROKEN=$((BROKEN + 1))
  fi
done

if [ "$BROKEN" -eq 0 ]; then
  echo "check-layout: every state fits ($TOTAL renders)"
  exit 0
fi
echo "check-layout: $BROKEN of $TOTAL render(s) with faults"
exit 1
