// What the types of `Generated.swift` read and write JSON with, so that they are closed as the Rust
// types are with `deny_unknown_fields`: Swift's synthesized decoding would skip a field it does not know.

/// A field's name, as the JSON has it.
struct AnyKey: CodingKey, ExpressibleByStringLiteral {
    let stringValue: String
    var intValue: Int? { nil }

    init(stringValue: String) { self.stringValue = stringValue }
    init?(intValue: Int) { nil }
    init(stringLiteral value: String) { stringValue = value }
}

/// One JSON object that is written field by field.
typealias Object = KeyedEncodingContainer<AnyKey>

/// One JSON object that is read field by field. `end` fails when a field was never asked for: the type
/// does not have it.
struct Fields {
    private let object: KeyedDecodingContainer<AnyKey>
    private var unread: Set<String>

    init(_ decoder: Decoder) throws {
        object = try decoder.container(keyedBy: AnyKey.self)
        unread = Set(object.allKeys.map(\.stringValue))
    }

    mutating func get<T: Decodable>(_ name: String) throws -> T {
        unread.remove(name)
        return try object.decode(T.self, forKey: AnyKey(stringValue: name))
    }

    /// Nil for a field that is not there, or null.
    mutating func maybe<T: Decodable>(_ name: String) throws -> T? {
        unread.remove(name)
        return try object.decodeIfPresent(T.self, forKey: AnyKey(stringValue: name))
    }

    func end() throws {
        if let name = unread.min() {
            throw unknown("field", name)
        }
    }

    func unknown(_ what: String, _ name: String) -> DecodingError {
        .dataCorrupted(.init(codingPath: object.codingPath, debugDescription: "unknown \(what) `\(name)`"))
    }
}

/// A type whose JSON is one object, or the part of one (`Outcome`).
protocol ByField {
    init(_ fields: inout Fields) throws
    func write(_ object: inout Object) throws
}

extension ByField {
    init(object decoder: Decoder) throws {
        var fields = try Fields(decoder)
        try self.init(&fields)
        try fields.end()
    }

    func write(object encoder: Encoder) throws {
        var object = encoder.container(keyedBy: AnyKey.self)
        try write(&object)
    }
}

/// JSON that has the right types and still says nothing the shell can go by.
func malformed(_ what: String, in decoder: Decoder) -> DecodingError {
    .dataCorrupted(.init(codingPath: decoder.codingPath, debugDescription: what))
}

/// A fixed pair, written as a JSON array of exactly two.
func pair<T: Decodable>(from decoder: Decoder) throws -> (T, T) {
    var array = try decoder.unkeyedContainer()
    let pair = (try array.decode(T.self), try array.decode(T.self))
    guard array.isAtEnd else {
        throw DecodingError.dataCorruptedError(in: array, debugDescription: "more than two in a pair")
    }
    return pair
}

func pair<T: Encodable>(_ first: T, _ second: T, to encoder: Encoder) throws {
    var array = encoder.unkeyedContainer()
    try array.encode(first)
    try array.encode(second)
}
