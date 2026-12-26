// The person of the tests: moves the mouse, presses what a person presses on the app's card and in
// its menu, and types a question to it. accept.py builds it as an app of its own, because macOS
// gives the right to post input to an app and not to a script, and least of all to one run over ssh.
//
//   Hand --out FILE --pid PID [--key COMBO] STEP...      the steps, in order; what came of them in FILE
//   Hand --follow FOLDER      stays, and does what is put into FOLDER/do.json, {"pid": PID, "steps": [...]};
//                             what came of it is in FOLDER/did.json then; it goes when FOLDER does
//
//   check            whether it may post input at all        grant       asks the system to ask the user
//                    for that, and for the right to see the screen, which `picture` alone needs
//   move             the pointer goes in a small circle and back
//   touch            one line of the wheel where the pointer is: the least a person can do
//   press:NAME       a click on what is called NAME in the app's windows: a button, a choice, a link, a
//                    field, or the words beside one                     press2:NAME   a double click
//   switch:NAME      a click on the switch in the line of NAME, as System Settings has them: they have no name
//   key:COMBO        a key, as `command+v`
//   picture:FILE     a picture of the app's front window; of the whole screen without --pid
//   ask:TEXT         the app's start key, TEXT into its box, Return
//   menu:NAME        the item NAME of the app's menu-bar menu
//   wheel:LINES      the wheel over the app's card            read        the words on the app's windows
//   wait:MS          nothing                                  home        the pointer back where it began
//   windows          the windows on the screen, for a script over ssh that is not told them
//
// Its events are not the app's: the app writes a random number of its own run into each event it
// posts (EventTag.thisRun, ShellProtocol/OwnInput.swift) and takes every other event for the
// user's. These carry the tag below, which is not that number.

import AppKit
import ApplicationServices
import Carbon.HIToolbox

enum Hand {
    static let tag: Int64 = 0x5241_4343_4550_54  // "RACCEPT"
    static let source = CGEventSource(stateID: .hidSystemState)

    struct Failure: Error { let why: String }

    static func post(_ event: CGEvent?) throws {
        guard let event else { throw Failure(why: "the system made no event") }
        event.setIntegerValueField(.eventSourceUserData, value: tag)
        event.post(tap: .cghidEventTap)
    }

    static func nap(_ ms: Int) { usleep(UInt32(ms) * 1000) }

    static var pointer: CGPoint { CGEvent(source: nil)?.location ?? .zero }

    static func move(to point: CGPoint) throws {
        try post(CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left))
    }

    static func click(at point: CGPoint, count: Int64) throws {
        for type in [CGEventType.leftMouseDown, .leftMouseUp] {
            let event = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: .left)
            event?.setIntegerValueField(.mouseEventClickState, value: count)
            try post(event)
            nap(25)
        }
    }

    static func key(_ code: Int, _ flags: CGEventFlags = []) throws {
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: source, virtualKey: CGKeyCode(code), keyDown: down)
            event?.flags = flags
            try post(event)
            nap(20)
        }
        // Else the system goes on as if they were held, and the next click is one with Control.
        if !flags.isEmpty {
            let up = CGEvent(source: source)
            up?.type = .flagsChanged
            up?.flags = []
            try post(up)
        }
    }

    // MARK: The app's windows, as the accessibility interface tells them

    static func attribute(_ element: AXUIElement, _ name: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
    }

    static func children(_ element: AXUIElement, _ name: String = kAXChildrenAttribute) -> [AXUIElement] {
        attribute(element, name) as? [AXUIElement] ?? []
    }

    static func words(_ element: AXUIElement) -> [String] {
        [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].compactMap { attribute(element, $0) as? String }
            .filter { !$0.isEmpty }
    }

    static func role(_ element: AXUIElement) -> String { attribute(element, kAXRoleAttribute) as? String ?? "" }

    static func frame(_ element: AXUIElement) -> CGRect? {
        guard let place = attribute(element, kAXPositionAttribute), let extent = attribute(element, kAXSizeAttribute),
            CFGetTypeID(place) == AXValueGetTypeID(), CFGetTypeID(extent) == AXValueGetTypeID()
        else { return nil }
        var point = CGPoint.zero
        var size = CGSize.zero
        guard AXValueGetValue(place as! AXValue, .cgPoint, &point), AXValueGetValue(extent as! AXValue, .cgSize, &size)
        else { return nil }
        return CGRect(origin: point, size: size)
    }

    /// Every element of the app's windows, the web pages in them included, up to a sensible number.
    /// The card is a panel, which an app need not list among its windows: it is also reached from
    /// what is under its middle.
    static func elements(of pid: Int32) -> [AXUIElement] {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 1)
        var found: [AXUIElement] = []
        var next = children(app, kAXWindowsAttribute) + children(app)
        if let panel = card(of: pid) {
            var under: AXUIElement?
            AXUIElementCopyElementAtPosition(app, Float(panel.midX), Float(panel.midY), &under)
            while let element = under, role(element) != kAXApplicationRole {
                next.insert(element, at: 0)
                guard let parent = attribute(element, kAXParentAttribute), CFGetTypeID(parent) == AXUIElementGetTypeID()
                else { break }
                under = (parent as! AXUIElement)
            }
        }
        let end = Date().addingTimeInterval(2)
        while !next.isEmpty, found.count < 3000, Date() < end {
            let element = next.removeFirst()
            if role(element) == kAXMenuBarRole || found.contains(where: { CFEqual($0, element) }) { continue }
            found.append(element)
            next += children(element)
        }
        return found
    }

    /// What takes a click, as the app's own windows and its pages have it.
    static let clickable: Set<String> = [
        kAXButtonRole, kAXRadioButtonRole, kAXCheckBoxRole, kAXPopUpButtonRole, "AXLink", kAXTextFieldRole, kAXTextAreaRole,
    ]

    /// Of a web page.
    static let heading = "AXHeading"

    /// Its own words, or those written on it; of a field also what stands in it while it is empty.
    static func isCalled(_ element: AXUIElement, _ name: String) -> Bool {
        let empty = attribute(element, kAXPlaceholderValueAttribute) as? String
        // As `read` has them, too: all in one.
        let own = words(element)
        return (own + [own.joined(separator: " ")] + [empty].compactMap { $0 } + children(element).flatMap(words))
            .contains { $0.trimmingCharacters(in: .whitespaces) == name }
    }

    /// What NAME is best taken for: what is called so, then the words alone (those beside a field lead to
    /// it), then what begins with them, as a card does with its title, or one of a list to pick from.
    static func called(_ name: String, among all: [AXUIElement]) -> AXUIElement? {
        let taking = all.filter { clickable.contains(role($0)) }
        return taking.first { isCalled($0, name) }
            ?? all.first { role($0) == kAXStaticTextRole && isCalled($0, name) }
            ?? (taking + all.filter { role($0) == kAXStaticTextRole }).first { words($0).contains { $0.hasPrefix(name) } }
    }

    struct Panel { var id: Int; var pid: Int32; var bounds: CGRect; var layer: Int }

    /// The windows on the screen, from the front to the back.
    static func windows() -> [Panel] {
        let listed = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        return (listed as? [[String: Any]] ?? []).compactMap { info in
            guard let bounds = info[kCGWindowBounds as String] as? NSDictionary,
                let rect = CGRect(dictionaryRepresentation: bounds as CFDictionary),
                let pid = info[kCGWindowOwnerPID as String] as? NSNumber
            else { return nil }
            let number = info[kCGWindowNumber as String] as? NSNumber
            let layer = info[kCGWindowLayer as String] as? NSNumber
            return Panel(id: number?.intValue ?? 0, pid: pid.int32Value, bounds: rect, layer: layer?.intValue ?? 0)
        }
    }

    /// The app's card: 360 points wide, taller than its bar while it is paused.
    static func card(of pid: Int32) -> CGRect? {
        windows().filter { $0.pid == pid && abs($0.bounds.width - 360) < 1.5 && $0.bounds.height >= 40 }
            .max { $0.bounds.height < $1.bounds.height }?.bounds
    }

    /// Where Continue and End are from the card's bottom right corner, when the accessibility
    /// interface does not tell: measured on the card's page.
    static let corners: [String: CGPoint] = ["Continue": CGPoint(x: 57, y: 29), "End": CGPoint(x: 122, y: 29)]

    static func find(button name: String, pid: Int32) throws -> (CGPoint, String) {
        let end = Date().addingTimeInterval(3)
        repeat {
            var all = elements(of: pid)
            let windows = windows().filter { $0.pid == pid }.map(\.bounds)
            while let hit = called(name, among: all) {
                // Of a long page it may be further down; what is in sight stays where it is.
                if AXUIElementPerformAction(hit, "AXScrollToVisible" as CFString) == .success { nap(150) }
                if let place = frame(hit), place.width > 4, windows.contains(where: { $0.contains(CGPoint(x: place.midX, y: place.midY)) }) {
                    return (CGPoint(x: place.midX, y: place.midY), "accessibility")
                }
                // On a Mac with a Touch Bar the same buttons are there too, and come first.
                all.removeAll { CFEqual($0, hit) }
            }
            nap(150)
        } while Date() < end
        guard let corner = corners[name], let panel = card(of: pid) else {
            throw Failure(why: "nothing called \(name) in the app's windows")
        }
        return (CGPoint(x: panel.maxX - corner.x, y: panel.maxY - corner.y), "the card's corner")
    }

    /// The middle of the switch in the line of these words, to the right of them.
    static func find(switchOf name: String, pid: Int32) throws -> (CGPoint, String) {
        let end = Date().addingTimeInterval(3)
        repeat {
            let all = elements(of: pid)
            for words in all where role(words) == kAXStaticTextRole && isCalled(words, name) {
                guard let line = frame(words) else { continue }
                let beside = all.filter { role($0) == kAXCheckBoxRole }.compactMap(frame)
                    .filter { $0.minX > line.minX && abs($0.midY - line.midY) < line.height / 2 }
                if let place = beside.min(by: { $0.minX < $1.minX }) {
                    return (CGPoint(x: place.midX, y: place.midY), "accessibility")
                }
            }
            nap(150)
        } while Date() < end
        throw Failure(why: "no switch in a line of \(name)")
    }

    static func press(_ name: String, twice: Bool, isSwitch: Bool = false, pid: Int32) throws -> [String: Any] {
        let (point, how) = try isSwitch ? find(switchOf: name, pid: pid) : find(button: name, pid: pid)
        guard windows().contains(where: { $0.pid == pid && $0.bounds.contains(point) }) else {
            throw Failure(why: "no window of the app is where \(name) should be")
        }
        try move(to: point)
        nap(150)
        let pressed = now()
        try click(at: point, count: 1)
        if twice {
            nap(70)
            try click(at: point, count: 2)
        }
        return ["at": [point.x, point.y], "how": how, "pressed_ms": pressed]
    }

    // MARK: The other steps

    static func ask(_ text: String, combo: String, pid: Int32) throws -> [String: Any] {
        let (code, flags) = try parse(combo)
        try key(code, flags)
        nap(500)
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 1)
        // The box's text is set and not typed, so that an input method makes nothing of it.
        var how = "typed"
        if let field = attribute(app, kAXFocusedUIElementAttribute), CFGetTypeID(field) == AXUIElementGetTypeID() {
            let box = field as! AXUIElement
            if AXUIElementSetAttributeValue(box, kAXValueAttribute as CFString, text as CFString) == .success,
                attribute(box, kAXValueAttribute) as? String == text
            {
                how = "set"
            }
        }
        if how == "typed" {
            guard NSWorkspace.shared.frontmostApplication?.processIdentifier == pid || composerOpen(pid) else {
                throw Failure(why: "the app's box did not open: nothing was typed")
            }
            let units = Array(text.utf16)
            for start in stride(from: 0, to: units.count, by: 16) {
                let part = Array(units[start..<min(start + 16, units.count)])
                for down in [true, false] {
                    let event = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down)
                    event?.flags = []
                    event?.keyboardSetUnicodeString(stringLength: part.count, unicodeString: part)
                    try post(event)
                }
                nap(20)
            }
        }
        nap(150)
        try key(kVK_Return)
        return ["how": how]
    }

    /// Whether what has the keyboard is a text field of the app's.
    static func composerOpen(_ pid: Int32) -> Bool {
        let system = AXUIElementCreateSystemWide()
        guard let field = attribute(system, kAXFocusedUIElementAttribute), CFGetTypeID(field) == AXUIElementGetTypeID() else {
            return false
        }
        var owner: pid_t = 0
        return AXUIElementGetPid(field as! AXUIElement, &owner) == .success && owner == pid
    }

    /// `shift+command+space`, as the app's configuration writes a hot key: letters, digits, space,
    /// return, period and the function keys do here.
    static func parse(_ combo: String) throws -> (Int, CGEventFlags) {
        let letters: [String: Int] = [
            "a": kVK_ANSI_A, "b": kVK_ANSI_B, "c": kVK_ANSI_C, "d": kVK_ANSI_D, "e": kVK_ANSI_E, "f": kVK_ANSI_F,
            "g": kVK_ANSI_G, "h": kVK_ANSI_H, "i": kVK_ANSI_I, "j": kVK_ANSI_J, "k": kVK_ANSI_K, "l": kVK_ANSI_L,
            "m": kVK_ANSI_M, "n": kVK_ANSI_N, "o": kVK_ANSI_O, "p": kVK_ANSI_P, "q": kVK_ANSI_Q, "r": kVK_ANSI_R,
            "s": kVK_ANSI_S, "t": kVK_ANSI_T, "u": kVK_ANSI_U, "v": kVK_ANSI_V, "w": kVK_ANSI_W, "x": kVK_ANSI_X,
            "y": kVK_ANSI_Y, "z": kVK_ANSI_Z, "1": kVK_ANSI_1, "2": kVK_ANSI_2, "3": kVK_ANSI_3, "4": kVK_ANSI_4,
            "5": kVK_ANSI_5, "6": kVK_ANSI_6, "7": kVK_ANSI_7, "8": kVK_ANSI_8, "9": kVK_ANSI_9, "0": kVK_ANSI_0,
            "space": kVK_Space, "return": kVK_Return, "period": kVK_ANSI_Period, "comma": kVK_ANSI_Comma,
            "slash": kVK_ANSI_Slash, "f1": kVK_F1, "f2": kVK_F2, "f3": kVK_F3, "f4": kVK_F4, "f5": kVK_F5,
        ]
        let held: [String: CGEventFlags] = [
            "control": .maskControl, "option": .maskAlternate, "shift": .maskShift, "command": .maskCommand,
        ]
        var flags: CGEventFlags = []
        var code: Int?
        for part in combo.split(separator: "+").map(String.init) {
            if let flag = held[part] { flags.insert(flag) } else { code = letters[part] }
        }
        guard let code else { throw Failure(why: "the hand does not know the key of \(combo)") }
        return (code, flags)
    }

    static func choose(_ name: String, pid: Int32) throws -> [String: Any] {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.5)
        guard let bar = attribute(app, "AXExtrasMenuBar"), CFGetTypeID(bar) == AXUIElementGetTypeID(),
            let status = children(bar as! AXUIElement).first
        else { throw Failure(why: "the app's menu-bar item was not found") }
        func item() -> AXUIElement? {
            children(status).flatMap { children($0) }.first { words($0).contains(name) }
        }
        var how = "without opening the menu"
        if item() == nil {
            how = "from the open menu"
            // Answered only when the menu closes: the short wait above is all it gets.
            _ = AXUIElementPerformAction(status, kAXPressAction as CFString)
            let end = Date().addingTimeInterval(2)
            while item() == nil, Date() < end { nap(100) }
        }
        guard let item = item() else {
            try? key(kVK_Escape)
            throw Failure(why: "the menu has no item \(name)")
        }
        _ = AXUIElementPerformAction(item, kAXPressAction as CFString)
        return ["how": how]
    }

    static func read(_ pid: Int32) -> [String: Any] {
        let texts: [[String: Any]] = elements(of: pid).compactMap { element in
            let kind = role(element)
            guard [kAXStaticTextRole, heading].contains(kind) || clickable.contains(kind), let place = frame(element) else { return nil }
            // A heading of a page can have its words in what it is made of alone.
            let own = words(element)
            let said = kind == heading && own.isEmpty ? children(element).flatMap(words) : own
            return [
                "text": said.joined(separator: " "), "role": kind, "x": place.minX, "y": place.minY, "w": place.width,
                "h": place.height,
            ]
        }
        var said: [String: Any] = ["texts": texts]
        if let panel = card(of: pid) { said["card"] = [panel.minX, panel.minY, panel.width, panel.height] }
        return said
    }

    /// The system's own tool takes it: what this app started has this app's right to see the screen.
    static func picture(_ file: String, pid: Int32) throws {
        var arguments = ["-x", "-o"]
        if pid != 0 {
            guard let front = windows().first(where: { $0.pid == pid && $0.layer == 0 }) else {
                throw Failure(why: "the app has no window on the screen")
            }
            arguments += ["-l", String(front.id)]
        }
        let tool = try Process.run(URL(fileURLWithPath: "/usr/sbin/screencapture"), arguments: arguments + [file])
        tool.waitUntilExit()
        guard tool.terminationStatus == 0, FileManager.default.fileExists(atPath: file) else {
            throw Failure(why: "no picture: Screen Recording is not granted to this app")
        }
    }

    static func now() -> Double { (Date().timeIntervalSince1970 * 1000).rounded() }

    // MARK: The run

    /// The steps, in order, and what came of them.
    static func carryOut(_ asked: [String], pid: Int32, combo: String) -> [String: Any] {
        let home = pointer
        var report: [String: Any] = [
            "trusted": AXIsProcessTrusted(), "can_post": CGPreflightPostEventAccess(), "sees": CGPreflightScreenCaptureAccess(),
        ]
        var steps: [[String: Any]] = []
        for argument in asked {
            let parts = argument.split(separator: ":", maxSplits: 1).map(String.init)
            let (name, value) = (parts[0], parts.count > 1 ? parts[1] : "")
            var step: [String: Any] = ["step": argument, "at_ms": now()]
            do {
                if !["check", "grant", "wait", "windows", "picture"].contains(name), !AXIsProcessTrusted() {
                    throw Failure(why: "Accessibility is not granted to this app")
                }
                switch name {
                case "check": break
                case "grant":
                    let prompt = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
                    step["trusted"] = AXIsProcessTrustedWithOptions([prompt: true] as CFDictionary)
                    step["sees"] = CGRequestScreenCaptureAccess()
                case "move":
                    for i in 0...24 {
                        let turn = Double(i) / 24 * 2 * Double.pi
                        try move(to: CGPoint(x: home.x + 14 * (1 - cos(turn)), y: home.y + 14 * sin(turn)))
                        nap(12)
                    }
                case "touch":
                    try post(CGEvent(scrollWheelEvent2Source: source, units: .line, wheelCount: 1, wheel1: -1, wheel2: 0, wheel3: 0))
                case "press", "press2": step.merge(try press(value, twice: name == "press2", pid: pid)) { $1 }
                case "switch": step.merge(try press(value, twice: false, isSwitch: true, pid: pid)) { $1 }
                case "ask": step.merge(try ask(value, combo: combo, pid: pid)) { $1 }
                case "menu": step.merge(try choose(value, pid: pid)) { $1 }
                case "wheel":
                    guard let panel = card(of: pid) else { throw Failure(why: "the app's card is not on the screen") }
                    // Over what was asked and answered: under the line and the pause's reason.
                    try move(to: CGPoint(x: panel.midX, y: panel.minY + 105))
                    nap(100)
                    let lines = Int32(value) ?? -3
                    for _ in 0..<abs(lines) {
                        try post(CGEvent(scrollWheelEvent2Source: source, units: .line, wheelCount: 1, wheel1: lines > 0 ? 1 : -1, wheel2: 0, wheel3: 0))
                        nap(30)
                    }
                case "key":
                    let (code, flags) = try parse(value)
                    try key(code, flags)
                case "picture": try picture(value, pid: pid)
                case "read": step.merge(read(pid)) { $1 }
                case "home": try move(to: home)
                case "windows":
                    step["windows"] = windows().map { panel -> [String: Any] in
                        let place = panel.bounds
                        return [
                            "kCGWindowOwnerPID": panel.pid, "kCGWindowLayer": panel.layer, "kCGWindowNumber": panel.id,
                            "kCGWindowBounds": ["X": place.minX, "Y": place.minY, "Width": place.width, "Height": place.height],
                            "kCGWindowOwnerName": NSRunningApplication(processIdentifier: panel.pid)?.localizedName ?? "",
                        ]
                    }
                case "wait": nap(Int(value) ?? 0)
                default: throw Failure(why: "there is no step called \(name)")
                }
                step["ok"] = true
            } catch {
                step["ok"] = false
                step["why"] = (error as? Failure)?.why ?? "\(error)"
            }
            step["end_ms"] = now()
            steps.append(step)
            // What follows a step that failed was meant for a screen that is not there.
            if step["ok"] as? Bool != true { break }
        }
        report["steps"] = steps
        return report
    }

    static func follow(_ folder: URL, combo: String) throws {
        let (wanted, did) = (folder.appendingPathComponent("do.json"), folder.appendingPathComponent("did.json"))
        while FileManager.default.fileExists(atPath: folder.path) {
            guard let data = try? Data(contentsOf: wanted),
                let asked = try? JSONSerialization.jsonObject(with: data) as? [String: Any], let steps = asked["steps"] as? [String]
            else {
                nap(20)
                continue
            }
            try FileManager.default.removeItem(at: wanted)
            let report = carryOut(steps, pid: (asked["pid"] as? NSNumber)?.int32Value ?? 0, combo: combo)
            try JSONSerialization.data(withJSONObject: report).write(to: did, options: .atomic)
        }
    }

    static func run(_ given: [String]) throws {
        var arguments = given
        func option(_ name: String) -> String? {
            guard let at = arguments.firstIndex(of: name), at + 1 < arguments.count else { return nil }
            defer { arguments.removeSubrange(at...(at + 1)) }
            return arguments[at + 1]
        }
        let combo = option("--key") ?? "shift+command+space"
        if let folder = option("--follow") { return try follow(URL(fileURLWithPath: folder), combo: combo) }
        let out = option("--out") ?? "/dev/stdout"
        let pid = Int32(option("--pid") ?? "") ?? 0
        let data = try JSONSerialization.data(withJSONObject: carryOut(arguments, pid: pid, combo: combo), options: [.sortedKeys])
        try data.write(to: URL(fileURLWithPath: out), options: out == "/dev/stdout" ? [] : .atomic)
    }
}

// The app with its self tests in it has this file too, and says when (`--selftest hand`).
#if HAND
    @main
    enum Program {
        static func main() throws { try Hand.run(Array(CommandLine.arguments.dropFirst())) }
    }
#endif
