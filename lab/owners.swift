import CoreGraphics
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
all.forEach { print($0[kCGWindowOwnerName as String] as? String ?? "?") }
