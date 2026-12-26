import CRaEmbed
import Foundation
import RustParts
import Shell
import ShellProtocol

/// The Rust library `ra_embed` as the shell's core: the gate, the core and its models, in this
/// process.
final class RustCore: Core, @unchecked Sendable {
    /// What the command callback gets back from the library: the closure to call.
    private final class Handler {
        let onCommand: @Sendable (ShellCommand) -> Void

        init(_ onCommand: @escaping @Sendable (ShellCommand) -> Void) {
            self.onCommand = onCommand
        }
    }

    private let handler: Unmanaged<Handler>
    private let config: Data
    private let lock = NSLock()
    /// Nil once the session is stopped: the library has freed it.
    private var session: OpaquePointer?
    private var refused = 0
    /// The file the session's records go to, which no other session writes to; nil when the
    /// configuration keeps none.
    private(set) var recordsFile: URL?

    /// Starts a session. `config` is the app's configuration as JSON (the Rust type `AppConfig`);
    /// the models' keys are read from the environment variables it names, and its ChatGPT models'
    /// sign-in from `chatGPT`. Nil only for a configuration of the app's own making with no ChatGPT
    /// model: the user's file may name one, and a session with one does not start without. Throws
    /// `ShellError` with the library's reason when the configuration cannot work.
    init(
        config: Data, hello: Hello, nowUs: Micros, chatGPT: ChatGPTAccount?,
        onCommand: @escaping @Sendable (ShellCommand) -> Void
    ) throws {
        _ = Self.browser
        self.config = config
        let hello = try JSONEncoder().encode(hello)
        handler = Unmanaged.passRetained(Handler(onCommand))
        var error: UnsafeMutablePointer<CChar>?
        let start = { (store: UnsafePointer<ra_secret_store>?) in
            config.withUnsafeBytes { config in
                hello.withUnsafeBytes { hello in
                    ra_start(
                        config.bindMemory(to: UInt8.self).baseAddress, config.count,
                        hello.bindMemory(to: UInt8.self).baseAddress, hello.count, nowUs, store,
                        { context, json, length in
                            guard let context, let json else { return }
                            let handler = Unmanaged<Handler>.fromOpaque(context).takeUnretainedValue()
                            do {
                                handler.onCommand(try ShellCommand(json: Data(bytes: json, count: length)))
                            } catch {
                                // The library is linked into this app, so this is a build of two
                                // halves that do not match. Nothing of the command is carried out.
                                handler.onCommand(
                                    .ended(error: "the core sent a command this shell cannot read: \(error)"))
                            }
                        }, self.handler.toOpaque(), &error)
                }
            }
        }
        // The library copies the store: the pointer need only last the call.
        session = if let chatGPT { withUnsafePointer(to: chatGPT.store, start) } else { start(nil) }
        guard session != nil else {
            let reason = error.map { Wording(String(cString: $0)) } ?? .words("start.no_session")
            ra_string_free(error)
            handler.release()
            throw ShellError(reason)
        }
        let path = ra_records_file(session)
        recordsFile = path.map { URL(fileURLWithPath: String(cString: $0)) }
        ra_string_free(path)
    }

    /// Said once, by the first session: jobs may go to a browser of their own, where the
    /// configuration has it on.
    private static let browser: Void = ra_use_browser()

    /// The words of a key (`Words.say`), which every part of the app has from here (`Start.swift`).
    static let words: Words.Say = { key, values, language in
        guard let text = ra_words(key, values, language) else { return key }
        defer { ra_string_free(text) }
        return String(cString: text)
    }

    /// Where the app keeps a file (`AppFile.find`), which every part of the app has from here (`Start.swift`).
    static let place: AppFile.Find = { name, folder in
        // The library knows each that `AppFile` names: another is a fault in this app.
        let path = ra_place(name, folder)!
        defer { ra_string_free(path) }
        return String(cString: path)
    }

    /// The folder of the user's app (`AppFile.home`).
    static var home: URL {
        // Every user of a Mac has one.
        let path = ra_home()!
        defer { ra_string_free(path) }
        return URL(fileURLWithPath: String(cString: path))
    }

    /// The language the user reads: `setting`, the configuration's, or with none, or one there are no
    /// words in, the first of the system's `preferred` ones there are. The library speaks it from now on.
    static func speaks(setting: String?, preferred: [String]) -> String {
        // An array of strings always encodes.
        let tags = String(decoding: try! JSONEncoder().encode(preferred), as: UTF8.self)
        guard let language = ra_language(setting, tags) else { return Words.english }
        defer { ra_string_free(language) }
        return String(cString: language)
    }

    /// How many events the library did not take as events. Any is a fault in this app.
    var eventsRefused: Int { lock.withLock { refused } }

    func send(event: ShellEvent, block: Data?) {
        let json = event.json
        // Held through the call, so that `stop` cannot free the session under it.
        lock.withLock {
            guard let session else { return }
            let read = json.withUnsafeBytes { json in
                (block ?? Data()).withUnsafeBytes { block in
                    ra_event(
                        session, json.bindMemory(to: UInt8.self).baseAddress, json.count,
                        block.bindMemory(to: UInt8.self).baseAddress, block.count)
                }
            }
            if !read { refused += 1 }
        }
    }

    /// 0 once the session is stopped.
    func now() -> Micros {
        lock.withLock { session.map { ra_now_us($0) } ?? 0 }
    }

    func executor(parts: Data, system: ExecutorSystem) -> (any LibraryExecutor)? {
        lock.withLock { RustExecutor(session: session, config: config, parts: parts, system: system) }
    }

    func stop() {
        let running = lock.withLock {
            let running = session
            session = nil
            return running
        }
        guard let running else { return }
        // Commands may still arrive until this returns, so the handler outlives it.
        ra_stop(running)
        handler.release()
    }
}
