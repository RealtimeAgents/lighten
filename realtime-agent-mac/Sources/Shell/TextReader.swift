import Capture
import CoreGraphics
import Foundation
import ShellProtocol
import Vision

/// Reads the text in rectangles of frames for the core's `ocr` requests, with the system's text
/// recognition (Vision) in Chinese and English, one request after another on a queue of its own.
/// What the frame was sent without, its password fields, is not read either.
public final class TextReader: @unchecked Sendable {
    /// Chinese first: with English first, the recognizer reads no Chinese at all (macOS 14.6). It
    /// then writes a colon after Latin text as a full-width one.
    static let languages = ["zh-Hans", "en-US"]

    private let clock: SessionClock
    private let answer: @Sendable (ShellEvent) -> Void
    private let queue = DispatchQueue(label: "io.github.realtimeagents.agent.ocr", qos: .userInitiated)
    private let lock = NSLock()
    /// Grows with each `cancelAll`; a request taken under an older one is not read.
    private var generation: UInt64 = 0
    private var cancelledBecause = ""
    /// The recognition under way, to stop at once on `cancelAll`.
    private var current: VNRequest?

    /// `answer` gets each request's `ocrResult` or `ocrFailed`, on the reader's queue or on the
    /// caller's thread.
    public init(clock: SessionClock, answer: @escaping @Sendable (ShellEvent) -> Void) {
        self.clock = clock
        self.answer = answer
    }

    /// Reads `request`'s rectangles of `frame`: the request's frame as the shell holds it, nil when
    /// it does not hold it any more. Returns at once; the answer comes when the reading ends.
    public func read(_ request: Ocr, in frame: HeldFrame?) {
        let arrivedUs = clock.now()
        func fail(_ reason: String) {
            answer(.ocrFailed(OcrFailed(requestId: request.requestId, reason: reason)))
        }
        guard let frame else { return fail("frame \(request.frameId) is no longer held") }
        guard !request.rects.isEmpty else { return fail("the request names no rectangle") }
        let size = Capture.PixelSize(width: frame.pixels.width, height: frame.pixels.height)
        var crops: [PixelRect] = []
        for (index, rect) in request.rects.enumerated() {
            let area = CGRect(x: rect.x, y: rect.y, width: rect.w, height: rect.h)
            guard let crop = PixelRect(covering: area, within: size) else {
                return fail(
                    "rectangle \(index + 1) (\(rect.x), \(rect.y), \(rect.w) by \(rect.h)) has no pixels in the "
                        + "frame's \(size.width) by \(size.height) image")
            }
            crops.append(crop)
        }
        let taken = lock.withLock { generation }
        queue.async { [self] in
            let masks = frame.masks.filter { mask in crops.contains { $0.intersects(mask) } }
            // The pixels' bytes make an image, whatever they hold.
            let image = (masks.isEmpty ? frame.pixels : frame.pixels.blackedOut(masks)).image()!
            var regions: [OcrRegion] = []
            for (rect, crop) in zip(request.rects, crops) {
                let recognize = VNRecognizeTextRequest()
                recognize.recognitionLevel = .accurate
                recognize.recognitionLanguages = TextReader.languages
                // Prices, codes and names are not words of a language.
                recognize.usesLanguageCorrection = false
                let cancelled: String? = lock.withLock {
                    guard generation == taken else { return cancelledBecause }
                    current = recognize
                    return nil
                }
                if let cancelled { return fail(cancelled) }
                // A crop of an image's own pixels is inside it.
                let cropped = image.cropping(to: CGRect(x: crop.x, y: crop.y, width: crop.width, height: crop.height))!
                let failure: Error?
                do {
                    try VNImageRequestHandler(cgImage: cropped).perform([recognize])
                    failure = nil
                } catch {
                    failure = error
                }
                let stopped: String? = lock.withLock {
                    current = nil
                    return generation == taken ? nil : cancelledBecause
                }
                if let stopped { return fail(stopped) }
                if let failure { return fail("the text recognition failed: \(failure.localizedDescription)") }
                regions.append(OcrRegion(rect: rect, lines: TextReader.lines(recognize.results ?? [], in: crop)))
            }
            answer(
                .ocrResult(
                    OcrResult(
                        requestId: request.requestId, frameId: request.frameId, regions: regions,
                        elapsedUs: clock.now() - arrivedUs)))
        }
    }

    /// Ends every request taken and not answered yet: each is answered failed with `reason`, and the
    /// recognition under way stops at once.
    public func cancelAll(reason: String) {
        let running = lock.withLock {
            generation += 1
            cancelledBecause = reason
            return current
        }
        running?.cancel()
    }

    /// Loads the recognizer, which takes about half a second the first time in a process, so the
    /// first request does not wait for it.
    public func warmUp() {
        queue.async {
            let recognize = VNRecognizeTextRequest()
            recognize.recognitionLevel = .accurate
            recognize.recognitionLanguages = TextReader.languages
            let blank = FramePixels(
                width: 64, height: 32, bytesPerRow: 256, bytes: Data(repeating: 255, count: 256 * 32))
            // An image of its own making; whatever it finds or fails at, the model is loaded.
            try? VNImageRequestHandler(cgImage: blank.image()!).perform([recognize])
        }
    }

    /// The lines the recognizer found in `crop`, in image pixels, in the order it read them.
    private static func lines(_ found: [VNRecognizedTextObservation], in crop: PixelRect) -> [OcrLine] {
        found.compactMap { observation in
            guard let best = observation.topCandidates(1).first else { return nil }
            // Vision's box is a fraction of the crop, counted up from its bottom-left corner.
            let box = observation.boundingBox
            let width = Double(crop.width), height = Double(crop.height)
            let rect = Rect(
                x: Double(crop.x) + box.minX * width, y: Double(crop.y) + (1 - box.maxY) * height,
                w: box.width * width, h: box.height * height)
            return OcrLine(text: best.string, rect: rect, confidence: Double(best.confidence))
        }
    }
}
