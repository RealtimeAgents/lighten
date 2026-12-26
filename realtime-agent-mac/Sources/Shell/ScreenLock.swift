import CoreGraphics
import Foundation

/// Whether the Mac's screen is locked. The system gives no picture of it then, and does not say so:
/// the frames just stop.
@MainActor
final class ScreenLock {
    private var observers: [NSObjectProtocol] = []

    nonisolated static var isOn: Bool {
        let session = CGSessionCopyCurrentDictionary() as? [String: Any]
        return session?["CGSSessionScreenIsLocked"] as? Bool == true
    }

    /// `changed` hears of it each time the screen is locked or unlocked, and at once when it is locked
    /// now.
    init(changed: @escaping @MainActor (Bool) -> Void) {
        let told = [("com.apple.screenIsLocked", true), ("com.apple.screenIsUnlocked", false)]
        observers = told.map { name, locked in
            DistributedNotificationCenter.default().addObserver(
                forName: Notification.Name(name), object: nil, queue: .main
            ) { _ in MainActor.assumeIsolated { changed(locked) } }
        }
        if ScreenLock.isOn { changed(true) }
    }

    func stop() {
        for observer in observers { DistributedNotificationCenter.default().removeObserver(observer) }
        observers = []
    }
}
