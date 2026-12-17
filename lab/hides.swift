// hides.swift: lab only. A window has to go at once, and then its program's main thread is busy for three seconds.
// Which way does the window really leave the screen?
//   hides WAY          a program with one window, that goes this way after two seconds
//   hides watch PID    when its window is gone, who is in front a second later, when it has ended
import AppKit
import QuartzCore

let words = CommandLine.arguments
if words[1] == "watch" {
    let pid = Int32(words[2])!
    func isThere() -> Bool {
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        return (all as? [[String: Any]] ?? []).contains { w in
            let size = w[kCGWindowBounds as String] as? [String: Double] ?? [:]
            return w[kCGWindowOwnerPID as String] as? Int32 == pid && size["Width"] ?? 0 > 300
        }
    }
    let begin = Date()
    while !isThere() && kill(pid, 0) == 0 && Date().timeIntervalSince(begin) < 10 { usleep(5_000) }
    var gone: Double?
    while kill(pid, 0) == 0 {
        if gone == nil && !isThere() { gone = Date().timeIntervalSince1970 }
        usleep(5_000)
    }
    print("gone \(gone ?? 0) ended \(Date().timeIntervalSince1970)")
    exit(0)
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 800, height: 500), styleMask: [.titled, .closable],
                      backing: .buffered, defer: false)
window.contentView!.wantsLayer = true
window.contentView!.layer!.backgroundColor = NSColor.orange.cgColor
window.makeKeyAndOrderFront(nil)
app.activate(ignoringOtherApps: true)
func go() {
    let then = Date().timeIntervalSince1970
    let ways = words[1].split(separator: "+")
    for way in ways {
        switch way {
        case "hide": app.hide(nil)
        case "out": app.windows.forEach { $0.orderOut(nil) }
        case "clear": app.windows.forEach { $0.alphaValue = 0 }
        case "flush": CATransaction.flush()
        case "deactivate": app.deactivate()
        case "accessory": app.setActivationPolicy(.accessory)
        case "loop": RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.02))
        default: fatalError(String(way))
        }
    }
    let took = Date().timeIntervalSince1970 - then
    print("then \(then) took \(took)")
    fflush(stdout)
    sleep(3)
    exit(0)
}
DispatchQueue.main.asyncAfter(deadline: .now() + 2) { go() }
app.run()
