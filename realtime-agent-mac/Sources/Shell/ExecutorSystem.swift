import CoreGraphics
import Darwin
import Foundation
import Input
import ShellProtocol
import os

/// What only this Mac can say and do for the library's executor: what lies under an action and what has the
/// keyboard, an event posted, a control pressed, an app opened. The forms are in `ra_embed.h`.
///
/// The executor asks from its one thread; only an event and the pointer it asks for from others too, one
/// at a time.
public final class ExecutorSystem: @unchecked Sendable {
    public let now: () -> Micros
    private let core: Core
    private let sink: EventSink
    private let keys: KeyMap
    private let targets: Targets
    private let controls: Controls
    // For as long as one action lasts:
    /// The live controls by the numbers the library has of them, their places here.
    private var live: [ControlObject] = []
    private var pages: [ScrollPage] = []
    /// What an `open` names, which is asked about before it is opened.
    private var named: (target: String, app: String?, is: OpenTarget.Resolved)?

    init(
        core: Core, sink: EventSink, keys: KeyMap, now: @escaping () -> Micros, targets: Targets, controls: Controls
    ) {
        self.core = core
        self.sink = sink
        self.keys = keys
        self.now = now
        self.targets = targets
        self.controls = controls
    }

    /// The answer to what the library asks, both as JSON; nil where there is none, or it is not known.
    public func answer(_ json: Data) -> Data? {
        let asked: Asked
        do {
            asked = try JSONDecoder().decode(Asked.self, from: json)
        } catch {
            // The two are built together. Left unanswered, an action would never be reported.
            preconditionFailure("the library's executor asks what this shell cannot read: \(error)")
        }
        return answer(asked).map { try! JSONSerialization.data(withJSONObject: $0, options: .fragmentsAllowed) }
    }

    private func answer(_ asked: Asked) -> Any? {
        switch asked {
        case .told(let event):
            core.send(event: event, block: nil)
            return nil
        case .wrong(let why):
            // What the configuration adds to the rules and cannot be read: the app's own hold.
            Logger(subsystem: "io.github.realtimeagents.agent", category: "judge")
                .error("safety.ask_first in the configuration is not used: \(why, privacy: .public)")
            return nil

        case .begin:
            // As the keyboard's own events are: a wait of a few milliseconds is no longer than that.
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0)
            (live, pages, named) = ([], [], nil)
            return nil
        case .post(let event, let held):
            do {
                try sink.post(step(event, held: held))
                return nil
            } catch {
                return "\(error)"
            }
        case .pointer: return [sink.pointer.x, sink.pointer.y]

        case .control(let at): return targets.control(at: at)?.told
        case .focus: return targets.focus()?.told
        case .defaultButton: return targets.defaultButton()?.told
        case .keyboard: return targets.keyboardControl().map(number)
        case .keepsKeyboard(let control): return controls.hasKeyboard(live[control])
        case .written:
            guard let field = targets.keyboardControl(), case .text(let text)? = controls.value(of: field) else { return nil }
            return text
        case .unsaved(let at): return targets.unsavedWindow(at: at)
        case .selection(let item): return targets.selection(by: item).map { ["names": $0.names, "count": $0.count] }
        case .windows(let at): return targets.windowsUnder(at).map(\.told)
        case .window(let at): return targets.windowID(at: at)
        case .front: return targets.frontWindow().map { [$0.pid, $0.window as Any? ?? NSNull()] }
        case .hasKeyboard(let pid): return targets.focusedWindow(of: pid)

        case .find(let listed, let pid, let at): return found(controls.find(FoundElement(listed), pid: pid, at: at))
        case .value(let control): return controls.value(of: live[control])?.told
        case .press(let control): return controls.press(live[control]).told
        case .giveKeyboard(let control): return controls.focus(live[control]).told
        case .outOfSight(let role, let name, let at, let pid, let window, let visible):
            return found(controls.outOfSight(role, name, at: at, pid: pid, windowID: window, visible: visible))
        case .inSight(let control, let visible): return controls.inSight(live[control], visible: visible)
        case .scrollIntoView(let control): return controls.perform("AXScrollToVisible", on: live[control]).told
        case .page(let control):
            guard let page = controls.page(toward: live[control]) else { return nil }
            pages.append(page)
            return pages.count - 1
        case .scrollPage(let page): return controls.perform(pages[page].action, on: pages[page].area).told

        case .file(let target, let app):
            switch find(target, in: app) {
            case .file(let file): return ["path": file.path]
            case .inApp(let file, let app) where file.isFileURL:
                let id = Bundle(url: app)?.bundleIdentifier as Any? ?? NSNull()
                return ["path": file.path, "within": [app.deletingPathExtension().lastPathComponent, id]]
            // An installed app opens as from the Dock, and a page in a browser.
            case .app, .web, .inApp, .refused: return nil
            }
        case .open(let target, let app, let prefer, let window):
            let (failure, opened) = OpenTarget.open(find(target, in: app), prefer: prefer, window: window)
            return failure.map { ["Err": $0] } ?? ["Ok": opened as Any? ?? NSNull()]
        }
    }

    private func number(_ control: ControlObject) -> Int {
        live.append(control)
        return live.count - 1
    }

    private func found(_ control: Result<ControlObject, Miss>) -> [String: Any] {
        switch control {
        case .success(let control): ["Ok": number(control)]
        case .failure(.noAnswer): ["Err": "no_answer"]
        case .failure(.other(let why)): ["Err": ["other": why]]
        }
    }

    private func find(_ target: String, in app: String?) -> OpenTarget.Resolved {
        if let named, named.target == target, named.app == app { return named.is }
        let found = OpenTarget.find(target, in: app)
        named = (target, app, found)
        return found
    }

    /// `held` names the modifiers the event carries.
    private func step(_ event: Asked.Event, held: [String]) -> Step {
        // The library has every name from this map (`Executor`).
        func key(_ name: String) -> Key { keys.key(name)! }
        let flags = held.reduce(CGEventFlags()) { $0.union(key($1).modifier) }
        switch event {
        case .move(let at): return .move(to: CGPoint(at), flags: flags)
        case .drag(let at, let button): return .drag(to: CGPoint(at), button: button, flags: flags)
        case .buttonDown(let at, let button, let click):
            return .buttonDown(button, at: CGPoint(at), click: click, flags: flags)
        case .buttonUp(let at, let button, let click): return .buttonUp(button, at: CGPoint(at), click: click, flags: flags)
        case .scroll(let at, let dx, let dy): return .scroll(at: CGPoint(at), dx: dx, dy: dy, flags: flags)
        case .keyDown(let name): return .keyDown(key(name), flags: flags.union(key(name).own))
        case .keyUp(let name): return .keyUp(key(name), flags: flags.union(key(name).own))
        case .systemKey(let name): return .systemKey(KeyMap.systemKey(name)!)
        case .text(let text): return .text(text)
        }
    }
}

/// What the library asks.
private enum Asked: Decodable {
    /// An event for the core.
    case told(ShellEvent)
    case wrong(String)

    case begin
    case post(Event, held: [String])
    case pointer

    case control(at: CGPoint)
    case focus
    case defaultButton
    case keyboard
    case keepsKeyboard(Int)
    case written
    case unsaved(at: CGPoint?)
    case selection(item: CGPoint?)
    case windows(at: CGPoint)
    case window(at: CGPoint)
    case front
    case hasKeyboard(pid: Int64)

    case find(ScreenElement, pid: Int64, at: CGPoint)
    case value(Int)
    case press(Int)
    case giveKeyboard(Int)
    case outOfSight(ElementRole, name: String, at: CGPoint, pid: Int64, window: UInt32, visible: CGRect)
    case inSight(Int, visible: CGRect)
    case scrollIntoView(Int)
    case page(toward: Int)
    case scrollPage(Int)

    case file(String, app: String?)
    case open(String, app: String?, prefer: [Int64], window: UInt32?)

    enum Event: Decodable {
        case move(at: Point)
        case drag(at: Point, button: Button)
        case buttonDown(at: Point, button: Button, click: Int)
        case buttonUp(at: Point, button: Button, click: Int)
        case scroll(at: Point, dx: Int32, dy: Int32)
        case keyDown(key: String)
        case keyUp(key: String)
        case systemKey(key: String)
        case text(text: String)

        enum CodingKeys: String, CodingKey {
            case move, drag, scroll, text
            case buttonDown = "button_down"
            case buttonUp = "button_up"
            case keyDown = "key_down"
            case keyUp = "key_up"
            case systemKey = "system_key"
        }
    }

    private enum Key: String, CodingKey {
        case tell, wrong, read, act = "do"
        case at, pid, control, page, listed, role, name, window, visible, event, held, target, app, prefer
    }

    init(from decoder: Decoder) throws {
        let it = try decoder.container(keyedBy: Key.self)
        func get<T: Decodable>(_ key: Key) throws -> T { try it.decode(T.self, forKey: key) }
        func maybe<T: Decodable>(_ key: Key) throws -> T? { try it.decodeIfPresent(T.self, forKey: key) }
        func point() throws -> CGPoint { CGPoint(try get(.at) as Point) }
        func visible() throws -> CGRect {
            let rect: Rect = try get(.visible)
            return CGRect(x: rect.x, y: rect.y, width: rect.w, height: rect.h)
        }
        if let event: ShellEvent = try maybe(.tell) {
            self = .told(event)
        } else if let why: String = try maybe(.wrong) {
            self = .wrong(why)
        } else if let what: String = try maybe(.read) {
            switch what {
            case "pointer": self = .pointer
            case "control": self = .control(at: try point())
            case "focus": self = .focus
            case "default_button": self = .defaultButton
            case "keyboard": self = .keyboard
            case "keeps_keyboard": self = .keepsKeyboard(try get(.control))
            case "written": self = .written
            case "unsaved": self = .unsaved(at: (try maybe(.at) as Point?).map { CGPoint($0) })
            case "selection": self = .selection(item: (try maybe(.at) as Point?).map { CGPoint($0) })
            case "windows": self = .windows(at: try point())
            case "window": self = .window(at: try point())
            case "front": self = .front
            case "has_keyboard": self = .hasKeyboard(pid: try get(.pid))
            case "find": self = .find(try get(.listed), pid: try get(.pid), at: try point())
            case "value": self = .value(try get(.control))
            case "out_of_sight":
                self = .outOfSight(
                    try get(.role), name: try get(.name), at: try point(), pid: try get(.pid), window: try get(.window),
                    visible: try visible())
            case "in_sight": self = .inSight(try get(.control), visible: try visible())
            case "page": self = .page(toward: try get(.control))
            case "file": self = .file(try get(.target), app: try maybe(.app))
            default: throw Asked.unknown(what, .read, in: it)
            }
        } else {
            let what: String = try get(.act)
            switch what {
            case "begin": self = .begin
            case "post": self = .post(try get(.event), held: try get(.held))
            case "press": self = .press(try get(.control))
            case "focus": self = .giveKeyboard(try get(.control))
            case "scroll_into_view": self = .scrollIntoView(try get(.control))
            case "scroll_page": self = .scrollPage(try get(.page))
            case "open":
                self = .open(try get(.target), app: try maybe(.app), prefer: try get(.prefer), window: try maybe(.window))
            default: throw Asked.unknown(what, .act, in: it)
            }
        }
    }

    private static func unknown(_ what: String, _ key: Key, in it: KeyedDecodingContainer<Key>) -> DecodingError {
        .dataCorruptedError(forKey: key, in: it, debugDescription: "`\(what)` is not known")
    }
}

// What the answers are made of.

extension Element {
    fileprivate var told: [String: Any] {
        var all: [String: Any] = ["app": app.json, "name": name, "closes_window": subrole == "AXCloseButton"]
        all["app_id"] = bundleId
        all["placeholder"] = placeholder
        switch role {
        // By this alone, whatever else its app says of it or leaves out.
        case _ where subrole == "AXSecureTextField": all["role"] = ElementRole.passwordField.rawValue
        case nil: break
        // One in the menu bar only opens.
        case "AXMenu", "AXMenuBarItem": all["is_menu"] = true
        // A switch is a button here by what its name says.
        case "AXButton": all["role"] = ElementRole.button.rawValue
        case let role?:
            if let known = ElementRules.role(role, subrole: subrole) {
                all["role"] = known.rawValue
            } else {
                all["is_other"] = true
            }
        }
        return all
    }
}

extension WindowUnder {
    fileprivate var told: [String: Any] {
        [
            "pid": pid, "app_id": bundleId as Any? ?? NSNull(), "may_let_through": mayLetThrough,
            "covers_display": spansDisplay,
        ]
    }
}

extension ControlValue {
    fileprivate var told: Any? {
        switch self {
        case .number(0): ["on": false]
        case .number(1): ["on": true]
        case .number(2): "mixed"
        case .number: nil
        case .text(let text): ["text": text]
        }
    }
}

extension Call {
    fileprivate var told: Any {
        switch self {
        case .done: "done"
        case .refused(let why): ["refused": why]
        case .noAnswer: "no_answer"
        }
    }
}

extension CGPoint {
    fileprivate init(_ point: Point) { self.init(x: point.x, y: point.y) }
}

extension FoundElement {
    /// One the library was told of, `rect` on the screen.
    fileprivate init(_ listed: ScreenElement) {
        let rect = CGRect(x: listed.rect.x, y: listed.rect.y, width: listed.rect.w, height: listed.rect.h)
        self.init(role: listed.role, name: listed.name, value: listed.value, enabled: listed.enabled, frame: rect)
    }
}
