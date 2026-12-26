import AppKit
import os

/// Whether this app may see the screen.
///
/// `CGPreflightScreenCaptureAccess` gives for the app's whole life the answer it gave first. When
/// the user turns the app on in System Settings, the window server follows at once: the titles of
/// other apps' windows appear, and ScreenCaptureKit works without starting the app again. So the
/// titles tell it.
public enum ScreenAccess {
    /// What the titles have told this process.
    enum Titles: Sendable {
        case nothing
        /// Seen once: it stays, as the system's own answer does, though no other app has a window
        /// with a title a moment later.
        case seen
        /// The capture service refused this app although they were seen. They are not believed again
        /// before the app has opened again; that it is turned on, `FreshLook` finds until then.
        case refuted
    }
    private static let titles = OSAllocatedUnfairLock(initialState: Titles.nothing)

    /// From any thread.
    public static var granted: Bool {
        if CGPreflightScreenCaptureAccess() { return true }
        return titles.withLock { titles in
            grants(&titles) {
                let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
                return showsTitles(listed, besides: getpid()) {
                    NSRunningApplication(processIdentifier: $0)?.activationPolicy == .regular
                }
            }
        }
    }

    /// The capture service refused this app.
    static func refused() { titles.withLock { $0 = .refuted } }

    /// What `titles` say of the permission; where they have told nothing yet, as `shown` has it now.
    static func grants(_ titles: inout Titles, shown: () -> Bool) -> Bool {
        if titles == .nothing, shown() { titles = .seen }
        return titles == .seen
    }

    /// Whether `windows`, as the system lists them, show the title of another app's window. Without
    /// the permission the system leaves those out and gives only its own: the menu bar's, the
    /// desktop's, and that of the dot which says that the microphone is in use. The dot lies on the
    /// layer of ordinary windows, but no app has it (`isApp`).
    static func showsTitles(_ windows: [[String: Any]], besides own: pid_t, isApp: (pid_t) -> Bool) -> Bool {
        windows.contains { window in
            guard let owner = window[kCGWindowOwnerPID as String] as? pid_t, owner != own,
                (window[kCGWindowLayer as String] as? Int) == 0,
                (window[kCGWindowName as String] as? String)?.isEmpty == false
            else { return false }
            return isApp(owner)
        }
    }
}
