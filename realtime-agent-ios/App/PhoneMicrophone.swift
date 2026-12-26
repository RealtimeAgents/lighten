import AVFoundation
import AgentLink

/// The phone's microphone, open while the talk button is held: 16 kHz samples, on their way to the
/// Mac and nowhere else. Made as the Mac app's own is (`Voice/Microphone.swift` there).
@MainActor
final class PhoneMicrophone {
    private var engine: AVAudioEngine?
    private var pipe: Pipe?

    func start(_ heard: @escaping @MainActor ([Int16]) -> Void) throws {
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .default)
        try session.setActive(true)
        // A new one each time: it takes the input, a headset perhaps, as it is now.
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.inputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0, let pipe = Pipe(from: format, heard) else {
            throw NoSound()
        }
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in pipe.took(buffer) }
        do {
            try engine.start()
        } catch {
            input.removeTap(onBus: 0)
            throw error
        }
        self.engine = engine
        self.pipe = pipe
    }

    func stop() {
        guard let engine, let pipe else { return }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        pipe.flush()
        self.engine = nil
        self.pipe = nil
        // Whatever played before goes on.
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}

struct NoSound: LocalizedError {
    var errorDescription: String? { String(localized: "The microphone gives no sound.") }
}

/// From the audio thread, which converts, to the main thread, which sends, in order.
private final class Pipe: @unchecked Sendable {
    private static let output = AVAudioFormat(
        commonFormat: .pcmFormatInt16, sampleRate: VoiceSound.samplesPerSecond, channels: 1, interleaved: true)!

    private let converter: AVAudioConverter
    private let ratio: Double
    private let heard: @MainActor ([Int16]) -> Void
    private let lock = NSLock()
    private var waiting: [Int16] = []

    init?(from format: AVAudioFormat, _ heard: @escaping @MainActor ([Int16]) -> Void) {
        guard let converter = AVAudioConverter(from: format, to: Pipe.output) else { return nil }
        self.converter = converter
        self.heard = heard
        ratio = Pipe.output.sampleRate / format.sampleRate
    }

    /// On the audio thread.
    func took(_ buffer: AVAudioPCMBuffer) {
        let frames = AVAudioFrameCount(Double(buffer.frameLength) * ratio) + 64
        guard let out = AVAudioPCMBuffer(pcmFormat: Pipe.output, frameCapacity: frames) else { return }
        var isGiven = false
        converter.convert(to: out, error: nil) { _, status in
            status.pointee = isGiven ? .noDataNow : .haveData
            defer { isGiven = true }
            return isGiven ? nil : buffer
        }
        let samples = Array(UnsafeBufferPointer(start: out.int16ChannelData![0], count: Int(out.frameLength)))
        lock.withLock { waiting += samples }
        DispatchQueue.main.async { MainActor.assumeIsolated { self.flush() } }
    }

    @MainActor
    func flush() {
        let samples = lock.withLock {
            defer { waiting = [] }
            return waiting
        }
        if !samples.isEmpty { heard(samples) }
    }
}
