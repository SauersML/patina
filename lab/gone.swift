// gone.swift: lab only. What windows of a program are on the screen of GitHub's Mac?
//   gone there PID     their numbers
//   gone watch PID     "window TIME" once there is none any more, "program TIME" once it has ended
import CoreGraphics
import Foundation

let pid = Int32(CommandLine.arguments[2])!
func windows() -> [Int] {
    let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
    let mine = (all as? [[String: Any]] ?? []).filter { window in
        let size = window[kCGWindowBounds as String] as? [String: Double] ?? [:]
        return window[kCGWindowOwnerPID as String] as? Int32 == pid && size["Width"] ?? 0 > 300
    }
    return mine.compactMap { $0[kCGWindowNumber as String] as? Int }
}
func say(_ what: String) {
    print(what, Date().timeIntervalSince1970)
    fflush(stdout)
}

if CommandLine.arguments[1] == "there" {
    windows().forEach { print($0) }
} else {
    var seen = true
    while kill(pid, 0) == 0 {
        if seen && windows().isEmpty {
            seen = false
            say("window")
        }
        usleep(5_000)
    }
    if seen { say("window") }
    say("program")
}
