// hand.swift: lab only. A real pointer and a real key on GitHub's Mac.
//   hand move X Y | double X Y | down X Y | up X Y | drag X Y TO_X TO_Y | wheel X Y NOTCHES | key CODE [cmd|shift] | hold CODE MS | screen
//   hand windows [all]
import CoreGraphics
import Foundation

let words = CommandLine.arguments
let numbers = words.dropFirst(2).compactMap(Double.init)
func at(_ i: Int) -> CGPoint { CGPoint(x: numbers[i], y: numbers[i + 1]) }
func post(_ event: CGEvent?) {
    event?.post(tap: .cghidEventTap)
    usleep(30_000)
}
func mouse(_ type: CGEventType, _ at: CGPoint) {
    post(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at, mouseButton: .left))
}

switch words[1] {
case "move": mouse(.mouseMoved, at(0))
case "double":
    mouse(.mouseMoved, at(0))
    for click in [1, 2] {
        for type in [CGEventType.leftMouseDown, .leftMouseUp] {
            let event = CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: at(0), mouseButton: .left)
            event?.setIntegerValueField(.mouseEventClickState, value: Int64(click))
            post(event)
        }
    }
case "down": mouse(.leftMouseDown, at(0))
case "up": mouse(.leftMouseUp, at(0))
case "drag":
    let (a, b) = (at(0), at(2))
    for i in 1...10 {
        let k = Double(i) / 10
        mouse(.leftMouseDragged, CGPoint(x: a.x + k * (b.x - a.x), y: a.y + k * (b.y - a.y)))
    }
case "wheel":
    mouse(.mouseMoved, at(0))
    let way: Int32 = numbers[2] < 0 ? -1 : 1
    for _ in 0..<Int(abs(numbers[2])) {
        post(CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: way, wheel2: 0, wheel3: 0))
    }
case "key":
    var held: CGEventFlags = []
    if words.contains("cmd") { held.insert(.maskCommand) }
    if words.contains("shift") { held.insert(.maskShift) }
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(numbers[0]), keyDown: down)
        event?.flags = held
        post(event)
    }
case "hold":
    // (a key that stays down comes again and again, as from a real keyboard)
    let code = CGKeyCode(numbers[0]), until = Date().addingTimeInterval(numbers[1] / 1000)
    var again = false
    while Date() < until {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: true)
        event?.setIntegerValueField(.keyboardEventAutorepeat, value: again ? 1 : 0)
        post(event)
        usleep(again ? 60_000 : 370_000)
        again = true
    }
    post(CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: false))
case "windows":
    // How many windows of Patina one can see; "windows all": whose windows there are, a question from macOS among them. The window
    // server says it, so an app that hangs can't hold this up.
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    let all = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
    func owner(_ window: [String: Any]) -> String { window[kCGWindowOwnerName as String] as? String ?? "?" }
    func side(_ window: [String: Any], _ name: String) -> Double {
        let bounds = window[kCGWindowBounds as String] as? [String: Any]
        return (bounds?[name] as? NSNumber)?.doubleValue ?? 0
    }
    if words.contains("all") {
        for window in all { print("  \(owner(window)), \(side(window, "Width")) by \(side(window, "Height"))") }
    } else {
        print(all.filter { owner($0) == "Patina" && side($0, "Height") > 200 }.count)
    }
case "screen": print(Int(CGDisplayBounds(CGMainDisplayID()).width))
default: print("what?")
}
