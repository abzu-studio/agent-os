// The Agent OS kit for macOS apps: Liquid Glass panes, the Agent OS colours,
// type, traces and meters, and the engine: the tool's own Rust binary, bundled
// in Contents/Helpers, run once per command or, for a live feed, only while a
// window is on screen.
// Every macOS app compiles this file once with its own App.swift
// (scripts/macos-app); nothing here knows one tool.
//
// Why Swift here, against "Rust first": Liquid Glass bends and blurs what is
// behind the window, and only the system's own glass (macOS 26) can see there,
// drawn by the window server on the GPU. A Rust shell could only fake it over
// its own pixels. So the shell is the thinnest SwiftUI, and all the logic stays
// in the tool's Rust code, shared with Linux.

import AppKit
import Observation
import SwiftUI

// MARK: Colours: ultramarine accent, orchid signal for agents (night, day).

extension Color {
    init(night: UInt32, day: UInt32) {
        self.init(nsColor: NSColor(name: nil) { a in
            let v = a.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? night : day
            return NSColor(
                srgbRed: CGFloat(v >> 16 & 255) / 255, green: CGFloat(v >> 8 & 255) / 255,
                blue: CGFloat(v & 255) / 255, alpha: 1)
        })
    }
    static let accent = Color(night: 0x7d87f5, day: 0x2b39c0)
    static let signal = Color(night: 0xe58bd6, day: 0xa42a8f)
}

// MARK: Glass: square panes, as everywhere in Agent OS.

extension View {
    /// A Liquid Glass pane over whatever is behind the window, optionally tinted.
    func pane(_ tint: Color? = nil, interactive: Bool = false) -> some View {
        var g = Glass.regular
        if let tint { g = g.tint(tint.opacity(0.22)) }
        if interactive { g = g.interactive() }
        return glassEffect(g, in: Rectangle())
    }
}

/// Makes the hosting window see-through, so its glass panes show the desktop
/// behind them (the gaps between panes let clicks through to it).
struct SeeThrough: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            guard let w = window else { return }
            (w.isOpaque, w.backgroundColor) = (false, .clear)
        }
    }
    func makeNSView(context _: Context) -> NSView { Probe() }
    func updateNSView(_: NSView, context _: Context) {}
}

extension View {
    func seeThrough() -> some View {
        containerBackground(.clear, for: .window).background(SeeThrough())
    }
}

/// A spaced caps label.
struct Caps: View {
    let text: String
    var color: Color = .secondary
    init(_ text: String, _ color: Color = .secondary) { (self.text, self.color) = (text, color) }
    var body: some View {
        Text(text.uppercased())
            .font(.system(size: 11, weight: .medium, design: .monospaced))
            .tracking(1.6)
            .foregroundStyle(color)
    }
}

/// A big light number with its unit, rolling as it changes.
struct Big: View {
    let value: String
    let unit: String
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            Text(value)
                .font(.system(size: 64, weight: .ultraLight))
                .monospacedDigit()
                .contentTransition(.numericText())
            Text(unit).font(.system(size: 22, weight: .light)).foregroundStyle(.secondary)
        }
        .animation(.smooth, value: value)
    }
}

/// The last minute of a value (0...1), a sample a second.
struct Hist {
    static let size = 60
    private(set) var v: [Double] = []
    mutating func push(_ x: Double) {
        v.append(min(max(x, 0), 1))
        if v.count > Hist.size { v.removeFirst() }
    }
}

/// A history as a line over a fading area, newest at the right edge.
struct Trace: View {
    let hist: Hist
    let color: Color
    var body: some View {
        Canvas { ctx, size in
            let v = hist.v
            guard v.count > 1 else { return }
            let step = size.width / Double(Hist.size - 1)
            let x0 = size.width - step * Double(v.count - 1)
            var line = Path()
            for (i, y) in v.enumerated() {
                let p = CGPoint(x: x0 + step * Double(i), y: size.height * (1 - y))
                if i == 0 { line.move(to: p) } else { line.addLine(to: p) }
            }
            var area = line
            area.addLine(to: CGPoint(x: size.width, y: size.height))
            area.addLine(to: CGPoint(x: x0, y: size.height))
            area.closeSubpath()
            ctx.fill(area, with: .linearGradient(
                Gradient(colors: [color.opacity(0.42), color.opacity(0)]),
                startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
            ctx.stroke(line, with: .color(color), lineWidth: 1.5)
        }
    }
}

/// A thin square meter (0...1).
struct Meter: View {
    let value: Double
    var color: Color = .accent
    var body: some View {
        GeometryReader { g in
            ZStack(alignment: .leading) {
                Rectangle().fill(.primary.opacity(0.08))
                Rectangle().fill(color).frame(width: g.size.width * min(max(value, 0), 1))
            }
        }
        .frame(height: 3)
        .animation(.smooth, value: value)
    }
}

func bytes(_ b: Double) -> String {
    let (gb, mb): (Double, Double) = (1_073_741_824, 1_048_576)
    return b >= gb ? String(format: "%.1f GB", b / gb) : String(format: "%.0f MB", b / mb)
}

// MARK: The engine.

/// The tool's own binaries live in the app, beside the shell.
func helperURL(_ name: String) -> URL {
    Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/\(name)")
}

/// Run a bundled binary once, off the main thread: its stdout, and whether it
/// succeeded. `input` goes to its stdin.
func helper(_ name: String, _ args: [String], input: Data? = nil) async -> (out: Data, ok: Bool) {
    await Task.detached {
        let p = Process()
        p.executableURL = helperURL(name)
        p.arguments = args
        let out = Pipe(), inp = Pipe()
        (p.standardOutput, p.standardError) = (out, FileHandle.nullDevice)
        if input != nil { p.standardInput = inp }
        guard (try? p.run()) != nil else { return (Data(), false) }
        if let input {
            try? inp.fileHandleForWriting.write(contentsOf: input)
            try? inp.fileHandleForWriting.close()
        }
        let d = (try? out.fileHandleForReading.readToEnd()) ?? Data()
        p.waitUntilExit()
        return (d, p.terminationStatus == 0)
    }.value
}

/// The tool's Rust binary, run with `args` while any window of the app is on
/// screen and stopped when none is (hidden, minimised, covered): one JSON
/// object per line, handed to `onLine` on the main thread.
@MainActor @Observable final class Engine {
    @ObservationIgnored var onLine: (([String: Any]) -> Void)?
    private(set) var running = false
    @ObservationIgnored private var proc: Process?
    @ObservationIgnored private let name: String
    @ObservationIgnored private let args: [String]

    init(_ name: String, _ args: [String]) {
        (self.name, self.args) = (name, args)
        NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeOcclusionStateNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.follow() }
        }
    }

    /// Start or stop with the app's visibility.
    func follow() {
        NSApp.occlusionState.contains(.visible) ? start() : stop()
    }

    func start() {
        guard proc == nil else { return }
        let p = Process()
        p.executableURL = helperURL(name)
        p.arguments = args
        let out = Pipe()
        (p.standardOutput, p.standardError) = (out, FileHandle.nullDevice)
        // Lines are read off the main thread and decoded on it (one a second).
        let take: @MainActor (String) -> Void = { [weak self] line in
            guard let j = try? JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any]
            else { return }
            self?.onLine?(j)
        }
        Task.detached {
            for try await line in out.fileHandleForReading.bytes.lines { await take(line) }
        }
        p.terminationHandler = { [weak self] p in
            DispatchQueue.main.async {
                guard let self, self.proc === p else { return }
                (self.proc, self.running) = (nil, false)
            }
        }
        do {
            try p.run()
            (proc, running) = (p, true)
        } catch {
            running = false
        }
    }

    func stop() {
        proc?.terminate()
        (proc, running) = (nil, false)
    }
}

/// Quit with the last window, as a single-window tool does.
final class OneWindow: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool { true }
}
