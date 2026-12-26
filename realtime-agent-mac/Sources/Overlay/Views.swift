// The overlay's windows and the few views drawn by hand.

import AppKit
import ShellProtocol

/// A borderless panel above other apps' windows, on every Space. Showing it never makes this app
/// the active one, and only a panel that `takesKeyboard` can get the keyboard.
@MainActor
final class OverlayPanel: NSPanel {
    private let takesKeyboard: Bool

    /// A click on a `clickThrough` panel goes to whatever is under it.
    init(content: NSView, clickThrough: Bool, takesKeyboard: Bool) {
        self.takesKeyboard = takesKeyboard
        // The style is given here and not set later: the system reads "non-activating" only when
        // the window is made.
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        level = .statusBar
        // Nowhere to be seen: what VoiceOver calls it.
        title = "Lighten"
        // The surfaces are dark whatever the system's appearance is; the text follows them.
        appearance = NSAppearance(named: .darkAqua)
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        ignoresMouseEvents = clickThrough
        hidesOnDeactivate = false
        isReleasedWhenClosed = false
        animationBehavior = .none
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        contentView = content
    }

    override var canBecomeKey: Bool { takesKeyboard }
    override var canBecomeMain: Bool { false }

    /// Each left mouse-down on the panel, before its views get it.
    var onMouseDown: ((NSEvent) -> Void)?

    override func sendEvent(_ event: NSEvent) {
        if event.type == .leftMouseDown { onMouseDown?(event) }
        super.sendEvent(event)
    }

    /// Makes the panel as large as its content needs.
    func fit() {
        if let contentView { setContentSize(contentView.fittingSize) }
    }
}

/// The dark rounded shape each part of the overlay sits on, around `content`.
@MainActor
final class Surface: NSView {
    private let radius: CGFloat
    private let alpha: CGFloat

    /// `clear`: what is under it shines through a little; not where it stands over words.
    init(_ content: NSView, radius: CGFloat, padding: NSSize, clear: Bool = true) {
        self.radius = radius
        alpha = clear ? 0.92 : 1
        super.init(frame: .zero)
        content.translatesAutoresizingMaskIntoConstraints = false
        addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: leadingAnchor, constant: padding.width),
            content.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -padding.width),
            content.topAnchor.constraint(equalTo: topAnchor, constant: padding.height),
            content.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -padding.height),
        ])
    }

    required init?(coder: NSCoder) { fatalError("made in code only") }

    override func draw(_ dirtyRect: NSRect) {
        NSColor(white: 0.1, alpha: alpha).setFill()
        NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius).fill()
    }
}

extension NSEvent {
    /// Whether a press of the mouse is the user's: its button is down, and not by an event of this app's own.
    /// One that a page's script or VoiceOver makes is none, for no mouse is there; one from a program with which
    /// somebody works this Mac from afar is.
    var isByHand: Bool { CGEventSource.buttonState(.hidSystemState, button: .left) && !EventTag.isOn(cgEvent) }
}

/// A button that works in a panel that never has the keyboard: one click, no focus.
@MainActor
class ClickButton: NSView {
    /// What it says. Its size is its words': a panel of its own is fitted to it anew.
    var title: String {
        didSet {
            setAccessibilityLabel(title)
            invalidateIntrinsicContentSize()
            needsDisplay = true
        }
    }
    private var words: NSAttributedString {
        NSAttributedString(
            string: title,
            attributes: [.font: NSFont.systemFont(ofSize: 12, weight: .medium), .foregroundColor: NSColor.white])
    }
    private let fill: NSColor
    /// The mouse went down on the button; with whether it is a press of the user's (`NSEvent.isByHand`).
    var onPress: (_ byHand: Bool) -> Void = { _ in }
    /// The mouse came up on the button after going down on it.
    var onClick: () -> Void = {}
    /// Whether a press that begins now is meant for the button; one that is not does nothing.
    var isMeant: (NSEvent) -> Bool = { _ in true }
    private var pressed = false

    init(title: String, fill: NSColor) {
        self.title = title
        self.fill = fill
        super.init(frame: .zero)
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(title)
    }

    required init?(coder: NSCoder) { fatalError("made in code only") }

    override var intrinsicContentSize: NSSize {
        let text = words.size()
        return NSSize(width: ceil(text.width) + 20, height: 24)
    }

    override func draw(_ dirtyRect: NSRect) {
        fill.setFill()
        NSBezierPath(roundedRect: bounds, xRadius: bounds.height / 2, yRadius: bounds.height / 2).fill()
        let line = words
        let text = line.size()
        line.draw(at: NSPoint(x: (bounds.width - text.width) / 2, y: (bounds.height - text.height) / 2))
    }

    // The panel is never the key window, so every click on it is a "first" click.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    // Taken so that the matching `mouseUp` comes here.
    override func mouseDown(with event: NSEvent) {
        pressed = isMeant(event)
        if pressed { onPress(event.isByHand) }
    }

    override func mouseUp(with event: NSEvent) {
        if pressed, bounds.contains(convert(event.locationInWindow, from: nil)) { onClick() }
    }

    /// From VoiceOver, or from another program: never by the mouse itself.
    override func accessibilityPerformPress() -> Bool {
        onPress(false)
        onClick()
        return true
    }
}

/// The confirmation's countdown: a bar that empties from the right.
@MainActor
final class CountdownBar: NSView {
    /// The part still full, from 1 down to 0.
    var remaining: Double = 1 {
        didSet { needsDisplay = true }
    }

    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: 4) }

    override func draw(_ dirtyRect: NSRect) {
        NSColor(white: 1, alpha: 0.18).setFill()
        NSBezierPath(roundedRect: bounds, xRadius: 2, yRadius: 2).fill()
        NSColor.systemOrange.setFill()
        let full = NSRect(x: 0, y: 0, width: bounds.width * remaining, height: bounds.height)
        NSBezierPath(roundedRect: full, xRadius: 2, yRadius: 2).fill()
    }
}

/// The dot that says the state by its colour.
@MainActor
final class StateDot: NSView {
    var color: NSColor = .systemGray {
        didSet { needsDisplay = true }
    }

    override var intrinsicContentSize: NSSize { NSSize(width: 8, height: 8) }

    override func draw(_ dirtyRect: NSRect) {
        color.setFill()
        NSBezierPath(ovalIn: bounds).fill()
    }
}
