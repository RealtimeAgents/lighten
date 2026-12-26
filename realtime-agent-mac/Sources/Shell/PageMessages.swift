// What goes between a page and the app (docs/code/bridge.md, "Messages"), and what the setup
// and Settings ask of the system that needs no window: what this Mac is and its permissions. What they
// ask of the app's files is the library's (`Pages`); the windows are in the app
// (Sources/App/SetupWindow.swift and SettingsPage.swift).

import AppKit
import Foundation
import ShellProtocol
import Voice

/// An answer `{id, error}`: its kind (`invalid`, `failed`, `unavailable`, `unknown`) and what to
/// tell the user.
public struct SetupError: Worded, Equatable, CustomStringConvertible {
    public let code: String
    public let message: Wording

    public init(code: String, message: Wording) {
        self.code = code
        self.message = message
    }

    public var wording: Wording { message }
    /// In English.
    public var description: String { message.english }

    static func invalid(_ message: Wording) -> SetupError { SetupError(code: "invalid", message: message) }
}

/// One request from the page: `{"id": 7, "method": "config.get", "params": {}}`. Its params are values
/// of JSON, which nobody changes.
public struct SetupRequest: @unchecked Sendable {
    public let id: Int
    public let method: String
    public let params: [String: Any]
    /// The whole of it, as it came.
    public let data: Data

    /// Nil when the text is not a request: then there is no id to answer under.
    public init?(text: String) {
        data = Data(text.utf8)
        guard let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
            let id = object["id"] as? Int, let method = object["method"] as? String
        else { return nil }
        self.id = id
        self.method = method
        params = object["params"] as? [String: Any] ?? [:]
    }
}

/// What the app sends the page, as JSON text.
public enum SetupMessage {
    public static func answer(_ id: Int, _ result: Any) -> String { text(["id": id, "result": result]) }

    public static func failure(_ id: Int, _ error: Error) -> String {
        // What the system or a file refused is said as it said it.
        let error = error as? SetupError ?? SetupError(code: "failed", message: Wording(error))
        return text(["id": id, "error": ["code": error.code, "message": error.message.shown]])
    }

    public static func event(_ name: String, _ data: Any) -> String { text(["event": name, "data": data]) }

    private static func text(_ object: [String: Any]) -> String {
        // Every value is made here or by the methods from JSON types.
        let data = try! JSONSerialization.data(withJSONObject: object, options: [.withoutEscapingSlashes, .sortedKeys])
        return String(decoding: data, as: UTF8.self)
    }
}

/// What the pages ask about this Mac, its permissions and its microphones.
public enum SystemMethods {
    /// What `method` answers with `params`; nil when it is not one of these methods. Throws
    /// `SetupError`.
    public static func answer(_ method: String, _ params: [String: Any]) throws -> Any? {
        switch method {
        case "app.info":
            return [
                "platform": "macos",
                "version": Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
                    ?? "unbundled",
                "preferred_languages": Locale.preferredLanguages,
                "system_version": systemVersion,
                "settings_words": SettingsWords.now,
            ]
        case "permissions.get":
            return Dictionary(uniqueKeysWithValues: Permission.allCases.map { ($0.rawValue, $0.stateNow.rawValue) })
        case "permissions.request":
            try permission(params).request()
            return [String: Any]()
        case "permissions.openSettings":
            try permission(params).openSettings()
            return [String: Any]()
        case "voice.microphones":
            return ["microphones": Microphones.all().map { ["id": $0.id, "name": $0.name, "in_use": $0.inUse] as [String: Any] }]
        case "voice.useMicrophone":
            try Microphones.choose(params["id"] as? String ?? "")
            return [String: Any]()
        case "voice.soundSettings":
            NSWorkspace.shared.open(soundSettings)
            return [String: Any]()
        default:
            return nil
        }
    }

    /// Sound's input side in System Settings.
    private static let soundSettings = URL(string: "x-apple.systempreferences:com.apple.Sound-Settings.extension?input")!

    private static func permission(_ params: [String: Any]) throws -> Permission {
        guard let permission = (params["name"] as? String).flatMap(Permission.init(rawValue:)) else {
            throw SetupError.invalid("There is no permission called \(params["name"] ?? "nothing").")
        }
        return permission
    }

    /// "27.3.0".
    private static var systemVersion: String {
        let version = ProcessInfo.processInfo.operatingSystemVersion
        return "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)"
    }
}
