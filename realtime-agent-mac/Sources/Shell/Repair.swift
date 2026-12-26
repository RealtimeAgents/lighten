import ShellProtocol

/// What the user can do so that the app works, or works again: the first row of its menu.
public enum Repair: Equatable, Sendable {
    /// A grant the app needs is not there.
    case allow(Permission)
    /// Screen Recording is on, and counts only once the app has opened again.
    case reopen
    /// A model that an agent uses is without its sign-in, or without its key.
    case signIn, saveKey
    /// Something else: Settings says what.
    case look

    /// The first of what is in the way: a grant that is missing, by `state`, and else why no session
    /// started (`problem`). Nil when nothing is.
    public static func first(state: (Permission) -> Permission.State, problem: Repair?) -> Repair? {
        for permission in Permission.needed {
            switch state(permission) {
            case .granted: continue
            case .afterReopening: return .reopen
            case .notGranted, .someApps, .denied: return .allow(permission)
            }
        }
        return problem
    }

    public var words: Wording {
        switch self {
        case .allow(.accessibility): return .words("menu.allow_accessibility")
        case .allow: return .words("menu.allow_screen")
        case .reopen: return .words("menu.reopen")
        case .signIn: return .words("menu.sign_in")
        case .saveKey: return .words("menu.save_key")
        case .look: return .words("menu.see_why")
        }
    }
}
