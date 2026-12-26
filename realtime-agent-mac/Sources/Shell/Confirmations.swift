import Overlay
import ShellProtocol

/// The gate's confirmations on a prompt that shows one question at a time (the overlay's), until it
/// is answered, its time is up or the gate takes it back, because its action will not run. One that
/// is taken back leaves the prompt at once.
/// Each question the gate still waits on gets one answer, one it took back gets none, and the
/// questions that could not be shown are shown in turn when the prompt is free. A yes that was
/// meant for the question before does not count for the next (`ConfirmationModel.settleUs`).
/// The core's questions that are about no action go the same way, with their own ids.
public final class Confirmations {
    private let open: (Confirm, @escaping (ConfirmAnswer) -> Void) -> Bool
    private let close: () -> Void
    private let answered: (String, Answer) -> Void
    /// The action the gate waits for an answer about, while its question is on the prompt.
    private var asking: String?
    /// The questions the prompt had no room for, the first asked first.
    private var waiting: [(actionId: String, confirm: Confirm)] = []

    /// `open` puts a question on the prompt and is false when one is on it already
    /// (`Overlay.confirm`); `close` ends the one that is on it, whose answer it then gives as a no
    /// (`Overlay.endConfirm`); `answered` gets the action's id and the user's answer.
    public init(
        open: @escaping (Confirm, @escaping (ConfirmAnswer) -> Void) -> Bool, close: @escaping () -> Void,
        answered: @escaping (String, Answer) -> Void
    ) {
        self.open = open
        self.close = close
        self.answered = answered
    }

    /// The gate asks about `actionId`.
    public func show(actionId: String, confirm: Confirm) {
        let shown = open(confirm) { [weak self] answer in self?.ended(actionId, answer) }
        if shown {
            asking = actionId
        } else {
            waiting.append((actionId, confirm))
        }
    }

    /// The gate takes the question about `actionId` back, or the user has answered it somewhere else.
    public func hide(actionId: String) {
        waiting.removeAll { $0.actionId == actionId }
        guard asking == actionId else { return }
        // Cleared first: how it ends on the prompt is no answer of the user's.
        asking = nil
        close()
    }

    /// Takes the question on the prompt away without an answer, and says which it was: the user does
    /// something else for it first, and whoever asked asks again. Nil while none is there.
    public func setAside() -> String? {
        guard let asked = asking else { return nil }
        asking = nil
        close()
        return asked
    }

    private func ended(_ actionId: String, _ answer: ConfirmAnswer) {
        if asking == actionId {
            asking = nil
            switch answer {
            case .allowed: answered(actionId, .yes)
            case .allowedForTask: answered(actionId, .yesForTask)
            case .denied: answered(actionId, .no)
            case .timedOut: answered(actionId, .timedOut)
            }
        }
        if !waiting.isEmpty {
            let next = waiting.removeFirst()
            show(actionId: next.actionId, confirm: next.confirm)
        }
    }
}
