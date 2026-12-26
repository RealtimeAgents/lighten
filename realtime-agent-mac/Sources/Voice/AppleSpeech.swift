import AVFoundation
import ShellProtocol
import Speech

/// The `apple` engine: Apple's speech recognition, on this Mac only. Nothing is downloaded by
/// the app, no key is needed, and the words come while the user still speaks. One language at a
/// time. It needs the user's grant for speech recognition, and the language's recognizer on the
/// device.
public struct AppleSpeech: VoiceEngine {
    private let language: String?
    /// Those the user says they speak, and then the Mac's own.
    let preferred: [String]
    private let script: ChineseScript
    private let words: [String]

    /// `language` is a tag like "zh-CN"; nil takes the first of the user's languages, `spoken` and then
    /// the Mac's preferred ones, that this Mac recognizes on the device. `words` are names the user says
    /// often.
    public init(language: String?, spoken: [String] = [], words: [String]) {
        self.language = language
        script = ChineseScript(told: language, spoken: spoken + Locale.preferredLanguages)
        // A Mac without the recognizer for traditional characters writes simplified ones, which are changed.
        preferred = spoken.flatMap { $0 == "zh-Hant" ? [$0, "zh"] : [$0] } + Locale.preferredLanguages
        self.words = words
    }

    public func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber {
        // Read, never asked for here: the setup and Settings' Voice & Live page ask.
        switch SFSpeechRecognizer.authorizationStatus() {
        case .authorized: break
        case .notDetermined:
            throw VoiceError(.words("apple.not_allowed"))
        default:
            throw VoiceError(.words("apple.switched_off"))
        }
        let chosen = try AppleSpeech.language(
            setting: language, preferred: preferred, onDevice: AppleSpeech.onDevice)
        guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: chosen)), recognizer.isAvailable else {
            throw VoiceError(.words("apple.not_now", ["language": chosen]))
        }
        return Dictation(words: words, onWords: onWords) { [script] request, results in
            recognizer.recognitionTask(with: request) { result, error in
                let text = result.map { script.write($0.bestTranscription.formattedString, in: chosen) }
                results(text, result?.isFinal == true, error)
            }
        }
    }

    /// The recognizer's own name for `language` when this Mac recognizes it on the device, as
    /// "zh-CN" for "zh-Hans-US"; nil when it does not, or knows no such language.
    public static func onDevice(_ language: String) -> String? {
        guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: language)),
            recognizer.supportsOnDeviceRecognition
        else { return nil }
        return recognizer.locale.identifier(.bcp47)
    }

    /// The language to recognize: `setting` when there is one, else the first of `preferred`
    /// that `onDevice` knows, under the name `onDevice` gives it. Throws `VoiceError` when the
    /// device has none of them; a setting is never replaced by another language.
    public static func language(
        setting: String?, preferred: [String], onDevice: (String) -> String?
    ) throws -> String {
        let none = { (language: String) in VoiceError(.words("apple.not_here", ["language": language])) }
        if let setting {
            guard let language = onDevice(setting) else {
                throw none(setting)
            }
            return language
        }
        guard let language = preferred.lazy.compactMap(onDevice).first else {
            throw none(preferred.joined(separator: " or "))
        }
        return language
    }

    /// One utterance at a recognizer: the words so far as it hears them, the final text after the
    /// key comes up.
    public final class Dictation: Transcriber {
        /// After the audio's end the recognizer has this long for its final text.
        public static let patience = 5.0

        private let request = SFSpeechAudioBufferRecognitionRequest()
        private let onWords: @MainActor (String) -> Void
        private var task: SFSpeechRecognitionTask?
        private var words = ""
        private var outcome: Result<String, Error>?
        private var waiting: CheckedContinuation<String, Error>?

        /// `recognize` starts a recognizer on the request and hands it a closure for each of its
        /// results, on any queue: the text so far, whether that is the final text, and the error
        /// that ended the recognition. It returns the recognizer's task, for `cancel`. In the
        /// app the recognizer is Apple's, from `begin`; in a test, a stand-in.
        public init(
            words: [String], onWords: @escaping @MainActor (String) -> Void,
            recognize: (SFSpeechAudioBufferRecognitionRequest, @escaping @Sendable (String?, Bool, Error?) -> Void)
                -> SFSpeechRecognitionTask?
        ) {
            self.onWords = onWords
            request.shouldReportPartialResults = true
            // The recording never leaves this Mac.
            request.requiresOnDeviceRecognition = true
            request.addsPunctuation = true
            request.taskHint = .dictation
            request.contextualStrings = words
            task = recognize(request) { [weak self] text, isFinal, error in
                let failure = error as NSError?
                // In the order they come, whichever queue the recognizer calls on.
                DispatchQueue.main.async {
                    MainActor.assumeIsolated { self?.heard(text, isFinal: isFinal, failure: failure) }
                }
            }
        }

        /// Throws `VoiceError` once the recognizer has failed: the microphone has nothing more
        /// to give it.
        public func append(_ samples: [Int16]) throws {
            if case .failure(let error as VoiceError) = outcome { throw error }
            guard !samples.isEmpty,
                let buffer = AVAudioPCMBuffer(
                    pcmFormat: SampleConverter.output, frameCapacity: AVAudioFrameCount(samples.count))
            else { return }
            buffer.frameLength = AVAudioFrameCount(samples.count)
            // The format has 16-bit samples.
            samples.withUnsafeBufferPointer { buffer.int16ChannelData![0].update(from: $0.baseAddress!, count: samples.count) }
            request.append(buffer)
        }

        public func finish() async throws -> String {
            request.endAudio()
            if let outcome { return try outcome.get() }
            DispatchQueue.main.asyncAfter(deadline: .now() + Dictation.patience) { [weak self] in
                MainActor.assumeIsolated { self?.outOfPatience() }
            }
            return try await withCheckedThrowingContinuation { waiting = $0 }
        }

        public func cancel() {
            task?.cancel()
            end(.failure(CancellationError()))
        }

        /// A recognizer that never says it is done would leave the talk key dead. The words it
        /// had by now are not the text: they may be a guess it was about to correct ("click
        /// Delete" before "click Delete All Drafts"), and the text is acted on.
        private func outOfPatience() {
            guard outcome == nil else { return }
            task?.cancel()
            end(.failure(VoiceError(.words("apple.too_long", ["seconds": Int(Dictation.patience)]))))
        }

        private func heard(_ text: String?, isFinal: Bool, failure: NSError?) {
            guard outcome == nil else { return }
            if let text, !text.isEmpty {
                words = text
                if !isFinal { onWords(text) }
            }
            if isFinal {
                end(.success(words))
            } else if let failure {
                // 1110 of the assistant's errors: no speech in the recording. Words it had guessed
                // at before are not the text, as when patience runs out: the text is acted on.
                if failure.domain == "kAFAssistantErrorDomain", failure.code == 1110 {
                    end(.success(""))
                } else {
                    end(.failure(VoiceError(.words("apple.failed", ["why": failure.localizedDescription]))))
                }
            }
        }

        private func end(_ result: Result<String, Error>) {
            guard outcome == nil else { return }
            outcome = result
            task = nil
            waiting?.resume(with: result)
            waiting = nil
        }
    }
}
