import Foundation

/// Makes what the phone shows of a task out of the core's steps, one at a time as they come (the
/// card's page makes its rows from the same steps: `realtime-agent-ui/src/card/model.ts`). What the task
/// is doing now each step says itself.
public struct TaskTracker: Sendable {
    /// As many of the last rows as the phone is sent.
    public static let mostRows = 30

    /// A step as the core writes it (`Progress` of ra_core); only what is used here.
    private struct Step: Decodable {
        var task: Int
        var core_ms: Double
        var phase: TaskState
        var step: String
        var text: String?
        var reply_id: String?
        var kind: String?
        var action_id: String?
        var line: String?
        var description: String?
        var state: String?
        var status: String?
        var reason: String?
        var changed: Bool?
        var job: Int?
        var agent: String?
        var event: String?
        var number: Int?
        var pause: UInt64?
        var limit: Limit?
        var timeout_ms: Double?
        var question: UInt64?
        var now: Now?
    }

    /// `Now` of ra_core.
    private final class Now: Decodable {
        let kind: String
        let words: String
        let since_ms: Double?
        let holds_ms: Double?
        let then: Now?
    }

    private struct Limit: Decodable {
        var which: String
        var more: Double
    }

    private var id = 0
    private var text = ""
    private var phase = TaskState.running
    private var pause: TaskPause?
    /// When the task ends if nobody lets it go on.
    private var pauseEndsMs: Double?
    private var lastMs = 0.0
    /// The agent's own time at it: not while a question to the user stands.
    private var workedMs = 0.0
    private var rows: [TaskRow] = []
    private var lastRow = 0
    /// The rows that a later step may change, by what the step names.
    private var rowOf: [String: Int] = [:]
    /// The requests that are open, of those that decide what to do next.
    private var thinkingOf: Set<String> = []
    private var now: [TaskNow] = []
    /// The questions that are answered at the Mac alone, by their number: whether a policy is written, or
    /// kept, and whether something is remembered.
    private var atMac: Set<UInt64> = []

    public init() {}

    /// The task as it stands; nil before the first.
    public var view: TaskView? {
        guard id != 0 else { return nil }
        var pause = pause
        pause?.secondsLeft = pauseEndsMs.map { max(0, ($0 - lastMs) / 1000) }
        return TaskView(
            id: id, text: text, phase: phase, seconds: workedMs / 1000, thinking: phase == .running && !thinkingOf.isEmpty,
            pause: pause, rows: rows, now: now, asksAtMac: !atMac.isEmpty)
    }

    /// Takes one step, as JSON. One of a kind that is not known here only moves the time on.
    public mutating func take(_ json: Data) {
        guard let step = try? JSONDecoder().decode(Step.self, from: json) else { return }
        if step.step == "start" {
            self = TaskTracker()
            id = step.task
            text = step.text ?? ""
            lastMs = step.core_ms
        }
        // A job may end, and a reply too, after its task: also after the next one began.
        guard step.task == id else { return }
        if phase == .running { workedMs += max(0, step.core_ms - lastMs) }
        phase = step.phase
        if phase != .paused { pause = nil }
        lastMs = step.core_ms
        now = []
        var next = step.now
        while let line = next {
            let seconds = line.since_ms.map { (step.core_ms - $0) / 1000 }
            now.append(TaskNow(kind: line.kind, words: line.words, seconds: seconds, holds: line.holds_ms.map { $0 / 1000 }))
            next = line.then
        }
        take(step)
    }

    private mutating func take(_ step: Step) {
        let text = step.text ?? ""
        switch step.step {
        case "request":
            // The checks beside a request are not the model thinking about what to do.
            if let reply = step.reply_id, step.kind != "check", step.kind != "watch" { thinkingOf.insert(reply) }
        case "reply_end", "cut":
            if let reply = step.reply_id { thinkingOf.remove(reply) }
        case "action":
            let name = step.action_id.map { "action \($0)" }
            add(.action, step.description ?? step.line ?? "", .waiting, act: step.kind, named: name)
        case "result":
            guard let action = step.action_id else { break }
            change("action \(action)") { row in
                row.result = step.status == "applied" ? .ok : .failed
                row.reason = step.status == "applied" ? nil : step.reason
            }
        case "effect":
            guard let action = step.action_id, step.changed == false else { break }
            change("action \(action)") { $0.reason = "no_effect" }
        case "confirm":
            guard let action = step.action_id else { break }
            let result: TaskRow.Result
            switch step.state {
            case "shown": result = .waiting
            case "yes", "pre_authorized": result = .ok
            default: result = .failed
            }
            if rowOf["confirm \(action)"] == nil { add(.confirm, text, result, named: "confirm \(action)") }
            change("confirm \(action)") { row in
                row.result = result
                row.reason = result == .failed ? step.state : nil
            }
        case "user": add(.user, text)
        case "say": add(.say, text)
        case "ask": add(.ask, text)
        case "remember": add(.note, text)
        // It is taken back at the Mac, on the card or in Settings.
        case "memory" where step.event == "kept": add(.note, text)
        case "policy_ask", "policy_keep",
            "memory" where step.event == "asks":
            if let question = step.question { atMac.insert(question) }
        case "policy_answered", "memory_over":
            if let question = step.question { atMac.remove(question) }
        case "job":
            guard let job = step.job else { break }
            let result: TaskRow.Result = step.state == "running" ? .waiting : step.state == "done" ? .ok : .failed
            let words = "\(step.agent ?? ""): \(text)"
            if rowOf["job \(job)"] == nil { add(.job, words, result, named: "job \(job)") }
            change("job \(job)") { row in
                row.text = words
                row.result = result
            }
        case "watch":
            guard let watch = step.number else { break }
            switch step.event {
            case "waiting": add(.watch, text, .waiting, named: "watch \(watch)")
            case "yes": change("watch \(watch)") { $0.result = .ok }
            case "over": change("watch \(watch)") { if $0.result == .waiting { $0.result = .none } }
            default: break
            }
        case "pause":
            pause = step.pause.map {
                TaskPause(number: $0, more: step.limit.map { TaskPause.More(much: $0.more, of: $0.which) })
            }
            pauseEndsMs = step.timeout_ms.map { step.core_ms + $0 }
            add(.paused, text)
        case "waits": pauseEndsMs = step.timeout_ms.map { step.core_ms + $0 }
        case "resume": add(.resumed, "")
        case "end":
            // A wait that the task's end cuts short has no step of its own.
            for index in rows.indices where rows[index].result == .waiting && rows[index].kind != TaskRow.Kind.job.rawValue {
                rows[index].result = .none
            }
            add(.end, text, step.phase == .done ? .ok : .failed)
        default: break
        }
    }

    private mutating func add(
        _ kind: TaskRow.Kind, _ text: String, _ result: TaskRow.Result = .none, act: String? = nil, named name: String? = nil
    ) {
        lastRow += 1
        rows.append(TaskRow(id: lastRow, kind: kind, text: String(text.prefix(2000)), act: act, result: result))
        if let name { rowOf[name] = lastRow }
        if rows.count > TaskTracker.mostRows { rows.removeFirst() }
    }

    private mutating func change(_ name: String, _ body: (inout TaskRow) -> Void) {
        guard let id = rowOf[name], let index = rows.firstIndex(where: { $0.id == id }) else { return }
        body(&rows[index])
    }
}
