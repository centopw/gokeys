#!/bin/bash
# Every state of the surfaces, measured in WebKit, the engine of the app's own
# windows: the window at the sizes it allows, and the panel at its one width.
#
# A screenshot only shows a fault to a person who looks; this probe reports what
# the eye catches: text outside the window or its card, a label cut with no
# ellipsis, a control the keyboard cannot reach, and — for the panel — a page
# taller than its window or a card wider than 348 points.
#
# Usage: apps/settings/check-layout.sh [--keep] [--shots DIR] [surface…]
#   --keep           keep the renders and screenshots in a temp dir
#   --shots DIR      also save a screenshot per render under DIR
#   --only PATTERN   render only the jobs whose name contains PATTERN (for
#                    proving that a broken page is caught)
#   surface…         `window`, `panel`, `setup` (default: all)
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
UI="$ROOT/apps/settings/ui"
. "$ROOT/apps/settings/checks/webkit.sh"

KEEP=0
SHOTS=""
ONLY=""
SURFACES=()
while [ $# -gt 0 ]; do
  case "$1" in
    --keep) KEEP=1 ;;
    --shots) SHOTS=$2; shift ;;
    --only) ONLY=$2; shift ;;
    window | panel | setup) SURFACES+=("$1") ;;
    *) echo "check-layout: unknown argument $1" >&2; exit 2 ;;
  esac
  shift
done
if [ ${#SURFACES[@]} -eq 0 ]; then SURFACES=(window panel setup); fi

WORK=$(mktemp -d /tmp/gokeys-layout.XXXXXX)
cleanup() {
  if [ "$KEEP" -eq 1 ]; then echo "check-layout: renders kept in $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

cp -R "$UI" "$WORK/ui"
mkdir -p "$WORK/reports"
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
  // The step after the person pressed its one forward button (`opened=1`), and
  // the same step with no goKeys.app to drag into the list (`nobundle=1`). The
  // stub presses that button itself, the way the person does.
  const opened = q.get("opened") === "1";
  const noBundle = q.get("nobundle") === "1";
  // `qr=1`: the support page's cup row opened, so the render is the code.
  const qr = q.get("qr") === "1";
  /* `guideopen=1`: a System Settings window is beside goKeys, so the current
   * move waits. `guideopen=closed`: it is open for the first poll and gone for
   * the next two, which is the card after a closed window. */
  const guideSetting = q.get("guideopen") || "";
  let settingsOpen = guideSetting === "1" || guideSetting === "closed";
  let polls = 0;
  const dark = q.get("t") === "dark";
  document.addEventListener("DOMContentLoaded", () => {
    document.documentElement.dataset.t = dark ? "dark" : "light";
  });
  const daemon = {
    connected: state !== "stopped" && state !== "down",
    health: state === "paused" || state === "unknown" ? "degraded" : "healthy",
    reason: state === "paused" ? "Một ứng dụng khác đang giữ bàn phím" : state === "unknown" ? "Chưa kiểm tra quyền" : "Đang gõ",
    paused_by: state === "paused" ? "Telegram" : null,
    permission: state === "missing" ? "missing" : state === "partial" ? "partial" : state === "stale" ? "stale-entry" : state === "revoked" ? "revoked-while-running" : state === "unknown" ? "unknown" : "granted",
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
    version: "0.1.0", page: q.get("page") || "", page_request: 1,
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
      /* The guide's report: the move that is next, the pane, and whether there
       * is a bundle to drag. `nobundle=1` is the app that is not installed. */
      if (cmd === "guide_open") return {
        permission: daemon.permission, step: "drag", pane: "accessibility",
        bundle: noBundle ? null : "/Applications/goKeys.app", installed: !noBundle,
        settings_open: settingsOpen,
      };
      /* The window's own poll. `closed` is open once and gone afterwards: two
       * misses in a row are a closed window, which is the card the page draws. */
      if (cmd === "guide_state") {
        polls += 1;
        if (guideSetting === "closed" && polls > 1) settingsOpen = false;
        return {
          permission: daemon.permission, step: "drag", pane: "accessibility",
          bundle: noBundle ? null : "/Applications/goKeys.app", installed: !noBundle,
          settings_open: settingsOpen,
        };
      }
      if (cmd === "guide_drag" || cmd === "guide_close" || cmd === "guide_back") return null;
      if (cmd === "open_pane") return "";
      if (cmd === "log") return null;
      if (cmd === "resize_panel") return null;
      return view;
    } }, event: { listen: async () => () => {} } };
  /* The page a press leaves behind: the stub presses the step's one forward
   * button and lets the render settle, and the probe waits on `__settle` so the
   * measurement reads the card instead of the page before it. */
  window.__settle = new Promise((resolve) => {
    if (!opened && !noBundle && !qr) {
      /* The window states are the page's own poll, not a press: the probe has
       * to wait for the poll that draws them (the wait on the first, the closed
       * card on the third). */
      if (guideSetting === "1") setTimeout(resolve, 1800);
      else if (guideSetting === "closed") setTimeout(resolve, 4000);
      else resolve();
      return;
    }
    let tries = 0;
    /* The code view is one press deep: the cup row, then the image, which has
     * to be loaded before a measurement of its size means anything. */
    if (qr) {
      const open = () => {
        const cup = document.querySelector('[data-kind="cup"]');
        if (!cup) {
          if (tries++ < 60) setTimeout(open, 50);
          else resolve();
          return;
        }
        cup.click();
        const wait = () => {
          const img = document.querySelector("[data-qr] img");
          if (img && img.complete && img.naturalWidth > 0) resolve();
          else if (tries++ < 60) setTimeout(wait, 50);
          else resolve();
        };
        setTimeout(wait, 50);
      };
      setTimeout(open, 80);
      return;
    }
    const press = () => {
      const button = document.querySelector("#foot [data-do=open-settings]");
      if (!button) {
        if (tries++ < 60) setTimeout(press, 50);
        else resolve();
        return;
      }
      button.click();
      setTimeout(resolve, 300);
    };
    setTimeout(press, 80);
  });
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
(async () => {
  const NL = String.fromCharCode(10);
  const report = { faults: [], controls: 0, surface: document.getElementById("panel") ? "panel" : "window" };
  /* A render the stub had to press a button to reach settles first: measuring
   * the page before that press would report the state before it instead. */
  await (window.__settle ?? Promise.resolve());
  const params = new URLSearchParams(location.search);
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
      /* The panel's header line says why typing is blocked: with a partial grant
       * that is the old Giám sát đầu vào entry to remove, never "chờ cấp quyền". */
      const head = panel.querySelector(".top small");
      if (head && params.get("state") === "partial") {
        const said = (head.textContent || "").replace(/\s+/g, " ").trim();
        if (said !== "Chờ xoá mục cũ") report.faults.push({ kind: "panel-removal-line", what: said });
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
    // only a mouse can use. A radio group is one Tab stop by design: its other
    // radios are reached with the arrows, so one tabbable member is enough.
    for (const el of root.querySelectorAll("button, select, input, textarea, summary")) {
      if (!visible(el) || el.disabled) continue;
      report.controls += 1;
      if (el.tabIndex < 0) {
        const group = el.closest('[role="radiogroup"]');
        const roving = group && [...group.querySelectorAll('[role="radio"]')].some((radio) => radio.tabIndex >= 0);
        if (!roving) report.faults.push({ kind: "not-tab-reachable", what: name(el) });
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
    /* The sidebar status is the notice's source, not the daemon's health alone:
     * a missing grant is never a green "Đang hoạt động". Colour is checked too,
     * by resolving the same token the CSS resolves. */
    const statusText = document.getElementById("st");
    if (statusText && shim && shim.view && shim.view.daemon) {
      const d = shim.view.daemon;
      const said = statusText.textContent.trim();
      const bad = statusText.classList.contains("bad");
      const noGrant = ["missing", "partial", "stale-entry", "revoked-while-running"].includes(d.permission);
      let want;
      let wantBad;
      if (!d.connected) {
        want = "goKeys chưa chạy";
        wantBad = true;
      } else if (d.paused_by_engine || d.paused_by) {
        want = "Tạm dừng";
        wantBad = true;
      } else if (noGrant) {
        // A partial grant is the old Giám sát đầu vào entry to remove, and the
        // sidebar says that instead of "chưa có quyền".
        want = d.permission === "partial" ? "Còn một mục cũ cần xoá" : "Chưa có quyền gõ";
        wantBad = true;
      } else if (d.health === "healthy") {
        want = "Đang hoạt động";
        wantBad = false;
      } else {
        want = d.reason;
        wantBad = true;
      }
      if (said !== want) report.faults.push({ kind: "status-mismatch", what: said, want });
      if (bad !== wantBad) report.faults.push({ kind: "status-colour", what: bad, want: wantBad });
      const swatch = document.createElement("span");
      swatch.style.color = wantBad ? "var(--warn)" : "var(--ok)";
      document.body.append(swatch);
      const wantColour = getComputedStyle(swatch).color;
      swatch.remove();
      if (getComputedStyle(statusText).color !== wantColour) {
        report.faults.push({ kind: "status-colour-token", what: getComputedStyle(statusText).color, want: wantColour });
      }
    }
    /* The permission page reads the same grant as the guide. One row, because
     * Accessibility is the only grant goKeys needs; a partial grant is the old
     * entry in Giám sát đầu vào, which belongs to the notice, not to a row. No
     * daemon (unknown) is "chưa kiểm tra", never "chưa cấp". */
    const accessRow = document.getElementById("perm-access");
    const monitorRow = document.getElementById("perm-monitor");
    const onWindow = Boolean(document.getElementById("page-may"));
    if (onWindow && !accessRow) {
      report.faults.push({ kind: "permission-row-missing" });
    } else if (onWindow && monitorRow) {
      report.faults.push({ kind: "permission-row-extra", what: "perm-monitor" });
    }
    if (accessRow && shim && shim.view && shim.view.daemon) {
      const d = shim.view.daemon;
      const unknown = !d.connected || d.permission === "unknown";
      const wantAccess = unknown
        ? "chưa kiểm tra"
        : d.permission === "granted" || d.permission === "partial"
          ? "đã cấp"
          : "chưa cấp";
      const wantMonitor = unknown
        ? "chưa kiểm tra"
        : d.permission === "granted"
          ? "đã cấp"
          : "chưa cấp";
      if (accessRow.textContent.trim() !== wantAccess) {
        report.faults.push({ kind: "permission-access", what: accessRow.textContent.trim(), want: wantAccess });
      }
      /* The removal state has no row of its own, so the notice must say it —
       * "đã cấp" alone is true and tells the person nothing — and the fixing
       * row must be hidden. */
      if (d.permission === "partial") {
        const note = document.getElementById("note");
        const shown = note && !note.hidden && note.getBoundingClientRect().height > 0;
        const heading = (document.getElementById("note-title")?.textContent || "").trim();
        const detail = (document.getElementById("note-detail")?.textContent || "").trim();
        const fixRow = document.getElementById("perm-fix-row");
        if (!shown) report.faults.push({ kind: "partial-notice-missing" });
        if (heading !== "Còn một mục cũ cần xoá") {
          report.faults.push({ kind: "partial-notice-title", what: heading });
        }
        if (!/Giám sát đầu vào/.test(detail) || !/–/.test(detail)) {
          report.faults.push({ kind: "partial-notice-detail", what: detail });
        }
        // One action, not two: the notice's button opens the pane, so the row
        // that would do the same thing is not there at all.
        if (fixRow && !fixRow.hidden) report.faults.push({ kind: "partial-fix-row-shown" });
      }
    }
    /* The permission step's card: the card and the disclosure answer the same
     * question and are never both on the page; and the card, its title, its
     * sentence and the one button the state leaves are all inside the window,
     * because a card past the fold is a card nobody reads. */
    const card = document.querySelector("#page .missing");
    const help = document.querySelector("#page .help");
    if (card && help) report.faults.push({ kind: "card-and-help-both" });
    const inside = (el) => {
      const box = el.getBoundingClientRect();
      if (box.width < 1 || box.height < 1) return false;
      return box.top >= -1 && box.left >= -1 && box.right <= innerWidth + 1 && box.bottom <= innerHeight + 1;
    };
    const place = (el) => {
      const box = el.getBoundingClientRect();
      return Math.round(box.top) + ".." + Math.round(box.bottom) + " of " + Math.round(innerHeight);
    };
    const cardTitle = card?.querySelector(".warningtitle") ?? null;
    /* The card is a report, not a control: the one way out is the footer's
     * primary, and a card that grew a button of its own would be a second. */
    if (card && card.querySelectorAll("button").length) {
      report.faults.push({ kind: "card-carries-a-button", what: card.querySelectorAll("button").length });
    }
    if (document.querySelectorAll("#page .missing").length > 1) {
      report.faults.push({ kind: "more-than-one-card", what: document.querySelectorAll("#page .missing").length });
    }
    /* The card is the one report of why the grant is not here; the footer's
     * primary is the one way out of it. There are no permission rows any more:
     * the moves carry the status, and a page that grew a second list would say
     * it twice. */
    if (card && !document.querySelector("#foot .primary")?.dataset.do) {
      report.faults.push({ kind: "card-with-no-way-out" });
    }
    const setupScreen = params.get("screen") || "";
    const setupHost = document.getElementById("setup");
    const footButtons = () => [...document.querySelectorAll("#foot button")].filter(visible);
    const footFits = () => {
      const buttons = footButtons();
      if (!buttons.length) {
        report.faults.push({ kind: "footer-empty" });
        return;
      }
      document.getElementById("foot")?.scrollIntoView({ block: "nearest" });
      for (const button of buttons) {
        if (!inside(button)) {
          report.faults.push({ kind: "footer-button-outside-window", what: name(button), where: place(button) });
        }
      }
      const tops = buttons.map((button) => Math.round(button.getBoundingClientRect().top));
      if (Math.max(...tops) - Math.min(...tops) > 1) {
        report.faults.push({ kind: "footer-wrapped", tops: tops.join(",") });
      }
    };
    /* Every setup render guards the two things a page whose own script died
     * loses first: the content, and the drawing. A silent render of either is
     * a page that painted nothing, and a pass would hide it. */
    if (setupHost) {
      const pageHost = document.getElementById("page");
      if (!pageHost || !pageHost.firstElementChild || pageHost.textContent.trim().length < 8) {
        report.faults.push({
          kind: "page-empty",
          children: pageHost ? pageHost.childElementCount : -1,
          text: pageHost ? pageHost.textContent.trim().length : -1,
        });
      }
      const artHost = document.getElementById("art");
      const picture = artHost?.firstElementChild;
      const abox = artHost?.getBoundingClientRect();
      /* The drawing is the host's subtree, not the first child's box: some
       * pages seat their keys absolutely, so the box that matters is the
       * illustration column's. An empty host is what a script that never ran
       * leaves behind. */
      const drawn =
        Boolean(artHost) &&
        artHost.childElementCount > 0 &&
        artHost.querySelectorAll("*").length >= 2 &&
        Boolean(abox.width > 0 && abox.height > 0);
      if (!drawn) report.faults.push({ kind: "art-not-drawn", screen: setupScreen, art: artHost?.dataset.art ?? null });
      const caps = picture?.querySelectorAll(".cap").length ?? 0;
      if (setupScreen === "method" || setupScreen === "support") {
        if (!drawn || !picture.matches("div.art") || caps < 1) {
          report.faults.push({ kind: "art-wrong-shape", screen: setupScreen, caps });
        }
      } else if (!drawn || !picture.matches("svg.art")) {
        report.faults.push({ kind: "art-wrong-shape", screen: setupScreen, art: artHost?.dataset.art ?? null });
      }
      if (setupScreen === "access") {
        /* The step's one scenario: which moves are done, which is current, the
         * card (if the state has one) and the footer's one way out. */
        const state = params.get("state") || "";
        const opened = params.get("opened") === "1";
        const guideSetting = params.get("guideopen") || "";
        let scenario = state;
        if (state === "" || state === "granted") scenario = "granted";
        else if (state === "down" || state === "stopped") scenario = "down";
        else if (state === "missing" && params.get("nobundle") === "1") scenario = "nobundle";
        else if (state === "missing" && guideSetting === "closed") scenario = "closed";
        else if (state === "missing" && guideSetting === "1") scenario = "waiting";
        else if (state === "missing" && opened) scenario = "opened";
        const SPEC = {
          down: { ways: "todo todo todo", card: "goKeys chưa chạy", do: "start", label: "Bật goKeys", current: false },
          granted: { ways: "done done done", card: null, do: "next", label: "Tiếp tục", current: false },
          missing: { ways: "current todo todo", card: null, do: "open-settings", label: "Mở Cài đặt" },
          opened: { ways: "done current todo", card: null, do: "open-settings", label: "Mở lại Cài đặt" },
          waiting: {
            ways: "done current todo", card: null, do: "open-settings", label: "Mở lại Cài đặt",
            detail: "Đang chờ bạn bật goKeys…",
          },
          closed: {
            ways: "done current todo", card: "Chưa cấp quyền Trợ năng", do: "open-settings",
            label: "Mở lại Cài đặt",
          },
          // Accessibility on with an old goKeys entry still in Giám sát đầu
          // vào: the move is the removal, and the footer opens that pane.
          partial: { ways: "done done current", card: null, do: "open-settings", label: "Mở Giám sát đầu vào" },
          // The label follows whether this page opened the pane: a stale or
          // revoked grant on the first visit says "Mở Cài đặt" (reviewer #523).
          stale: { ways: "current todo todo", card: "Cần cấp quyền lại", do: "open-settings", label: "Mở Cài đặt" },
          revoked: {
            ways: "current todo todo", card: "Quyền gõ vừa bị tắt", do: "open-settings",
            label: "Mở Cài đặt",
          },
          nobundle: { ways: "done current todo", card: "Chưa thấy goKeys.app", do: "open-settings", label: "Mở lại Cài đặt" },
        };
        const spec = SPEC[scenario] ?? SPEC.missing;
        const said = (node) => (node?.textContent || "").replace(/\s+/g, " ").trim();
        const title = said(cardTitle);
        if (Boolean(spec.card) !== Boolean(card)) {
          report.faults.push({ kind: "card-presence", scenario, want: spec.card, card: title });
        } else if (spec.card && title !== spec.card) {
          report.faults.push({ kind: "card-wording", scenario, want: spec.card, text: title });
        }
        const waypoints = [...document.querySelectorAll("#page .way .waypoint")];
        const ways = waypoints.map((node) => node.dataset.way + "=" + node.dataset.state);
        const states = waypoints.map((node) => node.dataset.state).join(" ");
        if (ways.length !== 3 || ways.map((each) => each.split("=")[0]).join(",") !== "open,drag,switch") {
          report.faults.push({ kind: "waypoints-missing", what: ways.join(" ") });
        } else if (states !== spec.ways) {
          report.faults.push({ kind: "waypoint-states", scenario, what: states, want: spec.ways });
        }
        const current = waypoints.filter((node) => node.dataset.state === "current");
        const wantCurrent = spec.current === false ? 0 : 1;
        if (current.length !== wantCurrent || (wantCurrent === 1 && current[0].getAttribute("aria-current") !== "step")) {
          report.faults.push({ kind: "waypoint-current", what: current.length, want: wantCurrent });
        }
        for (const node of waypoints) {
          const small = node.querySelector("small");
          const shown = small && getComputedStyle(small).display !== "none";
          if (node.dataset.state === "current") {
            if (!shown || !said(small)) report.faults.push({ kind: "waypoint-detail-missing", way: node.dataset.way });
          } else if (shown) {
            report.faults.push({ kind: "waypoint-detail-not-hidden", way: node.dataset.way });
          }
        }
        const labels = waypoints.map((node) => said(node.querySelector("b")));
        const wantLabels = [
          "Mở Cài đặt hệ thống",
          "Kéo goKeys vào danh sách",
          scenario === "partial" ? "Xoá goKeys khỏi Giám sát đầu vào" : "Bật công tắc của goKeys",
        ];
        if (labels.join("|") !== wantLabels.join("|")) {
          report.faults.push({ kind: "waypoint-labels", labels, want: wantLabels });
        }
        if (spec.detail && said(current[0]?.querySelector("small")) !== spec.detail) {
          report.faults.push({
            kind: "waiting-detail",
            text: said(current[0]?.querySelector("small")),
            want: spec.detail,
          });
        }
        if (scenario === "partial") {
          const heading = said(document.querySelector("#page h1"));
          if (heading !== "Còn một mục cũ cần xoá") {
            report.faults.push({ kind: "partial-title", text: heading });
          }
          const detail = said(current[0]?.querySelector("small"));
          if (detail !== "Chọn goKeys trong danh sách rồi bấm nút –. Không cần thêm lại.") {
            report.faults.push({ kind: "partial-detail", text: detail });
          }
          const saidNow = [
            heading,
            detail,
            said(document.getElementById("caption")),
            said(document.querySelector("#foot .primary")),
          ]
            .join(" ")
            .toLowerCase();
          if (/bật|thiếu quyền/.test(saidNow)) {
            report.faults.push({ kind: "partial-words", text: saidNow.slice(0, 160) });
          }
          // The picture is the pane the removal happens in, with the "–" drawn:
          // the row's switch already sits on, so a switch here would be wrong —
          // and the tile is already listed, so nothing flies in either.
          if (artHost?.dataset.art !== "system") {
            report.faults.push({ kind: "partial-art", art: artHost?.dataset.art ?? null });
          }
          const drawn = document.querySelector("#art svg.system");
          if (drawn && drawn.dataset.phase !== "remove") {
            report.faults.push({ kind: "partial-phase", phase: drawn.dataset.phase ?? null });
          }
          const tile = drawn?.querySelector(".tile");
          if (tile && getComputedStyle(tile).animationName !== "none") {
            report.faults.push({ kind: "partial-tile-flies-in", animation: getComputedStyle(tile).animationName });
          }
        }
        const primary = document.querySelector("#foot .primary");
        if (primary?.dataset.do !== spec.do) {
          report.faults.push({ kind: "primary-do", scenario, what: primary?.dataset.do ?? null, want: spec.do });
        }
        if (said(primary) !== spec.label) {
          report.faults.push({ kind: "primary-label", scenario, text: said(primary), want: spec.label });
        }
        footFits();
      }
      if (setupScreen === "support" && params.get("qr") === "1") {
        const qrView = document.querySelector('[data-view="qr"]');
        if (!qrView) {
          report.faults.push({ kind: "qr-view-missing" });
        } else {
          const figure = qrView.querySelector("figure.bankSample[data-qr]");
          const matrix = figure?.querySelector("div.matrix");
          const img = matrix?.querySelector("img");
          if (!figure || !matrix || !img) {
            report.faults.push({ kind: "qr-parts-missing" });
          } else {
            const src = img.getAttribute("src") || "";
            if (!src.endsWith("vietqr.svg")) report.faults.push({ kind: "qr-src", src });
            const wantAlt = "Mã VietQR của goKeys: MB Bank, số tài khoản 995993979";
            if (img.getAttribute("alt") !== wantAlt) {
              report.faults.push({ kind: "qr-alt", alt: img.getAttribute("alt") });
            }
            if (!(img.complete && img.naturalWidth > 0)) {
              report.faults.push({ kind: "qr-not-loaded", complete: img.complete, naturalWidth: img.naturalWidth });
            }
            const box = img.getBoundingClientRect();
            if (box.width < 196) report.faults.push({ kind: "qr-too-small", width: Math.round(box.width) });
            const bg = getComputedStyle(matrix).backgroundColor;
            const parts = (bg.match(/[\d.]+/g) || []).map(Number);
            const white = parts[0] === 255 && parts[1] === 255 && parts[2] === 255 && (parts.length < 4 || parts[3] === 1);
            if (!white) report.faults.push({ kind: "qr-card-not-white", background: bg });
            if (!inside(img) || !inside(matrix) || !inside(qrView)) {
              report.faults.push({ kind: "qr-outside-window", where: place(img) });
            }
            const point = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
            if (point && point !== img) {
              report.faults.push({ kind: "qr-covered", by: name(point) });
            }
            const running = qrView.getAnimations({ subtree: true }).filter((each) => each.playState === "running");
            if (running.length) report.faults.push({ kind: "qr-animating", what: running.length });
          }
          const bank = qrView.querySelector(".supportBank");
          const bankLine = (bank?.firstElementChild?.textContent || "").replace(/\s+/g, " ").trim();
          if (bankLine !== "MB Bank · 995993979") {
            report.faults.push({ kind: "qr-bank", text: bankLine });
          }
          if (!qrView.querySelector("#copy-account")) report.faults.push({ kind: "qr-copy-missing" });
          footFits();
        }
      }
    }
    /* Reduced motion: no answer runs, and the picture is still the finished
     * one — the drawing with no motion is the one that shows the result. */
    if (params.get("motion") === "reduce") {
      if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
        report.faults.push({ kind: "reduced-motion-not-forced" });
      }
      const host = document.querySelector(".setup-art");
      const running = host?.getAnimations({ subtree: true }) ?? [];
      if (running.length) report.faults.push({ kind: "motion-under-reduced", what: running.length });
      if (!host || !host.dataset.art) report.faults.push({ kind: "art-not-drawn" });
      if (params.get("screen") === "access" && params.get("state") !== "partial" && host?.dataset.art !== "system") {
        report.faults.push({ kind: "art-not-system-while-missing", art: host?.dataset.art });
      }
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
        // sentence field carries the design's one line under it, and the
        // composer draws that line on its row so the field and result share it.
        // The add form is the reference's bordered box, so a field there may
        // carry both a border and a fill.
        const boxed = Boolean(el.closest("form[data-add]"));
        const underline = "m" in el.dataset ? true : style.boxShadow.includes("inset") || Boolean(el.closest(".entry"));
        if (!boxed && (bordered || painted || !underline)) {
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
    /* The permission step's card is within the window's reach at every size: a
     * card past the fold is a card nobody reads. Where the step scrolls, it is
     * scrolled to — a control a person reaches by scrolling is reached — and
     * then the card, its title, its sentence and the footer's one way out must
     * all be on screen, unclipped, and the way out must be the thing under the
     * point where a person presses it. */
    if (card) {
      card.scrollIntoView({ block: "center" });
      if (!inside(card)) report.faults.push({ kind: "card-outside-window", what: place(card) });
      const sentence = [...card.querySelectorAll("p")].find(
        (node) => node !== cardTitle && node.textContent.trim(),
      );
      for (const [kind, node] of [["card-title", cardTitle], ["card-sentence", sentence]]) {
        if (!node) report.faults.push({ kind: kind + "-missing" });
        else if (!inside(node)) {
          report.faults.push({ kind: kind + "-outside-window", what: name(node), where: place(node) });
        }
      }
      const wayOut = document.querySelector("#foot .primary");
      if (!wayOut) report.faults.push({ kind: "card-with-no-way-out" });
      else {
        wayOut.scrollIntoView({ block: "nearest" });
        if (!inside(wayOut)) {
          report.faults.push({ kind: "card-way-out-outside-window", what: name(wayOut), where: place(wayOut) });
        } else {
          const box = wayOut.getBoundingClientRect();
          const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
          if (top && !wayOut.contains(top) && !top.contains(wayOut) && top !== wayOut) {
            report.faults.push({ kind: "card-way-out-covered", what: name(wayOut), by: name(top) });
          }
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

# Text is cut at the smallest window first, and 980x720 is the one people get:
# every state is drawn at 760x560 in light and dark, and at 980x720 in light. A
# larger window only adds air, so it gets a few.
JOBS=()
job() { # surface size theme variant query
  local name="$1-$2-$3-$4" file=$1
  [ "$1" = window ] && file=index
  [ "$4" = qr ] && name="qr-$2-$3"
  case "$name" in *"$ONLY"*) ;; *) return ;; esac
  case "$5" in *motion=reduce*) set -- "$@" reduce ;; esac
  JOBS+=("$(printf '%s\t%s.test.html?t=%s%s\t%s\t%s\t%s' "$name" "$file" "$3" "$5" "${2%x*}" "${2#*x}" "${6:-}")")
}
window() { # size theme state…
  local size=$1 theme=$2 state
  shift 2
  for state in "$@"; do
    case "$state" in
      normal) job window "$size" "$theme" normal "" ;;
      empty | many | long) job window "$size" "$theme" "$state" "&$state=1" ;;
      *) job window "$size" "$theme" "$state" "&state=$state" ;;
    esac
  done
}
setup() { # size theme screen…
  local size=$1 theme=$2 screen
  shift 2
  for screen in "$@"; do job setup "$size" "$theme" "screen-$screen" "&screen=$screen"; done
}
has() { printf '%s\n' "${SURFACES[@]}" | grep -qx "$1"; }

for look in "760x560 light" "760x560 dark" "980x720 light"; do
  read -r size theme <<< "$look"
  if has window; then
    window "$size" "$theme" normal missing partial stopped paused stale revoked unknown legacy empty many long old-engine openkey corrupt
    for page in main tat app phim ma may; do job window "$size" "$theme" "winpage-$page" "&page=$page"; done
  fi
  if has setup; then
    setup "$size" "$theme" method prefs access ready support
    for state in missing partial stopped down stale revoked; do setup "$size" "$theme" "access&state=$state"; done
    # The card after the person pressed the step's one forward button, and the
    # same step with no goKeys.app installed to drag into the list. Then the
    # window beside goKeys (the current move waits), and the card after it has
    # been open and is gone for two polls in a row: `again=1` is the real entry
    # for both, the flag guide.rs opens the page with when the banner is up.
    # Last, reduced motion: the picture must still say what the page is for.
    setup "$size" "$theme" "access&state=missing&opened=1" "access&state=missing&opened=1&nobundle=1" \
      "access&state=missing&guideopen=1&again=1" "access&state=missing&guideopen=closed&again=1" \
      "access&state=missing&motion=reduce"
  fi
done
# The removal state on the page that shows it: one row says "đã cấp", so the
# notice and the fixing button are the only place the old entry is named.
if has window; then
  for theme in light dark; do
    job window 760x560 "$theme" "may-partial" "&page=may&state=partial"
  done
fi
has window && window 1440x900 light normal many long
has setup && setup 1440x900 light method prefs access ready support
if has setup; then
  for size in 980x720 760x560; do
    for theme in light dark; do job setup "$size" "$theme" qr "&screen=support&qr=1"; done
  done
fi
if has panel; then
  for theme in light dark; do
    for page in home khi tat app phim may; do job panel 348x900 "$theme" "page-$page" "&p=$page"; done
    for state in missing partial stopped old-engine openkey corrupt; do job panel 348x900 "$theme" "state-$state" "&state=$state"; done
  done
fi
if [ ${#JOBS[@]} -eq 0 ]; then
  echo "check-layout: --only $ONLY matched no render" >&2
  exit 2
fi
printf '%s\n' "${JOBS[@]}" > "$WORK/jobs.tsv" || exit 2
webkit_run "$WORK" "$WORK/ui" "$WORK/jobs.tsv" layout-report 4 "$SHOTS" || exit 2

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
