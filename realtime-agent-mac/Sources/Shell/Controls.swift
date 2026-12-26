// Reading a control and acting on it through the accessibility API, without input events: the real pointer
// stays the user's. When that is done, and what is read back, is the library's to say
// (realtime-agent-core/crates/shell/src/controls.rs).

import ApplicationServices
import CoreGraphics
import Foundation
import ShellProtocol

/// What the machine says about a control, read or done through the accessibility API. In the app
/// it is `AccessibilityControls`; a test stands in for the apps.
public protocol Controls: Sendable {
    /// The live object of `listed`, a control of the app `pid`'s front window as the table read
    /// it, found again at the global `point`: the object there or a few parents up whose role and
    /// place are the listed ones.
    func find(_ listed: FoundElement, pid: Int64, at point: CGPoint) -> Result<ControlObject, Miss>
    /// A number for a toggle, text for a field; nil when it has neither or did not answer.
    func value(of control: ControlObject) -> ControlValue?
    func press(_ control: ControlObject) -> Call
    /// Gives the control the keyboard.
    func focus(_ control: ControlObject) -> Call
    /// Whether the control has the keyboard; nil when the app did not answer.
    func hasKeyboard(_ control: ControlObject) -> Bool?
    /// The live object of the one control of the app `pid`'s window `windowID` that is out of
    /// sight and has this role and exact name, of several the one at `place`. `visible` is the
    /// part of the desktop that the model is shown, here and below; both are in global points.
    func outOfSight(
        _ role: ElementRole, _ name: String, at place: CGPoint, pid: Int64, windowID: UInt32, visible: CGRect
    ) -> Result<ControlObject, Miss>
    /// Whether the control's middle is in `visible` and in all that scrolls around it; nil when
    /// the app did not answer.
    func inSight(_ control: ControlObject, visible: CGRect) -> Bool?
    /// What scrolls the nearest scroll area that does not show the control one page toward it; nil
    /// when there is none, or the app did not answer.
    func page(toward control: ControlObject) -> ScrollPage?
    /// Does an accessibility action by its name.
    func perform(_ action: String, on control: ControlObject) -> Call
}

/// A scroll area and its accessibility action that scrolls it by a page.
public struct ScrollPage: Sendable {
    public let area: ControlObject
    public let action: String

    public init(area: ControlObject, action: String) {
        self.area = area
        self.action = action
    }
}

/// A live accessibility object: an `AXUIElement` in the app.
public struct ControlObject: @unchecked Sendable {
    public let object: AnyObject

    public init(_ object: AnyObject) {
        self.object = object
    }
}

public enum ControlValue: Equatable, Sendable {
    case number(Int)
    case text(String)
}

/// What came of one request that acts.
public enum Call: Equatable, Sendable {
    case done
    /// The app said no before doing anything (the control has no such action, is gone, or the
    /// value cannot be set): the ordinary way may still work.
    case refused(String)
    /// No answer in time: it may have happened all the same.
    case noAnswer
}

/// Why a listed control was not found again.
public enum Miss: Error, Equatable, Sendable {
    /// The app did not answer in time.
    case noAnswer
    /// Something else is there: the words say what.
    case other(String)
}

/// `Controls` through the accessibility API. It asks nothing without the Accessibility permission,
/// and never asks this app about itself: a request on one of this app's windows runs AppKit off
/// the main thread. The table never lists this app's controls, and `find` checks that the window at
/// the point is the listed app's.
public struct AccessibilityControls: Controls {
    /// A request that reads waits this long; one that acts, `actTimeout`.
    static let readTimeout: Float = 0.15
    static let actTimeout: Float = 0.25
    /// How many parents up from the object at the point the listed control is looked for.
    static let levels = 4

    public init() {}

    public func find(_ listed: FoundElement, pid: Int64, at point: CGPoint) -> Result<ControlObject, Miss> {
        guard AXIsProcessTrusted(), let pid = pid_t(exactly: pid), pid != getpid() else {
            return .failure(.other("this app may not read controls through Accessibility"))
        }
        guard AccessibilityTargets.owner(at: point) == pid else {
            return .failure(.other("another window is over the point"))
        }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, AccessibilityControls.readTimeout)
        var hit: AXUIElement?
        switch AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) {
        case .success: break
        case .cannotComplete: return .failure(.noAnswer)
        default: return .failure(.other("nothing at the point answers through Accessibility"))
        }
        guard var node = hit else { return .failure(.other("nothing at the point answers through Accessibility")) }
        for _ in 0...AccessibilityControls.levels {
            let values = AccessibilityTargets.values(
                node, [kAXRoleAttribute, kAXSubroleAttribute, kAXPositionAttribute, kAXSizeAttribute, kAXParentAttribute],
                timeout: AccessibilityControls.readTimeout)
            guard let role = values[0] as? String else { return .failure(.noAnswer) }
            if ElementRules.role(role, subrole: values[1] as? String) == listed.role,
                let frame = AccessibilityControls.frame(values[2], values[3]),
                abs(frame.minX - listed.frame.minX) <= 1, abs(frame.minY - listed.frame.minY) <= 1,
                abs(frame.width - listed.frame.width) <= 1, abs(frame.height - listed.frame.height) <= 1
            {
                return .success(ControlObject(node))
            }
            if role == kAXWindowRole || role == kAXApplicationRole { break }
            guard let parent = values[4], CFGetTypeID(parent) == AXUIElementGetTypeID() else { break }
            // The type was checked on the line before.
            node = parent as! AXUIElement
        }
        return .failure(.other("the control at the point is not the one the controls table lists"))
    }

    public func value(of control: ControlObject) -> ControlValue? {
        switch AccessibilityTargets.values(element(control), [kAXValueAttribute], timeout: AccessibilityControls.readTimeout)[0] {
        case let number as NSNumber: return .number(number.intValue)
        case let text as String: return .text(text)
        default: return nil
        }
    }

    public func press(_ control: ControlObject) -> Call {
        let element = element(control)
        AXUIElementSetMessagingTimeout(element, AccessibilityControls.actTimeout)
        return AccessibilityControls.call(AXUIElementPerformAction(element, kAXPressAction as CFString))
    }

    public func focus(_ control: ControlObject) -> Call {
        let element = element(control)
        AXUIElementSetMessagingTimeout(element, AccessibilityControls.actTimeout)
        return AccessibilityControls.call(
            AXUIElementSetAttributeValue(element, kAXFocusedAttribute as CFString, kCFBooleanTrue))
    }

    /// Its own word, or else its app's: AppKit says a field has no focus while its window is not
    /// the key window, though the app's focused element is that field.
    public func hasKeyboard(_ control: ControlObject) -> Bool? {
        let element = element(control)
        let own = AccessibilityTargets.values(element, [kAXFocusedAttribute], timeout: AccessibilityControls.readTimeout)[0]
            as? Bool
        var pid: pid_t = 0
        guard own != true, AXUIElementGetPid(element, &pid) == .success else { return own }
        let app = AXUIElementCreateApplication(pid)
        guard
            let held = AccessibilityTargets.values(
                app, [kAXFocusedUIElementAttribute], timeout: AccessibilityControls.readTimeout)[0],
            CFGetTypeID(held) == AXUIElementGetTypeID()
        else { return own }
        return CFEqual(held, element) ? true : own
    }

    public func outOfSight(
        _ role: ElementRole, _ name: String, at place: CGPoint, pid: Int64, windowID: UInt32, visible: CGRect
    ) -> Result<ControlObject, Miss> {
        ElementReader.outOfSight(role, name, at: place, pid: pid, windowID: windowID, visible: visible)
    }

    public func inSight(_ control: ControlObject, visible: CGRect) -> Bool? {
        guard let (frame, around) = AccessibilityControls.surroundings(element(control)) else { return nil }
        let middle = CGPoint(x: frame.midX, y: frame.midY)
        return visible.contains(middle) && around.allSatisfy { $0.frame.contains(middle) }
    }

    public func page(toward control: ControlObject) -> ScrollPage? {
        guard let (frame, around) = AccessibilityControls.surroundings(element(control)) else { return nil }
        for one in around where one.role == kAXScrollAreaRole {
            if let action = ElementRules.page(toward: frame, in: one.frame) {
                return ScrollPage(area: ControlObject(one.node), action: action)
            }
        }
        return nil
    }

    public func perform(_ action: String, on control: ControlObject) -> Call {
        let element = element(control)
        AXUIElementSetMessagingTimeout(element, AccessibilityControls.actTimeout)
        return AccessibilityControls.call(AXUIElementPerformAction(element, action as CFString))
    }

    /// Where `element` is, in global points, and what around it shows only a part of what it
    /// holds, nearest first: scroll areas and web pages. Nil when the app did not answer.
    private static func surroundings(_ element: AXUIElement) -> (
        frame: CGRect, around: [(node: AXUIElement, role: String, frame: CGRect)]
    )? {
        var place: CGRect?
        var around: [(node: AXUIElement, role: String, frame: CGRect)] = []
        var node = element
        while true {
            let values = AccessibilityTargets.values(
                node, [kAXRoleAttribute, kAXPositionAttribute, kAXSizeAttribute, kAXParentAttribute],
                timeout: readTimeout)
            guard let role = values[0] as? String else { return nil }
            let frame = AccessibilityControls.frame(values[1], values[2])
            if place == nil {
                guard let frame else { return nil }
                place = frame
            } else if role == kAXScrollAreaRole || role == "AXWebArea", let frame {
                around.append((node, role, frame))
            }
            guard role != kAXWindowRole, role != kAXApplicationRole, let parent = values[3],
                CFGetTypeID(parent) == AXUIElementGetTypeID()
            else { break }
            // The type was checked on the line before.
            node = parent as! AXUIElement
        }
        return place.map { (frame: $0, around: around) }
    }

    private func element(_ control: ControlObject) -> AXUIElement {
        // Every object this gives out is one.
        control.object as! AXUIElement
    }

    /// An error that says the app did nothing is a refusal; one that may come after the app did
    /// it (no answer in time, a failure it does not explain) is not.
    static func call(_ error: AXError) -> Call {
        switch error {
        case .success: return .done
        case .cannotComplete, .failure: return .noAnswer
        default: return .refused("accessibility error \(error.rawValue)")
        }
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
