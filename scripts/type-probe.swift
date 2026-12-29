//! Posts real keycodes, so the tap sees a keyboard rather than a script.
//! Verify typing end to end without any Accessibility grant:
//!   swiftc -O scripts/type-probe.swift -o /tmp/type-probe && /tmp/type-probe "tieengs vieejt"
import CoreGraphics
import Foundation
let map: [Character: CGKeyCode] = ["a":0,"s":1,"d":2,"f":3,"h":4,"g":5,"z":6,"x":7,"c":8,"v":9,
 "b":11,"q":12,"w":13,"e":14,"r":15,"y":16,"t":17,"o":31,"u":32,"i":34,"p":35,"l":37,"j":38,
 "k":40,"n":45,"m":46," ":49]
let s = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "abc"
for ch in s {
    guard let code = map[ch] else { continue }
    for down in [true, false] {
        if let e = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down) {
            e.post(tap: .cghidEventTap)
        }
    }
    usleep(20_000)
}
