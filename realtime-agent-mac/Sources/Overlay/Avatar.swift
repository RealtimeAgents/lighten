// The avatar: the page avatar.html of realtime-agent-ui, a figure in a web view (a Live2D model, Bolt or one
// of the user's own: AvatarCharacter), in a panel that never takes the keyboard. She sits in the bottom-right
// corner, or where the user dragged her, and the progress card goes under her while it is up. A click on her
// opens the task box, holding her is the talk key, a right click opens the menu; while a task runs clicks go
// through her. When she is there, where, and what takes clicks is the overlay's to say (`OverlayState`). Her
// balloon is Live's alone: what its model says and hears and what it did; a task's words, the question before
// an action and the app's own words are on the card under her. Her panel is larger than she is while her
// balloon shows over her head or the bubbles of her menu at her side; it takes clicks only on her and on
// those. The page works out her face from the core's steps; this side does what her clicks ask, and serves
// her model or the user's figure and Live2D's Cubism Core beside the page, where `scripts/bundle.sh` puts them
// from `live2d/`. The user can hide her (the menu's
// Show Avatar, without its tick): she is then `never` on the screen until they bring her back.

import AppKit
import CryptoKit
import ShellProtocol
// WebKit's handler protocols predate Swift's checks of what crosses threads.
@preconcurrency import WebKit

/// How large the letters of the card and of Settings are (`appearance.text`).
public enum TextSize: String, Sendable {
    case small, medium, large, largest
}

/// Who stands there as the avatar (`avatar_model` in the configuration).
public enum AvatarCharacter: Equatable, Sendable {
    /// The one the app comes with: its Live2D model, or Bolt in a build without one.
    case usual
    /// The character of the app's icon, whom the page draws itself.
    case bolt
    /// The figure in a folder of the user's (`AvatarModel`).
    case folder(URL)

    /// From the configuration's value; nil for one that is none of these.
    public init?(json: Any?) {
        switch json {
        case nil, is NSNull: self = .usual
        case let name as String where name == "bolt": self = .bolt
        case let path as String where path.hasPrefix("/"): self = .folder(URL(fileURLWithPath: path))
        default: return nil
        }
    }
}

/// What the avatar and the card look like, as Settings' Appearance page writes it in the
/// configuration file (`appearance`). A setting the file lacks, or holds a value of another kind
/// for, is its default. When they are there, and how large she is, the rules read from the same section
/// (`OverlayState`).
public struct Appearance: Equatable, Sendable {
    public var character = AvatarCharacter.usual
    /// The code of a figure somebody wrote which the user said yes to, by its hash (`FigureCode`).
    public var figureYes: String?
    /// The progress card shows its steps under its head; folded, its head and the answer.
    public var cardExpanded = false
    /// How long a task has been at work stands on the card.
    public var cardTimed = false
    /// How large the letters of the card are.
    public var text = TextSize.medium
    /// The bubbles of her menu, in order.
    public var bubbles = Appearance.bubbles

    public init() {}

    /// The bubbles of a file that names none. Type is not among them: the idle bar's line takes a
    /// task, and so does a click on her.
    public static let bubbles: [AvatarItem] = [.talk, .live, .persistent, .menu]

    /// The section of the configuration file with these bytes.
    public static func section(of config: Data) -> [String: Any] {
        let root = (try? JSONSerialization.jsonObject(with: config)) as? [String: Any]
        return root?["appearance"] as? [String: Any] ?? [:]
    }

    public init(config: Data) { self.init(section: Appearance.section(of: config)) }

    /// From the file's `appearance` section.
    public init(section: [String: Any]) {
        character = AvatarCharacter(json: section["avatar_model"]) ?? .usual
        figureYes = section["avatar_figure_yes"] as? String
        cardExpanded = section["card_expanded"] as? Bool ?? false
        cardTimed = section["card_time"] as? Bool ?? false
        text = (section["text"] as? String).flatMap { TextSize(rawValue: $0) } ?? .medium
        // Settings writes only what it takes; an item a hand-edited file got wrong is left out.
        bubbles = (section["bubbles"] as? [Any])?.compactMap(AvatarItem.init(json:)) ?? Appearance.bubbles
    }
}

/// One of the bubbles of her menu: an item of the app's, or a task of the user's, run as if typed.
public enum AvatarItem: Equatable, Sendable {
    /// The task box, beside her.
    case type
    /// The talk key: from one click to the next, or while held.
    case talk
    /// The menu-bar item's menu.
    case menu
    /// Stops the task under way; shown only while there is one.
    case stop
    case settings
    /// Settings on its History page.
    case history
    /// The last task's card again.
    case card
    /// Live mode, on and off.
    case live
    /// Whether a task goes on by itself until its goal is reached, on and off.
    case persistent
    case task(label: String, text: String)

    private static let names: [String: AvatarItem] = [
        "type": .type, "talk": .talk, "menu": .menu, "stop": .stop, "settings": .settings, "history": .history,
        "card": .card, "live": .live, "persistent": .persistent,
    ]

    /// From the configuration's JSON: an item's name, or `{"label": ..., "task": ...}`, both not
    /// blank. Nil for anything else.
    public init?(json: Any) {
        if let name = json as? String, let item = AvatarItem.names[name] {
            self = item
        } else if let task = json as? [String: Any], let label = task["label"] as? String, let text = task["task"] as? String,
            !label.trimmingCharacters(in: .whitespaces).isEmpty, !text.trimmingCharacters(in: .whitespaces).isEmpty
        {
            self = .task(label: label, text: text)
        } else {
            return nil
        }
    }

    /// As the configuration and the page write it.
    public var json: Any {
        if case .task(let label, let text) = self { return ["label": label, "task": text] }
        return AvatarItem.names.first { $0.value == self }!.key
    }
}

/// A figure in a folder: a Live2D model, by its settings file, with the expressions in the folder
/// for settings that list none (the bundled whale-girl's do not), or one somebody wrote for the
/// page, a `figure.js` (docs/code/bridge.md, "A figure of one's own").
public struct AvatarModel: Equatable, Sendable {
    public struct Expression: Equatable, Sendable {
        /// The file's name without `.exp3.json`.
        public var name: String
        /// Relative to the model's folder.
        public var file: String

        public init(name: String, file: String) {
            self.name = name
            self.file = file
        }
    }

    public var folder: URL
    /// The file it begins with, at the top of the folder: `*.model3.json` or `figure.js`.
    public var settings: String
    /// It needs Live2D's Cubism Core.
    public var isLive2D: Bool { settings != AvatarModel.own }
    static let own = "figure.js"
    /// Every `*.exp3.json` in the folder and under it, by path.
    public var expressions: [Expression]

    /// The figure in `folder`: the first settings file at its top, by name, else its `figure.js`; nil
    /// when there is neither. A model's folder stays a model's, whatever else lies in it.
    public static func find(in folder: URL) -> AvatarModel? {
        let manager = FileManager.default
        guard let top = try? manager.contentsOfDirectory(atPath: folder.path),
            let settings = top.filter({ $0.hasSuffix(".model3.json") }).sorted().first ?? (top.contains(own) ? own : nil)
        else { return nil }
        let all = manager.enumerator(atPath: folder.path)?.compactMap { $0 as? String } ?? []
        let expressions = all.filter { $0.hasSuffix(".exp3.json") }.sorted().map {
            Expression(name: String(($0 as NSString).lastPathComponent.dropLast(".exp3.json".count)), file: $0)
        }
        return AvatarModel(folder: folder, settings: settings, expressions: expressions)
    }
}

/// The code of a figure somebody wrote, as its `figure.js` is now. It is a program, though one that can
/// only draw: it runs once the user said yes to this very text.
public struct FigureCode: Equatable, Sendable {
    public let text: String
    /// The SHA-256 of the file, in hex: what the yes is for.
    public let hash: String

    /// Nil when `folder` has none, or one that is no text.
    public init?(in folder: URL) {
        guard let data = try? Data(contentsOf: folder.appendingPathComponent(AvatarModel.own)),
            let text = String(data: data, encoding: .utf8)
        else { return nil }
        self.text = text
        hash = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }
}

/// What the avatar's page loads: a figure's folder, and for a Live2D model its Cubism Core or for
/// somebody's own its code.
public struct AvatarFiles: Equatable, Sendable {
    /// The folder that holds `live2dcubismcore.min.js`; nil for a figure that is no Live2D model.
    public var runtime: URL?
    public var model: AvatarModel
    /// The code the user said yes to, as it was read for that; nil for a Live2D model.
    public var code: String?

    public init(runtime: URL?, model: AvatarModel, code: String? = nil) {
        self.runtime = runtime
        self.model = model
        self.code = code
    }

    /// What there is for `character`: the figure in its folder, or the `bundled` one when this build
    /// cannot show that, or when the user did not say `yes` to what its code is now. Nil for Bolt.
    public static func of(_ character: AvatarCharacter, yes: String?, runtime: URL?, bundled: AvatarModel?) -> AvatarFiles? {
        if character == .bolt { return nil }
        if case .folder(let folder) = character, let chosen = AvatarModel.find(in: folder) {
            if chosen.isLive2D, let runtime { return AvatarFiles(runtime: runtime, model: chosen) }
            if !chosen.isLive2D, let code = FigureCode(in: folder), code.hash == yes {
                return AvatarFiles(runtime: nil, model: chosen, code: code.text)
            }
        }
        guard let runtime, let bundled else { return nil }
        return AvatarFiles(runtime: runtime, model: bundled)
    }
}

/// The avatar on the screen, and the app's side of its page's bridge (docs/code/bridge.md,
/// "The avatar"). What her clicks do is the session's (`onOpen` and the rest).
@MainActor
public final class Avatar: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    /// How she stands, which is the card's too.
    private let state: OverlayState
    private var figure: OverlayStands.Figure { state.stands.figure }
    /// Her own part of her panel on the screen, in AppKit's coordinates.
    public private(set) var her = CGRect.zero
    /// Where the pointer is, in AppKit's coordinates: the real one, unless a self-test scripts it.
    public var pointer: () -> CGPoint = { NSEvent.mouseLocation }
    /// A click on her: the task box, beside her.
    public var onOpen: () -> Void = {}
    /// A right click on her: the menu.
    public var onMenu: () -> Void = {}
    /// A bubble of her menu, but Talk, which is `onTalk`.
    public var onItem: (AvatarItem) -> Void = { _ in }
    /// A press of Talk on her, and its release: on her Talk bubble, or her body held still.
    public var onTalk: (_ source: TalkSource, _ down: Bool) -> Void = { _, _ in }
    /// The user moves her: the card, with all that stands on it, goes with her.
    var onLayout: () -> Void = {}

    /// Nil for Bolt.
    private let files: AvatarFiles?
    /// Bolt stands there.
    var isBolt: Bool { files == nil }
    private let items: [AvatarItem]
    private let keys: (start: String?, talk: String?, stop: String?)
    private let panel: OverlayPanel
    /// Her page, larger than her panel and never resized: the panel is a window onto it.
    private let webView: WKWebView
    /// The events that came before the page was ready for them.
    private var waiting: [(event: String, data: Any)] = []
    private var ready = false
    /// The talk key's sign she shows.
    private var sign = TalkSign.off
    /// Where the pointer is, for her eyes and for the clicks on her, while she is on the screen.
    private var eyes: Timer?
    /// The one avatar a process shows: a session that ends hands her on to the next one's.
    private static weak var shownNow: Avatar?

    /// Loads the page from `pages`, the built pages of realtime-agent-ui, with `files` beside it, or
    /// with Bolt without them, and shows nothing yet. `state` is that of the card she stands on; `items` are
    /// her menu's bubbles; `keys` are the hot keys that do from
    /// anywhere what Type, Talk and Stop do, as the menus write them, shown on those bubbles.
    public init(
        pages: URL, files: AvatarFiles?, state: OverlayState, items: [AvatarItem],
        keys: (start: String?, talk: String?, stop: String?)
    ) {
        self.files = files
        self.items = items
        self.state = state
        self.keys = keys
        let configuration = WKWebViewConfiguration()
        // Nothing the page keeps outlives it.
        configuration.websiteDataStore = .nonPersistent()
        var mounts: [String: URL] = [:]
        mounts["model"] = files?.model.folder
        mounts["live2d"] = files?.runtime
        configuration.setURLSchemeHandler(PageFiles(root: pages, mounts: mounts), forURLScheme: PageFiles.scheme)
        // Larger than her panel from the start: a web page draws anew only some frames after its size
        // changed, and until then she stood in the wrong place, and jumped by the width of the bubbles for a
        // tenth of a second whenever the pointer came on her.
        let page = state.stands.figure.page
        let frame = NSRect(x: 0, y: 0, width: page.width, height: page.height)
        let whole = NSRect(x: -page.side, y: 0, width: page.width + 2 * page.side, height: page.height + page.over)
        webView = AvatarWebView(frame: whole, configuration: configuration)
        // The page draws only her and her balloon; around them the panel is clear.
        webView.setValue(false, forKey: "drawsBackground")
        webView.autoresizingMask = []
        let content = NSView(frame: frame)
        content.wantsLayer = true
        content.layer?.masksToBounds = true
        content.addSubview(webView)
        panel = OverlayPanel(content: content, clickThrough: false, takesKeyboard: false)
        panel.setContentSize(frame.size)
        super.init()
        webView.configuration.userContentController.add(self, name: "ra")
        webView.navigationDelegate = self
        webView.load(URLRequest(url: URL(string: "\(PageFiles.scheme)://app/avatar.html")!))
    }

    /// The user reads another language from now on.
    func speaks() {
        send(event: "language.changed", data: Words.info)
    }

    /// A step of the latest task, for the page's face and words.
    public func take(_ step: ProgressStep) {
        send(event: "avatar.progress", data: step.json.foundation)
    }

    /// The talk key's sign: it listens, with how to send and to cancel, or the words are being
    /// written down, or neither.
    public func talk(_ sign: TalkSign) {
        guard sign != self.sign else { return }
        self.sign = sign
        send(event: "avatar.listening", data: sign.json)
        // A click on her Talk bubble must reach her now.
        state.tell(.talk(sign != .off))
    }

    /// How loud the microphone's last piece was, from 0 to 1, for the bars on her Talk bubble.
    public func level(_ level: Double) {
        send(event: "avatar.level", data: ["level": level])
    }

    /// Whether she takes a press where the pointer is now: on her or on what her page
    /// shows around her, unless clicks go through her. From any thread.
    public nonisolated func takesPress() -> Bool { state.takesPress() }

    /// Live's state, for the mark on her, and for all that goes by it: whether clicks go through her, the
    /// card's being there and the cursor's.
    public func live(_ mark: LiveMark) {
        send(event: "avatar.live", data: mark.json)
        state.tell(.live(mark.state))
    }

    /// The two switches as the core says, for their bubbles' look.
    public func stands(_ standing: Standing) {
        send(event: "avatar.standing", data: standing.json.foundation)
    }

    /// A piece of what Live's model says, or of what it heard the user say; the pieces with one
    /// `id` are one utterance.
    public func liveWords(who: LiveSpeaker, id: String, text: String) {
        send(event: "avatar.live.words", data: ["who": who.rawValue, "id": id, "text": text])
    }

    /// She comes in, once the setup is done (`Greeter`).
    func hello() {
        send(event: "avatar.hello", data: [String: Any]())
    }

    /// What became of a command of Live's: she moves with it.
    public func liveAction(_ note: LiveActionNote) {
        send(event: "avatar.live.action", data: note.json)
    }

    /// Goes where she stands now, or off the screen.
    func stand() {
        guard let at = figure.at, let own = figure.own, let every = figure.looksEveryMs else { return hide() }
        // She exists once: one left on the screen by an ended session goes.
        if let other = Avatar.shownNow, other !== self { other.hide() }
        Avatar.shownNow = self
        let frame = state.frame(at)
        her = state.frame(own)
        // Both at once, so that she stays where she is on the screen.
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        webView.setFrameOrigin(NSPoint(x: her.minX - frame.minX - figure.page.side, y: 0))
        panel.setFrame(frame, display: true)
        CATransaction.commit()
        panel.orderFrontRegardless()
        let interval = Double(every) / 1000
        if eyes?.timeInterval != interval {
            eyes?.invalidate()
            eyes = Timer.scheduledTimer(withTimeInterval: interval, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.look() }
            }
        }
    }

    func hide() {
        eyes?.invalidate()
        eyes = nil
        panel.orderOut(nil)
    }

    /// Takes her off the screen for good and lets go of her page. Call nothing after it.
    public func close() {
        hide()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "ra")
    }

    /// Takes clicks where the pointer is or lets them through, tells the page of the pointer, and goes with it
    /// while the user moves her.
    func look() {
        guard panel.isVisible else { return }
        let pointed = state.pointer(at: pointer())
        if pointed.moved || pointed.dropped { onLayout() }
        panel.ignoresMouseEvents = !pointed.takesClicks
        guard let told = pointed.told else { return }
        send(event: "avatar.pointer", data: ["x": told.at.x, "y": told.at.y, "over": told.over])
    }

    // MARK: What the self-test reads

    /// Her panel's frame on the screen, in AppKit's coordinates, the room for her balloon and her
    /// bubbles included.
    public var frame: CGRect { panel.frame }
    public var isOnScreen: Bool { panel.isVisible }
    /// Whether a click on her goes to the app under her.
    public var passesClicks: Bool { figure.passesClicks }
    /// How much wider her bubbles make her panel, at the side they stand at.
    public var beside: (left: CGFloat, right: CGFloat) { (her.minX - panel.frame.minX, panel.frame.maxX - her.maxX) }
    /// Her balloon and her bubbles, where her page shows them now: in its points from the top-left corner of her
    /// own part, y downward.
    public private(set) var spots: [CGRect] = []
    /// Whether her panel takes a click where the pointer is now.
    public var takesClicksNow: Bool { !panel.ignoresMouseEvents }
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
        let done = { self.post(["id": id, "result": [String: Any]()]) }
        switch method {
        case "system.info": post(["id": id, "result": Words.info])
        case "avatar.ready":
            let expressions = files?.model.expressions.map { ["name": $0.name, "file": $0.file] } ?? []
            let settings = files?.code == nil ? files?.model.settings : nil
            post([
                "id": id,
                "result": [
                    "model": settings ?? NSNull(), "code": files?.code ?? NSNull(), "expressions": expressions,
                    "width": figure.page.width, "height": figure.page.height, "margin": figure.page.side,
                    "keys": [
                        "start": keys.start ?? NSNull(), "talk": keys.talk ?? NSNull(), "stop": keys.stop ?? NSNull(),
                    ] as [String: Any],
                    "items": items.map { item -> [String: Any] in
                        if case .task(let label, let text) = item { return ["name": "task", "label": label, "task": text] }
                        return ["name": item.json]
                    },
                ] as [String: Any],
            ])
            ready = true
            for (event, data) in waiting { post(["event": event, "data": data]) }
            waiting = []
        case "avatar.open":
            done()
            onOpen()
        case "avatar.menu":
            done()
            onMenu()
        case "avatar.item":
            done()
            // One of her menu's: a task by its text, as the user set it. Live also from its mark on
            // her once it broke off, whether or not her menu has it.
            let name = params["name"] as? String
            let chosen: AvatarItem? = name == "live" ? .live : items.first { item in
                if case .task(_, let text) = item { return name == "task" && params["task"] as? String == text }
                return item.json as? String == name
            }
            if let chosen { onItem(chosen) }
        case "avatar.talk":
            done()
            onTalk(params["on"] as? String == "her" ? .her : .bubble, params["down"] as? Bool == true)
        case "avatar.drag":
            done()
            state.tell(.dragged(state.global(pointer())))
        case "avatar.balloon":
            spots = (params["spots"] as? [[Double]] ?? []).map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
            state.tell(.room(params))
            post(["id": id, "result": ["side": figure.side.rawValue]])
        default:
            post(["id": id, "error": ["code": "unknown", "message": "There is no method called \(method)."]])
        }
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

/// A web view that takes the first click: her panel never has the keyboard, so every click on her
/// is a first one, and it must open the task box at once.
private final class AvatarWebView: WKWebView {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
