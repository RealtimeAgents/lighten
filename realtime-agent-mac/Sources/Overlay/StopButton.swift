import AppKit

/// Stands over the arrow that the card's page draws beside Stop, and draws nothing: while a task runs clicks
/// go through the card, and this one is to open its steps.
@MainActor
final class ArrowButton: ClickButton {
    init(title: String) {
        super.init(title: title, fill: .clear)
        // The page's own arrow is found under it, and says whether it opens the steps or closes them.
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("made in code only") }

    override func draw(_ dirtyRect: NSRect) {
        // Where a window is quite clear the system lets clicks through it.
        NSColor(white: 1, alpha: 0.01).setFill()
        bounds.fill()
    }
}

/// The card's Stop: round and white with a square in it, the one light thing on the dark card, so that
/// it is found in every state in the same place without being read.
@MainActor
final class StopButton: ClickButton {
    init(title: String) {
        super.init(title: title, fill: .white)
    }

    required init?(coder: NSCoder) { fatalError("made in code only") }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.white.setFill()
        NSBezierPath(ovalIn: bounds).fill()
        NSColor(white: 0.11, alpha: 1).setFill()
        let square = NSRect(x: bounds.midX - 4.5, y: bounds.midY - 4.5, width: 9, height: 9)
        NSBezierPath(roundedRect: square, xRadius: 2, yRadius: 2).fill()
    }
}
