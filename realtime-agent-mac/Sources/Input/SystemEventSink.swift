// Steps as CGEvents from one private source, each carrying this run's tag.

import AppKit
import CoreGraphics
import ShellProtocol

/// Why an event could not be posted.
public struct PostError: Worded, Equatable, CustomStringConvertible {
    public let wording: Wording
    public var description: String { wording.english }

    init(_ wording: Wording) { self.wording = wording }
}

/// Posts steps to the system as real mouse and keyboard events. They act on whatever is under
/// the pointer and has the keyboard, so they need the Accessibility permission.
public final class SystemEventSink: EventSink {
    private let source: CGEventSource

    /// Throws `PostError` when the system gives no event source, or when another process holds
    /// the right to post input on this Mac (`ActingLock`); otherwise this process takes that right
    /// and keeps it until it ends.
    public convenience init() throws {
        try self.init(takesLock: true)
    }

    /// `takesLock` is false for the helper that lets go of what the app held once the app is gone
    /// (`LetGoHelper`): it posts releases only, and does not wait for a right that a new copy of
    /// the app may have by then.
    init(takesLock: Bool) throws {
        if takesLock { _ = try ActingLock.forThisProcess() }
        guard let source = CGEventSource(stateID: .privateState) else {
            throw PostError(.words("input.no_source"))
        }
        // By default the system drops the user's own mouse and keyboard events for a quarter of a
        // second after a posted one. The user must get through at once: that is how they take over.
        source.localEventsSuppressionInterval = 0
        self.source = source
    }

    /// Whether the system lets this process post events at all.
    public static var canPost: Bool { CGPreflightPostEventAccess() }

    public var pointer: CGPoint {
        guard let event = CGEvent(source: nil) else {
            preconditionFailure("the system gave no event to read the pointer from")
        }
        return event.location
    }

    public func post(_ step: Step) throws {
        switch step {
        case .keyUp, .buttonUp, .systemKey:
            // Without the permission the system drops a posted event and says nothing. A release
            // that was dropped must not pass for posted: the executor would forget a key or button
            // that is still down. Nor must a key of the computer's own, which shows nothing on the
            // screen. No other step asks: where the answer is no, asking took 4 ms (macOS 14.6),
            // too long before every step of the pointer.
            guard SystemEventSink.canPost else {
                throw PostError(.words("input.not_let"))
            }
        default: break
        }
        switch step {
        case .move(let to, let flags):
            try mouse(.mouseMoved, .left, at: to, flags: flags, movedFrom: pointer)
        case .drag(let to, let button, let flags):
            try mouse(types(button).dragged, button, at: to, flags: flags, movedFrom: pointer)
        case .buttonDown(let button, let at, let click, let flags):
            try mouse(types(button).down, button, at: at, flags: flags, click: click)
        case .buttonUp(let button, let at, let click, let flags):
            try mouse(types(button).up, button, at: at, flags: flags, click: click)
        case .scroll(let at, let dx, let dy, let flags):
            // The wheel's own numbers are positive up and left; a step's are positive down and right.
            let event = try made(
                CGEvent(scrollWheelEvent2Source: source, units: .line, wheelCount: 2, wheel1: -dy, wheel2: -dx, wheel3: 0),
                step)
            event.location = at
            send(event, flags: flags)
        case .keyDown(let key, let flags):
            send(try made(CGEvent(keyboardEventSource: source, virtualKey: key.code, keyDown: true), step), flags: flags)
        case .keyUp(let key, let flags):
            send(try made(CGEvent(keyboardEventSource: source, virtualKey: key.code, keyDown: false), step), flags: flags)
        case .systemKey(let key):
            // Down is 0xA and up 0xB. Both events exist before either is posted, as for text.
            let events = try [0xA, 0xB].map { (state: Int) -> (CGEvent, CGEventFlags) in
                let event = NSEvent.otherEvent(
                    with: .systemDefined, location: .zero, modifierFlags: NSEvent.ModifierFlags(rawValue: UInt(state << 8)),
                    timestamp: 0, windowNumber: 0, context: nil, subtype: 8, data1: key.number << 16 | state << 8,
                    data2: -1)
                return (try made(event?.cgEvent, step), CGEventFlags(rawValue: UInt64(state << 8)))
            }
            for (event, flags) in events { send(event, flags: flags) }
        case .text(let text):
            // Both events exist before either is posted: a key down is never left without its up.
            let events = try [true, false].map {
                try made(CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: $0), step)
            }
            let units = Array(text.utf16)
            for event in events {
                event.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
                send(event, flags: [])
            }
        }
    }

    private func mouse(
        _ type: CGEventType, _ button: Button, at point: CGPoint, flags: CGEventFlags, click: Int? = nil,
        movedFrom: CGPoint? = nil
    ) throws {
        let number: CGMouseButton = [.left: .left, .right: .right, .middle: .center][button]!
        let event = try made(
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: number),
            "\(type.rawValue) at \(point)")
        if let click {
            event.setIntegerValueField(.mouseEventClickState, value: Int64(click))
        }
        if let movedFrom {
            // What a real mouse reports besides the position: apps that hold the pointer in place
            // read only how far it moved.
            event.setIntegerValueField(.mouseEventDeltaX, value: Int64((point.x - movedFrom.x).rounded()))
            event.setIntegerValueField(.mouseEventDeltaY, value: Int64((point.y - movedFrom.y).rounded()))
        }
        send(event, flags: flags)
    }

    private func types(_ button: Button) -> (down: CGEventType, up: CGEventType, dragged: CGEventType) {
        switch button {
        case .left: return (.leftMouseDown, .leftMouseUp, .leftMouseDragged)
        case .right: return (.rightMouseDown, .rightMouseUp, .rightMouseDragged)
        case .middle: return (.otherMouseDown, .otherMouseUp, .otherMouseDragged)
        }
    }

    private func made(_ event: CGEvent?, _ what: Any) throws -> CGEvent {
        guard let event else { throw PostError("the system made no event for \(what)") }
        return event
    }

    private func send(_ event: CGEvent, flags: CGEventFlags) {
        event.flags = flags
        event.setIntegerValueField(.eventSourceUserData, value: EventTag.thisRun)
        // Before it is on its way: what it does may come at once.
        if event.type == .keyDown || event.type == .keyUp { OwnModifiers.shared.are(flags) }
        event.post(tap: .cghidEventTap)
    }
}
