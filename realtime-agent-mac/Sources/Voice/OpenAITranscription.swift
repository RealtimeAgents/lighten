import Foundation
import ShellProtocol

/// The `openai` engine: the recording goes, once and whole when the talk key comes up, to a
/// server with OpenAI's transcription interface (`POST {base}/audio/transcriptions`): OpenAI
/// itself, Groq, or a whisper server on this Mac. It has no words before the end. What a whisper
/// model invents over silence ("Thank you.", "谢谢观看") is no text.
public struct OpenAITranscription: VoiceEngine {
    private let endpoint: URL
    private let key: String?
    private let model: String
    private let language: String?
    private let prompt: String?
    private let invented: InventedText
    private let script: ChineseScript
    private let timeout: TimeInterval

    /// - Parameters:
    ///   - baseURL: the address `/audio/transcriptions` is added to.
    ///   - key: sent as the bearer token; nil for a server that asks for none.
    ///   - language: the language spoken, as a tag like "zh-CN"; its language code is sent. Nil
    ///     leaves it to the model.
    ///   - prompt: words for the model to expect (`VoicePrompt`).
    ///   - timeout: how many seconds the server has to answer.
    public init(
        baseURL: URL, key: String?, model: String, language: String?, prompt: String?,
        invented: InventedText = InventedText(), script: ChineseScript = .simplified, timeout: TimeInterval = 30
    ) {
        endpoint = baseURL.appendingPathComponent("audio/transcriptions")
        self.key = key
        self.model = model
        // The interface takes ISO 639-1: "zh", not "zh-CN".
        self.language = language.flatMap { Locale.Language(identifier: $0).languageCode?.identifier }
        self.prompt = prompt
        self.invented = invented
        self.script = script
        self.timeout = timeout
    }

    public func begin(onWords: @escaping @MainActor (String) -> Void) throws -> Transcriber {
        Recording(engine: self)
    }

    /// The request for a recording: a multipart form with the model, the language and the prompt
    /// when there are any, and the recording as a WAV file.
    private func request(for samples: [Int16]) -> (URLRequest, body: Data) {
        let boundary = "realtime-agent-\(UUID().uuidString)"
        var body = Data()
        func field(_ name: String, _ value: String) {
            body.append(Data("--\(boundary)\r\nContent-Disposition: form-data; name=\"\(name)\"\r\n\r\n\(value)\r\n".utf8))
        }
        field("model", model)
        if let language { field("language", language) }
        if let prompt { field("prompt", prompt) }
        body.append(
            Data(
                ("--\(boundary)\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\n"
                    + "Content-Type: audio/wav\r\n\r\n").utf8))
        body.append(WavFile.data(samples))
        body.append(Data("\r\n--\(boundary)--\r\n".utf8))

        var request = URLRequest(url: endpoint)
        request.httpMethod = "POST"
        request.setValue("multipart/form-data; boundary=\(boundary)", forHTTPHeaderField: "Content-Type")
        if let key { request.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization") }
        return (request, body)
    }

    /// The text in the server's answer, or the reason there is none. No reason holds the key.
    private func text(from data: Data, _ response: URLResponse) throws -> String {
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        switch status {
        case 200..<300:
            guard let answer = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                let text = answer["text"] as? String
            else { throw VoiceError(.words("transcription.no_text", ["status": status])) }
            // A server that echoes the request would put the key into the user's text, and from
            // there into the session's records and the task model's input.
            if let key, text.contains(key) {
                throw VoiceError(.words("transcription.holds_key"))
            }
            return text
        case 300..<400:
            throw VoiceError(.words("transcription.redirect", ["status": status]))
        case 401, 403:
            // Its own words are left out: some servers repeat a part of the key in them.
            throw VoiceError(.words("transcription.key_refused", ["status": status]))
        default:
            var reason = Wording.words("transcription.failed", ["status": status])
            // The form OpenAI and the servers like it give an error in.
            if let answer = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                let error = answer["error"] as? [String: Any], var message = error["message"] as? String
            {
                if let key { message = message.replacingOccurrences(of: key, with: "[key]") }
                reason = .words("transcription.failed_as", ["status": status, "why": String(message.prefix(200))])
            }
            throw VoiceError(reason)
        }
    }

    /// One recording on its way to the server.
    private final class Recording: Transcriber {
        private let engine: OpenAITranscription
        private var samples: [Int16] = []
        private let session: URLSession

        init(engine: OpenAITranscription) {
            self.engine = engine
            // Nothing of a request is kept on disk: no cache, no cookies.
            let configuration = URLSessionConfiguration.ephemeral
            configuration.timeoutIntervalForRequest = engine.timeout
            configuration.timeoutIntervalForResource = engine.timeout
            session = URLSession(configuration: configuration, delegate: NoRedirects(), delegateQueue: nil)
        }

        func append(_ samples: [Int16]) {
            self.samples += samples
        }

        func finish() async throws -> String {
            // A session holds on to its delegate until it is told that it is over.
            defer { session.finishTasksAndInvalidate() }
            // The microphone gave nothing: there is nothing to ask the server about.
            guard !samples.isEmpty else { return "" }
            let (request, body) = engine.request(for: samples)
            let data: Data, response: URLResponse
            do {
                (data, response) = try await session.upload(for: request, from: body)
            } catch let error as URLError where error.code == .timedOut {
                throw VoiceError(.words("transcription.too_late", ["seconds": engine.timeout.formatted()]))
            } catch {
                // The system's words for it: no connection, no such host, cancelled.
                let host = engine.endpoint.host.map { Wording($0) } ?? .words("transcription.server")
                throw VoiceError(.words("transcription.not_reached", ["host": host, "why": error.localizedDescription]))
            }
            let text = try engine.text(from: data, response)
            // A whisper server writes these over a recording of silence.
            return engine.invented.isInvented(text, prompt: engine.prompt) ? "" : engine.script.write(text, in: engine.language)
        }

        func cancel() {
            session.invalidateAndCancel()
        }
    }
}

/// Keeps a session from following redirects: the recording and the key go to the server the
/// configuration names and to no other. The redirect itself becomes the answer.
private final class NoRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}
