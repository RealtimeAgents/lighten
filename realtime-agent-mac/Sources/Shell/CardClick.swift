import Input

/// Tells a press on a button of the card's from the user taking the machine back, as `TalkClick` does one on
/// her Talk bubble: on the card of a paused task, or of one that asks about a policy, its Continue and End,
/// and the answers; and on the arrow beside Stop, which opens a task's steps. Told of the press, the gate
/// would pause the task that runs; and after one on Continue it would keep the right to act from the task
/// for half a second, and the second press of a double click would pause it once more.
public enum CardClick {
    /// Whether an input of this kind is such a press. `there`: such a button is on the screen. `onIt` says
    /// whether the pointer is on it; asked only for a button going down or its slip while down.
    public static func isOwn(_ kind: UserInput.Kind, there: Bool, onIt: () -> Bool) -> Bool {
        there && (kind == .buttonDown || kind == .drag) && onIt()
    }
}
