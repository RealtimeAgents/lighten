// What macOS 14 has and 13 has not, in the way 13 does it.

import AppKit
import CoreMedia
import Foundation
import ScreenCaptureKit

extension SCStreamConfiguration {
    /// The picture fills the size that was asked for, whatever its shape.
    func fillsItsSize() {
        if #available(macOS 14.0, *) {
            preservesAspectRatio = false
        } else {
            // It keeps the shape there: at most a pixel's edge where the shapes differ by a fraction.
            scalesToFit = true
        }
    }
}

enum SinglePicture {
    /// One picture of what `filter` lets through, apart from every stream that runs.
    static func taken(_ filter: SCContentFilter, _ configuration: SCStreamConfiguration) async throws -> CMSampleBuffer {
        if #available(macOS 14.0, *) {
            return try await SCScreenshotManager.captureSampleBuffer(contentFilter: filter, configuration: configuration)
        }
        return try await FirstFrame().of(filter, configuration)
    }
}

/// A stream that is stopped as soon as it gave a whole picture, which it does at its start on a
/// still screen too.
private final class FirstFrame: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private var waits: CheckedContinuation<CMSampleBuffer, Error>?

    func of(_ filter: SCContentFilter, _ configuration: SCStreamConfiguration) async throws -> CMSampleBuffer {
        let stream = await StreamMaker.made(filter, configuration, self)
        try stream.addStreamOutput(self, type: .screen, sampleHandlerQueue: DispatchQueue(label: "capture.one"))
        return try await withTaskCancellationHandler {
            let picture: Result<CMSampleBuffer, Error>
            do {
                let taken = try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<CMSampleBuffer, Error>) in
                    lock.withLock { waits = continuation }
                    stream.startCapture { [weak self] error in
                        if let error { self?.ends(.failure(error)) }
                    }
                }
                picture = .success(taken)
            } catch {
                picture = .failure(error)
            }
            try? await stream.stopCapture()
            return try picture.get()
        } onCancel: {
            ends(.failure(CancellationError()))
        }
    }

    private func ends(_ result: Result<CMSampleBuffer, Error>) {
        lock.withLock { () -> CheckedContinuation<CMSampleBuffer, Error>? in
            defer { waits = nil }
            return waits
        }?.resume(with: result)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]]
        guard let status = attachments?.first?[.status] as? Int, SCFrameStatus(rawValue: status) == .complete else { return }
        ends(.success(sampleBuffer))
    }

    func stream(_ stream: SCStream, didStopWithError error: Error) {
        ends(.failure(error))
    }
}
