// puppet.swift: lab only. A hand on a real mouse and a real keyboard, on GitHub's Mac. It reads one command a line and answers
// each with "ok SECONDS" (the Mac's own clock) when it is done:
//   go X Y SECONDS        there, the way a hand goes: quick in the middle, in a slight bow, a little past it and back
//   pull X Y SECONDS      the same with the button held, without going past
//   down | up             the button
//   wheel NOTCHES SECONDS slow, quick, slow
//   key CODE [cmd] [shift]
//   type SECONDS TEXT     letter by letter, not evenly
//   until SECONDS | rest SECONDS | where
//   screen | modes | mode WIDE HIGH PIXELS_WIDE
import AppKit
import CoreGraphics
import Foundation

setbuf(stdout, nil)
var ratio = mach_timebase_info_data_t()
mach_timebase_info(&ratio)
func now() -> Double { Double(mach_absolute_time()) * Double(ratio.numer) / Double(ratio.denom) / 1e9 }
func until(_ t: Double) { if t > now() { mach_wait_until(UInt64(t * 1e9 * Double(ratio.denom) / Double(ratio.numer))) } }

let source = CGEventSource(stateID: .hidSystemState)
var at = CGEvent(source: nil)?.location ?? .zero
var held = false
var luck = SystemRandomNumberGenerator()
func about(_ low: Double, _ high: Double) -> Double { Double.random(in: low...high, using: &luck) }

func place(_ p: CGPoint) {
    at = p
    CGEvent(mouseEventSource: source, mouseType: held ? .leftMouseDragged : .mouseMoved, mouseCursorPosition: p, mouseButton: .left)?
        .post(tap: .cghidEventTap)
}
/// 120 places a second from here to there: a hand's speed is a bell (the smoothest change of force), its way a slight bow.
func glide(_ to: CGPoint, _ secs: Double, bow: Double) {
    let (a, begun) = (at, now())
    let (dx, dy) = (to.x - a.x, to.y - a.y)
    let steps = max(Int(secs * 120), 1)
    for i in 1...steps {
        let t = Double(i) / Double(steps)
        let s = t * t * t * (10 - 15 * t + 6 * t * t)
        let side = bow * sin(.pi * s)
        until(begun + secs * t)
        place(CGPoint(x: a.x + s * dx - side * dy, y: a.y + s * dy + side * dx))
    }
}
func go(_ to: CGPoint, _ secs: Double) {
    let far = hypot(to.x - at.x, to.y - at.y)
    let bow = about(0.03, 0.08) * (Bool.random(using: &luck) ? 1 : -1)
    guard far > 60 else { return glide(to, secs, bow: bow) }
    // (the first throw misses by a little, and the eye corrects it)
    let past = min(0.035 * far, 12) * about(0.5, 1.0), aside = min(0.02 * far, 7) * about(-1, 1)
    let (ux, uy) = ((to.x - at.x) / far, (to.y - at.y) / far)
    glide(CGPoint(x: to.x + past * ux - aside * uy, y: to.y + past * uy + aside * ux), 0.78 * secs, bow: bow)
    until(now() + 0.03)
    glide(to, 0.22 * secs, bow: 0)
}
func key(_ code: Int, _ flags: CGEventFlags, _ text: String? = nil, hold: Double = 0.07) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(code), keyDown: down)
        event?.flags = flags
        if let text {
            var letters = Array(text.utf16)
            event?.keyboardSetUnicodeString(stringLength: letters.count, unicodeString: &letters)
        }
        event?.post(tap: .cghidEventTap)
        if down { until(now() + hold) }
    }
}
func modes() -> [CGDisplayMode] {
    let all = [kCGDisplayShowDuplicateLowResolutionModes: true] as CFDictionary
    return CGDisplayCopyAllDisplayModes(CGMainDisplayID(), all) as? [CGDisplayMode] ?? []
}
/// Where a letter lies on an American keyboard.
let keys: [Character: Int] = ["a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12, "w": 13,
                              "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37, "j": 38, "k": 40, "n": 45,
                              "m": 46, " ": 49]

while let line = readLine() {
    let words = line.split(separator: " ").map(String.init)
    guard let what = words.first else { continue }
    let n = words.dropFirst().compactMap(Double.init)
    switch what {
    case "go" where n.count == 3: go(CGPoint(x: n[0], y: n[1]), n[2])
    case "pull" where n.count == 3: glide(CGPoint(x: n[0], y: n[1]), n[2], bow: about(-0.03, 0.03))
    case "down", "up":
        held = what == "down"
        CGEvent(mouseEventSource: source, mouseType: held ? .leftMouseDown : .leftMouseUp, mouseCursorPosition: at, mouseButton: .left)?
            .post(tap: .cghidEventTap)
    case "wheel" where n.count == 2:
        let (count, begun) = (Int(abs(n[0])), now())
        for i in 0..<count {
            // (as a finger pushes a wheel: slow, quick, slow)
            let t = (Double(i) + 0.5) / Double(count)
            until(begun + n[1] * (0.5 + asin(2 * t - 1) / .pi))
            CGEvent(scrollWheelEvent2Source: source, units: .line, wheelCount: 1, wheel1: n[0] < 0 ? -1 : 1, wheel2: 0, wheel3: 0)?
                .post(tap: .cghidEventTap)
        }
        until(begun + n[1])
    case "key" where n.count == 1:
        var flags: CGEventFlags = []
        if words.contains("cmd") { flags.insert(.maskCommand) }
        if words.contains("shift") { flags.insert(.maskShift) }
        key(Int(n[0]), flags)
    case "type" where words.count > 2:
        let text = Array(line.split(separator: " ", maxSplits: 2)[2])
        for letter in text {
            let small = Character(letter.lowercased())
            key(keys[small] ?? 0, letter == small ? [] : .maskShift, String(letter), hold: 0.04)
            until(now() + n[0] / Double(text.count) * about(0.5, 1.5) - 0.04)
        }
    case "until" where n.count == 1: until(n[0])
    case "rest" where n.count == 1: until(now() + n[0])
    case "where": print("at \(at.x) \(at.y)")
    case "screen":
        let all = CGDisplayBounds(CGMainDisplayID()), mode = CGDisplayCopyDisplayMode(CGMainDisplayID())
        print("screen \(Int(all.width)) \(Int(all.height)) \(mode?.pixelWidth ?? 0) \(mode?.pixelHeight ?? 0) \(mode?.refreshRate ?? 0)")
    case "modes":
        for m in modes() { print("   \(m.width) x \(m.height), pixels \(m.pixelWidth) x \(m.pixelHeight), \(m.refreshRate) Hz") }
    case "mode" where n.count == 3:
        var change: CGDisplayConfigRef?
        guard let m = modes().first(where: { $0.width == Int(n[0]) && $0.height == Int(n[1]) && $0.pixelWidth == Int(n[2]) }),
              CGBeginDisplayConfiguration(&change) == .success else { print("NO such mode"); break }
        CGConfigureDisplayWithDisplayMode(change, CGMainDisplayID(), m, nil)
        print("mode: \(CGCompleteDisplayConfiguration(change, .permanently).rawValue)")
    default: print("WHAT? \(line)")
    }
    print("ok \(now())")
}
