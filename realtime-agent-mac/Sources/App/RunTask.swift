// `--run-task TEXT --out FILE [--limit SECONDS] [--model NAME] [--pre-authorized]`: one task, run as
// the app runs one, from its text to its end, with a report in FILE (`RunTaskReport`). The user
// starts it on purpose and watches: the real configuration and its keys, capture of the display
// the window in front is on, real input and the overlay on the screen; no hot key is taken and nothing is added to the
// menu bar. `--pre-authorized` is for benchmark and test runs whose task grants what it asks for:
// no question before an action is shown, and each counts as a yes given in advance.

import AppKit
import ApplicationServices
import Input
import RustParts
import Shell
import ShellProtocol

/// Nanoseconds of the machine's uptime, the scale of the session's clock.
func uptimeNs() -> UInt64 { DispatchTime.now().uptimeNanoseconds }

enum RunTask {
    /// Since the last input, the real keyboard's and mouse's included.
    static var idleSeconds: Double {
        CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: CGEventType(rawValue: ~0)!)
    }

    /// Call it on the main thread. It exits when the run is over.
    static func run(arguments: [String]) -> Never {
        let asked: RunTaskArguments
        do {
            asked = try RunTaskArguments(arguments: arguments)
        } catch {
            // The report goes where `--out` says, when it says.
            guard let flag = arguments.firstIndex(of: "--out"), arguments.count > flag + 1 else {
                FileHandle.standardError.write(Data("RealtimeAgent --run-task: \(error)\n".utf8))
                exit(2)
            }
            let text = arguments.firstIndex(of: "--run-task").flatMap {
                arguments.indices.contains($0 + 1) ? arguments[$0 + 1] : nil
            }
            write(
                RunTaskReport(task: text ?? "", didNotStart: "\(error)", waitedForQuietMs: nil).json,
                to: URL(fileURLWithPath: arguments[flag + 1]))
            exit(2)
        }

        // Before a window exists; checked again, without waiting, before the task's text is sent.
        let waitStartNs = DispatchTime.now().uptimeNanoseconds
        let restless = RunTaskQuiet.wait(idleSeconds: { idleSeconds }, sleep: { Thread.sleep(forTimeInterval: $0) })
        let waitedMs = Int((DispatchTime.now().uptimeNanoseconds - waitStartNs) / 1_000_000)
        func refuse(_ reason: String) -> Never {
            write(RunTaskReport(task: asked.text, didNotStart: reason, waitedForQuietMs: waitedMs).json, to: asked.out)
            exit(0)
        }
        if let restless { refuse(restless) }
        let config: RunTaskConfig
        let sink: EventSink
        do {
            let start = try Configuration.standard.pages.start()
            config = try RunTaskConfig(
                config: start.config.data, main: start.main, model: asked.model,
                preAuthorized: asked.preAuthorized, policy: asked.policy)
            sink = try LetGoHelper.sink()
        } catch {
            refuse("\(error)")
        }
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        TaskRun.start(
            TaskRun.Setup(
                task: asked.text, limitSeconds: asked.limitSeconds, config: config, sink: sink,
                shellVersion: "realtime-agent-mac \(version ?? "unbundled") run-task", passesUserInput: true,
                checksQuiet: true, waitedForQuietMs: waitedMs, overlayHidesWhenIdle: false,
                finish: { RunTask.write($0, to: asked.out) }))
    }

    static func write(_ report: Data, to out: URL) {
        do {
            try report.write(to: out)
        } catch {
            FileHandle.standardError.write(
                Data("RealtimeAgent --run-task: the report was not written: \(error)\n".utf8))
        }
    }
}

/// One run: a session, the task's text once the screen has been seen, and the report at the end.
@MainActor
final class TaskRun {
    struct Setup {
        var task: String
        var limitSeconds: Double
        var config: RunTaskConfig
        var sink: EventSink
        var shellVersion: String
        /// Whether the user's mouse and keyboard reach the session. The self-test keeps them from
        /// it: nobody started it, and the user's input would take the task over.
        var passesUserInput: Bool
        /// Whether the keyboard and mouse must also be at rest (`RunTaskQuiet`) when the task's
        /// text is sent. The configuration and the keys are read after the first look, and a
        /// keychain prompt is answered with the mouse. The self-test posts nothing and checks not.
        var checksQuiet: Bool
        /// How long the run waited for that rest before it began, for the report; nil when it did
        /// not wait.
        var waitedForQuietMs: Int?
        var overlayHidesWhenIdle: Bool
        /// Gets the report.
        var finish: @MainActor (_ report: Data) -> Void
    }

    private let setup: Setup
    private let state = RunState()
    private var session: ShellSession?
    private var core: Watched?
    private var recordsFile: URL?
    /// When the task's text went to the core, by the wall clock, for the report.
    private var taskGivenAt: Date?
    private var ending = false

    private init(_ setup: Setup) {
        self.setup = setup
    }

    /// A run of its own process: call it on the main thread. It exits when the run is over.
    nonisolated static func start(_ setup: Setup) -> Never {
        MainActor.assumeIsolated {
            let app = NSApplication.shared
            // In the background from the first moment: the overlay's panels take no focus.
            app.setActivationPolicy(.accessory)
            var once = setup
            once.finish = { report in
                setup.finish(report)
                exit(0)
            }
            let run = TaskRun(once)
            let launched = Launched { run.launch() }
            app.delegate = launched
            withExtendedLifetime(launched) { app.run() }
        }
        exit(0)
    }

    private func launch() {
        state.onEnd = { DispatchQueue.main.async { MainActor.assumeIsolated { self.ended() } } }
        var options = ShellSession.Options(
            shellVersion: setup.shellVersion,
            permissions: Permissions(
                screenRecording: Permission.screenRecording.granted ? .granted : .denied,
                accessibility: Permission.accessibility.granted ? .granted : .denied, microphone: .undetermined),
            voiceRules: .library, overlayRules: RustOverlay.init)
        options.registersHotkeys = false
        options.installsMenuBarItem = false
        options.overlay.hideWhenIdle = setup.overlayHidesWhenIdle
        options.privacy = .system(config: setup.config.data)
        do {
            session = try ShellSession(
                options: options, sink: WatchedSink(sink: setup.sink, state: state),
                core: { [state, setup] hello, nowUs, onCommand in
                    state.anchor(nowUs: nowUs)
                    let core = try RustCore(
                        config: setup.config.data, hello: hello, nowUs: nowUs, chatGPT: .standard
                    ) { command in
                        if state.saw(command) { onCommand(command) }
                    }
                    let watched = Watched(core: core, state: state, passesUserInput: setup.passesUserInput)
                    self.core = watched
                    return watched
                },
                onMenu: { _ in }, onEnded: { _ in })
        } catch {
            return didNotStart("\(error)")
        }
        recordsFile = core?.recordsFile

        Thread.detachNewThread { [self, state] in
            let seen = state.waitForPicture(seconds: 15)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard seen else {
                        return self.didNotStart(
                            "no picture of the screen came within 15 seconds; is Screen Recording granted to this app?")
                    }
                    if self.setup.checksQuiet, let reason = RunTaskQuiet.refusal(idleSeconds: RunTask.idleSeconds) {
                        return self.didNotStart(reason)
                    }
                    self.taskGivenAt = Date()
                    self.core?.send(event: .userText(text: self.setup.task), block: nil)
                    DispatchQueue.main.asyncAfter(deadline: .now() + self.setup.limitSeconds) {
                        MainActor.assumeIsolated { if self.state.limitReached() { self.ended() } }
                    }
                }
            }
        }
    }

    /// The run is over. The gate stops first: what it still has queued is dropped, what the agent
    /// holds is let go of, and no action goes to the executor any more (`RunTaskWatch.carriesOut`).
    /// When the task ended or asked, the session then runs on a little: its last reply's cost
    /// comes after the reply's `done` or `ask`.
    private func ended() {
        guard !ending else { return }
        ending = true
        core?.send(event: .stopButton, block: nil)
        let grace = [.taskEnded, .asked].contains(state.watch.end) ? 2.0 : 0
        DispatchQueue.main.asyncAfter(deadline: .now() + grace) {
            MainActor.assumeIsolated {
                // Lets go of every key and button first; the core writes its records out.
                self.session?.stop()
                let records = self.recordsFile.flatMap { try? Configuration.standard.pages.runRecords($0) }
                let report = RunTaskReport(
                    task: records?.task ?? self.setup.task, model: self.setup.config.model,
                    preAuthorized: self.setup.config.preAuthorized, watch: self.state.watch, records: records,
                    recordsFile: self.recordsFile, waitedForQuietMs: self.setup.waitedForQuietMs,
                    taskGivenAt: self.taskGivenAt)
                self.setup.finish(report.json)
            }
        }
    }

    private func didNotStart(_ reason: String) {
        guard !ending else { return }
        ending = true
        session?.stop()
        setup.finish(
            RunTaskReport(task: setup.task, didNotStart: reason, waitedForQuietMs: setup.waitedForQuietMs).json)
    }
}

/// Runs `work` once the application has launched.
private final class Launched: NSObject, NSApplicationDelegate {
    private let work: @MainActor () -> Void

    init(_ work: @escaping @MainActor () -> Void) {
        self.work = work
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        MainActor.assumeIsolated { work() }
    }
}

/// The run's watch, which the core's thread, the session's threads and the main thread all reach.
private final class RunState: @unchecked Sendable {
    /// Set before the session starts.
    var onEnd: (@Sendable () -> Void)?
    private let lock = NSLock()
    private var current = RunTaskWatch()
    /// Whether a picture of the screen has gone to the core.
    private var pictureSent = false
    /// The session's clock at the start and the machine's uptime then: the session's clock is
    /// the uptime from there, so the times in the executor's reports are on it too.
    private var startedUs: Micros = 0
    private var startedNs: UInt64 = 0

    var watch: RunTaskWatch { lock.withLock { current } }

    /// Before the core starts: its first commands come before it has returned.
    func anchor(nowUs: Micros) {
        lock.withLock {
            startedUs = nowUs
            startedNs = uptimeNs()
        }
    }

    /// Waits until a picture of the screen has gone to the core; false when `seconds` pass first.
    func waitForPicture(seconds: Double) -> Bool {
        let end = uptimeNs() + UInt64(seconds * 1_000_000_000)
        while !lock.withLock({ pictureSent }) {
            if uptimeNs() >= end { return false }
            usleep(2000)
        }
        return true
    }

    /// Returns whether the event ended the run.
    func sent(_ event: ShellEvent, _ block: Data?) -> Bool {
        lock.withLock {
            if case .frame = event, block != nil { pictureSent = true }
            let before = current.end
            current.sent(event, atUs: now())
            return before == nil && current.end != nil
        }
    }

    /// Returns whether the shell carries the command out.
    func saw(_ command: ShellCommand) -> Bool {
        let (ended, carriedOut) = lock.withLock {
            let before = current.end
            current.received(command, atUs: now())
            return (before == nil && current.end != nil, current.carriesOut(command))
        }
        if ended { onEnd?() }
        return carriedOut
    }

    func eventPosted() {
        lock.withLock { current.eventPosted(atUs: now()) }
    }

    /// Whether the limit is what ended the run.
    func limitReached() -> Bool {
        lock.withLock {
            let before = current.end
            current.limitReached(atUs: now())
            return before == nil
        }
    }

    /// With the lock held.
    private func now() -> Micros { startedUs + (uptimeNs() - startedNs) / 1000 }
}

/// Stands between the session and the Rust core: what goes to the core passes the run's watch.
private final class Watched: Core, @unchecked Sendable {
    private let core: RustCore
    private let state: RunState
    private let passesUserInput: Bool

    init(core: RustCore, state: RunState, passesUserInput: Bool) {
        self.core = core
        self.state = state
        self.passesUserInput = passesUserInput
    }

    func send(event: ShellEvent, block: Data?) {
        switch event {
        case .userInput, .escapeTwice: if !passesUserInput { return }
        default: break
        }
        let ended = state.sent(event, block)
        core.send(event: event, block: block)
        // Once the core has it: the end stops the session, which must not come before the event.
        if ended { state.onEnd?() }
    }

    func now() -> Micros { core.now() }

    func executor(parts: Data, system: ExecutorSystem) -> (any LibraryExecutor)? { core.executor(parts: parts, system: system) }

    func stop() { core.stop() }

    var recordsFile: URL? { core.recordsFile }
}

/// Passes the session's events on to the system, and tells the run's watch of each the system took.
private final class WatchedSink: EventSink {
    private let sink: EventSink
    private let state: RunState

    init(sink: EventSink, state: RunState) {
        self.sink = sink
        self.state = state
    }

    var pointer: CGPoint { sink.pointer }

    func post(_ step: Step) throws {
        try sink.post(step)
        state.eventPosted()
    }
}
