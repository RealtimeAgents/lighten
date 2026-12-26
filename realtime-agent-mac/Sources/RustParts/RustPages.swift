import CRaEmbed
import Foundation
import Overlay
import Shell
import ShellProtocol
import Voice

/// The Rust library as it answers the pages (`ra_pages` of ra_embed.h). It asks for a key back here,
/// where the system keeps them.
public final class RustPages: PagesLibrary, @unchecked Sendable {
    private let pages: OpaquePointer

    /// `version` is the app's; `folder` its own, with the configuration in it; `store` gives a place that keys can be kept
    /// in; `examples` is the folder of the teams that come with
    /// the app. Two for one folder are the same.
    public init(
        version: String, folder: URL, examples: URL,
        store: @escaping @Sendable (SecretsPlace) -> any SecretStore
    ) {
        let facts: [String: Any] = [
            "system": "mac", "version": version, "folder": folder.path,
            "sign_in": ChatGPTSignIn.account, "examples": examples.path,
            "hotkeys": HotkeyName.allCases.map { name -> [Any] in
                let usual = HotkeyBinding.defaults.first { $0.name == name }.map { HotkeyText.text($0.combo) }
                return [name.rawValue, usual as Any? ?? NSNull()]
            },
            "hears": ["languages": Locale.preferredLanguages, "whisper": VoiceSettings().whisper.model] as [String: Any],
        ]
        let kept = Kept(store)
        // Kept for as long as the app runs: the library may ask for the sign-in until then.
        var keys = ra_key_store(
            context: Unmanaged.passRetained(kept).toOpaque(),
            has: { context, name, out, say in
                Kept.does(context, name, out, say) { try $0.contains($1) ? "" : nil }
            },
            load: { context, name, out, say in Kept.does(context, name, out, say) { try $0.find($1) } },
            save: { context, name, value, length, out, say in
                let key = String(decoding: UnsafeBufferPointer(start: value, count: length), as: UTF8.self)
                return Kept.does(context, name, out, say) {
                    try $0.save(key, as: $1)
                    return nil
                }
            },
            remove: { context, name, out, say in
                Kept.does(context, name, out, say) {
                    if try $0.contains($1) { try $0.delete($1) }
                    return nil
                }
            })
        // Texts in lists: they always encode, and the library reads them.
        let json = try! JSONSerialization.data(withJSONObject: facts)
        pages = json.withUnsafeBytes { ra_pages_new($0.bindMemory(to: UInt8.self).baseAddress, $0.count, &keys) }!
        kept.pages = self
    }

    deinit { ra_pages_free(pages) }

    public func answer(_ request: Data) -> Data {
        let answer = request.withUnsafeBytes {
            ra_pages_answer(pages, $0.bindMemory(to: UInt8.self).baseAddress, $0.count)
        }
        defer { ra_string_free(answer) }
        // The library always answers.
        return Data(String(cString: answer!).utf8)
    }

    /// The keys and the sign-in, where the configuration says they are kept now.
    private final class Kept: @unchecked Sendable {
        private let store: @Sendable (SecretsPlace) -> any SecretStore
        /// Set once, before anybody is told of either.
        weak var pages: RustPages?

        init(_ store: @escaping @Sendable (SecretsPlace) -> any SecretStore) {
            self.store = store
        }

        /// Does what the library asks with the key called `name`, and tells it what `work` gives, or why it
        /// could not be done.
        static func does(
            _ context: UnsafeMutableRawPointer?, _ name: UnsafePointer<CChar>?, _ out: UnsafeMutableRawPointer?,
            _ say: ra_text_fn?, _ work: (any SecretStore, String) throws -> String?
        ) -> Bool {
            guard let context, let name, let say else { return false }
            let kept = Unmanaged<Kept>.fromOpaque(context).takeUnretainedValue()
            let tell = { (text: String) in
                Array(text.utf8).withUnsafeBufferPointer { say(out, $0.baseAddress, $0.count) }
            }
            do {
                let place = try kept.pages.map { try Pages($0).secrets() } ?? .keychain
                if let said = try work(kept.store(place), String(cString: name)) { tell(said) }
                return true
            } catch {
                tell(Wording(error).shown)
                return false
            }
        }
    }
}
