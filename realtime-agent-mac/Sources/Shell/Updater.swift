// The newer version there is, from when the library found it to its place on the disk: what Settings' General
// page shows of it and what its button does (docs/code/bridge.md, "A newer version").
import AppKit
import ShellProtocol

@MainActor
public final class Updater {
    private enum Step {
        case downloading, checking
        /// It is beside the app, and goes in when nothing is under way.
        case waiting(URL, version: String)
        case failed(Wording)
    }

    /// The new version is in its place: the app is to open again. Whoever does it says when that failed.
    public var onInstalled: (_ failed: @escaping @MainActor (Error) -> Void) -> Void = { _ in }

    private let pages: Pages
    private let installer: UpdateInstaller
    private let app: URL
    private let open: (URL) -> Void
    private var found = Pages.Updates()
    private var step: Step?
    /// Neither who signed the app nor where it is changes while it runs. Asked once there is something new.
    private lazy var installs = installer.canReplace(app)

    /// `app` is the one that runs, and `open` shows a page in the browser.
    public init(pages: Pages, installer: UpdateInstaller, app: URL, open: @escaping (URL) -> Void) {
        self.pages = pages
        self.installer = installer
        self.app = app
        self.open = open
    }

    public var version: String? { found.update?.version }

    /// `update.get`.
    public var view: [String: Any] {
        guard let version else { return ["newer": NSNull(), "installs": false, "step": NSNull()] }
        return ["newer": version, "installs": installs, "step": shown ?? NSNull()]
    }

    private var shown: [String: Any]? {
        switch step {
        case .downloading:
            let came = found.came ?? (done: 0, total: found.update?.size ?? 0)
            return ["state": "downloading", "done": came.done, "total": came.total]
        case .checking: return ["state": "checking"]
        case .waiting: return ["state": "waiting"]
        case .failed(let why): return ["state": "failed", "detail": why.shown]
        case nil: return nil
        }
    }

    /// Once a second: the library looks when that is due, and a new version that is ready goes in, both only
    /// when the app is not `busy`.
    public func tick(busy: Bool) {
        if let now = try? pages.updates(busy: busy) { found = now }
        guard !busy, case .waiting(let new, let version) = step else { return }
        do {
            try installer.install(new, over: app, version: version)
        } catch {
            step = .failed(Wording(error))
            return
        }
        step = nil
        onInstalled { [weak self] error in self?.notOpened(error) }
    }

    private func notOpened(_ error: Error) {
        do {
            try installer.putBack(app)
            step = .failed(.words("update.not_opened", ["why": error.localizedDescription]))
        } catch {
            step = .failed(Wording(error.localizedDescription))
        }
    }

    /// "Check now": `then` hears how it went once the server has answered.
    public func look(then: @escaping @MainActor (Result<Void, Error>) -> Void) {
        let pages = pages
        DispatchQueue.global(qos: .userInitiated).async {
            let came = Result { try pages.lookForUpdate() }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { then(came.map { self.found = $0 }) }
            }
        }
    }

    /// The button: puts the new version in this one's place, or opens its page where the app cannot.
    public func start() {
        guard installs else { return showPage() }
        switch step {
        case .downloading, .checking, .waiting: return
        case .failed, nil: step = .downloading
        }
        let (pages, installer, app) = (pages, installer, app)
        DispatchQueue.global(qos: .userInitiated).async {
            let came = Result {
                let (image, version) = try pages.downloadUpdate()
                DispatchQueue.main.async { MainActor.assumeIsolated { self.step = .checking } }
                return Step.waiting(try installer.stage(image, beside: app, version: version), version: version)
            }
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    switch came {
                    case .success(let waiting): self.step = waiting
                    case .failure(let error): self.step = .failed(Wording(error))
                    }
                }
            }
        }
    }

    /// What is new, and the files.
    public func showPage() {
        if let page = found.update?.page { open(page) }
    }
}
