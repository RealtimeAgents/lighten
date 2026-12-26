// Capture's values as the protocol's and in words, and the core's capture settings as Capture's.
// Both modules have a `PixelSize`: Capture's counts in Int, the protocol's in UInt32.

import Capture
import CoreGraphics
import ShellProtocol

extension Geometry {
    public init(_ geometry: FrameGeometry) {
        let rect = geometry.desktopRect
        self.init(
            image: ShellProtocol.PixelSize(
                width: UInt32(geometry.imageSize.width), height: UInt32(geometry.imageSize.height)),
            source: Rect(x: rect.minX, y: rect.minY, w: rect.width, h: rect.height), display: geometry.displayID,
            layout: geometry.layout)
    }
}

extension Changed {
    public init(_ change: FrameChange) {
        switch change {
        case .nothing: self = .nothing
        case .everything: self = .everything
        case .rects(let rects):
            self = .rects(
                rects: rects.map { Rect(x: Double($0.x), y: Double($0.y), w: Double($0.width), h: Double($0.height)) })
        }
    }
}

extension Display {
    public init(_ info: DisplayInfo) {
        self.init(
            id: info.id, origin: Point(x: info.frame.minX, y: info.frame.minY),
            size: Size(width: info.frame.width, height: info.frame.height),
            pixels: ShellProtocol.PixelSize(width: UInt32(info.pixelSize.width), height: UInt32(info.pixelSize.height)),
            main: info.isMain)
    }
}

extension CaptureSettings {
    /// The capture session's settings for what the core asks. Throws `ShellError` for what this
    /// shell cannot do: it captures one display, and it needs a pace to deliver frames at.
    public init(_ config: CaptureConfig) throws {
        guard case .display(let id) = config.target else {
            throw ShellError("this shell captures a display, not a window or an app")
        }
        guard config.maxFps > 0 else {
            throw ShellError("max_fps is \(config.maxFps); frames are sent at more than 0 a second")
        }
        self.init(displayID: id)
        maxImageSize = Capture.PixelSize(width: Int(config.maxImage.width), height: Int(config.maxImage.height))
        maxDeliveriesPerSecond = config.maxFps
        heartbeatSeconds = Double(config.heartbeatMs) / 1000
        excludedApps = config.excludedApps
    }
}

extension CaptureSettings {
    /// These settings for frames perceived in `mode` and sent at most `maxFps` a second: captured
    /// `normalCaptureRate` times a second (`normal`), or as often as they
    /// are sent, from that up to 60, the refresh rate of most screens (`motion`).
    public mutating func perceive(_ mode: PerceiveMode, maxFps: Double) {
        maxDeliveriesPerSecond = maxFps
        let normal = CaptureSettings.normalCaptureRate
        captureRate = mode == .motion ? min(60, max(normal, Int(maxFps.rounded(.up)))) : normal
    }
}

extension Elements {
    /// The table as a frame carries it: each control in the frame's image pixels, those whose
    /// centre the image does not show left out, but for one known to be out of sight.
    public init(_ table: ElementTable, geometry: FrameGeometry) {
        let image = CGRect(
            x: 0, y: 0, width: CGFloat(geometry.imageSize.width), height: CGFloat(geometry.imageSize.height))
        let items = table.items.compactMap { found -> ScreenElement? in
            let rect = geometry.imageRect(forDesktopRect: found.frame)
            guard found.outOfSight || image.contains(CGPoint(x: rect.midX, y: rect.midY)) else { return nil }
            return ScreenElement(
                role: found.role, name: found.name, within: found.within, value: found.value, enabled: found.enabled,
                rect: Rect(x: rect.minX, y: rect.minY, w: rect.width, h: rect.height), outOfSight: found.outOfSight)
        }
        self.init(items: items, truncated: table.truncated)
    }
}

extension CaptureFailure {
    /// Why capture is not running, for the user: the core shows it after "Screen capture stopped: ".
    public var why: Wording {
        switch self {
        case .permissionMissing: return .words("screen.no_permission")
        case .displayGone(let id): return .words("screen.not_connected", ["display": "\(id)"])
        case .ownAppNotListed:
            return .words("screen.app_not_listed")
        case .otherCopy(let path):
            return path.isEmpty ? .words("screen.other_copy") : .words("screen.other_copy_at", ["path": path])
        case .noAnswer: return .words("screen.no_answer")
        case .startFailed(let why): return .words("screen.not_started", ["why": why])
        case .streamStopped(let why): return .words("screen.stopped", ["why": why])
        }
    }
}
