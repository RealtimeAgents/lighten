import Foundation
import Shell
import ShellProtocol
import Voice

/// The setup's "Say a few words" (`voice.try` and `voice.heard`, docs/code/bridge.md): the
/// microphone is open, how loud it is goes to the page as it comes, and at the end the words, where a
/// recogniser is there to write them. No session runs beside the setup, so nothing else hears it.
@MainActor
final class TryVoice {
    private let configuration: Configuration
    /// Hands one message to the page.
    private let send: (String) -> Void
    private var voice: VoiceInput?

    init(configuration: Configuration, send: @escaping (String) -> Void) {
        self.configuration = configuration
        self.send = send
    }

    /// `{"on": true, "words": true}` begins; `{"on": false}` ends it and has the words written.
    /// Without `words` the microphone alone is tried.
    func answer(_ params: [String: Any]) throws -> Any {
        guard params["on"] as? Bool == true else {
            voice?.finish()
            return [String: Any]()
        }
        voice?.cancel()
        var engine: VoiceEngine = HearsOnly()
        if params["words"] as? Bool == true {
            // With the key of an engine that needs one.
            let config = try configuration.pages.config(withKeys: true).data
            engine = VoiceSettings.engine(
                config: config, environment: { getenv($0).map { String(cString: $0) } }, local: LocalSpeech.standard.engine)
        }
        let voice = VoiceInput(engine: engine, source: MicrophoneSource(), now: { uptimeNs() / 1000 }) { [weak self] in
            self?.heard($0)
        }
        self.voice = voice
        voice.start()
        return [String: Any]()
    }

    /// The page is gone: the microphone is closed.
    func stop() {
        voice?.cancel()
        voice = nil
    }

    private func heard(_ event: VoiceEvent) {
        let data: [String: Any]
        switch event {
        case .level(let level): data = ["state": "level", "level": level]
        case .words(let text): data = ["state": "words", "text": text]
        case .text(let text): data = ["state": "text", "text": text]
        case .nothingHeard, .cancelled: data = ["state": "nothing"]
        case .failed(let why): data = ["state": "failed", "detail": why.shown]
        case .listening, .devicesChanged: return
        }
        send(SetupMessage.event("voice.heard", data))
    }
}

/// Takes what is said and writes nothing down: for trying the microphone alone.
private struct HearsOnly: VoiceEngine {
    func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber { Nothing() }

    private final class Nothing: Transcriber {
        func append(_ samples: [Int16]) throws {}
        func finish() async throws -> String { "" }
        func cancel() {}
    }
}
