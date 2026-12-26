import AppKit
import ApplicationServices
import Capture
import ShellProtocol

/// The window server's number of an accessibility window. Private to the system, and the only
/// way from a frame's front window, which the window server names, to its accessibility object.
@_silgen_name("_AXUIElementGetWindow")
func axWindowNumber(_ element: AXUIElement, _ number: UnsafeMutablePointer<CGWindowID>) -> AXError

/// Reads the controls of a frame's front window, and of the windows of its app above it, through the
/// accessibility API, on queues of its own: never on the main thread and never in this app, whose
/// windows it does not touch.
public final class ElementReader: @unchecked Sendable {
    /// A read looks at no more accessibility objects than this: a web page holds thousands.
    static let maxNodes = 4000
    /// A read stops after this long and sends what it has, marked truncated: the frame waits for
    /// it, and the frames go at most 5 a second. Each of its requests waits at most what is left,
    /// so an app that does not answer holds the frame no longer than this either.
    static let timeLimit = 0.1
    /// A read of the whole window beside the frames, which no frame waits for, may take this long
    /// and look at this many objects.
    static let wholeLimit = 1.0
    static let wholeNodes = 20_000
    /// Telling the controls of one name apart (`ElementRules.toldApart`) takes at most this part of
    /// a read's limit, and only out of what the walk left of it.
    static let apartShare = 0.1

    private let queue = DispatchQueue(label: "io.github.realtimeagents.agent.elements", qos: .userInitiated)
    /// The reads that take longer than a frame may wait: they never hold up those on `queue`.
    private let longReads = DispatchQueue(
        label: "io.github.realtimeagents.agent.elements.long", qos: .userInitiated, attributes: .concurrent)
    private let lock = NSLock()
    /// A read is at work on `queue`.
    private var quickReading = false
    private let optIn: AccessibilityOptIn
    private let ownPID: Int64

    /// - Parameter optIn: what asks Chrome and Electron apps for their tree; the session's, so
    ///   that the risky-click check shares it and the end of the session sets it back.
    public init(optIn: AccessibilityOptIn, ownPID: Int64 = Int64(getpid())) {
        self.optIn = optIn
        self.ownPID = ownPID
    }

    /// The controls of the window `frontmost` names, and before them those of its app's windows
    /// `above` it (front to back), whose centre lies in `visible` (global points: the part of the
    /// desktop the frame shows), and the password fields there; or why none were read.
    public func read(
        _ frontmost: Frontmost?, above: [UInt32] = [], excludedApps: [String], visible: CGRect
    ) async -> Result<ElementTable, ElementSkip> {
        switch ElementRules.target(of: frontmost, ownPID: ownPID, excludedApps: excludedApps) {
        case .failure(let skip): return .failure(skip)
        case .success(let target):
            return await withCheckedContinuation { done in
                quickly {
                    done.resume(
                        returning: ElementReader.walk(
                            target.pid, target.windowID, above: above, visible, optIn: self.optIn))
                }
            }
        }
    }

    /// The same windows read in full, up to `maxWindowElements` controls within `wholeLimit`, until
    /// `stopped` says so. It asks the app nothing while a read a frame waits for is at work.
    public func readWhole(
        _ frontmost: Frontmost?, above: [UInt32] = [], excludedApps: [String], visible: CGRect,
        stopped: @escaping @Sendable () -> Bool
    ) async -> Result<ElementTable, ElementSkip> {
        switch ElementRules.target(of: frontmost, ownPID: ownPID, excludedApps: excludedApps) {
        case .failure(let skip): return .failure(skip)
        case .success(let target):
            return await withCheckedContinuation { done in
                longReads.async {
                    done.resume(
                        returning: ElementReader.walk(
                            target.pid, target.windowID, above: above, visible, optIn: self.optIn,
                            limit: ElementReader.wholeLimit, nodes: ElementReader.wholeNodes, most: maxWindowElements,
                            goesOn: {
                                while self.lock.withLock({ self.quickReading }) { usleep(1000) }
                                return !stopped()
                            }))
                }
            }
        }
    }

    /// Runs `read` on `queue`, a long read meanwhile holding back.
    private func quickly(_ read: @escaping @Sendable () -> Void) {
        queue.async {
            self.lock.withLock { self.quickReading = true }
            read()
            self.lock.withLock { self.quickReading = false }
        }
    }

    /// The roles whose value is worth reading: what the user typed or chose. A password field's
    /// is never read.
    private static let valued: Set<ElementRole> = [
        .textField, .searchField, .textArea, .comboBox, .checkbox, .switch, .radioButton, .tab, .popUpButton,
        .slider, .disclosureTriangle,
    ]
    /// Their children are runs of text, not controls.
    private static let textRoles: Set<ElementRole> = [.textField, .searchField, .passwordField, .textArea, .comboBox]

    /// The controls in sight of the window `windowID` and of those `above` it, front to back. A
    /// frame's read keeps to `timeLimit`, `maxNodes` and `maxElements`; a read of the whole window
    /// and a search by name (`locate`) look further. The limits hold for all the windows together.
    ///
    /// With `outOfSight` the controls scrolled out of view are listed too, each marked so. The read
    /// ends early once `goesOn` says no; `listed` is told each control's live object, in the
    /// table's order. Of controls of one name those whose name `apart` counts are told apart.
    private static func walk(
        _ pid64: Int64, _ windowID: UInt32, above: [UInt32] = [], _ visible: CGRect, optIn: AccessibilityOptIn?,
        limit: Double = ElementReader.timeLimit, nodes: Int = ElementReader.maxNodes, most: Int = maxElements,
        outOfSight: Bool = false, goesOn: () -> Bool = { true }, apart: (String?) -> Bool = { _ in true },
        listed: (AXUIElement) -> Void = { _ in }
    ) -> Result<ElementTable, ElementSkip> {
        let start = DispatchTime.now().uptimeNanoseconds
        func elapsed() -> Double { Double(DispatchTime.now().uptimeNanoseconds - start) / 1e9 }
        func timeLeft() -> Float? { ElementRules.requestTimeout(elapsed: elapsed(), limit: limit) }
        // One request, which waits at most what is left of the read; none once the time is up.
        func ask(_ node: AXUIElement, _ attributes: [String]) -> [CFTypeRef?] {
            guard let wait = timeLeft() else { return attributes.map { _ in nil } }
            return AccessibilityTargets.values(node, attributes, timeout: wait)
        }
        func number(_ window: AXUIElement) -> UInt32? {
            guard let wait = timeLeft() else { return nil }
            AXUIElementSetMessagingTimeout(window, wait)
            var found: CGWindowID = 0
            return axWindowNumber(window, &found) == .success ? found : nil
        }
        guard AXIsProcessTrusted(), let pid = pid_t(exactly: pid64) else { return .failure(.unreadable) }
        let app = AXUIElementCreateApplication(pid)
        // With waits of its own: an answer cut short would stand for the session.
        optIn?.switchOn(pid)
        // What has the keyboard, and the window it is in: most often the one to read.
        let focus = ask(app, [kAXFocusedUIElementAttribute, kAXFocusedWindowAttribute]).map {
            AccessibilityTargets.element($0)
        }
        let keyboard = focus[1].flatMap { number($0) }
        let isFocused = keyboard == windowID
        // The app's windows, where the one to read is still to be found or others are read with it.
        var windows: [AXUIElement] = []
        if !isFocused || !above.isEmpty { windows = ask(app, [kAXWindowsAttribute])[0] as? [AXUIElement] ?? [] }
        guard
            let window = isFocused
                ? focus[1] : ElementReader.window(numbered: windowID, among: windows, ask: ask, numberOf: number)
        else { return .failure(.unreadable) }

        var secure: [CGRect] = []
        // What has the keyboard may be a password field the walk does not reach. It is asked
        // first: the walk may use up the read's time.
        if let focused = focus[0] {
            let values = ask(
                focused, [kAXRoleAttribute, kAXSubroleAttribute, kAXPositionAttribute, kAXSizeAttribute])
            if let axRole = values[0] as? String, ElementRules.role(axRole, subrole: values[1] as? String) == .passwordField,
                let frame = ElementReader.frame(values[2], values[3])
            {
                secure.append(frame)
            }
        }

        var found: [FoundElement] = []
        var visited = 0
        var truncated = false
        // What was looked at, and the live objects of the static texts by their place in it.
        var tree = ReadTree()
        var texts: [Int: AXUIElement] = [:]
        // Each object with what of the screen shows it (scroll areas and web pages cut it), the
        // index of the nameless row it is in, which takes the first text found inside it as name
        // (`ElementRules.namesRow`), where in `tree` what holds it is, and whether that is a page.
        var stack: [(node: AXUIElement, clip: CGRect, row: Int?, parent: Int?, inPage: Bool)] = [
            (window, visible, nil, nil, false)
        ]
        // The windows above are read first: they are small, and this one may use up the limits.
        let numbers = above.isEmpty ? [] : windows.map { number($0) }
        for other in above.reversed() {
            guard let at = numbers.firstIndex(of: other) else { continue }
            stack.append((windows[at], visible, nil, nil, false))
        }
        // An app may list what is in one of its windows in the window below it too, as a browser
        // may with its bubbles: each object is read once.
        var met: Set<AXUIElement> = []
        var hasPage = false
        while let (node, clip, row, parent, inPage) = stack.popLast() {
            guard visited < nodes, goesOn(), timeLeft() != nil else {
                truncated = true
                break
            }
            if !above.isEmpty, !met.insert(node).inserted { continue }
            visited += 1
            let values = ask(
                node,
                [
                    kAXRoleAttribute, kAXSubroleAttribute, kAXPositionAttribute, kAXSizeAttribute, kAXTitleAttribute,
                    kAXDescriptionAttribute, kAXPlaceholderValueAttribute, kAXEnabledAttribute, kAXChildrenAttribute,
                ])
            guard let axRole = values[0] as? String else { continue }
            let frame = ElementReader.frame(values[2], values[3])
            // Off the screen, or scrolled out of sight, and so is everything in it.
            if !outOfSight, let frame, frame.width > 0, frame.height > 0, !frame.intersects(clip) { continue }
            let role = ElementRules.role(axRole, subrole: values[1] as? String)
            if role == .passwordField, let frame, !secure.contains(frame) { secure.append(frame) }

            let name = ElementRules.name(
                title: values[4] as? String, description: values[5] as? String, placeholder: values[6] as? String)
            let place = tree.nodes.count
            tree.nodes.append(
                ReadTree.Node(
                    parent: parent, role: role,
                    kind: axRole == kAXStaticTextRole ? .text : axRole == "AXHeading" ? .heading : .other, name: name))

            var row = row
            let inSight = frame.map { ElementRules.inSight($0, in: clip) } ?? false
            // One without a size is on the page for the page's own use: no scroll shows it.
            if let role, let frame, inSight || (outOfSight && frame.width > 0 && frame.height > 0) {
                if found.count < most {
                    let value: String?
                    if role == .stepper {
                        let read = ask(node, [kAXValueAttribute, kAXNumberOfCharactersAttribute])
                        value = ElementRules.stepperValue(read[0], characters: read[1])
                    } else if role == .passwordField || !ElementReader.valued.contains(role) {
                        value = nil
                    } else {
                        value = ElementRules.value(ask(node, [kAXValueAttribute])[0], role: role)
                    }
                    tree.nodes[place].control = found.count
                    found.append(
                        FoundElement(
                            role: role, name: name, value: value, enabled: values[7] as? Bool ?? true, frame: frame,
                            outOfSight: !inSight))
                    listed(node)
                    if role == .row && name == nil { row = found.count - 1 }
                } else {
                    // Password fields further on are still looked for, to be blacked out.
                    truncated = true
                }
            } else if axRole == kAXStaticTextRole {
                texts[place] = node
            }
            if let index = row, found[index].name == nil, ElementRules.namesRow(axRole, role: role, inPage: inPage) {
                let text = ask(node, [kAXValueAttribute])[0] as? String
                if let name = ElementRules.name(title: text, description: nil, placeholder: nil) {
                    if role == nil { tree.nodes[place].name = name }
                    found[index].name = name
                    row = nil
                }
            }
            if let role, ElementReader.textRoles.contains(role) { continue }
            // A scroll bar's page areas are buttons without names; scrolling is the model's own command.
            if axRole == kAXScrollBarRole { continue }

            var inner = clip
            if axRole == kAXScrollAreaRole || axRole == "AXWebArea", let frame { inner = clip.intersection(frame) }
            // A table's rows out of sight are objects too, thousands of them; the visible ones do,
            // unless what is out of sight is looked for.
            let rows =
                axRole == kAXTableRole || axRole == kAXOutlineRole
                ? ask(node, [outOfSight ? kAXRowsAttribute : kAXVisibleRowsAttribute])[0] as? [AXUIElement] : nil
            let children = rows ?? values[8] as? [AXUIElement] ?? []
            let ofPage = inPage || axRole == "AXWebArea"
            hasPage = hasPage || ofPage
            stack.append(contentsOf: children.reversed().map { ($0, inner, row, place, ofPage) })
        }
        if !hasPage, !truncated { optIn?.sawNoPage(pid) }
        let until = min(limit, elapsed() + limit * apartShare)
        found = ElementRules.toldApart(found, in: tree, among: apart) { place in
            guard let node = texts[place], goesOn(),
                let wait = ElementRules.requestTimeout(elapsed: elapsed(), limit: until)
            else { return nil }
            return AccessibilityTargets.values(node, [kAXValueAttribute], timeout: wait)[0] as? String
        }
        return .success(
            ElementTable(
                pid: pid64, windowID: windowID, items: found, secureFields: secure, truncated: truncated,
                visited: visited, seconds: elapsed(), keyboard: keyboard))
    }

    // MARK: Looking a control up (`locate`)

    /// A search by name looks this long at most: it answers a model's click that waits for it.
    static let searchLimit = 0.15
    /// And this long when it looks out of sight too: a long page has many more controls there.
    static let farSearchLimit = 0.8
    /// And at no more accessibility objects than this.
    static let searchNodes = 20_000
    /// How many parents up from what the system finds at a point a control is looked for.
    static let levels = 6

    /// The core's `locate`, in the image pixels of a frame of `geometry`: the control at a point,
    /// or the controls of a window that bear a name. Nothing of this app, or of an app in
    /// `excludedApps`, is read. The answer's `requestId` is the caller's to fill in.
    public func locate(_ query: LocateQuery, geometry: FrameGeometry, excludedApps: [String]) async -> Result<
        Located, ElementSkip
    > {
        await withCheckedContinuation { done in
            let answer: @Sendable () -> Void = {
                let start = DispatchTime.now().uptimeNanoseconds
                let found = self.look(query, geometry: geometry, excludedApps: excludedApps)
                let elapsedUs = (DispatchTime.now().uptimeNanoseconds - start) / 1000
                done.resume(
                    returning: found.map { found in
                        Located(
                            requestId: 0, elements: Elements(found.table, geometry: geometry).items,
                            surface: found.surface, beside: found.beside, controls: UInt32(clamping: found.controls),
                            truncated: found.table.truncated, elapsedUs: elapsedUs)
                    })
            }
            if case .name(_, _, _, true) = query { longReads.async(execute: answer) } else { quickly(answer) }
        }
    }

    /// What a query finds.
    private struct Looked {
        /// The controls found, and how many were looked at.
        var table: ElementTable
        var controls: Int
        /// For a point: what is there when it is no control, and its window when that is not the
        /// one in front.
        var surface: Surface?
        var beside: Frontmost?
    }

    private func look(_ query: LocateQuery, geometry: FrameGeometry, excludedApps: [String]) -> Result<Looked, ElementSkip>
    {
        guard AXIsProcessTrusted() else { return .failure(.unreadable) }
        let excluded = { (pid: Int64) -> ElementSkip? in
            if pid == self.ownPID { return .ownApp }
            let bundle = pid_t(exactly: pid).flatMap { NSRunningApplication(processIdentifier: $0)?.bundleIdentifier }
            return bundle.map(excludedApps.contains) == true ? .excludedApp : nil
        }
        switch query {
        case .point(let at):
            let point = geometry.desktopRect(forImageRect: CGRect(x: at.x, y: at.y, width: 0, height: 0)).origin
            guard let window = AccessibilityTargets.window(at: point) else { return .failure(.noWindow) }
            var (pid, id) = (pid_t(window.pid), window.id)
            // The menu bar is a window of the system, not of an app; its menus are the front app's.
            if NSRunningApplication(processIdentifier: pid) == nil,
                let front = NSWorkspace.shared.frontmostApplication
            {
                (pid, id) = (front.processIdentifier, 0)
            }
            if let skip = excluded(Int64(pid)) { return .failure(skip) }
            optIn.switchOn(pid)
            let (found, surface) = ElementReader.control(at: point, pid: pid)
            let table = ElementTable(
                pid: Int64(pid), windowID: id, items: found.map { [$0] } ?? [], secureFields: [],
                truncated: false, visited: 1, seconds: 0)
            return .success(
                Looked(
                    table: table, controls: found == nil ? 0 : 1, surface: surface,
                    beside: AccessibilityTargets.beside(window)))
        case .name(let name, let pid, let window, let outOfSight):
            if let skip = excluded(pid) { return .failure(skip) }
            let all = ElementReader.walk(
                pid, window, geometry.desktopRect, optIn: optIn,
                limit: outOfSight ? ElementReader.farSearchLimit : ElementReader.searchLimit,
                nodes: ElementReader.searchNodes, most: ElementReader.searchNodes, outOfSight: outOfSight,
                apart: { ElementRules.hasOne($0, of: name) })
            return all.map { Looked(table: ElementRules.bearing(name, in: $0), controls: $0.items.count) }
        }
    }

    /// The live object of the one control of the window `windowID` that is out of sight and has
    /// this role and exact name, of several the one at `place` (`ElementRules.outOfSight`).
    /// `visible` is the part of the desktop the frame shows; both are in global points.
    static func outOfSight(
        _ role: ElementRole, _ name: String, at place: CGPoint, pid: Int64, windowID: UInt32, visible: CGRect
    ) -> Result<ControlObject, Miss> {
        var objects: [AXUIElement] = []
        // The app was asked for its tree when the control was first found.
        let read = walk(
            pid, windowID, visible, optIn: nil, limit: farSearchLimit, nodes: searchNodes, most: searchNodes,
            outOfSight: true, listed: { objects.append($0) })
        switch read {
        case .failure(let skip): return .failure(.other(skip.inWords))
        case .success(let table):
            return ElementRules.outOfSight(role, name, at: place, in: table).map { ControlObject(objects[$0]) }
        }
    }

    /// The control at a global point in the app `pid`: the nearest of what the system finds there
    /// and its parents (`levels` up) that is a control, as a frame's table would list it. Without
    /// one, what the point lies on; neither when the app does not say.
    private static func control(at point: CGPoint, pid: pid_t) -> (FoundElement?, Surface?) {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, AccessibilityTargets.timeout)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success, let deepest = hit
        else { return (nil, nil) }
        var node = deepest
        for _ in 0...levels {
            let values = AccessibilityTargets.values(
                node,
                [
                    kAXRoleAttribute, kAXSubroleAttribute, kAXPositionAttribute, kAXSizeAttribute, kAXTitleAttribute,
                    kAXDescriptionAttribute, kAXPlaceholderValueAttribute, kAXEnabledAttribute, kAXParentAttribute,
                ])
            guard let axRole = values[0] as? String else { return (nil, nil) }
            if let role = ElementRules.role(axRole, subrole: values[1] as? String),
                let frame = ElementReader.frame(values[2], values[3])
            {
                let name = ElementRules.name(
                    title: values[4] as? String, description: values[5] as? String, placeholder: values[6] as? String)
                return (
                    FoundElement(role: role, name: name, value: nil, enabled: values[7] as? Bool ?? true, frame: frame), nil
                )
            }
            if axRole == kAXWindowRole || axRole == kAXApplicationRole { break }
            guard let parent = values[8], CFGetTypeID(parent) == AXUIElementGetTypeID() else { break }
            // The type was checked on the line before.
            node = parent as! AXUIElement
        }
        return (nil, surface(of: deepest))
    }

    /// What the deepest object the system finds at a point is to one who points there.
    private static func surface(of node: AXUIElement) -> Surface? {
        let values = AccessibilityTargets.values(
            node, [kAXRoleAttribute, kAXPositionAttribute, kAXSizeAttribute, kAXChildrenAttribute, kAXWindowAttribute])
        guard let axRole = values[0] as? String, let frame = ElementReader.frame(values[1], values[2]) else { return nil }
        let children = values[3] as? [AXUIElement] ?? []
        let bare =
            axRole == kAXWindowRole
            ? children.allSatisfy { child in
                let part = AccessibilityTargets.values(child, [kAXRoleAttribute, kAXSubroleAttribute])
                return ElementRules.isWindowFrame(part[0] as? String, subrole: part[1] as? String)
            } : children.isEmpty
        var window: CGRect?
        if let owner = values[4], CFGetTypeID(owner) == AXUIElementGetTypeID() {
            // The type was checked on the line before.
            let place = AccessibilityTargets.values(owner as! AXUIElement, [kAXPositionAttribute, kAXSizeAttribute])
            window = ElementReader.frame(place[0], place[1])
        }
        return ElementRules.surface(axRole, size: frame.size, window: window?.size, bare: bare)
    }

    /// The app's window the window server numbers `number` (`ElementRules.window`): one of its
    /// `windows`, or a sheet on one or on another sheet. Its requests go through `ask` and
    /// `numberOf`, as the read's other requests do.
    private static func window(
        numbered number: UInt32, among windows: [AXUIElement], ask: (AXUIElement, [String]) -> [CFTypeRef?],
        numberOf: (AXUIElement) -> UInt32?
    ) -> AXUIElement? {
        ElementRules.window(
            numbered: number, among: windows, numberOf: numberOf,
            sheets: { node in
                (ask(node, [kAXChildrenAttribute])[0] as? [AXUIElement] ?? []).filter {
                    ask($0, [kAXRoleAttribute])[0] as? String == kAXSheetRole
                }
            })
    }

    /// The rectangle of an accessibility position and size, in global points.
    private static func frame(_ position: CFTypeRef?, _ size: CFTypeRef?) -> CGRect? {
        guard let position, let size, CFGetTypeID(position) == AXValueGetTypeID(),
            CFGetTypeID(size) == AXValueGetTypeID()
        else { return nil }
        var origin = CGPoint.zero
        var extent = CGSize.zero
        // The types were checked above.
        guard AXValueGetValue(position as! AXValue, .cgPoint, &origin), AXValueGetValue(size as! AXValue, .cgSize, &extent)
        else { return nil }
        return CGRect(origin: origin, size: extent)
    }
}
