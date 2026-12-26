import Foundation
import ShellProtocol
import WhisperKit

/// A whisper model in memory: what the engine asks of WhisperKit, and what a test stands in for.
public protocol WhisperModel: Sendable {
    /// The text of a recording, and the language it is in: the one the model was told to write
    /// down, as it was told ("zh-CN"), or else the one it heard ("zh"). The recording is mono
    /// samples at `VoiceAudio.sampleRate`, each from -1 to 1.
    func transcribe(_ samples: [Float]) async throws -> (text: String, language: String)
}

/// The `whisper` engine: OpenAI's whisper model, run on this Mac by WhisperKit. The model is
/// loaded once, in the background, from when the engine is made, and kept. The first time a
/// model is loaded on a Mac the system compiles it for the Neural Engine, which takes minutes;
/// after that, seconds. Until the model is in memory the talk key is answered in words and
/// nothing is recorded.
///
/// While the key is down, the speech up to each pause goes to the model as a piece of its own,
/// and the words so far are reported as each piece is written down; when the key comes up only
/// the speech after the last piece is left, and the model is asked once at most. Silence after
/// the last piece is not written down at all. What the model invents over silence ("Thank
/// you.", "谢谢观看") is dropped. Chinese comes out in the characters the user reads
/// (`ChineseScript`). Nothing leaves the Mac.
@MainActor
public final class WhisperEngine: VoiceEngine {
    private let loading: Task<any WhisperModel, Error>
    private let prompt: String?
    private let invented: InventedText
    private let script: ChineseScript
    private var model: (any WhisperModel)?
    /// Why there is no model, once loading has failed.
    private var failure: VoiceError?

    /// Starts loading the model `loading` gives, off the main thread. `prompt` is the one the
    /// model is given, for telling it apart from the text when the model repeats it back.
    public init(
        prompt: String?, invented: InventedText = InventedText(), script: ChineseScript = .simplified,
        loading load: @escaping @Sendable () async throws -> any WhisperModel
    ) {
        self.prompt = prompt
        self.invented = invented
        self.script = script
        loading = Task.detached(priority: .userInitiated) { try await load() }
        Task { [weak self] in try? await self?.ready() }
    }

    /// Starts loading the model in `folder`: one of WhisperKit's Core ML models, with its
    /// tokenizer's files beside the model's.
    /// - Parameters:
    ///   - language: the language spoken, as a tag like "zh-CN". Nil leaves it to the model,
    ///     which hears it anew in every piece of a recording.
    ///   - prompt: words for the model to expect (`VoicePrompt`). Each of its tokens adds about
    ///     20 ms to every piece (measured on an M1 Pro).
    /// - Throws: `VoiceError` naming what it looked for, when the folder or the tokenizer is not
    ///   there. Nothing is loaded then.
    public convenience init(
        folder: URL, language: String?, prompt: String?, invented: InventedText = InventedText(),
        script: ChineseScript = .simplified
    ) throws {
        guard FileManager.default.fileExists(atPath: folder.path) else {
            throw VoiceError(.words("whisper.not_here", ["folder": folder.path]))
        }
        // Without it WhisperKit would fetch the tokenizer from Hugging Face.
        let tokenizer = folder.appendingPathComponent("tokenizer.json")
        guard FileManager.default.fileExists(atPath: tokenizer.path) else {
            throw VoiceError(.words("whisper.no_tokenizer", ["file": tokenizer.path]))
        }
        self.init(prompt: prompt, invented: invented, script: script) {
            try await WhisperKitModel(folder: folder, language: language, prompt: prompt)
        }
    }

    /// Returns once the model is in memory, from when `begin` works; throws `VoiceError` with the
    /// reason when it did not load.
    public func ready() async throws {
        do {
            model = try await loading.value
        } catch {
            let failure = VoiceError(.words("whisper.not_loaded", ["why": error.localizedDescription]))
            self.failure = failure
            throw failure
        }
    }

    public func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber {
        if let failure { throw failure }
        guard let model else {
            throw VoiceError(.words("whisper.preparing"))
        }
        return Recording(model: model, prompt: prompt, invented: invented, script: script, onWords: onWords)
    }

    /// The pieces' texts as one. Each piece ended in a pause, which whisper writes as a comma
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
                // The comma whisper itself writes in Chinese: "打开Safari,然后搜索".
                text += ","
                last = ","
            }
            return text + (isWide(last) || isWide(first) ? "" : " ") + next
        }
    }

    /// One recording, written down in pieces.
    private final class Recording: Transcriber {
        private let model: any WhisperModel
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
            model: any WhisperModel, prompt: String?, invented: InventedText, script: ChineseScript,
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
                // Each time the model is asked it first spends about a second on the audio,
                // however short (measured on an M1 Pro): rather than wait for the piece and then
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
                    throw VoiceError(.words("whisper.not_written", ["why": error.localizedDescription]))
                }
            }
            return WhisperEngine.joined(texts)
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
                    onWords(WhisperEngine.joined(texts))
                }
                writeDownAPiece()
            case .failure(let error):
                failure = VoiceError(.words("whisper.not_written", ["why": error.localizedDescription]))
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

/// WhisperKit with a model in memory, and what it decodes every recording with.
private struct WhisperKitModel: WhisperModel, @unchecked Sendable {
    // Not `Sendable` by its declaration; WhisperKit itself runs several transcriptions on one of
    // these at a time (`transcribeWithOptions`).
    private let kit: WhisperKit
    private let language: String?
    private let options: DecodingOptions

    init(folder: URL, language: String?, prompt: String?) async throws {
        // Nothing is fetched: the model and the tokenizer are read from the folder. Without
        // `tokenizerFolder`, WhisperKit would look for the tokenizer in ~/Documents first. The
        // compute units are WhisperKit's own for this Mac: the Neural Engine for the encoder and
        // the decoder, which is what makes a sentence take a second or two.
        kit = try await WhisperKit(
            WhisperKitConfig(modelFolder: folder.path, tokenizerFolder: folder, verbose: false, download: false))
        self.language = language
        // whisper takes ISO 639-1: "zh", not "zh-CN".
        let code = language.flatMap { Locale.Language(identifier: $0).languageCode?.identifier }
        var options = DecodingOptions(
            language: code, detectLanguage: code == nil, skipSpecialTokens: true, withoutTimestamps: true)
        // WhisperKit leaves the last second of a recording out by default, and so all of one
        // shorter than a second: the word after the last pause can be that short.
        options.windowClipTime = 0
        if let prompt {
            guard let tokenizer = kit.tokenizer else { throw WhisperError.tokenizerUnavailable() }
            // WhisperKit takes a prompt with a space before it and with none of its special tokens.
            options.promptTokens = tokenizer.encode(text: " " + prompt)
                .filter { $0 < tokenizer.specialTokens.specialTokenBegin }
        }
        self.options = options
        // The first pass after loading takes 0.3 to 0.7 s longer than those after it (measured
        // on an M1 Pro), so it is made here and not over the first thing the user says: over
        // two seconds of a quiet tone, since silence is not decoded at all, and a few tokens long.
        var first = options
        first.sampleLength = 8
        let tone = (0..<2 * VoiceAudio.sampleRate).map {
            Float(0.05 * sin(2 * Double.pi * 220 * Double($0) / Double(VoiceAudio.sampleRate)))
        }
        _ = try await kit.transcribe(audioArray: tone, decodeOptions: first)
    }

    func transcribe(_ samples: [Float]) async throws -> (text: String, language: String) {
        let results = try await kit.transcribe(audioArray: samples, decodeOptions: options)
        return (results.map(\.text).joined(separator: " "), language ?? results.first?.language ?? "")
    }
}
