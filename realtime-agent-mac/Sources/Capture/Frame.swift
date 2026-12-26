import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

/// The pixels of one captured image, owned by this object and never changed. Frames that show the
/// same picture share one object, so `===` tells whether two frames have the same image.
public final class FramePixels: Sendable {
    public let width: Int
    public let height: Int
    public let bytesPerRow: Int
    /// `height` rows of `bytesPerRow` bytes from the top; a pixel is four bytes: blue, green, red
    /// and one unused. A row may be longer than `width` pixels; the rest of it means nothing.
    public let bytes: Data

    public init(width: Int, height: Int, bytesPerRow: Int, bytes: Data) {
        precondition(bytesPerRow >= width * 4 && bytes.count == bytesPerRow * height, "the bytes do not fit the size")
        self.width = width
        self.height = height
        self.bytesPerRow = bytesPerRow
        self.bytes = bytes
    }

    /// The image, sharing these bytes.
    public func image() -> CGImage? {
        let layout = CGBitmapInfo(rawValue: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.noneSkipFirst.rawValue)
        guard let provider = CGDataProvider(data: bytes as CFData), let colours = CGColorSpace(name: CGColorSpace.sRGB)
        else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: bytesPerRow,
            space: colours, bitmapInfo: layout, provider: provider, decode: nil, shouldInterpolate: false,
            intent: .defaultIntent)
    }

    /// The image as a JPEG file. `quality` is 0 to 1.
    public func jpeg(quality: Double = 0.7) -> Data? {
        guard let image = image() else { return nil }
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil)
        else { return nil }
        CGImageDestinationAddImage(
            destination, image, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    /// This picture with the pixels of `rects` black: what must not leave the machine, such as a
    /// password field.
    public func blackedOut(_ rects: [PixelRect]) -> FramePixels {
        var copy = bytes
        copy.withUnsafeMutableBytes { raw in
            for rect in rects {
                let left = max(0, rect.x), right = min(width, rect.x + rect.width)
                let top = max(0, rect.y), bottom = min(height, rect.y + rect.height)
                guard right > left, bottom > top else { continue }
                for row in top..<bottom {
                    // The rectangle has pixels, so the buffer is not empty.
                    memset(raw.baseAddress! + row * bytesPerRow + left * 4, 0, (right - left) * 4)
                }
            }
        }
        return FramePixels(width: width, height: height, bytesPerRow: bytesPerRow, bytes: copy)
    }

    /// Whether any pixel of `rect` differs between this picture and `other`. Only the part of
    /// `rect` inside the picture is compared; pictures of different sizes differ.
    public func differs(from other: FramePixels, in rect: PixelRect) -> Bool {
        guard width == other.width, height == other.height else { return true }
        let left = max(0, rect.x), right = min(width, rect.x + rect.width)
        let top = max(0, rect.y), bottom = min(height, rect.y + rect.height)
        guard right > left, bottom > top else { return false }
        // The rectangle has pixels, so neither buffer is empty and both have a base address.
        return bytes.withUnsafeBytes { mine in
            other.bytes.withUnsafeBytes { theirs in
                (top..<bottom).contains { row in
                    memcmp(
                        mine.baseAddress! + row * bytesPerRow + left * 4,
                        theirs.baseAddress! + row * other.bytesPerRow + left * 4, (right - left) * 4) != 0
                }
            }
        }
    }
}

/// One captured frame: what the screen showed at an instant, and how it differs from the frame
/// before it.
public struct CapturedFrame: Sendable {
    /// Grows by one with every frame of a session, across stops and restarts of the stream.
    public let id: UInt64
    /// When the screen showed this picture, on the session clock: the display time the system
    /// stamped the sample with.
    public let capturedAtMicros: UInt64
    /// When the capture callback received the sample. Mostly a few milliseconds after
    /// `capturedAtMicros`, but the system hands a frame over around the screen refresh that shows
    /// it, so this can also be up to a refresh interval before it.
    public let arrivedAtMicros: UInt64
    public let geometry: FrameGeometry
    /// What differs from the frame with the id before this one.
    public let change: FrameChange
    /// Absent once the frame is no longer among the newest pictures the history keeps pixels for.
    public let pixels: FramePixels?

    /// The frame's image as a JPEG file, or nil when its pixels are gone. The encoding runs on the
    /// shared concurrent pool, not on the caller's actor or the capture queue.
    public func jpeg(quality: Double = 0.7) async -> Data? {
        pixels?.jpeg(quality: quality)
    }

    var withoutPixels: CapturedFrame {
        CapturedFrame(
            id: id, capturedAtMicros: capturedAtMicros, arrivedAtMicros: arrivedAtMicros, geometry: geometry,
            change: change, pixels: nil)
    }
}

/// What the consumer gets: the newest frame, and what it missed since its previous delivery.
public struct FrameDelivery: Sendable {
    public let frame: CapturedFrame
    /// What differs from the previously delivered frame: this frame's change merged with the
    /// changes of the frames skipped.
    public let change: FrameChange
    /// Frames captured since the previous delivery and not delivered themselves.
    public let skipped: Int
}
