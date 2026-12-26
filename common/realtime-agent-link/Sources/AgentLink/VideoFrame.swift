import Foundation

/// How a frame is encoded.
public enum VideoCodec: UInt8, Sendable {
    case h264 = 1
    case hevc = 2
}

/// One encoded picture of the Mac's screen.
///
/// Its bytes: the codec, 1 when it is a key frame and else 0, its number (4 bytes, the high byte
/// first), how many parameter sets follow, each with its length (2 bytes) before it, and then the
/// picture as VideoToolbox gives it, each unit with its length (4 bytes) before it.
public struct VideoFrame: Equatable, Sendable {
    public var codec: VideoCodec
    /// Whether it can be shown without the ones before it.
    public var isKey: Bool
    /// The Mac counts the frames of a video from 1, and begins again after each `watch`; the phone says the
    /// number back once it has shown it.
    public var number: UInt32
    /// What the decoder must know before a key frame (H.264's SPS and PPS); empty with the others.
    public var parameterSets: [Data]
    public var units: Data

    public init(codec: VideoCodec, isKey: Bool, number: UInt32, parameterSets: [Data], units: Data) {
        self.codec = codec
        self.isKey = isKey
        self.number = number
        self.parameterSets = parameterSets
        self.units = units
    }

    public var data: Data {
        var data = Data(capacity: 7 + parameterSets.reduce(units.count) { $0 + $1.count + 2 })
        data.append(codec.rawValue)
        data.append(isKey ? 1 : 0)
        data.appendBigEndian(number)
        data.append(UInt8(parameterSets.count))
        for set in parameterSets {
            data.appendBigEndian(UInt16(set.count))
            data.append(set)
        }
        data.append(units)
        return data
    }

    /// Nil when the bytes are no frame, or one of a codec this side does not know.
    public init?(data: Data) {
        guard data.count >= 7, let codec = VideoCodec(rawValue: data[data.startIndex]) else { return nil }
        self.codec = codec
        isKey = data[data.startIndex + 1] == 1
        number = data.bigEndian(UInt32.self, at: 2)
        var sets: [Data] = []
        var at = 7
        for _ in 0..<data[data.startIndex + 6] {
            guard data.count >= at + 2 else { return nil }
            let length = Int(data.bigEndian(UInt16.self, at: at))
            at += 2
            guard data.count >= at + length else { return nil }
            sets.append(Data(data[(data.startIndex + at)..<(data.startIndex + at + length)]))
            at += length
        }
        guard data.count > at else { return nil }
        parameterSets = sets
        units = Data(data[(data.startIndex + at)...])
        guard VideoFrame.areWhole(units) else { return nil }
    }

    /// Whether the lengths in front of the units lead exactly to the end, as a decoder takes for
    /// granted.
    private static func areWhole(_ units: Data) -> Bool {
        var at = 0
        while at < units.count {
            guard units.count >= at + 4 else { return false }
            at += 4 + Int(units.bigEndian(UInt32.self, at: at))
        }
        return at == units.count
    }
}
