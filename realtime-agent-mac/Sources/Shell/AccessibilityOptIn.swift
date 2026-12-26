import AppKit
import ApplicationServices

/// Chrome, Edge, Arc and Electron apps build the accessibility tree of their web content only
/// once an assistive app asks for it; until then a page's controls are not there at all. This
/// asks each app once, for the element table and for the look at what a click lands on alike, once
/// more while no page shows in it (`sawNoPage`), and sets it back at the end of the session.
///
/// Electron apps take `AXManualAccessibility`. Chrome does not know it: it goes by the older
/// `AXEnhancedUserInterface`, which it may refuse in words and yet follow two seconds later, or at
/// once when its role is read next. Native apps accept that one too and then behave as under a screen reader, so it is
/// written only to an app that carries Chromium.
public final class AccessibilityOptIn: @unchecked Sendable {
    /// What came of asking one app.
    public enum Outcome: Equatable, Sendable {
        /// The app took `AXManualAccessibility`; it read as off before, or could not be read.
        case switchedOn
        /// It was on already: something else asked for it.
        case alreadyOn
        /// Chrome or another browser made of Chromium was asked by `AXEnhancedUserInterface`.
        case switchedOnEnhanced
        /// The app knows neither: a native app, whose tree is always there.
        case notSupported
        /// The app did not answer; the system's error code. It is asked again later.
        case failed(Int32)

        /// What this wrote to the app; nil when it wrote nothing that the app took.
        var attribute: String? {
            switch self {
            case .switchedOn: return AccessibilityOptIn.manual
            case .switchedOnEnhanced: return AccessibilityOptIn.enhanced
            case .alreadyOn, .notSupported, .failed: return nil
            }
        }
    }

    /// Each request waits this long for an app that does not answer.
    static let timeout: Float = 0.15
    /// An app that did not answer or has no page yet, as one that is just starting, is asked again
    /// after this long: Chrome begins to count its two seconds anew with each request.
    static let again: TimeInterval = 3
    static let manual = "AXManualAccessibility"
    static let enhanced = "AXEnhancedUserInterface"

    private let lock = NSLock()
    private var outcomes: [pid_t: Outcome] = [:]
    private var askedAt: [pid_t: TimeInterval] = [:]
    private let now: () -> TimeInterval

    public init(now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }) {
        self.now = now
    }

    /// Asks the app `pid`, the first time only; later calls return the first answer. The app
    /// builds its tree in the background, so a read right after the first ask can still find it
    /// empty. Never call it with this process's own pid (`ElementSkip.ownApp`).
    @discardableResult
    public func switchOn(_ pid: pid_t) -> Outcome {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, AccessibilityOptIn.timeout)
        return switchOn(
            pid,
            read: { name in
                var value: CFTypeRef?
                let error = AXUIElementCopyAttributeValue(app, name as CFString, &value)
                return error == .success ? value : nil
            },
            write: { AXUIElementSetAttributeValue(app, $0 as CFString, kCFBooleanTrue) },
            isChromium: { AccessibilityOptIn.isChromium(NSRunningApplication(processIdentifier: pid)?.bundleURL) })
    }

    func switchOn(
        _ pid: pid_t, read: (String) -> CFTypeRef?, write: (String) -> AXError, isChromium: () -> Bool
    ) -> Outcome {
        lock.withLock {
            if let known = outcomes[pid] {
                guard case .failed = known, now() - (askedAt[pid] ?? 0) >= AccessibilityOptIn.again else { return known }
            }
            let outcome = AccessibilityOptIn.ask(read: read, write: write, isChromium: isChromium)
            (outcomes[pid], askedAt[pid]) = (outcome, now())
            return outcome
        }
    }

    /// A window of the app `pid` was read and no web page was in it. One that was asked while it was
    /// just starting may have let that pass, and would show none for the rest of the session: it is
    /// asked again.
    func sawNoPage(_ pid: pid_t) {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, AccessibilityOptIn.timeout)
        sawNoPage(
            pid,
            read: { name in
                var value: CFTypeRef?
                return AXUIElementCopyAttributeValue(app, name as CFString, &value) == .success ? value : nil
            },
            write: { AXUIElementSetAttributeValue(app, $0 as CFString, kCFBooleanTrue) })
    }

    func sawNoPage(_ pid: pid_t, read: (String) -> CFTypeRef?, write: (String) -> AXError) {
        lock.withLock {
            guard let attribute = outcomes[pid]?.attribute, now() - (askedAt[pid] ?? 0) >= AccessibilityOptIn.again
            else { return }
            askedAt[pid] = now()
            _ = write(attribute)
            if attribute == AccessibilityOptIn.enhanced { _ = read(kAXRoleAttribute) }
        }
    }

    private static func ask(
        read: (String) -> CFTypeRef?, write: (String) -> AXError, isChromium: () -> Bool
    ) -> Outcome {
        if read(manual) as? Bool == true { return .alreadyOn }
        switch write(manual) {
        case .success: return .switchedOn
        case .attributeUnsupported: break
        case let error: return .failed(error.rawValue)
        }
        guard isChromium() else { return .notSupported }
        if read(enhanced) as? Bool == true { return .alreadyOn }
        let answer = write(enhanced)
        guard answer != .cannotComplete else { return .failed(answer.rawValue) }
        // What makes it build the page's tree at once.
        _ = read(kAXRoleAttribute)
        return .switchedOnEnhanced
    }

    /// Whether an app is made of Chromium: one of its frameworks has Chromium's packed resources.
    static func isChromium(_ bundle: URL?) -> Bool {
        guard let frameworks = bundle?.appendingPathComponent("Contents/Frameworks") else { return false }
        let files = FileManager.default
        return (try? files.contentsOfDirectory(atPath: frameworks.path))?.contains {
            $0.hasSuffix(".framework")
                && files.fileExists(atPath: frameworks.appendingPathComponent("\($0)/Resources/resources.pak").path)
        } ?? false
    }

    /// Sets the attribute back off in every app this switched on, and forgets them all. Under
    /// VoiceOver it stays on: the screen reader needs the tree, and an app does not tell who
    /// else asked for it. Returns the pids set back.
    @discardableResult
    public func restore() -> [pid_t] {
        lock.withLock {
            defer { (outcomes, askedAt) = ([:], [:]) }
            guard !NSWorkspace.shared.isVoiceOverEnabled else { return [] }
            return outcomes.keys.sorted().filter { pid in
                guard let attribute = outcomes[pid]?.attribute else { return false }
                let app = AXUIElementCreateApplication(pid)
                AXUIElementSetMessagingTimeout(app, AccessibilityOptIn.timeout)
                return AXUIElementSetAttributeValue(app, attribute as CFString, kCFBooleanFalse) == .success
            }
        }
    }
}
