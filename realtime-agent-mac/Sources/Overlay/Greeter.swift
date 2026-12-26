import AppKit

/// The avatar as she comes in once the setup is done (docs/code/bridge.md, "The avatar"): beside the setup's
/// window, which makes room for her, until that closes and a session shows its own.
@MainActor
public final class Greeter {
    private let state: OverlayState
    private let avatar: Avatar

    /// Nil where the user does not have her on the screen all the time (`appearance`, the configuration's
    /// section). `onPress`: a press on her or on one of her bubbles; nothing runs yet, and the user wants to
    /// begin.
    public init?(
        beside window: NSWindow, pages: URL, files: AvatarFiles?, appearance: [String: Any], placeFile: URL,
        rules: (Data) -> any OverlayRules, onPress: @escaping () -> Void
    ) {
        state = OverlayState(appearance: appearance, placeFile: placeFile, beside: window.frame, rules: rules)
        state.place(onDisplay: window.screen?.displayNumber)
        guard let goes = state.stands.beside else { return nil }
        avatar = Avatar(
            pages: pages, files: files, state: state, items: Appearance(section: appearance).bubbles,
            keys: (nil, nil, nil))
        avatar.onOpen = onPress
        avatar.onMenu = onPress
        avatar.onItem = { _ in onPress() }
        avatar.onTalk = { _, down in if down { onPress() } }
        avatar.onLayout = { [weak avatar] in avatar?.stand() }
        state.onChange = { [weak avatar] in
            avatar?.stand()
            avatar?.look()
        }
        window.setFrame(state.frame(goes), display: true, animate: true)
        avatar.hello()
        avatar.stand()
    }

    /// Takes her off the screen. Call nothing after it.
    public func close() {
        state.close()
        avatar.close()
    }
}
