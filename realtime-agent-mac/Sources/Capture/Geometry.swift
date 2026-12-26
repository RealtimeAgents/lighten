// Fitting an image into a width and a height, and the mapping between its pixels and desktop
// points. Positions are continuous, not pixel centres.

import CoreGraphics

/// A width and a height in pixels.
public struct PixelSize: Equatable, Sendable {
    public var width: Int
    public var height: Int

    public init(width: Int, height: Int) {
        self.width = width
        self.height = height
    }

    /// This size scaled down to fit within `limit`, keeping its shape. A size that already fits
    /// comes back as it is: an image is never scaled up.
    public func fitted(within limit: PixelSize) -> PixelSize {
        let scale = min(1, Double(limit.width) / Double(width), Double(limit.height) / Double(height))
        return PixelSize(
            width: Int((Double(width) * scale).rounded()), height: Int((Double(height) * scale).rounded()))
    }
}

/// A rectangle of whole image pixels: x right, y down, from the image's top-left corner.
public struct PixelRect: Equatable, Sendable {
    public var x: Int
    public var y: Int
    public var width: Int
    public var height: Int

    public init(x: Int, y: Int, width: Int, height: Int) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }

    /// Whether every pixel of `other` is in this rectangle.
    public func contains(_ other: PixelRect) -> Bool {
        other.x >= x && other.y >= y && other.x + other.width <= x + width && other.y + other.height <= y + height
    }

    /// Whether the two rectangles share a pixel.
    public func intersects(_ other: PixelRect) -> Bool {
        other.x < x + width && x < other.x + other.width && other.y < y + height && y < other.y + other.height
    }

    /// The pixels of an image of `size` that `rect`, in image coordinates, touches; nil when it
    /// touches none.
    public init?(covering rect: CGRect, within size: PixelSize) {
        guard !rect.isEmpty else { return nil }
        // Clamped before the conversion to Int, which traps on a value out of its range.
        let left = Int(max(0, rect.minX.rounded(.down)))
        let top = Int(max(0, rect.minY.rounded(.down)))
        let right = Int(min(CGFloat(size.width), rect.maxX.rounded(.up)))
        let bottom = Int(min(CGFloat(size.height), rect.maxY.rounded(.up)))
        guard right > left, bottom > top else { return nil }
        self.init(x: left, y: top, width: right - left, height: bottom - top)
    }
}

/// Where a frame's image sits on the desktop. Actions name positions in a frame's image pixels;
/// this is what turns them into screen positions, and it belongs to that frame alone.
public struct FrameGeometry: Equatable, Sendable {
    /// The image's width and height in pixels.
    public var imageSize: PixelSize
    /// The part of the desktop the image shows, in global points: the origin is the main display's
    /// top-left corner and y grows downward.
    public var desktopRect: CGRect
    public var displayID: UInt32
    /// The display layout the frame was captured under (`DisplayLayout.counter`).
    public var layout: UInt64

    public init(imageSize: PixelSize, desktopRect: CGRect, displayID: UInt32, layout: UInt64) {
        self.imageSize = imageSize
        self.desktopRect = desktopRect
        self.displayID = displayID
        self.layout = layout
    }

    /// The desktop point under a position in the image. Positions are continuous: pixel `i` spans
    /// `i` to `i + 1`, so its centre is `i + 0.5`.
    public func desktopPoint(forImagePoint point: CGPoint) -> CGPoint {
        CGPoint(
            x: desktopRect.minX + point.x * desktopRect.width / CGFloat(imageSize.width),
            y: desktopRect.minY + point.y * desktopRect.height / CGFloat(imageSize.height))
    }

    /// The position in the image of a desktop point, or nil when the image does not show it.
    public func imagePoint(forDesktopPoint point: CGPoint) -> CGPoint? {
        guard desktopRect.contains(point) else { return nil }
        return CGPoint(
            x: (point.x - desktopRect.minX) * CGFloat(imageSize.width) / desktopRect.width,
            y: (point.y - desktopRect.minY) * CGFloat(imageSize.height) / desktopRect.height)
    }

    /// A rectangle of the desktop in the image's pixels, neither rounded nor cut to the image.
    public func imageRect(forDesktopRect rect: CGRect) -> CGRect {
        let scaleX = CGFloat(imageSize.width) / desktopRect.width
        let scaleY = CGFloat(imageSize.height) / desktopRect.height
        return CGRect(
            x: (rect.minX - desktopRect.minX) * scaleX, y: (rect.minY - desktopRect.minY) * scaleY,
            width: rect.width * scaleX, height: rect.height * scaleY)
    }

    /// The image pixels that a rectangle of the desktop touches, or nil when the image shows none
    /// of it.
    public func pixelRect(coveringDesktopRect rect: CGRect) -> PixelRect? {
        let width = CGFloat(imageSize.width), height = CGFloat(imageSize.height)
        let left = (rect.minX - desktopRect.minX) * width / desktopRect.width
        let top = (rect.minY - desktopRect.minY) * height / desktopRect.height
        let right = (rect.maxX - desktopRect.minX) * width / desktopRect.width
        let bottom = (rect.maxY - desktopRect.minY) * height / desktopRect.height
        return PixelRect(
            covering: CGRect(x: left, y: top, width: right - left, height: bottom - top), within: imageSize)
    }

    /// The part of the desktop a rectangle of the image shows, in global points.
    public func desktopRect(forImageRect rect: CGRect) -> CGRect {
        let scaleX = desktopRect.width / CGFloat(imageSize.width)
        let scaleY = desktopRect.height / CGFloat(imageSize.height)
        return CGRect(
            x: desktopRect.minX + rect.minX * scaleX, y: desktopRect.minY + rect.minY * scaleY,
            width: rect.width * scaleX, height: rect.height * scaleY)
    }
}

/// A close-up a model asked for: a part of a frame's image, captured anew at the display's own
/// pixels, scaled down to fit a limit.
public struct CloseUp: Equatable, Sendable {
    /// The part of the desktop it shows, in global points.
    public var area: CGRect
    /// Its size: the display's pixels under `area`, scaled down to fit the limit, keeping their
    /// shape.
    public var size: PixelSize
    /// The frame's password fields, in the close-up's pixels.
    public var masks: [PixelRect]

    /// The close-up of `rect`, in the image pixels of a frame of `frame` that was sent with `masks`
    /// blacked out, on a display of `pixelsPerPoint`; nil when `rect` has no pixels in the image.
    public init?(
        rect: CGRect, of frame: FrameGeometry, masks: [PixelRect], pixelsPerPoint: CGFloat, within limit: PixelSize
    ) {
        let image = CGRect(x: 0, y: 0, width: CGFloat(frame.imageSize.width), height: CGFloat(frame.imageSize.height))
        let inside = rect.intersection(image)
        guard !inside.isNull, inside.width > 0, inside.height > 0 else { return nil }
        let area = frame.desktopRect(forImageRect: inside)
        let fitted = PixelSize(
            width: Int((area.width * pixelsPerPoint).rounded()), height: Int((area.height * pixelsPerPoint).rounded())
        ).fitted(within: limit)
        // A sliver of a pixel still has one.
        let size = PixelSize(width: max(1, fitted.width), height: max(1, fitted.height))
        let own = FrameGeometry(imageSize: size, desktopRect: area, displayID: frame.displayID, layout: frame.layout)
        self.area = area
        self.size = size
        self.masks = masks.compactMap { mask in
            let pixels = CGRect(x: mask.x, y: mask.y, width: mask.width, height: mask.height)
            return own.pixelRect(coveringDesktopRect: frame.desktopRect(forImageRect: pixels))
        }
    }
}
