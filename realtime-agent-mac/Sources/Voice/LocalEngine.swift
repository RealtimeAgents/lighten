import Foundation
import ShellProtocol

/// A speech model in memory: what the engine asks of the model, and what a test stands in for.
public protocol LocalSpeechModel: Sendable {
    /// The text of a recording, and the language it is in: the one the model was told to write
    /// down, as it was told ("zh-CN"), or else the one it heard ("zh"); "" when it cannot tell.
    /// The recording is mono samples at `VoiceAudio.sampleRate`, each from -1 to 1.
    func transcribe(_ samples: [Float]) async throws -> (text: String, language: String)
}

/// The `local` engine: a speech model of the catalog (Whisper, Cohere Transcribe, Qwen3-ASR and
/// the others), run on this Mac. The model is downloaded when it is not here yet, then loaded
/// once, in the background, from when the engine is made, and kept. Until the model is in memory
/// the talk key is answered in words (how much has downloaded, or that it is loading) and nothing
/// is recorded.
///
/// While the key is down, the speech up to each pause goes to the model as a piece of its own,
/// and the words so far are reported as each piece is written down; when the key comes up only
/// the speech after the last piece is left, and the model is asked once at most. Silence after
/// the last piece is not written down at all. What a model invents over silence ("Thank you.",
/// "谢谢观看") is dropped. Chinese comes out in the characters the user reads (`ChineseScript`).
/// Nothing leaves the Mac but the download of the model.
@MainActor
public final class LocalEngine: VoiceEngine {
    /// How far getting the model ready is, as the loading reports it.
    public enum Preparation: Equatable, Sendable {
        /// Its file is coming: this many bytes of so many.
        case downloading(done: Int64, total: Int64)
        /// Its file is here and it is being loaded.
        case loading
    }

    private let name: String
    private let load: @Sendable (_ report: @escaping @Sendable (Preparation) -> Void) async throws -> any LocalSpeechModel
    private var loading: Task<any LocalSpeechModel, Error>
    private let prompt: String?
    private let invented: InventedText
    private let script: ChineseScript
    private var model: (any LocalSpeechModel)?
    private var preparation = Preparation.loading
    /// Why there is no model, once loading has failed.
    private var failure: VoiceError?

    /// Starts getting the model ready with `load`, off the main thread; `load` reports how far it
    /// is through the function it is given. `name` is the model's, for the words the talk key is
    /// answered with; `prompt` the words the model is given as a hint, for telling them apart from
    /// the text when the model repeats them back.
    public init(
        name: String, prompt: String?, invented: InventedText = InventedText(), script: ChineseScript = .simplified,
        loading load: @escaping @Sendable (_ report: @escaping @Sendable (Preparation) -> Void) async throws
            -> any LocalSpeechModel
    ) {
        self.name = name
        self.prompt = prompt
        self.invented = invented
        self.script = script
        self.load = load
        let reporter = Reporter()
        loading = Task.detached(priority: .userInitiated) { try await load { reporter.report($0) } }
        reporter.deliver { [weak self] preparation in
            Task { @MainActor in self?.preparation = preparation }
        }
        Task { [weak self] in try? await self?.ready() }
    }

    /// Gets the model ready again after that failed: its file has come since (the user started
    /// its download again). Does nothing for an engine that has not failed.
    public func loadAgain() {
        guard failure != nil else { return }
        failure = nil
        preparation = .loading
        let reporter = Reporter()
        loading = Task.detached(priority: .userInitiated) { [load] in try await load { reporter.report($0) } }
        reporter.deliver { [weak self] preparation in
            Task { @MainActor in self?.preparation = preparation }
        }
        Task { [weak self] in try? await self?.ready() }
    }

    /// Whether getting the model ready failed: the engine will not run.
    public var failed: Bool { failure != nil }

    /// Returns once the model is in memory, from when `begin` works; throws `VoiceError` with the
    /// reason when it did not get there.
    public func ready() async throws {
        let awaited = loading
        do {
            model = try await awaited.value
        } catch {
            let failure = VoiceError(.words("voice.not_ready", ["name": name, "why": LocalEngine.reason(error)]))
            // Of a load that was begun again meanwhile it says nothing.
            if awaited == loading { self.failure = failure }
            throw failure
        }
    }

    public func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber {
        if let failure { throw failure }
        guard let model else {
            switch preparation {
            case .downloading(let done, let total):
                throw VoiceError(
                    .words("voice.downloading", ["name": name, "done": Self.size(done), "total": Self.size(total)]))
            case .loading:
                throw VoiceError(.words("voice.loading_first", ["name": name]))
            }
        }
        return Recording(model: model, prompt: prompt, invented: invented, script: script, onWords: onWords)
    }

    /// An error's own words: a `VoiceError`'s reason, the system's description of others.
    private static func reason(_ error: Error) -> Wording {
        (error as? VoiceError)?.wording ?? Wording(error.localizedDescription)
    }

    /// Bytes as the menu and the talk key show them: "312 MB", "2.4 GB".
    nonisolated public static func size(_ bytes: Int64) -> String {
        let megabytes = Double(bytes) / 1e6
        return megabytes >= 1000 ? String(format: "%.1f GB", megabytes / 1000) : String(format: "%.0f MB", megabytes)
    }

    /// The pieces' texts as one. Each piece ended in a pause, which a model writes as a comma
    /// inside a recording but leaves out at the end of one: a piece that ends without
    /// punctuation gets a comma. Chinese and Japanese run on into what is next to them, other
    /// words take a space between them.
    private static func joined(_ texts: [String]) -> String {
        func isWide(_ character: Character) -> Bool {
            character.unicodeScalars.contains {
                // Ideographs, CJK punctuation and kana, full-width forms.
                $0.properties.isIdeographic || (0x3000...0x30FF).contains($0.value)
                    || (0xFF00...0xFFEF).contains($0.value)
            }
        }
        return texts.reduce("") { text, next in
            guard var last = text.last, let first = next.first else { return text + next }
            var text = text
            if !last.isPunctuation {
                // The comma whisper writes in Chinese: "打开Safari,然后搜索".
                text += ","
                last = ","
            }
            return text + (isWide(last) || isWide(first) ? "" : " ") + next
        }
    }

    /// One recording, written down in pieces.
    private final class Recording: Transcriber {
        private let model: any LocalSpeechModel
        private let prompt: String?
        private let invented: InventedText
        private let script: ChineseScript
        private let onWords: @MainActor (String) -> Void
        private var samples: [Float] = []
        private var levels = Levels()
        /// The samples before this index are written down, as `texts`.
        private var written = 0
        /// Where the last piece given to the model ended, whether its text was kept or not.
        private var tried = 0
        private var texts: [String] = []
        /// The model at work on a piece, while the key is down, and where that piece ends.
        private var piece: (task: Task<Void, Never>, end: Int)?
        /// The model at work on what is left, after the key came up.
        private var rest: Task<(text: String, language: String), Error>?
        /// Why a piece was not written down: the utterance is over.
        private var failure: VoiceError?
        private var finishing = false
        private var cancelled = false

        init(
            model: any LocalSpeechModel, prompt: String?, invented: InventedText, script: ChineseScript,
            onWords: @escaping @MainActor (String) -> Void
        ) {
            self.model = model
            self.prompt = prompt
            self.invented = invented
            self.script = script
            self.onWords = onWords
        }

        func append(_ samples: [Int16]) throws {
            if let failure { throw failure }
            self.samples += samples.map { Float($0) / 32768 }
            levels.add(upTo: self.samples)
            writeDownAPiece()
        }

        func finish() async throws -> String {
            finishing = true
            let quiet = Levels.quiet(loudest: Levels.loudest(samples))
            if let piece {
                // Each time the model is asked it spends a fixed time on the audio however short
                // (about a second with WhisperKit on an M1 Pro): rather than wait for the piece and then
                // ask again for what follows it, what follows the last piece written down goes
                // in one question, unless only silence follows the piece under way.
                if Levels.loudest(samples[piece.end...]) > quiet { piece.task.cancel() }
                await piece.task.value
            }
            if let failure { throw failure }
            // Cancelled while the piece was being written down: nothing more goes to the model.
            if cancelled { throw CancellationError() }
            let left = Array(samples[written...])
            // Only silence after the last piece, or no audio at all: nothing to ask the model.
            if Levels.loudest(left) > quiet {
                let rest = Task { [model] in try await model.transcribe(left) }
                self.rest = rest
                do {
                    add(try await rest.value)
                } catch {
                    throw VoiceError(.words("voice.not_written", ["why": LocalEngine.reason(error)]))
                }
            }
            return LocalEngine.joined(texts)
        }

        func cancel() {
            cancelled = true
            piece?.task.cancel()
            rest?.cancel()
        }

        /// Gives the model the speech up to the next pause, when there is one and the model is
        /// not at work on a piece already.
        private func writeDownAPiece() {
            guard piece == nil, !finishing, !cancelled, failure == nil,
                let end = levels.pause(from: written, endingAfter: tried)
            else { return }
            tried = end
            let speech = Array(samples[written..<end])
            let task = Task { [weak self, model] in
                let heard: Result<(text: String, language: String), Error>
                do {
                    heard = .success(try await model.transcribe(speech))
                } catch {
                    heard = .failure(error)
                }
                self?.wroteDown(heard, upTo: end)
            }
            piece = (task, end)
        }

        private func wroteDown(_ heard: Result<(text: String, language: String), Error>, upTo end: Int) {
            piece = nil
            // Cancelled, or given up for one question about all that is left after the key came up.
            guard !cancelled, !Task.isCancelled else { return }
            switch heard {
            case .success(let heard):
                // A piece of speech that gave no text, or one the model invents over silence, was
                // misheard without what came before it or after it: it goes to the model again
                // with the next piece.
                if add(heard) {
                    written = end
                    onWords(LocalEngine.joined(texts))
                }
                writeDownAPiece()
            case .failure(let error):
                failure = VoiceError(.words("voice.not_written", ["why": LocalEngine.reason(error)]))
            }
        }

        /// Keeps the text of a piece, unless it is empty or invented; returns whether it kept it.
        @discardableResult
        private func add(_ heard: (text: String, language: String)) -> Bool {
            let text = script.write(heard.text, in: heard.language)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty, !invented.isInvented(text, prompt: prompt) else { return false }
            texts.append(text)
            return true
        }
    }
}

/// How loud a recording is, 20 ms at a time, and where it pauses.
private struct Levels {
    static let frame = VoiceAudio.sampleRate / 50
    /// A pause is at least this many frames, each quiet: 200 ms, longer than the gaps between
    /// words, and as long as the shortest pause at a comma of the system's synthesized voices.
    static let pauseFrames = 10
    /// A piece is at least this many frames, a second: less leaves the model too little to go on.
    static let shortestPieceFrames = 50

    /// The root mean square of each whole frame so far.
    private(set) var rms: [Float] = []

    mutating func add(upTo samples: [Float]) {
        while (rms.count + 1) * Levels.frame <= samples.count {
            rms.append(Levels.loudest(samples[rms.count * Levels.frame..<(rms.count + 1) * Levels.frame]))
        }
    }

    /// The level at and under which a frame is quiet: 30 dB under the loudest. Speech that soft
    /// is not left out as silence; a room's hum, under it, is.
    static func quiet(loudest: Float) -> Float {
        loudest * 0.0316
    }

    /// Where the piece from `start` ends, as a sample index: inside the first pause that ends
    /// the piece after `tried`, begins at least a second after `start`, and has speech before it.
    /// Nil when there is none yet.
    func pause(from start: Int, endingAfter tried: Int) -> Int? {
        let quiet = Levels.quiet(loudest: rms.max() ?? 0)
        let first = start / Levels.frame
        var spoke = false
        var run = 0
        for index in first..<rms.count {
            if rms[index] <= quiet {
                run += 1
            } else {
                spoke = true
                run = 0
            }
            let pauseStart = index + 1 - run
            // Halfway into the pause: the last sound of the piece is not cut short.
            let end = (pauseStart + run / 2) * Levels.frame
            if run == Levels.pauseFrames, spoke, pauseStart - first >= Levels.shortestPieceFrames, end > tried {
                return end
            }
        }
        return nil
    }

    /// The root mean square of the loudest 20 ms of `samples`, the last and shorter part included.
    static func loudest<S: RandomAccessCollection>(_ samples: S) -> Float where S.Element == Float, S.Index == Int {
        var loudest: Float = 0
        var start = samples.startIndex
        while start < samples.endIndex {
            let end = min(start + frame, samples.endIndex)
            let squares = samples[start..<end].reduce(Float(0)) { $0 + $1 * $1 }
            loudest = max(loudest, (squares / Float(end - start)).squareRoot())
            start = end
        }
        return loudest
    }
}

/// Hands the loading's reports to the engine, which can take them only once it is made, after
/// the loading has started.
private final class Reporter: @unchecked Sendable {
    private let lock = NSLock()
    private var target: (@Sendable (LocalEngine.Preparation) -> Void)?
    /// The last report that came before there was anywhere to deliver it.
    private var early: LocalEngine.Preparation?

    func deliver(to deliver: @escaping @Sendable (LocalEngine.Preparation) -> Void) {
        let early = lock.withLock {
            target = deliver
            return self.early
        }
        if let early { deliver(early) }
    }

    func report(_ preparation: LocalEngine.Preparation) {
        let target = lock.withLock {
            if self.target == nil { early = preparation }
            return self.target
        }
        target?(preparation)
    }
}
