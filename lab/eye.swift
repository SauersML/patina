// eye screen | eye window PID | eye click X Y | eye drag X Y RIGHT DOWN | eye icon FILE OUT.png [SIZE]
// (points on the screen, from the top left; `icon` is what Finder shows for a file)
import AppKit

let words = CommandLine.arguments

func mouse(_ kind: CGEventType, _ x: Double, _ y: Double) {
    let at = CGPoint(x: x, y: y)
    CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: .left)!.post(tap: .cghidEventTap)
    usleep(60_000)
}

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
    let (x, y) = (Double(words[2])!, Double(words[3])!)
    for kind in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] { mouse(kind, x, y) }
case "drag":
    let (x, y, right, down) = (Double(words[2])!, Double(words[3])!, Double(words[4])!, Double(words[5])!)
    mouse(.mouseMoved, x, y)
    mouse(.leftMouseDown, x, y)
    for i in 1...10 { mouse(.leftMouseDragged, x + right * Double(i) / 10, y + down * Double(i) / 10) }
    mouse(.leftMouseUp, x + right, y + down)
case "icon":
    let icon = NSWorkspace.shared.icon(forFile: words[2])
    let size = words.count > 4 ? Int(words[4])! : 512
    let bits = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bits)
    icon.draw(in: NSRect(x: 0, y: 0, width: size, height: size))
    try! bits.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: words[3]))
default:
    exit(2)
}
