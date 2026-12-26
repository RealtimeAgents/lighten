import CRaEmbed
import Foundation
import Overlay
import ShellProtocol

/// The library's rules for the small windows (`ra_overlay` in `ra_embed.h`). One for a session.
public final class RustOverlay: OverlayRules, @unchecked Sendable {
    /// Nil only for a fault of the library's own. It takes one call after the other, from whatever thread.
    private let overlay: OpaquePointer?

    public init(setup: Data) {
        overlay = setup.withUnsafeBytes { ra_overlay_new($0.bindMemory(to: UInt8.self).baseAddress, $0.count) }
    }

    deinit { ra_overlay_free(overlay) }

    public func tell(_ happens: Data?, atUs: Micros) -> Data? {
        guard let overlay else { return nil }
        let stands = (happens ?? Data()).withUnsafeBytes {
            ra_overlay_tell(overlay, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, atUs)
        }
        return RustOverlay.taken(stands).map { Data($0.utf8) }
    }

    public func pointer(at point: CGPoint, pressed: Bool) -> OverlayPointed {
        var pointed = OverlayPointed()
        guard let overlay else { return pointed }
        var told = [0.0, 0.0]
        let found = ra_overlay_pointer(overlay, point.x, point.y, pressed, &told)
        pointed.takesClicks = found & 1 != 0
        if found & 2 != 0 { pointed.told = .init(at: CGPoint(x: told[0], y: told[1]), over: found & 4 != 0) }
        pointed.moved = found & 8 != 0
        pointed.dropped = found & 16 != 0
        return pointed
    }

    public func press(at point: CGPoint, atUs: Micros) -> Bool {
        overlay.map { ra_overlay_press($0, point.x, point.y, atUs) } ?? true
    }

    public func takes(_ point: CGPoint) -> Bool {
        overlay.map { ra_overlay_takes($0, point.x, point.y) } ?? false
    }

    public func line(_ text: Data) -> String? {
        guard let overlay else { return nil }
        return RustOverlay.taken(
            text.withUnsafeBytes { ra_overlay_line(overlay, $0.bindMemory(to: UInt8.self).baseAddress, $0.count) })
    }

    /// The library's text, which is freed.
    private static func taken(_ text: UnsafeMutablePointer<CChar>?) -> String? {
        guard let text else { return nil }
        defer { ra_string_free(text) }
        return String(cString: text)
    }
}

extension OverlayState {
    /// By the library's rules.
    public convenience init(appearance: [String: Any], placeFile: URL) {
        self.init(appearance: appearance, placeFile: placeFile) { RustOverlay(setup: $0) }
    }
}
