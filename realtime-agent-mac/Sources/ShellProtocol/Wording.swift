import Foundation

/// Words for the user, as the library's `ra_words::Wording`. The user reads them as `shown`. For
/// everybody else, the core and its records, a log, a script, they are their English text, by which
/// they are compared too.
///
/// The words themselves are in the library's files, one a language
/// (realtime-agent-core/crates/words/locales); here they are named by their key:
/// `.words("live.needs_key", ["model": model])`. A text from elsewhere, an error of the system's or a
/// file's path, is the same in every language.
public struct Wording: Sendable, ExpressibleByStringInterpolation, CustomStringConvertible {
    private enum Of: Sendable {
        case text(String)
        case made(key: String, values: [String: Wording])
    }

    private let of: Of

    public init(stringLiteral text: String) { of = .text(text) }

    public init(_ text: String) { of = .text(text) }

    /// Why something failed: an error's own words, or what the system says of it.
    public init(_ error: Error) { self = (error as? any Worded)?.wording ?? Wording("\(error)") }

    private init(key: String, values: [String: Wording]) { of = .made(key: key, values: values) }

    /// The words called `key`, with `values` put in by their names.
    public static func words(_ key: String, _ values: [String: any InWords] = [:]) -> Wording {
        Wording(key: key, values: values.mapValues { $0.inWords })
    }

    public var english: String { read(in: Words.english) }

    /// As the user reads it now.
    public var shown: String { read(in: Words.language) }

    public var description: String { english }

    /// This and then `next`, each a sentence of its own.
    public func then(_ next: Wording) -> Wording { .words("text.then", ["first": self, "next": next]) }

    /// As the library takes it: a text, or the key with its values.
    public var json: Any {
        switch of {
        case .text(let text): return text
        case .made(let key, let values): return ["key": key, "values": values.mapValues(\.json)] as [String: Any]
        }
    }

    private func read(in language: String) -> String {
        switch of {
        case .text(let text): return text
        case .made(let key, let values):
            // Texts in texts: they always encode.
            let values = try! JSONSerialization.data(withJSONObject: values.mapValues(\.json))
            return Words.say(key, String(decoding: values, as: UTF8.self), language)
        }
    }
}

extension Wording: Equatable {
    public static func == (one: Wording, other: Wording) -> Bool { one.english == other.english }
}

extension Wording: Codable {
    private enum Key: String, CodingKey { case key, values }

    public init(from decoder: Decoder) throws {
        if var object = try? Fields(decoder) {
            self.init(key: try object.get("key"), values: try object.get("values"))
            try object.end()
        } else {
            self.init(try decoder.singleValueContainer().decode(String.self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        switch of {
        case .text(let text):
            var one = encoder.singleValueContainer()
            try one.encode(text)
        case .made(let key, let values):
            var object = encoder.container(keyedBy: Key.self)
            try object.encode(key, forKey: .key)
            try object.encode(values, forKey: .values)
        }
    }
}

/// What can be put into words.
public protocol InWords { var inWords: Wording { get } }

extension Wording: InWords { public var inWords: Wording { self } }
extension String: InWords { public var inWords: Wording { Wording(self) } }
extension Int: InWords { public var inWords: Wording { Wording(String(self)) } }

/// An error that has words for the user.
public protocol Worded: Error { var wording: Wording { get } }

/// Where the words come from, and the language the user reads: English until the app says otherwise,
/// so a command that says nothing keeps to it.
public enum Words {
    /// The words called by a key, with the values of a JSON object put in, in a language (the library's
    /// `ra_words`).
    public typealias Say = @Sendable (_ key: String, _ values: String, _ language: String) -> String

    public static let english = "en"

    /// The app gives the library's as it starts. Without it a key stands for itself.
    public static var say: Say {
        get { kept.lock.withLock { kept.say } }
        set { kept.lock.withLock { kept.say = newValue } }
    }

    /// One the library has words in.
    public static var language: String { kept.lock.withLock { kept.language } }

    /// What a page is told of it (`system.info` and `language.changed`, docs/code/bridge.md): the language, and
    /// the user's own setting, null for the system's.
    public static var info: [String: Any] {
        let (language, setting) = kept.lock.withLock { (kept.language, kept.setting) }
        return ["language": language, "setting": setting ?? NSNull()]
    }

    /// The user reads `language` from now on, by their `setting` or, with nil, as the system. Where that
    /// is new, whoever shows words hears of it (`onChange`).
    @MainActor
    public static func speak(_ language: String, setting: String?) {
        let isNew = kept.lock.withLock {
            defer { (kept.language, kept.setting) = (language, setting) }
            return (kept.language, kept.setting) != (language, setting)
        }
        if isNew { NotificationCenter.default.post(name: changed, object: nil) }
    }

    /// Calls `body` each time the user reads another language, until what is given back is taken from
    /// the notification centre.
    @MainActor
    public static func onChange(_ body: @escaping @MainActor @Sendable () -> Void) -> NSObjectProtocol {
        NotificationCenter.default.addObserver(forName: changed, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { body() }
        }
    }

    private static let changed = Notification.Name("ra.language.changed")
    private static let kept = Kept()

    private final class Kept: @unchecked Sendable {
        let lock = NSLock()
        var say: Say = { key, _, _ in key }
        var language = Words.english
        var setting: String?
    }
}
