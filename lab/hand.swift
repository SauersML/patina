// hand.swift: lab only. A real pointer and a real key on GitHub's Mac.
//   hand move X Y | down X Y | up X Y | drag X Y TO_X TO_Y | wheel X Y NOTCHES | key CODE [cmd|shift] | screen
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
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(numbers[0]), keyDown: down)
        event?.flags = words.contains("cmd") ? .maskCommand : words.contains("shift") ? .maskShift : []
        post(event)
    }
case "screen": print(Int(CGDisplayBounds(CGMainDisplayID()).width))
default: print("what?")
}
