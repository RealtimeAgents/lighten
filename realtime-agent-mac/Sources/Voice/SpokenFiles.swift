import AVFoundation

/// A microphone for scripted tests: speech from sound files, and nothing of the room. Each WAV
/// file put into the folder is one hold of the talk key: the key goes down, the file is heard at
/// the pace of speech, the key comes up. The file is deleted once its words are written down, or
/// were refused as a person's can be: what is still in the folder is still to be heard.
///
/// A file is taken as soon as its name ends in `.wav`, so it is written under another name and
/// then renamed.
@MainActor
public final class SpokenFiles: AudioSource {
    /// How much is handed over at a time.
    static let pieceMs = 50
    /// How often the folder is looked at, and whether the words are written down.
    static let lookEveryMs = 20

    /// The talk key goes down (true) or comes up.
    public var press: (Bool) -> Void = { _ in }
    /// Whether no file can be heard now: an utterance is under way or its words are being written
    /// down, or there is no session to hear it.
    public var busy: () -> Bool = { false }

    private let folder: URL
    private let sleep: (_ ms: Int) async -> Void
    private var onSamples: (@MainActor ([Int16]) -> Void)?

    public init(
        folder: URL, sleep: @escaping (_ ms: Int) async -> Void = { try? await Task.sleep(for: .milliseconds($0)) }
    ) {
        self.folder = folder
        self.sleep = sleep
    }

    public func start(onSamples: @escaping @MainActor ([Int16]) -> Void) throws {
        self.onSamples = onSamples
    }

    public func stop() {
        onSamples = nil
    }

    /// Says what comes into the folder, one file after the other, for as long as this exists.
    public func watch() {
        Task { [weak self, sleep] in
            while await self?.sayNext() != nil { await sleep(SpokenFiles.lookEveryMs) }
        }
    }

    /// Says the first file by name, if there is one and it can be heard now: whether it did.
    @discardableResult
    public func sayNext() async -> Bool {
        guard !busy(), let file = waiting() else { return false }
        // One that does not read as sound is taken away unheard: it would stand before all others.
        if let samples = try? SpokenFiles.samples(of: file) { await say(samples) }
        try? FileManager.default.removeItem(at: file)
        return true
    }

    private func waiting() -> URL? {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        return names.filter { $0.hasSuffix(".wav") }.min().map { folder.appendingPathComponent($0) }
    }

    private func say(_ samples: [Int16]) async {
        press(true)
        let piece = VoiceAudio.sampleRate * SpokenFiles.pieceMs / 1000
        var said = 0
        // Closed before the end when the press was refused, the user cancelled or the engine gave up.
        while onSamples != nil, said < samples.count {
            await sleep(SpokenFiles.pieceMs)
            onSamples?(Array(samples[said..<min(said + piece, samples.count)]))
            said += piece
        }
        press(false)
        while busy() { await sleep(SpokenFiles.lookEveryMs) }
    }

    private static func samples(of file: URL) throws -> [Int16] {
        let sound = try AVAudioFile(forReading: file)
        guard sound.length > 0,
            let buffer = AVAudioPCMBuffer(pcmFormat: sound.processingFormat, frameCapacity: AVAudioFrameCount(sound.length))
        else { throw VoiceError("\(file.lastPathComponent) holds no sound.") }
        try sound.read(into: buffer)
        let converter = try SampleConverter(from: sound.processingFormat)
        return try converter.convert(buffer) + converter.finish()
    }
}
