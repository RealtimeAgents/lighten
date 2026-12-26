import AppKit
import Carbon.HIToolbox
import ShellProtocol

/// What tells whether the screen is to be hidden now, and why: the shell asks it with every frame
/// (`ScreenPrivacy`). The app's is `system`; a test that is not about privacy gives `off`, so
/// that what the machine is doing (a locked screen holds Secure Event Input) does not change it.
public struct PrivacyProbe: Sendable {
    /// Why the screen is to be hidden now, with this app and window in front, in words for the
    /// user; nil when it is not.
    public var reason: @Sendable (Frontmost?) -> Wording?
    /// The password managers that run now, by their bundle identifiers: their windows are left out
    /// of the picture while they show beside the one in front.
    public var managers: @Sendable () -> [String]

    public init(
        reason: @escaping @Sendable (Frontmost?) -> Wording?, managers: @escaping @Sendable () -> [String] = { [] }
    ) {
        self.reason = reason
        self.managers = managers
    }

    /// The system's Secure Event Input, and the password managers by name
    /// (`ScreenPrivacy.reason`).
    public static let system = system(PasswordManagers.standard)

    /// The same, with the password managers the configuration `config` (its bytes) adds.
    public static func system(config: Data) -> PrivacyProbe { system(PasswordManagers(config: config)) }

    private static func system(_ managers: PasswordManagers) -> PrivacyProbe {
        PrivacyProbe(
            reason: {
                ScreenPrivacy.reason(secureInput: IsSecureEventInputEnabled(), frontmost: $0, managers: managers)
            },
            managers: {
                let running = NSWorkspace.shared.runningApplications
                return managers.among(running.map { ($0.localizedName ?? "", $0.bundleIdentifier) })
            })
    }

    /// Never hides.
    public static let off = PrivacyProbe(reason: { _ in nil })
}

/// When the screen goes to no model: while the system's Secure Event Input is on, as it is while
/// a password field has the keyboard (or an app's secure keyboard entry is on), and while a
/// password manager is in front. The frames' pictures are then sent all black, without the
/// window's title or its controls, and the core is told before the first such frame and before
/// the first frame that shows the screen again (`StatusCode.screenHidden`, `.screenShown`).
///
/// The masks of password fields alone (`ElementTable.secureFields`) miss a field the
/// accessibility data does not show, and a password manager shows its passwords in plain text.
/// The look here comes after the capture, so a frame captured before the screen was found safe
/// again stays hidden.
public struct ScreenPrivacy: Sendable {
    /// What the core is to be told with a frame.
    public enum Change: Equatable, Sendable {
        /// From this frame on the screen is hidden, for this reason, in words for the user.
        case hidden(Wording)
        /// From this frame on it is shown again.
        case shown
    }

    /// The reason the core was last told, while it holds.
    private var told: Wording?
    /// When the screen was first found safe after it was hidden, on the session's clock.
    private var safeSinceUs: UInt64?

    public init() {}

    /// Whether the screen is hidden now: the core was told so and not yet told otherwise.
    public var isHidden: Bool { told != nil }

    /// Takes one look, for the frame captured at `capturedUs`, at `nowUs`: whether its picture is
    /// hidden, and what to tell the core before it. `reason` is why the screen is to be hidden
    /// now, nil when it is not (`PrivacyProbe`).
    public mutating func look(reason: Wording?, capturedUs: UInt64, nowUs: UInt64) -> (hidden: Bool, change: Change?) {
        if let why = reason {
            safeSinceUs = nil
            defer { told = why }
            return (true, told == why ? nil : .hidden(why))
        }
        guard told != nil else { return (false, nil) }
        let since = safeSinceUs ?? nowUs
        safeSinceUs = since
        // Captured before the screen was found safe: it may show what was hidden.
        if capturedUs < since { return (true, nil) }
        told = nil
        safeSinceUs = nil
        return (false, .shown)
    }

    /// Why the screen is to be hidden now, in words for the user; nil when it is not.
    public static func reason(
        secureInput: Bool, frontmost: Frontmost?, managers: PasswordManagers = .standard
    ) -> Wording? {
        if secureInput { return .words("why.secure_input") }
        if let front = frontmost, managers.has(front) { return .words("why.password_manager", ["app": front.app]) }
        return nil
    }
}

/// The apps that are password managers. The app's own are in `password-managers.json` beside this
/// file; the configuration's `safety.password_managers`, words as `words` there, adds to them.
public struct PasswordManagers: Equatable, Sendable {
    private struct File: Decodable {
        /// Whole names, for an app whose name is a common word: Apple's is just "Passwords".
        var names: [String]
        /// Words in an app's name or bundle identifier.
        var words: [String]
    }

    private var names: [String]
    private var words: [String]

    public static let standard: PasswordManagers = {
        // The file is part of the program.
        let file = try! JSONDecoder().decode(File.self, from: Data(PackageResources.password_managers_json))
        return PasswordManagers(names: file.names, words: file.words)
    }()

    private init(names: [String], words: [String]) {
        (self.names, self.words) = (names, words)
    }

    /// The app's own and those of the configuration's bytes.
    public init(config: Data) {
        self = .standard
        let root = (try? JSONSerialization.jsonObject(with: config)) as? [String: Any]
        let added = (root?["safety"] as? [String: Any])?["password_managers"] as? [String] ?? []
        // An empty word is in every name.
        words += added.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }.filter { !$0.isEmpty }
    }

    /// Whether the app in front is one, compared without case.
    public func has(_ front: Frontmost) -> Bool { has(front.app, front.bundleId) }

    private func has(_ app: String, _ bundleId: String?) -> Bool {
        let (name, id) = (app.lowercased(), bundleId?.lowercased() ?? "")
        return names.contains(name) || words.contains { name.contains($0) || id.contains($0) }
    }

    /// The bundle identifiers of those of `apps` that are one.
    public func among(_ apps: [(name: String, bundleId: String?)]) -> [String] {
        apps.filter { has($0.name, $0.bundleId) }.compactMap { $0.bundleId }
    }
}
