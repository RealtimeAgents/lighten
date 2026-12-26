import AppKit
import ShellProtocol

/// Which app's window a frame says is in front. The gate posts keys and text only while the
/// window in front is the one the model saw, so this must be what the keys would reach.
public struct FrontmostWatch: Sendable {
    private var beforeComposer: Frontmost?

    public init() {}

    /// What a frame reports: `system` is what the system says is in front now. While this app's
    /// own input box has the keyboard the answer is what was in front before the box opened, the
    /// window the keyboard goes back to when it closes. Otherwise a task typed into the box would
    /// start on a frame whose window the next frame no longer shows, and its first typed text
    /// would be refused as stale.
    public mutating func report(system: Frontmost?, composerHasKeyboard: Bool) -> Frontmost? {
        if composerHasKeyboard { return beforeComposer }
        beforeComposer = system
        return system
    }
}

/// One window on the screen, as the system lists it.
public struct OnScreenWindow: Equatable, Sendable {
    public var id: UInt32
    public var pid: Int64
    /// 0 for an app's ordinary windows; panels that float, menu-bar items and menus are above.
    public var layer: Int
    public var title: String?
    /// In global points.
    public var frame: CGRect

    public init(id: UInt32, pid: Int64, layer: Int, title: String?, frame: CGRect = .zero) {
        self.id = id
        self.pid = pid
        self.layer = layer
        self.title = title
        self.frame = frame
    }

    /// Whether it is an ordinary window or floats above those, as a palette and an alert do: such
    /// a window can have the keyboard. From the Dock's layer up are menus, the menu bar's items and
    /// what the system shows.
    var isBelowDock: Bool { layer >= 0 && layer < Int(CGWindowLevelForKey(.dockWindow)) }
}

extension Frontmost {
    /// The topmost window of the app `pid` among the windows on the screen, listed front to back:
    /// its first ordinary window, and for an app without one its first window of the lowest
    /// layer it has. Nil only when the app has no window on the screen. The gate posts keys and
    /// text only when it knows the window in front, so an app that has any window gets one named.
    /// A frame names this one where the app does not say which has the keyboard (`KeyboardWindow`).
    public static func frontWindow(of pid: Int64, among windows: [OnScreenWindow]) -> Window? {
        var front: OnScreenWindow?
        for window in windows where window.pid == pid && window.layer >= 0 {
            if front.map({ window.layer < $0.layer }) ?? true { front = window }
        }
        return front.map { Window(id: $0.id, title: $0.title) }
    }

    /// The app in front now and its topmost window among `windows`, those on the screen; nil when
    /// no app is in front.
    @MainActor
    public static func current(among windows: [OnScreenWindow] = onScreen()) -> Frontmost? {
        guard let app = NSWorkspace.shared.frontmostApplication else { return nil }
        let pid = Int64(app.processIdentifier)
        return Frontmost(
            app: app.localizedName ?? "", bundleId: app.bundleIdentifier, pid: pid,
            window: frontWindow(of: pid, among: windows))
    }

    /// The windows on the screen now, every app's, listed front to back. A window's title needs the
    /// Screen Recording permission.
    public static func onScreen() -> [OnScreenWindow] {
        let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[CFString: Any]]
        return (listed ?? []).compactMap { window -> OnScreenWindow? in
            guard let id = window[kCGWindowNumber] as? UInt32, let owner = window[kCGWindowOwnerPID] as? Int64,
                let layer = window[kCGWindowLayer] as? Int
            else { return nil }
            let frame = (window[kCGWindowBounds] as? NSDictionary).flatMap {
                CGRect(dictionaryRepresentation: $0 as CFDictionary)
            }
            return OnScreenWindow(
                id: id, pid: owner, layer: layer, title: window[kCGWindowName] as? String, frame: frame ?? .zero)
        }
    }
}
