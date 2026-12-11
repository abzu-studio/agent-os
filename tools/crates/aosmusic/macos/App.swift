// aosmusic for macOS: YouTube Music without a browser, in Liquid Glass. The
// bundled `aosmusic serve` (the same daemon as on Linux) keeps the queue and
// drives mpv and yt-dlp from Homebrew; this window is one more client of its
// socket, like the companion app's music tab, connected only while it shows.
// The media keys and Control Center's Now Playing reach it too.

import MediaPlayer
import SwiftUI

struct Track {
    let id: String?
    let open: String?
    let title: String
    let by: String
    let art: String?
    let dur: String

    init(_ j: [String: Any]) {
        (id, open) = (j["id"] as? String, j["open"] as? String)
        (title, by) = (j["title"] as? String ?? "", j["by"] as? String ?? "")
        (art, dur) = (j["art"] as? String, j["dur"] as? String ?? "")
    }

    var image: URL? {
        URL(string: art.flatMap { $0.isEmpty ? nil : $0 } ?? id.map { "https://i.ytimg.com/vi/\($0)/hqdefault.jpg" } ?? "")
    }
}

struct Shelf {
    let title: String
    let items: [Track]
}

enum Side: String, CaseIterable { case home = "Home", library = "Library", likes = "Likes", next = "Up next", search, open }

/// Homebrew's folders: an app's PATH lacks them.
let brewPath = "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin"

@MainActor @Observable final class Music {
    var state: [String: Any] = [:]
    var at = Date()
    var home: [Shelf] = []
    var lists: [String: [Track]] = [:]
    var openTitle = ""
    var busy = ""
    var error = ""
    var missing: [String] = []
    @ObservationIgnored private var out: FileHandle?

    var playing: Bool { state["playing"] as? Bool ?? false }
    var dur: Double { (state["dur"] as? NSNumber)?.doubleValue ?? 0 }
    var account: Bool { state["account"] as? Bool ?? false }
    var next: [Track] { (state["next"] as? [[String: Any]] ?? []).map(Track.init) }
    /// Where the song is now: the last report, moved on while it plays.
    func pos(_ now: Date) -> Double {
        let p = (state["pos"] as? NSNumber)?.doubleValue ?? 0
        return min(dur, p + (playing ? now.timeIntervalSince(at) : 0))
    }

    init() {
        missing = ["mpv", "yt-dlp"].filter { b in
            !brewPath.split(separator: ":").contains { FileManager.default.isExecutableFile(atPath: "\($0)/\(b)") }
        }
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
            guard let fd else { error = "The music engine didn't start."; return }
            let h = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
            out = h
            send("watch")
            send("state")
            if home.isEmpty { get("home") }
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

    func get(_ l: String) {
        busy = l
        send(l)
    }

    private func take(_ line: String) {
        guard let m = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any] else { return }
        if let s = m["state"] as? [String: Any] {
            (state, at) = (s, .now)
            nowPlaying()
        } else if let l = m["list"] as? String {
            if l == "home", m["shelves"] is NSNull {
                // Signed in or out: every list is someone else's now.
                (home, lists) = ([], [:])
                get("home")
                return
            }
            if l == "home" {
                home = (m["shelves"] as? [[String: Any]] ?? []).map {
                    Shelf(title: $0["title"] as? String ?? "",
                          items: ($0["items"] as? [[String: Any]] ?? []).map(Track.init))
                }
            } else {
                lists[l] = (m["items"] as? [[String: Any]] ?? []).map(Track.init)
            }
            if l == "open" { openTitle = m["title"] as? String ?? "" }
            if busy == l { busy = "" }
        } else if let e = m["err"] as? String {
            (busy, error) = ("", e)
        }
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

@main struct AosmusicApp: App {
    @NSApplicationDelegateAdaptor(OneWindow.self) var delegate
    @State private var music = Music()
    var body: some Scene {
        Window("aosmusic", id: "main") {
            Root(music: music)
                .frame(minWidth: 900, minHeight: 600)
                .seeThrough()
                .onAppear { music.follow() }
        }
        .windowStyle(.hiddenTitleBar)
        .windowBackgroundDragBehavior(.enabled)
        .defaultSize(width: 1120, height: 720)
    }
}

func clock(_ s: Double) -> String {
    let s = Int(max(0, s))
    return "\(s / 60):" + String(format: "%02d", s % 60)
}

struct Root: View {
    let music: Music
    @State private var view = Side.home
    @State private var back = Side.home
    @State private var find = ""
    @State private var seeking: Double?
    @State private var vol: Double?

    var body: some View {
        GlassEffectContainer(spacing: 12) {
            HStack(spacing: 12) {
                playing.frame(width: 340)
                lists
            }
        }
        .padding(12)
        .padding(.top, 16)
        .onChange(of: view) { _, v in
            if v == .library || v == .likes, music.lists[v.rawValue.lowercased()] == nil { music.get(v.rawValue.lowercased()) }
        }
    }

    // MARK: Now playing

    private var playing: some View {
        let s = music.state
        let on = s["id"] != nil
        return VStack(alignment: .leading, spacing: 14) {
            Caps("Now playing")
            AsyncImage(url: URL(string: s["art"] as? String ?? "")) { i in
                i.resizable().scaledToFill()
            } placeholder: {
                Rectangle().fill(.primary.opacity(0.06))
                    .overlay(Text(on ? "" : "Nothing playing. Search on the right.").font(.callout).foregroundStyle(.secondary).padding())
            }
            .frame(width: 292, height: 292)
            .clipped()
            Text(on ? s["title"] as? String ?? "" : "YouTube Music")
                .font(.system(size: 24, weight: .semibold)).lineLimit(2)
            Text(s["by"] as? String ?? "").foregroundStyle(Color.accent).lineLimit(1)
            TimelineView(.periodic(from: .now, by: 0.5)) { t in
                let p = seeking ?? music.pos(t.date)
                VStack(spacing: 4) {
                    Slider(value: Binding(get: { p }, set: { seeking = $0 }), in: 0...max(music.dur, 1),
                           onEditingChanged: { e in
                               if !e, let v = seeking { music.send("seek \(Int(v))"); seeking = nil }
                           })
                    HStack { Text(clock(p)); Spacer(); Text(clock(music.dur)) }
                        .font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                }
            }
            .disabled(!on)
            HStack(spacing: 6) {
                key("backward.fill", "prev")
                key(music.playing ? "pause.fill" : "play.fill", "toggle", main: true)
                key("forward.fill", "next")
                key(s["liked"] as? Bool ?? false ? "heart.fill" : "heart", "like")
            }
            HStack {
                Image(systemName: "speaker.fill").foregroundStyle(.secondary)
                Slider(value: Binding(get: { vol ?? (s["vol"] as? NSNumber)?.doubleValue ?? 0 },
                                      set: { vol = $0 }), in: 0...100,
                       onEditingChanged: { e in
                           if !e, let v = vol { music.send("vol \(Int(v))"); vol = nil }
                       })
            }
            Spacer()
        }
        .padding(22)
        .frame(maxHeight: .infinity, alignment: .top)
        .pane()
    }

    private func key(_ icon: String, _ cmd: String, main: Bool = false) -> some View {
        Button { music.send(cmd) } label: {
            Image(systemName: icon).font(.title3).frame(maxWidth: .infinity, minHeight: 34)
        }
        .buttonStyle(.glass)
        .tint(main ? .accent : nil)
    }

    // MARK: Lists

    private var lists: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !music.missing.isEmpty { setup }
            HStack(spacing: 6) {
                TextField("Search YouTube Music", text: $find)
                    .textFieldStyle(.plain)
                    .padding(8)
                    .pane()
                    .onSubmit {
                        let q = find.split(whereSeparator: \.isWhitespace).joined(separator: " ")
                        guard !q.isEmpty else { return }
                        music.get("search " + q)
                        music.busy = "search"
                        view = .search
                    }
                ForEach([Side.home, .library, .likes, .next], id: \.self) { v in
                    Button(v.rawValue) { view = v }
                        .buttonStyle(.glass)
                        .tint(view == v || view == .open && back == v ? .accent : nil)
                }
            }
            ScrollView { list.frame(maxWidth: .infinity, alignment: .leading) }
            if !music.error.isEmpty {
                Text(music.error).font(.caption).foregroundStyle(Color.signal)
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .pane()
    }

    private var setup: some View {
        HStack {
            Text("aosmusic plays through mpv and yt-dlp. Install them with Homebrew:")
            Text("brew install mpv yt-dlp").font(.body.monospaced()).textSelection(.enabled)
            Spacer()
            Button("Copy") {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString("brew install mpv yt-dlp", forType: .string)
            }
            .buttonStyle(.glass)
        }
        .padding(12)
        .pane(.signal)
    }

    @ViewBuilder private var list: some View {
        let key = view.rawValue.lowercased()
        if music.busy == key || (view == .open && music.busy == "open") {
            note("Loading…")
        } else {
            switch view {
            case .home:
                if music.home.isEmpty { note("YouTube Music sent no feed. Try again in a moment.") }
                ForEach(Array(music.home.enumerated()), id: \.offset) { _, s in
                    Text(s.title).font(.title3.weight(.semibold)).padding(.top, 8)
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(alignment: .top, spacing: 14) {
                            ForEach(Array(s.items.enumerated()), id: \.offset) { _, t in card(t) }
                        }
                    }
                }
            case .library:
                if !music.account {
                    note("Sign in to bring your own feed, library and likes. Google's sign-in page opens in your browser: sign in there, then close it.")
                    Button("Sign in") { music.send("login") }.buttonStyle(.glass)
                } else {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 160), spacing: 14)], spacing: 18) {
                        ForEach(Array((music.lists["library"] ?? []).enumerated()), id: \.offset) { _, t in card(t) }
                    }
                    Button("Sign out") { music.send("logout") }.buttonStyle(.glass).padding(.top, 20)
                }
            case .next:
                if music.next.isEmpty { note("Nothing queued yet. Play a song and YouTube Music fills this.") }
                rows(music.next) { i, _ in "up \(i)" }
            case .open:
                HStack {
                    Button("Back") { view = back }.buttonStyle(.glass)
                    Text(music.openTitle).font(.title3.weight(.semibold)).lineLimit(1)
                }
                rows(music.lists["open"] ?? []) { _, t in "play \(t.id ?? "") open" }
            case .likes:
                let l = music.lists["likes"] ?? []
                if l.isEmpty { note(music.account ? "No liked songs yet." : "No likes yet. Press the heart while a song plays.") }
                rows(l) { _, t in "play \(t.id ?? "") LM" }
            case .search:
                let l = music.lists["search"] ?? []
                if l.isEmpty { note("No songs found.") }
                rows(l) { _, t in "play \(t.id ?? "")" }
            }
        }
    }

    private func note(_ s: String) -> some View {
        Text(s).foregroundStyle(.secondary).padding(.vertical, 30)
    }

    private func art(_ t: Track, _ side: CGFloat) -> some View {
        AsyncImage(url: t.image) { $0.resizable().scaledToFill() } placeholder: {
            Rectangle().fill(.primary.opacity(0.06))
        }
        .frame(width: side, height: side)
        .clipped()
    }

    /// A song plays (with its radio); anything else opens.
    private func card(_ t: Track) -> some View {
        Button {
            if let o = t.open {
                (back, view) = (view, .open)
                music.get("open \(o)")
                music.busy = "open"
            } else if let id = t.id {
                music.send("play \(id)")
            }
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                art(t, 160)
                Text(t.title).font(.callout.weight(.medium)).lineLimit(1)
                Text(t.by).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            .frame(width: 160, alignment: .leading)
        }
        .buttonStyle(.plain)
    }

    private func rows(_ l: [Track], _ cmd: @escaping (Int, Track) -> String) -> some View {
        LazyVStack(spacing: 0) {
            ForEach(Array(l.enumerated()), id: \.offset) { i, t in
                let on = t.id != nil && t.id == music.state["id"] as? String
                Button { music.send(cmd(i, t)) } label: {
                    HStack(spacing: 12) {
                        Rectangle().fill(on ? Color.accent : .clear).frame(width: 2)
                        art(t, 44)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(t.title).foregroundStyle(on ? Color.accent : .primary).lineLimit(1)
                            Text(t.by).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                        Spacer()
                        Text(t.dur).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 5)
                    .padding(.trailing, 10)
                    .background(on ? Color.accent.opacity(0.14) : .clear)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
    }
}
