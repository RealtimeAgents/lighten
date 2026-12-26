import Foundation

/// The talk button's sound, as a record of `RecordKind.voice` carries it: 16 kHz, one channel, each
/// sample two bytes, the low one first.
public enum VoiceSound {
    public static let samplesPerSecond = 16_000.0

    public static func data(_ samples: [Int16]) -> Data {
        samples.map(\.littleEndian).withUnsafeBytes { Data($0) }
    }

    /// An odd last byte is no sample.
    public static func samples(_ data: Data) -> [Int16] {
        var samples = [Int16](repeating: 0, count: data.count / 2)
        _ = samples.withUnsafeMutableBytes { data.copyBytes(to: $0, count: $0.count) }
        return samples.map(Int16.init(littleEndian:))
    }
}
