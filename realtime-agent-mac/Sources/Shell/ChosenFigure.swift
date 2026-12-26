import Foundation
import Overlay

/// The figure somebody wrote that is chosen as the avatar, whose code runs only once the user said yes
/// to it as it is now.
public struct ChosenFigure {
    private let code: FigureCode
    private let yes: String?

    /// Nil when the avatar is another.
    public init?(_ appearance: Appearance) {
        guard case .folder(let folder) = appearance.character, AvatarModel.find(in: folder)?.isLive2D == false,
            let code = FigureCode(in: folder)
        else { return nil }
        self.code = code
        yes = appearance.figureYes
    }

    /// For `appearance.get` (docs/code/bridge.md).
    public var json: [String: Any] {
        ["hash": code.hash, "allowed": yes == code.hash, "changed": yes != nil && yes != code.hash]
    }

    /// Throws `SetupError` when `hash`, which the user says yes to, is not what the code is now.
    public func check(_ hash: String?) throws {
        guard hash == code.hash else {
            throw SetupError(code: "invalid", message: .words("own.just_changed", ["file": "figure.js"]))
        }
    }

    /// Whether `value` can be chosen as the avatar here, before the library writes it: a folder has to
    /// hold a figure, and `live2d` says whether this build shows a Live2D model. Throws `SetupError`.
    public static func check(folder value: Any?, live2d: Bool) throws {
        guard case .folder(let folder) = AvatarCharacter(json: value) else { return }
        guard let model = AvatarModel.find(in: folder) else {
            throw SetupError(code: "invalid", message: .words("set.avatar_none_there", ["folder": folder.path]))
        }
        if model.isLive2D, !live2d { throw SetupError(code: "invalid", message: .words("set.avatar_no_live2d")) }
    }
}
