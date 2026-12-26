import CRaEmbed
import Foundation
import ShellProtocol
import Voice

/// Speech models on this Mac, through the Rust library (`ra_speech_*` in ra_embed.h): which one a
/// configuration means, the list the setup shows, their downloads, and the `local` engine with a
/// model in memory. The only code that calls those functions.
@MainActor
final class LocalSpeech {
    /// The app's.
    static let standard = LocalSpeech(folder: AppFile.speechModels.within(AppFile.home))

    /// Where the model files are.
    let folder: URL
    /// Each download under way, by model id.
    private var downloads: [String: Download] = [:]
    /// Those whose download the user stopped: only they begin it again, or the app's next start.
    private var stopped: Set<String> = []
    /// Who hears how each download goes, by a number of their own.
    private var watchers: [Int: (_ id: String, _ step: DownloadStep) -> Void] = [:]
    private var lastWatcher = 0
    /// The engine made last, and the model, language and words it was made with: the next session
    /// with the same gets it, its model in memory already.
    private var made: (key: String, id: String, engine: LocalEngine)?

    init(folder: URL) {
        self.folder = folder
    }

    /// The model the `local` engine runs for `settings`, as the library chooses it.
    struct Choice: Decodable {
        struct Model: Decodable {
            var id: String
            var name: String
            var path: String
            var downloaded: Bool
            /// The language to tell the model when the user set none: for a model that speaks
            /// several and cannot tell which it hears, the first of the user's that it speaks.
            var language: String?
        }

        var languages: [String]
        var model: Model?
        var problem: String?
    }

    /// How a download goes, as the setup's `speech.download` events say it (docs/code/bridge.md).
    enum DownloadStep {
        case downloading(done: Int64, total: Int64)
        /// All of it has come; its SHA-256 is being checked.
        case checking
        case ready(path: String)
        case failed(String)

        /// The event's `data`, without the id.
        var event: [String: Any] {
            switch self {
            case .downloading(let done, let total): ["state": "downloading", "done": done, "total": total]
            case .checking: ["state": "checking"]
            case .ready: ["state": "ready"]
            case .failed(let detail): ["state": "failed", "detail": detail]
            }
        }
    }

    func choice(_ settings: VoiceSettings) -> Choice {
        let section = LocalSpeech.json(settings.localSection)
        let said = ra_speech_choice(section, LocalSpeech.json(Locale.preferredLanguages), folder.path)
        defer { ra_string_free(said) }
        // The library is linked into this app, so its answer is of the shape the app reads.
        return try! JSONDecoder().decode(Choice.self, from: Data(String(cString: said!).utf8))
    }

    /// The setup's `speech.models` answer for `languages` (docs/code/bridge.md): the library's, which of
    /// them are being downloaded, and how much room there is.
    func models(languages: [String]) -> Any {
        let said = ra_speech_models(LocalSpeech.json(languages), folder.path)
        defer { ra_string_free(said) }
        var all = try! JSONSerialization.jsonObject(with: Data(String(cString: said!).utf8)) as! [String: Any]
        let models = all["models"] as! [[String: Any]]
        all["models"] = models.map { model in
            model.merging(["under_way": downloads[model["id"] as! String] != nil]) { $1 }
        }
        all["free_bytes"] = freeBytes ?? NSNull()
        return all
    }

    /// The room where the models go, with what the system would clear away for something the user asked
    /// for; nil when it does not say.
    private var freeBytes: Int64? {
        // The folder may not be there yet, and may be on another disk than the user's own: there the
        // system clears nothing away, and says 0 for that.
        var there = folder
        while !FileManager.default.fileExists(atPath: there.path) { there.deleteLastPathComponent() }
        let values = try? there.resourceValues(forKeys: [
            .volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey,
        ])
        guard let values, let free = values.volumeAvailableCapacity else { return nil }
        return max(values.volumeAvailableCapacityForImportantUsage ?? 0, Int64(free))
    }

    /// The `local` engine of `settings`. Its model is downloaded first when it is not on this Mac,
    /// then loaded in the background; an engine made before for the same settings is given again,
    /// its model in memory already.
    func engine(_ settings: VoiceSettings) -> VoiceEngine {
        let choice = choice(settings)
        guard let model = choice.model else {
            return UnavailableEngine(reason: choice.problem.map { Wording($0) } ?? .words("voice.none_chosen"))
        }
        // A model that cannot tell its languages apart takes English unless it is told another.
        let (language, words) = (settings.language ?? model.language, settings.words)
        let key = [
            model.id, language ?? "", settings.script.rawValue, words.joined(separator: "\n"),
            settings.invented.joined(separator: "\n"),
        ].joined(separator: "\u{0}")
        if let made, made.key == key, !made.engine.failed { return made.engine }
        let engine = LocalEngine(
            name: model.name, prompt: VoicePrompt.text(language: nil, words: words),
            invented: InventedText(adding: settings.invented), script: settings.script
        ) { report in
            let path = try await self.file(of: model) { report(.downloading(done: $0, total: $1)) }
            report(.loading)
            return try await RustSpeechModel.load(path: path, language: language, words: words)
        }
        made = (key, model.id, engine)
        return engine
    }

    /// Makes the engine of the configuration `config` (its bytes) when its voice engine is `local`,
    /// so that its model downloads and loads in the background: at launch, and after the model or
    /// the languages change, so the talk key is ready by the time it is used. A load takes under
    /// half a second (M1 Pro): the engine's Metal kernels come compiled in the app
    /// (scripts/speech-engine.sh). In an app built without them, the first load after an install
    /// compiles them, which takes 23 to 26 s. With `onlyChosen`, while the setup is open, nothing is
    /// fetched before the user has picked a model there: their disk may have no room for it.
    func prepare(config: Data, onlyChosen: Bool = false) {
        guard let settings = try? VoiceSettings(config: config) else { return }
        guard settings.engine == .local else {
            // Another way of voice input, or none: the engine made before, and its model in
            // memory, are let go.
            made = nil
            return
        }
        if onlyChosen, settings.localModel == nil { return }
        _ = engine(settings)
    }

    /// Starts downloading the offered model `id`, or joins its download under way; how it goes
    /// comes to the watchers. Throws `VoiceError` when there is no such model on offer.
    func download(_ id: String) throws {
        stopped.remove(id)
        if downloads[id] == nil { downloads[id] = try Download(id: id, speech: self) }
    }

    /// Stops the download of `id`, if one is under way; what came stays for the next one, which no
    /// engine begins by itself. Its watchers hear that it failed, the engine waiting for it included.
    func cancel(_ id: String) {
        guard let download = downloads.removeValue(forKey: id) else { return }
        stopped.insert(id)
        download.stop()
        downloaded(id, .failed(Wording.words("voice.download_stopped").shown))
    }

    /// `watcher` hears how each download goes, from now until `unwatch` with the number returned.
    func watch(_ watcher: @escaping (_ id: String, _ step: DownloadStep) -> Void) -> Int {
        lastWatcher += 1
        watchers[lastWatcher] = watcher
        return lastWatcher
    }

    func unwatch(_ number: Int) {
        watchers[number] = nil
    }

    /// The model's file: there already, or once its download, under way or started now, is done.
    /// `report` hears the bytes so far and the size. Throws `VoiceError` with the download's words.
    private func file(of model: Choice.Model, report: @escaping (Int64, Int64) -> Void) async throws -> String {
        if model.downloaded { return model.path }
        if stopped.contains(model.id) { throw VoiceError(.words("voice.download_stopped")) }
        try download(model.id)
        return try await withCheckedThrowingContinuation { continuation in
            var number = 0
            number = watch { [weak self] id, step in
                guard id == model.id else { return }
                switch step {
                case .downloading(let done, let total): report(done, total)
                case .checking: break
                case .ready(let path):
                    self?.unwatch(number)
                    continuation.resume(returning: path)
                case .failed(let detail):
                    self?.unwatch(number)
                    continuation.resume(throwing: VoiceError(detail))
                }
            }
        }
    }

    /// What the library said of the download of `id`, for the watchers.
    fileprivate func downloaded(_ id: String, _ step: DownloadStep) {
        switch step {
        case .ready:
            downloads[id] = nil
            // The file of the engine's model has come after its own try for it failed: the engine
            // the session holds loads it, so the talk key works without a new session.
            if let made, made.id == id { made.engine.loadAgain() }
        case .failed: downloads[id] = nil
        case .downloading, .checking: break
        }
        for watcher in watchers.values { watcher(id, step) }
    }

    private static func json(_ value: Any) -> String {
        // Strings, arrays and objects of them always encode.
        String(decoding: try! JSONSerialization.data(withJSONObject: value), as: UTF8.self)
    }
}

/// One model file coming from Hugging Face, through the library.
@MainActor
private final class Download {
    /// Hands the library's steps to the main thread.
    private final class Handler: @unchecked Sendable {
        var onStep: (@MainActor ([String: Any]) -> Void)?
    }

    private var pointer: OpaquePointer?
    private let handler: Unmanaged<Handler>
    /// The last percent told, so that the watchers hear at most a hundred steps.
    private var percent: Int64 = -1

    init(id: String, speech: LocalSpeech) throws {
        handler = Unmanaged.passRetained(Handler())
        pointer = ra_speech_download_start(
            id, speech.folder.path, nil,
            { context, json, length in
                guard let context, let json,
                    let step = try? JSONSerialization.jsonObject(with: Data(bytes: json, count: length)) as? [String: Any]
                else { return }
                let handler = Unmanaged<Handler>.fromOpaque(context).takeUnretainedValue()
                DispatchQueue.main.async { MainActor.assumeIsolated { handler.onStep?(step) } }
            }, handler.toOpaque())
        guard pointer != nil else {
            handler.release()
            throw VoiceError("There is no speech model called \(id) on offer.")
        }
        handler.takeUnretainedValue().onStep = { [weak self, weak speech] step in
            guard let self, let speech else { return }
            switch step["step"] as? String {
            case "progress":
                let done = (step["done"] as? NSNumber)?.int64Value ?? 0
                let total = (step["total"] as? NSNumber)?.int64Value ?? 0
                if done >= total { return speech.downloaded(id, .checking) }
                let percent = done * 100 / max(total, 1)
                guard percent != self.percent else { return }
                self.percent = percent
                speech.downloaded(id, .downloading(done: done, total: total))
            case "done":
                stop()
                speech.downloaded(id, .ready(path: step["path"] as? String ?? ""))
            default:
                stop()
                speech.downloaded(id, .failed(step["detail"] as? String ?? Wording.words("voice.download_failed").shown))
            }
        }
    }

    /// Ends it, under way or over, and frees it: nothing is told after.
    func stop() {
        guard let pointer else { return }
        self.pointer = nil
        ra_speech_download_stop(pointer)
        handler.takeUnretainedValue().onStep = nil
        handler.release()
    }
}

/// A model in memory, through the library: loaded once, writing down one recording at a time on
/// a queue of its own.
private final class RustSpeechModel: LocalSpeechModel, @unchecked Sendable {
    private let pointer: OpaquePointer
    private let queue = DispatchQueue(label: "io.github.realtimeagents.agent.speech", qos: .userInitiated)

    private init(pointer: OpaquePointer) {
        self.pointer = pointer
    }

    deinit {
        // On its own queue: letting the model go waits for what it still writes down and for the
        // GPU, which must not hold up the main thread.
        queue.async { [pointer] in ra_speech_free(pointer) }
    }

    /// Loads the model file at `path`, which takes up to a second; the library goes on warming it
    /// up, and writes down what it is given meanwhile after that. Throws `VoiceError` with the
    /// library's words.
    static func load(path: String, language: String?, words: [String]) async throws -> RustSpeechModel {
        let wordsJSON = String(decoding: try! JSONSerialization.data(withJSONObject: words), as: UTF8.self)
        return try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                var error: UnsafeMutablePointer<CChar>?
                guard let pointer = ra_speech_load(path, language, wordsJSON, &error) else {
                    let reason = error.map { Wording(String(cString: $0)) } ?? .words("voice.did_not_load")
                    ra_string_free(error)
                    return continuation.resume(throwing: VoiceError(reason))
                }
                continuation.resume(returning: RustSpeechModel(pointer: pointer))
            }
        }
    }

    func transcribe(_ samples: [Float]) async throws -> (text: String, language: String) {
        let asked = Asked()
        return try await withTaskCancellationHandler {
            try await ask(samples, asked)
        } onCancel: {
            asked.cancel()
        }
    }

    private func ask(_ samples: [Float], _ asked: Asked) async throws -> (text: String, language: String) {
        try await withCheckedThrowingContinuation { continuation in
            queue.async { [self] in
                // Cancelled while it waited for its turn (Escape, an utterance given up): the model
                // is not asked for what nobody waits for. One it is writing down cannot be stopped.
                if asked.isCancelled { return continuation.resume(throwing: CancellationError()) }
                var error: UnsafeMutablePointer<CChar>?
                let said = samples.withUnsafeBufferPointer {
                    ra_speech_transcribe(pointer, $0.baseAddress, $0.count, &error)
                }
                guard let said else {
                    let reason = error.map { Wording(String(cString: $0)) } ?? .words("voice.wrote_nothing")
                    ra_string_free(error)
                    return continuation.resume(throwing: VoiceError(reason))
                }
                let heard = (try? JSONSerialization.jsonObject(with: Data(String(cString: said).utf8))) as? [String: Any]
                ra_string_free(said)
                continuation.resume(
                    returning: (heard?["text"] as? String ?? "", heard?["language"] as? String ?? ""))
            }
        }
    }
}

/// Whether the one who asked for a recording to be written down still waits for it.
private final class Asked: @unchecked Sendable {
    private let lock = NSLock()
    private var cancelled = false

    var isCancelled: Bool { lock.withLock { cancelled } }

    func cancel() {
        lock.withLock { cancelled = true }
    }
}
