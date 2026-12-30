// A self-contained end-to-end check for the macOS transport.
//
//   swift scripts/type-probe.swift "tieengs vieejt" [interval-ms] [expected]
//
// It opens its own window with one text field, makes that window frontmost,
// posts the given keys as real, unmarked key events (a null event source, so
// the goKeys tap sees a keyboard rather than its own output), waits for the
// last one to be delivered, prints what the field holds and exits. Nothing else
// is needed: no input-source change, no app to install, and it never types into
// a window it did not open. Exit status is 1 when `expected` is given and the
// field does not match it.
//
// The interval defaults to 8 ms, which is faster than a person types: keys
// arrive back to back, which is the case the tap's posting order must survive.
import AppKit
import CoreGraphics

let keycodes: [Character: CGKeyCode] = [
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9,
    "b": 11, "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19,
    "3": 20, "4": 21, "6": 22, "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28,
    "0": 29, "]": 30, "o": 31, "u": 32, "[": 33, "i": 34, "p": 35, "l": 37, "j": 38,
    "'": 39, "k": 40, ";": 41, "\\": 42, ",": 43, "/": 44, "n": 45, "m": 46, ".": 47,
    "`": 50, " ": 49,
]

/// One key press to post: the virtual keycode and any modifier flags.
struct Stroke {
    let code: CGKeyCode
    let shift: Bool
}

/// Map the input string to keycodes; uppercase letters need Shift, and a
/// character with no key on a US layout is reported instead of dropped.
func strokes(of input: String) -> [Stroke] {
    var strokes: [Stroke] = []
    for character in input {
        var shift = false
        var lookup = character
        if character.isUppercase {
            shift = true
            lookup = Character(character.lowercased())
        }
        guard let code = keycodes[lookup] else {
            FileHandle.standardError.write(
                "type-probe: no key types \(String(reflecting: String(character)))\n".data(using: .utf8)!
            )
            exit(2)
        }
        strokes.append(Stroke(code: code, shift: shift))
    }
    return strokes
}

let arguments = CommandLine.arguments
let input = arguments.count > 1 ? arguments[1] : "tieengs vieejt"
let intervalMs = arguments.count > 2 ? (Double(arguments[2]) ?? 8) : 8
let expected: String? = arguments.count > 3 ? arguments[3] : nil
let strokesToPost = strokes(of: input)
let step = max(intervalMs, 1) / 1000

final class Probe: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    var field: NSTextField!

    func applicationDidFinishLaunching(_ notification: Notification) {
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 420, height: 96),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        window.title = "goKeys type probe"
        window.level = .floating
        field = NSTextField(frame: NSRect(x: 12, y: 12, width: 396, height: 34))
        field.font = NSFont.systemFont(ofSize: 22)
        field.placeholderString = "typed text lands here"
        window.contentView?.addSubview(field)
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        window.makeFirstResponder(field)
        // Let the window server hand focus over before the first key.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { self.type() }
    }

    func type() {
        for (index, stroke) in strokesToPost.enumerated() {
            DispatchQueue.main.asyncAfter(deadline: .now() + Double(index) * step) {
                for keyDown in [true, false] {
                    guard let event = CGEvent(
                        keyboardEventSource: nil,
                        virtualKey: stroke.code,
                        keyDown: keyDown
                    ) else { continue }
                    if stroke.shift {
                        event.flags = [.maskShift]
                    }
                    event.post(tap: .cghidEventTap)
                }
            }
        }
        let settle = Double(strokesToPost.count) * step + 0.5
        DispatchQueue.main.asyncAfter(deadline: .now() + settle) { self.finish() }
    }

    func finish() {
        let typed = field.stringValue
        print(typed)
        guard let expected else { exit(0) }
        if typed == expected {
            exit(0)
        }
        FileHandle.standardError.write(
            "type-probe: expected \(String(reflecting: expected)), field holds \(String(reflecting: typed))\n"
                .data(using: .utf8)!
        )
        exit(1)
    }
}

let app = NSApplication.shared
let probe = Probe()
app.delegate = probe
app.setActivationPolicy(.regular)
app.run()
