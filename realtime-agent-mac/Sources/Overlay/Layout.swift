import CoreGraphics

/// Where the parts of the column under the menu bar go on a display, which only the Mac has. Where the card and
/// what stands on it go is every system's (`OverlayState`).
public enum OverlayLayout {
    /// The space above the first part and between two parts, in points.
    private static let gap: CGFloat = 6

    /// Frames for parts of these sizes: one column, top to bottom in the order given, centred
    /// under the top edge of `visibleFrame`. In AppKit's coordinates, where y grows upward.
    public static func column(_ sizes: [CGSize], in visibleFrame: CGRect) -> [CGRect] {
        var top = visibleFrame.maxY
        return sizes.map { size in
            top -= gap + size.height
            return CGRect(
                x: (visibleFrame.midX - size.width / 2).rounded(), y: top.rounded(), width: size.width,
                height: size.height)
        }
    }

    /// Which parts of the column are on the screen: the pill unless its content hides it, with
    /// its stop button while there is something to stop; the input box when it is open there
    /// (`input`); the confirmation while a question is open on it (`question`); the reply line
    /// while it has one (`reply`). With the panel under the avatar on (`panel`), none of them:
    /// the panel shows what they would.
    public static func column(panel: Bool, pill: PillContent, input: Bool, question: Bool, reply: Bool) -> ColumnParts {
        guard !panel else { return ColumnParts(pill: false, stop: false, input: false, confirmation: false, reply: false) }
        return ColumnParts(
            pill: !pill.hidden, stop: !pill.hidden && pill.showsStop, input: input, confirmation: question, reply: reply)
    }
}

/// The parts of the column under the menu bar, each on the screen or not.
public struct ColumnParts: Equatable, Sendable {
    public var pill: Bool
    /// The stop button beside the pill.
    public var stop: Bool
    /// The input box, in the column.
    public var input: Bool
    public var confirmation: Bool
    public var reply: Bool

    public init(pill: Bool, stop: Bool, input: Bool, confirmation: Bool, reply: Bool) {
        self.pill = pill
        self.stop = stop
        self.input = input
        self.confirmation = confirmation
        self.reply = reply
    }

    /// None of them is on the screen.
    public var isClear: Bool { !pill && !stop && !input && !confirmation && !reply }
}
