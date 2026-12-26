// What the shell takes out of the steps of a task and of how things stand (`Standing.swift`) before it
// passes them on to a page as they came: the schema has them as any object.

import Foundation

/// How a task stands, as the core's steps say (`phase` of the Rust type ra_core::Progress).
public enum TaskPhase: String, Codable, Sendable {
    case running
    /// An agent asked the user something and waits for the answer.
    case asking
    /// A persistent task waits for the user to say whether it goes on or ends (`Card.onPause`).
    case paused
    case done, failed
    /// It was stopped before its end: the user took over or stopped it, the displays changed, a
    /// client outside the shell stopped it. It is over.
    case stopped
}

/// Any JSON value, kept as it came: the parts of a command the shell passes on without reading.
public enum JSONValue: Codable, Equatable, Sendable {
    case null
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() {
            self = .null
        } else if let bool = try? value.decode(Bool.self) {
            self = .bool(bool)
        } else if let number = try? value.decode(Double.self) {
            self = .number(number)
        } else if let string = try? value.decode(String.self) {
            self = .string(string)
        } else if let array = try? value.decode([JSONValue].self) {
            self = .array(array)
        } else {
            self = .object(try value.decode([String: JSONValue].self))
        }
    }

    public func encode(to encoder: Encoder) throws {
        var value = encoder.singleValueContainer()
        switch self {
        case .null: try value.encodeNil()
        case .bool(let bool): try value.encode(bool)
        case .number(let number): try value.encode(number)
        case .string(let string): try value.encode(string)
        case .array(let array): try value.encode(array)
        case .object(let object): try value.encode(object)
        }
    }

    /// The value as Foundation's JSON objects, for `JSONSerialization`.
    public var foundation: Any {
        switch self {
        case .null: return NSNull()
        case .bool(let bool): return bool
        case .number(let number): return number
        case .string(let string): return string
        case .array(let array): return array.map(\.foundation)
        case .object(let object): return object.mapValues(\.foundation)
        }
    }
}

/// One step of a task as the core sends it (ra_core::Progress): the card reads its task and its
/// phase, and passes the whole step to its page.
public struct ProgressStep: Codable, Equatable, Sendable {
    public var task: UInt64
    public var phase: TaskPhase
    /// The step as the core wrote it.
    public var json: JSONValue

    public init(task: UInt64, phase: TaskPhase, json: JSONValue) {
        self.task = task
        self.phase = phase
        self.json = json
    }

    public init(from decoder: Decoder) throws {
        json = try JSONValue(from: decoder)
        guard case .object(let fields) = json, case .number(let number)? = fields["task"],
            let task = UInt64(exactly: number), case .string(let name)? = fields["phase"],
            let phase = TaskPhase(rawValue: name)
        else { throw malformed("a step without its task and phase", in: decoder) }
        self.task = task
        self.phase = phase
    }

    public func encode(to encoder: Encoder) throws { try json.encode(to: encoder) }
}
