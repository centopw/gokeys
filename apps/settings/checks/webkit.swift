// Every page check runs in here: one process with a few off-screen WKWebViews,
// the engine the app itself uses. Nothing shows on the person's screen, and
// neither their keyboard focus nor their pointer moves.
//
// args: root, jobs file, out dir, report element id, views at once, [shots dir]
// jobs: name<TAB>page?query<TAB>width<TAB>height[<TAB>reduce], one per line
// Each page leaves its report in an element; the text goes to out/NAME.json,
// empty when the page never reported.
import AppKit
import WebKit

struct Job { let name: String, address: String, width: Double, height: Double, reduce: Bool }

let args = CommandLine.arguments
let root = URL(fileURLWithPath: args[1])
let out = URL(fileURLWithPath: args[3])
let reportId = args[4]
let shots = args.count > 6 ? URL(fileURLWithPath: args[6]) : nil
let limit = 90.0
var jobs = try! String(contentsOfFile: args[2], encoding: .utf8).split(separator: "\n").map { line -> Job in
    let field = line.split(separator: "\t").map(String.init)
    return Job(name: field[0], address: field[1], width: Double(field[2])!, height: Double(field[3])!,
               reduce: field.count > 4 && field[4] == "reduce")
}
var running = 0

// WebKit cannot be asked for reduced motion, so a job that wants it is served
// the same files with that media query already true.
let motionQuery = "\\(prefers-reduced-motion:\\s*reduce\\)"
let always = "(min-width: 0px)"

final class Files: NSObject, WKURLSchemeHandler {
    let reduce: Bool
    init(reduce: Bool) { self.reduce = reduce }
    let types = ["html": "text/html", "js": "text/javascript", "css": "text/css", "svg": "image/svg+xml",
                 "png": "image/png", "ttf": "font/ttf", "txt": "text/plain"]
    func webView(_ view: WKWebView, start task: WKURLSchemeTask) {
        let url = task.request.url!
        let file = root.appendingPathComponent(url.path)
        let found = try? Data(contentsOf: file)
        var data = found ?? Data()
        if reduce, ["css", "html"].contains(file.pathExtension), let text = String(data: data, encoding: .utf8) {
            data = Data(text.replacingOccurrences(of: motionQuery, with: always, options: .regularExpression).utf8)
        }
        task.didReceive(HTTPURLResponse(url: url, statusCode: found == nil ? 404 : 200, httpVersion: nil, headerFields: [
            "Content-Type": types[file.pathExtension] ?? "application/octet-stream", "Content-Length": "\(data.count)"])!)
        task.didReceive(data)
        task.didFinish()
    }
    func webView(_ view: WKWebView, stop task: WKURLSchemeTask) {}
}

// `await webkit.messageHandlers.pointer.postMessage({x, y})` rests a pointer on
// the page, so :hover is real. Only the view gets the event.
final class Pointer: NSObject, WKScriptMessageHandlerWithReply {
    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        let move = NSSelectorFromString("_simulateMouseMove:")
        guard let view = message.webView, let window = view.window, view.responds(to: move),
              let at = message.body as? [String: Double], let x = at["x"], let y = at["y"],
              let event = NSEvent.mouseEvent(with: .mouseMoved, location: NSPoint(x: x, y: view.bounds.height - y),
                                             modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: 0,
                                             clickCount: 0, pressure: 0)
        else { return replyHandler(nil, "this WebKit cannot rest a pointer on the page") }
        view.perform(move, with: event)
        replyHandler(true, nil)
    }
}

// The page is told its window is the active one, so focus works. The window is
// never made key: the person's keyboard stays with their own app.
final class Stage: NSWindow {
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
}

func makeWindow(_ job: Job) -> (Stage, WKWebView) {
    let setup = WKWebViewConfiguration()
    setup.setURLSchemeHandler(Files(reduce: job.reduce), forURLScheme: "tauri")
    setup.websiteDataStore = .nonPersistent()
    setup.userContentController.addScriptMessageHandler(Pointer(), contentWorld: .page, name: "pointer")
    // A page off the screen keeps its timers at full speed.
    if #available(macOS 14.0, *) { setup.preferences.inactiveSchedulingPolicy = .none }
    if job.reduce {
        setup.userContentController.addUserScript(WKUserScript(source: """
            { const real = matchMedia.bind(window);
              window.matchMedia = (query) => real(query.replace(/\(motionQuery)/, "\(always)")); }
            """, injectionTime: .atDocumentStart, forMainFrameOnly: false))
    }
    let view = WKWebView(frame: NSRect(x: 0, y: 0, width: job.width, height: job.height), configuration: setup)
    if view.responds(to: NSSelectorFromString("_setWindowOcclusionDetectionEnabled:")) {
        view.setValue(false, forKey: "windowOcclusionDetectionEnabled")
    }
    let window = Stage(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = view
    window.setFrameOrigin(NSPoint(x: -20000, y: -20000))
    window.orderFrontRegardless()
    window.makeFirstResponder(view)
    return (window, view)
}

func shoot(_ view: WKWebView, _ job: Job, then done: @escaping () -> Void) {
    guard let shots = shots else { return done() }
    view.evaluateJavaScript("document.getElementById('\(reportId)')?.remove()") { _, _ in
        view.takeSnapshot(with: nil) { image, _ in
            if let tiff = image?.tiffRepresentation, let bitmap = NSBitmapImageRep(data: tiff) {
                try? bitmap.representation(using: .png, properties: [:])?
                    .write(to: shots.appendingPathComponent(job.name + ".png"))
            }
            done()
        }
    }
}

func next() {
    guard !jobs.isEmpty else {
        running -= 1
        if running == 0 { exit(0) }
        return
    }
    let job = jobs.removeFirst()
    let (window, view) = makeWindow(job)
    view.load(URLRequest(url: URL(string: "tauri://localhost/" + job.address)!))
    let started = Date()
    func look() {
        view.evaluateJavaScript("document.getElementById('\(reportId)')?.textContent ?? ''") { value, _ in
            let report = value as? String ?? ""
            if report.isEmpty && Date().timeIntervalSince(started) < limit {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05, execute: look)
                return
            }
            try! report.write(to: out.appendingPathComponent(job.name + ".json"), atomically: true, encoding: .utf8)
            shoot(view, job) {
                window.orderOut(nil)
                window.contentView = nil
                DispatchQueue.main.async(execute: next)
            }
        }
    }
    look()
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
running = min(Int(args[5])!, jobs.count)
if running == 0 { exit(0) }
for _ in 0..<running { next() }
app.run()
