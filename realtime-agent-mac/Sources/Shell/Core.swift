import Foundation
import ShellProtocol

/// The gate and the core of a running session, as the shell sees them. In the app it is the Rust
/// library; the shell needs no more of it than this. Its methods may be called from any thread.
public protocol Core: AnyObject, Sendable {
    /// Tells it what happened on the machine. `block` is a frame's JPEG.
    func send(event: ShellEvent, block: Data?)
    /// The session's clock, in microseconds: it runs on from the time the session was started with.
    func now() -> Micros
    /// The library's executor for this session, by the rules of its configuration, with `system` under it;
    /// `parts` is what does not change while it runs (`Executor`). Nil only for a fault of the library's own.
    func executor(parts: Data, system: ExecutorSystem) -> (any LibraryExecutor)?
    /// Ends the session and returns when no command will be delivered any more. It can take a
    /// few seconds: the session's records are written out first.
    func stop()
}

/// Starts a session: `hello` says what this shell is, `nowUs` is the shell's clock at the call.
/// `onCommand` gets each command, on a thread of the core's own, one at a time and in the order
/// to carry them out; it must hand the command on and return, and must not call the core. Throws
/// `ShellError` with the reason when the session cannot start.
public typealias CoreStart = (
    _ hello: Hello, _ nowUs: Micros, _ onCommand: @escaping @Sendable (ShellCommand) -> Void
) throws -> Core

/// Why something the shell was asked for cannot be done, in words for the user.
public struct ShellError: Worded, Equatable, CustomStringConvertible {
    public let wording: Wording

    public init(_ wording: Wording) {
        self.wording = wording
    }

    /// The same in every language: what is not for the user, or not in words of ours.
    public init(_ reason: String) {
        self.init(Wording(reason))
    }

    /// In English.
    public var reason: String { wording.english }
    public var description: String { reason }
}
