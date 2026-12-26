import ShellProtocol

/// How a confirmation ended.
public enum ConfirmAnswer: String, Equatable, Sendable {
    case allowed, denied
    /// Yes, and to all of its kind until the next task.
    case allowedForTask = "allowed_for_task"
    /// Nobody answered in time. It counts as a no.
    case timedOut = "timed_out"
}

/// A confirmation that waits for the user's answer, as it is shown.
public struct OpenQuestion: Equatable, Sendable {
    /// No other confirmation of the session has it.
    public let number: UInt64
    public let text: String
    /// How long it may still be answered.
    public let secondsLeft: Double

    public init(number: UInt64, text: String, secondsLeft: Double) {
        self.number = number
        self.text = text
        self.secondsLeft = secondsLeft
    }

    /// The words of a question where the card is not seen, as on the phone: with what the card shows beside
    /// them, to whom something goes and what goes out, as nobody can say yes to what they do not see.
    public static func words(_ question: String, _ about: About?) -> String {
        let facts = [about?.to, about?.sends].compactMap { $0 }.filter { !$0.allSatisfy(\.isWhitespace) }
        return ([question] + facts).map { VisibleText.question($0) }.joined(separator: "\n\n")
    }
}

/// The rules of the confirmation prompt, apart from its window: one request at a time, a deadline
/// on the session's clock, and one answer per request. A no always counts; a yes counts only from
/// the user's own keyboard or mouse, and not in the first half second of a request.
public final class ConfirmationModel {
    /// No yes counts this soon after a request opened: a key or a click already on its way when
    /// the prompt appeared was meant for something else.
    public static let settleUs: Micros = 500_000

    private struct Request {
        var number: UInt64
        var text: Wording
        var about: About?
        var folder: String?
        var openedUs: Micros
        var timeoutUs: Micros
        var answer: (ConfirmAnswer) -> Void
    }

    private let now: () -> Micros
    private var request: Request?
    private var lastNumber: UInt64 = 0

    public init(now: @escaping () -> Micros) {
        self.now = now
    }

    /// The open request's question; nil when none is open.
    public var question: Wording? { request?.text }

    /// The same as facts; nil when it has none, or none is open.
    public var about: About? { request?.about }

    /// Where the work it is about would be done, which the user may change; nil when it is about none.
    public var folder: String? { request?.folder }

    /// The part of the open request's time that is left, from 1 down to 0; nil when none is open.
    public var remaining: Double? {
        guard let request else { return nil }
        let elapsed = now() - request.openedUs
        return elapsed >= request.timeoutUs ? 0 : 1 - Double(elapsed) / Double(request.timeoutUs)
    }

    /// How long the open request may still be answered; nil when none is open.
    public var secondsLeft: Double? {
        guard let request, let remaining else { return nil }
        return remaining * Double(request.timeoutUs) / 1_000_000
    }

    /// Opens a request; `answer` is called once, when it ends. False when a request is open
    /// already: the new one is refused, its `answer` is never called, and the open one stays.
    public func open(_ confirm: Confirm, answer: @escaping (ConfirmAnswer) -> Void) -> Bool {
        guard request == nil else { return false }
        lastNumber += 1
        request = Request(
            number: lastNumber, text: confirm.text, about: confirm.about, folder: confirm.folder, openedUs: now(),
            timeoutUs: Micros(confirm.timeoutMs) * 1000, answer: answer)
        return true
    }

    /// The allow key was pressed. `byHand` is whether by the user: what an action of the agent's presses is no
    /// yes. Past the deadline it is a timeout all the same.
    public func allow(byHand: Bool) {
        if byHand, settled { end(.allowed) }
    }

    /// The user said no.
    public func deny() { end(.denied) }

    /// The open request's number, which no other request of this model has; nil when none is open.
    public var requestNumber: UInt64? { request?.number }

    /// The user said yes to the request with this number, by a click that began while it was
    /// open; `byHand` is whether that was the user's own press. Nothing happens when
    /// that request has ended since, whether or not another is open. `forTask`: the yes is to all of
    /// its kind until the next task.
    public func allow(_ number: UInt64, byHand: Bool, forTask: Bool = false) {
        if request?.number == number, byHand, settled { end(forTask ? .allowedForTask : .allowed) }
    }

    /// Whether the open request has been on the screen long enough for a yes to count.
    private var settled: Bool {
        guard let request else { return false }
        return now() - request.openedUs >= ConfirmationModel.settleUs
    }

    /// The user said no to the request with this number.
    public func deny(_ number: UInt64) {
        if request?.number == number { end(.denied) }
    }

    /// Ends the open request as timed out if its time is up. Call it as often as the prompt is
    /// redrawn, or more.
    public func tick() {
        if remaining == 0 { end(.timedOut) }
    }

    private func end(_ answer: ConfirmAnswer) {
        guard let request else { return }
        let late = remaining == 0
        // Cleared first: the one who is told may open the next request at once.
        self.request = nil
        request.answer(late ? .timedOut : answer)
    }
}
