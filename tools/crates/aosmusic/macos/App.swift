// aosmusic for macOS: YouTube Music without a browser. The page is App.tsx.
// The bundled `aosmusic serve` (the same daemon as on Linux) keeps the queue
// and drives mpv and yt-dlp from Homebrew; this app is one more client of its
// socket, like the companion app's music tab, connected only while it shows,
// and hands the page every line. The media keys and Control Center's Now
// Playing reach the daemon too.

import AppKit
import MediaPlayer

/// Homebrew's folders: an app's PATH lacks them.
let brewPath = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"

@MainActor final class Music {
    let page: Page
    private var state: [String: Any] = [:]
    private var at = Date()
    private var missing: [String] = []
    private var out: FileHandle?

    var playing: Bool { state["playing"] as? Bool ?? false }
    var dur: Double { (state["dur"] as? NSNumber)?.doubleValue ?? 0 }
    /// Where the song is now: the last report, moved on while it plays.
    func pos(_ now: Date) -> Double {
        let p = (state["pos"] as? NSNumber)?.doubleValue ?? 0
        return min(dur, p + (playing ? now.timeIntervalSince(at) : 0))
    }

    init(_ page: Page) {
        self.page = page
        missing = ["mpv", "yt-dlp"].filter { b in
            !brewPath.split(separator: ":").contains { FileManager.default.isExecutableFile(atPath: "\($0)/\(b)") }
        }
        page.feed(["missing": missing])
        NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeOcclusionStateNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.follow() }
        }
        let rc = MPRemoteCommandCenter.shared()
        for (c, cmd) in [(rc.togglePlayPauseCommand, "toggle"), (rc.playCommand, "play"),
                         (rc.pauseCommand, "pause"), (rc.nextTrackCommand, "next"),
                         (rc.previousTrackCommand, "prev")] {
            c.addTarget { [weak self] _ in
                MainActor.assumeIsolated { self?.send(cmd) }
                return .success
            }
        }
    }

    /// Watch while the window shows; the music plays on without it.
    func follow() {
        NSApp.occlusionState.contains(.visible) ? connect() : disconnect()
    }

    private static func socket() -> Int32? {
        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { return nil }
        var a = sockaddr_un()
        a.sun_family = sa_family_t(AF_UNIX)
        let path = Array((NSTemporaryDirectory() + "aosmusic.sock").utf8CString)
        withUnsafeMutableBytes(of: &a.sun_path) { b in
            for (i, c) in path.prefix(b.count - 1).enumerated() { b[i] = UInt8(bitPattern: c) }
        }
        let r = withUnsafePointer(to: &a) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        if r != 0 { close(fd); return nil }
        return fd
    }

    func connect() {
        guard out == nil, missing.isEmpty else { return }
        Task {
            var fd = Music.socket()
            if fd == nil {
                // Not running: start the daemon, which exits on its own when idle.
                let p = Process()
                p.executableURL = helperURL("aosmusic")
                p.arguments = ["serve"]
                var env = ProcessInfo.processInfo.environment
                env["PATH"] = brewPath
                p.environment = env
                (p.standardOutput, p.standardError) = (FileHandle.nullDevice, FileHandle.nullDevice)
                try? p.run()
                for _ in 0..<50 where fd == nil {
                    try? await Task.sleep(for: .milliseconds(60))
                    fd = Music.socket()
                }
            }
            guard let fd else { return page.feed(["err": "The music engine didn't start."]) }
            let h = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
            out = h
            send("watch")
            send("state")
            let take: @MainActor (String) -> Void = { [weak self] l in self?.take(l) }
            let gone: @MainActor () -> Void = { [weak self] in if self?.out === h { self?.out = nil } }
            Task.detached {
                for try await l in h.bytes.lines { await take(l) }
                await gone()
            }
        }
    }

    func disconnect() {
        try? out?.close()
        out = nil
    }

    /// A command; with the window hidden (the media keys), on a connection of its own.
    func send(_ c: String) {
        let d = Data((c + "\n").utf8)
        if let out {
            try? out.write(contentsOf: d)
        } else if let fd = Music.socket() {
            _ = d.withUnsafeBytes { write(fd, $0.baseAddress, $0.count) }
            close(fd)
        }
    }

    /// Every line goes to the page; the state also to Control Center.
    private func take(_ line: String) {
        page.feed(line)
        guard line.hasPrefix("{\"state\""),
              let m = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any],
              let s = m["state"] as? [String: Any] else { return }
        (state, at) = (s, .now)
        nowPlaying()
    }

    /// Control Center and the media keys.
    private func nowPlaying() {
        let c = MPNowPlayingInfoCenter.default()
        guard state["id"] != nil else {
            (c.nowPlayingInfo, c.playbackState) = (nil, .stopped)
            return
        }
        c.nowPlayingInfo = [
            MPMediaItemPropertyTitle: state["title"] as? String ?? "",
            MPMediaItemPropertyArtist: state["by"] as? String ?? "",
            MPMediaItemPropertyPlaybackDuration: dur,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: pos(.now),
            MPNowPlayingInfoPropertyPlaybackRate: playing ? 1.0 : 0.0,
        ]
        c.playbackState = playing ? .playing : .paused
    }
}

@main @MainActor enum App {
    static let page = Page()
    static let music = Music(page)
    static var win: NSWindow?

    static func main() {
        run {
            page.onMessage = { m in
                if let c = m["cmd"] as? String { music.send(c) }
                if m["copy"] != nil {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString("brew install mpv yt-dlp", forType: .string)
                }
            }
            win = window("aosmusic", page, size: NSSize(width: 1180, height: 760), min: NSSize(width: 900, height: 560))
            music.follow()
        }
    }
}
