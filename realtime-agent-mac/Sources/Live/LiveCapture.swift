import AVFoundation
import ShellProtocol
import Voice

/// Cuts a stream of samples into chunks of `LiveFormat.chunkSamples`, whatever sizes they come in.
public struct CaptureChunker {
    private var waiting: [Int16] = []

    public init() {}

    /// Takes the next samples and returns the chunks that are whole now, in order, each as
    /// little-endian bytes. What is left over waits for more.
    public mutating func push(_ samples: [Int16]) -> [Data] {
        waiting += samples
        var chunks: [Data] = []
        var at = 0
        while waiting.count - at >= LiveFormat.chunkSamples {
            chunks.append(
                waiting[at..<at + LiveFormat.chunkSamples].withUnsafeBufferPointer { samples in
                    // Every Mac this runs on is little-endian, as the format is.
                    Data(buffer: samples)
                })
            at += LiveFormat.chunkSamples
        }
        waiting.removeFirst(at)
        return chunks
    }
}

/// The microphone's side of Live: buffers in the hardware's format go in; the chunks to send and
/// the changes of whether the user is speaking come out. It asks `playback` how loud the app
/// itself is playing, so that her voice in the microphone is not taken for the user's. Not for
/// use from two threads at once: the microphone's thread calls it, and `mute` waits for it.
public final class LiveCapture {
    private let playback: LivePlayback
    private var converter: SampleConverter?
    private var format: AVAudioFormat?
    private var chunker = CaptureChunker()
    private let detector: any SpeechDetector
    /// What is heard now gives no chunks; only the detector gets it, and nothing keeps it.
    public private(set) var muted: Bool
    /// When it was unmuted, in host ticks, until the first sound heard after that has come.
    private var unmutedAt: UInt64?

    public init(playback: LivePlayback, detector: any SpeechDetector, muted: Bool = false) {
        self.playback = playback
        self.detector = detector
        self.muted = muted
    }

    /// Mutes the microphone, or unmutes it, at `hostTime` (`mach_absolute_time`'s ticks, the clock
    /// of the buffers' times). A chunk begun before is not finished after.
    public func mute(_ muted: Bool, at hostTime: UInt64 = mach_absolute_time()) {
        guard muted != self.muted else { return }
        self.muted = muted
        unmutedAt = muted ? nil : hostTime
        chunker = CaptureChunker()
    }

    /// Takes the microphone's next buffer, whose first sample was heard at `hostTime`. A buffer
    /// comes when it is full, so the first ones after `mute(false)` may hold what was heard before
    /// it: that part gives no chunk, and the rest is not lost. Throws `LiveAudioError` when the
    /// system has no conversion from the buffer's format.
    public func captured(_ buffer: AVAudioPCMBuffer, at hostTime: UInt64 = mach_absolute_time()) throws -> (
        chunks: [Data], speaking: [Bool]
    ) {
        let level = playback.takeLevel()
        guard let unmutedAt else {
            let samples = try converted(buffer)
            return (muted ? [] : chunker.push(samples), detector.process(samples, playback: level))
        }
        let whole = Int(buffer.frameLength)
        let early =
            hostTime < unmutedAt
            ? (AVAudioTime.seconds(forHostTime: unmutedAt - hostTime) * buffer.format.sampleRate).rounded(.up) : 0
        guard early < Double(whole) else { return ([], detector.process(try converted(buffer), playback: level)) }
        self.unmutedAt = nil
        let before = Int(early)
        var speaking: [Bool] = []
        if before > 0 { speaking = detector.process(try converted(buffer.part(0..<before)), playback: level) }
        // The converter holds the last of what it was given, to change the rate over: a new one.
        format = nil
        let samples = try converted(before > 0 ? buffer.part(before..<whole) : buffer)
        return (chunker.push(samples), speaking + detector.process(samples, playback: level))
    }

    /// The 16 kHz samples of `buffer`.
    private func converted(_ buffer: AVAudioPCMBuffer) throws -> [Int16] {
        do {
            // The format is the hardware's, known only once it gives a buffer; another device
            // gives another.
            if buffer.format != format {
                converter = try SampleConverter(from: buffer.format)
                format = buffer.format
            }
            // Set just above.
            return try converter!.convert(buffer)
        } catch let error as VoiceError {
            throw LiveAudioError(error.wording)
        }
    }
}

extension AVAudioPCMBuffer {
    /// The frames `range` of it, in a buffer of their own.
    func part(_ range: Range<Int>) -> AVAudioPCMBuffer {
        // A format that made one buffer makes another.
        let part = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(range.count))!
        part.frameLength = AVAudioFrameCount(range.count)
        // Of one channel, or of all of them when they are interleaved.
        let frame = Int(format.streamDescription.pointee.mBytesPerFrame)
        let from = UnsafeMutableAudioBufferListPointer(mutableAudioBufferList)
        let to = UnsafeMutableAudioBufferListPointer(part.mutableAudioBufferList)
        for (from, to) in zip(from, to) {
            to.mData!.copyMemory(from: from.mData! + range.lowerBound * frame, byteCount: range.count * frame)
        }
        return part
    }
}
