import Foundation
import Shell
import ShellProtocol

/// `RealtimeAgent --mcp [--socket PATH]`: what an MCP client such as Claude Code or Codex starts,
/// on this Mac or over ssh (docs/use/mcp.md). It relays the client's standard input and output to the
/// app's MCP socket (`McpRelay`), and starts the app when its socket is not there. With `--socket`,
/// for the self-test's own socket, it never starts the app. It never captures the
/// screen or posts input itself: started by the client, it would not have the app's permissions.
enum McpCommand {
    /// How long the app has to start and open its socket.
    static let waitSeconds = 15.0

    static func run(arguments: [String]) -> Never {
        var socket = AppFile.mcp.within(AppFile.home)
        // The app serves the standard path only: for another one, starting it cannot help, and
        // would start a session on the user's configuration for nothing.
        var startsApp = true
        var rest = arguments.dropFirst()
        while let name = rest.popFirst() {
            switch name {
            case "--mcp": continue
            case "--socket" where rest.first.map { !$0.isEmpty } == true:
                socket = URL(fileURLWithPath: rest.removeFirst())
                startsApp = false
            default: fail("`\(name)` is not an argument of --mcp, which takes only --socket PATH")
            }
        }
        // A client that goes away while an answer is written must not end this with a signal.
        signal(SIGPIPE, SIG_IGN)
        let app = Bundle.main.bundleURL
        let why = McpRelay.run(socket: socket, input: STDIN_FILENO, output: STDOUT_FILENO, waitSeconds: waitSeconds) {
            // Through LaunchServices, in the background: the app is then its own responsible
            // process, with the permissions granted to it. A binary outside a bundle has no app.
            guard startsApp, app.pathExtension == "app" else { return }
            let open = Process()
            open.executableURL = URL(fileURLWithPath: "/usr/bin/open")
            open.arguments = ["-g", app.path]
            try? open.run()
            open.waitUntilExit()
        }
        if let why { fail(why) }
        exit(0)
    }

    private static func fail(_ why: String) -> Never {
        FileHandle.standardError.write(Data("RealtimeAgent --mcp: \(why)\n".utf8))
        exit(1)
    }
}
