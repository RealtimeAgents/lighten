import Foundation
import Overlay

/// The Live2D files `scripts/bundle.sh` puts in the app, from `live2d/`: Live2D's Cubism Core, which the
/// avatar's page runs on, and the model the app comes with. In a build without them Bolt is the
/// avatar, or a figure of the user's own.
enum Live2D {
    private static var folder: URL { Bundle.main.resourceURL!.appendingPathComponent("live2d") }

    /// The folder that holds the Core; nil in a build without it.
    static var runtime: URL? {
        FileManager.default.fileExists(atPath: folder.appendingPathComponent("live2dcubismcore.min.js").path)
            ? folder : nil
    }

    /// The model the app comes with.
    static var bundled: AvatarModel? { AvatarModel.find(in: folder.appendingPathComponent("model")) }

    /// The name of the model the app comes with: its manifest's `displayName` (the whale-girl has
    /// one), as one text or in several languages, by their tags, for the page to pick from; else its
    /// settings file's; nil in a build without one.
    static var bundledName: Any? {
        guard let model = bundled else { return nil }
        let manifest = try? Data(contentsOf: model.folder.appendingPathComponent("manifest.json"))
        let named = manifest.flatMap { (try? JSONSerialization.jsonObject(with: $0)) as? [String: Any] }?["displayName"]
        return named ?? String(model.settings.dropLast(".model3.json".count))
    }

    /// What the avatar's page loads for `character` (`AvatarFiles.of`), `yes` being the code of a figure
    /// somebody wrote which the user said yes to; nil for Bolt.
    static func files(_ character: AvatarCharacter, yes: String? = nil) -> AvatarFiles? {
        AvatarFiles.of(character, yes: yes, runtime: runtime, bundled: bundled)
    }
}
