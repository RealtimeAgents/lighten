import Foundation

// What the phone and the Mac say to each other, as JSON: one object with the message's name as its
// only key, like {"task": {"text": "Open the mail"}} or {"stop": {}}. A message that one side does
// not know, from a newer version of the other, is skipped; so a new one may be added, and a new
// field if it may be missing.

/// The version of these messages. A side of a newer one still understands an older one.
public let linkVersion = 1

/// What the phone says once it is paired.
public enum PhoneMessage: Codable, Equatable, Sendable {
    /// The answer to `welcome`: this phone takes the Mac.
    case hello(version: Int)
    /// Whether the phone shows the screen now. Nothing is captured while it does not.
    case watch(on: Bool)
    /// What the user typed: a task, or words to the one that runs, as in the box on the Mac.
    case task(text: String)
    /// The talk button. The sound itself comes in records of its own (`RecordKind.voice`).
    case talk(press: TalkPress)
    /// The answer to the question with this number (`Question.number`).
    case answer(question: UInt64, yes: Bool)
    /// The answer to the pause with this number (`TaskPause.number`): the task goes on, or ends.
    case pause(number: UInt64, goOn: Bool)
    case stop
    /// The phone has shown the frame with this number.
    case seen(frame: UInt32)
}

public enum TalkPress: String, Codable, Sendable {
    case start
    /// The words are written down and sent.
    case send
    /// Nothing is sent.
    case cancel
}

/// What the Mac says to a paired phone.
public enum MacMessage: Codable, Equatable, Sendable {
    /// The first message of a connection. The phone says nothing before it: a phone that is not let
    /// in learns so from the end of the connection, which what it sent meanwhile could cover up.
    case welcome(version: Int, name: String)
    /// Everything the phone shows beside the picture, whole each time.
    case state(now: AgentState)
    /// The last message of a connection: why the Mac closes it.
    case bye(why: Bye)
}

public enum Bye: String, Codable, Sendable {
    /// Another phone has the Mac now.
    case replaced
    /// The user took this phone off the list.
    case removed
    /// The user pressed Disconnect.
    case disconnected
    /// The switch in Settings was turned off, or the app quits.
    case off
}

/// What a phone says on a connection for pairing, once the Mac is `ready`.
public struct PairRequest: Codable, Equatable, Sendable {
    /// The second half of the code (`PairingCode.secret`).
    public var secret: String
    /// How the phone is called on the Mac.
    public var name: String

    public init(secret: String, name: String) {
        self.secret = secret
        self.name = name
    }
}

public enum PairReply: Codable, Equatable, Sendable {
    /// The first message, for the reason `welcome` is: the Mac shows a code and waits for it.
    case ready
    /// The Mac knows the phone by its key from now on.
    case paired(name: String)
    case refused(why: PairRefusal)
}

public enum PairRefusal: String, Codable, Sendable {
    /// The code is not the one shown.
    case wrong
    /// The code was shown too long ago, was used, or too many wrong ones came.
    case over
}

/// What the phone shows beside the picture. The Mac sends it again whenever something in it
/// changed, so a phone that comes in the middle, or missed one, has it right with the next.
public struct AgentState: Codable, Equatable, Sendable {
    /// Why the agent cannot take a task now, in the Mac's words; nil when it can.
    public var problem: String?
    /// The task that runs, or the one that ended last.
    public var task: TaskView?
    /// The question about an action, open now.
    public var question: Question?
    /// The talk button's press, from the phone.
    public var hearing: Hearing?
    /// Why the picture is black or stands still; nil when it shows the screen.
    public var hidden: Hidden?
    /// The last thing the app itself had to say, like "Heard nothing."
    public var notice: Notice?
    /// Persistent is on: a task goes on until it is done. Nil from a Mac that does not say it yet.
    public var persistent: Bool?

    public init(
        problem: String? = nil, task: TaskView? = nil, question: Question? = nil, hearing: Hearing? = nil,
        hidden: Hidden? = nil, notice: Notice? = nil, persistent: Bool? = nil
    ) {
        self.problem = problem
        self.task = task
        self.question = question
        self.hearing = hearing
        self.hidden = hidden
        self.notice = notice
        self.persistent = persistent
    }
}

/// Whether an action may be done: the same question, in the same words, as on the Mac. The first
/// answer counts, wherever it is given.
public struct Question: Codable, Equatable, Sendable {
    public var number: UInt64
    public var text: String
    /// How long it is still open, counted from this message.
    public var secondsLeft: Double

    public init(number: UInt64, text: String, secondsLeft: Double) {
        self.number = number
        self.text = text
        self.secondsLeft = secondsLeft
    }
}

public enum Hearing: Codable, Equatable, Sendable {
    /// The Mac takes the phone's sound; `words` is what it wrote down so far.
    case listening(words: String)
    /// The button is up and the words are being written down.
    case writing(words: String)
}

public enum Hidden: String, Codable, Sendable {
    /// A password is being typed, or a password manager is in front.
    case secret
    /// The app may not record the screen.
    case notAllowed
    /// No picture comes from the screen now.
    case noPicture
    /// The same, and the Mac is locked.
    case locked
    /// Another copy of the app runs on the Mac, and the system gives the screen to only one of them.
    case otherCopy
}

/// Words that show for a moment. The number tells two alike apart.
public struct Notice: Codable, Equatable, Sendable {
    public var number: Int
    public var text: String

    public init(number: Int, text: String) {
        self.number = number
        self.text = text
    }
}

/// A task as the phone shows it.
public struct TaskView: Codable, Equatable, Sendable {
    public var id: Int
    /// What the user asked for.
    public var text: String
    public var phase: TaskState
    /// How long the agent has been at work on it, when this was sent.
    public var seconds: Double
    /// Whether a model is thinking about what to do next.
    public var thinking: Bool
    /// While it is paused.
    public var pause: TaskPause?
    /// The last things that happened, the oldest first.
    public var rows: [TaskRow]
    /// What it is doing now, and after that what comes in its place if nothing happens until then. Empty
    /// once it is over; nil from a Mac that does not say it yet.
    public var now: [TaskNow]?
    /// The user is asked something that only the Mac takes the answer to.
    public var asksAtMac: Bool?

    public init(
        id: Int, text: String, phase: TaskState, seconds: Double, thinking: Bool, pause: TaskPause? = nil, rows: [TaskRow],
        now: [TaskNow]? = nil, asksAtMac: Bool? = nil
    ) {
        self.id = id
        self.text = text
        self.phase = phase
        self.seconds = seconds
        self.thinking = thinking
        self.pause = pause
        self.rows = rows
        self.now = now
        self.asksAtMac = asksAtMac
    }

    /// The same so many seconds later, if nothing has happened in it.
    public func after(_ later: Double) -> TaskView {
        var task = self
        if phase == .running { task.seconds += later }
        task.pause?.secondsLeft = pause?.secondsLeft.map { max(0, $0 - later) }
        guard var now else { return task }
        for index in now.indices { now[index].seconds = now[index].seconds.map { $0 + later } }
        var past = later
        while let holds = now.first?.holds {
            guard past >= holds else {
                now[0].holds = holds - past
                break
            }
            past -= holds
            now.removeFirst()
        }
        task.now = now
        return task
    }
}

/// What a task is doing, in one line, as the Mac's card has it.
public struct TaskNow: Codable, Equatable, Sendable {
    /// The core's name for what sort of line it is (`Kind` of ra_core's `now`), as text.
    public var kind: String
    /// In the Mac's language.
    public var words: String
    /// For how long it has been so, when this was sent, where that is worth reading.
    public var seconds: Double?
    /// How long it stands from now on, or from when it took the place of the one before; nil until
    /// something happens.
    public var holds: Double?

    public init(kind: String, words: String, seconds: Double? = nil, holds: Double? = nil) {
        self.kind = kind
        self.words = words
        self.seconds = seconds
        self.holds = holds
    }
}

/// A pause that waits for the user to say whether the task goes on; why is the last row of its kind.
public struct TaskPause: Codable, Equatable, Sendable {
    /// Which one it is: an answer to another than the one the task stands in does nothing.
    public var number: UInt64
    /// What the task gets when it goes on, if it reached one of its limits.
    public var more: More?
    /// How long it still waits before the task ends by itself, counted from this message; nil from a
    /// Mac that does not say it yet.
    public var secondsLeft: Double?

    public init(number: UInt64, more: More? = nil, secondsLeft: Double? = nil) {
        self.number = number
        self.more = more
        self.secondsLeft = secondsLeft
    }

    public struct More: Codable, Equatable, Sendable {
        public var much: Double
        /// The core's name for what is limited: `rounds`, `minutes` or `usd`.
        public var of: String

        public init(much: Double, of: String) {
            self.much = much
            self.of = of
        }
    }
}

/// How a task stands: the core's own names (`Phase` of ra_core).
public enum TaskState: String, Codable, Sendable {
    case running, asking, paused, done, failed, stopped
}

/// One thing that happened in a task. The phone writes the words around `text` in its own language.
public struct TaskRow: Codable, Equatable, Sendable, Identifiable {
    /// Where it stands in the task; a row that changes keeps it.
    public var id: Int
    /// The name of its kind (`TaskRow.Kind`), as text: a phone shows one it does not know plainly.
    public var kind: String
    /// What the model or the user wrote: what an action acts on, what was said, asked or noted.
    public var text: String
    /// With an action: what it does, by the protocol's name for it (`click`, `type`, `open`...).
    public var act: String?
    public var result: Result
    /// Why an action was not done: the core's name for it (`Reason` of ra_protocol); or `no_effect`,
    /// with one that was done and changed nothing that shows.
    public var reason: String?

    public init(id: Int, kind: Kind, text: String, act: String? = nil, result: Result = .none, reason: String? = nil) {
        self.id = id
        self.kind = kind.rawValue
        self.text = text
        self.act = act
        self.result = result
        self.reason = reason
    }

    public enum Kind: String, Sendable {
        /// An action on the Mac.
        case action
        /// What the user said while the task ran.
        case user
        /// What the agent said, and what it asked.
        case say, ask
        case note
        /// Whether an action may be done, and the answer.
        case confirm
        /// Work handed to a command-line agent, and a wait for something to show.
        case job, watch
        case paused, resumed
        /// The end, with the agent's last words.
        case end
    }

    public enum Result: String, Codable, Sendable {
        /// The kind has no result.
        case none
        case waiting, ok, failed
    }
}
