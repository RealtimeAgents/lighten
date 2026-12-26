// Noticing the user's own mouse and keyboard input, through an event tap that only listens.

import Carbon.HIToolbox
import CoreGraphics
import Foundation
import ShellProtocol

/// One input of the user's. It says what kind and when, never which key or what text.
public struct UserInput: Equatable, Sendable {
    public enum Kind: String, Sendable {
        case pointerMove = "pointer_move"
        case buttonDown = "button_down"
        case buttonUp = "button_up"
        case drag
        case scroll
        case keyDown = "key_down"
        case keyUp = "key_up"
        /// A modifier key went down or up.
        case modifiers
    }

    public var kind: Kind
    /// When the monitor saw it, on the session's clock.
    public var atUs: UInt64
    /// This key press is the second press of Escape within a second: the user wants everything
    /// stopped.
    public var escapeTwice: Bool
    /// A key, a modifier or a button came up. Letting go is no new act of the user's: what it
    /// lets go of was reported when it went down.
    public var release: Bool

    public init(kind: Kind, atUs: UInt64, escapeTwice: Bool, release: Bool) {
        self.kind = kind
        self.atUs = atUs
        self.escapeTwice = escapeTwice
        self.release = release
    }
}

/// What a monitor makes of the events its tap sees: which are the user's, of what kind, and
/// whether one is the second Escape of a pair.
public struct UserInputFilter: Sendable {
    private let ownTag: Int64
    private var lastEscapeUs: UInt64?
    /// The modifier keys down after the last change of them that was seen.
    private var modifiers: UInt64 = 0

    /// `ownTag` marks the events this process posts itself (`EventTag.thisRun`).
    public init(ownTag: Int64) {
        self.ownTag = ownTag
    }

    /// The input an event is, or nil for one of our own and for what is not input. `tag` is the
    /// event's source user data; `keyCode` and `autorepeat` are read for a key down only, and
    /// `flags`, the modifier keys down after the event, for a change of them only. With
    /// `escapeTaken`, Escape is the app's own key for now (it cancels the talk key's listening):
    /// a press of it is no input, and neither begins nor ends a pair of Escapes.
    public mutating func observe(
        type: CGEventType, tag: Int64, keyCode: CGKeyCode, autorepeat: Bool, atUs: UInt64, flags: CGEventFlags = [],
        escapeTaken: Bool = false
    ) -> UserInput? {
        guard tag != ownTag else { return nil }
        if escapeTaken, type == .keyDown, keyCode == UserInputFilter.escape {
            lastEscapeUs = nil
            return nil
        }
        let kind: UserInput.Kind
        switch type {
        case .mouseMoved: kind = .pointerMove
        case .leftMouseDown, .rightMouseDown, .otherMouseDown: kind = .buttonDown
        case .leftMouseUp, .rightMouseUp, .otherMouseUp: kind = .buttonUp
        case .leftMouseDragged, .rightMouseDragged, .otherMouseDragged: kind = .drag
        case .scrollWheel: kind = .scroll
        case .keyDown: kind = .keyDown
        case .keyUp: kind = .keyUp
        case .flagsChanged: kind = .modifiers
        default: return nil
        }
        var twice = false
        // A held key repeats by itself: only a new press counts.
        if type == .keyDown, keyCode == UserInputFilter.escape, !autorepeat {
            if let last = lastEscapeUs, atUs - last <= UserInputFilter.pairUs {
                twice = true
                lastEscapeUs = nil
            } else {
                lastEscapeUs = atUs
            }
        }
        var release = kind == .keyUp || kind == .buttonUp
        if type == .flagsChanged {
            let now = flags.rawValue & UserInputFilter.modifierKeys
            // No key that was up is down now: one came up.
            release = now & ~modifiers == 0
            modifiers = now
        }
        return UserInput(kind: kind, atUs: atUs, escapeTwice: twice, release: release)
    }

    private static let modifierKeys =
        (CGEventFlags.maskShift.rawValue | CGEventFlags.maskControl.rawValue | CGEventFlags.maskAlternate.rawValue
            | CGEventFlags.maskCommand.rawValue | CGEventFlags.maskSecondaryFn.rawValue
            | CGEventFlags.maskAlphaShift.rawValue)

    private static let escape: CGKeyCode = 53
    private static let pairUs: UInt64 = 1_000_000
}

/// Why the monitor is not watching.
public struct MonitorError: Worded, Equatable, CustomStringConvertible {
    public let wording: Wording
    public var description: String { wording.english }

    init(_ wording: Wording) { self.wording = wording }
}

/// Whether a monitor's tap sees the user's input, as far as the system says, and what to report
/// when that changes. The system gives a tap no word when it stops seeing: the monitor looks.
public struct MonitorHealth: Sendable {
    public enum Report: Equatable, Sendable {
        /// The user's input goes unseen from now on, or went unseen for a while; the text says why.
        case failed(Wording)
        /// All of it is seen again.
        case recovered
    }

    /// Why the monitor is blind, as last reported; nil while it sees.
    private var blind: Wording?

    public init() {}

    /// Why a tap that was just made will not do, or nil when it will. `asked` are the kinds of
    /// event it was made for and `given` those the system lists for it: without the Accessibility
    /// permission the system makes a tap and leaves the keyboard out of it.
    public static func fault(asked: CGEventMask, given: CGEventMask, enabled: Bool) -> Wording? {
        guard enabled else { return .words("input.tap_off") }
        let keyboard = [CGEventType.keyDown, .keyUp, .flagsChanged].reduce(CGEventMask(0)) {
            $0 | (CGEventMask(1) << $1.rawValue)
        }
        guard asked & keyboard & ~given == 0 else {
            return .words("input.no_keyboard")
        }
        return nil
    }

    /// Takes one look at the running tap and returns what to report, in order.
    ///
    /// - Parameters:
    ///   - enabled: whether the tap is switched on now.
    ///   - secureInput: whether Secure Event Input is on, as it is while a password field has the
    ///     keyboard: no tap gets a key then.
    ///   - wasSwitchedOff: the system had switched the tap off since the last look. What the user
    ///     did meanwhile went unseen, whatever `enabled` says now.
    public mutating func look(enabled: Bool, secureInput: Bool, wasSwitchedOff: Bool) -> [Report] {
        let now: Wording? = !enabled ? .words("input.tap_stays_off") : secureInput ? .words("input.secure") : nil
        if wasSwitchedOff, blind == nil, now == nil {
            return [
                .failed(.words("input.tap_was_off")),
                .recovered,
            ]
        }
        guard now != blind else { return [] }
        blind = now
        return [now.map(Report.failed) ?? .recovered]
    }
}

/// Watches every mouse and keyboard event of the session without changing any, and reports the
/// ones this process did not post itself.
///
/// It runs an event tap on a thread of its own. The closures are called on that thread, at once:
/// what they do delays nothing but the next report, and they must not block.
public final class UserInputMonitor: @unchecked Sendable {
    private let now: () -> UInt64
    private let onInput: (UserInput) -> Void
    private let onFailure: (Wording) -> Void
    private let onRecovery: () -> Void
    // Touched by the tap's thread only, once it runs.
    private var filter = UserInputFilter(ownTag: EventTag.thisRun)
    private var health = MonitorHealth()
    private var tap: CFMachPort?
    private var runLoop: CFRunLoop?
    private let lock = NSLock()
    private var escapeIsTaken = false

    /// Escape is the app's own key for now: while the talk key listens, it cancels listening. A
    /// press of it is then no input of the user's and no part of a pair of Escapes. Set from any
    /// thread.
    public var escapeTaken: Bool {
        get { lock.withLock { escapeIsTaken } }
        set { lock.withLock { escapeIsTaken = newValue } }
    }

    /// `now` is the session's clock in microseconds. `onInput` gets each input of the user's.
    /// `onFailure` is told, with the reason, each time the user's input goes unseen or went unseen
    /// for a while: the system switched the tap off, or a password field has the keyboard and
    /// the system hides the keys. `onRecovery` is told when all input is seen again.
    public init(
        now: @escaping () -> UInt64, onInput: @escaping (UserInput) -> Void, onFailure: @escaping (Wording) -> Void,
        onRecovery: @escaping () -> Void
    ) {
        self.now = now
        self.onInput = onInput
        self.onFailure = onFailure
        self.onRecovery = onRecovery
    }

    /// Starts watching; returns once the tap is on. Throws when the system gives no tap, or one
    /// that does not get the keyboard, which is what it does without the Accessibility permission.
    public func start() throws {
        let mask = UserInputMonitor.watched.reduce(CGEventMask(0)) { $0 | (CGEventMask(1) << $1.rawValue) }
        // The system does not say which of its taps the new one is: it is the one not there before.
        let before = Set(UserInputMonitor.taps().map(\.eventTapID))
        guard
            let tap = CGEvent.tapCreate(
                tap: .cgSessionEventTap, place: .headInsertEventTap, options: .listenOnly, eventsOfInterest: mask,
                callback: { _, type, event, monitor in
                    Unmanaged<UserInputMonitor>.fromOpaque(monitor!).takeUnretainedValue().saw(type, event)
                    return Unmanaged.passUnretained(event)
                }, userInfo: Unmanaged.passUnretained(self).toOpaque())
        else { throw MonitorError(.words("input.no_tap")) }
        guard let source = CFMachPortCreateRunLoopSource(nil, tap, 0) else {
            CFMachPortInvalidate(tap)
            throw MonitorError("the event tap could not be added to a run loop")
        }
        self.tap = tap
        let ready = DispatchSemaphore(value: 0)
        // The thread holds the monitor, so the pointer the tap was given stays good until `stop`.
        let thread = Thread { [self] in
            runLoop = CFRunLoopGetCurrent()
            CFRunLoopAddSource(runLoop, source, .commonModes)
            CGEvent.tapEnable(tap: tap, enable: true)
            // Nothing tells a tap that Secure Event Input came on or that it was switched off
            // while no event came: it looks, this often.
            let timer = CFRunLoopTimerCreateWithHandler(
                nil, CFAbsoluteTimeGetCurrent() + UserInputMonitor.lookSeconds, UserInputMonitor.lookSeconds, 0, 0
            ) { [self] _ in look() }
            CFRunLoopAddTimer(runLoop, timer, .commonModes)
            ready.signal()
            CFRunLoopRun()
            CFRunLoopTimerInvalidate(timer)
            CFMachPortInvalidate(tap)
        }
        thread.name = "user input monitor"
        thread.qualityOfService = .userInteractive
        thread.start()
        ready.wait()
        guard let listed = UserInputMonitor.taps().first(where: { !before.contains($0.eventTapID) }) else {
            stop()
            throw MonitorError(.words("input.tap_unlisted"))
        }
        let fault = MonitorHealth.fault(
            asked: mask, given: listed.eventsOfInterest, enabled: CGEvent.tapIsEnabled(tap: tap))
        if let fault {
            stop()
            throw MonitorError(fault)
        }
    }

    /// Stops watching. Call it once, after `start` returned.
    public func stop() {
        CFRunLoopStop(runLoop)
    }

    private static let watched: [CGEventType] = [
        .mouseMoved, .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp,
        .leftMouseDragged, .rightMouseDragged, .otherMouseDragged, .scrollWheel, .keyDown, .keyUp, .flagsChanged,
    ]

    private static let lookSeconds = 0.1

    /// This process's event taps, as the system lists them.
    private static func taps() -> [CGEventTapInformation] {
        var count: UInt32 = 0
        CGGetEventTapList(0, nil, &count)
        var taps = [CGEventTapInformation](repeating: CGEventTapInformation(), count: Int(count))
        CGGetEventTapList(count, &taps, &count)
        return taps.prefix(Int(count)).filter { $0.tappingProcess == getpid() }
    }

    /// The tap's callback, on the tap's thread.
    private func saw(_ type: CGEventType, _ event: CGEvent) {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput { return look() }
        let input = filter.observe(
            type: type, tag: event.getIntegerValueField(.eventSourceUserData),
            keyCode: CGKeyCode(truncatingIfNeeded: event.getIntegerValueField(.keyboardEventKeycode)),
            autorepeat: event.getIntegerValueField(.keyboardEventAutorepeat) != 0, atUs: now(), flags: event.flags,
            escapeTaken: escapeTaken)
        if let input { onInput(input) }
    }

    /// Looks whether the tap still sees, switches it back on if the system switched it off, and
    /// reports what changed. On the tap's thread.
    private func look() {
        guard let tap else { return }
        let wasOff = !CGEvent.tapIsEnabled(tap: tap)
        if wasOff { CGEvent.tapEnable(tap: tap, enable: true) }
        let reports = health.look(
            enabled: CGEvent.tapIsEnabled(tap: tap), secureInput: IsSecureEventInputEnabled(), wasSwitchedOff: wasOff)
        for report in reports {
            switch report {
            case .failed(let why): onFailure(why)
            case .recovered: onRecovery()
            }
        }
    }
}
