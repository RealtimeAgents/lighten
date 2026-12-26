// One agent posts input on a Mac at a time.
//
// It is an exclusive flock on a file at a fixed path in the user's home: the lock belongs to the
// open file, so a process that crashes or is killed lets go at once.

import Darwin
import Foundation
import ShellProtocol

/// The right to post input on this Mac, held by one process at a time: two agents typing into
/// the same screen fight over it, and an agent that types this app's command into a terminal
/// must not start a second one behind the first one's back.
public final class ActingLock {
    /// Where every copy of the app takes it, whatever its bundle: in the folder of the user's app.
    public static var path: URL { AppFile.acting.within(AppFile.home) }

    private let descriptor: Int32

    /// Takes the lock at `path`, or throws `PostError` saying why it cannot: another process
    /// holds it (named by its process number when the file says it), or the file cannot be made.
    public init(path: URL) throws {
        try? FileManager.default.createDirectory(
            at: path.deletingLastPathComponent(), withIntermediateDirectories: true)
        let descriptor = open(path.path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
        guard descriptor >= 0 else {
            throw PostError(.words("input.no_lock", ["file": path.path, "why": String(cString: strerror(errno))]))
        }
        guard flock(descriptor, LOCK_EX | LOCK_NB) == 0 else {
            let holder = (try? String(contentsOf: path, encoding: .utf8))?
                .trimmingCharacters(in: .whitespacesAndNewlines)
            close(descriptor)
            throw PostError(
                holder.flatMap(Int.init).map { .words("input.other_acts_as", ["process": $0]) } ?? .words("input.other_acts"))
        }
        // Who holds it, for the message of the next one that tries.
        let pid = Data("\(getpid())\n".utf8)
        ftruncate(descriptor, 0)
        _ = pid.withUnsafeBytes { pwrite(descriptor, $0.baseAddress, pid.count, 0) }
        self.descriptor = descriptor
    }

    deinit {
        // Closing the file lets go of the lock.
        close(descriptor)
    }

    /// The lock at `path` for this process: taken the first time it is asked for and held until
    /// the process ends, so a session that starts again in the same process finds it its own.
    public static func forThisProcess() throws -> ActingLock {
        try taking.withLock {
            if let held { return held }
            let taken = try ActingLock(path: path)
            held = taken
            return taken
        }
    }

    private static let taking = NSLock()
    // Read and written with `taking` held.
    private nonisolated(unsafe) static var held: ActingLock?
}
