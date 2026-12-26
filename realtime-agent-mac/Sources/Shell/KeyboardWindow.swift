import Foundation
import ShellProtocol

/// What an app says when it is asked which of its windows has the keyboard.
public enum KeyboardAnswer: Equatable, Sendable {
    /// This one, by the window server's number.
    case window(UInt32)
    /// None of them, or the app may not be asked.
    case noWindow
    /// It did not answer in time.
    case silence
}

/// Which window of the app in front has the keyboard: the one a frame says is in front. The
/// topmost one (`Frontmost.frontWindow`) can be a strip a browser shows while the pointer rests on
/// a link, or the suggestions under a field; it stands in where the app says nothing.
///
/// The app is asked only when its windows or their order are not what they were at its last answer,
/// and never while it has one window. The keyboard can move between windows that stay as they are:
/// from a bubble to the page it hangs on, which it stays above, or from a palette to its document.
/// The app is not asked for that: every read of the controls asks it what has the keyboard, for
/// the password field that may be, and is told the window in the same request
/// (`ElementTable.keyboard`, handed on with `heard`). Such a move changes the picture, and a
/// changed picture is read.
final class KeyboardWindow: @unchecked Sendable {
    /// A frame waits this long for the answer, and once for the same windows; a later answer
    /// serves the frames after it.
    static let patience = 0.02

    private struct Windows: Equatable {
        let pid: Int64
        /// Their numbers, front to back.
        let order: [UInt32]
    }

    private struct State {
        /// The windows of the app in front, as the newest frame had them.
        var windows: Windows?
        /// The one of that app that had the keyboard when it was last known.
        var known: UInt32?
        /// There is nothing to ask about these windows.
        var settled = false
        /// A frame has waited for the answer about these windows.
        var waited = false
        /// A question is out, about these windows or those before them: no other is sent.
        var asking = false
    }

    private let ask: @Sendable (Int64) -> KeyboardAnswer
    private let queue = DispatchQueue(label: "io.github.realtimeagents.agent.keyboard-window", qos: .userInitiated)
    private let lock = NSLock()
    private var state = State()

    /// `ask` asks the app of a process and may take longer than a frame waits.
    init(ask: @escaping @Sendable (Int64) -> KeyboardAnswer) {
        self.ask = ask
    }

    /// The window of `front`, the app in front, that has the keyboard: as it says; when it has not
    /// answered in time, the last one known, while it is on the screen; else the one `front` has.
    /// `onScreen` are the windows on the screen, front to back. Without `asks` nothing is asked.
    func window(of front: Frontmost, among onScreen: [OnScreenWindow], asks: Bool) async -> Window? {
        let its = onScreen.filter { $0.pid == front.pid && $0.isBelowDock }
        let windows = Windows(pid: front.pid, order: its.map(\.id))
        let (question, waits) = lock.withLock { () -> (Bool, Bool) in
            if state.windows != windows {
                if state.windows?.pid != windows.pid { state.known = nil }
                if its.count == 1 { state.known = its[0].id }
                state.windows = windows
                state.settled = its.count < 2
                state.waited = false
            }
            guard asks, !state.settled, !state.asking else { return (false, false) }
            let first = !state.waited
            state.asking = true
            state.waited = true
            return (true, first)
        }
        if question { await put(about: windows, waits: waits) }
        let known = lock.withLock { state.known }
        guard let window = its.first(where: { $0.id == known }) else { return front.window }
        return Window(id: window.id, title: window.title)
    }

    /// The app said in a read of its controls that `window` has the keyboard. `front` and
    /// `onScreen` are what the read was for; whether the window is another one than `front` has.
    func heard(_ window: UInt32, of front: Frontmost, among onScreen: [OnScreenWindow]) -> Bool {
        let order = onScreen.filter { $0.pid == front.pid && $0.isBelowDock }.map(\.id)
        return lock.withLock {
            guard order.contains(window), state.windows == Windows(pid: front.pid, order: order) else { return false }
            state.known = window
            state.settled = true
            return window != front.window?.id
        }
    }

    /// Asks the app, and returns once it answered or `patience` is over; without `waits` at once.
    private func put(about windows: Windows, waits: Bool) async {
        guard waits else { return queue.async { self.hear(about: windows) } }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            let wait = Wait(continuation)
            queue.async {
                self.hear(about: windows)
                wait.end()
            }
            DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + KeyboardWindow.patience) {
                wait.end()
            }
        }
    }

    /// Asks the app and keeps what it says, unless its windows are others by then.
    private func hear(about windows: Windows) {
        let answer = ask(windows.pid)
        lock.withLock {
            state.asking = false
            guard state.windows == windows else { return }
            switch answer {
            case .silence: break
            case .window(let id) where windows.order.contains(id):
                state.known = id
                state.settled = true
            case .window, .noWindow:
                state.known = nil
                state.settled = true
            }
        }
    }
}

/// A frame's wait, which ends once: with the answer or with its time.
private final class Wait: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Void, Never>?

    init(_ continuation: CheckedContinuation<Void, Never>) {
        self.continuation = continuation
    }

    func end() {
        let waiting = lock.withLock { () -> CheckedContinuation<Void, Never>? in
            defer { continuation = nil }
            return continuation
        }
        waiting?.resume()
    }
}
