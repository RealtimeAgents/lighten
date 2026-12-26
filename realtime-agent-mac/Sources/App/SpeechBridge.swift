import Foundation
import Shell
import ShellProtocol
import Voice

/// The setup bridge's `speech.*` methods (docs/code/bridge.md), answered with the speech
/// models of this Mac: the list and picks for the chosen languages, their downloads, and
/// `speech.download` events for every download, the engine's own included, while the page is open.
@MainActor
final class SpeechBridge {
    static let methods: Set<String> = ["speech.models", "speech.download", "speech.cancel"]

    private let speech: LocalSpeech
    private var watching: Int?

    /// `send` hands an event to the page.
    init(speech: LocalSpeech, send: @escaping (String) -> Void) {
        self.speech = speech
        watching = speech.watch { id, step in
            var data = step.event
            data["id"] = id
            send(SetupMessage.event("speech.download", data))
        }
    }

    /// The answer to `method`, one of `methods`. Throws `SetupError`.
    func answer(_ method: String, _ params: [String: Any]) throws -> Any {
        switch method {
        case "speech.models":
            guard let languages = params["languages"] as? [String], !languages.isEmpty else {
                throw SetupError(code: "invalid", message: .words("page.pick_language"))
            }
            return speech.models(languages: languages)
        default:
            guard let id = params["id"] as? String, !id.isEmpty else { throw SetupError(code: "invalid", message: "Name a speech model.") }
            if method == "speech.cancel" {
                speech.cancel(id)
            } else {
                do {
                    try speech.download(id)
                } catch {
                    throw SetupError(code: "invalid", message: Wording(error))
                }
            }
            return [String: Any]()
        }
    }

    /// The page is gone: no more events.
    func stop() {
        if let watching { speech.unwatch(watching) }
        watching = nil
    }
}
