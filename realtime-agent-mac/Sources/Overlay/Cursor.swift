// The blue cursor: the page cursor.html of realtime-agent-ui in a clear, click-through panel over
// the whole display the agent works on, from a task's start until it has flown back into the
// avatar after the end, as the overlay says (`OverlayState`). The page draws it from the core's
// steps and the real pointer, which this side reads 60 times a second while the panel is up, and its
// shape a few times. The
// rest of the time a small, light glow stays by the pointer (below and right of its tip), so the user sees the app is on: a tiny
// native panel moved by the system's mouse-moved events, which costs nothing while the pointer is
// still. It only draws: it never moves the pointer, and nothing waits for it.

import AppKit
import ShellProtocol
// WebKit's handler protocols predate Swift's checks of what crosses threads.
@preconcurrency import WebKit

/// What is on the pointer.
public enum Glow: String, Equatable, Sendable, Decodable {
    case none
    /// The app is on and no task is under way: a small, light glow.
    case small
    /// A task's cursor: the big glow, its flights, ripples and trails (the page).
    case big
}

/// The small glow: a light blue disc that fades out to its edge.
@MainActor
final class SmallGlow: NSView {
    static let size: CGFloat = 26

    /// Its frame for a pointer whose tip is at `pointer`, in AppKit's coordinates: below and right of the tip, by
    /// the tail of the Mac's arrow, so that what the pointer points at stays clear.
    static func frame(pointer: CGPoint) -> CGRect {
        CGRect(x: pointer.x + 18 - size / 2, y: pointer.y - 22 - size / 2, width: size, height: size)
    }

    override func draw(_ dirtyRect: NSRect) {
        let blue = NSColor(srgbRed: 64 / 255, green: 140 / 255, blue: 1, alpha: 1)
        let gradient = NSGradient(colorsAndLocations: (blue.withAlphaComponent(0.3), 0), (blue.withAlphaComponent(0.15), 0.45), (blue.withAlphaComponent(0), 1))
        gradient?.draw(in: NSBezierPath(ovalIn: bounds), relativeCenterPosition: .zero)
    }
}

/// The cursor on the screen, and the app's side of its page's bridge (docs/code/bridge.md,
/// "The blue cursor").
@MainActor
public final class Cursor: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    /// How it stands, which is the card's too.
    private let state: OverlayState
    /// With the setting off there is none: its page is not even loaded.
    private let isWanted: Bool
    private let panel: OverlayPanel
    private let webView: WKWebView
    private let pointer: () -> CGPoint
    private var waiting: [(event: String, data: Any)] = []
    private var ready = false
    private var liveOn = false
    private let small: OverlayPanel
    /// The system's mouse-moved events, while the small glow is up: those to other apps, and to ours.
    private var follows: [Any] = []
    private var poll: Timer?
    private var lastPointer: CGPoint?
    private var looks = 0
    /// The pointer's picture as the page has it; nil when it has none.
    private var lastShape: Data?
    /// What its page was told of its places since it came out.
    private var placed: OverlayStands.Cursor?
    /// How often the small glow moved: for the self-test.
    public private(set) var smallMoves = 0

    /// Loads the page from `pages`, the built pages of realtime-agent-ui, and shows nothing yet: the card, whose
    /// `state` it has, puts it on the screen. `pointer` says
    /// where the real pointer is, in global points.
    public init(pages: URL, state: OverlayState, pointer: @escaping () -> CGPoint) {
        self.pointer = pointer
        self.state = state
        isWanted = state.stands.cursor.glow != .none
        small = OverlayPanel(
            content: SmallGlow(frame: NSRect(x: 0, y: 0, width: SmallGlow.size, height: SmallGlow.size)),
            clickThrough: true, takesKeyboard: false)
        small.setContentSize(NSSize(width: SmallGlow.size, height: SmallGlow.size))
        small.level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 1)
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.setURLSchemeHandler(PageFiles(root: pages), forURLScheme: PageFiles.scheme)
        webView = WKWebView(frame: .zero, configuration: configuration)
        webView.setValue(false, forKey: "drawsBackground")
        panel = OverlayPanel(content: webView, clickThrough: true, takesKeyboard: false)
        // Over the card, the avatar and the prompts, all of which are at the status bar's level.
        panel.level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 1)
        super.init()
        webView.configuration.userContentController.add(self, name: "ra")
        webView.navigationDelegate = self
        guard isWanted else { return }
        webView.load(URLRequest(url: URL(string: "\(PageFiles.scheme)://app/cursor.html")!))
    }

    /// Which glow is on the pointer now.
    public var shownGlow: Glow { state.stands.cursor.glow }

    /// A step of a task, or of something Live or a client does, for the page.
    func take(_ step: ProgressStep) {
        if isWanted { send(event: "cursor.progress", data: step.json.foundation) }
    }

    /// Live was turned on or off, for the page.
    public func live(_ on: Bool) {
        guard isWanted, on != liveOn else { return }
        liveOn = on
        send(event: "cursor.live", data: ["on": on])
    }

    /// Takes the cursor off the screen for good and lets go of its page. Call nothing after it.
    func close() {
        hide()
        stopFollowing()
        small.orderOut(nil)
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "ra")
    }

    /// Puts the big one's panel over the display while it is out; the small one follows the pointer while it
    /// is there.
    func stand() {
        let stands = state.stands.cursor
        if let at = stands.at, let home = stands.home { show(at, home, stands) } else { hide() }
        guard stands.glow == .small else {
            small.orderOut(nil)
            return stopFollowing()
        }
        guard follows.isEmpty else { return }
        follow(NSEvent.mouseLocation)
        small.orderFrontRegardless()
        let moved: NSEvent.EventTypeMask = [.mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged]
        follows = [
            NSEvent.addGlobalMonitorForEvents(matching: moved) { [weak self] _ in
                MainActor.assumeIsolated { self?.follow(NSEvent.mouseLocation) }
            },
            NSEvent.addLocalMonitorForEvents(matching: moved) { [weak self] event in
                MainActor.assumeIsolated { self?.follow(NSEvent.mouseLocation) }
                return event
            },
        ].compactMap { $0 }
    }

    /// Puts the small glow by a pointer at `point`, in AppKit's coordinates: the system's mouse-moved events
    /// call it, and the self-test with points of its own.
    public func follow(_ point: CGPoint) {
        smallMoves += 1
        small.setFrameOrigin(SmallGlow.frame(pointer: point).origin)
    }

    private func stopFollowing() {
        for monitor in follows { NSEvent.removeMonitor(monitor) }
        follows = []
    }

    private func show(_ at: Rect, _ home: CGPoint, _ stands: OverlayStands.Cursor) {
        let frame = state.frame(at)
        if panel.frame != frame { panel.setFrame(frame, display: true) }
        guard placed != stands else { return }
        placed = stands
        send(event: "cursor.place", data: ["origin": [at.x, at.y], "home": [home.x, home.y]])
        guard poll == nil else { return }
        sendPointer()
        panel.orderFrontRegardless()
        poll = Timer.scheduledTimer(withTimeInterval: 1.0 / 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.sendPointer()
                self.looks += 1
                if self.looks.isMultiple(of: 12) { self.sendShape() }
            }
        }
        sendShape()
    }

    private func hide() {
        poll?.invalidate()
        poll = nil
        placed = nil
        panel.orderOut(nil)
    }

    /// The real pointer, when it moved.
    private func sendPointer() {
        let now = pointer()
        guard now != lastPointer else { return }
        lastPointer = now
        send(event: "cursor.pointer", data: ["x": now.x, "y": now.y])
    }

    /// What the real pointer looks like, when that changed: an arrow, a cross, a hand, whatever the app under
    /// it shows. The page draws that shape in blue. Where the system does not say, it draws a ring.
    private func sendShape() {
        let now = NSCursor.currentSystem
        let picture = now?.image.tiffRepresentation
        guard picture != lastShape else { return }
        lastShape = picture
        guard let now, let picture, let bitmap = NSBitmapImageRep.imageReps(with: picture).max(by: { $0.pixelsWide < $1.pixelsWide }) as? NSBitmapImageRep,
            let png = bitmap.representation(using: .png, properties: [:])
        else { return send(event: "cursor.shape", data: NSNull()) }
        // The system draws every pointer larger by what the user chose in Accessibility.
        let chosen = UserDefaults(suiteName: "com.apple.universalaccess")?.double(forKey: "mouseDriverCursorSize") ?? 1
        let scale = max(1, chosen)
        send(
            event: "cursor.shape",
            data: [
                "image": "data:image/png;base64,\(png.base64EncodedString())",
                "size": [now.image.size.width * scale, now.image.size.height * scale],
                "hot": [now.hotSpot.x * scale, now.hotSpot.y * scale],
            ] as [String: Any])
    }

    // MARK: What the self-test reads

    /// The panel's frame on the screen, in AppKit's coordinates.
    public var frame: CGRect { panel.frame }
    public var isOnScreen: Bool { panel.isVisible }
    public var passesClicks: Bool { panel.ignoresMouseEvents }
    public var canTakeKeyboard: Bool { panel.canBecomeKey }
    public var windowNumber: Int { panel.windowNumber }
    /// The small glow's frame, on the screen or not, in AppKit's coordinates.
    public var smallFrame: CGRect { small.frame }
    public var smallOnScreen: Bool { small.isVisible }
    public var smallWindowNumber: Int { small.windowNumber }

    /// Runs `script` in the page and hands over what it returned.
    public func read(_ script: String, _ done: @escaping @MainActor (Any?) -> Void) {
        webView.evaluateJavaScript(script) { value, _ in MainActor.assumeIsolated { done(value) } }
    }

    // MARK: The page

    public func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        decisionHandler(action.request.url?.scheme == PageFiles.scheme ? .allow : .cancel)
    }

    public func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let text = message.body as? String,
            let request = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any],
            let id = request["id"] as? Int, let method = request["method"] as? String
        else { return }
        guard method == "cursor.ready" else {
            return post(["id": id, "error": ["code": "unknown", "message": "There is no method called \(method)."]])
        }
        post(["id": id, "result": [String: Any]()])
        ready = true
        for (event, data) in waiting { post(["event": event, "data": data]) }
        waiting = []
    }

    private func send(event: String, data: Any) {
        if ready {
            post(["event": event, "data": data])
        } else {
            waiting.append((event, data))
        }
    }

    private func post(_ message: [String: Any]) {
        // Every value is made here or comes from JSON.
        let data = try! JSONSerialization.data(withJSONObject: message, options: [.withoutEscapingSlashes])
        webView.callAsyncJavaScript(
            "window.raBridge.receive(text)", arguments: ["text": String(decoding: data, as: UTF8.self)], in: nil,
            in: .page)
    }
}
