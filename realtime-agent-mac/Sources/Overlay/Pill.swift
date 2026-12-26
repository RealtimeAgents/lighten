import Foundation
import ShellProtocol

/// Where a press of Talk comes from.
public enum TalkSource: Sendable {
    /// The talk hot key.
    case key
    /// Her Talk bubble.
    case bubble
    /// Her body, held still.
    case her
    /// The talk button of a paired phone.
    case phone
}

/// The sign that the talk key listens: on her Talk bubble, or on the pill without her.
public enum TalkSign: Equatable, Sendable {
    case off
    /// The microphone is open; `held`, letting go of Talk sends what was said.
    case listening(held: Bool)
    /// The microphone is closed and the words are being written down.
    case writing

    /// As her page takes it (`avatar.listening`).
    var json: [String: Any] {
        switch self {
        case .off: return ["state": "off", "held": false]
        case .listening(let held): return ["state": "listening", "held": held]
        case .writing: return ["state": "writing", "held": false]
        }
    }
}

/// What the status pill shows.
public struct PillContent: Equatable, Sendable {
    /// The state in words.
    public var text: String
    /// What the session has cost so far, as "$0.42"; nil until a cost is known.
    public var cost: String?
    /// Whether the stop button is there: only while there is something to stop.
    public var showsStop: Bool
    /// Whether the pill is off the screen altogether.
    public var hidden: Bool
}

/// The status pill as values: a state and a cost in, the words to show out.
public struct PillModel: Equatable, Sendable {
    public var state: ShowState = .idle
    public var costUsd: Double?
    /// The MCP client that holds the right to act, by its name; nil when none does.
    public var driver: String?
    /// The setting "hide the pill while nothing is going on".
    public var hideWhenIdle: Bool
    /// The avatar is on the screen: she and the progress card show how things stand, Stop is on
    /// the card and in her menu, and the pill stays away, but for a client acting through MCP.
    public var avatar = false
    /// Live's state, when the pill is where it shows: the avatar is not always on the screen.
    public var live: LiveMark?
    /// The talk key's sign, when the pill is where it shows: she is not on the screen.
    public var talk = TalkSign.off

    public init(hideWhenIdle: Bool) {
        self.hideWhenIdle = hideWhenIdle
    }

    public var content: PillContent {
        if let driver {
            // Stop takes the right to act back from it, as from the app's own agent.
            return PillContent(
                text: Wording.words("pill.driver", ["name": driver]).shown, cost: costUsd.map { String(format: "$%.2f", $0) }, showsStop: true,
                hidden: false)
        }
        let words: Wording?
        switch talk {
        case .off: words = nil
        case .listening(held: false): words = .words("pill.listening")
        case .listening(held: true): words = .words("pill.listening_held")
        case .writing: words = .words("pill.writing")
        }
        if let words {
            // Never hidden: while the microphone is open the user must see that it is.
            return PillContent(
                text: words.shown, cost: costUsd.map { String(format: "$%.2f", $0) },
                showsStop: state != .idle && state != .stopped, hidden: false)
        }
        let text: Wording
        switch state {
        case .idle: text = .words("pill.ready")
        case .listening: text = .words("live_is.listening")
        case .thinking: text = .words("pill.thinking")
        case .acting: text = .words("live_is.working")
        case .waitingUser: text = .words("pill.waiting")
        case .stopped: text = .words("live_is.stopped")
        }
        if let live, live.state != .off {
            // Never hidden: while Live is on the user must see that it is, and why it stopped.
            return PillContent(
                text: "Live · \((state == .idle || live.state == .error ? live.words : text).shown)",
                cost: (live.costUsd ?? costUsd).map { String(format: "$%.2f", $0) },
                showsStop: state != .idle && state != .stopped, hidden: false)
        }
        return PillContent(
            text: text.shown,
            cost: costUsd.map { String(format: "$%.2f", $0) },
            showsStop: state != .idle && state != .stopped,
            hidden: avatar || (state == .idle && hideWhenIdle))
    }
}
