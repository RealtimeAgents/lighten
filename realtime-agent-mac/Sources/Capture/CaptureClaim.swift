import Foundation
import os

/// The system's capture service, for one running copy of this app at a time.
///
/// The service (`replayd`) tells its clients apart by the app they are, not by the process, and keeps
/// one of each. A copy that connects while another has no stream running takes its place; that one
/// connects anew at once and takes it back, over a thousand times a second for as long as both run:
/// neither gets a picture, and neither an error (two copies in different folders, macOS 14.6).
/// While the other one's stream runs nothing happens until one of them quits: then the streams of the
/// one that stays end. Once connected a copy stays so, though it captures nothing any more. The same is
/// in https://github.com/anthropics/claude-code/issues/106223. So the first copy that asks the service
/// for something has it until it quits, and another one does not ask: it says what stands in its way.
///
/// It is a lock on a file, which ends with the process, whatever becomes of that, as the one on
/// acting is (`ActingLock` in Sources/Input). That one is for every copy of the app that acts; this one
/// goes by the app's identifier, as the service does, and is for a copy that only looks too.
final class CaptureClaim: Sendable {
    /// This process's. A program that is no app is known to the service by its file.
    static let own = {
        let app = Bundle.main
        let program = app.executablePath ?? CommandLine.arguments[0]
        let name = (app.bundleIdentifier ?? program).replacingOccurrences(of: "/", with: "_")
        let folder = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        return CaptureClaim(
            file: folder.appendingPathComponent("\(name).capture"), app: app.bundleIdentifier == nil ? program : app.bundlePath)
    }()

    private let file: URL
    private let app: String
    /// The file with the lock, once this process has it.
    private let held = OSAllocatedUnfairLock<Int32?>(initialState: nil)

    /// `app` is where this copy is, for the user of another one.
    init(file: URL, app: String) {
        self.file = file
        self.app = app
    }

    deinit {
        if let file = held.withLock({ $0 }) { close(file) }
    }

    /// Nil when this process has the service, from now on; else where the copy is that has it, empty
    /// when that is not known.
    func takenBy() -> String? {
        held.withLock { held in
            if held != nil { return nil }
            // Not for the programs this one starts: the lock would stay with them.
            let opened = open(file.path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
            guard opened >= 0 else { return nil }
            if flock(opened, LOCK_EX | LOCK_NB) != 0, errno == EWOULDBLOCK {
                defer { close(opened) }
                var bytes = [UInt8](repeating: 0, count: Int(PATH_MAX))
                let count = pread(opened, &bytes, bytes.count, 0)
                return String(decoding: bytes.prefix(max(0, count)), as: UTF8.self)
            }
            let bytes = Array(app.utf8)
            ftruncate(opened, 0)
            pwrite(opened, bytes, bytes.count, 0)
            held = opened
            return nil
        }
    }
}
