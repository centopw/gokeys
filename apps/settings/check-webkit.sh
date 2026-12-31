#!/bin/bash
# The same click-through as check-actions.sh, in a real WKWebView — the engine
# the window actually runs on, not Chrome. An off-screen webview loads the
# shipped page with the bridge stubbed, the same probe drives every control, and
# the report is read back out of the page.
#
# Usage: apps/settings/check-webkit.sh [--keep]
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
UI="$ROOT/apps/settings/ui"
CHECKS="$ROOT/apps/settings/checks"
# The Command Line Tools compiler, not Xcode's: an Xcode whose SDK predates the
# running macOS cannot load the standard library for it.
SWIFT=/usr/bin/swiftc
[ -x "$SWIFT" ] || SWIFT=$(xcrun --find swiftc 2>/dev/null || true)
if [ -z "$SWIFT" ]; then
  echo "check-webkit: no swiftc (Xcode command line tools are not installed)" >&2
  exit 2
fi

KEEP=0
[ "${1:-}" = "--keep" ] && KEEP=1

WORK=$(mktemp -d /tmp/gokeys-webkit.XXXXXX)
cleanup() {
  if [ "$KEEP" -eq 1 ]; then echo "check-webkit: renders kept in $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

cp -R "$UI" "$WORK/ui"
mkdir -p "$WORK/reports"
cp "$CHECKS/actions-stub.js" "$WORK/ui/stub.js"
cp "$CHECKS/actions-probe.js" "$WORK/ui/probe.js"
REAL_CONFIG=$(cat "$ROOT/apps/settings/stub-config.json")
python3 - "$WORK/ui/stub.js" "$REAL_CONFIG" <<'PY'
import sys, pathlib
p = pathlib.Path(sys.argv[1])
p.write_text(p.read_text().replace("__CONFIG__", sys.argv[2]))
PY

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

cat > "$WORK/drive.swift" <<'SWIFT'
import AppKit
import WebKit

// A window is "visible" but never on a display: WebKit throttles the timers of
// a window it thinks is hidden, and the probe is all timers.
class Far: NSWindow {
    override var canBecomeKey: Bool { true }
}

// args: root, page, query, width, height
let root = URL(fileURLWithPath: CommandLine.arguments[1])
let page = CommandLine.arguments[2]
let query = CommandLine.arguments[3]
let width = Double(CommandLine.arguments[4]) ?? 980
let height = Double(CommandLine.arguments[5]) ?? 720

final class Files: NSObject, WKURLSchemeHandler {
    func webView(_ webview: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        var path = url.path
        if path == "/" { path = "/index.test.html" }
        let file = root.appendingPathComponent(path)
        guard let data = try? Data(contentsOf: file) else {
            task.didReceive(HTTPURLResponse(url: url, statusCode: 404, httpVersion: nil, headerFields: nil)!)
            task.didFinish()
            return
        }
        let types = ["html": "text/html", "js": "text/javascript", "css": "text/css",
                     "svg": "image/svg+xml", "ttf": "font/ttf", "txt": "text/plain"]
        let type = types[file.pathExtension] ?? "application/octet-stream"
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil,
                                        headerFields: ["Content-Type": type, "Content-Length": "\(data.count)"])!)
        task.didReceive(data)
        task.didFinish()
    }
    func webView(_ webview: WKWebView, stop task: WKURLSchemeTask) {}
}

let configuration = WKWebViewConfiguration()
configuration.setURLSchemeHandler(Files(), forURLScheme: "tauri")
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: width, height: height), configuration: configuration)
let window = Far(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
window.contentView = view
let app = NSApplication.shared
// A hidden window's timers are throttled to one a second, and the probe is all
// timers; an off-screen window at the corner is still visible to WebKit.
app.setActivationPolicy(.prohibited)
// Off the displays, so nothing appears on the person's screen while a check
// runs; WebKit slows timers in a window it thinks is hidden, which is why the
// report is allowed 100 s per surface and all of them run at once.
window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
window.orderFrontRegardless()
let address = "tauri://localhost/\(page)\(query)"
view.load(URLRequest(url: URL(string: address)!))

// The probe is asynchronous (it waits for the page to paint, then uses every
// control). Poll the report it leaves, and give up after 15 s.
var waited = 0.0
func look() {
    view.evaluateJavaScript("document.getElementById('action-report') ? document.getElementById('action-report').textContent : null") { value, error in
        if let report = value as? String, !report.isEmpty {
            print(report)
            exit(0)
        }
        waited += 0.2
        if waited > 180 {
            let errors = "'[probe-start=' + (document.getElementById('probe-start') ? 'yes' : 'no') + '][report=' + (document.getElementById('action-report') ? 'yes' : 'no') + '] ' + document.body.innerText.slice(-300).split(String.fromCharCode(10)).join(' | ')"
            view.evaluateJavaScript(errors) { state, _ in
                FileHandle.standardError.write("check-webkit: no report after 180 s (page says: \(state ?? "nil"), \(error.map { "\($0)" } ?? ""))\n".data(using: .utf8)!)
                exit(1)
            }
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2, execute: look)
    }
}
DispatchQueue.main.asyncAfter(deadline: .now() + 0.8, execute: look)
app.run()
SWIFT

"$SWIFT" -O "$WORK/drive.swift" -o "$WORK/drive" 2>"$WORK/swift.log" || {
  echo "check-webkit: the WKWebView driver did not compile:" >&2
  cat "$WORK/swift.log" >&2
  exit 2
}

# At most one window per core, or a small machine misses the probe's waits.
LIMIT=$(getconf _NPROCESSORS_ONLN)
slot() {
  [ "${#PIDS[@]}" -ge "$LIMIT" ] || return 0
  wait "${PIDS[@]}"
  PIDS=()
}
run() {
  local name=$1 page=$2 query=$3 width=$4 height=$5
  printf '%s\n' "$@" > "$WORK/reports/$name.args"
  "$WORK/drive" "$WORK/ui" "$page" "$query" "$width" "$height" > "$WORK/reports/$name.json" 2>"$WORK/reports/$name.err"
}

# The panel's height: home -> another page -> home must give back the height
# home asked for, with no apps and with eight (the page is as tall as its
# content, so the window follows it both ways). The probe asks for it under
# `?heights=1`; the stub records every resize_panel it is sent.


# All eight at once: WebKit slows timers in a window it thinks is off screen,
# so the window surfaces take ~55 s each; started together the whole check is
# about a minute rather than eight.
PIDS=()
run window index.test.html "" 980 720 & PIDS+=($!); slot
run window-missing index.test.html "?state=missing" 980 720 & PIDS+=($!); slot
run window-old-engine index.test.html "?state=old-engine" 980 720 & PIDS+=($!); slot
run window-openkey index.test.html "?state=openkey" 980 720 & PIDS+=($!); slot
run panel-home panel.test.html "?p=home" 348 900 & PIDS+=($!); slot
run panel-khi panel.test.html "?p=khi" 348 900 & PIDS+=($!); slot
run panel-tat panel.test.html "?p=tat" 348 900 & PIDS+=($!); slot
run panel-app panel.test.html "?p=app" 348 900 & PIDS+=($!); slot
run panel-phim panel.test.html "?p=phim" 348 900 & PIDS+=($!); slot
run panel-may panel.test.html "?p=may" 348 900 & PIDS+=($!); slot
run panel-heights-0 panel.test.html "?p=home&heights=1&apps=0&t=light" 348 900 & PIDS+=($!); slot
run panel-heights-8 panel.test.html "?p=home&heights=1&apps=8&t=dark" 348 900 & PIDS+=($!); slot
for screen in method prefs access ready support; do run "setup-$screen" setup.test.html "?screen=$screen" 980 720 & PIDS+=($!); slot; done
[ "${#PIDS[@]}" -eq 0 ] || wait "${PIDS[@]}"

# A screen with a fault is run once more by itself: a starved timer passes then,
# a control that is really broken fails again.
for args in "$WORK"/reports/*.args; do
  name=$(basename "$args" .args)
  grep -q '"faults": *\[\]' "$WORK/reports/$name.json" && continue
  echo "check-webkit: $name had faults; running it again alone" >&2
  list=()
  while IFS= read -r line; do list+=("$line"); done < "$args"
  run "${list[@]}"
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
    echo "FAIL $name: the page did not report (see $name.err)"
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
  echo "check-webkit: every control makes its one call in WKWebView ($TOTAL surfaces)"
else
  echo "check-webkit: $FAILED surface(s) with faults"
fi
exit "$FAILED"
