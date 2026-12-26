import AVFoundation
import ShellProtocol

/// The Mac's microphone as an `AudioSource`: the system's default input, open from `start` to
/// `stop` and at no other time. When it changes meanwhile, as with headphones that are put on, the
/// one in use then is opened in its place, as Live does (`DeviceLiveAudio`). What it captures exists
/// only in memory, on its way to `onSamples`.
@MainActor
public final class MicrophoneSource: AudioSource {
    private var engine: AVAudioEngine?
    /// Counts the engines: what one says that is gone is told apart by it.
    private var opened = 0
    private var pipe: Pipe?
    private var observer: NSObjectProtocol?
    private var onSamples: (@MainActor ([Int16]) -> Void)?
    public var onChange: (@MainActor (AudioChange) -> Void)?

    public init() {}

    public func start(onSamples: @escaping @MainActor ([Int16]) -> Void) throws {
        // Read, never asked for here: without the grant the system would hand over silence.
        guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else {
            throw VoiceError(.words("sound.not_allowed"))
        }
        try open(onSamples)
        self.onSamples = onSamples
    }

    private func open(_ onSamples: @escaping @MainActor ([Int16]) -> Void) throws {
        // A new engine each time: it takes the input device and its format as they are now.
        let engine = try MicrophoneEngine.make()
        let input = engine.inputNode
        // The hardware's format, not the node's output format: with the input at 48 kHz and the
        // output device at 44.1 kHz the latter can carry 44.1 kHz, and a tap in it raises an
        // Objective-C exception that ends the app. The converter resamples.
        let format = input.inputFormat(forBus: 0)
        let pipe = Pipe(converter: try SampleConverter(from: format), deliver: onSamples)
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in pipe.captured(buffer) }
        // The engine stops by itself when the microphone comes, goes or changes its format, and says so on a
        // queue of its own, which must be left before the engine is let go of: that waits for it.
        opened += 1
        let opened = opened
        let observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
        ) { [weak self] _ in
            DispatchQueue.main.async { [weak self] in
                MainActor.assumeIsolated { self?.devicesChanged(from: opened) }
            }
        }
        do {
            try engine.start()
        } catch {
            NotificationCenter.default.removeObserver(observer)
            input.removeTap(onBus: 0)
            throw VoiceError(.words("sound.not_started", ["why": error.localizedDescription]))
        }
        self.engine = engine
        self.pipe = pipe
        self.observer = observer
    }

    public func stop() {
        // It stopped by itself, and the word of that is still on its way.
        let isOver = engine?.isRunning == false
        onSamples = nil
        close()
        if isOver { onChange?(.ended(.words("sound.changed_say_again"))) }
    }

    private func close() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        guard let engine, let pipe else { return }
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        pipe.end()
        self.engine = nil
        self.pipe = nil
    }

    /// The microphone is no longer what it was when the engine of this number was made.
    private func devicesChanged(from opened: Int) {
        guard opened == self.opened, engine != nil else { return }
        close()
        // What it still held was delivered, and the utterance may have ended with that.
        guard let onSamples else { return }
        do {
            try open(onSamples)
        } catch {
            self.onSamples = nil
            onChange?(.ended(.words("sound.changed_talk_failed", ["why": Wording(error)])))
            return
        }
        onChange?(.goesOn)
    }
}

/// From the audio thread, which converts, to the main thread, which delivers, in order.
private final class Pipe: @unchecked Sendable {
    private let deliver: @MainActor ([Int16]) -> Void
    private let lock = NSLock()
    /// Nil once the stream has ended.
    private var converter: SampleConverter?
    private var pending: [Int16] = []

    init(converter: SampleConverter, deliver: @escaping @MainActor ([Int16]) -> Void) {
        self.converter = converter
        self.deliver = deliver
    }

    /// On the audio thread.
    func captured(_ buffer: AVAudioPCMBuffer) {
        lock.withLock {
            // A buffer that does not convert is left out; with one format for the whole stream
            // the converter has no reason to refuse one.
            guard let samples = try? converter?.convert(buffer) else { return }
            pending += samples
        }
        DispatchQueue.main.async { MainActor.assumeIsolated { self.flush() } }
    }

    /// Delivers what is pending and what the converter still holds; nothing is delivered after.
    @MainActor
    func end() {
        lock.withLock {
            pending += (try? converter?.finish()) ?? []
            converter = nil
        }
        flush()
    }

    @MainActor
    private func flush() {
        let samples = lock.withLock {
            defer { pending = [] }
            return pending
        }
        if !samples.isEmpty { deliver(samples) }
    }
}
