// The parts of `--run-task` that need no machine: its arguments, how a run's end is read from what
// passes between the shell and its core, the configuration it runs with and the report it writes.
// The run itself is in the app (Sources/App/RunTask.swift).

import Foundation
import Overlay
import ShellProtocol

extension ProgressStep {
    /// What is begun with a first step.
    enum What: String {
        /// A task of the user's.
        case goal
        /// One direct action, or a run of them: an instant command, what Live does by itself, the
        /// stretch in which a client drives through MCP. It is over when its actions have their
        /// results.
        case operation
        /// All that Live does while it talks, which ends with each thing done and goes on with the next.
        case talk
    }

    /// What this step begins; nil for every step but a first one.
    var begins: What? {
        guard case .object(let fields) = json, fields["step"] == .string("start"), case .string(let what)? = fields["what"]
        else { return nil }
        return What(rawValue: what)
    }
}

/// Code policies for one run (`--policy`): the `session.policy` object to run with, as JSON text,
/// or none whatever the configuration file says.
public enum RunTaskPolicy: Equatable, Sendable {
    case on(String)
    case off
}

/// What `--run-task TEXT --out FILE [--limit SECONDS] [--model NAME] [--pre-authorized]
/// [--policy JSON|off]` asks for.
public struct RunTaskArguments: Equatable, Sendable {
    /// The task, as the user would type it.
    public var text: String
    /// Where the report goes.
    public var out: URL
    /// The most the run may take, from the text on.
    public var limitSeconds: Double
    /// One of the configuration's models, for the agent `main` in this run only.
    public var model: String?
    /// Every question before an action counts as a yes given in advance, in this run only: for a
    /// benchmark task whose text already grants what it asks for (`RunTaskConfig`).
    public var preAuthorized: Bool
    /// Code policies in this run only, for measuring a task with and without them: nil runs as
    /// the configuration file says.
    public var policy: RunTaskPolicy?

    /// Reads the app's arguments; the first is the program. Throws `ShellError` saying what is
    /// wrong: a missing text or report file, a limit that is not a positive number of seconds, or
    /// an argument the mode does not know.
    public init(arguments: [String]) throws {
        var text: String?
        var out: String?
        var limit = 180.0
        var model: String?
        var preAuthorized = false
        var policy: RunTaskPolicy?
        var rest = arguments.dropFirst()
        while let name = rest.popFirst() {
            if name == "--pre-authorized" {
                preAuthorized = true
                continue
            }
            guard ["--run-task", "--out", "--limit", "--model", "--policy"].contains(name) else {
                throw ShellError("`\(name)` is not an argument of --run-task")
            }
            guard let value = rest.popFirst(), !value.isEmpty else {
                throw ShellError("`\(name)` needs a value")
            }
            switch name {
            case "--run-task": text = value
            case "--out": out = value
            case "--limit":
                guard let seconds = Double(value), seconds.isFinite, seconds > 0 else {
                    throw ShellError("`--limit` must be a positive number of seconds, not `\(value)`")
                }
                limit = seconds
            case "--policy":
                let object = try? JSONSerialization.jsonObject(with: Data(value.utf8)) as? [String: Any]
                guard value == "off" || object != nil else {
                    throw ShellError(
                        "`--policy` is `off` or the JSON object of session.policy for this run, such as `{}`")
                }
                policy = value == "off" ? .off : .on(value)
            default: model = value
            }
        }
        guard let text else { throw ShellError("`--run-task` needs the task's text") }
        guard let out else { throw ShellError("`--out` needs the file the report goes to") }
        self.text = text
        self.out = URL(fileURLWithPath: out)
        limitSeconds = limit
        self.model = model
        self.preAuthorized = preAuthorized
        self.policy = policy
    }
}

/// A run takes none of the user's input: it starts only after the keyboard and mouse have been at
/// rest for `seconds`. The user starts a run and then takes their hands away; the self-tests that
/// post input wait longer, since nobody asked for them.
public enum RunTaskQuiet {
    public static let seconds = 10.0
    /// The longest a run waits for that rest before it refuses.
    public static let waitLimitSeconds = 60.0

    /// Why a run must not start when the last input was `idleSeconds` ago; nil when it may.
    public static func refusal(idleSeconds: Double) -> String? {
        guard idleSeconds < seconds else { return nil }
        return "the keyboard or mouse was used \(Int(idleSeconds)) seconds ago; a run starts only after "
            + "\(Int(seconds)) seconds without any, so that it takes none of the user's input"
    }

    /// Sleeps until the last input was `seconds` ago, for at most `waitLimitSeconds`: the system
    /// counts the input the run before posted, so a run started right after one would otherwise be
    /// refused. Returns nil once the keyboard and mouse are at rest, or the `refusal` of the moment
    /// when their rest could come only after the limit. `idleSeconds` says how long ago the last
    /// input was; `sleep` sleeps that many seconds.
    public static func wait(idleSeconds: () -> Double, sleep: (Double) -> Void) -> String? {
        var waited = 0.0
        while true {
            let idle = idleSeconds()
            guard let refused = refusal(idleSeconds: idle) else { return nil }
            let lacking = seconds - idle
            // Without input the rest comes after `lacking`; one that would come after the limit
            // is not waited for.
            if waited + lacking > waitLimitSeconds { return refused }
            sleep(lacking)
            waited += lacking
        }
    }
}

/// Follows one task through the events the shell sends its core and the commands that come back,
/// and says when the run is over. Times are the session's clock, in microseconds.
public struct RunTaskWatch: Sendable {
    public enum End: Equatable, Sendable {
        /// The core went back to idle after the task: the model said `done` or `fail`, the core
        /// gave up, or the task was stopped (the user took over or stopped it, the displays
        /// changed...). What stopped it, `stoppedBy` says; `done` or not, the session's records.
        case taskEnded
        /// The text was an instant command (`scroll down`): the core posted its action at once,
        /// without a model, and what began was an operation, not a task. The run ends when the
        /// executor is done with it.
        case instant
        /// An agent asked the user something. A run cannot answer, so it ends here; a task that
        /// must stop and ask (before a permanent delete) ends this way when it does right.
        case asked
        case limit
        /// The session ended by itself, for this reason.
        case sessionEnded(String)
    }

    public private(set) var end: End?
    /// What stopped the task, as the core's step of its end says (`stopped` of ra_core::Progress:
    /// `takeover`, `user`, `displays`, `input_unseen`, `screen_unseen`, `permission`, `client`,
    /// `limit`, `broke`); nil for a task that came to its end, or has not ended. The step and the idle that ends the run come by
    /// two ways, in either order, so it is taken after the run's end too.
    public private(set) var stoppedBy: String?
    /// When the task's text was sent.
    public private(set) var textUs: Micros?
    public private(set) var endUs: Micros?
    /// When the first event of an action reached the system.
    public private(set) var firstEventUs: Micros?
    /// How many actions had an event reach the system.
    public private(set) var actionsPosted = 0
    /// The last text the core showed, the whole of it when it came in pieces.
    public private(set) var lastText: String?
    public private(set) var lastState: ShowState?
    /// What the session has spent, as the core showed it last.
    public private(set) var costUsd: Double?

    /// What the text began, as the core's first step of it says: a task, or for an instant command
    /// an operation. Nil until that step is there.
    private var began: ProgressStep.What?
    /// Its number: an operation from before it may end after its start.
    private var number: UInt64?
    /// An action is at the executor, and whether an event of it has reached the system.
    private var handedOver = false
    private var reachedSystem = false
    private var lastTextId: String?

    public init() {}

    /// The shell sent `event` to the core at `atUs`.
    public mutating func sent(_ event: ShellEvent, atUs: Micros) {
        guard end == nil else { return }
        switch event {
        case .userText: if textUs == nil { textUs = atUs }
        case .posted(let startUs, _, _, _, let way):
            // Done on the control itself, it reached the app though no event went through the sink.
            if way?.by == .accessibility, handedOver {
                if firstEventUs == nil { firstEventUs = startUs }
                reachedSystem = true
            }
            if reachedSystem { actionsPosted += 1 }
            (handedOver, reachedSystem) = (false, false)
            if began == .operation { finish(.instant, atUs: atUs) }
        default: break
        }
    }

    /// An event the executor posted reached the system at `atUs`. Only those of an action count:
    /// a wait posts none, and a refused or stopped action may post none either.
    public mutating func eventPosted(atUs: Micros) {
        guard end == nil, handedOver else { return }
        if firstEventUs == nil { firstEventUs = atUs }
        reachedSystem = true
    }

    /// Whether the shell carries out `command`. Once the run is over no action goes to the
    /// executor: an action the gate still had queued when the agent asked would be posted after
    /// the run said it ended. What stops an action or lets go of keys is carried out.
    public func carriesOut(_ command: ShellCommand) -> Bool {
        guard case .post = command else { return true }
        return end == nil
    }

    /// The core's command arrived at `atUs`.
    public mutating func received(_ command: ShellCommand, atUs: Micros) {
        switch command {
        case .post: (handedOver, reachedSystem) = (true, false)
        case .show(let show):
            // The last reply's cost arrives after its `done`, while the session is let run on.
            if let cost = show.costUsd { costUsd = cost }
            guard end == nil else { return }
            if let text = show.text {
                lastText = text.append && text.id == lastTextId ? (lastText ?? "") + text.text : text.text
                lastTextId = text.id
            }
            guard let state = show.state else { return }
            lastState = state
            guard textUs != nil else { return }
            switch state {
            case .idle:
                switch began {
                case .goal?: finish(.taskEnded, atUs: atUs)
                case .operation?, .talk?: finish(.instant, atUs: atUs)
                case nil: break
                }
            case .waitingUser: finish(.asked, atUs: atUs)
            // The core never shows `stopped`: a task that is stopped is over, and the core is idle.
            case .thinking, .listening, .acting, .stopped: break
            }
        case .progress(let step):
            guard textUs != nil, case .object(let fields) = step.json else { return }
            if let what = step.begins { (began, number) = (what, step.task) }
            guard fields["step"] == .string("end"), step.task == number else { return }
            if case .string(let by)? = fields["stopped"] { stoppedBy = by }
            // The idle after it may have come before its first step.
            if end == nil, began != .goal { finish(.instant, atUs: atUs) }
        case .ended(let error):
            guard end == nil else { return }
            finish(.sessionEnded(error ?? "the session ended"), atUs: atUs)
        default: break
        }
    }

    public mutating func limitReached(atUs: Micros) {
        guard end == nil else { return }
        finish(.limit, atUs: atUs)
    }

    private mutating func finish(_ end: End, atUs: Micros) {
        self.end = end
        endUs = atUs
    }
}

/// What a session's records say about its task, read once the session is over (`Pages.runRecords`).
public struct RunTaskRecords: Equatable, Sendable {
    /// The task as the records have it, without a password that was in it; nil when none began.
    public var task: String?
    /// Whether it ended with the model's `done`; nil when it did not end.
    public var taskDone: Bool?
    /// How many actions ended each way, by the status the records give them; `no_result` for one
    /// whose end had not come when the session stopped.
    public var actions: [String: Int]
    /// Milliseconds in each part of the task's time (docs/code/bridge.md, `app.run_records`); together, its time
    /// from its start to its end. Nil when no task began: an instant command is none.
    public var msByPart: [String: Double]?
    /// Nil when the task's whole time was acting, or none passed.
    public var longestPause: Pause?
    /// Its agents, in the configuration's order; nil when the session stopped before the core wrote
    /// what they did.
    public var agents: [AgentShare]?

    /// A stretch of one part other than acting.
    public struct Pause: Equatable, Sendable {
        public var part: String
        public var ms: Double
        /// When it began, in ms after the task began.
        public var fromMs: Double

        public init(part: String, ms: Double, fromMs: Double) {
            self.part = part
            self.ms = ms
            self.fromMs = fromMs
        }
    }

    /// One agent's part of a task: how long it was the agent that acts, what its requests cost
    /// (nil when no provider said) and how many it made.
    public struct AgentShare: Equatable, Sendable {
        public var name: String
        /// Its model, or for one of a team that says the next step itself its title.
        public var model: String
        public var ms: Double
        public var costUsd: Double?
        public var requests: Int

        public init(name: String, model: String, ms: Double, costUsd: Double?, requests: Int) {
            self.name = name
            self.model = model
            self.ms = ms
            self.costUsd = costUsd
            self.requests = requests
        }
    }

    public init(
        task: String? = nil, taskDone: Bool? = nil, actions: [String: Int] = [:], msByPart: [String: Double]? = nil,
        longestPause: Pause? = nil, agents: [AgentShare]? = nil
    ) {
        self.task = task
        self.taskDone = taskDone
        self.actions = actions
        self.msByPart = msByPart
        self.longestPause = longestPause
        self.agents = agents
    }
}

/// The app's configuration as a run uses it.
public struct RunTaskConfig: Sendable {
    /// What the session starts with.
    public let data: Data
    /// The model the agent `main` uses; nil when there is no agent `main`.
    public let model: String?
    /// Where the session's records go.
    public let recordsDirectory: URL
    /// Every question before an action counts as a yes given in advance: the run's switch, or the
    /// file's own `gate.pre_authorized`.
    public let preAuthorized: Bool

    /// `config` is the configuration as a session starts with it (`Pages.start`); `main` is
    /// the main model where the files beside the configuration say it. `model`, when given, takes the
    /// place of that model for this run, and every task of it stays with it: none goes to another
    /// model at its start. `preAuthorized` sets the gate's `pre_authorized` for this
    /// run; `policy`, when given, is the run's `session.policy`, or takes the file's away.
    /// Throws `ShellError` when there is no such model or no agent `main`, or when the
    /// configuration keeps no records: the report names them.
    public init(
        config: Data, main usual: String? = nil, model chosen: String?, preAuthorized switched: Bool,
        policy: RunTaskPolicy? = nil
    ) throws {
        // What else is wrong with the file is the library's to say when the session starts.
        guard var root = try? JSONSerialization.jsonObject(with: config) as? [String: Any] else {
            throw ShellError("the configuration file is not a JSON object")
        }
        guard let records = root["records_dir"] as? String else {
            throw ShellError("the configuration keeps no records: set records_dir")
        }
        recordsDirectory = URL(fileURLWithPath: records)
        var gate = root["gate"] as? [String: Any] ?? [:]
        preAuthorized = switched || gate["pre_authorized"] as? Bool == true
        var session = root["session"] as? [String: Any] ?? [:]
        var agents = session["agents"] as? [[String: Any]] ?? []
        let main = agents.firstIndex { $0["name"] as? String == "main" }
        model = chosen ?? usual ?? main.flatMap { agents[$0]["model"] as? String }
        if let chosen {
            let names = (root["models"] as? [[String: Any]] ?? []).compactMap { $0["name"] as? String }
            guard names.contains(chosen) else {
                throw ShellError(
                    "the configuration has no model called `\(chosen)`; it has \(names.joined(separator: ", "))")
            }
            if let told = session["team"] {
                // By its name alone, or with more that is said of it.
                var team = told as? [String: Any] ?? ["name": told]
                team["model"] = chosen
                session["team"] = team
            } else {
                guard let main else { throw ShellError("the configuration has no agent called `main` to run `\(chosen)`") }
                agents[main]["model"] = chosen
                // The user's choice of model for the run wins over a question of which model takes it.
                agents[main]["route"] = nil
                session["agents"] = agents
            }
            root["session"] = session
        }
        if switched {
            gate["pre_authorized"] = true
            root["gate"] = gate
        }
        switch policy {
        case .on(let text):
            // Read as an object when the arguments were.
            session["policy"] = try? JSONSerialization.jsonObject(with: Data(text.utf8))
        case .off:
            session["policy"] = nil
        case nil: break
        }
        // Whatever the team in use has.
        if policy != nil { session["policy_settled"] = true }
        // The task is given from outside the app: nobody is asked about its policies, unless what was
        // given for them says so.
        if var section = session["policy"] as? [String: Any] {
            for asks in ["ask_to_write", "ask_to_keep"] {
                section[asks] = policy != nil && section[asks] as? Bool == true
            }
            session["policy"] = section
        }
        // Nor is it one of the user's own, which their memory goes with.
        var memory = session["memory"] as? [String: Any] ?? [:]
        memory["on"] = false
        session["memory"] = memory
        // Its budget is its own, whatever the day has cost.
        session["budget_for"] = "session"
        root["session"] = session
        data = try JSONSerialization.data(withJSONObject: root, options: [.sortedKeys, .withoutEscapingSlashes])
    }
}

/// What `--run-task` writes to its report file.
public struct RunTaskReport {
    /// The report as JSON, its keys sorted. Every field is there, null where it does not apply.
    public let json: Data

    /// A run that started and is over (`watch.end` is set). `records` is nil when the session's
    /// records file was not found. `waitedForQuietMs` is how long the run waited for the keyboard
    /// and mouse to be at rest before it started (`RunTaskQuiet.wait`), nil when it did not.
    /// `preAuthorized` is whether the run counted every question as a yes given in advance.
    /// `taskGivenAt` is when the task's text was handed to the core, by the wall clock: a page
    /// the run acts on logs by the same clock, so the two can be put side by side ("typing to
    /// click").
    public init(
        task: String, model: String?, preAuthorized: Bool, watch: RunTaskWatch, records: RunTaskRecords?,
        recordsFile: URL?, waitedForQuietMs: Int?, taskGivenAt: Date? = nil
    ) {
        guard let end = watch.end else { preconditionFailure("a run is reported once it is over") }
        var fields = RunTaskReport.empty(task: task, waitedForQuietMs: waitedForQuietMs)
        switch end {
        case .taskEnded:
            switch (watch.stoppedBy, records?.taskDone) {
            // Stopped: the user's mouse or keyboard took the right to act from the agent.
            case ("takeover"?, _): fields["ended"] = "user_took_over"
            case ("displays"?, _): fields["ended"] = "displays_changed"
            // The shell could no longer tell the user's input from its own, so nobody may act.
            case ("input_unseen"?, _): fields["ended"] = "input_monitor_failed"
            // The most the configuration lets a task have (`session.limits`,
            // `session.task_max_actions`): nobody stopped it.
            case ("limit"?, _): fields["ended"] = "task_limit"
            // The stop button, the stop key, Escape twice or the word; a permission taken away;
            // a client outside the app; code the user added that failed.
            case (_?, _): fields["ended"] = "stopped"
            case (nil, true?): fields["ended"] = "done"
            case (nil, false?): fields["ended"] = "fail"
            case (nil, nil): fields["ended"] = "idle"
            }
        case .instant: fields["ended"] = "instant"
        case .asked: fields["ended"] = "asked"
        case .limit: fields["ended"] = "limit"
        case .sessionEnded(let reason):
            fields["ended"] = "error"
            fields["error"] = reason
        }
        fields["model"] = model ?? NSNull()
        fields["pre_authorized"] = preAuthorized
        fields["task_given_unix_ms"] =
            taskGivenAt.map { RunTaskReport.number(($0.timeIntervalSince1970 * 10_000).rounded() / 10) as Any } ?? NSNull()
        fields["last_text"] = watch.lastText ?? NSNull()
        fields["last_state"] = watch.lastState?.rawValue ?? NSNull()
        fields["actions_posted"] = watch.actionsPosted
        if let actions = records?.actions {
            func count(_ statuses: [String]) -> Int { statuses.reduce(0) { $0 + (actions[$1] ?? 0) } }
            // The gate's checks or the user's answer kept the rejected ones from running.
            fields["actions_refused"] = count(["rejected"])
            fields["actions_interrupted"] = count(["interrupted"])
            fields["actions"] = actions
        }
        // To a tenth of a millisecond, as the records have it.
        func tenth(_ ms: Double) -> NSDecimalNumber { RunTaskReport.number((ms * 10).rounded() / 10) }
        if let parts = records?.msByPart { fields["ms_by_part"] = parts.mapValues(tenth) }
        if let pause = records?.longestPause {
            fields["longest_pause"] =
                ["part": pause.part, "ms": tenth(pause.ms), "ms_after_start": tenth(pause.fromMs)] as [String: Any]
        }
        if let textUs = watch.textUs {
            func ms(_ atUs: Micros) -> NSDecimalNumber {
                RunTaskReport.number(Double(Int64(atUs) - Int64(textUs)) / 1000)
            }
            fields["ms_to_first_action"] = watch.firstEventUs.map(ms) ?? NSNull()
            fields["ms_to_end"] = watch.endUs.map(ms) ?? NSNull()
        }
        fields["cost_usd"] = watch.costUsd.map(RunTaskReport.number) ?? NSNull()
        if let agents = records?.agents {
            fields["agents"] = agents.map {
                [
                    "name": $0.name, "model": $0.model, "ms": $0.ms, "requests": $0.requests,
                    "cost_usd": $0.costUsd.map { RunTaskReport.number($0) as Any } ?? NSNull(),
                ] as [String: Any]
            }
        }
        fields["records"] = recordsFile?.path ?? NSNull()
        json = RunTaskReport.encode(fields)
    }

    /// A run that did not start, and why; `waitedForQuietMs` as for a run that started.
    public init(task: String, didNotStart reason: String, waitedForQuietMs: Int?) {
        var fields = RunTaskReport.empty(task: task, waitedForQuietMs: waitedForQuietMs)
        fields["did_not_start"] = reason
        json = RunTaskReport.encode(fields)
    }

    private static func empty(task: String, waitedForQuietMs: Int?) -> [String: Any] {
        let names = [
            "model", "pre_authorized", "ended", "did_not_start", "error", "last_text", "last_state", "actions_posted",
            "actions_refused", "actions_interrupted", "actions", "ms_waited_for_quiet", "ms_to_first_action",
            "ms_to_end", "ms_by_part", "longest_pause", "cost_usd", "agents", "records", "task_given_unix_ms",
        ]
        var fields = [String: Any](uniqueKeysWithValues: names.map { ($0, NSNull()) })
        fields["task"] = task
        fields["ms_waited_for_quiet"] = waitedForQuietMs ?? NSNull()
        return fields
    }

    /// JSONSerialization writes a double with all its digits (0.0042 as 0.0042000000000000006);
    /// as a decimal it writes what Swift prints.
    private static func number(_ value: Double) -> NSDecimalNumber { NSDecimalNumber(string: "\(value)") }

    private static func encode(_ fields: [String: Any]) -> Data {
        // Strings, counts, finite numbers and nulls: it always serializes.
        try! JSONSerialization.data(
            withJSONObject: fields, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    }
}
