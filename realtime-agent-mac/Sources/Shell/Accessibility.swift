// What an action would land on in another app, read through the accessibility API: from the deepest
// element at a point up a few parents to the nearest control, with a short timeout on every request.
// This app's own windows and the Dock's surface are passed over to find the window under a point.

import AppKit
import ApplicationServices
import ShellProtocol

/// The machine's own answers for the judgement before an action, through the accessibility API. Without the Accessibility
/// permission it reads nothing. It never asks this app about itself: a request about a point on
/// one of this app's windows runs AppKit off the main thread and can crash it.
public struct AccessibilityTargets: Targets {
    /// Each request waits this long for an app that does not answer.
    static let timeout: Float = 0.15
    /// How many parents up from the deepest element a control is looked for.
    static let levels = 4

    /// Chrome and Electron apps are asked for their tree through `optIn` before they are asked
    /// what is under a point; without one they are asked nothing more.
    let optIn: AccessibilityOptIn?

    public init(optIn: AccessibilityOptIn? = nil) {
        self.optIn = optIn
    }

    /// The control's name and subrole are read only for a control, in one request: the subrole
    /// tells a window's close button. Each element on the way up costs one request for its role
    /// and parent together.
    public func control(at point: CGPoint) -> Element? {
        guard AXIsProcessTrusted(), let pid = AccessibilityTargets.owner(at: point) else { return nil }
        optIn?.switchOn(pid)
        let running = NSRunningApplication(processIdentifier: pid)
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, AccessibilityTargets.timeout)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success, let leaf = hit
        else { return nil }
        var node = leaf
        var leafRole: String?
        for level in 0...AccessibilityTargets.levels {
            let values = AccessibilityTargets.values(node, [kAXRoleAttribute, kAXParentAttribute])
            guard let role = values[0] as? String else { break }
            if level == 0 { leafRole = role }
            if Element.pressed.contains(role) {
                let names = AccessibilityTargets.values(
                    node, [kAXTitleAttribute, kAXDescriptionAttribute, kAXSubroleAttribute])
                let title = names[0] as? String ?? ""
                return Element(
                    app: Wording(running?.localizedName ?? ""), bundleId: running?.bundleIdentifier, role: role,
                    subrole: names[2] as? String, name: title.isEmpty ? names[1] as? String ?? "" : title)
            }
            if role == kAXWindowRole || role == kAXApplicationRole { break }
            guard let parent = values[1], CFGetTypeID(parent) == AXUIElementGetTypeID() else { break }
            // The type was checked on the line before.
            node = parent as! AXUIElement
        }
        return Element(
            app: Wording(running?.localizedName ?? ""), bundleId: running?.bundleIdentifier, role: leafRole, subrole: nil,
            name: "")
    }

    public func focus() -> Element? {
        guard AXIsProcessTrusted(), let front = NSWorkspace.shared.frontmostApplication,
            front.processIdentifier != getpid()
        else { return nil }
        optIn?.switchOn(front.processIdentifier)
        let app = AXUIElementCreateApplication(front.processIdentifier)
        var element = Element(
            app: Wording(front.localizedName ?? ""), bundleId: front.bundleIdentifier, role: nil, subrole: nil, name: "")
        guard let focused = AccessibilityTargets.values(app, [kAXFocusedUIElementAttribute])[0],
            CFGetTypeID(focused) == AXUIElementGetTypeID()
        else { return element }
        // The type was checked on the line before.
        let values = AccessibilityTargets.values(
            focused as! AXUIElement,
            [
                kAXRoleAttribute, kAXSubroleAttribute, kAXTitleAttribute, kAXDescriptionAttribute,
                kAXPlaceholderValueAttribute,
            ])
        element.role = values[0] as? String
        element.subrole = values[1] as? String
        let title = values[2] as? String ?? ""
        element.name = title.isEmpty ? values[3] as? String ?? "" : title
        element.placeholder = values[4] as? String
        return element
    }

    /// The window with the keyboard and what it says of itself, or a sheet on it: each request is made
    /// only when the one before was answered, so an app that hangs is waited for once.
    public func defaultButton() -> Element? {
        guard AXIsProcessTrusted(), let front = NSWorkspace.shared.frontmostApplication,
            front.processIdentifier != getpid()
        else { return nil }
        let app = AXUIElementCreateApplication(front.processIdentifier)
        func read(_ node: AXUIElement) -> [CFTypeRef?] {
            AccessibilityTargets.values(node, [kAXDefaultButtonAttribute, "AXSheets"])
        }
        guard let window = AccessibilityTargets.element(AccessibilityTargets.values(app, [kAXFocusedWindowAttribute])[0])
        else { return nil }
        var values = read(window)
        if let sheet = (values[1] as? [AXUIElement])?.first { values = read(sheet) }
        guard let button = AccessibilityTargets.element(values[0]) else { return nil }
        let names = AccessibilityTargets.values(
            button, [kAXRoleAttribute, kAXSubroleAttribute, kAXTitleAttribute, kAXDescriptionAttribute])
        let title = names[2] as? String ?? ""
        return Element(
            app: Wording(front.localizedName ?? ""), bundleId: front.bundleIdentifier, role: names[0] as? String,
            subrole: names[1] as? String, name: title.isEmpty ? names[3] as? String ?? "" : title)
    }

    /// The window of the element at the point, or the app's window with the keyboard; then the
    /// window's close button, which is where AppKit says that a window's document has changes
    /// (`AXEdited`, the dot in the button).
    public func unsavedWindow(at point: CGPoint?) -> Bool {
        guard AXIsProcessTrusted() else { return false }
        let window: CFTypeRef?
        if let point {
            guard let pid = AccessibilityTargets.owner(at: point) else { return false }
            let app = AXUIElementCreateApplication(pid)
            AXUIElementSetMessagingTimeout(app, AccessibilityTargets.timeout)
            var hit: AXUIElement?
            guard AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success, let hit
            else { return false }
            window = AccessibilityTargets.values(hit, [kAXWindowAttribute])[0]
        } else {
            guard let front = NSWorkspace.shared.frontmostApplication, front.processIdentifier != getpid() else {
                return false
            }
            window = AccessibilityTargets.values(
                AXUIElementCreateApplication(front.processIdentifier), [kAXFocusedWindowAttribute])[0]
        }
        guard let window, CFGetTypeID(window) == AXUIElementGetTypeID(),
            // The type was checked on the line before.
            let button = AccessibilityTargets.values(window as! AXUIElement, [kAXCloseButtonAttribute])[0],
            CFGetTypeID(button) == AXUIElementGetTypeID()
        else { return false }
        // The type was checked on the line before.
        return AccessibilityTargets.values(button as! AXUIElement, [kAXEditedAttribute])[0] as? Bool ?? false
    }

    public func windowID(at point: CGPoint) -> UInt32? {
        AccessibilityTargets.window(at: point).flatMap { $0.id == 0 ? nil : $0.id }
    }

    /// The app whose window takes a click at a global point.
    public static func owner(at point: CGPoint) -> pid_t? {
        window(at: point).map { pid_t($0.pid) }
    }

    public func windowsUnder(_ point: CGPoint) -> [WindowUnder] {
        var display = CGMainDisplayID()
        var count: UInt32 = 0
        CGGetDisplaysWithPoint(point, 1, &display, &count)
        let whole = CGDisplayBounds(display)
        var under: [WindowUnder] = []
        AccessibilityTargets.eachWindow(at: point) { pid, window, bounds in
            var app = NSRunningApplication(processIdentifier: pid)
            // The menu bar is the window server's, and an open panel is drawn by a service.
            if app == nil || ["xpc", "appex"].contains(app?.bundleURL?.pathExtension) {
                app = NSWorkspace.shared.frontmostApplication
            }
            under.append(
                WindowUnder(
                    pid: Int64(app?.processIdentifier ?? pid), bundleId: app?.bundleIdentifier,
                    layer: window[kCGWindowLayer] as? Int ?? 0, spansDisplay: bounds.contains(whole)))
            return true
        }
        return under
    }

    public func frontWindow() -> (pid: Int64, window: UInt32?)? {
        guard let front = NSWorkspace.shared.frontmostApplication else { return nil }
        let pid = Int64(front.processIdentifier)
        return (pid, Frontmost.frontWindow(of: pid, among: Frontmost.onScreen())?.id)
    }

    public func focusedWindow(of pid: Int64) -> UInt32? {
        guard case .window(let number) = AccessibilityTargets.keyboardWindow(of: pid) else { return nil }
        return number
    }

    public func keyboardControl() -> ControlObject? {
        guard AXIsProcessTrusted(), let front = NSWorkspace.shared.frontmostApplication,
            front.processIdentifier != getpid()
        else { return nil }
        optIn?.switchOn(front.processIdentifier)
        let app = AXUIElementCreateApplication(front.processIdentifier)
        let held = AccessibilityTargets.values(app, [kAXFocusedUIElementAttribute])[0]
        return AccessibilityTargets.element(held).map { ControlObject($0) }
    }

    /// A list or a table says which of its rows are selected, icons in a window which of them. All the
    /// requests together wait no longer than one of the others may: what was not read by then is counted.
    public func selection(by item: CGPoint?) -> Selected? {
        guard AXIsProcessTrusted(), let front = NSWorkspace.shared.frontmostApplication,
            front.processIdentifier != getpid(), item.map(AccessibilityTargets.isInMenuBar(at:)) ?? true
        else { return nil }
        let start = DispatchTime.now().uptimeNanoseconds
        func ask(_ node: AXUIElement, _ attributes: [String]) -> [CFTypeRef?] {
            let elapsed = Double(DispatchTime.now().uptimeNanoseconds - start) / 1e9
            let left = ElementRules.requestTimeout(elapsed: elapsed, limit: Double(AccessibilityTargets.timeout))
            guard let left else { return attributes.map { _ in nil } }
            return AccessibilityTargets.values(node, attributes, timeout: left)
        }
        /// The first text or field in `node`, in reading order.
        func text(in node: AXUIElement, levels: Int) -> String? {
            let values = ask(
                node, [kAXRoleAttribute, kAXSubroleAttribute, "AXFilename", kAXValueAttribute, kAXChildrenAttribute])
            guard let axRole = values[0] as? String else { return nil }
            let role = ElementRules.role(axRole, subrole: values[1] as? String)
            let own = ElementRules.namesRow(axRole, role: role, inPage: false) ? values[3] as? String : nil
            if let name = ElementRules.name(title: values[2] as? String, description: own, placeholder: nil) { return name }
            guard levels > 0, let children = values[4] as? [AXUIElement] else { return nil }
            return children.lazy.compactMap { text(in: $0, levels: levels - 1) }.first
        }
        func name(_ node: AXUIElement) -> String? {
            let values = ask(node, ["AXFilename", kAXTitleAttribute, kAXDescriptionAttribute])
            return ElementRules.name(
                title: values[0] as? String, description: values[1] as? String, placeholder: values[2] as? String)
                ?? text(in: node, levels: 3)
        }
        let app = AXUIElementCreateApplication(front.processIdentifier)
        guard let focused = AccessibilityTargets.element(ask(app, [kAXFocusedUIElementAttribute])[0]) else { return nil }
        let values = ask(focused, [kAXRoleAttribute, kAXSelectedRowsAttribute, kAXSelectedChildrenAttribute])
        // Of an open menu it is the item under the pointer.
        guard let role = values[0] as? String, role != kAXMenuRole, role != kAXMenuBarRole else { return nil }
        let rows = values[1] as? [AXUIElement] ?? []
        let selected = rows.isEmpty ? values[2] as? [AXUIElement] ?? [] : rows
        let names = selected.prefix(Selected.named).compactMap(name)
        return names.isEmpty ? nil : Selected(names: names, count: selected.count)
    }

    /// Whether the menu's item at a global point is in a menu of the menu bar, or in one that such a menu
    /// opens.
    private static func isInMenuBar(at point: CGPoint) -> Bool {
        guard let pid = owner(at: point) else { return false }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, timeout)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success else { return false }
        var node = hit
        while let one = node {
            let values = AccessibilityTargets.values(one, [kAXRoleAttribute, kAXParentAttribute])
            let role = values[0] as? String
            if role == kAXMenuBarRole { return true }
            guard let role, [kAXMenuRole, kAXMenuItemRole, kAXMenuBarItemRole].contains(role) else { return false }
            node = element(values[1])
        }
        return false
    }

    /// Which window of the app `pid` has the keyboard, as the app says. Two requests, each of
    /// which waits up to `timeout`.
    public static func keyboardWindow(of pid: Int64) -> KeyboardAnswer {
        guard AXIsProcessTrusted(), let pid = pid_t(exactly: pid), pid != getpid() else { return .noWindow }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, timeout)
        var focused: CFTypeRef?
        let asked = AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute as CFString, &focused)
        if asked == .cannotComplete { return .silence }
        guard asked == .success, let window = element(focused) else { return .noWindow }
        AXUIElementSetMessagingTimeout(window, timeout)
        var number: CGWindowID = 0
        switch axWindowNumber(window, &number) {
        case .success: return .window(number)
        case .cannotComplete: return .silence
        default: return .noWindow
        }
    }

    /// The window of the app `pid` that the window server numbers `id`, among those the app lists.
    static func window(_ id: UInt32, of pid: pid_t) -> AXUIElement? {
        let windows = values(AXUIElementCreateApplication(pid), [kAXWindowsAttribute])[0] as? [AXUIElement] ?? []
        return windows.first { window in
            AXUIElementSetMessagingTimeout(window, timeout)
            var number: CGWindowID = 0
            return axWindowNumber(window, &number) == .success && number == id
        }
    }

    /// The accessibility object an attribute's value is, nil when it is none.
    static func element(_ value: CFTypeRef?) -> AXUIElement? {
        guard let value, CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        // The type was checked on the line before.
        return (value as! AXUIElement)
    }

    /// The window that takes a click at a global point: the first one there from the front.
    static func window(at point: CGPoint) -> OnScreenWindow? {
        var first: OnScreenWindow?
        eachWindow(at: point) { pid, window, _ in
            first = OnScreenWindow(
                id: window[kCGWindowNumber] as? UInt32 ?? 0, pid: Int64(pid), layer: window[kCGWindowLayer] as? Int ?? 0,
                title: window[kCGWindowName] as? String)
            return false
        }
        return first
    }

    /// The app and the window `there`, one at a point, when it is an app's ordinary window beside
    /// the one in front: it comes to the front when it is opened. A menu, a list that dropped down,
    /// a palette and what the system shows do not; within the app in front neither does a
    /// bubble or what lies under a dialog.
    static func beside(_ there: OnScreenWindow) -> Frontmost? {
        guard there.id != 0, there.layer == 0, let app = NSRunningApplication(processIdentifier: pid_t(there.pid)),
            app.activationPolicy == .regular,
            let front = NSWorkspace.shared.frontmostApplication?.processIdentifier, front != getpid()
        else { return nil }
        if front == pid_t(there.pid) {
            guard case .window(let own) = keyboardWindow(of: there.pid), own != there.id,
                [own, there.id].allSatisfy({ id in
                    window(id, of: front).flatMap { values($0, [kAXSubroleAttribute])[0] as? String } == kAXStandardWindowSubrole
                })
            else { return nil }
        }
        return Frontmost(
            app: app.localizedName ?? "", bundleId: app.bundleIdentifier, pid: there.pid,
            window: Window(id: there.id, title: there.title))
    }

    /// Hands `take` the windows at a global point from the one a click there goes to back, until it
    /// returns false: each one's process, what the window server lists of it and its place. This
    /// app's own are passed over, and the Dock's surface, which covers the whole display and lets
    /// clicks through.
    private static func eachWindow(at point: CGPoint, _ take: (pid_t, [CFString: Any], CGRect) -> Bool) {
        let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        let listed = list as? [[CFString: Any]] ?? []
        let reached = reached(listed.map { ($0[kCGWindowNumber] as? Int ?? 0, $0[kCGWindowOwnerPID] as? pid_t) }) {
            // AppKit counts from the main display's bottom edge up.
            NSWindow.windowNumber(
                at: NSPoint(x: point.x, y: CGDisplayBounds(CGMainDisplayID()).height - point.y),
                belowWindowWithWindowNumber: $0)
        }
        let dock = Int(CGWindowLevelForKey(.dockWindow))
        for window in listed.dropFirst(reached) {
            guard let pid = window[kCGWindowOwnerPID] as? pid_t, pid != getpid(),
                let values = window[kCGWindowBounds] as? NSDictionary,
                let bounds = CGRect(dictionaryRepresentation: values), bounds.contains(point),
                (window[kCGWindowAlpha] as? Double ?? 1) > 0.05
            else { continue }
            if window[kCGWindowLayer] as? Int == dock,
                NSRunningApplication(processIdentifier: pid)?.bundleIdentifier == "com.apple.dock"
            {
                continue
            }
            guard take(pid, window, bounds) else { return }
        }
    }

    /// Where in `windows`, listed from the front one back by number and owner, the one is that a
    /// click goes to. Those before it let the click through: an app may lay a window that nobody
    /// sees over another app's, to draw into it. `hit` is the system's own answer, below the window
    /// of a number (0: from the front); this app's own are passed over. 0, the front one, when it
    /// names none that is listed.
    static func reached(_ windows: [(number: Int, pid: pid_t?)], hit: (Int) -> Int) -> Int {
        var below = 0
        for _ in windows {
            let number = hit(below)
            guard number != 0, let at = windows.firstIndex(where: { $0.number == number }) else { return 0 }
            if windows[at].pid != getpid() { return at }
            below = number
        }
        return 0
    }

    /// The values of `attributes` of `node`, in their order, in one request that waits at most
    /// `timeout` seconds; nil for one the element does not have, and for all when the app did not
    /// answer in time.
    static func values(_ node: AXUIElement, _ attributes: [String], timeout: Float = timeout) -> [CFTypeRef?] {
        AXUIElementSetMessagingTimeout(node, timeout)
        var values: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(node, attributes as CFArray, [], &values) == .success,
            let values = values as? [CFTypeRef], values.count == attributes.count
        else { return attributes.map { _ in nil } }
        // An attribute the element lacks comes back as an error value in its place.
        return values.map { value in
            CFGetTypeID(value) == AXValueGetTypeID() && AXValueGetType(value as! AXValue) == .axError ? nil : value
        }
    }
}
