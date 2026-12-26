// The two messages between the shell and the Rust library, `ShellEvent` and `ShellCommand`, as JSON, and
// the two parts of them that Swift has in another form than the JSON.

import Foundation

extension ShellEvent {
    /// The event as the JSON the Rust side reads.
    public var json: Data {
        // The user's input comes a thousand times a second while the mouse moves.
        if case .userInput(let kind) = self { return ShellEvent.userInputJSON[kind]! }
        do {
            return try JSONEncoder().encode(self)
        } catch {
            // Encoding fails only for a number that is not finite, and no event is made with one.
            preconditionFailure("an event is plain JSON: \(error)")
        }
    }

    private static let userInputJSON = Dictionary(
        uniqueKeysWithValues: InputKind.allCases.map {
            ($0, Data(#"{"event":"user_input","kind":"\#($0.rawValue)"}"#.utf8))
        })
}

extension ShellCommand {
    /// The command from the JSON the Rust side writes.
    public init(json: Data) throws {
        self = try JSONDecoder().decode(ShellCommand.self, from: json)
        // A pace of 0 or less has no interval between frames.
        if case .perceive(let perceive) = self, perceive.maxFps <= 0 {
            throw DecodingError.dataCorrupted(
                .init(codingPath: [], debugDescription: "max_fps is \(perceive.maxFps); frames are sent at more than 0 a second"))
        }
    }
}

/// What became of an action at the executor: `outcome` of a `posted`, with the fields that go with it.
public enum Outcome: Equatable, Sendable {
    /// Every event was posted.
    case done
    /// It could not be planned, or the system refused an event; the text says which and why.
    case failed(detail: String)
    /// The shell would not carry it out. This one says why more closely.
    case refused(detail: String)
    /// It was told to stop part of the way; `progress` counts the steps done of the plan's steps,
    /// or of a text the characters typed.
    case interrupted(progress: Progress)
    /// A text that was typed while it was written stopped part of the way: the keyboard is not
    /// where its beginning went any more; the text says where it is.
    case keyboardLeft(progress: Progress, detail: String)
    /// Done on the control itself, and what was read back says nothing happened; the text says
    /// what was read.
    case noEffect(detail: String)
    /// Nothing was done: it would have landed in an app the user keeps out of the picture or does
    /// not allow acting in.
    case notAllowed(detail: String)
    /// Nothing was done: the key would have pressed a control of the action's `notOn`, whose `why` the
    /// text is.
    case notAgreed(detail: String)
    /// Nothing was done: a window of another app than it is meant for is over its target, or the
    /// keyboard is not in the window it is meant for any more.
    case stale(detail: String)

    init(parts fields: inout Fields) throws {
        let name: OutcomeName = try fields.get("outcome")
        switch name {
        case .done: self = .done
        case .failed: self = .failed(detail: try fields.get("detail"))
        case .refused: self = .refused(detail: try fields.get("detail"))
        case .interrupted:
            let progress: Progress = try fields.get("progress")
            if let detail: String = try fields.maybe("detail") {
                self = .keyboardLeft(progress: progress, detail: detail)
            } else {
                self = .interrupted(progress: progress)
            }
        case .noEffect: self = .noEffect(detail: try fields.get("detail"))
        case .notAllowed: self = .notAllowed(detail: try fields.get("detail"))
        case .notAgreed: self = .notAgreed(detail: try fields.get("detail"))
        case .stale: self = .stale(detail: try fields.get("detail"))
        }
    }

    func write(parts object: inout Object) throws {
        let (name, progress, detail): (OutcomeName, Progress?, String?)
        switch self {
        case .done: (name, progress, detail) = (.done, nil, nil)
        case .failed(let why): (name, progress, detail) = (.failed, nil, why)
        case .refused(let why): (name, progress, detail) = (.refused, nil, why)
        case .interrupted(let done): (name, progress, detail) = (.interrupted, done, nil)
        case .keyboardLeft(let done, let why): (name, progress, detail) = (.interrupted, done, why)
        case .noEffect(let why): (name, progress, detail) = (.noEffect, nil, why)
        case .notAllowed(let why): (name, progress, detail) = (.notAllowed, nil, why)
        case .notAgreed(let why): (name, progress, detail) = (.notAgreed, nil, why)
        case .stale(let why): (name, progress, detail) = (.stale, nil, why)
        }
        try object.encode(name, forKey: "outcome")
        try object.encodeIfPresent(progress, forKey: "progress")
        try object.encodeIfPresent(detail, forKey: "detail")
    }
}

/// The question of a command: beside it are the words its text was made of, by which it is shown in any
/// language.
extension Confirm {
    init(parts fields: inout Fields) throws {
        self = try fields.get("confirm")
        if let words: Wording = try fields.maybe("words") { text = words }
    }

    func write(parts object: inout Object) throws {
        var asked = self
        asked.text = Wording(text.english)
        try object.encode(asked, forKey: "confirm")
        try object.encode(text, forKey: "words")
    }
}
