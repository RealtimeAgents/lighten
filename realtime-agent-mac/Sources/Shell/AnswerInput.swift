import Input
import Overlay
import ShellProtocol

extension InputKind {
    /// As much as the gate is told of an input of the user's. A modifier is a key: a capital letter has one.
    public init(_ kind: UserInput.Kind) {
        switch kind {
        case .pointerMove: self = .pointerMove
        case .keyDown, .keyUp, .modifiers: self = .key
        case .buttonDown, .buttonUp, .drag, .scroll: self = .other
        }
    }
}

/// Tells the input that answers a confirmation from the user taking the machine back. While a
/// prompt is on the screen, a click on it and its two key combinations are the answer; the gate
/// must not hear of them as the user's input, or saying yes would take the right to act away
/// from the action just allowed.
///
/// The monitor says what kind of input came, not which key. So each question here is asked with
/// the keyboard as it is after that input: the modifiers held and whether a key is down.
public struct AnswerInput: Sendable {
    /// The combinations of the prompt that is open, or of the answer still being let go of.
    private var keys: [HotkeyCombo] = []
    private var open = false

    public init() {}

    /// False while no input can be an answer, which is nearly always: ask nothing then.
    public var isWatching: Bool { !keys.isEmpty }

    /// A prompt is on the screen; `keys` are its allow and deny combinations.
    public mutating func promptOpened(keys: [HotkeyCombo]) {
        self.keys = keys
        open = true
    }

    /// The prompt left the screen. If the fingers are still on a combination, letting go of it
    /// belongs to the answer; otherwise there is nothing more to watch.
    public mutating func promptClosed(held: HotkeyCombo.Modifiers, isDown: (UInt32) -> Bool) {
        open = false
        if held.isEmpty, !keys.contains(where: { isDown($0.keyCode) }) { keys = [] }
    }

    /// Whether an input of this kind is part of the answer.
    ///
    /// - Parameters:
    ///   - held: the modifier keys down after the input.
    ///   - isDown: whether the key with this code is down after the input.
    ///   - pointerOnPrompt: whether the pointer is on the prompt; asked for a button or a drag
    ///     while a prompt is open.
    public mutating func isAnswer(
        _ kind: UserInput.Kind, held: HotkeyCombo.Modifiers, isDown: (UInt32) -> Bool, pointerOnPrompt: () -> Bool
    ) -> Bool {
        guard isWatching else { return false }
        let answer: Bool
        switch kind {
        // The gate lets the pointer move while it asks; that is its rule, not an answer.
        case .pointerMove: return false
        // A press on a button of the prompt, with the slip of the pointer while it is down.
        case .buttonDown, .buttonUp, .drag: answer = open && pointerOnPrompt()
        case .scroll: answer = false
        // On the way to a combination, or letting go of one.
        case .modifiers: answer = keys.contains { held.isSubset(of: $0.modifiers) }
        case .keyDown: answer = keys.contains { held == $0.modifiers && isDown($0.keyCode) }
        // Which key came up is not known. Unless a modifier of no combination is held it is taken
        // for the combination's: the press of any other key was reported when it went down.
        case .keyUp: answer = keys.contains { held.isSubset(of: $0.modifiers) && !isDown($0.keyCode) }
        }
        // After the prompt the answer lasts until its keys are up or something else is done.
        if !open, !answer || (held.isEmpty && !keys.contains { isDown($0.keyCode) }) { keys = [] }
        return answer
    }
}
