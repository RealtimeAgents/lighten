import Foundation

/// Where the app keeps each of its files. The library names them all, for every system
/// (`crates/protocol/src/app_files.rs`, docs/install/files.md); these are the ones that Swift asks for.
public enum AppFile: String, Sendable {
    case config, secrets, permissions, acting, mcp, previous
    case speechModels = "speech_models"
    case avatarPlace = "avatar_place"

    /// The path of the place called `name` in the app's folder at the path `folder` (the library's `ra_place`).
    public typealias Find = @Sendable (_ name: String, _ folder: String) -> String

    /// The app gives the library's as it starts. Without it each is under its own word.
    public static var find: Find {
        get { kept.lock.withLock { kept.find } }
        set { kept.lock.withLock { kept.find = newValue } }
    }

    /// The folder of the user's app, which the app gives as it starts too (`ra_home`). Without it, one that is
    /// nobody's.
    public static var home: URL {
        get { kept.lock.withLock { kept.home } }
        set { kept.lock.withLock { kept.home = newValue } }
    }

    /// Where it is, of the app whose folder is `folder`.
    public func within(_ folder: URL) -> URL {
        URL(fileURLWithPath: AppFile.find(rawValue, folder.path))
    }

    private final class Kept: @unchecked Sendable {
        let lock = NSLock()
        var find: Find = { name, folder in "\(folder)/\(name)" }
        var home = FileManager.default.temporaryDirectory.appendingPathComponent("Lighten")
    }
    private static let kept = Kept()
}
