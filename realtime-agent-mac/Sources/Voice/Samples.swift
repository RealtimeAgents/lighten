import AVFoundation
import ShellProtocol

enum SoundLevel {
    /// How loud a piece is, from 0 to 1: its RMS in decibels below full scale, with -50 dB and
    /// quieter as 0 and full scale as 1.
    static func of(_ samples: [Int16]) -> Double {
        guard !samples.isEmpty else { return 0 }
        let squares = samples.reduce(0.0) { sum, sample in
            let value = Double(sample) / 32768
            return sum + value * value
        }
        let rms = (squares / Double(samples.count)).squareRoot()
        guard rms > 0 else { return 0 }
        return min(1, max(0, (20 * log10(rms) + 50) / 50))
    }
}

/// A WAV file of the module's samples, built in memory.
enum WavFile {
    static func data(_ samples: [Int16]) -> Data {
        let rate = UInt32(VoiceAudio.sampleRate)
        let size = UInt32(samples.count * 2)
        var data = Data(capacity: 44 + samples.count * 2)
        func append<T: FixedWidthInteger>(_ value: T) {
            withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
        }
        data.append(contentsOf: "RIFF".utf8)
        append(36 + size)
        data.append(contentsOf: "WAVEfmt ".utf8)
        append(UInt32(16))  // the size of the format chunk
        append(UInt16(1))  // PCM
        append(UInt16(1))  // one channel
        append(rate)
        append(rate * 2)  // bytes a second
        append(UInt16(2))  // bytes a frame
        append(UInt16(16))  // bits a sample
        data.append(contentsOf: "data".utf8)
        append(size)
        for sample in samples { append(sample) }
        return data
    }
}

/// Turns one stream of audio buffers, all in one format, into the module's samples. Not for use
/// from two threads at once.
public final class SampleConverter {
    /// The module's samples as a buffer format.
    static let output = AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: Double(VoiceAudio.sampleRate), channels: 1, interleaved: true)!

    private let converter: AVAudioConverter
    private let out: AVAudioPCMBuffer

    /// Throws `VoiceError` when the system has no conversion from `format`.
    public init(from format: AVAudioFormat) throws {
        guard let converter = AVAudioConverter(from: format, to: SampleConverter.output),
            let out = AVAudioPCMBuffer(pcmFormat: SampleConverter.output, frameCapacity: 4096)
        else { throw VoiceError(.words("voice.no_conversion", ["form": "\(format)"])) }
        // A discrete layout has no speaker positions to mix down from, and the mix can come out
        // as silence: take the first channel.
        if format.channelCount > 1,
            format.channelLayout?.layoutTag == kAudioChannelLayoutTag_DiscreteInOrder | format.channelCount
        {
            converter.channelMap = [0]
        }
        self.converter = converter
        self.out = out
    }

    /// The samples `buffer` gives. A few of its last frames may come only with the next buffer,
    /// or with `finish`: changing the rate needs to look ahead.
    public func convert(_ buffer: AVAudioPCMBuffer) throws -> [Int16] {
        try pull(buffer)
    }

    /// The stream is over: the samples the converter still held.
    public func finish() throws -> [Int16] {
        try pull(nil)
    }

    private func pull(_ buffer: AVAudioPCMBuffer?) throws -> [Int16] {
        let input = Input(buffer)
        var samples: [Int16] = []
        while true {
            out.frameLength = 0
            var error: NSError?
            let status = converter.convert(to: out, error: &error) { _, status in input.next(status) }
            if status == .error {
                let why = error.map { Wording($0.localizedDescription) } ?? .words("text.no_reason")
                throw VoiceError(.words("voice.not_converted_sentence", ["why": why]))
            }
            // The output format has 16-bit samples.
            let produced = UnsafeBufferPointer(start: out.int16ChannelData![0], count: Int(out.frameLength))
            samples.append(contentsOf: produced)
            // `haveData` means the output buffer was filled and there may be more.
            if status != .haveData || produced.isEmpty { return samples }
        }
    }

    /// Hands the converter one buffer, once, and then says there is no more: for now, or for good
    /// when there was no buffer. The converter calls it from the thread `convert` is called on.
    private final class Input: @unchecked Sendable {
        private var buffer: AVAudioPCMBuffer?
        private let after: AVAudioConverterInputStatus

        init(_ buffer: AVAudioPCMBuffer?) {
            self.buffer = buffer
            after = buffer == nil ? .endOfStream : .noDataNow
        }

        func next(_ status: UnsafeMutablePointer<AVAudioConverterInputStatus>) -> AVAudioBuffer? {
            defer { buffer = nil }
            status.pointee = buffer == nil ? after : .haveData
            return buffer
        }
    }
}
