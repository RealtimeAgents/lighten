import Foundation

/// What a record on the connection holds. A kind that one side does not know is skipped.
public enum RecordKind: UInt8, Sendable {
    /// JSON (Messages.swift).
    case message = 1
    /// A frame of the Mac's screen (`VideoFrame`), from the Mac.
    case video = 2
    /// Sound of the phone's microphone while the talk button is held: 16-bit samples, the low
    /// byte first, 16,000 a second, one channel.
    case voice = 3
}

/// One record: 1 byte for its kind, 4 for the length of what follows, the high byte first, and
/// then that.
public struct Record: Equatable, Sendable {
    public static let headerBytes = 5

    public var kind: UInt8
    public var payload: Data

    public init(_ kind: RecordKind, _ payload: Data) {
        self.kind = kind.rawValue
        self.payload = payload
    }

    init(kind: UInt8, payload: Data) {
        self.kind = kind
        self.payload = payload
    }

    /// The bytes that go on the connection.
    public var data: Data {
        var data = Data(capacity: Record.headerBytes + payload.count)
        data.append(kind)
        data.appendBigEndian(UInt32(payload.count))
        data.append(payload)
        return data
    }

    public static func message<M: Encodable>(_ message: M) throws -> Record {
        Record(.message, try JSONEncoder().encode(message))
    }

    /// The message in it, or nil when it holds none that this side knows.
    public func message<M: Decodable>(_ type: M.Type) -> M? {
        guard kind == RecordKind.message.rawValue else { return nil }
        return try? JSONDecoder().decode(type, from: payload)
    }
}

/// The most bytes a record may have, by its kind. What the other side sends decides nothing about
/// how much is kept of it.
public struct RecordLimits: Sendable {
    public var message: Int
    public var video: Int
    public var voice: Int
    /// For the kinds this side does not know.
    public var other: Int

    /// Before the phone has said who it is, and for the whole of a pairing: one short message.
    public static let greeting = RecordLimits(message: 4 << 10, video: 0, voice: 0, other: 0)
    /// What the Mac takes from a phone: long text, and a second of sound at the most in one record.
    public static let fromPhone = RecordLimits(message: 256 << 10, video: 0, voice: 32 << 10, other: 64 << 10)
    /// What the phone takes from its Mac.
    public static let fromMac = RecordLimits(message: 1 << 20, video: 8 << 20, voice: 0, other: 1 << 20)

    func most(_ kind: UInt8) -> Int {
        switch RecordKind(rawValue: kind) {
        case .message: return message
        case .video: return video
        case .voice: return voice
        case nil: return other
        }
    }
}

/// A record longer than its kind may be: the connection is of no more use.
public struct RecordTooLong: Error, Equatable {
    public let kind: UInt8
    public let bytes: Int
}

/// Cuts what comes on a connection into records.
public struct RecordReader: Sendable {
    public var limits: RecordLimits
    private var kept = Data()

    public init(limits: RecordLimits) {
        self.limits = limits
    }

    public mutating func add(_ data: Data) {
        kept.append(data)
    }

    /// The next whole record, or nil until more has come. The length is looked at before the rest is
    /// waited for.
    public mutating func next() throws -> Record? {
        guard kept.count >= Record.headerBytes else { return nil }
        let start = kept.startIndex
        let kind = kept[start]
        let length = Int(kept.bigEndian(UInt32.self, at: 1))
        guard length <= limits.most(kind) else { throw RecordTooLong(kind: kind, bytes: length) }
        let end = Record.headerBytes + length
        guard kept.count >= end else { return nil }
        let payload = Data(kept[(start + Record.headerBytes)..<(start + end)])
        kept = Data(kept[(start + end)...])
        return Record(kind: kind, payload: payload)
    }
}

extension Data {
    mutating func appendBigEndian<I: FixedWidthInteger>(_ value: I) {
        Swift.withUnsafeBytes(of: value.bigEndian) { append(contentsOf: $0) }
    }

    /// The number at this distance from the start; the bytes must be there.
    func bigEndian<I: FixedWidthInteger>(_ type: I.Type, at offset: Int) -> I {
        let start = startIndex + offset
        return self[start..<(start + MemoryLayout<I>.size)].reduce(0) { ($0 << 8) | I($1) }
    }
}
