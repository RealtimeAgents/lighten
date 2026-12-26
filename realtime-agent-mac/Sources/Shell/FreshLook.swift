import Foundation

/// Whether the app has a permission once it has opened again. The answer a process gets may stay what it
/// was when it began: of Screen Recording (`ScreenAccess`), and of the microphone once that was refused;
/// another process of the same app, begun now, is told how it is now. The system goes by the app that
/// began it.
public final class FreshLook: @unchecked Sendable {
    /// With it and the name of a permission the app's program only answers, by how it ends, and shows nothing.
    public static let argument = "--has-permission"
    public static func answer(_ arguments: [String]) -> Never {
        let name = arguments.drop { $0 != argument }.dropFirst().first
        exit(name.flatMap(Permission.init)?.granted == true ? 0 : 1)
    }

    private static let looks = Dictionary(
        uniqueKeysWithValues: Permission.allCases.map { ($0, FreshLook(at: $0, program: Bundle.main.executableURL)) })
    public static func at(_ permission: Permission) -> FreshLook { looks[permission]! }

    private let permission: Permission
    private let program: URL?
    private let lock = NSLock()
    private var asked = false
    private var looking = false
    private var seen = false

    public init(at permission: Permission, program: URL?) {
        self.permission = permission
        self.program = program
    }

    /// The user was asked for the permission: from now on there is something to look for.
    public func begin() { lock.withLock { asked = true } }

    /// As the last look found it. It begins the next one unless that is under way.
    public var granted: Bool {
        lock.withLock {
            if asked, !seen, !looking, let program {
                looking = true
                DispatchQueue.global(qos: .userInitiated).async { [self] in
                    let has = finds(by: program)
                    lock.withLock { (seen, looking) = (has, false) }
                }
            }
            return seen
        }
    }

    /// The answer of a look taken now: from any thread but the main one.
    public func now() -> Bool {
        guard let program, finds(by: program) else { return false }
        lock.withLock { seen = true }
        return true
    }

    private func finds(by program: URL) -> Bool { Self.ends(program, [Self.argument, permission.rawValue]) == 0 }

    /// How a program ends, or nil when it could not be started.
    static func ends(_ program: URL, _ arguments: [String]) -> Int32? {
        let process = Process()
        process.executableURL = program
        process.arguments = arguments
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { return nil }
        process.waitUntilExit()
        return process.terminationStatus
    }
}
