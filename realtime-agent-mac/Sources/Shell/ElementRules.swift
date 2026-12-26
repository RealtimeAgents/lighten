import CoreGraphics
import Foundation
import ShellProtocol

/// A control as the reader found it, where it is on the desktop.
public struct FoundElement: Equatable, Sendable {
    public var role: ElementRole
    public var name: String?
    /// What tells it from others of its role and name (`ElementRules.toldApart`).
    public var within: String?
    public var value: String?
    public var enabled: Bool
    /// In global points: the origin is the main display's top-left corner and y grows downward.
    public var frame: CGRect
    /// It is scrolled out of view, `frame` where it would be.
    public var outOfSight: Bool

    public init(
        role: ElementRole, name: String?, within: String? = nil, value: String?, enabled: Bool, frame: CGRect,
        outOfSight: Bool = false
    ) {
        self.role = role
        self.name = name
        self.within = within
        self.value = value
        self.enabled = enabled
        self.frame = frame
        self.outOfSight = outOfSight
    }
}

/// The controls of one window and of those of its app that were read with it, at one time.
public struct ElementTable: Equatable, Sendable {
    public var pid: Int64
    public var windowID: UInt32
    /// In the order of the accessibility tree; at most `maxElements`, or `maxWindowElements` when
    /// the window was read on beside the frames.
    public var items: [FoundElement]
    /// Every password field found, listed or not, and the one with the keyboard: what the frame
    /// blacks out before it leaves the machine. In global points.
    public var secureFields: [CGRect]
    /// The window has more: the read stopped at its limit of controls, of objects or of time.
    public var truncated: Bool
    /// How many accessibility objects the read looked at, and how long it took.
    public var visited: Int
    public var seconds: Double
    /// The window of the app that has the keyboard, as the app said in the read; nil when it did
    /// not say.
    public var keyboard: UInt32?

    public init(
        pid: Int64, windowID: UInt32, items: [FoundElement], secureFields: [CGRect], truncated: Bool, visited: Int,
        seconds: Double, keyboard: UInt32? = nil
    ) {
        self.pid = pid
        self.windowID = windowID
        self.items = items
        self.secureFields = secureFields
        self.truncated = truncated
        self.visited = visited
        self.seconds = seconds
        self.keyboard = keyboard
    }
}

/// Why a window's controls were not read.
public enum ElementSkip: Error, Equatable, Sendable {
    /// No app is in front, or it has no window on the screen.
    case noWindow
    /// The window in front is this app's own. Nothing of this app is ever read: an accessibility
    /// call on its own windows runs AppKit's answer on the calling thread, off the main thread, and
    /// can crash the app.
    case ownApp
    /// The user left the app out of the picture.
    case excludedApp
    /// The app did not answer in time or did not list the window, or this app lacks the
    /// Accessibility permission.
    case unreadable
}

extension ElementSkip {
    /// Why nothing was read, for the core's records.
    public var inWords: String {
        switch self {
        case .noWindow: return "no window is there"
        case .ownApp: return "the window is this app's own"
        case .excludedApp: return "the app is left out of the picture"
        case .unreadable: return "the app did not answer, or the Accessibility permission is missing"
        }
    }
}

/// What a frame does about the front window's controls (`ElementRules.step`).
public enum ControlsStep: Equatable, Sendable {
    /// It goes with the table read before, and is masked by it.
    case keep
    /// It waits for a read of its own.
    case wait
    /// It goes with the table read before, and a read for it starts beside the frames.
    case readBeside
}

/// What a frame that was sent does about the rest of its window's controls, which are read on
/// beside the frames (`ElementRules.wholeStep`).
public enum WholeStep: Equatable, Sendable {
    /// Nothing: a read under way goes on.
    case keep
    /// A read under way stops, and what the newest one found no longer counts.
    case stop
    /// The window is read from its first control on, after the read under way, if any, has stopped.
    case start
}

/// Which app's window may be read, and what a control is called. Pure rules, apart from the
/// system calls of `ElementReader`.
public enum ElementRules {
    /// A name is cut to this many characters, and a longer value is not sent at all: the frame's
    /// message stays small and a field's whole text is not the model's business.
    public static let textLimit = 80

    /// The app and window whose controls go with a frame that reports `frontmost`, or why none.
    /// `ownPID` is this process; `excludedApps` are bundle identifiers.
    public static func target(of frontmost: Frontmost?, ownPID: Int64, excludedApps: [String]) -> Result<
        (pid: Int64, windowID: UInt32), ElementSkip
    > {
        guard let frontmost else { return .failure(.noWindow) }
        if frontmost.pid == ownPID { return .failure(.ownApp) }
        if let bundle = frontmost.bundleId, excludedApps.contains(bundle) { return .failure(.excludedApp) }
        guard let window = frontmost.window else { return .failure(.noWindow) }
        return .success((frontmost.pid, window.id))
    }

    /// The window the window server numbers `number`: one of an app's `windows`, else a sheet,
    /// which the window server counts as a window of its own, on one of them or on another sheet
    /// (a Save panel is a sheet on its document, and its "replace it?" alert a sheet on the
    /// panel). Looked for nearest first. `numberOf` gives an object's number, nil when it has none
    /// or the app did not answer; `sheets` gives the sheets on an object.
    public static func window<Node>(
        numbered number: UInt32, among windows: [Node], numberOf: (Node) -> UInt32?, sheets: (Node) -> [Node]
    ) -> Node? {
        var level = windows
        while !level.isEmpty {
            if let found = level.first(where: { numberOf($0) == number }) { return found }
            level = level.flatMap(sheets)
        }
        return nil
    }

    /// How long the next accessibility request of a read may wait, `elapsed` seconds into a read
    /// that may take `limit`: what is left of the limit, so that however many requests the read
    /// makes, an app that answers none of them holds the frame no longer than the limit. Nil once
    /// less than a millisecond is left: the read asks nothing more.
    public static func requestTimeout(elapsed: Double, limit: Double) -> Float? {
        let left = limit - elapsed
        // A wait of 0 stands for the system's default of 6 s, and one under a millisecond gains nothing.
        return left >= 0.001 ? Float(left) : nil
    }

    /// Whether `table` still describes a frame: the frame's picture did not change since the read,
    /// and the same window is in front. Otherwise the frame needs a read of its own.
    public static func stillHolds(_ table: ElementTable, frontmost: Frontmost?, pictureChanged: Bool) -> Bool {
        !pictureChanged && frontmost?.pid == table.pid && frontmost?.window?.id == table.windowID
    }

    /// What a frame does about the controls when the shell perceives in `mode` and reads them as
    /// `reads` says. `known`: the newest read that ended, found something or not, was of the
    /// frame's window. `holds`: its table still describes the frame (`stillHolds`). `reading`: a
    /// read beside the frames is under way.
    ///
    /// In `normal` a frame waits for a read of its own whenever the table does not hold. In `motion` a frame
    /// waits only while nothing is known of the password fields of its window, which it must not show: when
    /// that window has just come to the front.
    public static func step(_ mode: PerceiveMode, _ reads: ElementsWhen, known: Bool, holds: Bool, reading: Bool)
        -> ControlsStep
    {
        switch mode {
        case .normal:
            return holds && reads != .everyFrame ? .keep : .wait
        case .motion:
            if !known { return .wait }
            if reading { return .keep }
            return holds && reads != .everyFrame ? .keep : .readBeside
        }
    }

    /// Whether two reads of a window found the same controls in the same places, as far as both
    /// reached: one that stops at its time limit reaches now further, now less far. What a control
    /// is called or holds may differ (Pause that became Play).
    public static func inPlace(_ one: ElementTable, _ other: ElementTable) -> Bool {
        func near(_ a: CGFloat, _ b: CGFloat) -> Bool { abs(a - b) <= 1 }
        return one.pid == other.pid && one.windowID == other.windowID
            && zip(one.items, other.items).allSatisfy { a, b in
                a.role == b.role && near(a.frame.minX, b.frame.minX) && near(a.frame.minY, b.frame.minY)
                    && near(a.frame.width, b.frame.width) && near(a.frame.height, b.frame.height)
            }
    }

    /// What a frame does about the rest of its window's controls. `quick` is what its own read
    /// found, nil when it has none or they are not to be read on; `last` what the frame's own read
    /// had found when the newest read of the whole window began, nil when none counts. `underWay`:
    /// that read has not ended. `changed`: the picture changed since it began. `rested`: since it
    /// ended, as long has passed as it took.
    ///
    /// A read under way stops only when a control the frames' own reads find has gone or moved:
    /// where a video plays or a caret blinks every picture differs, and no read would ever end.
    /// What changed meanwhile is read once more after it, with a rest between them, so that the app
    /// is not asked all the time.
    public static func wholeStep(
        _ quick: ElementTable?, last: ElementTable?, underWay: Bool, changed: Bool, rested: Bool
    ) -> WholeStep {
        guard let quick else { return .stop }
        guard let last, inPlace(last, quick) else { return quick.truncated ? .start : .stop }
        return quick.truncated && !underWay && changed && rested ? .start : .keep
    }

    /// `quick` with the controls after its own that `whole`, a read of the window that went on
    /// further, found, and with what `whole` says is around its own, where the two began alike;
    /// else `quick` as it is.
    public static func completed(_ quick: ElementTable, by whole: ElementTable?) -> ElementTable {
        guard quick.truncated, let whole, whole.items.count > quick.items.count, inPlace(whole, quick) else {
            return quick
        }
        var full = quick
        for (i, read) in whole.items.prefix(quick.items.count).enumerated() where full.items[i].name == read.name {
            // The rest of the window may have more of the name, which the frame's own read did not see.
            full.items[i].within = read.within ?? full.items[i].within
        }
        full.items += whole.items[quick.items.count...]
        full.truncated = whole.truncated
        return full
    }

    /// The protocol's role for an accessibility role and subrole; nil for one that is not a
    /// control the model acts on (text, images, groups, the window itself).
    public static func role(_ role: String, subrole: String?) -> ElementRole? {
        switch role {
        // AppKit's switch is a button with the switch subrole (macOS 14.6).
        case "AXButton": return subrole == "AXSwitch" ? .switch : .button
        case "AXLink": return .link
        case "AXTextField":
            switch subrole {
            case "AXSearchField": return .searchField
            case "AXSecureTextField": return .passwordField
            default: return .textField
            }
        case "AXTextArea": return .textArea
        case "AXComboBox": return .comboBox
        case "AXCheckBox": return subrole == "AXSwitch" ? .switch : .checkbox
        case "AXRadioButton": return subrole == "AXTabButton" ? .tab : .radioButton
        case "AXPopUpButton": return .popUpButton
        case "AXMenuButton": return .menuButton
        // A menu of the menu bar is asked for by its name like an item of an open one.
        case "AXMenuItem", "AXMenuBarItem": return .menuItem
        case "AXRow": return .row
        case "AXSlider": return .slider
        case "AXDisclosureTriangle": return .disclosureTriangle
        case "AXIncrementor": return .stepper
        default: return nil
        }
    }

    /// A picture smaller than this on a side, in points, is an icon, not something to point into.
    static let surfaceSide: CGFloat = 100

    /// What a point with no control lies on, from the deepest object the system finds there: its
    /// accessibility role and size, the size of its window, and whether it is `bare`, holding
    /// nothing the system knows of. Nil when the object says nothing about it.
    ///
    /// A browser reports a page's `<canvas>` as an image; games and remote desktops are a bare
    /// group that fills the window, or the window itself. An empty box in a page is a bare group
    /// too, but a part of the page's own content unless it takes up most of the window.
    public static func surface(_ role: String, size: CGSize, window: CGSize?, bare: Bool) -> Surface? {
        switch role {
        case "AXApplication": return nil
        case "AXWindow": return bare ? .canvas : .content
        // A cell of a spreadsheet has no name to call it by. One in a list is in a row, a control.
        case "AXCell": return .canvas
        case "AXImage", "AXCanvas", "AXWebArea":
            return bare && min(size.width, size.height) >= surfaceSide ? .canvas : .content
        case "AXGroup", "AXScrollArea", "AXUnknown":
            guard bare, let window else { return .content }
            return size.width * size.height * 2 >= window.width * window.height ? .canvas : .content
        default: return .content
        }
    }

    /// Whether a window's child is a part of its frame, which says nothing of what the window
    /// shows: a button of its title bar, its title, its toolbar.
    public static func isWindowFrame(_ role: String?, subrole: String?) -> Bool {
        switch role {
        case "AXStaticText", "AXToolbar": return true
        case "AXButton":
            return ["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"].contains(subrole)
        default: return false
        }
    }

    /// Whether a control called `name`, with the text `within` around it, bears the name `words` for
    /// a search (`LocateQuery.name`): every word of `words` is a word of one of the two, and one at
    /// least of `name`. The core's rule (`bears` in its `locate.rs`), so that what the shell finds
    /// is never less than what the core then picks from.
    public static func bears(_ name: String?, within: String? = nil, words: String) -> Bool {
        let wanted = split(words)
        return wanted.contains { has(name, $0) } && wanted.allSatisfy { has(name, $0) || has(within, $0) }
    }

    /// Whether `name` has one of `words`: only such a control can bear them.
    public static func hasOne(_ name: String?, of words: String) -> Bool {
        split(words).contains { has(name, $0) }
    }

    /// Whether `word` is a word of `text`, compared without case; one written without spaces
    /// (Chinese, not ASCII) may be inside one of its own.
    private static func has(_ text: String?, _ word: String) -> Bool {
        guard let text else { return false }
        return split(text).contains(word) || (!word.allSatisfy(\.isASCII) && text.lowercased().contains(word))
    }

    /// Runs of letters and digits.
    private static func split(_ text: String) -> [String] {
        text.lowercased().split(whereSeparator: { !($0.isLetter || $0.isNumber) }).map(String.init)
    }

    /// The controls of `table` that bear the name `words` (`bears`): those in sight first, at most
    /// `maxLocated`.
    public static func bearing(_ words: String, in table: ElementTable) -> ElementTable {
        let bearing = table.items.filter { bears($0.name, within: $0.within, words: words) }
        var found = table
        found.items = Array((bearing.filter { !$0.outOfSight } + bearing.filter(\.outOfSight)).prefix(maxLocated))
        found.truncated = table.truncated || bearing.count > maxLocated
        return found
    }

    /// Which control of `table` is the one out of sight of this role and exact name, of several
    /// the one that `place`, a global point, is on; or, when there is none, that in words.
    public static func outOfSight(
        _ role: ElementRole, _ name: String, at place: CGPoint, in table: ElementTable
    ) -> Result<Int, Miss> {
        let called = table.items.indices.filter {
            table.items[$0].outOfSight && table.items[$0].role == role && table.items[$0].name == name
        }
        let words = role.rawValue.replacingOccurrences(of: "_", with: " ")
        switch called.count {
        case 1: return .success(called[0])
        case 0:
            let reach = table.truncated ? " as far as the window was read" : ""
            return .failure(.other("no \(words) called \"\(name)\" is out of sight\(reach)"))
        default:
            let there = called.filter { table.items[$0].frame.contains(place) }
            if there.count == 1 { return .success(there[0]) }
            return .failure(
                .other(
                    "\(called.count) controls out of sight are each a \(words) called \"\(name)\", and where this one "
                        + "was found there \(there.isEmpty ? "is none now" : "are \(there.count)")"))
        }
    }

    /// The accessibility action that scrolls `area`, a scroll area, one page toward `control`, both
    /// in global points; nil when the control's middle is in the area.
    public static func page(toward control: CGRect, in area: CGRect) -> String? {
        if control.midY >= area.maxY { return "AXScrollDownByPage" }
        if control.midY < area.minY { return "AXScrollUpByPage" }
        if control.midX >= area.maxX { return "AXScrollRightByPage" }
        if control.midX < area.minX { return "AXScrollLeftByPage" }
        return nil
    }

    /// What a control is called: the first of its title, description and placeholder that has
    /// any text, without the spaces around it, cut to `textLimit` characters.
    public static func name(title: String?, description: String?, placeholder: String?) -> String? {
        for text in [title, description, placeholder] {
            guard let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else { continue }
            return trimmed.count > textLimit ? String(trimmed.prefix(textLimit)) : trimmed
        }
        return nil
    }

    /// A control no higher or no wider than this is the edge of one that was scrolled away: a browser
    /// cuts what it says of its place to what still shows, half a pixel of a search box for one, and
    /// no click there does what the control is for.
    static let sliver: CGFloat = 1.5

    /// Whether the middle of `frame` is in `clip`, and there is something of it to act on.
    public static func inSight(_ frame: CGRect, in clip: CGRect) -> Bool {
        min(frame.width, frame.height) > sliver && clip.contains(CGPoint(x: frame.midX, y: frame.midY))
    }

    /// Whether a row without a name of its own is called by what this in it says, the first one that says
    /// anything: a text, or a field, as Finder writes a file's name in one. In a page a field in a row is a
    /// quantity or the like. Never a password field.
    public static func namesRow(_ axRole: String, role: ElementRole?, inPage: Bool) -> Bool {
        axRole == "AXStaticText" || (role == .textField && !inPage)
    }

    /// What a stepper that takes text holds, empty or not: a page's number box is one, and tells how
    /// many `characters` stand in it. Nil for two arrows alone: by its value the core knows that text
    /// may be typed there.
    public static func stepperValue(_ raw: Any?, characters: Any?) -> String? {
        characters == nil ? nil : value(raw, role: .stepper) ?? ""
    }

    /// A control's value as the model reads it, or nil: a toggle's number as `on`, `off` or
    /// `mixed`, a number as it is written, text up to `textLimit` characters. A password
    /// field's value is never read, so it never comes here.
    public static func value(_ raw: Any?, role: ElementRole) -> String? {
        switch raw {
        case let number as NSNumber:
            switch role {
            case .checkbox, .switch, .radioButton, .tab, .disclosureTriangle:
                return [0: "off", 1: "on", 2: "mixed"][number.intValue]
            default:
                return number.stringValue
            }
        case let text as String:
            guard !text.isEmpty, text.count <= textLimit else { return nil }
            return text
        default:
            return nil
        }
    }
}
