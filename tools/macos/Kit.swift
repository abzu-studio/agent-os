// The Agent OS Mac apps' shared kit. An app is a window (or a menu-bar panel)
// of the system's WebKit showing its page, built with the Liquid Glass React
// kit (tools/macos/web, its WebGL glass), over the tool's own Rust binary in
// Contents/Helpers. The page and the app talk through window.aos.feed (in)
// and webkit.messageHandlers.aos (out); see tools/macos/web/src/shell.tsx.

import AppKit
import WebKit

// MARK: The page.

/// The app's page, served from Resources/web over app:// (its module scripts
/// need an origin; file:// gives none).
@MainActor final class Page: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    let view: WKWebView
    /// Every message the page sends.
    var onMessage: ([String: Any]) -> Void = { _ in }
    private var loaded = false
    private var waiting: [String] = []

    override init() {
        let c = WKWebViewConfiguration()
        c.setURLSchemeHandler(Files(), forURLScheme: "app")
        view = WKWebView(frame: .zero, configuration: c)
        super.init()
        c.userContentController.add(self, name: "aos")
        // The page's errors go to the system log (Console, `log stream --process <app>`).
        c.userContentController.addUserScript(WKUserScript(source: """
            addEventListener('error', e => webkit.messageHandlers.aos.postMessage({jsError: e.message + ' ' + e.filename + ':' + e.lineno}))
            addEventListener('unhandledrejection', e => webkit.messageHandlers.aos.postMessage({jsError: String(e.reason)}))
            """, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        view.navigationDelegate = self
        view.setValue(false, forKey: "drawsBackground")  // no white flash before the first paint
        view.load(URLRequest(url: URL(string: "app://page/index.html")!))
    }

    /// Hand the page one message: a JSON object, as text.
    func feed(_ json: String) {
        guard loaded else { return waiting.append(json) }
        view.evaluateJavaScript("aos.feed(\(json))")
    }

    func feed(_ obj: [String: Any]) {
        guard let d = try? JSONSerialization.data(withJSONObject: obj) else { return }
        feed(String(decoding: d, as: UTF8.self))
    }

    func webView(_: WKWebView, didFail _: WKNavigation!, withError e: any Error) { NSLog("page: %@", "\(e)") }
    func webView(_: WKWebView, didFailProvisionalNavigation _: WKNavigation!, withError e: any Error) { NSLog("page: %@", "\(e)") }

    func webView(_: WKWebView, didFinish _: WKNavigation!) {
        loaded = true
        waiting.forEach(feed)
        waiting = []
    }

    func userContentController(_: WKUserContentController, didReceive m: WKScriptMessage) {
        guard let o = m.body as? [String: Any] else { return }
        if let e = o["jsError"] { return NSLog("page: %@", "\(e)") }
        onMessage(o)
    }
}

/// Serves Contents/Resources/web/<path> for app://page/<path>.
final class Files: NSObject, WKURLSchemeHandler {
    private static let root = Bundle.main.resourceURL!.appendingPathComponent("web")
    private static let types = [
        "html": "text/html", "js": "text/javascript", "css": "text/css", "svg": "image/svg+xml",
        "png": "image/png", "woff2": "font/woff2", "json": "application/json",
    ]

    func webView(_: WKWebView, start task: any WKURLSchemeTask) {
        let url = task.request.url!
        let file = Files.root.appendingPathComponent(url.path).standardizedFileURL
        guard file.path.hasPrefix(Files.root.path), let data = try? Data(contentsOf: file) else {
            return task.didFailWithError(URLError(.fileDoesNotExist))
        }
        let type = Files.types[file.pathExtension] ?? "application/octet-stream"
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil,
                                        headerFields: ["Content-Type": type, "Access-Control-Allow-Origin": "*"])!)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_: WKWebView, stop _: any WKURLSchemeTask) {}
}

// MARK: Windows.

/// The title bar's strip over the page: drags the window, as a title bar does.
final class Grip: NSView {
    override func mouseDown(with e: NSEvent) {
        e.clickCount == 2 ? window?.performZoom(nil) : window?.performDrag(with: e)
    }
}

/// A window that is all page, the traffic lights over its top left.
@MainActor func window(_ title: String, _ page: Page, size: NSSize, min: NSSize) -> NSWindow {
    let w = NSWindow(contentRect: NSRect(origin: .zero, size: size),
                     styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                     backing: .buffered, defer: false)
    (w.title, w.titleVisibility, w.titlebarAppearsTransparent) = (title, .hidden, true)
    w.minSize = min
    w.isReleasedWhenClosed = false
    w.contentView = page.view
    let grip = Grip(frame: NSRect(x: 76, y: size.height - 28, width: size.width - 76, height: 28))
    grip.autoresizingMask = [.width, .minYMargin]
    page.view.addSubview(grip)
    w.center()
    w.setFrameAutosaveName(title)
    w.makeKeyAndOrderFront(nil)
    return w
}

/// The menu every app has: About, Hide, Quit, and Edit (so text fields copy and paste).
@MainActor func menus(_ name: String) {
    let bar = NSMenu()
    func sub(_ title: String, _ items: [(String, Selector, String)]) {
        let m = NSMenu(title: title)
        for (t, s, k) in items { m.addItem(withTitle: t, action: s, keyEquivalent: k) }
        bar.addItem(withTitle: title, action: nil, keyEquivalent: "").submenu = m
    }
    sub(name, [("About \(name)", #selector(NSApplication.orderFrontStandardAboutPanel(_:)), ""),
               ("Hide \(name)", #selector(NSApplication.hide(_:)), "h"),
               ("Quit \(name)", #selector(NSApplication.terminate(_:)), "q")])
    sub("Edit", [("Undo", Selector(("undo:")), "z"), ("Redo", Selector(("redo:")), "Z"),
                 ("Cut", #selector(NSText.cut(_:)), "x"), ("Copy", #selector(NSText.copy(_:)), "c"),
                 ("Paste", #selector(NSText.paste(_:)), "v"), ("Select All", #selector(NSText.selectAll(_:)), "a")])
    sub("Window", [("Close", #selector(NSWindow.performClose(_:)), "w"),
                   ("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m")])
    NSApp.mainMenu = bar
}

/// Runs the app: `start` once it has launched. A window app quits with its
/// window; a menu-bar app (LSUIElement) stays.
@MainActor func run(_ start: @escaping @MainActor () -> Void) -> Never {
    let app = NSApplication.shared
    let d = Delegate(start)
    app.delegate = d
    app.run()
    exit(0)
}

final class Delegate: NSObject, NSApplicationDelegate {
    let start: @MainActor () -> Void
    init(_ start: @escaping @MainActor () -> Void) { self.start = start }
    func applicationDidFinishLaunching(_: Notification) {
        MainActor.assumeIsolated {
            menus(Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "")
            start()
        }
    }
    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool {
        Bundle.main.object(forInfoDictionaryKey: "LSUIElement") as? Bool != true
    }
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

/// The tool's Rust binary, run with `args` while the app is on screen and
/// stopped when it is not (hidden, minimised, covered): each line it prints,
/// one JSON object, goes straight to the page.
@MainActor final class Engine {
    private var proc: Process?
    private let name: String
    private let args: [String]
    private let page: Page

    init(_ name: String, _ args: [String], to page: Page) {
        (self.name, self.args, self.page) = (name, args, page)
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

    private func start() {
        guard proc == nil else { return }
        let p = Process()
        p.executableURL = helperURL(name)
        p.arguments = args
        let out = Pipe()
        (p.standardOutput, p.standardError) = (out, FileHandle.nullDevice)
        let take: @MainActor (String) -> Void = { [weak self] l in
            if l.hasPrefix("{") { self?.page.feed(l) }
        }
        Task.detached {
            for try await line in out.fileHandleForReading.bytes.lines { await take(line) }
        }
        p.terminationHandler = { [weak self] p in
            DispatchQueue.main.async { if self?.proc === p { self?.proc = nil } }
        }
        if (try? p.run()) != nil { proc = p }
    }

    private func stop() {
        proc?.terminate()
        proc = nil
    }
}
