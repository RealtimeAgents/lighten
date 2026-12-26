import CoreGraphics

/// One display of the desktop.
public struct DisplayInfo: Equatable, Sendable {
    public var id: UInt32
    /// Origin and size in global points: the main display's top-left corner is (0, 0) and y grows
    /// downward, so a display to the left of or above the main one has a negative origin.
    public var frame: CGRect
    public var pixelSize: PixelSize
    public var isMain: Bool

    public init(id: UInt32, frame: CGRect, pixelSize: PixelSize, isMain: Bool) {
        self.id = id
        self.frame = frame
        self.pixelSize = pixelSize
        self.isMain = isMain
    }

    /// The displays the desktop is drawn on now.
    public static func current() -> [DisplayInfo] {
        var count: UInt32 = 0
        CGGetActiveDisplayList(0, nil, &count)
        var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
        CGGetActiveDisplayList(count, &ids, &count)
        let main = CGMainDisplayID()
        return ids.prefix(Int(count)).compactMap { id in
            guard let mode = CGDisplayCopyDisplayMode(id), mode.width > 0 else { return nil }
            // Pixels are the bounds in points times the mode's pixels a point.
            let frame = CGDisplayBounds(id)
            let scale = CGFloat(mode.pixelWidth) / CGFloat(mode.width)
            return DisplayInfo(
                id: id, frame: frame,
                pixelSize: PixelSize(
                    width: Int((frame.width * scale).rounded()), height: Int((frame.height * scale).rounded())),
                isMain: id == main)
        }
    }
}

/// The displays, and a counter that goes up each time they change. A frame carries the counter it
/// was captured under; a frame of an earlier layout can no longer be the basis of an action.
public struct DisplayLayout: Equatable, Sendable {
    public private(set) var displays: [DisplayInfo]
    /// 1 for the first layout.
    public private(set) var counter: UInt64 = 1

    public init(displays: [DisplayInfo]) {
        self.displays = displays
    }

    /// Takes the displays as they are now. Returns whether they differ from before; if they do,
    /// the counter goes up by one.
    public mutating func update(_ displays: [DisplayInfo]) -> Bool {
        guard displays != self.displays else { return false }
        self.displays = displays
        counter += 1
        return true
    }
}
