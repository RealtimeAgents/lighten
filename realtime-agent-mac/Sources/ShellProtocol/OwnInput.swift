import CoreGraphics
import Foundation

/// The mark on every event this process posts, so that it can tell them from the user's. It is drawn anew each
/// time the process starts: nothing else can know it.
public enum EventTag {
    public static let thisRun = Int64.random(in: 1...Int64.max)

    public static func isOn(_ event: CGEvent?) -> Bool {
        event?.getIntegerValueField(.eventSourceUserData) == thisRun
    }
}

/// The modifier keys that this process holds down with the events it posts. The system counts them among those
/// of the keyboard itself (seen on macOS 14.8), and a hot key does not say who pressed it.
public final class OwnModifiers: @unchecked Sendable {
    public static let shared = OwnModifiers()

    /// What a posted event let go of the system may still have down for a moment.
    private static let letGoS: TimeInterval = 0.5
    private let lock = NSLock()
    private var down: CGEventFlags = []
    private var before: (flags: CGEventFlags, until: TimeInterval) = ([], 0)

    init() {}

    /// The last key event that was posted left these down.
    public func are(_ flags: CGEventFlags, at now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        lock.withLock {
            let gone = down.subtracting(flags)
            if !gone.isEmpty { before = (gone.union(now < before.until ? before.flags : []), now + OwnModifiers.letGoS) }
            down = flags
        }
    }

    public func held(at now: TimeInterval = ProcessInfo.processInfo.systemUptime) -> CGEventFlags {
        lock.withLock { now < before.until ? down.union(before.flags) : down }
    }
}
