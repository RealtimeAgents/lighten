// What the library's executor has this Mac post, as plain values, which a sink and a test read the same way.

import CoreGraphics
import ShellProtocol

/// One event to post. Points are global points; flags are the event's modifier flags.
public enum Step: Equatable, Sendable {
    /// The pointer moves with no button down.
    case move(to: CGPoint, flags: CGEventFlags)
    /// The pointer moves with `button` down.
    case drag(to: CGPoint, button: Button, flags: CGEventFlags)
    /// `click` counts the presses of a multiple click from 1.
    case buttonDown(Button, at: CGPoint, click: Int, flags: CGEventFlags)
    case buttonUp(Button, at: CGPoint, click: Int, flags: CGEventFlags)
    /// The wheel turns by `dx` and `dy` lines: positive is right and down.
    case scroll(at: CGPoint, dx: Int32, dy: Int32, flags: CGEventFlags)
    case keyDown(Key, flags: CGEventFlags)
    case keyUp(Key, flags: CGEventFlags)
    /// A key the computer itself takes goes down and up at once: it is never left down.
    case systemKey(SystemKey)
    /// A piece of text of at most 20 UTF-16 units, typed as itself whatever the keyboard layout.
    case text(String)
}

/// Where the events go: the system, or in a test a recorder.
public protocol EventSink: AnyObject {
    /// Where the pointer is now, in global points.
    var pointer: CGPoint { get }
    /// Posts the event; throws when the system refuses it.
    func post(_ step: Step) throws
}

/// The keys and mouse buttons that are down, in the order they went down.
public struct Held: Equatable, Sendable {
    public var keys: [Key]
    public var buttons: [Button]

    public init(keys: [Key] = [], buttons: [Button] = []) {
        self.keys = keys
        self.buttons = buttons
    }

    var count: Int { keys.count + buttons.count }

    /// Notes what a posted step left down or let go of.
    mutating func note(_ step: Step) {
        switch step {
        case .keyDown(let key, _):
            // A key that is down already was pressed again, as a held key repeats: it is one key.
            if !keys.contains(where: { $0.code == key.code }) { keys.append(key) }
        case .keyUp(let key, _): keys.removeAll { $0.code == key.code }
        case .buttonDown(let button, _, _, _): buttons.append(button)
        case .buttonUp(let button, _, _, _): buttons.removeAll { $0 == button }
        case .move, .drag, .scroll, .systemKey, .text: break
        }
    }

    /// The events that let go of all of it: the buttons where the pointer is, then the keys, the last one
    /// pressed first.
    func release(at pointer: CGPoint) -> [Step] {
        func flags(_ keys: some Sequence<Key>) -> CGEventFlags { keys.reduce([]) { $0.union($1.modifier) } }
        return buttons.reversed().map { .buttonUp($0, at: pointer, click: 1, flags: flags(keys)) }
            + keys.indices.reversed().map { .keyUp(keys[$0], flags: flags(keys[..<$0]).union(keys[$0].own)) }
    }
}
