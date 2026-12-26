// The progress card: the page card.html of realtime-agent-ui in a web view, in a non-activating panel,
// beside a stop button in a panel of its own. The page works out its rows from the core's steps, and
// folded, its one line of what is being done now. When the card is there, where it stands and what it
// does with clicks is the overlay's to say (`OverlayState`); this side puts it there, and her and the
// blue cursor with it. With the bar there when no task runs it is the one panel under the avatar, and its
// page shows what the column under the menu bar showed (`Overlay.panel`): the app's and the core's own
// words on its line for a while, the question before an action with its Yes and No, the talk key's sign,
// the client that acts through MCP, Live's state while she is not on the screen, and, while she is
// hidden, a whale that brings her back.

import AppKit
import ShellProtocol
// WebKit's handler protocols predate Swift's checks of what crosses threads.
@preconcurrency import WebKit

/// What the app answers its page's `card.ready` (docs/code/bridge.md, "The progress card").
public struct CardReady: Equatable, Sendable {
    /// The hot key that switches the view, as docs/code/bridge.md writes keys; nil when there is none.
    public var viewKey: String?
    /// The card shows its steps under its head, as the user left it.
    public var expanded: Bool
    /// How long a task has been at work stands on its line.
    public var timed: Bool
    /// The bar is there when no task runs: the page shows its idle line.
    public var idle: Bool
    /// The hot key that opens the task input, written as `viewKey`, for the idle line; nil when
    /// there is none.
    public var startKey: String?
    /// How large its letters are.
    public var text: TextSize

    public init(viewKey: String?, expanded: Bool, timed: Bool = false, idle: Bool, startKey: String?, text: TextSize = .medium) {
        self.text = text
        self.viewKey = viewKey
        self.expanded = expanded
        self.timed = timed
        self.idle = idle
        self.startKey = startKey
    }

    public var json: [String: Any] {
        [
            "view_key": viewKey as Any? ?? NSNull(), "expanded": expanded, "time": timed, "idle": idle,
            "start_key": startKey as Any? ?? NSNull(), "text": text.rawValue,
        ]
    }
}

/// Serves the app's pages, `ra-setup://app/<path>`, from their folder and nothing outside it, and
/// the folders mounted beside them: `ra-setup://app/model/<path>` from the folder mounted as
/// `model`, and nothing outside that folder.
public final class PageFiles: NSObject, WKURLSchemeHandler {
    /// The address scheme of the app's pages.
    public static let scheme = "ra-setup"

    private let root: URL
    private let mounts: [String: URL]

    public init(root: URL, mounts: [String: URL] = [:]) {
        self.root = root.standardizedFileURL
        self.mounts = mounts.mapValues(\.standardizedFileURL)
    }

    /// The file an address's path names; nil for one outside the pages' folder or the folder its
    /// first part mounts.
    public func file(for path: String) -> URL? {
        let parts = path.split(separator: "/").map(String.init)
        let (base, rest) = parts.first.flatMap { mounts[$0] }.map { ($0, Array(parts.dropFirst())) } ?? (root, parts)
        let file = base.appendingPathComponent(rest.joined(separator: "/")).standardizedFileURL
        return file.path.hasPrefix(base.path + "/") ? file : nil
    }

    private static let types = [
        "html": "text/html", "js": "text/javascript", "css": "text/css", "svg": "image/svg+xml",
        "json": "application/json", "png": "image/png",
    ]
    /// What the file at an address's path is served as. In a figure's folder (`model/`), which is
    /// somebody's, nothing is a page or a script, whatever it is called.
    public static func type(of path: String) -> String {
        let kind = (path as NSString).pathExtension
        let runs = ["html", "js"].contains(kind) && path.split(separator: "/").first == "model"
        return (runs ? nil : types[kind]) ?? "application/octet-stream"
    }

    public func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let file = file(for: task.request.url?.path ?? ""), let data = try? Data(contentsOf: file) else {
            return task.didFailWithError(URLError(.fileDoesNotExist))
        }
        let response = HTTPURLResponse(
            url: task.request.url!, statusCode: 200, httpVersion: "HTTP/1.1",
            headerFields: ["Content-Type": PageFiles.type(of: task.request.url!.path)])!
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    public func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {}
}

/// A web view that takes the first click: the card's panel never has the keyboard, so every click
/// on it is a first one, and the tabs and × must work at once.
private final class CardWebView: WKWebView {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

/// The card on the screen, and the app's side of its page's bridge (docs/code/bridge.md,
/// "The progress card").
@MainActor
public final class Card: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    /// How it, she and the cursor stand.
    private let state: OverlayState
    public var stands: OverlayStands { state.stands }
    /// How the task on it stands, as its last step said.
    public private(set) var phase: TaskPhase?

    private let panel: OverlayPanel
    private let stopPanel: OverlayPanel
    private let arrowPanel: OverlayPanel
    private let webView: WKWebView
    private let viewKey: String?
    private let startKey: String?
    private let text: TextSize
    /// Whether the card shows its steps under its head; the user folds and unfolds them.
    public let expanded: Bool
    private let timed: Bool
    /// The user clicked the card's History link.
    public var onHistory: () -> Void = {}
    /// The user clicked the idle line: the task input, over it.
    public var onInput: () -> Void = {}
    /// A press on the question's Yes or No, with whether the mouse itself held its button down
    /// then, as a press on the confirmation box's buttons; the answer follows.
    public var onPress: (_ byHand: Bool) -> Void = { _ in }
    /// `forTask`: a yes to all of its kind until the next task.
    public var onAnswer: (_ yes: Bool, _ forTask: Bool) -> Void = { _, _ in }
    /// The user wants the work the question is about done in another folder.
    public var onFolder: () -> Void = {}
    /// The user wants to see to the models: a key, the sign-in, another one.
    public var onModels: () -> Void = {}
    /// The words of the task that is over, as a new task.
    public var onAgain: (_ text: String) -> Void = { _ in }
    /// The user clicked Continue or End on a paused task: the answer to the pause of that number.
    public var onPause: (_ pause: UInt64, PauseAnswer) -> Void = { _, _ in }
    /// The user answered the question of that number about a policy: whether one is written, or whether
    /// the one of that name is kept.
    public var onPolicy: (_ question: UInt64, PolicyAnswer, _ policy: String?) -> Void = { _, _, _ in }
    /// The user clicked the whale that stands for the hidden avatar: she comes back.
    public var onShowAvatar: () -> Void = {}
    /// How the small windows stand may have changed: `stands`.
    public var onStands: () -> Void = {}
    /// The page has drawn what it shows: a question that waited for it can be read from now on.
    var onDrawn: () -> Void = {}
    /// The avatar, who stands on the card; nil for none.
    public var avatar: Avatar? {
        didSet {
            avatar?.onLayout = { [weak self] in self?.arrange() }
            send(event: "card.avatar", data: ["hidden": avatarHidden, "bolt": avatar?.isBolt == true])
            changed()
        }
    }
    /// The blue cursor; nil for none.
    public var cursor: Cursor? { didSet { changed() } }
    /// The events that came before the page was ready for them.
    private var waiting: [(event: String, data: Any)] = []
    private var ready = false
    /// When the user last pressed the mouse on the panel, since the system's start.
    private var pressedByHand: TimeInterval?
    /// The page tells of a press that soon: one that it tells later had no mouse, and is nobody's.
    private static let tellsS: TimeInterval = 1
    private var screenObserver: NSObjectProtocol?
    private var languageObserver: NSObjectProtocol?

    /// Loads the page from `folder`, the built pages of realtime-agent-ui, and shows nothing yet.
    /// `state` says when it is there and where, of this card alone. `viewKey` is the hot key that switches
    /// the view, as docs/code/bridge.md writes keys; nil when there
    /// is none. `expanded`: a task's card begins with its steps under its head; `timed`: how long it takes stands on its line.
    /// `startKey` is the hot key that opens the task input, written as `viewKey`, for the idle line.
    /// `onStop` is called when the stop button is clicked.
    public init(
        folder: URL, state: OverlayState, viewKey: String?, expanded: Bool = false, timed: Bool = false, startKey: String? = nil,
        text: TextSize = .medium,
        onStop: @escaping () -> Void
    ) {
        self.state = state
        self.expanded = expanded
        self.timed = timed
        self.startKey = startKey
        self.text = text
        // Until it is placed.
        let size = CGSize(width: state.stands.figure.page.width, height: 260)
        let configuration = WKWebViewConfiguration()
        // Nothing the page keeps outlives it.
        configuration.websiteDataStore = .nonPersistent()
        configuration.setURLSchemeHandler(PageFiles(root: folder), forURLScheme: PageFiles.scheme)
        webView = CardWebView(frame: NSRect(origin: .zero, size: size), configuration: configuration)
        // The page draws the card's rounded shape; around it the panel is clear.
        webView.setValue(false, forKey: "drawsBackground")
        panel = OverlayPanel(content: webView, clickThrough: true, takesKeyboard: false)
        panel.setContentSize(size)
        let stop = StopButton(title: Wording.words("menu.stop").shown)
        stopPanel = OverlayPanel(content: stop, clickThrough: false, takesKeyboard: false)
        let arrow = ArrowButton(title: Wording.words("menu.steps").shown)
        arrowPanel = OverlayPanel(content: arrow, clickThrough: false, takesKeyboard: false)
        self.viewKey = viewKey
        super.init()
        stop.onClick = onStop
        stop.isMeant = { [weak state] in state?.press(at: NSEvent.mouseLocation, time: $0.timestamp) ?? true }
        arrow.onClick = { [weak self] in self?.send(event: "card.arrow", data: [String: Any]()) }
        // At the mouse-down, before the page hears of it: a yes counts only from the user's own press.
        panel.onMouseDown = { [weak self] event in
            self?.pressedByHand = event.isByHand ? event.timestamp : nil
            _ = self?.state.press(at: NSEvent.mouseLocation, time: event.timestamp)
        }
        webView.configuration.userContentController.add(self, name: "ra")
        webView.navigationDelegate = self
        webView.load(URLRequest(url: URL(string: "\(PageFiles.scheme)://app/card.html")!))
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.state.tell(nil) }
        }
        languageObserver = Words.onChange { [weak self, weak stop, weak arrow] in
            stop?.title = Wording.words("menu.stop").shown
            arrow?.title = Wording.words("menu.steps").shown
            self?.avatar?.speaks()
            self?.send(event: "language.changed", data: Words.info)
        }
        state.onChange = { [weak self] in self?.changed() }
    }

    /// A step the core sent. One of a task's is for its page and for hers, and then this is true; one of what
    /// is no task, such as an instant command, is the cursor's alone.
    @discardableResult
    public func take(_ step: ProgressStep) -> Bool {
        state.tell(.step(step))
        cursor?.take(step)
        guard stands.card.task == step.task else { return false }
        phase = step.phase
        avatar?.take(step)
        send(event: "card.progress", data: step.json.foundation)
        return true
    }

    /// How things stand, for the page, and for hers.
    public func stands(_ standing: Standing) {
        avatar?.stands(standing)
        send(event: "card.standing", data: standing.json.foundation)
    }

    // MARK: What the app says besides the task

    /// Words of the app's or the core's own that no step carries: on the card's line for a
    /// while. Empty words take the last ones away.
    public func notice(_ text: String) {
        send(event: "card.notice", data: ["text": text])
    }

    /// Asks the user on the card, with Yes and No and the time left; `allowKey` and `denyKey`
    /// answer it too, as the menus write them. The card takes clicks while it asks. `about`: the
    /// question as facts, which the page puts in its own words. `folder`: where the work it is about would
    /// be done, beside which the page has a button for another one.
    public func ask(_ text: String, about: About?, folder: String?, timeoutMs: UInt32, allowKey: String, denyKey: String) {
        // It has no part that JSON does not take.
        let facts = about.map { try! JSONSerialization.jsonObject(with: JSONEncoder().encode($0)) }
        let asked: [String: Any] = [
            "text": text, "about": facts ?? NSNull(), "folder": folder ?? NSNull(), "timeout_ms": timeoutMs, "allow_key": allowKey, "deny_key": denyKey,
        ]
        send(event: "card.question", data: asked)
        state.tell(.question(true))
    }

    /// The question is over, however it ended.
    public func endQuestion() {
        send(event: "card.question", data: NSNull())
        state.tell(.question(false))
    }

    /// The talk key's sign, on the card's line while the avatar is not on the screen to show it.
    public func talk(_ sign: TalkSign) {
        send(event: "card.listening", data: sign.json)
    }

    /// Live's state in words, on the idle line while Live is on and the avatar is not on the
    /// screen to wear its mark; nil otherwise.
    public func live(_ words: String?) {
        send(event: "card.live", data: ["words": words as Any? ?? NSNull()])
    }

    /// Names the MCP client that holds the right to act on the idle line, with Stop; or nobody.
    public func driver(_ name: String?) {
        send(event: "card.driver", data: ["name": name as Any? ?? NSNull()])
        state.tell(.driver(name != nil))
    }

    /// Whether the avatar is hidden: the session has her, and she is never on the screen.
    public var avatarHidden: Bool { avatar != nil && stands.figure.shown == .never }

    /// Hides the avatar, or brings her back: hidden, the card stays where it is and shows a whale
    /// at its line's left; back, she is always on the screen.
    public func hideAvatar(_ hidden: Bool) {
        guard let avatar else { return }
        send(event: "card.avatar", data: ["hidden": hidden, "bolt": avatar.isBolt])
        state.tell(.hidden(hidden))
    }

    /// The card's hot key: the other view.
    public func switchView() {
        send(event: "card.view", data: [String: Any]())
    }

    /// The last task's card again, after the user closed it (her menu's Card).
    public func reopen() {
        // On its idle line the page put the result away itself.
        send(event: "card.reopen", data: [String: Any]())
        state.tell(.reopened)
    }

    /// The display the agent works on, by its id.
    public func place(onDisplay id: UInt32) { state.place(onDisplay: id) }
    public var display: UInt32? { state.display }

    /// Takes the card, her and the cursor off the screen for good and lets go of their pages. Call nothing
    /// after it.
    public func close() {
        state.close()
        panel.orderOut(nil)
        stopPanel.orderOut(nil)
        arrowPanel.orderOut(nil)
        avatar?.close()
        cursor?.close()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "ra")
        for observer in [screenObserver, languageObserver].compactMap({ $0 }) {
            NotificationCenter.default.removeObserver(observer)
        }
    }

    // MARK: What the self-test reads

    /// The card's frame on the screen, in AppKit's coordinates.
    public var frame: CGRect { panel.frame }
    public var isOnScreen: Bool { panel.isVisible }
    /// Whether a click on the card goes to the app under it.
    public var passesClicks: Bool { panel.ignoresMouseEvents }
    /// The stop button's frame while it is on the screen.
    public var stopFrame: CGRect? { stopPanel.isVisible ? stopPanel.frame : nil }
    /// The arrow's beside it, while that is, and its window.
    public var arrowFrame: CGRect? { arrowPanel.isVisible ? arrowPanel.frame : nil }
    public var arrowWindow: CGWindowID? { arrowPanel.isVisible ? CGWindowID(arrowPanel.windowNumber) : nil }
    /// Where the task input would open now, and does not.
    public var inputFrame: CGRect? {
        state.tell(.field(true))
        defer { state.tell(.field(false)) }
        return stands.field.map { state.frame($0.at) }
    }
    /// The card is on its idle line: before the first task, and after the × on a result.
    public var isIdle: Bool { stands.card.at != nil && !stands.card.showsTask }
    /// The card's window, which a question before an action is asked in.
    public var windowNumber: Int { panel.windowNumber }
    /// Whether a click on the stop button reaches it.
    public var stopTakesClicks: Bool { !stopPanel.ignoresMouseEvents }

    /// Runs `script` in the page and hands over what it returned.
    public func read(_ script: String, _ done: @escaping @MainActor (Any?) -> Void) {
        webView.evaluateJavaScript(script) { value, _ in MainActor.assumeIsolated { done(value) } }
    }

    /// The visible frame of the display the card goes on.
    public var visibleFrame: CGRect? { screen?.visibleFrame }

    /// The display the card goes on.
    public var screen: NSScreen? { NSScreen.of(display) }

    // MARK: On the screen

    /// Something happened: each window goes where it stands now, and she looks at once, not at the next time.
    private func changed() {
        arrange()
        avatar?.look()
    }

    private func arrange() {
        avatar?.stand()
        panel.ignoresMouseEvents = stands.card.passesClicks
        put(panel, at: stands.card.at)
        // Over the card.
        put(stopPanel, at: stands.buttons.stop)
        put(arrowPanel, at: stands.buttons.arrow)
        cursor?.stand()
        onStands()
    }

    private func put(_ panel: OverlayPanel, at place: Rect?) {
        guard let place else { return panel.orderOut(nil) }
        panel.setFrame(state.frame(place), display: true)
        panel.orderFrontRegardless()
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
        switch method {
        case "system.info": post(["id": id, "result": Words.info])
        case "card.ready":
            post(["id": id, "result": CardReady(viewKey: viewKey, expanded: expanded, timed: timed, idle: stands.card.hasBar, startKey: startKey, text: self.text).json])
            ready = true
            for (event, data) in waiting { post(["event": event, "data": data]) }
            waiting = []
        case "card.close":
            post(["id": id, "result": [String: Any]()])
            state.tell(.closed)
        case "card.history":
            post(["id": id, "result": [String: Any]()])
            onHistory()
        case "card.models":
            post(["id": id, "result": [String: Any]()])
            onModels()
        case "card.input":
            post(["id": id, "result": [String: Any]()])
            onInput()
        case "card.press":
            post(["id": id, "result": [String: Any]()])
            let pressed = pressedByHand
            pressedByHand = nil
            onPress(pressed.map { ProcessInfo.processInfo.systemUptime - $0 < Card.tellsS } == true)
        case "card.answer":
            post(["id": id, "result": [String: Any]()])
            let params = request["params"] as? [String: Any]
            onAnswer(params?["yes"] as? Bool == true, params?["whole_task"] as? Bool == true)
        case "card.folder":
            post(["id": id, "result": [String: Any]()])
            onFolder()
        case "card.again":
            post(["id": id, "result": [String: Any]()])
            if let text = (request["params"] as? [String: Any])?["text"] as? String { onAgain(text) }
        case "card.pause":
            post(["id": id, "result": [String: Any]()])
            let params = request["params"] as? [String: Any]
            if let pause = (params?["pause"] as? NSNumber)?.uint64Value,
                let answer = (params?["answer"] as? String).flatMap(PauseAnswer.init(rawValue:))
            {
                onPause(pause, answer)
            }
        case "card.policy":
            post(["id": id, "result": [String: Any]()])
            let params = request["params"] as? [String: Any]
            if let question = (params?["question"] as? NSNumber)?.uint64Value,
                let answer = (params?["answer"] as? String).flatMap(PolicyAnswer.init(rawValue:))
            {
                onPolicy(question, answer, params?["policy"] as? String)
            }
        case "card.avatar.show":
            post(["id": id, "result": [String: Any]()])
            onShowAvatar()
        case "card.size":
            post(["id": id, "result": [String: Any]()])
            let asked = { (side: String) in
                CGFloat(((request["params"] as? [String: Any])?[side] as? NSNumber)?.doubleValue ?? 0)
            }
            state.tell(.cardSize(CGSize(width: asked("width"), height: asked("height"))))
            onDrawn()
        default:
            post(["id": id, "error": ["code": "unknown", "message": "There is no method called \(method)."]])
        }
    }

    /// An event for the page: at once, or once the page is ready for it.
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
