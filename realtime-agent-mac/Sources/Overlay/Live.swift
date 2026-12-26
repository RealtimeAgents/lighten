// Live mode on the screen: what the avatar's mark and the
// pill show of it, and the sheet that asks the user before Live is turned on for the first time.

import AppKit
import ShellProtocol
// WebKit's handler protocols predate Swift's checks of what crosses threads.
@preconcurrency import WebKit

/// Whose words a piece of text is (`live.words`).
public enum LiveSpeaker: String, Sendable {
    case user, agent
}

/// What is shown of Live: on the avatar as her mark, on the pill while she is not there.
public struct LiveMark: Equatable, Sendable {
    /// Live's state, as the core says it (`live.state`, whose message type names the same six
    /// `LivePhase`).
    public enum State: String, CaseIterable, Sendable {
        case off
        /// The session with the model is being opened.
        case connecting
        /// Open, and the model is quiet.
        case listening
        /// The model's voice is coming.
        case speaking
        /// An action of the model's is on its way through the gate.
        case acting
        /// Live ended by itself: it is off.
        case error
    }

    public var state = State.off
    /// Why Live is off, in words for the user: with `error`.
    public var reason: Wording?
    /// This Mac hears the user speaking now.
    public var hearing = false
    /// The user muted the microphone: Live is on and hears nothing.
    public var muted = false
    /// What Live has cost since it was turned on; nil until the model reports it.
    public var costUsd: Double?

    public init() {}

    /// Whether Live is on: the microphone is open, unless it is muted, and the screen is sent.
    public var isOn: Bool { state != .off && state != .error }

    /// The state in words, as the pill, the panel's line and her mark write it: muted, each says so.
    public var words: Wording {
        let words: Wording
        switch state {
        case .off: return .words("live_is.off")
        case .error: return .words("live_is.stopped")
        case .listening: return .words(muted ? "live_is.muted" : hearing ? "live_is.hearing" : "live_is.listening")
        case .connecting: words = .words("live_is.connecting")
        case .speaking: words = .words("live_is.speaking")
        case .acting: words = .words("live_is.working")
        }
        return muted ? .words("live_is.and_muted", ["what": words]) : words
    }

    /// As the avatar's page takes it (`avatar.live`).
    var json: [String: Any] {
        [
            "state": state.rawValue, "reason": reason?.shown ?? NSNull(), "hearing": hearing, "muted": muted,
            "cost_usd": costUsd ?? NSNull(),
        ]
    }
}

/// What became of one command of Live's (`live.action`), for the user to see: Live has no task whose
/// steps would say it.
public struct LiveActionNote: Equatable, Sendable {
    /// The command as the model wrote it: `(Send) click 494 213`.
    public var line: String
    /// `applied` when it ran; else what a receipt would say of it (`rejected`, `interrupted`…).
    public var status: String
    /// The gate's reason by its name (`stale_target`), when the gate did not run it.
    public var reason: String?
    /// Why the core refused it before the gate, in words for the user; when it ran, that the
    /// screen does not show that it worked.
    public var detail: String?

    public init(line: String, status: String, reason: String?, detail: String?) {
        self.line = line
        self.status = status
        self.reason = reason
        self.detail = detail
    }

    /// Whether the command ran.
    public var ran: Bool { status == "applied" }

    /// In a line, for where no card is: the command, and whether it worked or why it did not run.
    public var words: Wording {
        let detail = detail.map { Wording($0) }
        if ran { return .words("did.what", ["line": line, "did": detail ?? Wording.words("did.done")]) }
        guard let why = detail ?? reason.map({ Wording.words("reason.\($0)") }) else {
            return .words("did.not", ["line": line])
        }
        return .words("did.not_as", ["line": line, "why": why])
    }

    /// As the avatar's page takes it (`avatar.live.action`).
    var json: [String: Any] {
        ["line": line, "status": status, "reason": reason ?? NSNull(), "detail": detail ?? NSNull()]
    }
}

/// The sheet that says, before Live is turned on for the first time, what is sent and to whom and
/// what it may cost: the page live.html of realtime-agent-ui in a panel in the middle of the main
/// display. It never takes the keyboard, and showing it does not make this app the active one. A
/// yes counts only from the mouse itself, as a yes to a question before an action does: the
/// agent's own click cannot turn Live on.
@MainActor
public final class LiveConsentSheet: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    /// The sheet's width, in points; the page says how tall it is.
    public static let width: CGFloat = 440

    private let panel: OverlayPanel
    private let webView: WKWebView
    private let idleMinutes: Double
    private let says: () -> [String: Any]
    /// Whether the panel's last mouse-down was the user's own.
    private var pressedByHand = false
    private var answer: ((Bool) -> Void)?
    private var languageObserver: NSObjectProtocol?

    /// Loads the page from `pages`, the built pages of realtime-agent-ui, and shows nothing yet.
    /// `idleMinutes` is the setting the sheet names: how long Live stays on with nothing going on;
    /// `says`, what it says of the model when it is shown: `to`, `key` and `costs` of `live.ready` (docs/code/bridge.md).
    public init(pages: URL, idleMinutes: Double, says: @escaping () -> [String: Any]) {
        self.idleMinutes = idleMinutes
        self.says = says
        let configuration = WKWebViewConfiguration()
        // Nothing the page keeps outlives it.
        configuration.websiteDataStore = .nonPersistent()
        configuration.setURLSchemeHandler(PageFiles(root: pages), forURLScheme: PageFiles.scheme)
        let frame = NSRect(x: 0, y: 0, width: LiveConsentSheet.width, height: 300)
        webView = FirstClickWebView(frame: frame, configuration: configuration)
        // The page draws the sheet with its round corners; around it the panel is clear.
        webView.setValue(false, forKey: "drawsBackground")
        panel = OverlayPanel(content: webView, clickThrough: false, takesKeyboard: false)
        panel.setContentSize(frame.size)
        super.init()
        // At the mouse-down, before the page hears of it.
        panel.onMouseDown = { [weak self] in self?.pressedByHand = $0.isByHand }
        webView.configuration.userContentController.add(self, name: "ra")
        webView.navigationDelegate = self
        webView.load(URLRequest(url: URL(string: "\(PageFiles.scheme)://app/live.html")!))
        languageObserver = Words.onChange { [weak self] in self?.post(["event": "language.changed", "data": Words.info]) }
    }

    /// Whether the sheet is up and not yet answered.
    public var isAsking: Bool { answer != nil }

    /// Shows the sheet. `answer` is called once: with true when the user pressed Turn on Live with
    /// the mouse itself, with false for Not now and when `close` takes the sheet away. While it is
    /// up already nothing changes and the new `answer` is never called.
    public func ask(_ answer: @escaping (Bool) -> Void) {
        guard self.answer == nil else { return }
        self.answer = answer
        // A press on the sheet the last time it was up says nothing about this time.
        pressedByHand = false
        place()
        panel.orderFrontRegardless()
    }

    /// Takes the sheet off the screen; an open question is answered no.
    public func close() {
        answered(false, byHand: true)
        if let languageObserver { NotificationCenter.default.removeObserver(languageObserver) }
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "ra")
    }

    /// A press on one of the sheet's two buttons. A yes that the mouse itself did not make is not
    /// one: the sheet stays.
    public func answered(_ yes: Bool, byHand: Bool) {
        guard let answer, !yes || byHand else { return }
        self.answer = nil
        panel.orderOut(nil)
        answer(yes)
    }

    /// In the middle of the display with the menu bar, a little above its centre.
    private func place() {
        guard let visible = NSScreen.screens.first?.visibleFrame else { return }
        let size = panel.frame.size
        panel.setFrameOrigin(
            NSPoint(x: (visible.midX - size.width / 2).rounded(), y: (visible.midY - size.height / 2 + visible.height * 0.08).rounded()))
    }

    // MARK: What the self-test reads

    public var frame: CGRect { panel.frame }
    public var isOnScreen: Bool { panel.isVisible }
    public var canTakeKeyboard: Bool { panel.canBecomeKey }
    public var windowNumber: Int { panel.windowNumber }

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
        let params = request["params"] as? [String: Any] ?? [:]
        switch method {
        case "system.info": post(["id": id, "result": Words.info])
        case "live.ready":
            post(["id": id, "result": says().merging(["idle_minutes": idleMinutes]) { _, minutes in minutes }])
        case "live.size":
            post(["id": id, "result": [String: Any]()])
            let height = CGFloat((params["height"] as? NSNumber)?.doubleValue ?? 0)
            if height > 0 {
                panel.setContentSize(NSSize(width: LiveConsentSheet.width, height: height))
                place()
            }
        case "live.answer":
            post(["id": id, "result": [String: Any]()])
            // A press answers once: the next answer needs a press of its own.
            let byHand = pressedByHand
            pressedByHand = false
            answered(params["yes"] as? Bool == true, byHand: byHand)
        default:
            post(["id": id, "error": ["code": "unknown", "message": "There is no method called \(method)."]])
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

/// A web view that takes the first click: its panel never has the keyboard, so every click on it
/// is a first one.
private final class FirstClickWebView: WKWebView {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
