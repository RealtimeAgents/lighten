// Letting go of what the agent holds when the app crashes or is killed.
//
// A posted key or button stays down until somebody posts its release, and a process that is gone
// posts nothing. So the app starts a helper, its own program with `--let-go`, and tells it over a
// pipe what is down each time that changes. The system closes the pipe when the app ends, however
// it ends: the helper then lets go of what it was told last, and ends too.

import CoreGraphics
import Darwin
import Foundation
import ShellProtocol

/// Passes events on to `sink`, and tells `tell` what they leave down each time that
/// changes: of a press before it is posted, of a release after. A process that dies between the
/// two has told of too much, never of too little, and a release of a key that is up does nothing.
public final class LetGoSink: EventSink {
    private let sink: EventSink
    private let tell: (Held) -> Void
    private var down = Held()

    public init(_ sink: EventSink, tell: @escaping (Held) -> Void) {
        self.sink = sink
        self.tell = tell
    }

    public var pointer: CGPoint { sink.pointer }

    public func post(_ step: Step) throws {
        var after = down
        after.note(step)
        let presses = after.count > down.count
        if presses { tell(after) }
        do {
            try sink.post(step)
        } catch {
            if presses { tell(down) }
            throw error
        }
        if !presses, after != down { tell(after) }
        down = after
    }
}

/// What the app said last is down, taken from the pipe piece by piece.
public struct LastHeld {
    private var line = Data()
    /// What came after the last line end.
    private var rest = Data()

    public init() {}

    public mutating func take(_ bytes: Data) {
        rest.append(bytes)
        let lines = rest.split(separator: LastHeld.lineEnd, omittingEmptySubsequences: false)
        guard lines.count > 1 else { return }
        line = Data(lines[lines.count - 2])
        rest = Data(lines[lines.count - 1])
    }

    /// What there is to let go of when the pipe closes: nothing when nothing was ever held. A
    /// line without its end is left out: the app was gone before it did what the line says.
    public func held() throws -> Held {
        guard !line.isEmpty else { return Held() }
        let told = try JSONDecoder().decode(Told.self, from: line)
        return Held(
            keys: told.keys.map {
                Key(
                    name: $0.name, code: $0.code, modifier: CGEventFlags(rawValue: $0.modifier),
                    own: CGEventFlags(rawValue: $0.own))
            }, buttons: told.buttons)
    }

    /// The line that says `held` is down now.
    public static func line(_ held: Held) -> Data {
        let told = Told(
            keys: held.keys.map {
                Told.Key(name: $0.name, code: $0.code, modifier: $0.modifier.rawValue, own: $0.own.rawValue)
            }, buttons: held.buttons)
        // Strings and whole numbers: it always encodes.
        return try! JSONEncoder().encode(told) + [lineEnd]
    }

    private struct Told: Codable {
        struct Key: Codable {
            var name: String
            var code: UInt16
            var modifier: UInt64
            var own: UInt64
        }
        var keys: [Key]
        var buttons: [Button]
    }

    private static let lineEnd = UInt8(ascii: "\n")
}

/// The app's helper process, as the app sees it.
public final class LetGoHelper: @unchecked Sendable {
    /// What starts the app's program as the helper.
    public static let argument = "--let-go"

    private let process = Process()
    private let pipe = Pipe()

    /// Starts `program`, which reads what `tell` says on its standard input.
    public init(program: URL, arguments: [String] = [LetGoHelper.argument]) throws {
        let end = pipe.fileHandleForWriting.fileDescriptor
        // Held open by another child of this process, the pipe would not close when this one ends.
        _ = fcntl(end, F_SETFD, FD_CLOEXEC)
        // With the helper gone, telling it something is an error and not a signal that ends the app.
        _ = fcntl(end, F_SETNOSIGPIPE, 1)
        process.executableURL = program
        process.arguments = arguments
        process.standardInput = pipe
        try process.run()
    }

    public var pid: Int32 { process.processIdentifier }

    /// Says what is down from now on. It waits for nothing: the pipe keeps it until it is read.
    public func tell(_ held: Held) {
        let line = LastHeld.line(held)
        _ = line.withUnsafeBytes { write(pipe.fileHandleForWriting.fileDescriptor, $0.baseAddress, line.count) }
    }

    /// The system's sink for a session of the app, with the app's helper told what is down.
    /// Throws as `SystemEventSink` does.
    public static func sink() throws -> EventSink {
        let system = try SystemEventSink()
        // It does not start when the app's file is gone, as while an update replaces it. The
        // session acts all the same, and lets go by itself in every ordinary end.
        guard let helper = forThisProcess() else { return system }
        return LetGoSink(system, tell: helper.tell)
    }

    /// The one helper of this process, started when it is first asked for, and again when it is
    /// gone; nil when it does not start.
    public static func forThisProcess() -> LetGoHelper? {
        starting.withLock {
            if let started, started.process.isRunning { return started }
            started = Bundle.main.executableURL.flatMap { try? LetGoHelper(program: $0) }
            return started
        }
    }

    private static let starting = NSLock()
    // Read and written with `starting` held.
    private nonisolated(unsafe) static var started: LetGoHelper?

    /// The helper's whole life: hears what is down until the app is gone, lets go of it and ends.
    public static func work() -> Never {
        // What ends the app by its name (`killall`) or from its terminal reaches this process too.
        for name in [SIGHUP, SIGINT, SIGTERM] { signal(name, SIG_IGN) }
        do {
            let sink = try SystemEventSink(takesLock: false)
            var last = LastHeld()
            var bytes = [UInt8](repeating: 0, count: 4096)
            while true {
                let count = read(STDIN_FILENO, &bytes, bytes.count)
                guard count > 0 else { break }
                last.take(Data(bytes[..<count]))
            }
            let steps = try last.held().release(at: sink.pointer)
            for step in steps { try sink.post(step) }
            // The system may drop what a process posted right before its end.
            if !steps.isEmpty { usleep(200_000) }
            exit(0)
        } catch {
            FileHandle.standardError.write(Data("RealtimeAgent \(argument): \(error)\n".utf8))
            exit(1)
        }
    }
}
