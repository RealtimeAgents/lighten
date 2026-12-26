// What the pages of the setup and Settings ask about the app's files, its keys and its settings, and
// what the app itself has to know of them. The Rust library answers all of it, on every system the same
// (docs/code/bridge.md); this is the only place that knows the form of its answers. `Shell` has
// no library in it, so that the tests can build it: the target `RustParts` brings the one that calls it.

import Foundation
import Overlay
import ShellProtocol

/// The library's answer to one request in JSON (`ra_pages_answer` of ra_embed.h). From any thread.
public protocol PagesLibrary: Sendable {
    func answer(_ request: Data) -> Data
}

public struct Pages: Sendable {
    /// What a page's request came to. Its values are JSON's, which nobody changes.
    public enum Answer: @unchecked Sendable {
        /// `nextSession`: what was changed reaches a session only when one starts.
        case result(Any, nextSession: Bool)
        /// The method is the system's own. `path` is the file it is about, `page` the address, for one
        /// of which the library knows that.
        case shell(path: URL?, page: URL?)
    }

    private let library: any PagesLibrary

    public init(_ library: any PagesLibrary) {
        self.library = library
    }

    // MARK: For the pages

    /// These ask a server, read many files or run something of the user's, which may take seconds. The others are asked where the page is, one after the other.
    private static let slow: Set<String> = [
        "team.get", "browser.open", "cli_agents.check", "cli_agents.known", "config.get", "configuration.export", "history.clear",
        "history.delete", "history.get", "history.list", "history.text", "keys.check", "model.test", "models.ask",
        "models.check", "models.served", "models.sources", "speech.delete", "storage.get",
    ]

    /// Asks what a page asked, and hands on what came of it: at once, or for one that takes long once it
    /// is there.
    @MainActor
    public func ask(_ request: SetupRequest, then: @escaping @MainActor (Result<Answer, Error>) -> Void) {
        guard Pages.slow.contains(request.method) else { return then(Result { try answer(request.data) }) }
        DispatchQueue.global(qos: .userInitiated).async {
            let came = Result { try answer(request.data) }
            DispatchQueue.main.async { MainActor.assumeIsolated { then(came) } }
        }
    }

    /// Throws `SetupError` with the library's words.
    private func answer(_ request: Data) throws -> Answer {
        let said = try JSONSerialization.jsonObject(with: library.answer(request)) as? [String: Any] ?? [:]
        if let error = said["error"] as? [String: Any] {
            throw SetupError(code: error["code"] as? String ?? "failed", message: Pages.words(error["words"]) ?? "")
        }
        guard let result = said["result"] else {
            return .shell(
                path: (said["path"] as? String).map { URL(fileURLWithPath: $0) },
                page: (said["page"] as? String).flatMap { URL(string: $0) })
        }
        return .result(result, nextSession: said["next_session"] as? Bool == true)
    }

    // MARK: For the app itself (docs/code/bridge.md, "Asked by the app itself")

    /// How things stand, for which no configuration file is made where there is none yet.
    public struct State {
        /// The language the user set (`appearance.language`); nil for the system's.
        public let language: String?
        /// The setup opens by itself: it was begun and never done, or nothing is there yet.
        public let opensSetup: Bool
        /// Where the keys and the sign-in are kept, by the file's word.
        fileprivate let secrets: String
    }

    public func state() throws -> State {
        let said = try ask("app.state")
        return State(
            language: said["language"] as? String, opensSetup: said["opens_setup"] as? Bool == true,
            secrets: "\(said["secrets"] ?? "")")
    }

    /// Throws `ShellError` when the configuration names a place there is not.
    public func secrets() throws -> SecretsPlace {
        let named = try state().secrets
        guard let place = SecretsPlace(rawValue: named) else {
            throw ShellError(.words("file.secrets", ["value": named]))
        }
        return place
    }

    /// The configuration as it is now.
    public struct Config {
        /// All of it, for the parts of the app that read a section themselves (`VoiceSettings`,
        /// `Appearance`, `PhoneSettings`, the library's executor): what counts is written out there also
        /// where the file does not say it.
        public let data: Data
        private let settings: [String: Any]

        fileprivate init(_ said: [String: Any]) {
            data = Data((said["config"] as? String ?? "").utf8)
            settings = said["settings"] as? [String: Any] ?? [:]
        }

        /// Whether a task goes on by itself until its goal is reached.
        public var persistent: Bool { settings["persistent"] as? Bool == true }
        /// Whether other apps may control this Mac through MCP.
        public var mcp: Bool { settings["mcp"] as? Bool == true }
        /// Whether what is typed into a terminal counts as the user's own word.
        public var terminalAnswers: Bool { settings["terminal_answers"] as? Bool == true }
        /// Whether actions go without the user's mouse where they can.
        public var actsInBackground: Bool { settings["act_in_background"] as? Bool == true }
        /// Who may hear the user and see the screen in Live (`Talks.who`).
        public var agreed: [String] { settings["live_consent"] as? [String] ?? [] }
    }

    /// A file is made where there is none. `withKeys`: the keys that are kept are in the program's
    /// environment then, for a part of the app that reads one there.
    public func config(withKeys: Bool = false) throws -> Config { Config(try ask("app.config", ["keys": withKeys])) }

    /// The model Live talks with: the one chosen for it, or who stands in for that while its key is not
    /// there; or before there is one the one that `addLive` adds.
    public struct Talks {
        /// Its provider's name for it.
        public let model: String
        /// Its key is kept, or it needs none.
        public let hasKey: Bool
        /// Who hears the user and sees the screen, by the id the yes to that is kept under.
        public let who: String
        /// What the first-time sheet says of it: who that is, whose key pays, and about what it costs.
        public let says: [String: Any]
        /// What it could be, in words, for whoever has no key yet.
        public let voices: String
        /// After how many seconds with nothing said and nothing done Live turns itself off; nil while the
        /// configuration has no Live.
        public let idleOffS: Double?
        /// Whether what it says is heard; nil where nobody says.
        public let speaks: Bool?

        fileprivate init(_ said: [String: Any]) {
            model = said["model"] as? String ?? ""
            hasKey = said["has_key"] as? Bool == true
            who = said["who"] as? String ?? ""
            says = said["sheet"] as? [String: Any] ?? [:]
            voices = said["voices"] as? String ?? ""
            idleOffS = said["idle_off_s"] as? Double
            speaks = said["speaks"] as? Bool
        }
    }

    /// What a session starts with that starts now.
    public struct Start {
        /// `data` is what the core gets, too.
        public let config: Config
        public let hotkeys: [HotkeyBinding]
        /// Who does the ordinary tasks, for the user: a model's name, or a team's title.
        public let main: String?
        public let talks: Talks
        /// How its models work together, as `session.get` says it: what the file says may be another later.
        public let inUse: [String: Any]
        /// Why none can start: a key or a sign-in that is not there. `signIn`: the sign-in, or that too.
        public let lacks: (words: Wording, signIn: Bool)?
        /// What the configuration has that nothing reads.
        public let unread: Wording?
    }

    /// The keys that are kept are in the program's environment then. Throws what is wrong with the
    /// configuration, or with the files that say how its models work together.
    public func start() throws -> Start {
        let said = try ask("app.session")
        let lacks = said["lacks"] as? [String: Any]
        return Start(
            config: Config(said), hotkeys: try HotkeyText.bindings(said["hotkeys"] as? [String: String] ?? [:]),
            main: said["main"] as? String, talks: Talks(said["talks"] as? [String: Any] ?? [:]),
            inUse: said["in_use"] as? [String: Any] ?? [:],
            lacks: lacks.map { (words: Pages.words($0["words"]) ?? "", signIn: $0["sign_in"] as? Bool == true) },
            unread: Pages.words(said["unread"]))
    }

    /// Changes one setting, as Settings does, by its name there. Throws when the file cannot be changed
    /// now, or does not take the value.
    public func set(_ name: String, _ value: Any) throws { try ask("settings.set", ["name": name, "value": value]) }

    /// The setup is on the screen: until it is done it opens again where it was left.
    public func beginSetup() throws { try ask("app.begin_setup") }

    /// Gives a configuration without Live what turning it on needs: a model, and the usual way to work
    /// with it.
    public func addLive() throws { try ask("app.add_live") }

    /// A newer version of the app that is published, and how much of its file is here while it is fetched.
    public struct Updates: Sendable {
        /// `size` is its file's, in bytes.
        public private(set) var update: (version: String, page: URL?, size: Int)?
        public private(set) var came: (done: Int, total: Int)?

        public init() {}

        fileprivate init(_ said: [String: Any]) {
            if let update = said["update"] as? [String: Any], let version = update["version"] as? String {
                let page = (update["page"] as? String).flatMap { URL(string: $0) }
                self.update = (version, page, update["size"] as? Int ?? 0)
            }
            if let came = said["came"] as? [String: Any] {
                self.came = (came["done"] as? Int ?? 0, came["total"] as? Int ?? 0)
            }
        }
    }

    /// What was found so far. To be asked again and again: the library looks by itself when that is due,
    /// but not while the app is `busy`.
    public func updates(busy: Bool) throws -> Updates { Updates(try ask("app.update", ["busy": busy])) }

    /// Looks now, which takes as long as the server does. Throws when it cannot be found out.
    public func lookForUpdate() throws -> Updates { Updates(try ask("app.look_for_update")) }

    /// Fetches the new version's disk image, which takes as long as it does. Throws when what came is not
    /// what was published.
    public func downloadUpdate() throws -> (image: URL, version: String) {
        let said = try ask("app.download_update")
        guard let file = said["file"] as? String, let version = said["version"] as? String else {
            throw ShellError(.words("update.no_image"))
        }
        return (URL(fileURLWithPath: file), version)
    }

    /// What the records in `file` say, of a session that had one task to do, for the report of `--run-task`.
    /// Throws when the file is not there.
    public func runRecords(_ file: URL) throws -> RunTaskRecords {
        let said = try ask("app.run_records", ["file": file.path])
        let pause = (said["longest_pause"] as? [String: Any]).map {
            RunTaskRecords.Pause(
                part: $0["part"] as? String ?? "", ms: $0["ms"] as? Double ?? 0,
                fromMs: $0["ms_after_start"] as? Double ?? 0)
        }
        let agents = (said["agents"] as? [[String: Any]])?.map {
            RunTaskRecords.AgentShare(
                name: $0["name"] as? String ?? "", model: $0["model"] as? String ?? "", ms: $0["ms"] as? Double ?? 0,
                costUsd: $0["cost_usd"] as? Double, requests: $0["requests"] as? Int ?? 0)
        }
        return RunTaskRecords(
            task: said["task"] as? String, taskDone: said["done"] as? Bool,
            actions: said["actions"] as? [String: Int] ?? [:], msByPart: said["ms_by_part"] as? [String: Double],
            longestPause: pause, agents: agents)
    }

    /// The page's own way to ask, for what is known to be the library's.
    @discardableResult
    public func ask(_ method: String, _ params: [String: Any] = [:]) throws -> [String: Any] {
        let request = try JSONSerialization.data(withJSONObject: ["method": method, "params": params])
        guard case .result(let result, _) = try answer(request) else { return [:] }
        return result as? [String: Any] ?? [:]
    }

    /// Words as the library writes them: a text, or a key with its values.
    private static func words(_ said: Any?) -> Wording? {
        guard let said, !(said is NSNull),
            let json = try? JSONSerialization.data(withJSONObject: said, options: .fragmentsAllowed)
        else { return nil }
        return try? JSONDecoder().decode(Wording.self, from: json)
    }
}
