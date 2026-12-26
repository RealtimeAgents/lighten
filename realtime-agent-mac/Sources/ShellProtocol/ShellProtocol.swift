// What the messages between the shell and the Rust library are made of, as far as the schema of the Rust
// types does not say it: the rest is in `Generated.swift`, which is made from them. The JSON is the same
// field for field, and the tests of both sides read the same examples. Every type is closed: a field it
// does not know is an error. A field a message does not have is left out, never written as null.
//
// A pair of numbers is a JSON array.

/// Microseconds on the shell's monotonic clock, the one clock of a session.
public typealias Micros = UInt64
public typealias FrameId = UInt64

/// A point: x right, y down. In an action it is in the pixels of the action's basis frame.
public struct Point: Codable, Equatable, Sendable {
    public var x: Double
    public var y: Double

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }

    public init(from decoder: Decoder) throws { (x, y) = try pair(from: decoder) }
    public func encode(to encoder: Encoder) throws { try pair(x, y, to: encoder) }
}

/// A width and a height in points.
public struct Size: Codable, Equatable, Sendable {
    public var width: Double
    public var height: Double

    public init(width: Double, height: Double) {
        self.width = width
        self.height = height
    }

    public init(from decoder: Decoder) throws { (width, height) = try pair(from: decoder) }
    public func encode(to encoder: Encoder) throws { try pair(width, height, to: encoder) }
}

/// A width and a height in pixels.
public struct PixelSize: Codable, Equatable, Sendable {
    public var width: UInt32
    public var height: UInt32

    public init(width: UInt32, height: UInt32) {
        self.width = width
        self.height = height
    }

    public init(from decoder: Decoder) throws { (width, height) = try pair(from: decoder) }
    public func encode(to encoder: Encoder) throws { try pair(width, height, to: encoder) }
}
