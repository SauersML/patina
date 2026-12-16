// eye screen | eye window PID | eye click X Y (points on the screen, from the top left)
import AppKit

let words = CommandLine.arguments
switch words[1] {
case "screen":
    for screen in NSScreen.screens {
        print("screen", screen.frame, "free", screen.visibleFrame, "scale", screen.backingScaleFactor)
    }
case "window":
    let seen = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
    for window in seen as? [[String: Any]] ?? []
    where window["kCGWindowOwnerPID"] as? Int == Int(words[2]) && window["kCGWindowLayer"] as? Int == 0 {
        let at = window["kCGWindowBounds"] as! [String: Double]
        print(window["kCGWindowNumber"] as! Int, Int(at["X"]!), Int(at["Y"]!), Int(at["Width"]!), Int(at["Height"]!))
        exit(0)
    }
    exit(1)
case "click":
    let at = CGPoint(x: Double(words[2])!, y: Double(words[3])!)
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: .left)!.post(tap: .cghidEventTap)
        usleep(150_000)
    }
default:
    exit(2)
}
