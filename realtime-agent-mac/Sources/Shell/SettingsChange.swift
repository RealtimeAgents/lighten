import Foundation

/// A change of the settings that the session that runs does not have: the app starts a session
/// with it by itself, once the user has stopped changing things and nothing would be lost, or at
/// once when they say so (`session.restart`).
public struct SettingsChange: Equatable, Sendable {
    /// What a new session would end.
    public enum Busy: String, Sendable {
        case task, live
    }

    /// How long after the last change the session starts again: one start for changes made
    /// together.
    public static let settleS: TimeInterval = 1

    private var madeAtS: TimeInterval?

    public init() {}

    /// A setting changed at `atS`, on a clock that only goes forward.
    public mutating func made(atS: TimeInterval) { madeAtS = atS }

    /// A session starts, with every change so far.
    public mutating func applied() { madeAtS = nil }

    /// What the change waits for, for the page to say; nil when there is no change, or it waits
    /// for nothing.
    public func waits(for busy: Busy?) -> Busy? { madeAtS == nil ? nil : busy }

    /// Whether the session is to start again now.
    public func isDue(atS: TimeInterval, busy: Busy?) -> Bool {
        guard let madeAtS, busy == nil else { return false }
        return atS - madeAtS >= SettingsChange.settleS
    }
}
