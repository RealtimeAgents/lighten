import AppKit
import Overlay
import Shell
import ShellProtocol
import UniformTypeIdentifiers
// WebKit's handler protocols predate Swift's checks of what crosses threads.
@preconcurrency import WebKit

/// Settings: the page `settings.html` of realtime-agent-ui, built into the app's `Resources/setup`
/// beside the setup's, in a web view that loads only those files, and the app's side of its bridge
/// (docs/code/bridge.md, "Settings"). What it asks is the library's to answer (`Pages`), but for
/// the system's own: the permissions are `SystemMethods`', the login item, the ChatGPT sign-in and
/// sign-out `AccountMethods`', the speech models `SpeechBridge`'s; the rest is here.
@MainActor
final class SettingsPage: NSObject, WKScriptMessageHandler, WKNavigationDelegate, WKUIDelegate {
    let window: NSWindow
    let webView: WKWebView
    /// What the page asked for, by method, in order: for the self-test.
    private(set) var asked: [String] = []
    /// The page asked to stop the session and start a new one.
    var onRestart: () -> Void = {}
    /// The page asked for the first-run setup.
    var onSetup: () -> Void = {}
    /// The user wants this done, as if they had typed it; false when no session runs that could.
    var onTask: (String) -> Bool = { _ in false }
    /// The page asked to start the app again (Screen Recording takes effect only then).
    var onRelaunch: () -> Void = {}
    /// MCP was turned on or off in the file.
    var onMcp: (Bool) -> Void = { _ in }
    /// The user said in the page whether a terminal answers for them.
    var onTerminalAnswers: (Bool) -> Void = { _ in }
    /// Whether a task is under way or another program acts.
    var atWork: () -> Bool = { false }
    /// Persistent was turned on or off in the file.
    var onPersistent: (Bool) -> Void = { _ in }
    /// Live is to be on or off, as from its menu item: the first time its sheet asks.
    var onLive: (Bool) -> Void = { _ in }
    /// Something about the user's phones was changed in the file.
    var onPhone: () -> Void = {}
    /// The page changed something that reaches a session only when one starts.
    var onChange: () -> Void = {}

    private let configuration: Configuration
    private let phones: PhoneHost
    private let updater: Updater
    /// The page knows this of a newer version.
    private var update: [String: Any] = [:]
    private let chatGPT: ChatGPTAccount
    private lazy var accounts: AccountMethods = {
        let accounts = AccountMethods(chatGPT: chatGPT) { [weak self] in self?.send($0) }
        accounts.onSignIn = { [weak self] in self?.onChange() }
        return accounts
    }()
    /// The `speech.*` methods, made at the page's first: their downloads' events go to the page.
    private lazy var speech = SpeechBridge(speech: .standard) { [weak self] in self?.send($0) }
    /// The page shows which displays there are.
    private nonisolated(unsafe) var screensWatch: NSObjectProtocol?
    private nonisolated(unsafe) var languageWatch: NSObjectProtocol?
    /// The session as `session.get` answers; `sessionChanged` sets it.
    private var session: [String: Any] = [
        "running": false, "problem": NSNull(), "unregistered": [String](), "waiting": NSNull(),
        "standing": NSNull(), "in_use": NSNull(),
    ]

    /// Builds the window and starts loading the page at `page` (one of docs/code/bridge.md's), without
    /// showing it. `configuration` is the file the page reads and changes, which also says where
    /// keys and records are kept; `chatGPT` is the sign-in with a ChatGPT plan; `phones` and `updater` are
    /// the app's, which outlive the window.
    init(
        configuration: Configuration, chatGPT: ChatGPTAccount, phones: PhoneHost, updater: Updater, page: String,
        root: URL = SetupWindow.pageFolder
    ) {
        self.configuration = configuration
        self.phones = phones
        self.updater = updater
        self.chatGPT = chatGPT
        let made = WKWebViewConfiguration()
        // Nothing the page keeps outlives the window: what it shows is the app's.
        made.websiteDataStore = .nonPersistent()
        // On the configuration the web view is made with: it cannot be added later.
        made.setURLSchemeHandler(PageFiles(root: root), forURLScheme: SetupWindow.scheme)
        let frame = NSRect(x: 0, y: 0, width: 860, height: 640)
        webView = WKWebView(frame: frame, configuration: made)
        window = NSWindow(
            contentRect: frame, styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered,
            defer: false)
        super.init()
        // Before the page loads; the web view shares this controller with the configuration.
        webView.configuration.userContentController.add(self, name: "ra")
        webView.navigationDelegate = self
        webView.uiDelegate = self
        window.title = Wording.words("window.settings").shown
        window.contentView = webView
        window.contentMinSize = NSSize(width: 720, height: 480)
        window.isReleasedWhenClosed = false
        window.center()
        webView.load(URLRequest(url: URL(string: "\(SetupWindow.scheme)://app/settings.html#\(page)")!))
        screensWatch = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.fileChanged() }
        }
        languageWatch = Words.onChange { [weak self] in
            self?.window.title = Wording.words("window.settings").shown
            self?.send(SetupMessage.event("language.changed", Words.info))
        }
    }

    deinit {
        if let languageWatch { NotificationCenter.default.removeObserver(languageWatch) }
        if let screensWatch { NotificationCenter.default.removeObserver(screensWatch) }
    }

    /// Shows one of the page's pages (`settings.page`).
    func show(page: String) {
        send(SetupMessage.event("settings.page", ["page": page]))
    }

    /// The file was changed outside this window, in the menu, on a bubble or on the card: the page
    /// reads it again.
    func fileChanged() {
        send(SetupMessage.event("settings.changed", [String: Any]()))
    }

    /// The phones, their code or what is wrong with them changed: the page asks again.
    func phonesChanged() {
        send(SetupMessage.event("phone.changed", [String: Any]()))
    }

    /// The session as it is now: whether one runs, what is wrong, the hot keys another app holds,
    /// what a change of the settings waits for, how things stand in the one that runs and how its
    /// models work together (`Pages.Start.inUse`). The page hears of each change.
    func sessionChanged(
        running: Bool, problem: Wording?, unregistered: [String], waiting: SettingsChange.Busy?, standing: Standing?,
        inUse: [String: Any]?
    ) {
        let now: [String: Any] = [
            "running": running, "problem": problem?.shown ?? NSNull(), "unregistered": unregistered,
            "waiting": waiting?.rawValue ?? NSNull(), "standing": standing?.json.foundation ?? NSNull(),
            "in_use": inUse ?? NSNull(),
        ]
        guard !NSDictionary(dictionary: now).isEqual(to: session) else { return }
        session = now
        send(SetupMessage.event("session.changed", now))
    }

    /// The page hears how it stands with a newer version, when that is another than before.
    func updateChanged() {
        let now = updater.view
        guard !NSDictionary(dictionary: now).isEqual(to: update) else { return }
        update = now
        send(SetupMessage.event("update.changed", now))
    }

    /// Stops what the window started that would outlive it.
    func closed() {
        accounts.stop()
        speech.stop()
        phones.hideCode()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "ra")
    }

    // MARK: Only the page's own files

    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        decisionHandler(action.request.url?.scheme == SetupWindow.scheme ? .allow : .cancel)
    }

    // MARK: The files the page asks for

    /// The page's file field ("Import a file…"): the system's file picker, over the window. The page
    /// gets the file picked, and no other.
    func webView(
        _ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo,
        completionHandler: @escaping ([URL]?) -> Void
    ) {
        let panel = NSOpenPanel()
        // What the page's fields take: a team, also one written in Python, and an exported configuration.
        panel.allowedContentTypes = [.json, .pythonScript, .zip]
        panel.beginSheetModal(for: window) { response in
            completionHandler(response == .OK ? panel.urls : nil)
        }
    }

    // MARK: The bridge

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let text = message.body as? String, let request = SetupRequest(text: text) else { return }
        asked.append(request.method)
        do {
            try check(request)
        } catch {
            return send(SetupMessage.failure(request.id, error))
        }
        configuration.pages.ask(request) { [weak self] came in
            do {
                switch try came.get() {
                case .shell(let path, let page): try self?.handle(request, path: path, page: page)
                case .result(let result, let nextSession): self?.answered(request, result, nextSession)
                }
            } catch {
                self?.send(SetupMessage.failure(request.id, error))
            }
        }
    }

    /// Throws `SetupError` for what only this side can tell is not to be done now.
    private func check(_ request: SetupRequest) throws {
        let (name, value) = (request.params["name"] as? String, request.params["value"])
        switch request.method {
        // Not by a click of an agent's own: this switch says that a yes is the user's.
        case "settings.set" where name == "terminal_answers" && value as? Bool == true && atWork():
            throw SetupError(code: "invalid", message: .words("page.at_work"))
        case "settings.set" where name == "avatar_model":
            try ChosenFigure.check(folder: value, live2d: Live2D.runtime != nil)
        // Nor what may run on this Mac.
        case "appearance.allow":
            if atWork() { throw SetupError(code: "invalid", message: .words("page.at_work")) }
            // The yes is for what the file says now.
            guard let figure = try self.figure() else {
                throw SetupError(code: "invalid", message: .words("own.just_changed", ["file": "figure.js"]))
            }
            try figure.check(request.params["hash"] as? String)
        // What works now has its files where the user's others would come.
        case "configuration.import" where atWork():
            throw SetupError(code: "failed", message: .words("carried.at_work"))
        // Nor what is remembered of the user, which only they may say.
        case "memory.add" where atWork(), "memory.set" where atWork():
            throw SetupError(code: "failed", message: .words("page.memory_at_work"))
        default: break
        }
    }

    private func figure() throws -> ChosenFigure? {
        ChosenFigure(Appearance(config: try configuration.pages.config().data))
    }

    /// Hands on the library's answer, with what only this side knows, and does what follows from it here.
    /// `nextSession`: what was changed reaches a session only when one starts.
    private func answered(_ request: SetupRequest, _ result: Any, _ nextSession: Bool) {
        var result = result
        if request.method == "settings.get", var view = result as? [String: Any] {
            view["displays"] = ScreenNames.all()
            let excluded = (view["values"] as? [String: Any])?["excluded_apps"] as? [String] ?? []
            view["app_names"] = SettingsPage.names(of: excluded)
            result = view
        }
        send(SetupMessage.answer(request.id, result))
        if nextSession { onChange() }
        // What was still to come of a model that is deleted is not wanted either.
        if request.method == "speech.delete", let id = request.params["id"] as? String { LocalSpeech.standard.cancel(id) }
        switch request.method {
        case "config.setVoice", "config.setLanguages", "configuration.import", "settings.set", "settings.reset": break
        default: return
        }
        guard let now = try? configuration.pages.config() else { return }
        // The model to load, or the languages it is picked for, changed: it loads now, ready for the
        // session's next start.
        guard request.method.hasPrefix("settings.") else {
            LocalSpeech.standard.prepare(config: now.data)
            // Each of these may be another in a configuration that was imported.
            if request.method == "configuration.import" {
                onMcp(now.mcp)
                onTerminalAnswers(now.terminalAnswers)
                onPersistent(now.persistent)
                onPhone()
                Language.follow(configuration)
            }
            return
        }
        switch request.params["name"] as? String {
        case "mcp": onMcp(now.mcp)
        case "terminal_answers": onTerminalAnswers(now.terminalAnswers)
        case "persistent": onPersistent(now.persistent)
        case "phone", "phone_keep_awake": onPhone()
        case "language": Language.follow(configuration)
        default: break
        }
    }

    /// The names of those of the apps `ids` that this computer has.
    private static func names(of ids: [String]) -> [String: String] {
        let there = ids.compactMap { id in
            NSWorkspace.shared.urlForApplication(withBundleIdentifier: id).map {
                (id, $0.deletingPathExtension().lastPathComponent)
            }
        }
        return Dictionary(there, uniquingKeysWith: { first, _ in first })
    }

    /// What is the system's or the app's own. `path` is the file to show, for `files.reveal` and those
    /// that write one, `page` the address to open, for `keys.openPage`.
    private func handle(_ request: SetupRequest, path: URL?, page: URL?) throws {
        let answer = { (result: Any) in self.send(SetupMessage.answer(request.id, result)) }
        switch request.method {
        case "system.info":
            answer(Words.info)
        case "app.relaunch":
            answer([String: Any]())
            onRelaunch()
        case "setup.open":
            answer([String: Any]())
            onSetup()
        case "history.again":
            guard let text = request.params["text"] as? String, onTask(text) else {
                throw SetupError(code: "failed", message: .words("page.no_session"))
            }
            answer([String: Any]())
        case "session.get":
            answer(session)
        case "session.restart":
            answer([String: Any]())
            onRestart()
        case "live.turn":
            guard let on = request.params["on"] as? Bool else {
                throw SetupError(code: "invalid", message: "On, or off?")
            }
            answer([String: Any]())
            onLive(on)
        case "command.link":
            linkCommand(request.id)
        case "files.reveal", "history.give", "history.export", "configuration.export":
            if let path { NSWorkspace.shared.activateFileViewerSelecting([path]) }
            answer([String: Any]())
        case "keys.openPage":
            if let page { NSWorkspace.shared.open(page) }
            answer([String: Any]())
        case "update.get":
            answer(updater.view)
        case "update.look":
            updater.look { [weak self] came in
                guard let self else { return }
                switch came {
                case .success: answer(updater.view)
                case .failure(let error): send(SetupMessage.failure(request.id, error))
                }
            }
        case "update.start":
            updater.start()
            answer([String: Any]())
            updateChanged()
        case "update.notes":
            updater.showPage()
            answer([String: Any]())
        case "apps.choose":
            chooseApp(answer)
        case "appearance.get":
            answer([
                "live2d": Live2D.runtime != nil, "bundled": Live2D.bundledName ?? NSNull(),
                "figure": try figure().map { $0.json as Any } ?? NSNull(),
            ])
        case "appearance.chooseModel":
            chooseModel(answer)
        case _ where PhoneHost.methods.contains(request.method):
            answer(try phones.answer(request.method, request.params))
        case _ where SpeechBridge.methods.contains(request.method):
            answer(try speech.answer(request.method, request.params))
        default:
            if try accounts.handle(request, answer: answer) { return }
            guard let result = try SystemMethods.answer(request.method, request.params) else {
                throw SetupError(code: "unknown", message: "There is no method called \(request.method).")
            }
            answer(result)
        }
    }

    /// Has the command `lighten`, which is beside the app's own program, add itself to a
    /// folder where the user's terminal looks (`lighten link`), and answers with what it says went wrong.
    /// It asks the user's shell for those folders, which can take seconds.
    private func linkCommand(_ id: Int) {
        let program = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/lighten")
        DispatchQueue.global(qos: .userInitiated).async {
            let link = Process()
            let err = Pipe()
            link.executableURL = program
            link.arguments = ["link"]
            link.standardOutput = FileHandle.nullDevice
            link.standardError = err
            let message: String
            do {
                try link.run()
                // A few lines at most, which a pipe holds.
                link.waitUntilExit()
                let why = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                message =
                    link.terminationStatus == 0
                    ? SetupMessage.answer(id, ["text": Wording.words("mcp.linked").shown])
                    : SetupMessage.failure(id, SetupError(code: "failed", message: Wording(why)))
            } catch {
                message = SetupMessage.failure(
                    id, SetupError(code: "failed", message: .words("page.no_command")))
            }
            DispatchQueue.main.async { MainActor.assumeIsolated { self.send(message) } }
        }
    }

    /// Hands one message to the page.
    func send(_ text: String) {
        webView.callAsyncJavaScript("window.raBridge.receive(text)", arguments: ["text": text], in: nil, in: .page)
    }

    /// The system's folder picker, over the window, for the avatar's character. `check` sees
    /// that the folder holds one.
    private func chooseModel(_ answer: @escaping (Any) -> Void) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.prompt = Wording.words("choose.use").shown
        panel.message = Wording.words("choose.model").shown
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return answer(["folder": NSNull()]) }
            answer(["folder": url.path])
        }
    }

    /// The system's picker of the installed apps, over the window.
    private func chooseApp(_ answer: @escaping (Any) -> Void) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.application]
        panel.directoryURL = URL(fileURLWithPath: "/Applications")
        panel.prompt = Wording.words("choose.leave_out").shown
        panel.message = Wording.words("choose.app").shown
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url, let id = Bundle(url: url)?.bundleIdentifier else {
                return answer(["app": NSNull()])
            }
            answer(["app": ["id": id, "name": url.deletingPathExtension().lastPathComponent]])
        }
    }
}
