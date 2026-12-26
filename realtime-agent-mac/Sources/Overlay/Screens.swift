import AppKit

extension NSScreen {
    /// The display's number, as the capture and the core have it.
    public var displayNumber: UInt32? {
        (deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
    }

    /// The display of this number, or the one with the menu bar while there is no such; nil when the
    /// Mac has no display at all.
    static func of(_ display: UInt32?) -> NSScreen? {
        screens.first { $0.displayNumber == display } ?? screens.first
    }
}
