import AppKit
import Input
import Overlay
import Shell
import ShellProtocol

/// Runs the app as its arguments say: with none the menu-bar app itself, with one of those below only what
/// that asks for. Called first and on the main thread; the process ends with it.
public func start(arguments: [String]) -> Never {
    // Every part says its words through the library. What is run from a script stays with English.
    Words.say = RustCore.words
    // And finds the app's files where the library has them.
    AppFile.find = RustCore.place
    AppFile.home = RustCore.home
    // `--has-permission NAME` answers whether the system gives the app that permission (Shell/FreshLook.swift).
    if arguments.contains(FreshLook.argument) { FreshLook.answer(arguments) }
    // `--let-go` lets go of what the app held once the app is gone (Input/LetGo.swift).
    if arguments.contains(LetGoHelper.argument) { LetGoHelper.work() }
    // `--run-task TEXT --out FILE [--limit SECONDS] [--model NAME]` runs one task and exits (RunTask.swift).
    if arguments.contains("--run-task") { RunTask.run(arguments: arguments) }
    // `--mcp [--socket PATH]` relays an MCP client to the running app (McpCommand.swift).
    if arguments.contains("--mcp") { McpCommand.run(arguments: arguments) }

    // A menu-bar app: no Dock icon unless its window is open.
    let app = NSApplication.shared
    let delegate = MainActor.assumeIsolated { AppDelegate() }
    app.delegate = delegate
    app.setActivationPolicy(.accessory)
    withExtendedLifetime(delegate) { app.run() }
    exit(0)
}
