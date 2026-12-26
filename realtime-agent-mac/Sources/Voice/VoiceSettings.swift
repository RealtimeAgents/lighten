import Foundation
import ShellProtocol

/// What a press of Talk does, of her bubble or of the talk hot key (`voice.talk`).
public enum TalkMode: String, CaseIterable, Sendable {
    /// Held, it listens while it is held; tapped, it goes on listening until the next press.
    case holdOrTap = "hold_or_tap"
    /// It listens while it is held.
    case hold
    /// It listens from one press to the next.
    case tap
}

/// The `voice` section of the app's config.json: which engine turns speech into text, and what
/// it is told.
public struct VoiceSettings: Equatable, Sendable {
    public enum Engine: String, Sendable, CaseIterable {
        /// Apple's speech recognition, on this Mac.
        case apple
        /// A server with OpenAI's transcription interface.
        case openai
        /// OpenAI's whisper model, on this Mac's Neural Engine through WhisperKit.
        case whisper
        /// A speech model of the catalog, on this Mac through transcribe.cpp (`LocalEngine`): the
        /// engine of a file that names none.
        case local
        /// The talk key takes no speech.
        case off
    }

    /// The server of the `openai` engine.
    public struct OpenAI: Equatable, Sendable {
        /// The address `/audio/transcriptions` is added to. OpenAI's own unless set.
        public var baseURL = URL(string: "https://api.openai.com/v1")!
        /// The environment variable that holds the key. `OPENAI_API_KEY` for OpenAI's own server;
        /// for another server nil unless set, and then no key is sent.
        public var apiKeyEnv: String? = "OPENAI_API_KEY"
        public var model = "gpt-4o-mini-transcribe"
    }

    /// The model of the `whisper` engine.
    public struct Whisper: Equatable, Sendable {
        /// One of WhisperKit's Core ML models (huggingface.co/argmaxinc/whisperkit-coreml), by the
        /// name of its folder there without the `openai_whisper-` in front.
        public var model = "large-v3-v20240930_626MB"

        /// Where the model's files are read from: `openai_whisper-<model>` among the app's speech models.
        public var folder: URL {
            AppFile.speechModels.within(AppFile.home).appendingPathComponent("openai_whisper-\(model)")
        }
    }

    /// Live mode's settings that only the shell reads (`voice.live`).
    public struct Live: Equatable, Sendable {
        /// The model's voice is played; off, its words are only shown.
        public var speak = true

        public init() {}
    }

    public var engine = Engine.local
    public var talk = TalkMode.holdOrTap
    /// The language spoken, as a tag like "zh-CN". Nil: the `apple` engine takes the first of the
    /// user's languages it has on this Mac, the `openai`, `whisper` and `local` engines leave it
    /// to the model.
    public var language: String?
    /// The languages the user speaks, which the `local` engine's model is picked for; empty for
    /// the Mac's preferred languages with English. "zh-Hant" is Chinese that is written in traditional
    /// characters, "zh" in simplified ones.
    public var languages: [String] = []
    public var openai = OpenAI()
    public var whisper = Whisper()
    /// The `local` engine's model: one of the catalog's by its id (`voice.local.model`); nil for
    /// the Recommended pick for `languages`.
    public var localModel: String?
    /// Names the user says often, for the engine to expect.
    public var words: [String] = []
    /// More texts the user's speech model writes when nobody spoke (`InventedText`).
    public var invented: [String] = []
    public var live = Live()

    /// The settings when the file has no `voice` section.
    public init() {}

    /// Reads the section from the file's bytes; fields left out keep their defaults. Throws
    /// `VoiceError` naming the field for one this type does not know or of the wrong kind.
    public init(config: Data) throws {
        guard let root = try? JSONSerialization.jsonObject(with: config) as? [String: Any] else {
            throw VoiceError(.words("file.no_object"))
        }
        guard let section = root["voice"] else { return }
        let voice = try Fields(section, at: "voice")
        if let name: String = try voice.take("engine") {
            guard let engine = Engine(rawValue: name) else {
                let known = Engine.allCases.map(\.rawValue).joined(separator: ", ")
                throw VoiceError(.words("file.one_of", ["setting": "voice.engine", "value": name, "known": known]))
            }
            self.engine = engine
        }
        if let name: String = try voice.take("talk") {
            guard let mode = TalkMode(rawValue: name) else {
                let known = TalkMode.allCases.map(\.rawValue).joined(separator: ", ")
                throw VoiceError(.words("file.one_of", ["setting": "voice.talk", "value": name, "known": known]))
            }
            talk = mode
        }
        language = try voice.take("language")
        if let languages: [String] = try voice.take("languages") { self.languages = languages }
        if let words: [String] = try voice.take("words") { self.words = words }
        if let invented: [String] = try voice.take("invented") { self.invented = invented }
        if let section: Any = try voice.take("openai") {
            let server = try Fields(section, at: "voice.openai")
            let address: String? = try server.take("base_url")
            if let address {
                guard let url = URL(string: address), url.host != nil, ["http", "https"].contains(url.scheme) else {
                    throw VoiceError(.words("file.no_address", ["setting": "voice.openai.base_url"]))
                }
                openai.baseURL = url
                // The key of OpenAI's own server is not for another one.
                openai.apiKeyEnv = nil
            }
            if let variable: String = try server.take("api_key_env") { openai.apiKeyEnv = variable }
            if let model: String = try server.take("model") { openai.model = model }
            try server.end()
        }
        if let section: Any = try voice.take("local") {
            let fields = try Fields(section, at: "voice.local")
            localModel = try fields.take("model")
            try fields.end()
        }
        if let section: Any = try voice.take("whisper") {
            let fields = try Fields(section, at: "voice.whisper")
            if let model: String = try fields.take("model") { whisper.model = model }
            try fields.end()
        }
        if let section: Any = try voice.take("live") {
            let fields = try Fields(section, at: "voice.live")
            // Whom the user said yes to: `Pages.Config.agreed` of the shell.
            let _: Any? = try fields.take("consent")
            if let speak: Bool = try fields.take("speak") { live.speak = speak }
            try fields.end()
        }
        try voice.end()
    }

    /// What the Rust library chooses the `local` engine's model by (`ra_speech_choice`):
    /// `languages` and the model named.
    public var localSection: [String: Any] {
        var section: [String: Any] = ["languages": languages]
        if let localModel { section["local"] = ["model": localModel] }
        return section
    }

    /// Which characters Chinese is written in.
    public var script: ChineseScript {
        ChineseScript(told: language, spoken: languages.isEmpty ? Locale.preferredLanguages : languages)
    }

    /// The environment variable the engine in use reads its key from; nil when it needs none.
    public var keyVariable: String? {
        engine == .openai ? openai.apiKeyEnv : nil
    }

    /// The engine of the `voice` section of `config`. `environment` gives a variable's value, for
    /// the key; `local` gives the `local` engine for the settings (the app's, through the Rust
    /// library). A section that does not read, an engine switched off, a key that is not there and
    /// a whisper model that is not on this Mac each give an engine that says so when it is asked
    /// to begin. The `whisper` engine starts loading its model here.
    @MainActor
    public static func engine(
        config: Data, environment: (String) -> String?, local: (VoiceSettings) -> VoiceEngine
    ) -> VoiceEngine {
        let settings: VoiceSettings
        do {
            settings = try VoiceSettings(config: config)
        } catch {
            return UnavailableEngine(reason: Wording(error))
        }
        switch settings.engine {
        case .off:
            return UnavailableEngine(reason: .words("voice.off"))
        case .apple:
            return AppleSpeech(language: settings.language, spoken: settings.languages, words: settings.words)
        case .openai:
            var key: String?
            if let variable = settings.openai.apiKeyEnv {
                key = environment(variable)
                if key == nil {
                    return UnavailableEngine(reason: .words("voice.no_key"))
                }
            }
            return OpenAITranscription(
                baseURL: settings.openai.baseURL, key: key, model: settings.openai.model, language: settings.language,
                prompt: VoicePrompt.text(language: settings.language, words: settings.words),
                invented: InventedText(adding: settings.invented), script: settings.script)
        case .local:
            return local(settings)
        case .whisper:
            do {
                return try WhisperEngine(
                    folder: settings.whisper.folder, language: settings.language,
                    prompt: VoicePrompt.text(language: settings.language, words: settings.words),
                    invented: InventedText(adding: settings.invented), script: settings.script)
            } catch {
                return UnavailableEngine(reason: Wording(error))
            }
        }
    }
}

/// The fields of one JSON object of the section, each taken once; what is left at the end is a
/// field nobody knows.
private final class Fields {
    private var left: [String: Any]
    private let path: String

    init(_ value: Any, at path: String) throws {
        guard let object = value as? [String: Any] else {
            throw VoiceError(.words("file.not_an_object", ["setting": path]))
        }
        left = object
        self.path = path
    }

    /// The field's value, or nil when it is left out.
    func take<T>(_ name: String) throws -> T? {
        guard let value = left.removeValue(forKey: name) else { return nil }
        guard let typed = value as? T else { throw VoiceError(.words("file.wrong_kind", ["setting": "\(path).\(name)"])) }
        return typed
    }

    func end() throws {
        if let name = left.keys.min() { throw VoiceError(.words("file.no_setting", ["setting": "\(path).\(name)"])) }
    }
}
