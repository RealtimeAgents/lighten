// What lies under an action, read from the machine for the judgement before it (`ExecutorSystem`).

import CoreGraphics
import ShellProtocol

/// An element of another app as the accessibility API describes it: the control an action would
/// land on, or the element that has the keyboard.
public struct Element: Equatable, Sendable {
    /// The app's name, for the question.
    public var app: Wording
    public var bundleId: String?
    /// The accessibility role, such as `AXButton`; nil when nothing could be read.
    public var role: String?
    public var subrole: String?
    /// The element's title, or its description when it has no title; empty when it has neither.
    public var name: String
    /// What a field shows while it is empty, of the one that has the keyboard.
    public var placeholder: String?

    /// The roles a click presses. A menu in the menu bar only opens, so it is not among them.
    static let pressed: Set<String> = ["AXButton", "AXMenuButton", "AXMenuItem", "AXLink"]

    public init(app: Wording, bundleId: String?, role: String?, subrole: String?, name: String) {
        self.app = app
        self.bundleId = bundleId
        self.role = role
        self.subrole = subrole
        self.name = name
    }
}

/// What lies under an action, read from the machine.
public protocol Targets: Sendable {
    /// The control at a global point, in the app whose window is there: the nearest element of
    /// one of `Element.pressed` from the deepest element at the point up, or the deepest one,
    /// with its role only, when none is near. Nil when nothing could be read, or when the only
    /// windows there are this app's own.
    func control(at point: CGPoint) -> Element?
    /// The element that has the keyboard in the app in front; its role is nil when it could not
    /// be read. Nil when the app in front is this one or is not known.
    func focus() -> Element?
    /// The default button of the window or the sheet that has the keyboard in the app in front, which
    /// a Return presses there; nil when it has none, or when none answers.
    func defaultButton() -> Element?
    /// Whether the window a close would take away says it holds changes that are not saved: the
    /// window of the control at `point`, or with no point the window that has the keyboard in the
    /// app in front. False when it could not be read.
    func unsavedWindow(at point: CGPoint?) -> Bool
    /// The number of the window a click at a global point lands on, as the window server lists
    /// it; nil when it is not known.
    func windowID(at point: CGPoint) -> UInt32?
    /// The windows at a global point from the front one back, without this app's own; none when
    /// they are not known.
    func windowsUnder(_ point: CGPoint) -> [WindowUnder]
    /// The app in front, by its process, and its front window as the frames tell it
    /// (`Frontmost.frontWindow`); nil when the system does not say.
    func frontWindow() -> (pid: Int64, window: UInt32?)?
    /// The number of the window of the app `pid` that has the keyboard, as the app says; nil when
    /// it does not answer.
    func focusedWindow(of pid: Int64) -> UInt32?
    /// The control that has the keyboard in the app in front, to be asked later whether it still
    /// has it (`Controls.hasKeyboard`); nil when the app in front is this one or none answers.
    func keyboardControl() -> ControlObject?
    /// What is selected where the keyboard is in the app in front, which a key deletes; nil when it
    /// does not say. With `item`, a menu's item at this point, what that acts on: an item of a
    /// context menu acts on what was clicked, which may be another thing, so there it is nil too.
    func selection(by item: CGPoint?) -> Selected?
}

extension Targets {
    /// Not known, for what reads no windows.
    public func defaultButton() -> Element? { nil }
    public func windowID(at point: CGPoint) -> UInt32? { nil }
    public func windowsUnder(_ point: CGPoint) -> [WindowUnder] { [] }
    public func frontWindow() -> (pid: Int64, window: UInt32?)? { nil }
    public func focusedWindow(of pid: Int64) -> UInt32? { nil }
    public func keyboardControl() -> ControlObject? { nil }
    public func selection(by item: CGPoint?) -> Selected? { nil }
}

/// What is selected in the app in front.
public struct Selected: Equatable, Sendable {
    /// So many are named to the user: more of them in one question nobody reads.
    public static let named = 5

    /// The names that could be read of the first ones, as the app has them.
    public var names: [String]
    /// How many are selected.
    public var count: Int

    public init(names: [String], count: Int) {
        self.names = names
        self.count = count
    }

}

/// A window under a point, and whose it is.
public struct WindowUnder: Equatable, Sendable {
    /// The app that owns it, by its process and bundle identifier. The system's own windows (the
    /// menu bar, an open panel that another process draws) count as those of the app in front.
    public var pid: Int64
    public var bundleId: String?
    /// 0 for an app's ordinary windows; panels that float, menu-bar items and menus are above.
    public var layer: Int
    /// It covers its whole display.
    public var spansDisplay: Bool

    public init(pid: Int64, bundleId: String?, layer: Int, spansDisplay: Bool) {
        self.pid = pid
        self.bundleId = bundleId
        self.layer = layer
        self.spansDisplay = spansDisplay
    }

    /// Whether a click there may go through it to what is below. A window from the Dock's layer up (a banner
    /// of the system's) or one above the ordinary ones over the whole display (the border drawn while a
    /// screen is shared) may let clicks through, and the window server does not say which do.
    var mayLetThrough: Bool {
        layer > 0 && (layer >= Int(CGWindowLevelForKey(.dockWindow)) || spansDisplay)
    }
}
