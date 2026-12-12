// aostop for macOS: the task manager with AI agents' share of the machine.
// The page is App.tsx; the numbers come from `aostop --feed` (the same Rust
// code and JSON as the companion app's task tab), run only while it shows.

import AppKit

@main @MainActor enum App {
    static let page = Page()
    static let engine = Engine("aostop", ["--feed"], to: page)
    static var win: NSWindow?

    static func main() {
        run {
            // End: {kill: pid, sig: 15}, then 9 for a process that ignored it.
            page.onMessage = { m in
                if let pid = m["kill"] as? NSNumber, let sig = m["sig"] as? NSNumber { kill(pid.int32Value, sig.int32Value) }
            }
            win = window("aostop", page, size: NSSize(width: 1080, height: 720), min: NSSize(width: 760, height: 520))
            engine.follow()
        }
    }
}
