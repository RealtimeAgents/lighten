import CoreGraphics
import Foundation
import Input
import Overlay
import ShellProtocol

/// The library's executor (`ra_executor` in `ra_embed.h`), the same one that every system's app has: which
/// way an action is done, what is asked first, how it is posted and what is reported. Its methods may be
/// called from any thread.
public protocol LibraryExecutor: Sendable {
    /// What the shell tells it, as JSON.
    func tell(_ said: Data)
    /// Ends its work for good: the action at work stops before its next event and is reported, a borrowed
    /// pointer is put back, everything that is down is let go, and an action handed over later posts
    /// nothing. Returns when that is done.
    func close()
}

/// Where an action may land: in no app the user keeps out of the picture, and only in the apps they
/// allow.
public struct Landing: Equatable, Sendable, Encodable {
    /// Bundle identifiers (`CaptureSettings.excludedApps`).
    public var excluded: [String]
    public var allowed: AllowedApps

    public init(excluded: [String] = [], allowed: AllowedApps = .all) {
        self.excluded = excluded
        self.allowed = allowed
    }
}

/// Carries out the actions the gate hands over: the library's executor with this Mac under it
/// (`ExecutorSystem`), and what the session tells it. Its methods return at once and may be called from any
/// thread.
public final class Executor: @unchecked Sendable {
    /// Nil only for a fault of the library's own, which has ended the session: nothing is done then.
    private let library: (any LibraryExecutor)?
    private let sink: EventSink
    /// The controls the frames told last, and whether the library knows them. It is told right before an
    /// action, and only what is new: to write down a few hundred takes milliseconds.
    private let lock = NSLock()
    private var table: ElementTable?
    private var isTold = true

    /// `sink` is where the events go; `now` is the session's clock in microseconds. `hotkeys` are
    /// the combinations that are hot keys of this app's own: an action that would press one is
    /// refused, as is one that would press one of `SystemShortcuts`.
    public init(
        core: Core, sink: EventSink, keys: KeyMap, hotkeys: [HotkeyCombo], now: @escaping () -> Micros,
        targets: Targets = AccessibilityTargets(), controls: Controls = AccessibilityControls()
    ) {
        self.sink = sink
        let system = ExecutorSystem(core: core, sink: sink, keys: keys, now: now, targets: targets, controls: controls)
        library = core.executor(parts: Executor.json(Parts(keys: keys, hotkeys: hotkeys)), system: system)
    }

    /// Where the pointer is now, in global points.
    public var pointer: CGPoint { sink.pointer }

    /// The controls of the window in front as the newest frame lists them, nil when none were read.
    public func frontControls(_ table: ElementTable?) {
        lock.withLock {
            isTold = isTold && Listed.same(table, self.table)
            self.table = table
        }
    }

    public func mayLand(_ landing: Landing) { library?.tell(Executor.json(["landing": landing])) }

    /// One of the core's commands that are for an executor: `post`, `judge`, `typeMore`, `press`, `abort`,
    /// `release`, `allow`, and `showConfirm`, by which it knows what a yes was said to.
    public func carryOut(_ command: ShellCommand) {
        switch command {
        case .post, .judge:
            lock.withLock {
                if !isTold { library?.tell(Executor.json(["controls": table.map(Listed.init)])) }
                isTold = true
            }
        default: break
        }
        library?.tell(Executor.json(["command": command]))
    }

    /// The user said yes to the question about `actionId`. Call it before the core hears the
    /// answer, so the yes is known when the action is handed over again.
    public func userSaidYes(actionId: String) { library?.tell(Executor.json(["yes": actionId])) }

    /// See `LibraryExecutor.close`.
    public func close() { library?.close() }

    private static func json(_ value: some Encodable) -> Data {
        // Encoding fails only for a number that is not finite, and none is told (`Listed`).
        try! JSONEncoder().encode(value)
    }

    /// The table as the library reads it.
    private struct Listed: Encodable {
        var pid: Int64
        var window: UInt32
        var items: [ScreenElement]
        var secure: [Rect]

        init(_ table: ElementTable) {
            (pid, window) = (table.pid, table.windowID)
            items = table.items.map {
                ScreenElement(
                    role: $0.role, name: $0.name, value: $0.value, enabled: $0.enabled,
                    rect: Rect($0.frame) ?? Rect(x: 0, y: 0, w: 0, h: 0))
            }
            secure = table.secureFields.compactMap(Rect.init)
        }

        /// Whether the library would read the same of both.
        static func same(_ one: ElementTable?, _ other: ElementTable?) -> Bool {
            one?.pid == other?.pid && one?.windowID == other?.windowID && one?.items == other?.items
                && one?.secureFields == other?.secureFields
        }
    }

    /// What does not change while it runs.
    private struct Parts: Encodable {
        struct Never: Encodable {
            struct Held: Encodable {
                var ctrl, alt, shift, cmd: Bool
            }
            var held: Held
            var key: String
            var does: String

            /// What may be held as a key goes down whose event has these modifiers then. The key brings `own`
            /// itself, as `Q` brings shift, whether they are held besides or not.
            static func held(for modifiers: HotkeyCombo.Modifiers, own: CGEventFlags) -> [Held] {
                let brings = HotkeyCombo.Modifiers(own)
                guard modifiers.isSuperset(of: brings) else { return [] }
                let each = [HotkeyCombo.Modifiers.shift, .option].filter(brings.contains)
                return each.reduce([modifiers]) { all, one in all + all.map { $0.subtracting(one) } }.map {
                    Held(
                        ctrl: $0.contains(.control), alt: $0.contains(.option), shift: $0.contains(.shift),
                        cmd: $0.contains(.command))
                }
            }
        }

        var keys: [String: UInt16]
        var system_keys: [String]
        var never: [Never]

        init(keys map: KeyMap, hotkeys: [HotkeyCombo]) {
            let all = map.all
            keys = Dictionary(all.map { ($0.name, $0.code) }, uniquingKeysWith: { first, _ in first })
            system_keys = KeyMap.names.filter { KeyMap.systemKey($0) != nil }
            // The system gives a hot key to the app that registered it, whoever pressed it: an action that
            // pressed the key that says yes to a question would be the agent answering its own.
            let own = hotkeys.map { ($0, "\($0.display) is a hot key of this app's own") }
            never = (own + SystemShortcuts.neverPressed(keys: map)).flatMap { combo, does in
                all.filter { UInt32($0.code) == combo.keyCode }.flatMap { key in
                    Never.held(for: combo.modifiers, own: key.own).map { Never(held: $0, key: key.name, does: does) }
                }
            }
        }
    }
}

extension HotkeyCombo.Modifiers {
    /// Those of the flags that a hot key has.
    fileprivate init(_ flags: CGEventFlags) {
        let known: [(CGEventFlags, HotkeyCombo.Modifiers)] = [
            (.maskControl, .control), (.maskAlternate, .option), (.maskShift, .shift), (.maskCommand, .command),
        ]
        self = known.reduce(into: []) { if flags.contains($1.0) { $0.insert($1.1) } }
    }
}

extension Rect {
    /// Nil for one that is not finite: an app may say anything of where its controls are.
    fileprivate init?(_ rect: CGRect) {
        guard [rect.minX, rect.minY, rect.width, rect.height].allSatisfy(\.isFinite) else { return nil }
        self.init(x: rect.minX, y: rect.minY, w: rect.width, h: rect.height)
    }
}
