import Carbon.HIToolbox
import Input
import Overlay

/// Key combinations that macOS acts on itself, whatever app is in front, and that end or freeze
/// the user's work. An action never presses them, whatever the model writes.
///
/// From Apple's "Mac keyboard shortcuts" (https://support.apple.com/en-us/102650), the sleep, log
/// out and shut down shortcuts and Force Quit: ⌃⌘Q locks the screen, ⇧⌘Q logs out after asking,
/// ⌥⇧⌘Q logs out at once, ⌥⌘Esc opens Force Quit. ⌥⇧⌘Esc, held, force quits the app in front, which
/// Apple's page does not say.
/// The shortcuts with the power button or the Media Eject key (sleep, restart, shut down) are
/// not here because an action cannot press either key: neither has a name in `KeyMap`.
public enum SystemShortcuts {
    /// The combinations, each with what it does in words. Q is taken both where the keyboard
    /// layout types it and where a US keyboard has it: which of the two the system reads is not
    /// documented.
    public static func neverPressed(keys: Input.KeyMap) -> [(combo: HotkeyCombo, does: String)] {
        let q = Set([UInt32(kVK_ANSI_Q)] + (keys.key("q").map { [UInt32($0.code)] } ?? []))
        let escape = UInt32(kVK_Escape)
        let withQ: [(HotkeyCombo.Modifiers, String)] = [
            ([.control, .command], "⌃⌘Q locks the screen"),
            ([.shift, .command], "⇧⌘Q logs out"),
            ([.option, .shift, .command], "⌥⇧⌘Q logs out at once"),
        ]
        return q.sorted().flatMap { code in
            withQ.map { (HotkeyCombo(keyCode: code, modifiers: $0.0), $0.1) }
        } + [
            (HotkeyCombo(keyCode: escape, modifiers: [.option, .command]), "⌥⌘Esc opens Force Quit"),
            (
                HotkeyCombo(keyCode: escape, modifiers: [.option, .shift, .command]),
                "⌥⇧⌘Esc force quits the app in front"
            ),
        ]
    }
}
