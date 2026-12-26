import AppKit
import Overlay
import Shell
import ShellProtocol
// WebKit's handler protocols predate Swift's checks of what crosses threads.
@preconcurrency import WebKit

/// The first-run setup: the page of realtime-agent-ui, built into the app's `Resources/setup`, in a
/// web view that loads only those files, and the app's side of the page's bridge
/// (docs/code/bridge.md). What it asks is the library's to answer (`Pages`), but for the system's
/// own: the permissions are `SystemMethods`', the login item and the ChatGPT sign-in `AccountMethods`',
/// and the others are here: coming to the front, relaunching and trying one's voice.
@MainActor
final class SetupWindow: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
    /// The page's address: `ra-setup://app/index.html`.
    static let scheme = PageFiles.scheme

    let window: NSWindow
    let webView: WKWebView
    /// What the page asked for, by method, in order: for the self-test.
    private(set) var asked: [String] = []
    /// The setup is finished: the app starts as the configuration now says, and does the task the user
    /// picked on the last page, if there is one.
    var onFinish: (_ task: String?) -> Void = { _ in }
    /// The page asked to start the app again.
    var onRelaunch: () -> Void = {}
    /// The setup is done: who stands on the screen from then on comes in beside the window.
    var onGreet: () -> Void = {}

    private let configuration: Configuration
    private let chatGPT: ChatGPTAccount
    private lazy var accounts = AccountMethods(chatGPT: chatGPT) { [weak self] in self?.send($0) }
    private nonisolated(unsafe) var languageWatch: NSObjectProtocol?
    /// The `speech.*` methods, made at the page's first: their downloads' events go to the page.
    private lazy var speech = SpeechBridge(speech: .standard) { [weak self] in self?.send($0) }

    private lazy var tryVoice = TryVoice(configuration: configuration) { [weak self] in self?.send($0) }

    /// The page's folder in this app's bundle.
    nonisolated static var pageFolder: URL { Bundle.main.resourceURL!.appendingPathComponent("setup") }

    /// Builds the window and starts loading the page, without showing it. `configuration` is the
    /// file the page reads and changes, which also says where keys are kept; `chatGPT` is the
    /// sign-in with a ChatGPT plan.
    init(configuration: Configuration, chatGPT: ChatGPTAccount, root: URL = SetupWindow.pageFolder) {
        self.configuration = configuration
        self.chatGPT = chatGPT
        let setup = WKWebViewConfiguration()
        // Nothing the page keeps outlives the window: its progress is the app's (`progress.set`).
        setup.websiteDataStore = .nonPersistent()
        // On the configuration the web view is made with: it cannot be added later.
        setup.setURLSchemeHandler(PageFiles(root: root), forURLScheme: SetupWindow.scheme)
        webView = WKWebView(frame: NSRect(x: 0, y: 0, width: 760, height: 640), configuration: setup)
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 760, height: 640), styleMask: [.titled, .closable, .miniaturizable],
            backing: .buffered, defer: false)
        super.init()
        // Before the page loads; the web view shares this controller with the configuration.
        webView.configuration.userContentController.add(self, name: "ra")
        webView.navigationDelegate = self
        window.title = Wording.words("window.setup").shown
        window.contentView = webView
        window.isReleasedWhenClosed = false
        window.center()
        webView.load(URLRequest(url: URL(string: "\(SetupWindow.scheme)://app/index.html")!))
        languageWatch = Words.onChange { [weak self] in
            self?.window.title = Wording.words("window.setup").shown
            self?.send(SetupMessage.event("language.changed", Words.info))
        }
    }

    deinit {
        if let languageWatch { NotificationCenter.default.removeObserver(languageWatch) }
    }

    // MARK: Only the page's own files

    func webView(
        _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        decisionHandler(action.request.url?.scheme == SetupWindow.scheme ? .allow : .cancel)
    }

    // MARK: The bridge

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let text = message.body as? String, let request = SetupRequest(text: text) else { return }
        asked.append(request.method)
        configuration.pages.ask(request) { [weak self] came in
            do {
                switch try came.get() {
                case .shell(_, let page): try self?.handle(request, page: page)
                case .result(let result, _): self?.answered(request, result)
                }
            } catch {
                self?.send(SetupMessage.failure(request.id, error))
            }
        }
    }

    /// Hands on the library's answer, and does what follows from it here.
    private func answered(_ request: SetupRequest, _ result: Any) {
        send(SetupMessage.answer(request.id, result))
        switch request.method {
        case "setup.finish": onFinish(request.params["task"] as? String)
        case "config.setLanguage": Language.follow(configuration)
        // The model to load, or the languages it is picked for, changed: it loads now, so the talk key
        // is ready once the setup is done.
        case "config.setVoice", "config.setLanguages":
            if let now = try? configuration.pages.config() { LocalSpeech.standard.prepare(config: now.data, onlyChosen: true) }
        default: break
        }
    }

    /// What is the system's or the window's own. `page` is the address to open, for `keys.openPage`.
    private func handle(_ request: SetupRequest, page: URL?) throws {
        let answer = { (result: Any) in self.send(SetupMessage.answer(request.id, result)) }
        switch request.method {
        case "system.info":
            answer(Words.info)
        case "app.relaunch":
            answer([String: Any]())
            onRelaunch()
        case "setup.greet":
            answer([String: Any]())
            onGreet()
        case "browser.name":
            // The library has not found the one most people have: the one the system opens pages with.
            let app = NSWorkspace.shared.urlForApplication(toOpen: URL(string: "https://www.apple.com")!)
            answer(["name": app.flatMap { OpenTarget.app(at: $0).names.last } as Any? ?? NSNull()])
        case "app.front":
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            answer([String: Any]())
        case "keys.openPage":
            if let page { NSWorkspace.shared.open(page) }
            answer([String: Any]())
        case "voice.try":
            answer(try tryVoice.answer(request.params))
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

    /// The user pressed on the avatar beside the window: as if they had pressed to go on without a first task.
    func begin() { send(SetupMessage.event("setup.begin", [String: Any]())) }

    /// Hands one message to the page.
    func send(_ text: String) {
        webView.callAsyncJavaScript("window.raBridge.receive(text)", arguments: ["text": text], in: nil, in: .page)
    }

    /// Stops what the window started that would outlive it.
    func closed() {
        accounts.stop()
        speech.stop()
        tryVoice.stop()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "ra")
    }
}
