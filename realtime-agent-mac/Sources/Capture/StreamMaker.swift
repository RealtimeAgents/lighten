import Foundation
import ScreenCaptureKit

enum StreamMaker {
    /// A stream, made away from the main thread. Making one connects to the system's sound service,
    /// though no sound is taken, and waits for its answer on the thread that asks. None comes while a
    /// question of macOS's own is up, and on the main thread the whole app would stand still.
    static func made(
        _ filter: SCContentFilter, _ configuration: SCStreamConfiguration, _ delegate: SCStreamDelegate
    ) async -> SCStream {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(returning: SCStream(filter: filter, configuration: configuration, delegate: delegate))
            }
        }
    }
}
